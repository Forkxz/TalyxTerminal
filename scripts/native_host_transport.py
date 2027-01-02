"""Pinned Linux Rust ASGI transport for the private disposable product only.

No second listener or proxy: the selected server takes the original prebound
socket once. The original ASGI application remains sole route/session/ACL
authority. The upstream embedded server interface is experimental and this
adapter is deliberately tied to the exact checked wheel.
"""
from __future__ import annotations

import asyncio
import hashlib
import importlib
import json
import os
from pathlib import Path, PurePosixPath
import stat
import sys
import threading
import zipfile

VERSION = "2.8.10"
WHEEL = "granian-2.8.10-cp312-cp312-manylinux2014_x86_64.manylinux_2_17_x86_64.whl"
WHEEL_SHA = "2de2011db782708d26c929853fc622c9ab2f6b2e01f2c700116cea07126bc1ba"
NATIVE = "granian/_granian.cpython-312-x86_64-linux-gnu.so"
NATIVE_SHA = "0b99581f3bceb40f080c9919529cc6fd97655c50a25cf67495841f966acb39f9"

def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()

def freeze(profile, wheel):
    if wheel.name != WHEEL or digest(wheel) != WHEEL_SHA:
        raise RuntimeError("Exact native Host ASGI wheel required")
    target = profile / "native-host-transport.whl"
    target.write_bytes(wheel.read_bytes())
    if digest(target) != WHEEL_SHA:
        raise RuntimeError("Native Host wheel changed during freeze")
    return {"name": "granian", "version": VERSION, "wheel": WHEEL, "wheelSha256": WHEEL_SHA,
            "nativeSha256": NATIVE_SHA}

def load(profile):
    """Only the exact pinned artifact from the fresh owned private profile."""
    if sys.platform != "linux" or sys.version_info[:2] != (3, 12) or os.uname().machine != "x86_64":
        raise RuntimeError("Native Host transport requires Linux x86_64 CPython 3.12")
    wheel = profile / "native-host-transport.whl"
    if digest(wheel) != WHEEL_SHA or "granian" in sys.modules:
        raise RuntimeError("Native Host wheel identity unavailable")
    dest = profile / "host-transport"
    dest.mkdir(mode=0o700)
    with zipfile.ZipFile(wheel) as archive:
        seen = set()
        for info in archive.infolist():
            path = PurePosixPath(info.filename)
            if (path.is_absolute() or not path.parts or ".." in path.parts
                    or path.parts[0] not in {"granian", "granian-2.8.10.dist-info"}
                    or info.filename in seen or stat.S_ISLNK(info.external_attr >> 16)
                    or info.file_size > 25 * 1024 * 1024):
                raise RuntimeError("Unexpected pinned wheel member")
            seen.add(info.filename)
            if info.is_dir():
                continue
            target = dest.joinpath(*path.parts)
            target.parent.mkdir(parents=True, exist_ok=True)
            with target.open("xb") as out:
                out.write(archive.read(info))
    if digest(dest / NATIVE) != NATIVE_SHA:
        raise RuntimeError("Native Host binary digest mismatch")
    sys.path.insert(0, str(dest))
    native = importlib.import_module("granian._granian")
    if Path(native.__file__).resolve() != (dest / NATIVE).resolve() or native.__version__ != VERSION:
        raise RuntimeError("Unexpected native Host module")
    return dest / NATIVE

class NativeHostServer:
    def __init__(self, app, port, ui_url, profile, prepare, idle):
        from host.server import HostRequests
        self.native = load(profile)
        self.requests = HostRequests(app)
        self.profile, self.port, self.ui_url = profile, port, ui_url
        self.prepare, self.idle = prepare, idle
        self.exiting = threading.Event()
        self.started = self.seeded = False

    @property
    def should_exit(self):
        return self.exiting.is_set()

    @should_exit.setter
    def should_exit(self, value):
        if value:
            self.exiting.set()

    def run(self, sockets):
        if len(sockets) != 1 or sockets[0].getsockname() != ("127.0.0.1", self.port):
            raise RuntimeError("Exact owned loopback listener required")
        asyncio.run(self.serve(sockets[0]))

    async def serve(self, reserved):
        from granian.server.embed import Server
        from granian.constants import Interfaces, HTTPModes
        from granian.net import SocketHolder
        import signal
        ready = asyncio.Event()
        parent = self
        inode = os.fstat(reserved.fileno()).st_ino
        identity = f"socket:[{inode}]"
        adopted = False
        fd = None
        observations = {"http": 0, "websocket": 0}
        async def app(scope, receive, send):
            async def send_message(message):
                await send(message)
                if message["type"] == "lifespan.startup.complete":
                    ready.set()
            if scope["type"] in observations:
                observations[scope["type"]] += 1
            await self.requests(scope, receive, send_message if scope["type"] == "lifespan" else send)

        class OwnedServer(Server):
            # Exact upstream v2.8.10 Linux embedded SocketHolder(fd,uds,backlog)
            # accepts the fd without rebinding. Rust owns the adopted listener.
            def _init_shared_socket(self):
                nonlocal adopted, fd
                if adopted or reserved.getsockname() != ("127.0.0.1", parent.port):
                    raise RuntimeError("Duplicate or foreign listener adoption")
                reserved.setblocking(False)
                fd = reserved.detach()
                self._shd = SocketHolder(fd, False, 128)
                self._ssp = None
                self._sfd = self._shd.get_fd()
                if self._sfd != fd or os.readlink(f"/proc/self/fd/{fd}") != identity:
                    raise RuntimeError("Native listener receipt mismatch")
                adopted = True

        transport = OwnedServer(app, address="127.0.0.1", port=self.port, interface=Interfaces.ASGI,
                                http=HTTPModes.http1, runtime_threads=1, websockets=True, log_access=False)
        loop = asyncio.get_running_loop()
        for sig in (signal.SIGINT, signal.SIGTERM):
            loop.add_signal_handler(sig, self.exiting.set)
        task = asyncio.create_task(transport.serve())
        waiter = asyncio.create_task(ready.wait())
        watcher = None
        clean = False
        try:
            done, _ = await asyncio.wait({task, waiter}, timeout=45, return_when=asyncio.FIRST_COMPLETED)
            if task in done or waiter not in done or not adopted:
                raise RuntimeError("Original lifespan/native listener startup failed")
            self.started = True
            watcher = await self.prepare(self)
            await self.idle(self, task)
            if task.done() and not self.should_exit:
                raise RuntimeError("Native transport terminated unexpectedly")
        finally:
            waiter.cancel()
            await asyncio.gather(waiter, return_exceptions=True)
            if watcher is not None:
                watcher.cancel()
                await asyncio.gather(watcher, return_exceptions=True)
            self.requests.stop()
            transport.stop()
            await asyncio.wait_for(task, timeout=5)
            clean = not self.requests.pending
            for sig in (signal.SIGINT, signal.SIGTERM):
                loop.remove_signal_handler(sig)
            # Exactly the inherited inode must disappear after Rust shutdown.
            # A reused fd number is not the old listener and is not closed.
            retained = []
            for entry in Path("/proc/self/fd").iterdir():
                try:
                    if os.readlink(entry) == identity:
                        retained.append(entry.name)
                except FileNotFoundError:
                    pass
            if retained or not clean:
                raise RuntimeError("Native listener or original ASGI task retained")
            (self.profile / "native-host-transport-proof.json").write_text(json.dumps({
                "version": VERSION, "nativeSha256": digest(self.native), "pid": os.getpid(),
                "listenerInode": inode, "singleAdoption": adopted, "listenerRetired": not retained,
                "originalRequestsRetired": clean, "originalLifespanStarted": self.started,
                "originalDemoSeeded": self.seeded, "httpScopes": observations["http"],
                "websocketScopes": observations["websocket"]
            }))
