"""Disposable original Host+official Chart+synthetic Market Chart configuration.
No actual user workspace/provider; original Host creates a fixture baseline snapshot.
Native configuration requests perform no workspace save.
Run from repo root with Host/PyneCore dependencies.
"""
import asyncio
import json
import os
from pathlib import Path
import sqlite3
from contextlib import closing
import tempfile

import httpx
import uvicorn
import websockets
from host.app import Host, HostConfig
from host.secrets import MemorySecrets
from host.server import create_app, server_options
from tests.platform.harness import Running, free_port, prepare, window_state
from tests.platform.test_window import Window

ROOT=Path(__file__).resolve().parents[3]

async def main():
    with tempfile.TemporaryDirectory(prefix="talyx-chart-configuration-") as directory:
        root=Path(directory)
        official=prepare(root/"modules",("market",))
        # Original Host reconstructs PYTHONPATH from the official module's
        # import parent, not the calling process's inherited PYTHONPATH.
        # Supply the verified patched PyneCore runtime only in this temporary
        # fixture root, never in the shared venv or original repository.
        if (pine_site:=os.environ.get("TALYX_NATIVE_PATCHED_PYNE_SITE")):
            site=Path(pine_site).resolve(strict=True)
            package=site/"pynecore"
            assert (package/"core/runner_context.py").is_file(), "Patched PineCore required"
            (root/"pynecore").symlink_to(package,target_is_directory=True)
            for metadata in site.glob("pynesys_pynecore-*.dist-info"):
                (root/metadata.name).symlink_to(metadata,target_is_directory=True)
        # Original test Market fixture is minute-only. Adapt only its copied,
        # disposable rows source, not original Market or Chart/Host. Aggregate
        # actual deterministic warmup minute rows into complete 5m source
        # bars, keep the original SDK action/stream contracts and selected
        # backend-generated seriesId; no frontend-generated series or bars.
        market_file=official/"market/backend/entry.py"
        copied=market_file.read_text()
        needle="def columns(rows: list[dict]) -> dict:"
        addition="""def selected_rows(series: dict) -> list[dict]:
    if series.get("timeframe") == "1m":
        return HISTORY
    assert series.get("timeframe") == "5m"
    step=5*MINUTE
    by_open={}
    for row in HISTORY:
        by_open.setdefault(row["time"]//step*step,[]).append(row)
    return [{"time":at,"closeTime":at+step,"open":rows[0]["open"],
             "high":max(x["high"] for x in rows),"low":min(x["low"] for x in rows),
             "close":rows[-1]["close"],"volume":sum(x["volume"] for x in rows)}
            for at,rows in sorted(by_open.items())
            if len(rows)==5 and [x["time"] for x in rows]==list(range(at,at+step,MINUTE))]

"""
        assert copied.count(needle)==1
        copied=copied.replace(needle,addition+needle)
        copied=copied.replace('ns(row["time"] + MINUTE) for row in rows','ns(row.get("closeTime",row["time"] + MINUTE)) for row in rows')
        copied=copied.replace('for row in HISTORY if row["time"] < before','for row in selected_rows(input["series"]) if row["time"] < before')
        copied=copied.replace('"columns": columns(HISTORY),','"columns": columns(selected_rows(params["series"])),')
        market_file.write_text(copied)
        (official/"chart").symlink_to(ROOT/"modules/chart",target_is_directory=True)
        port=free_port()
        origin=f"http://127.0.0.1:{port}/"
        host=Host(HostConfig(data_dir=root/"data",user_dir=root/"user",port=port,
                             ui_url=origin,official_root=official,only={"market","chart"},
                             signal_port=0,secrets_store=MemorySecrets()))
        server=uvicorn.Server(uvicorn.Config(create_app(host),**server_options(port),access_log=False))
        serving=asyncio.create_task(server.serve())
        try:
            async with asyncio.timeout(30):
                while not server.started:
                    if serving.done(): serving.result()
                    await asyncio.sleep(.02)
            platform=Running(host,port)
            await platform.ready("market","chart")
            workspace=await platform.workspace("Native configuration fixture")
            async with websockets.connect(f"ws://127.0.0.1:{port}/ws/bridge",origin=origin.rstrip("/"),proxy=None,max_size=None) as bridge:
                session=(await Window(bridge).start())["session"]
                async with httpx.AsyncClient(timeout=60,trust_env=False) as client:
                    headers={"x-talyx-workspace":workspace,"x-talyx-session":session}
                    async def post(path,body):
                        r=await client.post(origin+"m/chart/"+path,json=body,headers=headers)
                        assert r.status_code==200,r.text
                        return r.json()
                    a=(await post("charts/create",{"timeframe":"1m"}))["chartId"]
                    b=(await post("charts/create",{"timeframe":"1m"}))["chartId"]
                    db_path=root/"data/modules/chart/chart.db"
                    def rows():
                        with closing(sqlite3.connect(db_path.as_uri()+"?mode=ro",uri=True)) as db:
                            db.execute("PRAGMA query_only=ON")
                            return {id:(rev,document,srev,sdoc) for id,rev,document,srev,sdoc in db.execute("SELECT id,revision,document,saved_revision,saved_document FROM charts")}
                    # The original Host computes this baseline content hash, never the native client.
                    panel={"version":1,"layout":{"charts":[a,b],"active":a,"arrangement":"2","opaque":{"fixture":True}},
                           "revisions":{a:1,b:1},"opaqueTop":["keep",3]}
                    snapshot=await platform.call("platform.workspace.save",{"name":"Native configuration fixture",
                         "workspace":window_state({"id":"fixture-panel","kind":"module:chart","state":panel})},workspace=workspace)
                    saved_before=await host.workspaces.load(snapshot["snapshotId"])
                    assert saved_before["revision"]==snapshot["revision"] and len(snapshot["revision"])==64
                    before=rows()
                    env=dict(os.environ,TALYX_NATIVE_DISPOSABLE_HOST="yes",TALYX_NATIVE_TEST_ORIGIN=origin,
                        TALYX_NATIVE_TEST_WORKSPACE=workspace,TALYX_NATIVE_TEST_CHART=a,TALYX_NATIVE_TEST_PEER=b,
                        TALYX_NATIVE_TEST_SNAPSHOT_REVISION=snapshot["revision"],TALYX_WINDOW_SESSION=session)
                    binary=os.environ.get("TALYX_NATIVE_CHART_CONFIGURATION_TEST_BINARY")
                    command=[binary,"--ignored","--nocapture"] if binary else ["cargo","test","--release","--locked","-j1","--test","live_chart_configuration","--","--ignored","--nocapture"]
                    process=await asyncio.create_subprocess_exec(*command,cwd=ROOT/"crates/talyx_chart_native",env=env)
                    try: assert await asyncio.wait_for(process.wait(),1200)==0
                    finally:
                        if process.returncode is None:
                            process.kill();await process.wait()
                    after=rows()
                    assert await host.workspaces.load(snapshot["snapshotId"])==saved_before
                    assert after.keys()==before.keys() and after[b]==before[b]
                    assert after[a][0]==7 and after[a][2:]==before[a][2:]
                    old=json.loads(before[a][1]);new=json.loads(after[a][1])
                    assert new["chartType"]=="line"
                    assert new["series"]["timeframe"]=="5m"
                    assert new["series"]["seriesId"] != old["series"]["seriesId"]
                    from vocabulary.instruments import MarketSeries
                    # Independently verify original backend identity with original vocabulary.
                    assert MarketSeries.from_wire(new["series"]).seriesId==new["series"]["seriesId"]
                    old["chartType"]="line"
                    old["series"]["timeframe"]="5m"
                    old["series"]["seriesId"]=new["series"]["seriesId"]
                    old["display"]["scale"]={"mode":"log","invert":True,"side":"left"}
                    old["display"]["precision"]=3
                    old["drawings"]={k:v for k,v in old["drawings"].items() if v}
                    assert old==new, "Unexpected original Chart document change"
                    print("PASS actual original configuration; peer/saved bytes/Host snapshot unchanged.")
        finally:
            server.should_exit=True
            await serving

if __name__=="__main__":
    asyncio.run(main())
