"""Actual sealed helper framing, Host ownership, failure and cleanup acceptance.

Bad executable replies are explicitly disposable protocol fixtures. All valid
operations, timings and original Host lifecycle tests use the real Rust binary.
"""
from __future__ import annotations

import asyncio
from concurrent.futures import ThreadPoolExecutor
import ctypes
import hashlib
import json
import os
from pathlib import Path
import select
import shutil
import signal
import struct
import subprocess
import sys
import tempfile
import threading
import time
from unittest.mock import patch

import uvicorn
import websockets

from live_host_catalog import BINARY, SHA, actual_host, setup
from host.app import Host,HostConfig
from host.instance import HostInstance
from host.native_catalog import NativeCatalog,NativeCatalogUnavailable,FRAME_HEADER,MAX_MESSAGE
from host.secrets import MemorySecrets
from host.server import create_app,server_options
from tests.platform.harness import free_port
from tests.platform.test_window import Window

def refused(action):
    try:action()
    except NativeCatalogUnavailable:return
    raise AssertionError("Selected native failure accepted")

def missing_route(engine):
    return engine.route_selection("missing.action","call",None)

def child_identity(child):
    pid=child.pid
    assert child.poll() is None
    assert os.readlink(f"/proc/{pid}/exe").startswith("/memfd:talyx-host-catalog")
    assert hashlib.sha256(Path(f"/proc/{pid}/exe").read_bytes()).hexdigest()==SHA
    # Only this owned synthetic helper. Check descriptor types/seals and
    # the exact deliberately minimal environment, without echoing contents.
    import fcntl
    descriptors=list(Path(f"/proc/{pid}/fd").iterdir())
    executable=[p for p in descriptors if os.readlink(p).startswith("/memfd:talyx-host-catalog")]
    assert len(executable)==1,descriptors
    fd=os.open(executable[0],os.O_RDONLY)
    try:
        seals=fcntl.fcntl(fd,getattr(fcntl,"F_GET_SEALS",1034))
        assert seals&15==15
    finally:os.close(fd)
    assert Path(f"/proc/{pid}/environ").read_bytes()==b"LANG=C.UTF-8\0"
    assert f"PPid:\t{os.getpid()}" in Path(f"/proc/{pid}/status").read_text()
    return pid

def valid_lifecycle(base):
    # Replace the original path after preflight, proving sealed bytes rather
    # than a second open of caller-controlled contents.
    path=base/"binary";shutil.copy2(BINARY,path)
    engine=NativeCatalog(path.absolute(),SHA,persistent=True)
    path.write_bytes(b"fixture replaced after preflight")
    try:
        engine.start()
        assert missing_route(engine)=="missing-module"
        child=engine._child;pid=child_identity(child)
        # Large full response forces real partial pipe I/O.
        payload={"large":"x"*262144,"ordered":{"z":1,"a":2}}
        assert engine.decode_json(json.dumps(payload))==payload
        for op,body in [("foreign-op",{}),("route-selection",{"capability":"a.b:c","kind":"call","declarations":None})]:
            refused(lambda:engine.request(op,body))
            assert engine._child is child and child.pid==pid and missing_route(engine)=="missing-module"
        with ThreadPoolExecutor(max_workers=4) as workers:
            results=list(workers.map(lambda i:engine.decode_json(json.dumps({"i":i,"s":"y"*8192})),range(40)))
        assert [x["i"] for x in results]==list(range(40))
        assert engine._child is child and child.pid==pid
        print("PASS genuine sealed helper exact bytes/seals/PPID/minimal environment, partial 256KiB I/O, 40 serialized concurrent requests, bound operation refusal keeps same PID",pid,"sequence",engine._sequence,flush=True)
    finally:engine.close()
    assert child.poll() is not None and engine._child is None
    refused(lambda:missing_route(engine))
    refused(lambda:NativeCatalog.configured(None,None,persistent=True))
    refused(lambda:NativeCatalog(BINARY,"0"*64,persistent=True))
    print("PASS genuine normal helper close reaped and no restart; wrong SHA/missing opt-in pair refused",flush=True)

def raw_request_faults():
    raw=b'{"version":1,"operation":"route-selection","payload":{"capability":"x.a","kind":"call","declarations":null}}'
    for name,packet in [("wrong sequence",FRAME_HEADER.pack(2,len(raw))+raw),
                        ("truncated header",FRAME_HEADER.pack(1,len(raw))[:5]),
                        ("truncated body",FRAME_HEADER.pack(1,len(raw))+raw[:9]),
                        ("oversize",FRAME_HEADER.pack(1,MAX_MESSAGE+1)),
                        ("zero",FRAME_HEADER.pack(1,0))]:
        p=subprocess.run([str(BINARY),"--serve-private",str(os.getpid())],input=packet,capture_output=True,timeout=5)
        assert p.returncode==2 and p.stdout==b"",(name,p.returncode,p.stdout,p.stderr)
    p=subprocess.run([str(BINARY),"--serve-private",str(os.getpid()+1)],input=b"",capture_output=True,timeout=5)
    assert p.returncode==2 and p.stdout==b""
    print("PASS actual Rust child refuses wrong/foreign parent/sequence, truncated request header/body, zero/oversize without reply",flush=True)

# The following script is intentionally a bad protocol peer, not an alternative
# valid catalog implementation or production test route.
PEER="""#!__PYTHON__
import hashlib,json,os,struct,sys,time
mode=__MODE__
header=struct.Struct('>QI')
source=sys.stdin.buffer;dest=sys.stdout.buffer
last=None
if mode=='no-read':time.sleep(10);sys.exit(0)
while True:
    head=source.read(12)
    if len(head)!=12:break
    seq,n=header.unpack(head);raw=source.read(n)
    digest=hashlib.sha256(raw).hexdigest()
    body=json.dumps({'version':1,'requestSha256':digest,'result':{'kind':'missing-module'}}).encode()
    packet=header.pack(seq,len(body))+body
    if mode=='wrong-sequence':packet=header.pack(seq+1,len(body))+body
    if mode=='foreign-digest':
        body=json.dumps({'version':1,'requestSha256':'0'*64,'result':{'kind':'missing-module'}}).encode()
        packet=header.pack(seq,len(body))+body
    if mode=='duplicate-key':
        body=('{"version":1,"version":1,"requestSha256":"'+digest+'","result":{}}').encode()
        packet=header.pack(seq,len(body))+body
    if mode=='wrong-envelope':
        body=json.dumps({'version':1,'requestSha256':digest,'result':{},'extra':1}).encode()
        packet=header.pack(seq,len(body))+body
    if mode=='oversize':packet=header.pack(seq,64*1024*1024+1)
    if mode=='truncated-header':dest.write(packet[:6]);dest.flush();sys.exit(0)
    if mode=='truncated-body':dest.write(packet[:15]);dest.flush();sys.exit(0)
    if mode=='death':sys.exit(3)
    if mode=='timeout':time.sleep(10);sys.exit(0)
    if mode=='replay' and last is not None:packet=last
    if mode=='same-sequence-foreign' and last is not None:packet=header.pack(seq,len(last)-12)+last[12:]
    last=packet
    dest.write(packet);dest.flush()
"""

def bad_replies(base):
    observed={}
    for mode in ("wrong-sequence","foreign-digest","duplicate-key","wrong-envelope","oversize",
                 "truncated-header","truncated-body","death","timeout","no-read","replay","same-sequence-foreign"):
        path=base/mode
        path.write_text(PEER.replace("__PYTHON__",sys.executable).replace("__MODE__",repr(mode)),encoding="utf-8")
        path.chmod(0o700)
        engine=NativeCatalog(path.absolute(),hashlib.sha256(path.read_bytes()).hexdigest(),persistent=True)
        try:
            engine.start();child=engine._child
            if mode in ("replay","same-sequence-foreign"):assert missing_route(engine)=="missing-module"
            before=time.monotonic()
            # Exercise actual production 8s timeout in timeout case. For a
            # partial input write use shortened test-only duration.
            if mode=="no-read":
                with patch("host.native_catalog.REQUEST_TIMEOUT",.25):
                    refused(lambda:engine.decode_json(json.dumps({"s":"x"*524288})))
            elif mode=="same-sequence-foreign":
                refused(lambda:engine.route_selection("different.action","call",None))
            else:refused(lambda:missing_route(engine))
            elapsed=time.monotonic()-before
            assert engine._broken and engine._child is None and child.poll() is not None,(mode,child.poll())
            seq=engine._sequence
            refused(lambda:missing_route(engine))
            assert engine._sequence==seq and engine._child is None
            observed[mode]=round(elapsed,3)
            if mode=="timeout":assert elapsed>=7.9 and elapsed<10,elapsed
            if mode=="no-read":assert elapsed>=.2 and elapsed<2,elapsed
        finally:engine.close()
    print("PASS disposable corrupt response peers: wrong sequence/digest/key/envelope, oversize/truncate/death, production deadline, partial write deadline, replay and same-sequence foreign digest; sticky no restart",json.dumps(observed,sort_keys=True),flush=True)

def close_inflight():
    engine=NativeCatalog(BINARY,SHA,persistent=True)
    engine.start();assert missing_route(engine)=="missing-module";child=engine._child
    os.kill(child.pid,signal.SIGSTOP)
    with ThreadPoolExecutor(max_workers=1) as pool:
        future=pool.submit(refused,lambda:missing_route(engine))
        # Wait until the exact accepted sequence entered the transport.
        deadline=time.monotonic()+2
        while engine._sequence<2 and time.monotonic()<deadline:time.sleep(.005)
        assert engine._sequence==2
        before=time.monotonic();engine.close();future.result(timeout=2);elapsed=time.monotonic()-before
    assert elapsed<2 and child.poll() is not None and engine._child is None
    print("PASS genuine stopped in-flight helper canceled and reaped on close",round(elapsed,3),flush=True)

async def live_kill(base):
    official,user=setup(base)
    child=None
    async with actual_host(base,official,user,True,persistent=True) as (p,ops):
        h=p.host;child=h.native_catalog._child
        uri=f"ws://127.0.0.1:{p.port}/ws/bridge";origin=h.config.ui_url.rstrip("/")
        async with websockets.connect(uri,origin=origin,proxy=None,max_size=None) as ws:
            window=Window(ws);await window.start()
            initial=await window.call("echo.whoami",{});pid=child_identity(child)
            # Original worker stays alive; kill the genuine private selector
            # during an actual authenticated call. No fallback dispatch.
            os.kill(pid,signal.SIGSTOP)
            killer=threading.Timer(.15,os.kill,args=(pid,signal.SIGKILL));killer.start()
            try:
                for _ in range(2):
                    try:await window.call("echo.whoami",{})
                    except RuntimeError as exc:assert str(exc)=="unavailable",exc
                    else:raise AssertionError("Killed helper accepted a new call")
            finally:killer.join()
            assert h.native_catalog._broken and h.native_catalog._child is None
            assert child.poll()==-signal.SIGKILL
            assert p.process("echo").endpoint.pid==initial["pid"]
        print("PASS genuine authenticated window call loses live Rust helper mid-flight, two unavailable responses, original worker unchanged, no restart",flush=True)
    assert child.poll()==-signal.SIGKILL

async def startup_failure(base):
    official=base/"modules";official.mkdir(parents=True)
    host=Host(HostConfig(data_dir=base/"data",user_dir=base/"user",official_root=official,
          signal_port=0,secrets_store=MemorySecrets(),native_catalog_binary=BINARY,native_catalog_sha256=SHA,
          native_catalog_persistent=True))
    captured=[];original=host.native_catalog.start
    def start():
        original();captured.append(host.native_catalog._child)
    try:
        with patch.object(host.native_catalog,"start",side_effect=start),patch("host.app.stall.watch",side_effect=RuntimeError("fixture early startup failure")):
            try:await host.start()
            except RuntimeError as exc:assert str(exc)=="fixture early startup failure"
            else:raise AssertionError("Startup failure missing")
        assert captured and captured[0].poll() is not None and host.native_catalog._child is None
        print("PASS genuine Host.start failure after private child opened reaped owned child",flush=True)
    finally:
        # Host constructed its ordinary local stores, but the failure
        # occurred before starting any module/services.
        host.native_catalog.close()

async def host_child(base):
    # Genuine original Host with no module/provider startup.
    official=base/"modules";official.mkdir(parents=True)
    port=free_port();data=base/"data"
    cfg=HostConfig(data_dir=data,user_dir=base/"user",official_root=official,port=port,
          ui_url=f"http://127.0.0.1:{port}/",signal_port=0,secrets_store=MemorySecrets(),
          native_catalog_binary=BINARY,native_catalog_sha256=SHA,native_catalog_persistent=True)
    lock=HostInstance(data);lock.acquire({"port":port,"fixture":"persistent-parent-death"})
    h=Host(cfg);server=uvicorn.Server(uvicorn.Config(create_app(h),**server_options(port)))
    task=asyncio.create_task(server.serve())
    try:
        while not server.started:
            if task.done():task.result()
            await asyncio.sleep(.02)
        assert h.native_catalog._child is not None
        print(json.dumps({"port":port,"parent":os.getpid(),"child":h.native_catalog._child.pid}),flush=True)
        await task
    finally:lock.close()

async def parent_death(base):
    # Reap our own orphan if PID 1 in this container does not. Subreaper is
    # this isolated test process only, not Host or production behavior.
    libc=ctypes.CDLL(None,use_errno=True)
    assert libc.prctl(36,1,0,0,0)==0
    base.mkdir(parents=True,exist_ok=True)
    stderr_path=base/"host-child.stderr"
    error_output=stderr_path.open("w+")
    proc=subprocess.Popen([sys.executable,str(Path(__file__).resolve()),"--host-child",str(base)],
          stdout=subprocess.PIPE,stderr=error_output,text=True,env=os.environ.copy())
    pid=None
    try:
        poll=select.poll();poll.register(proc.stdout,select.POLLIN)
        assert poll.poll(15000),"Actual Host startup timed out"
        line=proc.stdout.readline()
        if not line:
            error_output.flush()
            raise AssertionError("Actual Host child startup failed: "+stderr_path.read_text()[-3000:])
        info=json.loads(line);pid=info["child"];assert info["parent"]==proc.pid
        assert f"PPid:\t{proc.pid}" in Path(f"/proc/{pid}/status").read_text()
        origin=f"http://127.0.0.1:{info['port']}"
        async with websockets.connect(origin.replace("http","ws")+"/ws/bridge",origin=origin,proxy=None,max_size=None) as ws:
            w=Window(ws);await w.start()
            assert await w.call("platform.modules.list",{})==[]
        # Stop the helper so that only a parent-death signal (not EOF handled
        # in userspace) can clean it after Host death.
        os.kill(pid,signal.SIGSTOP);proc.kill();assert proc.wait(timeout=5)==-signal.SIGKILL
        deadline=time.monotonic()+5
        while time.monotonic()<deadline:
            try:done,status=os.waitpid(pid,os.WNOHANG)
            except ChildProcessError:done=0
            if done:
                assert os.WIFSIGNALED(status) and os.WTERMSIG(status)==signal.SIGKILL
                print("PASS actual original Host SIGKILL killed its stopped sealed helper by parent-death signal; reaped orphan",flush=True)
                pid=None;break
            await asyncio.sleep(.02)
        assert pid is None,"Owned helper survived actual Host process death"
    finally:
        if proc.poll() is None:proc.kill();proc.wait(timeout=5)
        if pid is not None:
            # Only owned fixture child, clean up if assertion failed.
            try:os.kill(pid,signal.SIGKILL);os.waitpid(pid,0)
            except (ProcessLookupError,ChildProcessError):pass
        proc.stdout.close();error_output.close()
        libc.prctl(36,0,0,0,0)

async def main():
    with tempfile.TemporaryDirectory(prefix="talyx-native-private-") as path:
        root=Path(path)
        valid_lifecycle(root);raw_request_faults();bad_replies(root);close_inflight()
        await startup_failure(root/"startup")
        await live_kill(root/"live")
        await parent_death(root/"actual-host-death")
        print("PASS private native transport actual ownership and fail-closed acceptance",flush=True)

if __name__=="__main__":
    if len(sys.argv)==3 and sys.argv[1]=="--host-child":asyncio.run(host_child(Path(sys.argv[2])))
    else:asyncio.run(main())
