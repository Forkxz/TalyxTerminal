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
from live_native_mixed_save_fixture import market_evidence,verify_market
from talyx_sdk.native_save_fence import admission_state,database_receipt,CHART_DATABASE

async def actual_gui(output,mode,main_dock=False):
    fault={"abort":"abort_after_database","worker_crash":"hold_after_database","pending_close":"hold_after_database"}.get(mode)
    async with fixture(multi=True,save=True,mixed=True,save_fault=fault,main_dock=main_dock) as (p,d,authority,approved,saved,before,record):
        ws=approved["workspace"];data=d/"data"
        path=p.host.workspaces._snapshot_path(saved["snapshotId"]);snapshot=path.read_bytes()
        conn=display.Display();root=conn.screen().root;proc=None
        try:
            url=f"ws://127.0.0.1:{p.port}/ws/bridge";origin=f"http://127.0.0.1:{p.port}/"
            args=("--host",url,"--origin",origin,"--open-snapshot",saved["snapshotId"],"--disposable-mixed-editor",record["id"]) if main_dock else (
                url,origin,saved["snapshotId"],record["id"],"mixed-save-fixture")
            binary=os.environ["TALYX_NATIVE_SHELL_BINARY" if main_dock else "TALYX_NATIVE_EDITOR_BINARY"]
            proc=await asyncio.create_subprocess_exec(binary,*args,
                stdin=asyncio.subprocess.PIPE,stdout=asyncio.subprocess.PIPE,env=dict(os.environ,LIBGL_ALWAYS_SOFTWARE="1"))
            proc.stdin.write((authority.ticket+"\n").encode());await proc.stdin.drain();proc.stdin.close()
            win=await until(lambda:next((w for w in root.query_tree().children
                if ("Native Shell Preview" if main_dock else "Disposable native editor") in (w.get_wm_name() or "")
                and w.get_attributes().map_state==X.IsViewable),None))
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
            async def click_at(x,y):
                point=root.translate_coords(win,round(x),round(y))
                xtest.fake_input(conn,X.MotionNotify,x=point.x,y=point.y)
                xtest.fake_input(conn,X.ButtonPress,1);conn.sync();await asyncio.sleep(.08)
                xtest.fake_input(conn,X.ButtonRelease,1);conn.sync();await asyncio.sleep(.25)
            async def click(label,box=(0,0,1180,400)):
                r=await has(label,box)
                await click_at(r["x"]+r["w"]/2,r["y"]+r["h"]/2)
            def wm_close():
                event=protocol.event.ClientMessage(window=win,client_type=conn.intern_atom("WM_PROTOCOLS"),
                    data=(32,[conn.intern_atom("WM_DELETE_WINDOW"),X.CurrentTime,0,0,0]))
                win.send_event(event,event_mask=0);conn.sync()
            dialog=(300,230,880,590)
            async def departure_button(word=None,stay=False):
                title=await has("workspace?",dialog)
                # Actual 1180x760 centered native dialog. The two button
                # controls are immediately below the warning. Use the
                # right button label to locate its row; focus/hover on
                # Stay can obscure its OCR despite the visible text.
                body=(516,int(title["y"]+title["h"]+38),805,530)
                leave=await has("Leave",body)
                row=(516,max(0,int(leave["y"])-8),805,int(leave["y"]+leave["h"])+8)
                if word:await has(word,row)
                await click_at(440 if stay else leave["x"]+leave["w"]/2,
                               leave["y"]+leave["h"]/2)
            async def choose_leave(word):await departure_button(word)
            async def close_confirmed(word=None):
                wm_close()
                if word is not None:
                    await has("workspace?",dialog)
                    assert proc.returncode is None
                    await choose_leave(word)
                assert await asyncio.wait_for(proc.wait(),15)==0
            def key(name,press=True):
                code=conn.keysym_to_keycode(XK.string_to_keysym(name));assert code,name
                xtest.fake_input(conn,X.KeyPress if press else X.KeyRelease,code)
            def replace_price():
                key("Control_L");key("a");key("a",False);key("Control_L",False)
                for name in ("1","1","9","period","2","5"):key(name);key(name,False)
                conn.sync()
            if main_dock:
                await has("ready",(20,250,650,286));await has("settled",(20,325,350,365))
                market_box=(920,260,1165,415)
                await has("Sources",market_box)
                if mode!="clean_close":
                    await click_at(1050,306);await has("Fixture",market_box)
            else:
                await has("ready",(0,0,1180,650));await has("settled",(0,0,1180,650))
                market_box=(0,0,1180,130)
                await has("Sources",market_box);await click("Watchlists",market_box);await has("Fixture",market_box)
            capture().save(output/f"{mode}-market-navigation.png")
            market_before=market_evidence(data/"modules/market")
            owner=await until(lambda:p.host.workspaces.native_window_owners.get(ws))
            module=await until(lambda:p.host.workspaces.native_chart_module_owners.get(ws))
            assert module.presentation is owner and module.chart_id==approved["chart"] and authority.used
            if mode=="clean_close":
                await close_confirmed()
                await until(lambda:owner.revoked.is_set() or ws not in p.host.workspaces.native_window_owners)
                await until(lambda:module.revoked.is_set() or ws not in p.host.workspaces.native_chart_module_owners)
                assert rows(data,ws)==before and path.read_bytes()==snapshot and admission_state(data)=="clear"
                assert not receipts(data,ws)
                verify_market(data/"modules/market",market_before)
                print("PASS clean native WM close without prompt or writes",flush=True)
                return {"mode":mode,"cleanClosed":True,"rowsUnchanged":True}
            if mode in ("ordinary","navigate"):
                from live_native_chart_module import bridge
                import websockets
                from urllib.parse import urlencode
                if mode=="navigate":
                    await click("Home",(0,0,500,120))
                    await choose_leave("without")
                    await until(lambda:owner.revoked.is_set() or ws not in p.host.workspaces.native_window_owners)
                else:
                    # A real ordinary window is not blocked by the local
                    # unsaved-departure dialog or its native owner.
                    wm_close();await has("without",dialog)
                    capture().save(output/"ordinary-before-revocation.png")
                ordinary,stamp=await bridge(p)
                try:
                    url=f"ws://127.0.0.1:{p.port}/m/chart/streams/chart/{approved['chart']}?"+urlencode(
                        {"talyx-session":stamp["session"],"talyx-workspace":ws})
                    async with websockets.connect(url) as normal:
                        await asyncio.wait_for(normal.recv(),8)
                        await until(lambda:owner.revoked.is_set() or ws not in p.host.workspaces.native_window_owners)
                        await until(lambda:module.revoked.is_set() or ws not in p.host.workspaces.native_chart_module_owners)
                        if mode=="ordinary":
                            await has("unknown",dialog)
                        capture().save(output/f"{mode}-scope-retired.png")
                        assert rows(data,ws)==before and path.read_bytes()==snapshot and admission_state(data)=="clear"
                        verify_market(data/"modules/market",market_before)
                finally:await ordinary.close()
                if mode=="ordinary":
                    await choose_leave("unknown")
                    assert await asyncio.wait_for(proc.wait(),15)==0
                else:await close_confirmed()
                print("PASS actual main Dock scope retirement",mode,flush=True)
                return {"mode":mode,"mainDock":True,"retired":True,"admission":"clear"}
            controls=(20,245,900,600) if main_dock else (0,0,1180,400)
            if main_dock:await click_at(32,299)
            else:await click("Allow",controls)
            if main_dock:
                # Actual fixed main 1180x760 window: visible Select drawing
                # button observed at x250..376,y285..314 in saved Dock.
                await click_at(313,299)
            else:await click("Select",controls)
            await click("hline",(240,280,540,460) if main_dock else controls)
            await click("117.0",(300,290,700,480) if main_dock else controls);replace_price()
            await click("Review",(20,300,180,480) if main_dock else (0,150,150,400))
            await has("Confirm",controls)
            assert rows(data,ws)==before
            await click("Confirm",controls);await has("Verified",controls);await has("settled",controls)
            dirty=rows(data,ws);old_by={r[0]:r for r in before};dirty_by={r[0]:r for r in dirty}
            target=approved["chart"];peer=approved["slots"][1]["chart"]
            assert dirty_by[target][2]==old_by[target][2]+1 and dirty_by[target][4:]==old_by[target][4:] and dirty_by[peer]==old_by[peer]
            assert len(receipts(data,ws))==1
            if main_dock:
                # Actual confirmed Dock state screenshot: Prepare workspace save
                # button x25..187/y403..431; exact Host dirty rows verified above.
                await click_at(106,417)
            else:await click("Prepare",controls)
            await has("prepared",controls)
            # No store effects from actual shared capture before separately
            # explicit save confirmation via the native button.
            assert rows(data,ws)==dirty and path.read_bytes()==snapshot and admission_state(data)=="clear"
            capture().save(output/f"{mode}-prepared.png")
            # Physical pointer cannot change Market navigation while frozen.
            if main_dock:await click_at(969,306)
            else:await click("Sources",market_box)
            await has("Fixture",market_box)
            assert rows(data,ws)==dirty and path.read_bytes()==snapshot
            if mode in ("dirty_close","dirty_navigate","dirty_tab"):
                def check_dirty():
                    assert proc.returncode is None
                    assert rows(data,ws)==dirty and path.read_bytes()==snapshot and admission_state(data)=="clear"
                    verify_market(data/"modules/market",market_before)
                    assert len(receipts(data,ws))==1
                async def request():
                    if mode=="dirty_close":wm_close()
                    elif mode=="dirty_navigate":await click("Home",(0,0,500,120))
                    else:
                        # Actual native workspace tab close: find its exact
                        # small × control, measured in genuine Dock screenshot.
                        await click_at(199,89)
                await request();await has("without",dialog);check_dirty()
                capture().save(output/f"{mode}-dirty-warning.png")
                await departure_button("without",stay=True);await has("prepared",controls);check_dirty()
                await request();await choose_leave("without")
                if mode!="dirty_close":
                    await until(lambda:owner.revoked.is_set() or ws not in p.host.workspaces.native_window_owners)
                    await close_confirmed()
                else:assert await asyncio.wait_for(proc.wait(),15)==0
                await until(lambda:owner.revoked.is_set() or ws not in p.host.workspaces.native_window_owners)
                await until(lambda:module.revoked.is_set() or ws not in p.host.workspaces.native_chart_module_owners)
                assert rows(data,ws)==dirty and path.read_bytes()==snapshot and admission_state(data)=="clear"
                verify_market(data/"modules/market",market_before)
                print("PASS actual prepared dirty departure + stay + explicit leave",mode,flush=True)
                return {"mode":mode,"savedSnapshotUnchanged":True,"dirtyCurrentRetained":True,"stillClear":True}
            # Exact workspace confirm button, not the earlier drawing outcome
            # sentence which also contains the word "confirm".
            # Choose actual Confirm workspace save button on the same OCR
            # row as the adjacent Cancel workspace save button; not drawing ACK.
            tokens=words(capture(),(20,260,440,600) if main_dock else (0,0,1180,650))
            cancel=next(r for r in tokens if r["text"].lower()=="cancel")
            await click("Confirm",(0,max(0,int(cancel["y"])-10),230,int(cancel["y"]+cancel["h"])+10))
            if mode=="pending_close":
                await asyncio.wait_for(authority.database_checkpoint.wait(),8)
                pending=rows(data,ws);pending_intent=read_journal(data).intent
                assert database_receipt(data/CHART_DATABASE)==pending_intent.marker()
                wm_close();await has("awaiting",dialog)
                assert proc.returncode is None and rows(data,ws)==pending and path.read_bytes()==snapshot
                capture().save(output/"pending-close-waiting.png")
                # A second actual WM close must not bypass the pending dialog.
                wm_close();await has("workspace?",dialog)
                assert proc.returncode is None and path.read_bytes()==snapshot
                # The Leave action itself is disabled while the original
                # worker saved-only receipt is pending. A real click cannot
                # exit or silently advance the Host snapshot.
                await departure_button()
                assert proc.returncode is None and path.read_bytes()==snapshot and rows(data,ws)==pending
                await departure_button(stay=True)
                authority.continue_save.set()
                await until(lambda:admission_state(data)=="terminal")
                await has("receipt")
                capture().save(output/"pending-close-saved.png")
            elif mode=="worker_crash":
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
            verify_market(data/"modules/market",market_before)
            if mode in ("commit","pending_close"):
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
            if main_dock and mode in ("worker_crash","abort"):
                wm_close();await has("workspace?",dialog)
                capture().save(output/f"{mode}-exit-warning.png")
                await choose_leave("unknown" if mode=="worker_crash" else "without")
                assert await asyncio.wait_for(proc.wait(),15)==0
            else:await close_confirmed()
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
                assert receipt["verifiedSavedApplied"]==(mode in ("commit","pending_close")) and receipt["dirtyAfterTerminal"]==(mode=="abort")
                assert receipt["workspaceRevision"]== (json.loads(j.intent.after_snapshot)["revision"] if mode in ("commit","pending_close") else saved["revision"])
                assert receipt["saveReceiptHash"]==hashlib.sha256(j.intent.marker(j.phase).encode()).hexdigest()
            assert rows(data,ws)==current and p.host.workspaces.is_open(ws)
            return {"mode":mode,"mainDock":main_dock,"journalPhase":j.phase,"current":[(r[0],r[2],r[4]) for r in current],
                    "oldSnapshotSHA":hashlib.sha256(snapshot).hexdigest(),"actualSnapshotSHA":hashlib.sha256(path.read_bytes()).hexdigest(),
                    "capturedPanel":j.intent.capture,"receipt":reports,"admission":admission_state(data)}
        finally:
            if proc is not None and proc.returncode is None:proc.terminate();await proc.wait()
            conn.close()

async def main():
    assert os.environ.get("TALYX_NATIVE_DISPOSABLE_EDITOR")=="yes"
    out=Path(sys.argv[1]);out.mkdir(parents=True,exist_ok=False)
    main_dock="--main-dock" in sys.argv[2:]
    modes=("commit","abort","worker_crash","ordinary","navigate","clean_close","dirty_close","dirty_navigate","dirty_tab","pending_close") if main_dock else ("commit","abort")
    if "--cases" in sys.argv:
        requested=tuple(sys.argv[sys.argv.index("--cases")+1].split(","))
        assert requested and all(m in modes for m in requested)
        modes=requested
    results=[await actual_gui(out,mode,main_dock) for mode in modes]
    (out/"proof.json").write_text(json.dumps({"chartPin":"693e876c82f1b8c85438c0e3f62ab059f747f140","cases":results,
        "screenshots":{p.name:hashlib.sha256(p.read_bytes()).hexdigest() for p in out.glob("*.png")}},indent=2)+"\n")
    print("PASS actual native mixed Market navigation and complete shared Chart prepare/confirm durable save and rollback.")

if __name__=="__main__":asyncio.run(main())
