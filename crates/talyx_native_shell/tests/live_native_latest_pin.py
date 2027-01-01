"""Actual Shell-only shared Chart pin integration with original Host/worker.
No standalone Chart algorithm cases, no paid/live provider, no module writes.
"""
from __future__ import annotations
import asyncio
from contextlib import closing
import hashlib
import json
import os
from pathlib import Path
import sqlite3
import sys
import tempfile
from urllib.parse import urlencode
import websockets

ROOT=Path(__file__).resolve().parents[3]
sys.path.insert(0,str(ROOT/"tests/platform"))
from harness import prepare,running,route,window_state
from live_native_chart_embed_pin import market_source
from live_native_chart_module import bridge
from live_native_module_attention import words,until
from PIL import Image,ImageChops
from Xlib import X,display,protocol
from Xlib.ext import xtest

PIN="d104544737c6b0d60ad75fe92e825b7ce8775579"

async def main():
    assert os.environ.get("TALYX_NATIVE_DISPOSABLE_LATEST_PIN")=="yes"
    output=Path(sys.argv[1]);output.mkdir(parents=True,exist_ok=False)
    assert PIN in (ROOT/"crates/talyx_native_shell/Cargo.toml").read_text()
    conn=display.Display();root=conn.screen().root;proc=None
    try:
        with tempfile.TemporaryDirectory(prefix="talyx-latest-pin-") as folder:
            d=Path(folder);official=prepare(d/"modules",("market",))
            entry=official/"market/backend/entry.py";entry.write_text(market_source(entry.read_text(),ROOT,"text"))
            (official/"chart").symlink_to(ROOT/"modules/chart",target_is_directory=True)
            async with running(d,official_root=official,wait=("market","chart")) as p:
                host=p.host;ws=await p.workspace("Plain candle pin fixture")
                chart=await p.call("chart.write_chart",{"operation":{"op":"create","symbol":"okx:BTC/USDT","timeframe":"1m","indicators":[]}},workspace=ws)
                cid,rev=chart["chartId"],chart["revision"]
                await route(p,"chart","POST","/charts/save",ws,{"charts":[{"chartId":cid,"revision":rev}]})
                opaque={"panelType":"chart.main","state":{"version":1,"layout":{"charts":[cid],"active":cid},
                        "revisions":{cid:rev},"keep":[None,{"pinFixture":True}]}}
                saved=await host.workspaces.save({"name":"Plain candle pin fixture","workspace":window_state(
                    {"id":"chart","kind":"module:chart","state":opaque})},ws)
                snap=host.workspaces._snapshot_path(saved["snapshotId"])
                def image():
                    with closing(sqlite3.connect((d/"data/modules/chart/chart.db").as_uri()+"?mode=ro",uri=True)) as db:
                        db.execute("PRAGMA query_only=ON")
                        rows=db.execute("SELECT id,workspace,revision,document,saved_revision,saved_document FROM charts WHERE workspace=? ORDER BY id",(ws,)).fetchall()
                    return snap.read_bytes(),rows
                before=image()
                base=f"ws://127.0.0.1:{p.port}";origin=f"http://127.0.0.1:{p.port}/"
                proc=await asyncio.create_subprocess_exec(os.environ["TALYX_NATIVE_GUI_BINARY"],
                    "--host",base+"/ws/bridge","--origin",origin,"--open-snapshot",saved["snapshotId"],
                    env=dict(os.environ,LIBGL_ALWAYS_SOFTWARE="1"))
                win=await until(lambda:next((w for w in root.query_tree().children
                    if "TALYX" in (w.get_wm_name() or "") and w.get_attributes().map_state==X.IsViewable),None))
                win.set_input_focus(X.RevertToParent,X.CurrentTime)
                owner=await until(lambda:host.workspaces.native_window_owners.get(ws))
                await until(lambda:owner.sequence>=2)
                def capture():
                    g=win.get_geometry();pixels=win.get_image(0,0,g.width,g.height,X.ZPixmap,0xffffffff)
                    im=Image.frombytes("RGB",(g.width,g.height),pixels.data,"raw","BGRX")
                    assert im.size==(1180,760);return im
                async def find(predicate,box=(0,0,1180,760)):
                    try:
                        async with asyncio.timeout(35):
                            while True:
                                im=capture();rows=await asyncio.to_thread(words,im,box)
                                match=predicate(rows)
                                if match:return im,match
                                await asyncio.sleep(.2)
                    except TimeoutError:
                        capture().save(output/"locator-failure.png")
                        raise AssertionError(words(capture(),box))
                async def click(label,box):
                    _,r=await find(lambda rows:next((v for v in rows if v["text"].lower()==label.lower()),None),box)
                    pt=root.translate_coords(win,round(r["x"]+r["w"]/2),round(r["y"]+r["h"]/2))
                    xtest.fake_input(conn,X.MotionNotify,x=pt.x,y=pt.y);xtest.fake_input(conn,X.ButtonPress,1);conn.sync()
                    await asyncio.sleep(.08);xtest.fake_input(conn,X.ButtonRelease,1);conn.sync();await asyncio.sleep(.4)
                async def closed_count(expected):
                    def match(rows):
                        for word in rows:
                            if word["text"]!=str(expected):continue
                            near=[x for x in rows if abs(x["y"]-word["y"])<6 and word["x"]<x["x"]<word["x"]+140]
                            if {"closed","bars"}.issubset({x["text"].lower() for x in near}):return word
                    return (await find(match,(0,160,1180,430)))[0]
                await click("Inspect",(0,175,600,420))
                await click("Open",(0,215,900,440))
                old=await until(lambda:host.workspaces.native_chart_previews.get(ws))
                assert host.workspaces.native_window_owners[ws] is owner and not host.workspaces.sessions
                initial=await closed_count(160)
                assert image()==before
                initial.save(output/"TalyxShell-Stage34-plain-initial.png")
                # Real original fixture provider append: no injected Rust frames,
                # no duplicate Chart algorithm, original worker reduces and emits
                # its actual stream through dedicated native observer.
                assert (await p.call("market.push",{"close":188.25}))["sessions"]>=1
                appended=await closed_count(161)
                appended.save(output/"TalyxShell-Stage34-plain-append.png")
                assert image()==before and host.workspaces.native_chart_previews[ws] is old
                changed=sum(v!=(0,0,0) for v in ImageChops.difference(initial,appended).crop((0,435,1180,745)).getdata())
                assert changed>100,changed
                # Actual underlying bridge interruption; no manually synthesized
                # reset. Push another real synthetic row during reconnect.
                await host.sessions[old.session].socket.close(code=1012)
                await p.call("market.push",{"close":174.5})
                new=await until(lambda:host.workspaces.native_chart_previews.get(ws)
                    if host.workspaces.native_chart_previews.get(ws) not in (None,old) else None)
                assert old.revoked.is_set() and new.session!=old.session and not host.workspaces.sessions
                replacement=await closed_count(162)
                replacement.save(output/"TalyxShell-Stage34-plain-reconnected.png")
                assert image()==before
                # Actual ordinary Chart stream wins and clears native current data.
                b,stamp=await bridge(p)
                try:
                    url=base+f"/m/chart/streams/chart/{cid}?"+urlencode({"talyx-session":stamp["session"],"talyx-workspace":ws})
                    async with websockets.connect(url) as normal:
                        await normal.recv()
                        await until(lambda:new.revoked.is_set())
                        # Both ordinary-window arbitration and ordinary-stream
                        # arbitration revoke the preview; the latter can produce
                        # the original Host's generic refused-connection message.
                        # Require actual stopped/zero closed bars, not a wording guess.
                        revoked=await closed_count(0)
                        text={w["text"].lower() for w in words(revoked,(0,160,1180,430))}
                        assert "stopped" in text and "162" not in text and ("refused" in text or "another" in text)
                        revoked.save(output/"TalyxShell-Stage34-revoked.png")
                finally:await b.close()
                assert image()==before
                close=protocol.event.ClientMessage(window=win,client_type=conn.intern_atom("WM_PROTOCOLS"),
                    data=(32,[conn.intern_atom("WM_DELETE_WINDOW"),X.CurrentTime,0,0,0]))
                win.send_event(close,event_mask=0);conn.sync()
                assert await asyncio.wait_for(proc.wait(),15)==0
                await until(lambda:not host.workspaces.native_chart_previews and not host.workspaces.native_window_owners)
                assert host.workspaces.is_open(ws) and image()==before and not host.workspaces.native_writer_reservations
                assert (await host.workspaces.load(saved["snapshotId"]))["workspace"]["panels"][0]["state"]==opaque
                (output/"proof.json").write_text(json.dumps({"pin":PIN,"source":"actual original Host/official Chart plus deterministic copied Market fixture",
                    "closedBarCounts":[160,161,162],"actualRenderedChartChangedPixels":changed,"observerReconnected":True,
                    "ordinaryPriority":True,"rawSnapshotAndChartRowsUnchanged":True,"noNativeWriter":True,
                    "screenshots":{f.name:hashlib.sha256(f.read_bytes()).hexdigest() for f in output.glob("*.png")}},indent=2)+"\n")
                print("PASS actual shared pinned scene native closed bars 160→161→162, real append/reconnect/ordinary revoke; changed pixels",changed,"raw snapshot and rows unchanged.",flush=True)
    finally:
        if proc and proc.returncode is None:proc.terminate();await proc.wait()
        conn.close()

if __name__=="__main__":asyncio.run(main())
