"""Actual composed five-panel Developer read-only original Host handoffs.

Physical native GUI only. Original authorized ordinary window independently
reads the same original SDK reference and original guide/log contracts;
selected product handoff audit records only admitted action names.
"""
from __future__ import annotations
import hashlib,json,os,sys,time
from pathlib import Path
from Xlib import X,display
from websockets.sync.client import connect
import live_native_preview_demo_launcher as demo
from live_native_integrated_workspace import wire,original_state,click_xy
from live_native_product_workspace import click_visible,wheel,actual_inventory

BOX=(1330,600,1710,970)
def digest(path):return hashlib.sha256(path.read_bytes()).hexdigest()
def words(win):return demo.words(demo.shot(win),BOX)
def find(word,win):
    return next((v for v in words(win) if v["text"].lower().rstrip(".,:;")==word.lower()),None)
def scroll_find(conn,win,word,direction=1):
    for _ in range(14):
        row=find(word,win)
        if row:return row
        wheel(conn,win,1345,920,direction*2)
    raise AssertionError("Physical Developer control not visible: "+word)
def click_scroll(conn,win,word,direction=1):
    row=scroll_find(conn,win,word,direction)
    click_xy(conn,win,row["x"]+row["w"]/2,row["y"]+row["h"]/2)

def admissions(profile):
    p=profile/"native-product-reference-admissions.json"
    return json.loads(p.read_text()) if p.exists() else []
def wait_admission(profile,action,n=1):
    return demo.wait(lambda:admissions(profile).count(action)>=n,25)

def main():
    out=Path(sys.argv[1]);out.mkdir(parents=True,exist_ok=False)
    composed=os.environ["TALYX_PRODUCT_COMPOSED_NATIVE_MODULES"]
    transport=os.environ["TALYX_PRODUCT_NATIVE_HOST_TRANSPORT"]
    conn=display.Display()
    proc=demo.launch("native-plugins",out/"native-plugins.json","--native-runtime",
        "--composed-native-modules",composed,"--native-host-transport",transport,"--native-workspace-storage")
    win=None
    try:
        win=demo.wait(lambda:demo.actual_window(conn),240);win.set_input_focus(X.RevertToParent,X.CurrentTime)
        _,profile=demo.authority(proc)
        demo.locator(win,"confirms",(0,100,1200,250))
        before,_,assets=original_state(profile);ws=before["workspaceId"]
        inventory=actual_inventory(profile,ws);assert inventory["moduleInstances"]=={m:1 for m in ("agent","chart","developer","market","quant")}
        snapshot=next((profile/"host-data").rglob(before["snapshotId"]+".json"))
        original={str(p.relative_to(profile)):digest(p) for p in (snapshot,profile/"fixture-project/first.txt",
             profile/"fixture-project/second.txt",profile/"fixture-project/talyx.module.json",profile/"docs/developer-guide.md")}
        demo.shot(win).save(out/"five-panels.png")
        click_visible(conn,win,"SDK",BOX)
        wait_admission(profile,"developer.help")
        demo.shot(win).save(out/"help-list.png")
        # Actual source preview on the original SDK contribution.
        click_scroll(conn,win,"guide")
        wait_admission(profile,"developer.documents.read_source")
        scroll_find(conn,win,"Back")
        assert find("Back",win) and find("editor",win)
        wheel(conn,win,1345,920,4)
        demo.shot(win).save(out/"sdk-source.png")
        click_scroll(conn,win,"Back",-1)
        wheel(conn,win,1345,920,-30)
        click_scroll(conn,win,"Reference")
        wait_admission(profile,"platform.modules.definitions")
        wait_admission(profile,"platform.ai.catalog")
        time.sleep(.6)
        row=scroll_find(conn,win,"Agent")
        demo.shot(win).save(out/"catalog.png")
        click_xy(conn,win,row["x"]+row["w"]/2,row["y"]+row["h"]/2)
        # The Agent group label and its actual original guide title are
        # both "Agent"; select the indented child entry, not an unrelated
        # earlier SDK/Quant guide button. Scroll within actual Developer.
        def agent_child():
            tokens=[v for v in words(win) if v["text"].lower()=="agent" and v["x"]>=row["x"]+5]
            return tokens[-1] if tokens else None
        child=agent_child()
        for _ in range(8):
            if child:break
            wheel(conn,win,1345,920,2);child=agent_child()
        if not child:raise AssertionError("Original Agent guide item not visible")
        demo.shot(win).save(out/"catalog-group.png")
        click_xy(conn,win,child["x"]+child["w"]/2,child["y"]+child["h"]/2)
        wait_admission(profile,"platform.ai.guide")
        scroll_find(conn,win,"Back")
        assert find("Back",win)
        wheel(conn,win,1345,920,4)
        demo.shot(win).save(out/"guide.png")
        click_scroll(conn,win,"Back",-1)
        wheel(conn,win,1345,920,-30)
        click_scroll(conn,win,"SDK")
        click_scroll(conn,win,"tools")
        click_scroll(conn,win,"Logs")
        wait_admission(profile,"platform.modules.logs")
        scroll_find(conn,win,"State")
        demo.shot(win).save(out/"logs.png")
        # The actual log viewer controls must follow its state line,
        # not the unrelated Refresh projects button near panel header.
        state=find("State",win);assert state
        refresh=next((v for v in words(win) if v["text"].lower()=="refresh" and v["y"]>state["y"]),None)
        if refresh is None:
            wheel(conn,win,1345,920,2)
            refresh=next((v for v in words(win) if v["text"].lower()=="refresh"),None)
        assert refresh,"Original log refresh not visible"
        click_xy(conn,win,refresh["x"]+refresh["w"]/2,refresh["y"]+refresh["h"]/2)
        wait_admission(profile,"platform.modules.logs",2)
        scroll_find(conn,win,"State",-1)
        demo.shot(win).save(out/"logs-refreshed.png")
        # Ordinary separate actual original authorized read confirms reference
        # bytes and typed catalog source. No selected handoff receipt is faked.
        info=json.loads((profile/"host-data/host/instance.json").read_text())
        with connect(f"ws://127.0.0.1:{info['port']}/ws/bridge",origin=info["uiUrl"].rstrip("/"),proxy=None) as b:
            assert json.loads(b.recv(timeout=3).split(b"\n",1)[0])["t"]=="welcome"
            sdk=wire(b,"developer.documents.read_source",{"source":{"kind":"contribution","providerId":"developer:talyx-sdk","sourceKey":"guide"},"full":True},ws)
            assert sdk["content"].encode()==(profile/"docs/developer-guide.md").read_bytes()
            catalog=wire(b,"platform.ai.catalog",{"cursor":0},ws)
            guide_subject=json.loads((profile/"native-product-reference-guide.json").read_text())
            guide=wire(b,"platform.ai.guide",{**guide_subject,"cursor":0},ws)
            logs=wire(b,"platform.modules.logs",{"id":"developer","tail":300,"maxChars":12000},ws)
        after,_,new_assets=original_state(profile)
        assert after==before and assets==new_assets
        assert all(digest(profile/name)==sha for name,sha in original.items())
        counts=admissions(profile)
        for cap in ("developer.help","developer.documents.read_source","platform.modules.definitions","platform.ai.catalog","platform.ai.guide","platform.modules.logs"):
            assert cap in counts
        assert counts.count("platform.modules.logs")>=2
        result={"exactOriginalSDKSourceSha256":digest(profile/"docs/developer-guide.md"),"selectedOriginalReadAdmissions":counts,
                "ordinaryOriginalCatalogReceipt":bool(catalog),"ordinaryOriginalGuideReceipt":bool(guide),"exactOriginalGuideSubject":guide_subject,"ordinaryOriginalLogReceipt":bool(logs),
                "exactSnapshotAndBusinessAssetsUnchanged":True,"exactMountedInventory":inventory["moduleInstances"]}
        (out/"reference-proof.json").write_text(json.dumps(result,indent=2))
        demo.close(conn,win);demo.locator(win,"workspace",(550,350,1180,680));click_visible(conn,win,"Leave",(550,450,1180,680))
        finished=demo.finished(proc,out/"native-plugins.json",0)
        assert finished["nativeWorkspaceRepositoryProof"]["closed"] and finished["nativeHostTransportProof"]["listenerRetired"]
        assert all(finished["nativeRuntime"]["generations"][0]["backends"][m]["mode"]=="verified-native-bundle" for m in ("agent","developer","quant"))
        print("PASS real native Developer SDK source, original platform catalog/guide and redacted log refresh, exact five-module read-only product",result,flush=True)
    except BaseException:
        if win is not None:
            try:demo.shot(win).save(out/"failure.png")
            except Exception:pass
        try:(out/"reference-admissions-at-failure.json").write_text(json.dumps(admissions(profile)))
        except Exception:pass
        raise
    finally:
        if proc.poll() is None:
            proc.terminate();raw,_=proc.communicate(timeout=45);(out/"console.log").write_text(raw)
        conn.close()
if __name__=="__main__":main()
