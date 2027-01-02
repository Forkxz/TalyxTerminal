"""Atomic unified native waiting→active promotion. Original route/callback/body stays Python."""
from __future__ import annotations
import asyncio,ctypes
from talyx_sdk.errors import ContractError
from talyx_sdk.i18n import t
from .native_waiting import QueueUnavailable
from .native_calls import CallUnavailable
from .native_streams import StreamUnavailable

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
        self.commits=0;self.refusals=0;self.preflight_faults=0;self.ambiguous=0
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
    def admit(self,ledger,host_id,value,row):
        q=self.queue;reg=self.registry;kind=row.kind
        if q.records.get(row.ticket) is not row:return False
        if not (value.origin is row.item.origin and value.origin_id==row.item.origin_id
                and reg.key(value.origin)==row.origin and row.kind==(1 if ledger is self.router.native_calls else 2)
                and reg.slots.get(row.item.module)==row.provider
                and self.router.ready.get(row.item.module) is value.provider):
            self._refuse(row,self._error(kind));return False
        try:
            candidate=ledger.candidate(host_id,value)
        except Exception:
            self.preflight_faults+=1;self._quarantine(ledger);return False
        if candidate is None:
            self.refusals+=1;self._refuse(row,self._error(kind));return False
        plan=0;committed=False;attempted=False;ambiguous=False
        try:
            # Freeze independent original mirrors before native preflight.
            beforeq=list(q.records.values());beforea=list(ledger.records.values())
            q._snapshot(x.ticket for x in beforeq)
            ledger._snapshot(x.ticket for x in beforea)
            now=self._now()
            expected=4 if now>=row.deadline else 3 if kind==2 and ledger.duplicate(candidate) else 2 if len(beforea)>=LIMIT else 1
            active_request=candidate.request if kind==1 else candidate.subscription
            output=(ctypes.c_uint64*5)()
            plan=self.lib.talyx_runtime_promote_prepare(self.runtime.handle,row.ticket,row.provider,row.origin,row.request,
                         kind,row.deadline,candidate.provider,candidate.ticket,active_request,now,output)
            if not plan or list(output)!=[expected,row.ticket,candidate.ticket if expected==1 else 0,kind,candidate.provider]:
                raise ValueError("native promotion preflight")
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
                    q.fail(row.item,ContractError("unavailable",t("{module} did not start in time",module=row.item.module),execution="not_started",effects="none"))
                return False
            attempted=True
            ack=self.lib.talyx_runtime_promote_commit(self.runtime.handle,plan,commit_now)
            if ack!=expected:
                self.ambiguous+=1;ambiguous=True;raise ValueError("ambiguous native promotion commit")
            committed=True;self.commits+=1
            q._snapshot(x.ticket for x in beforeq if x is not row)
            ledger._snapshot([*(x.ticket for x in beforea),*([candidate.ticket] if expected==1 else [])])
            if (len(q.records)!=len(beforeq) or any(a is not b for a,b in zip(q.records.values(),beforeq))
                    or len(ledger.records)!=len(beforea) or any(a is not b for a,b in zip(ledger.records.values(),beforea))):
                raise ValueError("promotion mirror version")
            ledger._validate()
        except Exception:
            if not attempted:self.preflight_faults+=1
            elif not committed and not ambiguous:self.ambiguous+=1
            if plan:
                try:self.lib.talyx_runtime_promote_free(self.runtime.handle,plan)
                except Exception:pass
            if not attempted:
                # Prepare is nonmutating. If its returned plan number was
                # missing/corrupt, discard only the exact unused owner
                # plan by original row/generation identity.
                try:self.lib.talyx_runtime_promote_abort(self.runtime.handle,row.ticket,row.provider,row.origin,candidate.provider,kind)
                except Exception:pass
            self._quarantine(ledger);return False
        try:
            if self.lib.talyx_runtime_promote_free(self.runtime.handle,plan)!=0:raise ValueError("promotion release")
        except Exception:
            self.ambiguous+=1;self._quarantine(ledger);return False
        # Exact two native states and original object mirrors checked before
        # any callback. No await or callback between these two mirror changes.
        del q.records[row.ticket]
        if expected==1:
            ledger.install(candidate)
            return True
        self.refusals+=1
        error=(ContractError("unavailable",t("{module} did not start in time",module=row.item.module),execution="not_started",effects="none")
               if expected==4 else self._error(kind))
        q.fail(row.item,error);return False
