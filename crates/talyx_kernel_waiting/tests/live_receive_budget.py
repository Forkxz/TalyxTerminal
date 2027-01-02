"""Actual authorized SDK-to-Host partial frames, exact selected decoder budget."""
from __future__ import annotations
import asyncio,ctypes,json,os,signal,sys
from contextlib import AsyncExitStack
from unittest.mock import patch
from live_calls import actual,authenticated,reply,until,send,recv,no_frame,ownership,identity,gone
from live_resources import multi_fixture,Diagnostic
from live_budget import start_all,tail
from tests.platform.harness import write_contract
from live_streams import ack
M=1024*1024
EXTRA='''
from talyx_sdk import wire
module.event("receive_probe",dict[str,str],"Disposable synthetic receive budget event")
class ReceiveProbe(Model):
    tag:str
    initial:int
    total:int
@module.action(effects=["read"])
async def native_receive_probe(input:ReceiveProbe,call:Call)->Empty:
    """Send one authorized real SDK event frame in two supervised pieces."""
    from pathlib import Path
    body=wire.encode({"tag":input.tag,"text":"R"*input.total})
    raw=wire.frame({"t":"event","cap":module.id+".receive_probe"},body)
    writer=call.process.writer
    # Quiet fixture-owned actual SDK workers, no other stream writers.
    writer.write(raw[:input.initial]);await writer.drain()
    path=Path(__file__).parent
    (path/("prefix-"+input.tag)).touch()
    deadline=asyncio.get_running_loop().time()+20
    async def wait_release():
        while not (path/("release-"+input.tag)).exists():
            if asyncio.get_running_loop().time()>deadline:raise TimeoutError("fixture release")
            await asyncio.sleep(.01)
    try:await wait_release()
    except asyncio.CancelledError:
        # Deliberately defer cancellation until existing frame finishes.
        (path/("cancel-"+input.tag)).touch();await wait_release()
    writer.write(raw[input.initial:]);await writer.drain()
    (path/("sent-"+input.tag)).touch()
    return {}
'''
def fixture(limit,owner,headroom):
    f,bases=multi_fixture(outbound_budget=(48*M,M),receive_budget=(limit,owner,headroom),batched_read_status=True)
    for m in ("late","sample_ext"):
        path=bases[m]/"entry.py";path.write_text(path.read_text()+EXTRA);write_contract(f.official/m)
    return f,bases

def state(p,label):
    rt=p.host.router.native_registry.runtime;s=rt.receive_budget_state();d=Diagnostic(p).snapshot()
    assert s["allocated"]==d["native"]["decoder_capacity"]
    assert sum(v[0] for v in s["owners"].values())==d["native"]["decoder_pending"]
    assert s["allocated"]<=s["charged"]<=s["limit"]
    print("RECEIVE",label,json.dumps({"budget":s,"host_memory":d["host_memory"],
          "python_waiting":{k:v for k,v in d["python"].items() if k.startswith("waiting_")},
          "outbound":d["native"]["allocated"]},sort_keys=True),flush=True)
    return s
async def start_probe(p,w,base,module,tag,initial,total):
    await send(w,{"t":"call","id":tag,"cap":module+".native_receive_probe"},{"tag":tag,"initial":initial,"total":total})
    await until(lambda:(base/("prefix-"+tag)).exists(),8)
    rt=p.host.router.native_registry.runtime;key=p.process(module).endpoint.framing.registry_key
    await until(lambda:rt.receive_budget_state()["owners"][key][0]==initial,8)
    return key
async def event(w,sub,tag,length):
    h,b=await recv(w,10)
    assert h["t"]=="item" and h["sub"]==sub and b=={"tag":tag,"text":"R"*length},(h,len(b.get("text","")))
async def verify_old(p,c,old,owned):
    rt=p.host.router.native_registry.runtime
    await until(lambda:c.is_closing(),10)
    assert not c.read_registered and not c.write_registered and c.registry_key not in rt.sockets
    assert rt.lib.talyx_runtime_socket_recv(rt.handle,c.registry_key)==-1
    assert rt.lib.talyx_runtime_socket_free(rt.handle,c.registry_key)==-1
    await until(lambda:p.process("late").process is not old and p.process("late").state=="ready",15)
    await gone(owned)
    fresh=p.process("late").endpoint.framing
    assert fresh.registry_key!=c.registry_key and fresh.handle is not None
    return fresh
async def scenario(aggregate=True):
    f,bases=fixture(12*M if aggregate else 24*M,8*M if aggregate else 5*M,M)
    try:
        async with actual(f,True) as p:
            await start_all(p,bases);rt=p.host.router.native_registry.runtime
            async with AsyncExitStack() as stack:
                a,b,healthy,events=[await stack.enter_async_context(await authenticated(p)) for _ in range(4)]
                for w in (a,b,healthy,events):await recv(w)
                for name in ("late","sample_ext"):
                    await send(events,{"t":"sub","id":name,"sub":name,"cap":name+".receive_probe"});await ack(events,name)
                await tail(healthy,"receive-idle")
                idle=state(p,"idle");assert len(idle["owners"])==4
                late=p.process("late");old=late.process;c=late.endpoint.framing
                owned=[identity(x) for x in ownership(p,"late",True)]
                ka=await start_probe(p,a,bases["late"],"late","late1",3*M+M//2,6*M)
                total=5*M-1024 if not aggregate else 5*M
                kb=await start_probe(p,b,bases["sample_ext"],"sample_ext","sample1",4*M+M//2,total)
                peak=state(p,"two-partial")
                assert peak["owners"][ka][0]==3*M+M//2 and peak["owners"][kb][0]==4*M+M//2
                if aggregate:assert peak["charged"]==peak["limit"],peak
                else:assert peak["charged"]<peak["limit"] and rt.receive_allowance(peak,ka)==5*M
                await no_frame(events);await tail(healthy,"receive-pressure")
                assert rt.receive_budget_state()["owners"][ka]==peak["owners"][ka]
                assert rt.receive_budget_state()["owners"][kb]==peak["owners"][kb]
                (bases["late"]/"release-late1").touch()
                await reply(a,"late1","provider_restarted","unknown")
                assert c.reason=="receive-capacity",c.reason
                fresh=await verify_old(p,c,old,owned)
                retired=state(p,"old-retired")
                assert ka not in retired["owners"] and retired["owners"][kb]==peak["owners"][kb] and fresh.registry_key in retired["owners"]
                await tail(healthy,"receive-after-retire");await no_frame(events)
                (bases["sample_ext"]/"release-sample1").touch()
                await event(events,"sample_ext","sample1",total);assert await reply(b,"sample1")=={}
                await no_frame(events);drained=state(p,"remaining-complete")
                assert drained["owners"][kb][0]==0 and drained["owners"][kb][1]<=M and drained["charged"]==4*M
                assert rt.lib.talyx_runtime_socket_recv(rt.handle,ka)==-1
                assert rt.lib.talyx_runtime_socket_free(rt.handle,ka)==-1
                ka2=await start_probe(p,a,bases["late"],"late","fresh",1024,4096)
                assert ka2==fresh.registry_key
                (bases["late"]/"release-fresh").touch()
                await event(events,"late","fresh",4096);assert await reply(a,"fresh")=={}
                await no_frame(events)
                transient=await stack.enter_async_context(await authenticated(p));await recv(transient)
                await start_probe(p,transient,bases["late"],"late","cancel",2*M,3*M)
                await transient.close()
                await until(lambda:(bases["late"]/"cancel-cancel").exists(),8)
                (bases["late"]/"release-cancel").touch()
                await event(events,"late","cancel",3*M);await no_frame(events);state(p,"cancel-completed")
                ka3=await start_probe(p,a,bases["late"],"late","kill",2*M,3*M)
                lc=p.process("late");dead=lc.process;conn=lc.endpoint.framing
                own=[identity(x) for x in ownership(p,"late",True)]
                os.kill(lc.endpoint.pid,signal.SIGKILL)
                await reply(a,"kill","provider_restarted","unknown")
                newer=await verify_old(p,conn,dead,own)
                assert ka3!=newer.registry_key and conn.reason in ("truncated","socket-io","clean-eof")
                await no_frame(events);state(p,"killed-retired");await tail(healthy,"receive-final")
                assert not p.host.router.native_calls.poisoned and not p.host.router.native_streams.poisoned
                current=list(rt.sockets.values())
            assert rt.receive_budget_state()["charged"]==4*M
        assert not rt.sockets and not rt.handle
        assert all(c.is_closing() and not c.read_registered and not c.write_registered for c in current)
        print("PASS actual receive budget","aggregate" if aggregate else "per-owner","two SDK partial frames, healthy peer, exact retirement/refund, complete once, cancel, kill, fresh generation, Host teardown",flush=True)
    finally:f.close()
async def forged_receipt(corrupt="aggregate",bulk=False):
    f,bases=fixture(12*M,8*M,M)
    try:
        async with actual(f,True) as p:
            await start_all(p,bases)
            rt=p.host.router.native_registry.runtime;lib=rt.lib
            process=p.process("late");old=process.process;conn=process.endpoint.framing
            key=conn.registry_key;workers=[identity(x) for x in ownership(p,"late",True)]
            peer=p.process("sample_ext").endpoint.framing
            original_recv=lib.talyx_runtime_socket_recv
            name="talyx_runtime_receive_bulk" if bulk else "talyx_runtime_receive_budget_snapshot"
            original_snapshot=getattr(lib,name)
            arm=[];fired=[]
            def actual_receive(h,k):
                n=original_recv(h,k)
                if k==key and n>0 and not fired:arm.append(n)
                return n
            def wrong_snapshot(h,out,n):
                rc=original_snapshot(h,out,n)
                if rc==0 and arm and not fired:
                    if corrupt=="aggregate":out[4]+=1
                    elif corrupt=="count":out[6]-=1
                    elif corrupt=="foreign":out[9]+=65536
                    elif corrupt=="duplicate":out[13]=out[9]
                    elif corrupt=="reordered":
                        x=list(out[9:13]);out[9:13]=out[13:17];out[13:17]=x
                    elif corrupt=="length":out[11]=out[12]+1
                    elif corrupt=="stale":
                        # Full internally consistent zero-pending receipt cannot
                        # pass exact observed positive recv and unchanged peers.
                        idx=next(i for i in range(9,n,4) if out[i]==key)
                        out[7]-=out[idx+1];out[idx+1]=0
                    else:raise AssertionError(corrupt)
                    fired.append(arm.pop())
                return rc
            async with await authenticated(p) as a,await authenticated(p) as events:
                await recv(a);await recv(events)
                await send(events,{"t":"sub","id":"evt","sub":"evt","cap":"late.receive_probe"});await ack(events,"evt")
                with patch.object(lib,"talyx_runtime_socket_recv",actual_receive),patch.object(lib,name,wrong_snapshot):
                    await send(a,{"t":"call","id":"fault","cap":"late.native_receive_probe"},{"tag":"fault","initial":2*M,"total":3*M})
                    await reply(a,"fault","provider_restarted","unknown")
                assert fired and conn.reason==("receive-budget-growth" if corrupt=="stale" else "receive-budget-receipt") and peer.handle
                fresh=await verify_old(p,conn,old,workers)
                assert fresh.registry_key!=key and peer.handle
                await no_frame(events);state(p,"forged-receipt-retired")
                await tail(a,"forged-receipt-healthy")
                print("PASS actual forged post-read",corrupt,"bulk",bulk,"receipt",fired[0],"bytes consumed from genuine socket; exact old closed before decode, no event, fresh/peer healthy",flush=True)
    finally:f.close()
async def framing_regression(selected):
    from live_framing import NativeWorkerFixture
    from live_socket import real_socket,overflow,cancelled_close
    original=NativeWorkerFixture.__init__
    def configure(self,*args,**kwargs):
        if selected and kwargs.get("owned_sockets"):
            kwargs["receive_budget"]=(64*M,17*M+65536+8,M)
            kwargs["batched_read_status"]=True
        original(self,*args,**kwargs)
    with patch.object(NativeWorkerFixture,"__init__",configure):
        await real_socket(True);await overflow(True);await cancelled_close(True)
    print("PASS original socket framing/overflow/cancelled shutdown regression receive selected",selected,flush=True)
async def main():
    if "--bulk" in sys.argv:
        from live_framing import NativeWorkerFixture
        original=NativeWorkerFixture.__init__
        def configure(self,*args,**kwargs):
            if kwargs.get("receive_budget") is not None:kwargs["bulk_receive"]=True
            original(self,*args,**kwargs)
        with patch.object(NativeWorkerFixture,"__init__",configure):
            if "--framing" in sys.argv:
                await framing_regression(True);return
            await scenario(True);await scenario(False)
            for name in ("aggregate","count","foreign","duplicate","reordered","length","stale"):
                await forged_receipt(name,True)
        return
    if "--framing" in sys.argv:
        await framing_regression("--selected" in sys.argv)
        return
    await scenario(True);await scenario(False);await forged_receipt()
if __name__=="__main__":
    assert ctypes.CDLL(None).prctl(36,1,0,0,0)==0
    asyncio.run(main())
