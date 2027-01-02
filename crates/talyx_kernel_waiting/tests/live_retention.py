"""Stage92 actual retained generation qualification, no reclaim/authority change.

Fault hooks deliberately delay only exact test-owned cleanup. Real Host,
authenticated loopback windows and original SDK module/socket lifecycle.
"""
from __future__ import annotations
import asyncio,ctypes,os,signal,sys
from unittest.mock import patch
from kernel.native_registry import RegistryUnavailable
from kernel.native_runtime import RuntimeUnavailable
from kernel.native_retirement import Output
from live_calls import actual,authenticated,hold,reply,recv,send,until,no_frame,ownership,identity,gone
from live_resources import Diagnostic,multi_fixture,churn
from live_promotion import start_late,queued
from live_streams import repeated,end,ack
from live_events import event_sub
M=1024*1024

def retire_probe(rt,key,slot,*,expected):
    # Actual original native preflight on the true old key, not an invented
    # endpoint or commit. Always free unused matching plan. No route/body effect.
    out=Output()
    plan=rt.lib.talyx_runtime_retire_prepare(rt.handle,key,slot,15,ctypes.byref(out))
    assert bool(plan)==expected,(key,slot,plan)
    if plan:
        assert rt.lib.talyx_runtime_retire_free(rt.handle,plan)==0
    return list(out.counts)

async def window_gap():
    f,bases=multi_fixture()
    try:
        async with actual(f,True) as p:
            r=p.host.router;reg=r.native_registry;rt=reg.runtime;tx=r.native_retirement;d=Diagnostic(p)
            async with await authenticated(p) as w,await authenticated(p) as healthy:
                wel,_=await recv(w);good,_=await recv(healthy);old=p.host.sessions[wel["session"]];key=reg.key(old)
                await hold(w,"old",700);await until(lambda:(bases["echo"]/"begin-700").exists())
                await event_sub(w,"evt","event")
                await repeated(w,"stream","stream",701,"cur",bases["echo"])
                terminal=[];row=next(x for x in r.native_calls.records.values() if x.call.origin_id=="old")
                row.call.on_end=lambda body,error:terminal.append(error["code"])
                before=d.report("window-before")
                real_close=p.host.desktop_channel.endpoint_closed;real_prepare=rt.lib.talyx_runtime_retire_prepare
                gap=[];plans=[]
                def closed(endpoint):
                    if endpoint is old:
                        # Exactly original server's pre-retire→desktop callback→
                        # router close gap. Tombstone exists before completed.
                        assert not reg.known(old) and key not in tx.completed
                        assert reg.key(old)==key and row.host_id in r.calls
                        snap=d.report("window-pre-coordinator")
                        assert snap["native"]["retired"]==before["native"]["retired"]+1
                        assert retire_probe(rt,key,reg.slots["echo"],expected=False)==[0]*5
                        counts=retire_probe(rt,key,0,expected=True)
                        assert counts[2:]==[1,1,1],counts
                        gap.append(counts)
                    return real_close(endpoint)
                def prepare(h,k,slot,mask,out):
                    plan=real_prepare(h,k,slot,mask,out)
                    if k==key and key in tx.completed:
                        assert plan
                        snap=d.report("window-real-plan")
                        assert snap["native"]["retirement_plan"]==1 and snap["native"]["retirement_clone_rows"]>0
                        other=reg.key(p.host.sessions[good["session"]])
                        # Wrong plan owner cannot free the actual outstanding plan.
                        assert rt.lib.talyx_runtime_retire_free(h,plan+1)==-1
                        assert real_prepare(h,other,0,15,out)==0
                        plans.append(plan)
                    return plan
                with patch.object(p.host.desktop_channel,"endpoint_closed",closed),patch.object(rt.lib,"talyx_runtime_retire_prepare",prepare):
                    await w.close()
                    await until(lambda:wel["session"] not in p.host.sessions)
                    await until(lambda:len(terminal)==1)
                assert gap and len(plans)==1 and terminal==["cancelled"]
                assert key in tx.completed and not reg.known(old)
                assert not r.native_calls.poisoned and not r.native_streams.poisoned and not r.native_events.poisoned
                assert d.report("window-post-coordinator")["native"]["retirement_plan"]==0
                assert retire_probe(rt,key,0,expected=True)==[0]*5
                r.endpoint_closed(old);assert terminal==["cancelled"]
                async with await authenticated(p) as fresh:
                    nw,_=await recv(fresh);ne=p.host.sessions[nw["session"]]
                    assert reg.key(ne)>key
                    try:r.receive(old,{"t":"call","id":"stale","cap":"echo.native_hold"},b'{"n":799}')
                    except RegistryUnavailable:pass
                    else:raise AssertionError("stale origin admitted")
                    await send(fresh,{"t":"call","id":"new","cap":"echo.whoami"});assert (await reply(fresh,"new"))["pid"]==p.process("echo").endpoint.pid
                    await no_frame(fresh)
                assert not (bases["echo"]/"begin-799").exists()
                await send(healthy,{"t":"call","id":"healthy","cap":"echo.whoami"});assert (await reply(healthy,"healthy"))["pid"]==p.process("echo").endpoint.pid
                print("PASS actual pre-retired window has work before coordinator, exact actual retirement plan, stale old replay refused and held terminal once; tombstone survives after safe plan release",key,plans,flush=True)
    finally:f.close()

async def pending_owner():
    # Existing budget inclusion of retired sockets until exact free.
    f,bases=multi_fixture(receive_budget=(64*M,17*M+65536+8,M))
    try:
        async with actual(f,True) as p:
            r=p.host.router;reg=r.native_registry;rt=reg.runtime;tx=r.native_retirement;d=Diagnostic(p)
            async with await authenticated(p) as w:
                await recv(w)
                late=await start_late(p);ep=late.endpoint;old=ep.framing;k=reg.key(ep);slot=reg.slots["late"];assert not reg._row(ep).ready
                owned=[identity(x) for x in ownership(p,"late",True)]
                await send(w,{"t":"call","id":"pending-old","cap":"late.ping"});await queued(p,1)
                ticket=next(x.ticket for x in r.native_waiting.records.values() if x.item.origin_id=="pending-old")
                oldraw=d.report("pending-owner-before")
                before=rt.receive_budget_state()
                real_free=rt.free_socket;deferred=[]
                def free(key,conn):
                    if key==k:
                        assert conn is old and not conn.handle and not conn.read_registered and not conn.write_registered
                        assert rt.sockets[k] is old
                        deferred.append((key,conn));return
                    return real_free(key,conn)
                # Intentionally withhold exact native free *after* original
                # selector unregister; not a claim about normal delayed frees.
                with patch.object(rt,"free_socket",free):
                    try:
                        await p.host.stop_module("late","reload")
                        await reply(w,"pending-old","unavailable");await gone(owned)
                        assert deferred==[(k,old)] and not reg.known(ep) and k in tx.completed
                        assert ticket not in r.native_waiting.records and not (bases["late"]/"began").exists()
                        a=d.report("old-pending-retired-socket-retained")
                        assert a["native"]["socket_count"]==oldraw["native"]["socket_count"] and a["native"]["retired"]>=oldraw["native"]["retired"]+1
                        assert rt.receive_budget_state()["owners"][k]==before["owners"][k]
                        assert rt.lib.talyx_runtime_socket_recv(rt.handle,k)==-1
                        assert retire_probe(rt,k,slot,expected=True)==[0]*5
                        assert retire_probe(rt,k,reg.slots["echo"],expected=False)==[0]*5
                        new=await start_late(p);new_ep=new.endpoint;nk=reg.key(new_ep)
                        assert nk>k and reg.slots["late"]==slot and rt.sockets[nk] is new_ep.framing
                        await send(w,{"t":"call","id":"pending-fresh","cap":"late.ping"});await queued(p,1)
                        newticket=next(x.ticket for x in r.native_waiting.records.values() if x.item.origin_id=="pending-fresh")
                        assert newticket>ticket
                        b=d.report("fresh-pending-plus-old-retired-socket")
                        assert b["native"]["socket_count"]==a["native"]["socket_count"]+1
                        # Probe old tombstone's slot selector only: deliberately
                        # DO NOT COMMIT a stale stop plan against new generation.
                        counts=retire_probe(rt,k,slot,expected=True);assert counts[1]==1
                        assert retire_probe(rt,nk,slot,expected=False)==[0]*5
                        assert newticket in r.native_waiting.records
                        try:real_free(nk,old)
                        except RuntimeUnavailable:pass
                        else:raise AssertionError("wrong owner freed fresh socket")
                        # Original coordinator duplicate guard must not consume
                        # the new generation's queued slot work.
                        r.provider_gone("late",ep,stopped=True)
                        assert newticket in r.native_waiting.records and rt.sockets[nk] is new_ep.framing
                        real_free(k,old);deferred.clear()
                        assert rt.lib.talyx_runtime_socket_free(rt.handle,k)==-1
                        c=d.report("exact-old-free-fresh-untouched")
                        assert c["native"]["socket_count"]==b["native"]["socket_count"]-1 and k not in rt.sockets and nk in rt.sockets
                        (bases["late"]/"admit").touch();await p.ready("late")
                        await until(lambda:(bases["late"]/"began").exists())
                        (bases["late"]/"answer").touch();assert (await reply(w,"pending-fresh"))["readyAt"]
                        await no_frame(w)
                        print("PASS actual pending SDK stop, exact retained old native fd intentionally delayed after unregister, fresh same-slot generation stays pending, old stop preflight still sees fresh slot but original completed guard prevents stale commit; exact old free only; fresh real work once",k,nk,ticket,newticket,counts,flush=True)
                    finally:
                        for key,conn in deferred:real_free(key,conn)
    finally:f.close()

async def unfinished_plan():
    f,bases=multi_fixture()
    try:
        async with actual(f,True) as p:
            r=p.host.router;reg=r.native_registry;rt=reg.runtime;tx=r.native_retirement;d=Diagnostic(p)
            async with await authenticated(p) as w:
                await recv(w);ep=p.process("echo").endpoint;k=reg.key(ep);slot=reg.slots["echo"];old=p.process("echo").process
                await hold(w,"lost-release",800);await until(lambda:(bases["echo"]/"begin-800").exists())
                terminal=[];row=next(x for x in r.native_calls.records.values() if x.call.origin_id=="lost-release")
                row.call.on_end=lambda body,error:terminal.append(error["code"])
                real_prepare=rt.lib.talyx_runtime_retire_prepare;real_free=rt.lib.talyx_runtime_retire_free
                ids=[]
                def prepare(h,key,s,mask,out):
                    plan=real_prepare(h,key,s,mask,out)
                    if key==k:
                        assert plan;ids.append(plan)
                    return plan
                def free(h,plan):
                    if plan in ids:raise RuntimeError("disposable selected actual plan release loss")
                    return real_free(h,plan)
                with patch.object(rt.lib,"talyx_runtime_retire_prepare",prepare),patch.object(rt.lib,"talyx_runtime_retire_free",free):
                    os.kill(ep.pid,signal.SIGKILL)
                    await reply(w,"lost-release","unavailable","unknown")
                    await until(lambda:p.process("echo").process is not old and p.process("echo").state=="ready",15)
                assert len(ids)==1 and terminal==["unavailable"] and k in tx.completed
                fresh=reg.key(p.process("echo").endpoint);assert fresh>k
                assert all(q.poisoned for q in (r.native_waiting,r.native_calls,r.native_streams,r.native_events))
                snap=d.report("actual-committed-plan-free-loss",strict=False)
                assert snap["native"]["retirement_plan"]==1 and snap["native"]["retired"]>0
                assert retire_probe(rt,k,slot,expected=False)==[0]*5
                assert rt.lib.talyx_runtime_retire_commit(rt.handle,ids[0],k,slot,15)==-1
                assert rt.lib.talyx_runtime_retire_free(rt.handle,ids[0]+1)==-1
                assert k in tx.completed
                await no_frame(w)
                # Actual prior terminal not repeated, don't manually free the
                # ambiguous original plan; original Runtime teardown owns it.
                r.endpoint_closed(ep);assert terminal==["unavailable"]
                print("PASS genuine lost release after committed retirement: completed key is not terminal reclaim proof, owned consumed plan remains, fresh SDK key and exact stale/wrong plan refusals; no replay, original Host teardown only",k,fresh,ids,flush=True)
        assert rt.handle is None and not rt.sockets and not rt.claims
    finally:f.close()

async def promotion_plan():
    f,bases=multi_fixture()
    try:
        async with actual(f,True) as p:
            r=p.host.router;reg=r.native_registry;rt=reg.runtime;tx=r.native_retirement;d=Diagnostic(p)
            async with await authenticated(p) as retired:
                wel,_=await recv(retired);old=p.host.sessions[wel["session"]];oldkey=reg.key(old)
            await until(lambda:oldkey in tx.completed)
            assert retire_probe(rt,oldkey,0,expected=True)==[0]*5
            async with await authenticated(p) as a:
                welcome,_=await recv(a);ea=p.host.sessions[welcome["session"]]
                late=await start_late(p);pk=reg.key(late.endpoint)
                await send(a,{"t":"call","id":"cancel-current","cap":"late.ping"});await queued(p,1)
                await send(a,{"t":"sub","id":"fresh","sub":"fresh","cap":"late.native_once","cursor":"fresh-retention"});await queued(p,2)
                row=next(x for x in r.native_waiting.records.values() if x.item.origin_id=="cancel-current")
                real=rt.lib.talyx_runtime_promote_send_prepare;seen=[]
                commits_before=r.native_promotion.send_commits
                def cancel(*args):
                    plan=real(*args)
                    if args[1]==row.ticket:
                        assert plan;seen.append(plan)
                        snap=d.report("actual-unused-promotion-owned")
                        assert snap["native"]["promotion_plan"]==1 and snap["native"]["promotion_frame"]>0
                        # The true completed old retirement key is still
                        # retained, but new retirement preflight excluded
                        # while the actual promotion owns its full clones.
                        assert retire_probe(rt,oldkey,0,expected=False)==[0]*5
                        assert rt.lib.talyx_runtime_promote_free(rt.handle,plan+1)==-1
                        # Actual original cancellation before commit, no send.
                        r.receive(ea,{"t":"cancel","id":"cancel-current"},b"")
                        assert row.ticket not in r.native_waiting.records
                    return plan
                with patch.object(rt.lib,"talyx_runtime_promote_send_prepare",cancel):
                    (bases["late"]/"admit").touch();await p.ready("late")
                    await reply(a,"cancel-current","cancelled","not_started")
                    await ack(a,"fresh");h,b=await recv(a);assert h["t"]=="item" and b=={"observed":"fresh-retention"};await end(a,"fresh")
                assert seen and not (bases["late"]/"began").exists()
                assert r.native_promotion.send_commits-commits_before==1 and not any(x.item.module=="late" for x in r.native_waiting.records.values()),(commits_before,r.native_promotion.send_commits,list(r.native_waiting.records))
                assert d.report("actual-promotion-released")["native"]["promotion_plan"]==0
                assert retire_probe(rt,oldkey,0,expected=True)==[0]*5
                assert rt.lib.talyx_runtime_promote_free(rt.handle,seen[0])==-1
                await no_frame(a)
                print("PASS actual private pending promotion frame blocks old retirement probe until cancellation and exact release, stale plan refused, no cancelled SDK marker, fresh stream once",oldkey,pk,seen,flush=True)
    finally:f.close()

async def main():
    if "--churn" in sys.argv:await churn();return
    if "--promotion" in sys.argv:await promotion_plan();return
    await window_gap();await pending_owner();await unfinished_plan();await promotion_plan()
if __name__=="__main__":
    assert ctypes.CDLL(None).prctl(36,1,0,0,0)==0
    asyncio.run(main())
