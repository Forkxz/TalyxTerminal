"""Disposable original Host+official Chart+synthetic Market native participant.
No actual user workspace/provider; original Host creates a fixture baseline snapshot.
Native capture/cancel performs no snapshot or module save.
Run from repo root with Host/PyneCore dependencies.
"""
import asyncio
import json
import os
from pathlib import Path
import sqlite3
from contextlib import closing
import tempfile

import httpx
import uvicorn
import websockets
from host.app import Host, HostConfig
from host.secrets import MemorySecrets
from host.server import create_app, server_options
from tests.platform.harness import Running, free_port, prepare, window_state
from tests.platform.test_window import Window

ROOT=Path(__file__).resolve().parents[3]

async def main():
    with tempfile.TemporaryDirectory(prefix="talyx-panel-participant-") as directory:
        root=Path(directory)
        official=prepare(root/"modules",("market",))
        (official/"chart").symlink_to(ROOT/"modules/chart",target_is_directory=True)
        port=free_port()
        origin=f"http://127.0.0.1:{port}/"
        host=Host(HostConfig(data_dir=root/"data",user_dir=root/"user",port=port,
                             ui_url=origin,official_root=official,only={"market","chart"},
                             signal_port=0,secrets_store=MemorySecrets()))
        server=uvicorn.Server(uvicorn.Config(create_app(host),**server_options(port),access_log=False))
        serving=asyncio.create_task(server.serve())
        try:
            async with asyncio.timeout(30):
                while not server.started:
                    if serving.done(): serving.result()
                    await asyncio.sleep(.02)
            platform=Running(host,port)
            await platform.ready("market","chart")
            workspace=await platform.workspace("Native participant fixture")
            async with websockets.connect(f"ws://127.0.0.1:{port}/ws/bridge",origin=origin.rstrip("/"),proxy=None,max_size=None) as bridge:
                session=(await Window(bridge).start())["session"]
                async with httpx.AsyncClient(timeout=60,trust_env=False) as client:
                    headers={"x-talyx-workspace":workspace,"x-talyx-session":session}
                    async def post(path,body):
                        r=await client.post(origin+"m/chart/"+path,json=body,headers=headers)
                        assert r.status_code==200,r.text
                        return r.json()
                    a=(await post("charts/create",{"timeframe":"1m"}))["chartId"]
                    b=(await post("charts/create",{"timeframe":"1m"}))["chartId"]
                    record=json.loads((Path(__file__).parent/"fixtures/native_drawing.json").read_text())
                    other={**record,"id":"independent","name":"unchanged"}
                    initial=await post("charts/commit",{"chartId":a,"baseRevision":1,
                        "commands":[{"type":"drawing.add","value":record},{"type":"drawing.add","value":other}],"syncChartIds":[]})
                    assert initial["revision"]==2
                    db_path=root/"data/modules/chart/chart.db"
                    def rows():
                        with closing(sqlite3.connect(db_path.as_uri()+"?mode=ro",uri=True)) as db:
                            db.execute("PRAGMA query_only=ON")
                            return {id:(rev,document,srev,sdoc) for id,rev,document,srev,sdoc in db.execute("SELECT id,revision,document,saved_revision,saved_document FROM charts")}
                    # The original Host computes this baseline content hash, never the native client.
                    panel={"version":1,"layout":{"charts":[a,b],"active":a,"arrangement":"2","opaque":{"fixture":True}},
                           "revisions":{a:2,b:1},"opaqueTop":["keep",3]}
                    snapshot=await platform.call("platform.workspace.save",{"name":"Native participant fixture",
                         "workspace":window_state({"id":"fixture-panel","kind":"module:chart","state":panel})},workspace=workspace)
                    saved_before=await host.workspaces.load(snapshot["snapshotId"])
                    assert saved_before["revision"]==snapshot["revision"] and len(snapshot["revision"])==64
                    before=rows()
                    env=dict(os.environ,TALYX_NATIVE_DISPOSABLE_HOST="yes",TALYX_NATIVE_TEST_ORIGIN=origin,
                        TALYX_NATIVE_TEST_WORKSPACE=workspace,TALYX_NATIVE_TEST_CHART=a,TALYX_NATIVE_TEST_PEER=b,
                        TALYX_NATIVE_TEST_SNAPSHOT_REVISION=snapshot["revision"],TALYX_WINDOW_SESSION=session)
                    binary=os.environ.get("TALYX_NATIVE_PANEL_PARTICIPANT_TEST_BINARY")
                    command=[binary,"--ignored","--nocapture"] if binary else ["cargo","test","--release","--locked","-j1","--test","live_panel_participant","--","--ignored","--nocapture"]
                    process=await asyncio.create_subprocess_exec(*command,cwd=ROOT/"crates/talyx_chart_native",env=env)
                    try: assert await asyncio.wait_for(process.wait(),1200)==0
                    finally:
                        if process.returncode is None:
                            process.kill();await process.wait()
                    after=rows()
                    assert await host.workspaces.load(snapshot["snapshotId"])==saved_before
                    assert after.keys()==before.keys() and after[b]==before[b]
                    assert after[a][0]==4 and after[a][2:]==before[a][2:]
                    old=json.loads(before[a][1]);new=json.loads(after[a][1])
                    group=initial["drawingGroup"]
                    old["drawings"][group][0]["points"]=[{"time":60002,"price":10.25},{"time":120030,"price":13.0}]
                    appended=new["drawings"][group].pop()
                    assert appended["id"]=="native-shared-ack-fixture"
                    assert appended["tool"]==record["tool"] and appended["points"]==record["points"]
                    assert old==new, "Chart changed more than reviewed anchors and exact reviewed add"
                    print("PASS actual original Host durable exact Chart edits; peer, saved chart fields and actual Host snapshot hash unchanged.")
        finally:
            server.should_exit=True
            await serving

if __name__=="__main__":
    asyncio.run(main())
