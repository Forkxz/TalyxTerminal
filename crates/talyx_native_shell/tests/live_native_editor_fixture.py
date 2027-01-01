"""Actual disposable Host + original official Chart editor protocol oracle.
No native GUI claims from Python; the separate Rust fixture consumes this
identical authenticated transport and shared chart participant.
"""
from __future__ import annotations
import asyncio
from contextlib import closing,asynccontextmanager,nullcontext
import hashlib
import json
import os
from pathlib import Path
import shutil
import sqlite3
import sys
import tempfile
from urllib.parse import urlencode
from uuid import uuid4

import websockets
from websockets.exceptions import ConnectionClosed,InvalidStatus
from talyx_sdk import wire
ROOT=Path(__file__).resolve().parents[3]
sys.path.insert(0,str(ROOT/"tests/platform"))
import harness
from harness import prepare,running,route,window_state
from live_native_chart_embed_pin import market_source
from live_native_chart_module import bridge, claim, closed, heartbeat, identity as host_identity, wait_for
from native_editor_host_fixture import Authority,install
from talyx_sdk.native_save_fence import CHART_DATABASE,admission_state

HERE=Path(__file__).resolve().parent
TABLE="native_editor_fixture_receipts"

def rows(data,ws):
    with closing(sqlite3.connect((data/CHART_DATABASE).as_uri()+"?mode=ro",uri=True)) as db:
        return db.execute("SELECT id,workspace,revision,document,saved_revision,saved_document FROM charts WHERE workspace=? ORDER BY id",(ws,)).fetchall()

def receipts(data,ws):
    with closing(sqlite3.connect((data/CHART_DATABASE).as_uri()+"?mode=ro",uri=True)) as db:
        if db.execute("SELECT 1 FROM sqlite_schema WHERE name=?",(TABLE,)).fetchone() is None:return []
        return [json.loads(row[0]) for row in db.execute(f"SELECT receipt FROM {TABLE} WHERE workspace=?",(ws,))]

@asynccontextmanager
async def fixture(fault=None,multi=False,save=False,save_fault=None,root=None,lock_profile=False,mixed=False,main_dock=False):
    # All edits only in this fresh temporary profile, never a user workspace.
    with (tempfile.TemporaryDirectory(prefix="talyx-native-market-editor-" if mixed else "talyx-native-editor-fixture-") if root is None else nullcontext(root)) as name:
        d=Path(name);authority=Authority(d);authority.save_fault=save_fault
        if mixed:
            assert multi and save
            official=d/"modules";official.mkdir()
            market=official/"market";shutil.copytree(ROOT/"modules/market",market,symlinks=True)
            # Original Market declarations/handlers and storage, deterministic
            # ReplayEgress + MockBook only; actual original panel descriptor.
            shutil.copyfile(HERE/"native_market_fixture_worker.py",market/"backend/entry.py")
        else:
            official=prepare(d/"modules",("market",))
            entry=official/"market/backend/entry.py";entry.write_text(market_source(entry.read_text(),ROOT,"text"))
        chart=official/"chart";shutil.copytree(ROOT/"modules/chart",chart,symlinks=True)
        backend=chart/"backend"
        shutil.copyfile(HERE/"native_editor_worker_fixture.py",backend/"native_editor_worker_fixture.py")
        if save:shutil.copyfile(HERE/"native_editor_save_worker_fixture.py",backend/"native_editor_save_worker_fixture.py")
        cfg=backend/"native-editor-fixture-private.json"
        cfg.write_text(json.dumps({"ticket":authority.worker_ticket,"database":str(d/"data"/CHART_DATABASE),
                                   "fault":fault,"checkpoint":str(d/"checkpoint.json")}));cfg.chmod(0o600)
        routes=backend/"routes.py";text=routes.read_text()
        assert text.count("    return routes\n")==1
        routes.write_text(text.replace("    return routes\n",'''    from .native_editor_worker_fixture import serve_native_editor_fixture
    async def editor_fixture(socket: WebSocket):
        await serve_native_editor_fixture(app, socket)
    editor_fixture.__annotations__ = {"socket": WebSocket}
    routes.add_api_websocket_route("/streams/native-chart-editor-fixture", editor_fixture)
    return routes
'''))
        make_app=harness.create_app
        old_server_options=harness.server_options
        if main_dock:
            # Actual Uvicorn-generated Ping/Pong (random binary payload);
            # exercise long-lived owner checks repeatedly without waiting 60 seconds.
            harness.server_options=lambda port:dict(old_server_options(port),ws_ping_interval=5.0)
        def wrapped(host):
            app=make_app(host);install(app,host,authority);return app
        harness.create_app=wrapped
        instance=None
        try:
            if lock_profile:
                from host.instance import HostInstance
                instance=HostInstance(d/"data");instance.acquire({"fixture":"native-dirty-recovery"})
            async with running(d,official_root=official,wait=("market","chart")) as p:
                ws=await p.workspace("Disposable native editor")
                symbol=(json.loads((d/"data/modules/market/native-market-fixture-scope.json").read_text())["instrumentId"] if mixed else "okx:BTC/USDT")
                if mixed:
                    # Explicit setup of a synthetic global watchlist via the
                    # original API, before any read-only capture measurement.
                    await p.call("market.write_watchlist",{"operation":{"op":"create","name":"Fixture BTC",
                        "sections":[{"name":"Local","symbols":[symbol]}]}},workspace=ws)
                c=await p.call("chart.write_chart",{"operation":{"op":"create","symbol":symbol,"timeframe":"1m"}},workspace=ws)
                cid,rev=c["chartId"],c["revision"]
                c=await p.call("chart.write_chart",{"operation":{"op":"edit","chartId":cid,"baseRevision":rev,
                    "changes":[{"kind":"drawing","tool":"hline","points":[{"time":"2026-12-31T00:00:00Z","price":117.0}]}]}},workspace=ws)
                rev=c["revision"]
                slots=[{"chart":cid,"revision":rev,"epoch":1}]
                if multi:
                    peer=await p.call("chart.write_chart",{"operation":{"op":"create","symbol":symbol,"timeframe":"1m"}},workspace=ws)
                    other=await p.call("chart.write_chart",{"operation":{"op":"edit","chartId":peer["chartId"],"baseRevision":peer["revision"],
                        "changes":[{"kind":"drawing","tool":"hline","points":[{"time":"2026-12-31T00:00:00Z","price":125.0}]}]}},workspace=ws)
                    slots.append({"chart":other["chartId"],"revision":other["revision"],"epoch":2})
                await route(p,"chart","POST","/charts/save",ws,{"charts":[{"chartId":v["chart"],"revision":v["revision"]} for v in slots]})
                before=rows(d/"data",ws);document=json.loads(next(r for r in before if r[0]==cid)[3])
                record=next(x for group in document["drawings"].values() for x in group)
                panels=[{"id":"chart-panel","kind":"module:chart","state":{"panelType":"chart.main","state":{"version":1,
                        "layout":{"charts":[v["chart"] for v in slots],"active":cid},"revisions":{v["chart"]:v["revision"] for v in slots},
                        "opaque":[None,{"keep":"fixture"}]}}}]
                if mixed:
                    panels.append({"id":"market-panel","kind":"module:market","state":{"panelType":"market.main",
                        "state":{"area":"data","market":"a-shares","page":"overview","list":"mine","mode":"conditions",
                                 "data":"sources","getTab":"history"}}})
                layout=window_state(*panels)
                if main_dock:
                    assert mixed
                    # Genuine saved v6 Dockview geometry: two simultaneously
                    # visible groups, Chart wider than the local Market view.
                    chart_leaf,market_leaf=layout["layout"]["grid"]["root"]["data"]
                    chart_leaf["size"]=780;market_leaf["size"]=220
                    layout["layout"]["panels"]["chart-panel"]["title"]="Charts"
                    layout["layout"]["panels"]["market-panel"]["title"]="Market"
                saved=await p.host.workspaces.save({"name":"Disposable native editor","workspace":layout},ws)
                item=next(m for m in p.host.definitions() if m["id"]=="chart")
                approved={"workspace":ws,"snapshot":saved["snapshotId"],"snapshotRevision":saved["revision"],"boot":p.host.boot_id,
                          "pid":item["pid"],"workerDigest":item["digest"],"panel":"chart-panel","chart":cid,"baseRevision":rev,"drawing":record["id"],"epoch":1}
                if multi:approved["slots"]=slots
                if save:
                    assert multi
                    approved["saveFixture"]=True
                if mixed:
                    from host.native_dirty_save import digest
                    market=next(m for m in p.host.definitions() if m["id"]=="market")
                    approved["market"]={"panel":"market-panel","pid":market["pid"],"digest":market["digest"],
                                        "stateDigest":digest(panels[1]["state"]["state"])}
                authority.approve(approved)
                yield p,d,authority,approved,saved,before,record
        finally:
            harness.create_app=make_app
            harness.server_options=old_server_options
            if instance is not None:instance.close()

async def mount(p,authority,approved,saved):
    # Protocol-only fixture client, not native UI proof. Uses original Host
    # actual native presentation and independent session (no shown registration).
    b,stamp=await bridge(p)
    owner=await claim(p,"native-window-owner",stamp,host_identity(p,stamp,approved["workspace"],saved))
    assert owner is not None
    beat=asyncio.create_task(heartbeat(*owner))
    url=f"ws://127.0.0.1:{p.port}/ws/native-chart-editor-fixture"
    body=approved|{"ticket":authority.ticket,"owner":owner[1]["generation"]}
    async def connect(value):
        sock=await websockets.connect(url,additional_headers={"x-talyx-session":stamp["session"]})
        await sock.send(json.dumps(value))
        return sock
    return b,stamp,owner,beat,body,connect

async def coherent(sock,expected):
    # Original SDK bytes decoded without manufacturing any chart frames.
    doc=None;bars=False
    async with asyncio.timeout(15):
        while not (doc and bars):
            raw=await sock.recv();assert isinstance(raw,bytes)
            item=wire.decode(raw)
            if item.get("type")=="document":
                assert item["document"]["id"]==expected["chart"] and item["revision"]==expected["baseRevision"]
                doc=item
            if item.get("type")=="bars" and item.get("op")=="replace" and item.get("time"):bars=True
    return doc

def edit(scope,record):
    points=[dict(p) for p in record["points"]];points[0]["price"]+=2.0
    return {"kind":"edit","scope":scope,"operation":uuid4().hex,"sequence":1,"confirmed":True,
            "commit":{"chartId":scope["chart"],"baseRevision":scope["baseRevision"],"syncChartIds":[],
                      "commands":[{"type":"drawing.update","id":record["id"],"patch":{"points":points}}]}}

async def protocol_case(mode):
    async with fixture(mode if mode in ("before_commit","after_commit") else None) as (p,d,authority,approved,saved,before,record):
        ws=approved["workspace"];snapshot=p.host.workspaces._snapshot_path(saved["snapshotId"]).read_bytes()
        b,stamp,owner,beat,body,connect=await mount(p,authority,approved,saved)
        sock=None
        try:
            try:
                invalid=await websockets.connect(f"ws://127.0.0.1:{p.port}/ws/bridge",origin="http://invalid.local")
                await invalid.close()
                raise AssertionError("Wrong Origin permitted")
            except InvalidStatus:pass
            for wrong in (body|{"ticket":"0"*64},body|{"chart":"foreign"},body|{"baseRevision":approved["baseRevision"]-1},body|{"owner":"0"*32}):
                s=await connect(wrong);await closed(s);await s.close()
            assert not authority.used and rows(d/"data",ws)==before and not receipts(d/"data",ws)
            # A caller cannot proxy the private worker endpoint through /m.
            url=f"ws://127.0.0.1:{p.port}/m/chart/streams/native-chart-editor-fixture?"+urlencode({"talyx-session":stamp["session"],"talyx-workspace":ws})
            try:
                invalid=await websockets.connect(url)
                await closed(invalid);await invalid.close()
            except InvalidStatus:pass
            sock=await connect(body)
            ready=json.loads(await sock.recv());scope=ready["scope"]
            assert ready["editorAuthorized"] is True and ready["workspaceSaveAuthorized"] is False and authority.used
            await coherent(sock,scope)
            cmd=edit(scope,record)
            if mode=="ordinary":
                ob,ostamp=await bridge(p)
                try:
                    url=f"ws://127.0.0.1:{p.port}/m/chart/streams/chart/{scope['chart']}?"+urlencode({"talyx-session":ostamp["session"],"talyx-workspace":ws})
                    async with websockets.connect(url) as ordinary:
                        await ordinary.recv();await wait_for(lambda:not p.host.workspaces.native_chart_module_owners)
                        await sock.close()
                finally:await ob.close()
                assert rows(d/"data",ws)==before and not receipts(d/"data",ws)
            elif mode in ("before_commit","after_commit"):
                await sock.send(json.dumps(cmd))
                await wait_for(lambda:(d/"checkpoint.json").exists())
                checkpoint=json.loads((d/"checkpoint.json").read_text())
                assert checkpoint=={"phase":mode,"pid":approved["pid"],"operation":cmd["operation"]}
                actual=rows(d/"data",ws);r=receipts(d/"data",ws)
                if mode=="before_commit":assert actual==before and not r
                else:
                    assert len(r)==1 and r[0]["operation"]==cmd["operation"] and actual[0][2]==before[0][2]+1
                    assert actual[0][4:]==before[0][4:]
                # Kill the actual worker, not a mock. No acknowledgement was
                # delivered before this checkpoint; late output is forbidden.
                os.kill(checkpoint["pid"],9)
                async with asyncio.timeout(10):
                    try:
                        while True:
                            raw=await sock.recv()
                            assert not isinstance(raw,str),"Unexpected post-kill acknowledgement"
                    except ConnectionClosed:pass
                await wait_for(lambda:p.process("chart").endpoint is not None and p.process("chart").endpoint.pid!=approved["pid"] and p.process("chart").state=="ready")
                assert rows(d/"data",ws)==actual and receipts(d/"data",ws)==r
                assert authority.used
            else:
                await sock.send(json.dumps(cmd))
                ack=None;document=None
                async with asyncio.timeout(15):
                    while ack is None or document is None:
                        raw=await sock.recv()
                        if isinstance(raw,str):
                            item=json.loads(raw)
                            assert item["kind"]=="ack" and item["scope"]==scope and item["operation"]==cmd["operation"] and item["status"]==200
                            assert item["result"]["syncedCharts"]==[] and item["result"]["drawingGroup"]
                            ack=item
                        else:
                            item=wire.decode(raw)
                            if item.get("type")=="document" and item["revision"]==scope["baseRevision"]+1:document=item
                actual=rows(d/"data",ws);r=receipts(d/"data",ws)
                assert len(r)==1 and r[0]["operation"]==cmd["operation"] and actual[0][2]==before[0][2]+1
                assert actual[0][4:]==before[0][4:] and json.loads(actual[0][3])==document["document"]
                await sock.send(json.dumps(cmd)) # replay must close; may have queued bytes
                async with asyncio.timeout(10):
                    try:
                        while True:await sock.recv()
                    except ConnectionClosed:pass
                assert rows(d/"data",ws)==actual and receipts(d/"data",ws)==r
            assert p.host.workspaces._snapshot_path(saved["snapshotId"]).read_bytes()==snapshot and admission_state(d/"data")=="clear"
            assert not p.host.workspaces.sessions and not p.host.workspaces.native_writer_reservations
            print("PASS",mode,"actual Host/worker fixture protocol",flush=True)
        finally:
            if sock is not None:await sock.close()
            beat.cancel();await asyncio.gather(beat,return_exceptions=True);await owner[0].close();await b.close()

async def default_denied():
    with tempfile.TemporaryDirectory(prefix="talyx-editor-default-denied-") as path:
        d=Path(path)
        async with running(d,test_modules=("echo",),wait=("echo",)) as p:
            b,stamp=await bridge(p)
            try:
                try:
                    opened=await websockets.connect(f"ws://127.0.0.1:{p.port}/ws/native-chart-editor-fixture",
                        additional_headers={"x-talyx-session":stamp["session"]})
                    await opened.close();raise AssertionError("Default Host exposes fixture editor")
                except InvalidStatus:pass
            finally:await b.close()
    print("PASS default Host editor route absent",flush=True)

async def main():
    assert os.environ.get("TALYX_NATIVE_DISPOSABLE_EDITOR")=="yes"
    await default_denied()
    for case in ("ordinary","commit","before_commit","after_commit"):await protocol_case(case)

if __name__=="__main__":asyncio.run(main())
