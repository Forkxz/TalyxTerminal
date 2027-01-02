"""Actual original Host/Agent Worker local Bot experience and inactive routine
configuration. Original explicit user routes; no model, provider, real events,
active routine, external action, or actual user data."""
from __future__ import annotations
import asyncio,json,os,shutil,sys,tempfile,time
from pathlib import Path
ROOT=Path(__file__).resolve().parents[3]
sys.path[:0]=[str(ROOT),str(ROOT/"sdk"),str(ROOT/"modules")]
from live_original_agent import AUDIT,prepare_native_fixture
from tests.platform.harness import prepare,running
from host.instance import HostInstance
import httpx,websockets
MARKER='''
from agent.backend.service import AgentService
previous=AgentService.__init__
def fixture_init(self,*args,**kwargs):
    previous(self,*args,**kwargs)
    core=self.store._native_core
    assert self.bots.experience.exp_store._native is core and self.references._native is core and self.knowledge._native is core
    if core is not None:
        assert core.BUNDLE_ABI==4 and callable(core.experience_apply_consolidation) and callable(core.routine_event_fields)
        with Path(os.environ["TALYX_AGENT_NATIVE_AUDIT"]).open("a") as f:f.write(f"native_workflow_data {os.getpid()}\\n")
AgentService.__init__=fixture_init
'''
async def main():
    assert os.getenv("TALYX_NATIVE_DISPOSABLE_AGENT")=="yes"
    out=Path(sys.argv[1]).resolve()
    with tempfile.TemporaryDirectory(prefix="agent-local-workflow-live-") as td:
        root=Path(td);modules=prepare(root/"modules",())
        shutil.copytree(ROOT/"modules/agent",modules/"agent",ignore=shutil.ignore_patterns("__pycache__"))
        native_path=prepare_native_fixture(modules)
        (modules/"sitecustomize.py").write_text(AUDIT+"\n"+MARKER)
        audit=root/"audit.log";os.environ["TALYX_AGENT_NATIVE_AUDIT"]=str(audit)
        store=root/"data/modules/agent";store.mkdir(parents=True)
        (store/"exchange_rates.json").write_text(json.dumps({"date":"synthetic-offline","fetchedAt":time.time(),"perEuro":{"EUR":"1"}}))
        lock=HostInstance(root/"data");lock.acquire({"fixture":"native-local-workflow"})
        try:
            async with running(root,official_root=modules,wait=("agent",)) as p:
                ws=await p.workspace("Synthetic local workflow");foreign=await p.workspace("Synthetic foreign workflow")
                folder=Path((await p.call("platform.workspace.folder",{"workspaceId":ws}))["path"])
                assert folder.is_relative_to(root)
                base=f"http://127.0.0.1:{p.port}";calls=[]
                async with websockets.connect(f"ws://127.0.0.1:{p.port}/ws/bridge",proxy=None,origin=base,max_size=None) as bridge:
                    welcome=json.loads((await bridge.recv()).partition(b"\n")[0]);assert welcome["t"]=="welcome";session=welcome["session"]
                    async with httpx.AsyncClient(base_url=base,trust_env=False,timeout=30) as client:
                        async def route(op,value,w=ws,refused=False,observe=True):
                            r=await client.post("/m/agent/bots",headers={"x-talyx-session":session,"x-talyx-workspace":w},json={"operation":op,"value":value})
                            if observe:calls.append([op,r.status_code])
                            assert (not r.is_success)==refused,r.text;return r.json()
                        bot=(await route("create",{"name":"Synthetic idle bot","duty":""}))["id"]
                        await route("patch",{"id":bot,"changes":{"experienceMode":"ask","paused":True}})
                        # No model, no activity. Explicit original user-requested
                        # manual consolidation only applies local duplicate data.
                        text="## The rest\n- L-001: Synthetic duplicate note\n- L-002: SYNTHETIC duplicate note\n- L-003: Distinct inert note\n"
                        r=await route("experience_save_file",{"id":bot,"file":"lessons","content":text})
                        assert r["lessonsCount"]==3 and r["standingCount"]==0
                        ledger="### Synthetic note\nNo model or external work\n"
                        await route("experience_save_file",{"id":bot,"file":"ledger","content":ledger})
                        r=await route("experience_consolidate",{"id":bot,"force":True})
                        assert r["ran"] is True and r["merged"]==1 and r["lessonsCount"]==2 and r["semanticModelUsed"] is False and r["ledgerUntouched"]
                        backup=r["backupId"]
                        v=await route("experience_read",{"id":bot})
                        assert v["lessonsCount"]==2 and len(v["backups"])==1 and v["ledgerMarkdown"]==ledger
                        r=await route("experience_rollback",{"id":bot,"backupId":backup})
                        assert r["rolledBackTo"]==backup and r["lessonsCount"]==3
                        assert (folder/"experience/lessons.md").read_text()==text and (folder/"experience/ledger.md").read_text()==ledger
                        # Wait for original event catalog readiness; don't compare
                        # nondeterministic number of successful poll reads.
                        for _ in range(50):
                            library=await route("library",{},observe=False)
                            if any(v["id"]=="platform.signals.events" for v in library["eventSources"]):break
                            await asyncio.sleep(.1)
                        else:raise AssertionError("original signal event catalog unavailable")
                        spec={"botId":bot,"name":"Synthetic inactive signal","instruction":"No model or actions","when":"Synthetic event","source":"platform.signals.events","params":{},"active":False}
                        rid=(await route("save_routine",spec))["id"]
                        def projected(v):
                            return next(x for b in v["bots"] if b["id"]==bot for x in b["routines"] if x["id"]==rid)
                        v=projected(await route("list",{}))
                        assert v["subscriptionVersion"]==1 and v["cursor"] is None and v["active"] is False
                        await route("save_routine",{"id":rid,"name":"Synthetic rename"})
                        unchanged=projected(await route("list",{}))
                        assert unchanged["subscriptionVersion"]==1 and unchanged["active"] is False
                        await route("save_routine",{"id":rid,"params":{"channelId":None}})
                        changed=projected(await route("list",{}))
                        assert changed["subscriptionVersion"]==2 and changed["cursor"] is None and changed["active"] is False
                        bad=await route("save_routine",{"id":rid,"params":{"unexpected":True}},refused=True);assert bad["error"]["code"]=="invalid_input"
                        foreign_bad=await route("save_routine",{"id":rid,"name":"Foreign"},foreign,True)
                        assert foreign_bad["error"]["code"] in ("not_found","target_gone","invalid_target")
                        # No toggle to active and no signal or bot wake is fired.
                        listed=await route("list",{})
                        assert not next(x for x in listed["bots"] if x["id"]==bot)["runs"]
                        await route("delete_routine",{"id":rid})
                trace=audit.read_text().splitlines();pid=p.process("agent").process.pid
                assert not any(v.startswith("blocked ") for v in trace)
                if native_path:
                    assert f"native_store {pid} {native_path}" in trace and f"native_workflow_data {pid}" in trace
                else:assert f"native_workflow_data {pid}" not in trace
                proof={"native":bool(native_path),"routes":calls,"consolidatedCount":2,"merged":1,"semanticModelUsed":False,
                       "rollbackExactBytes":True,"routineVersions":[1,1,2],"allInactive":True,"noWake":True,
                       "foreignRefused":True,"schemaRefused":True,"audit":trace}
                out.write_text(json.dumps(proof,indent=2));print("PASS actual original Host/Agent Worker local consolidation/rollback exact files, inactive event metadata version 1/1/2, invalid schema/foreign refusal, no wakes/model/tool/network")
        finally:lock.close()
if __name__=="__main__":asyncio.run(main())
