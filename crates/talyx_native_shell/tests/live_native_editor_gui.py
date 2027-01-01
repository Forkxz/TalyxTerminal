"""Real feature-only native eframe editor, original isolated Host/ChartFlow and
Chart43 shared review/ACK. One authenticated disposable change, no Save.
"""
from __future__ import annotations
import asyncio
import hashlib
import json
import os
from pathlib import Path
import sys
from PIL import Image
from Xlib import X,XK,display,protocol
from Xlib.ext import xtest

from live_native_editor_fixture import fixture,rows,receipts
from live_native_module_attention import words,until

async def actual_gui(output,loss=False):
    async with fixture("after_commit" if loss else None) as (p,d,authority,approved,saved,before,record):
        ws=approved["workspace"]
        snapshot=p.host.workspaces._snapshot_path(saved["snapshotId"]).read_bytes()
        conn=display.Display();root=conn.screen().root;proc=None
        try:
            proc=await asyncio.create_subprocess_exec(os.environ["TALYX_NATIVE_EDITOR_BINARY"],
                f"ws://127.0.0.1:{p.port}/ws/bridge",f"http://127.0.0.1:{p.port}/",saved["snapshotId"],record["id"],
                stdin=asyncio.subprocess.PIPE,env=dict(os.environ,LIBGL_ALWAYS_SOFTWARE="1"))
            # Private inherited pipe, never argv/environment/logged.
            proc.stdin.write((authority.ticket+"\n").encode());await proc.stdin.drain();proc.stdin.close()
            win=await until(lambda:next((w for w in root.query_tree().children
                if "Disposable native editor" in (w.get_wm_name() or "") and w.get_attributes().map_state==X.IsViewable),None))
            win.set_input_focus(X.RevertToParent,X.CurrentTime)
            def capture():
                geo=win.get_geometry();raw=win.get_image(0,0,geo.width,geo.height,X.ZPixmap,0xffffffff)
                return Image.frombytes("RGB",(geo.width,geo.height),raw.data,"raw","BGRX")
            async def has(label,box=(0,0,1180,400)):
                try:
                    async with asyncio.timeout(30):
                        while True:
                            tokens=await asyncio.to_thread(words,capture(),box)
                            token=next((r for r in tokens if r["text"].lower().rstrip(";:,.")==label.lower()),None)
                            if token:return token
                            await asyncio.sleep(.2)
                except TimeoutError:
                    capture().save(output/f"locator-{loss}-{label}.png")
                    raise AssertionError((label,words(capture(),box)))
            async def click(label,box=(0,0,1180,400)):
                r=await has(label,box)
                point=root.translate_coords(win,round(r["x"]+r["w"]/2),round(r["y"]+r["h"]/2))
                xtest.fake_input(conn,X.MotionNotify,x=point.x,y=point.y)
                xtest.fake_input(conn,X.ButtonPress,1);conn.sync();await asyncio.sleep(.08)
                xtest.fake_input(conn,X.ButtonRelease,1);conn.sync();await asyncio.sleep(.25)
            def key(name,press=True):
                code=conn.keysym_to_keycode(XK.string_to_keysym(name))
                assert code,name
                xtest.fake_input(conn,X.KeyPress if press else X.KeyRelease,code)
            def replace_price():
                key("Control_L");key("a");key("a",False);key("Control_L",False)
                for name in ("1","1","9","period","2","5"):
                    key(name);key(name,False)
                conn.sync()
            await has("ready")
            owner=await until(lambda:p.host.workspaces.native_window_owners.get(ws))
            module=await until(lambda:p.host.workspaces.native_chart_module_owners.get(ws))
            assert module.presentation is owner and module.chart_id==approved["chart"] and authority.used and not p.host.workspaces.sessions
            capture().save(output/f"{'loss' if loss else 'success'}-mounted.png")
            await click("Allow")
            await click("Select")
            await click("hline")
            # Click the actual text field containing the original fixture price.
            await click("117.0");replace_price();await asyncio.sleep(.3)
            await click("Review",(0,0,1180,400))
            await has("Confirm")
            assert rows(d/"data",ws)==before and not receipts(d/"data",ws)
            capture().save(output/f"{'loss' if loss else 'success'}-review.png")
            await click("Confirm")
            if loss:
                await until(lambda:(d/"checkpoint.json").exists())
                checkpoint=json.loads((d/"checkpoint.json").read_text())
                assert checkpoint["phase"]=="after_commit" and checkpoint["pid"]==approved["pid"]
                os.kill(checkpoint["pid"],9)
                await has("unknown")
                capture().save(output/"loss-outcome-unknown.png")
                assert not any(r["text"].lower()=="verified" for r in words(capture(),(0,0,1180,300)))
            else:
                await has("Verified")
                capture().save(output/"success-confirmed.png")
            actual=rows(d/"data",ws);r=receipts(d/"data",ws)
            assert len(r)==1 and actual[0][2]==before[0][2]+1 and actual[0][4:]==before[0][4:]
            records=[item for group in json.loads(actual[0][3])["drawings"].values() for item in group]
            assert next(item for item in records if item["id"]==record["id"])["points"][0]["price"]==119.25
            assert p.host.workspaces._snapshot_path(saved["snapshotId"]).read_bytes()==snapshot
            event=protocol.event.ClientMessage(window=win,client_type=conn.intern_atom("WM_PROTOCOLS"),
                data=(32,[conn.intern_atom("WM_DELETE_WINDOW"),X.CurrentTime,0,0,0]))
            win.send_event(event,event_mask=0);conn.sync()
            assert await asyncio.wait_for(proc.wait(),15)==0
            await until(lambda:not p.host.workspaces.native_window_owners and not p.host.workspaces.native_chart_module_owners)
            assert rows(d/"data",ws)==actual and p.host.workspaces._snapshot_path(saved["snapshotId"]).read_bytes()==snapshot
            return {"lostAck":loss,"base":before[0][2],"current":actual[0][2],"saved":actual[0][4],"receipt":r[0],
                    "exactPrice":119.25,"snapshotUnchanged":True,"nativeWorkspaceSave":False}
        finally:
            if proc is not None and proc.returncode is None:proc.terminate();await proc.wait()
            conn.close()

async def main():
    assert os.environ.get("TALYX_NATIVE_DISPOSABLE_EDITOR")=="yes"
    out=Path(sys.argv[1]);out.mkdir(parents=True,exist_ok=False)
    result=[await actual_gui(out),await actual_gui(out,True)]
    (out/"proof.json").write_text(json.dumps({"chartPin":"693e876c82f1b8c85438c0e3f62ab059f747f140","cases":result,
        "screenshots":{p.name:hashlib.sha256(p.read_bytes()).hexdigest() for p in out.glob("*.png")}},indent=2)+"\n")
    print("PASS actual shared native editor review and confirmation; actual lost ACK and sticky unknown; snapshot untouched.")

if __name__=="__main__":asyncio.run(main())
