"""Actual original Host static capability inspection in the native default UI.
No log access, runtime action invocation, provider calls or user workspace data.
"""
from __future__ import annotations
import asyncio
import hashlib
import json
import os
from pathlib import Path
import sys
import tempfile

ROOT=Path(__file__).resolve().parents[3]
sys.path.insert(0,str(ROOT/"tests/platform"))
from harness import prepare,running
from host.server import WindowEndpoint
from live_native_module_attention import words,until
from PIL import Image
from Xlib import X,display,protocol
from Xlib.ext import xtest

async def main():
    assert os.environ.get("TALYX_NATIVE_DISPOSABLE_CAPABILITIES")=="yes"
    output=Path(sys.argv[1]);output.mkdir(parents=True,exist_ok=False)
    conn=display.Display();root=conn.screen().root;proc=None;trace=[]
    try:
        with tempfile.TemporaryDirectory(prefix="talyx-capabilities-") as folder:
            d=Path(folder);official=prepare(d/"modules",("echo",))
            manifest=official/"echo"/"talyx.module.json"
            value=json.loads(manifest.read_text());value["panels"]={"main":{"title":"Echo fixture","icon":"blocks","launcher":True}}
            manifest.write_text(json.dumps(value))
            (official/"chart").symlink_to(ROOT/"modules/chart",target_is_directory=True)
            broken=d/"user"/"installed-modules"/"BrokenManifest";broken.mkdir(parents=True)
            (broken/"talyx.module.json").write_text("{ invalid fixture JSON")
            async with running(d,official_root=official,wait=("echo",)) as p:
                definitions={row["id"]:row for row in await p.call("platform.modules.definitions",{})}
                assert definitions["chart"]["state"]=="failed" and definitions["echo"]["state"]=="ready"
                before=await p.call("platform.workspace.list",{});opened=await p.call("platform.workspace.list_open",{})
                # Observe actual original router ingress, keep all authorization,
                # resolution, response and normal lifecycle unchanged.
                receive=p.host.router.receive
                def traced(endpoint,envelope,body):
                    if isinstance(endpoint,WindowEndpoint) and envelope.get("t")=="call":
                        trace.append({"cap":envelope["cap"],"body":json.loads(body) if body else {}})
                    return receive(endpoint,envelope,body)
                p.host.router.receive=traced
                proc=await asyncio.create_subprocess_exec(os.environ["TALYX_NATIVE_GUI_BINARY"],
                    "--host",f"ws://127.0.0.1:{p.port}/ws/bridge","--origin",f"http://127.0.0.1:{p.port}/",
                    env=dict(os.environ,LIBGL_ALWAYS_SOFTWARE="1"))
                win=await until(lambda:next((w for w in root.query_tree().children
                    if "TALYX" in (w.get_wm_name() or "") and w.get_attributes().map_state==X.IsViewable),None))
                win.set_input_focus(X.RevertToParent,X.CurrentTime)
                def capture():
                    geo=win.get_geometry();raw=win.get_image(0,0,geo.width,geo.height,X.ZPixmap,0xffffffff)
                    image=Image.frombytes("RGB",(geo.width,geo.height),raw.data,"raw","BGRX")
                    assert image.size==(1180,760);return image
                def find(label,box=(0,0,1180,760),index=0):
                    rows=[row for row in words(capture(),box) if row["text"].lower()==label.lower()]
                    return rows[index] if len(rows)>index else None
                async def has(label,box=(0,0,1180,760),index=0):
                    # OCR subprocess must not starve the real Host event loop.
                    try:
                        async with asyncio.timeout(25):
                            while True:
                                rows=await asyncio.to_thread(words,capture(),box)
                                matches=[r for r in rows if r["text"].lower()==label.lower()]
                                if len(matches)>index:return matches[index]
                                await asyncio.sleep(.2)
                    except TimeoutError:
                        capture().save(output/"locator-failure.png")
                        raise AssertionError((label,box,index,words(capture(),box),trace[-15:]))
                async def click(label,box=(0,0,1180,760),index=0):
                    r=await has(label,box,index)
                    pt=root.translate_coords(win,round(r["x"]+r["w"]/2),round(r["y"]+r["h"]/2))
                    xtest.fake_input(conn,X.MotionNotify,x=pt.x,y=pt.y);xtest.fake_input(conn,X.ButtonPress,1);conn.sync()
                    await asyncio.sleep(.08);xtest.fake_input(conn,X.ButtonRelease,1);conn.sync();await asyncio.sleep(.4)
                await click("Community",(0,0,750,40))
                await has("BrokenManifest")
                # Exact failed but readable official module's static contract.
                await click("Details",(650,100,1180,700),0)
                await click("capabilities",(0,125,650,200))
                await has("backfill_chart")
                chart_img=capture();chart_img.save(output/"TalyxShell-Stage32-Chart-capabilities.png")
                await has("write")
                await has("launcher")
                # Count is compared against real original Host definition, not
                # a hand-authored UI fixture or capability invocation.
                chart_count=len(definitions["chart"]["contract"]["actions"])
                assert any(str(chart_count) in w["text"] for w in words(chart_img,(0,170,850,350)))
                await click("Back",(0,60,650,165))
                await has("Echo",(0,100,750,700))
                # Exact unrelated module detail proves no cached Chart metadata leaks.
                await click("Details",(650,100,1180,700),1)
                await click("capabilities",(0,125,650,200))
                await has("launcher")
                await has("Echo")
                echo_img=capture();echo_img.save(output/"TalyxShell-Stage32-Echo-capabilities.png")
                assert not find("backfill_chart")
                echo_count=len(definitions["echo"]["contract"]["actions"])
                assert any(str(echo_count) in w["text"] for w in words(echo_img,(0,170,850,350)))
                await click("Back",(0,60,650,165))
                await has("BrokenManifest")
                await click("Details",(650,100,1180,700),2)
                await has("unreadable")
                # Unreadable manifest cannot issue a metadata request.
                await click("capabilities",(0,125,650,200))
                await has("unreadable")
                capture().save(output/"TalyxShell-Stage32-unreadable-denied.png")
                await click("Back",(0,60,650,165))
                await click("Details",(650,100,1180,700),0)
                await click("capabilities",(0,125,650,200))
                await has("backfill_chart")
                assert before==await p.call("platform.workspace.list",{}) and opened==await p.call("platform.workspace.list_open",{})
                assert p.process("echo").endpoint.pid==definitions["echo"]["pid"]
                assert all(item["cap"] in {"platform.workspace.list","platform.workspace.list_open","platform.modules.definitions","platform.modules.list"} for item in trace)
                exact=[item["body"]["module"] for item in trace if item["cap"]=="platform.modules.definitions" and "module" in item["body"]]
                assert exact==["chart","echo","chart"],exact
            # Actual Host transport closes; visible declared metadata is retired
            # rather than shown as current, original static identity no longer verified.
            await has("unverified",(0,40,1000,250))
            await has("unavailable",(0,100,1180,450))
            stale=capture();stale.save(output/"TalyxShell-Stage32-capabilities-stale.png")
            assert not find("backfill_chart")
            close=protocol.event.ClientMessage(window=win,client_type=conn.intern_atom("WM_PROTOCOLS"),
                data=(32,[conn.intern_atom("WM_DELETE_WINDOW"),X.CurrentTime,0,0,0]))
            win.send_event(close,event_mask=0);conn.sync()
            assert await asyncio.wait_for(proc.wait(),15)==0
            (output/"proof.json").write_text(json.dumps({"source":"actual original isolated Host definitions; failed but readable Chart, ready Echo, malformed installed manifest",
                "chartActionCount":chart_count,"echoActionCount":echo_count,"exactModuleRequests":exact,
                "observedNativeCapabilities":sorted(set(item["cap"] for item in trace)),"nativeReadOnlyWorkspaceRecordsUnchanged":True,
                "screenshots":{f.name:hashlib.sha256(f.read_bytes()).hexdigest() for f in output.glob("*.png")}},indent=2)+"\n")
            print("PASS original Host exact scoped declared metadata, readable failed Chart",chart_count,"Echo",echo_count,
                  "unreadable denied, actual disconnect stale hidden; no action invocation or workspace changes.",flush=True)
    finally:
        if proc and proc.returncode is None:
            proc.terminate();await proc.wait()
        conn.close()

if __name__=="__main__":
    asyncio.run(main())
