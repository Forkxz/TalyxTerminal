"""Actual native product Settings window using original selected window calls.

Physical theme edits, override/reset, an ordinary original user-window change
observed by the native window, and exact original workspace save/new session
with persisted Host appearance. No real profile or provider.
"""
from __future__ import annotations
import hashlib,json,os,sys,time
from pathlib import Path
from Xlib import X,display
from websockets.sync.client import connect
import live_native_preview_demo_launcher as demo
from live_native_integrated_workspace import wire,original_state,click_xy
from live_native_product_workspace import actual_inventory,click_visible

MODAL=(450,280,1270,720)
def info(profile):return json.loads((profile/"host-data/host/instance.json").read_text())
def read_theme(profile,scope):
    i=info(profile)
    with connect(f"ws://127.0.0.1:{i['port']}/ws/bridge",origin=i["uiUrl"].rstrip("/"),proxy=None) as b:
        assert json.loads(b.recv(timeout=3).split(b"\n",1)[0])["t"]=="welcome"
        return wire(b,"platform.settings.read",{"module":"platform","workspaceId":scope,"keys":["themePreset"]})["values"]["themePreset"]
def write_global(profile,value):
    i=info(profile)
    with connect(f"ws://127.0.0.1:{i['port']}/ws/bridge",origin=i["uiUrl"].rstrip("/"),proxy=None) as b:
        assert json.loads(b.recv(timeout=3).split(b"\n",1)[0])["t"]=="welcome"
        receipt=wire(b,"platform.settings.write",{"module":"platform","workspaceId":"global","values":{"themePreset":value}})
        assert receipt["values"]["themePreset"]["value"]==value
def word(w):return w["text"].lower().rstrip(".,:;")
def click_pair(conn,win,first,second):
    def locate():
        rows=demo.words(demo.shot(win),MODAL)
        for a in rows:
            if word(a)==first.lower():
                b=next((b for b in rows if word(b)==second.lower() and abs(b["y"]-a["y"])<7 and a["x"]<b["x"]<a["x"]+130),None)
                if b:return b
        return None
    b=demo.wait(locate,20)
    click_xy(conn,win,b["x"]+b["w"]/2,b["y"]+b["h"]/2)
def theme_light(win):return sum(demo.shot(win).getpixel((5,112))[:3])>400
def await_theme(profile,win,wid,value,source):
    demo.wait(lambda:read_theme(profile,wid)=={"value":value,"source":source,"globalOnly":False},20)
    demo.wait(lambda:theme_light(win)==(value=="light"),20)
def close_modal(conn,win):
    # egui modal's actual title row and close cross; calculate from current
    # observed screenshot rather than dispatch window-manager close.
    rows=demo.words(demo.shot(win),MODAL)
    title=next((v for v in rows if word(v)=="settings"),None)
    if title is None:raise AssertionError("Settings modal title not visible")
    # Actual title is centered; observed close cross is 188px from OCR title left.
    click_xy(conn,win,title["x"]+188,title["y"]+title["h"]/2)
    demo.wait(lambda:not any(word(v)=="appearance" for v in demo.words(demo.shot(win),MODAL)),15)

def main():
    out=Path(sys.argv[1]);out.mkdir(parents=True,exist_ok=False)
    conn=display.Display()
    proc=demo.launch("native-plugins",out/"native-plugins.json","--native-runtime","--composed-native-modules",
      os.environ["TALYX_PRODUCT_COMPOSED_NATIVE_MODULES"],"--native-host-transport",
      os.environ["TALYX_PRODUCT_NATIVE_HOST_TRANSPORT"],"--native-workspace-storage","--native-host-settings")
    win=None
    try:
        win=demo.wait(lambda:demo.actual_window(conn),240);win.set_input_focus(X.RevertToParent,X.CurrentTime)
        _,profile=demo.authority(proc)
        demo.locator(win,"confirms",(0,100,1200,250));before,_,assets=original_state(profile);wid=before["workspaceId"]
        initial=actual_inventory(profile,wid)
        assert initial["moduleInstances"]=={m:1 for m in ("agent","chart","developer","market","quant")}
        assert read_theme(profile,"global")=={"value":"dark","source":"default","globalOnly":False}
        assert not theme_light(win)
        click_visible(conn,win,"Settings",(1500,0,1720,70))
        demo.locator(win,"appearance",MODAL)
        demo.locator(win,"Global",MODAL)
        demo.shot(win).save(out/"default-appearance.png")
        click_pair(conn,win,"Global","Light")
        await_theme(profile,win,wid,"light","global")
        demo.shot(win).save(out/"global-light.png")
        click_pair(conn,win,"Workspace","Dark")
        await_theme(profile,win,wid,"dark","workspace")
        demo.shot(win).save(out/"workspace-override.png")
        click_pair(conn,win,"Follow","global")
        await_theme(profile,win,wid,"light","global")
        demo.shot(win).save(out/"follow-global.png")
        # Real change from another original user window. Native product
        # observes the original settings.changes stream, no Refresh clicked.
        write_global(profile,"dark")
        await_theme(profile,win,wid,"dark","global")
        write_global(profile,"light")
        await_theme(profile,win,wid,"light","global")
        demo.shot(win).save(out/"external-original-change.png")
        path=profile/"host-data/platform/settings.json"
        raw=path.read_bytes();assert json.loads(raw)["global"]["platform"]["themePreset"]=="light"
        assert "themePreset" not in json.loads(raw)["workspaces"].get(wid,{}).get("platform",{})
        close_modal(conn,win)
        click_visible(conn,win,"Sources",(947,200,1324,620))
        click_visible(conn,win,"Review",(0,110,900,235))
        demo.locator(win,"Confirm",(0,120,1200,320));click_visible(conn,win,"Confirm",(0,120,1200,320))
        demo.locator(win,"callbacks",(0,100,1710,430))
        after,_,new_assets=original_state(profile)
        assert after["revision"]!=before["revision"] and assets==new_assets
        assert path.read_bytes()==raw
        click_visible(conn,win,"Reopen",(0,175,130,280))
        def remounted():
            try:
                v=actual_inventory(profile,wid)
                return v if v["sessionIdSha256"]!=initial["sessionIdSha256"] else None
            except (AssertionError,TimeoutError,TypeError,StopIteration):return None
        fresh=demo.wait(remounted,50)
        demo.locator(win,"confirms",(0,100,1200,250))
        await_theme(profile,win,wid,"light","global")
        assert original_state(profile)[0]==after and path.read_bytes()==raw
        click_visible(conn,win,"Settings",(1500,0,1720,70))
        demo.locator(win,"appearance",MODAL)
        demo.shot(win).save(out/"actual-reopened-appearance.png")
        close_modal(conn,win)
        result={"actualInitialDefault":True,"actualGlobalEdit":True,"actualWorkspaceOverride":True,"actualReset":True,
          "ordinaryOriginalWindowChangeObserved":True,"genuineFreshWindow":fresh["sessionIdSha256"]!=initial["sessionIdSha256"],
          "exactReopenedSnapshot":True,"exactSettingsSha256":hashlib.sha256(raw).hexdigest(),"originalBusinessAssetsUnchanged":True}
        (out/"settings-product-proof.json").write_text(json.dumps(result,indent=2))
        demo.close(conn,win);demo.locator(win,"workspace",(550,350,1180,680));click_visible(conn,win,"Leave",(550,450,1180,680))
        finished=demo.finished(proc,out/"native-plugins.json",0)
        proof=finished["nativeHostSettingsProof"]
        assert proof["exactOriginalLockAndRoot"] and proof["closed"] and proof["status"]["pending"]==0
        assert proof["operations"]["write"]>=4 and proof["operations"]["reset"]>=1
        print("PASS actual native original Settings global/override/reset, ordinary window changes, native theme and fresh saved five-pane workspace",result,flush=True)
    except BaseException:
        if win is not None:
            try:demo.shot(win).save(out/"failure.png")
            except Exception:pass
        raise
    finally:
        if proc.poll() is None:
            proc.terminate();raw,_=proc.communicate(timeout=45);(out/"console.log").write_text(raw)
        conn.close()
if __name__=="__main__":main()
