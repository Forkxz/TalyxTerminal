"""Actual Linux original Host + default native binary lifecycle. Disposable only."""
from __future__ import annotations
import hashlib
import json
import os
from pathlib import Path
import select
import signal
import socket
import subprocess
import sys
import time
import urllib.request

import psutil
from Xlib import X, display, protocol
from PIL import Image
from websockets.sync.client import connect
from websockets.exceptions import InvalidStatus

ROOT = Path(__file__).resolve().parents[3]
LAUNCH = [sys.executable, str(ROOT / "scripts/native_shell_preview.py"), "--confirm-disposable"]


def wait(predicate, timeout=45):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        value = predicate()
        if value:
            return value
        time.sleep(.1)
    raise AssertionError("Timed out waiting for actual preview lifecycle")


def finished(proc, report, expected):
    output, error = proc.communicate(timeout=35)
    assert proc.returncode == expected, (output, error)
    data = json.loads(report.read_text())
    assert data["exit"] == expected
    if data.get("profile"):
        assert data["profileRemoved"] and not Path(data["profile"]).exists(), data
    for key in ("hostPid", "shellPid"):
        if key in data:
            assert not psutil.pid_exists(data[key]), (key, data[key])
    if data.get("port") and data.get("hostPid"):
        with socket.socket() as client:
            client.settimeout(.3)
            assert client.connect_ex(("127.0.0.1", data["port"])) != 0
    print(report.stem, {k: data.get(k) for k in ("exit", "ready", "shellExit", "hostExit", "profileRemoved", "error")}, flush=True)
    return data


def launch(report, *args, env=None):
    return subprocess.Popen([*LAUNCH, "--report", str(report), *args], cwd=ROOT,
                            env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)


def read_window(conn):
    root = conn.screen().root
    for win in root.query_tree().children:
        if "TALYX" in (win.get_wm_name() or "") and win.get_attributes().map_state == X.IsViewable:
            return win


def child_pid(proc, marker):
    for ch in psutil.Process(proc.pid).children():
        if marker in ch.cmdline():
            return ch.pid


def main():
    assert os.environ.get("TALYX_NATIVE_DISPOSABLE_LAUNCHER") == "yes"
    output = Path(sys.argv[1]); output.mkdir(parents=True, exist_ok=False)
    # Occupied port: no connection to the foreign listener, no child nor profile.
    with socket.socket() as foreign:
        foreign.bind(("127.0.0.1", 0)); foreign.listen()
        report = output / "occupied.json"
        data = finished(launch(report, "--port", str(foreign.getsockname()[1]), "--check-only"), report, 1)
        assert "hostPid" not in data and not select.select([foreign], [], [], 0)[0]
    report = output / "timeout.json"
    data = finished(launch(report, "--startup-timeout", ".001", "--check-only"), report, 1)
    assert not data["ready"] and data["profileRemoved"] and "deadline" in data["error"]
    report = output / "check.json"
    data = finished(launch(report, "--check-only"), report, 0)
    assert data["ready"] and data["hostExit"] == 0 and "0 saved workspaces" in data["nativeCatalog"]
    assert len(data["healthModuleStates"]) >= 5
    assert all(m["pid"] is None for m in data["healthModuleStates"])
    conn = display.Display()
    try:
        report = output / "normal.json"
        proc = launch(report)
        try:
            win = wait(lambda: read_window(conn))
            host_pid = wait(lambda: child_pid(proc, "--internal-host"))
            # Actual Host child cmdline contains only its own explicitly fresh
            # profile and inherited descriptors. Never read external profiles.
            profile = Path(psutil.Process(host_pid).cmdline()[-3])
            instance_file = profile / "host-data" / "host" / "instance.json"
            instance = json.loads(instance_file.read_text())
            assert set(instance) == {"pid", "port", "uiUrl"} and instance["pid"] == host_pid
            assert profile.stat().st_mode & 0o077 == 0 and instance_file.stat().st_mode & 0o077 == 0
            port = instance["port"]
            uri = f"ws://127.0.0.1:{port}/ws/bridge"
            for origin in (None, "http://127.0.0.1:9/"):
                try:
                    with connect(uri, origin=origin, open_timeout=2, proxy=None):
                        raise AssertionError("Unexpected unauthorized bridge")
                except InvalidStatus as error:
                    assert error.response.status_code == 403
            with connect(uri, origin=instance["uiUrl"].rstrip("/"), open_timeout=2, proxy=None) as session:
                welcome = json.loads(session.recv().split(b"\n", 1)[0])
                assert welcome["t"] == "welcome" and welcome["session"].startswith("s_")
            time.sleep(1.5)
            geometry = win.get_geometry()
            screenshot = win.get_image(0, 0, geometry.width, geometry.height, X.ZPixmap, 0xffffffff)
            image = Image.frombytes("RGB", (geometry.width, geometry.height), screenshot.data, "raw", "BGRX")
            assert image.size == (1180, 760)
            path = output / "TalyxShell-Stage30-DeveloperPreview.png"
            image.save(path)
            assert len(image.getcolors(2000000)) > 100
            close = protocol.event.ClientMessage(window=win, client_type=conn.intern_atom("WM_PROTOCOLS"),
                data=(32, [conn.intern_atom("WM_DELETE_WINDOW"), X.CurrentTime, 0, 0, 0]))
            win.send_event(close, event_mask=0); conn.sync()
            data = finished(proc, report, 0)
            assert data["shellExit"] == data["hostExit"] == 0 and data["port"] == port
            assert data["hostPid"] == host_pid
        finally:
            if proc.poll() is None:
                proc.terminate(); proc.wait(timeout=20)
        report = output / "host-crash.json"
        proc = launch(report)
        try:
            wait(lambda: read_window(conn))
            host_pid = wait(lambda: child_pid(proc, "--internal-host"))
            os.kill(host_pid, signal.SIGKILL)
            data = finished(proc, report, 1)
            assert data["hostExit"] == -signal.SIGKILL and data["ready"]
            assert "Owned Host exited" in data["error"] and data["shellPid"]
        finally:
            if proc.poll() is None:
                proc.terminate(); proc.wait(timeout=20)
        report = output / "native-failure.json"
        env = dict(os.environ, DISPLAY="127.0.0.1:65534")
        env.pop("WAYLAND_DISPLAY", None)
        data = finished(launch(report, env=env), report, 1)
        assert data["ready"] and data["hostExit"] == 0 and data["shellExit"] != 0
        print("Actual native window normal quit, Host crash, GUI failure; exact Origin/session and foreign port deny; profile and owned children removed.", flush=True)
        (output / "proof.json").write_text(json.dumps({"screenshotSha256":hashlib.sha256(path.read_bytes()).hexdigest(),
            "display":"actual Linux Xvfb eframe", "size":[1180,760], "catalog":json.loads((output/"normal.json").read_text())["nativeCatalog"],
            "checks":["occupied-port/no foreign connection","actual Host startup deadline","headless real catalog",
                      "wrong/no Origin 403","existing correct Origin/session welcome","actual native window WM_DELETE",
                      "actual Host SIGKILL","native display failure","owned children+profile cleanup"]}, indent=2)+"\n")
    finally:
        conn.close()

if __name__ == "__main__":
    main()
