"""Real original ProviderCatalog + native settings driver, metadata only.
No ProviderService, credentials, discovery, tests, or real network exists.
"""
import asyncio
import json
import os
from pathlib import Path
import sys
import tempfile
from collections import deque
ROOT=Path(__file__).resolve().parents[3]
sys.path[:0]=[str(ROOT/"sdk"),str(ROOT/"modules"),str(Path(sys.argv[2]).resolve())]
from agent.backend.providers.catalog import ProviderCatalog
assert os.getenv("TALYX_NATIVE_DISPOSABLE_AGENT")=="yes"
BINARY=Path(sys.argv[1]).resolve()

async def qualify(root,enabled):
    os.environ["TALYX_AGENT_NATIVE_STORE"]="1" if enabled else "0"
    catalog=ProviderCatalog(root/"catalog.sqlite")
    driver=await asyncio.create_subprocess_exec(str(BINARY),stdin=asyncio.subprocess.PIPE,stdout=asyncio.subprocess.PIPE)
    results=[];observed=[]
    scope={"workspaceId":None,"view":"models_settings","viewId":"synthetic-provider","generation":1,"level":"global"}
    def read():
        return {"connections":[{**connection,"credential":{"configured":False,"mask":None}} for connection in catalog.list_connections()],"models":catalog.list_models()}
    async def command(value):
        driver.stdin.write(json.dumps(value).encode()+b"\n")
        await driver.stdin.drain()
        line=await asyncio.wait_for(driver.stdout.readline(),20)
        assert line,"native settings driver exited"
        return json.loads(line)
    async def pump(value):
        state=await command(value)
        requests=deque(state["requests"])
        while requests:
            req=requests.popleft()
            assert req["scope"]==scope
            operation=req["operation"];args=req["value"]
            # Exact original local ProviderCatalog methods only. The original
            # background provider service is deliberately not instantiated.
            if operation=="read":result=read()
            elif operation=="put_connection":result=catalog.put_connection(args)
            elif operation=="put_model":result=catalog.put_model(args)
            else:raise AssertionError("Unexpected effectful request")
            observed.append(operation)
            state=await command({"op":"accept","response":{"id":req["id"],"scope":scope,"result":{"Ok":result}}})
            assert state["error"] is None,state["error"]
            requests.extend(state["requests"])
        return state
    try:
        await pump({"op":"mount","scope":scope})
        s=await pump({"op":"addOfficial","provider":"moonshotai","site":"domestic"})
        assert s["settings"]["connections"][0]["baseUrl"]=="https://api.moonshot.cn/v1"
        results.append(s["settings"])
        s=await pump({"op":"addRelay","name":"Fixture relay","protocol":"openai","baseUrl":"https://fixture.invalid/v1"})
        assert any(v["id"]=="fixture-relay" for v in s["settings"]["connections"])
        results.append(s["settings"])
        s=await pump({"op":"addProfileModel","connectionId":"fixture-relay","model":"fixture-inert","profileProvider":"moonshotai","profileModel":"fixture-inert","window":4096,"output":1024})
        assert s["settings"]["models"][0]["id"]=="fixture-relay/fixture-inert"
        results.append(s["settings"])
        s=await pump({"op":"editFixtureModel","id":"fixture-relay/fixture-inert"})
        model=s["settings"]["models"][0]
        assert model["overrides"]["price"]["cache_read"]=="0.001"
        assert model["overrides"]["tools"] is True and model["overrides"]["images"] is False
        results.append(s["settings"])
        frame=await pump({"op":"frame"})
        assert frame["shapes"]>15
        raw={table:[tuple(r) for r in catalog.db.execute(f"SELECT * FROM {table} ORDER BY rowid")] for table in [r[0] for r in catalog.db.execute("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name")]}
        return results,observed,raw
    finally:
        driver.stdin.close()
        assert await asyncio.wait_for(driver.wait(),10)==0
        catalog.close()

async def main():
    with tempfile.TemporaryDirectory(prefix="talyx-agent-provider-metadata-") as td:
        root=Path(td);old=await qualify(root/"old",False);new=await qualify(root/"native",True)
        assert old==new
        print(f"PASS {len(new[0])} authoritative original/native provider metadata snapshots, {len(new[1])} exact local catalog route receipts, {len(new[2])} raw tables; actual egui settings frame")
        print("PASS original official site metadata, relay profile binding and advanced price/ability edits; zero provider/network/credential calls")
asyncio.run(main())
