"""Actual private compact exact retention comparisons, no reclamation.

Uses the exact Stage92 real cases and authentic Stage83 fixed-live pressure
oracle; extra diagnostic reads are bounded and no runtime authority changes.
"""
from __future__ import annotations
import asyncio,ctypes,json,sys,time,random
from unittest.mock import patch
from host.native_worker_fixture import NativeWorkerFixture
from kernel.native_registry import NativeRegistry,RegistryUnavailable,_LIFETIME
from kernel.native_retirement import CompletedBitmap
from live_resources import Diagnostic,churn
from live_retention import window_gap,pending_owner,unfinished_plan,promotion_plan

def bitmap_differential():
    old=set();new=CompletedBitmap()
    keys=list(range(1,_LIFETIME+1));random.Random(93).shuffle(keys)
    for i,key in enumerate(keys):
        old.add(key);new.add(key);new.add(key)
        assert len(old)==len(new) and key in new
        assert (keys[(i+1)%len(keys)] in old)==(keys[(i+1)%len(keys)] in new)
        if i%4096==0:assert list(new)==sorted(old)
    assert list(new)==sorted(old) and len(new._bits)==8193
    for bad in (0,-1,_LIFETIME+1,2**64-1,True,False,"1",None,1.0):
        assert bad not in new
        try:new.add(bad)
        except RegistryUnavailable:pass
        else:raise AssertionError("invalid identity accepted")
    assert len(new)==_LIFETIME and 1 in new and _LIFETIME in new
    print("PASS exact bitmap vs set sparse randomized members, all 65,536 keys, duplicate/invalid refusals, no deletion, backing",len(new._bits),flush=True)

class Oracle:
    def __init__(self,compact,pressure):
        self.compact=compact;self.pressure=pressure
        self.expected={}
        self.buffers={}
        self.start=time.monotonic()
        self.first=None
    def record(self,reg,endpoint,original):
        # Observe actual original object before retirement, not synthetic
        # enrollment. No extra per-key shadow during pressure measurement.
        known=reg.known(endpoint);row=reg._row(endpoint) if known else None
        result=original(reg,endpoint)
        if row is not None and not reg.poisoned:
            assert not reg.known(endpoint)
            self.expected.setdefault(reg.runtime,{})[row.key]=row.slot+1
        return result
    def verify(self,diag,label,row):
        r=diag.r;reg=r.native_registry;rt=reg.runtime;tx=r.native_retirement
        assert rt.compact_retention is self.compact
        assert isinstance(tx.completed,CompletedBitmap)==self.compact
        lib=rt.lib
        lib.talyx_runtime_retention_abi.argtypes=[];lib.talyx_runtime_retention_abi.restype=ctypes.c_uint32
        lib.talyx_runtime_retention_view.argtypes=[ctypes.c_void_p,ctypes.POINTER(ctypes.c_uint32),ctypes.c_size_t,ctypes.POINTER(ctypes.c_uint64),ctypes.c_size_t]
        lib.talyx_runtime_retention_view.restype=ctypes.c_int32
        assert lib.talyx_runtime_retention_abi()==1
        # Same 256KiB test diagnostic buffer in either mode, held only by
        # this test outside native bookkeeping. Reused for every sample.
        if rt not in self.buffers:self.buffers[rt]=(ctypes.c_uint32*(_LIFETIME+1))()
        out=self.buffers[rt];stats=(ctypes.c_uint64*4)()
        assert lib.talyx_runtime_retention_view(rt.handle,out,len(out),stats,4)==0
        mode,count,logical,allocated=stats
        assert mode==int(self.compact) and count==row["native"]["retired"] and logical==count*16
        assert allocated==(262148 if self.compact else 2**64-1)
        assert out[0]==0
        if self.pressure:
            if self.first is None:
                assert count==0
                self.first=row["native"]["high"]+1
            # Every real churn allocation since first is genuine window
            # now closed, no extra slot or live ID in these intervals.
            hi=row["native"]["high"]
            assert hi-self.first+1==count==len(tx.completed)
            for k in range(1,_LIFETIME+1):
                expected=self.first<=k<=hi
                assert out[k]==int(expected) and (k in tx.completed)==expected,(k,hi,out[k])
        else:
            expected=self.expected.get(rt,{})
            assert count==len(expected)
            seen=0
            for k in range(1,_LIFETIME+1):
                assert out[k]==expected.get(k,0),(label,k,out[k],expected.get(k,0))
                if k in tx.completed:
                    assert k in expected;seen+=1
            assert seen==len(tx.completed)
        completed=tx.completed
        print("RETENTION",label,json.dumps({"mode":"compact" if self.compact else "map","elapsed_s":time.monotonic()-self.start,
            "high":row["native"]["high"],"retired":count,"completed":len(completed),
            "equivalent_key_slot_bytes":logical,"native_index_capacity_bytes":allocated if self.compact else None,
            "python_completed_shallow_bytes":sys.getsizeof(completed),
            "python_bitmap_backing_bytes":len(completed._bits) if self.compact else None,
            "python_bitmap_backing_shallow_bytes":sys.getsizeof(completed._bits) if self.compact else None,
            "host_memory":row["host_memory"],"diagnostic_buffer_bytes":ctypes.sizeof(out)},sort_keys=True),flush=True)
        return row

async def main():
    compact="--compact" in sys.argv;pressure="--churn" in sys.argv
    oracle=Oracle(compact,pressure)
    original_init=NativeWorkerFixture.__init__;original_report=Diagnostic.report;original_retire=NativeRegistry.retire
    def configure(self,*args,**kwargs):
        assert kwargs.get("unified")
        if pressure and not kwargs.get("owned_sockets"):
            # Existing pressure oracle's final genuine fresh Host starts
            # with nonowned configuration; use identical owned fixture in
            # both comparison modes so fresh compact really is selected.
            kwargs.update(promotion=True,owned_sockets=True,direct_send=True,
                          promotion_send=True,recorded_send=True,
                          recorded_waiting=True,module_read_send=True)
        assert kwargs.get("owned_sockets")
        kwargs["compact_retention"]=compact
        original_init(self,*args,**kwargs)
    def report(self,label,**kw):
        row=original_report(self,label,**kw)
        return oracle.verify(self,label,row)
    def retire(self,endpoint):
        return oracle.record(self,endpoint,original_retire)
    with patch.object(NativeWorkerFixture,"__init__",configure),patch.object(Diagnostic,"report",report):
        if pressure:await churn()
        else:
            with patch.object(NativeRegistry,"retire",retire):
                await window_gap();await pending_owner();await unfinished_plan();await promotion_plan()
    print("PASS exact compact retention diagnostic",compact,"churn" if pressure else "original actual lifecycle",flush=True)

if __name__=="__main__":
    assert ctypes.CDLL(None).prctl(36,1,0,0,0)==0
    if "--bitmap" in sys.argv:bitmap_differential()
    else:asyncio.run(main())
