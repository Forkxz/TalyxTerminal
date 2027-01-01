"""Actual original Host + official Chart stream + deterministic Market fixture.
No external quote feeds, credentials, production data, user workspace or fake
native window registration. Only the Python harness creates the rival window.
"""
import asyncio
import sqlite3
from contextlib import closing
import json
import os
from pathlib import Path
import sys
import tempfile
import websockets

ROOT=Path(__file__).resolve().parents[3]
sys.path.insert(0,str(ROOT/"tests/platform"))
from harness import prepare, running, route, window_state

async def wait_for(predicate, seconds=30):
    async with asyncio.timeout(seconds):
        while not predicate(): await asyncio.sleep(.05)

async def main():
    with tempfile.TemporaryDirectory(prefix="talyx-native-canvas-") as directory:
        d=Path(directory)
        official=prepare(d/"modules",("market",))
        # Modify only copied test fixture price history. Deterministic moving
        # synthetic bars exercise actual backend stream and native candlesticks.
        entry=official/"market/backend/entry.py"
        source=entry.read_text()
        start=source.index("START = ")
        end=source.index("SESSIONS:",start)
        source=source[:start]+'''import math
START = int(time.time() * 1000) // MINUTE * MINUTE - 125 * MINUTE
HISTORY = []
for i in range(120):
    op = 100.0 + i * .27 + 5.0 * math.sin(i / 7.0)
    close = op + 1.5 * math.sin(i * 1.7)
    HISTORY.append({"time": START + i * MINUTE, "open":op,"high":max(op,close)+.7,"low":min(op,close)-.6,"close":close,"volume":1.0+i%7})
'''+source[end:]
        entry.write_text(source)
        (official/"chart").symlink_to(ROOT/"modules/chart",target_is_directory=True)
        async with running(d,official_root=official,wait=("market","chart")) as p:
            workspace=await p.workspace("Native Chart canvas (fixture)")
            chart=await p.call("chart.write_chart",{"operation":{"op":"create","symbol":"okx:BTC/USDT","timeframe":"1m","indicators":[{"name":"sma","params":{"period":20}},{"name":"rsi","params":{"period":14}}]}},workspace=workspace)
            edited=await p.call("chart.write_chart",{"operation":{"op":"edit","chartId":chart["chartId"],"baseRevision":chart["revision"],"changes":[{"kind":"drawing","tool":"hline","points":[{"time":"2026-12-31T00:00:00Z","price":117.0}]}]}},workspace=workspace)
            await route(p,"chart","POST","/charts/save",workspace,{"charts":[{"chartId":chart["chartId"],"revision":edited["revision"]}]})
            opaque={"panelType":"chart.main","state":{"sentinel":"fixture-opaque","chartId":chart["chartId"],"keep":[None,{"legacy":1}]}}
            state=window_state({"id":"panel-chart","kind":"module:chart","state":opaque})
            saved=await p.host.workspaces.save({"name":"Native Chart canvas (fixture)","workspace":state},workspace)
            before=await p.host.workspaces.load(saved["snapshotId"])
            initial_chart=await p.call("chart.read_chart",{"view":"list"},workspace=workspace)
            snapshot_path=p.host.workspaces._snapshot_path(saved["snapshotId"])
            original_bytes=snapshot_path.read_bytes()
            def rows():
                with closing(sqlite3.connect((d/"data/modules/chart/chart.db").as_uri()+"?mode=ro",uri=True)) as db:
                    db.execute("PRAGMA query_only=ON")
                    return db.execute("SELECT id,workspace,revision,document,saved_revision,saved_document FROM charts WHERE workspace=? ORDER BY id",(workspace,)).fetchall()
            original_rows=rows()
            origin=f"http://127.0.0.1:{p.port}/"; url=f"ws://127.0.0.1:{p.port}/ws/bridge"
            markers=d/"markers";markers.mkdir()
            env=dict(os.environ,TALYX_NATIVE_DISPOSABLE_HOST="yes",TALYX_NATIVE_TEST_HOST=url,TALYX_NATIVE_TEST_ORIGIN=origin,TALYX_NATIVE_TEST_CANVAS_MARKERS=str(markers))
            proc=await asyncio.create_subprocess_exec("cargo","test","--locked","--offline","--manifest-path",str(ROOT/"crates/talyx_native_shell/Cargo.toml"),"--test","native_shell","actual_native_chart_canvas_stream","--","--ignored","--nocapture",env=env)
            try:
                await wait_for(lambda:(markers/"loaded").exists() or proc.returncode is not None,60)
                assert proc.returncode is None,"Rust native canvas failed before opening"
                await wait_for(lambda:len(p.host.sessions)==1)
                assert not p.host.workspaces.sessions,"native shell falsely registered as window"
                assert (await p.call("market.subscribers"))["sessions"]>=1
                session=next(iter(p.host.sessions.values()))
                # Genuine bridge interruption; native worker must reconnect under a newly
                # authenticated session and receive a fresh replacement, not stale bars.
                await session.socket.close(code=1012)
                await p.call("market.push",{"close":143.25})
                # Wait for genuine new authenticated preview ownership, not a
                # fake injected queue event. The Rust UI pauses drains while
                # the worker independently queues the reset/replacement.
                await wait_for(lambda:workspace in p.host.workspaces.native_chart_previews
                               and len(p.host.sessions)==1
                               and next(iter(p.host.sessions.values())) is not session)
                await asyncio.sleep(3)
                (markers/"replacement-queued").write_text("fresh real preview")
                await wait_for(lambda:(markers/"reconnected").exists() or proc.returncode is not None,40)
                assert proc.returncode is None,"Rust native reconnect failed"
                async with websockets.connect(url,origin=origin.rstrip("/")) as other:
                    assert json.loads((await other.recv()).split(b"\n")[0])["t"]=="welcome"
                    env={"t":"call","id":"shown-test","cap":"platform.workspace.shown","ws":workspace}
                    body={"workspaceId":workspace,"moduleInstances":{"chart":1},"unsaved":True}
                    await other.send((json.dumps(env)+"\n"+json.dumps(body)).encode())
                    assert json.loads((await other.recv()).split(b"\n")[0])["t"]=="result"
                    assert await asyncio.wait_for(proc.wait(),40)==0
            finally:
                if proc.returncode is None:proc.kill();await proc.wait()
            # Stream teardown (one read timeout may be needed) leaves no native provider flow.
            for _ in range(100):
                if (await p.call("market.subscribers"))["sessions"]==0:break
                await asyncio.sleep(.05)
            assert (await p.call("market.subscribers"))["sessions"]==0
            assert await p.host.workspaces.load(saved["snapshotId"])==before
            current=await p.call("chart.read_chart",{"view":"list"},workspace=workspace)
            assert current["charts"][0]["revision"]==initial_chart["charts"][0]["revision"]
            assert current["charts"][0]["saved"]
            assert snapshot_path.read_bytes()==original_bytes and rows()==original_rows
            print("Verified real Chart stream, synthetic OHLC, fresh session reconnect/replacement, other-window stop and no stale bars, provider teardown, unchanged chart/snapshot.")
            if "--capture" in sys.argv:
                output=sys.argv[sys.argv.index("--capture")+1]
                exe=ROOT/"crates/talyx_native_shell/target/debug/examples/capture_shell"
                cap=await asyncio.create_subprocess_exec(str(exe),output,url,origin,"--workspace","--inspect-chart","--canvas",env=dict(os.environ,LIBGL_ALWAYS_SOFTWARE="1"))
                assert await asyncio.wait_for(cap.wait(),40)==0
if __name__=="__main__":asyncio.run(main())
