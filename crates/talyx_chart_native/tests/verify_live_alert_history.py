"""Actual isolated Host + original Chart/Store/read-only history route.

From repository root, with original Host/PyneCore fixture dependencies:
  PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_chart_native/tests/verify_live_alert_history.py

--oracle-only verifies original backend paging before a Rust build.
--capture PATH additionally drives the actual native window on Linux Xvfb;
set TALYX_NATIVE_HISTORY_GUI to the exact release executable if necessary.
No notification is delivered; the original Store seeds synthetic history
only in an isolated temporary profile. No production or user profile access.
"""
from __future__ import annotations

import argparse
import asyncio
from contextlib import closing
import csv
import hashlib
import io
import json
import os
from pathlib import Path
import shutil
import socket
import sqlite3
import subprocess
import tempfile
import time

import httpx
import uvicorn
import websockets
from host.app import Host, HostConfig
from host.secrets import MemorySecrets
from host.server import create_app, server_options
from modules.chart.backend.store import Store
from modules.chart.backend.wire import Fired
from tests.platform.harness import Running, free_port, prepare
from tests.platform.test_window import Window

ROOT = Path(__file__).resolve().parents[3]
CRATE = ROOT / "crates/talyx_chart_native"


class ReadAudit:
    """Observe actual private HTTP requests, without changing any reply."""
    def __init__(self, app):
        self.app = app
        self.receipts = []

    async def __call__(self, scope, receive, send):
        if (scope["type"], scope.get("method"), scope.get("path")) != ("http", "POST", "/m/chart/alerts/log"):
            return await self.app(scope, receive, send)
        req, resp = bytearray(), bytearray()
        status = None
        async def recv():
            message = await receive()
            if message["type"] == "http.request":
                req.extend(message.get("body", b""))
            return message
        async def output(message):
            nonlocal status
            if message["type"] == "http.response.start":
                status = message["status"]
            if message["type"] == "http.response.body":
                resp.extend(message.get("body", b""))
                if not message.get("more_body", False):
                    headers = dict(scope["headers"])
                    self.receipts.append({
                        "workspace": headers[b"x-talyx-workspace"].decode(),
                        "query": json.loads(req), "status": status,
                        "page": json.loads(resp),
                    })
            await send(message)
        return await self.app(scope, recv, output)


def db_state(path):
    with closing(sqlite3.connect(path.as_uri() + "?mode=ro", uri=True)) as db:
        db.execute("PRAGMA query_only=ON")
        return {table: db.execute(f"SELECT * FROM {table} ORDER BY {order}").fetchall()
                for table, order in (("charts","id"), ("objects","kind,id"), ("fired","seq"))}


def sha_json(value):
    return hashlib.sha256(json.dumps(value, separators=(",",":"),sort_keys=True).encode()).hexdigest()


def seed_store(db_path, workspace, foreign, a, b, c, instrument):
    """Original Store only: no evaluator or notification invocation."""
    base = int(time.time() * 1000) - 60_000
    store = Store(db_path)
    def row(id, alert, ws, offset, label, legacy=False):
        at = base + offset
        record = dict(id=id, alertId=alert, alertName=label, timeframe="1m",
                      at=at, barTime=at-500, instrumentId=instrument,
                      symbol="SYNTH-HISTORY", message=f"Recorded fixture {id}",
                      value=124.5, delivered={"toast":"sent","sound":"failed"})
        if legacy:
            record.pop("alertName")
            record.pop("timeframe")
        Fired.model_validate(record)
        store.add_fired(ws,record,"synthetic-not-fired")
    try:
        row("fixture-history-a1",a,workspace,6000,"Historical A")
        row("fixture-history-b1",b,workspace,5000,"Historical B")
        row("fixture-history-a2",a,workspace,4000,"Historical A")
        row("fixture-history-b2",b,workspace,3000,"Historical B")
        row("fixture-history-a3",a,workspace,2000,"Historical A")
        # The genuine backend has an exclusive timestamp cursor. At a page
        # boundary one of these ties is naturally omitted by a subsequent
        # page; never infer an extra record or claim lossless pagination.
        row("fixture-history-b3",b,workspace,1000,"Historical B")
        row("fixture-history-b4",b,workspace,1000,"Historical B")
        row("fixture-history-a4",a,workspace,500,"",legacy=True)
        row("fixture-history-cleared",a,workspace,8000,"Cleared")
        assert store.clear_fired(workspace,"fixture-history-cleared")==1
        row("fixture-history-foreign",c,foreign,9000,"Foreign workspace")
    finally:
        store.close()


async def actual_gui(origin, workspace, chart, env, audit, target, drive=None):
    """Native eframe surface in isolated Xvfb, shared with disposable state
    test. Pixel OCR and XTEST only; no hidden-widget state or render mock.
    Default driver exercises only the two history buttons."""
    from Xlib import X, display
    from Xlib.ext import xtest
    from PIL import Image, ImageOps
    requested = os.environ.get("TALYX_NATIVE_HISTORY_XVFB") or shutil.which("Xvfb")
    if not requested:
        raise RuntimeError("Set TALYX_NATIVE_HISTORY_XVFB for actual GUI acceptance")
    # Private authenticated TCP X11 in a sandbox that may disable UNIX
    # sockets. Pick a free local display and require the exact new server's
    # private cookie; do not reuse another application's display.
    def available(i):
        if Path(f"/tmp/.X{i}-lock").exists():
            return False
        try:
            with socket.socket() as probe:
                probe.bind(("127.0.0.1",6000+i))
                return True
        except OSError:
            return False
    index=next(i for i in range(121,181) if available(i))
    name=f"127.0.0.1:{index}"
    authdir=tempfile.TemporaryDirectory(prefix="talyx-history-xauth-")
    auth=str(Path(authdir.name)/"authority")
    os.close(os.open(auth,os.O_CREAT|os.O_EXCL|os.O_WRONLY,0o600))
    subprocess.run(["xauth","-f",auth,"add",name,"MIT-MAGIC-COOKIE-1",os.urandom(16).hex()],check=True)
    previous_authority=os.environ.get("XAUTHORITY")
    os.environ["XAUTHORITY"]=auth
    xserver=None
    proc=None
    conn=None
    try:
        xserver=await asyncio.create_subprocess_exec(requested,f":{index}","-screen","0","1440x900x24",
            "-nolisten","unix","-nolisten","local","-listen","tcp","-auth",auth,
            stdout=asyncio.subprocess.DEVNULL,stderr=asyncio.subprocess.DEVNULL)
        async with asyncio.timeout(10):
            while conn is None:
                assert xserver.returncode is None
                try: conn=display.Display(name)
                except Exception: await asyncio.sleep(.1)
        binary=Path(os.environ.get("TALYX_NATIVE_HISTORY_GUI", CRATE/"target/release/talyx-chart-native"))
        assert binary.is_file()
        proc=await asyncio.create_subprocess_exec(str(binary),"--live",origin,workspace,chart,
            env=dict(env,DISPLAY=name,XAUTHORITY=auth,LIBGL_ALWAYS_SOFTWARE="1"))
        async with asyncio.timeout(25):
            root=conn.screen().root
            while True:
                windows=[w for w in root.query_tree().children
                         if "Native Chart" in (w.get_wm_name() or "")
                         and w.get_attributes().map_state==X.IsViewable]
                if windows:
                    win=windows[0]; break
                assert proc.returncode is None
                await asyncio.sleep(.15)
        win.set_input_focus(X.RevertToParent,X.CurrentTime)
        def capture():
            g=win.get_geometry()
            snap=win.get_image(0,0,g.width,g.height,X.ZPixmap,0xffffffff)
            return Image.frombytes("RGB",(g.width,g.height),snap.data,"raw","BGRX")
        def words(image):
            # Use actual right panel pixels, only light OCR transformation.
            left=max(0,image.width-320); scale=4
            crop=ImageOps.invert(image.crop((left,35,image.width,image.height)).convert("L")
                .resize(((image.width-left)*scale,(image.height-35)*scale),Image.Resampling.LANCZOS))
            stream=io.BytesIO(); crop.save(stream,format="PNG")
            text=subprocess.run(["tesseract","stdin","stdout","--psm","11","tsv"],input=stream.getvalue(),
                                capture_output=True,check=True).stdout.decode()
            return [{"text":v["text"],"x":left+int(v["left"])/scale,"y":35+int(v["top"])/scale,
                     "w":int(v["width"])/scale,"h":int(v["height"])/scale}
                    for v in csv.DictReader(text.splitlines(),delimiter="\t") if v["text"].strip()]
        def find(items,label):
            return next((w for w in items if w["text"].lower().strip(".,:")==label.lower()),None)
        async def wait_word(label):
            image=None; ws=[]
            try:
                async with asyncio.timeout(20):
                    while True:
                        assert proc.returncode is None
                        image=capture(); ws=await asyncio.to_thread(words,image)
                        result=find(ws,label)
                        if result: return result,image,ws
                        await asyncio.sleep(.25)
            except TimeoutError:
                if image:
                    debug=target.with_name(f"{target.stem}-debug-{label}.png")
                    image.save(debug)
                    print("Actual GUI recognition timeout",label,ws,debug,flush=True)
                raise
        async def click(w, text=None):
            p=root.translate_coords(win,round(w["x"]+w["w"]/2),round(w["y"]+w["h"]/2))
            xtest.fake_input(conn,X.MotionNotify,x=p.x,y=p.y)
            xtest.fake_input(conn,X.ButtonPress,1); conn.sync(); await asyncio.sleep(.13)
            xtest.fake_input(conn,X.ButtonRelease,1); conn.sync(); await asyncio.sleep(.35)
            if text is not None:
                from Xlib import XK
                assert text and all(c in "0123456789.-" for c in text)
                for char in text:
                    key=conn.keysym_to_keycode(XK.string_to_keysym({"-":"minus",".":"period"}.get(char,char)))
                    assert key
                    xtest.fake_input(conn,X.KeyPress,key); xtest.fake_input(conn,X.KeyRelease,key)
                    conn.sync(); await asyncio.sleep(.06)
                await asyncio.sleep(.3)
        if drive is not None:
            return await drive(capture, words, wait_word, click)
        history,_,_=await wait_word("History")
        await click(history)
        # A sparse-page OCR pass can miss enabled button text while
        # detecting the adjacent disabled "Load older" label. Verify the
        # actual neighboring button with tightly cropped single-line OCR
        # before any click, using measured label coordinates (no mocked UI).
        load,image,labels=await wait_word("Load")
        stored=max((w for w in labels if w["text"].lower()=="stored" and w["y"]<load["y"]),
                   key=lambda w:w["y"])
        box=(round(stored["x"]+3),round(load["y"]-1),round(load["x"]-16),
             round(load["y"]+load["h"]+2))
        def narrow_refresh():
            crop=image.crop(box).convert("L")
            texts=[]
            for scale in (4,6):
                for invert in (False,True):
                    scaled=crop.resize((crop.width*scale,crop.height*scale),Image.Resampling.LANCZOS)
                    scaled=ImageOps.autocontrast(ImageOps.invert(scaled) if invert else scaled)
                    stream=io.BytesIO();scaled.save(stream,format="PNG")
                    got=subprocess.run(["tesseract","stdin","stdout","--psm","7"],input=stream.getvalue(),
                                       capture_output=True,check=True).stdout.decode().strip()
                    texts.append(got)
            return texts
        reads=await asyncio.to_thread(narrow_refresh)
        assert sum(t.lower()=="refresh history" for t in reads)>=2,(reads,box)
        print("Actual visible Refresh history button tight OCR",reads,box,flush=True)
        refresh=dict(x=box[0],y=box[1],w=box[2]-box[0],h=box[3]-box[1])
        start=len(audit.receipts)
        await click(refresh)
        async with asyncio.timeout(20):
            while len(audit.receipts)==start:
                assert proc.returncode is None
                await asyncio.sleep(.1)
        observed=audit.receipts[start:]
        assert len(observed)==1 and observed[0]["workspace"]==workspace and observed[0]["status"]==200
        assert observed[0]["query"]=={"alertId":None,"before":None,"limit":100}
        assert len(observed[0]["page"]["events"])==8
        _,image,labels=await wait_word("Triggered")
        target.parent.mkdir(parents=True,exist_ok=True)
        image.save(target)
        assert find(labels,"Stored") and find(labels,"Historical"), labels
        assert find(labels,"read-only") or find(labels,"readonly") or (find(labels,"read") and find(labels,"only")), labels
        assert find(labels,"8") and find(labels,"UTC") and find(labels,"failed") and find(labels,"sent"), labels
        print("Actual native GUI read-only stored history display, eight original stored events; one scoped request",flush=True)
        return {"image_sha256":hashlib.sha256(target.read_bytes()).hexdigest(),"labels":labels,
                "refresh_button_tight_ocr":reads,"refresh_button_box":box}
    finally:
        if conn: conn.close()
        if proc and proc.returncode is None:
            proc.terminate()
            await proc.wait()
        if xserver and xserver.returncode is None:
            xserver.terminate()
            await xserver.wait()
        if previous_authority is None:
            os.environ.pop("XAUTHORITY",None)
        else:
            os.environ["XAUTHORITY"]=previous_authority
        authdir.cleanup()


async def main(args):
    with tempfile.TemporaryDirectory(prefix="talyx-chart-alert-history-") as directory:
        root=Path(directory)
        official=prepare(root/"modules",("market",))
        (official/"chart").symlink_to(ROOT/"modules/chart",target_is_directory=True)
        port=free_port()
        origin=f"http://127.0.0.1:{port}/"
        host=Host(HostConfig(data_dir=root/"data",user_dir=root/"user",port=port,ui_url=origin,
                             official_root=official,only={"market","chart"},signal_port=0,
                             secrets_store=MemorySecrets()))
        audit=ReadAudit(create_app(host))
        server=uvicorn.Server(uvicorn.Config(audit,**server_options(port),access_log=False))
        serving=asyncio.create_task(server.serve())
        try:
            async with asyncio.timeout(30):
                while not server.started:
                    if serving.done(): serving.result()
                    await asyncio.sleep(.02)
            platform=Running(host,port)
            await platform.ready("market","chart")
            workspace=await platform.workspace("isolated history")
            foreign=await platform.workspace("foreign isolated history")
            async with websockets.connect(f"ws://127.0.0.1:{port}/ws/bridge",origin=origin.rstrip("/"),
                                          proxy=None,max_size=None) as bridge:
                session=(await Window(bridge).start())["session"]
                async with httpx.AsyncClient(timeout=60,trust_env=False) as client:
                    async def post(ws,path,body):
                        resp=await client.post(origin+"m/chart/"+path,json=body,headers={
                            "x-talyx-workspace":ws,"x-talyx-session":session})
                        assert resp.status_code==200,(resp.status_code,resp.text)
                        return resp.json()
                    chart=await post(workspace,"charts/create",{"timeframe":"1m"})
                    doc=chart["document"]
                    def spec(name):
                        return {"target":{"kind":"series","instrument":doc["instrument"],"series":doc["series"]},
                                "conditions":[{"left":{"kind":"price","field":"close"},"op":"greater",
                                               "right":{"kind":"value","value":987654.0}}],
                                "name":name,"message":"Synthetic isolated fixture",
                                "frequency":"once_per_bar","channels":{"toast":False,"sound":False,"mobile":False}}
                    a=(await post(workspace,"alerts/create",{"spec":spec("Current A")}))["id"]
                    b=(await post(workspace,"alerts/create",{"spec":spec("Current B")}))["id"]
                    c=(await post(foreign,"alerts/create",{"spec":spec("Foreign")}))["id"]
                    db_path=root/"data/modules/chart/chart.db"
                    seed_store(db_path,workspace,foreign,a,b,c,doc["instrument"]["instrumentId"])
                    before=db_state(db_path)
                    assert len(before["fired"])==10
                    queries=[]
                    async def get_pages(filter):
                        cursor=None
                        accumulated=[]
                        while True:
                            body={"alertId":filter,"before":cursor,"limit":3}
                            page=await post(workspace,"alerts/log",body)
                            ids=[e["id"] for e in page["events"]]
                            accumulated.extend(ids)
                            queries.append({"filter":filter,"before":cursor,"older":cursor is not None,
                                            "page":page,"accumulated":accumulated.copy()})
                            if page["next"] is None: break
                            assert page["events"] and (cursor is None or page["next"]<cursor)
                            cursor=page["next"]
                        return accumulated
                    all_ids=await get_pages(None)
                    # Exactly one tied event omitted by original exclusive cursor.
                    assert len(all_ids)==7 and len(set(all_ids)&{"fixture-history-b3","fixture-history-b4"})==1
                    assert "fixture-history-cleared" not in all_ids and "fixture-history-foreign" not in all_ids
                    a_ids=await get_pages(a)
                    assert a_ids==["fixture-history-a1","fixture-history-a2","fixture-history-a3","fixture-history-a4"]
                    assert await get_pages(c)==[]
                    other=await post(foreign,"alerts/log",{"limit":100})
                    assert [e["id"] for e in other["events"]]==["fixture-history-foreign"]
                    full=await post(workspace,"alerts/log",{"limit":100})
                    assert len(full["events"])==8
                    legacy=next(e for e in full["events"] if e["id"]=="fixture-history-a4")
                    assert legacy["alertName"]=="Current A" and legacy["timeframe"]=="1m"
                    snap=next(e for e in full["events"] if e["id"]=="fixture-history-a1")
                    assert snap["alertName"]=="Historical A" and snap["timeframe"]=="1m"
                    assert db_state(db_path)==before
                    print("Original Host paging oracle PASS, 8 local non-cleared records, 7 via exclusive tied cursor, filtered 4, foreign excluded",flush=True)
                    if args.oracle_only: return
                    path=root/"history-oracle.json"
                    path.write_text(json.dumps({"foreign":c,"queries":queries}))
                    env=dict(os.environ,TALYX_NATIVE_DISPOSABLE_HOST="yes",TALYX_NATIVE_TEST_ORIGIN=origin,
                             TALYX_NATIVE_TEST_WORKSPACE=workspace,TALYX_NATIVE_TEST_CHART=chart["chartId"],
                             TALYX_WINDOW_SESSION=session,TALYX_NATIVE_TEST_LOG_ORACLE=str(path))
                    start=len(audit.receipts)
                    binary=os.environ.get("TALYX_NATIVE_HISTORY_TEST_BINARY")
                    command=([binary,"--ignored","--nocapture"] if binary else
                             ["cargo","test","--release","--locked","-j1","--test","live_alert_history","--","--ignored","--nocapture"])
                    process=await asyncio.create_subprocess_exec(*command,cwd=CRATE,env=env)
                    try: assert await asyncio.wait_for(process.wait(),1200)==0
                    finally:
                        if process.returncode is None:
                            process.kill()
                            await process.wait()
                    native=audit.receipts[start:]
                    assert len(native)==len(queries) and all(r["workspace"]==workspace for r in native)
                    assert [r["page"] for r in native]==[q["page"] for q in queries]
                    assert db_state(db_path)==before
                    screenshot=None
                    if args.capture:
                        screenshot=await actual_gui(origin,workspace,chart["chartId"],env,audit,args.capture)
                        assert db_state(db_path)==before
                    evidence={"actual_original_route":True,"native_pages":len(native),"seeding":"original Store.add_fired; synthetic, no notification",
                              "total_local_visible":8,"timestamp_tie_cursor_visible":7,"filtered":4,
                              "foreign_excluded":True,"cleared_excluded":True,"raw_db_before_sha256":sha_json(before),
                              "raw_db_after_sha256":sha_json(db_state(db_path)),"screenshot":screenshot}
                    if args.proof:
                        args.proof.parent.mkdir(parents=True,exist_ok=True)
                        args.proof.write_text(json.dumps(evidence,indent=2)+"\n")
                    print("PASS native historical log, exact original records/cursor, unchanged raw DB",evidence,flush=True)
        finally:
            server.should_exit=True
            await serving


if __name__=="__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--oracle-only",action="store_true")
    parser.add_argument("--capture",type=Path)
    parser.add_argument("--proof",type=Path)
    asyncio.run(main(parser.parse_args()))
