"""Module processes: one per module, official and third-party alike, each in its own Job Object.

The Host listens on a loopback port; each module process connects back and says who it is with the one-time token
it was started with. That connection is the module's identity from then on. A process that exits on its own is
started again; after ``FAILURES`` quick failures in a row the module is marked failed with the reason (the end of
its error output). Reloading a module is stopping its process and starting a new one.
"""

from __future__ import annotations

from kernel.retirement_evidence import note_local_delivery

import asyncio
import collections
import contextlib
import logging
import os
import secrets
import sys
import time
from collections.abc import Callable
from datetime import UTC, datetime
from pathlib import Path

from talyx_sdk import i18n, network_changes, wire
from talyx_sdk.contract import check_ready
from talyx_sdk.errors import ContractError
from talyx_sdk.i18n import t
from talyx_sdk.jobs import Job, spawn

from kernel.router import Endpoint, Router
from .native_catalog import NativeCatalog, NativeCatalogUnavailable
from .native_worker_fixture import NativeLaunch, NativeWorkerFixture, NativeWorkerUnavailable, _RECEIPT_SECONDS
from .native_restart_fixture import NativeRestartUnavailable
from .files import finish_before_cancel

log = logging.getLogger("talyx.modules")
FAILURES = 3
# A process that ran this long before exiting counts as having started fine.
STABLE_SECONDS = 30.0
LOG_BUFFER_LINES = 500
PROBLEM_TAIL_LINES = 40


class ModuleLogBuffer:
    """Bounded per-module log ring buffer with monotonic sequence numbers and UTC timestamps."""

    def __init__(self, maxlen: int = LOG_BUFFER_LINES):
        self.maxlen = maxlen
        self.seq = 0
        self.entries: collections.deque[tuple[int, str, str]] = collections.deque(maxlen=maxlen)

    def append(self, line: str) -> tuple[int, str, str]:
        self.seq += 1
        entry = (self.seq, datetime.now(UTC).isoformat(timespec="milliseconds").replace("+00:00", "Z"), line)
        self.entries.append(entry)
        return entry

    def tail(self, limit: int) -> tuple[int, list[tuple[int, str, str]]]:
        items = list(self.entries)
        if limit < len(items):
            items = items[-limit:]
        return self.seq, items


class ModuleEndpoint(Endpoint):
    """A module process's connection: frames it sends carry its identity; the workspace is what it says."""

    def __init__(self, process: ModuleProcess, writer: asyncio.StreamWriter, pid: int, *, framing=None):
        self.process = process
        self.module = process.module_id
        self.name = f"module:{self.module}"
        self.writer = writer
        self.framing=framing
        self.pid = pid  # The interpreter on this connection; a Windows venv launcher has a different PID.
        self._drain_lock = asyncio.Lock()

    def deliver(self, envelope: dict, body: bytes = b"") -> None:
        if not self.writer.is_closing():
            if self.framing is self.writer:
                self.framing.deliver_frame(envelope,body)
            else:
                self.writer.write(self.framing.encode(envelope,body) if self.framing is not None else wire.frame(envelope,body))
            note_local_delivery(self,envelope,True)
        else:
            note_local_delivery(self,envelope,False)

    async def flush(self, timeout: float = 1.0) -> None:
        async with self._drain_lock:
            if self.writer.is_closing():
                return
            try:
                await asyncio.wait_for(self.writer.drain(), timeout)
            except (ConnectionError, OSError, TimeoutError):
                return

    def caller(self, envelope: dict) -> dict:
        if "from" in envelope:
            raise ContractError("permission_denied", t("A module cannot say who is calling; the Host does"))
        workspace = envelope.get("ws")
        if workspace is not None:
            self.process.supervisor.check_workspace(workspace)
        return {"origin": "module", "module": self.module, "workspaceId": workspace}


class ModuleProcess:
    """One module's process over its lifetimes: started, ready, restarted, stopped."""

    supervisor: Supervisor | None = None
    module_id: str = ""

    def __init__(self, supervisor: Supervisor, module_id: str, directory: Path, package: str, entry: str,
                 contract: dict, python: str):
        self.supervisor, self.module_id, self.directory = supervisor, module_id, directory
        self.package, self.entry, self.contract, self.python = package, entry, contract, python
        self.state = "stopped"          # starting, ready, failed, stopped
        self.problem: str | None = None
        self.process: asyncio.subprocess.Process | None = None
        self.job: Job | None = None
        self.endpoint: ModuleEndpoint | None = None
        self.token: str | None = None
        self.ready_info: dict | None = None
        self.started_at = 0.0
        self.failures = 0
        self.output: collections.deque[str] = collections.deque(maxlen=LOG_BUFFER_LINES)
        self.wanted = False
        self.ready_event = asyncio.Event()
        self.watcher: asyncio.Task | None = None
        self.native_launch: NativeLaunch | None = None
        self.native_restart_slot: bytes | None = None
        self.activities: dict[str, dict] = {}

    async def start(self) -> None:
        self.wanted = True
        await self._launch()

    async def _launch(self) -> None:
        self.state, self.problem = "starting", None
        self.ready_event.clear()
        self.token = secrets.token_urlsafe(24)
        self.supervisor.tokens[self.token] = self
        root = self.supervisor.platform_root
        env = {**os.environ,
               # The platform's own code first, whatever else the interpreter would find (another checkout).
               "PYTHONPATH": os.pathsep.join([str(root), str(root / "sdk"), str(self.supervisor.import_root(self))]),
               "PYTHONUNBUFFERED": "1", "PYTHONIOENCODING": "utf-8",
               "TALYX_HOST": f"127.0.0.1:{self.supervisor.port}", "TALYX_TOKEN": self.token,
               "TALYX_MODULE": self.module_id, "TALYX_PACKAGE": self.package, "TALYX_ENTRY": self.entry,
               "TALYX_MODULE_DATA": str(self.supervisor.module_data / self.module_id),
               i18n.LANGUAGE_ENV: i18n.language(), **self.supervisor.environment}
        self.started_at = time.monotonic()
        fixture = self.supervisor.native_worker_fixture
        if fixture is None:
            self.process, self.job = await spawn(
                [self.python, "-B", "-X", "utf8", "-m", "talyx_sdk.process"], allow_breakaway=True, env=env, cwd=str(root),
                stdin=asyncio.subprocess.DEVNULL, stdout=asyncio.subprocess.PIPE, stderr=asyncio.subprocess.STDOUT)
        else:
            gate = self.native_launch = NativeLaunch()
            if fixture.restart_actor is not None and self.native_restart_slot is None:
                self.native_restart_slot = secrets.token_bytes(16)
            gate.task = asyncio.create_task(fixture.launch(self, gate=gate, env=env, cwd=str(root),
                stdin=asyncio.subprocess.DEVNULL, stdout=asyncio.subprocess.PIPE, stderr=asyncio.subprocess.STDOUT))
            try:
                # Cancellation must not abandon an OS child before its
                # original Job has been delivered to the provisional gate.
                await asyncio.shield(gate.task)
                self.process, self.job = gate.commit(self)
            except asyncio.CancelledError:
                if self.native_launch is gate:
                    self.wanted = False
                    self._revoke_native_launch(gate)
                    if self.supervisor.processes.get(self.module_id) in (None, self):
                        self.supervisor.router.provider_failed(self.module_id, NativeWorkerUnavailable())
                    self.supervisor.changed(self)
                try:
                    await finish_before_cancel(gate.abort())
                finally:
                    # Do not publish a completed stop before actual cleanup.
                    if self.native_launch is gate and gate.cleanup_task is not None and gate.cleanup_task.done():
                        if not gate.cleanup_task.cancelled() and gate.cleanup_task.exception() is None:
                            self.state = "stopped"
                        else:
                            self.state, self.problem = "failed", NativeWorkerUnavailable().message
                        self.supervisor.changed(self)
                raise
            except Exception:
                # Any unexpected selected boundary failure refuses launch
                # without exposing private exception details or falling back.
                exc = NativeWorkerUnavailable()
                if self.native_launch is gate:
                    # Explicit stop/reload may already have revoked this
                    # generation. Never mark a replacement failed or retry.
                    failed = self.wanted
                    self.wanted = False
                    self._revoke_native_launch(gate)
                    if failed:
                        self.state, self.problem = "failed", exc.message
                        if self.supervisor.processes.get(self.module_id) in (None, self):
                            self.supervisor.router.provider_failed(self.module_id, exc)
                        self.supervisor.changed(self)
                await finish_before_cancel(gate.abort())
                return
            self.watcher = asyncio.create_task(self._watch(self.process))
            # One synchronous commit: original process/Job and watcher
            # installed before pending authenticated hello can enter serve.
            gate.admission.set()
            return
        self.watcher = asyncio.create_task(self._watch(self.process))

    def _revoke_native_launch(self, gate: NativeLaunch) -> None:
        gate.revoke()
        if self.native_launch is gate:
            if self.supervisor.tokens.get(self.token) is self:
                self.supervisor.tokens.pop(self.token, None)
            self.token = None

    def _refuse_native_hello(self, gate: NativeLaunch) -> None:
        # Authentication remains original; this only constrains selected
        # admission to the exact current OS-child receipt.
        if self.native_launch is not gate or gate.revoked.is_set() or not self.wanted:
            return
        self._revoke_native_launch(gate)
        self.wanted = False
        exc = NativeWorkerUnavailable()
        self.state, self.problem = "failed", exc.message
        if self.supervisor.processes.get(self.module_id) is self:
            self.supervisor.router.provider_failed(self.module_id, exc)
        self.supervisor.changed(self)
        if gate.committed:
            asyncio.create_task(self.stop())

    async def _watch(self, process: asyncio.subprocess.Process) -> None:
        tail = b""
        while chunk := await process.stdout.read(8192):
            lines = (tail + chunk).split(b"\n")
            tail = lines.pop()[-8192:]
            for raw in lines:
                self._log_line(raw[-8192:])
        if tail:
            self._log_line(tail)
        code = await process.wait()
        if process is not self.process:
            return
        gate = self.native_launch
        self._gone(stopped=not self.wanted)
        if not self.wanted:
            if gate is not None:
                await gate.retire_actor()
            return
        ran = time.monotonic() - self.started_at
        expected = 0 if ran > STABLE_SECONDS else self.failures + 1
        decision = None
        if gate is not None and gate.restart_actor is not None:
            try:
                if not gate.committed or not gate.actor_registered or gate.receipt is None or gate.receipt.generation != gate.generation:
                    raise NativeRestartUnavailable()
                # Actor owns generation/failure budget and actual timer;
                # original elapsed/expected only guard exact eligibility.
                decision = await gate.restart_actor.exited(gate.restart_slot, gate.generation, ran, expected)
            except NativeRestartUnavailable:
                self._refuse_native_restart(gate)
                return
            self.failures = decision.failures
        else:
            self.failures = expected
        if self.failures >= FAILURES:
            self.state = "failed"
            tail_lines = list(self.output)[-PROBLEM_TAIL_LINES:]
            summary = self._redact("\n".join(tail_lines))
            self.problem = f"Exited with code {code} {self.failures} times in a row:\n" + summary
            log.error("%s could not start: %s", self.module_id, self.problem)
            self.supervisor.router.provider_failed(
                self.module_id,
                ContractError("unavailable", t("{module_id} could not start: {problem}",
                                               module_id=self.module_id, problem=self.problem)),
            )
            self.supervisor.changed(self)
            return
        log.warning("%s exited with code %s; starting it again", self.module_id, code)
        if decision is not None:
            try:
                due = await gate.restart_actor.wait_due(decision)
            except NativeRestartUnavailable:
                self._refuse_native_restart(gate)
                return
            # Never accept a due event as launch authorization. The
            # original Host still owns this exact exited generation,
            # original wanted/current process/slot, and fresh launch token.
            if (due and self.wanted and self.process is process and process.returncode is not None
                    and self.native_launch is gate and gate.committed and gate.receipt is not None
                    and gate.receipt.generation == gate.generation
                    and self.supervisor.processes.get(self.module_id) is self):
                await self._launch()
            elif self.wanted and self.native_launch is gate:
                self._refuse_native_restart(gate)
        else:
            await asyncio.sleep(min(0.2 * 2 ** self.failures, 2.0))
            if self.wanted and self.process is process:
                await self._launch()

    def _refuse_native_restart(self, gate: NativeLaunch) -> None:
        if (self.native_launch is not gate or not self.wanted
                or self.supervisor.processes.get(self.module_id) is not self):
            return
        self.wanted = False
        exc = NativeRestartUnavailable()
        self.state, self.problem = "failed", exc.message
        self.supervisor.router.provider_failed(self.module_id, exc)
        self.supervisor.changed(self)
        gate.begin_retire_actor()

    def _redact(self, text: str) -> str:
        if self.supervisor is None:
            return text
        redacted = self.supervisor.redact_text(self.module_id, text)
        return redacted if isinstance(redacted, str) else text

    def _log_line(self, raw: bytes) -> None:
        line = self._redact(raw.decode("utf-8", "replace").rstrip())
        if self.supervisor is not None:
            self.supervisor.record_log(self.module_id, line)
        self.output.append(line)
        if sys.stderr is not None:
            with contextlib.suppress(OSError, ValueError):
                print(line, file=sys.stderr, flush=True)

    def _disconnected(self, *, stopped: bool) -> None:
        """The process's connection is gone: from now on calls wait for the next start (or fail, when stopped)
        instead of going into a connection nobody reads."""
        self.supervisor.router.provider_gone(self.module_id, self.endpoint, stopped=stopped)
        self.endpoint.writer.close()
        self.endpoint = None
        self.state = "stopped" if stopped else "starting"
        self.ready_event.clear()
        self.supervisor.changed(self)

    def _gone(self, *, stopped: bool) -> None:
        if self.native_launch is not None:
            self._revoke_native_launch(self.native_launch)
            self.native_launch.close_stop()
        if self.token:
            self.supervisor.tokens.pop(self.token, None)
        if self.endpoint is not None:
            self._disconnected(stopped=stopped)
        if self.job is not None:
            self.job.close()
            self.job = None
        self.activities.clear()
        self.state = "stopped" if stopped else "starting"
        self.supervisor.changed(self)

    async def stop(self) -> None:
        """Stop on purpose: callers waiting for it get ``unavailable``, nothing restarts it. A module that failed
        activation stays failed, with its reason."""
        self.wanted = False
        failed = self.state == "failed"
        gate = self.native_launch
        if gate is not None and gate.committed:
            gate.begin_retire_actor()
            self._revoke_native_launch(gate)
        if gate is not None and not gate.committed:
            self._revoke_native_launch(gate)
            if self.supervisor.processes.get(self.module_id) in (None, self):
                self.supervisor.router.provider_failed(self.module_id, NativeWorkerUnavailable())
            try:
                await finish_before_cancel(gate.abort())
            except asyncio.CancelledError:
                # Pending stop cancellation is returned only after the
                # single owned cleanup finishes. Publish that outcome.
                if gate.cleanup_task is not None and gate.cleanup_task.done() and not gate.cleanup_task.cancelled() and gate.cleanup_task.exception() is None:
                    self.state = "failed" if failed else "stopped"
                else:
                    self.state, self.problem = "failed", NativeWorkerUnavailable().message
                self.supervisor.changed(self)
                raise
            except NativeWorkerUnavailable:
                self.state, self.problem = "failed", NativeWorkerUnavailable().message
                self.supervisor.changed(self)
                raise
        process = self.process
        if process is not None and process.returncode is None:
            if gate is not None and gate.committed:
                await finish_before_cancel(gate.stop_owned(self))
            else:
                self.job.terminate() if self.job else process.kill()
                await process.wait()
        if self.watcher is not None:
            await asyncio.gather(self.watcher, return_exceptions=True)
        if self.endpoint is not None or self.job is not None:
            self._gone(stopped=True)
        if gate is not None and gate.actor_registered:
            await finish_before_cancel(gate.retire_actor())
        self.state = "failed" if failed else "stopped"
        self.supervisor.changed(self)

    async def restart(self) -> None:
        """Kill the process now (stuck or misbehaving); it starts again like after a crash."""
        if self.native_launch is not None and not self.native_launch.committed:
            await self.stop()
            return
        if self.job is not None:
            self.job.terminate()
        elif self.process is not None:
            self.process.kill()

    # ── the connection ───────────────────────────────────────────────────

    async def serve(self, reader: asyncio.StreamReader, writer: asyncio.StreamWriter, pid: int, *, framing=None) -> None:
        endpoint = ModuleEndpoint(self, writer, pid, framing=framing)
        registry=self.supervisor.router.native_registry
        if registry is not None:
            from kernel.native_registry import RegistryUnavailable
            try:
                if (self.native_launch is None or framing is None or framing is not self.native_launch.framing
                        or not self.native_launch.admits(self,pid) or not framing.can_bind):
                    raise RegistryUnavailable()
                framing.bind_registry_key(registry.register(endpoint,self.module_id))
            except (RegistryUnavailable,ConnectionError):
                registry.retire(endpoint)
                writer.close()
                if self.native_launch is not None:self._refuse_native_hello(self.native_launch)
                return
        self.endpoint=endpoint
        if self.supervisor.on_connected is not None:
            try:self.supervisor.on_connected(self)
            except BaseException:
                if framing is not None:
                    try:
                        if self.endpoint is endpoint:self._disconnected(stopped=not self.wanted)
                    finally:framing.close()
                raise
        router = self.supervisor.router
        try:
            while True:
                try:
                    envelope, body = await (framing.read_frame() if framing is not None else wire.read_frame(reader))
                except (asyncio.IncompleteReadError, ConnectionError):
                    return
                if registry is not None and (self.endpoint is not endpoint or not registry.known(endpoint)
                        or framing.registry_key!=registry.key(endpoint)):
                    return
                kind = envelope.get("t")
                try:
                    if kind == "ready":
                        self._ready(wire.decode(body))
                    elif kind == "failed":
                        self.problem = wire.decode(body)["message"]
                    elif kind == "pac_failure":
                        network_changes.pac_failures.add(wire.decode(body))
                    elif kind == "activity":
                        self.activities[envelope["activity"]] = {"id": envelope["activity"], "workspaceId": envelope["ws"],
                                                                 **wire.decode(body)}
                        self.supervisor.changed(self)
                    elif kind == "activity_progress":
                        activity = self.activities.get(envelope["activity"])
                        if activity is not None:
                            activity["progress"] = wire.decode(body)
                            self.supervisor.on_module_frame(self, envelope, body)
                    elif kind == "activity_end":
                        activity = self.activities.pop(envelope["activity"], None)
                        if activity is not None:
                            router.publish({"module": "platform"}, "platform.activity.ended", wire.encode({
                                "workspaceId": activity["workspaceId"], "module": self.module_id,
                                "activityId": activity["id"], "callId": activity["callId"],
                                "openTarget": activity["openTarget"], "result": envelope["outcome"],
                                **({"summary": wire.decode(body)} if body and body != b"null" else {}),
                            }))
                            self.supervisor.changed(self)
                    elif kind in ("task_progress", "task_end", "done"):
                        self.supervisor.on_module_frame(self, envelope, body)
                    else:
                        router.receive(endpoint, envelope, body)
                except ContractError as exc:
                    if "id" in envelope and kind in ("call", "sub"):
                        endpoint.deliver({"t": "error", "id": envelope["id"], "err": exc.to_dict()})
                    else:
                        log.warning("%s sent a frame that was refused: %s", self.module_id, exc.message)
                except Exception:  # noqa: BLE001 - isolate unexpected frame errors so the pipe loop stays alive
                    log.exception("%s failed while handling frame %r", self.module_id, kind)
        finally:
            try:
                if self.endpoint is endpoint:
                    self._disconnected(stopped=not self.wanted)
            finally:
                if framing is not None:framing.close()

    def _ready(self, info: dict) -> None:
        native = self.supervisor.native_catalog
        if native is None:
            problems = check_ready(self.contract, info)
        else:
            try:
                problems = native.check_ready(self.contract, info)
                # Independently reject a false successful or incorrect native
                # declaration result before process/route admission. Original
                # SDK remains the final activation guard, not a fallback.
                if problems != check_ready(self.contract, info):
                    raise NativeCatalogUnavailable()
            except (NativeCatalogUnavailable, TypeError, KeyError, ValueError):
                problems = ["Selected native readiness declaration check unavailable or malformed; no Python fallback"]
        if problems:
            # Activation fails: what runs must be what the contract says.
            self.wanted = False
            self.state, self.problem = "failed", "The running code does not match the contract:\n" + "\n".join(problems)
            log.error("%s: %s", self.module_id, self.problem)
            asyncio.get_running_loop().create_task(self.stop())
            self.supervisor.changed(self)
            return
        self.ready_info = info
        self.state = "ready"
        self.ready_event.set()
        if self.supervisor.router.native_registry is None:
            self.supervisor.router.provider_ready(self.module_id, self.endpoint)
        else:
            from kernel.native_registry import RegistryUnavailable
            try:self.supervisor.router.provider_ready(self.module_id,self.endpoint)
            except RegistryUnavailable:
                self.ready_event.clear()
                self._refuse_native_hello(self.native_launch)
        self.supervisor.changed(self)


async def wait_process_ready(process: ModuleProcess, timeout: float = 30.0) -> tuple[bool, str | None]:
    """Wait until ``process`` reaches ``ready`` or ``failed``, or until ``timeout`` seconds elapse."""
    deadline = time.monotonic() + timeout
    while True:
        if process.state == "ready":
            return True, None
        if process.state == "failed":
            return False, process.problem or t("The module failed to start.")
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            return False, process.problem or t("The module did not become ready within {seconds} s.", seconds=int(timeout))
        try:
            await asyncio.wait_for(process.ready_event.wait(), min(remaining, 0.2))
        except TimeoutError:
            continue


class Supervisor:
    def __init__(self, router: Router, platform_root: Path, check_workspace: Callable[[str], None],
                 on_change: Callable[[ModuleProcess], None], on_module_frame: Callable,
                 on_connected: Callable[[ModuleProcess], None] | None = None,
                 redactor: Callable[[str, str], str] | None = None,
                 native_catalog: NativeCatalog | None = None,
                 native_worker_fixture: NativeWorkerFixture | None = None):
        self.router, self.platform_root, self.check_workspace = router, platform_root, check_workspace
        self.changed, self.on_module_frame, self.on_connected = on_change, on_module_frame, on_connected
        self._redactor = redactor
        self.native_catalog = native_catalog
        self.native_worker_fixture = native_worker_fixture
        self.processes: dict[str, ModuleProcess] = {}
        self.log_buffers: dict[str, ModuleLogBuffer] = {}
        self.tokens: dict[str, ModuleProcess] = {}
        self.environment: dict[str, str] = {}
        """Set for every module process (the platform's shared folder)."""
        self.module_data = Path()
        """Where each module's data folder is (``<this>/<module id>``, as ``platform.storage.directories`` gives it)."""
        self.server: asyncio.Server | None = None
        self.port = 0

    def import_root(self, process: ModuleProcess) -> Path:
        """The directory to import the module's package from (``package`` may be dotted)."""
        return process.directory.parents[process.package.count(".")]

    async def listen(self) -> None:
        if self.native_worker_fixture is not None and self.native_worker_fixture.native_socket:
            from kernel.native_socket import RawListener
            self.server=RawListener(self._raw_connected)
        else:
            self.server = await asyncio.start_server(self._connected, "127.0.0.1", 0, limit=2 ** 26)
        self.port = self.server.sockets[0].getsockname()[1]

    async def _connected(self, reader: asyncio.StreamReader, writer: asyncio.StreamWriter) -> None:
        wire.tune(writer)
        try:
            envelope, _ = await asyncio.wait_for(wire.read_frame(reader), 30)
        except (TimeoutError, asyncio.IncompleteReadError, ConnectionError):
            writer.close()
            return
        try:
            authorized=await self._authorize_hello(envelope)
        except asyncio.CancelledError:
            writer.close()
            raise
        if authorized is None:
            writer.close()
            return
        process,pid,gate=authorized
        framing=None
        if self.native_worker_fixture is not None:
            try:
                framing=self.native_worker_fixture.create_framing(process,gate,pid,reader,writer)
            except (ContractError,OSError,ValueError,AttributeError):
                process._refuse_native_hello(gate)
                writer.close()
                return
        await process.serve(reader, writer, pid, framing=framing)

    async def _authorize_hello(self,envelope):
        process = self.tokens.pop(envelope.get("token", ""), None) if envelope.get("t") == "hello" else None
        if process is None or envelope.get("module") != process.module_id:
            if process is not None and process.native_launch is not None:
                process._refuse_native_hello(process.native_launch)
            log.warning("Refused a module connection with an unknown token")
            return None
        pid = envelope.get("pid")
        if type(pid) is not int or pid <= 0:
            if process.native_launch is not None:
                process._refuse_native_hello(process.native_launch)
            log.warning("Refused %s connection without a valid process ID", process.module_id)
            return None
        gate=None
        if self.native_worker_fixture is not None:
            gate = process.native_launch
            if gate is None:
                return None
            gate.hello_pid = pid
            gate.hello_seen.set()
            try:
                await asyncio.wait_for(gate.admission.wait(), _RECEIPT_SECONDS + 1)
            except TimeoutError:
                process._refuse_native_hello(gate)
                return None
            except asyncio.CancelledError:
                process._refuse_native_hello(gate)
                raise
            if not gate.admits(process, pid):
                process._refuse_native_hello(gate)
                return None
        return process,pid,gate

    async def _raw_connected(self,sock):
        from kernel.native_socket import ExactHelloReader
        import socket
        conn=None
        try:
            sock.setsockopt(socket.SOL_SOCKET,socket.SO_SNDBUF,wire.SOCKET_BUFFER)
            sock.setsockopt(socket.SOL_SOCKET,socket.SO_RCVBUF,wire.SOCKET_BUFFER)
            sock.setsockopt(socket.IPPROTO_TCP,socket.TCP_NODELAY,1)
            reader=ExactHelloReader(sock)
            envelope,_=await asyncio.wait_for(wire.read_frame(reader),30)
            if type(envelope) is not dict or type(envelope.get("token")) is not str:return
            authorized=await self._authorize_hello(envelope)
            if authorized is None:return
            process,pid,gate=authorized
            try:
                conn=self.native_worker_fixture.create_socket(process,gate,pid,sock)
            except (ContractError,OSError,ValueError,AttributeError,ConnectionError):
                process._refuse_native_hello(gate)
                return
            await process.serve(None,conn,pid,framing=conn)
        except (TimeoutError,asyncio.IncompleteReadError,ConnectionError,ValueError,OSError):
            return
        finally:
            if conn is not None:conn.close()
            if sock.fileno()>=0:asyncio.get_running_loop().remove_reader(sock.fileno())
            sock.close() # detached socket has no fd


    def redact_text(self, module_id: str, text: str) -> str:
        return self._redactor(module_id, text) if self._redactor is not None else text

    def record_log(self, module_id: str, line: str) -> None:
        buf = self.log_buffers.get(module_id)
        if buf is None:
            buf = self.log_buffers[module_id] = ModuleLogBuffer()
        buf.append(line)

    def read_logs(self, module_id: str, tail: int = 200) -> tuple[int, list[tuple[int, str, str]]]:
        buf = self.log_buffers.get(module_id)
        if buf is None:
            return 0, []
        return buf.tail(tail)

    def add(self, process: ModuleProcess) -> None:
        self.processes[process.module_id] = process

    async def stop_all(self) -> None:
        if self.native_worker_fixture is not None and self.native_worker_fixture.native_socket:
            async def retire():
                try:
                    await asyncio.gather(*(process.stop() for process in self.processes.values()), return_exceptions=True)
                finally:
                    if self.server is not None:
                        self.server.close()
                        await self.server.wait_closed()
            # Original stop authority remains. Cancellation cannot return
            # with the selected raw listener or its owned fd tasks still live.
            await finish_before_cancel(retire())
            return
        await asyncio.gather(*(process.stop() for process in self.processes.values()), return_exceptions=True)
        if self.server is not None:
            self.server.close()
