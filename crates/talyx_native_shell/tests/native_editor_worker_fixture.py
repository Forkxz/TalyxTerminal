"""Copied into one disposable official Chart worker; never shipped/registered.
Actual private ChartFlow, original reducer, typed single edit permit and atomic
receipt. On ordinary admission the original reservation is revoked.
"""
from __future__ import annotations
import asyncio
import contextlib
import json
import os
from pathlib import Path
import secrets
from uuid import uuid4

from fastapi import WebSocket, WebSocketDisconnect
from talyx_sdk import ContractError, wire
from .document import drawing_group
from .flows import ChartFlow
from .native_editor_write import NativeEditorIdentity, NativeEditorWrite, TABLE, digest, require
from .wire import ChartCommit,ChartMutationState

async def serve_native_editor_fixture(app, socket: WebSocket):
    await socket.accept()
    reservation=identity=None; tasks=[];flows=[]
    try:
        config=json.loads(Path(__file__).with_name("native-editor-fixture-private.json").read_text())
        require(app.store.path.resolve()==Path(config["database"]).resolve(), "Not the disposable fixture store")
        claim=await asyncio.wait_for(socket.receive_json(),3)
        fields={"ticket","workspace","snapshot","snapshotRevision","boot","pid","workerDigest","owner","writer","panel","chart","baseRevision","drawing","epoch"}
        require(set(claim) in (fields,fields|{"slots"},fields|{"slots","saveFixture"},fields|{"slots","saveFixture","market"})
                and secrets.compare_digest(claim["ticket"],config["ticket"]) and claim["pid"]==os.getpid()
                and claim["workspace"]==socket.headers.get("x-talyx-workspace") and claim["epoch"]==1,
                "Private fixture Host ticket or identity refused")
        ws=claim["workspace"];cid=claim["chart"];base=claim["baseRevision"]
        multi="slots" in claim
        slots=claim.get("slots",[{"chart":cid,"revision":base,"epoch":1}])
        require(isinstance(slots,list) and len(slots)==(2 if multi else 1)
                and all(isinstance(s,dict) and set(s)=={"chart","revision","epoch"} for s in slots)
                and len({s["chart"] for s in slots})==len(slots)
                and [s["epoch"] for s in slots]==list(range(1,len(slots)+1))
                and slots[0]=={"chart":cid,"revision":base,"epoch":1},"Wrong complete worker slots")
        charts=app.charts; owners=charts.native_module_reservations
        require(not any(key[0]==ws and flows for registry in (app.flows,app.preview_flows) for key,flows in registry.items())
                and not any(r is not None and not r.is_set() for r in (owners.get(ws),charts.writer_reservations.get(ws))),
                "Ordinary stream or existing native reservation wins")
        charts.check_native_save(ws,[{"chartId":s["chart"],"revision":s["revision"]} for s in slots])
        require(app.store.db.execute("SELECT 1 FROM sqlite_schema WHERE name=?",(TABLE,)).fetchone() is None
                or app.store.db.execute(f"SELECT 1 FROM {TABLE} WHERE workspace=?",(ws,)).fetchone() is None,
                "Editor outcome already recorded; no remount")
        entry=charts.entry(ws,cid)
        drawing=[r for r in entry.document.drawings.get(drawing_group(entry.document),[]) if r.id==claim["drawing"]]
        require(len(drawing)==1 and drawing[0].sync is None and not drawing[0].locked,"Exact drawing not independently editable")
        reservation=asyncio.Event();owners[ws]=reservation
        identity=NativeEditorIdentity(ws,claim["snapshot"],claim["snapshotRevision"],claim["boot"],claim["pid"],
            claim["workerDigest"],claim["owner"],uuid4().hex,claim["writer"],claim["panel"],cid,base,claim["drawing"],1,reservation)
        charts.native_module_identities[ws]=identity
        # Two simultaneously mounted private original flows belong only to
        # this owner, never ordinary latest-flow routing or observers.
        for slot in slots:
            flow=ChartFlow(charts,app.hub,app.indicators,ws,slot["chart"],signals=app.signals)
            flow.start();flows.append(flow)
        binding={k:claim[k] for k in claim if k!="ticket"}|{"module":identity.module}
        await socket.send_json({"kind":"ready","scope":binding,"editorAuthorized":True,"workspaceSaveAuthorized":False})
        send_lock=asyncio.Lock()
        async def frames(index,slot,flow):
            async for item in flow.out:
                if reservation.is_set():return
                if item.get("type")=="document":require(item["document"]["id"]==slot["chart"],"Foreign Chart frame")
                payload=wire.encode(item)
                if multi:
                    epoch=slot["epoch"]
                    # Wrong-slot fault only in this disposable test module.
                    if config.get("fault")=="wrong_epoch" and index==1:epoch+=99
                    payload=b"TEX1"+identity.module.encode()+bytes([index])+epoch.to_bytes(8,"big")+payload
                async with send_lock:
                    if reservation.is_set():return
                    await socket.send_bytes(payload)
        producers=[asyncio.create_task(frames(index,slot,flow)) for index,(slot,flow) in enumerate(zip(slots,flows,strict=True))]
        revoked=asyncio.create_task(reservation.wait());tasks.extend((*producers,revoked))
        # Exactly one typed update. Do not expose generic private route RPCs.
        request=asyncio.create_task(socket.receive_json());tasks.append(request)
        done,_=await asyncio.wait((request,*producers,revoked),timeout=120,return_when=asyncio.FIRST_COMPLETED)
        if request not in done or reservation.is_set():return
        value=request.result()
        require(set(value)=={"kind","scope","operation","sequence","confirmed","commit"} and value["kind"]=="edit"
                and value["scope"]==binding and value["sequence"]==1 and value["confirmed"] is True,
                "Editor operation scope or sequence refused")
        commit=ChartCommit.model_validate(value["commit"])
        require(commit.chartId==cid and commit.baseRevision==base and not commit.syncChartIds and len(commit.commands)==1,
                "Foreign/stale/synchronized Chart commit refused")
        # Resolve the drawing-only command through original Chart code. Its
        # native permit verifies exact command shape and owner again after await.
        res=await charts.resolve(entry.document,commit.commands)
        permit=NativeEditorWrite(identity,value["operation"],1,digest(res))
        async def checkpoint(phase):
            if config.get("fault")==phase:
                path=Path(config["checkpoint"])
                path.write_text(json.dumps({"phase":phase,"pid":os.getpid(),"operation":value["operation"]}))
                # Lab controller kills this exact actual process. No ACK or
                # retry; never continue after a lost controller.
                await asyncio.sleep(15)
                os._exit(87)
        await checkpoint("before_commit")
        result=charts.commit_resolved(entry,res,native_editor=permit)
        # The ordinary FastAPI /charts/commit route serializes this exact
        # response model, including its default empty syncedCharts list.
        # Do not hand-build or weaken the shared ACK schema.
        result=ChartMutationState.model_validate(result).model_dump(mode="json",by_alias=True)
        await checkpoint("after_commit")
        # Own flow has received the original notification. Both orderings are
        # legal; the client must reconcile ACK and its authoritative Feed.
        async with send_lock:
            if reservation.is_set():return
            await socket.send_json({"kind":"ack","scope":binding,"operation":value["operation"],"sequence":1,"status":200,"result":result})
        late=asyncio.create_task(socket.receive_json());tasks.append(late)
        done,_=await asyncio.wait((late,*producers,revoked),timeout=120,return_when=asyncio.FIRST_COMPLETED)
        if late in done and not reservation.is_set() and binding.get("saveFixture") is True:
            payload=late.result()
            if payload.get("kind")=="save_begin":
                # Real original worker, private fixture coordinator only.
                from .native_editor_save_worker_fixture import execute
                execute(app,identity,binding,payload)
                terminal=asyncio.create_task(socket.receive_json());tasks.append(terminal)
                await asyncio.wait((terminal,*producers,revoked),timeout=30,return_when=asyncio.FIRST_COMPLETED)
        # Any duplicate/second operation or terminal retires; never retry.
    except (ContractError,ValueError,KeyError,TypeError,TimeoutError,WebSocketDisconnect,RuntimeError,OSError):
        pass
    finally:
        for task in tasks:
            if not task.done():task.cancel()
        await asyncio.gather(*tasks,return_exceptions=True)
        if identity is not None and app.charts.native_module_identities.get(identity.workspace) is identity:
            del app.charts.native_module_identities[identity.workspace]
        if reservation is not None:
            reservation.set()
            if app.charts.native_module_reservations.get(ws) is reservation:del app.charts.native_module_reservations[ws]
        for flow in flows:await flow.close()
        with contextlib.suppress(WebSocketDisconnect,RuntimeError):await socket.close(code=1012)
