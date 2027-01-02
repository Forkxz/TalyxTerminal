"""Actual official original Host/Agent Worker local data acceptance.

Only synthetic owned temporary workspace data and explicit original user-facing
settings/Bot file routes. No model, tool execution, provider/network, auto
promotion, consolidation, external workspace or user records.
"""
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
    native=self.store._native_core
    assert self.memory._native is native and self.bots.experience.exp_store._native is native
    if native is not None:
        assert native.BUNDLE_ABI==3
        with Path(os.environ["TALYX_AGENT_NATIVE_AUDIT"]).open("a") as f:f.write(f"native_memory_experience {os.getpid()}\\n")
AgentService.__init__=fixture_init
'''
def seed(root):
    from agent.backend.store import ConversationStore
    from agent.backend.memory.service import MemoryService
    previous=os.environ.get("TALYX_AGENT_NATIVE_STORE")
    try:
        os.environ["TALYX_AGENT_NATIVE_STORE"]="0"
        store=ConversationStore(root);m=MemoryService(store)
        chat=store.create("synthetic-private-seed")["id"]
        result=m.write("synthetic-private-seed",chat,"Synthetic public fixture memory",scope="global")["memory"]
        m.write("synthetic-private-seed",chat,"Synthetic private fixture memory",scope="workspace")
        store.close()
    finally:
        if previous is None:os.environ.pop("TALYX_AGENT_NATIVE_STORE",None)
        else:os.environ["TALYX_AGENT_NATIVE_STORE"]=previous
    (root/"exchange_rates.json").write_text(json.dumps({"date":"synthetic-offline","fetchedAt":time.time(),"perEuro":{"EUR":"1"}}))
    return result["id"]

async def main():
    assert os.getenv("TALYX_NATIVE_DISPOSABLE_AGENT")=="yes"
    out=Path(sys.argv[1]).resolve()
    with tempfile.TemporaryDirectory(prefix="agent-memory-experience-live-") as td:
        root=Path(td);modules=prepare(root/"modules",())
        shutil.copytree(ROOT/"modules/agent",modules/"agent",ignore=shutil.ignore_patterns("__pycache__"))
        native_path=prepare_native_fixture(modules)
        (modules/"sitecustomize.py").write_text(AUDIT+"\n"+MARKER)
        audit=root/"audit.log";os.environ["TALYX_AGENT_NATIVE_AUDIT"]=str(audit)
        store=root/"data/modules/agent";store.mkdir(parents=True)
        mid=seed(store)
        lock=HostInstance(root/"data");lock.acquire({"fixture":"native-local-data"})
        try:
            async with running(root,official_root=modules,wait=("agent",)) as p:
                ws=await p.workspace("Synthetic local data");foreign=await p.workspace("Synthetic foreign data")
                folder=Path((await p.call("platform.workspace.folder",{"workspaceId":ws}))["path"])
                assert folder.is_relative_to(root)
                base=f"http://127.0.0.1:{p.port}";calls=[]
                async with websockets.connect(f"ws://127.0.0.1:{p.port}/ws/bridge",proxy=None,origin=base,max_size=None) as bridge:
                    welcome=json.loads((await bridge.recv()).partition(b"\n")[0]);assert welcome["t"]=="welcome";session=welcome["session"]
                    async with httpx.AsyncClient(base_url=base,trust_env=False,timeout=30) as client:
                        async def route(which,op,value,w=ws,refused=False):
                            r=await client.post(f"/m/agent/{which}",headers={"x-talyx-session":session,"x-talyx-workspace":w},
                                                json={"operation":op,"value":value})
                            calls.append([which,op,r.status_code]);assert (not r.is_success)==refused,r.text;return r.json()
                        # Actual original settings route reads only shared row,
                        # never the synthetic private seed owned by another scope.
                        v=await route("settings","memory_list",{});assert [i["id"] for i in v["items"]]==[mid]
                        assert [i["id"] for i in (await route("settings","memory_list",{},foreign))["items"]]==[mid]
                        v=await route("settings","memory_edit",{"memoryId":mid,"expectedRevision":1,"body":"Revised synthetic public fixture memory"})
                        assert v["memory"]["revision"]==2
                        stale=await route("settings","memory_edit",{"memoryId":mid,"expectedRevision":1,"body":"Stale"},refused=True)
                        assert stale["error"]["code"]=="conflict"
                        v=await route("settings","memory_edit",{"memoryId":mid,"expectedRevision":2,"body":"","delete":True});assert v["memory"]["status"]=="deleted"
                        assert not (await route("settings","memory_list",{"status":"active"}))["items"]
                        assert (await route("settings","memory_list",{"status":"deleted"}))["items"][0]["revision"]==3
                        bot=(await route("bots","create",{"name":"Synthetic idle bot","duty":""}))["id"]
                        empty=await route("bots","experience_read",{"id":bot});assert empty["lessonsCount"]==0
                        text="## Always loaded\n- L-008: Synthetic inert lesson 中文\n## The rest\n- Another inert entry\n"
                        r=await route("bots","experience_save_file",{"id":bot,"file":"lessons","content":text})
                        assert r["lessonsCount"]==2 and r["standingCount"]==1 and r["lessonsMarkdown"]==text
                        ledger="### Synthetic local note\nNo actual actions\n"
                        r=await route("bots","experience_save_file",{"id":bot,"file":"ledger","content":ledger})
                        assert r["ledgerCount"]==1 and r["ledgerMarkdown"]==ledger
                        r=await route("bots","experience_read",{"id":bot})
                        assert r["lessonsCount"]==2 and not r["backups"]
                        assert [v["id"] for v in r["lessons"]]==["L-008","L-001"]
                        foreign_refusal=await route("bots","experience_read",{"id":bot},foreign,True)
                        assert foreign_refusal["error"]["code"] in ("target_gone","invalid_target","not_found")
                        assert (folder/"experience/lessons.md").read_text()==text
                        assert (folder/"experience/ledger.md").read_text()==ledger
                trace=audit.read_text().splitlines();pid=p.process("agent").process.pid
                assert not any(v.startswith("blocked ") for v in trace)
                if native_path:
                    assert f"native_store {pid} {native_path}" in trace and f"native_memory_experience {pid}" in trace
                else:assert f"native_memory_experience {pid}" not in trace
                proof={"native":bool(native_path),"routes":calls,"sharedMemoryRevision":3,"foreignMemoryHidden":True,
                       "staleMemoryRefused":True,"lessonIds":["L-008","L-001"],"lessonCount":2,"standingCount":1,
                       "ledgerCount":1,"foreignBotRefused":True,"exactMarkdown":True,"audit":trace}
                out.write_text(json.dumps(proof,indent=2));print("PASS actual original Host/Agent Worker memory list/edit/stale/delete, scoped Bot experience read/manual Markdown and ledger save, foreign refusal, exact bytes; no provider/model/tools/network")
        finally:lock.close()
if __name__=="__main__":asyncio.run(main())
