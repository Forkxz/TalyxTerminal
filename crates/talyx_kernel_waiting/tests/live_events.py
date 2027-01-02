"""Actual original Host/window/SDK passive event registry selection."""
import asyncio,ctypes,hashlib,json,os,signal,sys,time
from pathlib import Path
ROOT=Path(__file__).resolve().parents[3]
sys.path.insert(0,str(ROOT/"crates/talyx_worker_supervisor/tests"))
from live_worker import BINARY,SHA,NativeWorkerFixture,setup,actual,authenticated,ownership,identity,gone
from live_streams import EXTRA as STREAM_EXTRA,send,recv,ack,item,end,no_frame,until,repeated
from tests.platform.harness import write_contract
from kernel.native_waiting import load
from kernel.native_events import NativeEvents
LIB=Path(os.environ["TALYX_KERNEL_WAITING_LIBRARY"]).resolve()
DIGEST=hashlib.sha256(LIB.read_bytes()).hexdigest()
EXTRA="""
module.event("other",dict[str,int],"Another synthetic event")
@module.action(effects=["read"])
async def native_other(input:NativeTickParams,call:Call)->Empty:
    "Publish another synthetic event."
    await CTX.publish("other",{"n":input.n})
    return {}
"""
CONSUMER="""
from talyx_sdk import wire
class SpoofInput(Model):
    n:int
@module.action(effects=["read"])
async def native_spoof(input:SpoofInput,call:Call)->Empty:
    "Test actual foreign module owner stamp on a synthetic event."
    CTX.process.send({"t":"event","cap":"echo.pinged"},wire.encode({"n":input.n}))
    return {}
"""
def fixture(selected,registry=False,coordinated=False,unified=False,promotion=False,owned=False):
    f=NativeWorkerFixture(BINARY,SHA,**(({"waiting_binary":LIB,"waiting_digest":DIGEST,"inflight":True,"streams":True,"events":True} if selected else {}) | ({'native_socket':True,'registry':True,'coordinated':coordinated,'unified':unified,'promotion':promotion,'owned_sockets':owned,'inflight':True,'streams':True,'events':True} if registry else {})))
    setup(f);entry=f.official/"echo/backend/entry.py";entry.write_text(entry.read_text()+STREAM_EXTRA+EXTRA);write_contract(f.official/"echo")
    consumer=f.official/"consumer/backend/entry.py";consumer.write_text(consumer.read_text()+CONSUMER);write_contract(f.official/"consumer")
    return f,entry.parent
async def event_sub(sock,req,client,cap="echo.pinged",error=None):
    await send(sock,{"t":"sub","id":req,"sub":client,"cap":cap});await ack(sock,req,error)
async def event_item(sock,client,n):
    head,body=await recv(sock);assert head=={"t":"item","sub":client} and body=={"n":n},(head,body)
def events(p,cap="echo.pinged"):
    return [(h,s) for h,s in p.host.router.subscriptions.items() if s.event and s.capability==cap]
async def actual_cases(selected,registry=False,coordinated=False,unified=False,promotion=False,owned=False):
    f,base=fixture(selected,registry=registry,coordinated=coordinated,unified=unified,promotion=promotion,owned=owned);mode="native" if selected else "default"
    try:
        async with actual(f,selected) as p:
            q=p.host.router.native_events
            assert (q is not None)==selected
            async with await authenticated(p) as a,await authenticated(p) as b:
                assert (await recv(a))[0]["t"]==(await recv(b))[0]["t"]=="welcome"
                await p.call("echo.native_emit",{"n":0})
                await event_sub(a,"a-ack","same");h1,s1=events(p)[0]
                await event_sub(b,"b-ack","same");h2,s2=next((h,s) for h,s in events(p) if h!=h1)
                await event_sub(a,"other-ack","other","echo.other")
                await no_frame(a);await no_frame(b) # no replay of prior n=0
                order=[]
                for h,s in ((h1,s1),(h2,s2)):
                    old=s.origin.deliver
                    def observe(envelope,body=b"",old=old,h=h):
                        if envelope.get("t")=="item" and envelope.get("sub")=="same":order.append(h)
                        return old(envelope,body)
                    s.origin.deliver=observe
                for n in (1,1,2):
                    expected=list(p.host.router.events["echo.pinged"]);order.clear()
                    await p.call("echo.native_emit",{"n":n})
                    await event_item(a,"same",n);await event_item(b,"same",n)
                    assert order==expected,(order,expected)
                await p.call("echo.native_other",{"n":3});await event_item(a,"other",3);await no_frame(b)
                if selected:
                    await event_sub(a,"dup","same","echo.other","unavailable")
                    assert len(events(p))==2 and len(events(p,"echo.other"))==1 and not q.poisoned
                # Original owner check before any native selection. Window
                # forged identity and real foreign module frame both refused.
                count=q.operations if selected else None
                await send(b,{"t":"event","cap":"echo.pinged","from":{"module":"echo"}},{"n":999})
                await send(b,{"t":"event","cap":"echo.pinged"},{"n":999})
                await p.call("consumer.native_spoof",{"n":999})
                await no_frame(a);await no_frame(b)
                if selected:assert q.operations==count
                print("PASS actual",mode,"original set delivery order, two authenticated same client IDs, separate capability, duplicate valid publications and no prior replay; window spoof/actual foreign module rejected before native",flush=True)
                await send(a,{"t":"unsub","sub":"same"})
                await until(lambda:h1 not in p.host.router.subscriptions)
                await p.call("echo.native_emit",{"n":4});await event_item(b,"same",4);await no_frame(a)
                await event_sub(a,"fresh","same");h3,s3=next((h,s) for h,s in events(p) if h!=h2)
                assert h3!=h1;await no_frame(a)
                # True source worker restart preserves passive subscriptions
                # (no provider session associated with original event).
                old=p.process("echo").process;ids=ownership(p,"echo",selected);owned=[identity(x) for x in ids if x]
                os.kill(ids[1],signal.SIGKILL)
                await until(lambda:p.process("echo").process is not old and p.process("echo").state=="ready",15);await gone(owned)
                assert p.host.router.subscriptions[h2] is s2 and p.host.router.subscriptions[h3] is s3
                await no_frame(a);await no_frame(b)
                await p.call("echo.native_emit",{"n":5});await event_item(a,"same",5);await event_item(b,"same",5)
                await a.close();await until(lambda:h3 not in p.host.router.subscriptions and not events(p,"echo.other"))
                assert p.host.router.subscriptions[h2] is s2
                await p.call("echo.native_emit",{"n":6});await event_item(b,"same",6)
                print("PASS actual",mode,"unsubscribe exact origin, fresh ID no replay, genuine SDK owner SIGKILL/restart preserves window event memberships, disconnected origin removed while peer survives",flush=True)
                if selected:
                    # Original prefix shutdown policy: exact native drop
                    # also removes selected event index (no stale KeyError).
                    await event_sub(b,"prefix","prefix","echo.other")
                    from talyx_sdk.errors import ContractError
                    err=ContractError("unavailable","fixture prefix close")
                    p.host.router.end_streams("echo.other",err)
                    head,_=await recv(b);assert head["t"]=="end" and head["sub"]=="prefix" and head["err"]==err.to_dict()
                    assert not events(p,"echo.other") and "echo.other" not in p.host.router.events
                    await p.call("echo.native_other",{"n":7});await no_frame(b)
                    # All four native ledgers enabled. Corrupt event
                    # membership only; actual active stream/call must survive.
                    async with await authenticated(p) as c:
                        assert (await recv(c))[0]["t"]=="welcome"
                        await event_sub(c,"c-ack","event-c")
                        await repeated(c,"stream-ack","stream",40,"stream-cursor",base)
                        actual_stream=next(s for s in p.host.router.subscriptions.values() if not s.event and s.origin_id=="stream")
                        stream_host_id=next(h for h,s in p.host.router.subscriptions.items() if s is actual_stream)
                        old_invoke=q._invoke
                        def corrupt(op,**kw):
                            result=old_invoke(op,**kw)
                            return [2**63-1] if op==2 and result else result
                        q._invoke=corrupt
                        await p.call("echo.native_emit",{"n":8})
                        await end(b,"same","unavailable");await end(c,"event-c","unavailable")
                        assert q.poisoned and not q.records and not p.host.router.events and all(not s.event for s in p.host.router.subscriptions.values())
                        assert p.host.router.subscriptions[stream_host_id] is actual_stream
                        assert not p.host.router.native_streams.poisoned and not p.host.router.native_calls.poisoned
                        await no_frame(b);await no_frame(c)
                        await event_sub(c,"refused","new-event","echo.other","unavailable")
                        (base/"next-40").touch();await item(c,"stream",40,2,"next")
                        assert await p.call("consumer.echo_twice")=={"text":"hi"}
                        await send(c,{"t":"unsub","sub":"stream"});await until(lambda:(base/"cancel-40").exists())
                        assert stream_host_id not in p.host.router.subscriptions
                        print("PASS actual native prefix retirement clears exact index; forged native publication ticket fails only events once unknown, no body delivered or replay; active real SDK stream/cursor and two-hop call remain valid, fresh event refused",flush=True)
                else:await send(b,{"t":"unsub","sub":"same"})
        if selected:assert q.handle is None and not q.records
    finally:f.close()
async def local_contract():
    from kernel.router import Router,Route
    from tests.unit.test_router_waiting import Box
    from talyx_sdk.errors import ContractError
    w=load(LIB.read_bytes(),DIGEST);q=NativeEvents(w.lib)
    r=Router(lambda *args:Route(None,None,event=True),lambda *args:None,native_waiting=w,native_events=q)
    a,b=Box("a"),Box("b")
    for endpoint in (a,b):r.subscribe(endpoint,{"sub":"s","id":"ack","cap":"echo.event"},b"opaque")
    active=list(r.events["echo.event"]);first=r.subscriptions[active[0]];second=r.subscriptions[active[1]]
    old=first.origin.deliver
    def reentrant(envelope,body=b""):
        old(envelope,body)
        if envelope["t"]=="item":r.receive(second.origin,{"t":"unsub","sub":"s"},b"")
    first.origin.deliver=reentrant
    try:r.publish({"module":"wrong"},"echo.event",b"not forwarded")
    except ContractError:pass
    else:raise AssertionError("wrong owner accepted")
    r.publish({"module":"echo"},"echo.event",b"opaque")
    assert [x["t"] for x in first.origin.frames]==["result","item"] and [x["t"] for x in second.origin.frames]==["result"]
    assert active[1] not in r.subscriptions and not q.poisoned
    q.close();w.close()
    print("PASS native reentrant unsubscribe during original set order skips retired event, wrong owner refused, opaque data not retained",flush=True)
async def additional_faults():
    for case in ("mirror","admission"):
        f,base=fixture(True)
        try:
            async with actual(f,True) as p:
                q=p.host.router.native_events
                async with await authenticated(p) as a,await authenticated(p) as b:
                    assert (await recv(a))[0]["t"]==(await recv(b))[0]["t"]=="welcome"
                    await event_sub(a,"x","x");await event_sub(b,"y","y","echo.other")
                    await repeated(b,"stream-ack","stream",50,"still-current",base)
                    if case=="mirror":
                        wrong=events(p,"echo.other")[0][0]
                        q.index["echo.pinged"].add(wrong) # exact original delivery mirror fault
                        count=q.operations
                        await p.call("echo.native_emit",{"n":90})
                        assert q.operations==count # reject independently before native publication
                    else:
                        original=q._invoke
                        def corrupt(op,**kw):
                            result=original(op,**kw)
                            return [2**63-1] if op==1 and result==[] else result
                        q._invoke=corrupt
                        # Existing b event terminal is sent before new admission rejects.
                        await send(b,{"t":"sub","id":"new","sub":"new","cap":"echo.pinged"})
                    await end(a,"x","unavailable");await end(b,"y","unavailable")
                    if case=="admission":await ack(b,"new","unavailable")
                    assert q.poisoned and not q.records and not p.host.router.events
                    assert not p.host.router.native_streams.poisoned and not p.host.router.native_calls.poisoned
                    await no_frame(a);await no_frame(b)
                    (base/"next-50").touch();await item(b,"stream",50,2,"next")
                    await send(b,{"t":"unsub","sub":"stream"});await until(lambda:(base/"cancel-50").exists())
                    assert await p.call("consumer.echo_twice")=={"text":"hi"}
                    print("PASS actual native",case,"corruption event-only terminal unknown once; new admission if any not_started, no wrong body, actual active stream/call unaffected",flush=True)
        finally:f.close()
async def main():
    assert ctypes.CDLL(None).prctl(36,1,0,0,0)==0
    await local_contract();await actual_cases(False);await actual_cases(True);await additional_faults()
if __name__=="__main__":asyncio.run(main())
