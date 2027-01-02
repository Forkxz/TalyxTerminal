"""Original authenticated Host + Agent Worker, native Bot experience editor.

Only disposable directories and a synthetic catalog entry are used. The model
is configured last, while paused; no provider, tool or routine is invoked.
"""
from live_original_agent import (
    ROOT, AUDIT, prepare_native_fixture, prepare, running, HostInstance,
    asyncio, json, os, Path, shutil, sys, tempfile, deque, httpx, websockets,
)
from live_execution_coordinator import seed


async def main():
    assert os.getenv("TALYX_NATIVE_DISPOSABLE_AGENT") == "yes"
    binary, output = map(lambda s: Path(s).resolve(), sys.argv[1:3])
    with tempfile.TemporaryDirectory(prefix="agent-experience-editor-") as td:
        root = Path(td)
        modules = prepare(root / "modules", ())
        shutil.copytree(ROOT / "modules/agent", modules / "agent",
                        ignore=shutil.ignore_patterns("__pycache__"))
        native_path = prepare_native_fixture(modules)
        # Treat a connection to the deliberately inert synthetic provider
        # endpoint as a test failure, not merely a failed request.
        (modules / "sitecustomize.py").write_text(AUDIT + """
def deny_fixture_provider(event,args):
    if event=="socket.connect" and isinstance(args[1],tuple) and len(args[1])>=2 and args[1][1]==9:
        with path.open("a") as f:f.write(f"blocked {os.getpid()} synthetic-provider\\n")
        raise PermissionError("Experience fixture forbids even synthetic provider transport")
sys.addaudithook(deny_fixture_provider)
""")
        audit = root / "audit.log"
        os.environ["TALYX_AGENT_NATIVE_AUDIT"] = str(audit)
        selected = os.environ.get("TALYX_AGENT_NATIVE_STORE")
        try:
            os.environ["TALYX_AGENT_NATIVE_STORE"] = "0"
            seed(root / "data/modules/agent")
        finally:
            if selected is None:
                os.environ.pop("TALYX_AGENT_NATIVE_STORE", None)
            else:
                os.environ["TALYX_AGENT_NATIVE_STORE"] = selected
        lock = HostInstance(root / "data")
        lock.acquire({"fixture": "agent-experience-editor"})
        try:
            async with running(root, official_root=modules, wait=("agent",)) as p:
                ws = await p.workspace("Synthetic experience workspace")
                foreign = await p.workspace("Synthetic foreign workspace")
                writable, readonly = root / "synthetic-writable", root / "synthetic-readonly"
                writable.mkdir()
                readonly.mkdir()
                base = f"http://127.0.0.1:{p.port}"
                scope = {"workspaceId": ws, "panelId": "fixture-experience", "generation": 1}
                async with websockets.connect(f"ws://127.0.0.1:{p.port}/ws/bridge", proxy=None,
                                              origin=base, max_size=None) as bridge:
                    welcome = json.loads((await bridge.recv()).partition(b"\n")[0])
                    assert welcome["t"] == "welcome"
                    session = welcome["session"]
                    async with httpx.AsyncClient(base_url=base, trust_env=False, timeout=30) as client:
                        async def route(which, op, value, w=ws, refused=False):
                            r = await client.post(f"/m/agent/{which}", headers={
                                "x-talyx-session": session, "x-talyx-workspace": w},
                                json={"operation": op, "value": value})
                            assert (not r.is_success) == refused, (which, op, r.status_code, r.text)
                            return r.json(), r.status_code
                        # This fixture represents explicit original settings grants.
                        # Native Agent receives virtual folder IDs, not OS paths.
                        for path, access in ((writable, True), (readonly, False)):
                            await route("settings", "bind_folder", {
                                "scope": "workspace", "path": str(path), "writable": access})
                        library, _ = await route("bots", "library", {})
                        choices = [x["id"] for x in library["writableFolders"]]
                        assert "/workspace" in choices and len(choices) == 2
                        allowed = next(x for x in choices if x != "/workspace")
                        driver = await asyncio.create_subprocess_exec(
                            str(binary), stdin=asyncio.subprocess.PIPE, stdout=asyncio.subprocess.PIPE,
                            limit=512*1024)
                        calls = []
                        async def command(v):
                            driver.stdin.write(json.dumps(v).encode() + b"\n")
                            await driver.stdin.drain()
                            line = await asyncio.wait_for(driver.stdout.readline(), 20)
                            assert line, "native driver exited"
                            return json.loads(line)
                        async def pump(v, reject=False):
                            s = await command(v)
                            if reject:
                                assert s["accepted"] is False and not s["requests"], (v, s)
                                return s
                            queue = deque(s["requests"])
                            n = 0
                            while queue:
                                n += 1
                                assert n < 80
                                req = queue.popleft()
                                assert req["scope"] == scope, req
                                # No external dispatch, credentials, send, wake,
                                # routine or consolidation from the controller.
                                assert (req["route"], req["operation"]) in {
                                    ("conversation", "list"), ("settings", "read"),
                                    ("settings", "list"), ("models", "list"),
                                    ("bots", "list"), ("bots", "create"), ("bots", "read"),
                                    ("bots", "presence"), ("bots", "library"), ("bots", "patch"),
                                    ("bots", "experience_read"), ("bots", "experience_save_file"),
                                    ("bots", "experience_rollback"),
                                }, req
                                data, status = await route(req["route"], req["operation"], req["value"])
                                calls.append([req["route"], req["operation"], status])
                                s = await command({"op": "accept", "response": {
                                    "id": req["id"], "scope": scope, "result": {"Ok": data}}})
                                assert s["error"] is None, (req, s["error"])
                                queue.extend(s["requests"])
                            return s
                        try:
                            s = await pump({"op": "mount", "scope": scope, "state": {"mode": "bots"}})
                            s = await pump({"op": "botCreate", "name": "Synthetic experience Bot"})
                            bot = s["selectedBot"]
                            assert bot
                            def entry(state):
                                return next(x for x in state["bots"]["bots"] if x["id"] == bot)
                            assert entry(s).get("model") == "fixture-model"
                            # The original create chooses the first configured model.
                            # Pause and clear that synthetic selection before any local
                            # consolidation. No send or routine is ever scheduled.
                            await route("bots", "patch", {"id": bot, "changes": {"paused": True, "model": None}})
                            s = await pump({"op": "event", "event": "bots", "scope":scope, "workspaceId":ws})
                            assert entry(s)["paused"] and not entry(s)["model"] and not entry(s)["runs"]
                            s = await pump({"op": "experienceMode", "mode": "ask"})
                            assert entry(s)["experienceMode"] == "ask"
                            s = await pump({"op": "experienceFolders"})
                            assert {x["id"] for x in s["experienceFolders"]} == set(choices)
                            assert str(root) not in json.dumps(s["experienceFolders"])
                            await pump({"op": "experienceFolder", "folder": "/knowledge/forged"}, reject=True)
                            s = await pump({"op": "experienceFolder", "folder": allowed})
                            assert entry(s)["experienceFolder"] == allowed
                            s = await pump({"op": "experienceOpen", "file": "lessons"})
                            assert s["experience"]["document"]["folder"] == allowed
                            await pump({"op": "experienceBegin"})
                            lessons = "## The rest\n- L-001: Synthetic duplicate note\n- L-002: SYNTHETIC duplicate note\n- L-003: Distinct inert note\n"
                            s = await pump({"op":"experienceDraft", "text": lessons})
                            assert s["unsavedExperience"]
                            f = await pump({"op":"frame"})
                            assert f["shapes"] > 15
                            s = await pump({"op":"experienceMode", "mode":"off"}, reject=True)
                            assert s["experience"]["draft"] == lessons
                            s = await pump({"op":"experienceSave"})
                            assert not s["unsavedExperience"]
                            assert s["experience"]["document"]["lessonsMarkdown"] == lessons
                            assert s["experience"]["document"]["lessonsCount"] == 3
                            await pump({"op":"experienceClose"})
                            await pump({"op":"experienceOpen", "file":"ledger"})
                            await pump({"op":"experienceBegin"})
                            ledger = "### Synthetic note\nNo model or external work\n"
                            await pump({"op":"experienceDraft", "text":ledger})
                            s = await pump({"op":"experienceSave"})
                            assert s["experience"]["document"]["ledgerMarkdown"] == ledger
                            await pump({"op":"experienceClose"})
                            # Existing original user action, strictly local/no-model,
                            # creates the backup consumed by the native editor.
                            r, _ = await route("bots","experience_consolidate",{"id":bot,"force":True})
                            assert r["ran"] and r["merged"] == 1 and not r["semanticModelUsed"]
                            s = await pump({"op":"experienceOpen","file":"lessons"})
                            doc = s["experience"]["document"]
                            assert doc["lessonsCount"] == 2 and len(doc["backups"]) == 1
                            backup = doc["backups"][0]["backupId"]
                            assert backup == r["backupId"]
                            await pump({"op":"experienceRollback","backupId":"unobserved"},reject=True)
                            s = await pump({"op":"experienceRollback","backupId":backup})
                            assert s["experience"]["document"]["lessonsMarkdown"] == lessons
                            assert (writable/"experience/lessons.md").read_text() == lessons
                            assert (writable/"experience/ledger.md").read_text() == ledger
                            assert not list(readonly.iterdir())
                            _, refusal = await route("bots","experience_read",{"id":bot},foreign,True)
                            await pump({"op":"experienceClose"})
                            # Revoke the original file grant; the Worker must
                            # refuse rollback, even for an observed backup.
                            await route("settings","folder_access", {
                                "scope":"workspace","id":allowed.removeprefix("/knowledge/"),"writable":False})
                            denied, _ = await route("bots","experience_rollback", {
                                "id":bot,"backupId":backup},refused=True)
                            assert denied["error"]["code"] == "permission_denied"
                            assert (writable/"experience/lessons.md").read_text() == lessons
                            assert (writable/"experience/ledger.md").read_text() == ledger
                            await pump({"op":"botModel","model":"unobserved"},reject=True)
                            s = await pump({"op":"botModel","model":"fixture-model"})
                            assert entry(s)["model"] == "fixture-model"
                            assert entry(s)["paused"] is True and not entry(s)["runs"]
                            await pump({"op":"leave"})
                        finally:
                            driver.stdin.close()
                            assert await asyncio.wait_for(driver.wait(), 10) == 0
                        trace = audit.read_text().splitlines()
                        pid = p.process("agent").process.pid
                        assert not any(x.startswith("blocked ") for x in trace)
                        if native_path:
                            assert f"native_store {pid} {native_path}" in trace
                        else:
                            assert not any(x.startswith(f"native_store {pid} ") for x in trace)
                        output.write_text(json.dumps({
                            "native": bool(native_path), "routes": calls, "frameShapes": f["shapes"],
                            "exactLessonsRollback": True, "ledgerUntouched":True,
                            "dirtyModeSwitchRefused":True, "writableVirtualOnly":True,
                            "foreignRefusal":refusal, "revokedGrantRefused":True, "modelConfiguredWhilePaused":True,
                            "noModelToolRoutine":True, "audit":trace}, indent=2))
                        print("PASS real original Host/Worker native Bot model/experience folder/lessons+ledger edit, exact rollback and scope refusals; no model execution")
        finally:
            lock.close()


if __name__ == "__main__":
    asyncio.run(main())
