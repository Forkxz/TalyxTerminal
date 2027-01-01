"""Worker-side native Chart module ownership, independent of all ordinary flows.
The only executable action is an explicitly confirmed, revision-fenced read.
"""
from __future__ import annotations
import asyncio
import contextlib
from dataclasses import dataclass
from uuid import uuid4

from fastapi import WebSocket, WebSocketDisconnect
from talyx_sdk import ContractError
from talyx_sdk.native_module import NativeModuleClaim, NativeModuleOperation, NativeOperationFence

from .flows import ChartFlow


@dataclass(frozen=True)
class NativeModuleIdentity:
    owner_generation: str
    generation: str
    chart_id: str
    revision: int
    reservation: asyncio.Event


async def serve_native_module(app, socket: WebSocket, workspace: str):
    await socket.accept()
    reservation = None
    flow = None
    identity = None
    tasks = []
    try:
        async with asyncio.timeout(3):
            claim = NativeModuleClaim.model_validate_json(await socket.receive_text())
        owners = app.charts.native_module_reservations
        previous = owners.get(workspace)
        writer = app.charts.writer_reservations.get(workspace)
        if ((previous is not None and not previous.is_set()) or (writer is not None and not writer.is_set())
                or any(key[0] == workspace and flows for registry in (app.flows, app.preview_flows)
                       for key, flows in registry.items())):
            raise ContractError("conflict", "Chart stream or reservation is already active")
        reservation = asyncio.Event()
        owners[workspace] = reservation
        generation = uuid4().hex
        fence = NativeOperationFence(generation, claim.chartRevision)

        def verify():
            if reservation.is_set() or owners.get(workspace) is not reservation:
                raise ContractError("conflict", "Chart module generation revoked")
            stored = app.store.chart(claim.chartId)
            if (stored is None or stored["workspace"] != workspace or stored["revision"] != claim.chartRevision
                    or stored["savedRevision"] != claim.chartRevision or stored["document"] != stored["savedDocument"]):
                raise ContractError("conflict", "Exact saved Chart revision required")
            entry = app.charts.entry(workspace, claim.chartId)
            if (entry.revision != claim.chartRevision or entry.saved_revision != claim.chartRevision
                    or entry.document != entry.saved_document):
                raise ContractError("conflict", "Live Chart revision changed")
            return entry

        verify()
        # This actual ChartFlow is owned solely by this connection. It never
        # enters ordinary latest-panel or read-only observer routing maps.
        flow = ChartFlow(app.charts, app.hub, app.indicators, workspace, claim.chartId, signals=app.signals)
        flow.start()
        ready = asyncio.Event()
        async def consume():
            document = False
            try:
                async for item in flow.out:
                    verify()
                    if item.get("type") == "document":
                        if item["document"]["id"] != claim.chartId or item["revision"] != claim.chartRevision:
                            raise ContractError("conflict", "Chart stream document changed")
                        document = True
                    if item.get("type") == "bars" and item.get("op") == "replace" and item.get("time") and document:
                        ready.set()
            finally:
                reservation.set()
        consumer = asyncio.create_task(consume())
        tasks.append(consumer)
        ready_task = asyncio.create_task(ready.wait())
        revoked = asyncio.create_task(reservation.wait())
        tasks.extend([ready_task, revoked])
        done,_ = await asyncio.wait((ready_task, revoked, consumer),timeout=10,return_when=asyncio.FIRST_COMPLETED)
        if ready_task not in done:
            raise ContractError("unavailable", "Chart module stream did not become ready")
        verify()
        identity = NativeModuleIdentity(claim.ownerGeneration, generation, claim.chartId,
                                        claim.chartRevision, reservation)
        app.charts.native_module_identities[workspace] = identity
        await socket.send_json({"generation":generation,"ownerGeneration":claim.ownerGeneration,
            "chartId":claim.chartId,"chartRevision":claim.chartRevision,"streamReady":True,"writeAuthorized":False})
        while True:
            reading=asyncio.create_task(socket.receive_text())
            tasks.append(reading)
            done,_=await asyncio.wait((reading,revoked,consumer),timeout=30,return_when=asyncio.FIRST_COMPLETED)
            if reading not in done or reservation.is_set(): return
            operation=NativeModuleOperation.model_validate_json(reading.result())
            tasks.remove(reading)
            entry=verify()
            receipt=fence.apply(operation)
            if operation.op=="commit":
                # apply rejects every write commit and any unconfirmed read.
                receipt["data"]=app.charts.state(entry)
            await socket.send_json(receipt)
    except (ContractError, ValueError, TimeoutError, WebSocketDisconnect, RuntimeError):
        pass
    finally:
        for task in tasks:
            if not task.done():task.cancel()
        await asyncio.gather(*tasks,return_exceptions=True)
        if identity is not None and app.charts.native_module_identities.get(workspace) is identity:
            del app.charts.native_module_identities[workspace]
        if reservation is not None:
            reservation.set()
            if app.charts.native_module_reservations.get(workspace) is reservation:
                del app.charts.native_module_reservations[workspace]
        if flow is not None:await flow.close()
        with contextlib.suppress(RuntimeError,WebSocketDisconnect):
            await socket.close(code=1012)
