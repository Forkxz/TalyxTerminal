"""Explicit fixture-only terminal release; irreversible on this disposable
profile, separately authorized. Original startup gate remains unchanged.

Archive exact reconciled transaction and evidence first. Receipt removal,
independent ledger removal and Host marker removal have strictly ordered,
restartable boundaries. The last marker is removed only after the durable
archive exists. An all-clear profile is never rewritten, even if ordinary
operations have since changed its data.
"""
from __future__ import annotations
import base64
from contextlib import closing
import hashlib
import os
import secrets
import sqlite3
import stat

import orjson
from host.instance import HostInstance
from host.native_dirty_save import (read_journal,raw_rows,edit_receipt,canonical,digest,
    sync_parent,require,DECISION)
from native_recovery_rust_adapter import classify_fixture
from native_recovery_persist_adapter import persist_fixture
from native_recovery_db_adapter import check_db_fixture,retire_db_fixture,retire_ledger_fixture
from talyx_sdk.native_save_fence import (HOST_MARKER,CHART_LEDGER,CHART_DATABASE,
    CHART_RECEIPT_TABLE,_host_marker,_chart_marker,database_receipt,admission_state)
from native_dirty_recovery_fixture import (private_disposable,stopped,evidence,optional,USED)

AUTH="platform/release-fixture-authority.json"
USED_RELEASE="platform/release-fixture-used.json"
ARCHIVE="platform/release-fixture-history.json"

def token_hash(token):return hashlib.sha256(token.encode()).hexdigest()

def historical(root):
    old=optional(root/USED)
    j=read_journal(root);m=j.intent.marker()
    require(old is not None and old["root"]==str(root) and old["transaction"]==m.transaction
            and old["intentHash"]==m.intent_hash and old["worker"][0]==m.pid,
            "No exact consumed recovery authority")
    return old,j,m

def authorize_release(root):
    root=private_disposable(root)
    old,j,m=historical(root)
    require(j.phase in ("committed","aborted") and stopped(old["host"]) and stopped(old["worker"]),
            "No terminal stopped recovery scope")
    token=secrets.token_hex(32)
    payload={"action":"release","root":str(root),"transaction":m.transaction,"intentHash":m.intent_hash,
             "host":old["host"],"worker":old["worker"],"tokenHash":token_hash(token)}
    fd=os.open(root/AUTH,os.O_WRONLY|os.O_CREAT|os.O_EXCL,0o600)
    with os.fdopen(fd,"wb") as stream:
        stream.write(canonical(payload));stream.flush();os.fsync(stream.fileno())
    sync_parent(root/AUTH)
    return token

def archived_payload(j,marker,decision):
    i=j.intent
    return {"version":1,"transaction":marker.transaction,"intentHash":marker.intent_hash,
            "terminal":marker.phase,"journal":base64.b64encode(j.encode()).decode(),
            "receipt":base64.b64encode(marker.encode()).decode(),"decision":decision,
            "snapshotHash":hashlib.sha256(i.after_snapshot if marker.phase=="committed" else i.before_snapshot).hexdigest(),
            "rowsHash":digest(i.after_rows if marker.phase=="committed" else i.before_rows),
            "editHash":digest(i.edit)}

def terminal_decision(j):
    m=j.intent.marker(j.phase)
    return {"transaction":m.transaction,"intentHash":m.intent_hash,"decision":"commit" if j.phase=="committed" else "abort"}

def release(root,token,hold=lambda _:None,db_fault=None,ledger_fault=None):
    root=private_disposable(root)
    lock=HostInstance(root);lock.acquire({"fixture":"native-dirty-release-offline"})
    try:
        old,j,m=historical(root);final=j.intent.marker(j.phase)
        require(j.phase in ("committed","aborted") and stopped(old["host"]) and stopped(old["worker"]),
                "Release requires stopped terminal participants")
        p=root/AUTH
        require(p.is_file() and not p.is_symlink() and stat.S_IMODE(p.stat().st_mode)==0o600,"Missing release authority")
        a=optional(p)
        expected={"action":"release","root":str(root),"transaction":m.transaction,"intentHash":m.intent_hash,
                  "host":old["host"],"worker":old["worker"],"tokenHash":token_hash(token)}
        require(a==expected,"Wrong separately authorized terminal release")
        os.replace(p,root/USED_RELEASE);sync_parent(root/USED_RELEASE)
        decision=optional(root/DECISION)
        require(decision==terminal_decision(j),"Exact terminal decision differs")
        body=archived_payload(j,final,decision)
        archive=canonical({"body":body,"checksum":digest(body)})
        archive_path=root/ARCHIVE
        h=_host_marker(root/HOST_MARKER);l=_chart_marker(root/CHART_LEDGER);r=database_receipt(root/CHART_DATABASE)
        if archive_path.exists():
            require(not archive_path.is_symlink() and archive_path.read_bytes()==archive,"Terminal history archive mismatch")
            if h is l is r is None:
                # Old release replay after ordinary activity: only acknowledge
                # prior release; no re-read/replacement of newer row/snapshot.
                require(admission_state(root)=="clear","Invalid clear profile")
                return "already-released"
        rust_db=check_db_fixture(root,lock)
        require((db_fault is None and ledger_fault is None) or rust_db,"Rust retirement fault requires explicit opt-in")
        if not archive_path.exists():
            e=evidence(root);expected_class="retain-commit" if j.phase=="committed" else "retain-abort"
            require(h==l==r==final and classify_fixture(*e)==expected_class,"All exact terminal receipts required")
            persist_fixture(root,ARCHIVE,archive,None,lock);hold("archive")
        # Only these precise monotonic deletion prefixes are recognized.
        require((h,l,r) in ((final,final,final),(final,final,None),(final,None,None)),
                "Unrecognized partial release; quarantine")
        e=evidence(root);i=j.intent
        require(e[4]==(i.after_snapshot if j.phase=="committed" else i.before_snapshot)
                and e[5]==(i.after_rows if j.phase=="committed" else i.before_rows) and e[6]==i.edit,
                "Terminal raw state differs; quarantine")
        if r is not None:
            if rust_db:
                retire_db_fixture(root,lock,i,e[5],final,archive,db_fault)
            else:
                with closing(sqlite3.connect(root/CHART_DATABASE,isolation_level=None)) as db:
                    db.execute("PRAGMA synchronous=FULL")
                    db.execute("BEGIN IMMEDIATE")
                    require(raw_rows(db,i.scope["workspace"])==e[5] and edit_receipt(db,i.scope["workspace"])==i.edit
                            and db.execute(f"SELECT marker FROM {CHART_RECEIPT_TABLE} WHERE singleton=1").fetchone()==(final.encode(),),
                            "Terminal same-DB receipt CAS differs")
                    db.execute(f"DROP TABLE {CHART_RECEIPT_TABLE}")
                    db.execute("COMMIT")
            require(database_receipt(root/CHART_DATABASE) is None,"Receipt not removed")
            hold("receipt")
        if l is not None:
            p=root/CHART_LEDGER
            require(_chart_marker(p)==final and all(not p.with_name(p.name+x).exists() for x in ("-wal","-shm","-journal")),
                    "Independent terminal ledger changed or has sidecars")
            if rust_db:retire_ledger_fixture(root,lock,i,e[5],final,archive,True,ledger_fault)
            else:p.unlink();sync_parent(p)
            hold("ledger")
        elif rust_db:
            # A killed prior unlink may be visible but not directory-durable.
            # Confirm the original absent prefix and fsync in Rust before
            # final Host marker removal (a different directory).
            retire_ledger_fixture(root,lock,i,e[5],final,archive,False,ledger_fault)
        require(_host_marker(root/HOST_MARKER)==final and _chart_marker(root/CHART_LEDGER) is None
                and database_receipt(root/CHART_DATABASE) is None and archive_path.read_bytes()==archive,
                "Final Host marker release requires exact durable archive and absent other guards")
        p=root/HOST_MARKER;p.unlink();sync_parent(p);hold("host")
        require(admission_state(root)=="clear" and evidence(root)[4:7]==e[4:7],
                "Terminal release changed original raw data")
        return "released"
    finally:lock.close()
