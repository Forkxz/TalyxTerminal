"""Real original Host/native SDK worker + native restart actor timers."""
from __future__ import annotations
import asyncio
import ctypes
import hashlib
import json
import os
from pathlib import Path
import secrets
import signal
import subprocess
import sys
import time
from unittest.mock import patch

from live_worker import (BINARY,SHA,actual,setup,authenticated,ownership,identity,
                         gone,wait_new,NativeWorkerFixture,fixture_child,package,active)
from live_receipt import cancelled_spawn
from tests.platform.harness import prepare
from tests.platform.test_window import Window
from talyx_sdk.errors import ContractError
from host.native_restart_fixture import NativeRestartUnavailable,_REQUEST,_START,_EXIT,_RETIRE
from host.native_worker_fixture import _sealed_binary

ACTOR=Path(os.environ["TALYX_RESTART_CONTROLLER_BINARY"]).resolve()
ACTOR_SHA=hashlib.sha256(ACTOR.read_bytes()).hexdigest()

def fixture():
    f=NativeWorkerFixture(BINARY,SHA,restart_binary=ACTOR,restart_digest=ACTOR_SHA)
    setup(f);prepare(f.official,("late",))
    return f

def actor_identity(actor):
    pid=actor._process.pid
    assert actor._job.process is actor._process and actor._job.own_process_group
    assert os.getpgid(pid)==pid and os.getsid(pid)==pid
    assert "talyx-fixture-restart" in os.readlink(f"/proc/{pid}/exe")
    # Actual actor receives only its minimal environment, no worker token.
    assert Path(f"/proc/{pid}/environ").read_bytes().split(b"\0")==[b"LANG=C.UTF-8",b""]
    return identity(pid)

def trace(actor):
    real_exit=actor.exited;real_due=actor.wait_due
    records=[];due=[]
    async def exited(slot,generation,elapsed,expected):
        d=await real_exit(slot,generation,elapsed,expected)
        records.append((slot,generation,elapsed,d.failures,d.delay_ms,d.request))
        return d
    async def wait_due(decision):
        allowed=await real_due(decision)
        due.append((decision.request.slot,decision.request.generation,decision.delay_ms,allowed,time.monotonic(),decision.request.sent))
        return allowed
    return records,due,exited,wait_due

async def observed(records,slot,gen):
    deadline=time.monotonic()+4
    while time.monotonic()<deadline:
        for r in records:
            if r[:2]==(slot,gen):return r
        await asyncio.sleep(.01)
    raise AssertionError("Actual native actor exit not observed")

async def kill(p,mid="echo"):
    proc=p.process(mid);wrapper,worker,guard=ownership(p,mid,True)
    owned=[identity(x) for x in (wrapper,worker,guard)]
    old=proc.process;gate=proc.native_launch
    os.kill(worker,signal.SIGKILL)
    return proc,old,gate,owned

async def wait_restart(p,mid,old):
    until=time.monotonic()+15
    while time.monotonic()<until:
        current=p.process(mid)
        if old.returncode is not None and current.process is not old and current.state=="ready":
            assert old.returncode==-signal.SIGKILL
            return ownership(p,mid,True)
        await asyncio.sleep(.025)
    raise AssertionError(("fresh authorized restart missing",mid,old.returncode,p.process(mid).state,p.process(mid).problem))

def timing(records,due,proc,gate,ms,count):
    item=next(r for r in records if r[:2]==(gate.restart_slot,gate.generation))
    assert item[3:5]==(count,ms)
    evt=next(r for r in due if r[:2]==(gate.restart_slot,gate.generation))
    assert evt[2:4]==(ms,True)
    actual=evt[4]-evt[5]
    assert actual>=ms/1000 and proc.started_at>=evt[4]
    return round(actual*1000,2)

async def rapid(p,w,records,due):
    actor=p.host.config.native_worker_fixture.restart_actor
    original=p.process("echo");slot=original.native_restart_slot
    timings=[]
    for count,ms in ((1,400),(2,800)):
        proc,old,gate,owned=await kill(p)
        assert gate.restart_slot==slot
        await wait_restart(p,"echo",old);await gone(owned)
        timings.append(timing(records,due,p.process("echo"),gate,ms,count))
    proc,old,gate,owned=await kill(p)
    r=await observed(records,slot,gate.generation);assert r[3:5]==(3,0)
    end=time.monotonic()+4
    while time.monotonic()<end and (proc.state!="failed" or proc.endpoint is not None):await asyncio.sleep(.025)
    await gone(owned)
    assert proc.state=="failed" and proc.endpoint is None and proc.failures==3 and "3 times in a row" in proc.problem
    await asyncio.sleep(.9)
    assert proc.process is old and proc.native_launch is gate and not any(x[:2]==(slot,gate.generation) for x in due)
    print("PASS actual native restart actor rapid 3-crash exhaustion; observed native due milliseconds",timings,"then no fourth launch",flush=True)
    await w.call("platform.modules.reload",{"id":"echo"});await p.ready("echo")
    assert p.process("echo").native_restart_slot!=slot
    proc,old,gate,owned=await kill(p)
    await wait_restart(p,"echo",old);await gone(owned)
    timing(records,due,p.process("echo"),gate,400,1)
    return p.process("echo"),p.process("echo").started_at

async def pending_stop(p,w,records,due):
    await p.host.start_module(p.host.catalog.get("late"));await p.ready("late")
    proc,old,gate,owned=await kill(p,"late")
    r=await observed(records,gate.restart_slot,gate.generation);assert r[3:5]==(1,400)
    await p.host.stop_module("late","reload")
    await gone(owned);await asyncio.sleep(.5)
    assert "late" not in p.host.supervisor.processes and not proc.wanted and proc.process is old
    assert any(x[:2]==(gate.restart_slot,gate.generation) and x[3] is False for x in due)
    print("PASS actual original stop cancels pending native 400ms restart timer; no stale launch",flush=True)

async def stale_due_reload(p,w,records,due):
    await p.host.start_module(p.host.catalog.get("late"));await p.ready("late")
    actor=p.host.config.native_worker_fixture.restart_actor
    real=actor.wait_due;fired=asyncio.Event();release=asyncio.Event()
    async def held(decision):
        result=await real(decision)
        assert result is True
        fired.set();await release.wait()
        return result
    with patch.object(actor,"wait_due",side_effect=held):
        proc,old,gate,owned=await kill(p,"late")
        await asyncio.wait_for(fired.wait(),3)
        # Actual native timer already fired. Delay delivering that true
        # due to original watcher while reload invalidates old generation.
        reload=asyncio.create_task(w.call("platform.modules.reload",{"id":"late"}))
        end=time.monotonic()+3
        while time.monotonic()<end and proc.wanted:await asyncio.sleep(.01)
        assert not proc.wanted
        release.set()
        await reload;await p.ready("late")
        new=p.process("late")
        assert new is not proc and new.native_restart_slot!=gate.restart_slot and proc.process is old
        await gone(owned)
        assert (await w.call("late.ping",{}))["readyAt"]
    print("PASS actual true due event delayed across old-generation reload/retirement; old Host authority revoked, only fresh authorized slot launches",flush=True)
    await p.host.stop_module("late","reload")

async def parallel_timers(p,w,records,due):
    await p.host.start_module(p.host.catalog.get("late"));await p.ready("late")
    a=await kill(p,"echo");b=await kill(p,"late")
    await asyncio.gather(wait_restart(p,"echo",a[1]),wait_restart(p,"late",b[1]))
    await gone(a[3]+b[3])
    times=[timing(records,due,p.process(mid),old[2],400,1) for mid,old in (("echo",a),("late",b))]
    assert p.process("echo").native_restart_slot!=p.process("late").native_restart_slot
    print("PASS actual two independent original SDK slots with overlapping native 400ms timers",times,flush=True)
    await p.host.stop_module("late","reload")

async def stale_protocol(actor):
    slot=secrets.token_bytes(16);gen=secrets.token_bytes(16)
    await actor.begin(slot,gen,0)
    try:await actor.exited(slot,secrets.token_bytes(16),0,1)
    except NativeRestartUnavailable:pass
    else:raise AssertionError("Foreign generation exit admitted")
    await actor.retire(slot,gen)
    for bad_slot,bad_gen in ((slot,secrets.token_bytes(16)),(secrets.token_bytes(16),gen)):
        try:await actor.begin(bad_slot,bad_gen,0)
        except NativeRestartUnavailable:pass
        else:raise AssertionError("Retired slot or generation replay admitted")
    assert not actor._broken and actor._process.returncode is None
    print("PASS actual native actor rejects foreign exit, retired slot and generation replay without mutating running workers",flush=True)

async def rollback(p,w,f):
    good=package(f.root/"packages","1.0.0","good")
    assert (await w.call("platform.modules.install",{"path":str(good)}))["version"]=="1.0.0"
    await p.ready("sample_ext");ownership(p,"sample_ext",True)
    await w.call("sample_ext.save_note",{"text":"actor-keep"})
    crash=package(f.root/"packages","1.1.0","crash",crash=True)
    try:await p.call("platform.modules.upgrade",{"path":str(crash)})
    except ContractError as e:assert "rolled back to 1.0.0" in e.message
    else:raise AssertionError("Crashing upgrade unexpectedly admitted")
    await p.ready("sample_ext");ownership(p,"sample_ext",True)
    assert (await w.call("sample_ext.info",{}))["note"]=="actor-keep"
    assert (await w.call("sample_ext.info",{}))["version"]=="1.0.0"
    print("PASS actual installed SDK worker native restart exhaustion then original crash upgrade rollback exact prior note/version",flush=True)

async def normal(sentinel):
    f=fixture()
    try:
        async with actual(f,True) as p:
            actor=f.restart_actor;owned_actor=actor_identity(actor)
            async with await authenticated(p) as socket:
                w=Window(socket);await w.start()
                consumer=ownership(p,"consumer",True)
                records,due,exited,wait_due=trace(actor)
                with patch.object(actor,"exited",side_effect=exited),patch.object(actor,"wait_due",side_effect=wait_due):
                    stable_proc,stable_start=await rapid(p,w,records,due)
                    await pending_stop(p,w,records,due)
                    await stale_due_reload(p,w,records,due)
                    await stale_protocol(actor)
                    await cancelled_spawn(p,w)
                    print("PASS prior actual cancellation boundary with native restart actor registered and retired",flush=True)
                    await rollback(p,w,f)
                    # Let actual authenticated restored worker cross
                    # original strict >30 seconds, not virtual/fake time.
                    await asyncio.sleep(max(0,stable_start+30.2-time.monotonic()))
                    assert p.process("echo") is stable_proc and stable_proc.state=="ready"
                    proc,old,gate,owned=await kill(p)
                    await wait_restart(p,"echo",old);await gone(owned)
                    r=next(x for x in records if x[:2]==(gate.restart_slot,gate.generation))
                    assert r[2]>30 and r[3:5]==(0,200)
                    ms=timing(records,due,p.process("echo"),gate,200,0)
                    print("PASS actual >30s stable SDK runtime resets native failure budget, observed elapsed seconds",round(r[2],3),"actual due ms",ms,flush=True)
                    await parallel_timers(p,w,records,due)
                assert ownership(p,"consumer",True)==consumer and sentinel.poll() is None
                assert (await w.call("echo.whoami",{}))["pid"]==p.process("echo").endpoint.pid
            remain=[identity(pid) for mid in ("echo","consumer","sample_ext") for pid in ownership(p,mid,True)]
        await gone(remain+[owned_actor])
        assert actor._process.returncode==0 and sentinel.poll() is None
        print("PASS actual normal Host close reaped controller and SDK groups, independent original authority preserved",flush=True)
    finally:f.close()

async def actor_failure(sentinel,timeout):
    f=fixture()
    try:
        async with actual(f,True) as p:
            actor=f.restart_actor;owned_actor=actor_identity(actor)
            async with await authenticated(p) as socket:
                w=Window(socket);await w.start()
                original=ownership(p,"consumer",True)
                echo=ownership(p,"echo",True)
                os.kill(owned_actor[0],signal.SIGSTOP if timeout else signal.SIGKILL)
                assert (await w.call("echo.whoami",{}))["pid"]==echo[1]
                assert ownership(p,"consumer",True)==original
                if not timeout:await asyncio.wait_for(actor._process.wait(),3)
                start=time.monotonic()
                proc,old,gate,owned=await kill(p)
                until=time.monotonic()+6
                while time.monotonic()<until and proc.state!="failed":await asyncio.sleep(.02)
                await gone(owned+[owned_actor])
                assert proc.state=="failed" and not proc.wanted and proc.endpoint is None
                assert "no Python fallback" in proc.problem and actor._broken and proc.process is old
                if timeout:assert time.monotonic()-start>=3
                await asyncio.sleep(.5)
                assert proc.native_launch is gate and sentinel.poll() is None and ownership(p,"consumer",True)==original
                print("PASS actual native controller", "SIGSTOP/3s deadline" if timeout else "SIGKILL",
                    "existing workers unaffected; subsequent real crash fails closed with no Python retry",flush=True)
    finally:f.close()

async def host_child():
    f=fixture()
    async with actual(f,True) as p:
        actor=f.restart_actor
        async with await authenticated(p) as socket:
            w=Window(socket);await w.start();child=await fixture_child(w)
            owned=[identity(pid) for mid in ("echo","consumer") for pid in ownership(p,mid,True)]+[child,actor_identity(actor)]
            print("RESTART_HOST_READY "+json.dumps({"root":str(f.root),"owned":owned}),flush=True)
            await asyncio.Event().wait()

async def host_death(sentinel):
    proc=await asyncio.create_subprocess_exec(sys.executable,__file__,"--host-child",stdout=asyncio.subprocess.PIPE,stderr=asyncio.subprocess.DEVNULL,start_new_session=True)
    root=None
    try:
        while True:
            line=await asyncio.wait_for(proc.stdout.readline(),30)
            if not line:raise AssertionError("Host child failed before actor ready")
            if line.startswith(b"RESTART_HOST_READY "):
                info=json.loads(line.split(b" ",1)[1]);root=Path(info["root"]);owned=[tuple(x) for x in info["owned"]];break
        assert len(owned)==8 and all(active(x) for x in owned)
        proc.kill();assert await proc.wait()==-signal.SIGKILL
        await gone(owned);assert sentinel.poll() is None
        print("PASS actual original Host SIGKILL reaped native controller, both SDK groups and TERM-resistant descendant, unrelated process intact",flush=True)
    finally:
        if proc.returncode is None:proc.kill();await proc.wait()
        if root is not None:
            import shutil
            assert root.parent==Path("/tmp") and root.name.startswith("talyx-worker-fixture-")
            shutil.rmtree(root)

def raw_protocol():
    raw=ACTOR.read_bytes()
    with _sealed_binary(raw,"talyx-fixture-restart") as fd:
        args=[f"/proc/self/fd/{fd}","--fixture-controller",str(os.getpid())]
        kwargs=dict(pass_fds=(fd,),start_new_session=True,env={"LANG":"C.UTF-8"},capture_output=True,timeout=3)
        slot=secrets.token_bytes(16);gen=secrets.token_bytes(16)
        for data in (b"x",_REQUEST.pack(b"TWRC",1,_START,0,2,slot,gen,0),
                     _REQUEST.pack(b"TWRC",1,_EXIT,0,1,slot,gen,float("nan"))):
            r=subprocess.run(args,input=data,**kwargs)
            assert r.returncode==125 and not r.stdout
        r=subprocess.run(args,input=b"",**kwargs);assert r.returncode==0
    print("PASS actual sealed actor malformed/truncated/sequence/nonfinite protocol refusal and clean EOF",flush=True)

async def main():
    assert ctypes.CDLL(None,use_errno=True).prctl(36,1,0,0,0)==0
    raw_protocol()
    sentinel=subprocess.Popen([sys.executable,"-c","import time; time.sleep(120)"],start_new_session=True,stdin=subprocess.DEVNULL,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
    try:
        await normal(sentinel)
        await actor_failure(sentinel,False)
        await actor_failure(sentinel,True)
        await host_death(sentinel)
        assert sentinel.poll() is None
        print("PASS all actual native stateful restart/backoff actor lifecycle cases, no user/provider/foreign process touched",flush=True)
    finally:sentinel.terminate();sentinel.wait(timeout=5)

if __name__=="__main__":asyncio.run(host_child() if sys.argv[1:]==["--host-child"] else main())
