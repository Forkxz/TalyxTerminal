"""Actual original Host process generations and scoped repository operations.

No module data, real profile or external provider. The original authenticated
platform actions commit JSON through selected storage, original Uvicorn reloads
the exact bytes after process death, then selected storage reopens and removes
only the synthetic snapshot after original cleanup.
"""
from __future__ import annotations
import hashlib
import errno
import json
import os
from pathlib import Path
import signal
import socket
import subprocess
import sys
import tempfile
import threading
import time

from websockets.sync.client import connect
from host.app import Host,HostConfig
from host.instance import HostInstance,HostAlreadyRunning
from host.native_workspace_repository import Repository,freeze
from host.secrets import MemorySecrets
from host.server import HostServer,create_app
sys.path.insert(0,str(Path(__file__).resolve().parents[3]/"scripts"))
import native_shell_preview as launcher

ROOT=Path(__file__).resolve().parents[3]
def digest(p):return hashlib.sha256(p.read_bytes()).hexdigest()
def call(ws,cap,body,workspace=None,error=None):
    cid="repository-"+str(time.monotonic_ns())
    head={"t":"call","cap":"platform.workspace."+cap,"id":cid}
    if workspace:head["ws"]=workspace
    ws.send((json.dumps(head)+"\n"+json.dumps(body)).encode())
    while True:
        raw=ws.recv(timeout=8)
        h,b=raw.split(b"\n",1);h=json.loads(h)
        if h.get("id")!=cid:continue
        if error:
            assert h["t"]=="error" and h["err"]["code"]==error,(cap,h)
            return
        assert h["t"]=="result",(cap,h)
        return json.loads(b)

def child(profile,fd,selected):
    data=profile/"host-data"
    with socket.socket(fileno=fd) as reserved:
        assert reserved.getsockname()[0]=="127.0.0.1"
        port=reserved.getsockname()[1];origin=f"http://127.0.0.1:{port}/"
        lock=HostInstance(data);lock.acquire({"port":port,"uiUrl":origin})
        repo=Repository(profile,lock) if selected else None
        try:
            host=Host(HostConfig(data_dir=data,user_dir=data,official_root=profile/"empty-official",
                only=set(),port=port,ui_url=origin,secrets_store=MemorySecrets(),signal_port=-1,
                native_workspace_repository=repo))
            server=HostServer(create_app(host),port,origin)
            threading.Thread(target=lambda:(os.read(0,1),setattr(server,"should_exit",True)),daemon=True).start()
            server.run(sockets=[reserved])
            return 0 if server.started else 1
        finally:
            if repo:repo.close()
            lock.close()

def start(profile,selected):
    with socket.socket() as reserved:
        reserved.bind(("127.0.0.1",0));port=reserved.getsockname()[1]
        child=subprocess.Popen([sys.executable,__file__,"child",str(profile),str(reserved.fileno()),str(int(selected))],
            cwd=ROOT,env=launcher.child_environment(profile),pass_fds=(reserved.fileno(),),stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,stderr=subprocess.STDOUT,start_new_session=True)
    start=time.monotonic()
    while time.monotonic()-start<30:
        if child.poll() is not None:raise RuntimeError(child.communicate()[0].decode()[-2000:])
        try:
            info=json.loads((profile/"host-data/host/instance.json").read_text())
            if info["pid"]==child.pid and info["port"]==port:break
        except (OSError,ValueError):pass
        time.sleep(.05)
    else:raise RuntimeError("Original Host lock identity not found")
    import httpx
    with httpx.Client(trust_env=False,timeout=.5) as client:
        while time.monotonic()-start<30:
            try:
                res=client.get(f"http://127.0.0.1:{port}/api/platform/health")
                if res.status_code==200:break
            except httpx.HTTPError:pass
            time.sleep(.05)
        else:raise RuntimeError("Original Host unavailable")
    return child,port

def bridge(port):
    return connect(f"ws://127.0.0.1:{port}/ws/bridge",origin=f"http://127.0.0.1:{port}",proxy=None,open_timeout=2)

def end(proc):
    assert launcher.stop(proc)==0,proc.communicate()[0].decode()[-2000:]

STATE={"version":6,"layout":{"grid":{"root":{"type":"branch","data":[]},"width":1000,"height":1000,"orientation":"HORIZONTAL"},"panels":{}},"activePanelId":"","panels":[]}

def main(out):
    with tempfile.TemporaryDirectory(prefix="talyx-native-market-preview-") as tmp:
        profile=Path(tmp);(profile/"empty-official").mkdir()
        manifest=freeze(ROOT,profile)
        # Independently prove that the physical executor, not merely the
        # original revision planner, rejects wrong raw preimages. A fixed
        # synthetic snapshot is created/removed before any actual Host starts.
        test_lock=HostInstance(profile/"host-data");test_lock.acquire({})
        repo=Repository(profile,test_lock)
        try:
            storage=repo.bind(profile/"host-data"/"platform")
            target=profile/"host-data/platform/snapshots"/("a"*32+".json")
            prior=b'{"synthetic":1}'
            storage.replace_snapshot(target,None,prior)
            try:storage.replace_snapshot(target,b'wrong',b'{"synthetic":2}')
            except OSError as exc:assert exc.errno==errno.EAGAIN
            else:raise AssertionError("Wrong physical preimage accepted")
            assert storage.snapshot(target)==prior
            try:storage.remove(target,b'wrong')
            except OSError as exc:assert exc.errno==errno.EAGAIN
            else:raise AssertionError("Wrong physical removal preimage accepted")
            assert target.read_bytes()==prior
            storage.remove(target,prior)
            assert not target.exists()
        finally:repo.close();test_lock.close()
        proc,port=start(profile,True)
        try:
            # A second original Host cannot acquire the native owner's original lock.
            try:
                second=HostInstance(profile/"host-data");second.acquire({})
            except HostAlreadyRunning:pass
            else:raise AssertionError("Second Host acquired original lock")
            with bridge(port) as ws:
                welcome=json.loads(ws.recv(timeout=3).split(b"\n",1)[0]);assert welcome["t"]=="welcome"
                wid=call(ws,"open",{"name":"Synthetic repository","show":False})["workspaceId"]
                one=call(ws,"save",{"name":"Synthetic repository","workspace":STATE},wid)
                path=profile/"host-data/platform/snapshots"/(one["snapshotId"]+".json")
                roll=call(ws,"rollback_save",{"snapshotId":one["snapshotId"],"revision":one["revision"]},wid)
                assert roll["snapshotId"] is None and not path.exists()
                two=call(ws,"save",{"name":"Synthetic repository","workspace":STATE},wid)
                path=profile/"host-data/platform/snapshots"/(two["snapshotId"]+".json")
                old=path.read_bytes()
                call(ws,"rename",{"snapshotId":two["snapshotId"],"name":"Synthetic changed","expectedRevision":"0"*64},wid,error="conflict")
                assert path.read_bytes()==old
                renamed=call(ws,"rename",{"snapshotId":two["snapshotId"],"name":"Synthetic changed","expectedRevision":two["revision"]},wid)
                actual=call(ws,"load",{"snapshotId":two["snapshotId"]},wid)
                assert actual["name"]=="Synthetic changed" and actual["revision"]==renamed["revision"]
                raw=path.read_bytes();index=profile/"host-data/platform/workspaces.json";index_raw=index.read_bytes()
                # The first actual Host dies after its acknowledged durable snapshot
                # and index commit. No other module/worker exists in this fixture.
                proc.kill();assert proc.wait(timeout=5)==-signal.SIGKILL
            first_pid=proc.pid
        finally:
            if proc.poll() is None:end(proc)
        assert path.read_bytes()==raw and index.read_bytes()==index_raw
        # Actual original Python storage reads the same format in a fresh process.
        proc,port=start(profile,False);second_pid=proc.pid
        try:
            with bridge(port) as ws:
                assert json.loads(ws.recv(timeout=3).split(b"\n",1)[0])["t"]=="welcome"
                assert call(ws,"load",{"snapshotId":two["snapshotId"]})==actual
                assert call(ws,"list",{})["saved"][0]["revision"]==renamed["revision"]
                assert call(ws,"list_open",{})[0]["workspaceId"]==wid
                assert path.read_bytes()==raw
        finally:end(proc)
        proc,port=start(profile,True);third_pid=proc.pid
        try:
            with bridge(port) as ws:
                assert json.loads(ws.recv(timeout=3).split(b"\n",1)[0])["t"]=="welcome"
                assert call(ws,"load",{"snapshotId":two["snapshotId"]})==actual
                call(ws,"delete",{"snapshotId":two["snapshotId"],"expectedRevision":two["revision"]},error="conflict")
                assert path.read_bytes()==raw
                call(ws,"delete",{"snapshotId":two["snapshotId"],"expectedRevision":renamed["revision"]})
                assert not path.exists() and call(ws,"list",{})["saved"]==[]
        finally:end(proc)
        proof=json.loads((profile/"native-workspace-repository-proof.json").read_text())
        assert proof["closed"] and proof["operations"]["snapshotRemove"]==1
        assert not list((profile/"host-data/platform").rglob(".native-workspace-*.tmp"))
        out.write_text(json.dumps({"nativeArtifact":manifest,"actualHostPids":[first_pid,second_pid,third_pid],
          "firstSaveRollback":True,"physicalWrongPreimageRefused":True,"originalLockContention":True,"actualAcknowledgedCommitThenSigkill":True,
          "originalPythonRestartExact":True,"nativeRestartExact":True,"staleRenameDeleteRefused":True,
          "exactSnapshotSha256":hashlib.sha256(raw).hexdigest(),"originalDelete":True,"nativeFinalProof":proof},indent=2))
        print("PASS actual original Host SIGKILL after commit, original Python and native restart, first save rollback/rename/delete, stale refusal",flush=True)

if __name__=="__main__":
    if sys.argv[1]=="child":raise SystemExit(child(Path(sys.argv[2]),int(sys.argv[3]),bool(int(sys.argv[4]))))
    main(Path(sys.argv[1]))
