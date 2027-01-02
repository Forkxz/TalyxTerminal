"""One bounded, callback-free native multi-ledger retirement transaction."""
from __future__ import annotations
import ctypes
from dataclasses import dataclass, field
from .native_registry import UNKNOWN,_LIFETIME,RegistryUnavailable

W=1000;L=4096
class Output(ctypes.Structure):
    _fields_=[("counts",ctypes.c_uint32*5),("waiting_origin",ctypes.c_uint64*W),
              ("waiting_provider",ctypes.c_uint64*W),("calls",ctypes.c_uint64*L),
              ("streams",ctypes.c_uint64*L),("events",ctypes.c_uint64*L)]
@dataclass
class Retired:
    waiting:list=field(default_factory=list)
    calls:list=field(default_factory=list)
    streams:list=field(default_factory=list)
    events:list=field(default_factory=list)
    poison:dict=field(default_factory=dict)
    slot:int=0
    waiting_origin:int=0
    lifecycle_key:int=0
    lifecycle_plan:int=0

class CompletedBitmap:
    """Exact lifetime-only set of original numeric completed keys, no reclaim."""
    __slots__=("_bits","_count")
    def __init__(self):
        self._bits=bytearray((_LIFETIME+8)//8);self._count=0
    def __contains__(self,key):
        return (type(key) is int and 0<key<=_LIFETIME
                and bool(self._bits[key>>3]&(1<<(key&7))))
    def add(self,key):
        if type(key) is not int or not 0<key<=_LIFETIME:raise RegistryUnavailable()
        bit=1<<(key&7);i=key>>3
        if not self._bits[i]&bit:
            self._bits[i]|=bit;self._count+=1
    def __len__(self):return self._count
    def __iter__(self):
        # Private diagnostic only, ascending exact members.
        return (k for k in range(1,_LIFETIME+1) if k in self)

class NativeRetirement:
    def __init__(self,router):
        self.router=router;self.registry=router.native_registry;self.lib=self.registry.lib
        self.ledgers=(router.native_waiting,router.native_calls,router.native_streams,router.native_events)
        self.runtime=self.registry.runtime
        lib=self.lib
        lib.talyx_retire_abi.argtypes=[];lib.talyx_retire_abi.restype=ctypes.c_uint32
        if lib.talyx_retire_abi()!=1:raise ValueError("native retirement ABI")
        lib.talyx_retire_prepare.argtypes=[ctypes.c_void_p,ctypes.c_uint64,ctypes.c_uint64,ctypes.c_uint32]+[ctypes.c_void_p]*4+[ctypes.POINTER(Output)]
        lib.talyx_retire_prepare.restype=ctypes.c_void_p
        lib.talyx_retire_commit.argtypes=[ctypes.c_void_p,ctypes.c_uint64,ctypes.c_uint64,ctypes.c_uint32];lib.talyx_retire_commit.restype=ctypes.c_int32
        lib.talyx_retire_free.argtypes=[ctypes.c_void_p];lib.talyx_retire_free.restype=None
        self.prepare_name="talyx_retire_prepare"
        self.commit_name="talyx_retire_commit"
        if self.runtime is not None:
            if any(x.runtime is not self.runtime for x in self.ledgers):raise ValueError("mixed native runtimes")
            self.prepare_name="talyx_runtime_retire_prepare"
            self.commit_name="talyx_runtime_retire_commit"
            lib.talyx_runtime_retire_prepare.argtypes=[ctypes.c_void_p,ctypes.c_uint64,ctypes.c_uint64,ctypes.c_uint32,ctypes.POINTER(Output)]
            lib.talyx_runtime_retire_prepare.restype=ctypes.c_uint64
            lib.talyx_runtime_retire_commit.argtypes=[ctypes.c_void_p,ctypes.c_uint64,ctypes.c_uint64,ctypes.c_uint64,ctypes.c_uint32]
            lib.talyx_runtime_retire_commit.restype=ctypes.c_int32
            lib.talyx_runtime_retire_free.argtypes=[ctypes.c_void_p,ctypes.c_uint64];lib.talyx_runtime_retire_free.restype=ctypes.c_int32
        self.receipt_enabled=self.runtime is not None and self.runtime.retirement_receipt
        self.lifecycle_enabled=self.runtime is not None and self.runtime.retirement_lifecycle
        self.receipt_confirmed=0;self.receipt_faults=0
        if self.receipt_enabled:
            lib.talyx_runtime_retirement_confirm.argtypes=[ctypes.c_void_p,ctypes.c_uint64,ctypes.c_uint64,ctypes.c_uint64,ctypes.c_uint32]
            lib.talyx_runtime_retirement_confirm.restype=ctypes.c_int32
            lib.talyx_runtime_retirement_receipt_view.argtypes=[ctypes.c_void_p,ctypes.c_uint64,ctypes.POINTER(ctypes.c_uint64),ctypes.c_size_t]
            lib.talyx_runtime_retirement_receipt_view.restype=ctypes.c_int32
            lib.talyx_runtime_retirement_abandon.argtypes=[ctypes.c_void_p,ctypes.c_uint64,ctypes.c_uint64]
            lib.talyx_runtime_retirement_abandon.restype=ctypes.c_int32
        self.completed=CompletedBitmap() if self.runtime is not None and self.runtime.compact_retention else set()
        self.commits=0;self.prepares=0;self.preflight_faults=0;self.ambiguous=0;self.uncoordinated=0
    def _expected(self,i,ledger,endpoint,slot):
        reg=self.registry
        ledger._thread()
        if i==0:
            if ledger.busy:raise ValueError("waiting callback reentrancy")
            rows=list(ledger.records.values())
            if any(x.origin!=reg.key(x.item.origin) or x.provider!=reg.slots.get(x.item.module) for x in rows):raise ValueError("waiting generation")
            origin=[x for x in rows if x.item.origin is endpoint]
            stopped=[x for x in rows if x.item.origin is not endpoint and slot and x.provider==slot]
            selections=(origin,stopped)
        elif i in (1,2):
            ledger._validate();rows=list(ledger.records.values())
            get=(lambda x:x.call) if i==1 else (lambda x:x.stream)
            if any(x.origin!=reg.key(get(x).origin) or x.provider!=reg.key(get(x).provider) for x in rows):raise ValueError("active generation")
            selections=[(x,1 if get(x).provider is endpoint else 0) for x in rows if get(x).provider is endpoint or get(x).origin is endpoint]
        else:
            ledger._validate();rows=list(ledger.records.values())
            if any(x.origin!=reg.key(x.event.origin) for x in rows):raise ValueError("event generation")
            selections=[x for x in rows if x.event.origin is endpoint]
        ledger._snapshot(x.ticket for x in rows)
        return rows,selections
    @staticmethod
    def _values(i,selection):
        if i==0:return [[x.ticket for x in group] for group in selection]
        if i in (1,2):return [[x.ticket*2+role for x,role in selection]]
        return [[x.ticket for x in selection]]
    @staticmethod
    def _chosen(i,selection):
        if i==0:return [x for group in selection for x in group]
        if i in (1,2):return [x for x,_ in selection]
        return selection
    def _detach(self,i,ledger,selection,result):
        # Exact mirror validated before native prepare and after commit, no
        # callbacks/awaits between. Remove all admitted rows before delivery.
        chosen=self._chosen(i,selection)
        for x in chosen:
            if i==0:del ledger.records[x.ticket]
            else:
                del ledger.records[x.host_id];del ledger.mirror[x.host_id]
                if i==3:
                    group=ledger.index[x.event.capability];group.remove(x.host_id)
                    if not group:del ledger.index[x.event.capability]
        if i==0:
            result.waiting_origin=len(selection[0]);result.waiting=[x.item for x in selection[1]]
        elif i==1:result.calls=[(x.host_id,x.call,role) for x,role in selection]
        elif i==2:result.streams=[(x.host_id,x.stream,role) for x,role in selection]
        else:
            result.events=[x.event for x in selection]
            for event in result.events:event.terminal=True
    def prepare(self,endpoint,stopped_module=None):
        reg=self.registry;key=reg.key(endpoint)
        if key in self.completed:return Retired()
        if key==UNKNOWN:return Retired()
        if reg.poisoned:self.uncoordinated+=1;return None
        row=reg._row(endpoint)
        if stopped_module is not None and (row.slot!=reg.slots.get(stopped_module) or reg.current.get(row.slot) is not endpoint):
            # Never drain a new generation's queued module requests.
            stopped_module=None
        slot=row.slot if stopped_module is not None else 0
        reg.retire(endpoint)
        if reg.poisoned:self.uncoordinated+=1;return None
        self.completed.add(key)
        result=Retired(slot=slot)
        if slot:reg.closing_slots.add(slot)
        expected={};failed=set();mask=0
        for i,ledger in enumerate(self.ledgers):
            if ledger.poisoned or not ledger.handle:continue
            try:expected[i]=self._expected(i,ledger,endpoint,slot);mask|=1<<i
            except Exception:failed.add(i)
        plan=None;committed=0
        if mask:
            try:
                out=Output()
                self.prepares+=1
                if self.runtime is not None:
                    self.runtime._owner()
                    plan=getattr(self.lib,self.prepare_name)(self.runtime.handle,key,slot,mask,ctypes.byref(out))
                else:
                    handles=[x.handle if mask&(1<<i) else None for i,x in enumerate(self.ledgers)]
                    plan=getattr(self.lib,self.prepare_name)(reg.handle,key,slot,mask,*handles,ctypes.byref(out))
                if not plan:raise ValueError("native preflight")
                values=((out.waiting_origin,out.waiting_provider),(out.calls,),(out.streams,),(out.events,))
                offsets=((0,1),(2,),(3,),(4,))
                if any(out.counts[idx] for i,indexes in enumerate(offsets) if not mask&(1<<i) for idx in indexes):raise ValueError('excluded domain output')
                selected=mask
                for i,(_,selection) in expected.items():
                    wanted=self._values(i,selection)
                    if any(out.counts[idx]!=len(items) or list(arr[:out.counts[idx]])!=items for idx,arr,items in zip(offsets[i],values[i],wanted)):
                        failed.add(i);selected&=~(1<<i);self.preflight_faults+=1
                if selected:
                    # One attempt. A malformed result can mean committed.
                    try:
                        ack=(getattr(self.lib,self.commit_name)(self.runtime.handle,plan,key,slot,selected) if self.runtime is not None
                             else getattr(self.lib,self.commit_name)(plan,key,slot,selected))
                        if ack!=selected:raise ValueError("ambiguous native commit")
                        committed=selected;self.commits+=1
                    except Exception:
                        self.ambiguous+=1;failed.update(i for i in expected if selected&(1<<i))
                # Unselected domains intentionally remain unchanged in native;
                # their exact existing callbacks are failed closed below.
            except Exception:
                self.preflight_faults+=1;failed.update(expected)
            finally:
                if plan:
                    if self.runtime is not None:
                        try:released=self.lib.talyx_runtime_retire_free(self.runtime.handle,plan)
                        except Exception:released=-1
                        if released!=0:
                            # A mismatched plan cannot be retried or reused.
                            # Exact owner still frees it on final shutdown.
                            self.preflight_faults+=1
                            failed.update(expected);committed=0
                    else:self.lib.talyx_retire_free(plan)
        # Check all postconditions before removing any Python mirror.
        valid=[]
        for i,(rows,selection) in expected.items():
            if not committed&(1<<i) or i in failed:continue
            ledger=self.ledgers[i]
            try:
                current=list(ledger.records.values())
                if len(current)!=len(rows) or any(a is not b for a,b in zip(current,rows)):raise ValueError('mirror version')
                if i:ledger._validate()
                ids={x.ticket for x in self._chosen(i,selection)}
                ledger._snapshot(x.ticket for x in rows if x.ticket not in ids)
                valid.append(i)
            except Exception:failed.add(i)
        if self.receipt_enabled and mask==15 and committed==15 and len(valid)==4 and not failed:
            # Exact Host observations only: full prior commit/free ACKs and
            # every original post-mirror check. No callback or socket terminal
            # claim. Lost/malformed confirmation quarantines without replay.
            try:
                if self.lib.talyx_runtime_retirement_confirm(self.runtime.handle,plan,key,slot,15)!=0:
                    raise ValueError("retirement mirror receipt")
                raw=(ctypes.c_uint64*8)()
                if self.lib.talyx_runtime_retirement_receipt_view(self.runtime.handle,key,raw,8)!=0:
                    raise ValueError("retirement receipt view")
                phase,p,scope,prepared,applied,latest,actual_slot,_storage=raw
                if (phase,p,scope,prepared,applied,actual_slot)!=(7,plan,slot,15,15,row.slot):
                    raise ValueError("retirement receipt identity")
                if row.slot:
                    current=reg.current.get(row.slot)
                    if not key<=latest<=reg.high or (slot and (latest!=key or current is not None)) or (current is not None and latest!=reg.key(current)):
                        raise ValueError("retirement receipt generation")
                elif latest!=0:raise ValueError("retirement window receipt")
                self.receipt_confirmed+=1
                if self.runtime.retirement_lifecycle:result.lifecycle_key=key;result.lifecycle_plan=plan
            except Exception:
                self.receipt_faults+=1;failed.update(valid);valid=[]
        if self.receipt_enabled and (failed or (mask and not committed)):
            # If a real prepare was hidden by a lost/forged response, block
            # even its exact plan ID. This never frees or retries a plan and
            # cannot affect another endpoint's actual outstanding plan.
            try:self.lib.talyx_runtime_retirement_abandon(self.runtime.handle,key,slot)
            except Exception:pass
        for i in valid:self._detach(i,self.ledgers[i],expected[i][1],result)
        # Quarantine only implicated domains, before growing any callback stack.
        for i in sorted(failed):result.poison[i]=self.ledgers[i].detach_poison()
        return result
    def delivery_begin(self,result):
        if not result.lifecycle_plan or result.poison:return None
        try:
            from .retirement_evidence import RetirementDelivery
            return RetirementDelivery(self.runtime,result)
        except Exception:
            self.runtime.lifecycle_fault(result.lifecycle_key,result.lifecycle_plan)
            return None

    def deliver_poison(self,result,index):
        if index in result.poison:self.ledgers[index].deliver_poison(result.poison[index])
    def finish(self,result):
        if result.slot:self.registry.closing_slots.discard(result.slot)
