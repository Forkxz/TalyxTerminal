"""Genuine original Host/worker recovery and Rust SQLite SIGKILL boundaries."""
from contextlib import contextmanager
from dataclasses import replace
import asyncio
import copy
import json
import multiprocessing
import os
from pathlib import Path
import signal
import sys
import tempfile
import time

from host.instance import HostInstance,HostAlreadyRunning
from talyx_sdk.native_save_fence import admission_state
from live_native_dirty_recovery_fixture import worker,wait_stopped
from live_native_dirty_release_fixture import reopen
from live_native_startup_fence import refuse_cli,recv
from native_dirty_recovery_fixture import authorize,recovery,evidence,process_identity,stopped
from native_dirty_release_fixture import authorize_release,release
from native_recovery_db_adapter import private_chart_fd,edit_raw,request,DB_BINARY,DB_SHA
from native_recovery_rust_adapter import verified_binary,sealed_run,canonical

@contextmanager
def stopped_original(base,phase):
    root=base/"data"
    ctx=multiprocessing.get_context("spawn");parent,pipe=ctx.Pipe()
    proc=ctx.Process(target=worker,args=(base,phase,pipe));proc.start();pipe.close()
    ready=None
    try:
        ready=recv(parent,"ready",40)
        pause=root/"platform/native-dirty-save-host-pause.json"
        deadline=time.monotonic()+10
        while not pause.exists() and time.monotonic()<deadline:time.sleep(.02)
        assert json.loads(pause.read_bytes())["transaction"]==ready["transaction"]
        token=authorize(root,ready["host"],ready["worker"])
        pre=evidence(root)
        os.kill(proc.pid,signal.SIGKILL);proc.join(10)
        assert proc.exitcode==-signal.SIGKILL
        for identity in ready["modules"]:wait_stopped(identity)
        wait_stopped(ready["host"])
        assert evidence(root)==pre
        yield root,ready,token,pre
    finally:
        if proc.is_alive():proc.kill()
        proc.join(10);parent.close()
        if ready:
            for identity in ready["modules"]:
                if not stopped(identity):os.kill(identity[0],signal.SIGKILL);wait_stopped(identity)

def recovery_child(root,token,phase,pipe):
    def notify(pid):
        pipe.send(("held",process_identity(pid)));assert pipe.recv()=="child killed"
    try:
        result=recovery(root,token,db_fault=(phase,notify))
        pipe.send(("unexpected",result))
    except ValueError as exc:pipe.send(("refused",str(exc)))
    finally:pipe.close()

def fault_case(host_phase,sql_phase):
    with tempfile.TemporaryDirectory(prefix="talyx-native-dirty-recovery-",dir="/tmp") as name:
        base=Path(name)
        with stopped_original(base,host_phase) as (root,ready,token,pre):
            i=pre[0].intent;commit=host_phase=="after_commit"
            ctx=multiprocessing.get_context("spawn");parent,pipe=ctx.Pipe()
            proc=ctx.Process(target=recovery_child,args=(root,token,sql_phase,pipe));proc.start();pipe.close()
            child=None
            try:
                child=recv(parent,"held",30)
                lock=HostInstance(root)
                try:lock.acquire({"fixture":"ordinary-during-rust"})
                except HostAlreadyRunning:pass
                else:
                    lock.close();raise AssertionError("Actual profile lock lost")
                at=evidence(root);assert at[4]==pre[4] and at[6]==pre[6]
                after=sql_phase=="after-commit"
                assert at[3]==i.marker("committed" if commit else "aborted") if after else at[3]==i.marker()
                assert at[5]==(i.before_rows if after and not commit else i.after_rows)
                os.kill(child[0],signal.SIGKILL);wait_stopped(child)
                parent.send("child killed")
                assert "unacknowledged" in recv(parent,"refused",10)
                proc.join(10);assert proc.exitcode==0 and evidence(root)==at
                refuse_cli(base,admission_state(root))
                wanted=("retain-commit" if after else "finalize-commit") if commit else ("finish-abort-old" if after else "compensate-old")
                actual=recovery(root,authorize(root,ready["host"],ready["worker"]))
                assert actual==wanted,(actual,wanted)
                terminal=evidence(root)
                assert terminal[3]==i.marker("committed" if commit else "aborted")
                assert terminal[4]==pre[4] and terminal[6]==pre[6]
                assert terminal[5]==(i.after_rows if commit else i.before_rows)
                assert recovery(root,authorize(root,ready["host"],ready["worker"]))=="retain-"+("commit" if commit else "abort")
                assert evidence(root)==terminal
                assert release(root,authorize_release(root))=="released"
                asyncio.run(reopen(base,terminal[4:7]))
                print("PASS actual Rust SQLite SIGKILL",host_phase,sql_phase,"resumes",wanted,"ordinary original reopen",flush=True)
            finally:
                if child and not stopped(child):os.kill(child[0],signal.SIGKILL);wait_stopped(child)
                if proc.is_alive():proc.kill()
                proc.join(10);parent.close()

def negative():
    with tempfile.TemporaryDirectory(prefix="talyx-native-dirty-recovery-",dir="/tmp") as name:
        base=Path(name)
        with stopped_original(base,"after_database") as (root,ready,token,pre):
            i=pre[0].intent
            def refuse(lock,fd,value,reason):
                binary,_=verified_binary(DB_BINARY,DB_SHA)
                result=sealed_run(binary,canonical(value),extra_fds=(fd,lock._lock_fd),timeout=12)
                assert result.returncode!=0 and not result.stdout and reason in result.stderr,(reason,result.stderr)
            lock=HostInstance(root);lock.acquire({"fixture":"exact-db-negative"})
            fd=private_chart_fd(root)
            try:
                original=request(fd,lock._lock_fd,i,"compensate-old",edit_raw(root,i))
                value=copy.deepcopy(original)
                value["expectedEditRaw"]+=" "
                refuse(lock,fd,value,b"Exact prior raw edit receipt differs")
                value=json.loads(canonical(original))
                value["beforeRows"][0][3]+=" ";value["afterRows"][0][3]+=" ";value["afterRows"][0][5]+=" "
                refuse(lock,fd,value,b"Exact raw current/saved rows changed")
                value=copy.deepcopy(original)
                value["pendingMarker"]=replace(i.marker(),transaction="f"*32).encode().decode()
                value["terminalMarker"]=replace(i.marker("aborted"),transaction="f"*32).encode().decode()
                refuse(lock,fd,value,b"Exact pending receipt differs")
                platform=os.open(root/"platform",os.O_RDONLY|os.O_DIRECTORY|os.O_NOFOLLOW)
                independent=os.open(root/"host/host.lock",os.O_RDWR|os.O_NOFOLLOW)
                try:
                    value=copy.deepcopy(original);value["directoryFd"]=platform
                    refuse(lock,platform,value,b"Non-disposable directory fd refused")
                    value=copy.deepcopy(original);value["lockFd"]=independent
                    binary,_=verified_binary(DB_BINARY,DB_SHA)
                    result=sealed_run(binary,canonical(value),extra_fds=(fd,independent),timeout=12)
                    assert result.returncode!=0 and not result.stdout and b"Inherited descriptor does not own original profile lock" in result.stderr,result.stderr
                finally:os.close(independent);os.close(platform)
                assert evidence(root)==pre
            finally:os.close(fd);lock.close()
            assert recovery(root,token)=="compensate-old"
            after=evidence(root);lock=HostInstance(root);lock.acquire({"fixture":"exact-db-negative-replay"})
            fd=private_chart_fd(root)
            try:
                refuse(lock,fd,request(fd,lock._lock_fd,i,"compensate-old",edit_raw(root,i)),b"Exact raw current/saved rows changed")
                assert evidence(root)==after
            finally:os.close(fd);lock.close()
            print("PASS actual wrong edit raw, foreign marker, wrong rows, wrong directory, independent lock, stale receipt replay refused unchanged",flush=True)

if __name__=="__main__":
    if sys.argv[1:]!=["negative"]:
        assert not sys.argv[1:]
        for phase in ("after_database","after_commit"):
            for boundary in ("before-commit","after-commit"):
                fault_case(phase,boundary)
    negative()
