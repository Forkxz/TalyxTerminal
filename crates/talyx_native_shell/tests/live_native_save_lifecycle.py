"""Actual Rust read-only lifecycle and external Host observer revision handoff.

No copied writer fixture is installed. The original official worker and Host
run in a fresh synthetic profile; only ordinary fixture actions mutate it.
"""
import asyncio
from copy import deepcopy
import os
from pathlib import Path
import sys
import tempfile
from urllib.parse import urlencode

import websockets

ROOT=Path(__file__).resolve().parents[3]
sys.path.insert(0,str(ROOT/"tests/platform"))
from harness import prepare,running,route,window_state
from live_native_chart_module import bridge,wait_for
from live_native_durability import observed,connect
from talyx_sdk.native_save_fence import CHART_DATABASE,admission_state
from contextlib import closing


async def main():
    with tempfile.TemporaryDirectory(prefix="talyx-native-save-lifecycle-") as directory:
        root=Path(directory)
        official=prepare(root/"modules",("market",))
        (official/"chart").symlink_to(ROOT/"modules/chart",target_is_directory=True)
        async with running(root,official_root=official,wait=("market","chart")) as p:
            host=p.host
            ws=await p.workspace("Native save lifecycle fixture")
            chart=await p.call("chart.write_chart",{"operation":{"op":"create","symbol":"okx:BTC/USDT","timeframe":"1m"}},workspace=ws)
            cid,rev=chart["chartId"],chart["revision"]
            await route(p,"chart","POST","/charts/save",ws,{"charts":[{"chartId":cid,"revision":rev}]})
            opaque={"panelType":"chart.main","state":{"version":1,"layout":{"charts":[cid],"active":cid},
                    "revisions":{cid:rev},"opaque":[None,{"keep":1}]}}
            saved=await host.workspaces.save({"name":"Native save lifecycle fixture","workspace":
                        window_state({"id":"chart","kind":"module:chart","state":opaque})},ws)
            snapshot=root/"data/platform/snapshots"/(saved["snapshotId"]+".json")
            def image():
                with closing(connect(root/"data"/CHART_DATABASE)) as db:
                    return observed(snapshot,db,ws)
            before=image()
            base=f"http://127.0.0.1:{p.port}"
            markers=root/"markers";markers.mkdir()
            env=dict(os.environ,TALYX_NATIVE_DISPOSABLE_HOST="yes",TALYX_NATIVE_TEST_HOST=f"ws://127.0.0.1:{p.port}/ws/bridge",
                     TALYX_NATIVE_TEST_ORIGIN=base,TALYX_NATIVE_TEST_SAVE_SNAPSHOT=saved["snapshotId"],
                     TALYX_NATIVE_TEST_SAVE_CHART=cid,TALYX_NATIVE_TEST_SAVE_REVISION=str(rev),
                     TALYX_NATIVE_TEST_SAVE_MODE="lifecycle",TALYX_NATIVE_TEST_SAVE_MARKERS=str(markers))
            proc=await asyncio.create_subprocess_exec("cargo","test","--locked","--offline","--manifest-path",
                str(ROOT/"crates/talyx_native_shell/Cargo.toml"),"--test","native_shell","actual_native_save_lifecycle",
                "--","--ignored","--nocapture",env=env)
            try:
                async def mark(name):
                    async with asyncio.timeout(35):
                        while not (markers/name).exists():
                            assert proc.returncode is None,"Rust client exited early"
                            await asyncio.sleep(.03)
                await mark("prepared")
                assert image()==before and admission_state(root/"data")=="clear"
                assert ws in host.workspaces.native_chart_module_owners and not host.workspaces.sessions
                old=host.workspaces.native_chart_module_owners[ws]
                # A genuine ordinary write wins at an outstanding client preparation,
                # then actual Host save / original Chart backend save advance snapshot.
                changed=await p.call("chart.write_chart",{"operation":{"op":"edit","chartId":cid,"baseRevision":rev,
                    "changes":[{"kind":"drawing","tool":"hline","points":[{"time":"2026-12-31T02:00:00Z","price":151.0}]}]}},workspace=ws)
                assert changed["revision"]==rev+1
                original=await host.workspaces.load(saved["snapshotId"])
                layout=deepcopy(original["workspace"])
                layout["panels"][0]["state"]["state"]["revisions"][cid]=changed["revision"]
                await p.call("platform.workspace.save",{"name":original["name"],"workspace":layout,
                    "snapshotId":saved["snapshotId"],"expectedRevision":saved["revision"]},workspace=ws)
                await route(p,"chart","POST","/charts/save",ws,{"charts":[{"chartId":cid,"revision":changed["revision"]}]})
                after=image()
                assert after!=before and old.revoked.is_set()
                (markers/"ordinary-saved").write_text("ready")
                await mark("preview")
                assert ws in host.workspaces.native_chart_previews and not host.workspaces.sessions
                assert not host.workspaces.native_chart_module_owners and image()==after
                # An actual ordinary Host-origin reader wins over the fresh
                # native observer and keeps the target stable. The Rust client
                # must receive a terminal failure/closure, not old data.
                b,stamp=await bridge(p)
                try:
                    url=f"ws://127.0.0.1:{p.port}/m/chart/streams/chart/{cid}?"+urlencode({
                        "talyx-session":stamp["session"],"talyx-workspace":ws})
                    async with websockets.connect(url) as normal:
                        await normal.recv()
                        assert await asyncio.wait_for(proc.wait(),25)==0
                finally:await b.close()
                await wait_for(lambda:not host.workspaces.native_chart_previews and not host.workspaces.native_chart_module_owners)
                assert image()==after and admission_state(root/"data")=="clear"
                assert (await host.workspaces.load(saved["snapshotId"]))["workspace"]["panels"][0]["state"]["state"]["opaque"]==[None,{"keep":1}]
                # Actual hidden unsaved row must refuse preparation even though
                # selected chart is still saved and its module stream can start.
                await wait_for(lambda:not host.workspaces.chart_window_streams and not host.workspaces.native_window_owners)
                draft=await p.call("chart.write_chart",{"operation":{"op":"create","symbol":"okx:BTC/USDT","timeframe":"1m"}},workspace=ws)
                hidden=image()
                assert hidden!=after and len(hidden.rows)==2
                extra_env=dict(env,TALYX_NATIVE_TEST_SAVE_MODE="extra",TALYX_NATIVE_TEST_SAVE_REVISION=str(rev+1))
                extra=await asyncio.create_subprocess_exec("cargo","test","--locked","--offline","--manifest-path",
                    str(ROOT/"crates/talyx_native_shell/Cargo.toml"),"--test","native_shell","actual_native_save_lifecycle",
                    "--","--ignored","--nocapture",env=extra_env)
                try:assert await asyncio.wait_for(extra.wait(),35)==0
                finally:
                    if extra.returncode is None:extra.kill();await extra.wait()
                assert image()==hidden and admission_state(root/"data")=="clear"
                assert {row[0] for row in hidden.rows}=={cid,draft["chartId"]}
                print("Actual native Rust prepare/cancel/read capture/ack/expiry/reconnect, ordinary newer save wins and new external observer revoked by actual ordinary reader; hidden unsaved extra chart refusal; exact raw snapshot/rows retained.",flush=True)
            finally:
                if proc.returncode is None:proc.kill();await proc.wait()


if __name__=="__main__":asyncio.run(main())
