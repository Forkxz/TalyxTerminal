"""Explicit in-process disposable Host editor authority. Never registered by
Host.create_app, never accepts the broad desktop token or ordinary bridge alone.
"""
from __future__ import annotations
import asyncio
import contextlib
import json
from pathlib import Path
import secrets
import re
from uuid import uuid4

from fastapi import WebSocket, WebSocketDisconnect
import websockets
from websockets.exceptions import ConnectionClosed,InvalidHandshake
from talyx_sdk import ContractError
from host.native_save import chart_manifest
from host.native_mixed_save import manifest,panels
from host.native_dirty_save import digest,canonical
from host.workspaces import NativeChartModuleOwner
from host.files import finish_before_cancel
from native_editor_save_host_fixture import coordinate

class Authority:
    def __init__(self, root: Path):
        self.root=root.resolve()
        self.ticket=secrets.token_hex(32);self.worker_ticket=secrets.token_hex(32)
        self.approved=None;self.used=False
        self.save_fault=None
        self.database_checkpoint=asyncio.Event();self.continue_save=asyncio.Event()
    def approve(self, scope):
        assert self.approved is None and not self.used
        self.approved=scope.copy()

def require(ok,message):
    if not ok:raise ContractError("permission_denied",message)

def slots_of(claim):
    """Fixed ordered inventory; optional slot wrapper retains Stage37 single
    fixture compatibility. Multi-slot epochs are explicit and distinct."""
    slots=claim.get("slots")
    if slots is None:
        return [{"chart":claim["chart"],"revision":claim["baseRevision"],"epoch":claim["epoch"]}]
    require(isinstance(slots,list) and len(slots)==2 and all(isinstance(s,dict) and set(s)=={"chart","revision","epoch"}
            and isinstance(s["chart"],str) and type(s["revision"]) is int and s["revision"]>=0
            and type(s["epoch"]) is int for s in slots),"Malformed exact editor slots")
    require(len({s["chart"] for s in slots})==2 and [s["epoch"] for s in slots]==[1,2]
            and slots[0]=={"chart":claim["chart"],"revision":claim["baseRevision"],"epoch":claim["epoch"]},
            "Duplicate/foreign editor slot or epoch")
    return slots

def validate_slot_bytes(message,scope,slots):
    # Original SDK wire bytes remain unchanged after the explicit bounded
    # scope header; unknown generation/slot/epoch is never forwarded.
    require(len(message)>45 and message[:4]==b"TEX1" and message[4:36]==scope["module"].encode()
            and message[36]<len(slots) and int.from_bytes(message[37:45],"big")==slots[message[36]]["epoch"],
            "Wrong editor frame generation/slot/epoch")
    data=json.loads(message[45:])
    if data.get("type")=="document":
        require(data["document"]["id"]==slots[message[36]]["chart"],"Wrong chart document for editor slot")

def install(app,host,authority: Authority):
    require(host.config.data_dir.resolve()==authority.root/"data" and not host.config.desktop_token,
            "Only explicit fixture profile, no desktop token")
    @app.websocket("/ws/native-chart-editor-fixture")
    async def editor(socket: WebSocket):
        sessions=socket.headers.getlist("x-talyx-session")
        session=sessions[0] if len(sessions)==1 else None
        bridge=host.sessions.get(session)
        if bridge is None: await socket.close(code=4403);return
        await socket.accept()
        owner=module=upstream=None;tasks=[]
        try:
            incoming=await asyncio.wait_for(socket.receive_json(),3)
            fields={"ticket","workspace","snapshot","snapshotRevision","boot","pid","workerDigest",
                    "owner","panel","chart","baseRevision","drawing","epoch"}
            require(set(incoming) in (fields,fields|{"slots"},fields|{"slots","saveFixture"},fields|{"slots","saveFixture","market"}),"Malformed editor claim")
            require("saveFixture" not in incoming or incoming["saveFixture"] is True,"Invalid fixture save opt-in")
            slots=slots_of(incoming)
            multi="slots" in incoming
            ws=incoming["workspace"]; presentation=host.workspaces.native_window_owners.get(ws)
            process=host.supervisor.processes.get("chart");item=host.catalog.modules.get("chart")
            endpoint=process.endpoint if process else None
            routes=dict((process.ready_info or {}).get("routes") or {}) if process else {}
            market_process=host.supervisor.processes.get("market") if "market" in incoming else None
            market_endpoint=market_process.endpoint if market_process else None
            market_item=host.catalog.modules.get("market") if market_process else None
            def verify():
                if "market" in incoming:
                    m=incoming["market"]
                    require(set(m)=={"panel","pid","digest","stateDigest"}
                            and host.supervisor.processes.get("market") is market_process
                            and market_process is not None and market_process.state=="ready" and market_process.endpoint is market_endpoint
                            and market_endpoint is not None and market_endpoint.pid==m["pid"]
                            and host.catalog.modules.get("market") is market_item and market_item is not None
                            and market_item.source=="official" and market_item.enabled and market_item.digest==m["digest"],
                            "Exact official Market module retired")
                require(host.sessions.get(session) is bridge and session not in host.shell_sessions
                        and host.workspaces.session_workspace(session) is None and presentation is not None
                        and host.workspaces.native_window_owners.get(ws) is presentation and not presentation.revoked.is_set()
                        and presentation.session==session and presentation.generation==incoming["owner"]
                        and presentation.snapshot_id==incoming["snapshot"] and presentation.revision==incoming["snapshotRevision"],
                        "Exact live independent native presentation required")
                require(host.boot_id==incoming["boot"] and host.supervisor.processes.get("chart") is process
                        and process is not None and process.state=="ready" and process.endpoint is endpoint
                        and endpoint is not None and endpoint.pid==incoming["pid"] and item is not None
                        and host.catalog.modules.get("chart") is item and item.source=="official" and item.enabled
                        and item.digest==incoming["workerDigest"] and routes and process.ready_info.get("routes")==routes,
                        "Actual official Chart generation changed")
                record=host.workspaces.open_record(ws)
                require(record["snapshotId"]==incoming["snapshot"] and not record["hasWindow"] and record["unsaved"] is not True
                        and not host.workspaces.chart_window_streams.get(ws),"Ordinary window wins")
                for lease in (host.workspaces.native_writer_reservations.get(ws),host.workspaces.native_chart_previews.get(ws)):
                    require(lease is None or lease.revoked.is_set(),"Existing native reservation")
                if module is not None:
                    require(host.workspaces.native_chart_module_owners.get(ws) is module and not module.revoked.is_set(),
                            "Editor module retired")
            async with host.workspaces.lock:
                verify()
                saved=await host.workspaces.load(incoming["snapshot"]);verify()
                if "market" in incoming:
                    _,market_panel=panels(saved["workspace"],incoming)
                    require(digest(market_panel["state"]["state"])==incoming["market"]["stateDigest"],
                            "Exact saved Market initial capture differs")
                require(saved["revision"]==incoming["snapshotRevision"] and saved["workspaceId"]==ws
                        and manifest(saved["workspace"],incoming)==sorted([{"chartId":s["chart"],"revision":s["revision"]} for s in slots],key=lambda x:x["chartId"])
                        and len(saved["workspace"]["panels"])==(2 if "market" in incoming else 1) and saved["workspace"]["panels"][0]["id"]==incoming["panel"]
                        and saved["workspace"]["panels"][0]["state"]["state"]["layout"]["charts"]==[s["chart"] for s in slots],
                        "Exact complete ordered Chart panel fixture required")
                claim={k:v for k,v in incoming.items() if k not in ("ticket","owner")}
                require(not authority.used and authority.approved==claim and isinstance(incoming["ticket"],str)
                        and secrets.compare_digest(incoming["ticket"],authority.ticket),
                        "Explicit disposable editor ticket refused or consumed")
                previous=host.workspaces.native_chart_module_owners.get(ws)
                require(previous is None or previous.revoked.is_set(),"Another actual module owner")
                authority.used=True
                module=NativeChartModuleOwner(ws,session,presentation,incoming["chart"])
                host.workspaces.native_chart_module_owners[ws]=module
            market_data=None
            if "market" in incoming:
                # No arbitrary forwarded RPC. Original read-only capabilities
                # via the exact actual bridge caller, original Host authorization.
                caller=bridge.caller({"ws":ws})
                market_data={}
                for key,cap,query in (("sources","market.read_source",{"view":"list"}),
                    ("watchlists","market.read_watchlist",{"view":"list","includeQuotes":False,"limit":40})):
                    verify();host.authorize(caller,cap,"call");resolved=host.resolve(cap,caller,"call")
                    require(resolved.module=="market" and resolved.endpoint is market_endpoint and resolved.effects==("read",),
                            "Market action outside exact read-only fixture grant")
                    market_data[key]=await host.internal.call(caller,cap,query);verify()
                require(len(canonical(market_data))<=128*1024 and market_data["sources"]["nextCursor"] is None
                        and market_data["watchlists"]["nextCursor"] is None
                        and len(market_data["sources"]["sources"])<=40 and len(market_data["watchlists"]["watchlists"])<=40,
                        "Market captured read-only list incomplete")
            # Host-only route secret; fixture capability never forwarded from
            # generic user requests. Private worker ticket does not reach UI.
            async with asyncio.timeout(5):
                upstream=await websockets.connect(f"ws://127.0.0.1:{routes['port']}/streams/native-chart-editor-fixture",
                    additional_headers={"x-talyx-route-secret":routes["secret"],"x-talyx-module":"chart","x-talyx-workspace":ws},
                    proxy=None,close_timeout=1)
                worker={k:v for k,v in incoming.items() if k!="ticket"}|{"ticket":authority.worker_ticket,"writer":uuid4().hex}
                if market_data is not None:
                    worker["market"]=dict(incoming["market"],inventoryDigest=digest(market_data))
                await upstream.send(json.dumps(worker));ready=json.loads(await upstream.recv())
            scope={k:v for k,v in worker.items() if k!="ticket"}|{"module":ready.get("scope",{}).get("module")}
            require(isinstance(scope["module"],str) and len(scope["module"])==32 and ready=={"kind":"ready","scope":scope,
                    "editorAuthorized":True,"workspaceSaveAuthorized":False},"Exact private worker acknowledgement required")
            verify();await socket.send_json(ready)
            if market_data is not None:
                await socket.send_json({"kind":"market_inventory","scope":scope,"data":market_data})
            sent=None
            acked=False
            async def forward():
                nonlocal acked
                async for message in upstream:
                    verify()
                    # Bytes are original SDK Chart wire frames; text is one
                    # exact scoped authoritative worker response, never RPC.
                    if isinstance(message,bytes):
                        if multi:validate_slot_bytes(message,scope,slots)
                        await socket.send_bytes(message)
                    else:
                        reply=json.loads(message);data=reply.get("result")
                        require(sent is not None and not acked and isinstance(data,dict)
                                and reply=={"kind":"ack","scope":scope,"operation":sent,"sequence":1,"status":200,"result":data}
                                and data.get("chartId")==scope["chart"] and data.get("revision")==scope["baseRevision"]+1
                                and isinstance(data.get("document"),dict) and data["document"].get("id")==scope["chart"]
                                and isinstance(data.get("drawingGroup"),str) and data["drawingGroup"]
                                and data.get("syncedCharts")==[] ,
                                "Unmatched private scoped editor acknowledgement")
                        acked=True
                        await socket.send_text(message)
            async def receive():
                nonlocal sent
                value=await socket.receive_json()
                async with host.workspaces.lock:
                    verify();current=await host.workspaces.load(incoming["snapshot"]);verify()
                    require(current["revision"]==incoming["snapshotRevision"] and not sent
                            and set(value)=={"kind","scope","operation","sequence","confirmed","commit"}
                            and value["kind"]=="edit" and value["scope"]==scope and value["sequence"]==1
                            and value["confirmed"] is True and isinstance(value["operation"],str)
                            and re.fullmatch(r"[a-f0-9]{32}",value["operation"]) is not None,"Editor operation scope/replay refused")
                    commit=value["commit"]
                    require(set(commit)=={"chartId","baseRevision","commands","syncChartIds"}
                            and commit["chartId"]==incoming["chart"] and commit["baseRevision"]==incoming["baseRevision"]
                            and commit["syncChartIds"]==[] and len(commit["commands"])==1,
                            "Editor cannot forward foreign/general writes")
                    command=commit["commands"][0]
                    require(set(command)=={"type","id","patch"} and command["type"]=="drawing.update"
                            and command["id"]==incoming["drawing"] and set(command["patch"])=={"points"},
                            "Only one existing drawing anchor update admitted")
                    sent=value["operation"]
                    # Linearization: ordinary admission before this dispatch
                    # revokes; an already dispatched write is resolved at the
                    # synchronous worker CAS and may be unknown to this client.
                    await upstream.send(json.dumps(value))
                # Replay/general second edit never forwarded. Only a separate
                # explicitly opted-in fixture save after exact edit ACK.
                save=await socket.receive_json()
                if scope.get("saveFixture") is True and acked and set(save)=={"kind","scope","capture","confirmed"}                         and save["kind"]=="save" and save["scope"]==scope and save["confirmed"] is True:
                    result=await finish_before_cancel(coordinate(host,authority,scope,save["capture"],upstream,verify,routes))
                    verify()
                    await socket.send_json(result)
                    # Terminal receipt persists; no repeat save or mutation.
                    await socket.receive_json()
            tasks=[asyncio.create_task(forward()),asyncio.create_task(receive()),
                   asyncio.create_task(module.revoked.wait()),asyncio.create_task(presentation.revoked.wait())]
            await asyncio.wait(tasks,timeout=120,return_when=asyncio.FIRST_COMPLETED)
        except (ContractError,ValueError,TypeError,KeyError,TimeoutError,WebSocketDisconnect,ConnectionClosed,InvalidHandshake,OSError,RuntimeError):
            pass
        finally:
            for task in tasks:
                if not task.done():task.cancel()
            await asyncio.gather(*tasks,return_exceptions=True)
            if module is not None:
                module.revoked.set()
                if host.workspaces.native_chart_module_owners.get(module.workspace_id) is module:
                    del host.workspaces.native_chart_module_owners[module.workspace_id]
            if upstream is not None:await upstream.close()
            with contextlib.suppress(WebSocketDisconnect,RuntimeError):await socket.close(code=1012)
