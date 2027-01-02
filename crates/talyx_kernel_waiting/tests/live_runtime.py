"""Genuine original Host/SDK and authenticated bridge with one Rust runtime."""
import asyncio,ctypes,time
from live_calls import fixture,actual,authenticated,hold,reply,recv,until
from live_retirement import reentrant,failure
from live_registry import integrated,readiness_fault
from websockets.exceptions import ConnectionClosed
from kernel.native_registry import _LIFETIME
from kernel.native_runtime import RuntimeUnavailable
from live_streams import EXTRA as STREAM_EXTRA,repeated,end
from live_events import event_sub
from tests.platform.harness import write_contract
import os,signal

async def owner():
    f,base=fixture(True,registry=True,coordinated=True,unified=True)
    try:
        async with actual(f,True) as p:
            r=p.host.router;runtime=f._runtime
            assert runtime.handle and len(runtime.claims)==5
            ledgers=(r.native_waiting,r.native_calls,r.native_streams,r.native_events,r.native_registry)
            assert all(x.runtime is runtime and x.handle==runtime.handle for x in ledgers)
            assert r.native_retirement.runtime is runtime
            try:runtime.close()
            except RuntimeUnavailable:pass
            else:raise AssertionError('freed a runtime with live borrows')
            assert len({x.apply_name for x in ledgers})==5 and all(x.apply_name.startswith("talyx_runtime_") for x in ledgers)
            reg=r.native_registry
            handles=[p.process(m).endpoint.framing for m in ("echo","consumer")]
            assert all(h.registry_key==reg.key(p.process(m).endpoint) for m,h in zip(("echo","consumer"),handles))
            assert (await p.call("consumer.echo_twice"))=={"text":"hi"}
            assert reg.inventory()==runtime.inventory()
            print("PASS actual one owning Rust runtime borrowed by five typed adapters and same authenticated native socket generation; real two-hop SDK; independent inventory",reg.inventory(),flush=True)
        assert runtime.handle is None and not runtime.claims and all(x.handle is None for x in ledgers)
        assert all(h.handle is None and not h.read_registered and not h.write_registered for h in handles)
        print("PASS actual original Host.close drops native socket/selector, all five borrowed adapters then exact single owning runtime",flush=True)
    finally:f.close()

async def free_fault():
    f,base=fixture(True,registry=True,coordinated=True,unified=True)
    entry=base/"entry.py";entry.write_text(entry.read_text()+STREAM_EXTRA);write_contract(f.official/"echo")
    try:
        async with actual(f,True) as p:
            r=p.host.router;runtime=f._runtime;tx=r.native_retirement;reg=r.native_registry
            async with await authenticated(p) as ws:
                await recv(ws)
                await event_sub(ws,"event","event")
                await repeated(ws,"stream","stream",601,"cur",base)
                await hold(ws,"held",602);await until(lambda:(base/"begin-602").exists())
                ep=p.process("echo").endpoint;key=reg.key(ep);old=p.process("echo").process
                real_prepare=tx.lib.talyx_runtime_retire_prepare
                real_free=tx.lib.talyx_runtime_retire_free;target=[];refused=[]
                def prepare(h,k,slot,mask,out):
                    number=real_prepare(h,k,slot,mask,out)
                    if k==key:target.append(number)
                    return number
                def free(h,number):
                    if target and number==target[0]:
                        refused.append(number);raise RuntimeError("fixture release failure")
                    return real_free(h,number)
                tx.lib.talyx_runtime_retire_prepare=prepare
                tx.lib.talyx_runtime_retire_free=free
                try:
                    os.kill(ep.pid,signal.SIGKILL)
                    await reply(ws,"held","unavailable","unknown")
                    await end(ws,"event","unavailable");await end(ws,"stream","unavailable")
                    await until(lambda:p.process("echo").process is not old and p.process("echo").state=="ready",15)
                    assert target==refused and len(target)==1
                    assert all(q.poisoned for q in (r.native_waiting,r.native_calls,r.native_streams,r.native_events))
                    assert not r.calls and not r.subscriptions
                finally:
                    tx.lib.talyx_runtime_retire_prepare=real_prepare
                    tx.lib.talyx_runtime_retire_free=real_free
            assert runtime.handle
        assert runtime.handle is None and not runtime.claims
        print("PASS actual typed native plan release exception after commit: all participating mirrors quarantine once, no retry; outstanding internally owned plan dropped at original Host teardown",flush=True)
    finally:f.close()

async def pressure(*,observe=None,setup_extra=None,owned=False):
    f,base=fixture(True,registry=True,coordinated=True,unified=True,promotion=owned,owned=owned,direct=owned,triple=owned,recorded=owned,recorded_waiting=owned,module_read=owned)
    if setup_extra is not None:setup_extra(f,base)
    start=time.monotonic();churn=0
    try:
        async with actual(f,True) as p:
            r=p.host.router;reg=r.native_registry;runtime=f._runtime
            handles=[p.process(m).endpoint.framing for m in ("echo","consumer")]
            async with await authenticated(p) as keep:
                welcome,_=await recv(keep)
                initial=reg.inventory();assert initial[0]<_LIFETIME
                await hold(keep,"held",501);await until(lambda:(base/"begin-501").exists())
                admitted=next(row for row in r.native_calls.records.values() if row.call.origin_id=="held")
                terminal=[];admitted.call.on_end=lambda body,error:terminal.append((body,error))
                baseline=len(reg.live)
                if observe is not None:await observe(p,keep,0,"fixed-live")
                async def one():
                    async with await authenticated(p) as ws:
                        head,_=await recv(ws)
                        assert head["t"]=="welcome"
                while reg.high<_LIFETIME-1:
                    n=min(64,_LIFETIME-1-reg.high)
                    previous=reg.high
                    await asyncio.gather(*(one() for _ in range(n)))
                    await until(lambda:len(reg.live)==baseline,5)
                    assert reg.high==previous+n
                    assert reg.inventory()==runtime.inventory()
                    assert r.native_calls.records.get(admitted.host_id) is admitted
                    churn+=n
                    if churn%4096==0:
                        print("PROGRESS actual authorized bridge churn",churn,"native inventory",reg.inventory(),"elapsed",round(time.monotonic()-start,1),flush=True)
                        if observe is not None:await observe(p,keep,churn,"fixed-live")
                assert reg.high==65535
                if observe is not None:await observe(p,keep,churn,"near-cap")
                async with await authenticated(p) as last:
                    head,_=await recv(last);assert head["t"]=="welcome"
                    last_ep=p.host.sessions[head["session"]]
                    assert reg.key(last_ep)==_LIFETIME and reg.inventory()[0]==_LIFETIME
                    try:
                        async with await authenticated(p) as denied:
                            await recv(denied)
                    except ConnectionClosed as exc:assert exc.rcvd is not None and exc.rcvd.code==1013,exc
                    else:raise AssertionError("lifetime cap was bypassed")
                    assert not reg.poisoned and reg.inventory()[0]==_LIFETIME
                    (base/"release-501").touch();assert await reply(keep,"held")=={"n":501}
                    assert len(terminal)==1 and terminal[0][1] is None and admitted.host_id not in r.calls
                    print("PASS actual genuine authorized loopback bridge churn",churn,"last key",_LIFETIME,"next clean close 1013; prior admitted real SDK call settles once after exact cap; native inventory",reg.inventory(),"elapsed",round(time.monotonic()-start,2),"s",flush=True)
                await until(lambda:len(reg.live)==baseline)
            await until(lambda:welcome["session"] not in p.host.sessions)
            final=reg.inventory();assert final[0]==_LIFETIME and final[2]==initial[2]-1
        assert runtime.handle is None and not runtime.claims
        assert all(h.handle is None and not h.read_registered and not h.write_registered for h in handles)
        print("PASS actual exhausted Host teardown no owned socket, all runtime borrows released, full native owner dropped",flush=True)
    finally:f.close()
    fresh,_=fixture(True,registry=True,coordinated=True,unified=True)
    try:
        async with actual(fresh,True) as p:
            reg=p.host.router.native_registry
            assert reg.inventory()[0]<20
            async with await authenticated(p) as ws:
                head,_=await recv(ws);assert head["t"]=="welcome"
                assert (await p.call("echo.whoami"))["pid"]==p.process("echo").endpoint.pid
            print("PASS actual fresh original Host has new independent runtime capacity and real authorized SDK call",reg.inventory(),flush=True)
    finally:fresh.close()

async def core():
    await owner();await free_fault()
    await reentrant(True);await failure(False,True);await failure(True,True)
    await integrated(True,True);await readiness_fault(True,True)
    from live_calls import actual_cases as calls
    from live_streams import actual_cases as streams
    from live_events import actual_cases as events
    await calls(True,registry=True,coordinated=True,unified=True)
    await streams(True,registry=True,coordinated=True,unified=True)
    await events(True,registry=True,coordinated=True,unified=True)
async def main():
    assert ctypes.CDLL(None).prctl(36,1,0,0,0)==0
    import sys
    if "--pressure" in sys.argv:await pressure()
    else:await core()
if __name__=="__main__":asyncio.run(main())
