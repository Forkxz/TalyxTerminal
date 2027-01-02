"""Actual original ProviderRuntime and ModelLease with an entirely inert local
SDK adapter and genuine original catalog/usage ledger. No provider transport,
credential lookup, network, tools, or actual provider request.
"""
import asyncio
import itertools
import json
import os
from pathlib import Path
import sys
import tempfile
from types import SimpleNamespace
from unittest.mock import patch
from uuid import UUID
ROOT=Path(__file__).resolve().parents[3]
sys.path[:0]=[str(ROOT/"sdk"),str(ROOT/"modules"),str(Path(sys.argv[1]).resolve())]
import httpx2
from langchain_core.messages import AIMessage,HumanMessage
from langchain_core.outputs import ChatGeneration,LLMResult
from agent.backend.providers import runtime as original
from agent.backend.providers.catalog import ProviderCatalog
from agent.backend.usage import UsageLedger,UsageCallback
from agent.backend.usage.context import UsageContext
from agent.backend.usage import ledger as ledger_module
from talyx_sdk import ContractError
from talyx_sdk.i18n import t
import talyx_agent_store_native as native
assert os.getenv("TALYX_NATIVE_DISPOSABLE_AGENT")=="yes"

async def fixture(root,enabled):
    os.environ["TALYX_AGENT_NATIVE_STORE"]="1" if enabled else "0"
    root.mkdir();clock=itertools.count();results=[];trace=[];counter=itertools.count(1)
    with patch.object(ledger_module.time,"time",side_effect=lambda:1700000000+next(clock)*.001):
        (root/"exchange_rates.json").write_text(json.dumps({"date":"synthetic","fetchedAt":1700000000,"perEuro":{"EUR":"1","USD":"1"}}))
        catalog=ProviderCatalog(root/"models.sqlite");ledger=UsageLedger(root/"usage.sqlite")
        assert (catalog._native_core is native)==enabled
        async def forbidden(*args,**kwargs):raise AssertionError("Unexpected real credential/network access")
        ledger.rates.refresh=forbidden
        catalog.put_connection({"id":"local","name":"Fixture local","providerId":"ollama","kind":"local","protocol":"ollama","baseUrl":"http://127.0.0.1:9","secretRef":None})
        for id,tools in [("fixture",True),("no-tools",False),("unknown-tools",None)]:
            catalog.put_model({"id":id,"connectionId":"local","model":"fixture-"+id,"contextWindow":4096,"maxOutputTokens":1024,"tools":tools,
                "thinking":True,"price":{"input":"0.10","output":"0.20","version":"synthetic","currency":"USD"}})
        catalog.put_connection({"id":"official","name":"Metadata only","providerId":"deepseek","kind":"official","protocol":"openai","baseUrl":"https://api.deepseek.com","secretRef":"model.official"})
        catalog.put_model({"id":"unsupported-search","connectionId":"official","model":"fixture-no-request","contextWindow":4096,"tools":True,"searchMode":"provider"})
        catalog.put_connection({"id":"relay","name":"Metadata only relay","providerId":"openai","kind":"relay","protocol":"openai","baseUrl":"https://fixture.invalid/v1","secretRef":"model.relay"})
        catalog.put_model({"id":"relay-search","connectionId":"relay","model":"fixture-relay","contextWindow":4096,"tools":True,"searchMode":"provider"})

        class FakeSync:
            def close(self):trace.append("sync-close")
        class FakeAsync:
            async def aclose(self):trace.append("async-close")
        class FakeOllama:
            def __init__(self,**kwargs):
                # Original local constructor only: no real client/transport.
                assert kwargs["base_url"]=="http://127.0.0.1:9"
                assert kwargs["max_retries"]==0 and kwargs["client_kwargs"]["trust_env"] is False
                self.profile={};self.callbacks=kwargs.pop("callbacks")
                trace.append(["sdk-parameters",kwargs])
                self._client=SimpleNamespace(_client=FakeSync())
                self._async_client=SimpleNamespace(_client=FakeAsync())
            async def ainvoke(self,messages,config=None,**kwargs):
                assert len(messages)==1 and messages[0].content=="Synthetic inert message"
                run_id=UUID(int=next(counter))
                for callback in self.callbacks:
                    await callback.on_chat_model_start({},[messages],run_id=run_id)
                answer=AIMessage(content="Inert local response",usage_metadata={"input_tokens":3,"output_tokens":4,"total_tokens":7})
                for callback in self.callbacks:
                    if isinstance(callback,UsageCallback):
                        await callback.on_llm_end(LLMResult(generations=[[ChatGeneration(message=answer)]]),run_id=run_id)
                trace.append("inert-invoke")
                return answer

        context=UsageContext(workspace_id="fixture-workspace",conversation_id="fixture-conversation",work_run_id="fixture-turn")
        def keep(v):results.append(json.loads(json.dumps(v)));return v
        async def reject_model(id,code,**kw):
            try:
                async with runtime.model(id,**kw):
                    raise AssertionError("Unadmitted model lease")
            except ContractError as exc:assert exc.code==code;keep(exc.to_dict())
        with patch.object(original,"ChatOllama",FakeOllama),patch.object(original,"proxy_fingerprint",lambda:"fixture-route"),patch.object(original,"system_route_epoch",lambda:1),patch.object(original,"system_route",side_effect=AssertionError("Unexpected network route")),patch.object(original,"ssl",SimpleNamespace(create_default_context=lambda:(_ for _ in ()).throw(AssertionError("Unexpected SDK")))):
            runtime=original.ProviderRuntime(catalog,ledger,forbidden)
            assert (runtime.leases is not None)==enabled
            await reject_model("no-tools","unsupported")
            await reject_model("unknown-tools","unsupported")
            await reject_model("unsupported-search","unsupported",provider_search=True)
            for id in ["unsupported-search","relay-search"]:
                try:runtime.native_search_tools(id)
                except ContractError as exc:assert exc.code=="unsupported";keep(exc.to_dict())
                else:raise AssertionError("Unauthorized provider search")
            keep(runtime.native_search_tools("fixture"))
            async with runtime.model("fixture",output_reserve=2048,usage_context=context) as lease:
                if enabled:assert runtime.leases.inventory()==(1,0)
                keep(lease.model.profile)
                response=await lease.invoke([HumanMessage(content="Synthetic inert message")])
                keep(response.content)
                if enabled:assert runtime.leases.inventory()==(1,0)
                async def failure():raise httpx2.ConnectError("Synthetic transport failure")
                try:await lease.guard(failure)
                except ContractError as exc:keep(exc.to_dict())
                else:raise AssertionError("Transport error not propagated")
                entered=asyncio.Event()
                async def blocked():
                    entered.set();await asyncio.Event().wait()
                task=asyncio.create_task(lease.guard(blocked));await entered.wait()
                if enabled:assert runtime.leases.inventory()==(1,1)
                task.cancel()
                try:await task
                except asyncio.CancelledError:keep("cancelled")
                else:raise AssertionError("Cancellation not propagated")
                if enabled:assert runtime.leases.inventory()==(1,0)
                async def answer(value):return value
                keep(await asyncio.gather(lease.guard(lambda:answer("one")),lease.guard(lambda:answer("two"))))
            if enabled:
                assert runtime.leases.inventory()==(0,0)
                try:await lease.guard(lambda:forbidden())
                except RuntimeError:pass
                else:raise AssertionError("Closed lease reused")
            keep(trace)
            # Exact original usage callbacks, original sole ledger, no paid request.
            tables=[r[0] for r in ledger.db.execute("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name")]
            raw={name:[tuple(r) for r in ledger.db.execute(f"SELECT * FROM {name} ORDER BY rowid")] for name in tables}
            assert len(raw["requests"])==1
        ledger.close();catalog.close()
        return results,raw

def direct_receipts():
    registry=native.ProviderLeases()
    lease=registry.open("model","connection")
    def refuse(fn):
        try:fn()
        except RuntimeError:return
        raise AssertionError("Foreign or stale lease admitted")
    refuse(lambda:registry.begin(lease,"model","another"))
    one=registry.begin(lease,"model","connection")
    two=registry.begin(lease,"model","connection")
    assert registry.finish(lease,"model","connection",one,"completed")
    refuse(lambda:registry.finish(lease,"model","connection",one,"completed"))
    registry.close(lease,"model","connection")
    refuse(lambda:registry.begin(lease,"model","connection"))
    assert not registry.finish(lease,"model","connection",two,"cancelled")
    assert registry.inventory()==(0,0)
    values={"thinking":{"budget_tokens":4096},"thinking_budget":4096}
    native.provider_thinking_budget(values,4096,1536)
    assert values=={"thinking":{"budget_tokens":1535},"thinking_budget":1535}
    try:native.provider_thinking_budget({"thinking":{"budget_tokens":4096}},4096,1024)
    except ContractError as exc:
        assert exc.code=="invalid_input" and exc.message==t("Output limit {output_reserve} tokens cannot fit the minimum 1024-token thinking budget and a reply. Increase the limit or turn thinking off.",output_reserve=1024)
    else:raise AssertionError("Invalid reasoning budget accepted")

async def main():
    with tempfile.TemporaryDirectory(prefix="talyx-provider-lease-") as td:
        root=Path(td);a=await fixture(root/"old",False);b=await fixture(root/"native",True)
        assert len(a[0])==len(b[0])
        for i,(x,y) in enumerate(zip(a[0],b[0])):assert x==y,(i,x,y)
        for n,v in a[1].items():assert v==b[1][n],n
        direct_receipts()
        print(f"PASS {len(b[0])} exact original ProviderRuntime/ModelLease admission, inert guard and callback comparisons, {len(b[1])} raw usage ledger tables")
        print("PASS genuine original local SDK adapter construction/close, tool-test and search refusal, usage receipt, transport unknown, cancel, concurrent local guards; native stale/foreign/closed lease refusal; no credential/provider/network")
if __name__=="__main__":asyncio.run(main())
