"""Disposable actual Host + official Chart worker + native Controls.
Run from repository root with Host/Pine dependencies:
 PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_chart_native/tests/verify_live_replay_session.py
No production endpoint changes, external provider, user data or notifications.
"""
import asyncio
from contextlib import closing
import json
import os
from pathlib import Path
import sqlite3
import sys
import tempfile
from urllib.parse import urlencode

import httpx
import uvicorn
import websockets
from talyx_sdk import wire
from host.app import Host, HostConfig
from host.secrets import MemorySecrets
from host.server import create_app, server_options
from tests.platform.harness import Running, free_port, prepare
from tests.platform.test_window import Window

ROOT=Path(__file__).resolve().parents[3]

class CountReplay:
    def __init__(self,app):
        self.app=app
        self.requests=[]
    async def __call__(self,scope,receive,send):
        if scope["type"]=="http" and scope.get("method")=="POST" and scope.get("path","").startswith("/m/chart/replay/"):
            body=bytearray()
            async def read():
                msg=await receive()
                if msg["type"]=="http.request":
                    body.extend(msg.get("body",b""))
                return msg
            await self.app(scope,read,send)
            self.requests.append((scope["path"],json.loads(body)))
        else:
            await self.app(scope,receive,send)

def raw_rows(p):
    with closing(sqlite3.connect(p.as_uri()+"?mode=ro",uri=True)) as db:
        db.execute("PRAGMA query_only=ON")
        return db.execute("SELECT id,workspace,revision,document,saved_revision,saved_document FROM charts ORDER BY id").fetchall()

async def main():
    with tempfile.TemporaryDirectory(prefix="talyx-chart-replay-") as directory:
        root=Path(directory)
        official=prepare(root/"modules",("market",))
        (official/"chart").symlink_to(ROOT/"modules/chart",target_is_directory=True)
        # Original synthetic Market fixture, with deterministic varying prices
        # rather than identical candles, so future rows are distinguishable.
        entry=official/"market/backend/entry.py"
        source=entry.read_text()
        a=source.index("HISTORY = [")
        b=source.index("\nSESSIONS:",a)
        source=source[:a]+'''HISTORY = [{"time": START+i*MINUTE, "open":100.+i*.2,
        "high":101.+i*.2, "low":99.+i*.2,
        "close":100.+i*.2+(.25 if i%2 else -.25), "volume":1.+i%7}
           for i in range(50)]'''+source[b:]
        entry.write_text(source)
        port=free_port()
        origin=f"http://127.0.0.1:{port}/"
        host=Host(HostConfig(data_dir=root/"data",user_dir=root/"user",port=port,ui_url=origin,
                             official_root=official,only={"market","chart"},signal_port=0,
                             secrets_store=MemorySecrets()))
        counted=CountReplay(create_app(host))
        server=uvicorn.Server(uvicorn.Config(counted,**server_options(port),access_log=False))
        serving=asyncio.create_task(server.serve())
        try:
            async with asyncio.timeout(30):
                while not server.started:
                    if serving.done():serving.result()
                    await asyncio.sleep(.02)
            p=Running(host,port)
            await p.ready("market","chart")
            workspace=await p.workspace("isolated native replay")
            created=await p.call("chart.write_chart",{"operation":{"op":"create","symbol":"okx:BTC/USDT",
                       "timeframe":"1m","indicators":[{"name":"sma","params":{"period":3}}]}},workspace=workspace)
            chart=created["chartId"]
            async with websockets.connect(f"ws://127.0.0.1:{port}/ws/bridge",origin=origin.rstrip("/"),proxy=None,max_size=None) as bridge:
                session=(await Window(bridge).start())["session"]
                query=urlencode({"talyx-session":session,"talyx-workspace":workspace})
                # Obtain actual initial closed source times, then close the
                # fixture setup stream before native connects.
                async with websockets.connect(f"ws://127.0.0.1:{port}/m/chart/streams/chart/{chart}?{query}",proxy=None,max_size=None) as stream:
                    doc=None; price=None
                    async with asyncio.timeout(30):
                        while doc is None or price is None:
                            frame=wire.decode(await stream.recv())
                            if frame["type"]=="document":doc=frame
                            if frame["type"]=="bars" and frame["op"]=="replace" and not frame["replay"] and not frame.get("partial") and len(frame["time"])==50:price=frame
                # Two actual stored drawings: one pre-replay and one with
                # *all* anchors later than the rewind/start cutoff.
                template=json.loads((ROOT/"crates/talyx_chart_native/tests/fixtures/native_drawing.json").read_text())
                commands=[]
                for name,indices in [("past-fixture",(1,3)),("future-fixture",(36,40))]:
                    record={**template,"id":name,"points":[{"time":price["time"][i],"price":price["close"][i]}for i in indices]}
                    commands.append({"type":"drawing.add","value":record})
                async with httpx.AsyncClient(timeout=60,trust_env=False) as client:
                    result=await client.post(origin+"m/chart/charts/commit",headers={"x-talyx-workspace":workspace,"x-talyx-session":session},
                        json={"chartId":chart,"baseRevision":doc["revision"],"commands":commands,"syncChartIds":[]})
                    assert result.status_code==200,result.text
                db=root/"data/modules/chart/chart.db"
                before=raw_rows(db)
                assert len(before)==1 and before[0][0]==chart
                if "--setup-only" in sys.argv:
                    print("actual fixture setup: 50 canonical bars, two persisted drawings, authenticated Host; native replay test not run")
                    return
                env=dict(os.environ,TALYX_NATIVE_DISPOSABLE_HOST="yes",TALYX_NATIVE_TEST_ORIGIN=origin,
                         TALYX_NATIVE_TEST_WORKSPACE=workspace,TALYX_NATIVE_TEST_CHART=chart,TALYX_WINDOW_SESSION=session)
                process=await asyncio.create_subprocess_exec("cargo","test","--release","--locked","--test","live_replay_session",
                    "--","--ignored","--nocapture",cwd=ROOT/"crates/talyx_chart_native",env=env)
                try:
                    assert await asyncio.wait_for(process.wait(),900)==0
                finally:
                    if process.returncode is None:
                        process.kill();await process.wait()
                assert raw_rows(db)==before,"replay may not persist document changes"
                expected=["/m/chart/replay/start","/m/chart/replay/step","/m/chart/replay/start","/m/chart/replay/step","/m/chart/replay/stop"]
                assert [path for path,_ in counted.requests]==expected,counted.requests
                assert all(body["chartId"]==chart and body["syncChartIds"]==[] for _,body in counted.requests)
                assert counted.requests[0][1]["at"]==price["time"][14]
                assert counted.requests[1][1]["bars"]==3
                assert counted.requests[2][1]["at"]==price["time"][5]
                assert counted.requests[3][1]["bars"]==1000
                print("PASS actual Host five exact replay commands, raw Chart database rows unchanged",flush=True)
        finally:
            server.should_exit=True
            await serving

if __name__=="__main__":
    asyncio.run(main())
