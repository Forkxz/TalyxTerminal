"""Disposable original Host+official Chart+synthetic Market Indicator editor.
No actual user workspace/provider; original Host creates a fixture baseline snapshot.
Native indicator requests perform no workspace save.
Run from repo root with Host/PyneCore dependencies.
"""
import asyncio
import argparse
import csv
import io
import subprocess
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

async def main(capture=None):
    with tempfile.TemporaryDirectory(prefix="talyx-indicator-editor-") as directory:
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
            workspace=await platform.workspace("Native indicator fixture")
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
                    db_path=root/"data/modules/chart/chart.db"
                    def rows():
                        with closing(sqlite3.connect(db_path.as_uri()+"?mode=ro",uri=True)) as db:
                            db.execute("PRAGMA query_only=ON")
                            return {id:(rev,document,srev,sdoc) for id,rev,document,srev,sdoc in db.execute("SELECT id,revision,document,saved_revision,saved_document FROM charts")}
                    # The original Host computes this baseline content hash, never the native client.
                    panel={"version":1,"layout":{"charts":[a,b],"active":a,"arrangement":"2","opaque":{"fixture":True}},
                           "revisions":{a:1,b:1},"opaqueTop":["keep",3]}
                    snapshot=await platform.call("platform.workspace.save",{"name":"Native indicator fixture",
                         "workspace":window_state({"id":"fixture-panel","kind":"module:chart","state":panel})},workspace=workspace)
                    saved_before=await host.workspaces.load(snapshot["snapshotId"])
                    assert saved_before["revision"]==snapshot["revision"] and len(snapshot["revision"])==64
                    before=rows()
                    env=dict(os.environ,TALYX_NATIVE_DISPOSABLE_HOST="yes",TALYX_NATIVE_TEST_ORIGIN=origin,
                        TALYX_NATIVE_TEST_WORKSPACE=workspace,TALYX_NATIVE_TEST_CHART=a,TALYX_NATIVE_TEST_PEER=b,
                        TALYX_NATIVE_TEST_SNAPSHOT_REVISION=snapshot["revision"],TALYX_WINDOW_SESSION=session)
                    binary=os.environ.get("TALYX_NATIVE_INDICATOR_EDITOR_TEST_BINARY")
                    command=[binary,"--ignored","--nocapture"] if binary else ["cargo","test","--release","--locked","-j1","--test","live_indicator_editor","--","--ignored","--nocapture"]
                    process=await asyncio.create_subprocess_exec(*command,cwd=ROOT/"crates/talyx_chart_native",env=env)
                    try: assert await asyncio.wait_for(process.wait(),1200)==0
                    finally:
                        if process.returncode is None:
                            process.kill();await process.wait()
                    after=rows()
                    assert await host.workspaces.load(snapshot["snapshotId"])==saved_before
                    assert after.keys()==before.keys() and after[b]==before[b]
                    assert after[a][0]==3 and after[a][2:]==before[a][2:]
                    old=json.loads(before[a][1]);new=json.loads(after[a][1])
                    added=new["indicators"].pop()
                    assert added["definition"]=={"source":"builtin","id":"sma"}
                    assert any(v.get("lineWidth")==2 and v.get("color")=="#FF8800FF" for v in added["styles"].values())
                    # Original command application materializes empty active drawing group.
                    if old["drawings"] != new["drawings"]:
                        extra=set(new["drawings"])-set(old["drawings"])
                        assert len(extra)==1 and new["drawings"][next(iter(extra))]==[]
                        old["drawings"][next(iter(extra))]=[]
                    assert old==new, "Unexpected original Chart state change"
                    print("PASS actual original Chart add/settings; peer/saved bytes/Host snapshot unchanged.")
                    if capture:
                        from verify_live_alert_history import actual_gui
                        async def driver(capture_screen, _words, _wait_word, click):
                            from PIL import Image, ImageOps
                            def words():
                                original=capture_screen()
                                scale=3
                                img=ImageOps.autocontrast(ImageOps.invert(original.convert("L"))).resize((original.width*scale,original.height*scale),Image.Resampling.LANCZOS)
                                stream=io.BytesIO();img.save(stream,format="PNG")
                                tsv=subprocess.run(["tesseract","stdin","stdout","--psm","11","tsv"],input=stream.getvalue(),capture_output=True,check=True).stdout.decode()
                                return original,[{"text":v["text"].lower().strip(".,:[]"),"x":int(v["left"])/scale,"y":int(v["top"])/scale,
                                  "w":int(v["width"])/scale,"h":int(v["height"])/scale} for v in csv.DictReader(tsv.splitlines(),delimiter="\t") if v["text"].strip()]
                            async def visible(*parts):
                                image=None
                                try:
                                    async with asyncio.timeout(30):
                                        while True:
                                            image,labels=await asyncio.to_thread(words)
                                            for first in labels:
                                                if first["text"]!=parts[0]:continue
                                                line=sorted((x for x in labels if abs(x["y"]-first["y"])<5),key=lambda x:x["x"])
                                                j=line.index(first)
                                                section=line[j:j+len(parts)]
                                                if [w["text"] for w in section]==list(parts):
                                                    return dict(x=first["x"],y=first["y"],w=section[-1]["x"]+section[-1]["w"]-first["x"],h=max(w["h"] for w in section))
                                            await asyncio.sleep(.3)
                                except TimeoutError:
                                    if image:image.save(capture.with_name(capture.stem+"-debug-"+parts[0]+".png"))
                                    raise
                            await click(await visible("indicators"))
                            await click(await visible("refresh","catalog"))
                            settings=await visible("settings","moving","average","simple")
                            await click(settings)
                            await visible("inputs")
                            await visible("period")
                            capture_screen().save(capture)
                            print("PASS physical native GUI original indicator catalog and persisted instance settings.")
                        await actual_gui(origin,workspace,a,env,None,capture,drive=driver)
                        assert rows()==after and await host.workspaces.load(snapshot["snapshotId"])==saved_before

        finally:
            server.should_exit=True
            await serving

if __name__=="__main__":
    parser=argparse.ArgumentParser();parser.add_argument("--capture",type=Path);args=parser.parse_args()
    asyncio.run(main(args.capture))
