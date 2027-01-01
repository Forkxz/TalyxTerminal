"""Original authenticated AI catalog/detail and local MCP listing; no AI tool execution."""
from __future__ import annotations

import asyncio
from contextlib import ExitStack
import copy
import json
from pathlib import Path
import tempfile
from unittest.mock import patch

import httpx
import websockets
from mcp.types import Tool

from live_host_catalog import actual_host,setup
from live_host_dependencies import fixture_module
from ai_projection_parity import compact,equal
from host import ai as ai_module
from host.native_catalog import NativeCatalogUnavailable
from tests.platform.harness import write_contract
from tests.platform.test_window import Window

HIDDEN="""

class PrivateProjectionInput(Model):
    not_public_schema: str

@module.action(effects=["read"],callers=["module"])
async def projection_hidden(input: PrivateProjectionInput, call: Call) -> dict[str, Any]:
    "Static fixture-only hidden action; never invoked."
    raise AssertionError("Hidden fixture action must not be executed")
"""
VISIBLE="""

class PublicProjectionValue(Model):
    value: int

@module.action(effects=["read"])
async def projection_visible(input: PublicProjectionValue, call: Call) -> PublicProjectionValue:
    "Static fixture-only visible metadata; never invoked."
    raise AssertionError("Visible fixture action must not be executed")
"""
async def reject(window,action,args,code):
    try:await window.call(action,args)
    except RuntimeError as exc:assert str(exc)==code,(action,args,exc)
    else:raise AssertionError("Original unauthorized metadata request succeeded")

def visible_batches(h):
    batches=[]
    for owner,contract in h.contracts():
        values=[{"input":spec["input"],"output":spec["output"]} for spec in contract["actions"].values()
                if "callers" not in spec or "ai" in spec["callers"]]
        if values:batches.append((owner,{"schemas":values,"definitions":contract["$defs"]}))
    return batches

async def collect_catalog(window,h):
    modules=[];pages=[];cursor=0
    while cursor is not None:
        page=await window.call("platform.ai.catalog",{"cursor":cursor})
        assert page["version"]==h.catalog_version
        pages.append(("modules",cursor,page["nextCursor"],len(page["modules"])))
        modules.extend(page["modules"]);cursor=page["nextCursor"]
    tools=[]
    for mod in modules:
        cursor=0;count=0
        while cursor is not None:
            page=await window.call("platform.ai.catalog",{"module":mod["module"],"cursor":cursor})
            assert page["version"]==h.catalog_version
            for item in page["tools"]:
                assert "outputFields" not in item
            pages.append((mod["module"],cursor,page["nextCursor"],len(page["tools"])))
            tools.extend(page["tools"]);count+=len(page["tools"]);cursor=page["nextCursor"]
        assert count==mod["actions"],mod
    return {"modules":modules,"tools":tools,"pages":pages}

async def mcp_open(client,p,workspace):
    origin=p.host.config.ui_url.rstrip("/")
    url=origin+f"/mcp/workspaces/{workspace}"
    headers={"Accept":"application/json, text/event-stream","Origin":origin}
    response=await client.post(url,headers=headers,json={"jsonrpc":"2.0","id":1,"method":"initialize","params":{
        "protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"fixture","version":"1"}}})
    assert response.status_code==200,response.text
    init=response.json();assert init["id"]==1 and "result" in init
    session_id=response.headers["mcp-session-id"]
    headers.update({"mcp-session-id":session_id,"mcp-protocol-version":init["result"]["protocolVersion"]})
    initialized=await client.post(url,headers=headers,json={"jsonrpc":"2.0","method":"notifications/initialized"})
    assert initialized.status_code==202,initialized.text
    return url,headers

async def mcp_tools(client,url,headers):
    return await client.post(url,headers=headers,json={"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}})

async def mcp_close(client,url,headers):
    closed=await client.delete(url,headers=headers)
    assert closed.status_code in (200,204),closed.text

async def mcp_list(p,workspace,catalog):
    # Real streamable HTTP JSON-RPC protocol, without unnecessary
    # background GET stream. No tools/call request.
    async with httpx.AsyncClient(trust_env=False,timeout=15) as client:
        url,headers=await mcp_open(client,p,workspace)
        answer=await mcp_tools(client,url,headers)
        assert answer.status_code==200,answer.text
        body=answer.json();assert body["id"]==2 and "result" in body
        listing=[Tool.model_validate(row) for row in body["result"]["tools"]]
        await mcp_close(client,url,headers)
    expected=[ai_module.tool_name(t["name"]) for t in catalog["tools"]]
    known=set(expected)
    observed=[tool for tool in listing if tool.name in known]
    assert [tool.name for tool in observed]==expected
    assert all(tool.name in known or tool.name in ("platform_mcp_status","platform_mcp_select_workspace") for tool in listing)
    for row,tool in zip(catalog["tools"],observed,strict=True):
        assert tool.description==row["description"]
        equal(tool.inputSchema,row["input"],tool.name)
        assert tool.annotations.model_dump(exclude_none=True)==ai_module.annotations(row["effects"])
        assert tool.meta["talyx/effects"]==row["effects"]
    assert "echo_projection_hidden" not in [tool.name for tool in listing]
    return [tool.model_dump(by_alias=True,exclude_none=True) for tool in listing]

async def mcp_unavailable(p,workspace):
    origin=p.host.config.ui_url.rstrip("/")
    async with httpx.AsyncClient(trust_env=False,timeout=5) as client:
        response=await client.post(origin+f"/mcp/workspaces/{workspace}",
            headers={"Accept":"application/json, text/event-stream","Origin":origin},
            json={"jsonrpc":"2.0","id":1,"method":"initialize","params":{
                "protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"fixture","version":"1"}}})
        assert response.status_code==503 and response.json()["error"]["code"]=="unavailable",response.text
        assert not response.headers.get("mcp-session-id")

async def exercise(base,mode):
    official,user=setup(base)
    entry=official/"echo/backend/entry.py"
    entry.write_text(entry.read_text()+HIDDEN+VISIBLE,encoding="utf-8")
    write_contract(official/"echo")
    fixture_module(user/"installed-modules","ai_leaf",{})
    for label in ("python","rust"):
        path=base/label/"platform/modules.json";data=json.loads(path.read_text())
        data["disabled"].append("ai_leaf");path.write_text(json.dumps(data))
    selected=mode!="python";persistent=mode=="persistent";seen_batches=[];seen_detail=[]
    def observe(op,payload):
        if op=="ai-tool-projection":
            assert set(payload)=={"schemas","definitions"}
            assert all(set(row)=={"input","output"} for row in payload["schemas"])
            seen_batches.append(copy.deepcopy(payload))
        elif op=="ai-output-fields":
            assert set(payload)=={"output","definitions"};seen_detail.append(copy.deepcopy(payload))
    with ExitStack() as stack:
        if selected:
            for function in ("tool_schema","summary_paths","output_fields"):
                stack.enter_context(patch.object(ai_module,function,side_effect=AssertionError("Python metadata fallback: "+function)))
        async with actual_host(base,official,user,selected,persistent=persistent,observe_request=observe) as (p,ops):
            h=p.host;initial_batches=visible_batches(h)
            origin=h.config.ui_url.rstrip("/")
            async with websockets.connect(f"ws://127.0.0.1:{p.port}/ws/bridge",origin=origin,proxy=None,max_size=None) as ws:
                window=Window(ws);welcome=await window.start();assert welcome["session"]
                workspace=await p.workspace("AI metadata fixture")
                initial=await collect_catalog(window,h)
                names=[x["name"] for x in initial["tools"]]
                expected=[f"{owner}.{name}" for owner,contract in h.contracts() for name,spec in contract["actions"].items()
                          if "callers" not in spec or "ai" in spec["callers"]]
                assert names==expected and "echo.projection_hidden" not in names and "echo.projection_visible" in names and "ai_leaf.ping" not in names
                assert all(item["input"]["type"]=="object" for item in initial["tools"])
                details=[]
                detail_queries=[{"action":"platform.tasks.get"},{"action":"echo_projection_visible"},
                                {"module":"echo","action":"whoami"}]
                for query in detail_queries:
                    detail=await window.call("platform.ai.catalog",query);assert "outputFields" in detail
                    card=next(t for t in initial["tools"] if t["name"]==detail["name"])
                    equal({k:v for k,v in detail.items() if k!="outputFields"},card,detail["name"])
                    details.append(detail)
                assert "state" in {f["name"] for f in details[0]["outputFields"]}
                for action,code in [("echo.projection_hidden","permission_denied"),("echo_projection_hidden","permission_denied"),
                                    ("platform.notifications.configure","permission_denied"),("echo.absent","unknown_capability")]:
                    await reject(window,"platform.ai.catalog",{"action":action},code)
                mcp=await mcp_list(p,workspace,initial)
                # Real completed original installed fixture enable. A
                # selected metadata-only failure must not turn a committed
                # lifecycle operation into false failure or stale tools.
                if selected:
                    previous=h.ai._catalog[0]
                    async with httpx.AsyncClient(trust_env=False,timeout=15) as active:
                        active_url,active_headers=await mcp_open(active,p,workspace)
                        try:
                            with patch.object(h.native_catalog,"ai_tool_projection",side_effect=NativeCatalogUnavailable()):
                                result=await window.call("platform.modules.enable",{"id":"ai_leaf"})
                                assert result["enabled"] is True
                                await p.ready("ai_leaf")
                                assert h.catalog.modules["ai_leaf"].enabled and h.catalog_version!=previous
                                assert h.ai._catalog[0]==previous
                                assert "Enabled modules:" not in h.mcp.server.instructions
                                await reject(window,"platform.ai.catalog",{},"unavailable")
                                await mcp_unavailable(p,workspace)
                                failed=await mcp_tools(active,active_url,active_headers)
                                body=failed.json()
                                assert "error" in body and "result" not in body,(failed.status_code,body)
                                assert h.ai._catalog[0]==previous
                            # Existing session can obtain only freshly projected
                            # data after the selected metadata recovers.
                            recovered=await mcp_tools(active,active_url,active_headers)
                            assert recovered.status_code==200 and any(x["name"]=="ai_leaf_ping" for x in recovered.json()["result"]["tools"])
                        finally:await mcp_close(active,active_url,active_headers)
                    print("PASS actual original installed worker enabled despite selected metadata refresh failure; stale instructions cleared, authenticated catalog unavailable, existing MCP list refused and recovered, new MCP 503, no fallback",mode,flush=True)
                else:
                    assert (await window.call("platform.modules.enable",{"id":"ai_leaf"}))["enabled"] is True
                    await p.ready("ai_leaf")
                enabled_batches=visible_batches(h)
                enabled=await collect_catalog(window,h)
                assert "ai_leaf.ping" in [t["name"] for t in enabled["tools"]]
                enabled_detail=await window.call("platform.ai.catalog",{"action":"ai_leaf.ping"})
                assert enabled_detail["name"]=="ai_leaf.ping"
                enabled_mcp=await mcp_list(p,workspace,enabled)
                assert any(row["name"]=="ai_leaf_ping" for row in enabled_mcp)
                assert (await window.call("platform.modules.disable",{"id":"ai_leaf"}))["enabled"] is False
                disabled=await collect_catalog(window,h)
                equal(disabled,initial,"original lifecycle restores exact metadata")
                await reject(window,"platform.ai.catalog",{"action":"ai_leaf.ping"},"unknown_capability")
                disabled_mcp=await mcp_list(p,workspace,disabled)
                equal(disabled_mcp,mcp,"original lifecycle restores exact MCP listing")
                if selected:
                    allowed={compact(payload) for _,payload in initial_batches+enabled_batches}
                    assert seen_batches and all(compact(batch) in allowed for batch in seen_batches)
                    first=[compact(payload) for _,payload in initial_batches]
                    assert [compact(batch) for batch in seen_batches[:len(first)]]==first
                    hidden_schema=h.catalog.modules["echo"].contract["actions"]["projection_hidden"]
                    hidden_pair={"input":hidden_schema["input"],"output":hidden_schema["output"]}
                    assert all(hidden_pair not in batch["schemas"] for batch in seen_batches)
                    assert len(seen_detail)==4,seen_detail  # three visible details and enabled leaf only
                    assert ops["ai-tool-projection"]>=len(initial_batches) and ops["ai-output-fields"]==4,ops
                    print("PASS original Python prefiltered visible static ordered batches and hidden detail exclusion; native successful operations",json.dumps(ops,sort_keys=True),flush=True)
                else:assert not ops
                # Deliberately no MCP call_tool or worker business action.
                print("PASS actual authenticated original AI catalog/pages/detail + MCP listing and actual enabled/disabled generation parity",mode,
                      json.dumps({"modules":len(initial["modules"]),"tools":len(initial["tools"]),"pages":len(initial["pages"]),
                                  "mcpTools":len(mcp),"details":len(details),"enabledTools":len(enabled["tools"])},sort_keys=True),flush=True)
                return {"initial":initial,"details":details,"mcp":mcp,"enabled":enabled,"enabledDetail":enabled_detail,"enabledMcp":enabled_mcp}

async def main():
    with tempfile.TemporaryDirectory(prefix="talyx-live-ai-projection-") as path:
        root=Path(path);baseline=await exercise(root/"default","python")
        for mode in ("one-shot","persistent"):
            equal(await exercise(root/mode,mode),baseline,mode)
        print("PASS three actual original Host/WS/MCP metadata outcomes byte-equivalent; no model, provider or MCP tool execution",flush=True)

if __name__=="__main__":asyncio.run(main())
