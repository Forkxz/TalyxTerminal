"""Clean extracted package physical original Chart editor/save/reopen.
The test runner is separate from the package. No runtime Git/Cargo or source
checkout is used by the launched product. Data is entirely synthetic.
"""
from __future__ import annotations
import hashlib,json,os,signal,subprocess,sys,time
import httpx,psutil
from pathlib import Path
from urllib.parse import urlencode
from Xlib import X,display
from websockets.sync.client import connect
import live_native_preview_demo_launcher as demo
from live_native_integrated_workspace import original_state,click_xy
from live_native_product_workspace import actual_inventory,type_field,click_visible
from live_native_product_chart_edit import rows
demo.MODES["native-plugins"]={"chart","market","quant","agent","developer"}

def clean(w):return w["text"].lower().strip(".,:;")
def phrase(win,words,box=(0,0,670,540),timeout=35):
    expected=words.lower().split()
    def search():
        found=demo.words(demo.shot(win),box)
        for a in found:
            if clean(a)!=expected[0]:continue
            line=sorted([w for w in found if abs(w["y"]-a["y"])<8 and w["x"]>=a["x"]],key=lambda w:w["x"])
            if [clean(w) for w in line[:len(expected)]]==expected:
                b=line[len(expected)-1];return (a["x"],a["y"],b["x"]+b["w"]-a["x"],max(w["h"] for w in line[:len(expected)]))
        return None
    return demo.wait(search,timeout)
def click_phrase(conn,win,words,box=(0,0,670,540)):
    x,y,w,h=phrase(win,words,box);click_xy(conn,win,x+w/2,y+h/2)
def raw_chart(profile,wid):
    row,=rows(profile,wid);return row
VOLUME={"id":"volume","definition":{"source":"builtin","id":"volume"},"params":{},"paneId":"price","visible":True,"name":None,"styles":{}}
def indicator(row):
    peer,value=json.loads(row[3])["indicators"]
    assert peer==VOLUME
    return value
def exact_stream(profile,wid,cid,instance,period):
    info=json.loads((profile/"host-data/host/instance.json").read_text())
    origin=info["uiUrl"].rstrip("/")
    with connect(f"ws://127.0.0.1:{info['port']}/ws/bridge",origin=origin,proxy=None,open_timeout=2) as b:
        b.recv(timeout=3)
        b.send((json.dumps({"t":"sub","id":"inventory","sub":"inventory","cap":"platform.workspace.windows"})+"\n{}").encode())
        while True:
            h,raw=b.recv(timeout=5).split(b"\n",1);h=json.loads(h)
            if h.get("t")=="item" and h.get("sub")=="inventory":
                row=next(r for r in json.loads(raw)["workspaces"] if r["workspaceId"]==wid)
                session=row["sessionId"];break
        assert session
        query=urlencode({"talyx-session":session,"talyx-workspace":wid})
        with connect(f"ws://127.0.0.1:{info['port']}/m/chart/streams/chart/{cid}?{query}",origin=origin,proxy=None,open_timeout=4) as stream:
            doc=None;deadline=time.monotonic()+25
            while time.monotonic()<deadline:
                frame=json.loads(stream.recv(timeout=6))
                if frame.get("type")=="document":
                    candidate=next((r for r in frame["document"]["indicators"] if r["id"]==instance),None)
                    if candidate and candidate["params"]=={"period":period}:doc=frame
                if frame.get("type")=="indicator" and frame.get("instanceId")==instance and frame.get("op")=="replace" and doc:
                    count=sum(v is not None for arr in frame["values"].values() for v in arr)
                    if count and frame.get("meta"):
                        return {"revision":doc["revision"],"outputRows":count,"outputs":len(frame["values"]),
                                "valuesSha256":hashlib.sha256(json.dumps(frame["values"],sort_keys=True).encode()).hexdigest()}
    raise AssertionError("Original Pine output was not observed")
def main():
    package=Path(sys.argv[1]).resolve();out=Path(sys.argv[2]);out.mkdir(parents=True,exist_ok=False)
    assert not (package/".git").exists() and not (package/"crates/talyx_native_shell/target").exists()
    # Fail-fast executable traps: a runtime git/cargo invocation is evidence
    # of a broken package, never silently dispatch to a toolchain.
    trap=out/"runtime-traps";trap.mkdir();log=out/"unexpected-runtime-build.log"
    for name in ("git","cargo","rustc"):
        f=trap/name;f.write_text(f'#!/bin/sh\nprintf "%s\\n" "{name}" >> "{log.resolve()}"\nexit 125\n');f.chmod(0o700)
    env=dict(os.environ,TALYX_PYTHON=sys.executable,PATH=str(trap.resolve())+os.pathsep+os.environ["PATH"])
    env.pop("PYTHONPATH",None)
    proc=subprocess.Popen([str(package/"launch.sh"),"--report",str((out/"native-plugins.json").resolve())],cwd=package,env=env,
                         stdout=subprocess.PIPE,stderr=subprocess.STDOUT,text=True)
    conn=display.Display();win=None
    try:
        def mapped():
            if proc.poll() is not None:raise RuntimeError(f"Packaged launcher exited {proc.returncode} before actual GUI")
            return demo.actual_window(conn)
        win=demo.wait(mapped,150);win.set_input_focus(X.RevertToParent,X.CurrentTime)
        _,profile=demo.authority(proc)
        demo.locator(win,"confirms",(0,100,1100,220));before,_,assets=original_state(profile);wid=before["workspaceId"]
        initial=actual_inventory(profile,wid);raw=raw_chart(profile,wid);cid=raw[0]
        (out/"initial-chart-rows.json").write_text(json.dumps(raw,indent=2))
        assert raw[2]==raw[4] and raw[3]==raw[5] and json.loads(raw[3])["indicators"]==[VOLUME],(raw[2],raw[4],raw[3]==raw[5],json.loads(raw[3])["indicators"])
        demo.shot(win).save(out/"package-five-panes.png")
        click_visible(conn,win,"Indicators",(0,190,945,430))
        click_phrase(conn,win,"Refresh catalog")
        phrase(win,"Current original Chart instances")
        demo.shot(win).save(out/"original-catalog.png")
        click_phrase(conn,win,"Review original Chart edits")
        # Real original built-in catalog category, not invented list.
        click_phrase(conn,win,"Moving Averages")
        click_phrase(conn,win,"Add Moving Average Simple")
        phrase(win,"Confirm indicator edit")
        assert raw_chart(profile,wid)==raw and original_state(profile)[0]==before
        demo.shot(win).save(out/"indicator-add-review.png")
        click_phrase(conn,win,"Confirm indicator edit")
        phrase(win,"Indicator edit confirmed on original Host")
        after_add=raw_chart(profile,wid);add=indicator(after_add)
        assert after_add[2]==raw[2]+1 and after_add[4:]==raw[4:] and add["params"]=={"period":20}
        assert add["definition"]=={"source":"builtin","id":"sma"}
        output_add=exact_stream(profile,wid,cid,add["id"],20)
        demo.shot(win).save(out/"indicator-added.png")
        click_phrase(conn,win,"Review original Chart edits")
        click_phrase(conn,win,"Settings Moving Average Simple")
        phrase(win,"Inputs",(0,130,360,215))
        # Actual observed original Period20 input (from 1720x980 frame):
        # x70..349 y179..207, not an inferred test/model state.
        demo.shot(win).save(out/"indicator-period-field.png")
        type_field(conn,win,110,193,"7")
        click_phrase(conn,win,"Review settings")
        phrase(win,"Confirm indicator edit")
        assert raw_chart(profile,wid)==after_add and original_state(profile)[0]==before
        demo.shot(win).save(out/"indicator-update-review.png")
        click_phrase(conn,win,"Confirm indicator edit")
        phrase(win,"Indicator edit confirmed on original Host")
        dirty=raw_chart(profile,wid);updated=indicator(dirty)
        assert dirty[2]==after_add[2]+1 and dirty[4:]==raw[4:] and updated["id"]==add["id"] and updated["params"]=={"period":7}
        assert json.loads(dirty[3])["drawings"]==json.loads(raw[3])["drawings"]
        output_update=exact_stream(profile,wid,cid,add["id"],7)
        assert output_update["valuesSha256"]!=output_add["valuesSha256"]
        demo.shot(win).save(out/"indicator-updated.png")
        # Close the Chart-owned catalog window after its exact receipt settled.
        # Actual modal's observed close cross; catalog can overlay the
        # parent checkbox when it expands after a confirmed edit.
        click_xy(conn,win,637,34)
        click_visible(conn,win,"Review",(0,110,900,235))
        click_visible(conn,win,"Confirm",(0,120,1200,320))
        demo.locator(win,"callbacks",(0,100,1710,430))
        saved,_,new_assets=original_state(profile)
        assert saved["revision"]!=before["revision"] and raw_chart(profile,wid)==(*dirty[:4],dirty[2],dirty[3])
        assert all(new_assets[m]==assets[m] for m in ("market","agent","quant","developer"))
        demo.shot(win).save(out/"package-save.png")
        last=None
        for _ in range(20):
            b=demo.locator(win,"Reopen",(0,175,130,280))
            now=(b["x"],b["y"],b["w"],b["h"])
            if last==now:break
            last=now;time.sleep(.4)
        click_xy(conn,win,b["x"]+b["w"]/2,b["y"]+b["h"]/2)
        def remounted():
            try:
                row=actual_inventory(profile,wid)
                return row if row["sessionIdSha256"]!=initial["sessionIdSha256"] else None
            except (AssertionError,TimeoutError,TypeError,StopIteration):return None
        fresh=demo.wait(remounted,60);demo.locator(win,"confirms",(0,100,1100,220))
        assert original_state(profile)[0]==saved and indicator(raw_chart(profile,wid))==updated
        final_output=exact_stream(profile,wid,cid,updated["id"],7)
        demo.shot(win).save(out/"package-reopened.png")
        # Same clean extracted product session: original owned Quant SDK
        # process dies, actual supervisor starts an exact new generation.
        info=json.loads((profile/"host-data/host/instance.json").read_text())
        with httpx.Client(trust_env=False,timeout=4) as client:
            def health():
                return next(m for m in client.get(f"http://127.0.0.1:{info['port']}/api/platform/health").json()["modules"] if m["id"]=="quant")
            old=health()["pid"]
            assert old in {p.pid for p in psutil.Process(info["pid"]).children(recursive=True)}
            fd=os.pidfd_open(old)
            try:signal.pidfd_send_signal(fd,signal.SIGKILL)
            finally:os.close(fd)
            def restarted():
                m=health()
                return m if m.get("state")=="ready" and m.get("pid")!=old else None
            replacement=demo.wait(restarted,45)
        demo.locator(win,"changed",(0,100,1720,970))
        def retired():
            state,opened,business=original_state(profile)
            assert state==saved and business==new_assets
            return not opened[0]["hasWindow"]
        demo.wait(retired,35)
        demo.shot(win).save(out/"package-old-scope-retired.png")
        demo.close(conn,win);demo.locator(win,"workspace",(550,350,1180,680));click_visible(conn,win,"Leave",(550,450,1180,680))
        proof=demo.finished(proc,out/"native-plugins.json",0)
        assert proof["prebuiltPackage"]["runtimeGitCargo"] is False and not log.exists()
        assert proof["ownedWorkerCleanup"]["allExited"] and proof["profileRemoved"]
        runtime=proof["nativeRuntime"]
        a,z=runtime["generations"]
        assert a["socketCount"]==z["socketCount"]==5
        assert a["workers"]["quant"]["sdk"]==old and z["workers"]["quant"]["sdk"]==replacement["pid"]
        assert a["workers"]["quant"]["registryKey"]!=z["workers"]["quant"]["registryKey"]
        assert a["backends"]["quant"]["artifacts"]==z["backends"]["quant"]["artifacts"]
        for sample in (a,z):
            assert all(sample["backends"][m]["mode"]=="verified-native-bundle" and sample["backends"][m]["workerPid"]==sample["workers"][m]["sdk"] for m in ("quant","agent","developer"))
        assert runtime["runtimeClosed"] and runtime["restartActorClosed"] and not runtime["remainingSocketOwners"]
        (out/"package-indicator-proof.json").write_text(json.dumps({"add":output_add,"update":output_update,"reopened":final_output,
          "exactOriginalCurrentSaved":True,"newActualWindow":fresh["sessionIdSha256"]!=initial["sessionIdSha256"],
          "originalOtherAssetsUnchanged":True,"noRuntimeGitCargo":True,"actualQuantRestart":True,"exactReloadedQuantArtifact":True,"oldOwnerRetired":True,"pythonAuditBlockedNetwork":sum("blocked network" in line for line in proof["workerAudit"])},indent=2))
        print("PASS clean packaged original five workers, physical original SMA add/update, Pine, save/reopen, no Git/Cargo, cleanup",flush=True)
    except BaseException:
        if win:
            try:demo.shot(win).save(out/"failure.png")
            except Exception:pass
        raise
    finally:
        if proc.poll() is None:proc.terminate()
        raw,_=proc.communicate(timeout=45);(out/"console.log").write_text(raw)
        conn.close()
if __name__=="__main__":main()
