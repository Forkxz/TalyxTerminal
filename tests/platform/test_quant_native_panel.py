"""Real original Host + Quant subprocess, fixture Market, native controller/egui frames.

No synthetic result stubs: the harness is a local testing adapter for the
authorized original action/private-route entrypoints. It does not represent
the desktop authorization or Shell adapter. Data is created under tmp_path.
Set TALYX_QUANT_NATIVE_SESSION to the built Rust example.
"""
from __future__ import annotations

import json
import os
from pathlib import Path
import subprocess

import pytest

from talyx_sdk import ContractError
from tests.platform.harness import real_modules, route, run, window_state

SESSION = os.environ.get("TALYX_QUANT_NATIVE_SESSION")


class Native:
    def __init__(self, workspace: str, panel: str, generation=1):
        self.workspace = workspace
        self.scope = dict(workspaceId=workspace, panelId=panel, generation=generation)
        self.process = subprocess.Popen([SESSION], text=True, encoding="utf-8",
                                        stdin=subprocess.PIPE, stdout=subprocess.PIPE)
        self.counts = {}
        self.frames = []

    def exchange(self, op, **body):
        assert self.process.stdin and self.process.stdout
        self.process.stdin.write(json.dumps(dict(op=op, **body)) + "\n")
        self.process.stdin.flush()
        line = self.process.stdout.readline()
        assert line, ("native session closed", self.process.poll())
        return json.loads(line)

    async def drain(self, platform, output):
        queue = list(output["requests"])
        while queue:
            item = queue.pop(0)
            req, wire = item["request"], item["wire"]
            assert req["scope"] == self.scope
            if wire["kind"] == "action":
                name = wire["name"]
                assert name.startswith("quant.")
                self.counts[name] = self.counts.get(name, 0) + 1
                try:
                    value = await platform.call(name, wire["input"], workspace=self.workspace)
                    outcome = dict(status="ok", value=value)
                except ContractError as error:
                    detail = error.to_dict()
                    if detail.get("execution") == "unknown" or detail.get("effects") == "may_have_occurred":
                        outcome = dict(status="unknown", message=str(error))
                    else:
                        outcome = dict(status="rejected", code=error.code, message=error.message)
            else:
                assert wire["kind"] == "route" and wire["path"].split("?")[0] in ("/home", "/workspace/adopt")
                path = wire["path"]
                self.counts[path.split("?")[0]] = self.counts.get(path.split("?")[0], 0) + 1
                value = await route(platform, "quant", wire["method"], path, self.workspace, wire["body"])
                outcome = dict(status="ok", value=value)
            output = self.exchange("reply", reply=dict(scope=req["scope"], id=req["id"], outcome=outcome))
            assert output["ok"], output
            queue.extend(output["requests"])
        assert not output["unknown"], output["unknown"]
        return output

    async def op(self, platform, op, **body):
        out = self.exchange(op, **body)
        assert out["ok"], out
        return await self.drain(platform, out)

    def frame(self):
        out = self.exchange("frame")
        assert out["ok"] and out["shapes"] > 15, out
        self.frames.append(out["shapes"])
        return out

    def close(self):
        self.process.stdin.close()
        assert self.process.wait(timeout=10) == 0


def revision(detail):
    return dict(expectedVersion=detail["version"], expectedProjectDigest=detail["projectDigest"])


@pytest.mark.skipif(not SESSION, reason="build native Quant session example first")
def test_quant_native_real_workspace_product_slice(tmp_path: Path):
    async def scenario():
        async with real_modules(tmp_path, "quant") as platform:
            ws = await platform.workspace("Native Quant disposable")
            native = Native(ws, "quant-native-panel")
            try:
                home = await native.op(platform, "mount", scope=native.scope, state={"sideSize": 220, "opaqueFuture": {"x": 1}})
                assert home["feed"]["home"]["workspaceId"] == ws
                assert any(p["id"] == "strategy_ma_cross" for p in home["feed"]["presets"])
                native.frame()

                created = {}
                for kind in ("signal", "allocation", "strategy", "notebook"):
                    outcome = await native.op(platform, "submit", command=dict(
                        type="create_object", kind=kind, name=f"Native {kind}", folder=None,
                        preset="strategy_ma_cross" if kind == "strategy" else None, copy_of=None))
                    assert not outcome["panelError"], (kind, outcome["panelError"])
                    detail = outcome["feed"]["detail"]
                    assert detail["kind"] == kind and detail["workspaceId"] == ws and detail["version"] == 1
                    assert outcome["state"]["objectId"] == detail["objectId"]
                    assert outcome["state"]["sideSize"] == 220
                    created[kind] = detail
                    native.frame()

                # Persisted cell CRUD through the original typed worker, not a shadow store.
                notebook = created["notebook"]
                view = await native.op(platform, "read_part", part="notebook")
                assert view["feed"]["object_part"]["objectId"] == notebook["objectId"]
                native.frame()
                added = await native.op(platform, "submit", command=dict(
                    type="add_cell", object_id=notebook["objectId"], revision=revision(notebook),
                    cell_type="markdown", source="Native test note"))
                assert not added["panelError"], added["panelError"]
                detail = added["feed"]["detail"]
                assert detail["version"] > notebook["version"]
                cells = await native.op(platform, "read_part", part="notebook")
                cell = next(c for c in cells["feed"]["object_part"]["cells"] if c.get("source") == "Native test note")
                assert cell["cellType"] == "markdown"
                replaced = await native.op(platform, "submit", command=dict(
                    type="replace_cell", object_id=notebook["objectId"], revision=revision(detail),
                    cell_id=cell["cellId"], source="Edited by native controller"))
                assert not replaced["panelError"], replaced["panelError"]
                checked = await platform.call("quant.read_object", {"objectId": notebook["objectId"], "part":"notebook"}, workspace=ws)
                assert any(c.get("source") == "Edited by native controller" for c in checked["cells"])
                native.frame()

                # Authoritative object directory / version guarded editable research.
                directory = await native.op(platform, "navigate", target="objects")
                assert {r["kind"] for r in directory["feed"]["objects"]} == set(created)
                native.frame()
                signal_id = created["signal"]["objectId"]
                opened = await native.op(platform, "navigate", target="object:" + signal_id)
                detail = opened["feed"]["detail"]
                assert detail["objectId"] == signal_id
                changed = await native.op(platform, "submit", command=dict(
                    type="update_object", object_id=signal_id, revision=revision(detail),
                    patch=dict(name="Native formula revision")))
                assert not changed["panelError"], changed["panelError"]
                detail = changed["feed"]["detail"]
                assert detail["name"] == "Native formula revision" and detail["version"] > 1
                moved = await native.op(platform, "submit", command=dict(
                    type="move_object", object_id=signal_id, revision=revision(detail), folder="Native research"))
                assert not moved["panelError"], moved["panelError"]
                detail = moved["feed"]["detail"]
                assert detail["folder"] == "Native research"
                validation = await native.op(platform, "submit", command=dict(
                    type="validate_object", object_id=signal_id, mode="formula", text="CSRank($close / Ref($close, 20) - 1)"))
                assert validation["feed"]["validation"]["valid"] is True
                formula = "CSRank($close / Ref($close, 20) - 1)"
                updated = await native.op(platform, "submit", command=dict(
                    type="update_object", object_id=signal_id, revision=revision(detail), patch=dict(formula=formula)))
                assert not updated["panelError"], updated["panelError"]
                detail = updated["feed"]["detail"]
                assert detail["settings"]["formula"] == formula
                source = await native.op(platform, "read_part", part="options")
                assert source["feed"]["object_part"]["objectId"] == signal_id
                native.frame()

                # A real stale version race is rejected by the original worker.
                old = detail
                other = await platform.call("quant.update_object", {"objectId": signal_id, "name": "Original edit",
                            "expectedVersion": old["version"], "expectedProjectDigest": old["projectDigest"]}, workspace=ws)
                failed = await native.op(platform, "submit", command=dict(type="update_object",
                    object_id=signal_id, revision=revision(old), patch=dict(name="Must not overwrite")))
                assert "conflict" in failed["panelError"].lower(), failed
                actual = await platform.call("quant.read_object", {"objectId": signal_id}, workspace=ws)
                assert actual["name"] == "Original edit" and actual["version"] == other["version"]
                refreshed = await native.op(platform, "refresh")
                assert refreshed["feed"]["detail"]["name"] == "Original edit"

                copied = await native.op(platform, "submit", command=dict(type="create_object", kind="signal",
                          name="Disposable duplicate", folder=None, preset=None, copy_of=signal_id))
                dup = copied["feed"]["detail"]["objectId"]
                assert dup != signal_id
                deleted = await native.op(platform, "submit", command=dict(type="delete_object", object_id=dup))
                assert not deleted["panelError"] and all(x["objectId"] != dup for x in deleted["feed"]["objects"])
                native.frame()

                lib = await native.op(platform, "navigate", target="library")
                assert lib["feed"]["library"] is not None
                native.frame()
                packages = await native.op(platform, "navigate", target="packages")
                assert packages["feed"]["packages"] is not None
                native.frame()

                # Real v6 workspace save/copy, original /workspace/adopt, no duplicated persistence logic.
                strategy_id = created["strategy"]["objectId"]
                view = await native.op(platform, "navigate", target="object:" + strategy_id)
                saved_state = view["state"]
                assert saved_state["opaqueFuture"] == {"x":1}
                await platform.call("platform.workspace.save", {
                    "name": "Native Quant disposable",
                    "workspace": window_state({"id":"q1", "kind":"module:quant", "state": saved_state})}, workspace=ws)
                copied_ws = await platform.call("platform.workspace.copy", {"workspaceId": ws})
                await platform.call("platform.workspace.open", {"snapshotId": copied_ws["snapshotId"]})
                copy_native = Native(copied_ws["workspaceId"], "quant-copy", 2)
                try:
                    restored = await copy_native.op(platform, "mount", scope=copy_native.scope, state=saved_state)
                    adopted_id = restored["state"]["objectId"]
                    assert adopted_id != strategy_id
                    assert restored["feed"]["detail"]["workspaceId"] == copy_native.workspace
                    assert restored["state"]["opaqueFuture"] == {"x":1}
                    copy_native.frame()
                    original = await platform.call("quant.read_object", {"objectId": strategy_id}, workspace=ws)
                    assert original["workspaceId"] == ws
                finally:
                    copy_native.close()
                assert len(native.frames) >= 9 and all(n > 15 for n in native.frames)
                print("QUANT_REAL_WORKFLOW", json.dumps(dict(actions=native.counts, frames=native.frames), sort_keys=True))
            finally:
                native.close()

    run(scenario())
