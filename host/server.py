"""The Host's HTTP face: the window's bridge, modules' private routes, running code's calls, MCP."""

from __future__ import annotations

from kernel.retirement_evidence import note_local_delivery

import asyncio
import contextlib
import logging
import mimetypes
import os
import re
import secrets
import threading
from contextlib import asynccontextmanager
from pathlib import Path
from urllib.parse import quote, urlencode

import httpx
import orjson
import uvicorn
from fastapi import FastAPI, Request, WebSocket, WebSocketDisconnect
from fastapi.responses import FileResponse, JSONResponse, Response, StreamingResponse
from pydantic import BaseModel, ConfigDict, Field
from starlette.background import BackgroundTask
from starlette.routing import Route as StarletteRoute
from starlette.types import ASGIApp, Message, Receive, Scope, Send
from talyx_sdk import wire
from talyx_sdk.errors import ContractError
from talyx_sdk.i18n import t

from kernel.router import QUEUE_SECONDS as READY_SECONDS
from kernel.router import Endpoint

from .ai import _is_local_host_header
from .app import Host
from .catalog import PREVIEW_FIELDS, validate_preview_file
from .files import PLATFORM_DIRECTORY, PLATFORM_LOCALES
from .native_save import chart_manifest
from .workspaces import NativeWriterReservation, NativeWindowOwner, NativeChartModuleOwner
from talyx_sdk.native_module import NativeModuleClaim, NativeModuleOperation, NativeOperationFence

# Ensure standard ES module / stylesheet / bitmap MIME types on Windows regardless of registry overrides.
mimetypes.add_type("text/javascript", ".js")
mimetypes.add_type("text/javascript", ".mjs")
mimetypes.add_type("text/css", ".css")
mimetypes.add_type("image/svg+xml", ".svg")
mimetypes.add_type("image/webp", ".webp")
mimetypes.add_type("application/wasm", ".wasm")

_MODULE_ASSET_SUFFIXES = {
    ".js", ".mjs", ".cjs", ".css", ".map", ".json", ".svg", ".png", ".jpg", ".jpeg",
    ".webp", ".gif", ".ico", ".woff", ".woff2", ".ttf", ".wasm", ".html",
}
_CACHE_NO_STORE = {"Cache-Control": "no-store"}
_CACHE_NO_CACHE = {"Cache-Control": "no-cache"}
_CACHE_IMMUTABLE = {"Cache-Control": "public, max-age=31536000, immutable"}
_STATIC_ASSET_PREFIXES = ("assets", "entries", "shared", "fonts")
_HASHED_BUNDLE_RE = re.compile(r"^.+-[A-Za-z0-9_-]{8,}\.(?:js|mjs|css)(?:\.map)?$")


def _static_cache_headers(rel_path: str) -> dict[str, str]:
    """Return Cache-Control headers for a resolved file path under web/dist."""
    if rel_path == "index.html":
        return _CACHE_NO_STORE
    first = rel_path.split("/", 1)[0]
    if first == "assets":
        return _CACHE_IMMUTABLE
    if first in ("shared", "entries"):
        name = rel_path.rsplit("/", 1)[-1]
        if _HASHED_BUNDLE_RE.match(name):
            return _CACHE_IMMUTABLE
        return _CACHE_NO_CACHE
    return _CACHE_NO_CACHE


def _is_static_asset_path(path: str) -> bool:
    """True when a missing path looks like a static asset rather than an SPA route."""
    first = path.split("/", 1)[0]
    if first in _STATIC_ASSET_PREFIXES:
        return True
    return "." in Path(path).name

log = logging.getLogger("talyx.server")
# The window's frames: an envelope line, then the body (JSON), in one binary WebSocket message.
WINDOW_FRAME_LIMIT = 32 * 1024 * 1024
# The window's session and workspace on a module's socket. A module's own query parameters cannot be named so (the window
# refuses `talyx-` names), so the Host takes these two off and passes every other one on untouched.
WINDOW_SESSION, WINDOW_WORKSPACE = "talyx-session", "talyx-workspace"
SENDABLE_CLOSE = {1000, 1001, 1003, 1007, 1008, 1009, 1010, 1011, 1012, 1013, 1014}


class WindowEndpoint(Endpoint):
    """One window (a bridge session). Its calls are the user's, in the workspace the window shows."""

    module = None

    def __init__(self, host: Host, socket: WebSocket, session: str):
        self.host, self.socket, self.session = host, socket, session
        self.name = f"window:{session}"
        self.outgoing: asyncio.Queue[bytes | None] = asyncio.Queue()

    def deliver(self, envelope: dict, body: bytes = b"") -> None:
        self.outgoing.put_nowait(orjson.dumps(envelope) + b"\n" + body)
        note_local_delivery(self,envelope,True)

    def caller(self, envelope: dict) -> dict:
        """The user, in the workspace the frame names. Every module's frontend shares the window, so the Host cannot
        tell which one sent a frame: a window call is never a module's (a module frontend reaches its own backend
        through its private routes)."""
        if "from" in envelope:
            raise ContractError("permission_denied", t("A window cannot say who is calling; the Host does"))
        return {"origin": "user", "module": None,
                "workspaceId": window_workspace(self.host, self.session, envelope.get("ws")), "session": self.session}

    async def pump(self) -> None:
        while (data := await self.outgoing.get()) is not None:
            await self.socket.send_bytes(data)


def failed(error: ContractError, status: int) -> JSONResponse:
    """Every error the Host answers over HTTP has one body: ``{"error": <the error>}``."""
    return JSONResponse({"error": error.to_dict()}, status_code=status)


_PROXY_FORWARD_HEADERS = frozenset({
    b"x-forwarded-for",
    b"x-forwarded-host",
    b"forwarded",
    b"cf-connecting-ip",
    b"x-real-ip",
})


class LocalControlPlaneGuard:
    """Pure ASGI middleware protecting the main Host control plane (HTTP + WebSocket) from reverse-proxied exposure."""

    def __init__(self, app: ASGIApp):
        self.app = app

    async def __call__(self, scope: Scope, receive: Receive, send: Send) -> None:
        scope_type = scope.get("type")
        if scope_type not in ("http", "websocket"):
            await self.app(scope, receive, send)
            return
        host_header: str | None = None
        duplicate_host = False
        has_proxy_header = False
        for key, value in scope.get("headers") or ():
            lower = key.lower()
            if lower == b"host":
                if host_header is not None:
                    duplicate_host = True
                    break
                host_header = value.decode("latin-1")
            elif lower in _PROXY_FORWARD_HEADERS:
                has_proxy_header = True
                break
        if duplicate_host or has_proxy_header or not host_header or not _is_local_host_header(host_header):
            if scope_type == "websocket":
                await send({"type": "websocket.close", "code": 4403})
                return
            error = ContractError(
                "permission_denied",
                t("Direct local requests only; reverse-proxied or non-local Host requests are refused."),
            )
            await failed(error, 403)(scope, receive, send)
            return
        await self.app(scope, receive, send)


class HostRequests:
    """Cancel connection-owned work before Uvicorn drains connections and closes the Host lifespan."""

    def __init__(self, app: ASGIApp):
        self.app = app
        self.pending: set[asyncio.Task] = set()
        self.closing = False

    def stop(self) -> None:
        self.closing = True
        for task in self.pending:
            task.cancel()

    async def __call__(self, scope: Scope, receive: Receive, send: Send) -> None:
        if scope["type"] == "lifespan":
            await self.app(scope, receive, send)
            return
        if self.closing:
            if scope["type"] == "websocket":
                await send({"type": "websocket.close", "code": 1012})
            else:
                await failed(ContractError("unavailable", t("TALYX is closing")), 503)(scope, receive, send)
            return
        task = asyncio.current_task()
        self.pending.add(task)
        started = False

        async def send_response(message: Message) -> None:
            nonlocal started
            if message["type"] == "http.response.start":
                started = True
            await send(message)

        try:
            await self.app(scope, receive, send_response if scope["type"] == "http" else send)
        except asyncio.CancelledError:
            # After headers, abort the stream: a truncated body must never look complete.
            if not self.closing or started:
                raise
            if scope["type"] == "websocket":
                # Uvicorn has already sent the socket's shutdown frame.
                return
            error = ContractError("unavailable", t("TALYX is closing"), execution="unknown", effects="may_have_occurred")
            await failed(error, 503)(scope, receive, send)
        finally:
            self.pending.remove(task)


def window_workspace(host: Host, session: str, claimed: str | None) -> str | None:
    """The workspace a window's call belongs to. The window says which one it shows on every call (it is the user,
    who may act in any open workspace), so no call waits for, or races, the window's binding; without one, the
    workspace the window is bound to."""
    if claimed:
        if not host.workspaces.is_open(claimed):
            raise ContractError("target_gone", t("Workspace {claimed} is not open", claimed=claimed))
        return claimed
    return host.workspaces.session_workspace(session)


class NativeSaveCheck(BaseModel):
    """Expected identity only. The Host derives all chart revisions from its own saved state."""
    model_config = ConfigDict(extra="forbid", strict=True)
    workspaceId: str = Field(min_length=1, max_length=160)
    snapshotId: str = Field(min_length=1, max_length=160)
    revision: str = Field(pattern=r"^[a-f0-9]{64}$")
    bootId: str = Field(min_length=1, max_length=160)
    pid: int = Field(gt=0)
    digest: str = Field(min_length=1, max_length=160)


class NativeChartModuleInput(NativeSaveCheck, NativeModuleClaim):
    """Exact presentation, snapshot and Chart document identity."""


def create_app(host: Host) -> FastAPI:
    ui = httpx.URL(host.config.ui_url)
    ui_origin = str(ui.copy_with(path="/", query=None, fragment=None, username=None, password=None)).rstrip("/")
    allowed_origins = {ui_origin}
    if host.config.web_dist is not None and ui.host in ("127.0.0.1", "localhost"):
        alt_host = "localhost" if ui.host == "127.0.0.1" else "127.0.0.1"
        allowed_origins.add(str(ui.copy_with(host=alt_host, path="/", query=None, fragment=None,
                                             username=None, password=None)).rstrip("/"))
    proxy = httpx.AsyncClient(timeout=None, trust_env=False)

    @asynccontextmanager
    async def lifespan(_app):
        await host.start()
        try:
            async with host.mcp.manager.run():
                yield
        finally:
            try:
                await host.close()
            finally:
                await proxy.aclose()

    app = FastAPI(lifespan=lifespan)
    app.add_middleware(LocalControlPlaneGuard)

    @app.get("/api/platform/health")
    async def health():
        return {"instance": host.instance, "modules": host.modules_list()}

    @app.get("/api/platform/ai/connection")
    async def ai_connection(request: Request):
        session = request.headers.get("x-talyx-session")
        if session not in host.sessions:
            return failed(ContractError("permission_denied", t("AI connection belongs to an open window")), 403)
        try:
            workspace_id = window_workspace(host, session, request.headers.get("x-talyx-workspace"))
        except ContractError as exc:
            return failed(exc, 404)
        if not workspace_id:
            return failed(ContractError("target_gone", t("No workspace is shown in this window")), 404)
        return {"url": f"http://127.0.0.1:{host.config.port}/mcp/workspaces/{quote(workspace_id, safe='')}"}

    @app.post("/api/platform/native-save-check")
    async def native_save_check(input: NativeSaveCheck, request: Request):
        """Point-in-time preparation diagnostics only; deliberately no commit token.

        The existing lock fences snapshot writes/rename/rollback during this bounded
        read of the module. Ordinary windows and streams retain priority; recheck
        their state after awaiting Chart. No authorization to mutate is returned.
        """
        sessions = request.headers.getlist("x-talyx-session")
        session = sessions[0] if len(sessions) == 1 else None
        window = host.sessions.get(session)
        process = host.supervisor.processes.get("chart")
        item = host.catalog.modules.get("chart")
        endpoint = process.endpoint if process is not None else None
        routes = (process.ready_info or {}).get("routes") if process is not None else None

        def scope_valid() -> None:
            current = host.supervisor.processes.get("chart")
            current_item = host.catalog.modules.get("chart")
            if (window is None or host.sessions.get(session) is not window
                    or session in host.shell_sessions or host.workspaces.session_workspace(session) is not None):
                raise ContractError("permission_denied", "Native preparation requires an independent live bridge")
            if (host.boot_id != input.bootId or current is not process or current is None or current.state != "ready"
                    or endpoint is None or current.endpoint is not endpoint or endpoint.pid != input.pid
                    or current_item is not item or item is None or item.source != "official" or not item.enabled
                    or item.digest != input.digest or not routes or (current.ready_info or {}).get("routes") != routes):
                raise ContractError("unavailable", "Chart module identity changed")
            record = host.workspaces.open_record(input.workspaceId)
            observer = host.workspaces.native_chart_previews.get(input.workspaceId)
            if (record["snapshotId"] != input.snapshotId or record["hasWindow"] or record["unsaved"] is True
                    or host.workspaces.chart_window_streams.get(input.workspaceId)
                    or (observer is not None and not observer.revoked.is_set())):
                raise ContractError("conflict", "Workspace is not idle at the requested saved snapshot")

        try:
            scope_valid()
            async with host.workspaces.lock:
                saved = await host.workspaces.load(input.snapshotId)
                scope_valid()
                if saved["workspaceId"] != input.workspaceId or saved["revision"] != input.revision:
                    raise ContractError("conflict", "Saved workspace revision changed")
                charts = chart_manifest(saved["workspace"])
                try:
                    async with asyncio.timeout(3):
                        response = await proxy.post(
                            f"http://127.0.0.1:{routes['port']}/charts/native-save-check",
                            headers={"x-talyx-route-secret": routes["secret"], "x-talyx-module": "chart",
                                     "x-talyx-workspace": input.workspaceId}, json={"charts": charts})
                except (httpx.HTTPError, TimeoutError):
                    raise ContractError("unavailable", "Chart preparation check did not finish") from None
                try:
                    valid = response.status_code == 200 and response.json() == {}
                except ValueError:
                    valid = False
                if not valid:
                    raise ContractError("conflict", "Chart inventory or captured revisions failed preparation")
                scope_valid()
                # Explicitly diagnostic: a positive check can become stale immediately
                # after return (Chart commits are independently serviced).
                return {"workspaceId": input.workspaceId, "snapshotId": input.snapshotId,
                        "revision": input.revision, "charts": charts, "writeAuthorized": False}
        except ContractError as exc:
            status = {"permission_denied": 403, "unavailable": 503, "target_gone": 404,
                      "not_found": 404, "conflict": 409, "unsupported": 422}.get(exc.code, 400)
            return failed(exc, status)

    @app.websocket("/ws/native-window-owner")
    async def native_window_owner(socket: WebSocket):
        """Connection-owned native presentation, distinct from Electron module routing.
        Only the explicitly fenced read-only check operation exists.
        """
        sessions = socket.headers.getlist("x-talyx-session")
        session = sessions[0] if len(sessions) == 1 else None
        bridge = host.sessions.get(session)
        if bridge is None:
            await socket.close(code=4403)
            return
        await socket.accept()
        owner = None
        try:
            async with asyncio.timeout(3):
                input = NativeSaveCheck.model_validate(await socket.receive_json())
            process = host.supervisor.processes.get("chart")
            item = host.catalog.modules.get("chart")
            endpoint = process.endpoint if process else None

            def verify():
                if (host.sessions.get(session) is not bridge or session in host.shell_sessions
                        or host.workspaces.session_workspace(session) is not None):
                    raise ContractError("permission_denied", "Independent native bridge required")
                if (host.boot_id != input.bootId or host.supervisor.processes.get("chart") is not process
                        or not process or process.state != "ready" or process.endpoint is not endpoint
                        or not endpoint or endpoint.pid != input.pid or not item
                        or host.catalog.modules.get("chart") is not item or item.source != "official"
                        or not item.enabled or item.digest != input.digest):
                    raise ContractError("unavailable", "Native owner module generation changed")
                record = host.workspaces.open_record(input.workspaceId)
                writer = host.workspaces.native_writer_reservations.get(input.workspaceId)
                if (record["snapshotId"] != input.snapshotId or record["hasWindow"] or record["unsaved"] is True
                        or host.workspaces.chart_window_streams.get(input.workspaceId)
                        or (writer is not None and not writer.revoked.is_set())):
                    raise ContractError("conflict", "Workspace is not available for native presentation")
                if owner is not None and (owner.revoked.is_set()
                        or host.workspaces.native_window_owners.get(input.workspaceId) is not owner):
                    raise ContractError("conflict", "Native owner generation revoked")

            async with host.workspaces.lock:
                saved = await host.workspaces.load(input.snapshotId)
                verify()
                if saved["workspaceId"] != input.workspaceId or saved["revision"] != input.revision:
                    raise ContractError("conflict", "Snapshot changed")
                if "chart" not in {p["kind"].removeprefix("module:") for p in saved["workspace"]["panels"]}:
                    raise ContractError("unsupported", "Native owner currently supports Chart workspaces")
                previous = host.workspaces.native_window_owners.get(input.workspaceId)
                if previous is not None and not previous.revoked.is_set():
                    raise ContractError("conflict", "Another native window presents this workspace")
                if any(p.session == session and not p.revoked.is_set() for p in host.workspaces.native_window_owners.values()):
                    raise ContractError("conflict", "This native window already presents a workspace")
                owner = NativeWindowOwner(input.workspaceId, session, input.snapshotId, input.revision)
                host.workspaces.native_window_owners[input.workspaceId] = owner
                await socket.send_json({"generation": owner.generation, "writeAuthorized": False})
            while True:
                # Lease timeout is bounded even for a suspended/dead process; each
                # operation must carry its actual epoch and monotonically increasing sequence.
                reading = asyncio.create_task(socket.receive_json())
                revoked = asyncio.create_task(owner.revoked.wait())
                try:
                    done, _ = await asyncio.wait((reading, revoked), timeout=8, return_when=asyncio.FIRST_COMPLETED)
                    if revoked in done or reading not in done:
                        return
                    operation = reading.result()
                finally:
                    for task in (reading, revoked):
                        task.cancel()
                    await asyncio.gather(reading, revoked, return_exceptions=True)
                if (not isinstance(operation, dict) or set(operation) != {"op", "generation", "sequence"}
                        or operation["op"] != "check" or operation["generation"] != owner.generation
                        or type(operation["sequence"]) is not int or operation["sequence"] != owner.sequence + 1):
                    raise ContractError("permission_denied", "Invalid or replayed native owner operation")
                async with host.workspaces.lock:
                    saved = await host.workspaces.load(input.snapshotId)
                    verify()
                    if saved["workspaceId"] != input.workspaceId or saved["revision"] != input.revision:
                        raise ContractError("conflict", "Snapshot changed")
                    owner.sequence = operation["sequence"]
                    # Only scope/liveness is acknowledged, no panel routing/write.
                    await socket.send_json({"generation": owner.generation, "sequence": owner.sequence,
                                            "writeAuthorized": False})
        except (ContractError, ValueError, TimeoutError, WebSocketDisconnect, RuntimeError):
            pass
        finally:
            if owner is not None:
                host.workspaces.release_native_window_owner(owner)
            with contextlib.suppress(RuntimeError, WebSocketDisconnect):
                await socket.close(code=1012)

    @app.websocket("/ws/native-chart-module")
    async def native_chart_module(socket: WebSocket):
        """Independent module generation, real worker stream, read-only operations.
        Presentation ownership alone cannot execute any module action.
        """
        import websockets
        from websockets.exceptions import ConnectionClosed, InvalidHandshake
        sessions = socket.headers.getlist("x-talyx-session")
        session = sessions[0] if len(sessions)==1 else None
        bridge = host.sessions.get(session)
        if bridge is None:
            await socket.close(code=4403)
            return
        await socket.accept()
        module_owner = None
        upstream = None
        tasks = []
        try:
            async with asyncio.timeout(3):
                input = NativeChartModuleInput.model_validate(await socket.receive_json())
            presentation = host.workspaces.native_window_owners.get(input.workspaceId)
            process = host.supervisor.processes.get("chart")
            item = host.catalog.modules.get("chart")
            endpoint = process.endpoint if process else None
            routes = dict((process.ready_info or {}).get("routes") or {}) if process else {}

            def verify():
                if (presentation is None or presentation.session != session or presentation.generation != input.ownerGeneration
                        or presentation.snapshot_id != input.snapshotId or presentation.revision != input.revision
                        or presentation.revoked.is_set()
                        or host.workspaces.native_window_owners.get(input.workspaceId) is not presentation
                        or host.sessions.get(session) is not bridge or session in host.shell_sessions
                        or host.workspaces.session_workspace(session) is not None):
                    raise ContractError("permission_denied", "Live native presentation required")
                if (host.boot_id != input.bootId or host.supervisor.processes.get("chart") is not process
                        or not process or process.state != "ready" or process.endpoint is not endpoint
                        or not endpoint or endpoint.pid != input.pid or not item
                        or host.catalog.modules.get("chart") is not item or item.source != "official"
                        or not item.enabled or item.digest != input.digest or not routes
                        or (process.ready_info or {}).get("routes") != routes):
                    raise ContractError("unavailable", "Chart worker identity changed")
                record = host.workspaces.open_record(input.workspaceId)
                writer = host.workspaces.native_writer_reservations.get(input.workspaceId)
                observer = host.workspaces.native_chart_previews.get(input.workspaceId)
                if (record["snapshotId"] != input.snapshotId or record["hasWindow"] or record["unsaved"] is True
                        or host.workspaces.chart_window_streams.get(input.workspaceId)
                        or (writer is not None and not writer.revoked.is_set())
                        or (observer is not None and not observer.revoked.is_set())):
                    raise ContractError("conflict", "Ordinary Chart or another native reservation is active")
                if module_owner is not None and (module_owner.revoked.is_set()
                        or host.workspaces.native_chart_module_owners.get(input.workspaceId) is not module_owner):
                    raise ContractError("conflict", "Module generation revoked")

            async def verify_snapshot():
                saved = await host.workspaces.load(input.snapshotId)
                verify()
                if saved["workspaceId"] != input.workspaceId or saved["revision"] != input.revision:
                    raise ContractError("conflict", "Snapshot changed")
                manifest=chart_manifest(saved["workspace"])
                if {"chartId":input.chartId,"revision":input.chartRevision} not in manifest:
                    raise ContractError("conflict", "Chart is not captured in this exact snapshot")

            async with host.workspaces.lock:
                await verify_snapshot()
                owners=host.workspaces.native_chart_module_owners
                previous=owners.get(input.workspaceId)
                if previous is not None and not previous.revoked.is_set():
                    raise ContractError("conflict", "Native Chart module already owned")
                module_owner=NativeChartModuleOwner(input.workspaceId,session,presentation,input.chartId)
                owners[input.workspaceId]=module_owner
            # Do not hold the snapshot lock across provider startup. A real
            # presentation heartbeat/ordinary operation must still be serviced.
            async with asyncio.timeout(12):
                upstream=await websockets.connect(
                    f"ws://127.0.0.1:{routes['port']}/streams/native-chart-module",
                    additional_headers={"x-talyx-route-secret":routes["secret"],"x-talyx-module":"chart",
                                        "x-talyx-workspace":input.workspaceId},proxy=None,close_timeout=1)
                await upstream.send(orjson.dumps({"ownerGeneration":input.ownerGeneration,"chartId":input.chartId,
                                                "chartRevision":input.chartRevision}).decode())
                receipt=orjson.loads(await upstream.recv())
            generation=receipt.get("generation") if isinstance(receipt,dict) else None
            if (not isinstance(generation,str) or not re.fullmatch(r"[a-f0-9]{32}",generation)
                    or receipt!={"generation":generation,"ownerGeneration":input.ownerGeneration,
                                 "chartId":input.chartId,"chartRevision":input.chartRevision,
                                 "streamReady":True,"writeAuthorized":False}):
                raise ContractError("conflict", "Worker module stream not verified")
            fence=NativeOperationFence(generation,input.chartRevision)
            async with host.workspaces.lock:
                await verify_snapshot()
                await socket.send_json(receipt)
            revoked=asyncio.create_task(module_owner.revoked.wait())
            window_revoked=asyncio.create_task(presentation.revoked.wait())
            worker_closed=asyncio.create_task(upstream.wait_closed())
            tasks.extend([revoked,window_revoked,worker_closed])
            while True:
                reading=asyncio.create_task(socket.receive_json())
                tasks.append(reading)
                done,_=await asyncio.wait((reading,revoked,window_revoked,worker_closed),timeout=30,
                                          return_when=asyncio.FIRST_COMPLETED)
                if reading not in done or any(t in done for t in (revoked,window_revoked,worker_closed)):
                    return
                operation=NativeModuleOperation.model_validate(reading.result())
                tasks.remove(reading)
                async with host.workspaces.lock:
                    await verify_snapshot()
                    expected=fence.apply(operation)
                    async with asyncio.timeout(3):
                        await upstream.send(orjson.dumps(operation.model_dump(exclude_none=True)).decode())
                        actual=orjson.loads(await upstream.recv())
                    # Even a read is a specific action, never a generic RPC or
                    # assertion of future write permission.
                    if operation.op=="commit":
                        data=actual.get("data") if isinstance(actual,dict) else None
                        if (not isinstance(data,dict) or data.get("chartId")!=input.chartId
                                or data.get("revision")!=input.chartRevision
                                or not isinstance(data.get("document"),dict)
                                or data["document"].get("id")!=input.chartId):
                            raise ContractError("conflict", "Worker read receipt changed scope")
                        expected["data"]=data
                    if actual!=expected:
                        raise ContractError("conflict", "Worker operation fence mismatch")
                    await verify_snapshot()
                    await socket.send_json(actual)
        except (ContractError,ValueError,TimeoutError,WebSocketDisconnect,RuntimeError,ConnectionClosed,InvalidHandshake,OSError):
            pass
        finally:
            for task in tasks:
                if not task.done():task.cancel()
            await asyncio.gather(*tasks,return_exceptions=True)
            if module_owner is not None:
                module_owner.revoked.set()
                if host.workspaces.native_chart_module_owners.get(module_owner.workspace_id) is module_owner:
                    del host.workspaces.native_chart_module_owners[module_owner.workspace_id]
            if upstream is not None:
                await upstream.close()
            with contextlib.suppress(RuntimeError,WebSocketDisconnect):
                await socket.close(code=1012)

    @app.websocket("/ws/native-writer-reservation")
    async def native_writer_reservation(socket: WebSocket):
        """Two live connections own separate Host and Chart candidate reservations.
        No transaction or mutation is authorized. Ordinary work wins by revoking.
        """
        import websockets
        from websockets.exceptions import ConnectionClosed, InvalidHandshake
        sessions = socket.headers.getlist("x-talyx-session")
        session = sessions[0] if len(sessions) == 1 else None
        window = host.sessions.get(session)
        if window is None:
            await socket.close(code=4403)
            return
        await socket.accept()
        reservation = None
        tasks = []
        upstream = None
        try:
            async with asyncio.timeout(3):
                input = NativeSaveCheck.model_validate(await socket.receive_json())
            process = host.supervisor.processes.get("chart")
            item = host.catalog.modules.get("chart")
            endpoint = process.endpoint if process else None
            routes = dict((process.ready_info or {}).get("routes") or {}) if process else {}

            def verify():
                if (host.sessions.get(session) is not window or session in host.shell_sessions
                        or host.workspaces.session_workspace(session) is not None):
                    raise ContractError("permission_denied", "Independent bridge required")
                if (host.boot_id != input.bootId or host.supervisor.processes.get("chart") is not process
                        or not process or process.state != "ready" or process.endpoint is not endpoint
                        or not endpoint or endpoint.pid != input.pid or not item
                        or host.catalog.modules.get("chart") is not item or item.source != "official"
                        or not item.enabled or item.digest != input.digest or not routes
                        or (process.ready_info or {}).get("routes") != routes):
                    raise ContractError("unavailable", "Official Chart generation changed")
                record = host.workspaces.open_record(input.workspaceId)
                observer = host.workspaces.native_chart_previews.get(input.workspaceId)
                if (record["snapshotId"] != input.snapshotId or record["hasWindow"] or record["unsaved"] is True
                        or host.workspaces.chart_window_streams.get(input.workspaceId)
                        or (observer is not None and not observer.revoked.is_set())):
                    raise ContractError("conflict", "Workspace is not idle")
                if reservation is not None and reservation.revoked.is_set():
                    raise ContractError("conflict", "Reservation revoked")

            async with host.workspaces.lock:
                saved = await host.workspaces.load(input.snapshotId)
                verify()
                if saved["workspaceId"] != input.workspaceId or saved["revision"] != input.revision:
                    raise ContractError("conflict", "Snapshot changed")
                charts = chart_manifest(saved["workspace"])
                owner = host.workspaces.native_window_owners.get(input.workspaceId)
                if owner is not None and not owner.revoked.is_set():
                    raise ContractError("conflict", "A native window is presenting this workspace")
                candidates = host.workspaces.native_writer_reservations
                previous = candidates.get(input.workspaceId)
                if previous is not None and not previous.revoked.is_set():
                    raise ContractError("conflict", "Native writer already reserved")
                reservation = NativeWriterReservation(input.workspaceId, session)
                candidates[input.workspaceId] = reservation
                async with asyncio.timeout(3):
                    upstream = await websockets.connect(
                        f"ws://127.0.0.1:{routes['port']}/streams/native-writer-reservation",
                        additional_headers={"x-talyx-route-secret": routes["secret"], "x-talyx-module": "chart",
                                            "x-talyx-workspace": input.workspaceId},
                        proxy=None, close_timeout=1)
                    await upstream.send(orjson.dumps({"charts": charts}).decode())
                    if orjson.loads(await upstream.recv()) != {"reserved": True, "writeAuthorized": False}:
                        raise ContractError("conflict", "Chart worker refused reservation")
                verify()
                await socket.send_json({"reserved": True, "writeAuthorized": False})
            async def still_valid():
                while not reservation.revoked.is_set():
                    await asyncio.sleep(.5)
                    try:
                        verify()
                    except ContractError:
                        return
            tasks = [asyncio.create_task(reservation.revoked.wait()), asyncio.create_task(still_valid()),
                     asyncio.create_task(socket.receive()), asyncio.create_task(upstream.recv())]
            await asyncio.wait(tasks, return_when=asyncio.FIRST_COMPLETED)
        except (ContractError, ValueError, TimeoutError, WebSocketDisconnect, ConnectionClosed, InvalidHandshake, OSError):
            pass
        finally:
            for task in tasks:
                task.cancel()
            await asyncio.gather(*tasks, return_exceptions=True)
            if reservation is not None:
                reservation.revoked.set()
                if host.workspaces.native_writer_reservations.get(reservation.workspace_id) is reservation:
                    del host.workspaces.native_writer_reservations[reservation.workspace_id]
            if upstream is not None:
                await upstream.close()
            with contextlib.suppress(RuntimeError, WebSocketDisconnect):
                await socket.close(code=1012)

    @app.websocket("/ws/bridge")
    async def bridge(socket: WebSocket):
        origins = socket.headers.getlist("origin")
        desktop = host.config.desktop_token
        token_matched_desktop_token = bool(
            desktop and secrets.compare_digest(
                socket.headers.get("authorization", "").encode(),
                f"Bearer {desktop}".encode(),
            )
        )
        is_desktop_host = bool(token_matched_desktop_token and not origins)
        origin_allowed = len(origins) == 1 and origins[0] in allowed_origins
        if not origin_allowed and not is_desktop_host:
            await socket.close(code=4403)
            return
        await socket.accept()
        session = "s_" + secrets.token_hex(8)
        window = WindowEndpoint(host, socket, session)
        if host.router.native_registry is not None:
            from kernel.native_registry import RegistryUnavailable
            try:host.router.native_registry.register(window)
            except RegistryUnavailable:
                await socket.close(code=1013)
                return
        host.sessions[session] = window
        writer = asyncio.create_task(window.pump())
        window.deliver({"t": "welcome", "session": session, "host": host.instance, "bootId": host.boot_id})
        try:
            while True:
                message = await socket.receive()
                if message["type"] == "websocket.disconnect":
                    break
                data = message.get("bytes") or message.get("text", "").encode()
                if len(data) > WINDOW_FRAME_LIMIT:
                    # Reject oversized frame as a per-call error without dropping the entire window bridge.
                    head, _, _ = data[:65536].partition(b"\n")
                    try:
                        envelope = orjson.loads(head)
                    except ValueError:
                        envelope = {}
                    if isinstance(envelope, dict) and envelope.get("t") in ("call", "sub"):
                        window.deliver({
                            "t": "error",
                            "id": envelope.get("id", envelope.get("sub")),
                            "err": ContractError("too_large", t("A window frame is at most 32 MB")).to_dict(),
                        })
                    continue
                head, _, body = data.partition(b"\n")
                try:
                    envelope = orjson.loads(head)
                except ValueError:
                    continue
                if not isinstance(envelope, dict):
                    continue
                frame_type = envelope.get("t")
                if isinstance(frame_type, str) and frame_type.startswith("desktop_"):
                    host.desktop_channel.handle_frame(window, envelope, is_desktop_host=is_desktop_host)
                    continue
                try:
                    product_guard = getattr(host, "native_product_guard", None)
                    if product_guard is not None:
                        product_guard.frame(window, envelope, body)
                    host.router.receive(window, envelope, body)
                except ContractError as exc:
                    if envelope.get("t") in ("call", "sub"):
                        window.deliver({"t": "error", "id": envelope.get("id", envelope.get("sub")),
                                        "err": exc.to_dict()})
        except (WebSocketDisconnect, RuntimeError):
            pass
        finally:
            if host.router.native_registry is not None:host.router.native_registry.retire(window)
            host.desktop_channel.endpoint_closed(window)
            host.sessions.pop(session, None)
            host.unregister_shell(session)
            host.workspaces.window_closed(session)
            host.router.endpoint_closed(window)
            window.outgoing.put_nowait(None)
            await asyncio.gather(writer, return_exceptions=True)

    async def private_target(module_id: str, request_headers) -> tuple[str, dict]:
        session = request_headers.get("x-talyx-session")
        if session not in host.sessions:
            raise ContractError("permission_denied", t("Private routes belong to an open window"))
        process = host.supervisor.processes.get(module_id)
        if process is not None and process.state == "starting":
            # Like calls (standard 5): a request to a module still starting waits for it, within the same limit.
            try:
                await asyncio.wait_for(process.ready_event.wait(), READY_SECONDS)
            except TimeoutError:
                raise ContractError("unavailable",
                                    t("{module_id} did not finish starting within {READY_SECONDS} s", module_id=module_id, READY_SECONDS=f'{READY_SECONDS:g}')) from None
        product_guard = getattr(host, "native_product_guard", None)
        if product_guard is not None:
            product_guard.private(session, module_id, request_headers)
        routes = (process.ready_info or {}).get("routes") if process is not None and process.state == "ready" else None
        if routes is None:
            raise ContractError("unavailable", t("{module_id} is not running or has no private routes", module_id=module_id))
        headers = {"x-talyx-route-secret": routes["secret"], "x-talyx-module": module_id,
                   "x-talyx-workspace": window_workspace(host, session, request_headers.get("x-talyx-workspace")) or ""}
        return f"127.0.0.1:{routes['port']}", headers

    @app.api_route("/m/{module_id}/{path:path}", methods=["GET", "POST", "PUT", "PATCH", "DELETE"])
    async def private_route(module_id: str, path: str, request: Request):
        try:
            product_guard = getattr(host, "native_product_guard", None)
            if product_guard is not None and product_guard.selected(request.headers.get("x-talyx-session")):
                product_guard.http_scope(request.headers.get("x-talyx-session"), module_id, path, request.method, await request.body())
            address, extra = await private_target(module_id, request.headers)
        except ContractError as exc:
            return failed(exc, 403 if exc.code == "permission_denied" else 503)
        headers = {k: v for k, v in request.headers.items() if k.lower() not in ("host", "content-length")
                   and not k.lower().startswith("x-talyx-")}
        upstream = proxy.build_request(request.method, f"http://{address}/{path}", params=request.query_params.multi_items(),
                                       headers={**headers, **extra}, content=await request.body())
        try:
            response = await proxy.send(upstream, stream=True)
        except httpx.HTTPError:
            return failed(ContractError("unavailable", t("{module_id} is not running or has no private routes",
                                                         module_id=module_id),
                                        execution="unknown", effects="may_have_occurred"), 503)

        async def stream_body():
            try:
                async for chunk in response.aiter_raw():
                    yield chunk
            finally:
                await response.aclose()

        return StreamingResponse(stream_body(), status_code=response.status_code,
                                 headers={k: v for k, v in response.headers.items()
                                          if k.lower() not in ("content-length", "transfer-encoding", "connection")},
                                 background=BackgroundTask(response.aclose))

    @app.websocket("/m/{module_id}/{path:path}")
    async def private_socket(socket: WebSocket, module_id: str, path: str):
        import websockets
        from websockets.exceptions import ConnectionClosed, InvalidHandshake, InvalidStatus

        session = socket.query_params.get(WINDOW_SESSION)
        claimed = socket.query_params.get(WINDOW_WORKSPACE)
        # The writer candidate link is strictly Host-to-worker, never proxied to a user bridge.
        if module_id == "chart" and path.rstrip("/") in {"streams/native-writer-reservation", "streams/native-chart-module", "streams/native-chart-editor-fixture"}:
            await socket.close(code=4403)
            return
        native = module_id == "chart" and path.startswith("streams/native-preview/")
        ordinary_chart = module_id == "chart" and path.startswith("streams/chart/")
        lease = None
        ordinary = None
        workspace_id = None
        native_fields = ("talyx-preview-snapshot", "talyx-preview-revision", "talyx-preview-boot",
                         "talyx-preview-pid", "talyx-preview-digest")
        try:
            try:
                product_guard = getattr(host, "native_product_guard", None)
                if product_guard is not None:
                    product_guard.socket_scope(session, module_id, path)
                address, extra = await private_target(module_id, {
                    "x-talyx-session": session, "x-talyx-workspace": claimed})
                workspace_id = extra["x-talyx-workspace"]
                if native:
                    if (not claimed or not re.fullmatch(r"streams/native-preview/[A-Za-z0-9_-]{1,160}", path)
                            or any(len(socket.query_params.getlist(key)) != 1 for key in
                                   (WINDOW_SESSION, WINDOW_WORKSPACE, *native_fields))):
                        raise ContractError("invalid_input", "Native Chart preview requires exact session and snapshot identity")
                    supplied = {key: socket.query_params[key] for key in native_fields}
                    process = host.supervisor.processes.get("chart")
                    endpoint = process.endpoint if process else None
                    item = host.catalog.modules.get("chart")
                    window = host.sessions.get(session)

                    def module_valid() -> bool:
                        current = host.supervisor.processes.get("chart")
                        current_item = host.catalog.modules.get("chart")
                        routes = (current.ready_info or {}).get("routes") if current is not None else None
                        return bool(
                            window is not None and host.sessions.get(session) is window
                            and host.workspaces.session_workspace(session) is None
                            and session not in host.shell_sessions
                            and host.boot_id == supplied["talyx-preview-boot"]
                            and current is process and current is not None and current.state == "ready"
                            and current.endpoint is endpoint and endpoint is not None
                            and str(endpoint.pid) == supplied["talyx-preview-pid"]
                            and current_item is item and item is not None and item.source == "official"
                            and item.enabled and item.digest == supplied["talyx-preview-digest"]
                            and routes and f"127.0.0.1:{routes['port']}" == address
                            and routes["secret"] == extra["x-talyx-route-secret"]
                        )

                    lease = await host.workspaces.acquire_native_chart_preview(
                        workspace_id, session, supplied["talyx-preview-snapshot"],
                        supplied["talyx-preview-revision"], module_valid, chart_id=path.rsplit("/", 1)[1])
                elif ordinary_chart and workspace_id:
                    # Ordinary Electron/Chart streams retain precedence even while their
                    # window is mounting and has not yet called workspace.shown.
                    ordinary = host.workspaces.begin_chart_window_stream(workspace_id)
            except ContractError:
                await socket.close(code=4403)
                return

            # Only the native observer reserves these additional query parameters.
            reserved = (WINDOW_SESSION, WINDOW_WORKSPACE, *native_fields) if native else (WINDOW_SESSION, WINDOW_WORKSPACE)
            query = urlencode([(k, v) for k, v in socket.query_params.multi_items() if k not in reserved])
            try:
                connect = websockets.connect(f"ws://{address}/{path}" + (f"?{query}" if query else ""),
                                             additional_headers=extra, proxy=None, max_size=None, compression=None,
                                             ping_interval=60, ping_timeout=None)
                if lease is None:
                    upstream = await connect
                else:
                    opening = asyncio.ensure_future(connect)
                    revocation = asyncio.create_task(lease.revoked.wait())
                    try:
                        await asyncio.wait((opening, revocation), return_when=asyncio.FIRST_COMPLETED)
                        if lease.revoked.is_set() or not lease.module_valid():
                            opening.cancel()
                            outcome = (await asyncio.gather(opening, return_exceptions=True))[0]
                            if not isinstance(outcome, BaseException):
                                await outcome.close()
                            await socket.close(code=4403)
                            return
                        upstream = await opening
                    except BaseException:
                        # If cancellation happens between admission and taking
                        # ownership of the upstream, close any successful handshake.
                        opening.cancel()
                        result = (await asyncio.gather(opening, return_exceptions=True))[0]
                        if not isinstance(result, BaseException):
                            await result.close()
                        raise
                    finally:
                        for task in (opening, revocation):
                            if not task.done():
                                task.cancel()
                        await asyncio.gather(opening, revocation, return_exceptions=True)
            except InvalidStatus as exc:
                status = exc.response.status_code
                await socket.accept()
                await socket.close(code=4000 + status if 400 <= status < 1000 else 1011,
                                   reason=f"{module_id} refused the connection (HTTP {status})")
                return
            except (InvalidHandshake, OSError, TimeoutError):
                await socket.accept()
                await socket.close(code=1011, reason=f"{module_id} could not be reached")
                return

            async def down():
                with contextlib.suppress(ConnectionClosed):
                    async for message in upstream:
                        if lease is not None and (lease.revoked.is_set() or not lease.module_valid()):
                            lease.revoke("Native preview lost its Host lease")
                            return
                        await (socket.send_bytes(message) if isinstance(message, bytes) else socket.send_text(message))

            async def up():
                with contextlib.suppress(ConnectionClosed):
                    while True:
                        message = await socket.receive()
                        if message["type"] == "websocket.disconnect":
                            return
                        if lease is not None:
                            # This is a read-only stream; never forward client application messages.
                            lease.revoke("Native preview accepts no application messages")
                            return
                        await upstream.send(message.get("bytes") or message.get("text"))

            async with upstream:
                if lease is not None and (lease.revoked.is_set() or not lease.module_valid()):
                    await socket.close(code=4403)
                    return
                await socket.accept()
                tasks = [asyncio.create_task(down()), asyncio.create_task(up())]
                if lease is not None:
                    tasks.append(asyncio.create_task(lease.revoked.wait()))
                try:
                    done, _ = await asyncio.wait(tasks, return_when=asyncio.FIRST_COMPLETED)
                finally:
                    for task in tasks:
                        task.cancel()
                    await asyncio.gather(*tasks, return_exceptions=True)
            if lease is not None and tasks[0] in done:
                lease.revoke("Native preview upstream ended")
            if lease is not None and lease.revoked.is_set():
                # The Rust client must reauthenticate and re-check its exact workspace and
                # module generation before a fresh subscription. No fall back to live-panel route.
                with contextlib.suppress(RuntimeError, WebSocketDisconnect):
                    await socket.close(code=1012, reason=lease.reason[:120])
            elif tasks[0] in done:
                code = upstream.close_code if upstream.close_code in SENDABLE_CLOSE or 3000 <= (upstream.close_code or 0) < 5000 else 1000
                with contextlib.suppress(RuntimeError, WebSocketDisconnect):
                    await socket.close(code=code, reason=(upstream.close_reason or "").encode()[:120].decode(errors="ignore"))
        finally:
            if lease is not None:
                host.workspaces.release_native_chart_preview(lease)
            if ordinary is not None:
                host.workspaces.end_chart_window_stream(workspace_id, ordinary)

    @app.post("/api/runs/call")
    async def run_call(request: Request):
        """A call from running code: the token says which run (module, workspace, context) it belongs to."""
        token = request.headers.get("authorization", "").removeprefix("Bearer ").strip()
        try:
            caller = host.runs.caller(token)
            value = orjson.loads(await request.body())
            body = await host.internal.call_raw(caller, value["action"], value.get("input", {}))
            return Response(body, media_type="application/json")
        except ContractError as exc:
            return failed(exc, 400 if exc.execution == "not_started" else 500)

    @app.get("/api/modules/{module_id}/files/{digest}/{path:path}")
    async def module_file(module_id: str, digest: str, path: str):
        # Only expose declared frontend assets, preview bitmaps and locale dictionaries, never backend source or private data.
        item = host.catalog.modules.get(module_id)
        if item is None:
            return failed(ContractError("not_found", t("No module {module_id} is installed", module_id=module_id)), 404)
        root = item.directory.resolve()
        rel_path = Path(path)
        if rel_path.is_absolute() or "\\" in path or ".." in rel_path.parts:
            return failed(ContractError("not_found", t("{module_id} has no file {path}", module_id=module_id, path=path)), 404)
        cur = item.directory
        for part in rel_path.parts:
            cur = cur / part
            is_junction = getattr(cur, "is_junction", None)
            if cur.is_symlink() or (is_junction and is_junction()):
                return failed(ContractError("permission_denied", t("Private path must stay inside the module")), 403)
        target = cur.resolve()
        if not target.is_relative_to(root) or not target.is_file():
            return failed(ContractError("not_found", t("{module_id} has no file {path}", module_id=module_id, path=path)), 404)
        allowed_locales = {(item.directory / loc).resolve() for loc in item.manifest.get("locales", {}).values()}
        allowed_previews: set[Path] = set()
        for preview_key in PREVIEW_FIELDS:
            rel_preview = item.manifest.get(preview_key)
            if not isinstance(rel_preview, str) or not rel_preview:
                continue
            resolved_preview = validate_preview_file(item.directory, rel_preview, preview_key, module_id, warn=False)
            if resolved_preview is not None:
                allowed_previews.add(resolved_preview)
        frontend_entry = item.manifest.get("entries", {}).get("frontend")
        frontend_root = (item.directory / frontend_entry).resolve().parent if frontend_entry else None
        in_frontend = (
            frontend_root is not None
            and target.is_relative_to(frontend_root)
            and target.suffix.lower() in _MODULE_ASSET_SUFFIXES
            and "backend" not in target.relative_to(root).parts
        )
        if target not in allowed_locales and target not in allowed_previews and not in_frontend:
            return failed(ContractError("permission_denied", t("Private path must stay inside the module")), 403)
        return FileResponse(target, headers=_CACHE_NO_CACHE)

    @app.get("/api/platform/files/{path:path}")
    async def platform_file(path: str):
        if path not in PLATFORM_LOCALES.values():
            return failed(ContractError("not_found", t("The platform has no file {path}", path=path)), 404)
        return FileResponse(PLATFORM_DIRECTORY / path, headers=_CACHE_NO_CACHE)

    @app.get("/api/platform/community/preview/{item_id}/{variant}")
    async def community_preview(item_id: str, variant: str, request: Request, v: str | None = None):
        try:
            path, media_type, sha256, release = await host.community.acquire_preview(item_id, variant)
        except ContractError as exc:
            status = 404 if exc.code == "not_found" else 400 if exc.code == "invalid_input" else 502
            return failed(exc, status)
        etag = f'"{sha256}"'
        cache_control = (
            _CACHE_IMMUTABLE["Cache-Control"]
            if v and v == sha256[:12]
            else _CACHE_NO_CACHE["Cache-Control"]
        )
        headers = {"ETag": etag, "Cache-Control": cache_control}
        if_none_match = request.headers.get("if-none-match")
        if if_none_match and if_none_match.strip() in (etag, f"W/{etag}", "*"):
            release()
            return Response(status_code=304, headers=headers)
        return FileResponse(
            path,
            media_type=media_type,
            headers=headers,
            background=BackgroundTask(release),
        )

    app.router.routes.append(StarletteRoute("/mcp", host.mcp, methods=["GET", "POST", "DELETE"]))
    app.router.routes.append(StarletteRoute("/mcp/workspaces/{workspace_id}", host.mcp, methods=["GET", "POST",
                                                                                             "DELETE"]))

    if host.config.web_dist is not None:
        web_dist = host.config.web_dist.resolve()
        index_html = web_dist / "index.html"
        if index_html.is_file():
            @app.api_route("/{path:path}", methods=["GET", "HEAD"])
            async def static_ui(path: str):
                first = path.split("/", 1)[0]
                if first in ("api", "ws", "m", "mcp", "hooks"):
                    return failed(ContractError("not_found", t("The platform has no file {path}", path=path)), 404)
                if path:
                    candidate = (web_dist / path).resolve()
                    if candidate.is_relative_to(web_dist) and candidate.is_file():
                        rel = candidate.relative_to(web_dist).as_posix()
                        return FileResponse(candidate, headers=_static_cache_headers(rel))
                    if _is_static_asset_path(path):
                        response = failed(ContractError("not_found", t("The platform has no file {path}", path=path)), 404)
                        response.headers["Cache-Control"] = "no-store"
                        return response
                return FileResponse(index_html, headers=_CACHE_NO_STORE)

    return app


class HostServer(uvicorn.Server):
    def __init__(self, app: ASGIApp, port: int, ui_url: str):
        wire.patch_windows_proactor_connection_lost()
        wire.patch_uvicorn_ws_shutdown()
        self.requests = HostRequests(app)
        self.ui_url = ui_url
        super().__init__(uvicorn.Config(self.requests, **server_options(port)))

    async def main_loop(self) -> None:
        # Uvicorn enters this loop only after lifespan startup and a successful listen.
        print(f"TALYX UI: {self.ui_url}", flush=True)
        await super().main_loop()

    async def shutdown(self, sockets=None) -> None:
        self.requests.stop()
        await super().shutdown(sockets)


def run(host: Host, port: int, *, stop_on_stdin_close: bool = False) -> None:
    """Serve until interrupted; supports clean in-process Host reboot after configuration migration."""
    active_host = host
    active_server: HostServer | None = None
    stdin_closed = False

    if stop_on_stdin_close:
        dup_fd: int | None = None
        try:
            dup_fd = os.dup(0)
            os.set_inheritable(dup_fd, False)
            devnull = os.open(os.devnull, os.O_RDONLY)
            try:
                os.dup2(devnull, 0)
            finally:
                os.close(devnull)
        except OSError as exc:
            log.warning("Cannot isolate desktop stdin (fd 0 unavailable: %s); skipping stdin watcher", exc)
            if dup_fd is not None:
                with contextlib.suppress(OSError):
                    os.close(dup_fd)
                dup_fd = None
        if dup_fd is not None:
            def watch(fd: int = dup_fd) -> None:
                nonlocal stdin_closed
                try:
                    while True:
                        try:
                            chunk = os.read(fd, 65536)
                        except OSError:
                            break
                        if not chunk:
                            break
                finally:
                    with contextlib.suppress(OSError):
                        os.close(fd)
                    stdin_closed = True
                    srv = active_server
                    if srv is not None:
                        srv.should_exit = True
            threading.Thread(target=watch, name="desktop-stdin", daemon=True).start()

    while True:
        active_host.config.port = port
        server = HostServer(create_app(active_host), port, active_host.config.ui_url)
        active_server = server
        active_host._restart_trigger = lambda srv=server: setattr(srv, "should_exit", True)
        if stdin_closed:
            server.should_exit = True
        server.run()
        if stdin_closed or not active_host._restart_requested:
            break
        log.info("Restarting Host cleanly after configuration migration...")
        active_host = Host(active_host.config)


def server_options(port: int) -> dict:
    """Loopback only. No per-message compression: deflating a page of bars costs more than sending it.
    Keep periodic pings for real dead-socket detection, without a short pong timeout that drops sleeping tabs."""
    return {"host": "127.0.0.1", "port": port, "log_level": "warning", "ws": "websockets-sansio",
            "ws_per_message_deflate": False, "ws_ping_interval": 60.0, "ws_ping_timeout": None,
            "timeout_graceful_shutdown": 5}


__all__ = ["create_app", "run", "wire", "Path"]
