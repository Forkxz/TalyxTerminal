"""Actual five-pane workspace prepare/save/onSaved/reopen and original failure rollback.

Only physical XTEST interactions mutate the synthetic fixture. The independent
original read APIs establish exact saved snapshot and module effects.
"""
from __future__ import annotations
import hashlib,json,os,sys,time
from pathlib import Path
from Xlib import X,display
from websockets.sync.client import connect
from live_native_integrated_workspace import original_state,wire
from live_native_product_workspace import actual_inventory,saved_panel,type_field,wheel,click_visible
import live_native_preview_demo_launcher as demo

demo.MODES["native-plugins"]={"chart","market","quant","agent","developer"}

def checkpoint(profile,ws,ref):
    info=json.loads((profile/"host-data/host/instance.json").read_text())
    with connect(f"ws://127.0.0.1:{info['port']}/ws/bridge",origin=info["uiUrl"].rstrip("/"),proxy=None) as bridge:
        bridge.recv(timeout=3)
        return wire(bridge,"developer.documents.read_checkpoint",{"checkpoint":ref},ws)

def main():
    out=Path(sys.argv[1]);out.mkdir(parents=True,exist_ok=False)
    rollback=os.environ.get("TALYX_PRODUCT_SAVE_ROLLBACK")=="yes"
    conn=display.Display()
    args=("--test-product-rollback",) if rollback else ()
    proc=demo.launch("native-plugins",out/"native-plugins.json",*args,
                     env=dict(os.environ,TALYX_NATIVE_DISPOSABLE_LAUNCHER_TEST="yes"))
    win=None
    try:
        win=demo.wait(lambda:demo.actual_window(conn),240)
        win.set_input_focus(X.RevertToParent,X.CurrentTime)
        _,profile=demo.authority(proc)
        before,_,assets=original_state(profile);ws=before["workspaceId"]
        target=next((profile/"host-data").rglob(before["snapshotId"]+".json"))
        old=target.read_bytes()
        file=profile/"fixture-project/first.txt";old_file=file.read_bytes()
        demo.locator(win,"confirms",(0,100,1100,220))
        demo.locator(win,"120",(0,195,940,970))
        initial=actual_inventory(profile,ws)
        demo.shot(win).save(out/"initial.png")
        print("Exact actual initial mounted inventory",initial["moduleInstances"],flush=True)
        # Real local capture-only navigation in three independent panes.
        click_visible(conn,win,"Sources",(947,200,1324,620))
        click_visible(conn,win,"Objects",(1330,200,1710,620))
        click_visible(conn,win,"Bots",(947,600,1325,970))
        # Actual Developer unsaved edit: prepareSave alone performs file save
        # and creates immutable checkpoint; no direct source write by harness.
        click_visible(conn,win,"first.txt",(1480,750,1680,950))
        wheel(conn,win,1360,920,7)
        demo.shot(win).save(out/"draft-editor-before.png")
        tokens=demo.words(demo.shot(win),(1480,650,1710,970))
        editor=next(v for v in tokens if v["text"].lower()=="synthetic" and v["x"]>1480)
        type_field(conn,win,editor["x"]+editor["w"]/2,editor["y"]+editor["h"]/2,"product save draft")
        assert file.read_bytes()==old_file and target.read_bytes()==old
        demo.shot(win).save(out/"dirty.png")
        click_visible(conn,win,"Review",(0,110,900,235))
        demo.locator(win,"Confirm",(0,120,1200,320))
        assert file.read_bytes()==old_file and target.read_bytes()==old
        demo.shot(win).save(out/"review.png")
        click_visible(conn,win,"Confirm",(0,120,1200,320))
        demo.locator(win,"rolled" if rollback else "callbacks",(0,100,1710,430))
        assert file.read_text().strip()=="product save draft"
        after,_,new_assets=original_state(profile)
        assert new_assets["chart"]==assets["chart"] and new_assets["market"]==assets["market"]
        assert new_assets["agent"]==assets["agent"] and new_assets["quant"]==assets["quant"]
        assert new_assets["developer"]["second.txt"]==assets["developer"]["second.txt"]
        assert new_assets["developer"]["first.txt"]!=assets["developer"]["first.txt"]
        if rollback:
            assert after==before and target.read_bytes()==old
            failure=json.loads((profile/"native-product-save-failure.json").read_text())
            assert failure["actualReplacementRevision"]!=before["revision"] and failure["restoredRevision"]==before["revision"]
            assert failure["actualReplacementRawSha256"]!=failure["oldRawSha256"]==failure["restoredRawSha256"]==hashlib.sha256(old).hexdigest()
            assert failure["originalChartHttpStatus"]>=400
            (out/"original-module-failure.json").write_text(json.dumps(failure,indent=2))
        else:
            assert after["snapshotId"]==before["snapshotId"] and after["revision"]!=before["revision"]
            assert target.read_bytes()!=old
            assert saved_panel(after,"market")["area"]=="data"
            assert saved_panel(after,"quant").get("objects") is True
            assert saved_panel(after,"agent")["mode"]=="bots"
            dev=saved_panel(after,"developer")
            assert dev["activeSource"]["uri"]==file.as_uri(),dev
            cp=checkpoint(profile,ws,dev["checkpoint"])
            assert cp["checkpoint"]==dev["checkpoint"] and len(cp["documents"])==2
        result={"oldRevision":before["revision"],"afterRevision":after["revision"],"originalSnapshotExactRollback":target.read_bytes()==old,
                "oldRawSha256":hashlib.sha256(old).hexdigest(),"afterRawSha256":hashlib.sha256(target.read_bytes()).hexdigest(),
                "originalChartMarketQuantAgentUnchanged":True,"preparedDeveloperFilePersisted":True,"unrelatedFileUnchanged":True}
        (out/"save-proof.json").write_text(json.dumps(result,indent=2))
        print("Original exact saved state and checkpoint assertions passed",result,flush=True)
        demo.shot(win).save(out/"verified-terminal.png")
        # Real fresh mount with new actual original session; old session
        # retired, original saved snapshot read and pinned controllers restored.
        click_visible(conn,win,"Reopen",(0,175,130,240))
        def remounted():
            try:
                current=actual_inventory(profile,ws)
                return current if current["sessionIdSha256"]!=initial["sessionIdSha256"] else None
            except (AssertionError,TimeoutError,TypeError):return None
        fresh=demo.wait(remounted,50)
        demo.locator(win,"120",(0,195,940,970))
        demo.locator(win,"confirms",(0,100,1200,250))
        reopened,_,assets_reopened=original_state(profile)
        assert reopened==after and assets_reopened==new_assets
        result["genuineFreshWindow"]=fresh["sessionIdSha256"]!=initial["sessionIdSha256"]
        result["exactReopenedSnapshot"]=True
        (out/"save-proof.json").write_text(json.dumps(result,indent=2))
        demo.shot(win).save(out/"actual-reopened.png")
        # Fresh frontend controls based on actual reopened saved state.
        if rollback:
            demo.locator(win,"Momentum",(1330,200,1710,620))
            demo.locator(win,"Research",(947,600,1325,970))
            demo.locator(win,"second.txt",(1330,600,1710,970))
        else:
            demo.locator(win,"Research",(1330,200,1710,620))
            demo.locator(win,"Sources",(947,200,1325,620))
            demo.locator(win,"Bots",(947,600,1325,970))
            demo.locator(win,"first.txt",(1330,600,1710,970))
        demo.shot(win).save(out/"actual-reopened.png")
        demo.close(conn,win)
        demo.locator(win,"workspace",(550,350,1180,680))
        click_visible(conn,win,"Leave",(550,450,1180,680))
        finished=demo.finished(proc,out/"native-plugins.json",0)
        assert finished["shellExit"]==0 and finished["hostExit"]==0
        print("PASS actual five mounted participant UI prepare/save"+(" / genuine original Chart onSaved failure + exact rollback" if rollback else " / actual callbacks")+", original checkpoint and fresh original native reopen; source effects truthful",result,flush=True)
    except BaseException:
        if win is not None:
            try:demo.shot(win).save(out/"failure.png")
            except Exception:pass
        raise
    finally:
        if proc.poll() is None:
            proc.terminate()
            raw,_=proc.communicate(timeout=45)
            (out/"console.log").write_text(raw)
        conn.close()
if __name__=="__main__":main()
