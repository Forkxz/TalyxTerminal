"""Private disposable actual native-window product admission.

This module is only installed by the explicit synthetic source launcher.
It does not register a simulated Electron window, mint normal desktop
credentials, add public actions or replace original routing/permissions.
The genuine native application itself calls the original workspace.shown
after mounting original shared plugin controllers. Selected original
requests are additionally fenced to that actual window and exact worker.
"""
from __future__ import annotations
import asyncio
import hmac
import json
from pathlib import Path
from urllib.parse import urlparse,unquote

from fastapi import Request
from fastapi.responses import JSONResponse
from talyx_sdk.errors import ContractError

MODULES=("chart","market","quant","agent","developer")

def invalid(message):
    return ContractError("permission_denied",message,execution="not_started")

class ProductGuard:
    def __init__(self,host,profile,ticket):
        self.host=host
        self.profile=profile
        self.ticket=ticket
        self.scope=None
        self.session=None
        self.modules={}
        self.ended=False
        self.chart_id=None
        self.save=None
        self.edit_attempted=False
        self.discard_on_reopen=None

    def _module(self,module):
        item=self.host.catalog.modules.get(module)
        process=self.host.supervisor.processes.get(module)
        if (item is None or item.source!="official" or not item.enabled or not process
            or process.state!="ready" or not process.endpoint or not process.process):
            raise invalid("Original native product module not ready")
        return process,process.endpoint,process.process.pid,item.digest

    async def write_product_snapshot(self,args,caller):
        if self.save is None:raise invalid("Native product save unavailable")
        return await self.save.original_write(args,caller)

    def selected(self,session):
        return self.session is not None and self.session==session
    def _workspace(self,session, *,shown=True):
        if self.ended or not self.selected(session) or session not in self.host.sessions:
            raise invalid("Native product window retired")
        ws=self.scope["workspace"]
        if (self.host.workspaces.open_record(ws)["snapshotId"]!=self.scope["snapshot"]
            or self.host.workspaces._read(self.host.workspaces._snapshot_path(self.scope["snapshot"]))["revision"]!=self.scope["revision"]):
            raise invalid("Native product saved workspace changed")
        if shown and self.host.workspaces.window_of(ws)!=session:
            raise invalid("Another window owns the original workspace")
        return ws
    def _verify_module(self,module):
        if module not in self.modules or self._module(module)!=self.modules[module]:
            raise invalid("Original native product worker generation changed")

    def frame(self,window,envelope,body):
        if not self.selected(window.session):return
        if self.save is not None and self.save.active is not None:raise invalid("Native product save is settling")
        if self.save is not None and self.save.pending_post is not None and envelope.get("t") not in ("cancel","unsub"):
            if envelope.get("t")!="call" or envelope.get("cap") not in ("developer.documents.edit","developer.documents.save"):
                raise invalid("Only captured Developer post-save operations may settle")
            try:value=json.loads(body)
            except (ValueError,TypeError) as exc:raise invalid("Invalid post-save document action") from exc
            if not isinstance(value,dict) or value.get("documentId") not in self.save.pending_post["developer_ids"]:
                raise invalid("Foreign post-save document identity")
        kind=envelope.get("t")
        if kind in ("cancel","unsub"):return  # original exact ownership checks
        if kind not in ("call","sub"):raise invalid("Unsupported native product frame")
        cap=envelope.get("cap")
        if cap=="platform.workspace.windows" and kind=="sub":
            self._workspace(window.session,shown=False)
            return
        if cap=="platform.workspace.shown" and kind=="call":
            ws=self._workspace(window.session,shown=False)
            try:value=json.loads(body)
            except (ValueError,TypeError) as exc:raise invalid("Invalid native product mount") from exc
            if not isinstance(value,dict):raise invalid("Invalid native product mount")
            # Exact actual declared visible five singleton panels, one
            # original mount each. Never fabricate a module instance.
            if (value.get("workspaceId")!=ws or value.get("moduleInstances")!={m:1 for m in MODULES}
                or type(value.get("unsaved")) is not bool or envelope.get("ws")!=ws):
                raise invalid("Native actual mount inventory refused")
            for m in MODULES:self._verify_module(m)
            # Do not allow a new ordinary window to be displaced by a
            # late native shown refresh. The first genuine mount must be idle.
            other=self.host.workspaces.window_of(ws)
            if other is not None and other!=window.session:
                raise invalid("Another window is showing this workspace")
            return
        ws=self._workspace(window.session)
        if envelope.get("ws")!=ws or not isinstance(cap,str):
            raise invalid("Exact native product workspace required")
        module,_,action=cap.partition(".")
        if envelope.get("module") not in (None,module):
            raise invalid("Foreign native product route")
        if module=="platform":
            if cap not in ("platform.tasks.get","platform.tasks.cancel"):
                raise invalid("Unsupported platform action in native product fixture")
            return
        self._verify_module(module)
        # Original Chart/Market are compatible read-only in this gate.
        if module=="market" and cap not in ("market.read_source","market.read_watchlist"):
            raise invalid("Original Market compatibility is read-only")
        if module=="chart" and cap not in ("chart.read_chart",):
            raise invalid("Original Chart compatibility is read-only")
        if module=="developer" and cap=="developer.projects.open":
            value=json.loads(body)
            directory=value.get("directory")
            if not isinstance(directory,str) or Path(directory).resolve()!=self.profile/"fixture-project":
                raise invalid("Only the owned synthetic Developer project can open")

    def private(self,session,module,headers):
        if not self.selected(session):return
        if self.save is not None and (self.save.active is not None or self.save.pending_post is not None and module!="developer"):
            raise invalid("Native product save is settling")
        ws=self._workspace(session)
        if headers.get("x-talyx-workspace")!=ws:
            raise invalid("Exact native product private workspace required")
        self._verify_module(module)
        if module=="market":raise invalid("Market private operations are not selected")

    def http_scope(self,session,module,path,method,body):
        if not self.selected(session):return
        self._workspace(session)
        self._verify_module(module)
        if module=="market":
            raise invalid("Market private HTTP remains read-only compatibility")
        if module=="chart":
            # One existing synthetic anchor edit via the original private
            # route. Original session, workspace, proxy and worker revision
            # checks still execute. Never admit deletion/addition/foreign data.
            from host.native_dirty_save import read_rows
            import math
            try:
                value=json.loads(body);command,=value["commands"]
                points=command["patch"]["points"];point,=points
                rows=read_rows(self.profile/"host-data",self.scope["workspace"])
                row,=rows
                valid=(method=="POST" and path=="charts/commit" and not self.edit_attempted
                       and self.save.active is None and self.save.pending_post is None
                       and set(value)=={"chartId","baseRevision","commands","syncChartIds"}
                       and value["chartId"]==row[0]==self.chart_id and type(value["baseRevision"]) is int
                       and value["baseRevision"]==row[2]==row[4] and row[3]==row[5] and value["syncChartIds"]==[]
                       and command=={"type":"drawing.update","id":"native-product-anchor","patch":{"points":points}}
                       and set(point)=={"time","price"} and type(point["time"]) is int
                       and type(point["price"]) in (int,float) and math.isfinite(point["price"]))
            except (ValueError,TypeError,KeyError,IndexError,OverflowError):
                valid=False
            if not valid:raise invalid("Exact disposable Chart stored anchor edit required")
            self.edit_attempted=True
        if self.save is not None and self.save.pending_post is not None:
            if module!="developer" or method!="GET" or unquote(path) not in {f"documents/{id}/text" for id in self.save.pending_post["developer_ids"]}:
                raise invalid("Only captured Developer post-save text reads allowed")
        if module=="agent" and (method!="POST" or path not in ("conversation","settings","bots")):
            raise invalid("Unsupported original Agent private path")
        if module=="developer" and body:
            # Fixture only: never permit a native source URI to escape the
            # explicitly owned synthetic project. Original project API
            # remains authoritative for documents inside it.
            root=(self.profile/"fixture-project").resolve()
            def check(value):
                if isinstance(value,list):
                    for v in value:check(v)
                elif isinstance(value,dict):
                    for k,v in value.items():
                        if k in ("directory","rootUri","uri") and isinstance(v,str):
                            if v.startswith("file:"):
                                parsed=urlparse(v)
                                if parsed.netloc not in ("","localhost") or not Path(unquote(parsed.path)).resolve().is_relative_to(root):
                                    raise invalid("Only owned synthetic Developer sources")
                            elif k=="directory" and not Path(v).resolve().is_relative_to(root):
                                raise invalid("Only owned synthetic Developer project")
                        check(v)
            try:check(json.loads(body))
            except ValueError as exc:raise invalid("Invalid native Developer request") from exc

    def socket_scope(self,session,module,path):
        if not self.selected(session):return
        self._workspace(session)
        self._verify_module(module)
        if module!="chart" or path!="streams/chart/"+(self.chart_id or ""):
            raise invalid("Only existing Chart read stream is integrated")

    async def claim(self,request: Request):
        try:
            if int(request.headers.get("content-length","0"))>4096:raise invalid("Claim too large")
            raw=bytearray()
            async for chunk in request.stream():
                if len(raw)+len(chunk)>4096:raise invalid("Claim too large")
                raw.extend(chunk)
            data=json.loads(raw)
            sessions=request.headers.getlist("x-talyx-session")
            session=sessions[0] if len(sessions)==1 else None
            if (not isinstance(data,dict) or set(data)!={"ticket","snapshot","revision"}
                or self.ended or self.session in self.host.sessions or self.scope is None or session not in self.host.sessions
                or not isinstance(data["ticket"],str) or len(data["ticket"])!=64 or len(self.ticket)!=64
                or not hmac.compare_digest(data["ticket"],self.ticket)):
                raise invalid("Private native product claim refused")
            if data["snapshot"]!=self.scope["snapshot"] or data["revision"]!=self.scope["revision"]:
                raise invalid("Native product snapshot scope mismatch")
            async with self.host.workspaces.lock:
                saved=await self.host.workspaces.load(data["snapshot"]);ws=self.scope["workspace"]
                record=self.host.workspaces.open_record(ws)
                if (self.session in self.host.sessions or session not in self.host.sessions or saved["workspaceId"]!=ws
                    or saved["revision"]!=data["revision"] or record["hasWindow"] or record["unsaved"] is True
                    or sorted(p["kind"] for p in saved["workspace"]["panels"])!=sorted("module:"+m for m in MODULES)):
                    raise invalid("Native product exact original idle workspace required")
                if self.discard_on_reopen is not None:
                    # The ticket is only delivered at the explicit rollback
                    # terminal and consumed by the new actual native window.
                    # No silent discard at rollback, no stale/newer overwrite.
                    from host.native_dirty_save import read_rows
                    from hashlib import sha256
                    pending=self.discard_on_reopen
                    self.ticket="";self.discard_on_reopen=None
                    caller=self.host.sessions[session].caller({"ws":ws})
                    if (caller!={"origin":"user","module":None,"workspaceId":ws,"session":session}
                        or read_rows(self.profile/"host-data",ws)!=pending["dirty"]
                        or sha256(self.host.workspaces._snapshot_path(saved["snapshotId"]).read_bytes()).hexdigest()!=pending["raw"]):
                        self.ended=True;raise invalid("Dirty rollback preimage changed; no discard")
                    for m in MODULES:self._verify_module(m)
                    # Same original Host close implementation as the original
                    # authorized workspace.close declaration. It marks closing
                    # before its first await; normal show cannot acquire this
                    # workspace during the explicit discard.
                    try:
                        await self.host.close_workspace(ws)
                        async with asyncio.timeout(10):
                            while read_rows(self.profile/"host-data",ws)!=pending["saved"]:
                                await asyncio.sleep(.05)
                        if self.host.workspaces.is_open(ws) or session not in self.host.sessions:
                            raise invalid("Original close/reopen ownership changed")
                        await self.host.open_workspace(caller,{"snapshotId":saved["snapshotId"]},show=False)
                        actual=self.host.workspaces.open_record(ws)
                        if actual["hasWindow"] or actual["snapshotId"]!=saved["snapshotId"] or read_rows(self.profile/"host-data",ws)!=pending["saved"]:
                            raise invalid("Original reopened saved rows or ownership differ")
                    except BaseException:
                        self.ended=True;raise
                chart=next(p for p in saved["workspace"]["panels"] if p["kind"]=="module:chart")["state"]["state"]
                charts=chart["layout"]["charts"]
                if (not isinstance(charts,list) or len(charts)!=1 or not isinstance(charts[0],str) or chart["layout"]["active"]!=charts[0]):
                    raise invalid("Exact saved Chart slot required")
                self.chart_id=charts[0]
                self.edit_attempted=False
                self.modules={m:self._module(m) for m in MODULES}
                self.ticket="";self.session=session
                return {"workspaceId":ws,"snapshotId":data["snapshot"],"revision":data["revision"],
                        "bootId":self.host.boot_id,"modules":{m:{"pid":x[2],"digest":x[3]} for m,x in self.modules.items()}}
        except (ContractError,ValueError,TypeError,KeyError,StopIteration) as error:
            return JSONResponse({"error":"permission_denied","message":str(error)},status_code=403)

def install(app,host,guard):
    host.native_product_guard=guard
    app.post("/_disposable/native-product-claim")(guard.claim)
    from scripts.native_product_save import ProductSave
    guard.save=ProductSave(guard)
    app.post("/_disposable/native-product-save")(guard.save.route)
    app.post("/_disposable/native-product-finish")(guard.save.finish)
