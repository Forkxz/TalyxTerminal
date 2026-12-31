"""Fail-closed, read-only preflight for a future native editor transaction.

Not a write lease, owner registration or permission to save. In particular, the
Chart process may change after the check and no cross-process commit is offered.
Only a completely understood, saved Chart-only v6 workspace can pass.
"""
from __future__ import annotations

import re

from talyx_sdk.errors import ContractError


def chart_manifest(workspace: dict) -> list[dict]:
    """Derive a complete revision manifest from the saved snapshot (not caller data).

    Electron's module hook unwraps each panel's envelope and reads the revision
    map; native preparation is intentionally stricter: no adoption or implicit
    deletion, no duplicate ownership, no unknown module or unflushed panel.
    Unknown fields are untouched; this function never constructs a replacement
    workspace.
    """
    def blocked(reason: str):
        raise ContractError("unsupported", reason)

    if workspace.get("version") != 6:
        blocked("Native preparation requires saved layout version 6")
    panels = workspace.get("panels")
    if not isinstance(panels, list) or not panels:
        blocked("Native preparation requires at least one saved Chart panel")
    revisions: dict[str, int] = {}
    panel_ids = set()
    for panel in panels:
        if not isinstance(panel, dict) or panel.get("kind") != "module:chart":
            blocked("Every module must supply a verified native save hook; only Chart is preflighted")
        panel_id = panel.get("id")
        if not isinstance(panel_id, str) or not panel_id or panel_id in panel_ids:
            blocked("Saved panel identity is missing or duplicated")
        panel_ids.add(panel_id)
        envelope = panel.get("state")
        if (not isinstance(envelope, dict) or envelope.get("panelType") != "chart.main"
                or any(key in envelope and (type(envelope[key]) is not int or envelope[key] != 1)
                       for key in ("linkageVersion", "stateVersion"))):
            blocked("Chart panel state envelope is unsupported or unflushed")
        state = envelope.get("state")
        if not isinstance(state, dict) or type(state.get("version")) is not int or state["version"] != 1:
            blocked("Chart panel state version is unsupported or unflushed")
        layout, captured = state.get("layout"), state.get("revisions")
        ids = layout.get("charts") if isinstance(layout, dict) else None
        if (not isinstance(ids, list) or not ids or len(ids) > 8 or not isinstance(captured, dict)
                or any(not isinstance(cid, str) or not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9._:-]{0,127}", cid) for cid in ids)):
            blocked("Chart layout has no complete captured revision manifest")
        if len(set(ids)) != len(ids) or set(ids) != set(captured) or layout.get("active") not in ids:
            blocked("Chart layout and captured chart revisions differ")
        for chart_id in ids:
            revision = captured[chart_id]
            if type(revision) is not int or not 0 <= revision < 2**53 or chart_id in revisions:
                blocked("Chart revision or ownership is ambiguous")
            revisions[chart_id] = revision
    if not 1 <= len(revisions) <= 8:
        blocked("Native preparation requires the complete Chart inventory, at most eight charts")
    layout = workspace.get("layout")
    if not isinstance(layout, dict) or not isinstance(layout.get("panels"), dict) or set(layout["panels"]) != panel_ids:
        blocked("Workspace dock and panel inventory differ")
    return [{"chartId": chart_id, "revision": revision} for chart_id, revision in sorted(revisions.items())]
