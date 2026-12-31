"""Real Host + official Chart worker, only disposable Market fixture data.
Tests native preflight against actual Host and chart revisions, concurrency,
ordinary Electron save/rollback and unchanged opaque/chart state.
"""
import asyncio
from copy import deepcopy
import json
import os
from pathlib import Path
import sys
import tempfile
from urllib.parse import urlencode
import httpx
import websockets

ROOT=Path(__file__).resolve().parents[3]
sys.path.insert(0,str(ROOT/"tests/platform"))
from harness import prepare, running, route, window_state


async def main():
    with tempfile.TemporaryDirectory(prefix="talyx-native-save-check-") as directory:
        d=Path(directory)
        official=prepare(d/"modules",("market",))
        (official/"chart").symlink_to(ROOT/"modules/chart",target_is_directory=True)
        async with running(d,official_root=official,wait=("market","chart")) as p:
            host=p.host
            ws=await p.workspace("Native save diagnostic fixture")
            chart=await p.call("chart.write_chart",{"operation":{"op":"create","symbol":"okx:BTC/USDT","timeframe":"1m"}},workspace=ws)
            cid=chart["chartId"]
            await route(p,"chart","POST","/charts/save",ws,{"charts":[{"chartId":cid,"revision":chart["revision"]}]})
            opaque={"panelType":"chart.main","state":{"version":1,
                "layout":{"arrangement":"1","charts":[cid],"active":cid,"opaqueLayout":[1,None]},
                "revisions":{cid:chart["revision"]},"future":{"keep":[None,{"a":1}]}}}
            state=window_state({"id":"chart-panel","kind":"module:chart","state":opaque})
            before=await host.workspaces.save({"name":"Native save diagnostic fixture","workspace":state},ws)
            original=await host.workspaces.load(before["snapshotId"])
            base=f"http://127.0.0.1:{p.port}"
            bridge_url=f"ws://127.0.0.1:{p.port}/ws/bridge"
            async with websockets.connect(bridge_url,origin=base) as b1, websockets.connect(bridge_url,origin=base) as b2, httpx.AsyncClient(timeout=10,trust_env=False) as client:
                s1=json.loads((await b1.recv()).split(b"\n")[0])
                s2=json.loads((await b2.recv()).split(b"\n")[0])
                def body(record=before, **extra):
                    module=next(m for m in host.definitions() if m["id"]=="chart")
                    return {"workspaceId":ws,"snapshotId":record["snapshotId"],"revision":record["revision"],
                            "bootId":s1["bootId"],"pid":module["pid"],"digest":module["digest"],**extra}
                async def check(expected, record=before, *, session=s1["session"], **extra):
                    response=await client.post(base+"/api/platform/native-save-check",headers={"x-talyx-session":session},json=body(record,**extra))
                    assert response.status_code==expected,(expected,response.status_code,response.text)
                    return response.json()

                verified=await check(200)
                assert verified=={"workspaceId":ws,"snapshotId":before["snapshotId"],"revision":before["revision"],
                                  "charts":[{"chartId":cid,"revision":chart["revision"]}],"writeAuthorized":False}
                assert not host.workspaces.sessions and not host.workspaces.native_chart_previews
                assert await host.workspaces.load(before["snapshotId"])==original
                initial=await p.call("chart.read_chart",{"view":"list"},workspace=ws)
                await check(403,session="invalid")
                await check(503,bootId="wrong")
                await check(503,pid=12345678)
                await check(503,digest="bad")
                await check(409,revision="0"*64)
                await check(422,charts=[])
                other=await p.workspace("Other fixture")
                await check(409,workspaceId=other)

                # The Rust entrypoint runs against the same actual Host; not a mocked HTTP reply.
                env=dict(os.environ,TALYX_NATIVE_DISPOSABLE_HOST="yes",TALYX_NATIVE_TEST_HOST=bridge_url,TALYX_NATIVE_TEST_ORIGIN=base)
                proc=await asyncio.create_subprocess_exec("cargo","test","--locked","--offline","--manifest-path",
                    str(ROOT/"crates/talyx_native_shell/Cargo.toml"),"--test","native_shell","actual_native_save_diagnostic",
                    "--","--ignored","--nocapture",env=env)
                try:
                    assert await asyncio.wait_for(proc.wait(),180)==0
                finally:
                    if proc.returncode is None: proc.kill();await proc.wait()

                # An ordinary mounting stream is enough to refuse preparation, even
                # before workspace.shown. It is never blocked by the diagnostic.
                normal=f"ws://127.0.0.1:{p.port}/m/chart/streams/chart/{cid}?"+urlencode(
                    {"talyx-session":s2["session"],"talyx-workspace":ws})
                async with websockets.connect(normal) as stream:
                    await stream.recv()
                    await check(409)
                async with asyncio.timeout(5):
                    while host.workspaces.chart_window_streams: await asyncio.sleep(.02)
                env={"t":"call","id":"shown","cap":"platform.workspace.shown","ws":ws}
                payload={"workspaceId":ws,"moduleInstances":{"chart":1},"unsaved":True}
                await b2.send((json.dumps(env)+"\n"+json.dumps(payload)).encode())
                assert json.loads((await b2.recv()).split(b"\n")[0])["t"]=="result"
                await check(409)
                await check(403,session=s2["session"])
                await b2.close()
                async with asyncio.timeout(5):
                    while host.workspaces.window_of(ws): await asyncio.sleep(.02)
                await check(200)

                # Concurrent original rename and preparation under the real Host
                # save lock: both may finish in order, but stale revision can
                # never pass once the rename commits.
                # Deliberately queue the genuine rename first while owning lock.
                async with host.workspaces.lock:
                    rename=asyncio.create_task(host.workspaces.rename_saved(before["snapshotId"],"Renamed fixture",before["revision"]))
                    await asyncio.sleep(.01)
                    checking=asyncio.create_task(check(409))
                    await asyncio.sleep(.05)
                renamed=await rename
                await checking
                await check(200,renamed)
                assert (await host.workspaces.load(before["snapshotId"]))["workspace"]==original["workspace"]
                # Actual Electron save then rollback, both exact snapshot CAS;
                # preserve opaque state, and old receipt must be revalidated.
                replaced=await p.call("platform.workspace.save",{"name":"Replaced fixture","workspace":state,
                    "snapshotId":renamed["snapshotId"],"expectedRevision":renamed["revision"]},workspace=ws)
                await check(409,renamed)
                await check(200,replaced)
                rolled=await p.call("platform.workspace.rollback_save",{"snapshotId":replaced["snapshotId"],"revision":replaced["revision"]})
                assert rolled["revision"]==renamed["revision"]
                await check(409,replaced)
                await check(200,renamed)
                assert (await host.workspaces.load(before["snapshotId"]))["workspace"]==original["workspace"]
                assert await p.call("chart.read_chart",{"view":"list"},workspace=ws)==initial

                # A real unauthorized/unflushed chart mutation makes the exact
                # old revision fail, even if layout has not changed.
                edited=await p.call("chart.write_chart",{"operation":{"op":"edit","chartId":cid,"baseRevision":chart["revision"],
                    "changes":[{"kind":"drawing","tool":"hline","points":[{"time":"2026-12-31T00:00:00Z","price":117.0}]}]}},workspace=ws)
                await check(409,renamed)
                await route(p,"chart","POST","/charts/save",ws,{"charts":[{"chartId":cid,"revision":edited["revision"]}]})
                await check(409,renamed) # snapshot still references old revision
                new_state=deepcopy(state)
                new_state["panels"][0]["state"]["state"]["revisions"][cid]=edited["revision"]
                current=await p.call("platform.workspace.save",{"name":"Updated fixture","workspace":new_state,
                    "snapshotId":renamed["snapshotId"],"expectedRevision":renamed["revision"]},workspace=ws)
                await check(200,current)
                # A newly opened unsaved chart is not silently omitted or adopted;
                # preflight doesn't delete it (ordinary onSaved can be destructive).
                draft=await p.call("chart.write_chart",{"operation":{"op":"create","symbol":"okx:BTC/USDT","timeframe":"1m"}},workspace=ws)
                last=await p.call("chart.read_chart",{"view":"list"},workspace=ws)
                await check(409,current)
                assert {c["chartId"] for c in last["charts"]}=={cid,draft["chartId"]}
                assert await p.call("chart.read_chart",{"view":"list"},workspace=ws)==last
                assert (await host.workspaces.load(current["snapshotId"]))["workspace"]==new_state
            print("Verified real native diagnostic, strict scope/identity, ordinary window and stream conflicts, concurrent Host rename/CAS rollback, exact chart revisions and complete inventory, no mutation or native owner registration.")

if __name__=="__main__": asyncio.run(main())
