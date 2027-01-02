"""Explicit Linux developer-only native Shell preview on a fresh disposable Host.

This is not an installer, a production desktop connection or a network sandbox.
The existing Python Host and existing native binary run as owned child processes.
"""
from __future__ import annotations

import argparse
import contextlib
import hashlib
import importlib.metadata
import json
import os
from pathlib import Path
import select
import shutil
import re
import signal
import secrets
import socket
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.request

ROOT = Path(__file__).resolve().parents[1]
CRATE = ROOT / "crates" / "talyx_native_shell"
SCRIPT = Path(__file__).resolve()
from native_shell_demo import MODES


def hash_file(path: Path) -> str:
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def child_environment(profile: Path) -> dict[str, str]:
    # No inherited provider/API tokens, proxy settings, TALYX paths, PYTHONPATH
    # or user-home configuration. Retain only the explicit desktop display.
    env = {key: os.environ[key] for key in (
        "PATH", "LANG", "LC_ALL", "LC_CTYPE", "DISPLAY", "XAUTHORITY",
        "WAYLAND_DISPLAY", "XDG_RUNTIME_DIR", "LIBGL_ALWAYS_SOFTWARE",
    ) if key in os.environ}
    # XDG_RUNTIME_DIR is needed only for the chosen Wayland display socket;
    # remaining XDG paths and HOME are private, never the user's profile.
    env.update(HOME=str(profile / "home"), XDG_CONFIG_HOME=str(profile / "config"),
               XDG_DATA_HOME=str(profile / "xdg-data"), XDG_CACHE_HOME=str(profile / "cache"),
               TMPDIR=str(profile / "tmp"), PYTHONPATH=str(ROOT / "sdk") + os.pathsep + str(ROOT),
               PYTHONNOUSERSITE="1", PYTHONDONTWRITEBYTECODE="1", TALYX_NO_AUTO_LAUNCH="1")
    for key in ("HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_CACHE_HOME", "TMPDIR"):
        Path(env[key]).mkdir(mode=0o700, exist_ok=True)
    return env


def host_child(profile: Path, socket_fd: int, identity_fd: int, mode: str | None = None, native_runtime=False, composed=False, native_transport=False, native_workspace_storage=False, native_settings=False, native_records=False) -> int:
    """Internal child entry, accepts only parent's private profile and bound fd."""
    from host.app import Host, HostConfig
    from host.instance import HostInstance
    from host.secrets import MemorySecrets
    from host.server import HostServer, create_app

    if profile.stat().st_uid != os.getuid() or profile.stat().st_mode & 0o077:
        raise RuntimeError("Expected an owner-private disposable profile")
    data = profile / "host-data"
    data.mkdir(mode=0o700)  # Must be NEW; no profile reuse.
    with socket.socket(fileno=socket_fd) as reserved:
        address, port = reserved.getsockname()
        if address != "127.0.0.1" or not port:
            raise RuntimeError("Only the reserved loopback socket is allowed")
        origin = f"http://127.0.0.1:{port}/"
        instance = HostInstance(data)
        # No desktop token is obtained or issued. Existing browser-Origin
        # handshake and Host-assigned bridge session are unchanged.
        instance.acquire({"port": port, "uiUrl": origin})
        repository=settings_store=records_store=None
        try:
            if mode:
                from native_shell_demo import prepare, seed
                official = prepare(profile, data, mode, composed=composed)
                only = set(MODES[mode][0])
            else:
                official = ROOT / "modules"
                only = set()
            fixture=runtime_proof=None
            if native_runtime:
                if mode!="native-plugins":raise RuntimeError("Rust runtime requires exact disposable product")
                from native_product_runtime import create,Proof
                fixture=create(profile)
            if native_workspace_storage:
                from host.native_workspace_repository import Repository
                repository=Repository(profile,instance)
            if native_settings:
                from host.native_host_settings import NativeSettings
                settings_store=NativeSettings(profile,instance)
            if native_records:
                from host.native_host_records import NativeRecords
                records_store=NativeRecords(profile,instance)
            host = Host(HostConfig(data_dir=data, user_dir=data, port=port, ui_url=origin,
                                   official_root=official, only=only, desktop=False, desktop_token=None,
                                   secrets_store=MemorySecrets(), signal_port=-1,native_worker_fixture=fixture,
                                   native_workspace_repository=repository,native_host_settings=settings_store,native_host_records=records_store))
            if fixture is not None:runtime_proof=Proof(host,fixture,profile,composed=composed)
            def write_identity(extra=None):
                with os.fdopen(identity_fd, "wb") as identity:
                    payload={"pid":os.getpid(),"instance":host.instance,"port":port}
                    if extra is not None: payload.update(extra)
                    identity.write(json.dumps(payload).encode()+b"\n")
            if mode:
                app=create_app(host)
                layout_authority=None
                product_guard=None
                if mode=="workspace":
                    from native_layout_demo import install
                    layout_authority={"ticket":secrets.token_hex(32)}
                    rollback_probe=(profile/"layout-rollback-probe.txt") if os.environ.get("TALYX_NATIVE_LAYOUT_ROLLBACK_TEST")=="yes" else None
                    install(app,host,layout_authority,rollback_probe=rollback_probe)
                elif mode=="native-plugins":
                    from native_product_demo import ProductGuard,install
                    product_guard=ProductGuard(host,profile,secrets.token_hex(32))
                    install(app,host,product_guard)
                import asyncio
                async def seed_demo(self):
                    watcher=None
                    async def watch_runtime():
                        while True:
                            try:runtime_proof.sample()
                            except Exception as exc:
                                runtime_proof.error=type(exc).__name__
                                self.should_exit=True
                                return
                            await asyncio.sleep(.2)
                    try:
                        result=await seed(host,profile,data,mode)
                        if runtime_proof is not None:
                            runtime_proof.sample()
                            if not runtime_proof.generations:raise RuntimeError("Actual native runtime worker ownership missing")
                            watcher=asyncio.create_task(watch_runtime())
                        if layout_authority is not None:
                            saved=await host.workspaces.load(result["snapshot"])
                            layout_authority["scope"]={"snapshot":result["snapshot"],"revision":result["revision"],
                                "workspace":saved["workspaceId"],"name":saved["name"]}
                            write_identity({"demo":mode,**result,"layoutTicket":layout_authority["ticket"]})
                        elif product_guard is not None:
                            saved=await host.workspaces.load(result["snapshot"])
                            product_guard.scope={"snapshot":result["snapshot"],"revision":result["revision"],"workspace":saved["workspaceId"]}
                            write_identity({"demo":mode,**result,"layoutTicket":product_guard.ticket})
                        else:write_identity({"demo":mode,**result})
                        self.seeded=True
                    except Exception as exc:
                        # The caller gets no ready identity. Keep only a
                        # bounded local log; never put route secrets on pipe.
                        print(f"Disposable demo setup failed: {type(exc).__name__}: {str(exc)[:500]}",flush=True)
                        self.should_exit=True
                    return watcher
                async def native_idle(self, task):
                    while not self.should_exit and not task.done():
                        await asyncio.sleep(.05)
                class DemoServer(HostServer):
                    seeded=False
                    async def main_loop(self):
                        watcher=await seed_demo(self)
                        try:await super().main_loop()
                        finally:
                            if watcher is not None:
                                watcher.cancel();await asyncio.gather(watcher,return_exceptions=True)
                if native_transport:
                    from native_host_transport import NativeHostServer
                    server=NativeHostServer(app,port,origin,profile,seed_demo,native_idle)
                else:
                    server=DemoServer(app,port,origin)
            else:
                server=HostServer(create_app(host),port,origin)
            # Parent death/close is fail-closed for the Host even if the
            # launcher disappears. Original HostServer handles graceful exit.
            def watch_parent():
                while os.read(0, 4096):
                    pass
                server.should_exit = True
            threading.Thread(target=watch_parent, daemon=True).start()
            if not mode:
                write_identity()
            server.run(sockets=[reserved])
            if runtime_proof is not None:
                runtime_proof.write(True)
                if runtime_proof.error or fixture._runtime.handle is not None or fixture._runtime.sockets or fixture._runtime.claims:
                    raise RuntimeError("Original Host native runtime retirement incomplete")
            return 0 if server.started and (not mode or server.seeded) else 1
        finally:
            try:
                try:
                    if records_store is not None:records_store.close()
                    if settings_store is not None:settings_store.close()
                finally:
                    if repository is not None:repository.close()
            finally:instance.close()


def stop(child: subprocess.Popen | None) -> int | None:
    if child is None:
        return None
    if child.stdin is not None:
        with contextlib.suppress(OSError):
            child.stdin.close()
    if child.poll() is None:
        try:
            return child.wait(timeout=2)
        except subprocess.TimeoutExpired:
            with contextlib.suppress(ProcessLookupError):
                os.killpg(child.pid, signal.SIGTERM)
        try:
            return child.wait(timeout=8)
        except subprocess.TimeoutExpired:
            with contextlib.suppress(ProcessLookupError):
                os.killpg(child.pid, signal.SIGKILL)
            return child.wait(timeout=3)
    return child.returncode


class OwnedWorkers:
    """Linux pidfd handles of descendants of our actual Host child only.

    Original workers are in their own process groups and normally stop on
    Host EOF. If needed, a pidfd can stop the exact still-live descendant
    without targeting a reused PID or another user's process.
    """
    def __init__(self, child):
        import psutil
        self.root=psutil.Process(child.pid)
        self._psutil=psutil
        self.handles={}
        self.lock=threading.Lock()
        self.done=threading.Event()
        self.thread=threading.Thread(target=self.watch,daemon=True)
        self.thread.start()

    def collect(self):
        with self.lock:
            try:
                children=self.root.children(recursive=True) if self.root.is_running() else []
            except self._psutil.Error:
                children=[]
            for process in children:
                fd=None
                try:
                    created=process.create_time()
                    identity=(process.pid,created)
                    if identity in self.handles:
                        continue
                    fd=os.pidfd_open(process.pid)
                    if self._psutil.Process(process.pid).create_time()!=created:
                        os.close(fd);continue
                    self.handles[identity]=fd
                except (OSError,self._psutil.Error):
                    if fd is not None:os.close(fd)

    def watch(self):
        while not self.done.wait(.04):
            self.collect()

    def verified(self, pids):
        self.collect()
        with self.lock:
            live={pid for (pid,_),fd in self.handles.items() if not select.select([fd],[],[],0)[0]}
            return set(pids)<=live

    def finish(self):
        self.done.set()
        self.thread.join(timeout=2)
        with self.lock:
            handles=dict(self.handles)
        def alive(fd):
            return not select.select([fd],[],[],0)[0]
        def wait(seconds):
            deadline=time.monotonic()+seconds
            while any(alive(fd) for fd in handles.values()) and time.monotonic()<deadline:
                time.sleep(.05)
        try:
            wait(2)
            for signum in (signal.SIGTERM,signal.SIGKILL):
                for fd in handles.values():
                    if alive(fd):
                        with contextlib.suppress(ProcessLookupError):
                            signal.pidfd_send_signal(fd,signum)
                wait(3)
            return {"trackedPids":sorted({pid for pid,_ in handles}),"allExited":all(not alive(fd) for fd in handles.values())}
        finally:
            for fd in handles.values():os.close(fd)


def read_identity(fd: int, child: subprocess.Popen, deadline: float, mode: str | None = None) -> dict:
    data = bytearray()
    while b"\n" not in data:
        if child.poll() is not None:
            raise RuntimeError(f"Host exited before identity ({child.returncode})")
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            raise TimeoutError("Host identity deadline expired")
        if select.select([fd], [], [], min(.1, remaining))[0]:
            chunk = os.read(fd, 512)
            if not chunk or len(data) + len(chunk) > 2048:
                raise RuntimeError("Invalid private Host identity")
            data.extend(chunk)
    identity = json.loads(data)
    expected={"pid","instance","port"}
    if mode: expected|={"demo","snapshot","revision","workers"}
    if mode in ("workspace","native-plugins"):expected|={"layoutTicket"}
    if mode in ("workspace","native-plugins") and not re.fullmatch(r"[0-9a-f]{64}",str(identity.get("layoutTicket",""))):
        raise RuntimeError("Invalid private layout authority")
    if set(identity)!=expected or identity["pid"]!=child.pid:
        raise RuntimeError("Private Host identity mismatch")
    if mode and (identity["demo"]!=mode
        or not isinstance(identity["snapshot"],str) or not re.fullmatch(r"[A-Za-z0-9_-]{1,128}",identity["snapshot"])
        or not isinstance(identity["revision"],str) or not re.fullmatch(r"[0-9a-f]{64}",identity["revision"])
        or not isinstance(identity["workers"],dict) or set(identity["workers"])!=set(MODES[mode][0])
        or any(type(pid) is not int or pid<=0 for pid in identity["workers"].values())):
        raise RuntimeError("Private demo scope/worker identity mismatch")
    return identity


def await_health(identity: dict, child: subprocess.Popen, deadline: float, mode: str | None = None) -> dict:
    class NoRedirect(urllib.request.HTTPRedirectHandler):
        def redirect_request(self, req, fp, code, msg, headers, newurl):
            return None
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}), NoRedirect())
    address = f"http://127.0.0.1:{identity['port']}/api/platform/health"
    while time.monotonic() < deadline:
        if child.poll() is not None:
            raise RuntimeError(f"Host exited before readiness ({child.returncode})")
        try:
            with opener.open(address, timeout=.3) as response:
                if response.geturl() != address:
                    raise RuntimeError("Unexpected readiness redirect")
                health = json.load(response)
        except (OSError, urllib.error.URLError):
            time.sleep(.05)
            continue
        if health.get("instance") != identity["instance"]:
            raise RuntimeError("Health response belongs to another Host")
        modules = health["modules"]
        if mode:
            actual={item["id"]:item["pid"] for item in modules if item.get("state")=="ready" and item.get("pid") is not None}
            if actual!=identity["workers"] or any(item.get("pid") is not None and item["id"] not in actual for item in modules):
                raise RuntimeError("Disposable demo worker identity changed")
        elif any(item.get("state") == "ready" or item.get("pid") is not None for item in modules):
            raise RuntimeError("Disposable preview unexpectedly started a module")
        return health
    raise TimeoutError("Host readiness deadline expired")


def run_preview(args, report: dict) -> int:
    # Reserve a kernel loopback port before building or starting anything.
    # No probing or connecting to a possibly existing foreign Host.
    package=None
    if args.packaged_product:
        from native_product_package import verify
        package=verify(ROOT)
        report["prebuiltPackage"]={"shellSourceTree":package["shellSourceTree"],"manifestSha256":hash_file(ROOT/"native-preview-manifest.json"),
                                   "fileCount":len(package["files"]),"runtimeGitCargo":False}
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as reserved:
        reserved.bind(("127.0.0.1", args.port))
        port = reserved.getsockname()[1]
        report["port"] = port
        # Explicit offline locked build of default executable, not fixture code.
        target = Path(os.environ.get("CARGO_TARGET_DIR", str(CRATE / "target"))).resolve()
        command = ["cargo", "build", "--release", "--locked", "--offline",
                   "--no-default-features", "--bin", "talyx-native-shell",
                   "--manifest-path", str(CRATE / "Cargo.toml"), "--target-dir", str(target)]
        if args.demo:
            command.extend(["--features",MODES[args.demo][1],"--jobs","1"])
        if package is None:
            subprocess.run(command, cwd=ROOT, check=True)
            binary = target / "release" / "talyx-native-shell"
        else:
            binary = ROOT/"preview-artifacts/talyx-native-shell"
        report.update(binarySha256=hash_file(binary), cargoLockSha256=hash_file(CRATE / "Cargo.lock"),
                      pythonLockSha256=hash_file(ROOT / "uv.lock"), python=sys.version.split()[0],
                      pythonDistributions=sorted(f"{d.metadata['Name']}=={d.version}" for d in importlib.metadata.distributions()
                                                 if d.metadata.get("Name")),
                      build="cargo build --release --locked --offline --no-default-features --bin talyx-native-shell")
        if package is not None:report["build"]="verified prebuilt package (no runtime compiler)"
        elif args.demo:
            report["build"] += f" --features {MODES[args.demo][1]} --jobs 1"
        prefix="talyx-native-market-preview-" if args.demo in ("chart-market","quant","workspace","native-plugins") else "talyx-native-preview-"
        with tempfile.TemporaryDirectory(prefix=prefix) as folder:
            profile=Path(folder)
            if args.demo:
                # Keep the exact executable used for this disposable view
                # independent of later builds of other lab features.
                frozen=profile/"talyx-native-shell"
                shutil.copy2(binary,frozen)
                if hash_file(frozen)!=report["binarySha256"]:
                    raise RuntimeError("Demo executable changed while freezing")
                binary=frozen
            report["profile"] = str(profile)
            env = child_environment(profile)
            if args.native_runtime:
                if package is not None:
                    from native_product_package import freeze_runtime
                    report["nativeRuntimeArtifacts"]=freeze_runtime(ROOT,profile,package)
                else:
                    from native_product_runtime import freeze
                    report["nativeRuntimeArtifacts"]=freeze(ROOT,profile)
            if args.native_host_records:
                if package is not None:
                    from native_product_package import freeze_store
                    report["nativeHostRecords"]=freeze_store(ROOT,profile,package,"native-host-records")
                else:
                    from host.native_host_records import freeze as freeze_records
                    report["nativeHostRecords"]=freeze_records(ROOT,profile)
            if args.native_host_settings:
                if package is not None:
                    from native_product_package import freeze_store
                    report["nativeHostSettings"]=freeze_store(ROOT,profile,package,"native-host-settings")
                else:
                    from host.native_host_settings import freeze as freeze_settings
                    report["nativeHostSettings"]=freeze_settings(ROOT,profile)
            if args.native_workspace_storage:
                if package is not None:
                    from native_product_package import freeze_store
                    report["nativeWorkspaceRepository"]=freeze_store(ROOT,profile,package,"native-workspace-repository")
                else:
                    from host.native_workspace_repository import freeze as freeze_repository
                    report["nativeWorkspaceRepository"]=freeze_repository(ROOT,profile)
            if args.native_host_transport is not None:
                from native_host_transport import freeze as freeze_transport
                report["nativeHostTransport"]=freeze_transport(profile,args.native_host_transport.resolve())
            if args.composed_native_modules is not None:
                if package is not None:
                    from native_product_composition import freeze_packaged
                    report["composition"]=freeze_packaged(ROOT,profile,package)
                else:
                    from native_product_composition import freeze as freeze_composition
                    report["composition"]=freeze_composition(ROOT,profile,args.composed_native_modules.resolve())
            if args.test_layout_rollback:
                env["TALYX_NATIVE_LAYOUT_ROLLBACK_TEST"]="yes"
            if args.test_product_rollback:
                env["TALYX_NATIVE_PRODUCT_ROLLBACK_TEST"]="yes"
            if args.test_product_late_failure:
                env["TALYX_NATIVE_PRODUCT_LATE_FAILURE_TEST"]="yes"
            host = shell = None
            workers = None
            if args.demo:
                env[MODES[args.demo][3]]="yes"
            read_fd, write_fd = os.pipe()
            try:
                with (profile / "host.log").open("wb") as log:
                    inner=[sys.executable,str(SCRIPT)]
                    inner.extend(["--internal-demo-native-records" if args.native_host_records else "--internal-demo-native-settings" if args.native_host_settings else "--internal-demo-native-storage" if args.native_workspace_storage else "--internal-demo-native-host" if args.native_host_transport is not None else "--internal-demo-composed" if args.composed_native_modules is not None else "--internal-demo-runtime" if args.native_runtime else "--internal-demo",args.demo] if args.demo else ["--internal-host"])
                    inner.extend([str(profile),str(reserved.fileno()),str(write_fd)])
                    host = subprocess.Popen(inner,
                                            cwd=ROOT, env=env, stdin=subprocess.PIPE, stdout=log,
                                            stderr=subprocess.STDOUT, pass_fds=(reserved.fileno(), write_fd),
                                            start_new_session=True)
                    report["hostPid"] = host.pid
                    if args.demo:
                        workers=OwnedWorkers(host)
                    os.close(write_fd); write_fd = -1
                    reserved.close()
                    deadline = time.monotonic() + args.startup_timeout
                    identity=read_identity(read_fd,host,deadline,args.demo)
                    layout_ticket=identity.pop("layoutTicket",None)
                    if args.demo:
                        report["demoIdentity"]={k:identity[k] for k in ("demo","snapshot","revision","workers")}
                        if not workers.verified(identity["workers"].values()):
                            raise RuntimeError("Could not acquire exact owned demo worker identities")
                    if identity["port"] != port:
                        raise RuntimeError("Reserved port mismatch")
                    health=await_health(identity,host,deadline,args.demo)
                    report.update(ready=True, healthModuleStates=[
                        {"id": item["id"], "state": item["state"], "pid": item.get("pid")}
                        for item in health["modules"]])
                    endpoint = ["--host", f"ws://127.0.0.1:{port}/ws/bridge",
                                "--origin", f"http://127.0.0.1:{port}/"]
                    probe = subprocess.run([str(binary), *endpoint, "--check-host"], cwd=ROOT,
                                           env=env, capture_output=True, text=True, timeout=15, check=True)
                    if host.poll() is not None:
                        raise RuntimeError("Host died during native session probe")
                    report["nativeCatalog"] = probe.stdout.strip()
                    print(report["nativeCatalog"], flush=True)
                    if args.check_only:
                        return 0
                    launch=[str(binary),*endpoint]
                    if args.demo:
                        launch.extend(["--open-snapshot",identity["snapshot"],MODES[args.demo][2]])
                    shell=subprocess.Popen(launch, cwd=ROOT, env=env,
                                             stdin=subprocess.PIPE if layout_ticket else subprocess.DEVNULL, start_new_session=True)
                    if layout_ticket:
                        shell.stdin.write(layout_ticket.encode()+b"\n");shell.stdin.close()
                        shell.stdin=None
                        layout_ticket=None
                    report["shellPid"] = shell.pid
                    print(f"Native preview ready on loopback port {port}; close its window to stop.", flush=True)
                    while True:
                        if host.poll() is not None:
                            raise RuntimeError(f"Owned Host exited while preview was running ({host.returncode})")
                        code = shell.poll()
                        if code is not None:
                            if code != 0:
                                raise RuntimeError(f"Native window failed ({code})")
                            return 0
                        time.sleep(.1)
            finally:
                if write_fd >= 0:
                    os.close(write_fd)
                os.close(read_fd)
                report["shellExit"] = stop(shell)
                report["hostExit"]=stop(host)
                if workers is not None:
                    report["ownedWorkerCleanup"]=workers.finish()
                    if not report["ownedWorkerCleanup"]["allExited"]:
                        raise RuntimeError("An owned disposable worker did not exit")
                if args.native_host_records:
                    proof=profile/"native-host-records-proof.json"
                    if proof.exists():report["nativeHostRecordsProof"]=json.loads(proof.read_text())
                    observed=report.get("nativeHostRecordsProof",{})
                    if report.get("ready") and (not observed.get("closed") or not observed.get("exactOriginalLockAndRoot") or observed.get("binarySha256")!=report["nativeHostRecords"]["binarySha256"] or observed.get("status",{}).get("open")!=0):
                        raise RuntimeError("Native Host records retirement unverified")
                if args.native_host_settings:
                    proof=profile/"native-host-settings-proof.json"
                    if proof.exists():report["nativeHostSettingsProof"]=json.loads(proof.read_text())
                    observed=report.get("nativeHostSettingsProof",{})
                    if report.get("ready") and (not observed.get("closed") or not observed.get("exactOriginalLockAndRoot") or observed.get("binarySha256")!=report["nativeHostSettings"]["binarySha256"] or observed.get("status",{}).get("pending")!=0):
                        raise RuntimeError("Native Host settings retirement unverified")
                if args.native_workspace_storage:
                    proof=profile/"native-workspace-repository-proof.json"
                    if proof.exists():report["nativeWorkspaceRepositoryProof"]=json.loads(proof.read_text())
                    observed=report.get("nativeWorkspaceRepositoryProof",{})
                    if report.get("ready") and (not observed.get("closed") or not observed.get("exactHostLockAndRoot") or observed.get("binarySha256")!=report["nativeWorkspaceRepository"]["binarySha256"]):
                        raise RuntimeError("Native workspace repository retirement unverified")
                if args.native_host_transport is not None:
                    proof=profile/"native-host-transport-proof.json"
                    if proof.exists():report["nativeHostTransportProof"]=json.loads(proof.read_text())
                    if report.get("ready") and not report.get("nativeHostTransportProof",{}).get("listenerRetired"):
                        raise RuntimeError("Native Host transport retirement unverified")
                if args.native_runtime:
                    proof=profile/"native-runtime-proof.json"
                    if proof.exists():report["nativeRuntime"]=json.loads(proof.read_text())
                    if (report.get("ready") and (not report.get("nativeRuntime",{}).get("runtimeClosed")
                        or report["nativeRuntime"].get("error") or report["nativeRuntime"]["remainingSocketOwners"]
                        or report["nativeRuntime"]["remainingTypedDomains"] or not report["nativeRuntime"]["restartActorClosed"])):
                        raise RuntimeError("Actual native runtime ownership/cleanup not verified")
                if args.demo:
                    rollback_probe=profile/"layout-rollback-probe.txt"
                    if args.test_layout_rollback and rollback_probe.exists():
                        report["layoutRollbackProbeWrittenRevision"]=rollback_probe.read_text().strip()
                    audit=profile/"worker-audit.log"
                    if audit.exists():
                        lines=audit.read_text().splitlines()
                        report["workerAudit"]=lines
                        if any(line.startswith("blocked ") for line in lines):
                            raise RuntimeError("Disposable preview attempted a forbidden network/file operation")


def main() -> int:
    if sys.platform != "linux":
        raise SystemExit("Linux developer preview only; Electron installers are unchanged")
    if len(sys.argv)==5 and sys.argv[1]=="--internal-host":
        return host_child(Path(sys.argv[2]),int(sys.argv[3]),int(sys.argv[4]))
    if len(sys.argv)==6 and sys.argv[1]=="--internal-demo" and sys.argv[2] in MODES:
        return host_child(Path(sys.argv[3]),int(sys.argv[4]),int(sys.argv[5]),sys.argv[2])
    if len(sys.argv)==6 and sys.argv[1]=="--internal-demo-runtime" and sys.argv[2]=="native-plugins":
        return host_child(Path(sys.argv[3]),int(sys.argv[4]),int(sys.argv[5]),sys.argv[2],native_runtime=True)
    if len(sys.argv)==6 and sys.argv[1]=="--internal-demo-composed" and sys.argv[2]=="native-plugins":
        return host_child(Path(sys.argv[3]),int(sys.argv[4]),int(sys.argv[5]),sys.argv[2],native_runtime=True,composed=True)
    if len(sys.argv)==6 and sys.argv[1]=="--internal-demo-native-host" and sys.argv[2]=="native-plugins":
        return host_child(Path(sys.argv[3]),int(sys.argv[4]),int(sys.argv[5]),sys.argv[2],native_runtime=True,composed=True,native_transport=True)
    if len(sys.argv)==6 and sys.argv[1]=="--internal-demo-native-storage" and sys.argv[2]=="native-plugins":
        return host_child(Path(sys.argv[3]),int(sys.argv[4]),int(sys.argv[5]),sys.argv[2],native_runtime=True,composed=True,native_transport=True,native_workspace_storage=True)
    if len(sys.argv)==6 and sys.argv[1]=="--internal-demo-native-records" and sys.argv[2]=="native-plugins":
        return host_child(Path(sys.argv[3]),int(sys.argv[4]),int(sys.argv[5]),sys.argv[2],native_runtime=True,composed=True,native_transport=True,native_workspace_storage=True,native_settings=True,native_records=True)
    if len(sys.argv)==6 and sys.argv[1]=="--internal-demo-native-settings" and sys.argv[2]=="native-plugins":
        return host_child(Path(sys.argv[3]),int(sys.argv[4]),int(sys.argv[5]),sys.argv[2],native_runtime=True,composed=True,native_transport=True,native_workspace_storage=True,native_settings=True)
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--packaged-product",action="store_true",help="Launch the exact clean extracted Linux native preview package")
    parser.add_argument("--confirm-disposable", action="store_true", required=True)
    parser.add_argument("--port", type=int, default=0, help="Loopback port; default kernel-selected")
    parser.add_argument("--startup-timeout",type=float,default=None)
    parser.add_argument("--demo",choices=tuple(MODES),help="Explicit synthetic read-only module demo; default is catalog only")
    parser.add_argument("--native-runtime",action="store_true",help="Select existing Rust worker supervisor and unified SDK Runtime for the fresh five-worker product only")
    parser.add_argument("--native-host-records",action="store_true",help="Select original Host records owner in exact composed disposable product")
    parser.add_argument("--native-host-settings",action="store_true",help="Select stateful Rust Host settings on the exact composed native workspace storage product")
    parser.add_argument("--native-workspace-storage",action="store_true",help="Select Rust Host workspace repository in exact native transport product")
    parser.add_argument("--native-host-transport",type=Path,help="Exact pinned local Rust ASGI wheel; only composed native product")
    parser.add_argument("--composed-native-modules",type=Path,help="Exact three independently verified local release archives; only with native-runtime native-plugins")
    parser.add_argument("--check-only", action="store_true", help="Read-only native catalog probe, then stop")
    parser.add_argument("--test-layout-rollback", action="store_true",help=argparse.SUPPRESS)
    parser.add_argument("--test-product-rollback", action="store_true",help=argparse.SUPPRESS)
    parser.add_argument("--test-product-late-failure",action="store_true",help=argparse.SUPPRESS)
    parser.add_argument("--report", type=Path, help="Optional new JSON evidence file (refuses overwrite)")
    args = parser.parse_args()
    if args.packaged_product:
        from native_host_transport import WHEEL
        if (args.demo or args.native_runtime or args.native_host_records or args.native_host_settings or
            args.native_workspace_storage or args.native_host_transport or args.composed_native_modules or
            args.test_layout_rollback or args.test_product_rollback or args.test_product_late_failure):
            parser.error("Packaged preview selects its own exact five-worker configuration")
        args.demo="native-plugins";args.native_runtime=True;args.native_host_records=True
        args.native_host_settings=True;args.native_workspace_storage=True
        args.native_host_transport=ROOT/"preview-artifacts"/WHEEL
        args.composed_native_modules=ROOT/"preview-artifacts/archives"
    if args.native_host_records and not args.native_host_settings:parser.error("Native Host records require explicit native Host settings")
    if args.native_host_settings and not args.native_workspace_storage:parser.error("Native Host settings require explicit native workspace storage")
    if args.native_workspace_storage and args.native_host_transport is None:parser.error("Native workspace storage requires explicit native Host transport")
    if args.native_host_transport is not None and args.composed_native_modules is None:parser.error("Native Host transport requires exact composed product")
    if args.composed_native_modules is not None and not args.native_runtime:parser.error("Composed native modules require explicit native runtime")
    if args.native_runtime and args.demo!="native-plugins":parser.error("Native runtime requires the explicit fresh native-plugins demo")
    if args.test_layout_rollback and (args.demo!="workspace" or args.check_only or os.environ.get("TALYX_NATIVE_DISPOSABLE_LAUNCHER_TEST")!="yes"):
        parser.error("Layout rollback probe requires explicit isolated acceptance test")
    if args.test_product_rollback and (args.demo!="native-plugins" or args.check_only or os.environ.get("TALYX_NATIVE_DISPOSABLE_LAUNCHER_TEST")!="yes"):
        parser.error("Product onSaved rollback requires explicit isolated original worker acceptance")
    if args.test_product_late_failure and (args.test_product_rollback or args.demo!="native-plugins" or args.check_only or os.environ.get("TALYX_NATIVE_DISPOSABLE_LAUNCHER_TEST")!="yes"):
        parser.error("Late Developer failure requires explicit isolated original worker acceptance")
    if args.startup_timeout is None:args.startup_timeout=75 if args.demo else 30
    if args.demo:
        if not hasattr(os,"pidfd_open") or not hasattr(signal,"pidfd_send_signal"):
            parser.error("Linux pidfd support is required for owned demo worker cleanup")
        try:
            import psutil
        except ImportError:
            parser.error("The disposable demo requires developer-installed psutil")
    if not 0 <= args.port <= 65535 or not 0 < args.startup_timeout <= 120:
        parser.error("Invalid port or startup timeout")
    report={"mode":"disposable-linux-developer-preview","ready":False}
    if args.demo:report["demo"]=args.demo
    stream = args.report.open("x", encoding="utf-8") if args.report else None
    def interrupted(_signum, _frame):
        raise KeyboardInterrupt
    signal.signal(signal.SIGTERM, interrupted)
    code = 1
    try:
        code = run_preview(args, report)
    except (Exception, KeyboardInterrupt) as exc:
        report["error"] = str(exc) or type(exc).__name__
        print(f"Native preview stopped: {report['error']}", file=sys.stderr, flush=True)
        code = 1
    finally:
        report["profileRemoved"] = not Path(report["profile"]).exists() if "profile" in report else None
        report["exit"] = code
        if stream:
            with stream:
                json.dump(report, stream, indent=2)
                stream.write("\n")
    return code


if __name__ == "__main__":
    raise SystemExit(main())
