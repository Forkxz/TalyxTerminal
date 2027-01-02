"""Real disposable original Host, native launcher + actual SDK subprocesses.
Only owned fixture process IDs/groups are signalled; no external/profile IO.
"""
from __future__ import annotations

import asyncio
from contextlib import asynccontextmanager
import ctypes
import hashlib
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import time

import uvicorn
import websockets
from host.app import Host, HostConfig
from host.instance import HostInstance
from host.native_worker_fixture import NativeWorkerFixture,NativeWorkerUnavailable
from host.secrets import MemorySecrets
from host.server import create_app,server_options
from tests.platform.harness import prepare,write_contract,free_port,Running
from tests.platform.test_window import Window
from talyx_sdk.errors import ContractError

ROOT=Path(__file__).resolve().parents[3]
sys.path.insert(0,str(ROOT/"crates/talyx_host_catalog/tests"))
from live_host_manifest import package

BINARY=Path(os.environ["TALYX_WORKER_SUPERVISOR_BINARY"]).resolve()
SHA=hashlib.sha256(BINARY.read_bytes()).hexdigest()
EXTRAS="""

@module.action(effects=["write"])
async def fixture_descendant(input: Empty, call: Call) -> dict[str, Any]:
    "Create one disposable same-group test child, not a user process."
    import subprocess,sys,os
    child=subprocess.Popen([sys.executable,"-B","-c","import signal,time; signal.signal(signal.SIGTERM,signal.SIG_IGN); print(\'NATIVE_FIXTURE_DESCENDANT_READY\',flush=True); time.sleep(60)"],stdin=subprocess.DEVNULL)
    print("NATIVE_FIXTURE_STDOUT",flush=True)
    return {"pid":child.pid,"group":os.getpgid(child.pid),"worker":os.getpid()}

@module.action(effects=["write"])
async def fixture_exit_zero(input: Empty, call: Call) -> Empty:
    "Disposable worker exits normally with code zero."
    import asyncio,os
    asyncio.get_running_loop().call_later(0.15,os._exit,0)
    return {}

@module.action(effects=["write"])
async def fixture_exit(input: Empty, call: Call) -> Empty:
    "Disposable worker exits with exact code seven."
    import asyncio,os
    asyncio.get_running_loop().call_later(0.15,os._exit,7)
    return {}
"""

def config(fixture,selected):
    port=free_port()
    return HostConfig(data_dir=fixture.data,user_dir=fixture.user,official_root=fixture.official,
                      port=port,ui_url=f"http://127.0.0.1:{port}/",only={"echo","consumer"},
                      secrets_store=MemorySecrets(),signal_port=0,native_worker_fixture=fixture if selected else None)

def setup(fixture):
    prepare(fixture.official,("echo","consumer"))
    path=fixture.official/"echo/backend/entry.py"
    path.write_text(path.read_text()+EXTRAS)
    write_contract(fixture.official/"echo")

def proc_stat(pid):
    try:
        # comm can contain spaces and ')' so take suffix after last ')'.
        info=Path(f"/proc/{pid}/stat").read_text().rsplit(")",1)[1].split()
        return (info[0],int(info[1]),int(info[2]),int(info[3]),int(info[19]))
    # Linux may remove /proc/<pid>/stat between open and read on exit;
    # both ENOENT and ESRCH mean that exact PID is no longer observable.
    except (FileNotFoundError,ProcessLookupError):return None

def direct_children(pid):
    try:return [int(x) for x in Path(f"/proc/{pid}/task/{pid}/children").read_text().split()]
    except FileNotFoundError:
        out=[]
        for path in Path("/proc").iterdir():
            if path.name.isdecimal():
                try:s=proc_stat(int(path.name))
                except (PermissionError,ProcessLookupError):continue
                if s and s[1]==pid:out.append(int(path.name))
        return out

def identity(pid):
    s=proc_stat(pid)
    assert s is not None and s[0]!="Z",(pid,s)
    return pid,s[4]

def active(item):
    pid,start=item;s=proc_stat(pid)
    return s is not None and s[4]==start and s[0]!="Z"

def reap_owned(item):
    # Harness is subreaper, specifically reaping only its adopted exact
    # fixture children after they have stopped. Original Host normal wait
    # still reaps its direct children; do not interfere with live asyncio wait.
    pid,start=item;s=proc_stat(pid)
    if s and s[4]==start and s[0]=="Z" and s[1]==os.getpid():
        try:os.waitpid(pid,os.WNOHANG)
        except ChildProcessError:pass

async def gone(items):
    deadline=time.monotonic()+7
    while time.monotonic()<deadline:
        if not any(active(x) for x in items):
            for x in items:reap_owned(x)
            # Do not count a zombie as a completed reap in this fixture.
            # Original direct child asyncio wait and test-harness subreaper
            # must remove every exact prior process identity.
            if all((s:=proc_stat(pid)) is None or s[4]!=start for pid,start in items):
                return
        await asyncio.sleep(.025)
    raise AssertionError(("owned fixture process survived",[(x,proc_stat(x[0])) for x in items]))

def ownership(p,mid,selected):
    process=p.process(mid);wrapper=process.process.pid;worker=process.endpoint.pid
    assert process.job.own_process_group
    assert os.getpgid(wrapper)==wrapper and os.getsid(wrapper)==wrapper
    assert os.getpgid(worker)==wrapper and os.getsid(worker)==wrapper
    if not selected:
        assert wrapper==worker
        return wrapper,worker,None
    assert wrapper!=worker and proc_stat(worker)[1]==wrapper
    children=direct_children(wrapper);assert len(children)==2 and worker in children,children
    guardian=next(x for x in children if x!=worker)
    assert os.getpgid(guardian)==wrapper and os.getsid(guardian)==wrapper
    gate=process.native_launch
    assert gate.committed and gate.receipt.worker==worker and gate.receipt.guardian==guardian
    gate.receipt.verify(process.process,process.job)
    assert "talyx-fixture-worker" in os.readlink(f"/proc/{wrapper}/exe")
    assert os.readlink(f"/proc/{wrapper}/exe")==os.readlink(f"/proc/{guardian}/exe")
    # Guardian holds exactly private control fd, no stdio; SDK has no
    # inherited executable or guardian pipe descriptor.
    guardian_fds=list(Path(f"/proc/{guardian}/fd").iterdir())
    assert len(guardian_fds)==1 and os.readlink(guardian_fds[0]).startswith("pipe:")
    worker_fds=[]
    for x in Path(f"/proc/{worker}/fd").iterdir():
        try:worker_fds.append(os.readlink(x))
        except FileNotFoundError:pass
    assert not any("talyx-fixture-worker" in x for x in worker_fds)
    assert os.readlink(guardian_fds[0]) not in worker_fds
    return wrapper,worker,guardian

@asynccontextmanager
async def actual(fixture,selected):
    conf=config(fixture,selected);lock=HostInstance(fixture.data);lock.acquire({"port":conf.port,"fixture":"native-worker"})
    host=Host(conf);server=uvicorn.Server(uvicorn.Config(create_app(host),**server_options(conf.port)))
    task=asyncio.create_task(server.serve())
    try:
        while not server.started:
            if task.done():task.result()
            await asyncio.sleep(.025)
        p=Running(host,conf.port);await p.ready("echo","consumer")
        yield p
    finally:
        server.should_exit=True
        await task
        lock.close()

async def wait_new(p,old,selected,expected):
    until=time.monotonic()+15
    while time.monotonic()<until:
        current=p.process("echo")
        if old.returncode is not None and current.process is not old and current.state=="ready":
            assert old.returncode==expected,(old.returncode,expected)
            return ownership(p,"echo",selected)
        await asyncio.sleep(.025)
    raise AssertionError(("restart missing",old.returncode,p.process("echo").state,p.process("echo").problem))

async def fixture_child(window):
    before=await window.call("platform.modules.logs",{"id":"echo","tail":200})
    seq=max((line["seq"] for line in before["lines"]),default=0)
    row=await window.call("echo.fixture_descendant",{})
    assert row["group"]==os.getpgid(row["pid"])
    until=time.monotonic()+3
    while time.monotonic()<until:
        logs=await window.call("platform.modules.logs",{"id":"echo","tail":200})
        texts={line["text"] for line in logs["lines"] if line["seq"]>seq}
        if {"NATIVE_FIXTURE_STDOUT","NATIVE_FIXTURE_DESCENDANT_READY"}<=texts:
            return identity(row["pid"])
        await asyncio.sleep(.025)
    raise AssertionError("Original authenticated module log missed actual worker stdout")

async def authenticated(p):
    return websockets.connect(f"ws://127.0.0.1:{p.port}/ws/bridge",origin=p.host.config.ui_url.rstrip("/"),proxy=None,max_size=None)

async def live(selected,sentinel):
    fixture=NativeWorkerFixture(BINARY,SHA);setup(fixture)
    try:
        async with actual(fixture,selected) as p:
            async with await authenticated(p) as socket:
                w=Window(socket);welcome=await w.start();assert welcome["t"]=="welcome"
                assert (await w.call("echo.whoami",{}))["pid"]==p.process("echo").endpoint.pid
                first=ownership(p,"echo",selected)
                consumer=ownership(p,"consumer",selected)
                assert first[0]!=consumer[0] and os.getpgid(sentinel.pid)!=first[0]
                # Actual original reload and stop with unchanged independent module.
                old=[identity(pid) for pid in first if pid]
                await w.call("platform.modules.reload",{"id":"echo"});await p.ready("echo")
                await gone(old)
                assert ownership(p,"consumer",selected)==consumer
                fresh=ownership(p,"echo",selected);assert fresh[0]!=first[0]
                if selected:
                    # The real ready worker's original launch token is
                    # already consumed by authenticated SDK hello. Replay
                    # through the private launcher must refuse before spawn.
                    try:await fixture.launch(p.process("echo"),gate=p.process("echo").native_launch,env={},cwd=str(ROOT),stdin=-3,stdout=-1,stderr=-2)
                    except NativeWorkerUnavailable:pass
                    else:raise AssertionError("Original one-time launch was replayable")
                    for event,expected in (("exit-zero",0),("exit",7),("worker-term",-signal.SIGTERM),("worker-kill",-signal.SIGKILL),
                                           ("wrapper-term",-signal.SIGTERM),("wrapper-kill",-signal.SIGKILL),("guardian-kill",-signal.SIGKILL)):
                        wrapper,worker,guardian=ownership(p,"echo",True)
                        child=await fixture_child(w)
                        assert os.getpgid(child[0])==wrapper
                        owned=[identity(pid) for pid in (wrapper,worker,guardian)]+[child]
                        old=p.process("echo").process
                        if event.startswith("exit"):
                            await w.call("echo.fixture_exit_zero" if event=="exit-zero" else "echo.fixture_exit",{})
                        else:
                            pid=worker if event.startswith("worker") else wrapper if event.startswith("wrapper") else guardian
                            os.kill(pid,signal.SIGTERM if event.endswith("-term") else signal.SIGKILL)
                        new=await wait_new(p,old,True,expected)
                        await gone(owned)
                        assert new[0]!=wrapper and sentinel.poll() is None and ownership(p,"consumer",True)==consumer
                        print("PASS actual native",event,"exact wrapper return",old.returncode,"SDK/guardian/descendant gone/reaped + authenticated stdout; original Host restarted fresh authenticated worker, unrelated process unchanged",flush=True)
                        # Reset the original failure budget between separate faults.
                        await w.call("platform.modules.reload",{"id":"echo"});await p.ready("echo")
                    # Genuine local authorized package, original upgrade crash rollback.
                    packages=fixture.root/"packages"
                    good=package(packages,"1.0.0","good")
                    assert (await w.call("platform.modules.install",{"path":str(good)}))["version"]=="1.0.0"
                    await p.ready("sample_ext");ownership(p,"sample_ext",True)
                    await w.call("sample_ext.save_note",{"text":"native-worker-keep"})
                    crash=package(packages,"1.1.0","crash",crash=True)
                    try:await p.call("platform.modules.upgrade",{"path":str(crash)})
                    except ContractError as e:assert "rolled back to 1.0.0" in e.message
                    else:raise AssertionError("Failed startup admitted")
                    await p.ready("sample_ext")
                    assert (await w.call("sample_ext.info",{}))["note"]=="native-worker-keep"
                    assert (await w.call("sample_ext.info",{}))["version"]=="1.0.0"
                    # A valid input for original Host but unsupported native module ID.
                    unsupported=package(packages,"1.0.0","outside",module_id="outside_fixture")
                    await w.call("platform.modules.install",{"path":str(unsupported)})
                    proc=p.process("outside_fixture")
                    assert proc.state=="failed" and proc.process is None and proc.endpoint is None
                    assert "no Python fallback" in proc.problem
                    assert not any(v is proc for v in p.host.supervisor.tokens.values())
                    print("PASS genuine original startup failure rollback and static native fixture allowlist refusal/no fallback",flush=True)
                # Normal stop through original Host/Job kills current exact group.
                group=[identity(pid) for pid in ownership(p,"echo",selected) if pid]
                if selected:group.append(await fixture_child(w))
                await w.call("platform.modules.reload",{"id":"echo"});await p.ready("echo")
                await gone(group)
                assert ownership(p,"consumer",selected)==consumer and sentinel.poll() is None
                print("PASS actual original Host authenticated SDK, reload, independent worker, group stop", "native" if selected else "default",flush=True)
            # Original Host.close handles remaining workers; verify after context.
            remain=[identity(pid) for mid in ("echo","consumer","sample_ext") if mid in p.host.supervisor.processes
                    for pid in ownership(p,mid,selected) if pid]
        await gone(remain)
        assert sentinel.poll() is None
    finally:fixture.close()

async def host_child():
    fixture=NativeWorkerFixture(BINARY,SHA);setup(fixture)
    async with actual(fixture,True) as p:
        async with await authenticated(p) as socket:
            w=Window(socket);await w.start()
            child=await fixture_child(w)
            owned=[identity(pid) for mid in ("echo","consumer") for pid in ownership(p,mid,True) if pid]+[child]
            print("NATIVE_HOST_READY "+json.dumps({"root":str(fixture.root),"owned":owned}),flush=True)
            await asyncio.Event().wait()

async def host_death(sentinel):
    # Exact actual Host child; no arbitrary PID. Outer harness adopts/reaps
    # its stopped fixture descendants after true SIGKILL.
    proc=await asyncio.create_subprocess_exec(sys.executable,__file__,"--host-child",stdout=asyncio.subprocess.PIPE,stderr=asyncio.subprocess.DEVNULL,start_new_session=True)
    root=None
    try:
        while True:
            line=await asyncio.wait_for(proc.stdout.readline(),30)
            if not line:raise AssertionError("Host child failed before readiness")
            if line.startswith(b"NATIVE_HOST_READY "):
                info=json.loads(line.split(b" ",1)[1]);root=Path(info["root"]);owned=[tuple(x) for x in info["owned"]];break
        assert len(owned)==7 and all(active(x) for x in owned)
        proc.kill();assert await proc.wait()==-signal.SIGKILL
        await gone(owned)
        assert sentinel.poll() is None
        print("PASS actual original Host SIGKILL stopped both owned native SDK groups including guardians/descendant, unrelated process intact",flush=True)
    finally:
        if proc.returncode is None:proc.kill();await proc.wait()
        if root is not None:
            # Exact disposable root created by our child, no real profile.
            import shutil
            assert root.parent==Path("/tmp") and root.name.startswith("talyx-worker-fixture-")
            shutil.rmtree(root)

def refusal_tests():
    try:NativeWorkerFixture(BINARY,"0"*64)
    except NativeWorkerUnavailable:pass
    else:raise AssertionError("Wrong binary SHA admitted")
    fixture=NativeWorkerFixture(BINARY,SHA)
    try:
        conf=config(fixture,True);conf.data_dir=fixture.root/"foreign"
        try:Host(conf)
        except NativeWorkerUnavailable:pass
        else:raise AssertionError("Foreign profile bound")
        assert not conf.data_dir.exists()
        rfd,wfd=os.pipe2(os.O_CLOEXEC|os.O_NONBLOCK)
        try:
            base=[str(BINARY),"--fixture-worker",str(os.getpid()),sys.executable,str(wfd),"ab"*16]
            assert subprocess.run(base,pass_fds=(wfd,),start_new_session=True,capture_output=True).returncode==125
            with fixture._sealed() as fd:
                path=f"/proc/self/fd/{fd}"
                for parent,session,extra in [(os.getpid()+1,True,[]),(os.getpid(),False,[]),(os.getpid(),True,["extra"])]:
                    res=subprocess.run([path,"--fixture-worker",str(parent),sys.executable,str(wfd),"ab"*16]+extra,pass_fds=(fd,wfd),start_new_session=session,capture_output=True)
                    assert res.returncode==125 and res.stdout==b"" and res.stderr==b"Native fixture worker launch refused\n"
        finally:os.close(wfd);os.close(rfd)
        print("PASS wrong SHA, foreign root, unsealed binary, wrong parent, non-owned group and extra argv refusal without launching a worker",flush=True)
    finally:fixture.close()

async def main():
    # Harness adopts unexpected orphaned fixture children only; ordinary
    # Linux init reaps orphan zombies outside this harness. No production
    # Host subreaper change is made.
    assert ctypes.CDLL(None,use_errno=True).prctl(36,1,0,0,0)==0
    refusal_tests()
    sentinel=subprocess.Popen([sys.executable,"-c","import time; time.sleep(120)"],start_new_session=True,stdin=subprocess.DEVNULL,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
    try:
        await live(False,sentinel)
        await live(True,sentinel)
        await host_death(sentinel)
        assert sentinel.poll() is None
        print("PASS all native worker lifecycle cases; original default/authority preserved, no surviving running in-group descendant, no foreign process touched",flush=True)
    finally:
        sentinel.terminate();sentinel.wait(timeout=5)

if __name__=="__main__":
    asyncio.run(host_child() if sys.argv[1:]==["--host-child"] else main())
