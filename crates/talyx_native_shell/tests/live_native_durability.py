"""Linux-only, offline durability experiment against real Host + official Chart.

No production writer/route, no user path/CLI input. Every mutable path is created
inside this test's TemporaryDirectory; Host and worker are stopped during I/O.
The original Electron worker does NOT honor the experimental journal lock.
"""
from __future__ import annotations

import asyncio
from copy import deepcopy
from contextlib import closing
from dataclasses import replace
import fcntl
import multiprocessing
import os
from pathlib import Path
import shutil
import signal
import sqlite3
import sys
import tempfile
from uuid import uuid4

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "tests/platform"))
from harness import prepare, running, route, window_state
from live_native_chart_module import bridge, claim, identity
from host.native_journal import Image, Intent, Journal, JournalConflict, MAX_JOURNAL
from talyx_sdk.atomic import write_atomic


def fsync_dir(path: Path) -> None:
    fd = os.open(path, os.O_RDONLY | os.O_DIRECTORY)
    try:
        os.fsync(fd)
    finally:
        os.close(fd)


def durable(path: Path, raw: bytes) -> None:
    write_atomic(path, raw, fsync=True)
    fsync_dir(path.parent)


def connect(path: Path):
    db = sqlite3.connect(path.as_uri() + "?mode=rw", uri=True, isolation_level=None, timeout=2)
    assert db.execute("PRAGMA journal_mode").fetchone()[0] == "wal"
    db.execute("PRAGMA synchronous=FULL")
    return db


def rows(db, workspace):
    return tuple(db.execute("SELECT id,workspace,revision,document,saved_revision,saved_document "
                            "FROM charts WHERE workspace=? ORDER BY id", (workspace,)))


def observed(snapshot, db, workspace):
    return Image(snapshot.read_bytes(), rows(db, workspace))


def write_rows(db, workspace, expected, target):
    """Full workspace CAS; no deletes/adoption, no non-chart table writes."""
    if rows(db, workspace) != expected:
        raise JournalConflict("Chart rows changed before write")
    for row in target:
        cid, ws, revision, doc, saved_revision, saved_doc = row
        assert ws == workspace
        cursor = db.execute("UPDATE charts SET revision=?,document=?,saved_revision=?,saved_document=? "
                            "WHERE workspace=? AND id=?", (revision, doc, saved_revision, saved_doc, ws, cid))
        assert cursor.rowcount == 1
    assert rows(db, workspace) == target


def install_fixture(snapshot, db_path, intent):
    """Test setup only: reset the stopped disposable copy to its actual before image."""
    with closing(connect(db_path)) as db:
        db.execute("BEGIN IMMEDIATE")
        write_rows(db, intent.workspace, intent.after.rows, intent.before.rows)
        db.execute("COMMIT")
    durable(snapshot, intent.before.snapshot)


def experiment(snapshot, db_path, journal_path, intent, mode, checkpoint):
    """Offline prototype; fcntl serializes test processes, NOT ordinary Host."""
    with journal_path.with_suffix(".lock").open("a+b") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        db = connect(db_path)
        try:
            if mode == "commit":
                if journal_path.exists():
                    raise JournalConflict("Transaction ID already journaled")
                db.execute("BEGIN IMMEDIATE")
                if observed(snapshot, db, intent.workspace) != intent.before:
                    raise JournalConflict("Initial image mismatch")
                j = Journal(intent, "prepared")
                durable(journal_path, j.encode()); checkpoint("prepared")
                write_rows(db, intent.workspace, intent.before.rows, intent.after.rows)
                checkpoint("database-uncommitted")
                db.execute("COMMIT"); checkpoint("database-committed")
                durable(journal_path, replace(j, phase="database").encode()); checkpoint("database-marker")
                if snapshot.read_bytes() != intent.before.snapshot:
                    raise JournalConflict("Snapshot changed before write")
                durable(snapshot, intent.after.snapshot); checkpoint("snapshot-replaced")
                durable(journal_path, replace(j, phase="snapshot").encode()); checkpoint("snapshot-marker")
                db.execute("BEGIN IMMEDIATE")
                if observed(snapshot, db, intent.workspace) != intent.after:
                    raise JournalConflict("Candidate image changed before commit marker")
                durable(journal_path, replace(j, phase="committed").encode()); checkpoint("committed")
                db.execute("COMMIT")
                return "committed"
            if mode != "recover":
                raise ValueError("Unsupported test mode")
            with journal_path.open("rb") as stream:
                j = Journal.decode(stream.read(MAX_JOURNAL + 1))
            if j.intent != intent:
                raise JournalConflict("Recovery transaction identity mismatch")
            db.execute("BEGIN IMMEDIATE")
            current = observed(snapshot, db, intent.workspace)
            result = j.recovery(current)
            if result == "conflict":
                raise JournalConflict("An ordinary or unknown value superseded this checkpoint")
            if result != "compensate":
                db.execute("COMMIT")
                return result
            if current.rows != intent.before.rows:
                write_rows(db, intent.workspace, current.rows, intent.before.rows)
            checkpoint("recovery-database-uncommitted")
            db.execute("COMMIT"); checkpoint("recovery-database-committed")
            if snapshot.read_bytes() != current.snapshot:
                raise JournalConflict("Snapshot changed during recovery")
            if current.snapshot != intent.before.snapshot:
                durable(snapshot, intent.before.snapshot)
            checkpoint("recovery-snapshot-replaced")
            db.execute("BEGIN IMMEDIATE")
            if observed(snapshot, db, intent.workspace) != intent.before:
                raise JournalConflict("Before image changed during recovery")
            durable(journal_path, replace(j, phase="aborted").encode()); checkpoint("aborted")
            db.execute("COMMIT")
            return "aborted"
        finally:
            db.close()


def kill_at(snapshot, db, journal, intent, mode, fault):
    """Parent sends actual SIGKILL while child is blocked at a durable boundary."""
    ctx = multiprocessing.get_context("fork")
    parent, child = ctx.Pipe()
    def run():
        def checkpoint(phase):
            if phase == fault:
                child.send(phase)
                child.recv()
        experiment(snapshot, db, journal, intent, mode, checkpoint)
    proc = ctx.Process(target=run)
    proc.start()
    child.close()
    try:
        assert parent.poll(15), f"Child never reached {fault}; exit={proc.exitcode}"
        assert parent.recv() == fault
        # An actual second process owns the same journal lock; a competing
        # recovery or writer cannot even open a SQLite transaction.
        try:
            experiment(snapshot, db, journal, intent, "recover", lambda _: None)
        except BlockingIOError:
            pass
        else:
            raise AssertionError("Competing offline checkpoint bypassed journal lock")
        os.kill(proc.pid, signal.SIGKILL)
        proc.join(15)
        assert proc.exitcode == -signal.SIGKILL
    finally:
        if proc.is_alive():
            proc.kill()
            proc.join()
        parent.close()


def test_state(snapshot, db, intent, expected):
    with closing(connect(db)) as connection:
        assert observed(snapshot, connection, intent.workspace) == expected
        assert connection.execute("PRAGMA integrity_check").fetchone() == ("ok",)


def expect_conflict(fn):
    try:
        fn()
    except JournalConflict:
        return
    raise AssertionError("Expected fail-closed conflict")


async def main():
    with tempfile.TemporaryDirectory(prefix="talyx-native-durability-") as directory:
        d = Path(directory)
        official = prepare(d / "modules", ("market",))
        (official / "chart").symlink_to(ROOT / "modules/chart", target_is_directory=True)
        async with running(d, official_root=official, wait=("market", "chart")) as p:
            ws = await p.workspace("Durability fixture")
            chart = await p.call("chart.write_chart", {"operation": {"op": "create", "symbol": "okx:BTC/USDT",
                                 "timeframe": "1m"}}, workspace=ws)
            cid, rev = chart["chartId"], chart["revision"]
            await route(p, "chart", "POST", "/charts/save", ws, {"charts": [{"chartId": cid, "revision": rev}]})
            state = window_state({"id": "chart", "kind": "module:chart", "state": {"panelType": "chart.main",
                                  "state": {"version": 1, "layout": {"charts": [cid], "active": cid,
                                  "opaqueLayout": [None, {"retain": 17}]}, "revisions": {cid: rev},
                                  "opaque": [{"future": None}]}}})
            saved = await p.host.workspaces.save({"name": "Durability fixture", "workspace": state}, ws)
            snapshot = p.host.workspaces._snapshot_path(saved["snapshotId"])
            db = next((d / "data").rglob("chart.db"))
            with closing(connect(db)) as connection:
                before = observed(snapshot, connection, ws)
            b, stamp = await bridge(p)
            pair = await claim(p, "native-window-owner", stamp, identity(p, stamp, ws, saved))
            assert pair is not None
            module = await claim(p, "native-chart-module", stamp,
                                 identity(p, stamp, ws, saved, ownerGeneration=pair[1]["generation"],
                                          chartId=cid, chartRevision=rev))
            assert module is not None and module[1]["streamReady"] and not module[1]["writeAuthorized"]
            owner_identity = identity(p, stamp, ws, saved)
            await module[0].close()
            await pair[0].close()
            await b.close()
            # A genuine ordinary edit + actual Host save then Chart onSaved hook
            # captures the candidate. No native mutation permission is involved.
            edited = await p.call("chart.write_chart", {"operation": {"op": "edit", "chartId": cid,
                "baseRevision": rev, "changes": [{"kind": "drawing", "tool": "hline",
                  "points": [{"time": "2026-12-31T00:00:00Z", "price": 117.0}]}]}}, workspace=ws)
            candidate = deepcopy(state)
            candidate["panels"][0]["state"]["state"]["revisions"][cid] = edited["revision"]
            await p.call("platform.workspace.save", {"name": "Durability fixture", "workspace": candidate,
                         "snapshotId": saved["snapshotId"], "expectedRevision": saved["revision"]}, workspace=ws)
            await route(p, "chart", "POST", "/charts/save", ws,
                        {"charts": [{"chartId": cid, "revision": edited["revision"]}]})
            with closing(connect(db)) as connection:
                after = observed(snapshot, connection, ws)
            actual_after = await p.call("chart.read_chart", {"view": "list"}, workspace=ws)
        intent = Intent(uuid4().hex, ws, saved["snapshotId"], stamp["bootId"], owner_identity["pid"],
                        owner_identity["digest"], pair[1]["generation"], module[1]["generation"], before, after)
        intent.validate()
        assert before != after
        # Host and worker have both exited. No journal code has been called by
        # Host, no user workspace exists in this profile.
        snapshot_rel, db_rel = snapshot.relative_to(d / "data"), db.relative_to(d / "data")
        phases = ("prepared", "database-uncommitted", "database-committed", "database-marker",
                  "snapshot-replaced", "snapshot-marker", "committed")
        async def restart_profile(data, image):
            async with running(d, official_root=official, wait=("market", "chart"), data_dir=data) as p:
                record = await p.host.workspaces.load(intent.snapshot_id)
                import orjson
                assert record == orjson.loads(image.snapshot)
                expected = image.rows[0][2]
                lists = await p.call("chart.read_chart", {"view": "list"}, workspace=ws)
                assert len(lists["charts"]) == 1 and lists["charts"][0]["revision"] == expected, lists
                if image == after:
                    assert lists == actual_after
            test_state(data / snapshot_rel, data / db_rel, intent, image)
        def trial(name):
            data = d / name
            shutil.copytree(d / "data", data)
            profile_snapshot, profile_db = data / snapshot_rel, data / db_rel
            journal = data / "prototype-journal.json"
            install_fixture(profile_snapshot, profile_db, intent)
            return data, profile_snapshot, profile_db, journal

        for phase in phases:
            data, snap, database, journal = trial(phase)
            kill_at(snap, database, journal, intent, "commit", phase)
            expected = after if phase == "committed" else before
            result = experiment(snap, database, journal, intent, "recover", lambda _: None)
            assert result == ("retain-commit" if phase == "committed" else "aborted")
            test_state(snap, database, intent, expected)
            assert experiment(snap, database, journal, intent, "recover", lambda _: None) == (
                "retain-commit" if expected == after else "retain-abort")
            expect_conflict(lambda: experiment(snap, database, journal, intent, "commit", lambda _: None))
            if phase in ("database-committed", "committed"):
                await restart_profile(data, expected)
            print("SIGKILL commit boundary:", phase, "recovered", result, flush=True)

        for phase in ("recovery-database-uncommitted", "recovery-database-committed",
                      "recovery-snapshot-replaced", "aborted"):
            data, snap, database, journal = trial(phase)
            kill_at(snap, database, journal, intent, "commit", "snapshot-marker")
            kill_at(snap, database, journal, intent, "recover", phase)
            assert experiment(snap, database, journal, intent, "recover", lambda _: None) in ("aborted", "retain-abort")
            test_state(snap, database, intent, before)
            if phase == "recovery-database-committed":
                await restart_profile(data, before)
            print("SIGKILL compensation boundary:", phase, "recovered exact before", flush=True)

        # Actual ordinary Host and Chart worker can supersede an interrupted
        # prototype. Recovery must refuse BOTH sides, not restore a stale image.
        data, snap, database, journal = trial("ordinary-wins")
        kill_at(snap, database, journal, intent, "commit", "snapshot-marker")
        async with running(d, official_root=official, wait=("market", "chart"), data_dir=data) as p:
            record = await p.host.workspaces.load(intent.snapshot_id)
            await p.host.workspaces.rename_saved(intent.snapshot_id, "Ordinary newer name", record["revision"])
            newest = await p.call("chart.write_chart", {"operation": {"op": "edit", "chartId": cid,
                "baseRevision": edited["revision"], "changes": [{"kind": "drawing", "tool": "hline",
                   "points": [{"time": "2026-12-31T01:00:00Z", "price": 121.0}]}]}}, workspace=ws)
            await route(p, "chart", "POST", "/charts/save", ws,
                        {"charts": [{"chartId": cid, "revision": newest["revision"]}]})
        with closing(connect(database)) as connection:
            superseding = observed(snap, connection, ws)
        assert superseding.snapshot not in (before.snapshot, after.snapshot)
        assert superseding.rows not in (before.rows, after.rows)
        old_journal = journal.read_bytes()
        expect_conflict(lambda: experiment(snap, database, journal, intent, "recover", lambda _: None))
        test_state(snap, database, intent, superseding)
        assert journal.read_bytes() == old_journal

        # One divergent store is sufficient, even if the other is exactly the
        # candidate; a mismatched transaction cannot be replayed either.
        data, snap, database, journal = trial("one-store-conflict")
        kill_at(snap, database, journal, intent, "commit", "snapshot-marker")
        durable(snap, superseding.snapshot)
        mixed = Image(superseding.snapshot, after.rows)
        expect_conflict(lambda: experiment(snap, database, journal, intent, "recover", lambda _: None))
        test_state(snap, database, intent, mixed)
        expect_conflict(lambda: experiment(snap, database, journal, replace(intent, txn=uuid4().hex),
                                           "recover", lambda _: None))
        test_state(snap, database, intent, mixed)

        data, snap, database, journal = trial("database-only-conflict")
        kill_at(snap, database, journal, intent, "commit", "snapshot-marker")
        with closing(connect(database)) as connection:
            connection.execute("BEGIN IMMEDIATE")
            write_rows(connection, ws, after.rows, superseding.rows)
            connection.execute("COMMIT")
        mixed = Image(after.snapshot, superseding.rows)
        expect_conflict(lambda: experiment(snap, database, journal, intent, "recover", lambda _: None))
        test_state(snap, database, intent, mixed)
        print("Verified 7 commit + 4 compensation SIGKILL boundaries, 3 real Host/worker restarts, "
              "ordinary newer snapshot+Chart edit priority, both single-store conflicts, cross-process lock exclusion, replay and exact opaque retention.")


if __name__ == "__main__":
    asyncio.run(main())
