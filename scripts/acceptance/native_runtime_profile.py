"""CPU-thread attribution for the exact Stage85 authenticated SDK workload.

Only imported by --profile in the disposable benchmark. Profile actions
are added to private copied test SDK modules and have no production
route/manifest counterpart. No body/caller/token values are observed.
"""
from __future__ import annotations
import cProfile, ctypes, pstats, time
from pathlib import Path

def stats(profile):
    out=[]
    for (file,line,name),(pc,nc,tt,ct,callers) in pstats.Stats(profile).stats.items():
        # Preserve relevant source component and function, not arbitrary path.
        parts=Path(file).parts
        label="/".join(parts[-3:]) if len(parts)>2 else file
        out.append({"file":label,"line":line,"function":name,"primitive":pc,"calls":nc,"self_cpu_s":tt,"cumulative_cpu_s":ct})
    return sorted(out,key=lambda row:row["self_cpu_s"],reverse=True)

WORKER_SOURCE = '''
# Private synthetic benchmark only. Profile lifecycle is explicit and never
# registered by original production modules. No payloads/credentials sampled.
import cProfile
import time
from scripts.acceptance.native_runtime_profile import stats as _profile_stats
_profile = None
@module.action(effects=["read"])
async def fixture_profile_start(input:Empty,call:Call)->Empty:
    """Begin CPU-thread profiler on this copied disposable original SDK."""
    global _profile
    if _profile is not None: raise RuntimeError("already profiling")
    _profile=cProfile.Profile(timer=time.thread_time)
    _profile.enable()
    return {}
@module.action(effects=["read"])
async def fixture_profile_stop(input:Empty,call:Call)->dict[str,Any]:
    """End private profile and return only CPU function counts/time."""
    global _profile
    if _profile is None: raise RuntimeError("not profiling")
    _profile.disable()
    result={"rows":_profile_stats(_profile)}
    _profile=None
    return result
'''

def prepare(fixture):
    from tests.platform.harness import write_contract
    # NativeWorkerFixture owns this exact fresh private root; no reuse.
    assert fixture._root_valid() and not fixture._bound
    for name in ("echo","consumer"):
        path=fixture.official/name/"backend/entry.py"
        assert path.resolve().is_relative_to(fixture.official)
        path.write_text(path.read_text()+WORKER_SOURCE)
        write_contract(fixture.official/name)

class Session:
    def __init__(self,router,measure_ffi=False):
        self.profile=cProfile.Profile(timer=time.thread_time)
        self.router=router
        self.measure_ffi=measure_ffi
        self.native_wrappers={}
        self.ffi={}
    async def start(self,w):
        # Profile original workers in the same actual authenticated modules.
        # Start/stop commands not inside the measured 300-page interval.
        for name in ("echo","consumer"):
            assert await w.call(f"{name}.fixture_profile_start",{})=={}
        if self.measure_ffi and self.router.native_registry is not None:
            lib=self.router.native_registry.runtime.lib
            for name,func in list(vars(lib).items()):
                if not name.startswith("talyx_") or not isinstance(func,ctypes._CFuncPtr):continue
                record=[0,0]
                self.ffi[name]=record
                def wrapped(*args, _f=func,_r=record):
                    stamp=time.thread_time_ns()
                    try:return _f(*args)
                    finally:
                        _r[0]+=1;_r[1]+=time.thread_time_ns()-stamp
                # Only this known selected fixture's already-bound library
                # calls, no args/body inspection, original scalar return.
                self.native_wrappers[name]=func
                setattr(lib,name,wrapped)
        self.profile.enable()
    def end_host(self):
        self.profile.disable()
        if self.router.native_registry is not None:
            lib=self.router.native_registry.runtime.lib
            for name,func in self.native_wrappers.items():setattr(lib,name,func)
        self.native_wrappers.clear()
    async def stop(self,w):
        self.end_host()
        workers={}
        for name in ("echo","consumer"):
            result=await w.call(f"{name}.fixture_profile_stop",{})
            assert isinstance(result["rows"],list)
            workers[name]=result["rows"]
        return {"host":stats(self.profile),"workers":workers,
                "ffi":{name:{"calls":rec[0],"cpu_s":rec[1]/1e9} for name,rec in self.ffi.items() if rec[0]}}
