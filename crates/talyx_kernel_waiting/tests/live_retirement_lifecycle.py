"""Actual local callback and exact old owned-socket evidence, no remote claim."""
from __future__ import annotations
import asyncio,ctypes,json,os,signal,sys
from unittest.mock import patch
from host.native_worker_fixture import NativeWorkerFixture
from kernel.native_runtime import RuntimeUnavailable
from kernel.retirement_evidence import _exact
from live_calls import actual,authenticated,hold,reply,recv,send,until,no_frame,ownership,identity,gone
from live_resources import multi_fixture
from live_promotion import start_late,queued
from live_streams import repeated,end,ack
from live_events import event_sub
from live_retirement_receipt import receipt,denied
M=1024*1024

def evidence(rt,k,label,delivery,socket=None,faults=0):
    v=rt.lifecycle_view(k)
    assert v[1]==delivery and v[3]==faults,(label,v,delivery,faults)
    if socket is not None:assert v[2]==socket,(label,v,socket)
    print("LIFECYCLE",label,json.dumps({"key":k,"prepared":v[0],"delivery":v[1],"socket":v[2],"faults":v[3],"plan":v[4],
        "expected":v[5:10],"observed":v[10:15],"local_accepted_skipped_uncertain":v[15:18],
        "unknown_not_started_failed_cancelled":v[18:22],"callback_returned_uncertain_none":v[22:25],"storage_bytes":v[25]},sort_keys=True),flush=True)
    return v

async def provider_case(mode="normal"):
    f,bases=multi_fixture()
    try:
        async with actual(f,True) as p:
            r=p.host.router;reg=r.native_registry;rt=reg.runtime;tx=r.native_retirement
            async with await authenticated(p) as w:
                wel,_=await recv(w);origin=p.host.sessions[wel["session"]]
                ep=p.process("echo").endpoint;k=reg.key(ep);old=p.process("echo").process
                await hold(w,"old-call",900);await until(lambda:(bases["echo"]/"begin-900").exists())
                await repeated(w,"old-stream","old-stream",901,"cur",bases["echo"])
                row=next(x for x in r.native_calls.records.values() if x.call.origin_id=="old-call")
                terminal=[]
                def done(body,error):
                    terminal.append(error["code"])
                    if mode=="callback-raise":raise RuntimeError("disposable actual original callback error")
                row.call.on_end=done
                real_deliver=origin.deliver
                def deliver(env,body=b""):
                    if mode=="fake-deliver" and env.get("t")=="error" and env.get("id")=="old-call":return None
                    return real_deliver(env,body)
                lib=rt.lib;real_begin=lib.talyx_runtime_retirement_delivery_begin;real_finish=lib.talyx_runtime_retirement_delivery_finish
                real_claim=lib.talyx_runtime_retirement_socket_claim;real_view=lib.talyx_runtime_retirement_lifecycle_view
                real_confirm=lib.talyx_runtime_retirement_confirm;fired=[]
                def begin(h,key,plan,counts,n):
                    if key==k and mode=="begin-fake-positive":fired.append("fake-begin");return 0
                    return real_begin(h,key,plan,counts,n)
                def finish(h,key,plan,values,n,normal):
                    if key==k and mode=="finish-fake-positive":fired.append("fake-finish");return 0
                    actual=real_finish(h,key,plan,values,n,normal)
                    if key==k and mode=="finish-ack-loss":assert actual==0;fired.append("actual-finish");return -9
                    return actual
                def claim(h,key):
                    if key==k and mode=="socket-fake-positive":fired.append("fake-socket");return 0
                    actual=real_claim(h,key)
                    if key==k and mode=="socket-ack-loss":assert actual==0;fired.append("actual-socket-claim");return -9
                    return actual
                def view(h,key,out,n):
                    actual=real_view(h,key,out,n)
                    if key==k and mode=="finish-view-corrupt" and actual==0 and out[1]==2:
                        out[4]+=1;fired.append("corrupt-finish-view")
                    return actual
                def confirm(h,plan,key,slot,mask):
                    actual=real_confirm(h,plan,key,slot,mask)
                    if key==k and mode=="prior-confirm-loss":assert actual==0;fired.append("actual-prior-confirm");return -9
                    return actual
                with patch.object(origin,"deliver",deliver),patch.object(lib,"talyx_runtime_retirement_delivery_begin",begin),patch.object(lib,"talyx_runtime_retirement_delivery_finish",finish),patch.object(lib,"talyx_runtime_retirement_socket_claim",claim),patch.object(lib,"talyx_runtime_retirement_lifecycle_view",view),patch.object(lib,"talyx_runtime_retirement_confirm",confirm):
                    os.kill(ep.pid,signal.SIGKILL)
                    if mode=="fake-deliver":
                        await end(w,"old-stream","provider_restarted")
                    elif mode=="prior-confirm-loss":
                        await reply(w,"old-call","unavailable","unknown");await end(w,"old-stream","unavailable")
                    else:
                        await reply(w,"old-call","provider_restarted","unknown");await end(w,"old-stream","provider_restarted")
                    await until(lambda:p.process("echo").process is not old and p.process("echo").state=="ready",15)
                assert terminal==["unavailable" if mode=="prior-confirm-loss" else "provider_restarted"],terminal
                expected={"normal":(2,3,0),"callback-raise":(3,3,0),"fake-deliver":(3,3,0),
                    "begin-fake-positive":(0,3,1),"finish-fake-positive":(1,3,1),"finish-ack-loss":(2,3,1),
                    "finish-view-corrupt":(2,3,1),"socket-fake-positive":(2,2,2),"socket-ack-loss":(2,3,2),
                    "prior-confirm-loss":(0,3,0)}[mode]
                v=evidence(rt,k,mode,*expected)
                assert v[4]==receipt(rt,k)[1] and v[0]==1
                assert k not in rt.sockets;denied(rt,k,0)
                assert not (bases["echo"]/"done-900").exists()
                if expected[0] in (2,3):
                    assert v[5:10]==v[10:15]
                    assert v[7]>=1 and v[8]>=1 and v[18]>=2
                    assert v[17]==(1 if mode in ("callback-raise","fake-deliver") else 0)
                    assert v[23]==(1 if mode=="callback-raise" else 0)
                    assert v[22]==(0 if mode=="callback-raise" else 1)
                if mode not in ("normal","callback-raise","fake-deliver"):assert fired
                if mode!="prior-confirm-loss":
                    await send(w,{"t":"call","id":"fresh","cap":"echo.whoami"});assert (await reply(w,"fresh"))["pid"]==p.process("echo").endpoint.pid
                else:assert all(q.poisoned for q in (r.native_waiting,r.native_calls,r.native_streams,r.native_events))
                await no_frame(w)
                print("PASS actual original provider retirement local outcome",mode,"callback once, unknown status unchanged, actual old fd dropped, no remote-consumption claim",fired,flush=True)
    finally:f.close()

async def window_reentrant(skip=False):
    f,bases=multi_fixture()
    try:
        async with actual(f,True) as p:
            r=p.host.router;reg=r.native_registry;rt=reg.runtime
            async with await authenticated(p) as a,await authenticated(p) as b,await authenticated(p) as healthy:
                wa,_=await recv(a);wb,_=await recv(b);wh,_=await recv(healthy)
                ea=p.host.sessions[wa["session"]];eb=p.host.sessions[wb["session"]];eh=p.host.sessions[wh["session"]]
                ka=reg.key(ea);kb=reg.key(eb);await hold(a,"a",910);await hold(b,"b",911)
                await until(lambda:(bases["echo"]/"begin-910").exists() and (bases["echo"]/"begin-911").exists())
                await repeated(a,"stream","stream",912,"cur",bases["echo"]);await event_sub(a,"evt","evt")
                late=await start_late(p);await send(a,{"t":"call","id":"silent-wait","cap":"late.ping"});await queued(p,1)
                calls={x.call.origin_id:x.call for x in r.native_calls.records.values() if x.call.origin_id in ("a","b")}
                terminal=[];late_tasks=[]
                async def late_scope():
                    # Real original on_end schedules a task. Observation is
                    # strictly synchronous, not copied into later task context.
                    await asyncio.sleep(0)
                    assert _exact(calls["a"]) is None
                def a_end(body,error):
                    late_tasks.append(asyncio.create_task(late_scope()))
                    terminal.append(("a",error["code"]));r.endpoint_closed(ea);r.endpoint_closed(eb)
                    # Real reentrant unrelated original authenticated work.
                    if not skip:r.receive(eh,{"t":"call","id":"healthy-reentrant","cap":"echo.whoami"},b"{}")
                def b_end(body,error):terminal.append(("b",error["code"]))
                calls["a"].on_end=a_end;calls["b"].on_end=b_end
                conn=p.process("echo").endpoint.framing;original=conn.is_closing
                # Explicit local original closing-writer no-op injection only
                # in selected callback, not fake remote consumption.
                with patch.object(conn,"is_closing",(lambda:True) if skip else original):
                    await a.close();await until(lambda:len(terminal)==2)
                assert terminal==[("a","cancelled"),("b","cancelled")]
                assert len(late_tasks)==1
                await asyncio.gather(*late_tasks)
                va=evidence(rt,ka,"window-a-skip" if skip else "window-a",2,0)
                vb=evidence(rt,kb,"window-b-skip" if skip else "window-b",2,0)
                assert va[5:10]==va[10:15]==(1,0,1,1,1),va
                assert vb[5:10]==vb[10:15]==(0,0,1,0,0),vb
                assert va[15:18]==((0,2,0) if skip else (2,0,0)),va
                assert vb[15:18]==((0,1,0) if skip else (1,0,0)),vb
                assert va[18]==1 and va[21]==1 and vb[18]==1 and vb[21]==1
                assert va[22:25]==(1,0,1) and vb[22:25]==(1,0,0)
                # In the explicit injected closing writer case, send only
                # after restore; genuine normal case reenters synchronously.
                if skip:await send(healthy,{"t":"call","id":"healthy-reentrant","cap":"echo.whoami"})
                assert (await reply(healthy,"healthy-reentrant"))["pid"]==p.process("echo").endpoint.pid
                await b.close();assert not r.native_waiting.records
                denied(rt,ka,0);denied(rt,kb,0)
                print("PASS actual nested original window close/cancel/on_end, silent origin waiting/event detach, exact local skip vs queued observations and healthy work once",skip,flush=True)
    finally:f.close()

async def waiting_and_delayed_fd():
    f,bases=multi_fixture(receive_budget=(64*M,17*M+65536+8,M))
    try:
        async with actual(f,True) as p:
            r=p.host.router;reg=r.native_registry;rt=reg.runtime
            async with await authenticated(p) as w:
                wel,_=await recv(w);origin=p.host.sessions[wel["session"]]
                late=await start_late(p);ep=late.endpoint;old=ep.framing;k=reg.key(ep);slot=reg.slots["late"]
                owned=[identity(x) for x in ownership(p,"late",True)]
                terminal=[]
                r.call(origin,{"t":"call","id":"waiting","cap":"late.ping"},b"{}",on_end=lambda body,error:terminal.append(error["execution"]))
                await queued(p,1)
                real_free=rt.free_socket;deferred=[]
                def free(key,conn):
                    if key==k:
                        assert conn is old and not conn.handle and not conn.read_registered and not conn.write_registered
                        deferred.append((key,conn));return
                    return real_free(key,conn)
                with patch.object(rt,"free_socket",free):
                    try:
                        await p.host.stop_module("late","reload");await reply(w,"waiting","unavailable","not_started");await gone(owned)
                        assert terminal==["not_started"] and deferred==[(k,old)]
                        a=evidence(rt,k,"waiting-local-complete-old-fd-owned",2,1)
                        assert a[6]==a[11]==1 and a[19]==1 and a[22]==1 and receipt(rt,k)[0]==7
                        late=await start_late(p);fresh=late.endpoint;nk=reg.key(fresh)
                        await send(w,{"t":"call","id":"fresh","cap":"late.ping"});await queued(p,1)
                        denied(rt,k,slot)
                        try:real_free(nk,old)
                        except RuntimeUnavailable:pass
                        else:raise AssertionError("wrong owner")
                        real_free(k,old);deferred.clear()
                        b=evidence(rt,k,"exact-old-fd-released",2,3)
                        assert a[4]==b[4] and a[5:25]==b[5:25] and nk in rt.sockets and k not in rt.sockets
                        (bases["late"]/"admit").touch();await p.ready("late")
                        await until(lambda:(bases["late"]/"began").exists());(bases["late"]/"answer").touch()
                        assert (await reply(w,"fresh"))["readyAt"];await no_frame(w)
                        print("PASS actual waiting not_started callback and exact old fd release independent, late owner after mirror and local observations, same-slot fresh once",k,nk,flush=True)
                    finally:
                        for key,conn in deferred:real_free(key,conn)
    finally:f.close()

async def main():
    original=NativeWorkerFixture.__init__
    def configure(self,*args,**kwargs):
        assert kwargs.get("unified") and kwargs.get("owned_sockets")
        kwargs.update(retirement_receipt=True,retirement_lifecycle=True,compact_retention="--compact" in sys.argv)
        original(self,*args,**kwargs)
    with patch.object(NativeWorkerFixture,"__init__",configure):
        if "--provider-only" not in sys.argv:
            await window_reentrant();await window_reentrant(True);await waiting_and_delayed_fd()
        if "--lifecycle-only" not in sys.argv:
            for mode in ("normal","callback-raise","fake-deliver","begin-fake-positive","finish-fake-positive","finish-ack-loss","finish-view-corrupt","socket-fake-positive","socket-ack-loss","prior-confirm-loss"):
                await provider_case(mode)
if __name__=="__main__":
    assert ctypes.CDLL(None).prctl(36,1,0,0,0)==0
    asyncio.run(main())
