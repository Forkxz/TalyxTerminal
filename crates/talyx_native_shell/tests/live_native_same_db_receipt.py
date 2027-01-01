"""Stage 15: actual Chart SQLite rows + transaction receipt in the SAME commit.

Linux-only disposable lab; no public writer, production route, Store mutation
entrypoint, or recovery command. Actual Host/official Chart create the images,
then are entirely stopped. The separate storage process acquires the real
HostInstance profile lock and uses SQLite FULL/BEGIN IMMEDIATE in chart.db.
Test parents kill it at actual commit/compensation boundaries.
"""
from __future__ import annotations

import asyncio
from contextlib import closing
from copy import deepcopy
from dataclasses import replace
import multiprocessing
import os
from pathlib import Path
import shutil
import signal
import sqlite3
import sys
import tempfile
from uuid import uuid4

import orjson
import psutil

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "tests/platform"))
from harness import prepare, running, route, window_state
from host.instance import HostAlreadyRunning, HostInstance
from host.native_journal import Image, Intent, Journal, JournalConflict, MAX_JOURNAL
from host.native_transaction import decide, identity
from live_native_durability import connect, durable, install_fixture, observed, write_rows
from live_native_startup_fence import (
    exited, launch, mark_chart, mark_host, read_profile, refuse_cli, reset_fixture_only, stop,
    with_offline_lock,
)
from talyx_sdk.native_save_fence import (
    CHART_LEDGER, HOST_MARKER, FenceMarker, InvalidFence, _chart_marker, _host_marker, admission_state,
)

RECEIPT_TABLE = "native_save_fixture_receipt"
JOURNAL_NAME = "platform/native-save-fixture-journal.json"


def paths(root: Path, intent: Intent):
    data = root / "data"
    return (data, data / "platform/snapshots" / (intent.snapshot_id + ".json"),
            data / "modules/chart/chart.db", data / JOURNAL_NAME)


def receipt(db) -> FenceMarker | None:
    kind = db.execute("SELECT type FROM sqlite_schema WHERE name=?", (RECEIPT_TABLE,)).fetchone()
    if kind is None:
        return None
    if kind != ("table",):
        raise JournalConflict("Unexpected same-DB receipt schema")
    rows = db.execute(f"SELECT singleton,marker FROM {RECEIPT_TABLE} LIMIT 2").fetchall()
    if len(rows) != 1 or rows[0][0] != 1:
        raise JournalConflict("Missing/ambiguous same-DB receipt")
    try:
        return FenceMarker.decode(rows[0][1])
    except InvalidFence as exc:
        raise JournalConflict("Corrupt same-DB receipt") from exc


def put_receipt(db, expected: FenceMarker | None, target: FenceMarker):
    """CAS inside the SAME active SQLite transaction as scoped Chart row writes."""
    assert db.in_transaction
    if receipt(db) != expected:
        raise JournalConflict("Same-DB receipt changed")
    if expected is None:
        db.execute(f"CREATE TABLE {RECEIPT_TABLE}(singleton INTEGER PRIMARY KEY CHECK(singleton=1), marker BLOB NOT NULL)")
        db.execute(f"INSERT INTO {RECEIPT_TABLE} VALUES(1,?)", (target.encode(),))
    else:
        changed = db.execute(f"UPDATE {RECEIPT_TABLE} SET marker=? WHERE singleton=1 AND marker=?",
                             (target.encode(), expected.encode())).rowcount
        if changed != 1:
            raise JournalConflict("Same-DB receipt CAS failed")
    assert receipt(db) == target


def verified_admission(data, intent):
    expected = identity(intent)
    # Independent quarantine markers are NOT the atomic chart.db receipt.
    try:
        a, b = _host_marker(data / HOST_MARKER), _chart_marker(data / CHART_LEDGER)
    except (InvalidFence, OSError, sqlite3.Error) as exc:
        raise JournalConflict("Corrupt participant identity") from exc
    if a != expected or b != expected or admission_state(data) != "pending":
        raise JournalConflict("Incomplete or mismatched participant identity")


def read_journal(path, intent):
    try:
        with path.open("rb") as stream:
            journal = Journal.decode(stream.read(MAX_JOURNAL + 1))
    except OSError as exc:
        raise JournalConflict("Missing durable journal") from exc
    if journal.intent != intent:
        raise JournalConflict("Exact transaction intent mismatch")
    return journal


def storage_participant(root: Path, intent: Intent, mode, checkpoint=lambda _: None):
    """Explicitly disposable, offline, exclusive profile participant.

    There is no exposed command accepting a real path. The only callers create
    child profiles inside this harness's TemporaryDirectory, after proving all
    originating actual worker processes exited. HostInstance excludes actual
    Host startup; already-running/older workers are NOT represented by a lock.
    """
    assert (root / "TEST_ONLY_NATIVE_RECEIPT").read_text() == "disposable\n"
    data, snapshot, database, journal_path = paths(root, intent)
    lock = HostInstance(data)
    lock.acquire({"port": 0})
    try:
        with closing(connect(database)) as db:
            db.execute("BEGIN IMMEDIATE")
            current = observed(snapshot, db, intent.workspace)
            marker = receipt(db)
            pending = identity(intent)
            if mode == "commit":
                if (marker is not None or journal_path.exists() or admission_state(data) != "clear"
                        or current != intent.before):
                    raise JournalConflict("Replay, scope conflict or initial state changed")
                # First quarantine Host/Chart startup, before any durable DB/file
                # mutation. A half-installed participant requires reconciliation,
                # not automatic repair. The separate marker ledger is not proof
                # of the actual chart.db update.
                mark_host(data, pending); checkpoint("host-marker")
                journal = Journal(intent, "prepared")
                durable(journal_path, journal.encode()); checkpoint("journal-prepared")
                mark_chart(data, pending); checkpoint("participants-pending")
                verified_admission(data, intent)
                put_receipt(db, None, pending); checkpoint("receipt-uncommitted")
                write_rows(db, intent.workspace, intent.before.rows, intent.after.rows)
                checkpoint("rows-and-receipt-uncommitted")
                db.execute("COMMIT"); checkpoint("database-committed")
                durable(journal_path, replace(journal, phase="database").encode()); checkpoint("database-marker")
                if snapshot.read_bytes() != intent.before.snapshot:
                    raise JournalConflict("Snapshot CAS failed")
                durable(snapshot, intent.after.snapshot); checkpoint("snapshot-replaced")
                durable(journal_path, replace(journal, phase="snapshot").encode()); checkpoint("snapshot-marker")
                db.execute("BEGIN IMMEDIATE")
                if observed(snapshot, db, intent.workspace) != intent.after or receipt(db) != pending:
                    raise JournalConflict("Candidate or receipt changed")
                # The durable Host decision precedes finalization of the receipt.
                durable(journal_path, replace(journal, phase="committed").encode()); checkpoint("durable-decision")
                put_receipt(db, pending, identity(intent, "committed")); checkpoint("finalize-uncommitted")
                db.execute("COMMIT"); checkpoint("finalize-committed")
                return "committed"

            if mode != "recover":
                raise ValueError("Unsupported fixture mode")
            journal = read_journal(journal_path, intent)
            verified_admission(data, intent)
            decision = decide(journal, marker, current)
            if decision == "conflict":
                raise JournalConflict("Unknown image or unproven same-DB transaction identity")
            if decision in ("retain-commit", "retain-abort"):
                db.execute("COMMIT")
                return decision
            if decision == "finalize-commit":
                put_receipt(db, pending, identity(intent, "committed")); checkpoint("finalize-uncommitted")
                db.execute("COMMIT"); checkpoint("finalize-committed")
                return "committed"
            if decision == "compensate-database":
                write_rows(db, intent.workspace, intent.after.rows, intent.before.rows)
                checkpoint("compensated-rows-uncommitted")
            if decision in ("abort-unapplied", "compensate-database"):
                put_receipt(db, marker, identity(intent, "aborted")); checkpoint("compensation-uncommitted")
            else:
                assert decision == "finish-abort" and marker == identity(intent, "aborted")
            db.execute("COMMIT"); checkpoint("compensation-db")
            if snapshot.read_bytes() != current.snapshot:
                raise JournalConflict("Snapshot changed during compensation")
            if current.snapshot != intent.before.snapshot:
                durable(snapshot, intent.before.snapshot)
            checkpoint("compensation-file")
            db.execute("BEGIN IMMEDIATE")
            if observed(snapshot, db, intent.workspace) != intent.before or receipt(db) != identity(intent, "aborted"):
                raise JournalConflict("Before state/receipt changed")
            durable(journal_path, replace(journal, phase="aborted").encode()); checkpoint("aborted-decision")
            db.execute("COMMIT")
            return "aborted"
    finally:
        lock.close()


def kill_at(root, intent, mode, fault):
    ctx = multiprocessing.get_context("fork")
    parent, child = ctx.Pipe()
    def run():
        def hold(phase):
            if phase == fault:
                child.send(phase)
                child.recv()
        storage_participant(root, intent, mode, hold)
    proc = ctx.Process(target=run)
    proc.start()
    child.close()
    try:
        assert parent.poll(20) and parent.recv() == fault, (mode, fault, proc.exitcode)
        # Actual Host's canonical per-profile lock is still held by the
        # participant; another participant or a Host cannot enter.
        competing = HostInstance(root / "data")
        try:
            competing.acquire({"port": 0})
        except HostAlreadyRunning:
            pass
        else:
            competing.close()
            raise AssertionError("Profile lock bypassed")
        os.kill(proc.pid, signal.SIGKILL)
        proc.join(15)
        assert proc.exitcode == -signal.SIGKILL
    finally:
        if proc.is_alive():
            proc.kill()
            proc.join()
        parent.close()


def inspect(root, intent):
    data, snapshot, database, journal = paths(root, intent)
    with closing(connect(database)) as db:
        assert db.execute("PRAGMA integrity_check").fetchone() == ("ok",)
        return observed(snapshot, db, intent.workspace), receipt(db)


def conflict(fn):
    try:
        fn()
    except JournalConflict:
        return
    raise AssertionError("Expected fail-closed conflict")


def assert_unchanged_after_conflict(root, intent, fn):
    data, snapshot, database, journal = paths(root, intent)
    current, marker = inspect(root, intent)
    raw = journal.read_bytes() if journal.exists() else None
    host_marker = (data / HOST_MARKER).read_bytes() if (data / HOST_MARKER).exists() else None
    chart_marker = _chart_marker(data / CHART_LEDGER)
    conflict(fn)
    assert inspect(root, intent) == (current, marker)
    assert (journal.read_bytes() if journal.exists() else None) == raw
    assert ((data / HOST_MARKER).read_bytes() if (data / HOST_MARKER).exists() else None) == host_marker
    assert _chart_marker(data / CHART_LEDGER) == chart_marker


def release_disposable_only(root, intent, expected):
    """Fixture-only removal of quarantine markers after proved terminal state.

    Keep the journal and same-DB receipt for replay evidence. This does NOT
    implement production terminal marker release or crash recovery of release.
    The actual worker does not yet consult this experimental receipt table.
    """
    data, snapshot, database, journal_path = paths(root, intent)
    def do():
        j = read_journal(journal_path, intent)
        verified_admission(data, intent)
        image, actual = inspect(root, intent)
        assert image == expected and decide(j, actual, image) in ("retain-commit", "retain-abort")
        reset_fixture_only(data)
    with_offline_lock(data, do)


def actual_worker_pids(p):
    result=set()
    for process in p.host.supervisor.processes.values():
        pid=process.process.pid
        result.add(pid)
        try:
            result.update(child.pid for child in psutil.Process(pid).children(recursive=True))
        except psutil.NoSuchProcess:
            pass
    return result


def verify_actual_restart(root, intent, expected, ordinary_edit=False):
    """Genuine Host and official Chart after exclusive test-only terminal release."""
    data, snapshot, database, journal = paths(root, intent)
    lock = HostInstance(data)
    lock.acquire({"port": 0})
    async def run():
        async with running(root, official_root=root/"modules", wait=("market","chart")) as p:
            assert await p.host.workspaces.load(intent.snapshot_id) == orjson.loads(expected.snapshot)
            listing = await p.call("chart.read_chart", {"view": "list"}, workspace=intent.workspace)
            assert len(listing["charts"]) == 1 and listing["charts"][0]["revision"] == expected.rows[0][2]
            if ordinary_edit:
                # Real newer ordinary worker edit + Host snapshot save + worker
                # onSaved, using only the disposable scope.
                chart_id, _, rev, *_ = expected.rows[0]
                edited = await p.call("chart.write_chart", {"operation": {"op": "edit", "chartId": chart_id,
                    "baseRevision": rev, "changes": [{"kind": "drawing", "tool": "hline",
                    "points": [{"time": "2026-12-31T01:00:00Z", "price": 131.0}]}]}}, workspace=intent.workspace)
                current = orjson.loads(expected.snapshot)
                layout = deepcopy(current["workspace"])
                layout["panels"][0]["state"]["state"]["revisions"][chart_id] = edited["revision"]
                await p.call("platform.workspace.save", {"name": "Ordinary newer fixture", "workspace": layout,
                    "snapshotId": intent.snapshot_id, "expectedRevision": current["revision"]}, workspace=intent.workspace)
                await route(p, "chart", "POST", "/charts/save", intent.workspace,
                            {"charts": [{"chartId": chart_id, "revision": edited["revision"]}]})
            return actual_worker_pids(p)
    try:
        pids=asyncio.run(run())
        assert all(exited(pid) for pid in pids), "Reopened worker/descendant still alive"
    finally:
        lock.close()
    if not ordinary_edit:
        assert read_profile(data, intent) == expected
    else:
        newer = read_profile(data, intent)
        assert newer.snapshot != expected.snapshot and newer.rows != expected.rows
        return newer


def seed_other_workspace(root):
    """A genuine separate Chart/snapshot in the same fixture DB, not in the intent."""
    data = root / "data"
    lock = HostInstance(data)
    lock.acquire({"port": 0})
    async def run():
        async with running(root, official_root=root/"modules", wait=("market","chart")) as p:
            ws = await p.workspace("Unrelated receipt fixture")
            chart = await p.call("chart.write_chart", {"operation": {"op": "create",
                                 "symbol": "okx:BTC/USDT", "timeframe": "1m"}}, workspace=ws)
            cid, rev = chart["chartId"], chart["revision"]
            await route(p, "chart", "POST", "/charts/save", ws, {"charts":[{"chartId":cid,"revision":rev}]})
            state = window_state({"id":"unrelated", "kind":"module:chart", "state":{"panelType":"chart.main",
                "state":{"version":1,"layout":{"charts":[cid],"active":cid},"revisions":{cid:rev},
                         "opaque":{"keep":[None,17]}}}})
            saved = await p.host.workspaces.save({"name":"Unrelated receipt fixture","workspace":state},ws)
            return ws, saved["snapshotId"], actual_worker_pids(p)
    try:
        ws, sid, pids = asyncio.run(run())
        assert all(exited(pid) for pid in pids), "Unrelated seed worker/descendant still alive"
    finally:
        lock.close()
    return ws, sid, read_other(root, ws, sid)


def read_other(root, ws, sid):
    data=root/"data"
    with closing(connect(data/"modules/chart/chart.db")) as db:
        return observed(data/"platform/snapshots"/(sid+".json"),db,ws)


def main():
    if sys.platform != "linux":
        raise RuntimeError("Linux-only process fault-injection experiment")
    with tempfile.TemporaryDirectory(prefix="talyx-native-same-db-") as directory:
        root = Path(directory)
        official = prepare(root/"modules", ("market",))
        (official/"chart").symlink_to(ROOT/"modules/chart", target_is_directory=True)
        original, pipe, ready = launch(root, should_seed=True)
        try:
            intent = ready["intent"]
            descendants = [process.pid for process in psutil.Process(ready["host"]).children(recursive=True)]
            assert read_profile(root/"data", intent) == intent.after
            stop(original, pipe)
        finally:
            if original.is_alive():
                original.kill()
                original.join(10)
        assert all(exited(pid) for pid in set(descendants) | set(ready["modules"].values()))
        intent.validate()
        other_ws, other_sid, other_image = seed_other_workspace(root)
        assert other_ws != intent.workspace and other_image.rows and read_profile(root/"data",intent)==intent.after
        trials=[]

        def trial(name):
            sub = root/name
            sub.mkdir()
            (sub/"TEST_ONLY_NATIVE_RECEIPT").write_text("disposable\n")
            shutil.copytree(root/"data", sub/"data")
            shutil.copytree(root/"user", sub/"user")
            (sub/"modules").symlink_to(official, target_is_directory=True)
            data, snapshot, database, journal = paths(sub, intent)
            with_offline_lock(data, lambda: install_fixture(snapshot, database, intent))
            assert inspect(sub, intent) == (intent.before, None)
            assert read_other(sub,other_ws,other_sid)==other_image
            trials.append(sub)
            return sub

        # Half-installed admission is deliberately quarantined, not silently
        # compensated without both participant identities. No mutation occurred.
        for fault in ("host-marker", "journal-prepared"):
            sub = trial(fault)
            kill_at(sub, intent, "commit", fault)
            assert inspect(sub, intent) == (intent.before, None)
            refuse_cli(sub, "host-only")
            assert_unchanged_after_conflict(sub, intent, lambda: storage_participant(sub,intent,"recover"))
            print("SIGKILL before both participants installed:", fault, "quarantined unchanged", flush=True)

        phases = ("participants-pending", "receipt-uncommitted", "rows-and-receipt-uncommitted",
                  "database-committed", "database-marker", "snapshot-replaced", "snapshot-marker",
                  "durable-decision", "finalize-uncommitted", "finalize-committed")
        for fault in phases:
            sub = trial(fault)
            kill_at(sub, intent, "commit", fault)
            current, marker = inspect(sub, intent)
            if fault in ("participants-pending", "receipt-uncommitted", "rows-and-receipt-uncommitted"):
                assert current == intent.before and marker is None, "Uncommitted identity and rows did not roll back together"
            else:
                assert current.rows == intent.after.rows and marker is not None
                expected_phase = "committed" if fault == "finalize-committed" else "pending"
                assert marker == identity(intent,expected_phase), "Receipt and actual after rows not atomic"
            committed = fault in ("durable-decision", "finalize-uncommitted", "finalize-committed")
            expected = intent.after if committed else intent.before
            if fault in ("database-committed", "durable-decision"):
                refuse_cli(sub,"pending")
            assert storage_participant(sub,intent,"recover") in (("committed","retain-commit") if committed else ("aborted",))
            terminal = "committed" if committed else "aborted"
            assert inspect(sub,intent) == (expected,identity(intent,terminal))
            assert storage_participant(sub,intent,"recover") == ("retain-commit" if committed else "retain-abort")
            assert_unchanged_after_conflict(sub,intent,lambda: storage_participant(sub,intent,"commit"))
            if fault in ("database-committed","durable-decision"):
                release_disposable_only(sub,intent,expected)
                verify_actual_restart(sub,intent,expected)
            print("SIGKILL commit boundary:", fault, "verified exact", terminal, flush=True)

        for fault in ("compensated-rows-uncommitted","compensation-uncommitted","compensation-db",
                      "compensation-file","aborted-decision"):
            sub=trial(fault)
            kill_at(sub,intent,"commit","snapshot-marker")
            kill_at(sub,intent,"recover",fault)
            current, marker=inspect(sub,intent)
            if fault in ("compensated-rows-uncommitted","compensation-uncommitted"):
                assert current.rows==intent.after.rows and marker==identity(intent)
            else:
                assert current.rows==intent.before.rows and marker==identity(intent,"aborted")
            assert storage_participant(sub,intent,"recover") in ("aborted","retain-abort")
            assert inspect(sub,intent)==(intent.before,identity(intent,"aborted"))
            if fault=="compensation-db":
                release_disposable_only(sub,intent,intent.before)
                verify_actual_restart(sub,intent,intent.before)
            print("SIGKILL compensation boundary:",fault,"verified atomic before receipt",flush=True)

        sub=trial("recover-finalization")
        kill_at(sub,intent,"commit","durable-decision")
        kill_at(sub,intent,"recover","finalize-uncommitted")
        assert inspect(sub,intent)==(intent.after,identity(intent))
        assert storage_participant(sub,intent,"recover")=="committed"
        assert inspect(sub,intent)==(intent.after,identity(intent,"committed"))
        print("SIGKILL during recovery finalization: idempotent commit",flush=True)

        # Matching candidate bytes without its same-DB receipt cannot prove
        # authorship. Test setup inserts the after rows/file without a receipt,
        # while both independent participant markers and the journal are valid.
        sub=trial("same-image-no-receipt")
        kill_at(sub,intent,"commit","participants-pending")
        data,snap,database,journal=paths(sub,intent)
        def matching_without_receipt():
            with closing(connect(database)) as db:
                db.execute("BEGIN IMMEDIATE")
                write_rows(db,intent.workspace,intent.before.rows,intent.after.rows)
                db.execute("COMMIT")
            durable(snap,intent.after.snapshot)
        with_offline_lock(data,matching_without_receipt)
        assert inspect(sub,intent)==(intent.after,None)
        assert_unchanged_after_conflict(sub,intent,lambda: storage_participant(sub,intent,"recover"))

        # Real same-DB identity mismatch, corrupt receipt, replayed transaction,
        # and independent participant marker mismatch prevent all compensation.
        sub=trial("mismatched-receipt")
        kill_at(sub,intent,"commit","snapshot-marker")
        data,snap,database,journal=paths(sub,intent)
        def change_receipt(value):
            with closing(connect(database)) as db:
                db.execute("BEGIN IMMEDIATE")
                db.execute(f"UPDATE {RECEIPT_TABLE} SET marker=? WHERE singleton=1",(value,))
                db.execute("COMMIT")
        with_offline_lock(data,lambda: change_receipt(replace(identity(intent),intent_hash="0"*64).encode()))
        assert_unchanged_after_conflict(sub,intent,lambda: storage_participant(sub,intent,"recover"))
        with_offline_lock(data,lambda: change_receipt(b"invalid receipt"))
        raw=journal.read_bytes()
        conflict(lambda: storage_participant(sub,intent,"recover"))
        assert read_profile(data,intent)==intent.after and journal.read_bytes()==raw
        with closing(connect(database)) as db:
            assert db.execute(f"SELECT marker FROM {RECEIPT_TABLE}").fetchone()==(b"invalid receipt",)
        with_offline_lock(data,lambda: change_receipt(identity(intent).encode()))
        assert_unchanged_after_conflict(sub,intent,lambda: storage_participant(sub,replace(intent,txn=uuid4().hex),"recover"))
        with_offline_lock(data,lambda: mark_chart(data,replace(identity(intent),transaction=uuid4().hex)))
        assert_unchanged_after_conflict(sub,intent,lambda: storage_participant(sub,intent,"recover"))

        # Once a verified terminal fixture is released, ordinary writes have
        # priority. Stale recovery sees exact old identity but *newer* rows and
        # snapshot and must refuse without touching either or its receipt.
        sub=trial("ordinary-newer")
        assert storage_participant(sub,intent,"commit")=="committed"
        release_disposable_only(sub,intent,intent.after)
        newer=verify_actual_restart(sub,intent,intent.after,ordinary_edit=True)
        data,snap,database,journal=paths(sub,intent)
        with_offline_lock(data,lambda: (mark_host(data,identity(intent)),mark_chart(data,identity(intent))))
        assert inspect(sub,intent)==(newer,identity(intent,"committed"))
        assert_unchanged_after_conflict(sub,intent,lambda: storage_participant(sub,intent,"recover"))
        refuse_cli(sub,"pending")
        assert inspect(sub,intent)==(newer,identity(intent,"committed"))

        # A pending transaction cannot normally launch Host (stage 13). To
        # emulate an older/non-cooperating ordinary participant in this lab,
        # deliberately remove only fixture guards under exclusion, perform a
        # real ordinary write, then reinstate the exact old guards. Recovery
        # must refuse compensation, even with the old pending receipt intact.
        sub=trial("ordinary-newer-pending")
        kill_at(sub,intent,"commit","snapshot-marker")
        refuse_cli(sub,"pending")
        data,snap,database,journal=paths(sub,intent)
        with_offline_lock(data,lambda: reset_fixture_only(data))
        newer_pending=verify_actual_restart(sub,intent,intent.after,ordinary_edit=True)
        with_offline_lock(data,lambda: (mark_host(data,identity(intent)),mark_chart(data,identity(intent))))
        assert inspect(sub,intent)==(newer_pending,identity(intent))
        assert_unchanged_after_conflict(sub,intent,lambda: storage_participant(sub,intent,"recover"))
        # Both one-store conflicts are independently sufficient, even if the
        # other store is the recognized exact after candidate. The divergent
        # images came from the actual ordinary edit above.
        for side in ("snapshot","database"):
            sub=trial("ordinary-conflict-"+side)
            kill_at(sub,intent,"commit","snapshot-marker")
            data,snap,database,journal=paths(sub,intent)
            def divergent():
                if side=="snapshot":
                    durable(snap,newer_pending.snapshot)
                else:
                    with closing(connect(database)) as db:
                        db.execute("BEGIN IMMEDIATE")
                        write_rows(db,intent.workspace,intent.after.rows,newer_pending.rows)
                        db.execute("COMMIT")
            with_offline_lock(data,divergent)
            expected=Image(newer_pending.snapshot,intent.after.rows) if side=="snapshot" else Image(intent.after.snapshot,newer_pending.rows)
            assert inspect(sub,intent)==(expected,identity(intent))
            assert_unchanged_after_conflict(sub,intent,lambda: storage_participant(sub,intent,"recover"))

        for cloned in trials:
            assert read_other(cloned,other_ws,other_sid)==other_image, cloned.name
        print("Verified 12 commit-boundary, 5 compensation-boundary and 1 recovery-finalization real SIGKILL "
              "fault points, actual same-DB atomic receipt+rows, five real terminal/reopen or non-cooperating fixture Host/Chart runs, "
              "startup quarantine, matching-image missing receipt, mismatched/corrupt/replay identity refusal, "
              "ordinary newer state (terminal/pending and both one-store conflicts) and unrelated saved Chart/snapshot untouched across all trials. "
              "Fixture-only release; no live native worker save.",flush=True)


if __name__=="__main__":
    main()
