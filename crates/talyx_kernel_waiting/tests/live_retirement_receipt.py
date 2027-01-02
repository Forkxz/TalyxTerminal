"""Actual one-attempt retirement receipt; disposable original Host + SDK only."""
from __future__ import annotations
import asyncio,ctypes,json,os,signal,sys
from unittest.mock import patch
from host.native_worker_fixture import NativeWorkerFixture
from kernel.native_retirement import Output,Retired
from kernel.native_runtime import RuntimeUnavailable
from kernel.native_registry import RegistryUnavailable
from live_calls import actual,authenticated,hold,reply,recv,send,until,no_frame,ownership,identity,gone
from live_resources import Diagnostic,multi_fixture,churn
from live_promotion import start_late,queued
from live_streams import repeated,end,ack
from live_events import event_sub
M=1024*1024
def receipt(rt,key):
    lib=rt.lib
    lib.talyx_runtime_retirement_receipt_view.argtypes=[ctypes.c_void_p,ctypes.c_uint64,ctypes.POINTER(ctypes.c_uint64),ctypes.c_size_t]
    lib.talyx_runtime_retirement_receipt_view.restype=ctypes.c_int32
    out=(ctypes.c_uint64*8)()
    assert lib.talyx_runtime_retirement_receipt_view(rt.handle,key,out,8)==0
    return list(out)
def report(rt,key,label,phase):
    row=receipt(rt,key)
    assert row[0]==phase,(label,row,phase)
    print("RECEIPT",label,json.dumps({"key":key,"phase":row[0],"plan":row[1],"scope_slot":row[2],"prepared_mask":row[3],
        "committed_mask":row[4],"latest_generation":row[5],"retired_slot":row[6],"storage_capacity_bytes":row[7]},sort_keys=True),flush=True)
    return row
def denied(rt,key,slot):
    # Direct genuine private native preflight refusal, never commit stale work.
    out=Output()
    assert rt.lib.talyx_runtime_retire_prepare(rt.handle,key,slot,15,ctypes.byref(out))==0
    assert list(out.counts)==[0]*5

async def window_gap():
    f,bases=multi_fixture()
    try:
        async with actual(f,True) as p:
            r=p.host.router;reg=r.native_registry;rt=reg.runtime;tx=r.native_retirement
            async with await authenticated(p) as w,await authenticated(p) as healthy:
                wel,_=await recv(w);await recv(healthy);old=p.host.sessions[wel["session"]];k=reg.key(old)
                await hold(w,"window-call",700);await until(lambda:(bases["echo"]/"begin-700").exists())
                await event_sub(w,"evt","evt");await repeated(w,"stream","stream",701,"cur",bases["echo"])
                row=next(x for x in r.native_calls.records.values() if x.call.origin_id=="window-call")
                terminal=[];gap=[];plans=[]
                def ended(body,error):
                    assert receipt(rt,k)[0]==7 and not reg.known(old)
                    assert row.host_id not in r.calls and not any(s.origin is old for s in r.subscriptions.values())
                    terminal.append(error["code"]);r.endpoint_closed(old)
                row.call.on_end=ended
                real_close=p.host.desktop_channel.endpoint_closed;real_prepare=rt.lib.talyx_runtime_retire_prepare
                def closed(endpoint):
                    if endpoint is old:
                        assert not reg.known(old) and k not in tx.completed and row.host_id in r.calls
                        report(rt,k,"window-pre-coordinator",0)
                        denied(rt,k,reg.slots["echo"]);gap.append(True)
                    return real_close(endpoint)
                def prepare(h,key,slot,mask,out):
                    plan=real_prepare(h,key,slot,mask,out)
                    if key==k and k in tx.completed:
                        assert plan
                        assert report(rt,k,"window-actual-plan",1)[1]==plan
                        assert rt.lib.talyx_runtime_retire_free(h,plan+1)==-1
                        assert rt.lib.talyx_runtime_retire_commit(h,plan+1,k,0,15)==-1
                        plans.append(plan)
                    return plan
                with patch.object(p.host.desktop_channel,"endpoint_closed",closed),patch.object(rt.lib,"talyx_runtime_retire_prepare",prepare):
                    await w.close();await until(lambda:len(terminal)==1)
                assert gap and len(plans)==1 and terminal==["cancelled"]
                assert report(rt,k,"window-confirmed-before-callback-terminal",7)[1:5]==[plans[0],0,15,15]
                denied(rt,k,0);r.endpoint_closed(old);assert terminal==["cancelled"]
                assert rt.lib.talyx_runtime_retirement_confirm(rt.handle,plans[0],k,0,15)==-1
                try:r.receive(old,{"t":"call","id":"stale","cap":"echo.native_hold"},b'{"n":799}')
                except RegistryUnavailable:pass
                else:raise AssertionError("stale admitted")
                async with await authenticated(p) as fresh:
                    welcome,_=await recv(fresh);assert reg.key(p.host.sessions[welcome["session"]])>k
                    await send(fresh,{"t":"call","id":"fresh","cap":"echo.whoami"});assert (await reply(fresh,"fresh"))["pid"]==p.process("echo").endpoint.pid
                assert not (bases["echo"]/"begin-799").exists()
                print("PASS actual pre-retired window, original exact prepare/commit/free/mirror receipt before original callback; nested close and direct stale preflight refused, fresh SDK work once",flush=True)
    finally:f.close()

async def late_owner():
    f,bases=multi_fixture(receive_budget=(64*M,17*M+65536+8,M))
    try:
        async with actual(f,True) as p:
            r=p.host.router;reg=r.native_registry;rt=reg.runtime;tx=r.native_retirement
            async with await authenticated(p) as w:
                await recv(w);late=await start_late(p);ep=late.endpoint;old=ep.framing;k=reg.key(ep);slot=reg.slots["late"]
                owned=[identity(x) for x in ownership(p,"late",True)]
                await send(w,{"t":"call","id":"old","cap":"late.ping"});await queued(p,1)
                oldticket=next(x.ticket for x in r.native_waiting.records.values() if x.item.origin_id=="old")
                real_free=rt.free_socket;deferred=[]
                def free(key,conn):
                    if key==k:
                        assert conn is old and not conn.handle and not conn.read_registered and not conn.write_registered
                        deferred.append((key,conn));return
                    return real_free(key,conn)
                with patch.object(rt,"free_socket",free):
                    try:
                        await p.host.stop_module("late","reload");await reply(w,"old","unavailable");await gone(owned)
                        assert deferred==[(k,old)] and oldticket not in r.native_waiting.records
                        assert k in rt.sockets and k in rt.receive_budget_state()["owners"]
                        # Receipt explicitly NOT a socket-terminal proof.
                        a=report(rt,k,"mirror-confirmed-old-fd-still-owned",7)
                        assert a[2:7]==[slot,15,15,k,slot]
                        late=await start_late(p);fresh=late.endpoint;nk=reg.key(fresh)
                        await send(w,{"t":"call","id":"fresh","cap":"late.ping"});await queued(p,1)
                        newticket=next(x.ticket for x in r.native_waiting.records.values() if x.item.origin_id=="fresh")
                        assert nk>k and newticket>oldticket
                        assert report(rt,k,"old-receipt-fresh-slot",7)[5]==nk
                        denied(rt,k,slot);denied(rt,k,0)
                        r.provider_gone("late",ep,stopped=True)
                        assert newticket in r.native_waiting.records
                        try:real_free(nk,old)
                        except RuntimeUnavailable:pass
                        else:raise AssertionError("wrong owner free")
                        assert rt.lib.talyx_runtime_socket_recv(rt.handle,k)==-1
                        real_free(k,old);deferred.clear()
                        assert k not in rt.sockets and nk in rt.sockets and rt.lib.talyx_runtime_socket_free(rt.handle,k)==-1
                        (bases["late"]/"admit").touch();await p.ready("late")
                        await until(lambda:(bases["late"]/"began").exists());(bases["late"]/"answer").touch()
                        assert (await reply(w,"fresh"))["readyAt"];await no_frame(w)
                        print("PASS actual old pending stopped-slot receipt rejects old native replay, even with genuine fresh waiting work and intentionally delayed old fd; old exact free only, fresh work once",k,nk,oldticket,newticket,flush=True)
                    finally:
                        for key,conn in deferred:real_free(key,conn)
    finally:f.close()

async def delayed_coordinator(promotion=False):
    # Explicit test-only delayed original coordination; genuine original
    # registry retirement, real old socket/worker/window closes. No queued
    # work belongs to delayed old endpoint; fresh work is genuine.
    f,bases=multi_fixture()
    try:
        async with actual(f,True) as p:
            r=p.host.router;reg=r.native_registry;rt=reg.runtime;tx=r.native_retirement
            real_prepare=tx.prepare;delayed=[]
            if promotion:
                async with await authenticated(p) as oldws:
                    wel,_=await recv(oldws);old=p.host.sessions[wel["session"]];key=reg.key(old)
                    def delay(endpoint,stopped_module=None):
                        if endpoint is old:
                            reg.retire(old);delayed.append(key);return Retired()
                        return real_prepare(endpoint,stopped_module)
                    with patch.object(tx,"prepare",delay):
                        await oldws.close();await until(lambda:delayed==[key])
                assert report(rt,key,"delayed-window-before-promotion",0)[1]==0
                async with await authenticated(p) as w:
                    wel,_=await recv(w);ea=p.host.sessions[wel["session"]]
                    late=await start_late(p)
                    await send(w,{"t":"call","id":"cancel","cap":"late.ping"});await queued(p,1)
                    await send(w,{"t":"sub","id":"fresh","sub":"fresh","cap":"late.native_once","cursor":"receipt"});await queued(p,2)
                    row=next(x for x in r.native_waiting.records.values() if x.item.origin_id=="cancel")
                    real=rt.lib.talyx_runtime_promote_send_prepare;seen=[]
                    def cancel(*args):
                        plan=real(*args)
                        if args[1]==row.ticket:
                            assert plan and Diagnostic(p).snapshot()["native"]["promotion_plan"]==1
                            denied(rt,key,0);report(rt,key,"unused-promotion-blocks-delayed-old",0)
                            r.receive(ea,{"t":"cancel","id":"cancel"},b"")
                            seen.append(plan)
                        return plan
                    with patch.object(rt.lib,"talyx_runtime_promote_send_prepare",cancel):
                        (bases["late"]/"admit").touch();await p.ready("late")
                        await reply(w,"cancel","cancelled","not_started");await ack(w,"fresh")
                        h,b=await recv(w);assert h["t"]=="item" and b=={"observed":"receipt"};await end(w,"fresh")
                    assert seen and not (bases["late"]/"began").exists()
                    r.endpoint_closed(old);report(rt,key,"old-origin-after-promotion-release",7);denied(rt,key,0)
                    await no_frame(w)
                    print("PASS actual unused promotion blocks unattempted old retirement, after exact cancellation/free genuine delayed original origin-only cleanup once; no cancelled SDK effect",flush=True)
            else:
                late=await start_late(p);old=late.endpoint;key=reg.key(old);slot=reg.slots["late"]
                owned=[identity(x) for x in ownership(p,"late",True)]
                def delay(endpoint,stopped_module=None):
                    if endpoint is old:
                        reg.retire(old);delayed.append(key);return Retired()
                    return real_prepare(endpoint,stopped_module)
                with patch.object(tx,"prepare",delay):
                    await p.host.stop_module("late","reload");await gone(owned)
                assert delayed==[key] and key not in tx.completed
                assert report(rt,key,"old-module-unattempted",0)[5:7]==[key,slot]
                async with await authenticated(p) as w:
                    await recv(w);late=await start_late(p);fresh=reg.key(late.endpoint)
                    await send(w,{"t":"call","id":"fresh","cap":"late.ping"});await queued(p,1)
                    row=next(x for x in r.native_waiting.records.values() if x.item.origin_id=="fresh")
                    assert fresh>key and report(rt,key,"unattempted-old-new-slot",0)[5]==fresh
                    denied(rt,key,slot)
                    # Actual late callback only origin cleanup, not old stop.
                    r.endpoint_closed(old)
                    assert report(rt,key,"late-origin-only-confirmed",7)[2]==0
                    denied(rt,key,slot);assert r.native_waiting.records.get(row.ticket) is row
                    (bases["late"]/"admit").touch();await p.ready("late")
                    await until(lambda:(bases["late"]/"began").exists());(bases["late"]/"answer").touch()
                    assert (await reply(w,"fresh"))["readyAt"];await no_frame(w)
                    print("PASS actual unattempted retired SDK cannot use old stopped-slot scope after fresh current generation; legitimate delayed origin-only cleanup exact, fresh pending work once",key,fresh,flush=True)
    finally:f.close()

async def fault(mode):
    f,bases=multi_fixture()
    try:
        async with actual(f,True) as p:
            r=p.host.router;reg=r.native_registry;rt=reg.runtime;tx=r.native_retirement;d=Diagnostic(p)
            async with await authenticated(p) as w,await authenticated(p) as other:
                await recv(w);wo,_=await recv(other);eo=p.host.sessions[wo["session"]]
                ep=p.process("echo").endpoint;k=reg.key(ep);old=p.process("echo").process
                await hold(w,"fault-call",800);await until(lambda:(bases["echo"]/"begin-800").exists())
                await event_sub(w,"evt","evt");await repeated(w,"stream","stream",801,"cur",bases["echo"])
                row=next(x for x in r.native_calls.records.values() if x.call.origin_id=="fault-call")
                terminal=[];row.call.on_end=lambda body,error:terminal.append(error["code"])
                lib=rt.lib;real_prepare=lib.talyx_runtime_retire_prepare;real_commit=lib.talyx_runtime_retire_commit
                real_free=lib.talyx_runtime_retire_free;real_confirm=lib.talyx_runtime_retirement_confirm
                real_view=lib.talyx_runtime_retirement_receipt_view
                plans=[];seen=[]
                def prepare(h,key,slot,mask,out):
                    plan=real_prepare(h,key,slot,mask,out)
                    if key==k:
                        assert plan;plans.append(plan)
                        if mode=="prepare-loss":seen.append(("actual-prepare",plan));return 0
                        if mode=="partial":
                            dest=ctypes.cast(out,ctypes.POINTER(Output)).contents
                            assert dest.counts[2]>0;dest.calls[0]^=2
                        if mode=="aba":
                            before=list(r.native_events.records)
                            high=d.snapshot()["native"]["events_high"]
                            r.receive(eo,{"t":"sub","id":"aba","sub":"aba","cap":"echo.pinged"},b"{}")
                            r.receive(eo,{"t":"unsub","sub":"aba"},b"")
                            after=d.snapshot()["native"]["events_high"]
                            assert list(r.native_events.records)==before and after>high
                            seen.append(("version-aba",high,after))
                    return plan
                def commit(h,plan,key,slot,mask):
                    actual=real_commit(h,plan,key,slot,mask)
                    if key==k:
                        seen.append(("actual-commit",actual))
                        if mode=="commit-loss":assert actual==15;return -9
                    return actual
                def free(h,plan):
                    if plan in plans and mode=="free-not-run":seen.append(("free-not-run",plan));raise RuntimeError("fixture exact release loss")
                    actual=real_free(h,plan)
                    if plan in plans and mode=="free-ack-loss":assert actual==0;seen.append(("actual-free",plan));return -9
                    return actual
                def confirm(h,plan,key,slot,mask):
                    if key==k and mode=="confirm-fake-positive":seen.append(("forged-positive",plan));return 0
                    actual=real_confirm(h,plan,key,slot,mask)
                    if key==k and mode=="confirm-ack-loss":assert actual==0;seen.append(("actual-confirm",plan));return -9
                    return actual
                def view(h,key,out,n):
                    actual=real_view(h,key,out,n)
                    if key==k and mode=="confirm-view-corrupt" and actual==0:
                        out[1]+=1;seen.append(("corrupt-view",out[1]))
                    return actual
                with patch.object(lib,"talyx_runtime_retire_prepare",prepare),patch.object(lib,"talyx_runtime_retire_commit",commit),patch.object(lib,"talyx_runtime_retire_free",free),patch.object(lib,"talyx_runtime_retirement_confirm",confirm),patch.object(lib,"talyx_runtime_retirement_receipt_view",view):
                    os.kill(ep.pid,signal.SIGKILL)
                    await reply(w,"fault-call","unavailable","unknown")
                    if mode=="partial":await end(w,"stream","provider_restarted")
                    else:await end(w,"evt","unavailable");await end(w,"stream","unavailable")
                    if mode=="aba":await ack(other,"aba")
                    await until(lambda:p.process("echo").process is not old and p.process("echo").state=="ready",15)
                assert len(plans)==1 and terminal==["unavailable"] and k in tx.completed
                expected={"partial":(6,13),"aba":(6,0),"prepare-loss":(2,0),"commit-loss":(5,15),"free-not-run":(3,15),"free-ack-loss":(5,15),"confirm-ack-loss":(7,15),"confirm-fake-positive":(5,15),"confirm-view-corrupt":(7,15)}[mode]
                v=report(rt,k,mode,expected[0]);assert v[4]==expected[1] and v[1]==plans[0]
                denied(rt,k,0);r.endpoint_closed(ep);assert terminal==["unavailable"]
                assert rt.lib.talyx_runtime_retire_commit(rt.handle,plans[0],k,0,15)==-1
                if mode=="prepare-loss":assert rt.lib.talyx_runtime_retirement_confirm(rt.handle,plans[0],k,0,15)==-1
                assert rt.lib.talyx_runtime_retire_free(rt.handle,plans[0]+1)==-1
                if mode=="partial":
                    assert r.native_calls.poisoned and not any(x.poisoned for x in (r.native_waiting,r.native_streams,r.native_events))
                    await repeated(w,"fresh","fresh",803,"fresh",bases["echo"])
                    await send(w,{"t":"unsub","sub":"fresh"});await until(lambda:(bases["echo"]/"cancel-803").exists())
                else:
                    assert all(x.poisoned for x in (r.native_waiting,r.native_calls,r.native_streams,r.native_events))
                if mode in ("confirm-ack-loss","confirm-fake-positive","confirm-view-corrupt"):assert tx.receipt_faults==1
                if mode in ("free-not-run","prepare-loss"):assert d.snapshot(strict=False)["native"]["retirement_plan"]==1
                else:assert d.snapshot(strict=False)["native"]["retirement_plan"]==0
                assert not (bases["echo"]/"done-800").exists();await no_frame(w)
                print("PASS actual receipt fault",mode,"once unknown/partial healthy semantics, exact phase blocked, no replay, observed",seen,flush=True)
        assert rt.handle is None and not rt.sockets and not rt.claims
    finally:f.close()

async def full_churn():
    # Preserve exact Stage83/92/93 actual pressure oracle. At each measured
    # interval check each actual completed key has exact selected native
    # successful mirror claim, unique plan IDs and original retired window slot0.
    real_report=Diagnostic.report;first=[]
    def observe(self,label,**kwargs):
        row=real_report(self,label,**kwargs);rt=self.runtime;tx=self.r.native_retirement
        hi=row["native"]["high"];count=row["native"]["retired"]
        if not first:first.append(hi+1)
        assert count==len(tx.completed)==hi-first[0]+1
        plans=set()
        for k in range(first[0],hi+1):
            v=receipt(rt,k)
            assert k in tx.completed and v[0]==7 and v[1]>0 and v[1] not in plans and v[2:7]==[0,15,15,0,0]
            plans.add(v[1])
        print("RECEIPT_CAP",label,"exact confirmed-old-window receipts",count,"high",hi,"distinct-plans",len(plans),flush=True)
        return row
    with patch.object(Diagnostic,"report",observe):await churn()

async def main():
    original=NativeWorkerFixture.__init__
    def configure(self,*args,**kwargs):
        if "--churn" in sys.argv and not kwargs.get("owned_sockets"):
            kwargs.update(promotion=True,owned_sockets=True,direct_send=True,promotion_send=True,recorded_send=True,recorded_waiting=True,module_read_send=True)
        assert kwargs.get("unified") and kwargs.get("owned_sockets")
        kwargs["retirement_receipt"]=True;kwargs["compact_retention"]="--compact" in sys.argv
        original(self,*args,**kwargs)
    with patch.object(NativeWorkerFixture,"__init__",configure):
        if "--churn" in sys.argv:await full_churn();return
        if "--faults" not in sys.argv:
            await window_gap();await late_owner();await delayed_coordinator();await delayed_coordinator(True)
        if "--lifecycle" not in sys.argv:
            for mode in ("partial","aba","prepare-loss","commit-loss","free-not-run","free-ack-loss","confirm-ack-loss","confirm-fake-positive","confirm-view-corrupt"):await fault(mode)
if __name__=="__main__":
    assert ctypes.CDLL(None).prctl(36,1,0,0,0)==0
    asyncio.run(main())
