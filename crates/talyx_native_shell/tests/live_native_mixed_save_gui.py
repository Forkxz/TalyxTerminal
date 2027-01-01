"""Actual native mixed Chart + Market local navigation and explicit durable save."""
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
from host.native_dirty_save import read_journal
from live_native_mixed_save_fixture import market_contents
from talyx_sdk.native_save_fence import admission_state,database_receipt,CHART_DATABASE

async def actual_gui(output,mode):
    fault={"abort":"abort_after_database","worker_crash":"hold_after_database"}.get(mode)
    async with fixture(multi=True,save=True,mixed=True,save_fault=fault) as (p,d,authority,approved,saved,before,record):
        ws=approved["workspace"];data=d/"data"
        path=p.host.workspaces._snapshot_path(saved["snapshotId"]);snapshot=path.read_bytes()
        conn=display.Display();root=conn.screen().root;proc=None
        try:
            proc=await asyncio.create_subprocess_exec(os.environ["TALYX_NATIVE_EDITOR_BINARY"],
                f"ws://127.0.0.1:{p.port}/ws/bridge",f"http://127.0.0.1:{p.port}/",saved["snapshotId"],record["id"],"mixed-save-fixture",
                stdin=asyncio.subprocess.PIPE,stdout=asyncio.subprocess.PIPE,env=dict(os.environ,LIBGL_ALWAYS_SOFTWARE="1"))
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
                    capture().save(output/f"locator-{mode}-{label}.png")
                    raise AssertionError((label,words(capture(),box)))
            async def click(label,box=(0,0,1180,400)):
                r=await has(label,box)
                point=root.translate_coords(win,round(r["x"]+r["w"]/2),round(r["y"]+r["h"]/2))
                xtest.fake_input(conn,X.MotionNotify,x=point.x,y=point.y)
                xtest.fake_input(conn,X.ButtonPress,1);conn.sync();await asyncio.sleep(.08)
                xtest.fake_input(conn,X.ButtonRelease,1);conn.sync();await asyncio.sleep(.25)
            def key(name,press=True):
                code=conn.keysym_to_keycode(XK.string_to_keysym(name));assert code,name
                xtest.fake_input(conn,X.KeyPress if press else X.KeyRelease,code)
            def replace_price():
                key("Control_L");key("a");key("a",False);key("Control_L",False)
                for name in ("1","1","9","period","2","5"):key(name);key(name,False)
                conn.sync()
            await has("ready");await has("settled")
            await has("Sources");await click("Watchlists",(0,0,1180,130));await has("Fixture")
            capture().save(output/f"{mode}-market-navigation.png")
            market_before=market_contents(data/"modules/market")
            owner=await until(lambda:p.host.workspaces.native_window_owners.get(ws))
            module=await until(lambda:p.host.workspaces.native_chart_module_owners.get(ws))
            assert module.presentation is owner and module.chart_id==approved["chart"] and authority.used
            await click("Allow");await click("Select");await click("hline");await click("117.0");replace_price()
            await click("Review",(0,150,150,400));await has("Confirm")
            assert rows(data,ws)==before
            await click("Confirm");await has("Verified");await has("settled")
            dirty=rows(data,ws);old_by={r[0]:r for r in before};dirty_by={r[0]:r for r in dirty}
            target=approved["chart"];peer=approved["slots"][1]["chart"]
            assert dirty_by[target][2]==old_by[target][2]+1 and dirty_by[target][4:]==old_by[target][4:] and dirty_by[peer]==old_by[peer]
            assert len(receipts(data,ws))==1
            await click("Prepare");await has("prepared")
            # No store effects from actual shared capture before separately
            # explicit save confirmation via the native button.
            assert rows(data,ws)==dirty and path.read_bytes()==snapshot and admission_state(data)=="clear"
            capture().save(output/f"{mode}-prepared.png")
            # Physical pointer cannot change Market navigation while frozen.
            await click("Sources",(0,35,380,130));await has("Fixture",(0,35,450,135))
            assert rows(data,ws)==dirty and path.read_bytes()==snapshot
            # Exact workspace confirm button, not the earlier drawing outcome
            # sentence which also contains the word "confirm".
            # Choose actual Confirm workspace save button on the same OCR
            # row as the adjacent Cancel workspace save button; not drawing ACK.
            tokens=words(capture(),(0,0,1180,500))
            cancel=next(r for r in tokens if r["text"].lower()=="cancel")
            await click("Confirm",(0,max(0,int(cancel["y"])-10),175,int(cancel["y"]+cancel["h"])+10))
            if mode=="worker_crash":
                await asyncio.wait_for(authority.database_checkpoint.wait(),8)
                os.kill(approved["pid"],9)
                await until(lambda:p.process("chart").endpoint is None or p.process("chart").endpoint.pid!=approved["pid"])
                authority.continue_save.set()
                await has("unknown")
                capture().save(output/"unknown-save-ack.png")
            elif mode=="abort":
                await has("rolled")
                capture().save(output/"aborted-dirty-retained.png")
            else:
                await has("saved")
                # The exact terminal label must also contain verified and
                # receipt, not an earlier generic dirty edit confirmation.
                await has("receipt")
                capture().save(output/"committed-workspace-verified.png")
            j=read_journal(data)
            current=rows(data,ws)
            assert j.intent.capture["marketState"]["area"]=="watchlists"
            assert market_contents(data/"modules/market")==market_before
            if mode=="commit":
                loaded=await p.host.workspaces.load(saved["snapshotId"])
                assert loaded["workspace"]["panels"][1]["state"]["state"]==j.intent.capture["marketState"]
                assert j.phase=="committed" and tuple(current)==j.intent.after_rows and path.read_bytes()==j.intent.after_snapshot
                assert database_receipt(data/CHART_DATABASE)==j.intent.marker("committed") and admission_state(data)=="terminal"
            elif mode=="abort":
                assert j.phase=="aborted" and current==dirty and path.read_bytes()==snapshot
                assert database_receipt(data/CHART_DATABASE)==j.intent.marker("aborted") and admission_state(data)=="terminal"
            else:
                assert j.phase!="committed" and path.read_bytes()==snapshot and admission_state(data)!="clear"
                assert database_receipt(data/CHART_DATABASE)==j.intent.marker()
            event=protocol.event.ClientMessage(window=win,client_type=conn.intern_atom("WM_PROTOCOLS"),
                data=(32,[conn.intern_atom("WM_DELETE_WINDOW"),X.CurrentTime,0,0,0]))
            win.send_event(event,event_mask=0);conn.sync()
            assert await asyncio.wait_for(proc.wait(),15)==0
            out=(await proc.stdout.read()).decode()
            reports=[json.loads(line.removeprefix("FIXTURE_SAVE_RESULT ")) for line in out.splitlines() if line.startswith("FIXTURE_SAVE_RESULT ")]
            if mode=="worker_crash":assert reports==[],reports
            else:
                assert len(reports)==1
                receipt=reports[0]
                assert receipt["operation"]==j.intent.capture["operation"] and receipt["captureSequence"]==j.intent.capture["sequence"]
                assert receipt["panelDigest"]==j.intent.capture["panelDigest"] and receipt["state"]==j.intent.capture["panelState"]
                assert receipt["marketState"]==j.intent.capture["marketState"]
                assert receipt["marketDirtyAfterTerminal"]==(mode=="abort")
                assert receipt["verifiedSavedApplied"]==(mode=="commit") and receipt["dirtyAfterTerminal"]==(mode=="abort")
                assert receipt["workspaceRevision"]== (json.loads(j.intent.after_snapshot)["revision"] if mode=="commit" else saved["revision"])
                assert receipt["saveReceiptHash"]==hashlib.sha256(j.intent.marker(j.phase).encode()).hexdigest()
            assert rows(data,ws)==current and p.host.workspaces.is_open(ws)
            return {"mode":mode,"journalPhase":j.phase,"current":[(r[0],r[2],r[4]) for r in current],
                    "oldSnapshotSHA":hashlib.sha256(snapshot).hexdigest(),"actualSnapshotSHA":hashlib.sha256(path.read_bytes()).hexdigest(),
                    "capturedPanel":j.intent.capture,"receipt":reports,"admission":admission_state(data)}
        finally:
            if proc is not None and proc.returncode is None:proc.terminate();await proc.wait()
            conn.close()

async def main():
    assert os.environ.get("TALYX_NATIVE_DISPOSABLE_EDITOR")=="yes"
    out=Path(sys.argv[1]);out.mkdir(parents=True,exist_ok=False)
    results=[await actual_gui(out,mode) for mode in ("commit","abort")]
    (out/"proof.json").write_text(json.dumps({"chartPin":"693e876c82f1b8c85438c0e3f62ab059f747f140","cases":results,
        "screenshots":{p.name:hashlib.sha256(p.read_bytes()).hexdigest() for p in out.glob("*.png")}},indent=2)+"\n")
    print("PASS actual native mixed Market navigation and complete shared Chart prepare/confirm durable save and rollback.")

if __name__=="__main__":asyncio.run(main())
