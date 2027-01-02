"""Real original Host + Developer module, driving the native Rust panel's public
request/reply controller over its disposable stdio fixture.

No fixture document is read from or written to a user project. The actual Host
internal user caller and existing private-route authentication oracle are used
exactly as in tests/platform/harness.py. The Rust crate never receives secrets.
Run from repo root with an environment that can run the original Host:
    PYTHONPATH=.:sdk python -B crates/talyx_developer_native/tests/real_host.py PATH_TO_FIXTURE
"""
from __future__ import annotations

import asyncio
import json
from pathlib import Path
import subprocess
import sys
import tempfile

import httpx
from talyx_sdk import ContractError
from tests.platform.harness import running, REPO


class Native:
    def __init__(self, binary, platform, workspace, *, generation=1, state=None):
        self.platform = platform
        self.workspace = workspace
        self.scope = {"workspaceId": workspace, "panelId": "developer-main-fixture", "mountId": f"mount-{generation}",
                      "moduleGeneration": generation, "epoch": generation}
        self.p = subprocess.Popen([binary], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, encoding="utf8")
        self.intent("init", scope=self.scope, state=state)
        self.requests = []
        self.errors = []

    def intent(self, op, expect=True, **kwargs):
        self.p.stdin.write(json.dumps({"op": op, **kwargs}, ensure_ascii=False) + "\n")
        self.p.stdin.flush()
        line = self.p.stdout.readline()
        assert line, "Native fixture stopped"
        reply = json.loads(line)
        assert reply["ok"] is expect, (op, reply)
        return reply["value"] if expect else reply["error"]

    def state(self):
        return self.intent("state")

    def request(self):
        return self.intent("request")["request"]

    async def result(self, request):
        assert request["scope"] == self.scope
        endpoint = request["endpoint"]
        self.requests.append(endpoint)
        try:
            if endpoint["kind"] == "action":
                assert endpoint["name"].startswith("developer.")
                value = await self.platform.call(endpoint["name"], endpoint["input"], workspace=self.workspace)
            else:
                routes = self.platform.process("developer").ready_info["routes"]
                assert endpoint["path"].startswith(("/projects", "/documents")) or (endpoint["method"] == "GET" and endpoint["path"] == "/help" and endpoint["body"] is None) or (endpoint["method"] == "POST" and endpoint["path"] == "/language/resolve" and set(endpoint["body"]) == {"documentId"})
                async with httpx.AsyncClient(timeout=30, trust_env=False) as client:
                    response = await client.request(endpoint["method"], f"http://127.0.0.1:{routes['port']}{endpoint['path']}",
                                                    json=endpoint["body"], headers={"x-talyx-route-secret": routes["secret"],
                                                                                    "x-talyx-workspace": self.workspace})
                value = response.json()
                if not response.is_success:
                    error = value.get("error", {})
                    return {"status": "error", "error": {"code": error.get("code", "route_error"),
                                                          "message": error.get("message", str(value))}}
            return {"status": "ok", "value": value}
        except ContractError as exc:
            self.errors.append(exc.code)
            return {"status": "error", "error": {"code": exc.code, "message": exc.message}}

    def reply(self, request, result, *, scope=None, id=None, accepted=True):
        out = self.intent("reply", reply={"scope": request["scope"] if scope is None else scope,
                                          "id": request["id"] if id is None else id, "outcome": result})
        assert out["accepted"] == accepted, out

    async def drain(self):
        for _ in range(100):
            request = self.request()
            if request is None:
                return self.state()
            self.reply(request, await self.result(request))
        raise AssertionError("Unexpected request loop")

    def close(self):
        self.p.stdin.close()
        assert self.p.wait(timeout=10) == 0
        self.p.stdout.close()


async def exercise(binary: str, root: Path):
    source = root / "source"
    source.mkdir()
    a = source / "alpha.py"
    b = source / "beta.py"
    a.write_bytes("alpha\r\n变量\r\n".encode())
    b.write_text("beta\n", encoding="utf8")
    reference = root / "readonly" / "ref.txt"
    reference.parent.mkdir()
    reference.write_text("reference\n", encoding="utf8")
    data, user = root / "data", root / "user"
    persisted = None
    checkpoints = []
    async with running(root, official_root=REPO / "modules", only={"developer"}, wait=("developer",), data_dir=data, user_dir=user) as host:
        workspace = await host.workspace("Native Developer disposable")
        fixture = Native(binary, host, workspace, state={"opaqueFutureKey": {"keep": [1, "x"]}})
        try:
            fixture.intent("restore")
            await fixture.drain()
            assert fixture.intent("paint")["shapes"] > 0
            fixture.intent("open_project", directory=str(source))
            state = await fixture.drain()
            project = state["activeProjectId"]
            assert project and {file["uri"] for file in state["tree"]} == {a.as_uri(), b.as_uri()}
            fixture.intent("open_file", project=project, uri=a.as_uri())
            state = await fixture.drain()
            doc = state["activeDocumentId"]
            assert state["documents"][doc]["text"] == a.read_bytes().decode()
            assert fixture.intent("paint")["shapes"] > 0
            fixture.intent("open_file", project=project, uri=b.as_uri())
            state = await fixture.drain()
            second = state["activeDocumentId"]
            assert len(state["tabs"]) == 2
            # Original shared buffer identity: same URI reopens existing tab.
            fixture.intent("open_file", project=project, uri=a.as_uri())
            state = await fixture.drain()
            assert state["activeDocumentId"] == doc and len(state["tabs"]) == 2
            fixture.intent("edit", id=doc, text="first\n")
            edit = fixture.request()
            assert edit["endpoint"]["name"] == "developer.documents.edit"
            assert edit["endpoint"]["input"]["expectedVersion"] == 1
            assert fixture.request() is None
            # A mismatched request or old mount receipt must never apply.
            response = await fixture.result(edit)
            fixture.reply(edit, response, scope={**fixture.scope, "epoch": 0}, accepted=False)
            fixture.reply(edit, response, id=edit["id"] + 99, accepted=False)
            fixture.intent("edit", id=doc, text="second\n变量\n")
            fixture.reply(edit, response)
            assert fixture.state()["documents"][doc]["text"] == "second\n变量\n"
            state = await fixture.drain()
            assert state["documents"][doc]["snapshot"]["version"] == 3
            assert a.read_bytes() == "alpha\r\n变量\r\n".encode()
            assert not fixture.intent("close", id=doc)["closed"]
            assert state["leave"]["decision"] == "confirm"
            fixture.intent("save", id=doc)
            state = await fixture.drain()
            assert state["documents"][doc]["snapshot"]["dirty"] is False
            assert a.read_text(encoding="utf8") == "second\n变量\n"
            # Two embedded editors and an actual project_editor share the
            # primary workbench's exact buffer, not a copied private editor.
            project_uri = state["projects"][0]["rootUri"]
            fixture.intent("mount_editor", id="embed-a", group="embed-panel-a",
                           props={"documentId": doc, "position": {"line": 2, "column": 1},
                                  "positionRequestId": "goto-1", "markers": [{"line": 2, "severity": "warning", "message": "fixture mark"}]})
            fixture.intent("mount_editor", id="embed-b", group="embed-panel-b", props={"documentId": doc, "readOnly": True})
            fixture.intent("mount_project_view", id="project-view", group="embed-project",
                           props={"projectId": project, "rootUri": project_uri, "file": a.as_uri(), "tree": True,
                                  "markers": [{"uri":a.as_uri(), "line": 1, "severity": "information", "message": "project mark"}]})
            state = await fixture.drain()
            assert all(view["activeDocumentId"] == doc for view in state["embedded"])
            embedded_shapes = fixture.intent("paint_view", id="embed-a")["shapes"]
            project_shapes = fixture.intent("paint_view", id="project-view")["shapes"]
            assert embedded_shapes > 0 and project_shapes > 0
            assert fixture.intent("view_events", id="embed-a")[-1]["documentId"] == doc
            assert fixture.intent("view_events", id="project-view")[0] == {"event":"opened","uri":a.as_uri()}
            fixture.intent("view_edit", id="embed-b", text="forbidden", expect=False)
            fixture.intent("view_edit", id="embed-a", text="shared embed edit\n")
            state = await fixture.drain()
            assert state["documents"][doc]["text"] == "shared embed edit\n"
            assert any(ev["dirty"] for ev in fixture.intent("view_events", id="embed-b"))
            # Closing the workbench tab is allowed while another editor shows
            # it, but the last remaining group cannot leave with dirty text.
            assert fixture.intent("close", id=doc)["closed"]
            assert fixture.intent("view_leave", id="embed-a")["decision"] == "allow"
            fixture.intent("unmount", id="embed-b")
            fixture.intent("unmount", id="project-view")
            assert fixture.intent("view_leave", id="embed-a")["decision"] == "confirm"
            fixture.intent("unmount", id="embed-a", expect=False)
            fixture.intent("view_save", id="embed-a")
            await fixture.drain()
            assert a.read_text(encoding="utf8") == "shared embed edit\n"
            fixture.intent("unmount", id="embed-a")
            fixture.intent("open_file", project=project, uri=a.as_uri())
            state=await fixture.drain()
            assert state["activeDocumentId"] == doc
            # Real old in-flight open followed by updated view source. Its
            # receipt cannot bind the superseded mount turn.
            fixture.intent("mount_editor", id="turn", group="turn-panel", props={"source":{"kind":"file","uri":b.as_uri(),"projectId":project}})
            old_open=fixture.request()
            response=await fixture.result(old_open)
            fixture.intent("update_editor", id="turn", props={"source":{"kind":"file","uri":a.as_uri(),"projectId":project}})
            fixture.reply(old_open,response)
            state=await fixture.drain()
            assert state["embedded"][0]["activeDocumentId"] == doc
            fixture.intent("unmount", id="turn")
            fixture.intent("mount_project_view", id="bad-project", group="bad", props={"projectId":project,"rootUri":reference.parent.as_uri()}, expect=False)
            fixture.intent("mount_project_view", id="bad-file", group="bad", props={"projectId":project,"rootUri":project_uri,"file":project_uri+"/%2e%2e/ref.txt"}, expect=False)
            # Workspace prepare really saves all open buffers and generates the
            # original checkpoint. A failed layout commit preserves old opaque state.
            fixture.intent("edit", id=second, text="beta saved\n")
            fixture.intent("prepare", submission="developer-native:fixture:first")
            state = await fixture.drain()
            assert state["prepared"], state
            candidate = state["prepared"]["state"]
            assert candidate["opaqueFutureKey"] == {"keep": [1, "x"]}
            assert len(candidate["sources"]) == 2
            assert b.read_text(encoding="utf8") == "beta saved\n"
            checkpoints.append(candidate["checkpoint"])
            fixture.intent("finish", scope=fixture.scope, submission="wrong", accepted=True, expect=False)
            fixture.intent("finish", scope=fixture.scope, submission="developer-native:fixture:first", accepted=False)
            assert fixture.state()["persistedState"] == {"opaqueFutureKey": {"keep": [1, "x"]}}
            fixture.intent("prepare", submission="developer-native:fixture:second")
            state = await fixture.drain()
            persisted = state["prepared"]["state"]
            fixture.intent("finish", scope=fixture.scope, submission="developer-native:fixture:second", accepted=True)
            assert fixture.state()["persistedState"] == persisted
            fixture.intent("on_saved", scope=fixture.scope, submission="developer-native:fixture:second")
            await fixture.drain()
            fixture.intent("on_saved", scope=fixture.scope, submission="developer-native:fixture:second", expect=False)
            assert (await host.call("developer.documents.read_checkpoint", {"checkpoint": persisted["checkpoint"]}, workspace=workspace))["documents"]
            # Actual competing buffer writer: the backend rejects native stale CAS.
            native_before = fixture.state()["documents"][doc]["snapshot"]["version"]
            fixture.intent("edit", id=doc, text="native wanted\n")
            await host.call("developer.documents.edit", {"documentId": doc, "expectedVersion": native_before, "content": "other writer\n"}, workspace=workspace)
            state = await fixture.drain()
            assert state["documents"][doc]["text"] == "native wanted\n"
            assert state["documents"][doc]["uncertain"] and "conflict" in state["error"]
            fixture.intent("compare", id=doc)
            state = await fixture.drain()
            assert state["documents"][doc]["other"]["content"] == "other writer\n"
            fixture.intent("resolve", id=doc, external=False)
            state = await fixture.drain()
            assert state["documents"][doc]["snapshot"]["content"] == "native wanted\n"
            fixture.intent("save", id=doc)
            await fixture.drain()
            assert a.read_text(encoding="utf8") == "native wanted\n"
            # Disk conflict: actual external fixture write between edit and save.
            fixture.intent("edit", id=doc, text="keep this typing\n")
            await fixture.drain()
            a.write_text("external on disk\n", encoding="utf8")
            fixture.intent("save", id=doc)
            state = await fixture.drain()
            assert state["documents"][doc]["snapshot"]["conflict"] and state["documents"][doc]["text"] == "keep this typing\n"
            assert a.read_text(encoding="utf8") == "external on disk\n"
            fixture.intent("prepare", submission="never", expect=False)
            assert fixture.state()["persistedState"] == persisted
            fixture.intent("compare", id=doc)
            state = await fixture.drain()
            assert state["documents"][doc]["comparison"]["disk"]["content"] == "external on disk\n"
            a.write_text("changed after compare\n", encoding="utf8")
            fixture.intent("resolve", id=doc, external=True)
            state = await fixture.drain()
            assert a.read_text(encoding="utf8") == "changed after compare\n"
            assert state["documents"][doc]["text"] == "keep this typing\n"
            assert state["documents"][doc]["uncertain"]
            fixture.intent("compare", id=doc)
            await fixture.drain()
            fixture.intent("resolve", id=doc, external=True)
            state = await fixture.drain()
            assert state["documents"][doc]["text"] == "changed after compare\n"
            assert not state["documents"][doc]["snapshot"]["dirty"]
            # True lost acknowledgment after original edit committed. No resend.
            fixture.intent("edit", id=doc, text="original accepted but ACK lost\n")
            edit = fixture.request()
            response = await fixture.result(edit)
            assert response["status"] == "ok"
            fixture.reply(edit, {"status": "error", "error": {"code": "connection_lost", "message": "test lost exact response", "outcomeUnknown": True}})
            assert fixture.request() is None
            state = fixture.state()
            assert state["documents"][doc]["uncertain"] and state["documents"][doc]["text"] == "original accepted but ACK lost\n"
            fixture.intent("compare", id=doc)
            await fixture.drain()
            fixture.intent("resolve", id=doc, external=False)
            await fixture.drain()
            fixture.intent("save", id=doc)
            await fixture.drain()
            assert a.read_text(encoding="utf8") == "original accepted but ACK lost\n"
            # Reference outside opened projects: original backend grants only read-only.
            fixture.intent("open_source", source={"kind": "file", "uri": reference.as_uri()}, reference=True)
            state = await fixture.drain()
            readonly = state["activeDocumentId"]
            assert state["documents"][readonly]["snapshot"]["readOnly"]
            fixture.intent("edit", id=readonly, text="forbidden", expect=False)
            assert reference.read_text(encoding="utf8") == "reference\n"
            # A second explicit prepare now captures the latest known checkpoint.
            fixture.intent("prepare", submission="developer-native:fixture:third")
            state = await fixture.drain()
            assert state["prepared"], state
            persisted = state["prepared"]["state"]
            fixture.intent("finish", scope=fixture.scope, submission="developer-native:fixture:third", accepted=True)
            assert fixture.state()["leave"]["decision"] == "allow"
            print(json.dumps({"firstHost": {"requests": len(fixture.requests), "actualBackendErrors": fixture.errors,
                                          "tabs": len(state["tabs"]), "checkpointId": persisted["checkpoint"]["checkpointId"],
                                          "paintShapes": fixture.intent("paint")["shapes"], "embeddedShapes": embedded_shapes,
                                          "projectViewShapes": project_shapes, "sourceIntegrity": True}}))
        finally:
            fixture.close()
    async with running(root, official_root=REPO / "modules", only={"developer"}, wait=("developer",), data_dir=data, user_dir=user) as host:
        workspace = await host.workspace("Reopened disposable")
        fixture = Native(binary, host, workspace, generation=2, state=persisted)
        try:
            fixture.intent("restore")
            state = await fixture.drain()
            assert state["error"] is None, state
            docs = state["documents"]
            assert len(state["tabs"]) == 3, state
            assert {item["text"] for item in docs.values()} == {"original accepted but ACK lost\n", "beta saved\n", "reference\n"}
            assert state["captureState"]["opaqueFutureKey"] == {"keep": [1, "x"]}
            assert state["leave"]["decision"] == "allow"
            print(json.dumps({"restartedHost": {"requests": len(fixture.requests), "tabs": len(state["tabs"]),
                                               "paintShapes": fixture.intent("paint")["shapes"], "restored": True}}))
        finally:
            fixture.close()


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="talyx-developer-native-") as tmp:
        asyncio.run(exercise(str(Path(sys.argv[1]).resolve()), Path(tmp)))
