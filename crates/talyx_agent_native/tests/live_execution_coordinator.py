"""Real original Host + official SDK Agent worker, original DeepAgents graph
and a deliberately injected, entirely local scripted model adapter. Seed
only disposable metadata before worker startup; no real provider, tool,
credential or external network. Compare native/default lifecycle."""
from __future__ import annotations
import asyncio,json,os,shutil,sys,tempfile,time
from pathlib import Path
ROOT=Path(__file__).resolve().parents[3]
sys.path[:0]=[str(ROOT),str(ROOT/"sdk"),str(ROOT/"modules")]
from live_original_agent import AUDIT, prepare_native_fixture
from tests.platform.harness import prepare,running
from host.instance import HostInstance
import httpx,websockets
# This source is written only into the temporary copied official worker
# root. It does not replace the original Host, Agent service, graph, SDK,
# async task/approval engine or actual storage path. It supplies a local
# model receipt fixture via the existing runtime adapter.
SCRIPTED_RUNTIME = '''
from contextlib import asynccontextmanager
from types import SimpleNamespace
from pathlib import Path
import asyncio,os,json
from langchain_core.language_models.fake_chat_models import FakeMessagesListChatModel
from langchain_core.messages import AIMessage
audit=Path(os.environ["TALYX_AGENT_NATIVE_AUDIT"])
def mark(name):
    with audit.open("a") as f:f.write(f"{name} {os.getpid()}\\n")
class Model(FakeMessagesListChatModel):
    invocations: int = 0
    def bind_tools(self, tools, **kwargs):return self
    async def _agenerate(self,messages,**kwargs):
        self.invocations += 1
        mark("scripted_model")
        if self.invocations == 2:
            mark("scripted_wait")
            await asyncio.Event().wait()
        if self.invocations == 4:
            # Harmless denied proposal: original read_only/approval middleware
            # must intercept this before any filesystem operation. Never allow.
            mark("scripted_denied_proposal")
            self.responses = [AIMessage(content="",id="fixture-denied-proposal",tool_calls=[{"name":"write_file","args":{"file_path":"/workspace/fixture-denied.txt","content":"NEVER WRITE"},"id":"fixture-denied-call","type":"tool_call"}])]
            self.i=0
            return await super()._agenerate(messages,**kwargs)
        if self.invocations == 5:
            tool_results=[m for m in messages if m.type=="tool" and m.tool_call_id=="fixture-denied-call"]
            assert tool_results and json.loads(tool_results[-1].content)["approval"]["decision"]=="deny"
            mark("scripted_denied_receipt")
            self.responses=[AIMessage(content="Synthetic denial acknowledged",id="fixture-denial-answer")]
            self.i=0
        return await super()._agenerate(messages,**kwargs)
class Runtime:
    def __init__(self,catalogue):
        self.catalogue=self.catalog=catalogue
        self.chat_model=Model(responses=[AIMessage(content="Synthetic worker response",id=f"fixture-answer-{i}") for i in range(4)])
    @asynccontextmanager
    async def model(self,model_id,**kwargs):
        async def guard(operation):return await operation()
        async def invoke(messages,**kw):return AIMessage(content=json.dumps({"body":"Synthetic summary","refs":[]}))
        yield SimpleNamespace(model=self.chat_model,resolved=self.catalogue.resolve(model_id),guard=guard,invoke=invoke)
    def native_search_tools(self,model_id):return []
def install():
    from agent.backend.service import AgentService
    previous=AgentService.__init__
    def scripted_init(self,*args,**kw):
        previous(self,*args,**kw)
        native=self.store._native_core
        if native is not None:
            assert self.catalogue._native_core is native and self.usage._native_core is native
            assert self.model_runtime._native is native and isinstance(self.model_runtime.leases,native.ProviderLeases)
            assert isinstance(self.bots.worker.runtime,native.BotRuntime) and isinstance(self.execution,native.ExecutionCoordinator)
            mark("native_all_local_domains")
        self.model_runtime=Runtime(self.catalogue)
        self.providers.runtime=self.model_runtime
        mark("scripted_adapter")
        if self.execution is not None:mark("native_execution_coordinator")
    AgentService.__init__=scripted_init
    from agent.backend.projection import ProviderProjection
    previous_projection=ProviderProjection.__init__
    def scripted_projection(self,*args,**kw):
        previous_projection(self,*args,**kw)
        if self._native is not None:mark("native_model_projection")
    ProviderProjection.__init__=scripted_projection
'''
def seed(data):
    from agent.backend.providers.catalog import ProviderCatalog
    from agent.backend.store import ConversationStore
    data.mkdir(parents=True,exist_ok=True)
    catalog=ProviderCatalog(data/"models.sqlite")
    catalog.put_connection({"id":"fixture-local","name":"Synthetic local only","kind":"local","protocol":"ollama","providerId":"ollama","baseUrl":"http://127.0.0.1:9"})
    catalog.put_model({"id":"fixture-model","connectionId":"fixture-local","model":"synthetic-receipt","contextWindow":8192,"tools":True})
    catalog.update_profiles({},version="synthetic-offline",refreshed=time.time())
    catalog.close()
    store=ConversationStore(data);store.configure_defaults({"chatNotification":"never","defaultPermission":"read_only"});store.close()
    (data/"exchange_rates.json").write_text(json.dumps({"date":"synthetic-offline","fetchedAt":time.time(),"perEuro":{"EUR":"1"}}))

async def main():
    assert os.getenv("TALYX_NATIVE_DISPOSABLE_AGENT")=="yes"
    out=Path(sys.argv[1]).resolve()
    with tempfile.TemporaryDirectory(prefix="talyx-native-execution-live-") as td:
        root=Path(td);modules=prepare(root/"modules",())
        shutil.copytree(ROOT/"modules/agent",modules/"agent",ignore=shutil.ignore_patterns("__pycache__"))
        native_path=prepare_native_fixture(modules)
        # Audit installed before importing the fixture adapter. It refuses
        # all non-loopback network in the actual official worker.
        script=AUDIT+"\nfrom fixture_execution_runtime import install\ninstall()\n"
        compile(script,"sitecustomize.py","exec")
        compile(SCRIPTED_RUNTIME,"fixture_execution_runtime.py","exec")
        (modules/"sitecustomize.py").write_text(script)
        (modules/"fixture_execution_runtime.py").write_text(SCRIPTED_RUNTIME)
        audit=root/"audit.log";os.environ["TALYX_AGENT_NATIVE_AUDIT"]=str(audit)
        data=root/"data/modules/agent"
        # Seed original-compatible fixture data without selecting an extension in
        # the test launcher. The genuine Worker alone selects the staged bundle.
        selected=os.environ.get("TALYX_AGENT_NATIVE_STORE")
        try:
            os.environ["TALYX_AGENT_NATIVE_STORE"]="0"
            seed(data)
        finally:
            if selected is None:os.environ.pop("TALYX_AGENT_NATIVE_STORE",None)
            else:os.environ["TALYX_AGENT_NATIVE_STORE"]=selected
        lock=HostInstance(root/"data");lock.acquire({"fixture":"native-execution-coordinator"})
        try:
            async with running(root,official_root=modules,wait=("agent",)) as p:
                ws=await p.workspace("Synthetic execution workspace")
                other=await p.workspace("Synthetic foreign workspace")
                base=f"http://127.0.0.1:{p.port}"
                async with websockets.connect(f"ws://127.0.0.1:{p.port}/ws/bridge",proxy=None,origin=base,max_size=None) as bridge:
                    welcome=json.loads((await bridge.recv()).partition(b"\n")[0]);assert welcome["t"]=="welcome"
                    session=welcome["session"];calls=[]
                    async with httpx.AsyncClient(base_url=base,trust_env=False,timeout=30) as client:
                        async def route(op,value,workspace=ws,refused=False):
                            r=await client.post("/m/agent/conversation",headers={"x-talyx-session":session,"x-talyx-workspace":workspace},json={"operation":op,"value":value})
                            calls.append((op,r.status_code))
                            assert (r.status_code>=400)==refused,r.text
                            return r.json()
                        chat=(await route("create",{"title":"Synthetic execution","modelId":"fixture-model"}))["id"]
                        assert (await route("send",{"conversationId":chat,"text":"Foreign","includeView":False},other,True))["error"]["code"]=="target_gone"
                        async def snapshot():return await route("read",{"conversationId":chat})
                        async def settled(turn_id):
                            async with asyncio.timeout(30):
                                while True:
                                    s=await snapshot()
                                    turn=next(v for v in s["turns"] if v["id"]==turn_id)
                                    if turn["state"] in {"completed","cancelled","failed","interrupted","budget_exceeded"}:return s,turn
                                    await asyncio.sleep(.02)
                        first=(await route("send",{"conversationId":chat,"text":"Synthetic user message","includeView":False}))
                        s,t=await settled(first["id"])
                        assert t["state"]=="completed" and any(c.get("role")=="assistant" and c.get("text")=="Synthetic worker response" for c in s["cards"]),s
                        pid=p.process("agent").process.pid
                        assert audit.read_text().splitlines().count(f"scripted_model {pid}")==1,audit.read_text()
                        cancel=await route("send",{"conversationId":chat,"text":"FIXTURE_STOP_REQUEST","includeView":False})
                        async with asyncio.timeout(30):
                            while f"scripted_wait {pid}" not in audit.read_text().splitlines():
                                observed=next(v for v in (await snapshot())["turns"] if v["id"]==cancel["id"])
                                assert observed["state"] not in {"completed","cancelled","failed","interrupted","budget_exceeded"},(observed,audit.read_text())
                                await asyncio.sleep(.05)
                        stopped=await route("stop",{"conversationId":chat})
                        s,t=await settled(cancel["id"])
                        assert t["state"]=="cancelled",t
                        final=await route("send",{"conversationId":chat,"text":"Synthetic final message","includeView":False})
                        s,t=await settled(final["id"])
                        assert t["state"]=="completed",t
                        assert [v["state"] for v in s["turns"]]==["completed","cancelled","completed"],s["turns"]
                        assert sum(c.get("role")=="assistant" and c.get("text")=="Synthetic worker response" for c in s["cards"])==2
                        model_cards=[c for c in s["cards"] if c.get("type")=="process_group" and c["id"].startswith("model_")]
                        completed_projections=[c for c in model_cards if any(step.get("state")=="completed" and step.get("details",{}).get("text")=="Synthetic worker response" for step in c["steps"])]
                        assert len(completed_projections)==2,model_cards
                        # Actual original graph interrupt/resume of a strictly
                        # denied synthetic write proposal (no tool execution).
                        pending=await route("send",{"conversationId":chat,"text":"Synthetic approval refusal fixture","includeView":False})
                        async with asyncio.timeout(30):
                            while True:
                                s=await snapshot()
                                approvals=[v for v in s["cards"] if v.get("type")=="approval" and v.get("turnId")==pending["id"]]
                                state=next(v for v in s["turns"] if v["id"]==pending["id"])["state"]
                                if approvals and state=="waiting_approval":break
                                assert state not in {"completed","failed","cancelled","interrupted","budget_exceeded"},(state,s)
                                await asyncio.sleep(.03)
                        assert len(approvals)==1 and approvals[0]["state"]=="waiting" and approvals[0]["proposal"]["risks"]==["write"]
                        approval=approvals[0]
                        assert (await route("decide",{"approvalId":approval["id"],"version":approval["version"],"decision":"deny","reason":"Fixture denial"},other,True))["error"]["code"]=="target_gone"
                        assert (await route("decide",{"approvalId":approval["id"],"version":approval["version"]+1,"decision":"deny","reason":"Fixture denial"},ws,True))["error"]["code"]=="conflict"
                        await route("decide",{"approvalId":approval["id"],"version":approval["version"],"decision":"deny","reason":"Fixture denial"})
                        s,t=await settled(pending["id"]);assert t["state"]=="completed"
                        assert any(v.get("id")==approval["id"] and v.get("state")=="denied" for v in s["cards"])
                        assert any(v.get("role")=="assistant" and v.get("text")=="Synthetic denial acknowledged" for v in s["cards"])
                        workspace_path=Path((await p.call("platform.workspace.folder",{"workspaceId":ws}))["path"])
                        assert workspace_path.is_relative_to(root)
                        assert not (workspace_path/"fixture-denied.txt").exists()
                        assert [v["state"] for v in s["turns"]]==["completed","cancelled","completed","completed"]
                        meta=await p.call("agent.chat",{"operation":{"op":"list_metadata","offset":0}},workspace=ws)
                        assert len(meta["result"]["items"])==1 and set(meta["result"]["items"][0])=={"id","workspaceId","title","kind","pinned","archived","updatedAt"}
                        assert await p.call("agent.chat",{"operation":{"op":"list_metadata"}},workspace=other)=={"result":{"items":[],"nextOffset":None}}
                trace=audit.read_text().splitlines()
                assert "blocked " not in audit.read_text()
                assert f"scripted_adapter {pid}" in trace
                assert trace.count(f"scripted_model {pid}")==5,trace
                assert f"scripted_denied_proposal {pid}" in trace and f"scripted_denied_receipt {pid}" in trace
                if native_path:
                    assert f"native_store {pid} {native_path}" in trace and f"native_execution_coordinator {pid}" in trace
                    assert f"native_model_projection {pid}" in trace and f"native_all_local_domains {pid}" in trace
                else:
                    assert f"native_execution_coordinator {pid}" not in trace and f"native_model_projection {pid}" not in trace and f"native_all_local_domains {pid}" not in trace
                proof={"nativeExecution":bool(native_path),"terminalStates":[v["state"] for v in s["turns"]],
                       "actualSyntheticModelReceipts":5,"exactAssistantAnswers":3,"projectionProcessReceipts":len(completed_projections),"deniedApprovalNoFileEffect":True,"foreignWorkspaceRefusal":"target_gone",
                       "metadataCompatibility":True,"originalRoutes":calls,"audit":trace}
                out.write_text(json.dumps(proof,indent=2));print("PASS actual original Host/SDK/Agent graph, local scripted five receipts, complete/stop/restart and actual denied approval interrupt/resume, exact scope, no file effect; no live provider/tool/network")
                print(json.dumps(proof,indent=2))
        finally:lock.close()
if __name__=="__main__":asyncio.run(main())
