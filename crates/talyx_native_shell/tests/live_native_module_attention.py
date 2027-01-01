"""Real isolated Host module catalog, unreadable manifest and native attention navigation.
No native module management writes, no user profile/provider access.
"""
from __future__ import annotations
import asyncio
import csv
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "tests/platform"))
from harness import prepare, running

from PIL import Image, ImageOps
from Xlib import X, display, protocol
from Xlib.ext import xtest


def words(image, box=(0, 0, 1180, 760)):
    x,y,r,b=box
    stream=io.BytesIO()
    ImageOps.autocontrast(image.crop(box).convert("L").resize(((r-x)*3,(b-y)*3))).save(stream,format="PNG")
    result=subprocess.run(["tesseract","stdin","stdout","--psm","11","tsv"],input=stream.getvalue(),capture_output=True,check=True)
    return [{"text":row["text"],"x":x+int(row["left"])/3,"y":y+int(row["top"])/3,
             "w":int(row["width"])/3,"h":int(row["height"])/3}
            for row in csv.DictReader(result.stdout.decode().splitlines(),delimiter="\t") if row["text"].strip()]


async def until(predicate, seconds=25):
    async with asyncio.timeout(seconds):
        while not (value:=predicate()):
            await asyncio.sleep(.2)
        return value


async def main():
    assert os.environ.get("TALYX_NATIVE_DISPOSABLE_ATTENTION")=="yes"
    output=Path(sys.argv[1]);output.mkdir(parents=True,exist_ok=False)
    binary=os.environ["TALYX_NATIVE_GUI_BINARY"]
    conn=display.Display();root=conn.screen().root;proc=None
    try:
        with tempfile.TemporaryDirectory(prefix="talyx-attention-") as folder:
            d=Path(folder)
            official=prepare(d/"modules",("echo",))
            # Existing fixture worker receives only a launcher manifest entry;
            # no module logic added. Original official Chart has a required
            # Market dependency absent here and must genuinely fail startup.
            manifest=official/"echo"/"talyx.module.json"
            data=json.loads(manifest.read_text())
            data["panels"]={"main":{"title":"Echo fixture","icon":"blocks","launcher":True}}
            manifest.write_text(json.dumps(data))
            (official/"chart").symlink_to(ROOT/"modules/chart",target_is_directory=True)
            broken=d/"user"/"installed-modules"/"BrokenManifest"
            broken.mkdir(parents=True)
            (broken/"talyx.module.json").write_text("{ invalid fixture JSON")
            async with running(d,official_root=official,wait=("echo",)) as p:
                listed=await p.call("platform.modules.list",{})
                definitions=await p.call("platform.modules.definitions",{})
                states={row["id"]:row for row in listed}
                assert states["chart"]["state"]=="failed" and "market" in states["chart"]["problem"]
                assert states["echo"]["state"]=="ready" and states["echo"]["pid"]
                bad=states["installed:BrokenManifest"]
                assert bad["state"]=="failed" and bad["problem"]
                assert all(row["id"]!=bad["id"] for row in definitions)
                before=await p.call("platform.workspace.list",{})
                opened=await p.call("platform.workspace.list_open",{})
                env=dict(os.environ,LIBGL_ALWAYS_SOFTWARE="1")
                proc=await asyncio.create_subprocess_exec(binary,"--host",f"ws://127.0.0.1:{p.port}/ws/bridge",
                    "--origin",f"http://127.0.0.1:{p.port}/",env=env)
                def mapped():
                    return next((w for w in root.query_tree().children if "TALYX" in (w.get_wm_name() or "") and
                                 w.get_attributes().map_state==X.IsViewable),None)
                win=await until(mapped)
                win.set_input_focus(X.RevertToParent,X.CurrentTime)
                def capture():
                    geo=win.get_geometry();raw=win.get_image(0,0,geo.width,geo.height,X.ZPixmap,0xffffffff)
                    im=Image.frombytes("RGB",(geo.width,geo.height),raw.data,"raw","BGRX")
                    assert im.size==(1180,760)
                    return im
                def find(label,box=(0,0,1180,760),index=0):
                    matches=[w for w in words(capture(),box) if w["text"].lower()==label.lower()]
                    return matches[index] if len(matches)>index else None
                async def locate(label,box=(0,0,1180,760),index=0):
                    try:
                        return await until(lambda:find(label,box,index))
                    except TimeoutError:
                        capture().save(output/"locator-failure.png")
                        raise AssertionError((label,box,index,words(capture(),box)))
                async def click_at(x,y):
                    pt=root.translate_coords(win,round(x),round(y))
                    xtest.fake_input(conn,X.MotionNotify,x=pt.x,y=pt.y);xtest.fake_input(conn,X.ButtonPress,1);conn.sync()
                    await asyncio.sleep(.08)
                    xtest.fake_input(conn,X.ButtonRelease,1);conn.sync();await asyncio.sleep(.45)
                async def click(label,box=(0,0,1180,760),index=0):
                    w=await locate(label,box,index)
                    await click_at(w["x"]+w["w"]/2,w["y"]+w["h"]/2)
                async def has(label,box=(0,0,1180,760)):
                    return await locate(label,box)
                await has("attention",(0,0,750,40))
                capture().save(output/"TalyxShell-Stage31-Home-attention.png")
                await click("attention",(0,0,750,40))
                await has("Installed",(0,40,750,125))
                await has("BrokenManifest")
                await has("Chart",(0,100,750,700))
                assert not find("Echo",(0,100,750,700)),words(capture())
                attention=capture()
                attention.save(output/"TalyxShell-Stage31-module-attention.png")
                # Read-only exact detail, second row (unreadable Host key).
                await click("Details",(650,100,1180,700),1)
                await has("unreadable",(0,100,750,500))
                detail=capture()
                detail.save(output/"TalyxShell-Stage31-unreadable-detail.png")
                assert any("BrokenManifest" in w["text"] for w in words(detail)),words(detail)
                await click("Back",(0,60,600,180))
                await has("Chart",(0,100,750,700))
                # A disabled launch click must not create a new workspace.
                await click("Launch",(650,100,1180,700),0)
                await has("BrokenManifest")
                await click("Details",(650,100,1180,700),0)
                await has("failed",(0,100,750,500))
                await has("market",(0,100,750,500))
                capture().save(output/"TalyxShell-Stage31-failed-detail.png")
                # Healthy module should appear only after clearing attention.
                await click("Back",(0,60,600,180))
                # Actual fixed 1180x760 capture shows the All installed
                # button bounds x26..117, y121..150. Small font OCR of that
                # label is unreliable; use the physical button center and
                # assert a genuine Echo row appears afterward.
                await click_at(70,136)
                await has("Echo",(0,100,750,700))
                # Exact healthy details show actual process identity; no
                # synthetic ready status or fabricated listener.
                await click("Details",(650,100,1180,700),1)
                await has("Echo",(0,95,750,500))
                await has(str(states["echo"]["pid"]),(0,95,750,500))
                capture().save(output/"TalyxShell-Stage31-ready-detail.png")
                assert before==await p.call("platform.workspace.list",{})
                assert opened==await p.call("platform.workspace.list_open",{})
                assert states["echo"]["pid"]==p.process("echo").endpoint.pid
                # Stop real disposable Host with detail view still visible.
                # Its old PID must no longer be presented as current.
            await has("Unverified",(0,80,1000,600))
            await has("unavailable",(0,20,1180,150))
            stale=capture()
            stale.save(output/"TalyxShell-Stage31-stale-detail.png")
            assert not find(str(states["echo"]["pid"]),(0,90,750,600))
            assert not find("attention",(0,0,750,28))
            close=protocol.event.ClientMessage(window=win,client_type=conn.intern_atom("WM_PROTOCOLS"),
                data=(32,[conn.intern_atom("WM_DELETE_WINDOW"),X.CurrentTime,0,0,0]))
            win.send_event(close,event_mask=0);conn.sync()
            assert await asyncio.wait_for(proc.wait(),15)==0
            import hashlib
            proof={"source":"actual original Host with genuine missing Chart dependency, unreadable installed manifest, ready Echo fixture",
                   "verifiedModuleStates":states,"nativeUi":"actual Linux Xvfb eframe default binary",
                   "rawWorkspaceListsUnchanged":True,"screenshots":{f.name:hashlib.sha256(f.read_bytes()).hexdigest() for f in output.glob("*.png")},
                   "verified":["attention badge","exact attention filter","unreadable exact detail","failed launch disabled",
                               "genuine ready PID detail","real Host shutdown hides stale PID and attention badge"]}
            (output/"proof.json").write_text(json.dumps(proof,indent=2)+"\n")
            print("PASS actual original Host read-only startup/manifest attention, exact detail, disabled failed launch, ready PID and actual disconnect unverified; workspace records unchanged.",flush=True)
    finally:
        if proc and proc.returncode is None:
            proc.terminate()
            await proc.wait()
        conn.close()

if __name__=="__main__":
    asyncio.run(main())
