"""Explicit stopped-profile recovery participant, TEST ONLY.

Not an installed route or admin CLI. The fresh disposable fixture controller
creates one authorization, tied to the historical process identities and
transaction; recovery never accepts the editor's old credential.
All terminal markers remain quarantined. No startup release.
"""
from __future__ import annotations
from contextlib import closing
from pathlib import Path
import hashlib
import os
import secrets
import sqlite3
import stat

import orjson
import psutil
from host.instance import HostInstance
from host.native_dirty_save import (read_journal,DirtyJournal,JOURNAL,canonical,read_rows,read_edit,
    raw_rows,edit_receipt,sync_parent,compare_rows,
    require,DECISION)
from native_recovery_rust_adapter import classify_fixture
from native_recovery_persist_adapter import check_persistence_fixture,persist_fixture
from native_recovery_db_adapter import check_db_fixture,recover_db_fixture
from talyx_sdk.native_save_fence import (HOST_MARKER, CHART_LEDGER, CHART_DATABASE,
    CHART_RECEIPT_TABLE,_host_marker,_chart_marker,database_receipt,admission_state)
from native_editor_save_worker_fixture import ledger

AUTH="platform/recovery-fixture-authority.json"
PLAN="platform/recovery-fixture-plan.json"
USED="platform/recovery-fixture-used.json"

def process_identity(pid):
    return [pid,psutil.Process(pid).create_time()]

def stopped(identity):
    pid,created=identity
    try:
        p=psutil.Process(pid)
        return p.create_time()!=created or p.status()==psutil.STATUS_ZOMBIE
    except psutil.NoSuchProcess:return True

def private_disposable(root):
    root=Path(root).resolve()
    require(os.environ.get("TALYX_NATIVE_DISPOSABLE_EDITOR")=="yes"
            and root.name=="data" and root.parent.name.startswith("talyx-native-dirty-recovery-")
            and root.parent.parent==Path("/tmp").resolve()
            and root.parent.stat().st_uid==os.getuid()
            and stat.S_IMODE(root.parent.stat().st_mode)==0o700,
            "Not an explicitly fresh disposable fixture root")
    return root

def authorize(root,host,worker):
    root=private_disposable(root)
    i=read_journal(root).intent;m=i.marker()
    pause=optional(root/"platform/native-dirty-save-host-pause.json")
    prior=optional(root/USED)
    require(worker[0]==m.pid and host[0]!=worker[0] and pause is not None
            and pause["transaction"]==m.transaction and pause["hostPid"]==host[0] and pause["workerPid"]==worker[0]
            and ((prior is None and process_identity(host[0])==host and process_identity(worker[0])==worker
                  and HostInstance.running(root)["pid"]==host[0])
                 or (prior is not None and prior["host"]==host and prior["worker"]==worker
                     and prior["transaction"]==m.transaction and prior["intentHash"]==m.intent_hash)),
            "Wrong historical process identities")

    token=secrets.token_hex(32)
    record={"root":str(root),"transaction":m.transaction,"intentHash":m.intent_hash,
            "host":host,"worker":worker,"tokenHash":hashlib.sha256(token.encode()).hexdigest()}
    require(not (root/AUTH).exists(),"Outstanding explicit recovery authorization")
    fd=os.open(root/AUTH,os.O_WRONLY|os.O_CREAT|os.O_EXCL,0o600)
    with os.fdopen(fd,"wb") as stream:
        stream.write(orjson.dumps(record));stream.flush();os.fsync(stream.fileno())
    sync_parent(root/AUTH)
    return token

def optional(path):
    return orjson.loads(path.read_bytes()) if path.exists() else None

def evidence(root):
    j=read_journal(root); i=j.intent
    path=root/"platform"/"snapshots"/(i.scope["snapshot"]+".json")
    return j,_host_marker(root/HOST_MARKER),_chart_marker(root/CHART_LEDGER),database_receipt(root/CHART_DATABASE),path.read_bytes(),read_rows(root,i.scope["workspace"]),read_edit(root,i.scope["workspace"]),optional(root/DECISION),optional(root/PLAN)

def recovery(root,token,db_fault=None):
    root=private_disposable(root)
    lock=HostInstance(root)
    # Actual OS profile lock, also used by original Host CLI.
    lock.acquire({"fixture":"native-dirty-recovery-offline"})
    try:
        require((root/AUTH).is_file() and not (root/AUTH).is_symlink()
                and stat.S_IMODE((root/AUTH).stat().st_mode)==0o600,
                "Missing one-time recovery authorization")
        a=optional(root/AUTH)
        j=read_journal(root);m=j.intent.marker()
        require(a["root"]==str(root) and a["transaction"]==m.transaction and a["intentHash"]==m.intent_hash
                and a["worker"][0]==m.pid and a["host"][0]!=m.pid
                and secrets.compare_digest(a["tokenHash"],hashlib.sha256(token.encode()).hexdigest()),
                "Wrong recovery authorization")
        require(stopped(a["host"]) and stopped(a["worker"]),"Historical Host or Chart worker is still alive")
        e=evidence(root);j,h,l,r,s,rows,edit,d,p=e;i=j.intent
        os.replace(root/AUTH,root/USED);sync_parent(root/USED)
        action=classify_fixture(*e)
        if action=="conflict":return action
        check_persistence_fixture(root,lock)
        rust_db=check_db_fixture(root,lock)
        require(db_fault is None or rust_db,"Rust database fault requires explicit opt-in")
        journal_bytes=j.encode()
        commit=action in ("finalize-commit","retain-commit")
        phase="committed" if commit else "aborted"
        final=i.marker(phase)
        if h==l==r==final and j.phase==phase and d=={"transaction":m.transaction,"intentHash":m.intent_hash,"decision":"commit" if commit else "abort"}:
            return "retain-"+("commit" if commit else "abort")
        # Establish durable proof before any intended compensation. The new
        # snapshot is never modified, even for an ambiguous partial commit.
        if action=="abort-unapplied":
            persist_fixture(root,PLAN,canonical({"transaction":m.transaction,"intentHash":m.intent_hash,"sourcePhase":"prepared","kind":action}),None if p is None else canonical(p),lock)
        if not commit and j.phase!="aborted":
            if h is None:persist_fixture(root,HOST_MARKER,m.encode(),None,lock)
            if l is None:ledger(root,m,initial=True)
            next_journal=DirtyJournal(i,"abort-requested").encode()
            persist_fixture(root,JOURNAL,next_journal,journal_bytes,lock)
            journal_bytes=next_journal
        if r!=final:
            if rust_db:
                recover_db_fixture(root,lock,i,action,rows,r,final,db_fault)
            else:
                with closing(sqlite3.connect(root/CHART_DATABASE,isolation_level=None)) as db:
                    db.execute("PRAGMA synchronous=FULL")
                    db.execute("BEGIN IMMEDIATE")
                    require(raw_rows(db,i.scope["workspace"])==rows and edit_receipt(db,i.scope["workspace"])==i.edit,
                            "Recovery current rows/receipt changed")
                    if action=="abort-unapplied":
                        require(r is None and rows==i.before_rows,"Not exact no-effect abort")
                        db.execute(f"CREATE TABLE {CHART_RECEIPT_TABLE}(singleton INTEGER PRIMARY KEY CHECK(singleton=1), marker BLOB NOT NULL)")
                        db.execute(f"INSERT INTO {CHART_RECEIPT_TABLE} VALUES(1,?)",(final.encode(),))
                    else:
                        require(r==m,"Recovery pending identity changed")
                        if not commit:compare_rows(db,i.after_rows,i.before_rows)
                        require(db.execute(f"UPDATE {CHART_RECEIPT_TABLE} SET marker=? WHERE singleton=1 AND marker=?",(final.encode(),m.encode())).rowcount==1,"Recovery receipt CAS failed")
                    require(raw_rows(db,i.scope["workspace"])==(i.after_rows if commit else i.before_rows),"Recovery raw result differs")
                    db.execute("COMMIT")
        current_ledger=_chart_marker(root/CHART_LEDGER)
        if current_ledger!=final:
            require(current_ledger==m,"Independent ledger changed")
            ledger(root,final)
        current_host=_host_marker(root/HOST_MARKER)
        if current_host!=final:
            require(current_host==m,"Host marker changed")
            persist_fixture(root,HOST_MARKER,final.encode(),m.encode(),lock)
        if not commit:persist_fixture(root,JOURNAL,DirtyJournal(i,"aborted").encode(),journal_bytes,lock)
        persist_fixture(root,DECISION,canonical({"transaction":m.transaction,"intentHash":m.intent_hash,"decision":"commit" if commit else "abort"}),None if d is None else canonical(d),lock)
        assert admission_state(root)=="terminal"
        assert read_rows(root,i.scope["workspace"])==(i.after_rows if commit else i.before_rows)
        assert evidence(root)[4]==s and read_edit(root,i.scope["workspace"])==i.edit
        return action
    finally:lock.close()
