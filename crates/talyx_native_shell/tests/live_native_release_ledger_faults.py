"""Actual original stopped-profile scoped ledger unlink and absence-fsync SIGKILL."""
import asyncio
from contextlib import closing
from dataclasses import replace
import copy
import multiprocessing
import os
from pathlib import Path
import signal
import sqlite3
import tempfile

from host.instance import HostInstance,HostAlreadyRunning
from host.native_dirty_save import durable_bytes
from talyx_sdk.native_save_fence import admission_state,CHART_LEDGER,CHART_DATABASE,_chart_marker
from live_native_dirty_recovery_fixture import wait_stopped
from live_native_dirty_release_fixture import kill_release,reopen
from live_native_release_db_faults import terminal
from live_native_startup_fence import refuse_cli,recv
from native_dirty_recovery_fixture import evidence,process_identity,stopped
from native_dirty_release_fixture import authorize_release,release,ARCHIVE
from native_recovery_db_adapter import private_chart_fd,edit_raw,request,ledger_image,DB_BINARY,DB_SHA
from native_recovery_rust_adapter import verified_binary,sealed_run,canonical

def child_release(root,token,phase,pipe):
    def notify(pid):
        pipe.send(("held",process_identity(pid)));assert pipe.recv()=="child killed"
    try:pipe.send(("unexpected",release(root,token,ledger_fault=(phase,notify))))
    except ValueError as exc:pipe.send(("refused",str(exc)))
    finally:pipe.close()

def kill_ledger(root,phase,pre,absent):
    token=authorize_release(root)
    ctx=multiprocessing.get_context("spawn");parent,pipe=ctx.Pipe()
    proc=ctx.Process(target=child_release,args=(root,token,phase,pipe));proc.start();pipe.close()
    child=None
    try:
        child=recv(parent,"held",30)
        lock=HostInstance(root)
        try:lock.acquire({"fixture":"ordinary-while-rust-ledger"})
        except HostAlreadyRunning:pass
        else:
            lock.close();raise AssertionError("Original inherited ledger lock lost")
        at=evidence(root);archive=(root/ARCHIVE).read_bytes()
        assert at[0:2]==pre[0:2] and at[3] is None and at[4:]==pre[4:]
        assert at[2]==(None if absent else pre[1])
        status="host-only" if absent else "terminal"
        assert admission_state(root)==status
        os.kill(child[0],signal.SIGKILL);wait_stopped(child)
        parent.send("child killed")
        assert "unacknowledged" in recv(parent,"refused",10)
        proc.join(10);assert proc.exitcode==0 and evidence(root)==at
        assert (root/ARCHIVE).read_bytes()==archive
        return at,archive,status
    finally:
        if child and not stopped(child):os.kill(child[0],signal.SIGKILL);wait_stopped(child)
        if proc.is_alive():proc.kill()
        proc.join(10);parent.close()

def boundary(commit,phase):
    with tempfile.TemporaryDirectory(prefix="talyx-native-dirty-recovery-",dir="/tmp") as name:
        base=Path(name);root,pre=terminal(base,commit)
        absent=phase!="before-unlink"
        at,archive,status=kill_ledger(root,phase,pre,absent)
        refuse_cli(base,status)
        if absent:
            # Fresh explicit original release must sync the observed absent
            # chart directory before it can remove the different Host fence.
            # Kill the actual Rust resumption at its fsync checkpoint too.
            retry,archive2,retry_status=kill_ledger(root,"after-directory-sync",pre,True)
            assert retry==at and archive2==archive and retry_status=="host-only"
            refuse_cli(base,"host-only")
        assert release(root,authorize_release(root))=="released"
        assert admission_state(root)=="clear" and evidence(root)[4:7]==pre[4:7] and (root/ARCHIVE).read_bytes()==archive
        asyncio.run(reopen(base,pre[4:7],change=commit))
        print("PASS actual Rust ledger SIGKILL","commit" if commit else "abort",phase,
              "exact archive/raw/Host retained; absent resume fsync" if absent else "exact ledger retained; fresh unlink",
              "ordinary original reopen",flush=True)

def refused(root,lock,fd,value,reason):
    binary,_=verified_binary(DB_BINARY,DB_SHA)
    result=sealed_run(binary,canonical(value),extra_fds=(fd,lock._lock_fd),timeout=12)
    assert result.returncode!=0 and not result.stdout and reason in result.stderr,(reason,result.stderr)

def negative():
    with tempfile.TemporaryDirectory(prefix="talyx-native-dirty-recovery-",dir="/tmp") as name:
        base=Path(name);root,pre=terminal(base,True);path=root/CHART_LEDGER
        assert kill_release(root,"archive")=="terminal"
        archive=(root/ARCHIVE).read_bytes();i=pre[0].intent
        lock=HostInstance(root);lock.acquire({"fixture":"exact-ledger-before-receipt"})
        fd=private_chart_fd(root)
        try:
            value=request(fd,lock._lock_fd,i,"unlink-ledger-commit",edit_raw(root,i),archive=archive,ledger=ledger_image(root))
            refused(root,lock,fd,value,b"Exact terminal rows and absent same-DB receipt required before ledger unlink")
            assert evidence(root)==pre and (root/ARCHIVE).read_bytes()==archive
        finally:os.close(fd);lock.close()
        assert kill_release(root,"receipt")=="terminal"
        original=evidence(root)
        assert original[:3]==pre[:3] and original[3] is None and original[4:]==pre[4:]
        lock=HostInstance(root);lock.acquire({"fixture":"exact-ledger-negative"})
        fd=private_chart_fd(root)
        try:
            def req(image=None):
                return request(fd,lock._lock_fd,i,"unlink-ledger-commit",edit_raw(root,i),archive=archive,ledger=image or ledger_image(root))
            value=req();value["archiveSha256"]="0"*64
            refused(root,lock,fd,value,b"Exact durable release archive SHA256 differs")
            raw=path.read_bytes();old=ledger_image(root)
            durable_bytes(path,raw) # actual atomic fixture inode replacement, same bytes
            new=ledger_image(root);assert new["inode"]!=old["inode"] and new["sha256"]==old["sha256"]
            refused(root,lock,fd,req(old),b"Exact original ledger inode or size differs")
            assert path.read_bytes()==raw and evidence(root)==original
            sidecar=Path(str(path)+"-wal");sidecar.write_bytes(b"controlled sidecar")
            try:
                refused(root,lock,fd,req(new),b"Original ledger sidecar exists or is unverified")
                assert sidecar.read_bytes()==b"controlled sidecar" and path.read_bytes()==raw
            finally:sidecar.unlink()
            foreign=replace(pre[1],transaction="f"*32).encode()
            with closing(sqlite3.connect(path)) as db:
                db.execute("UPDATE native_save_fence SET marker=? WHERE singleton=1",(foreign,));db.commit()
            try:
                before=path.read_bytes()
                refused(root,lock,fd,req(),b"Exact single-scope terminal ledger marker differs")
                assert path.read_bytes()==before and _chart_marker(path).transaction=="f"*32
            finally:durable_bytes(path,raw)
            assert evidence(root)==original and (root/ARCHIVE).read_bytes()==archive
            # A stale absence-sync command must not remove a still-present ledger.
            val=request(fd,lock._lock_fd,i,"sync-ledger-commit",edit_raw(root,i),archive=archive)
            refused(root,lock,fd,val,b"Exact original ledger absence unverified")
            assert evidence(root)==original
        finally:os.close(fd);lock.close()
        assert release(root,authorize_release(root))=="released"
        assert evidence(root)[4:7]==pre[4:7] and admission_state(root)=="clear"
        # A stale command after final release sees absent ledger and cannot
        # recreate or unlink a new inode. Old ordinary release replay is read-only.
        lock=HostInstance(root);lock.acquire({"fixture":"stale-ledger-operation"})
        fd=private_chart_fd(root)
        try:
            val=request(fd,lock._lock_fd,i,"unlink-ledger-commit",edit_raw(root,i),archive=archive,ledger=new)
            refused(root,lock,fd,val,b"Exact original ledger inode unavailable")
            assert admission_state(root)=="clear" and evidence(root)[4:7]==pre[4:7]
        finally:os.close(fd);lock.close()
        asyncio.run(reopen(base,pre[4:7],change=True))
        print("PASS actual receipt-present, foreign archive/marker, stale same-bytes inode, sidecar, premature absence-sync and stale old unlink refused; new ordinary save preserved",flush=True)

if __name__=="__main__":
    for commit in (True,False):
        for phase in ("before-unlink","after-unlink","after-directory-sync"):
            boundary(commit,phase)
    negative()
