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
import signal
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


def host_child(profile: Path, socket_fd: int, identity_fd: int) -> int:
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
        try:
            host = Host(HostConfig(data_dir=data, user_dir=data, port=port, ui_url=origin,
                                   only=set(), desktop=False, desktop_token=None,
                                   secrets_store=MemorySecrets(), signal_port=-1))
            server = HostServer(create_app(host), port, origin)
            # Parent death/close is fail-closed for the Host even if the
            # launcher disappears. Original HostServer handles graceful exit.
            def watch_parent():
                while os.read(0, 4096):
                    pass
                server.should_exit = True
            threading.Thread(target=watch_parent, daemon=True).start()
            with os.fdopen(identity_fd, "wb") as identity:
                identity.write(json.dumps({"pid": os.getpid(), "instance": host.instance,
                                           "port": port}).encode() + b"\n")
            server.run(sockets=[reserved])
            return 0 if server.started else 1
        finally:
            instance.close()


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


def read_identity(fd: int, child: subprocess.Popen, deadline: float) -> dict:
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
    if set(identity) != {"pid", "instance", "port"} or identity["pid"] != child.pid:
        raise RuntimeError("Private Host identity mismatch")
    return identity


def await_health(identity: dict, child: subprocess.Popen, deadline: float) -> dict:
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
        if any(item.get("state") == "ready" or item.get("pid") is not None for item in modules):
            raise RuntimeError("Disposable preview unexpectedly started a module")
        return health
    raise TimeoutError("Host readiness deadline expired")


def run_preview(args, report: dict) -> int:
    # Reserve a kernel loopback port before building or starting anything.
    # No probing or connecting to a possibly existing foreign Host.
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as reserved:
        reserved.bind(("127.0.0.1", args.port))
        port = reserved.getsockname()[1]
        report["port"] = port
        # Explicit offline locked build of default executable, not fixture code.
        target = Path(os.environ.get("CARGO_TARGET_DIR", str(CRATE / "target"))).resolve()
        command = ["cargo", "build", "--release", "--locked", "--offline",
                   "--no-default-features", "--bin", "talyx-native-shell",
                   "--manifest-path", str(CRATE / "Cargo.toml"), "--target-dir", str(target)]
        subprocess.run(command, cwd=ROOT, check=True)
        binary = target / "release" / "talyx-native-shell"
        report.update(binarySha256=hash_file(binary), cargoLockSha256=hash_file(CRATE / "Cargo.lock"),
                      pythonLockSha256=hash_file(ROOT / "uv.lock"), python=sys.version.split()[0],
                      pythonDistributions=sorted(f"{d.metadata['Name']}=={d.version}" for d in importlib.metadata.distributions()
                                                 if d.metadata.get("Name")),
                      build="cargo build --release --locked --offline --no-default-features --bin talyx-native-shell")
        with tempfile.TemporaryDirectory(prefix="talyx-native-preview-") as folder:
            profile = Path(folder)
            report["profile"] = str(profile)
            env = child_environment(profile)
            host = shell = None
            read_fd, write_fd = os.pipe()
            try:
                with (profile / "host.log").open("wb") as log:
                    host = subprocess.Popen([sys.executable, str(SCRIPT), "--internal-host",
                                            str(profile), str(reserved.fileno()), str(write_fd)],
                                            cwd=ROOT, env=env, stdin=subprocess.PIPE, stdout=log,
                                            stderr=subprocess.STDOUT, pass_fds=(reserved.fileno(), write_fd),
                                            start_new_session=True)
                    report["hostPid"] = host.pid
                    os.close(write_fd); write_fd = -1
                    reserved.close()
                    deadline = time.monotonic() + args.startup_timeout
                    identity = read_identity(read_fd, host, deadline)
                    if identity["port"] != port:
                        raise RuntimeError("Reserved port mismatch")
                    health = await_health(identity, host, deadline)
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
                    shell = subprocess.Popen([str(binary), *endpoint], cwd=ROOT, env=env,
                                             stdin=subprocess.DEVNULL, start_new_session=True)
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
                report["hostExit"] = stop(host)


def main() -> int:
    if sys.platform != "linux":
        raise SystemExit("Linux developer preview only; Electron installers are unchanged")
    if len(sys.argv) == 5 and sys.argv[1] == "--internal-host":
        return host_child(Path(sys.argv[2]), int(sys.argv[3]), int(sys.argv[4]))
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--confirm-disposable", action="store_true", required=True)
    parser.add_argument("--port", type=int, default=0, help="Loopback port; default kernel-selected")
    parser.add_argument("--startup-timeout", type=float, default=30)
    parser.add_argument("--check-only", action="store_true", help="Read-only native catalog probe, then stop")
    parser.add_argument("--report", type=Path, help="Optional new JSON evidence file (refuses overwrite)")
    args = parser.parse_args()
    if not 0 <= args.port <= 65535 or not 0 < args.startup_timeout <= 120:
        parser.error("Invalid port or startup timeout")
    report = {"mode": "disposable-linux-developer-preview", "ready": False}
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
