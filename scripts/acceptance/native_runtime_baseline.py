"""Matched original SDK workload; no desktop/Chart/Market claim.

Run after building the two exact locked Rust release crates and exporting
TALYX_WORKER_SUPERVISOR_BINARY/TALYX_KERNEL_WAITING_LIBRARY and the
existing fixture's TALYX_HOST_CATALOG_TEST_BINARY. The subprocess
is an isolated Host+harness with identical real original fixture modules.
The parent sampler is outside the measured process tree.
"""
from __future__ import annotations
import argparse, asyncio, ctypes, hashlib, json, math, os, statistics, subprocess, sys, threading, time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path[:0] = [str(ROOT), str(ROOT / "sdk"), str(ROOT / "crates/talyx_worker_supervisor/tests")]
MODES = ("default", "native-launch", "runtime", "runtime-budget")

def pct(values, q):
    values = sorted(values)
    return values[min(len(values)-1, max(0, math.ceil(len(values)*q)-1))] if values else None

def emit(kind, **data):
    print(json.dumps({"event":kind, **data}, sort_keys=True), flush=True)

async def child(mode):
    from live_worker import actual, authenticated, setup, BINARY, SHA, NativeWorkerFixture
    from tests.platform.test_window import Window
    native = mode in ("runtime", "runtime-budget")
    kwargs = {}
    if native:
        lib=Path(os.environ["TALYX_KERNEL_WAITING_LIBRARY"]).resolve()
        kwargs=dict(waiting_binary=lib, waiting_digest=hashlib.sha256(lib.read_bytes()).hexdigest(),
                    inflight=True, streams=True, events=True, native_socket=True, registry=True,
                    coordinated=True, unified=True, promotion=True, owned_sockets=True,
                    direct_send=True, promotion_send=True, recorded_send=True,
                    recorded_waiting=True, module_read_send=True)
        if mode == "runtime-budget": kwargs["outbound_budget"]=(48*1024*1024,1024*1024)
    f = NativeWorkerFixture(BINARY, SHA, **kwargs)
    started = time.perf_counter()
    try:
        setup(f)
        async with actual(f, mode!="default") as p:
            r=p.host.router
            assert (r.native_registry is not None)==native
            assert all((getattr(p.process(m).endpoint,"framing",None) is not None)==native for m in ("echo","consumer"))
            async with await authenticated(p) as s:
                w=Window(s);assert (await w.start())["t"]=="welcome"
                await w.call("consumer.bench",{"rows":10000,"calls":5})
                emit("ready", mode=mode, setup_ready_s=time.perf_counter()-started, host_pid=os.getpid(),
                     workers={m:p.process(m).endpoint.pid for m in ("echo","consumer")})
                # Sampler establishes a ready/idle baseline before workload.
                await asyncio.sleep(.5)
                emit("start")
                lags=[]; stop=asyncio.Event()
                async def probe():
                    while not stop.is_set():
                        stamp=time.perf_counter();await asyncio.sleep(.005)
                        lags.append(max(0., (time.perf_counter()-stamp-.005)*1000))
                task=asyncio.create_task(probe());stamp=time.perf_counter()
                try:
                    result=await w.call("consumer.bench",{"rows":10000,"calls":300})
                finally:stop.set();await task
                elapsed=time.perf_counter()-stamp
                assert len(result["pages"])==300 and result["ticks"]
                emit("result", elapsed_s=elapsed, pages=300, rows_per_page=10000,
                     pages_per_s=300/elapsed, ticks=len(result["ticks"]), lag_samples=len(lags),
                     raw_ms={"page_ms":result["pages"],"tick_ms":result["ticks"],"event_loop_lag_ms":lags},
                     **{key:{f"p{int(q*100)}":pct(values,q) for q in (.5,.95,.99)}
                        for key,values in (("page_ms",result["pages"]),("tick_ms",result["ticks"]),("event_loop_lag_ms",lags))})
                await asyncio.sleep(.2)
    finally:f.close()

def parent(out, repeats):
    import psutil
    records=[]
    # Rotate/reverse ordering to mitigate thermal/cache effects; fresh Host
    # per case. No OS page-cache flush, no literal cold boot claim.
    for run in range(repeats):
        sequence=MODES[run%4:]+MODES[:run%4]
        if run%2:sequence=sequence[::-1]
        for mode in sequence:
            start=time.perf_counter()
            p=subprocess.Popen([sys.executable,"-B",__file__,"--child",mode],stdout=subprocess.PIPE,
                               stderr=subprocess.PIPE,text=True,bufsize=1,env={**os.environ,"PYTHONDONTWRITEBYTECODE":"1"})
            root=psutil.Process(p.pid);samples=[];events=[];done=threading.Event()
            def sample():
                while not done.is_set():
                    stamp=time.perf_counter();pss=rss=cpu=0.;ids={}
                    try:procs=[root]+root.children(recursive=True)
                    except psutil.Error:procs=[]
                    valid=True
                    for proc in procs:
                        try:
                            m=proc.memory_full_info();c=proc.cpu_times()
                            pss+=m.pss;rss+=m.rss;cpu+=c.user+c.system
                            ids[f"{proc.pid}:{proc.create_time():.6f}"]=[m.pss,m.rss,c.user+c.system]
                        except (psutil.Error,OSError,AttributeError):valid=False
                    samples.append({"at_s":stamp-start,"pss_bytes":int(pss),"rss_sum_bytes":int(rss),
                                    "cpu_s":cpu,"processes":ids,"complete":valid and bool(procs)})
                    done.wait(.05)
            thread=threading.Thread(target=sample,daemon=True);thread.start()
            err=[]
            def readerr():
                for line in p.stderr:err.append(line.rstrip())
            et=threading.Thread(target=readerr,daemon=True);et.start()
            try:
                for line in p.stdout:
                    try:d=json.loads(line)
                    except json.JSONDecodeError:continue
                    if "event" in d:
                        d["at_s"]=time.perf_counter()-start;events.append(d)
                rc=p.wait(timeout=30)
            finally:done.set();thread.join(timeout=2);et.join(timeout=2)
            result={"mode":mode,"run":run,"exitcode":rc,"events":events,"samples":samples,"stderr":err[-20:]}
            records.append(result);out.write_text(json.dumps(records,indent=2))
            assert rc==0 and [e["event"] for e in events]==["ready","start","result"],result
            ready,begin,end=events
            work=[s for s in samples if begin["at_s"]<=s["at_s"]<=end["at_s"] and s["complete"]]
            assert work
            ids=set(work[0]["processes"])
            same=[s for s in work if set(s["processes"])==ids]
            assert len(same)>1
            cpu=same[-1]["cpu_s"]-same[0]["cpu_s"]
            summary={**{k:v for k,v in end.items() if k!="raw_ms"},"run":run,"mode":mode,"launch_to_ready_s":ready["at_s"],
                     "peak_pss_mib":max(s["pss_bytes"] for s in work)/2**20,
                     "peak_rss_sum_mib":max(s["rss_sum_bytes"] for s in work)/2**20,
                     "sampled_work_cpu_s":cpu,"sampled_cpu_interval_s":same[-1]["at_s"]-same[0]["at_s"],
                     "sampled_process_count":len(ids)}
            print(json.dumps(summary,sort_keys=True),flush=True)
            time.sleep(.5)
    print("PASS matched real authenticated SDK workload, fresh Host per sample set",flush=True)

if __name__=="__main__":
    ap=argparse.ArgumentParser();ap.add_argument("--child",choices=MODES);ap.add_argument("--out",type=Path);ap.add_argument("--repeats",type=int,default=4)
    a=ap.parse_args()
    if a.child:
        assert ctypes.CDLL(None).prctl(36,1,0,0,0)==0
        asyncio.run(child(a.child))
    else:
        if not a.out or not 1<=a.repeats<=10:ap.error("--out and 1..10 repeats required")
        parent(a.out,a.repeats)
