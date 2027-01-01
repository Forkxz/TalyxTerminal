"""Actual Host + official Chart startup quarantine, disposable synthetic profile.

The parent fixture is the only marker writer. No native save, recovery or
production marker cleanup is exposed. The marker is injected while real
processes run solely to exercise SIGKILL and subsequent startup boundaries.
"""
from __future__ import annotations

import asyncio
from contextlib import closing
from copy import deepcopy
from dataclasses import replace
import hashlib
import multiprocessing
import os
from pathlib import Path
import signal
import sqlite3
import subprocess
import sys
import tempfile
import time
from uuid import uuid4

import orjson
import psutil

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "tests/platform"))
from harness import prepare, running, route, window_state, free_port
from host.instance import HostAlreadyRunning, HostInstance
from host.native_journal import Image, Intent
from live_native_chart_module import bridge, claim, identity
from live_native_durability import durable, fsync_dir, observed, connect
from talyx_sdk.native_save_fence import CHART_LEDGER, HOST_MARKER, FenceMarker, admission_state


def mark_host(data: Path, marker: FenceMarker):
    durable(data / HOST_MARKER, marker.encode())


def mark_chart(data: Path, marker: FenceMarker):
    """Test-only independent durable SQLite ledger; not the chart.db transaction."""
    path = data / CHART_LEDGER
    with closing(sqlite3.connect(path, isolation_level=None)) as db:
        assert db.execute("PRAGMA journal_mode=WAL").fetchone()[0] == "wal"
        db.execute("PRAGMA synchronous=FULL")
        db.execute("BEGIN IMMEDIATE")
        db.execute("CREATE TABLE IF NOT EXISTS native_save_fence(singleton INTEGER PRIMARY KEY CHECK(singleton=1), marker BLOB NOT NULL)")
        db.execute("INSERT OR REPLACE INTO native_save_fence VALUES(1,?)", (marker.encode(),))
        db.execute("COMMIT")
    fsync_dir(path.parent)


def fixture_marker(intent: Intent) -> FenceMarker:
    digest = hashlib.sha256(orjson.dumps(intent.payload(), option=orjson.OPT_SORT_KEYS)).hexdigest()
    return FenceMarker(intent.txn, intent.workspace, intent.snapshot_id, digest, intent.boot,
                       intent.pid, intent.digest, intent.owner, intent.module, "pending")


def read_profile(data: Path, intent: Intent) -> Image:
    snapshot = data / "platform" / "snapshots" / (intent.snapshot_id + ".json")
    database = data / "modules" / "chart" / "chart.db"
    with closing(connect(database)) as db:
        image = observed(snapshot, db, intent.workspace)
        assert db.execute("PRAGMA integrity_check").fetchone() == ("ok",)
    return image


async def seed(p, data):
    """Create actual saved Chart states using original APIs and read-only owner/module."""
    ws = await p.workspace("Startup fence fixture")
    chart = await p.call("chart.write_chart", {"operation": {"op": "create", "symbol": "okx:BTC/USDT",
                         "timeframe": "1m"}}, workspace=ws)
    cid, rev = chart["chartId"], chart["revision"]
    await route(p, "chart", "POST", "/charts/save", ws, {"charts": [{"chartId": cid, "revision": rev}]})
    state = window_state({"id": "chart", "kind": "module:chart", "state": {"panelType": "chart.main",
                         "state": {"version": 1, "layout": {"charts": [cid], "active": cid},
                         "revisions": {cid: rev}, "opaque": [None, {"retain": True}]}}})
    saved = await p.host.workspaces.save({"name": "Startup fence fixture", "workspace": state}, ws)
    b, stamp = await bridge(p)
    presentation = await claim(p, "native-window-owner", stamp, identity(p, stamp, ws, saved))
    assert presentation and not presentation[1]["writeAuthorized"]
    module = await claim(p, "native-chart-module", stamp, identity(p, stamp, ws, saved,
                         ownerGeneration=presentation[1]["generation"], chartId=cid, chartRevision=rev))
    assert module and module[1]["streamReady"] and not module[1]["writeAuthorized"]
    historical = identity(p, stamp, ws, saved)
    # Before and after are historical actual ordinary states, not native writes.
    scope = Intent(uuid4().hex, ws, saved["snapshotId"], stamp["bootId"], historical["pid"],
                   historical["digest"], presentation[1]["generation"], module[1]["generation"],
                   Image(b"", ()), Image(b"", ()))
    before = read_profile(data, scope)
    await module[0].close()
    await presentation[0].close()
    await b.close()
    edited = await p.call("chart.write_chart", {"operation": {"op": "edit", "chartId": cid, "baseRevision": rev,
                          "changes": [{"kind": "drawing", "tool": "hline",
                          "points": [{"time": "2026-12-31T00:00:00Z", "price": 123.0}]}]}}, workspace=ws)
    updated = deepcopy(state)
    updated["panels"][0]["state"]["state"]["revisions"][cid] = edited["revision"]
    await p.call("platform.workspace.save", {"name": "Startup fence fixture", "workspace": updated,
                 "snapshotId": saved["snapshotId"], "expectedRevision": saved["revision"]}, workspace=ws)
    await route(p, "chart", "POST", "/charts/save", ws,
                {"charts": [{"chartId": cid, "revision": edited["revision"]}]})
    result = replace(scope, before=before, after=read_profile(data, scope))
    result.validate()
    return result


async def child_loop(root, pipe, should_seed):
    data = root / "data"
    # Real production single-profile exclusion. Host harness only substitutes
    # the deterministic Market, memory secrets and ephemeral port.
    instance = HostInstance(data)
    instance.acquire({"port": 0, "uiUrl": "http://127.0.0.1:0/"})
    try:
        async with running(root, official_root=root/"modules", wait=("market", "chart")) as p:
            intent = await seed(p, data) if should_seed else None
            chart_process = p.process("chart")
            all_pids = {key: process.process.pid for key, process in p.host.supervisor.processes.items()}
            pipe.send(("ready", {"host": os.getpid(), "chart": chart_process.process.pid,
                                 "modules": all_pids, "intent": intent, "boot": p.host.boot_id}))
            while True:
                command, arg = await asyncio.to_thread(pipe.recv)
                if command == "stop":
                    break
                if command in ("wait-chart-blocked", "retry-chart-blocked"):
                    old_pid, status = arg
                    if command == "retry-chart-blocked":
                        assert chart_process.state == "failed"
                        await chart_process.start()
                    async with asyncio.timeout(25):
                        while chart_process.state != "failed":
                            await asyncio.sleep(.05)
                    assert chart_process.process.pid != old_pid and chart_process.process.returncode == 3
                    logs = "\n".join(chart_process.output)
                    assert f"Native save recovery required ({status}); Chart startup refused" in logs, logs
                    pipe.send(("chart-blocked", chart_process.process.pid))
                elif command == "rename":
                    snapshot_id, revision = arg
                    saved = await p.host.workspaces.rename_saved(snapshot_id, "Ordinary newer name", revision)
                    pipe.send(("renamed", saved))
                else:
                    raise AssertionError(command)
    finally:
        instance.close()


def child_main(root, pipe, should_seed):
    try:
        asyncio.run(child_loop(root, pipe, should_seed))
    except BaseException as exc:
        pipe.send(("error", repr(exc)))
        raise
    finally:
        pipe.close()


def recv(pipe, expected, timeout=35):
    assert pipe.poll(timeout), f"Timed out awaiting {expected}"
    result = pipe.recv()
    assert result[0] == expected, result
    return result[1]


def launch(root, should_seed=False):
    ctx = multiprocessing.get_context("spawn")
    parent, child = ctx.Pipe()
    proc = ctx.Process(target=child_main, args=(root, child, should_seed))
    proc.start()
    child.close()
    try:
        ready = recv(parent, "ready")
        assert ready["host"] == proc.pid
        return proc, parent, ready
    except BaseException:
        if proc.is_alive():
            proc.kill()
        proc.join(10)
        parent.close()
        raise


def stop(proc, pipe):
    pipe.send(("stop", None))
    proc.join(30)
    pipe.close()
    assert proc.exitcode == 0


def exited(pid, timeout=15):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        try:
            if psutil.Process(pid).status() == psutil.STATUS_ZOMBIE:
                return True
        except psutil.NoSuchProcess:
            return True
        time.sleep(.05)
    return False


def refuse_cli(root, status):
    """Actual production CLI (not a mock Host check), before module startup."""
    data = root / "data"
    port = free_port()
    result = subprocess.run([sys.executable, "-m", "host", "--data-dir", str(data), "--user-dir",
                             str(root/"user"), "--port", str(port)], cwd=ROOT,
                            capture_output=True, text=True, timeout=20)
    assert result.returncode != 0 and f"Native save recovery required ({status}); Host startup refused" in result.stderr, result
    assert not (data / "host" / "instance.json").exists()
    assert admission_state(data) == status
    print("Actual Host CLI refused", status, flush=True)


def with_offline_lock(data, action):
    """Test fixture is the explicit recovery participant; no production recovery API."""
    instance = HostInstance(data)
    instance.acquire({"port": 0})
    try:
        action()
    finally:
        instance.close()


def reset_fixture_only(data):
    """Destroy test-owned markers, NOT reconciliation or production cleanup."""
    for path in (data / HOST_MARKER, data / CHART_LEDGER):
        path.unlink(missing_ok=True)
        for suffix in ("-wal", "-shm", "-journal"):
            path.with_name(path.name + suffix).unlink(missing_ok=True)
        fsync_dir(path.parent)


def main():
    if sys.platform != "linux":
        raise RuntimeError("This SIGKILL evidence harness is Linux-only")
    with tempfile.TemporaryDirectory(prefix="talyx-native-startup-fence-") as directory:
        root = Path(directory)
        data = root / "data"
        official = prepare(root / "modules", ("market",))
        (official / "chart").symlink_to(ROOT / "modules/chart", target_is_directory=True)
        proc = pipe = ready = None
        try:
            proc, pipe, ready = launch(root, should_seed=True)
            intent = ready["intent"]
            marker = fixture_marker(intent)
            initial = read_profile(data, intent)
            assert initial == intent.after
            # Real Host profile lock prevents a concurrent recovery participant.
            lock = HostInstance(data)
            try:
                lock.acquire({"port": 0})
            except HostAlreadyRunning:
                pass
            else:
                lock.close()
                raise AssertionError("Recovery participant bypassed running Host lock")
            # Crash between participant markers, actual Host SIGKILL, after-image
            # already matches: matching image alone never authorizes recovery.
            mark_host(data, marker)
            assert admission_state(data) == "host-only"
            os.kill(proc.pid, signal.SIGKILL)
            proc.join(15)
            assert proc.exitcode == -signal.SIGKILL
            pipe.close()
            assert all(exited(pid) for pid in ready["modules"].values())
            proc = pipe = None
            refuse_cli(root, "host-only")
            assert read_profile(data, intent) == initial

            with_offline_lock(data, lambda: mark_chart(data, marker))
            refuse_cli(root, "pending")
            assert read_profile(data, intent) == initial
            # Identical journal image hash with different tx identity still conflicts.
            with_offline_lock(data, lambda: mark_chart(data, replace(marker, transaction=uuid4().hex)))
            refuse_cli(root, "conflict")
            assert read_profile(data, intent) == initial
            # Even matching terminal identity is not auto-cleared or considered
            # authorized: no verified production recovery participant exists.
            terminal = replace(marker, phase="committed")
            with_offline_lock(data, lambda: (mark_host(data, terminal), mark_chart(data, terminal)))
            refuse_cli(root, "terminal")
            assert read_profile(data, intent) == initial
            with_offline_lock(data, lambda: durable(data / HOST_MARKER, b"corrupt"))
            refuse_cli(root, "invalid")
            assert read_profile(data, intent) == initial
            with_offline_lock(data, lambda: reset_fixture_only(data))

            proc, pipe, fresh = launch(root)
            assert fresh["boot"] != ready["boot"] and fresh["chart"] != ready["chart"]
            assert read_profile(data, intent) == initial
            # Independent Chart startup guard while the real previous Host is
            # still alive. Only the fixture creates the orphan marker; kill
            # actual worker, observe official SDK's failed restart before data
            # upgrade or ChartApp/route readiness.
            format_path = data / "modules" / "chart" / "format.json"
            old_format = (format_path.read_bytes(), format_path.stat().st_mtime_ns)
            mark_chart(data, marker)
            assert admission_state(data) == "chart-only"
            os.kill(fresh["chart"], signal.SIGKILL)
            pipe.send(("wait-chart-blocked", (fresh["chart"], "chart-only")))
            failed_pid = recv(pipe, "chart-blocked", 35)
            assert failed_pid != fresh["chart"] and exited(fresh["chart"])
            assert old_format == (format_path.read_bytes(), format_path.stat().st_mtime_ns)
            assert read_profile(data, intent) == initial
            # A same-image replay with a different transaction ID also blocks
            # actual worker startup, not just the Host CLI.
            mark_host(data, replace(marker, transaction=uuid4().hex))
            assert admission_state(data) == "conflict"
            pipe.send(("retry-chart-blocked", (failed_pid, "conflict")))
            conflict_pid = recv(pipe, "chart-blocked", 35)
            assert conflict_pid != failed_pid
            assert old_format == (format_path.read_bytes(), format_path.stat().st_mtime_ns)
            assert read_profile(data, intent) == initial
            # Ordinary Host is still running. Its newer rename remains
            # unchanged; there is no automated repair/compensation.
            revision = orjson.loads(initial.snapshot)["revision"]
            pipe.send(("rename", (intent.snapshot_id, revision)))
            renamed = recv(pipe, "renamed")
            newer = read_profile(data, intent)
            assert newer.rows == initial.rows and newer.snapshot != initial.snapshot
            assert orjson.loads(newer.snapshot)["revision"] == renamed["revision"]
            stop(proc, pipe)
            proc = pipe = None
            refuse_cli(root, "conflict")
            assert read_profile(data, intent) == newer
            # Repeated blocked startup remains idempotent and leaves markers.
            refuse_cli(root, "conflict")
            assert read_profile(data, intent) == newer
            with_offline_lock(data, lambda: reset_fixture_only(data))
            proc, pipe, recovered = launch(root)
            assert recovered["chart"] not in (fresh["chart"], failed_pid, conflict_pid)
            assert read_profile(data, intent) == newer
            stop(proc, pipe)
            proc = pipe = None
            print("Verified actual Host SIGKILL, actual official Chart SIGKILL and refused worker startup (chart-only/conflict), "
                  "7 refused production CLI starts, profile-lock exclusion, matching-image identity conflict, "
                  "no migration/readiness, exact newer ordinary snapshot/Chart rows retained; "
                  "fixture-only marker removal then clean restart.", flush=True)
        finally:
            if proc is not None and proc.is_alive():
                proc.kill()
                proc.join(10)
            if pipe is not None:
                pipe.close()


if __name__ == "__main__":
    main()
