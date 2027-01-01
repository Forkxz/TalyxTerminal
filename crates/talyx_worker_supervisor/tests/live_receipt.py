"""Actual original Host/SDK native launch receipt and cancellation barrier.
Only original fixture workers and exact owned OS identities.
"""
from __future__ import annotations
import asyncio
import ctypes
import os
from pathlib import Path
import signal
import subprocess
import sys
import time
from unittest.mock import patch

import host.native_worker_fixture as nf
from live_worker import (BINARY,SHA,actual,setup,authenticated,ownership,identity,
                         gone,direct_children,proc_stat,NativeWorkerFixture)
from tests.platform.harness import prepare
from tests.platform.test_window import Window

async def pending(p,mid="late",previous=None):
    deadline=time.monotonic()+4
    while time.monotonic()<deadline:
        proc=p.host.supervisor.processes.get(mid)
        gate=proc.native_launch if proc else None
        if gate is not None and gate is not previous and gate.hello_seen.is_set():
            assert not gate.committed and not gate.admission.is_set()
            assert proc.endpoint is None and not proc.ready_event.is_set()
            assert mid not in p.host.router.ready and proc.state=="starting"
            return proc,gate
        await asyncio.sleep(.01)
    raise AssertionError("No true authenticated early SDK hello")

def owned_pending(gate,wrapper=None):
    wrapper=wrapper or gate.process.pid
    worker=gate.hello_pid
    children=direct_children(wrapper)
    assert len(children)==2 and worker in children
    guard=next(x for x in children if x!=worker)
    assert all(os.getpgid(pid)==wrapper and os.getsid(pid)==wrapper for pid in (wrapper,worker,guard))
    return [identity(pid) for pid in (wrapper,worker,guard)]

async def unavailable(task):
    try:await asyncio.wait_for(task,4)
    except RuntimeError as exc:assert str(exc)=="unavailable",str(exc)
    else:raise AssertionError("Provisional caller was dispatched")

async def queued(p,w,cap="late.ping"):
    task=asyncio.create_task(w.call(cap,{}))
    mid=cap.split(".")[0]
    end=time.monotonic()+2
    while time.monotonic()<end and not any(x.module==mid for x in p.host.router.waiting):
        assert not task.done();await asyncio.sleep(.01)
    assert not task.done() and any(x.module==mid for x in p.host.router.waiting)
    return task

async def stop_late(p):
    if "late" in p.host.supervisor.processes:
        await p.host.stop_module("late","reload")

async def gate_delayed(p,w,raws):
    real=nf._receive_receipt
    release=asyncio.Event()
    async def delayed(fd):
        raw=await real(fd);raws.append(raw)
        await release.wait();return raw
    with patch.object(nf,"_receive_receipt",side_effect=delayed):
        launch=asyncio.create_task(p.host.start_module(p.host.catalog.get("late")))
        proc,gate=await pending(p)
        assert len(raws)==1
        owned=owned_pending(gate)
        call=await queued(p,w)
        # This actual original SDK has already presented the one-time
        # authenticated hello; no native receipt admitted yet.
        assert proc.token not in p.host.supervisor.tokens and not call.done()
        release.set()
        assert await launch is proc
        await p.ready("late")
        assert (await call)["readyAt"]
        assert gate.committed and gate.receipt.worker==proc.endpoint.pid
        ownership(p,"late",True)
    print("PASS actual native delayed receipt acceptance + true early authenticated SDK hello/queued call withheld until exact current commit",flush=True)
    # Keep real old receipt bytes for a later replay test, never log.
    await stop_late(p);await gone(owned)

async def cancelled_spawn(p,w):
    real=nf.spawn
    release=asyncio.Event();pair=[]
    async def paused(*args,**kw):
        result=await real(*args,**kw)
        pair.append(result);await release.wait();return result
    with patch.object(nf,"spawn",side_effect=paused):
        launch=asyncio.create_task(p.host.start_module(p.host.catalog.get("late")))
        proc,gate=await pending(p)
        assert len(pair)==1 and gate.process is None
        owned=owned_pending(gate,pair[0][0].pid)
        call=await queued(p,w)
        launch.cancel()
        await asyncio.wait_for(gate.revoked.wait(),2)
        assert not launch.done() and proc.endpoint is None and proc.token is None
        release.set()
        try:await asyncio.wait_for(launch,6)
        except asyncio.CancelledError:pass
        else:raise AssertionError("Cancelled original launch succeeded")
        await unavailable(call);await gone(owned)
        assert proc.state=="stopped" and not proc.wanted and proc.endpoint is None
        assert gate.cleanup_task.done() and not gate.committed
        if gate.restart_actor is not None:
            assert gate.actor_registered and gate.actor_retire_task.done()
    print("PASS actual caller cancellation after OS spawn before Job delivery: original token revoked, caller not returned until exact cleanup; no provisional dispatch",flush=True)
    await stop_late(p)

async def cancelled_stop(p,w):
    real=nf.spawn;release=asyncio.Event();pair=[]
    async def paused(*args,**kw):
        result=await real(*args,**kw)
        pair.append(result);await release.wait();return result
    with patch.object(nf,"spawn",side_effect=paused):
        launch=asyncio.create_task(p.host.start_module(p.host.catalog.get("late")))
        proc,gate=await pending(p)
        owned=owned_pending(gate,pair[0][0].pid)
        call=await queued(p,w)
        stop=asyncio.create_task(p.host.stop_module("late","reload"))
        await asyncio.wait_for(gate.revoked.wait(),2)
        stop.cancel()
        await asyncio.sleep(.05)
        assert not stop.done() and proc.endpoint is None and proc.token is None
        release.set()
        try:await asyncio.wait_for(stop,6)
        except asyncio.CancelledError:pass
        else:raise AssertionError("Cancelled pending stop unexpectedly completed")
        await launch;await unavailable(call);await gone(owned)
        assert proc.state=="stopped" and not proc.wanted and gate.cleanup_task.done() and not gate.committed
    print("PASS actual original pending stop cancellation waits same provisional group cleanup before returning cancellation, exact stopped state",flush=True)

async def superseded(p,w,stop_only):
    real=nf._receive_receipt;release=asyncio.Event();first=[]
    async def delayed(fd):
        raw=await real(fd)
        if not first:
            first.append(raw);await release.wait()
        return raw
    with patch.object(nf,"_receive_receipt",side_effect=delayed):
        launch=asyncio.create_task(p.host.start_module(p.host.catalog.get("late")))
        proc,gate=await pending(p)
        owned=owned_pending(gate)
        call=await queued(p,w)
        if stop_only:
            await p.host.stop_module("late","reload")
        else:
            await w.call("platform.modules.reload",{"id":"late"})
            await p.ready("late")
            fresh=p.process("late")
            assert fresh is not proc and fresh.native_launch is not gate and fresh.native_launch.committed
            assert (await w.call("late.ping",{}))["readyAt"]
        release.set();await launch
        await unavailable(call);await gone(owned)
        assert gate.revoked.is_set() and not gate.committed and proc.endpoint is None and proc.token is None
        assert not gate.admits(proc,gate.hello_pid)
    print("PASS actual original", "stop" if stop_only else "reload", "before receipt commit: old generation/token/group retired, waiting call unavailable, no stale admission",flush=True)
    await stop_late(p)

async def malformed(p,w,raws,sentinel):
    real=nf._receive_receipt
    # Mutations applied only to real receipt bytes at private receiver
    # boundary; actual real SDK/process identities are independently observed.
    def changed(raw,case):
        if case=="truncated":return raw[:-1]
        if case=="trailing":return raw+b"!"
        if case=="stale":return raws[0]
        v=bytearray(raw)
        if case=="nonce":v[8]^=1
        elif case=="foreign":v[32:36]=sentinel.pid.to_bytes(4,"big")
        elif case=="start":v[63]^=1
        elif case=="reserved":v[5]=1
        return bytes(v)
    for case in ("truncated","trailing","stale","nonce","foreign","start","reserved"):
        release=asyncio.Event()
        async def corrupt(fd):
            raw=await real(fd);await release.wait()
            return changed(raw,case)
        with patch.object(nf,"_receive_receipt",side_effect=corrupt):
            launch=asyncio.create_task(p.host.start_module(p.host.catalog.get("late")))
            proc,gate=await pending(p);owned=owned_pending(gate);call=await queued(p,w)
            release.set();await launch
            await unavailable(call);await gone(owned)
            assert proc.state=="failed" and not proc.wanted and proc.endpoint is None and proc.token is None
            assert not gate.committed and gate.revoked.is_set() and gate.cleanup_task.done()
            await asyncio.sleep(.45) # original first retry delay is 0.4 s
            assert p.process("late") is proc and proc.native_launch is gate and sentinel.poll() is None
        print("PASS real owned launch corrupted",case,"receipt refused, no endpoint/retry, exact group gone",flush=True)
        await stop_late(p)

async def interrupted(p,w,sentinel):
    real=nf._receive_receipt
    for role in ("wrapper","guardian"):
        release=asyncio.Event()
        async def delayed(fd):
            raw=await real(fd);await release.wait();return raw
        with patch.object(nf,"_receive_receipt",side_effect=delayed):
            launch=asyncio.create_task(p.host.start_module(p.host.catalog.get("late")))
            proc,gate=await pending(p);owned=owned_pending(gate);call=await queued(p,w)
            # Actual process death before Host accepts its genuine receipt.
            os.kill(owned[0 if role=="wrapper" else 2][0],signal.SIGKILL)
            until=time.monotonic()+2
            while time.monotonic()<until:
                state=proc_stat(owned[0 if role=="wrapper" else 2][0])
                if state is None or state[0]=="Z":break
                await asyncio.sleep(.01)
            release.set();await launch
            await unavailable(call);await gone(owned)
            assert proc.state=="failed" and not proc.wanted and not gate.committed and proc.endpoint is None
            assert sentinel.poll() is None
        print("PASS actual",role,"SIGKILL before receipt commit; no provisional endpoint, no retry, exact group gone",flush=True)
        await stop_late(p)

async def wrong_hello(p,w):
    path=p.host.config.official_root/"late/backend/entry.py";original=path.read_text()
    # Actual original SDK process sends hello with its original one-time
    # token. Only the copied test worker's wire envelope PID is corrupted.
    path.write_text(original+'''
import os
if os.environ.get("TALYX_MODULE")=="late":
    from talyx_sdk import wire
    _fixture_frame=wire.frame
    def _wrong_fixture_pid(envelope,body=b""):
        if envelope.get("t")=="hello":
            envelope={**envelope,"pid":os.getppid()}
        return _fixture_frame(envelope,body)
    wire.frame=_wrong_fixture_pid
''')
    try:
        proc=await p.host.start_module(p.host.catalog.get("late"))
        gate=proc.native_launch
        until=time.monotonic()+5
        while time.monotonic()<until and (proc.state!="failed" or proc.endpoint is not None or
                 (proc.job is not None)):
            await asyncio.sleep(.025)
        assert gate.hello_seen.is_set() and gate.hello_pid is not None
        assert gate.receipt is not None and gate.hello_pid==gate.receipt.wrapper
        assert gate.hello_pid!=gate.receipt.worker and proc.state=="failed" and proc.endpoint is None and not proc.wanted
        # Capture exact receipt identities even if already stopped; strict
        # absence uses pid/start, never a foreign/reused process.
        r=gate.receipt;await gone([(r.wrapper,r.starts[1]),(r.worker,r.starts[2]),(r.guardian,r.starts[3])])
        await unavailable(asyncio.create_task(w.call("late.ping",{})))
        print("PASS actual authenticated original SDK hello with wrong claimed PID rejected against independently observed native child receipt",flush=True)
    finally:
        path.write_text(original);await stop_late(p)

async def raw_bounds():
    for size in (0,71,73):
        r,w=os.pipe2(os.O_CLOEXEC|os.O_NONBLOCK)
        try:
            if size:os.write(w,b"x"*size)
            os.close(w);w=None
            try:await nf._receive_receipt(r)
            except nf.NativeWorkerUnavailable:pass
            else:raise AssertionError("Invalid raw receipt length accepted")
        finally:
            if w is not None:os.close(w)
            os.close(r)
    # Actual open nonblocking pipe with no writer response, exact
    # unchanged production five-second receipt deadline.
    r,w=os.pipe2(os.O_CLOEXEC|os.O_NONBLOCK)
    try:
        start=time.monotonic()
        try:await nf._receive_receipt(r)
        except nf.NativeWorkerUnavailable:assert 4.8<=time.monotonic()-start<7.0
        else:raise AssertionError("Receipt deadline failed")
    finally:os.close(w);os.close(r)
    print("PASS actual private pipe zero/truncated/oversize/timeout refusal",flush=True)

async def main():
    assert ctypes.CDLL(None,use_errno=True).prctl(36,1,0,0,0)==0
    await raw_bounds()
    fixture=NativeWorkerFixture(BINARY,SHA);setup(fixture);prepare(fixture.official,("late",))
    sentinel=subprocess.Popen([sys.executable,"-c","import time; time.sleep(120)"],start_new_session=True,stdin=subprocess.DEVNULL,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
    try:
        async with actual(fixture,True) as p:
            async with await authenticated(p) as socket:
                w=Window(socket);await w.start()
                echo=ownership(p,"echo",True);consumer=ownership(p,"consumer",True)
                assert (await w.call("echo.whoami",{}))["pid"]==echo[1]
                raws=[]
                await gate_delayed(p,w,raws)
                await cancelled_spawn(p,w)
                await cancelled_stop(p,w)
                await superseded(p,w,True)
                await superseded(p,w,False)
                await malformed(p,w,raws,sentinel)
                await interrupted(p,w,sentinel)
                await wrong_hello(p,w)
                assert ownership(p,"echo",True)==echo and ownership(p,"consumer",True)==consumer
                assert sentinel.poll() is None
                print("PASS all actual native launch receipt/cancel/stop/reload/fault cases; independent original worker and unrelated process unchanged",flush=True)
    finally:
        fixture.close();sentinel.terminate();sentinel.wait(timeout=5)

if __name__=="__main__":asyncio.run(main())
