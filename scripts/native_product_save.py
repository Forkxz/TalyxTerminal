"""Actual selected five-domain workspace save via original authenticated actions.

Original snapshot CAS then original Chart / Developer onSaved, with exact
original snapshot compensation on module failure. Not a cross-store atomic
transaction. Chart uses exact current and prior saved row preimages. Developer source flush and immutable checkpoint are real original
operations, and not undone when the outer snapshot rolls back. Other modules
are original capture-only.
"""
from __future__ import annotations
import asyncio,copy,hmac,json,os,re,secrets,hashlib
import httpx
from fastapi import Request
from fastapi.responses import JSONResponse
from host.native_dirty_save import read_rows,revision,digest
from host.native_mixed_save import expected_market
from scripts.native_layout_demo import layout_record
from talyx_sdk.errors import ContractError
from scripts.native_product_demo import invalid,MODULES

MAX_BODY=256*1024

def unknown():
    return ContractError("unknown","Original product save outcome uncertain; inspect snapshot and module state; no retry",execution="unknown",effects="may_have_occurred")

async def body_of(request,max_bytes=MAX_BODY):
    raw=bytearray()
    async for chunk in request.stream():
        if len(raw)+len(chunk)>max_bytes:raise invalid("Native product capture too large")
        raw.extend(chunk)
    value=json.loads(raw)
    if not isinstance(value,dict):raise invalid("Invalid native product capture")
    return value

class ProductSave:
    def __init__(self,guard):
        self.guard=guard;self.host=guard.host
        self.active=None;self.pending_post=None;self.finishing=False;self.used=set()

    def exact(self,session,*,revision_=None):
        g=self.guard
        if not g.selected(session) or g.ended or session not in self.host.sessions:raise invalid("Product save window retired")
        ws=g.scope["workspace"]
        if self.host.workspaces.window_of(ws)!=session:raise invalid("Another original workspace window owns the save")
        if self.host.workspaces.open_record(ws)["snapshotId"]!=g.scope["snapshot"]:raise invalid("Original saved scope changed")
        current=self.host.workspaces._read(self.host.workspaces._snapshot_path(g.scope["snapshot"]))
        if current["revision"]!=(revision_ or g.scope["revision"]) or revision(current)!=current["revision"]:raise invalid("Original saved revision changed")
        for module in MODULES:g._verify_module(module)
        return current

    def compose(self,old,proposal):
        if set(proposal["states"])!=set(MODULES):raise invalid("Exact five module capture required")
        result=layout_record(old,proposal["grid"],allow_unchanged=True)
        selected=proposal["activePanel"]
        if selected not in {p["id"] for p in old["workspace"]["panels"]}:raise invalid("Invalid original active panel")
        result["workspace"]["activePanelId"]=selected
        for panel in result["workspace"]["panels"]:
            m=panel["kind"].removeprefix("module:")
            initial=panel["state"]["state"];captured=proposal["states"][m]
            if not isinstance(initial,dict) or not isinstance(captured,dict):raise invalid("Invalid module capture")
            if m=="chart":
                expected=copy.deepcopy(initial)
                cid=self.guard.chart_id
                newrev=captured.get("revisions",{}).get(cid)
                if type(newrev) is not int or newrev < initial["revisions"][cid]:raise invalid("Invalid shared Chart capture revision")
                expected["revisions"][cid]=newrev
                if captured!=expected:raise invalid("Chart inventory changed")
            if m=="market":expected_market(initial,captured)
            panel["state"]["state"]=copy.deepcopy(captured)
        return result

    def chart_rows(self,ws,chart,old_chart=None):
        cid=self.guard.chart_id;rev=chart["revisions"].get(cid)
        rows=read_rows(self.guard.profile/"host-data",ws)
        saved_rev=(old_chart or chart)["revisions"].get(cid)
        if len(rows)!=1 or rows[0][0]!=cid or rows[0][1]!=ws or rows[0][2]!=rev or rows[0][4]!=saved_rev or (rev==saved_rev and rows[0][3]!=rows[0][5]):
            raise invalid("Original Chart not settled at exact existing saved inventory")
        return rows

    async def chart_post(self,path,payload,session,rev):
        self.exact(session,revision_=rev)
        route=self.guard.modules["chart"][0].ready_info["routes"]
        async with httpx.AsyncClient(trust_env=False,timeout=8.0) as client:
            response=await client.post(f"http://127.0.0.1:{route['port']}{path}",json=payload,headers={
                "x-talyx-route-secret":route["secret"],"x-talyx-module":"chart","x-talyx-workspace":self.guard.scope["workspace"]})
        self.exact(session,revision_=rev)
        if response.status_code>=400:
            if os.environ.get("TALYX_NATIVE_PRODUCT_ROLLBACK_TEST")=="yes" and path=="/charts/save":
                proof=self.guard.profile/"native-product-save-failure.json"
                value=json.loads(proof.read_text())
                value["originalChartHttpStatus"]=response.status_code
                body=response.json();value["originalChartError"]=body.get("error",{}).get("code") if isinstance(body.get("error"),dict) else body.get("error")
                proof.write_text(json.dumps(value))
            raise ContractError("module_save_failed","Original Chart onSaved rejected captured revision")
        return response.json()

    async def original_write(self,args,caller):
        # Only original validated workspace.save declaration after original
        # Router authority checks, with exact selected pending request.
        tx=self.active
        if tx is None or caller!=tx["caller"] or args!=tx["args"] or tx["write_started"]:raise invalid("No exact product save admission")
        tx["write_started"]=True
        session=caller["session"]
        def scoped(old):
            if self.exact(session)!=old or old!=tx["old"] or self.chart_rows(caller["workspaceId"],tx["chart"],tx["old_chart"])!=tx["rows"]:
                raise invalid("Saved or Chart capture stale before original CAS")
            return {"workspace":tx["args"]["workspace"],"summary":tx["args"]["summary"]}
        return await self.host.workspaces.save(args,caller["workspaceId"],scoped_snapshot=scoped)

    async def checkpoint(self,caller,reference,submission,sources):
        # Original CheckpointStore.key is the SHA256 of the stable submission.
        # Verify it against the *actual* selected preparation, never accept a
        # different stored checkpoint merely because it exists.
        if (not isinstance(reference,dict) or set(reference)!={"checkpointId","digest"}
            or reference["checkpointId"]!=hashlib.sha256(submission.encode("utf-8")).hexdigest()):
            raise invalid("Exact original Developer checkpoint submission required")
        found=await self.host.internal.call(caller,"developer.documents.read_checkpoint",{"checkpoint":reference})
        if (found.get("checkpoint")!=reference or not isinstance(found.get("documents"),list)
            or len(found["documents"])!=2 or found.get("nextCursor") is not None):raise invalid("Original Developer checkpoint verification refused")
        from urllib.parse import urlparse,unquote
        from pathlib import Path
        root=(self.guard.profile/"fixture-project").resolve()
        if len(sources)!=2 or sorted(digest(d["source"]) for d in found["documents"])!=sorted(digest(s) for s in sources):
            raise invalid("Original checkpoint sources differ from exact captured workbench")
        for source in sources:
            uri=urlparse(source["uri"])
            if source.get("kind")!="file" or uri.scheme!="file" or uri.netloc not in ("","localhost") or not Path(unquote(uri.path)).resolve().is_relative_to(root):
                raise invalid("Only captured synthetic Developer sources")
        return found

    async def rollback(self,pending,message):
        g=self.guard;old=pending["old"];receipt=pending["receipt"];caller=pending["caller"];session=caller["session"]
        self.exact(session,revision_=receipt["revision"])
        current_rows=read_rows(g.profile/"host-data",old["workspaceId"])
        after_rows=tuple((*r[:4],r[2],r[3]) for r in pending["rows"])
        partial=current_rows==after_rows and current_rows!=pending["rows"]
        if current_rows!=pending["rows"] and not partial:raise unknown()
        restored=await self.host.internal.call(caller,"platform.workspace.rollback_save",{"snapshotId":old["snapshotId"],"revision":receipt["revision"]})
        if restored["revision"]!=old["revision"] or self.host.workspaces._snapshot_path(old["snapshotId"]).read_bytes()!=pending["old_bytes"]:raise unknown()
        g.scope["revision"]=old["revision"];self.exact(session)
        if read_rows(g.profile/"host-data",old["workspaceId"])!=current_rows:raise unknown()
        if partial:
            # Original workspace.saved hooks leave successful module side
            # effects committed. Restore only the exact original Host image,
            # never invent Chart saved-column compensation or clean reopen.
            g.ended=True;g.ticket="";self.pending_post=None
            proof=g.profile/"native-product-late-failure.json"
            if proof.exists() and os.environ.get("TALYX_NATIVE_PRODUCT_LATE_FAILURE_TEST")=="yes":
                value=json.loads(proof.read_text())
                value.update(restoredRevision=old["revision"],restoredRawSha256=hashlib.sha256(pending["old_bytes"]).hexdigest(),
                             chartSavedRevision=current_rows[0][4],chartSavedDocumentSha256=hashlib.sha256(current_rows[0][5].encode()).hexdigest(),
                             disposition="partial_rollback")
                proof.write_text(json.dumps(value))
            return {"status":"partial_rollback","submission":receipt["submission"],"snapshotId":old["snapshotId"],
                    "workspaceId":old["workspaceId"],"revision":old["revision"],"failedRevision":receipt["revision"],
                    "chartSavedRevision":current_rows[0][4],"message":"Original snapshot restored; committed Chart and Developer source effects remain. Inspect before reopening; no retry."}
        if os.environ.get("TALYX_NATIVE_PRODUCT_ROLLBACK_TEST")=="yes":
            proof=g.profile/"native-product-save-failure.json";value=json.loads(proof.read_text())
            value["restoredRevision"]=old["revision"];value["restoredRawSha256"]=hashlib.sha256(pending["old_bytes"]).hexdigest()
            proof.write_text(json.dumps(value))
        dirty=pending["rows"]
        saved=tuple((r[0],r[1],r[4],r[5],r[4],r[5]) for r in dirty)
        g.discard_on_reopen={"dirty":dirty,"saved":saved,"raw":hashlib.sha256(pending["old_bytes"]).hexdigest()} if dirty!=saved else None
        g.ticket=secrets.token_hex(32);self.pending_post=None
        return {"status":"rolled_back","submission":receipt["submission"],"snapshotId":old["snapshotId"],"workspaceId":old["workspaceId"],
                "revision":old["revision"],"failedRevision":receipt["revision"],"message":message,"reopenTicket":g.ticket}

    async def late_developer_failure(self,caller,checkpoint,saved,rows):
        """Explicit synthetic acceptance only. Actual original edit + disk
        conflict and original save refusal after independently confirmed Chart
        saved columns, before any Developer onSaved success can be claimed."""
        g=self.guard
        doc=next(d for d in checkpoint["documents"] if d["source"]["uri"].endswith("/second.txt"))
        path=g.profile/"fixture-project"/"second.txt"
        if path.as_uri()!=doc["source"]["uri"]:raise invalid("Late test source is not exact synthetic document")
        current=path.read_bytes()
        result=await self.host.internal.call(caller,"developer.documents.edit",{
            "documentId":doc["capturedDocumentId"],"expectedVersion":doc["version"],"content":"synthetic late competing buffer\n"})
        changed=result["version"]
        if type(changed) is not int or changed<=doc["version"] or path.read_bytes()!=current:raise unknown()
        # Explicit owned synthetic external writer, exactly the conflicting
        # file only. The original Developer backend detects and rejects CAS.
        path.write_text("synthetic late external file\n",encoding="utf-8")
        response=await self.host.internal.call(caller,"developer.documents.save",{"documentId":doc["capturedDocumentId"],"expectedVersion":changed})
        if response.get("status")!="conflict" or path.read_text()!="synthetic late external file\n":raise unknown()
        current_rows=read_rows(g.profile/"host-data",caller["workspaceId"])
        if current_rows!=rows:raise unknown()
        (g.profile/"native-product-late-failure.json").write_text(json.dumps({
            "chartConfirmedSavedRevision":rows[0][4],"chartConfirmedSavedDocumentSha256":hashlib.sha256(rows[0][5].encode()).hexdigest(),
            "actualReplacementRevision":saved["revision"],"originalDeveloperSaveStatus":response["status"],
            "originalDeveloperEditVersion":changed,"externalFileSha256":hashlib.sha256(path.read_bytes()).hexdigest(),
            "preparedSourceWritesRemain":True,"postSavedCallbackCompleted":False}))
        raise ContractError("module_save_failed","Actual original Developer late conflicting save after confirmed Chart commit; postSaved not completed")

    async def execute(self,session,proposal):
        g=self.guard;old=self.exact(session)
        if self.active is not None or self.pending_post is not None:raise invalid("Another product save is in flight")
        if set(proposal)!={"submission","snapshot","revision","grid","activePanel","states","chartCapture"}:raise invalid("Invalid captured submission")
        op=proposal["submission"]
        if not isinstance(op,str) or not re.fullmatch(r"[A-Za-z0-9_-]{8,160}",op) or op in self.used:raise invalid("Invalid/replayed save submission")
        if proposal["snapshot"]!=old["snapshotId"] or proposal["revision"]!=old["revision"]:raise invalid("Stale native save revision")
        chart=proposal["states"]["chart"];capture=proposal["chartCapture"]
        if set(capture)!={"sequence","digest"} or type(capture["sequence"]) is not int or capture["sequence"]<=0 or capture["digest"]!=digest(chart):raise invalid("Wrong shared Chart capture receipt")
        composed=self.compose(old,proposal)
        caller=self.host.sessions[session].caller({"ws":old["workspaceId"]})
        if caller!={"origin":"user","module":None,"workspaceId":old["workspaceId"],"session":session}:raise invalid("Original user authority mismatch")
        args={"name":old["name"],"snapshotId":old["snapshotId"],"expectedRevision":old["revision"],**composed}
        old_chart=next(p["state"]["state"] for p in old["workspace"]["panels"] if p["kind"]=="module:chart")
        old_bytes=self.host.workspaces._snapshot_path(old["snapshotId"]).read_bytes();rows=self.chart_rows(old["workspaceId"],chart,old_chart)
        after_rows=tuple((*row[:4],row[2],row[3]) for row in rows)
        if len(self.used)>=64:raise invalid("Disposable save submission budget exhausted")
        self.used.add(op)
        tx={"caller":caller,"args":args,"old":old,"rows":rows,"chart":chart,"old_chart":old_chart,"write_started":False}
        self.active=tx;saved=None
        try:
            developer_state=proposal["states"]["developer"]
            developer_checkpoint=await self.checkpoint(caller,developer_state.get("checkpoint"),op,developer_state["sources"])
            developer_ids={d["capturedDocumentId"] for d in developer_checkpoint["documents"]}
            if len(developer_ids)!=2:raise invalid("Original captured Developer inventory mismatch")
            self.exact(session)
            # Original action, original Router authority and original Host CAS.
            saved=await self.host.internal.call(caller,"platform.workspace.save",args)
            current=self.exact(session,revision_=saved["revision"])
            if (current["revision"]==old["revision"] or current["workspace"]!=composed["workspace"]
                or current["summary"]!=composed["summary"] or saved["workspaceId"]!=old["workspaceId"]
                or saved["snapshotId"]!=old["snapshotId"] or saved["name"]!=old["name"] or saved["savedAt"]!=current["savedAt"]):raise unknown()
            adopted=await self.chart_post("/charts/adopt",{"chartIds":[g.chart_id]},session,saved["revision"])
            if (not isinstance(adopted,dict) or set(adopted)!={"charts"} or not isinstance(adopted["charts"],dict)
                or set(adopted["charts"])-{g.chart_id} or adopted["charts"].get(g.chart_id,g.chart_id)!=g.chart_id):raise unknown()
            rev=chart["revisions"][g.chart_id]
            if os.environ.get("TALYX_NATIVE_PRODUCT_ROLLBACK_TEST")=="yes":
                rev+=1
                (g.profile/"native-product-save-failure.json").write_text(json.dumps({
                    "oldRevision":old["revision"],"actualReplacementRevision":current["revision"],
                    "actualReplacementRawSha256":hashlib.sha256(self.host.workspaces._snapshot_path(old["snapshotId"]).read_bytes()).hexdigest(),
                    "oldRawSha256":hashlib.sha256(old_bytes).hexdigest(),"attemptedChartRevision":rev}))
            # Genuine original worker returns conflict on stale revision in
            # explicit synthetic failure acceptance, after actual Host write.
            saved_chart=await self.chart_post("/charts/save",{"charts":[{"chartId":g.chart_id,"revision":rev}]},session,saved["revision"])
            if saved_chart!={}:raise unknown()
            if self.chart_rows(old["workspaceId"],chart)!=after_rows:raise unknown()
            actual=self.exact(session,revision_=saved["revision"])
            if os.environ.get("TALYX_NATIVE_PRODUCT_LATE_FAILURE_TEST")=="yes":
                await self.late_developer_failure(caller,developer_checkpoint,saved,after_rows)
            g.scope["revision"]=actual["revision"]
            receipt={"status":"awaiting_post_saved","submission":op,"snapshotId":actual["snapshotId"],"workspaceId":actual["workspaceId"],
                     "revision":actual["revision"],"workspace":actual["workspace"],"chartCapture":capture}
            self.pending_post={"receipt":receipt,"caller":caller,"old":old,"old_bytes":old_bytes,"chart":chart,"old_chart":old_chart,"rows":rows,"after_rows":after_rows,"developer_ids":developer_ids}
            return receipt
        except Exception as exc:
            if saved is not None:
                # Exact original failure compensation, never overwrite newer.
                try:return await self.rollback({"receipt":{"revision":saved["revision"],"submission":op},"caller":caller,"old":old,"old_bytes":old_bytes,"chart":chart,"old_chart":old_chart,"rows":rows},
                    "Original module onSaved failed; prior snapshot restored. Prepared source saves remain.")
                except Exception:g.ended=True;raise unknown() from exc
            if tx["write_started"] and not (isinstance(exc,ContractError) and exc.execution=="not_started"
                and self.host.workspaces._snapshot_path(old["snapshotId"]).read_bytes()==old_bytes):
                g.ended=True;raise unknown() from exc
            raise
        finally:self.active=None

    async def route(self,request:Request):
        try:
            sessions=request.headers.getlist("x-talyx-session")
            if len(sessions)!=1:raise invalid("Exact original window required")
            return await self.execute(sessions[0],await body_of(request))
        except ContractError as exc:return JSONResponse({"error":exc.to_dict()},status_code=409 if exc.code!="unknown" else 500)
        except (ValueError,KeyError,TypeError):return JSONResponse({"error":invalid("Invalid product capture").to_dict()},status_code=400)
        except Exception:self.guard.ended=True;return JSONResponse({"error":unknown().to_dict()},status_code=500)

    async def discard(self,session,body):
        """Explicit old window lifecycle before any fresh mount can start."""
        g=self.guard
        stage=g.profile/"native-product-discard-proof.json"
        def mark(label):
            stage.write_text(json.dumps({"stage":label}))
        mark("requested")
        old=self.exact(session)
        pending=g.discard_on_reopen
        if (pending is None or self.active is not None or self.pending_post is not None or self.finishing
            or set(body)!={"discard","ticket","revision"} or body["discard"] is not True
            or type(body["ticket"]) is not str or not g.ticket or not hmac.compare_digest(body["ticket"],g.ticket)
            or body["revision"]!=old["revision"]):raise invalid("No exact original rollback discard authority")
        ws=old["workspaceId"]
        async with self.host.workspaces.lock:
            if self.exact(session)!=old or read_rows(g.profile/"host-data",ws)!=pending["dirty"] or hashlib.sha256(self.host.workspaces._snapshot_path(old["snapshotId"]).read_bytes()).hexdigest()!=pending["raw"]:
                raise invalid("Dirty rollback preimage changed; no discard")
            caller=self.host.sessions[session].caller({"ws":ws})
            if caller!={"origin":"user","module":None,"workspaceId":ws,"session":session}:raise invalid("Original discard caller mismatch")
            g.ticket="";g.discard_on_reopen=None;self.finishing=True
            mark("authorized")
            try:
                # Original Host close marks closing before its first await;
                # worker receives real original close event and reverts.
                await self.host.close_workspace(ws)
                mark("original_closed")
                async with asyncio.timeout(10):
                    while read_rows(g.profile/"host-data",ws)!=pending["saved"]:
                        await asyncio.sleep(.05)
                mark("verified_saved_rows")
                if self.host.workspaces.is_open(ws) or session not in self.host.sessions:raise unknown()
                await self.host.open_workspace(caller,{"snapshotId":old["snapshotId"]},show=False)
                actual=self.host.workspaces.open_record(ws)
                if (actual["hasWindow"] or actual["snapshotId"]!=old["snapshotId"] or read_rows(g.profile/"host-data",ws)!=pending["saved"]
                    or hashlib.sha256(self.host.workspaces._snapshot_path(old["snapshotId"]).read_bytes()).hexdigest()!=pending["raw"]):raise unknown()
                for module in MODULES:g._verify_module(module)
                g.ticket=secrets.token_hex(32);g.reopen_wait_old=True
                mark("original_reopened_verified")
                return {"status":"discarded","workspaceId":ws,"snapshotId":old["snapshotId"],"revision":old["revision"],"reopenTicket":g.ticket}
            except BaseException as exc:
                previous=json.loads(stage.read_text())["stage"]
                mark(previous+":"+type(exc).__name__)
                g.ended=True;raise
            finally:self.finishing=False

    async def finish(self,request:Request):
        g=self.guard;owned=False
        try:
            sessions=request.headers.getlist("x-talyx-session");body=await body_of(request,4096)
            if body.get("discard") is True and len(sessions)==1:
                return await self.discard(sessions[0],body)
            pending=self.pending_post
            if len(sessions)!=1 or pending is None or self.finishing or set(body)!={"submission","revision","accepted"} or type(body["accepted"]) is not bool:raise invalid("No exact pending post-save lifecycle")
            session=sessions[0];receipt=pending["receipt"]
            if receipt["submission"]!=body["submission"] or receipt["revision"]!=body["revision"] or pending["caller"]["session"]!=session:raise invalid("Foreign post-save receipt")
            self.finishing=True;owned=True
            self.exact(session,revision_=receipt["revision"])
            if self.chart_rows(receipt["workspaceId"],pending["chart"])!=pending["after_rows"]:raise unknown()
            if not body["accepted"]:
                return await self.rollback(pending,"Original Developer onSaved failed; prior snapshot restored. Committed source writes remain.")
            # Native controller's actual original onSaved requests drained;
            # independently verify immutable captured checkpoint again.
            state=next(p["state"]["state"] for p in receipt["workspace"]["panels"] if p["kind"]=="module:developer")
            await self.checkpoint(pending["caller"],state["checkpoint"],receipt["submission"],state["sources"])
            self.exact(session,revision_=receipt["revision"])
            g.ticket=secrets.token_hex(32);self.pending_post=None
            return {**receipt,"status":"saved","reopenTicket":g.ticket}
        except ContractError as exc:return JSONResponse({"error":exc.to_dict()},status_code=409)
        except Exception:g.ended=True;return JSONResponse({"error":unknown().to_dict()},status_code=500)
        finally:
            if owned:self.finishing=False
