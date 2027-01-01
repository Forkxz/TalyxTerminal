"""Actual original worker's explicitly disposable dirty-save participant.
The event loop stays quiescent across the bounded cross-store decision window;
no ordinary store write can interleave. Ambiguous timeout exits, startup
fence remains quarantined until a separate verified recovery.
"""
from __future__ import annotations
from contextlib import closing
from pathlib import Path
import os
import sqlite3
import time

from host.native_dirty_save import (CHECKPOINT,DECISION,read_journal,raw_rows,edit_receipt,
                                    durable_json,require)
from talyx_sdk.native_save_fence import (HOST_MARKER,CHART_LEDGER,CHART_RECEIPT_TABLE,
                                        _host_marker,_chart_marker,database_receipt)
from talyx_sdk.atomic import write_atomic

def ledger(root,marker,initial=False):
    path=root/CHART_LEDGER
    with closing(sqlite3.connect(path,isolation_level=None)) as db:
        db.execute("PRAGMA journal_mode=DELETE")
        db.execute("PRAGMA synchronous=FULL")
        db.execute("BEGIN IMMEDIATE")
        if initial:
            db.execute("CREATE TABLE native_save_fence(singleton INTEGER PRIMARY KEY CHECK(singleton=1), marker BLOB NOT NULL)")
            db.execute("INSERT INTO native_save_fence VALUES(1,?)",(marker.encode(),))
        else:
            old=db.execute("SELECT marker FROM native_save_fence WHERE singleton=1").fetchone()
            require(old is not None and old[0]==pending_marker(marker).encode(),"Independent worker ledger changed")
            db.execute("UPDATE native_save_fence SET marker=? WHERE singleton=1",(marker.encode(),))
        db.execute("COMMIT")
    fd=os.open(path.parent,os.O_RDONLY|os.O_DIRECTORY)
    try:os.fsync(fd)
    finally:os.close(fd)

def pending_marker(marker):
    from dataclasses import replace
    return replace(marker,phase="pending")

def compare_rows(db,expected,replacement):
    for old,new in zip(expected,replacement,strict=True):
        require(old[:4]==new[:4],"Not a saved-only row update")
        changed=db.execute("UPDATE charts SET saved_revision=?,saved_document=? WHERE id=? AND workspace=? AND revision=? AND document=? AND saved_revision=? AND saved_document=?",
                           (new[4],new[5],*old)).rowcount
        require(changed==1,"Saved row CAS failed")

def execute(app,identity,binding,message):
    import json
    root=app.store.path.resolve().parents[2]
    journal=read_journal(root);intent=journal.intent;marker=intent.marker()
    require(journal.phase=="prepared" and message=={"kind":"save_begin","scope":binding,"capture":intent.capture,"transaction":marker.transaction}
            and intent.scope==binding and binding.get("saveFixture") is True
            and identity.pid==os.getpid() and app.charts.native_module_identities.get(identity.workspace) is identity
            and app.charts.native_module_reservations.get(identity.workspace) is identity.reservation
            and not identity.reservation.is_set(),"Actual dirty-save owner/operation refused")
    db=app.store.db
    snapshot=root/"platform"/"snapshots"/(binding["snapshot"]+".json")
    require(not db.in_transaction and snapshot.read_bytes()==intent.before_snapshot and raw_rows(db,identity.workspace)==intent.before_rows
            and edit_receipt(db,identity.workspace)==intent.edit and _host_marker(root/HOST_MARKER)==marker
            and _chart_marker(root/CHART_LEDGER) is None and database_receipt(app.store.path) is None,"Dirty save preimage/fence changed")
    # The live worker cache must match BOTH current and old saved fields.
    entries=[app.charts.entry(identity.workspace,row[0]) for row in intent.before_rows]
    for entry,row in zip(entries,intent.before_rows,strict=True):
        require(entry.revision==row[2] and entry.saved_revision==row[4]
                and entry.document.model_dump(mode="json",by_alias=True)==json.loads(row[3])
                and entry.saved_document is not None and entry.saved_document.model_dump(mode="json",by_alias=True)==json.loads(row[5]),
                "Actual Chart cache dirty preimage mismatch")
    ledger(root,marker,initial=True)
    original=db.execute("PRAGMA synchronous").fetchone()[0]
    db.execute("PRAGMA synchronous=FULL")
    try:
        db.execute("BEGIN IMMEDIATE")
        require(raw_rows(db,identity.workspace)==intent.before_rows and not identity.reservation.is_set(),"Dirty save fence revoked before DB")
        db.execute(f"CREATE TABLE {CHART_RECEIPT_TABLE}(singleton INTEGER PRIMARY KEY CHECK(singleton=1), marker BLOB NOT NULL)")
        compare_rows(db,intent.before_rows,intent.after_rows)
        db.execute(f"INSERT INTO {CHART_RECEIPT_TABLE} VALUES(1,?)",(marker.encode(),))
        require(raw_rows(db,identity.workspace)==intent.after_rows,"Saved-only result differs")
        db.execute("COMMIT")
        durable_json(root/CHECKPOINT,{"transaction":marker.transaction,"phase":"database","pid":os.getpid()})
        # This is the actual worker event loop, no await or ordinary Store
        # write during the pending dual-store interval. Bounded to 10 seconds;
        # nothing may resume a live worker if the Host decision is ambiguous.
        deadline=time.monotonic()+10
        while time.monotonic()<deadline and not (root/DECISION).exists():time.sleep(.01)
        if not (root/DECISION).exists():os._exit(87)
        decision=json.loads((root/DECISION).read_bytes());current=read_journal(root)
        require(current.intent==intent and decision["transaction"]==marker.transaction
                and decision["intentHash"]==marker.intent_hash,"Dirty save decision identity mismatch")
        result=decision["decision"]
        if result=="commit":
            require(current.phase=="committed" and snapshot.read_bytes()==intent.after_snapshot,
                    "No exact durable committed Host snapshot")
            final= intent.marker("committed")
        elif result=="abort":
            require(current.phase=="abort-requested" and snapshot.read_bytes()==intent.before_snapshot,
                    "No exact durable old Host snapshot for abort")
            final=intent.marker("aborted")
        else:raise ValueError("Invalid dirty save decision")
        db.execute("BEGIN IMMEDIATE")
        require(raw_rows(db,identity.workspace)==intent.after_rows
                and db.execute(f"SELECT marker FROM {CHART_RECEIPT_TABLE} WHERE singleton=1").fetchone()==(marker.encode(),),
                "Dirty save receipt or rows changed before terminal CAS")
        if result=="abort":
            compare_rows(db,intent.after_rows,intent.before_rows)
        require(db.execute(f"UPDATE {CHART_RECEIPT_TABLE} SET marker=? WHERE singleton=1 AND marker=?",(final.encode(),marker.encode())).rowcount==1,
                "Dirty save terminal receipt CAS failed")
        db.execute("COMMIT")
        ledger(root,final)
        if result=="commit":
            # Same original cache publication portion of Charts.save; no
            # repeated store write/adopt/delete. Extracted shared method.
            app.charts.publish_saved_entries(entries)
        # Aborted cache remained genuinely dirty throughout.
        durable_json(root/CHECKPOINT,{"transaction":marker.transaction,"phase":final.phase,"pid":os.getpid()})
    except BaseException:
        if db.in_transaction:db.execute("ROLLBACK")
        # Durable marker may be incomplete; stop real worker, do not permit
        # subsequent ordinary writes before an independent reconciliation.
        os._exit(88)
    finally:
        if db.in_transaction:db.execute("ROLLBACK")
        db.execute(f"PRAGMA synchronous={original}")
