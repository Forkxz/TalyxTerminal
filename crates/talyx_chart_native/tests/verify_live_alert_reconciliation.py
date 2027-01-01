"""Actual isolated Host + official Chart worker + native Rust controls/stream.

Run from repository root with Host and the official pure Pine worker dependencies:
 PYTHONPATH="$PWD/sdk:$PWD" python crates/talyx_chart_native/tests/verify_live_alert_reconciliation.py

No user directory, real Market source, notifications, or production route changes.
The test wraps only the actual loopback Host's update response delivery. It never
intercepts the request's real commit, manipulates the worker store, or fabricates
a received record. Synthetic thresholds cannot fire on the fixture Market.
"""
import asyncio
import argparse
import hashlib
import io
import subprocess
from contextlib import closing
from pathlib import Path
import json
import os
import sqlite3
import tempfile

import httpx
import uvicorn
import websockets
from host.app import Host, HostConfig
from host.secrets import MemorySecrets
from host.server import create_app, server_options
from tests.platform.harness import Running, free_port, prepare
from tests.platform.test_window import Window

ROOT = Path(__file__).resolve().parents[3]
MODES = ("http_first", "stream_first", "ack_loss", "stream_loss", "both_loss")
FIELDS = ("target", "conditions", "frequency", "expiresAt", "message", "name", "channels")


class DeliveryFault:
    """Only response delivery is faulted, outside the unmodified real Host."""
    def __init__(self, original, route):
        self.original = original
        self.route = route
        self.mode = ""
        self.gate = None
        self.receipts = []
        self.competitor = None

    async def __call__(self, scope, receive, send):
        if (scope["type"], scope.get("method"), scope.get("path")) != ("http", "POST", "/m/chart/" + self.route) or not self.mode:
            return await self.original(scope, receive, send)
        mode = self.mode
        assert mode in MODES, "unexpected update action"
        request = bytearray()
        response = bytearray()
        start = None
        async def recording_receive():
            msg = await receive()
            if msg["type"] == "http.request":
                request.extend(msg.get("body", b""))
            return msg
        async def delivery(msg):
            nonlocal start
            if msg["type"] == "http.response.start":
                start = msg
                return
            if msg["type"] != "http.response.body":
                return await send(msg)
            response.extend(msg.get("body", b""))
            if msg.get("more_body", False):
                return
            # The original Host/module has already returned the committed record.
            assert start["status"] == 200, response
            payload = json.loads(request)
            record = json.loads(response)
            if self.route == "alerts/create":
                assert set(payload) == {"spec"} and record["revision"] == 1
                assert record["id"].startswith("al-")
            else:
                assert record["id"] == payload["alertId"]
                assert record["revision"] == payload["revision"] + 1
            if self.route == "alerts/state":
                assert set(payload) == {"alertId", "revision", "state"}
                assert record["state"] == payload["state"]
            else:
                assert {k: record[k] for k in FIELDS} == payload["spec"]
            self.receipts.append((mode, payload, record))
            if self.competitor is not None:
                # Independent actual request after committed native creation,
                # before native HTTP reply. Only the disposable fixture.
                await self.competitor(payload, record)
            if mode == "stream_first":
                async with asyncio.timeout(20):
                    while not self.gate.exists():
                        await asyncio.sleep(.01)
            await send(start)
            if mode in ("ack_loss", "both_loss"):
                # A genuine HTTP 200 header with deliberately truncated body.
                # Uvicorn aborts the connection; native must not retry or
                # treat the incomplete body as a successful acknowledgement.
                raise ConnectionAbortedError("fixture dropped committed HTTP response body")
            await send({"type": "http.response.body", "body": bytes(response)})
        return await self.original(scope, recording_receive, delivery)


def db_state(db_path):
    with closing(sqlite3.connect(db_path.as_uri() + "?mode=ro", uri=True)) as db:
        db.execute("PRAGMA query_only=ON")
        objects = {a: (w, raw) for a, w, raw in db.execute(
            "SELECT id,workspace,record FROM objects WHERE kind='alert'")}
        charts = db.execute("SELECT id,workspace,revision,document,saved_revision,saved_document FROM charts ORDER BY id").fetchall()
        fired = db.execute("SELECT COUNT(*) FROM fired").fetchone()[0]
    return objects, charts, fired


def visible_controls(capture, words, click, target):
    """Physical clicks on actual visible labels in an isolated native window."""
    def group(labels, *parts):
        for item in labels:
            if item["text"].strip(".,:").lower() != parts[0].lower():
                continue
            line = sorted([w for w in labels if abs(w["y"]-item["y"])<4], key=lambda w:w["x"])
            j = line.index(item)
            candidate = line[j:j+len(parts)]
            if [q["text"].strip(".,:").lower() for q in candidate] == [x.lower() for x in parts]:
                return dict(x=item["x"],y=item["y"],w=candidate[-1]["x"]+candidate[-1]["w"]-item["x"],h=item["h"])
        return None
    def tight_button(img, parts, labels):
        # Sparse OCR misses some outlined small eframe buttons. Locate actual
        # ink rows in the right rail, then verify exact text on a tightly
        # cropped row with two independent render scales/polarities.
        from PIL import Image, ImageOps
        # Native panel width adapts to content. Anchor to the actual opt-in
        # label instead of a fixed screen/panel width.
        anchors=[w["x"] for w in labels if w["text"].lower()=="allow"]
        left=max(0,round(min(anchors)-20)) if anchors else img.width-280
        right=img.width-8
        band = img.crop((left,250,right,img.height)).convert("L")
        px = band.load()
        active = [sum(px[x,y]>65 for x in range(band.width))>5 for y in range(band.height)]
        runs=[]; start=None
        for y, present in enumerate(active+[False]):
            if present and start is None: start=y
            if not present and start is not None:
                if 7 <= y-start <= 26: runs.append((start,y))
                start=None
        for top,bottom in runs:
            # Outline edge pixels can be recognized as vertical bars.
            # Strip only these margins and require exact full row text.
            cols=[x for x in range(band.width) if any(px[x,y]>65 for y in range(top,bottom))]
            if not cols: continue
            x0=max(0,cols[0]-2); x1=min(band.width,cols[-1]+3)
            expected_chars=len(" ".join(parts))
            if not expected_chars*4 <= x1-x0 <= expected_chars*9: continue
            for pad,inset in [(5,0),(2,3)]:
                crop=band.crop((x0+inset,max(0,top-pad),x1-inset,min(band.height,bottom+pad)))
                reads=[]
                for scale, invert in [(4,False),(4,True),(6,True),(6,False)]:
                    enlarged=ImageOps.autocontrast(ImageOps.invert(crop) if invert else crop).resize((crop.width*scale,crop.height*scale),Image.Resampling.LANCZOS)
                    stream=io.BytesIO(); enlarged.save(stream,format="PNG")
                    read=subprocess.run(["tesseract","stdin","stdout","--psm","7"],input=stream.getvalue(),capture_output=True,check=True).stdout.decode().strip().strip("|[]!").strip()
                    reads.append(read)
                    if len(reads)==1 and read.lower() != " ".join(parts).lower(): break
                    if sum(t.lower()==" ".join(parts).lower() for t in reads)>=2: break
                if sum(t.lower()==" ".join(parts).lower() for t in reads)>=2:
                    print("Exact tight button OCR",reads,(left+x0,250+top,left+x1,250+bottom),flush=True)
                    return dict(x=left+x0,y=250+top,w=x1-x0,h=bottom-top)
        return None
    async def button(*parts):
        img=None; labels=[]
        try:
            async with asyncio.timeout(25):
                while True:
                    img=capture(); labels=await asyncio.to_thread(words,img)
                    item=group(labels,*parts)
                    if not item and parts[0] in ("Review","Confirm","Enter"):
                        item=await asyncio.to_thread(tight_button,img,parts,labels)
                    if item: return item,img,labels
                    await asyncio.sleep(.2)
        except TimeoutError:
            if img is not None:
                path=target.with_name(target.stem+"-debug-"+parts[0]+".png")
                img.save(path)
                print("GUI OCR timeout",parts,labels,path,flush=True)
            raise
    async def click_prefix(*parts):
        btn,_,_=await button(*parts)
        await click(btn)
    return button, click_prefix

async def drive_state_gui(capture, words, wait_word, click, audit, workspace, created, target):
    """Physical clicks on visible labels, only synthetic impossible trigger."""
    button, click_prefix = visible_controls(capture,words,click,target)
    # Only exact button text in the right rail; no blind coordinates.
    start=len(audit.receipts)
    await click_prefix("Allow","pause")
    await click_prefix("Review","Pause","SyntheticGui")
    pause_btn,img,pause_labels=await button("Confirm","pause")
    assert len(audit.receipts)==start
    pause_path=target.with_name(target.stem+"-pause.png")
    pause_path.parent.mkdir(parents=True,exist_ok=True); img.save(pause_path)
    await click(pause_btn)
    async with asyncio.timeout(15):
        while len(audit.receipts)==start: await asyncio.sleep(.1)
    assert audit.receipts[-1][1]=={"alertId":created["id"],"revision":1,"state":"paused"}
    await button("HTTP","accepted","and")
    await click_prefix("Allow","pause")
    await click_prefix("Review","Resume","SyntheticGui")
    resume_btn,img,resume_labels=await button("Confirm","resume")
    assert len(audit.receipts)==start+1
    resume_path=target
    img.save(resume_path)
    await click(resume_btn)
    async with asyncio.timeout(15):
        while len(audit.receipts)==start+1: await asyncio.sleep(.1)
    assert audit.receipts[-1][1]=={"alertId":created["id"],"revision":2,"state":"active"}
    await button("HTTP","accepted","and")
    assert len(audit.receipts)==start+2
    return {"pause_sha256":hashlib.sha256(pause_path.read_bytes()).hexdigest(),
            "resume_sha256":hashlib.sha256(resume_path.read_bytes()).hexdigest(),
            "pause_labels":pause_labels,"resume_labels":resume_labels,
            "requests": [r[1] for r in audit.receipts[start:]]}

async def drive_create_gui(capture, words, wait_word, click, audit, target):
    button,click_prefix=visible_controls(capture,words,click,target)
    start=len(audit.receipts)
    await click_prefix("Allow","new","price","alert")
    # The hint is dim and inside a wide outlined field, which sparse OCR
    # intentionally skips. Anchor to the actual standalone Threshold label,
    # then require exact tight OCR of the observed field before typing.
    from PIL import Image, ImageOps
    def field_read(img,box):
        crop=img.crop(box).convert("L")
        reads=[]
        for invert in (False,True):
            enlarged=ImageOps.autocontrast(ImageOps.invert(crop) if invert else crop).resize((crop.width*4,crop.height*4),Image.Resampling.LANCZOS)
            b=io.BytesIO();enlarged.save(b,format="PNG")
            reads.append(subprocess.run(["tesseract","stdin","stdout","--psm","7"],input=b.getvalue(),capture_output=True,check=True).stdout.decode().strip().strip("|[]!").strip())
        return reads
    async with asyncio.timeout(20):
        while True:
            img=capture(); labels=await asyncio.to_thread(words,img)
            thresholds=[w for w in labels if w["text"].lower()=="threshold"]
            if len(thresholds)>=2:
                anchor=max(thresholds,key=lambda w:w["y"])
                box=(round(anchor["x"]),round(anchor["y"]+15),round(anchor["x"]+180),round(anchor["y"]+37))
                reads=await asyncio.to_thread(field_read,img,box)
                if all(v.lower()=="enter close price" for v in reads): break
            await asyncio.sleep(.2)
    print("Exact input hint OCR",reads,box,flush=True)
    await click(dict(x=box[0],y=box[1],w=box[2]-box[0],h=box[3]-box[1]),"987654.25")
    async with asyncio.timeout(15):
        while True:
            img=capture(); reads=await asyncio.to_thread(field_read,img,box)
            if any("987654.25"==v.rstrip("|").strip() for v in reads): break
            await asyncio.sleep(.2)
    print("Actual typed threshold OCR",reads,flush=True)
    await click_prefix("Review","new","alert")
    confirm,img,labels=await button("Confirm","create")
    assert len(audit.receipts)==start
    target.parent.mkdir(parents=True,exist_ok=True)
    img.save(target)
    await click(confirm)
    async with asyncio.timeout(15):
        while len(audit.receipts)==start: await asyncio.sleep(.1)
    assert len(audit.receipts)==start+1
    await button("HTTP","and","authoritative")
    _,image,result_labels=await button("HTTP","and","authoritative")
    result_path=target.with_name(target.stem+"-confirmed.png")
    image.save(result_path)
    return {"review_sha256":hashlib.sha256(target.read_bytes()).hexdigest(),"confirmed_sha256":hashlib.sha256(result_path.read_bytes()).hexdigest(),
            "review_labels":labels,"confirmed_labels":result_labels,"request":audit.receipts[-1][1],"returned_id":audit.receipts[-1][2]["id"]}

async def main(state_test=False, capture=None, proof=None, gui_only=False, create_test=False):
    with tempfile.TemporaryDirectory(prefix="talyx-chart-alert-reconcile-") as directory:
        root = Path(directory)
        official = prepare(root / "modules", ("market",))
        (official / "chart").symlink_to(ROOT / "modules/chart", target_is_directory=True)
        port = free_port()
        origin = f"http://127.0.0.1:{port}/"
        host = Host(HostConfig(data_dir=root/"data", user_dir=root/"user", port=port,
                               ui_url=origin, official_root=official, only={"market", "chart"},
                               signal_port=0, secrets_store=MemorySecrets()))
        fault = DeliveryFault(create_app(host), "alerts/create" if create_test else "alerts/state" if state_test else "alerts/update")
        server = uvicorn.Server(uvicorn.Config(fault, **server_options(port), access_log=False))
        serving = asyncio.create_task(server.serve())
        try:
            async with asyncio.timeout(30):
                while not server.started:
                    if serving.done():
                        serving.result()
                    await asyncio.sleep(.02)
            platform = Running(host, port)
            await platform.ready("market", "chart")
            workspace = await platform.workspace("native alert fixture")
            foreign = await platform.workspace("foreign native alert fixture")
            async with websockets.connect(f"ws://127.0.0.1:{port}/ws/bridge",
                                          origin=origin.rstrip("/"), proxy=None, max_size=None) as bridge:
                session = (await Window(bridge).start())["session"]
                async with httpx.AsyncClient(timeout=60, trust_env=False) as client:
                    async def post(ws, path, body):
                        result = await client.post(origin+"m/chart/"+path, json=body, headers={
                            "x-talyx-workspace": ws, "x-talyx-session": session})
                        assert result.status_code == 200, result.text
                        return result.json()
                    chart = await post(workspace, "charts/create", {"timeframe": "1m"})
                    doc = chart["document"]
                    assert doc["series"]["timeframe"] == "1m"
                    def spec(name):
                        return {"target": {"kind":"series", "instrument":doc["instrument"], "series":doc["series"]},
                                "conditions":[{"left":{"kind":"price","field":"close"}, "op":"greater",
                                               "right":{"kind":"value","value":987654.0}}],
                                "name":name,"message":"Synthetic isolated test",
                                "frequency":"once_per_bar","channels":{"toast":False,"sound":False,"mobile":False}}
                    other = await post(foreign, "alerts/create", {"spec":spec("foreign untouched")})
                    db_path = root/"data/modules/chart/chart.db"
                    if create_test:
                        peer = await post(workspace,"alerts/create",{"spec":spec("untouched peer")})
                        def objects():
                            with closing(sqlite3.connect(db_path.as_uri()+"?mode=ro",uri=True)) as db:
                                return {(kind,id):(ws,record) for kind,id,ws,record in db.execute("SELECT kind,id,workspace,record FROM objects")}
                        for mode, compete in (() if gui_only else [*( (m,False) for m in MODES),("ack_loss",True)]):
                            label="create-"+mode+("-compete" if compete else "")
                            before, charts_before, fires = db_state(db_path)
                            raw_before=objects()
                            assert fires==0
                            fault.mode=mode
                            fault.gate=root/("gate-"+label)
                            count=len(fault.receipts)
                            unrelated=[]
                            if compete:
                                async def competitor(payload,record):
                                    saved=fault.mode
                                    fault.mode=""
                                    try:
                                        unrelated.append(await post(workspace,"alerts/create",payload))
                                        assert unrelated[-1]["id"]!=record["id"]
                                    finally:
                                        fault.mode=saved
                                fault.competitor=competitor
                            env=dict(os.environ,TALYX_NATIVE_DISPOSABLE_HOST="yes",
                                TALYX_NATIVE_TEST_ORIGIN=origin,TALYX_NATIVE_TEST_WORKSPACE=workspace,
                                TALYX_NATIVE_TEST_CHART=chart["chartId"],TALYX_WINDOW_SESSION=session,
                                TALYX_NATIVE_TEST_ALERT=peer["id"],TALYX_NATIVE_TEST_FOREIGN_ALERT=other["id"],
                                TALYX_NATIVE_TEST_FAULT=mode,TALYX_NATIVE_TEST_GATE=str(fault.gate),
                                TALYX_NATIVE_TEST_CREATE=label,TALYX_NATIVE_TEST_COMPETE="yes" if compete else "no")
                            binary=os.environ.get("TALYX_NATIVE_RECONCILE_TEST_BINARY")
                            command=[binary,"--ignored","--nocapture"] if binary else ["cargo","test","--release","--locked","-j1","--test","live_alert_reconciliation","--","--ignored","--nocapture"]
                            process=await asyncio.create_subprocess_exec(*command,cwd=ROOT/"crates/talyx_chart_native",env=env)
                            try: assert await asyncio.wait_for(process.wait(),600)==0
                            finally:
                                if process.returncode is None:
                                    process.kill()
                                    await process.wait()
                            fault.mode=""
                            fault.competitor=None
                            assert len(fault.receipts)==count+1
                            _,payload,record=fault.receipts[-1]
                            assert payload["spec"]["name"]==label
                            assert payload["spec"]["conditions"][0]["right"]["value"]==987654.25
                            assert payload["spec"]["channels"]["toast"] is False and payload["spec"]["channels"]["sound"] is False and payload["spec"]["channels"]["mobile"] is False
                            after,charts_after,fires=db_state(db_path)
                            ids={record["id"],*(x["id"] for x in unrelated)}
                            assert len(ids)==(2 if compete else 1)
                            assert set(after)-set(before)==ids
                            assert all(after[k]==v for k,v in before.items())
                            raw_after=objects()
                            assert all(raw_after[k]==v for k,v in raw_before.items())
                            assert set(raw_after)-set(raw_before)=={(kind,id) for id in ids for kind in ("alert","alert_pins","alert_drawings")}
                            for id in ids:
                                durable=json.loads(after[id][1])["value"]
                                assert after[id][0]==workspace and durable["revision"]==1
                                assert {k:durable[k] for k in FIELDS}==payload["spec"]
                                assert durable["fireCount"]==0
                            assert charts_after==charts_before and fires==0
                            print(f"verified original durable create {label}, one native request, {len(ids)} new IDs, peers/chart unchanged, zero firings",flush=True)
                        if capture:
                            from verify_live_alert_history import actual_gui
                            gui_ws=await platform.workspace("disposable native GUI create")
                            gui_chart=await post(gui_ws,"charts/create",{"timeframe":"1m"})
                            before,charts_before,fires=db_state(db_path)
                            raw_before=objects()
                            assert fires==0
                            fault.mode="http_first"
                            env=dict(os.environ,TALYX_WINDOW_SESSION=session)
                            async def driver(capture_fn,words,wait_word,click):
                                return await drive_create_gui(capture_fn,words,wait_word,click,fault,capture)
                            evidence=await actual_gui(origin,gui_ws,gui_chart["chartId"],env,fault,capture,drive=driver)
                            fault.mode=""
                            after,charts_after,fires=db_state(db_path)
                            raw_after=objects()
                            id=evidence["returned_id"]
                            assert set(after)-set(before)=={id}
                            assert all(after[k]==v for k,v in before.items())
                            assert all(raw_after[k]==v for k,v in raw_before.items())
                            assert set(raw_after)-set(raw_before)=={(kind,id) for kind in ("alert","alert_drawings","alert_pins")}
                            record=json.loads(after[id][1])["value"]
                            assert record["revision"]==1 and record["fireCount"]==0 and fires==0
                            assert after[id][0]==gui_ws and charts_after==charts_before
                            assert {k:record[k] for k in FIELDS}==evidence["request"]["spec"]
                            assert record["conditions"][0]["right"]["value"]==987654.25 and not any(record["channels"][k] for k in ("toast","sound","mobile"))
                            evidence.update({"actual_original_host":True,"native_gui":True,"fixture_only":True,"peer_and_chart_unchanged":True,"firings":fires})
                            if proof:
                                proof.parent.mkdir(parents=True,exist_ok=True)
                                proof.write_text(json.dumps(evidence,indent=2)+"\n")
                            print("PASS actual GUI explicit creation confirmed exact durable record, zero firings",flush=True)
                        if not gui_only: print("PASS 5 original delivery modes and independent identical create competition.",flush=True)
                        return
                    for mode in (() if gui_only else MODES):
                        created = await post(workspace, "alerts/create", {"spec":spec(mode)})
                        assert created["revision"] == 1
                        initial, charts_before, fires = db_state(db_path)
                        assert fires == 0
                        original_spec = {k:created[k] for k in FIELDS}
                        for desired in ("paused", "active") if state_test else (None,):
                            before, chart_before_step, fires = db_state(db_path)
                            assert chart_before_step == charts_before and fires == 0
                            fault.mode = mode
                            fault.gate = root / ("gate-" + mode + "-" + str(desired))
                            count = len(fault.receipts)
                            env = dict(os.environ, TALYX_NATIVE_DISPOSABLE_HOST="yes",
                                       TALYX_NATIVE_TEST_ORIGIN=origin, TALYX_NATIVE_TEST_WORKSPACE=workspace,
                                       TALYX_NATIVE_TEST_CHART=chart["chartId"], TALYX_WINDOW_SESSION=session,
                                       TALYX_NATIVE_TEST_ALERT=created["id"], TALYX_NATIVE_TEST_FOREIGN_ALERT=other["id"],
                                       TALYX_NATIVE_TEST_FAULT=mode, TALYX_NATIVE_TEST_GATE=str(fault.gate))
                            env.pop("TALYX_NATIVE_TEST_STATE", None)
                            if desired: env["TALYX_NATIVE_TEST_STATE"] = desired
                            binary = os.environ.get("TALYX_NATIVE_RECONCILE_TEST_BINARY")
                            command = [binary, "--ignored", "--nocapture"] if binary else [
                                "cargo", "test", "--release", "--locked", "-j1", "--test", "live_alert_reconciliation",
                                "--", "--ignored", "--nocapture"]
                            process = await asyncio.create_subprocess_exec(*command,
                                cwd=ROOT/"crates/talyx_chart_native", env=env)
                            try:
                                assert await asyncio.wait_for(process.wait(), 600) == 0
                            finally:
                                if process.returncode is None:
                                    process.kill()
                                    await process.wait()
                            assert len(fault.receipts) == count + 1, "native sent more than once"
                            fault.mode = ""
                            got_mode, request, receipt = fault.receipts[-1]
                            expected_revision = 2 if desired == "active" else 1
                            assert got_mode == mode and request["revision"] == expected_revision
                            if desired:
                                assert request == {"alertId":created["id"],"revision":expected_revision,"state":desired}
                                assert {k:receipt[k] for k in FIELDS} == original_spec
                                # Actual original route's stale and foreign scope checks.
                                async def reject(ws, alert_id, revision, target, status):
                                    r = await client.post(origin+"m/chart/alerts/state",
                                        json={"alertId":alert_id,"revision":revision,"state":target},
                                        headers={"x-talyx-workspace":ws,"x-talyx-session":session})
                                    assert r.status_code == status, (r.status_code,r.text)
                                await reject(workspace, created["id"], expected_revision, desired, 409)
                                await reject(workspace, other["id"], 1, "paused", 404)
                            else:
                                assert request["spec"]["conditions"][0]["right"]["value"] == 987654.25
                                before_spec = dict(original_spec)
                                before_spec = json.loads(json.dumps(before_spec))
                                before_spec["conditions"][0]["right"]["value"] = 987654.25
                                assert request["spec"] == before_spec
                            after, charts_after, fires = db_state(db_path)
                            assert after.keys() == before.keys()
                            assert all(after[k] == v for k,v in before.items() if k != created["id"])
                            changed = json.loads(after[created["id"]][1])["value"]
                            assert after[created["id"]][0] == workspace and changed["revision"] == expected_revision + 1
                            assert {k:changed[k] for k in FIELDS} == (original_spec if desired else request["spec"])
                            if desired: assert changed["state"] == desired
                            assert changed["fireCount"] == 0 and fires == 0
                            assert charts_after == charts_before and after[other["id"]] == initial[other["id"]]
                            print(f"verified actual worker durable revision +1 ({mode}, {desired}); one request, unchanged peer/chart, zero firings", flush=True)
                    assert len(fault.receipts) == (0 if gui_only else len(MODES) * (2 if state_test else 1))
                    if capture:
                        assert state_test, "--capture requires --state"
                        from verify_live_alert_history import actual_gui
                        gui_ws=await platform.workspace("disposable native GUI state")
                        gui_chart=await post(gui_ws,"charts/create",{"timeframe":"1m"})
                        gui_doc=gui_chart["document"]
                        doc=gui_doc
                        created=await post(gui_ws,"alerts/create",{"spec":spec("SyntheticGui")})
                        before, charts_before, fires=db_state(db_path)
                        assert fires==0
                        fault.mode="http_first"
                        env=dict(os.environ,TALYX_WINDOW_SESSION=session)
                        async def driver(capture_fn, words, wait_word, click):
                            return await drive_state_gui(capture_fn,words,wait_word,click,fault,gui_ws,created,capture)
                        evidence=await actual_gui(origin,gui_ws,gui_chart["chartId"],env,fault,capture,drive=driver)
                        fault.mode=""
                        after, charts_after, fires=db_state(db_path)
                        assert charts_after==charts_before and fires==0
                        assert after.keys()==before.keys()
                        assert all(after[k]==v for k,v in before.items() if k!=created["id"])
                        actual=json.loads(after[created["id"]][1])["value"]
                        assert actual["revision"]==3 and actual["state"]=="active" and actual["fireCount"]==0
                        assert {k:actual[k] for k in FIELDS}=={k:created[k] for k in FIELDS}
                        evidence.update({"actual_original_host":True,"fixture_only":True,"durable_final_revision":3,
                                         "full_spec_preserved":True,"peers_and_charts_unchanged":True,"firings":fires})
                        print("Real GUI two reviewed state transitions, exact spec and peers/chart preserved",evidence,flush=True)
                        if proof:
                            proof.parent.mkdir(parents=True,exist_ok=True)
                            proof.write_text(json.dumps(evidence,indent=2)+"\n")
            if gui_only:
                print("PASS: actual reviewed GUI pause and resume.", flush=True)
            else:
                print(f"PASS: all five actual Host/native delivery order and failure cases (state={state_test}).", flush=True)
        finally:
            server.should_exit = True
            await serving


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--state", action="store_true", help="test original state route in both directions instead of price")
    parser.add_argument("--create", action="store_true", help="test original create route and competing identical record")
    parser.add_argument("--capture", type=Path)
    parser.add_argument("--proof", type=Path)
    parser.add_argument("--gui-only", action="store_true", help="repeat only isolated GUI acceptance")
    args=parser.parse_args()
    if args.state and args.create: parser.error("choose --state or --create")
    if args.gui_only and not ((args.state or args.create) and args.capture):
        parser.error("--gui-only requires --state and --capture")
    asyncio.run(main(args.state,args.capture,args.proof,args.gui_only,args.create))
