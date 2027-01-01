"""Actual Rust writer process boundaries and filesystem scope/CAS acceptance.

This test uses a private disposable platform directory, real Linux files,
real subprocess SIGKILL and exact observed old/new bytes. It is distinct from
the real Host/Chart recovery/release fixture integration using this binary.
"""
from __future__ import annotations
import hashlib
import os
import multiprocessing
import time
import psutil
from pathlib import Path
import select
import signal
import subprocess
import tempfile
import threading

import orjson
from host.instance import HostInstance,HostAlreadyRunning

from native_recovery_rust_adapter import verified_binary
from native_recovery_persist_adapter import (PERSIST_BINARY,PERSIST_SHA,frame,image,
    persist_fixture,private_platform_fd)

NAME="release-fixture-history.json"
REL="platform/"+NAME

def invoke(path,fd,lock_fd,raw,refuse=False):
    result=subprocess.run([str(path)],input=raw,pass_fds=(fd,lock_fd),capture_output=True,timeout=10,check=False)
    if refuse:
        assert result.returncode!=0 and not result.stdout,(result.returncode,result.stdout,result.stderr)
        return None
    assert result.returncode==0,result.stderr
    reply=orjson.loads(result.stdout)
    assert reply["version"]==1 and reply["requestSha256"]==hashlib.sha256(raw).hexdigest()
    return reply

def root_at(tmp):
    root=Path(tmp)/"data";(root/"platform").mkdir(parents=True)
    return root

def main():
    assert os.environ.get("TALYX_NATIVE_RECOVERY_ENGINE")=="rust"
    assert os.environ.get("TALYX_NATIVE_RECOVERY_PERSISTENCE")=="rust"
    binary,digest=verified_binary(PERSIST_BINARY,PERSIST_SHA);path=Path(os.environ[PERSIST_BINARY])
    assert hashlib.sha256(binary).hexdigest()==digest
    with tempfile.TemporaryDirectory(prefix="talyx-native-dirty-recovery-",dir="/tmp") as tmp:
        root=root_at(tmp);target=root/REL;other=root/"platform/untouched";other.write_bytes(b"other")
        lock=HostInstance(root);lock.acquire({"fixture":"rust-persistence-protocol"})
        fd,name=private_platform_fd(root,REL);lock_fd=lock._lock_fd
        try:
            old=b'{"synthetic":"old"}';new=b'{"synthetic":"new"}'
            # Same sealed executable adapter as actual locked fixture.
            persist_fixture(root,REL,old,None,lock)
            assert target.read_bytes()==old and target.stat().st_mode & 0o777==0o600
            # A new independent descriptor for the same inode cannot
            # substitute for the original flock open file description.
            separate=os.open(lock.lock_path,os.O_RDWR|os.O_NOFOLLOW|os.O_CLOEXEC)
            try:
                invoke(path,fd,separate,frame(fd,separate,name,old,new),True)
                assert target.read_bytes()==old
            finally:os.close(separate)
            # Expected absence cannot replace a present file; wrong old exact
            # hash and stale replay are disallowed.
            for old_arg in (None,b"wrong"):
                invoke(path,fd,lock_fd,frame(fd,lock_fd,name,old_arg,new),True)
                assert target.read_bytes()==old
            persist_fixture(root,REL,new,old,lock);assert target.read_bytes()==new
            invoke(path,fd,lock_fd,frame(fd,lock_fd,name,old,new),True);assert target.read_bytes()==new
            invoke(path,fd,lock_fd,frame(fd,lock_fd,"../untouched",None,b"bad"),True)
            invoke(path,fd,lock_fd,frame(fd,lock_fd,"untouched",b"other",b"bad"),True)
            assert other.read_bytes()==b"other"
            # Noncanonical frame, changed byte hash, same-scope symlink and
            # hardlink cannot be used to target other data.
            raw=frame(fd,lock_fd,name,new,b"another")
            invoke(path,fd,lock_fd,b" "+raw,True)
            invoke(path,fd,lock_fd,raw[:-1]+b"X",True)
            target.unlink();target.symlink_to(other)
            invoke(path,fd,lock_fd,frame(fd,lock_fd,name,b"other",new),True)
            assert target.is_symlink() and other.read_bytes()==b"other"
            target.unlink();os.link(other,target)
            invoke(path,fd,lock_fd,frame(fd,lock_fd,name,b"other",new),True)
            assert target.stat().st_nlink==2 and other.read_bytes()==b"other"
            target.unlink()
            # Actual reader sees only old or new bytes during atomic replacement.
            a=b"A"*(1024*1024);b=b"B"*(1024*1024)
            persist_fixture(root,REL,a,None,lock)
            done=threading.Event();observations=[]
            def reader():
                while not done.is_set():observations.append(hashlib.sha256(target.read_bytes()).hexdigest())
            t=threading.Thread(target=reader);t.start()
            try:persist_fixture(root,REL,b,a,lock)
            finally:done.set();t.join()
            assert target.read_bytes()==b and observations
            assert set(observations)<={hashlib.sha256(a).hexdigest(),hashlib.sha256(b).hexdigest()}
            print("PASS actual Rust atomic reader old/new only",len(observations),"exact stale/absence/allowlist/link/hash refusal",flush=True)
        finally:os.close(fd);lock.close()
    with tempfile.TemporaryDirectory(prefix="talyx-outside-",dir="/tmp") as tmp:
        root=root_at(tmp);fd=os.open(root/"platform",os.O_RDONLY|os.O_DIRECTORY)
        lock=HostInstance(root);lock.acquire({"fixture":"foreign-directory"});lock_fd=lock._lock_fd
        try:
            invoke(path,fd,lock_fd,frame(fd,lock_fd,NAME,None,b"not permitted"),True)
            assert not (root/REL).exists()
        finally:os.close(fd);lock.close()
    print("PASS actual foreign directory and independent original lock fd refused",flush=True)
    with tempfile.TemporaryDirectory(prefix="talyx-native-dirty-recovery-",dir="/tmp") as tmp:
        root=root_at(tmp);fd,name=private_platform_fd(root,REL)
        lock=HostInstance(root);lock.acquire({"fixture":"unlocked-probe"});lock.close()
        lock_fd=os.open(lock.lock_path,os.O_RDWR|os.O_NOFOLLOW|os.O_CLOEXEC)
        try:
            invoke(path,fd,lock_fd,frame(fd,lock_fd,name,None,b"unlocked"),True)
            assert not (root/REL).exists()
        finally:os.close(lock_fd);os.close(fd)
        print("PASS actual unlocked original lock fd refused",flush=True)

    for boundary,expect_new in (("after-temp-sync",False),("after-rename",True),("after-directory-sync",True)):
        for absent in (False,True):
            with tempfile.TemporaryDirectory(prefix="talyx-native-dirty-recovery-",dir="/tmp") as tmp:
                root=root_at(tmp);target=root/REL;other=root/"platform/untouched";other.write_bytes(b"same")
                old=None if absent else b'{"old":"exact"}';new=b'{"new":"exact"}'
                if old is not None:target.write_bytes(old)
                lock=HostInstance(root);lock.acquire({"fixture":"rust-writer-kill"})
                fd,name=private_platform_fd(root,REL);lock_fd=lock._lock_fd
                proc=None
                try:
                    raw=frame(fd,lock_fd,name,old,new,hold=boundary)
                    proc=subprocess.Popen([str(path)],stdin=subprocess.PIPE,stdout=subprocess.PIPE,
                                          stderr=subprocess.PIPE,pass_fds=(fd,lock_fd))
                    proc.stdin.write(raw);proc.stdin.close()
                    ready,_,_=select.select([proc.stdout],[],[],10)
                    assert ready and proc.stdout.readline().decode().strip()=="FIXTURE_RUST_PERSIST_HOLD "+boundary
                    os.kill(proc.pid,signal.SIGKILL);assert proc.wait(timeout=5)==-signal.SIGKILL
                    assert proc.stdout.read()==b"" # no successful acknowledgement after hold
                    observed=target.read_bytes() if target.exists() else None
                    assert observed==(new if expect_new else old) and other.read_bytes()==b"same"
                    if expect_new:
                        # No replay based on stale old/absence may replace the visible new image.
                        invoke(path,fd,lock_fd,frame(fd,lock_fd,name,old,new),True)
                    else:
                        # Original still exactly old (or absent); a separately
                        # authorized retry with that preimage can complete.
                        reply=invoke(path,fd,lock_fd,frame(fd,lock_fd,name,old,new));assert reply["image"]==image(new)
                    assert target.read_bytes()==new and other.read_bytes()==b"same"
                    # Named private orphan can remain only before rename;
                    # no unverified cleanup of other temp files on retry.
                    orphans=list((root/"platform").glob(".talyx-rust-persist-*.tmp"))
                    assert len(orphans)==(0 if expect_new else 1)
                    print("PASS actual Rust writer SIGKILL",boundary,"absent" if absent else "existing",
                          "new visible" if expect_new else "old preserved","no acknowledgement",flush=True)
                finally:
                    if proc is not None and proc.poll() is None:proc.kill();proc.wait()
                    os.close(fd);lock.close()

    # Actual original lock owner dies while Rust is still holding the exact
    # inherited flock description at a real writer fsync boundary. Ordinary
    # HostInstance cannot enter until that exact subprocess also terminates.
    with tempfile.TemporaryDirectory(prefix="talyx-native-dirty-recovery-",dir="/tmp") as tmp:
        root=root_at(tmp);target=root/REL;old=b"old exact";new=b"new exact"
        target.write_bytes(old)
        context=multiprocessing.get_context("spawn")
        parent,child=context.Pipe()
        owner=context.Process(target=orphan_writer,args=(root,str(path),old,new,child))
        owner.start();child.close();identity=None
        try:
            assert parent.poll(15),"Original lock owner did not reach Rust boundary"
            status,reported=parent.recv();assert status=="held",reported
            identity=reported
            os.kill(owner.pid,signal.SIGKILL);owner.join(10);assert owner.exitcode==-signal.SIGKILL
            pid,created=identity
            contender=HostInstance(root)
            try:contender.acquire({"fixture":"attempt-ordinary-reopen"})
            except HostAlreadyRunning:pass
            else:
                contender.close();raise AssertionError("Original profile lock escaped while Rust child alive")
            assert target.read_bytes()==old and not stopped(identity)
            os.kill(pid,signal.SIGKILL)
            deadline=time.monotonic()+10
            while not stopped(identity) and time.monotonic()<deadline:time.sleep(.05)
            assert stopped(identity)
            contender.acquire({"fixture":"ordinary-lock-after-rust-child"})
            try:persist_fixture(root,REL,new,old,contender)
            finally:contender.close()
            assert target.read_bytes()==new
            print("PASS actual parent SIGKILL retains original flock via Rust child; ordinary lock denied until child exit",flush=True)
        finally:
            if owner.is_alive():owner.kill();owner.join(10)
            if identity and not stopped(identity):os.kill(identity[0],signal.SIGKILL)
            parent.close()

def stopped(identity):
    pid,created=identity
    try:
        p=psutil.Process(pid);return p.create_time()!=created or p.status()==psutil.STATUS_ZOMBIE
    except psutil.NoSuchProcess:return True

def orphan_writer(root,path,old,new,pipe):
    lock=HostInstance(root);proc=None;fd=None
    try:
        lock.acquire({"fixture":"original-parent-lock"})
        fd,name=private_platform_fd(root,REL);lock_fd=lock._lock_fd
        proc=subprocess.Popen([path],stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.PIPE,
                              pass_fds=(fd,lock_fd))
        proc.stdin.write(frame(fd,lock_fd,name,old,new,hold="after-temp-sync"));proc.stdin.close()
        ready,_,_=select.select([proc.stdout],[],[],10)
        assert ready and proc.stdout.readline().decode().strip()=="FIXTURE_RUST_PERSIST_HOLD after-temp-sync"
        pipe.send(("held",[proc.pid,psutil.Process(proc.pid).create_time()]))
        pipe.recv()
    except BaseException as exc:
        try:pipe.send(("error",repr(exc)))
        except (BrokenPipeError,OSError):pass
        raise
    finally:
        if proc is not None and proc.poll() is None:proc.kill();proc.wait()
        if fd is not None:os.close(fd)
        lock.close();pipe.close()

if __name__=="__main__":main()
