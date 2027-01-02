"""Actual main Dock with independently pinned native plugins and original Host.

Only fixture-owned synthetic research, conversation metadata and source files.
The driver never sends workspace.shown, does not write business data through
test APIs, and independently checks results from genuine original routes.
"""
from __future__ import annotations
import hashlib,json,os,signal,sys,time
import httpx,psutil
from pathlib import Path
from Xlib import X,XK,display
from Xlib.ext import xtest
from websockets.sync.client import connect
from live_native_integrated_workspace import wire,original_state,click_xy
import live_native_preview_demo_launcher as demo

demo.MODES["native-plugins"]={"chart","market","quant","agent","developer"}

def actual_inventory(profile,ws):
    info=json.loads((profile/"host-data/host/instance.json").read_text())
    with connect(f"ws://127.0.0.1:{info['port']}/ws/bridge",origin=info["uiUrl"].rstrip("/"),proxy=None) as bridge:
        bridge.recv(timeout=3)
        head={"t":"sub","id":"inventory","sub":"inventory","cap":"platform.workspace.windows"}
        bridge.send((json.dumps(head)+"\n{}").encode())
        for _ in range(20):
            raw=bridge.recv(timeout=4);h,b=raw.split(b"\n",1);h=json.loads(h)
            if h.get("t")=="item" and h.get("sub")=="inventory":
                row=next(r for r in json.loads(b)["workspaces"] if r["workspaceId"]==ws)
                assert row["sessionId"] and row["moduleInstances"]=={m:1 for m in demo.MODES["native-plugins"]},row
                row["sessionIdSha256"]=hashlib.sha256(row.pop("sessionId").encode()).hexdigest()
                return row
    raise AssertionError("No actual original window inventory")

def key(conn,name,press=True):
    code=conn.keysym_to_keycode(XK.string_to_keysym(name));assert code,name
    xtest.fake_input(conn,X.KeyPress if press else X.KeyRelease,code)
def type_field(conn,win,x,y,value):
    click_xy(conn,win,x,y)
    key(conn,"Control_L");key(conn,"a");key(conn,"a",False);key(conn,"Control_L",False)
    for c in value:
        k="space" if c==" " else c
        key(conn,k);key(conn,k,False)
    conn.sync();time.sleep(.3)
def wheel(conn,win,x,y,steps):
    point=conn.screen().root.translate_coords(win,x,y)
    xtest.fake_input(conn,X.MotionNotify,x=point.x,y=point.y)
    for _ in range(abs(steps)):
        btn=5 if steps>0 else 4
        xtest.fake_input(conn,X.ButtonPress,btn);xtest.fake_input(conn,X.ButtonRelease,btn)
    conn.sync();time.sleep(.35)
def find_record(value,key,id_):
    if isinstance(value,dict):
        if value.get(key)==id_:return value
        for v in value.values():
            found=find_record(v,key,id_)
            if found is not None:return found
    elif isinstance(value,list):
        for v in value:
            found=find_record(v,key,id_)
            if found is not None:return found
    return None
def saved_panel(state,module):
    return next(p["state"]["state"] for p in state["workspace"]["panels"] if p["kind"]=="module:"+module)
def click_visible(conn,win,word,box, *,after=0.4):
    demo.click(conn,win,word,box);time.sleep(after)

def main():
    out=Path(sys.argv[1]);out.mkdir(parents=True,exist_ok=False)
    report=out/"native-plugins.json"
    composed=os.environ.get("TALYX_PRODUCT_COMPOSED_NATIVE_MODULES")
    args=("--native-runtime",) if composed or os.environ.get("TALYX_PRODUCT_NATIVE_RUNTIME")=="yes" else ()
    if composed:args+=("--composed-native-modules",composed)
    native_transport=os.environ.get("TALYX_PRODUCT_NATIVE_HOST_TRANSPORT")
    if native_transport:args+=("--native-host-transport",native_transport)
    if os.environ.get("TALYX_PRODUCT_NATIVE_WORKSPACE_STORAGE")=="yes":args+=("--native-workspace-storage",)
    if os.environ.get("TALYX_PRODUCT_NATIVE_HOST_SETTINGS")=="yes":args+=("--native-host-settings",)
    conn=display.Display();proc=demo.launch("native-plugins",report,*args)
    win=None
    try:
        win=demo.wait(lambda:demo.actual_window(conn),180)
        win.set_input_focus(X.RevertToParent,X.CurrentTime)
        _,profile=demo.authority(proc)
        original,before,assets=original_state(profile)
        def owned():
            state,opened,current=original_state(profile)
            assert state==original
            return opened[0] if opened[0]["hasWindow"] else None
        demo.wait(owned,40)
        inventory=actual_inventory(profile,original["workspaceId"])
        print("ORIGINAL EXACT MOUNT",inventory,flush=True)
        (out/"original-owner.json").write_text(json.dumps(inventory,indent=2))
        width,height=win.get_geometry().width,win.get_geometry().height
        assert (width,height)==(1720,980),(width,height)
        chart=(0,195,940,970);market=(947,195,1324,582);quant=(1330,195,1710,580)
        agent=(947,585,1325,970);developer=(1330,585,1710,975)
        for word,box in (("120",chart),("BTC",market),("Momentum",quant),("Research",agent),("second.txt",developer)):
            demo.locator(win,word,box)
        demo.locator(win,"confirms",(0,100,1100,220))
        demo.shot(win).save(out/"five-native-panes.png")
        assert original_state(profile)[0]==original
        if os.environ.get("TALYX_PRODUCT_PROBE")=="yes":
            # Test-only visual locator reconnaissance, no success assertion.
            return
        if os.environ.get("TALYX_PRODUCT_RESTART_TEST")=="yes":
            info=json.loads((profile/"host-data/host/instance.json").read_text())
            url=f"http://127.0.0.1:{info['port']}/api/platform/health"
            with httpx.Client(trust_env=False,timeout=4) as client:
                def health():
                    return next(m for m in client.get(url).json()["modules"] if m["id"]=="quant")
                old=health()["pid"]
                assert old in {p.pid for p in psutil.Process(info["pid"]).children(recursive=True)}
                fd=os.pidfd_open(old)
                try:signal.pidfd_send_signal(fd,signal.SIGKILL)
                finally:os.close(fd)
                def restarted():
                    m=health()
                    return m if m.get("state")=="ready" and m.get("pid")!=old else None
                fresh=demo.wait(restarted,40)
                assert fresh["pid"]!=old
            demo.locator(win,"changed",(0,200,1720,970))
            def released():
                saved,opened,assets_after=original_state(profile)
                assert saved==original and assets_after==assets
                return not opened[0]["hasWindow"]
            demo.wait(released,30)
            demo.shot(win).save(out/"actual-scope-retired.png")
            demo.close(conn,win)
            demo.locator(win,"workspace",(550,350,1180,680))
            click_visible(conn,win,"Leave",(550,450,1180,680))
            result=demo.finished(proc,report,0)
            assert result["shellExit"]==0 and result["hostExit"]==0
            if composed or os.environ.get("TALYX_PRODUCT_NATIVE_RUNTIME")=="yes":
                runtime=result["nativeRuntime"]
                assert runtime["runtimeClosed"] and runtime["restartActorClosed"] and not runtime["remainingSocketOwners"] and not runtime["remainingTypedDomains"]
                initial,restarted=runtime["generations"]
                assert initial["socketCount"]==restarted["socketCount"]==5
                assert initial["workers"]["quant"]["sdk"]==old and restarted["workers"]["quant"]["sdk"]==fresh["pid"]
                assert initial["workers"]["quant"]["registryKey"]!=restarted["workers"]["quant"]["registryKey"]
                assert all(initial["workers"][m]==restarted["workers"][m] for m in initial["workers"] if m!="quant")
                if composed:
                    for sample in (initial,restarted):
                        assert all(sample["backends"][m]["mode"]=="verified-native-bundle" and sample["backends"][m]["workerPid"]==sample["workers"][m]["sdk"] for m in ("agent","quant","developer"))
                assert all({v["sdk"],v["guardian"],v["wrapper"]}<=set(result["ownedWorkerCleanup"]["trackedPids"]) for gen in runtime["generations"] for v in gen["workers"].values())
            print("PASS actual original Quant worker SIGKILL/restart, old native mount retired, exact original snapshot/data unchanged and owned cleanup",flush=True)
            return
        # Agent exact real conversation rename through its pinned UI.
        aid=saved_panel(original,"agent")["conversationId"]
        name_field=demo.locator(win,"Demo",(1190,725,1315,770))
        type_field(conn,win,name_field["x"]+name_field["w"]/2,name_field["y"]+name_field["h"]/2,"native agent demo")
        click_visible(conn,win,"Rename",agent)
        def agent_renamed():
            latest=find_record(original_state(profile)[2]["agent"],"id",aid)
            return latest if latest and latest.get("title")=="native agent demo" else None
        renamed=demo.wait(agent_renamed,30)
        demo.shot(win).save(out/"agent-renamed.png")
        print("AGENT original exact same id renamed",flush=True)
        # Quant native actual object draft and original explicit Save edits.
        qid=saved_panel(original,"quant")["objectId"]
        qbefore=find_record(assets["quant"],"objectId",qid)
        assert qbefore and qbefore["name"]=="Demo Momentum v2"
        name_field=demo.locator(win,"Demo",(1380,440,1660,490))
        type_field(conn,win,name_field["x"]+name_field["w"]/2,name_field["y"]+name_field["h"]/2,"native quant demo")
        # Scroll only until the exact Save edits button is visible, not
        # the "save or discard" warning or clipped previous row.
        button=None
        for _ in range(9):
            image=demo.shot(win)
            words=demo.words(image,(1330,395,1710,590))
            button=next((v for v in words if v["text"].lower()=="edits"),None)
            if button:break
            wheel(conn,win,1620,530,1)
        assert button,"Exact native Quant Save edits button not visible"
        demo.shot(win).save(out/"quant-scrolled.png")
        assert find_record(original_state(profile)[2]["quant"],"objectId",qid)==qbefore
        click_xy(conn,win,button["x"]+button["w"]/2,button["y"]+button["h"]/2)
        def quant_renamed():
            row=find_record(original_state(profile)[2]["quant"],"objectId",qid)
            return row if row and row.get("name")=="native quant demo" and row.get("version")==qbefore["version"]+1 else None
        qafter=demo.wait(quant_renamed,30)
        demo.shot(win).save(out/"quant-renamed.png")
        print("QUANT original exact object version increment",flush=True)
        # Developer primary native shared document buffer owns the selected
        # source. Physical editor interaction; original file must not change
        # until the actual native Save action.
        file=profile/"fixture-project/second.txt";old=file.read_bytes()
        wheel(conn,win,1360,920,7)
        demo.shot(win).save(out/"developer-scrolled.png")
        # Actual locator coordinates from the scrolled frame.
        words=demo.words(demo.shot(win),developer)
        editor=next(v for v in words if v["text"].lower()=="second" and v["x"]>1480)
        type_field(conn,win,editor["x"]+editor["w"]/2,editor["y"]+editor["h"]/2,"native developer fixture")
        assert file.read_bytes()==old
        wheel(conn,win,1650,850,-12)
        click_visible(conn,win,"Save",(1330,685,1400,749))
        demo.wait(lambda:file.read_text().strip()=="native developer fixture",30)
        demo.shot(win).save(out/"developer-saved.png")
        print("DEVELOPER original scoped file changed only after physical Save",flush=True)
        after,opened,latest=original_state(profile)
        assert after==original and latest["chart"]==assets["chart"] and latest["market"]==assets["market"]
        assert latest["developer"]["first.txt"]==assets["developer"]["first.txt"] and latest["developer"]["second.txt"]!=assets["developer"]["second.txt"]
        assert actual_inventory(profile,original["workspaceId"])["moduleInstances"]==inventory["moduleInstances"]
        (out/"actual-effects.json").write_text(json.dumps({"outerSnapshotUnchanged":True,"chartMarketUnchanged":True,"agentExactIdRename":True,"quantVersionBefore":qbefore["version"],"quantVersionAfter":qafter["version"],"developerOtherFileUnchanged":True,"developerExactFileChanged":True},indent=2))
        demo.close(conn,win)
        demo.locator(win,"workspace",(550,350,1180,680))
        demo.shot(win).save(out/"departure.png")
        click_visible(conn,win,"Leave",(550,450,1180,680))
        result=demo.finished(proc,report,0)
        assert result["shellExit"]==0 and result["hostExit"]==0
        if composed or os.environ.get("TALYX_PRODUCT_NATIVE_RUNTIME")=="yes":
            runtime=result["nativeRuntime"]
            assert runtime["runtimeClosed"] and runtime["restartActorClosed"] and not runtime["remainingSocketOwners"] and not runtime["remainingTypedDomains"] and len(runtime["generations"])==1
        print("PASS actual native four domain presenters + original Market, genuine original window inventory, 3 authoritative original plugin writes, outer snapshot unchanged and explicit departure",flush=True)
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
