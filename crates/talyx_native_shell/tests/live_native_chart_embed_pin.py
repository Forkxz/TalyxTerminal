"""Shell integration only. Reuse exact Chart crate's fixture scripts and
synthetic projection input; no new Chart algorithm or painter in Shell.
Actual original Shell Host/worker, Rust embedded canvas, then real eframe
window/XTEST clicks and window pixel capture on private Xvfb. Disposable only.
"""
import argparse
import ast
import asyncio
from contextlib import closing
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import sys
import tempfile
import textwrap

ROOT=Path(__file__).resolve().parents[3]
sys.path.insert(0,str(ROOT/"tests/platform"))
from harness import prepare,running,route,window_state
from live_native_chart_module import wait_for

PIN="2fc50bf977758318adece745e18ee2520929001f"
TREE="db6f715634ac7d6ce7a47acfbf63f72303f5e265"
PARENT="16ff7a34a0a151ecac1460183fabfc823a8899e7"
SCRIPTS={"drawing":("pine_drawing",6),"polygon":("pine_polygon",8),"text":("pine_text",6)}
FAMILIES=(*SCRIPTS,"kagi","point_figure")


def literal(path,name):
    for node in ast.walk(ast.parse(path.read_text())):
        if isinstance(node,ast.Assign) and any(isinstance(t,ast.Name) and t.id==name for t in node.targets):
            return ast.literal_eval(node.value)
    raise ValueError(f"Reference fixture missing {name}")


def market_source(source,reference,family):
    start=source.index("START = ");end=source.index("SESSIONS:",start)
    # Exactly the independent Chart's synthetic pivot prices and interpolation
    # as fixture INPUT. The original worker alone creates projected display rows.
    if family in ("kagi","point_figure"):
        pivots=literal(reference/"crates/talyx_chart_native/tests/generate_special_projection_golden.py","pivots")
        prices=[pivots[0]]
        for a,b in zip(pivots,pivots[1:]):
            prices.extend(round(a+(b-a)*i/5,2) for i in range(1,6))
        rows=[(prices[max(0,i-1)],c) for i,c in enumerate(prices)]
        body=f"""PRICES = {rows!r}
START = int(time.time() * 1000) // MINUTE * MINUTE - (len(PRICES)+5) * MINUTE
HISTORY = [{{"time":START+i*MINUTE,"open":op,"high":max(op,close)+1,"low":min(op,close)-1,"close":close,"volume":50.0}}
           for i,(op,close) in enumerate(PRICES)]
"""
    else:
        body="""import math
START = int(time.time() * 1000) // MINUTE * MINUTE - 165 * MINUTE
HISTORY = []
for i in range(160):
    op = 100.0 + i * .27 + 5.0 * math.sin(i / 7.0)
    close = op + 1.5 * math.sin(i * 1.7)
    HISTORY.append({"time":START+i*MINUTE,"open":op,"high":max(op,close)+.7,"low":min(op,close)-.6,"close":close,"volume":1.0+i%7})
"""
    return source[:start]+body+source[end:]


async def capture_gui(p,saved,workspace,target):
    from Xlib import X,display,protocol
    from Xlib.ext import xtest
    from PIL import Image
    binary=os.environ["TALYX_NATIVE_GUI_BINARY"]
    origin=f"http://127.0.0.1:{p.port}/"
    proc=await asyncio.create_subprocess_exec(binary,"--host",f"ws://127.0.0.1:{p.port}/ws/bridge",
                     "--origin",origin,"--open-snapshot",saved["snapshotId"],
                     env=dict(os.environ,LIBGL_ALWAYS_SOFTWARE="1"))
    d=None
    try:
        await wait_for(lambda:workspace in p.host.workspaces.native_window_owners or proc.returncode is not None)
        assert proc.returncode is None
        owner=p.host.workspaces.native_window_owners[workspace]
        await wait_for(lambda:owner.sequence>=2)
        d=display.Display();root=d.screen().root
        window=next(w for w in root.query_tree().children if "TALYX" in (w.get_wm_name() or ""))
        window.set_input_focus(X.RevertToParent,X.CurrentTime)
        async def click(x,y):
            point=root.translate_coords(window,x,y)
            xtest.fake_input(d,X.MotionNotify,x=point.x,y=point.y)
            xtest.fake_input(d,X.ButtonPress,1);d.sync()
            await asyncio.sleep(.08)
            xtest.fake_input(d,X.ButtonRelease,1);d.sync()
        # Actual rendered UI controls in the real native 1180x760 window.
        await click(120,245)  # Inspect Chart inventory
        await asyncio.sleep(2)
        await click(265,304)  # Open native canvas
        await wait_for(lambda:workspace in p.host.workspaces.native_chart_previews or proc.returncode is not None)
        assert proc.returncode is None
        assert not p.host.workspaces.sessions # no Electron registration
        assert p.host.workspaces.native_window_owners.get(workspace) is owner
        await asyncio.sleep(5)
        assert workspace in p.host.workspaces.native_chart_previews, "GUI preview revoked unexpectedly"
        # Real window pixels (no mock, fixture painter or image generation).
        geo=window.get_geometry()
        snap=window.get_image(0,0,geo.width,geo.height,X.ZPixmap,0xffffffff)
        image=Image.frombytes("RGB",(geo.width,geo.height),snap.data,"raw","BGRX")
        assert image.size==(1180,760),image.size
        image.save(target)
        assert target.stat().st_size>15000
        event=protocol.event.ClientMessage(window=window,client_type=d.intern_atom("WM_PROTOCOLS"),
                data=(32,[d.intern_atom("WM_DELETE_WINDOW"),X.CurrentTime,0,0,0]))
        window.send_event(event,propagate=False);d.flush()
        assert await asyncio.wait_for(proc.wait(),10)==0
        await wait_for(lambda:not p.host.workspaces.native_chart_previews and not p.host.workspaces.native_window_owners)
    finally:
        if d:d.close()
        if proc.returncode is None:proc.kill();await proc.wait()


async def family_capture(reference,output,family,gui):
    with tempfile.TemporaryDirectory(prefix="talyx-shell-embed-pin-") as directory:
        root=Path(directory)
        official=prepare(root/"modules",("market",))
        market=official/"market/backend/entry.py"
        market.write_text(market_source(market.read_text(),reference,family))
        (official/"chart").symlink_to(ROOT/"modules/chart",target_is_directory=True)
        projected=family not in SCRIPTS
        indicators=[]
        if not projected:
            name,expected=SCRIPTS[family]
            code=literal(reference/"crates/talyx_chart_native/tests"/f"generate_{name}_golden.py","SOURCE")
            user=root/"user/module-files/chart/indicators";user.mkdir(parents=True)
            file=f"embed_{family}.py";(user/file).write_text(textwrap.dedent(code).strip()+"\n")
            indicators=[{"name":file,"source":"user"}]
        else:expected=0
        async with running(root,official_root=official,wait=("market","chart")) as p:
            ws=await p.workspace(f"Synthetic {family} fixture")
            chart=await p.call("chart.write_chart",{"operation":{"op":"create","symbol":"okx:BTC/USDT",
                "timeframe":"1m","indicators":indicators}},workspace=ws)
            cid=chart["chartId"]
            if projected:
                chart=await p.call("chart.write_chart",{"operation":{"op":"edit","chartId":cid,"baseRevision":chart["revision"],
                    "changes":[{"kind":"chart_type","chartType":family,"projection":{
                        "source":"close","boxSize":2.0,"reversalBoxes":3,"lineCount":3}}]}},workspace=ws)
            await route(p,"chart","POST","/charts/save",ws,{"charts":[{"chartId":cid,"revision":chart["revision"]}]})
            opaque={"panelType":"chart.main","state":{"version":1,"layout":{"charts":[cid],"active":cid},
                "revisions":{cid:chart["revision"]},"syntheticFixture":family,"keep":[None,{"opaque":True}]}}
            state=window_state({"id":"chart-panel","kind":"module:chart","state":opaque})
            saved=await p.host.workspaces.save({"name":f"Synthetic {family} fixture","workspace":state},ws)
            path=p.host.workspaces._snapshot_path(saved["snapshotId"])
            before=path.read_bytes()
            def rows():
                with closing(sqlite3.connect((root/"data/modules/chart/chart.db").as_uri()+"?mode=ro",uri=True)) as db:
                    db.execute("PRAGMA query_only=ON")
                    return db.execute("SELECT id,workspace,revision,document,saved_revision,saved_document FROM charts WHERE workspace=? ORDER BY id",(ws,)).fetchall()
            initial=rows()
            env=dict(os.environ,TALYX_NATIVE_DISPOSABLE_HOST="yes",TALYX_NATIVE_TEST_HOST=f"ws://127.0.0.1:{p.port}/ws/bridge",
                TALYX_NATIVE_TEST_ORIGIN=f"http://127.0.0.1:{p.port}",TALYX_NATIVE_TEST_SAVE_SNAPSHOT=saved["snapshotId"],
                TALYX_NATIVE_TEST_SAVE_CHART=cid,TALYX_NATIVE_TEST_SCRIPT_COUNT=str(expected),
                TALYX_NATIVE_TEST_SPECIAL_PROJECTION="yes" if projected else "no")
            proc=await asyncio.create_subprocess_exec("cargo","test","--locked","--offline","--manifest-path",
                str(ROOT/"crates/talyx_native_shell/Cargo.toml"),"--test","native_shell","actual_embedded_chart_pin",
                "--","--ignored","--nocapture",env=env)
            try:assert await asyncio.wait_for(proc.wait(),75)==0
            finally:
                if proc.returncode is None:proc.kill();await proc.wait()
            await wait_for(lambda:not p.host.workspaces.native_chart_previews)
            assert path.read_bytes()==before and rows()==initial
            target=output/family;target.mkdir(parents=True,exist_ok=True)
            if gui:
                await capture_gui(p,saved,ws,target/"talyx-native-embedded-chart.png")
                assert path.read_bytes()==before and rows()==initial
            (target/"integration.json").write_text(json.dumps({"family":family,"synthetic":True,
                "chartPin":PIN,"chartTree":TREE,"shellParent":PARENT,"expectedScriptObjects":expected,
                "specialProjection":projected,"canonicalWidgetRowsVerified":True,"actualNativeGui":gui,
                "savedSnapshotAndChartRowsUnchanged":True},indent=2))
            print(f"{family}: actual embed/shared crate and exact unchanged saved rows; GUI {gui}",flush=True)


async def main():
    args=argparse.ArgumentParser()
    args.add_argument("reference",type=Path);args.add_argument("output",type=Path)
    args.add_argument("--family",choices=FAMILIES,action="append");args.add_argument("--gui",action="store_true")
    opt=args.parse_args()
    reference=opt.reference.resolve()
    actual=subprocess.check_output(["git","-C",str(reference),"rev-parse","HEAD","HEAD^{tree}"],text=True).splitlines()
    assert actual==[PIN,TREE],actual
    for family in opt.family or FAMILIES:
        await family_capture(reference,opt.output.resolve(),family,opt.gui)


if __name__=="__main__":asyncio.run(main())
