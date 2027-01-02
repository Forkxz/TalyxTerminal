"""Actual original Host, SDK and authenticated windows; coordinated native retirement."""
import asyncio,ctypes,os,signal
from live_calls import fixture,actual,authenticated,ownership,identity,gone,hold,reply,until,send,recv,no_frame
from live_streams import EXTRA as STREAM_EXTRA,repeated,end,ack
from live_events import event_sub,event_item
from tests.platform.harness import write_contract
from kernel.native_retirement import Output
from kernel.native_registry import RegistryUnavailable

def setup_fixture(unified=False,promotion=False,owned=False):
    f,base=fixture(True,registry=True,coordinated=True,unified=unified,promotion=promotion,owned=owned)
    entry=base/"entry.py";entry.write_text(entry.read_text()+STREAM_EXTRA);write_contract(f.official/"echo")
    return f,base

async def reentrant(unified=False,promotion=False,owned=False):
    f,base=setup_fixture(unified=unified,promotion=promotion,owned=owned)
    try:
        async with actual(f,True) as p:
            r=p.host.router;tx=r.native_retirement;reg=r.native_registry
            async with await authenticated(p) as a,await authenticated(p) as b:
                wa,_=await recv(a);wb,_=await recv(b)
                ea=p.host.sessions[wa["session"]];eb=p.host.sessions[wb["session"]]
                old=p.process("echo");ep=old.endpoint;key=reg.key(ep)
                await event_sub(a,"ev-a","event");await event_sub(b,"ev-b","event")
                await repeated(a,"stream-a","stream",51,"a",base)
                await repeated(b,"stream-b","stream",52,"b",base)
                await hold(a,"call-a",53);await hold(b,"call-b",54)
                await until(lambda:(base/"begin-53").exists() and (base/"begin-54").exists())
                calls=[(h,c) for h,c in r.calls.items() if c.origin_id in ("call-a","call-b")]
                streams=[(h,s) for h,s in r.subscriptions.items() if s.capability=="echo.native_ticks"]
                assert len(calls)==len(streams)==2
                order=[];observed=[]
                for h,c in calls:
                    prev=c.on_end
                    def terminal(body,error,h=h,c=c,prev=prev):
                        order.append(c.origin_id)
                        observed.append((not reg.known(ep),all(k not in r.calls for k,_ in calls),
                                         all(k not in r.subscriptions for k,_ in streams),tx.commits))
                        # Synchronous actual terminal reentrancy into original router.
                        # Old socket generation must not send/reply/unsub/event.
                        try:r.receive(ep,{"t":"call","id":"stale","cap":"echo.native_hold"},b'{"n":999}')
                        except RegistryUnavailable:pass
                        else:raise AssertionError("old generation sent")
                        r.answer(ep,{"t":"result","id":h},b'{"n":999}')
                        r.receive(ep,{"t":"unsub","sub":"stream"},b"")
                        r.receive(ep,{"t":"event","cap":"echo.pinged"},b'{"n":999}')
                        r.receive(ea,{"t":"unsub","sub":"stream"},b"")
                        # Nested original peer endpoint-close callback; actual
                        # authenticated socket subsequently closes on wire.
                        if c.origin is ea:r.endpoint_closed(eb)
                        if prev:prev(body,error)
                    c.on_end=terminal
                n=tx.commits;owned=[identity(x) for x in ownership(p,"echo",True)]
                old_process=old.process;os.kill(ep.pid,signal.SIGKILL)
                await reply(a,"call-a","provider_restarted","unknown")
                await end(a,"stream","provider_restarted")
                await reply(b,"call-b","provider_restarted","unknown")
                await end(b,"stream","provider_restarted")
                await until(lambda:p.process("echo").process is not old_process and p.process("echo").state=="ready",15);await gone(owned)
                assert order==["call-a","call-b"] and all(x[:3]==(True,True,True) and x[3]>=n+1 for x in observed),observed
                assert not reg.known(eb) and reg.known(ea) and not (base/"begin-999").exists()
                assert len([s for s in r.subscriptions.values() if s.event and s.capability=="echo.pinged"])==1
                await no_frame(a);await no_frame(b)
                await b.close()
                await p.call("echo.native_emit",{"n":55});await event_item(a,"event",55)
                assert tx.commits>=n+2 and not tx.ambiguous
                print("PASS actual coordinated four native domains detached before first original terminal callback; reentrant stale send/reply/unsub/event, live peer unsubscribe/close no orphan/duplicate; two call-before-stream sequences and true fresh SDK preserved surviving event",flush=True)
                # Stopped-provider waiting rows removed before terminal delivery,
                # and reentrant same-slot admission fenced.
                late=await p.host.start_module(p.host.catalog.get("late"))
                await until(lambda:late.endpoint is not None and late.state=="starting")
                results=[]
                def queued_end(body,error):
                    results.append(error["code"])
                    assert all(x.item.module!="late" for x in r.native_waiting.records.values())
                    r.call(ea,{"t":"call","id":"reentrant","cap":"late.ping"},b"{}")
                r.call(ea,{"t":"call","id":"queued","cap":"late.ping"},b"{}",on_end=queued_end)
                await until(lambda:any(x.item.origin_id=="queued" for x in r.native_waiting.records.values()))
                await p.host.stop_module("late","reload")
                await reply(a,"queued","unavailable");await reply(a,"reentrant","unavailable","not_started")
                assert results==["unavailable"] and not (f.official/"late/backend/began").exists()
                assert not reg.closing_slots and not r.native_waiting.records
                print("PASS actual original stopped-module queued callback sees exact queue already removed, reentrant same-slot call refused not_started, no SDK effect and slot fence released",flush=True)
    finally:f.close()

async def failure(postcommit,unified=False,promotion=False,owned=False):
    f,base=setup_fixture(unified=unified,promotion=promotion,owned=owned)
    try:
        async with actual(f,True) as p:
            r=p.host.router;tx=r.native_retirement;reg=r.native_registry
            async with await authenticated(p) as a:
                await recv(a)
                ep=p.process("echo").endpoint;key=reg.key(ep);old=p.process("echo").process
                await event_sub(a,"evt","event")
                await repeated(a,"stream","active",61,"cursor",base)
                await hold(a,"call",62);await until(lambda:(base/"begin-62").exists())
                calls=[x for x in r.native_calls.records.values() if x.call.origin_id=="call"]
                assert len(calls)==1
                terminal=[]
                calls[0].call.on_end=lambda body,error:terminal.append(error["code"])
                if postcommit:
                    late=await p.host.start_module(p.host.catalog.get("late"))
                    await until(lambda:late.endpoint is not None and late.state=="starting")
                    await send(a,{"t":"call","id":"waiting","cap":"late.ping"})
                    await until(lambda:any(x.item.origin_id=="waiting" for x in r.native_waiting.records.values()))
                    real=getattr(tx.lib,tx.commit_name)
                    observed=[]
                    def corrupt(*args):
                        k,slot,mask=args[-3:]
                        actual_result=real(*args)
                        if k==key:observed.append(actual_result);return -9
                        return actual_result
                    setattr(tx.lib,tx.commit_name,corrupt)
                else:
                    real=getattr(tx.lib,tx.prepare_name)
                    observed=[];commit_real=getattr(tx.lib,tx.commit_name)
                    def corrupt(*args):
                        k,slot,mask=args[1:4];out=args[-1]
                        plan=real(*args)
                        if k==key and plan:
                            dest=ctypes.cast(out,ctypes.POINTER(Output)).contents
                            assert dest.counts[2]>0
                            dest.calls[0]^=2
                        return plan
                    def commit(*args):
                        k,slot,mask=args[-3:]
                        if k==key:observed.append(mask)
                        return commit_real(*args)
                    setattr(tx.lib,tx.prepare_name,corrupt);setattr(tx.lib,tx.commit_name,commit)
                try:
                    os.kill(ep.pid,signal.SIGKILL)
                    if postcommit:await reply(a,"waiting","unavailable","not_started")
                    await reply(a,"call","unavailable","unknown")
                    if postcommit:
                        await end(a,"event","unavailable")
                        await end(a,"active","unavailable")
                    else:await end(a,"active","provider_restarted")
                    await until(lambda:p.process("echo").process is not old and p.process("echo").state=="ready",15)
                finally:
                    if postcommit:setattr(tx.lib,tx.commit_name,real)
                    else:setattr(tx.lib,tx.prepare_name,real);setattr(tx.lib,tx.commit_name,commit_real)
                assert terminal==["unavailable"] and not reg.known(ep) and not (base/"done-62").exists()
                await no_frame(a)
                if postcommit:
                    assert observed==[15] and tx.ambiguous==1
                    assert all(x.poisoned for x in (r.native_waiting,r.native_calls,r.native_streams,r.native_events))
                    assert not r.calls and not r.subscriptions and not r.native_waiting.records
                    assert not (f.official/"late/backend/began").exists()
                    print("PASS actual native commit performed once then malformed ACK: participating domains quarantined, exact admitted call/stream/event unknown and queued not_started terminals once, no fallback/replay",flush=True)
                else:
                    assert observed==[13] and tx.preflight_faults==1 and not tx.ambiguous
                    assert r.native_calls.poisoned and not any(x.poisoned for x in (r.native_waiting,r.native_streams,r.native_events))
                    assert any(s.event and s.origin_id=="event" for s in r.subscriptions.values())
                    await repeated(a,"fresh","fresh",63,"fresh",base)
                    await send(a,{"t":"unsub","sub":"fresh"});await until(lambda:(base/"cancel-63").exists())
                    print("PASS actual preflight corrupted call selection excluded exactly call domain (commit mask 13), healthy stream/event/waiting survive, fresh real SDK stream/cancel works; call terminal unknown once, no fallback",flush=True)
    finally:f.close()

async def main():
    assert ctypes.CDLL(None).prctl(36,1,0,0,0)==0
    await reentrant();await failure(False);await failure(True)
    from live_registry import integrated,readiness_fault
    from live_calls import actual_cases as calls
    from live_streams import actual_cases as streams
    from live_events import actual_cases as events
    await integrated(True);await readiness_fault(True)
    await calls(True,registry=True,coordinated=True)
    await streams(True,registry=True,coordinated=True)
    await events(True,registry=True,coordinated=True)
if __name__=="__main__":asyncio.run(main())
