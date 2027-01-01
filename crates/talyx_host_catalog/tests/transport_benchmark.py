"""Actual original two-hop page/stream workload in three Host transport modes."""
from __future__ import annotations
import asyncio
import json
from pathlib import Path
import tempfile
import time
import websockets
from live_host_catalog import actual_host,setup
from tests.platform.test_window import Window

CALLS=300
ROWS=10_000

def percentiles(values):
    if not values:raise AssertionError("No actual samples")
    data=sorted(values)
    return {"n":len(data),**{f"p{p}_ms":round(data[min(len(data)-1,int(p*len(data)/100))],3) for p in (50,95,99)}}

async def run_mode(base,mode):
    official,user=setup(base)
    selected=mode!="python";persistent=mode=="persistent"
    async with actual_host(base,official,user,selected,persistent=persistent) as (p,ops):
        host=p.host;origin=host.config.ui_url.rstrip("/");uri=f"ws://127.0.0.1:{p.port}/ws/bridge"
        async with websockets.connect(uri,origin=origin,proxy=None,max_size=None) as socket:
            window=Window(socket);welcome=await window.start();assert welcome["session"]
            await window.call("consumer.bench",{"rows":ROWS,"calls":5}) # same warm-up as original test
            child=host.native_catalog._child if persistent else None
            before=ops.get("route-selection",0)
            lags=[];done=asyncio.Event()
            async def probe():
                while not done.is_set():
                    started=time.perf_counter()
                    await asyncio.sleep(.005)
                    lags.append((time.perf_counter()-started)*1000)
            probing=asyncio.create_task(probe())
            start=time.perf_counter()
            try:result=await window.call("consumer.bench",{"rows":ROWS,"calls":CALLS})
            finally:done.set();await probing
            elapsed=time.perf_counter()-start
            pages=result["pages"];ticks=result["ticks"]
            assert len(pages)==CALLS and len(ticks)>0 and len(lags)>0
            if persistent:assert host.native_catalog._child is child and child.poll() is None
            if selected:assert ops["route-selection"]-before>=CALLS+1
            else:assert not ops
            report={"mode":mode,"calls":CALLS,"rows_per_page":ROWS,"seconds":round(elapsed,3),
                    "pages_per_second":round(CALLS/elapsed,2),"rows_per_second":round(CALLS*ROWS/elapsed),
                    "page_roundtrip":percentiles(pages),"stream_tick_latency":percentiles(ticks),
                    "loop_probe_interval":percentiles(lags),"native_route_operations":ops.get("route-selection",0)-before}
            print("PASS actual authenticated original two-hop page/stream benchmark",json.dumps(report,sort_keys=True),flush=True)
            return report

async def main():
    with tempfile.TemporaryDirectory(prefix="talyx-private-transport-bench-") as name:
        root=Path(name);results=[]
        # Two separate complete sets with reverse order; no concurrent Host
        # or replayed timing. Keep individual results, not a synthetic average.
        for i,modes in enumerate([("python","one-shot","persistent"),("persistent","one-shot","python")],1):
            for mode in modes:
                report=await run_mode(root/f"round{i}-{mode}",mode);report["round"]=i;results.append(report)
        print("PASS actual paired three-mode timing and throughput (individual observed runs)",json.dumps(results,sort_keys=True),flush=True)

if __name__=="__main__":asyncio.run(main())
