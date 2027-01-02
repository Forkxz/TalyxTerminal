"""Selected original direct authenticated module write with provisional active
call record, no FIFO bytes before original Host.record callback is attached.
"""
from dataclasses import dataclass
import ctypes
from talyx_sdk.errors import ContractError
from .native_calls import CallUnavailable
from .native_framing import NativeConnection
from .native_socket import NativeSocket,_QUEUE

_LIMIT=4096

@dataclass
class Transaction:
    row:object
    conn:object
    route:object
    body:bytes
    previous:object
    caller_obj:dict
    caller_snapshot:dict
    capability:str
    origin_id:str
    effects:tuple
    waiting:object=None
    plan:int=0
    guarded:bool=False
    record:object=None
    callback:object=None
    terminal_error:object=None
    terminal_seen:bool=False
    settled:bool=False

class NativeRecorded:
    def __init__(self,router):
        self.router=router;self.ledger=router.native_calls
        self.gate=router.native_send;self.runtime=self.gate.runtime;self.lib=self.runtime.lib
        self.host=None;self.pending=None
        if self.ledger.runtime is not self.runtime:raise ValueError("mixed recorded owner")
        lib=self.lib
        lib.talyx_recorded_send_abi.argtypes=[];lib.talyx_recorded_send_abi.restype=ctypes.c_uint32
        if lib.talyx_recorded_send_abi()!=1:raise ValueError("recorded ABI")
        lib.talyx_recorded_send_prepare.argtypes=[ctypes.c_void_p]+[ctypes.c_uint64]*4+[ctypes.c_void_p,ctypes.c_size_t,ctypes.c_void_p,ctypes.c_size_t,ctypes.POINTER(ctypes.c_uint64)]
        lib.talyx_recorded_send_prepare.restype=ctypes.c_uint64
        lib.talyx_recorded_send_commit.argtypes=[ctypes.c_void_p,ctypes.c_uint64,ctypes.POINTER(ctypes.c_uint64)]
        lib.talyx_recorded_send_commit.restype=ctypes.c_int32
        lib.talyx_recorded_send_abort.argtypes=[ctypes.c_void_p]+[ctypes.c_uint64]*5;lib.talyx_recorded_send_abort.restype=ctypes.c_int32
        lib.talyx_recorded_send_free.argtypes=[ctypes.c_void_p,ctypes.c_uint64];lib.talyx_recorded_send_free.restype=ctypes.c_int32
        self.ledger.recorded_enabled=True
        self.waiting_enabled=getattr(router.native_registry,"recorded_waiting",False)
        self.prepared=0;self.commits=0;self.refusals=0;self.ambiguous=0;self.budget_refusals=0

    def bind_host(self,host):
        if self.host is not None or host.router is not self.router:raise ValueError("recorded Host")
        self.host=host

    @staticmethod
    def selected(origin,provider,caller,route,*,waiting=False):
        from host.supervisor import ModuleEndpoint
        return (type(origin) is ModuleEndpoint and type(provider) is ModuleEndpoint
                and origin is not provider and origin.module!=provider.module
                and caller["origin"]=="module" and caller["module"]==origin.module
                and origin.process.state=="ready" and (route.endpoint is None if waiting else route.endpoint is provider)
                and "write" in route.effects and "delete" not in route.effects)

    def waiting_scope(self,origin,caller,route):
        from host.supervisor import ModuleEndpoint
        if (self.waiting_enabled and type(origin) is ModuleEndpoint and route.endpoint is None
                and origin.module!=route.module and caller.get("origin")=="module" and caller.get("module")==origin.module
                and origin.process.state=="ready" and "write" in route.effects and "delete" not in route.effects):
            # Capture the original authorized pending request before its
            # asynchronous wait, not a later mutable route/caller image.
            return (dict(caller),route.module,tuple(route.effects))
        return None

    def _current(self,t):
        call=t.row.call;origin=call.origin;provider=call.provider;reg=self.router.native_registry
        if (self.host is None or self.host.router is not self.router or (t.route.endpoint is not None if t.waiting is not None else t.route.endpoint is not provider)
                or t.route.module!=provider.module or call.caller is not t.caller_obj or call.caller!=t.caller_snapshot
                or call.capability!=t.capability or call.origin_id!=t.origin_id
                or tuple(call.effects)!=t.effects or tuple(t.route.effects)!=t.effects
                or call.caller["origin"]!="module" or call.caller["module"]!=origin.module):
            return False
        if t.waiting is not None and (t.waiting.item.origin is not origin or t.waiting.item.origin_id!=t.origin_id
                or t.waiting.item.module!=provider.module or t.waiting.origin!=t.row.origin
                or t.waiting.kind!=1 or reg.slots.get(provider.module)!=t.waiting.provider):
            return False
        for ep,key,conn in ((origin,t.row.origin,origin.framing),(provider,t.row.provider,t.conn)):
            if (not self.router._native_stream_current(ep) or ep.writer is not conn or ep.framing is not conn
                    or not isinstance(conn,NativeSocket) or conn.runtime is not self.runtime
                    or conn.handle!=self.runtime.handle or conn.registry_key!=key
                    or self.runtime.sockets.get(key) is not conn or not reg.known(ep) or reg.key(ep)!=key):
                return False
        return True

    def tracks(self,host_id):
        return self.pending is not None and self.pending.row.host_id==host_id

    def guard_record(self,host_id,caller,capability,body):
        t=self.pending
        if (t is None or t.row.host_id!=host_id or t.guarded or t.row.call.ended or t.row.call.record_phase!="unsent"
                or self.ledger.records.get(host_id) is not t.row or self.router.calls.get(host_id) is not t.row.call
                or caller is not t.caller_obj or caller!=t.caller_snapshot or capability!=t.capability or body is not t.body
                or host_id in self.host.calls.open or not self._current(t)):
            raise CallUnavailable(False)
        t.guarded=True

    def _record_matches(self,t,record):
        call=t.row.call
        return (t.guarded and type(record) is dict and record.get("callId")==t.row.host_id
                and record.get("caller") is t.caller_obj and record.get("caller")==t.caller_snapshot and record.get("capability")==t.capability
                and record.get("summary")==t.body[:300].decode("utf-8","replace")
                and type(record.get("_dispatch")) is int and type(record.get("startedAt")) is str
                and record.get("endedAt") is None and record.get("ok") is None and record.get("error") is None)

    def attached(self,host_id,call,callback,previous):
        t=self.pending;record=self.host.calls.open.get(host_id)
        if (t is None or t.row.host_id!=host_id or t.row.call is not call or call.ended or call.on_end is not callback
                or previous is not t.previous or t.record is not None or not self._record_matches(t,record)):
            raise CallUnavailable(False)
        t.record=record;t.callback=callback

    def _attached_exact(self,t):
        record=self.host.calls.open.get(t.row.host_id)
        return (record is t.record and self._record_matches(t,record)
                and t.callback is not None and t.row.call.on_end is t.callback)

    def finish_terminal(self,call,error):
        # Original callback normally closes the log. Reconcile only this
        # original exact begun record if record failed/reentered before attach.
        t=self.pending
        if t is None or t.row.call is not call:return
        if not t.terminal_seen:t.terminal_seen=True;t.terminal_error=error
        record=self.host.calls.open.get(t.row.host_id)
        if record is not None and self._record_matches(t,record) and (t.record is None or record is t.record):
            self.host.calls.end(t.row.host_id,t.terminal_error)

    @staticmethod
    def _facts(t):
        row=t.row
        return (row.ticket,row.origin,row.provider,row.request)

    def _pending_phases(self):
        return {row.ticket for row in self.ledger.records.values() if row.call.record_phase=="unsent"}

    def _abort(self,t):
        # Exact never-queued plan only; retirement may have already removed
        # the native provisional row. A hidden prepare uses id=0, full fact.
        l=self.ledger;row=t.row
        ret=self.lib.talyx_recorded_send_abort(self.runtime.handle,t.plan,*self._facts(t))
        if ret not in (0,1):raise ValueError("recorded abort refused")
        present=l.records.get(row.host_id) is row
        if present and ret!=1:raise ValueError("recorded provisional mismatch")
        if not l.poisoned:
            l._validate()
            l._snapshot([r.ticket for r in l.records.values() if r is not row],
                        provisional={r.ticket for r in l.records.values() if r is not row and r.call.record_phase=="unsent"})
        if present:del l.records[row.host_id];del l.mirror[row.host_id]
        t.plan=0
        self.runtime.budget_stage("recorded",row.provider,0)

    def _unsent(self,t,error):
        if t.settled:
            if t.terminal_seen:self.finish_terminal(t.row.call,t.terminal_error)
            return
        t.settled=True
        self.refusals+=1
        try:self._abort(t)
        except Exception:
            # Provisional prepare/abort integrity failure: prior queued work
            # can be uncertain, this candidate never attempted FIFO commit.
            self.ledger.poison()
        self.router._native_failure(t.row.host_id,t.row.call,error)
        if t.terminal_seen:self.finish_terminal(t.row.call,t.terminal_error)

    def _unknown(self,t):
        if t.settled:return
        t.settled=True
        self.ambiguous+=1;t.row.call.record_phase="attempted"
        try:t.conn.close()
        except Exception:pass
        self.ledger.poison()
        self.router._native_failure(t.row.host_id,t.row.call,CallUnavailable(True))
        if t.terminal_seen:self.finish_terminal(t.row.call,t.terminal_error)

    def cancel(self,host_id,call):
        t=self.pending
        if t is None or t.row.host_id!=host_id or t.row.call is not call:
            # No invented cancel/send for an unmatched provisional phase.
            self.ledger.poison();return
        if call.record_phase=="attempted":self._unknown(t);return
        self._unsent(t,ContractError("cancelled","Cancelled before the recorded call was queued",execution="not_started",effects="none"))

    def ambiguous_current(self,host_id,call):
        t=self.pending
        if t is not None and t.row.host_id==host_id and t.row.call is call:self._unknown(t)
        else:self.router._native_failure(host_id,call,CallUnavailable(True))

    def dispatch(self,host_id,call,envelope,body,route,*,waiting=None):
        prom=self.router.native_promotion
        def refuse():
            self.refusals+=1
            if waiting is not None:prom._refuse(waiting,CallUnavailable(False))
            else:self.router._native_failure(host_id,call,CallUnavailable(False))
        if self.pending is not None:
            # Only one bounded synchronous record callback/unsent frame.
            refuse();return
        l=self.ledger;gate=self.gate;call.record_phase="unsent";attempted=False;t=None;admitted=False
        try:
            row=l.candidate(host_id,call)
            if row is None:
                refuse();return
            t=Transaction(row,call.provider.framing,route,body,call.on_end,call.caller,dict(call.caller),
                          call.capability,call.origin_id,tuple(call.effects),waiting=waiting);self.pending=t
            if not self._current(t) or host_id in self.host.calls.open:raise CallUnavailable(False)
            before=list(l.records.values());phases=self._pending_phases()
            l._snapshot(r.ticket for r in before)
            head,encoded=t.conn.prepare_frame(envelope,body);size=8+len(head)+len(encoded)
            fifo=gate._versioned_snapshot(row.provider)
            if waiting is not None:
                # Original waiting selector atomically publishes only the exact
                # provisional active row and private frame; no actual FIFO yet.
                if not prom.admit(l,host_id,call,waiting,forward=(envelope,body,route),recorded=t):return
                admitted=True
                if (gate._versioned_snapshot(row.provider)!=fifo or
                        not prom._same(l.records.values(),[*before,row])):
                    raise ValueError("recorded waiting provisional receipt")
                self.prepared+=1
            else:
                expected=2 if len(before)>=_LIMIT else 3 if fifo[1]+size>_QUEUE or fifo[2]>=_LIMIT else 1
                budget=self.runtime.budget_state()
                if expected==1 and not self.runtime.budget_allows(budget,row.provider,size):expected=4
                out=(ctypes.c_uint64*6)()
                t.plan=self.lib.talyx_recorded_send_prepare(self.runtime.handle,*self._facts(t),
                                NativeConnection._ptr(head),len(head),NativeConnection._ptr(encoded),len(encoded),out)
                fact=[row.ticket,row.origin,row.provider,row.request]
                if not t.plan:
                    # Native explicit prequeue refusal, or wrong exact generation.
                    # Validate unchanged active/FIFO before calling it unsent.
                    l._snapshot(r.ticket for r in before)
                    if gate._versioned_snapshot(row.provider)!=fifo or (any(out) and (out[0]!=expected or expected==1 or list(out[1:])!=[*fact,fifo[9]])):
                        raise ValueError("recorded prequeue refusal mismatch")
                    if self.runtime.budget_state()!=budget:raise ValueError("recorded refusal changed budget")
                    if expected==4 and out[0]==4:self.budget_refusals+=1
                    self._unsent(t,CallUnavailable(False));return
                if expected!=1 or list(out)!=[1,*fact,fifo[9]]:
                    raise ValueError("recorded prepare acknowledgement")
                l._snapshot([*(r.ticket for r in before),row.ticket],provisional=phases|{row.ticket})
                if (gate._versioned_snapshot(row.provider)!=fifo or len(l.records)!=len(before)
                        or any(a is not b for a,b in zip(l.records.values(),before))):
                    raise ValueError("recorded prepared state")
                self.runtime.budget_stage("recorded",row.provider,size)
                l.install(row);self.prepared+=1
                admitted=True
            self.runtime.budget_stage("recorded",row.provider,size)
            # Original method, original caller/body, exact original active row.
            self.router.record(call.caller,call.capability,body,host_id)
            if call.ended or l.records.get(host_id) is not row:
                self._unsent(t,CallUnavailable(False));return
            l._validate()
            l._snapshot([*(r.ticket for r in before),row.ticket])
            if (not self._attached_exact(t) or not self._current(t) or gate._versioned_snapshot(row.provider)!=fifo
                    or len(l.records)!=len(before)+1 or any(a is not b for a,b in zip(l.records.values(),[*before,row]))):
                self._unsent(t,CallUnavailable(False));return
            # All original log association verified before actual FIFO commit.
            attempted=True;call.record_phase="attempted"
            ack=(ctypes.c_uint64*10)()
            status=self.lib.talyx_recorded_send_commit(self.runtime.handle,t.plan,ack)
            if status==-1:
                # Exact proven unchanged provisional + FIFO state, never queued.
                l._snapshot([*(r.ticket for r in before),row.ticket],provisional=phases|{row.ticket})
                if not any(ack) and gate._versioned_snapshot(row.provider)==fifo and self._current(t):
                    attempted=False;call.record_phase="unsent"
                    self._unsent(t,CallUnavailable(False));return
            wanted=[fifo[0]+size,fifo[1]+size,fifo[2]+1,1,row.ticket,row.origin,row.provider,row.request,size,fifo[9]+1]
            if status!=1 or list(ack)!=wanted:raise ValueError("recorded send commit acknowledgement")
            self.runtime.budget_stage("recorded",row.provider,0)
            l._snapshot([*(r.ticket for r in before),row.ticket])
            if self.lib.talyx_recorded_send_free(self.runtime.handle,t.plan)!=0:raise ValueError("recorded plan release")
            t.plan=0
            l._snapshot([*(r.ticket for r in before),row.ticket]);l._validate()
            if (not self._current(t) or not self._attached_exact(t) or gate._versioned_snapshot(row.provider)!=wanted
                    or call.ended or len(l.records)!=len(before)+1 or any(a is not b for a,b in zip(l.records.values(),[*before,row]))):
                raise ValueError("recorded send mirror/queue/log verification")
            call.record_phase="sent";self.commits+=1
            t.conn.pump_accepted_frame(size)
        except BaseException as exc:
            if waiting is not None and not admitted:
                # Before verified promotion, original pending failure owns
                # settlement; no fabricated active callback or auto retry.
                if prom.queue.records.get(waiting.ticket) is waiting:refuse()
                elif t is not None and l.records.get(host_id) is t.row:self._unsent(t,CallUnavailable(False))
            elif t is not None:
                if attempted:self._unknown(t)
                else:self._unsent(t,CallUnavailable(False))
            else:
                l.poison();self.router._native_failure(host_id,call,CallUnavailable(False))
            if not isinstance(exc,Exception):raise
        finally:
            if t is not None:
                if t.terminal_seen:self.finish_terminal(call,t.terminal_error)
                if self.pending is t:self.pending=None
