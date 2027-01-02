"""Actual integrated main window with all five original isolated workers.

No fake original Electron registration. The original full browser/window
must be real if available; otherwise original focus refusal is tested.
Only geometry is persisted; all original module states remain unchanged.
"""
from __future__ import annotations
import hashlib,json,os,sqlite3,sys,time
from pathlib import Path

from Xlib import X,display
from Xlib.ext import xtest
from websockets.sync.client import connect

import live_native_preview_demo_launcher as demo

def wire(bridge,cap,body,workspace=None):
    cid="workspace-proof-"+str(time.monotonic_ns())
    head={"t":"call","cap":cap,"id":cid}
    if workspace:head["ws"]=workspace
    bridge.send((json.dumps(head)+"\n"+json.dumps(body)).encode())
    while True:
        raw=bridge.recv(timeout=8);h,b=raw.split(b"\n",1);h=json.loads(h)
        if h.get("id")!=cid:continue
        assert h["t"]=="result",(cap,h)
        return json.loads(b)

def original_state(profile):
    info=json.loads((profile/"host-data/host/instance.json").read_text())
    with connect(f"ws://127.0.0.1:{info['port']}/ws/bridge",origin=info["uiUrl"].rstrip("/"),proxy=None,open_timeout=2) as bridge:
        welcome=json.loads(bridge.recv(timeout=3).split(b"\n",1)[0]);assert welcome["t"]=="welcome"
        saved=wire(bridge,"platform.workspace.list",{})["saved"];assert len(saved)==1
        state=wire(bridge,"platform.workspace.load",{"snapshotId":saved[0]["snapshotId"]})
        assert state["revision"]==saved[0]["revision"] and len(state["workspace"]["panels"])==5
        opened=wire(bridge,"platform.workspace.list_open",{});assert len(opened)==1
        ws=state["workspaceId"]
        assets={
            "market":wire(bridge,"market.read_watchlist",{"view":"list","includeQuotes":False,"limit":40},ws),
            "quant":wire(bridge,"quant.list_objects",{"scope":"workspace","limit":40},ws),
            "agent":wire(bridge,"agent.chat",{"operation":{"op":"list_metadata","offset":0}},ws),
        }
    # Genuine original SQLite raw current/saved chart records, not just UI.
    db=profile/"host-data/modules/chart/chart.db"
    with sqlite3.connect(db.resolve().as_uri()+"?mode=ro",uri=True) as sql:
        rows=sql.execute("SELECT id,workspace,revision,document,saved_revision,saved_document FROM charts WHERE workspace=? ORDER BY id",(ws,)).fetchall()
    assets["chart"]=hashlib.sha256(repr(rows).encode()).hexdigest()
    assets["developer"]={p.name:hashlib.sha256(p.read_bytes()).hexdigest() for p in (profile/"fixture-project").glob("*.txt")}
    return state,opened,assets

def click_xy(conn,win,x,y):
    p=conn.screen().root.translate_coords(win,int(x),int(y))
    xtest.fake_input(conn,X.MotionNotify,x=p.x,y=p.y)
    xtest.fake_input(conn,X.ButtonPress,1);conn.sync();time.sleep(.08)
    xtest.fake_input(conn,X.ButtonRelease,1);conn.sync();time.sleep(.3)

def drag_xy(conn,win,x,y,target):
    a=conn.screen().root.translate_coords(win,int(x),int(y))
    b=conn.screen().root.translate_coords(win,int(target),int(y))
    xtest.fake_input(conn,X.MotionNotify,x=a.x,y=a.y);conn.sync();time.sleep(.1)
    xtest.fake_input(conn,X.ButtonPress,1);conn.sync();time.sleep(.1)
    for i in range(1,9):
        xtest.fake_input(conn,X.MotionNotify,x=a.x+round((b.x-a.x)*i/8),y=a.y)
        conn.sync();time.sleep(.06)
    xtest.fake_input(conn,X.ButtonRelease,1);conn.sync();time.sleep(.3)

def case(conn,out,change,rollback=False):
    suffix="rollback" if rollback else "save" if change else "refusal"
    report=out/f"workspace-{suffix}.json"
    if rollback:
        proc=demo.launch("workspace",report,"--test-layout-rollback",
            env=dict(os.environ,TALYX_NATIVE_DISPOSABLE_LAUNCHER_TEST="yes"))
    else:proc=demo.launch("workspace",report)
    win=None
    try:
        win=demo.wait(lambda:demo.actual_window(conn))
        win.set_input_focus(X.RevertToParent,X.CurrentTime)
        _,profile=demo.authority(proc)
        before,open_before,assets_before=original_state(profile)
        assert not open_before[0]["hasWindow"]
        snapshots=list((profile/"host-data").rglob(before["snapshotId"]+".json"))
        assert len(snapshots)==1,snapshots
        raw_before=snapshots[0].read_bytes()
        # Actual route cannot be used by an ordinary caller without the
        # independent private layout authority. No valid token read/logged.
        import httpx
        host=json.loads((profile/"host-data/host/instance.json").read_text())
        with httpx.Client(trust_env=False,timeout=5) as client:
            rejected=client.post(f"http://127.0.0.1:{host['port']}/_disposable/native-layout-save",json={
                "ticket":"0"*64,"generation":"foreign","snapshot":before["snapshotId"],
                "revision":before["revision"],"geometry":before["workspace"]["layout"]["grid"]})
        assert rejected.status_code==403 and original_state(profile)[0]==before
        # The actual main window starts with the same five saved panels.
        size=win.get_geometry();w,h=size.width,size.height
        chart=(0,210,int(w*.56),h-40)
        right=(int(w*.53),100,w,h-30)
        for token in ("Demo","Momentum","Research","unverified"):
            demo.locator(win,token,right)
        demo.locator(win,"saved",chart)
        demo.shot(win).save(out/f"workspace-{suffix}-inventory.png")
        demo.click(conn,win,"Open",chart)
        def bars():
            vals=demo.words(demo.shot(win),chart)
            return any(i>0 and v["text"].lower()=="closed" and vals[i-1]["text"].isdigit()
                       and int(vals[i-1]["text"])>0 for i,v in enumerate(vals))
        demo.wait(bars,35)
        demo.shot(win).save(out/f"workspace-{suffix}-chart.png")
        if change:
            # Physical root split drag, no programmatic geometry substitute.
            drag_xy(conn,win,w*.55,h*.50,w*.46)
            demo.shot(win).save(out/"workspace-local-geometry.png")
        # Actual original-window focus succeeds only with a real original window.
        if not change:
            demo.click(conn,win,"original",(700,100,880,190))
            demo.locator(win,"unavailable",(0,0,w,250))
            assert original_state(profile)[0]==before
        # Explicit review, cancel, no persistence before confirmation.
        demo.click(conn,win,"Dock",(570,90,705,175))
        modal=(int(w*.24),int(h*.25),int(w*.76),int(h*.76))
        demo.locator(win,"Confirm",modal)
        demo.shot(win).save(out/f"workspace-{suffix}-review.png")
        demo.click(conn,win,"Cancel",modal)
        assert original_state(profile)[0]==before
        demo.click(conn,win,"Dock",(570,90,705,175))
        # Wait for the actual lower dialog button after the second click,
        # excluding its title and previous frame. Centered on native viewport.
        demo.click(conn,win,"Confirm",(int(w/2)-235,int(h/2)+20,int(w/2)-70,int(h/2)+68))
        if change and not rollback:
            def saved():
                now,opened,assets=original_state(profile)
                return (now,opened,assets) if now["revision"]!=before["revision"] else None
            after,opened,assets=demo.wait(saved,35)
            assert after["workspace"]["panels"]==before["workspace"]["panels"]
            assert after["workspace"]["layout"]["panels"]==before["workspace"]["layout"]["panels"]
            assert after["workspace"]["layout"]["grid"]!=before["workspace"]["layout"]["grid"]
            assert after["workspace"]["activePanelId"]==before["workspace"]["activePanelId"]
            assert assets==assets_before,(assets,assets_before)
            demo.locator(win,"unchanged",(0,20,w,80))
            demo.shot(win).save(out/"workspace-layout-saved.png")
            (out/"workspace-save-before.json").write_text(json.dumps(before,indent=2))
            (out/"workspace-save-after.json").write_text(json.dumps(after,indent=2))
            print("ACTUAL GEOMETRY SAVE",before["revision"],"->",after["revision"],
                "all five exact original module states/business rows unchanged",flush=True)
            # Explicit navigate away and reopen original saved scope.
            demo.click(conn,win,"Workspaces",(0,0,w,120))
            demo.locator(win,"Synthetic",(0,80,w,h-15))
            demo.click(conn,win,"Focus",(int(w*.90),130,w,260))
            demo.locator(win,"Momentum",right)
            assert original_state(profile)[0]==after
            demo.shot(win).save(out/"workspace-layout-reopened.png")
        else:
            demo.locator(win,"unchanged",(0,20,w,80))
            after,_,assets=original_state(profile)
            assert after==before and assets==assets_before and snapshots[0].read_bytes()==raw_before
            if rollback:
                demo.locator(win,"rolled",(0,20,w,80))
                written=(profile/"layout-rollback-probe.txt").read_text().strip()
                assert written!=before["revision"] and len(written)==64
                demo.shot(win).save(out/"workspace-layout-rolled-back.png")
                print("ACTUAL POST-REPLACE FAILURE",written,"-> raw original",before["revision"],"verified rollback",flush=True)
            else:
                demo.shot(win).save(out/"workspace-layout-refused.png")
                print("ACTUAL NO-OP SAVE REFUSED, exact original snapshot/business data unchanged",before["revision"],flush=True)
        (out/f"workspace-{suffix}-before.json").write_text(json.dumps(before,indent=2))
        (out/f"workspace-{suffix}-after.json").write_text(json.dumps(after,indent=2))
        demo.close(conn,win)
        result=demo.finished(proc,report,0)
        assert result["ready"] and result["ownedWorkerCleanup"]["allExited"] and result["profileRemoved"]
        if rollback:assert result["layoutRollbackProbeWrittenRevision"]==written
    except BaseException:
        if win is not None:
            try:demo.shot(win).save(out/f"workspace-{suffix}-failure.png")
            except Exception:pass
        raise
    finally:
        if proc.poll() is None:
            proc.terminate();proc.communicate(timeout=45)

def main():
    assert os.environ.get("TALYX_NATIVE_DISPOSABLE_LAUNCHER")=="yes"
    out=Path(sys.argv[1]);out.mkdir(parents=True,exist_ok=False)
    demo.MODES["workspace"]={"chart","market","quant","agent","developer"}
    conn=display.Display()
    try:
        case(conn,out,True)
        case(conn,out,False)
        case(conn,out,True,rollback=True)
    finally:conn.close()
    print("PASS integrated actual five-worker main workspace: explicit layout save/readback/reopen, rejected no-op/unchanged state, actual post-replacement rollback, original unavailable window refusal and exact process cleanup",flush=True)

if __name__=="__main__":main()
