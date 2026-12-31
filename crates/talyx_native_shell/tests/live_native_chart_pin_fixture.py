"""Pin-only integration: real Shell backend worker, pinned Chart frontend, synthetic Market.

Each family of actual checked-in Chart reference fixture scripts is installed only
into an isolated temporary Host profile and captured through the real embedded Shell.
No user workspace, provider or credentials. Reference scripts are read as AST literals
and never executed as Python in this harness; the original official Pine worker
executes them as ordinary disposable indicators.
"""
import argparse
import ast
import asyncio
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import textwrap
from urllib.parse import urlencode
import websockets

ROOT=Path(__file__).resolve().parents[3]
sys.path.insert(0,str(ROOT/"tests/platform"))
from harness import prepare,running,route,window_state

PIN="9a36520baf45b763d77f024918cc78c1d960b41a"
PARENT="ccc8654cc0a8d7083135c764f626fdc6b6c0d70c"
FAMILIES={"curves":"pine_curve","offset":"pine_offset","offset-fill":"pine_fill_offset","markers":"pine_marker","liquidation":None}
EXPECTED={
    "curves":{"Continuous Line","Broken Line","Continuous Step","Broken Step","Dynamic Area","Broken Area","Base Reference"},
    "offset":{"Past Window","Future Window","Percent","Volume Curve","Volume Columns"},
    "offset-fill":{"Same A","Same B","Mixed A","Mixed B","Past A","Past B","Same","Mixed","Gradient"},
    "markers":{"Circles","Cross","Hidden Points","Step Diamonds"},
    "liquidation":{"Short liquidations","Long liquidations","Net liquidations","Zero"},
}

def scripts(reference, family):
    file=reference/"crates/talyx_chart_native/tests"/f"generate_{FAMILIES[family]}_golden.py"
    tree=ast.parse(file.read_text())
    for node in tree.body:
        if isinstance(node,ast.Assign) and any(isinstance(t,ast.Name) and t.id=="SCRIPTS" for t in node.targets):
            return ast.literal_eval(node.value)
    raise AssertionError("Reference fixture SCRIPTS missing")


async def family_capture(reference,output,family,metadata_only=False):
    with tempfile.TemporaryDirectory(prefix="talyx-shell-pin-") as directory:
        d=Path(directory)
        official=prepare(d/"modules",("market",))
        entry=official/"market/backend/entry.py"
        source=entry.read_text()
        start=source.index("START = ");end=source.index("SESSIONS:",start)
        source=source[:start]+'''import math
START = int(time.time() * 1000) // MINUTE * MINUTE - 165 * MINUTE
HISTORY = []
for i in range(160):
    op = 100.0 + i * .27 + 5.0 * math.sin(i / 7.0)
    close = op + 1.5 * math.sin(i * 1.7)
    HISTORY.append({"time": START + i * MINUTE, "open":op,"high":max(op,close)+.7,"low":min(op,close)-.6,"close":close,"volume":1.0+i%7})
'''+source[end:]
        if family=="liquidation":
            # A synthetic perpetual instrument and periodic liquidation bars;
            # actual native derivative manager, not hand-written Chart frames.
            source=source.replace('BTC["instrumentId"] = instrument_id(BTC)',"""
from vocabulary.instruments import MarketInstrument
BTC=MarketInstrument(venueId="okx",venueName="OKX",symbol="BTC/USDT:USDT",
    displaySymbol="BTC/USDT:USDT",marketType="swap",assetClass="crypto",
    base="BTC",quote="USDT",settle="USDT",contractOrientation="linear",
    calendarId="24_7",currency="USDT").wire_dict()
""").replace("okx:BTC/USDT", "okx:BTC/USDT:USDT")
            source=source.replace('@module.action("instruments.get"',"""
def fixture_columns(rows, series):
    if series.get("capability") != "liquidations":
        return columns(rows)
    rows=[r for r in rows if ((r["time"]-START)//MINUTE)%13!=3]
    idx=[(r["time"]-START)//MINUTE for r in rows]
    return {"time":[ns(r["time"]) for r in rows],
            "longUsd":[str(((i+3)%7)*1500) for i in idx],
            "shortUsd":[str((i%9)*1000) for i in idx]}
@module.action("instruments.get"
""")
            source=source.replace('"columns": columns(rows), "hasMoreBefore": False',
                                  '"columns": fixture_columns(rows,input["series"]), "hasMoreBefore": False')
            source=source.replace('"columns": columns(HISTORY),','"columns": fixture_columns(HISTORY,params["series"]),')
        entry.write_text(source)
        (official/"chart").symlink_to(ROOT/"modules/chart",target_is_directory=True)
        # Seed only the fresh disposable user indicator directory before the
        # real worker starts. The current Linux Python 3.12 image lacks the
        # authoring API's ntpath.isreserved (Python 3.13); no production backend
        # monkeypatch or user file write is required.
        user=d/"user"/"module-files"/"chart"/"indicators"
        user.mkdir(parents=True)
        indicators=[]
        for name,code in (scripts(reference,family) if family!="liquidation" else {}).items():
            filename=f"pin_{name}.py"
            (user/filename).write_text(textwrap.dedent(code).strip()+"\n")
            indicators.append({"name":filename,"source":"user"})
        async with running(d,official_root=official,wait=("market","chart")) as p:
            workspace=await p.workspace(f"Synthetic {family} fixture")
            for indicator in indicators:
                result=await p.call("chart.read_indicator",{"view":"one",**indicator},workspace=workspace)
                assert not result.get("error"),result
            if family=="liquidation":
                indicators=[{"name":"liquidation_flow","params":{"scope":"venue","layout":layout}}
                    for layout in ("stacked","mirrored")]
            chart=await p.call("chart.write_chart",{"operation":{"op":"create","symbol":"okx:BTC/USDT:USDT" if family=="liquidation" else "okx:BTC/USDT",
                "timeframe":"1m","indicators":indicators}},workspace=workspace)
            cid=chart["chartId"]
            await route(p,"chart","POST","/charts/save",workspace,{"charts":[{"chartId":cid,"revision":chart["revision"]}]})
            opaque={"panelType":"chart.main","state":{"version":1,"layout":{"charts":[cid],"active":cid},
                "revisions":{cid:chart["revision"]},"syntheticFixture":family,"keep":[None,{"opaque":True}]}}
            state=window_state({"id":"chart-panel","kind":"module:chart","state":opaque})
            saved=await p.host.workspaces.save({"name":f"Synthetic {family} fixture","workspace":state},workspace)
            before=await p.host.workspaces.load(saved["snapshotId"])
            initial=await p.call("chart.read_chart",{"view":"list"},workspace=workspace)
            origin=f"http://127.0.0.1:{p.port}/"; base=f"ws://127.0.0.1:{p.port}"
            # Probe the actual same saved observer route used by embedded Shell, then release.
            async with websockets.connect(base+"/ws/bridge",origin=origin.rstrip("/")) as bridge:
                stamp=json.loads((await bridge.recv()).split(b"\n")[0])
                module=next(m for m in p.host.definitions() if m["id"]=="chart")
                query={"talyx-session":stamp["session"],"talyx-workspace":workspace,
                       "talyx-preview-snapshot":saved["snapshotId"],"talyx-preview-revision":saved["revision"],
                       "talyx-preview-boot":stamp["bootId"],"talyx-preview-pid":module["pid"],
                       "talyx-preview-digest":module["digest"]}
                meta={};bars=0; missing=False; stacked=False; mirrored=False; derivative_frames={}
                async with websockets.connect(base+f"/m/chart/streams/native-preview/{cid}?"+urlencode(query)) as sock:
                    async with asyncio.timeout(40):
                        while not EXPECTED[family] <= meta.keys() or bars<160 or (family=="liquidation" and not (stacked and mirrored and missing)):
                            item=json.loads(await sock.recv())
                            if item.get("type")=="bars" and item.get("op")=="replace":
                                bars=len(item["time"])
                            elif item.get("type")=="indicator" and item.get("op")=="replace":
                                for plot in item["meta"]:
                                    meta[plot.get("title") or plot["id"]]=plot
                                    stacked|=plot.get("stackWith")=="long_liq"
                                    mirrored|=plot.get("invert") is True
                                if family=="liquidation":
                                    derivative_frames[item["instanceId"]]=item["meta"]
                                missing|=any(v is None for col in item.get("values",{}).values() for v in col)
                            elif item.get("type")=="indicator_error" or set(item)=={"end"}:
                                raise AssertionError(item)
                assert not p.host.workspaces.sessions
                assert bars>=160 and missing,(family,bars,missing)
                if family=="curves":
                    assert {"line","linebr","stepline","steplinebr","area","areabr"} <= {m.get("style") for m in meta.values()}
                elif family=="offset":
                    assert meta["Past Window"]["offset"]==-3 and meta["Future Window"]["offset"]==4
                    assert meta["Past Window"]["show_last"]==24 and meta["Percent"]["format"]=="percent"
                elif family=="offset-fill":
                    assert meta["Same"]["show_last"]==30 and meta["Mixed"]["show_last"]==33
                    assert meta["Same"].get("fillgaps",False) is False and meta["Mixed"]["fillgaps"] is True
                elif family=="liquidation":
                    assert stacked and mirrored and len(derivative_frames)==2
                elif family=="markers":
                    assert meta["Circles"]["style"]=="circles" and meta["Cross"]["style"]=="cross"
                    assert meta["Step Diamonds"]["style"]=="stepline_diamond" and meta["Hidden Points"]["linewidth"]==0
            async with asyncio.timeout(10):
                while p.host.workspaces.native_chart_previews:await asyncio.sleep(.05)
            if metadata_only:
                assert await p.host.workspaces.load(saved["snapshotId"])==before
                print(f"{family}: real {bars} bars, metadata verified {list(meta)}",flush=True)
                return
            target=output/family
            target.mkdir(parents=True,exist_ok=True)
            exe=ROOT/"crates/talyx_native_shell/target/debug/examples/capture_shell"
            cap=await asyncio.create_subprocess_exec(str(exe),str(target),base+"/ws/bridge",origin,
                "--workspace","--inspect-chart","--canvas",env=dict(os.environ,LIBGL_ALWAYS_SOFTWARE="1"))
            assert await asyncio.wait_for(cap.wait(),60)==0
            screenshot=target/"talyx-native-embedded-chart.png"
            assert screenshot.is_file() and screenshot.stat().st_size>10000
            async with asyncio.timeout(15):
                while (await p.call("market.subscribers"))["sessions"]:await asyncio.sleep(.05)
            assert await p.host.workspaces.load(saved["snapshotId"])==before
            assert await p.call("chart.read_chart",{"view":"list"},workspace=workspace)==initial
            print(f"{family}: real {bars} bars, {len(meta)} worker outputs, opaque snapshot/chart unchanged, actual embedded capture {screenshot}",flush=True)
            (target/"worker-metadata.json").write_text(json.dumps({"family":family,"bars":bars,"plots":meta,
                "shellParent":PARENT,"chartPin":PIN,"synthetic":True,"renderer":"Linux Mesa/EGL actual egui Shell","derivativeFrames":derivative_frames},indent=2))


async def main():
    parser=argparse.ArgumentParser()
    parser.add_argument("reference",type=Path)
    parser.add_argument("output",type=Path)
    parser.add_argument("--family",choices=FAMILIES,action="append")
    parser.add_argument("--metadata-only",action="store_true")
    args=parser.parse_args()
    reference=args.reference.resolve();output=args.output.resolve()
    actual=subprocess.check_output(["git","-C",str(reference),"rev-parse","HEAD"],text=True).strip()
    assert actual==PIN,(actual,PIN)
    for family in args.family or FAMILIES:
        await family_capture(reference,output,family,args.metadata_only)

if __name__=="__main__":asyncio.run(main())
