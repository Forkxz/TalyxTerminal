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
from contextlib import closing
import sqlite3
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

PIN="1984ef4d4a3531afb1e93cb4925b82d807956789"
PARENT="cb5e16de7b584da34c54bca03c1256ffa59f771e"
FAMILIES={"curves":"pine_curve","offset":"pine_offset","offset-fill":"pine_fill_offset","markers":"pine_marker","liquidation":None,
          "annotations":"pine_annotation","ohlc":"pine_ohlc","colors":"pine_color"}
EXPECTED={
    "curves":{"Continuous Line","Broken Line","Continuous Step","Broken Step","Dynamic Area","Broken Area","Base Reference"},
    "offset":{"Past Window","Future Window","Percent","Volume Curve","Volume Columns"},
    "offset-fill":{"Same A","Same B","Mixed A","Mixed B","Past A","Past B","Same","Mixed","Gradient"},
    "markers":{"Circles","Cross","Hidden Points","Step Diamonds"},
    "liquidation":{"Short liquidations","Long liquidations","Net liquidations","Zero"},
    "annotations":{"Buy","Letter","Direction","Absolute","Data only","Anchor","Local","Forced"},
    "ohlc":{"Dynamic Candles","Wick Only","Unnamed Body","All NA","Forced Candles","Local Mark",
            "Dynamic Bars","Static Bars","Hidden Bars","Data Only"},
    "colors":{"Base BG","Later BG","Base bars","Later bars","Local BG","Forced BG","Local bars"},
}

def scripts(reference, family):
    file=reference/"crates/talyx_chart_native/tests"/f"generate_{FAMILIES[family]}_golden.py"
    tree=ast.parse(file.read_text())
    for node in tree.body:
        if isinstance(node,ast.Assign) and any(isinstance(t,ast.Name) and t.id=="SCRIPTS" for t in node.targets):
            return ast.literal_eval(node.value)
    raise AssertionError("Reference fixture SCRIPTS missing")


def validate_new_family(family,meta,frames,document,bars):
    """Actual worker contracts, not generated frames. IDs may repeat across indicators."""
    assert document is not None
    panes={p["id"] for p in document["panes"]}
    instances={i["id"]:i["paneId"] for i in document["indicators"]}
    def values(title,suffix=""):
        m=meta[title]
        col=frames[title]["values"][m["id"]+suffix]
        assert len(col)>=bars
        return col
    def colors(title):
        m=meta[title]
        col=frames[title]["colors"][m["id"]]
        assert len(col)>=bars
        return col
    def pane(title):
        return instances[frames[title]["instanceId"]]
    def local_forced(local,forced):
        assert pane(local)==pane(forced) and pane(local)!="price" and pane(local) in panes
        assert meta[local]["overlay"] is False and meta[forced]["overlay"] is True
        assert meta[forced]["force_overlay"] is True

    if family=="annotations":
        assert meta["Buy"]["kind"]=="shape" and meta["Buy"]["location"]=="bottom"
        assert meta["Buy"]["offset"]==-2 and meta["Buy"]["show_last"]==42
        assert meta["Letter"]["kind"]=="char" and meta["Letter"]["char"]=="R" and meta["Letter"]["offset"]==2
        assert meta["Direction"]["kind"]=="arrow" and meta["Direction"]["dynamic"]
        assert meta["Absolute"]["location"]=="absolute" and meta["Data only"]["display"]=="data_window"
        assert None in values("Buy") and any(v==0 for v in values("Buy"))
        direction=values("Direction")
        assert any(v>0 for v in direction if v is not None) and any(v<0 for v in direction if v is not None)
        assert any(isinstance(v,list) and len(v)==2 for v in colors("Direction"))
        assert any(isinstance(v,list) and len(v)==2 for v in colors("Buy"))
        assert pane("Buy")=="price"
        local_forced("Local","Forced")
    elif family=="ohlc":
        for title in ("Dynamic Candles","Wick Only","Unnamed Body","All NA","Forced Candles",
                      "Dynamic Bars","Static Bars","Hidden Bars","Data Only"):
            for field in ("open","high","low","close"):
                values(title," ("+field+")")
        assert meta["Dynamic Candles"]["kind"]=="candle" and meta["Dynamic Candles"]["dynamic"]
        assert meta["Wick Only"]["color"]=="na" and meta["Wick Only"]["bordercolor"]=="na"
        assert all(meta["All NA"][field]=="na" for field in ("color","wickcolor","bordercolor"))
        assert None in values("Dynamic Candles"," (close)") and None not in values("Dynamic Candles"," (open)")
        assert None in values("Dynamic Bars"," (close)")
        assert any(isinstance(v,list) and len(v)==3 and v[0]=="na" and v[1] not in ("na",None)
                   for v in colors("Dynamic Candles"))
        assert any(isinstance(v,list) and len(v)==3 and v[0] is None and v[1] not in ("na",None)
                   and v[2] is None for v in colors("Unnamed Body"))
        assert meta["Dynamic Bars"]["kind"]=="bar" and meta["Dynamic Bars"]["format"]=="percent"
        assert "na" in colors("Dynamic Bars") and meta["Data Only"]["display"]=="data_window"
        local_forced("Local Mark","Forced Candles")
        assert pane("Dynamic Candles")!=pane("Dynamic Bars") and pane("Dynamic Bars")!="price"
    elif family=="colors":
        for title in EXPECTED[family]:
            assert not frames[title]["values"], "Background/bar color worker is color-only"
            column=colors(title)
            assert "na" in column and any(isinstance(v,str) and v.startswith("#") for v in column)
        assert meta["Later BG"]["kind"]=="bgcolor" and meta["Later BG"]["offset"]==1
        assert meta["Later BG"]["show_last"]==3 and meta["Later bars"]["offset"]==-1
        assert meta["Local bars"]["kind"]=="barcolor" and meta["Local bars"]["offset"]==1
        local_forced("Local BG","Forced BG")
        assert pane("Base BG")=="price" and pane("Local BG")==pane("Local bars")
        assert len(panes)>=2, "Background-only pane missing"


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
            snapshot_path=p.host.workspaces._snapshot_path(saved["snapshotId"])
            before_bytes=snapshot_path.read_bytes()
            database=d/"data"/"modules"/"chart"/"chart.db"
            def chart_rows():
                # Exact scoped persisted bytes/versions; no Store startup, SQL
                # writes, or mutation of the actual worker DB.
                with closing(sqlite3.connect(database.as_uri()+"?mode=ro",uri=True)) as db:
                    db.execute("PRAGMA query_only=ON")
                    return db.execute("SELECT id,workspace,revision,document,saved_revision,saved_document "
                                      "FROM charts WHERE workspace=? ORDER BY id",(workspace,)).fetchall()
            before_rows=chart_rows()
            assert len(before_rows)==1 and before_rows[0][0]==cid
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
                meta={};bars=0; missing=False; stacked=False; mirrored=False; derivative_frames={};plot_frames={};document=None
                async with websockets.connect(base+f"/m/chart/streams/native-preview/{cid}?"+urlencode(query)) as sock:
                    async with asyncio.timeout(40):
                        while (not EXPECTED[family] <= meta.keys() or bars<160 or document is None
                               or (family=="liquidation" and not (stacked and mirrored and missing))):
                            item=json.loads(await sock.recv())
                            if item.get("type")=="document":
                                document=item["document"]
                                assert document["id"]==cid
                            elif item.get("type")=="bars" and item.get("op")=="replace":
                                bars=len(item["time"])
                            elif item.get("type")=="indicator" and item.get("op")=="replace":
                                for plot in item["meta"]:
                                    title=plot.get("title") or plot["id"]
                                    meta[title]=plot
                                    plot_frames[title]=item
                                    stacked|=plot.get("stackWith")=="long_liq"
                                    mirrored|=plot.get("invert") is True
                                if family=="liquidation":
                                    derivative_frames[item["instanceId"]]=item["meta"]
                                missing|=any(v is None for col in item.get("values",{}).values() for v in col)
                            elif item.get("type")=="indicator_error" or set(item)=={"end"}:
                                raise AssertionError(item)
                assert not p.host.workspaces.sessions
                assert bars>=160 and (missing or family=="colors"),(family,bars,missing)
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
                else:
                    validate_new_family(family,meta,plot_frames,document,bars)
            async with asyncio.timeout(10):
                while p.host.workspaces.native_chart_previews:await asyncio.sleep(.05)
            if metadata_only:
                assert await p.host.workspaces.load(saved["snapshotId"])==before
                assert snapshot_path.read_bytes()==before_bytes and chart_rows()==before_rows
                assert await p.call("chart.read_chart",{"view":"list"},workspace=workspace)==initial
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
            assert snapshot_path.read_bytes()==before_bytes and chart_rows()==before_rows
            assert await p.call("chart.read_chart",{"view":"list"},workspace=workspace)==initial
            print(f"{family}: real {bars} bars, {len(meta)} worker outputs, opaque snapshot/chart unchanged, actual embedded capture {screenshot}",flush=True)
            (target/"worker-metadata.json").write_text(json.dumps({"family":family,"bars":bars,"plots":meta,
                "shellParent":PARENT,"chartPin":PIN,"synthetic":True,"renderer":"Linux Mesa/EGL actual egui Shell","derivativeFrames":derivative_frames,
                "paneIds":document["panes"],"indicatorPanes":document["indicators"],"persistedSnapshotAndChartRowsUnchanged":True},indent=2))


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
