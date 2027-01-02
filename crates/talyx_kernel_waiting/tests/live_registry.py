"""Real original Host/SDK/socket + four ledgers share one authenticated generation."""
import asyncio,ctypes,os,signal
from live_calls import fixture,actual,authenticated,ownership,identity,gone,hold,reply,until,send,recv,no_frame
from live_streams import EXTRA as STREAM_EXTRA,repeated,ack,end
from live_events import event_sub,event_item
from tests.platform.harness import write_contract
from kernel.native_registry import RegistryUnavailable,UNKNOWN
from talyx_sdk.errors import ContractError
async def integrated(coordinated=False,unified=False,promotion=False,owned=False):
    f,base=fixture(True,registry=True,coordinated=coordinated,unified=unified,promotion=promotion,owned=owned)
    entry=base/"entry.py";entry.write_text(entry.read_text()+STREAM_EXTRA);write_contract(f.official/"echo")
    try:
        async with actual(f,True) as p:
            r=p.host.router;reg=r.native_registry
            assert reg is f._registry and all(x.registry is reg for x in (r.native_waiting,r.native_calls,r.native_streams,r.native_events))
            old=p.process("echo");ep=old.endpoint;codec=ep.framing
            key=reg.key(ep)
            assert codec.registry_key==key
            if owned:
                assert codec.runtime is f._runtime and f._runtime.sockets[key] is codec
                assert f._runtime.socket_count()==2
                assert codec._counts()[0]>=0
            else:assert key==codec.lib.talyx_socket_generation(codec.handle)
            assert reg.admit(ep,provider=True)==key
            assert reg.key(p.host.internal)!=reg.key(p.host.platform)
            async with await authenticated(p) as a,await authenticated(p) as b:
                wa,_=await recv(a);wb,_=await recv(b)
                ea=p.host.sessions[wa["session"]];eb=p.host.sessions[wb["session"]]
                ka,kb=reg.key(ea),reg.key(eb);assert ka!=kb and ka!=key and kb!=key
                await event_sub(a,"e","same");await event_sub(b,"e","same")
                assert {x.origin for x in r.native_events.records.values() if x.event.capability=="echo.pinged"}=={ka,kb}
                await repeated(a,"s","stream",40,"cur",base)
                sr=next(x for x in r.native_streams.records.values() if x.stream.origin_id=="stream")
                assert (sr.origin,sr.provider)==(ka,key)
                await hold(a,"call",41);await hold(b,"call",42)
                await until(lambda:(base/"begin-41").exists() and (base/"begin-42").exists())
                cr=[x for x in r.native_calls.records.values() if x.call.origin_id=="call"]
                assert {(x.origin,x.provider) for x in cr}=={(ka,key),(kb,key)}
                late=await p.host.start_module(p.host.catalog.get("late"))
                await until(lambda:late.endpoint is not None and late.state=="starting")
                le=late.endpoint;lk=reg.key(le);slot=reg.slot("late")
                assert reg.admit(le)==lk and le.framing.registry_key==lk
                try:reg.admit(le,provider=True)
                except RegistryUnavailable:pass
                else:raise AssertionError("starting module was admitted provider")
                await send(a,{"t":"call","id":"waiting","cap":"late.ping"})
                await until(lambda:any(x.item.origin_id=="waiting" for x in r.native_waiting.records.values()))
                wr=next(x for x in r.native_waiting.records.values() if x.item.origin_id=="waiting")
                assert (wr.origin,wr.provider)==(ka,slot)
                (f.official/"late/backend/admit").touch();await p.ready("late")
                await until(lambda:(f.official/"late/backend/began").exists())
                tr=next(x for x in r.native_calls.records.values() if x.call.origin_id=="waiting")
                assert (tr.origin,tr.provider)==(ka,lk)
                (f.official/"late/backend/answer").touch();assert (await reply(a,"waiting"))["readyAt"]
                await p.host.stop_module("late","reload")
                print("PASS actual single registry key shared by socket/call/stream/event/waiting-origin, stable logical module slot pending->exact ready generation, two authenticated windows distinct",flush=True)
                # Real foreign window result cannot select either admitted call.
                await send(b,{"t":"result","id":cr[0].host_id},{"n":999});await no_frame(a)
                assert all(x.host_id in r.calls for x in cr)
                # Actual SDK worker dies, previous native generation retired
                # before terminal callbacks; peer windows and passive events stay.
                observed=[]
                for x in cr:
                    prev=x.call.on_end
                    def terminal(body,error,prev=prev):
                        observed.append((reg.known(ep),reg.key(ep),error["code"]))
                        if prev:prev(body,error)
                    x.call.on_end=terminal
                old_process=old.process;owned=[identity(x) for x in ownership(p,"echo",True)]
                os.kill(ep.pid,signal.SIGKILL)
                # Stream end and call terminal original order (call then stream).
                await reply(a,"call","provider_restarted","unknown");await end(a,"stream","provider_restarted")
                await reply(b,"call","provider_restarted","unknown")
                await until(lambda:p.process("echo").process is not old_process and p.process("echo").state=="ready",15);await gone(owned)
                fresh=p.process("echo").endpoint;fk=reg.key(fresh)
                assert fk>key and reg.slot("echo")==reg.entries[fresh].slot and reg.key(ep)==key and not reg.known(ep)
                assert codec.handle is None and fresh.framing.registry_key==fk
                assert observed==[(False,key,"provider_restarted"),(False,key,"provider_restarted")]
                assert len([x for x in r.native_events.records.values() if x.event.capability=="echo.pinged"])==2
                # Old object and foreign generation cannot retire/mark ready the new exact owner.
                reg.retire(ep)
                try:reg.ready("echo",ep)
                except RegistryUnavailable:pass
                else:raise AssertionError("old generation ready")
                assert reg.admit(fresh,provider=True)==fk
                r.receive(ep,{"t":"event","cap":"echo.pinged"},b'{"n":999}')
                await no_frame(a);await no_frame(b)
                await p.call("echo.native_emit",{"n":43});await event_item(a,"same",43);await event_item(b,"same",43)
                await a.close();await until(lambda:not reg.known(ea))
                assert all(x.origin!=ka for x in r.native_events.records.values()) and reg.known(eb)
                print("PASS actual SDK SIGKILL/restart retired exact old socket/generation before both original terminal callbacks, stale ready/retire/event refused, passive event peer and fresh current generation correct",flush=True)
                # Inject a wrong native status response for one *new* admission.
                # Registry becomes unavailable, not a domain-specific poison.
                # Existing exact already-admitted call may finish, no new dispatch.
                await hold(b,"before-fault",44);await until(lambda:(base/"begin-44").exists())
                real=getattr(reg.lib,reg.apply_name)
                def corrupt(h,op,a,x):
                    result=real(h,op,a,x)
                    return 1 if h==reg.handle and op==4 and a==kb and result==2 else result
                setattr(reg.lib,reg.apply_name,corrupt)
                try:
                    await hold(b,"after-fault",45)
                    await reply(b,"after-fault","unavailable","not_started")
                finally:setattr(reg.lib,reg.apply_name,real)
                assert reg.poisoned and not (base/"begin-45").exists()
                assert not any(x.poisoned for x in (r.native_waiting,r.native_calls,r.native_streams,r.native_events))
                (base/"release-44").touch();assert await reply(b,"before-fault")=={"n":44}
                await no_frame(b)
                print("PASS actual corrupted shared registry status fails closed new admission before SDK effect, exact prior admitted terminal once, no call/stream/event/waiting domain poisoned",flush=True)
            await until(lambda:not reg.known(eb))
        assert reg.handle is None
    finally:f.close()
async def readiness_fault(coordinated=False,unified=False,promotion=False,owned=False):
    f,base=fixture(True,registry=True,coordinated=coordinated,unified=unified,promotion=promotion,owned=owned)
    try:
        async with actual(f,True) as p:
            r=p.host.router;reg=r.native_registry
            async with await authenticated(p) as a:
                await recv(a)
                late=await p.host.start_module(p.host.catalog.get("late"))
                await until(lambda:late.endpoint is not None and late.state=="starting")
                ep=late.endpoint;conn=ep.framing;key=reg.key(ep)
                owned=[identity(x) for x in ownership(p,"late",True)]
                await send(a,{"t":"call","id":"queued","cap":"late.ping"})
                await until(lambda:any(x.item.origin_id=="queued" for x in r.native_waiting.records.values()))
                original=getattr(reg.lib,reg.apply_name)
                def spoil(h,op,a,b):
                    result=original(h,op,a,b)
                    return -1 if h==reg.handle and op==3 and a==key else result
                setattr(reg.lib,reg.apply_name,spoil)
                try:
                    (f.official/"late/backend/admit").touch()
                    await reply(a,"queued","unavailable")
                    await until(lambda:late.endpoint is None and not late.wanted)
                    await gone(owned)
                finally:setattr(reg.lib,reg.apply_name,original)
                assert reg.poisoned and not reg.known(ep) and conn.handle is None
                assert "late" not in r.ready and not (f.official/"late/backend/began").exists()
                assert all(not ledger.poisoned for ledger in (r.native_waiting,r.native_calls,r.native_streams,r.native_events))
                assert p.process("echo").endpoint is not None and p.process("consumer").endpoint is not None
                print("PASS actual corrupt native ready transition refuses original queued SDK caller, exact selected socket/group retired without dispatch, peer endpoints retained",flush=True)
    finally:f.close()

async def main():
    assert ctypes.CDLL(None).prctl(36,1,0,0,0)==0
    await integrated();await readiness_fault()
    from live_calls import actual_cases as calls
    from live_streams import actual_cases as streams
    from live_events import actual_cases as events
    await calls(True,registry=True)
    await streams(True,registry=True)
    await events(True,registry=True)
if __name__=="__main__":asyncio.run(main())
