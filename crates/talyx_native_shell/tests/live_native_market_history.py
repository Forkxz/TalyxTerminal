"""Actual isolated Host + original Chart + original Market worker.
Test-only endpoint injection into a freshly created disposable app; no
production route, generic proxy, desktop token or user profile. Only one
bounded recorded order_book read (actual Market read_series fill:none).
"""
from __future__ import annotations
import asyncio
from contextlib import asynccontextmanager,closing
from dataclasses import dataclass,field
import json
import hashlib
import os
from pathlib import Path
import secrets
import shutil
import sqlite3
import sys
import tempfile
import time
from urllib.parse import urlencode
import uvicorn
import websockets
from fastapi import Request
from fastapi.responses import JSONResponse
from talyx_sdk.errors import ContractError

ROOT=Path(__file__).resolve().parents[3]
sys.path.insert(0,str(ROOT/"tests/platform"))
from harness import Host,HostConfig,MemorySecrets,Running,create_app,server_options,free_port,window_state,route
from host.native_save import chart_manifest
from live_native_chart_module import wait_for
from vocabulary.instruments import MarketInstrument,market_data_series

PATH="/__fixture__/native-market-history"
OP="recorded_order_book"
CAP="market.read_series"

def deny(reason="Native Market fixture scope denied",status=403):
    return JSONResponse({"error":reason},status_code=status)

def canonical(value):
    return json.dumps(value,sort_keys=True,separators=(",",":"),allow_nan=False)

def decode(raw):
    def unique(pairs):
        result={}
        for key,value in pairs:
            if key in result:raise ValueError("duplicate key")
            result[key]=value
        return result
    return json.loads(raw,object_pairs_hook=unique,parse_constant=lambda _: (_ for _ in ()).throw(ValueError("nonfinite")))

@dataclass
class Grant:
    token:str=field(repr=False)
    lease:object
    bridge:object
    market_process:object
    market_endpoint:object
    market_item:object
    chart_process:object
    chart_endpoint:object
    chart_item:object
    scope:dict
    expected:dict
    market_request:dict
    deadline:float
    hold_result:bool=False
    used:bool=False
    dispatched:int=0
    provider_returned:asyncio.Event=field(default_factory=asyncio.Event)

class FixtureGate:
    def __init__(self,host):
        assert any(part.startswith("talyx-native-market-") for part in host.config.data_dir.parts)
        assert isinstance(host.config.secrets_store,MemorySecrets) and host.config.desktop_token is None
        self.host=host;self.grants=[]

    def issue(self,lease,document,revision,seed,*,hold_result=False):
        # Only test harness issues a one-use, short lifetime grant after a
        # real preview Document from the official Chart worker. No external
        # endpoint mints tokens; no user desktop credential is used.
        h=self.host;ws=lease.workspace_id
        assert lease.chart_id==document["id"]
        assert document["instrument"]["instrumentId"]==seed["instrumentId"]
        book=market_data_series(MarketInstrument.from_wire(document["instrument"]),"order_book",
            timeframe="1m").to_dict()
        assert book["sessionScope"]==document["series"]["sessionScope"]
        assert book==seed["series"]
        start,end=int(seed["start"]),int(seed["end"])
        assert 0<end-start<120_000_000_000 and end<time.time_ns()
        mp=h.supervisor.processes["market"];cp=h.supervisor.processes["chart"]
        mi=h.catalog.modules["market"];ci=h.catalog.modules["chart"]
        scope={"workspaceId":ws,"snapshotId":lease.snapshot_id,"snapshotRevision":lease.revision,
            "chartId":lease.chart_id,"chartRevision":revision,"bootId":h.boot_id,"session":lease.session,
            "chartPid":cp.endpoint.pid,"chartDigest":ci.digest,"marketPid":mp.endpoint.pid,"marketDigest":mi.digest,
            "instrumentId":seed["instrumentId"],"chartSeriesId":document["series"]["seriesId"],
            "chartTimeframe":document["series"]["timeframe"],"chartPriceBasis":document["series"]["priceBasis"],
            "chartAdjustment":document["series"]["adjustment"],"orderBookSeries":book}
        range_={"start":seed["start"],"end":seed["end"],"limit":2,"fill":"none"}
        expected={"operation":OP,"scope":scope,"range":range_}
        market_request={"instrumentId":seed["instrumentId"],"series":book,**range_}
        grant=Grant(secrets.token_urlsafe(32),lease,h.sessions[lease.session],mp,mp.endpoint,mi,cp,cp.endpoint,ci,
            scope,expected,market_request,time.monotonic()+90,hold_result)
        self.grants.append(grant);return grant

    def live(self,g):
        h=self.host;s=g.scope;l=g.lease;ws=s["workspaceId"]
        mp=h.supervisor.processes.get("market");cp=h.supervisor.processes.get("chart")
        mi=h.catalog.modules.get("market");ci=h.catalog.modules.get("chart")
        return bool(time.monotonic()<g.deadline and h.boot_id==s["bootId"]
            and h.sessions.get(l.session) is g.bridge and l.session==s["session"]
            and h.workspaces.session_workspace(l.session) is None and l.session not in h.shell_sessions
            and h.workspaces.native_chart_previews.get(ws) is l and not l.revoked.is_set() and l.module_valid()
            and l.chart_id==s["chartId"] and l.snapshot_id==s["snapshotId"] and l.revision==s["snapshotRevision"]
            and h.workspaces.is_open(ws) and not h.workspaces.chart_window_streams.get(ws)
            and not h.workspaces.window_of(ws)
            and h.workspaces.open_record(ws)["snapshotId"]==s["snapshotId"]
            and h.workspaces.open_record(ws)["unsaved"] is not True
            and mp is g.market_process and mp.endpoint is g.market_endpoint and mp.state=="ready"
            and mi is g.market_item and mi.source=="official" and mi.enabled and mi.digest==s["marketDigest"]
            and mp.endpoint.pid==s["marketPid"]
            and cp is g.chart_process and cp.endpoint is g.chart_endpoint and cp.state=="ready"
            and ci is g.chart_item and ci.source=="official" and ci.enabled and ci.digest==s["chartDigest"]
            and cp.endpoint.pid==s["chartPid"] and "market" in ci.requires)

    async def verify(self,g):
        if not self.live(g):return False
        h=self.host;s=g.scope
        try:
            saved=await h.workspaces.load(s["snapshotId"])
            if (saved["workspaceId"]!=s["workspaceId"] or saved["revision"]!=s["snapshotRevision"]
                    or chart_manifest(saved["workspace"])!=[{"chartId":s["chartId"],"revision":s["chartRevision"]}]):
                return False
            # Caller derived from the actual admitted real bridge, not a claimed
            # module identity. Host router performs its original authorization.
            caller=g.bridge.caller({"ws":s["workspaceId"]})
            result=await h.internal.call(caller,"chart.read_chart",{"view":"one","chartId":s["chartId"]})
            chart=result["chart"]
            if (result["view"]!="one" or chart["chartId"]!=s["chartId"]
                or chart["revision"]!=s["chartRevision"] or chart["instrumentId"]!=s["instrumentId"]
                or chart["timeframe"]!=s["chartTimeframe"] or chart["priceBasis"]!=s["chartPriceBasis"]
                or chart["adjustment"]!=s["chartAdjustment"] or not chart["saved"] or result["replay"]["active"]):
                return False
            h.authorize(caller,CAP,"call")
            routed=h.resolve(CAP,caller,"call")
            return routed.module=="market" and routed.endpoint is g.market_endpoint and routed.effects==("read",) and self.live(g)
        except (ContractError,KeyError,ValueError,TypeError):
            return False

    async def read(self,request:Request):
        # Native fixture launch only. Any Origin (including the configured UI
        # origin) is denied; no desktop Bearer, cookie, generic bridge or query.
        if request.headers.getlist("origin") or request.headers.getlist("cookie") or request.url.query:
            return deny()
        values=request.headers.getlist("authorization")
        if len(values)!=1 or not values[0].isascii() or len(values[0])>128:return deny()
        g=next((item for item in self.grants if secrets.compare_digest(values[0],"Bearer "+item.token)),None)
        if g is None or g.used or not self.live(g):return deny()
        try:
            raw=bytearray()
            async for part in request.stream():
                raw+=part
                if len(raw)>8192:return deny("Request exceeds fixture bound",413)
            if canonical(decode(raw))!=canonical(g.expected):return deny()
        except (ValueError,TypeError,UnicodeError):return deny()
        if not await self.verify(g) or g.used:return deny()
        g.used=True
        caller=g.bridge.caller({"ws":g.scope["workspaceId"]})
        g.dispatched+=1
        # Fixed original public action and immutable server-authored params.
        # No client-selected capability. Original router re-checks authorization.
        task=asyncio.create_task(self.host.internal.call(caller,CAP,g.market_request))
        revoke=asyncio.create_task(g.lease.revoked.wait())
        try:
            done,_=await asyncio.wait([task,revoke],timeout=10,return_when=asyncio.FIRST_COMPLETED)
            if task not in done or revoke in done or not self.live(g):return deny("Observer revoked",409)
            result=task.result()
            print("fixture Market result metadata", {k:result.get(k) for k in ("instrumentId","seriesId","fill","forming")}, "columns", list(result.get("columns",{})), "time", result.get("columns",{}).get("time"),flush=True)
            # Identity/bounded envelope only. Shared Chart crate owns any
            # Market DTO reducer, rendering and financial interpretation.
            if (result["instrumentId"]!=g.scope["instrumentId"] or result["seriesId"]!=g.scope["orderBookSeries"]["seriesId"]
                or result["fill"]!={"state":"skipped","problem":None} or result.get("forming") is not None
                or len(result["columns"]["time"])>2
                or any(not int(g.market_request["start"])<=int(t)<=int(g.market_request["end"])
                    for t in result["columns"]["time"])
                or len(canonical(result))>128*1024):
                return deny("Market result outside grant",409)
            g.provider_returned.set()
            if g.hold_result:
                # Controlled fixture-only pause *after actual provider reply*,
                # before publication: exercise real ordinary stream revocation.
                await asyncio.wait_for(revoke,10)
            if not await self.verify(g) or not self.live(g):return deny("Observer revoked",409)
            return JSONResponse({"operation":OP,"scope":g.scope,"data":result})
        except (ContractError,KeyError,ValueError,TypeError,TimeoutError) as exc:
            print("fixture Market read refused", type(exc).__name__, str(exc), flush=True)
            return deny("Market fixture read refused",409)
        finally:
            for pending in (task,revoke):
                if not pending.done():pending.cancel()
            await asyncio.gather(task,revoke,return_exceptions=True)

@asynccontextmanager
async def running(d):
    official=d/"modules";target=official/"localmarket"
    (target/"backend").mkdir(parents=True);(target/"public").mkdir()
    (target/"__init__.py").touch();(target/"backend/__init__.py").touch()
    shutil.copyfile(ROOT/"crates/talyx_native_shell/tests/native_market_fixture_worker.py",target/"backend/entry.py")
    shutil.copyfile(ROOT/"tests/fixtures/platform/localmarket/talyx.module.json",target/"talyx.module.json")
    shutil.copyfile(ROOT/"modules/market/public/contract.json",target/"public/contract.json")
    (official/"chart").symlink_to(ROOT/"modules/chart",target_is_directory=True)
    port=free_port()
    host=Host(HostConfig(data_dir=d/"data",user_dir=d/"user",port=port,official_root=official,
        ui_url=f"http://127.0.0.1:{port}/",secrets_store=MemorySecrets(),only={"chart","market"},signal_port=0))
    app=create_app(host)
    assert not any(getattr(r,"path",None)==PATH for r in app.routes), "fixture endpoint must be absent from production app"
    gate=FixtureGate(host)
    app.add_api_route(PATH,gate.read,methods=["POST"])
    server=uvicorn.Server(uvicorn.Config(app,**server_options(port)))
    serving=asyncio.create_task(server.serve())
    while not server.started:
        if serving.done():serving.result()
        await asyncio.sleep(.02)
    p=Running(host,port)
    try:
        await p.ready("market","chart",seconds=60)
        yield p,gate
    finally:
        server.should_exit=True;await serving

async def main():
    assert os.environ.get("TALYX_NATIVE_DISPOSABLE_MARKET")=="yes", "explicit disposable fixture required"
    with tempfile.TemporaryDirectory(prefix="talyx-native-market-") as directory:
        d=Path(directory)
        async with running(d) as (p,gate):
            root=d/"data/modules/market"
            seed=json.loads((root/"native-market-fixture-scope.json").read_text())
            book_dir=root/"series"/seed["instrumentId"]/"order_book.last.continuous.1m"
            def book_bytes():
                return {str(f.relative_to(book_dir)):hashlib.sha256(f.read_bytes()).hexdigest()
                    for f in book_dir.rglob("*") if f.is_file()}
            original_book=book_bytes()
            assert original_book and any(x.endswith(".parquet") for x in original_book)

            ws=await p.workspace("Synthetic order-book transport fixture")
            c=await p.call("chart.write_chart",{"operation":{"op":"create","symbol":seed["instrumentId"],"timeframe":"1m"}},workspace=ws)
            cid,rev=c["chartId"],c["revision"]
            await route(p,"chart","POST","/charts/save",ws,{"charts":[{"chartId":cid,"revision":rev}]})
            state=window_state({"id":"chart","kind":"module:chart","state":{"panelType":"chart.main","state":{
                "version":1,"layout":{"arrangement":"1","charts":[cid],"active":cid},"revisions":{cid:rev},"opaque":[None,1]}}})
            saved=await p.host.workspaces.save({"name":"Synthetic order-book transport fixture","workspace":state},ws)
            path=p.host.workspaces._snapshot_path(saved["snapshotId"]);before=path.read_bytes()
            def rows():
                with closing(sqlite3.connect((d/"data/modules/chart/chart.db").as_uri()+"?mode=ro",uri=True)) as db:
                    db.execute("PRAGMA query_only=ON")
                    return db.execute("SELECT id,workspace,revision,document,saved_revision,saved_document FROM charts WHERE workspace=? ORDER BY id",(ws,)).fetchall()
            original=rows()
            base=f"ws://127.0.0.1:{p.port}";origin=f"http://127.0.0.1:{p.port}"
            # Existing authorized fixture web UI session, configured at actual isolated
            # Host startup; never use a user's origin or desktop token for Market.
            async with websockets.connect(base+"/ws/bridge",origin=origin) as bridge:
                stamp=json.loads((await bridge.recv()).split(b"\n")[0])
                definition=next(x for x in p.host.definitions() if x["id"]=="chart")
                params={"talyx-session":stamp["session"],"talyx-workspace":ws,"talyx-preview-snapshot":saved["snapshotId"],
                    "talyx-preview-revision":saved["revision"],"talyx-preview-boot":stamp["bootId"],
                    "talyx-preview-pid":definition["pid"],"talyx-preview-digest":definition["digest"]}
                async with websockets.connect(base+f"/m/chart/streams/native-preview/{cid}?"+urlencode(params)) as preview:
                    async with asyncio.timeout(15):
                        while True:
                            frame=json.loads(await preview.recv())
                            if frame.get("type")=="document":break
                    assert frame["revision"]==rev and frame["document"]["id"]==cid
                    assert not p.host.workspaces.sessions
                    lease=p.host.workspaces.native_chart_previews[ws]
                    g=gate.issue(lease,frame["document"],rev,seed)
                    pending=gate.issue(lease,frame["document"],rev,seed,hold_result=True)
                    unused=gate.issue(lease,frame["document"],rev,seed)
                    env=dict(os.environ,TALYX_NATIVE_MARKET_FIXTURE_URL=origin+PATH,
                        TALYX_NATIVE_MARKET_FIXTURE_GRANT=g.token,TALYX_NATIVE_MARKET_FIXTURE_PENDING=pending.token,
                        TALYX_NATIVE_MARKET_FIXTURE_UNUSED=unused.token,
                        TALYX_NATIVE_MARKET_FIXTURE_REQUEST=canonical(g.expected))
                    proc=await asyncio.create_subprocess_exec("cargo","test","--offline","--locked",
                        "--manifest-path",str(ROOT/"crates/talyx_native_shell/Cargo.toml"),"--test","native_market_fixture",
                        "actual_scoped_market_history","--","--ignored","--nocapture",env=env)
                    try:
                        await wait_for(lambda:pending.provider_returned.is_set() or proc.returncode is not None)
                        assert proc.returncode is None
                        assert g.dispatched==1 and pending.dispatched==1
                        # Real ordinary Chart stream wins immediately, before
                        # shown registration. In-flight actual provider reply
                        # remains withheld by the fixture delivery gate.
                        async with websockets.connect(base+"/ws/bridge",origin=origin) as other:
                            rival=json.loads((await other.recv()).split(b"\n")[0])
                            normal=base+f"/m/chart/streams/chart/{cid}?"+urlencode({"talyx-session":rival["session"],"talyx-workspace":ws})
                            async with websockets.connect(normal) as sock:
                                await sock.recv()
                                assert await asyncio.wait_for(proc.wait(),15)==0
                        assert lease.revoked.is_set() and unused.dispatched==0
                    finally:
                        if proc.returncode is None:proc.kill();await proc.wait()
            assert rows()==original and path.read_bytes()==before and book_bytes()==original_book
            assert not (root/"unexpected-book-provider-fetch").exists()
            assert not (root/"unexpected-book-provider-live").exists()
            assert not p.host.workspaces.sessions
            print("Actual isolated original Market read_series fill:none returned two recorded order-book rows; one-use scoped capability, wrong origin/token/scope/request denied, real ordinary stream revoked in-flight delivery, no order-book provider fetch/live, raw Chart rows/snapshot and Market book pointer/Parquet bytes unchanged. No production endpoint.")
if __name__=="__main__":asyncio.run(main())
