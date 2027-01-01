"""Actual original stopped-profile terminal release Rust SQLite DROP boundaries."""
import asyncio
from contextlib import closing
import copy
import hashlib
import json
import multiprocessing
import os
from pathlib import Path
import signal
import sqlite3
import tempfile

from host.instance import HostInstance,HostAlreadyRunning
from host.native_dirty_save import durable_bytes,digest
from talyx_sdk.native_save_fence import admission_state, CHART_DATABASE
from live_native_dirty_recovery_fixture import wait_stopped
from live_native_dirty_release_fixture import seed_recovered,kill_release,reopen
from live_native_startup_fence import refuse_cli,recv
from native_dirty_recovery_fixture import evidence,process_identity,stopped
from native_dirty_release_fixture import authorize_release,release,ARCHIVE
from native_recovery_db_adapter import private_chart_fd,edit_raw,request,DB_BINARY,DB_SHA
from native_recovery_rust_adapter import verified_binary,sealed_run,canonical

def release_child(root,token,phase,pipe):
    def notify(pid):
        pipe.send(("held",process_identity(pid)));assert pipe.recv()=="child killed"
    try:pipe.send(("unexpected",release(root,token,db_fault=(phase,notify))))
    except ValueError as exc:pipe.send(("refused",str(exc)))
    finally:pipe.close()

def terminal(base,commit):
    seed_recovered(base,"after_commit" if commit else "after_database","finalize-commit" if commit else "compensate-old")
    root=base/"data";assert admission_state(root)=="terminal"
    return root,evidence(root)

def boundary(commit,phase):
    with tempfile.TemporaryDirectory(prefix="talyx-native-dirty-recovery-",dir="/tmp") as name:
        base=Path(name);root,pre=terminal(base,commit)
        token=authorize_release(root)
        ctx=multiprocessing.get_context("spawn");parent,pipe=ctx.Pipe()
        proc=ctx.Process(target=release_child,args=(root,token,phase,pipe));proc.start();pipe.close()
        child=None
        try:
            child=recv(parent,"held",30)
            lock=HostInstance(root)
            try:lock.acquire({"fixture":"ordinary-while-rust-retiring"})
            except HostAlreadyRunning:pass
            else:
                lock.close();raise AssertionError("Original inherited retirement lock lost")
            at=evidence(root);archive=(root/ARCHIVE).read_bytes()
            assert at[:3]==pre[:3] and at[4:]==pre[4:]
            assert at[3]==(None if phase=="after-commit" else pre[3])
            assert admission_state(root)=="terminal"
            os.kill(child[0],signal.SIGKILL);wait_stopped(child)
            parent.send("child killed")
            assert "unacknowledged" in recv(parent,"refused",10)
            proc.join(10);assert proc.exitcode==0 and evidence(root)==at and (root/ARCHIVE).read_bytes()==archive
            refuse_cli(base,"terminal")
            # If DROP committed before ACK, exact persisted receipt absence
            # is the original monotonic prefix. A fresh controller may finish
            # the ledger/Host fence cleanup but MUST NOT reexecute DROP.
            def forbidden(_):raise AssertionError("Committed retirement replayed")
            fault=("before-commit",forbidden) if phase=="after-commit" else None
            assert release(root,authorize_release(root),db_fault=fault)=="released"
            assert admission_state(root)=="clear" and (root/ARCHIVE).read_bytes()==archive and evidence(root)[4:7]==pre[4:7]
            asyncio.run(reopen(base,pre[4:7],change=commit))
            print("PASS actual Rust terminal receipt DROP SIGKILL","commit" if commit else "abort",phase,
                  "exact archive/fences/raw preserved; original reopen",flush=True)
        finally:
            if child and not stopped(child):os.kill(child[0],signal.SIGKILL);wait_stopped(child)
            if proc.is_alive():proc.kill()
            proc.join(10);parent.close()

def negative():
    with tempfile.TemporaryDirectory(prefix="talyx-native-dirty-recovery-",dir="/tmp") as name:
        base=Path(name);root,pre=terminal(base,True)
        key=DB_SHA;expected_sha=os.environ[key]
        token=authorize_release(root)
        try:
            os.environ[key]="0"*64
            try:release(root,token)
            except ValueError:pass
            else:raise AssertionError("Wrong Rust retirement binary released actual profile")
        finally:os.environ[key]=expected_sha
        assert not (root/ARCHIVE).exists() and evidence(root)==pre
        # Genuine original release process archives the exact terminal intent,
        # then dies before receipt retirement. Original fences remain held.
        assert kill_release(root,"archive")=="terminal"
        archive_path=root/ARCHIVE;archive=archive_path.read_bytes()
        i=pre[0].intent
        lock=HostInstance(root);lock.acquire({"fixture":"exact-retirement-negative"})
        fd=private_chart_fd(root)
        try:
            def run(value,reason):
                binary,_=verified_binary(DB_BINARY,DB_SHA)
                result=sealed_run(binary,canonical(value),extra_fds=(fd,lock._lock_fd),timeout=12)
                assert result.returncode!=0 and not result.stdout and reason in result.stderr,(reason,result.stderr)
            original=request(fd,lock._lock_fd,i,"retire-commit",edit_raw(root,i),archive=archive)
            val=copy.deepcopy(original);val["archiveSha256"]="0"*64
            run(val,b"Exact durable release archive SHA256 differs")
            # Coherent envelope checksum with foreign claimed exact rows:
            # cannot be adopted merely because the hash supplied matches it.
            body=json.loads(archive)["body"];body["rowsHash"]="0"*64
            foreign=canonical({"body":body,"checksum":digest(body)})
            durable_bytes(archive_path,foreign)
            try:
                val=copy.deepcopy(original);val["archiveSha256"]=hashlib.sha256(foreign).hexdigest()
                run(val,b"Terminal archive identity or exact row/edit proof differs")
                assert evidence(root)==pre and archive_path.read_bytes()==foreign
            finally:durable_bytes(archive_path,archive)
            val=copy.deepcopy(original);val["expectedEditRaw"]+=" "
            run(val,b"Exact prior raw edit receipt differs")
            # A controlled extra incoming FK must not let DROP implicitly
            # modify any unrelated rows (even on FK-enabled bundled SQLite).
            with closing(sqlite3.connect(root/CHART_DATABASE)) as db:
                db.execute("CREATE TABLE fixture_incoming_reference(id INTEGER PRIMARY KEY, receipt INTEGER REFERENCES native_save_transaction_receipt(singleton) ON DELETE CASCADE)")
                db.execute("INSERT INTO fixture_incoming_reference VALUES(1,1)");db.commit()
            try:
                run(original,b"Unexpected incoming receipt foreign key")
                with closing(sqlite3.connect(root/CHART_DATABASE)) as db:
                    assert db.execute("SELECT * FROM fixture_incoming_reference").fetchall()==[(1,1)]
                assert evidence(root)==pre
            finally:
                # Explicit fixture-only schema cleanup, no production data.
                with closing(sqlite3.connect(root/CHART_DATABASE)) as db:
                    db.execute("DROP TABLE fixture_incoming_reference");db.commit()
            # New raw current change while original stopped (controlled
            # conflict, not an actual admitted ordinary writer).
            row=i.after_rows[0]
            with closing(sqlite3.connect(root/CHART_DATABASE)) as db:
                db.execute("UPDATE charts SET document=? WHERE id=?",(row[3]+" ",row[0]));db.commit()
            conflict=evidence(root)
            assert conflict[3]==pre[3] and conflict[4]==pre[4] and conflict[5]!=pre[5]
            run(original,b"Exact raw current/saved rows changed")
            assert evidence(root)==conflict and archive_path.read_bytes()==archive
        finally:os.close(fd);lock.close()
        try:release(root,authorize_release(root))
        except ValueError:pass
        else:raise AssertionError("Actual controlled newer raw conflict released")
        assert admission_state(root)=="terminal" and evidence(root)==conflict and archive_path.read_bytes()==archive
        refuse_cli(base,"terminal")
        print("PASS actual wrong retirement executable SHA and archive SHA, coherent foreign archive, exact prior edit, incoming FK, changed current row refusal; original release refuses conflict",flush=True)

if __name__=="__main__":
    for commit in (True,False):
        for phase in ("before-commit","after-commit"):
            boundary(commit,phase)
    negative()
