"""Disposable integrated workspace geometry-only save via the original Host.

No module flush is implied. Only existing saved Dock split weights change.
The launcher's private ticket and exact native presentation are distinct
from the original read-only native window owner; the original application
has no route from this file.
"""
from __future__ import annotations
import copy
import hmac
import math
import secrets

from fastapi import Request
from fastapi.responses import JSONResponse
from talyx_sdk.errors import ContractError


def bounded_size(value):
    return type(value) in (int,float) and math.isfinite(value) and 0 < value <= 1_000_000


def update_weights(old, proposed, depth=0):
    """Preserve opaque original Dockview node fields, order, membership and
    activation. Only exact corresponding child split sizes may change.
    No topology, module state or layout-wide opaque parameter replacement.
    """
    if depth>16 or not isinstance(old,dict) or not isinstance(proposed,dict):
        raise ValueError("Unsupported Dock grid")
    if old.get("type")!=proposed.get("type") or old.get("visible") is False:
        raise ValueError("Dock topology changed")
    if old["type"]=="leaf":
        a,b=old.get("data"),proposed.get("data")
        if not isinstance(a,dict) or not isinstance(b,dict) or any(
                a.get(k)!=b.get(k) for k in ("id","views","activeView")):
            raise ValueError("Dock membership or active tab changed")
        return
    if old["type"]!="branch" or not isinstance(old.get("data"),list) or not isinstance(proposed.get("data"),list):
        raise ValueError("Unsupported Dock node")
    a,b=old["data"],proposed["data"]
    if len(a)!=len(b) or not 0<len(a)<=64:
        raise ValueError("Dock topology changed")
    if not all(isinstance(x,dict) and bounded_size(x.get("size",1)) for x in a) or not all(
            isinstance(x,dict) and bounded_size(x.get("size")) for x in b):
        raise ValueError("Invalid Dock geometry")
    old_total=sum(x.get("size",1) for x in a)
    new_total=sum(x["size"] for x in b)
    for x,y in zip(a,b,strict=True):
        update_weights(x,y,depth+1)
        desired=y["size"]*old_total/new_total
        if not math.isclose(x.get("size",1),desired,rel_tol=1e-6,abs_tol=1e-6):
            x["size"]=desired


def tiles(root, panels, orientation, rect=(0.,0.,1.,1.)):
    """Original Host summary schema; no module data. Exact snapshot panel
    identity supplies module id. Geometry derived from accepted grid."""
    if root["type"]=="leaf":
        return [{"module":panels[p],"x":rect[0],"y":rect[1],"w":rect[2],"h":rect[3]}
                for p in root["data"]["views"]]
    data=root["data"];total=sum(c["size"] for c in data);pos=0.;out=[]
    for node in data:
        frac=node["size"]/total
        x,y,w,h=rect
        child=(x+pos*w,y,w*frac,h) if orientation=="HORIZONTAL" else (x,y+pos*h,w,h*frac)
        out+=tiles(node,panels,"VERTICAL" if orientation=="HORIZONTAL" else "HORIZONTAL",child)
        pos+=frac
    return out


def layout_record(current, geometry, *, allow_unchanged=False):
    workspace=copy.deepcopy(current["workspace"])
    old=workspace["layout"]["grid"]
    if workspace.get("version")!=6 or not isinstance(geometry,dict) or set(geometry)!={"root","width","height","orientation"}:
        raise ValueError("Unsupported saved v6 geometry")
    if geometry["orientation"]!=old["orientation"] or old["orientation"] not in ("HORIZONTAL","VERTICAL"):
        raise ValueError("Dock root orientation changed")
    if any(workspace["layout"].get(k) not in (None,[]) for k in ("floatingGroups","popoutGroups","hiddenGroups")):
        raise ValueError("Unsupported disconnected Dock groups")
    if not isinstance(workspace["panels"],list) or len(workspace["panels"])!=5:
        raise ValueError("Exact five saved compatibility panels required")
    panels={p["id"]:p["kind"].removeprefix("module:") for p in workspace["panels"]}
    if len(panels)!=5 or set(panels.values())!={"chart","market","quant","agent","developer"} or set(workspace["layout"]["panels"])!=set(panels):
        raise ValueError("Original panel inventory changed")
    update_weights(old["root"],geometry["root"])
    if not allow_unchanged and workspace==current["workspace"]:
        raise ValueError("No layout changes")
    return {"workspace":workspace,"summary":{"tiles":tiles(old["root"],panels,old["orientation"])}}


def install(app,host,authority, *, rollback_probe=None):
    """Only the privately created disposable launch app calls this function."""
    @app.post("/_disposable/native-layout-save")
    async def save_layout(request:Request):
        # Separate actual user launch authority; neither an observer nor
        # ordinary bridge token alone can authorize this fixture operation.
        try:
            if int(request.headers.get("content-length","0"))>65536:
                raise ValueError("Layout request too large")
            import json
            raw=bytearray()
            async for chunk in request.stream():
                if len(raw)+len(chunk)>65536:raise ValueError("Layout request too large")
                raw.extend(chunk)
            item=json.loads(raw)
            if not isinstance(item,dict) or set(item)!={"ticket","generation","snapshot","revision","geometry"}:
                raise ValueError("Invalid layout request")
            ticket=item["ticket"]
            if not isinstance(ticket,str) or not hmac.compare_digest(ticket,authority.get("ticket","")):
                raise ContractError("permission_denied","Private layout ticket refused")
            sessions=request.headers.getlist("x-talyx-session")
            session=sessions[0] if len(sessions)==1 else None
            scope=authority.get("scope")
            if not scope or item["snapshot"]!=scope["snapshot"] or item["revision"]!=scope["revision"]:
                raise ContractError("conflict","Saved workspace changed; reopen before saving")
            workspace=scope["workspace"]
            def guard(current):
                # Runs inside the exact original Host saved snapshot lock;
                # no await between scope/revision checks and the actual
                # geometry-only file replacement admission.
                if not hmac.compare_digest(ticket,authority.get("ticket","")):
                    raise ContractError("permission_denied","Layout ticket retired")
                owner=host.workspaces.native_window_owners.get(workspace)
                if (not session or session not in host.sessions or session in host.shell_sessions
                    or host.workspaces.session_workspace(session) is not None
                    or owner is None or owner.session!=session or owner.generation!=item["generation"]
                    or owner.revoked.is_set() or owner.snapshot_id!=item["snapshot"] or owner.revision!=item["revision"]):
                    raise ContractError("permission_denied","Exact presented native workspace required")
                record=host.workspaces.open_record(workspace)
                if record["snapshotId"]!=item["snapshot"] or record["hasWindow"] or record["unsaved"] is True:
                    raise ContractError("conflict","Ordinary TALYX window owns the workspace")
                if host.workspaces.native_writer_reservations.get(workspace):
                    raise ContractError("conflict","Module writer already active")
                if current["workspaceId"]!=workspace or current["revision"]!=item["revision"]:
                    raise ContractError("conflict","Saved revision changed")
                new=layout_record(current,item["geometry"])
                # Retire immediately at admission. A lost response cannot be replayed.
                authority["ticket"]=secrets.token_hex(32)
                return new
            def verify_written(record):
                if rollback_probe is not None:
                    # One explicit test-only injected failure AFTER the
                    # original atomic replacement has been read back, and
                    # BEFORE any new saved metadata is published.
                    if not authority.get("rollback_probe_used"):
                        authority["rollback_probe_used"]=True
                        rollback_probe.write_text(record["revision"]+"\n",encoding="ascii")
                        raise OSError("Explicit disposable post-replacement test failure")
            result=await host.workspaces.save({"name":scope["name"],"snapshotId":item["snapshot"],
                "expectedRevision":item["revision"],"workspace":{}},workspace,layout_only=guard,
                layout_verify=verify_written)
            loaded=await host.workspaces.load(item["snapshot"])
            if loaded["revision"]!=result["revision"] or result["workspaceId"]!=workspace:
                raise RuntimeError("Saved layout readback differs")
            authority["scope"]={**scope,"revision":result["revision"]}
            return {"workspaceId":workspace,"snapshotId":result["snapshotId"],
                "revision":result["revision"],"ticket":authority["ticket"]}
        except ContractError as exc:
            return JSONResponse({"error":exc.code,"message":str(exc)},status_code=409 if exc.code in ("conflict","layout_rolled_back","layout_not_written") else 403)
        except ValueError as exc:
            return JSONResponse({"error":"invalid_layout","message":str(exc)},status_code=400)
        except Exception:
            # Original durable state must be inspected after unknown outcome.
            return JSONResponse({"error":"unknown","message":"Layout save outcome unknown; inspect original saved snapshot; no retry"},status_code=500)
