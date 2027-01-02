"""Actual original authenticated SDK/user waiting→active→FIFO integration."""
import asyncio,ctypes,os,signal,time,sys
from unittest.mock import patch
from live_promotion import setup_fixture,queued,start_late,stop_restart
from live_calls import actual,authenticated,hold,reply,until,send,recv,no_frame,ownership,identity,gone
from live_streams import repeated,ack,end
from tests.platform.harness import write_contract

async def mixed():
    f,base,late_base=setup_fixture(triple=True)
    try:
        async with actual(f,True) as p:
            r=p.host.router;prom=r.native_promotion;q=r.native_waiting;gate=r.native_send
            async with await authenticated(p) as a,await authenticated(p) as b:
                await recv(a);wb,_=await recv(b);eb=p.host.sessions[wb["session"]]
                late=await start_late(p);ep=late.endpoint;conn=ep.framing
                await send(a,{"t":"call","id":"first","cap":"late.ping"});await queued(p,1)
                await send(b,{"t":"call","id":"drop-call","cap":"late.ping"});await queued(p,2)
                await send(b,{"t":"sub","id":"drop-req","sub":"drop-stream","cap":"late.native_once","cursor":"drop"});await queued(p,3)
                await send(a,{"t":"sub","id":"keep-req","sub":"keep-stream","cap":"late.native_once","cursor":"keep"});await queued(p,4)
                await send(a,{"t":"sub","id":"dup-req","sub":"keep-stream","cap":"late.native_once","cursor":"dup"});await queued(p,5)
                rows=list(q.records.values());original=conn.pump_accepted_frame;observed=[];old_deliver=ep.deliver
                def no_duplicate(env,body=b""):
                    assert not (env.get("t") in ("call","sub") and env.get("from",{}).get("origin")=="user")
                    return old_deliver(env,body)
                def reenter(size):
                    snap=gate._versioned_snapshot(conn.registry_key);kind,ticket,origin,provider,request=snap[3:8]
                    ledger=r.native_calls if kind==1 else r.native_streams
                    current=next(x for x in ledger.records.values() if x.ticket==ticket)
                    assert current.provider==provider==conn.registry_key and current.origin==origin and snap[-2]==size
                    if kind==1:
                        assert current.call.origin_id=="first" and q.records.get(rows[0].ticket) is None
                        assert all(q.records.get(x.ticket) is x for x in rows[1:])
                        observed.append("first")
                        r.receive(eb,{"t":"cancel","id":"drop-call"},b"")
                        r.receive(eb,{"t":"unsub","sub":"drop-stream"},b"")
                        assert q.records.get(rows[1].ticket) is None and q.records.get(rows[2].ticket) is None
                    else:
                        assert current.stream.origin_id=="keep-stream" and q.records.get(rows[3].ticket) is None
                        observed.append("keep-stream")
                    original(size)
                conn.pump_accepted_frame=reenter;ep.deliver=no_duplicate
                (late_base/"admit").touch();await p.ready("late")
                await reply(b,"drop-call","cancelled","not_started");await reply(b,"drop-req","cancelled","not_started")
                await ack(a,"keep-req");await ack(a,"dup-req","unavailable")
                h,bod=await recv(a);assert h["t"]=="item" and h["sub"]=="keep-stream" and bod=={"observed":"keep"} and h["cursor"]=="keep"
                await end(a,"keep-stream")
                await until(lambda:(late_base/"began").exists())
                (late_base/"answer").touch();assert (await reply(a,"first"))["readyAt"]
                assert observed==["first","keep-stream"] and not (late_base/"stream-drop").exists() and not (late_base/"stream-dup").exists()
                assert prom.send_commits==2 and prom.send_refusals==1 and gate.commits==0
                assert not q.records and not q.poisoned and not r.native_calls.poisoned and not r.native_streams.poisoned
                await no_frame(a);await no_frame(b)
                print("PASS actual three-state pre-pump mixed FIFO exact waiting retirement + active original mirror + tagged real bytes, reentrant later cancel/unsub not_started, duplicate stream refused/no marker, no duplicate original delivery",flush=True)
    finally:f.close()

async def preflight_cancel():
    f,base,late_base=setup_fixture(triple=True)
    try:
        async with actual(f,True) as p:
            r=p.host.router;prom=r.native_promotion;q=r.native_waiting
            async with await authenticated(p) as a:
                welcome,_=await recv(a);ea=p.host.sessions[welcome["session"]]
                late=await start_late(p)
                await send(a,{"t":"call","id":"cancel-current","cap":"late.ping"});await queued(p,1)
                await send(a,{"t":"sub","id":"fresh","sub":"fresh","cap":"late.native_once","cursor":"fresh"});await queued(p,2)
                row=next(x for x in q.records.values() if x.item.origin_id=="cancel-current")
                real=prom.lib.talyx_runtime_promote_send_prepare;seen=[]
                def cancel(*args):
                    plan=real(*args)
                    if args[1]==row.ticket:
                        assert plan;seen.append(plan)
                        r.receive(ea,{"t":"cancel","id":"cancel-current"},b"")
                        assert row.ticket not in q.records
                    return plan
                with patch.object(prom.lib,"talyx_runtime_promote_send_prepare",cancel):
                    (late_base/"admit").touch();await p.ready("late")
                    await reply(a,"cancel-current","cancelled","not_started")
                    await ack(a,"fresh");h,b=await recv(a);assert h["t"]=="item" and b=={"observed":"fresh"};await end(a,"fresh")
                assert seen and prom.send_commits==1 and not q.records and not q.poisoned and not r.native_calls.poisoned
                assert not (late_base/"began").exists()
                await no_frame(a)
                print("PASS actual original authenticated cancellation during real unused frame plan: exact plan abandoned, current cancelled once not_started/no marker, later fresh waiting stream succeeds",flush=True)
    finally:f.close()

async def actual_version_aba():
    f,base,late_base=setup_fixture(triple=True)
    try:
        async with actual(f,True) as p:
            r=p.host.router;prom=r.native_promotion;q=r.native_waiting;gate=r.native_send
            async with await authenticated(p) as a,await authenticated(p) as b:
                await recv(a);wb,_=await recv(b);eb=p.host.sessions[wb["session"]]
                late=await start_late(p);conn=late.endpoint.framing
                await send(a,{"t":"call","id":"stale","cap":"late.ping"});await queued(p,1)
                row=next(iter(q.records.values()));real=prom.lib.talyx_runtime_promote_send_prepare;seen=[]
                def reenter(*args):
                    plan=real(*args)
                    if args[1]==row.ticket:
                        assert plan
                        before=gate._versioned_snapshot(conn.registry_key)
                        waiting=list(q.records.values());calls=list(r.native_calls.records.values())
                        # Actual original second authenticated window uses
                        # Stage78 direct stream on same ready SDK. Active-call
                        # and waiting inventories unchanged; real FIFO returns
                        # to identical empty counts after pump.
                        r.receive(eb,{"t":"sub","id":"reentered","sub":"reentered","cap":"late.native_once","cursor":"aba"},b"{}")
                        after=gate._versioned_snapshot(conn.registry_key)
                        assert before[:9]==after[:9]==[0]*9 and after[9]>before[9]
                        assert list(q.records.values())==waiting and list(r.native_calls.records.values())==calls
                        seen.append((before[9],after[9]))
                    return plan
                with patch.object(prom.lib,"talyx_runtime_promote_send_prepare",reenter):
                    (late_base/"admit").touch();await p.ready("late")
                    await reply(a,"stale","unavailable","not_started")
                    await ack(b,"reentered");h,body=await recv(b);assert h["t"]=="item" and body=={"observed":"aba"};await end(b,"reentered")
                assert seen and prom.send_commits==0 and prom.send_refusals==1 and gate.commits==1
                assert not q.records and not q.poisoned and not r.native_calls.poisoned and not (late_base/"began").exists()
                assert (late_base/"stream-aba").exists()
                await no_frame(a);await no_frame(b)
                print("PASS actual original reentrant direct stream leaves identical FIFO counts/tail and waiting/active-call inventory, version",seen[0],"stale unused triple plan refused not_started, real other stream delivered once",flush=True)
    finally:f.close()

async def original_module_record():
    f,base,late_base=setup_fixture(triple=True)
    entry=late_base/"entry.py"
    entry.write_text(entry.read_text()+"""
class WriteInput(Model):
    n:int
@module.action(effects=["write"])
async def native_write(input:WriteInput,call:Call)->dict[str,int]:
    "Synthetic original write with durable module-origin CallLog."
    Path(__file__).with_name("write-"+str(input.n)).touch()
    return {"n":input.n}
""");write_contract(f.official/"late")
    entry=f.official/"consumer/backend/entry.py"
    entry.write_text(entry.read_text()+"""
@module.action(effects=["write"])
async def native_forward_wait(input:ForwardInput,call:Call)->dict[str,int]:
    "Original module origin pending action, retained CallLog."
    return await CTX.call("late.native_write",{"n":input.n})
""");write_contract(f.official/"consumer")
    try:
        async with actual(f,True) as p:
            r=p.host.router;prom=r.native_promotion;gate=r.native_send
            async with await authenticated(p) as a:
                await recv(a);late=await start_late(p)
                initial=(prom.commits,prom.send_commits,gate.commits)
                await send(a,{"t":"call","id":"module-wait","cap":"consumer.native_forward_wait"},{"n":77})
                await queued(p,1)
                assert any(x.item.origin.module=="consumer" for x in r.native_waiting.records.values())
                assert gate.commits-initial[2]==1 and prom.send_commits==initial[1]
                (late_base/"admit").touch();await p.ready("late")
                assert await reply(a,"module-wait")=={"n":77} and (late_base/"write-77").exists()
                logs=[x for x in p.host.calls.recent_calls if x.get("capability")=="late.native_write"]
                assert len(logs)==1,logs
                row=(await p.host.calls.lookup([logs[0]["callId"]]))[0]
                assert row["ok"] is True and row["caller"]["module"]=="consumer"
                assert (prom.commits-initial[0],prom.send_commits-initial[1],gate.commits-initial[2])==(1,0,1),(initial,prom.commits,prom.send_commits,gate.commits)
                print("PASS actual same triple-selected Host user direct outer request and original module-origin pending write, original pair promotion and durable CallLog exactly once, no triple reuse",flush=True)
    finally:f.close()

async def expiry():
    f,base,late_base=setup_fixture(triple=True)
    try:
        async with actual(f,True) as p:
            r=p.host.router;prom=r.native_promotion;q=r.native_waiting
            async with await authenticated(p) as a:
                await recv(a);late=await start_late(p)
                await send(a,{"t":"call","id":"expiry","cap":"late.ping"});await queued(p,1)
                row=next(x for x in q.records.values() if x.item.origin_id=="expiry")
                loop=asyncio.get_running_loop();real=prom.lib.talyx_runtime_promote_send_prepare;seen=[]
                def crossing(*args):
                    plan=real(*args)
                    if args[1]==row.ticket:
                        assert plan and args[-1][0]==1
                        time.sleep(max(0,row.item.deadline-loop.time()+.02));seen.append(plan)
                    return plan
                with patch.object(prom.lib,"talyx_runtime_promote_send_prepare",crossing):
                    await asyncio.sleep(max(0,row.item.deadline-loop.time()-.6))
                    (late_base/"admit").touch();await p.ready("late");await reply(a,"expiry","unavailable","not_started")
                assert seen and prom.send_commits==0 and prom.send_refusals==1 and not q.records and not q.poisoned and not r.native_calls.poisoned
                assert not (late_base/"began").exists();await no_frame(a)
                print("PASS actual original 30s waiting deadline crosses after true prepared tagged frame, no queue commit or SDK effect, exact unused plan expiry not_started once",flush=True)
    finally:f.close()

async def fault(case,kind):
    f,base,late_base=setup_fixture(triple=True)
    try:
        async with actual(f,True) as p:
            r=p.host.router;prom=r.native_promotion;q=r.native_waiting;gate=r.native_send
            async with await authenticated(p) as a,await authenticated(p) as prior,await authenticated(p) as pending:
                await recv(a);await recv(prior);await recv(pending)
                if kind==1:
                    await hold(prior,"prior",21);await until(lambda:(base/"begin-21").exists())
                    await repeated(prior,"healthy","healthy",22,"x",base)
                else:
                    await repeated(prior,"prior","prior",21,"x",base)
                late=await start_late(p);conn=late.endpoint.framing;old=late.process
                if kind==1:await send(a,{"t":"call","id":"fault","cap":"late.ping"})
                else:await send(a,{"t":"sub","id":"fault","sub":"fault","cap":"late.native_once","cursor":"fault"})
                await queued(p,1)
                await send(pending,{"t":"sub","id":"pending","sub":"pending","cap":"late.native_once","cursor":"remaining"});await queued(p,2)
                row=next(iter(q.records.values()));prep=prom.lib.talyx_runtime_promote_send_prepare;commit=prom.lib.talyx_runtime_promote_send_commit;seen=[]
                free=prom.lib.talyx_runtime_promote_free
                ledger=r.native_calls if kind==1 else r.native_streams
                install=ledger.install
                def bad_prepare(*args):
                    if args[1]==row.ticket and case=="wrong":
                        wrong=list(args);wrong[7]=r.native_registry.key(p.process("echo").endpoint)
                        plan=prep(*wrong);assert not plan;seen.append(("wrong-refused",0));return plan
                    plan=prep(*args)
                    if args[1]==row.ticket:
                        assert plan;seen.append(("plan",plan))
                        if case=="pre":return 0 # actual prepared only, exact unused abort
                    return plan
                def bad_commit(h,plan,now,out):
                    if case in ("pre","wrong"):raise AssertionError("preflight attempted commit")
                    if case in ("post","release","install"):
                        actual=commit(h,plan,now,out);assert actual==1
                        real=gate._versioned_snapshot(conn.registry_key)
                        assert list(out)==real and real[3]==kind
                        seen.append(("committed",real[-1]))
                        if case=="post":out[9]+=1 # fabricated ACK after exact actual queue commit
                        return actual
                    return 1 # forged positive before any commit
                def bad_free(h,plan):
                    ret=free(h,plan)
                    if case=="release" and seen and ("plan",plan) in seen:
                        assert ret==0;seen.append(("released",plan));return -1
                    return ret
                def bad_install(candidate):
                    install(candidate)
                    value=candidate.call if kind==1 else candidate.stream
                    if case=="install" and value.origin_id=="fault":
                        seen.append(("installed",candidate.ticket));raise ValueError("fixture original mirror install failure")
                with patch.object(prom.lib,"talyx_runtime_promote_send_prepare",bad_prepare),patch.object(prom.lib,"talyx_runtime_promote_send_commit",bad_commit),patch.object(prom.lib,"talyx_runtime_promote_free",bad_free),patch.object(ledger,"install",bad_install):
                    (late_base/"admit").touch();await p.ready("late")
                    await reply(a,"fault","unavailable","not_started" if case in ("pre","wrong") else "unknown")
                    await reply(pending,"pending","unavailable","not_started")
                    if kind==1:await reply(prior,"prior","unavailable","unknown")
                    else:await end(prior,"prior","unavailable")
                assert seen and q.poisoned and (r.native_calls if kind==1 else r.native_streams).poisoned
                assert not (late_base/"began").exists() and not (late_base/"stream-fault").exists() and not (late_base/"stream-remaining").exists()
                if case not in ("pre","wrong"):
                    assert prom.send_ambiguous==1 and conn.handle is None and not conn.read_registered and not conn.write_registered
                    await until(lambda:p.process("late").process is not old and p.process("late").state=="ready",15)
                else:assert prom.send_ambiguous==0 and conn.handle is not None
                if kind==1:
                    await send(prior,{"t":"unsub","sub":"healthy"});await until(lambda:(base/"cancel-22").exists())
                    await repeated(prior,"fresh","fresh",23,"fresh",base)
                    await send(prior,{"t":"unsub","sub":"fresh"})
                else:
                    await hold(prior,"fresh",23);await until(lambda:(base/"begin-23").exists())
                    (base/"release-23").touch();assert await reply(prior,"fresh")=={"n":23}
                await no_frame(a);await no_frame(pending);await no_frame(prior)
                print("PASS actual triple",case,"ACK kind",kind,"current",("known unsent" if case in ("pre","wrong") else "unknown"),"once, other exact waiting not_started, prior admitted unknown, no current/remaining SDK marker/replay, unrelated domain usable",flush=True)
    finally:f.close()

LARGE="""
class LargeInput(Model):
    n:int
    text:str
@module.action(effects=["write"])
async def native_large(input:LargeInput,call:Call)->dict[str,int]:
    "Exact synthetic original SDK receiver."
    with Path(__file__).with_name("full-received").open("a") as f:f.write(str(input.n)+"\\n")
    return {"n":input.n,"length":len(input.text)}
"""
async def actual_full(*,kill=False):
    f,base,late_base=setup_fixture(triple=True)
    entry=late_base/"entry.py";s=entry.read_text().replace('    READY["at"] = time.time()', '''    transport=ctx.process.writer.transport
    transport.pause_reading()
    asyncio.get_running_loop().call_later(4,transport.resume_reading)
    READY["at"] = time.time()''')
    entry.write_text(s+LARGE);write_contract(f.official/"late")
    try:
        async with actual(f,True) as p:
            r=p.host.router;prom=r.native_promotion;q=r.native_waiting
            async with await authenticated(p) as a:
                await recv(a);late=await start_late(p);conn=late.endpoint.framing
                blob="X"*1024*1024;result={};count=12 if kill else 56
                for n in range(count):await send(a,{"t":"call","id":f"large-{n}","cap":"late.native_large"},{"n":n,"text":blob})
                await queued(p,count);assert prom.send_commits==0
                async def collect():
                    for _ in range(count):
                        h,b=await recv(a,25);assert h["id"] not in result
                        result[h["id"]]=(h,b)
                reader=asyncio.create_task(collect())
                (late_base/"admit").touch();await p.ready("late")
                if kill:
                    assert prom.send_commits==count
                    await until(lambda:0<conn._counts()[1]<conn._counts()[2],2)
                    pending,allocated=conn._counts()[1:]
                    old=late.process;ids=ownership(p,"late",True);owned=[identity(pid) for pid in ids]
                    os.kill(ids[1],signal.SIGKILL)
                    await asyncio.wait_for(reader,25)
                    assert set(result)=={f"large-{n}" for n in range(count)}
                    assert all(h["t"]=="error" and h["err"]["code"]=="provider_restarted" and h["err"]["execution"]=="unknown" and h["err"]["effects"]=="may_have_occurred" for h,b in result.values()),result
                    await until(lambda:p.process("late").process is not old and p.process("late").state=="ready",15)
                    await gone(owned)
                    fresh=p.process("late").endpoint.framing
                    assert fresh.registry_key!=conn.registry_key and conn.handle is None and not conn.read_registered and not conn.write_registered
                    assert not (late_base/"full-received").exists() and not q.records and not q.poisoned
                    # The disposable restarted SDK fixture also pauses once.
                    await asyncio.sleep(4.1)
                    await send(a,{"t":"sub","id":"fresh","sub":"fresh","cap":"late.native_once","cursor":"fresh"})
                    await ack(a,"fresh");h,b=await recv(a);assert h["t"]=="item" and b=={"observed":"fresh"};await end(a,"fresh")
                    await no_frame(a);assert not (late_base/"full-received").exists()
                    print("PASS actual triple-promoted 12 accepted 1MiB calls, SDK SIGKILL after real partial FIFO prefix",allocated-pending,"pending",pending,"12 unknown once, no marker/replay, fresh generation",flush=True)
                    return
                await asyncio.wait_for(reader,30)
                ok=[];refused=[]
                for n in range(count):
                    h,b=result[f"large-{n}"]
                    if h["t"]=="result":assert b=={"n":n,"length":len(blob)};ok.append(n)
                    else:
                        assert h["err"]["execution"]=="not_started" and h["err"]["effects"]=="none",h
                        refused.append(n)
                observed=[int(x) for x in (late_base/"full-received").read_text().splitlines()]
                assert ok and refused and observed==ok and prom.send_commits==len(ok) and prom.send_refusals==len(refused),(ok,refused,observed)
                assert conn.metrics["max_allocated"]<=32*1024*1024 and conn.metrics["max_allocated"]>30*1024*1024
                assert not q.records and not q.poisoned and not r.native_calls.poisoned and conn.handle and not conn.write_registered
                await send(a,{"t":"sub","id":"fresh","sub":"fresh","cap":"late.native_once","cursor":"fresh"})
                await ack(a,"fresh");h,b=await recv(a);assert h["t"]=="item" and b=={"observed":"fresh"};await end(a,"fresh")
                print("PASS actual pending original SDK readiness 56x1MiB waiting, actual paused-reader FIFO accepted",len(ok),"waiting-only queue-full refusals",len(refused),"max",conn.metrics["max_allocated"],"exact prior markers/FIFO and fresh stream; no active ticket or marker for rejected",flush=True)
    finally:f.close()

async def main():
    assert ctypes.CDLL(None).prctl(36,1,0,0,0)==0
    if "--partial" in sys.argv:
        await actual_full(kill=True);return
    await mixed();await preflight_cancel();await actual_version_aba();await original_module_record();await stop_restart(triple=True);await expiry()
    for case,kind in (("wrong",1),("pre",1),("forged",1),("post",1),("post",2),("release",1),("install",2)):await fault(case,kind)
    await actual_full()
if __name__=="__main__":asyncio.run(main())
