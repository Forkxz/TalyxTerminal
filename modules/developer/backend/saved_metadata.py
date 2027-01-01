"""Only metadata already present in an authorized saved workbench reference.

The original Developer registry is global, not owned by a workspace. A
saved projectId is NOT evidence of registration or file access authority.
The projection performs no registry lookup, file or source operation.
"""
from __future__ import annotations

import math
import re

from talyx_sdk import ContractError
from talyx_sdk.i18n import t

from .models import SavedProjectMetadataInput

_REF = re.compile(r"^[A-Za-z0-9_-]{1,128}$")


def _ref(value):
    return isinstance(value, str) and _REF.fullmatch(value) is not None


def _invalid():
    return ContractError("invalid_target", t("Saved Developer metadata scope is unavailable"))


def _visible_single(node, panel_id, depth=0):
    if not isinstance(node, dict) or depth > 16 or node.get("visible") is False:
        return False
    if node.get("type") == "branch":
        items = node.get("data")
        return isinstance(items, list) and len(items) == 1 and _visible_single(items[0], panel_id, depth + 1)
    data = node.get("data")
    return (node.get("type") == "leaf" and isinstance(data, dict)
            and isinstance(data.get("id"), str) and bool(data["id"])
            and data.get("views") == [panel_id]
            and data.get("activeView") in (None, panel_id))


def project_snapshot(saved, workspace_id, request: SavedProjectMetadataInput):
    if not isinstance(saved, dict) or any(saved.get(key) != expected for key, expected in (
            ("workspaceId", workspace_id), ("snapshotId", request.snapshotId), ("revision", request.revision))):
        raise _invalid()
    w = saved.get("workspace")
    if not isinstance(w, dict) or w.get("version") != 6 or w.get("activePanelId") != request.panelId:
        raise _invalid()
    panels, layout = w.get("panels"), w.get("layout")
    if (not isinstance(panels, list) or len(panels) != 1 or not isinstance(panels[0], dict)
            or not isinstance(layout, dict) or not isinstance(layout.get("panels"), dict)
            or set(layout["panels"]) != {request.panelId}
            or any(layout.get(key) not in (None, []) for key in ("floatingGroups", "popoutGroups", "hiddenGroups"))
            or not isinstance(layout.get("grid"), dict)
            or layout["grid"].get("orientation") not in ("HORIZONTAL", "VERTICAL")
            or not _visible_single(layout["grid"].get("root"), request.panelId)):
        raise _invalid()
    panel = panels[0]
    envelope = panel.get("state")
    if (panel.get("id") != request.panelId or panel.get("kind") != "module:developer"
            or not isinstance(envelope, dict) or envelope.get("panelType") != "developer.main"
            or set(envelope) != {"panelType", "state"}):
        raise _invalid()
    state = envelope["state"]
    if (not isinstance(state, dict)
            or set(state) - {"view", "activeProjectId", "sources", "activeSource", "treeWidth"}
            or state.get("view") != "editor" or not _ref(state.get("activeProjectId"))):
        raise _invalid()
    width = state.get("treeWidth", 240)
    if (type(width) not in (int, float) or not math.isfinite(width) or not 0 < width < 10_000):
        raise _invalid()
    project_id = state["activeProjectId"]
    sources = state.get("sources", [])
    active = state.get("activeSource")
    if not isinstance(sources, list) or len(sources) > 32:
        raise _invalid()
    seen = set()
    for source in sources:
        # Only structurally exact saved file references, never parse paths,
        # resolve/stat a file, call a provider or read any source text.
        if (not isinstance(source, dict) or set(source) != {"kind", "uri", "projectId"}
                or source["kind"] != "file" or source["projectId"] != project_id
                or not isinstance(source["uri"], str) or not source["uri"].startswith("file:")
                or not 5 < len(source["uri"]) <= 4096 or source["uri"] in seen):
            raise _invalid()
        seen.add(source["uri"])
    if active is not None and active not in sources:
        raise _invalid()
    return {"workspaceId": workspace_id, "snapshotId": request.snapshotId,
            "revision": request.revision, "panelId": request.panelId,
            "projectReference": project_id, "documentReferences": len(sources),
            "activeDocumentIndex": sources.index(active) if active is not None else None,
            "referenceOnly": True}


async def read_saved_metadata(request: SavedProjectMetadataInput, call):
    workspace = call.workspace_id
    if not _ref(workspace) or call.caller.origin != "user":
        raise _invalid()

    async def verify_idle():
        rows = await call.call("platform.workspace.list_open", {})
        exact = [r for r in rows if r.get("workspaceId") == workspace and r.get("snapshotId") == request.snapshotId]
        if len(exact) != 1 or exact[0].get("hasWindow") is not False or exact[0].get("unsaved") is True:
            raise ContractError("conflict", t("Saved Developer workspace has no idle exact scope"))

    # Verify exact open scope BEFORE requesting its saved snapshot, not an
    # arbitrary caller-supplied project or snapshot from another workspace.
    await verify_idle()
    first = project_snapshot(await call.call("platform.workspace.load", {"snapshotId": request.snapshotId}), workspace, request)
    second = project_snapshot(await call.call("platform.workspace.load", {"snapshotId": request.snapshotId}), workspace, request)
    await verify_idle()
    if first != second:
        raise ContractError("conflict", t("Saved Developer workspace has no idle exact scope"))
    return first
