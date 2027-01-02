"""Moves calls, streams and events between endpoints, reading only envelopes.

An endpoint is anything frames go to and come from: a module's process, a window's bridge session, an AI or code
entry, or the platform's own services. Identity is stamped once, where a frame enters (``Endpoint.caller``); after
that it travels in the envelope and nobody along the way can change it. Bodies are passed on as the bytes they
arrived as: no parsing, no validation, no copies. The receiving module validates its input; the sending module
checked its output.
"""

from __future__ import annotations

from .retirement_evidence import observe_delivery,observe_callback,observe_fault,observe_skip,observe_status

import asyncio
import itertools
import logging
from collections.abc import Callable
from dataclasses import dataclass
from typing import Any
from uuid import uuid4

from talyx_sdk.errors import ContractError, provider_restarted
from talyx_sdk.i18n import t
from .native_runtime import AggregateQueueUnavailable

log = logging.getLogger("talyx.router")
# Calls to a module that is still starting wait this long, at most this many at a time.
QUEUE_SECONDS = 30.0
QUEUE_LIMIT = 1000


class Endpoint:
    """One side of the router. ``deliver`` never blocks; an endpoint keeps its own outgoing queue."""

    name: str
    module: str | None = None

    def deliver(self, envelope: dict, body: bytes = b"") -> None:
        raise NotImplementedError

    def caller(self, envelope: dict) -> dict:
        """The identity of a frame arriving from this endpoint (``origin``, ``module``, ``workspaceId``...)."""
        raise NotImplementedError


@dataclass
class _Call:
    origin: Endpoint
    origin_id: str
    provider: Endpoint
    capability: str
    caller: dict
    effects: tuple[str, ...]
    on_end: Callable | None = None
    ended: bool = False  # selected native terminal guard
    record_phase: str | None = None  # selected recorded native provisional mirror


@dataclass
class _Subscription:
    origin: Endpoint
    origin_id: str
    provider: Endpoint | None
    capability: str
    caller: dict
    event: bool = False
    request_id: str | None = None  # selected stream initial response
    sent: bool = False
    acked: bool = False
    terminal: bool = False
    cleanup_sent: bool = False


@dataclass(eq=False)
class _Waiting:
    """A call (``kind`` "call") or subscription ("sub") of ``origin`` waiting for its provider to start."""

    module: str
    action: Callable
    deadline: float
    fail: Callable
    origin: Endpoint
    origin_id: str
    kind: str
    promote: Callable | None = None
    resource_charge: tuple[int,int,int] = (0,0,0)
    failure_subject: object | None = None
    failure_expects_callback: bool = False


@dataclass
class Route:
    """Where a capability goes: a provider endpoint (or a module still starting), plus what the contract says."""

    module: str | None
    endpoint: Endpoint | None
    effects: tuple[str, ...] = ()
    event: bool = False


class Router:
    def __init__(self, resolve: Callable[[str, dict, str], Route], authorize: Callable[[dict, str, str], None],
                 record: Callable[[dict, str, bytes, str], Any] | None = None, *, native_waiting=None, native_calls=None, native_streams=None, native_events=None, native_registry=None):
        """``resolve(capability, caller, kind)`` finds where a call (``kind`` "call") or subscription ("sub") goes
        or raises ``ContractError``; ``authorize(caller, capability, kind)`` refuses what this caller may not do;
        ``record`` is told of calls whose caller is AI or code (the call log)."""
        self.resolve, self.authorize, self.record = resolve, authorize, record
        self.ids = itertools.count(1)
        self.instance = uuid4().hex
        self.calls: dict[str, _Call] = {}
        self.native_calls = native_calls
        if native_calls is not None:native_calls.bind(self.calls,self._native_uncertain)
        self.subscriptions: dict[str, _Subscription] = {}
        self.native_streams = native_streams
        if native_streams is not None:native_streams.bind(self.subscriptions,self._native_stream_uncertain)
        self.events: dict[str, set[str]] = {}
        self.native_events=native_events
        if native_events is not None:native_events.bind(self.subscriptions,self.events,self._native_event_uncertain)
        self.native_waiting = native_waiting
        self.waiting: list[_Waiting] = [] if native_waiting is None else native_waiting
        self.ready: dict[str, Endpoint] = {}
        self.native_registry=native_registry
        self.native_retirement=None
        self.native_promotion=None
        self.native_send=None
        self.native_recorded=None
        if native_registry is not None:
            if any(ledger is None for ledger in (native_waiting,native_calls,native_streams,native_events)):
                raise ValueError("Selected shared registry requires all four ledgers")
            for ledger in (native_waiting,native_calls,native_streams,native_events):ledger.registry=native_registry
            if getattr(native_registry,"coordinated",False):
                from .native_retirement import NativeRetirement
                self.native_retirement=NativeRetirement(self)
            if getattr(native_registry,'promotion',False):
                from .native_promotion import NativePromotion
                self.native_promotion=NativePromotion(self)
            if getattr(native_registry,"direct_send",False):
                from .native_send import NativeSend
                self.native_send=NativeSend(self)
            if getattr(native_registry,"recorded_send",False):
                from .native_recorded import NativeRecorded
                self.native_recorded=NativeRecorded(self)

    def next_id(self) -> str:
        return f"{self.instance}-{next(self.ids)}"

    # ── providers coming and going ───────────────────────────────────────

    def provider_ready(self, module: str, endpoint: Endpoint) -> None:
        if self.native_registry is not None:self.native_registry.ready(module,endpoint)
        self.ready[module] = endpoint
        if self.native_promotion is not None:
            self.native_promotion.dispatch(module,endpoint)
            return
        if self.native_waiting is not None:
            from .native_waiting import QueueUnavailable
            def dispatch(item):
                if self.ready.get(module) is endpoint:item.action()
                else:item.fail(QueueUnavailable())
            self.native_waiting.dispatch(self.native_waiting.provider(module),dispatch)
            return
        waiting, self.waiting = self.waiting, []
        for item in waiting:
            if item.module == module:
                item.action()
            else:
                self.waiting.append(item)

    def provider_failed(self, module: str, error: ContractError) -> None:
        """Fail callers waiting for a module that gave up starting instead of stalling until QUEUE_SECONDS."""
        if self.native_waiting is not None:
            self.native_waiting.dispatch(self.native_waiting.provider(module),lambda item:item.fail(error))
            return
        keep = []
        for item in self.waiting:
            if item.module == module:
                item.fail(error)
            else:
                keep.append(item)
        self.waiting = keep

    def provider_gone(self, module: str, endpoint: Endpoint, *, stopped: bool = False) -> None:
        """A module's process ended: its callers get ``provider_restarted`` (or ``unavailable`` when stopped on
        purpose), its streams end so subscribers' SDKs open them again, and its own calls and streams go away."""
        if self.ready.get(module) is endpoint:
            del self.ready[module]
        provider_error=None if not stopped else ContractError(
            "unavailable", t("{module} was stopped", module=module), execution="unknown", effects="may_have_occurred")
        if self.native_retirement is not None:
            retired=self.native_retirement.prepare(endpoint,module if stopped else None)
            if retired is not None:
                self._deliver_coordinated(retired,provider_error,module if stopped else None)
                return
        if self.native_retirement is not None:self.endpoint_closed(endpoint,provider_error=provider_error,_skip_coordinated=True)
        else:self.endpoint_closed(endpoint,provider_error=provider_error)
        if stopped:
            if self.native_waiting is not None:
                self.native_waiting.dispatch(self.native_waiting.provider(module),lambda item:item.fail(ContractError("unavailable",t("{module} was stopped",module=module))))
                return
            keep = []
            for item in self.waiting:
                if item.module == module:
                    item.fail(ContractError("unavailable", t("{module} was stopped", module=module)))
                else:
                    keep.append(item)
            self.waiting = keep

    def _unwait(self, origin: Endpoint, origin_id: str | None = None, kind: str | None = None) -> list[_Waiting]:
        """Take out what ``origin`` has waiting (one call or subscription, or everything): it never reaches the
        provider."""
        if self.native_waiting is not None:return self.native_waiting.origin(origin,origin_id,kind)
        taken = [item for item in self.waiting if item.origin is origin
                 and (origin_id is None or (item.origin_id, item.kind) == (origin_id, kind))]
        self.waiting = [item for item in self.waiting if item not in taken]
        return taken

    def endpoint_closed(self, endpoint: Endpoint, *, provider_error: ContractError | None = None, _skip_coordinated=False) -> None:
        if self.native_retirement is not None and not _skip_coordinated:
            retired=self.native_retirement.prepare(endpoint)
            if retired is not None:
                self._deliver_coordinated(retired,provider_error)
                return
        if self.native_registry is not None:self.native_registry.retire(endpoint)
        self._unwait(endpoint)
        if self.native_calls is not None:
            self.native_calls.closing.append(endpoint)
            try:
                for host_id,call,role in self.native_calls.endpoint(endpoint):
                    self._finish_retired_call(host_id,call,role,provider_error)
            finally:self.native_calls.closing.pop()
        else:
            for host_id, call in list(self.calls.items()):
                if call.provider is endpoint:
                    del self.calls[host_id]
                    error = provider_error or provider_restarted(call.capability)
                    call.origin.deliver({"t": "error", "id": call.origin_id, "callId": host_id, "err": error.to_dict()})
                    self._ended(call, None, error.to_dict())
                elif call.origin is endpoint:
                    del self.calls[host_id]
                    call.provider.deliver({"t": "cancel", "id": host_id})
                    self._ended(call, None, ContractError("cancelled", t("Caller disconnected"), execution="unknown",
                                                           effects="may_have_occurred").to_dict())
        if self.native_events is not None:
            for _,event in self.native_events.endpoint(endpoint):event.terminal=True
        if self.native_streams is not None:
            # Retain original iteration order across untouched event entries
            # and the independently validated native stream retirement.
            snapshot=list(self.subscriptions.items())
            self.native_streams.closing.append(endpoint)
            try:
                retired={h:(sub,role) for h,sub,role in self.native_streams.endpoint(endpoint)}
                for host_id,subscription in snapshot:
                    if subscription.event:
                        if subscription.origin is endpoint:self._drop_subscription(host_id)
                    elif host_id in retired:
                        sub,role=retired[host_id]
                        self._finish_retired_stream(host_id,sub,role,provider_error)
            finally:self.native_streams.closing.pop()
        else:
            for host_id, subscription in list(self.subscriptions.items()):
                if subscription.provider is endpoint and not subscription.event:
                    del self.subscriptions[host_id]
                    error = provider_error or provider_restarted(subscription.capability)
                    subscription.origin.deliver({"t": "end", "sub": subscription.origin_id, "err": error.to_dict()})
                elif subscription.origin is endpoint:
                    self._drop_subscription(host_id)

    def _finish_retired_call(self,host_id,call,role,provider_error):
        if call.record_phase=="unsent":
            # Native provisional row was retired, no bytes ever in FIFO.
            # Do not send a cancel frame to a provider that never got it.
            if role==1:
                error=ContractError(provider_error.code if provider_error else "provider_restarted",
                                    "Provider disconnected before the recorded call was queued",execution="not_started",effects="none")
                self._native_failure(host_id,call,error)
            else:
                observe_skip(call)
                try:self._ended(call,None,ContractError("cancelled",t("Caller disconnected"),execution="not_started",effects="none").to_dict())
                except Exception:self._native_end_uncertain(call)
            return
        if call.record_phase=="attempted" and self.native_recorded is not None:
            observe_fault(call)
            self.native_recorded.ambiguous_current(host_id,call)
            return
        try:
            if role==1:
                error=provider_error or provider_restarted(call.capability)
                observe_delivery(call,call.origin,{"t":"error","id":call.origin_id,"callId":host_id,"err":error.to_dict()})
                self._ended(call,None,error.to_dict())
            else:
                observe_delivery(call,call.provider,{"t":"cancel","id":host_id})
                self._ended(call,None,ContractError("cancelled",t("Caller disconnected"),execution="unknown",
                                                   effects="may_have_occurred").to_dict())
        except Exception:
            # Callback/delivery may have already taken effect.
            # Terminal once, never replay or send a second reply.
            observe_fault(call)
            self._native_end_uncertain(call)

    def _finish_retired_stream(self,host_id,sub,role,provider_error):
        if role==1:self._native_stream_end(sub,provider_error or provider_restarted(sub.capability))
        else:self._native_stream_cancel(host_id,sub)

    def _deliver_coordinated(self,retired,provider_error,stopped_module=None):
        native=self.native_retirement
        evidence=native.delivery_begin(retired)
        try:
            # Native commit and all exact mirror removals are complete before
            # any original callbacks. Keep existing inter-domain order.
            native.deliver_poison(retired,0)
            native.deliver_poison(retired,1)
            for host_id,call,role in retired.calls:
                if evidence is None:self._finish_retired_call(host_id,call,role,provider_error)
                else:
                    with evidence.item(2,call,require_callback=call.on_end is not None,uncertain=call.record_phase=="attempted"):
                        self._finish_retired_call(host_id,call,role,provider_error)
            native.deliver_poison(retired,3)
            native.deliver_poison(retired,2)
            for host_id,sub,role in retired.streams:
                if evidence is None:self._finish_retired_stream(host_id,sub,role,provider_error)
                else:
                    with evidence.item(3,sub):
                        self._finish_retired_stream(host_id,sub,role,provider_error)
            if stopped_module is not None:
                if evidence is None:
                    self.native_waiting.dispatch(retired.waiting,lambda item:item.fail(
                        ContractError("unavailable",t("{module} was stopped",module=stopped_module))))
                else:
                    def fail_item(item):
                        with evidence.item(1,item.failure_subject if item.failure_subject is not None else item.fail,require_callback=item.failure_expects_callback):
                            item.fail(ContractError("unavailable",t("{module} was stopped",module=stopped_module)))
                    self.native_waiting.dispatch(retired.waiting,fail_item)
        except BaseException:
            if evidence is not None:evidence.finish(False)
            raise
        else:
            if evidence is not None:evidence.finish(True)
        finally:native.finish(retired)

    # ── frames arriving from an endpoint ─────────────────────────────────

    def receive(self, endpoint: Endpoint, envelope: dict, body: bytes) -> None:
        kind = envelope["t"]
        if self.native_registry is not None and not self.native_registry.known(endpoint):
            from .native_registry import RegistryUnavailable
            if kind in ("call","sub"):raise RegistryUnavailable()
            return
        if kind == "call":
            self.call(endpoint, envelope, body)
        elif kind == "sub":
            self.subscribe(endpoint, envelope, body)
        elif kind in ("result", "error"):
            self.answer(endpoint, envelope, body)
        elif kind == "item":
            self.item(endpoint, envelope, body)
        elif kind == "end":
            self.end(endpoint, envelope)
        elif kind == "unsub":
            pending = self._unwait(endpoint, envelope["sub"], "sub")
            if self.native_waiting is not None:
                self.native_waiting.dispatch(pending,lambda item:item.fail(ContractError("cancelled",t("Cancelled before it was sent"),execution="not_started")))
            else:
                for item in pending:
                    item.fail(ContractError("cancelled", t("Cancelled before it was sent"), execution="not_started"))
            if self.native_events is not None:
                for _,event in self.native_events.unsubscribe(endpoint,envelope["sub"]):event.terminal=True
            if self.native_streams is not None:
                snapshot=list(self.subscriptions.items())
                retired={h:sub for h,sub,_ in self.native_streams.unsubscribe(endpoint,envelope["sub"])}
                for host_id,subscription in snapshot:
                    if subscription.event:
                        if subscription.origin is endpoint and subscription.origin_id==envelope["sub"]:self._drop_subscription(host_id)
                    elif host_id in retired:self._native_stream_cancel(host_id,retired[host_id])
            else:
                for host_id, subscription in list(self.subscriptions.items()):
                    if subscription.origin is endpoint and subscription.origin_id == envelope["sub"]:
                        self._drop_subscription(host_id)
        elif kind == "cancel":
            pending = self._unwait(endpoint, envelope["id"], "call")
            if self.native_waiting is not None:
                self.native_waiting.dispatch(pending,lambda item:item.fail(ContractError("cancelled",t("Cancelled before it was sent"),execution="not_started")))
            else:
                for item in pending:
                    item.fail(ContractError("cancelled", t("Cancelled before it was sent"), execution="not_started"))
            if self.native_calls is not None:
                for host_id,call,_ in self.native_calls.cancel(endpoint,envelope["id"]):
                    if self.calls.get(host_id) is call:
                        if self.native_recorded is not None and call.record_phase in ("unsent","attempted"):
                            self.native_recorded.cancel(host_id,call);continue
                        try:call.provider.deliver({"t":"cancel","id":host_id})
                        except AggregateQueueUnavailable:log.warning("Selected aggregate cancel not queued; prior exact call remains in flight")
                        except Exception:self.native_calls.poison()
            else:
                for host_id, call in list(self.calls.items()):
                    if call.origin is endpoint and call.origin_id == envelope["id"]:
                        call.provider.deliver({"t": "cancel", "id": host_id})
        elif kind == "event":
            self.publish(endpoint.caller(envelope), envelope["cap"], body)
        else:
            raise ContractError("invalid_input", t("Unknown frame type {kind}", kind=f'{kind!r}'))

    def call(self, origin: Endpoint, envelope: dict, body: bytes, *, on_end: Callable | None = None,
             route: Route | None = None, host_id: str | None = None) -> None:
        """Pass a call on; ``route`` (the Host's own calls into a window) skips resolving."""
        origin_id = envelope["id"]
        original_resolution=route is None
        host_id = host_id or self.next_id()
        try:
            caller = origin.caller(envelope)
            capability = envelope["cap"]
            if route is None:
                self.authorize(caller, capability, "call")
                route = self.resolve(capability, caller, "call")
        except ContractError as exc:
            origin.deliver({"t": "error", "id": origin_id, "callId": host_id, "err": exc.to_dict()})
            if on_end is not None:
                on_end(None, exc.to_dict())
            return

        read_scope=(self.native_send.read_scope(origin,caller,route,envelope,1)
                    if original_resolution and self.native_send is not None else None)
        recorded_wait_scope=(self.native_recorded.waiting_scope(origin,caller,route)
                             if original_resolution and self.native_recorded is not None else None)
        def send(endpoint: Endpoint,promotion=None) -> None:
            call=_Call(origin,origin_id,endpoint,capability,caller,route.effects,on_end)
            if read_scope is not None:
                forwarded={"t":"call","id":host_id,"cap":capability,"from":caller}
                if promotion is None:self.native_send.dispatch(self.native_calls,host_id,call,forwarded,body,route,read_scope=read_scope)
                else:self.native_promotion.admit(self.native_calls,host_id,call,promotion,forward=(forwarded,body,route),read_scope=read_scope)
                return
            if promotion is not None and recorded_wait_scope is not None:
                # Selected original authorization is immutable for this pending
                # write; losing it cannot silently switch to pair-only send.
                if (recorded_wait_scope!=(caller,route.module,tuple(route.effects))
                        or not self.native_recorded.selected(origin,endpoint,caller,route,waiting=True)):
                    from .native_calls import CallUnavailable
                    self.native_promotion._refuse(promotion,CallUnavailable(False))
                    return
                self.native_recorded.dispatch(host_id,call,{"t":"call","id":host_id,"cap":capability,"from":caller},body,route,waiting=promotion)
                return
            if (self.native_recorded is not None and original_resolution and promotion is None
                    and self.native_recorded.selected(origin,endpoint,caller,route)):
                self.native_recorded.dispatch(host_id,call,{"t":"call","id":host_id,"cap":capability,"from":caller},body,route)
                return
            if (self.native_send is not None and original_resolution and promotion is None
                    and self.native_send.selected(origin,endpoint,caller,route)):
                self.native_send.dispatch(self.native_calls,host_id,call,{"t":"call","id":host_id,"cap":capability,"from":caller},body,route)
                return
            if (self.native_promotion is not None and self.native_promotion.send_enabled and original_resolution
                    and promotion is not None and self.native_send.selected(origin,endpoint,caller,route,waiting=True)):
                self.native_promotion.admit(self.native_calls,host_id,call,promotion,forward=({"t":"call","id":host_id,"cap":capability,"from":caller},body,route))
                return
            if self.native_calls is not None:
                if promotion is not None:
                    if not self.native_promotion.admit(self.native_calls,host_id,call,promotion):return
                elif not self.native_calls.add(host_id,call):
                    from .native_calls import CallUnavailable
                    self._native_failure(host_id,call,CallUnavailable(False))
                    return
            else:
                self.calls[host_id]=call
            try:
                if self.record is not None and (caller["origin"] in ("ai", "code") or
                        (caller["origin"] == "module" and route.module != "platform" and
                         {"write", "delete"}.intersection(route.effects))):
                    self.record(caller, capability, body, host_id)
                # A synchronous record callback may have retired an exact
                # native entry; never dispatch it after its terminal error.
                if self.native_calls is None or self.calls.get(host_id) is call:
                    endpoint.deliver({"t": "call", "id": host_id, "cap": capability, "from": caller}, body)
            except AggregateQueueUnavailable:
                # The original raw call was not queued; exact existing active
                # selector removes only that attempt and settles original
                # record callback if one began. No ledger-wide poison.
                from .native_calls import CallUnavailable
                if self.native_calls.reply(host_id,endpoint) is call:self._native_failure(host_id,call,CallUnavailable(False))
            except Exception:
                if self.native_calls is None:raise
                self.native_calls.poison()

        failure_subject=object() if self.native_retirement is not None and self.native_retirement.lifecycle_enabled else None
        def waiting_failure(error):
            return (observe_delivery(failure_subject,origin,{"t":"error","id":origin_id,"callId":host_id,"err":error.to_dict()}),
                    on_end and observe_callback(failure_subject,on_end,None,error.to_dict()))
        self._when_ready(route, send, waiting_failure, origin, origin_id, "call", body=body,failure_subject=failure_subject,failure_expects_callback=on_end is not None)

    def _when_ready(self, route: Route, action: Callable[[Endpoint], None], fail: Callable, origin: Endpoint,
                    origin_id: str, kind: str, *, body: bytes = b"", cursor=None, cursor_present=False, cursor_copy=0, failure_subject=None, failure_expects_callback=False) -> None:
        if route.endpoint is not None:
            action(route.endpoint)
            return
        if self.native_waiting is None and len(self.waiting) >= QUEUE_LIMIT:
            fail(ContractError("unavailable", t("{module} is starting and too many calls are waiting for it", module=route.module)))
            return
        loop = asyncio.get_running_loop()
        item = _Waiting(route.module, lambda: action(self.ready[route.module]), loop.time() + QUEUE_SECONDS, fail,
                        origin, origin_id, kind)
        item.failure_subject=failure_subject;item.failure_expects_callback=failure_expects_callback
        if self.native_promotion is not None:item.promote=lambda endpoint,row:action(endpoint,promotion=row)
        if self.native_waiting is not None:
            from .native_waiting import QueueUnavailable,WaitingBytesUnavailable
            selected=self.native_waiting.byte_budget is not None
            if selected:
                # Exact original raw body and cursor's canonical wire bytes
                # only (not object memory). No closure/payload passed to Rust.
                import orjson
                if type(body) is not bytes:
                    fail(QueueUnavailable());return
                try:item.resource_charge=(len(body),len(orjson.dumps(cursor)) if cursor_present else 0,cursor_copy)
                except Exception:
                    fail(QueueUnavailable());return
            result=self.native_waiting.append(item)
            if isinstance(result,WaitingBytesUnavailable):
                fail(result);return
            if result is None:
                fail(ContractError("unavailable", t("{module} is starting and too many calls are waiting for it", module=route.module)))
                return
            if not result:
                fail(QueueUnavailable())
                return
            # Selected queued ownership ends on native detach. The prior
            # timeout closure strongly retained removed request bodies until
            # its 30s callback; weak identity prevents that hidden retention.
            import weakref
            ref=weakref.ref(item) if selected else (lambda:item)
            def expire_native():
                pending=ref()
                if pending is None:return
                expired=self.native_waiting.expire(pending,loop.time())
                self.native_waiting.dispatch(expired,lambda pending:pending.fail(ContractError("unavailable", t("{module} did not start in time",module=route.module))))
                if not expired and any(other is pending for other in self.waiting):
                    loop.call_later(max(0.000001,pending.deadline-loop.time()),expire_native)
            loop.call_later(QUEUE_SECONDS,expire_native)
            return
        self.waiting.append(item)

        def expire():
            if item in self.waiting:
                self.waiting.remove(item)
                fail(ContractError("unavailable", t("{module} did not start in time", module=route.module)))

        loop.call_later(QUEUE_SECONDS, expire)

    def answer(self, provider: Endpoint, envelope: dict, body: bytes) -> None:
        host_id = envelope["id"]
        if self.native_registry is not None and not self.native_registry.known(provider):return
        if self.native_calls is not None:
            call=self.native_calls.reply(host_id,provider)
            if call is None:return
            try:self._finish_answer(host_id,call,envelope,body)
            except Exception:self._native_end_uncertain(call)
            return
        call = self.calls.get(host_id)
        if call is None or call.provider is not provider:
            return
        del self.calls[host_id]
        self._finish_answer(host_id,call,envelope,body)

    def _finish_answer(self,host_id,call,envelope,body):
        if envelope["t"] == "result":
            try:
                call.origin.deliver({"t": "result", "id": call.origin_id, "callId": host_id}, body)
            except ContractError as exc:
                # An answer that cannot travel to its caller (larger than a frame) reaches it as that error.
                call.origin.deliver({"t": "error", "id": call.origin_id, "callId": host_id, "err": exc.to_dict()})
                self._ended(call, None, exc.to_dict())
                return
            self._ended(call, body, None)
        else:
            call.origin.deliver({"t": "error", "id": call.origin_id, "callId": host_id, "err": envelope["err"]})
            self._ended(call, None, envelope["err"])

    def _native_failure(self,host_id,call,error):
        if call.ended:observe_fault(call);return
        try:observe_delivery(call,call.origin,{"t":"error","id":call.origin_id,"callId":host_id,"err":error.to_dict()})
        except Exception:observe_fault(call);log.warning("Native in-flight terminal delivery failed; no retry")
        finally:
            try:self._ended(call,None,error.to_dict())
            except Exception:observe_fault(call);log.warning("Native in-flight terminal callback failed; no retry")

    def _native_uncertain(self,host_id,call):
        from .native_calls import CallUnavailable
        self._native_failure(host_id,call,CallUnavailable(call.record_phase!="unsent"))

    def _native_end_uncertain(self,call):
        observe_fault(call)
        from .native_calls import CallUnavailable
        try:self._ended(call,None,CallUnavailable(call.record_phase!="unsent").to_dict())
        except Exception:observe_fault(call);log.warning("Native in-flight terminal callback failed; no retry")

    def _ended(self, call: _Call, body: bytes | None, error: dict | None) -> None:
        if self.native_calls is not None:
            if call.ended:observe_fault(call);return
            call.ended=True
        observe_status(call,error)
        try:
            if call.on_end is not None:observe_callback(call,call.on_end,body,error)
        finally:
            if self.native_recorded is not None:self.native_recorded.finish_terminal(call,error)

    def subscribe(self, origin: Endpoint, envelope: dict, body: bytes) -> None:
        origin_id = envelope["sub"]
        try:
            caller = origin.caller(envelope)
            capability = envelope["cap"]
            self.authorize(caller, capability, "sub")
            route = self.resolve(capability, caller, "sub")
        except ContractError as exc:
            origin.deliver({"t": "error", "id": envelope.get("id", origin_id), "err": exc.to_dict()})
            return
        host_id = self.next_id()
        if route.event:
            event=_Subscription(origin,origin_id,None,capability,caller,event=True,request_id=envelope.get("id",origin_id))
            if self.native_events is not None:
                from .native_events import EventUnavailable
                if not self.native_events.add(host_id,event):
                    self._native_event_failure(event,EventUnavailable(False))
                    return
                try:
                    event.acked=True
                    origin.deliver({"t":"result","id":event.request_id},b"null")
                except AggregateQueueUnavailable:
                    from .native_events import EventUnavailable
                    event.acked=False
                    retired=self.native_events.drop(host_id,event)
                    if retired is not None:self._native_event_failure(retired,EventUnavailable(False))
                except Exception:self.native_events.poison()
            else:
                self.subscriptions[host_id]=event
                self.events.setdefault(capability,set()).add(host_id)
                origin.deliver({"t":"result","id":envelope.get("id",origin_id)},b"null")
            return

        read_scope=self.native_send.read_scope(origin,caller,route,envelope,2) if self.native_send is not None else None
        def send(endpoint: Endpoint,promotion=None) -> None:
            if origin_id is None:
                return
            subscription=_Subscription(origin,origin_id,endpoint,capability,caller,request_id=envelope.get("id",origin_id))
            forwarded = {"t": "sub", "sub": host_id, "cap": capability, "from": caller}
            if "cursor" in envelope:
                forwarded["cursor"] = envelope["cursor"]
            if read_scope is not None:
                if promotion is None:self.native_send.dispatch(self.native_streams,host_id,subscription,forwarded,body,route,read_scope=read_scope)
                else:self.native_promotion.admit(self.native_streams,host_id,subscription,promotion,forward=(forwarded,body,route),read_scope=read_scope)
                return
            if (self.native_send is not None and promotion is None
                    and self.native_send.selected(origin,endpoint,caller,route)):
                self.native_send.dispatch(self.native_streams,host_id,subscription,forwarded,body,route)
                return
            if (self.native_promotion is not None and self.native_promotion.send_enabled and promotion is not None
                    and self.native_send.selected(origin,endpoint,caller,route,waiting=True)):
                self.native_promotion.admit(self.native_streams,host_id,subscription,promotion,forward=(forwarded,body,route))
                return
            if self.native_streams is not None:
                from .native_streams import StreamUnavailable
                if promotion is not None:
                    if not self.native_promotion.admit(self.native_streams,host_id,subscription,promotion):return
                elif not self._native_stream_current(endpoint) or not self.native_streams.add(host_id,subscription):
                    self._native_stream_failure(host_id,subscription,StreamUnavailable(False))
                    return
                delivered=False
                try:
                    subscription.sent=True
                    endpoint.deliver(forwarded,body);delivered=True
                    if self.subscriptions.get(host_id) is subscription:self._native_stream_ack(subscription)
                except AggregateQueueUnavailable:
                    if not delivered:subscription.sent=False
                    self._native_stream_budget_failure(host_id,subscription)
                except Exception:self.native_streams.poison()
            else:
                self.subscriptions[host_id]=subscription
                endpoint.deliver(forwarded, body)
                origin.deliver({"t": "result", "id": envelope.get("id", origin_id)}, b"null")

        failure_subject=object() if self.native_retirement is not None and self.native_retirement.lifecycle_enabled else None
        def waiting_failure(error):
            return observe_delivery(failure_subject,origin,{"t":"error","id":envelope.get("id",origin_id),"err":error.to_dict()})
        self._when_ready(route, send, waiting_failure, origin, origin_id, "sub", body=body,
            cursor=envelope.get("cursor"),cursor_present="cursor" in envelope,
            cursor_copy=len(read_scope.cursor) if read_scope is not None and read_scope.cursor is not None else 0,failure_subject=failure_subject)

    def item(self, provider: Endpoint, envelope: dict, body: bytes) -> None:
        if self.native_registry is not None and not self.native_registry.known(provider):return
        if self.native_streams is not None:
            subscription=self.native_streams.provider_frame(envelope["sub"],provider)
            if subscription is None:return
            if not self._native_stream_current(provider):
                retired=self.native_streams.drop(envelope["sub"],subscription)
                if retired is not None:self._native_stream_uncertain(envelope["sub"],retired)
                return
            try:
                self._native_stream_ack(subscription)
                if self.subscriptions.get(envelope["sub"]) is not subscription:return
                forwarded={"t":"item","sub":subscription.origin_id}
                if "cursor" in envelope:forwarded["cursor"]=envelope["cursor"]
                subscription.origin.deliver(forwarded,body)
            except AggregateQueueUnavailable:self._native_stream_budget_failure(envelope["sub"],subscription)
            except Exception:self.native_streams.poison()
            return
        subscription = self.subscriptions.get(envelope["sub"])
        if subscription is None or subscription.provider is not provider:
            return
        forwarded = {"t": "item", "sub": subscription.origin_id}
        if "cursor" in envelope:
            forwarded["cursor"] = envelope["cursor"]
        subscription.origin.deliver(forwarded, body)

    def end(self, provider: Endpoint, envelope: dict) -> None:
        if self.native_registry is not None and not self.native_registry.known(provider):return
        if self.native_streams is not None:
            subscription=self.native_streams.provider_frame(envelope["sub"],provider,end=True)
            if subscription is not None:
                if self._native_stream_current(provider):self._native_stream_end(subscription,raw_error=envelope.get("err"))
                else:self._native_stream_uncertain(envelope["sub"],subscription)
            return
        subscription = self.subscriptions.get(envelope["sub"])
        if subscription is None or subscription.provider is not provider:
            return
        del self.subscriptions[envelope["sub"]]
        subscription.origin.deliver({"t": "end", "sub": subscription.origin_id,
                                     **({"err": envelope["err"]} if envelope.get("err") else {})})

    def _native_stream_current(self,provider):
        # Exact original live route owner; no re-resolve, role or numeric PID.
        if provider is None:return False
        module=provider.module
        if module=="platform":
            host=getattr(provider,"host",None)
            return host is not None and host.router is self and host.platform is provider
        process=getattr(provider,"process",None)
        return (module is not None and self.ready.get(module) is provider and process is not None
                and process.endpoint is provider and process.supervisor.processes.get(module) is process
                and process.wanted and process.state=="ready")

    def _native_stream_ack(self,subscription):
        if subscription.acked or subscription.terminal:return
        subscription.acked=True
        try:observe_delivery(subscription,subscription.origin,{"t":"result","id":subscription.request_id},b"null")
        except AggregateQueueUnavailable:
            # Original ack was not actually queued.
            subscription.acked=False
            raise

    def _native_stream_budget_failure(self,host_id,subscription):
        from .native_streams import StreamUnavailable
        retired=self.native_streams.drop(host_id,subscription)
        if retired is not None:self._native_stream_failure(host_id,retired,StreamUnavailable(retired.sent))

    def _native_stream_cleanup(self,host_id,subscription):
        if not subscription.sent or subscription.cleanup_sent:observe_skip(subscription);return
        subscription.cleanup_sent=True
        if not self._native_stream_current(subscription.provider):observe_skip(subscription);return
        try:observe_delivery(subscription,subscription.provider,{"t":"unsub","sub":host_id})
        except Exception:observe_fault(subscription);log.warning("Native stream exact unsubscribe cleanup failed; no retry")

    def _native_stream_cancel(self,host_id,subscription):
        if subscription.terminal:observe_fault(subscription);return
        subscription.terminal=True
        self._native_stream_cleanup(host_id,subscription)

    def _native_stream_end(self,subscription,error=None,raw_error=None):
        if subscription.terminal:observe_fault(subscription);return
        try:
            self._native_stream_ack(subscription)
            if subscription.terminal:observe_fault(subscription);return
            subscription.terminal=True
            err=error.to_dict() if error is not None else raw_error
            observe_delivery(subscription,subscription.origin,{"t":"end","sub":subscription.origin_id,**({"err":err} if err else {})})
        except Exception:
            observe_fault(subscription)
            subscription.terminal=True
            log.warning("Native stream terminal delivery failed; no retry")

    def _native_stream_failure(self,host_id,subscription,error):
        if subscription.terminal:observe_fault(subscription);return
        subscription.terminal=True
        try:
            envelope={"t":"end","sub":subscription.origin_id} if subscription.acked else {"t":"error","id":subscription.request_id}
            observe_delivery(subscription,subscription.origin,{**envelope,"err":error.to_dict()})
        except Exception:observe_fault(subscription);log.warning("Native stream failure delivery failed; no retry")
        finally:self._native_stream_cleanup(host_id,subscription)

    def _native_stream_uncertain(self,host_id,subscription):
        from .native_streams import StreamUnavailable
        self._native_stream_failure(host_id,subscription,StreamUnavailable(subscription.sent))

    def _native_event_failure(self,event,error):
        if event.terminal:observe_fault(event);return
        event.terminal=True
        try:
            envelope={"t":"end","sub":event.origin_id} if event.acked else {"t":"error","id":event.request_id}
            observe_delivery(event,event.origin,{**envelope,"err":error.to_dict()})
        except Exception:observe_fault(event);log.warning("Native event terminal delivery failed; no retry")

    def _native_event_uncertain(self,host_id,event):
        from .native_events import EventUnavailable
        self._native_event_failure(event,EventUnavailable(event.acked))

    def _drop_subscription(self, host_id: str) -> None:
        existing=self.subscriptions.get(host_id)
        if self.native_events is not None and existing is not None and existing.event:
            retired=self.native_events.drop(host_id,existing)
            if retired is not None:retired.terminal=True
            return
        if self.native_streams is not None and existing is not None and not existing.event:
            retired=self.native_streams.drop(host_id,existing)
            if retired is not None:self._native_stream_cancel(host_id,retired)
            return
        subscription = self.subscriptions.pop(host_id, None)
        if subscription is None:
            return
        if subscription.event:
            self.events.get(subscription.capability, set()).discard(host_id)
        elif subscription.provider is not None:
            subscription.provider.deliver({"t": "unsub", "sub": host_id})

    def publish(self, caller: dict, capability: str, body: bytes) -> None:
        """An event: only its owner publishes it, every current subscriber gets it, nothing is kept."""
        owner = capability.split(".", 1)[0]
        if caller.get("module") != owner:
            raise ContractError("permission_denied", t("Only {owner} publishes {capability}", owner=owner, capability=capability))
        if self.native_events is not None:
            for host_id,event in self.native_events.publication(capability):
                # Preserve original set snapshot ordering. Reentrant
                # retirement must not receive an already retired event.
                if self.subscriptions.get(host_id) is event and not event.terminal:
                    try:event.origin.deliver({"t":"item","sub":event.origin_id},body)
                    except AggregateQueueUnavailable:
                        retired=self.native_events.drop(host_id,event)
                        if retired is not None:self._native_event_uncertain(host_id,retired)
                    except Exception:self.native_events.poison()
            return
        for host_id in list(self.events.get(capability, ())):
            subscription = self.subscriptions[host_id]
            subscription.origin.deliver({"t": "item", "sub": subscription.origin_id}, body)

    def end_streams(self, capability_prefix: str, error: ContractError) -> None:
        """End the platform's own streams (``platform.``) on its side, e.g. at shutdown."""
        for host_id, subscription in list(self.subscriptions.items()):
            if subscription.capability.startswith(capability_prefix):
                if self.native_events is not None and subscription.event:
                    retired=self.native_events.drop(host_id,subscription)
                    if retired is not None:self._native_event_failure(retired,error)
                elif self.native_streams is not None and not subscription.event:
                    retired=self.native_streams.drop(host_id,subscription)
                    if retired is not None:self._native_stream_end(retired,error)
                else:
                    del self.subscriptions[host_id]
                    subscription.origin.deliver({"t": "end", "sub": subscription.origin_id, "err": error.to_dict()})
