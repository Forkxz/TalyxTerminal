"""Atomic unified native waiting→active promotion. Original route/callback/body stays Python."""
from __future__ import annotations
import asyncio,ctypes
from talyx_sdk.errors import ContractError
from talyx_sdk.i18n import t
from .native_waiting import QueueUnavailable
from .native_calls import CallUnavailable
from .native_runtime import AggregateQueueUnavailable
from .native_streams import StreamUnavailable
from .native_framing import NativeConnection
from .native_socket import _QUEUE

LIMIT=4096
class NativePromotion:
    def __init__(self,router):
        self.router=router;self.queue=router.native_waiting;self.registry=router.native_registry
        self.runtime=self.registry.runtime;self.lib=self.runtime.lib
        if any(x.runtime is not self.runtime for x in (self.queue,router.native_calls,router.native_streams)):raise ValueError("mixed promotion owners")
        lib=self.lib
        lib.talyx_runtime_promotion_abi.argtypes=[];lib.talyx_runtime_promotion_abi.restype=ctypes.c_uint32
        if lib.talyx_runtime_promotion_abi()!=1:raise ValueError("promotion ABI")
        lib.talyx_runtime_promote_preview.argtypes=[ctypes.c_void_p,ctypes.c_uint64,ctypes.c_uint64,ctypes.POINTER(ctypes.c_uint64),ctypes.c_uint32]
        lib.talyx_runtime_promote_preview.restype=ctypes.c_int32
        lib.talyx_runtime_promote_prepare.argtypes=[ctypes.c_void_p]+[ctypes.c_uint64]*10+[ctypes.POINTER(ctypes.c_uint64)]
        lib.talyx_runtime_promote_prepare.restype=ctypes.c_uint64
        lib.talyx_runtime_promote_commit.argtypes=[ctypes.c_void_p,ctypes.c_uint64,ctypes.c_uint64]
        lib.talyx_runtime_promote_commit.restype=ctypes.c_int32
        lib.talyx_runtime_promote_free.argtypes=[ctypes.c_void_p,ctypes.c_uint64]
        lib.talyx_runtime_promote_free.restype=ctypes.c_int32
        lib.talyx_runtime_promote_abort.argtypes=[ctypes.c_void_p]+[ctypes.c_uint64]*5
        lib.talyx_runtime_promote_abort.restype=ctypes.c_int32
        self.send_enabled=getattr(self.registry,"promotion_send",False)
        if self.send_enabled:
            lib.talyx_runtime_promote_send_prepare.argtypes=[ctypes.c_void_p]+[ctypes.c_uint64]*10+[ctypes.c_void_p,ctypes.c_size_t,ctypes.c_void_p,ctypes.c_size_t,ctypes.POINTER(ctypes.c_uint64)]
            lib.talyx_runtime_promote_send_prepare.restype=ctypes.c_uint64
            lib.talyx_runtime_promote_send_commit.argtypes=[ctypes.c_void_p,ctypes.c_uint64,ctypes.c_uint64,ctypes.POINTER(ctypes.c_uint64)]
            lib.talyx_runtime_promote_send_commit.restype=ctypes.c_int32
        self.module_read_enabled=getattr(self.registry,"module_read_send",False)
        if self.module_read_enabled:
            lib.talyx_runtime_promote_read_prepare.argtypes=lib.talyx_runtime_promote_send_prepare.argtypes
            lib.talyx_runtime_promote_read_prepare.restype=ctypes.c_uint64
            lib.talyx_runtime_promote_read_commit.argtypes=lib.talyx_runtime_promote_send_commit.argtypes
            lib.talyx_runtime_promote_read_commit.restype=ctypes.c_int32
        self.module_read_commits=0
        self.budget_refusals=0
        self.recorded_enabled=getattr(self.registry,"recorded_waiting",False)
        if self.recorded_enabled:
            lib.talyx_runtime_promote_recorded_prepare.argtypes=lib.talyx_runtime_promote_send_prepare.argtypes
            lib.talyx_runtime_promote_recorded_prepare.restype=ctypes.c_uint64
            lib.talyx_runtime_promote_recorded_commit.argtypes=lib.talyx_runtime_promote_send_commit.argtypes
            lib.talyx_runtime_promote_recorded_commit.restype=ctypes.c_int32
        self.recorded_commits=0;self.recorded_refusals=0
        self.commits=0;self.refusals=0;self.preflight_faults=0;self.ambiguous=0
        self.send_commits=0;self.send_refusals=0;self.send_ambiguous=0
    @staticmethod
    def _now():return int(asyncio.get_running_loop().time()*1e9)
    def _refuse(self,row,error):
        # Exact selected unsent removal; never a body dispatch fallback.
        if self.queue.remove_exact(row):self.queue.fail(row.item,error)
    @staticmethod
    def _error(kind):return CallUnavailable(False) if kind==1 else StreamUnavailable(False)
    def dispatch(self,module,endpoint):
        q=self.queue;reg=self.registry
        if q.poisoned:return
        slot=reg.slots.get(module)
        if slot is None:return # no waits ever admitted
        # Original ready callback is nonreentrant for this exact slot.
        # Already queued rows stay native-owned, so independent cancellation
        # and endpoints may retire them before their turn.
        if slot in q.promotion_slots:return
        try:
            key=reg.admit(endpoint,provider=True)
            rows=[x for x in q.records.values() if x.item.module==module]
            if any(x.provider!=slot for x in rows):raise ValueError("waiting slot")
            q._snapshot(q.records)
            out=(ctypes.c_uint64*1000)()
            n=self.lib.talyx_runtime_promote_preview(self.runtime.handle,slot,key,out,1000)
            if n!=len(rows) or list(out[:n])!=[x.ticket for x in rows]:raise ValueError("native FIFO preview")
        except Exception:
            self.preflight_faults+=1;q.poison();return
        q.promotion_slots.add(slot)
        try:
            for row in rows:
                if q.records.get(row.ticket) is not row:continue # already cancelled, timed out or retired
                if self.router.ready.get(module) is not endpoint or not reg.known(endpoint):
                    self._refuse(row,QueueUnavailable());continue
                try:row.item.promote(endpoint,row)
                except BaseException:
                    # If still waiting, no dispatch; committed target uses
                    # original send's existing terminal safeguards.
                    self._refuse(row,QueueUnavailable())
                    # Earlier detached rows remain in queue if still live;
                    # drain the original ready batch without replay.
                    for pending in rows:
                        if q.records.get(pending.ticket) is pending:self._refuse(pending,QueueUnavailable())
                    raise
                if q.records.get(row.ticket) is row:self._refuse(row,QueueUnavailable())
        finally:q.promotion_slots.discard(slot)
    def _quarantine(self,ledger):
        # No callbacks until both implicated mirrors have been detached.
        waiting=self.queue.detach_poison();active=ledger.detach_poison()
        self.queue.deliver_poison(waiting);ledger.deliver_poison(active)
    def _quarantine_send(self,ledger,host_id,value,row,conn):
        self.send_ambiguous+=1
        # No more pump and no selector callbacks on the exact old socket.
        try:conn.close()
        except Exception:pass
        if row.kind==2:value.sent=True
        waiting=self.queue.detach_poison();active=ledger.detach_poison()
        # Current candidate may be accepted: never run its original unsent
        # failure callback. Other pending rows remain provably unsent.
        self.queue.deliver_poison(x for x in waiting if x is not row)
        ledger.deliver_poison(active)
        self.router.native_send._failure(row.kind,host_id,value,True)
    @staticmethod
    def _same(rows,before):
        return len(rows)==len(before) and all(a is b for a,b in zip(rows,before))
    def admit(self,ledger,host_id,value,row,*,forward=None,recorded=None,read_scope=None):
        q=self.queue;reg=self.registry;kind=row.kind
        if q.records.get(row.ticket) is not row:return False
        if not (value.origin is row.item.origin and value.origin_id==row.item.origin_id
                and reg.key(value.origin)==row.origin and row.kind==(1 if ledger is self.router.native_calls else 2)
                and reg.slots.get(row.item.module)==row.provider
                and self.router.ready.get(row.item.module) is value.provider):
            self._refuse(row,self._error(kind));return False
        gate=self.router.native_send if forward is not None else None
        conn=value.provider.framing if gate is not None else None
        def current():
            if recorded is not None:
                return (self.recorded_enabled and recorded.waiting is row and recorded.row.call is value
                        and self.router.native_recorded.pending is recorded and self.router.native_recorded._current(recorded))
            return gate._current(value,conn,route,waiting=True,read_scope=read_scope)
        if gate is not None:
            envelope,body,route=forward
            if not self.send_enabled or not current() or not gate._read_frame(read_scope,envelope):
                self.send_refusals+=1;self._refuse(row,self._error(kind));return False
            try:head,body=conn.prepare_frame(envelope,body)
            except Exception:
                self.send_refusals+=1;self._refuse(row,self._error(kind));return False
        try:
            candidate=recorded.row if recorded is not None else ledger.candidate(host_id,value)
        except Exception:
            self.preflight_faults+=1;self._quarantine(ledger);return False
        if candidate is None:
            self.refusals+=1;self._refuse(row,self._error(kind));return False
        plan=0;committed=False;attempted=False;ambiguous=False
        saved_fail=None;detached=False
        def quarantine_recorded():
            # Initial promotion only stores a private frame, never FIFO bytes.
            # Undo exact provisional plan and independently reconcile exact
            # waiting inventory. No fallback dispatch or retry.
            try:
                self.router.native_recorded._abort(recorded)
                if q.poisoned or ledger.poisoned:raise ValueError("recorded waiting domain")
                actual=q._invoke(5)
                if actual==list(q.records):
                    if q.records.get(row.ticket) is row:self._refuse(row,CallUnavailable(False))
                    elif detached:self.router._native_failure(host_id,value,CallUnavailable(False))
                    return
                if (q.records.get(row.ticket) is row and
                    actual==[x for x in q.records if x!=row.ticket]):
                    del q.records[row.ticket]
                    q._snapshot(q.records)
                    q.fail(row.item,CallUnavailable(False));return
                raise ValueError("recorded waiting reconciliation")
            except Exception:
                pending=q.records.get(row.ticket) is row
                self._quarantine(ledger)
                if not pending:self.router._native_failure(host_id,value,CallUnavailable(False))

        def restore_fail():
            if saved_fail is not None:row.item.fail=saved_fail
        def attempted_fail(error):
            # No actual ordinary callback occurs during the native invocation;
            # a reentrant fault must not label this current candidate unsent.
            try:conn.close()
            except Exception:pass
            gate._failure(kind,host_id,value,True)
        try:
            # Freeze independent original mirrors before native preflight.
            beforeq=list(q.records.values());beforea=list(ledger.records.values())
            q._snapshot(x.ticket for x in beforeq)
            ledger._snapshot(x.ticket for x in beforea)
            now=self._now()
            expected=4 if now>=row.deadline else 3 if kind==2 and ledger.duplicate(candidate) else 2 if len(beforea)>=LIMIT else 1
            active_request=candidate.request if kind==1 else candidate.subscription
            args=(self.runtime.handle,row.ticket,row.provider,row.origin,row.request,
                  kind,row.deadline,candidate.provider,candidate.ticket,active_request,now)
            if gate is None:
                output=(ctypes.c_uint64*5)()
                plan=self.lib.talyx_runtime_promote_prepare(*args,output)
            else:
                beforefifo=gate._versioned_snapshot(candidate.provider)
                size=8+len(head)+len(body)
                if expected==1 and (beforefifo[1]+size>_QUEUE or beforefifo[2]>=LIMIT):expected=5
                budget=self.runtime.budget_state()
                if expected==1 and not self.runtime.budget_allows(budget,candidate.provider,size):expected=6
                output=(ctypes.c_uint64*6)()
                plan=(self.lib.talyx_runtime_promote_recorded_prepare if recorded is not None else self.lib.talyx_runtime_promote_read_prepare if read_scope is not None else self.lib.talyx_runtime_promote_send_prepare)(*args,NativeConnection._ptr(head),len(head),NativeConnection._ptr(body),len(body),output)
            expect=[expected,row.ticket,candidate.ticket if expected==1 else 0,kind,candidate.provider]
            if gate is not None:expect.append(beforefifo[9])
            if not plan or list(output)!=expect:
                raise ValueError("native promotion preflight")
            if gate is not None:
                self.runtime.budget_stage("promotion",candidate.provider,size if expected==1 else 0)
                # A real synchronous cancellation/reentry during the preflight
                # may retire this or a later ticket, or change the FIFO. Free
                # exact unused plan, validate live mirrors and refuse current
                # only if still pending. No stale-plan send or replay.
                currentfifo=gate._versioned_snapshot(candidate.provider)
                if (not self._same(q.records.values(),beforeq) or not self._same(ledger.records.values(),beforea)
                        or currentfifo!=beforefifo or not current()):
                    if self.lib.talyx_runtime_promote_free(self.runtime.handle,plan)!=0:raise ValueError("stale prepare release")
                    plan=0
                    q._snapshot(q.records)
                    ledger._snapshot(x.ticket for x in ledger.records.values());ledger._validate()
                    self.send_refusals+=1
                    self._refuse(row,self._error(kind));return False
            # Fresh monotonic check also at actual commit; never dispatch
            # expired or wrong-generation request if it crossed the barrier.
            commit_clock=asyncio.get_running_loop().time()
            commit_now=int(commit_clock*1e9)
            if expected!=4 and commit_now>=row.deadline:
                # Expiry crossed after read-only prepare, before native
                # commit. Abandon exact never-used plan; use existing
                # native expiry selector, no active admission.
                if self.lib.talyx_runtime_promote_free(self.runtime.handle,plan)!=0:raise ValueError("promotion expiry release")
                plan=0
                expired=q.expire(row.item,commit_clock)
                if expired:
                    self.refusals+=1
                    if gate is not None:self.send_refusals+=1
                    q.fail(row.item,ContractError("unavailable",t("{module} did not start in time",module=row.item.module),execution="not_started",effects="none"))
                return False
            attempted=True
            if gate is None:ack=self.lib.talyx_runtime_promote_commit(self.runtime.handle,plan,commit_now)
            else:
                if recorded is None:saved_fail=row.item.fail;row.item.fail=attempted_fail
                out=(ctypes.c_uint64*10)()
                if recorded is not None:
                    recorded.plan=plan
                    ack=self.lib.talyx_runtime_promote_recorded_commit(self.runtime.handle,plan,commit_now,out)
                else:ack=(self.lib.talyx_runtime_promote_read_commit if read_scope is not None else self.lib.talyx_runtime_promote_send_commit)(self.runtime.handle,plan,commit_now,out)
            if ack!=expected:
                self.ambiguous+=1;ambiguous=True;raise ValueError("ambiguous native promotion commit")
            committed=True;self.commits+=1
            if gate is not None:
                self.runtime.budget_stage("promotion",candidate.provider,0)
                if recorded is not None:self.runtime.budget_stage("recorded",candidate.provider,size if expected==1 else 0)
                if self.runtime.budget is not None and expected==6:self.budget_refusals+=1
            q._snapshot(x.ticket for x in beforeq if x is not row)
            ledger._snapshot([*(x.ticket for x in beforea),*([candidate.ticket] if expected==1 else [])],
                             **({"provisional":{x.ticket for x in beforea if x.call.record_phase=="unsent"}|
                                 ({candidate.ticket} if expected==1 else set())} if recorded is not None else {}))
            if (len(q.records)!=len(beforeq) or any(a is not b for a,b in zip(q.records.values(),beforeq))
                    or len(ledger.records)!=len(beforea) or any(a is not b for a,b in zip(ledger.records.values(),beforea))):
                raise ValueError("promotion mirror version")
            ledger._validate()
            if gate is not None:
                fact=[kind,candidate.ticket,candidate.origin,candidate.provider,active_request]
                expectedfifo=([beforefifo[0]+size,beforefifo[1]+size,beforefifo[2]+1,*fact,size,beforefifo[9]+1]
                              if expected==1 and recorded is None else beforefifo)
                if (list(out)!=expectedfifo or gate._versioned_snapshot(candidate.provider)!=expectedfifo
                        or not current()):
                    raise ValueError("promotion send queue acknowledgement")
        except BaseException as exc:
            if gate is None and not isinstance(exc,Exception):raise
            if not attempted:self.preflight_faults+=1
            elif (gate is not None or not committed) and not ambiguous:self.ambiguous+=1
            if plan:
                try:self.lib.talyx_runtime_promote_free(self.runtime.handle,plan)
                except Exception:pass
            if not attempted:
                # Prepare is nonmutating. If its returned plan number was
                # missing/corrupt, discard only the exact unused owner
                # plan by original row/generation identity.
                try:self.lib.talyx_runtime_promote_abort(self.runtime.handle,row.ticket,row.provider,row.origin,candidate.provider,kind)
                except Exception:pass
            restore_fail()
            if recorded is not None:quarantine_recorded()
            elif gate is not None and attempted:self._quarantine_send(ledger,host_id,value,row,conn)
            else:self._quarantine(ledger)
            if not isinstance(exc,Exception):raise
            return False
        try:
            if self.lib.talyx_runtime_promote_free(self.runtime.handle,plan)!=0:raise ValueError("promotion release")
            if gate is not None:
                # No callback should run during release either. Revalidate all
                # three native states and original mirrors before pump/install.
                q._snapshot(x.ticket for x in beforeq if x is not row)
                ledger._snapshot([*(x.ticket for x in beforea),*([candidate.ticket] if expected==1 else [])],
                             **({"provisional":{x.ticket for x in beforea if x.call.record_phase=="unsent"}|
                                 ({candidate.ticket} if expected==1 else set())} if recorded is not None else {}))
                if (not self._same(q.records.values(),beforeq) or not self._same(ledger.records.values(),beforea)
                        or gate._versioned_snapshot(candidate.provider)!=expectedfifo
                        or not current()):
                    raise ValueError("promotion release state changed")
                ledger._validate()
        except BaseException as exc:
            if gate is None and not isinstance(exc,Exception):raise
            self.ambiguous+=1;restore_fail()
            if recorded is not None:quarantine_recorded()
            elif gate is not None:self._quarantine_send(ledger,host_id,value,row,conn)
            else:self._quarantine(ledger)
            if not isinstance(exc,Exception):raise
            return False
        restore_fail()
        # Exact full native states and original object mirrors checked before
        # callbacks. Selected admitted frames must remain fenced even if
        # installing the original Python mirror itself fails.
        if gate is not None and expected==1:
            try:
                del q.records[row.ticket];detached=True
                ledger.install(candidate)
                if recorded is not None:
                    self.recorded_commits+=1
                    return True # Only the Stage80 original record callback may enqueue.
                if kind==2:value.sent=True
                self.send_commits+=1
                if read_scope is not None:self.module_read_commits+=1
                conn.pump_accepted_frame(size)
                if kind==2 and self.router.subscriptions.get(host_id) is value:
                    try:self.router._native_stream_ack(value)
                    except AggregateQueueUnavailable:self.router._native_stream_budget_failure(host_id,value)
            except BaseException as exc:
                self.ambiguous+=1
                if recorded is not None:quarantine_recorded()
                else:self._quarantine_send(ledger,host_id,value,row,conn)
                if not isinstance(exc,Exception):raise
                return False
            return True
        del q.records[row.ticket]
        if expected==1:
            ledger.install(candidate)
            return True
        self.refusals+=1
        if recorded is not None:self.recorded_refusals+=1
        elif gate is not None:self.send_refusals+=1
        error=(ContractError("unavailable",t("{module} did not start in time",module=row.item.module),execution="not_started",effects="none")
               if expected==4 else self._error(kind))
        q.fail(row.item,error);return False
