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
        self.indicator_attempts=0
        self.indicator_id=None
        self.discard_on_reopen=None
        self.reopen_wait_old=False

    def _module(self,module):
        item=self.host.catalog.modules.get(module)
        process=self.host.supervisor.processes.get(module)
        if (item is None or item.source!="official" or not item.enabled or not process
            or process.state!="ready" or not process.endpoint or not process.process):
            raise invalid("Original native product module not ready")
        return process,process.endpoint,process.endpoint.pid,item.digest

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

    def note_reference(self,cap):
        # Bounded selected-fixture admission evidence only; no response,
        # request body, credentials, session IDs, or log text is retained.
        target=self.profile/"native-product-reference-admissions.json"
        value=json.loads(target.read_text()) if target.exists() else []
        if len(value)>=128:return
        value.append(cap);target.write_text(json.dumps(value))

    def frame(self,window,envelope,body):
        if not self.selected(window.session):return
        if self.save is not None and (self.save.active is not None or self.save.finishing):raise invalid("Native product save is settling")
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
            if cap in ("platform.tasks.get","platform.tasks.cancel"):
                return
            # Actual mounted native appearance settings, not generic
            # settings writes or property injection. Original platform
            # authorization, declarations and observer stream still execute.
            if cap=="platform.settings.changes" and kind=="sub" and json.loads(body)=={}:return
            if cap in ("platform.settings.read","platform.settings.write","platform.settings.reset") and kind=="call":
                try:value=json.loads(body)
                except (TypeError,ValueError) as exc:raise invalid("Invalid native appearance setting") from exc
                if (not isinstance(value,dict) or value.get("module")!="platform"
                    or value.get("workspaceId") not in ("global",ws)):
                    raise invalid("Foreign original native appearance scope")
                if (cap=="platform.settings.read" and set(value)=={"module","workspaceId","keys"}
                    and value["keys"]==["themePreset"]):return
                if (cap=="platform.settings.write" and set(value)=={"module","workspaceId","values"}
                    and value["values"] in ({"themePreset":"dark"},{"themePreset":"light"})):return
                if (cap=="platform.settings.reset" and value=={"module":"platform","workspaceId":ws,"keys":["themePreset"]}):return
                raise invalid("Only exact reviewed appearance setting is selected")
            # Explicit typed Developer reference/log action handoffs only.
            # The original user-window caller, platform route and its
            # original schema/redaction/permission checks still execute.
            self._verify_module("developer")
            if kind!="call":raise invalid("Developer reference handoff must be an original call")
            try:value=json.loads(body)
            except (TypeError,ValueError) as exc:raise invalid("Invalid Developer read handoff") from exc
            if not isinstance(value,dict):raise invalid("Invalid Developer read handoff")
            if cap=="platform.modules.definitions" and value=={}:self.note_reference(cap);return
            if cap=="platform.ai.catalog" and set(value)=={"cursor"} and type(value["cursor"]) is int and 0<=value["cursor"]<=1048576:self.note_reference(cap);return
            if (cap=="platform.ai.guide" and set(value)=={"module","topic","cursor"}
                and value["module"] in (*MODULES,"platform") and type(value["cursor"]) is int and 0<=value["cursor"]<=1048576
                and (value["topic"] is None or isinstance(value["topic"],str) and len(value["topic"])<=160)):
                (self.profile/"native-product-reference-guide.json").write_text(json.dumps({"module":value["module"],"topic":value["topic"]}))
                self.note_reference(cap);return
            if cap=="platform.modules.logs" and set(value)=={"id","tail","maxChars"} and value["id"] in MODULES and value["tail"]==300 and value["maxChars"]==12000:
                self._verify_module(value["id"]);self.note_reference(cap);return
            raise invalid("Unsupported platform action in native product fixture")
        self._verify_module(module)
        # Original Chart/Market are compatible read-only in this gate.
        if module=="market" and cap not in ("market.read_source","market.read_watchlist"):
            raise invalid("Original Market compatibility is read-only")
        if module=="chart" and cap not in ("chart.read_chart",):
            raise invalid("Original Chart compatibility is read-only")
        if module=="developer" and cap=="developer.help":self.note_reference(cap)
        if module=="developer" and cap=="developer.documents.read_source":
            value=json.loads(body);source=value.get("source") if isinstance(value,dict) else None
            if not isinstance(source,dict):raise invalid("Exact Developer source required")
            if source.get("kind")=="file":
                raw=source.get("uri")
                parsed=urlparse(raw) if isinstance(raw,str) else None
                if (parsed is None or parsed.scheme!="file" or parsed.netloc not in ("","localhost")
                    or not Path(unquote(parsed.path)).resolve().is_relative_to(self.profile/"fixture-project")):
                    raise invalid("Only owned synthetic Developer file source")
            elif (source.get("kind")!="contribution" or source.get("providerId")!="developer:talyx-sdk"
                or source.get("sourceKey") not in ("guide","declare","process","typescript","manifest","platform")):
                raise invalid("Only exact original SDK reference source is selected")
            self.note_reference("developer.documents.read_source")
        if module=="developer" and cap=="developer.projects.open":
            value=json.loads(body)
            directory=value.get("directory")
            if not isinstance(directory,str) or Path(directory).resolve()!=self.profile/"fixture-project":
                raise invalid("Only the owned synthetic Developer project can open")

    def private(self,session,module,headers):
        if not self.selected(session):return
        if self.save is not None and (self.save.active is not None or self.save.finishing or self.save.pending_post is not None and module!="developer"):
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
            # Genuine original catalog and narrowly reviewed built-in SMA
            # operations against the one owned synthetic chart. Original
            # proxy/session/revision/document schema remains authoritative.
            from host.native_dirty_save import read_rows
            import math,re
            try:
                value=json.loads(body)
                idle=self.save.active is None and self.save.pending_post is None
                if method=="POST" and path=="indicators/catalog" and value=={} and idle:
                    return
                command,=value["commands"]
                row,=read_rows(self.profile/"host-data",self.scope["workspace"])
                exact=(method=="POST" and path=="charts/commit" and idle
                       and set(value)=={"chartId","baseRevision","commands","syncChartIds"}
                       and value["chartId"]==row[0]==self.chart_id and type(value["baseRevision"]) is int
                       and value["baseRevision"]==row[2] and value["syncChartIds"]==[])
                if not exact:raise ValueError("Foreign Chart commit")
                doc=json.loads(row[3]);indicators=doc["indicators"]
                # Original Chart creation includes its canonical built-in volume
                # record even though volume has zero separate Pine outputs.
                volume={"id":"volume","definition":{"source":"builtin","id":"volume"},
                        "params":{},"paneId":"price","visible":True,"name":None,"styles":{}}
                if command.get("type")=="indicator.add":
                    record=command["value"];identifier=record["id"]
                    valid=(self.indicator_attempts==0 and indicators==[volume] and isinstance(identifier,str)
                           and re.fullmatch(r"ind-[0-9a-f]+-[0-9a-f]+-[0-9a-f]+",identifier)
                           and command=={"type":"indicator.add","value":{"id":identifier,"definition":{"source":"builtin","id":"sma"},
                               "params":{"period":20},"paneId":"price","visible":True,"name":None,"styles":{}}})
                    if not valid:raise ValueError("Only initial reviewed synthetic SMA is selected")
                    self.indicator_attempts=1;self.indicator_id=identifier
                    return
                if command.get("type")=="indicator.update":
                    patch=command["patch"];period=patch["params"]["period"]
                    peer,record=indicators
                    valid=(self.indicator_attempts==1 and peer==volume and self.indicator_id==record["id"]==command["id"]
                           and record["definition"]=={"source":"builtin","id":"sma"} and type(period) is int and 1<=period<=120
                           and command=={"type":"indicator.update","id":self.indicator_id,"patch":{"params":{"period":period}}})
                    if not valid:raise ValueError("Only exact reviewed selected SMA period update")
                    self.indicator_attempts=2
                    return
                points=command["patch"]["points"];point,=points
                valid=(not self.edit_attempted and self.indicator_attempts==0
                       and row[2]==row[4] and row[3]==row[5]
                       and command=={"type":"drawing.update","id":"native-product-anchor","patch":{"points":points}}
                       and set(point)=={"time","price"} and type(point["time"]) is int
                       and type(point["price"]) in (int,float) and math.isfinite(point["price"]))
            except (ValueError,TypeError,KeyError,IndexError,OverflowError):
                valid=False
            if not valid:raise invalid("Exact reviewed disposable Chart anchor/SMA edit required")
            self.edit_attempted=True
        if self.save is not None and self.save.pending_post is not None:
            if module!="developer" or method!="GET" or unquote(path) not in {f"documents/{id}/text" for id in self.save.pending_post["developer_ids"]}:
                raise invalid("Only captured Developer post-save text reads allowed")
        if module=="agent" and (method!="POST" or path not in ("conversation","settings","bots")):
            raise invalid("Unsupported original Agent private path")
        if module=="developer" and method=="GET" and path=="help":self.note_reference("developer.help")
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
                or self.ended or self.scope is None or session not in self.host.sessions
                or not isinstance(data["ticket"],str) or len(data["ticket"])!=64 or len(self.ticket)!=64
                or not hmac.compare_digest(data["ticket"],self.ticket)):
                raise invalid("Private native product claim refused")
            if data["snapshot"]!=self.scope["snapshot"] or data["revision"]!=self.scope["revision"]:
                raise invalid("Native product snapshot scope mismatch")
            # After verified explicit old-window discard, workspace.closed
            # retires the window inventory before the old WebSocket close
            # reaches the Host. Wait only that exact old session; never
            # admit while an ordinary window owns this workspace.
            previous=self.session
            if previous in self.host.sessions:
                if not self.reopen_wait_old or previous==session:raise invalid("Old native window still owns presentation")
                async with asyncio.timeout(3):
                    while previous in self.host.sessions:
                        if (session not in self.host.sessions or self.host.workspaces.window_of(self.scope["workspace"]) is not None):
                            raise invalid("Original workspace ownership changed before fresh claim")
                        await asyncio.sleep(.05)
            async with self.host.workspaces.lock:
                saved=await self.host.workspaces.load(data["snapshot"]);ws=self.scope["workspace"]
                record=self.host.workspaces.open_record(ws)
                if (self.session in self.host.sessions or session not in self.host.sessions or not self.ticket or not hmac.compare_digest(data["ticket"],self.ticket) or saved["workspaceId"]!=ws
                    or saved["revision"]!=data["revision"] or record["hasWindow"] or record["unsaved"] is True
                    or sorted(p["kind"] for p in saved["workspace"]["panels"])!=sorted("module:"+m for m in MODULES)):
                    raise invalid("Native product exact original idle workspace required")
                if self.discard_on_reopen is not None:
                    raise invalid("Explicit rollback discard must settle in the old authorized window before a fresh claim")
                chart=next(p for p in saved["workspace"]["panels"] if p["kind"]=="module:chart")["state"]["state"]
                charts=chart["layout"]["charts"]
                if (not isinstance(charts,list) or len(charts)!=1 or not isinstance(charts[0],str) or chart["layout"]["active"]!=charts[0]):
                    raise invalid("Exact saved Chart slot required")
                self.chart_id=charts[0]
                self.edit_attempted=False
                self.indicator_attempts=0
                self.indicator_id=None
                self.modules={m:self._module(m) for m in MODULES}
                self.ticket="";self.session=session;self.reopen_wait_old=False
                return {"workspaceId":ws,"snapshotId":data["snapshot"],"revision":data["revision"],
                        "bootId":self.host.boot_id,"modules":{m:{"pid":x[2],"digest":x[3]} for m,x in self.modules.items()}}
        except (ContractError,ValueError,TypeError,KeyError,StopIteration,TimeoutError) as error:
            return JSONResponse({"error":"permission_denied","message":str(error)},status_code=403)

def install(app,host,guard):
    host.native_product_guard=guard
    app.post("/_disposable/native-product-claim")(guard.claim)
    from scripts.native_product_save import ProductSave
    guard.save=ProductSave(guard)
    app.post("/_disposable/native-product-save")(guard.save.route)
    app.post("/_disposable/native-product-finish")(guard.save.finish)
