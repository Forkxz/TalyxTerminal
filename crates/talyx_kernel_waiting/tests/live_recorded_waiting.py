"""Actual original authenticated SDK pending module write, staged record/FIFO."""
import asyncio,sys,ctypes,os,signal,json
from unittest.mock import patch
from live_calls import actual,authenticated,reply,until,send,recv,no_frame,ownership,identity,gone
from live_promotion import setup_fixture,queued,start_late
from tests.platform.harness import write_contract
from talyx_sdk.errors import ContractError

CAP="late.native_write"
def fixture():
    f,base,late=setup_fixture(triple=True,recorded_waiting=True)
    entry=late/"entry.py"
    entry.write_text(entry.read_text()+"""
class WriteInput(Model):
    n:int
@module.action(effects=["write"])
async def native_write(input:WriteInput,call:Call)->dict[str,int]:
    "Actual disposable original SDK write."
    Path(__file__).with_name("write-"+str(input.n)).touch()
    return {"n":input.n}
""");write_contract(f.official/"late")
    entry=f.official/"consumer/backend/entry.py"
    entry.write_text(entry.read_text()+"""
@module.action(effects=["write"])
async def native_forward_wait(input:ForwardInput,call:Call)->dict[str,int]:
    "Actual consumer module pending original SDK write."
    return await CTX.call("late.native_write",{"n":input.n})
""");write_contract(f.official/"consumer")
    return f,late
async def invoke(a,req,n):await send(a,{"t":"call","id":req,"cap":"consumer.native_forward_wait"},{"n":n})
async def check_log(p,hid,error):
    rows=await p.host.calls.lookup([hid]);assert len(rows)==1,rows
    row=rows[0]
    assert row["caller"]["module"]=="consumer" and row["capability"]==CAP
    assert row["ok"]==(error is None) and row["error"]==error and isinstance(row["endedAt"],str),row
    assert hid not in p.host.calls.open and sum(x["callId"]==hid for x in p.host.calls.recent_calls)==1
async def case(mode):
    f,base=fixture()
    try:
        async with actual(f,True) as p:
            r=p.host.router;prom=r.native_promotion;nr=r.native_recorded;gate=r.native_send
            async with await authenticated(p) as a:
                await recv(a);late=await start_late(p);ep=late.endpoint;conn=ep.framing
                seen=[];pumps=[];cancels=[];original=r.record;deliver=ep.deliver
                await invoke(a,"write",1);await queued(p,1)
                wait=next(iter(r.native_waiting.records.values()))
                assert wait.item.origin.module=="consumer" and wait.item.module=="late"
                assert nr.pending is None
                def track_deliver(env,body=b""):
                    assert not (env.get("t")=="call" and env.get("cap")==CAP),"duplicate old deliver"
                    if env.get("t")=="cancel":cancels.append(env["id"])
                    return deliver(env,body)
                ep.deliver=track_deliver
                def record(caller,capability,body,hid):
                    if capability!=CAP:return original(caller,capability,body,hid)
                    t=nr.pending;assert t.waiting is wait and r.calls[hid] is t.row.call
                    assert wait.ticket not in r.native_waiting.records and t.row.call.record_phase=="unsent"
                    assert gate._versioned_snapshot(conn.registry_key)[:9]==[0]*9
                    assert not (base/"write-1").exists()
                    seen.append(hid)
                    r.receive(ep,{"t":"result","id":hid},b'{"n":999}')
                    assert r.calls[hid] is t.row.call
                    if mode=="pre-cancel":
                        r.receive(t.row.call.origin,{"t":"cancel","id":t.origin_id},b"");return
                    if mode=="throw":raise ValueError("fixture before original begin")
                    original(caller,capability,body,hid);assert nr._attached_exact(t)
                    if mode=="cancel":r.receive(t.row.call.origin,{"t":"cancel","id":t.origin_id},b"")
                    if mode=="after-throw":raise ValueError("fixture after original record")
                    if mode=="provider-close":ep.process._disconnected(stopped=False)
                r.record=record
                pump=conn.pump_accepted_frame
                def observed_pump(size):
                    snap=gate._versioned_snapshot(conn.registry_key)
                    if snap[3]==1:
                        assert nr.pending.row.host_id==seen[0] and nr._attached_exact(nr.pending)
                        assert nr.pending.row.call.record_phase=="sent";pumps.append(seen[0])
                    return pump(size)
                conn.pump_accepted_frame=observed_pump
                native_prepare=nr.lib.talyx_runtime_promote_recorded_prepare
                native_commit=nr.lib.talyx_runtime_promote_recorded_commit
                real_send=nr.lib.talyx_recorded_send_commit
                attempts=[]
                def pre(h,*args):
                    if mode=="wrong-generation":
                        wrong=list(args);wrong[6]=65536
                        result=native_prepare(h,*wrong);assert result==0;attempts.append(result);return result
                    result=native_prepare(h,*args)
                    if mode=="preflight-cancel":
                        assert result;r.receive(wait.item.origin,{"t":"cancel","id":wait.item.origin_id},b"")
                        attempts.append("cancelled");return result
                    if mode=="hidden-prepare":
                        assert result;attempts.append(result);return 0
                    return result
                def commit(h,plan,now,out):
                    if mode=="before-promote-ack":
                        attempts.append("no commit");return 1
                    result=native_commit(h,plan,now,out)
                    if mode=="lost-promote-ack":
                        assert result==1;attempts.append(result);return -1
                    return result
                def send_commit(h,plan,out):
                    if mode=="forged-send":
                        attempts.append("not called");return 1
                    result=real_send(h,plan,out)
                    if mode=="lost-send":
                        assert result==1;attempts.append(result);return -1
                    return result
                with patch.object(nr.lib,"talyx_runtime_promote_recorded_prepare",pre),patch.object(nr.lib,"talyx_runtime_promote_recorded_commit",commit),patch.object(nr.lib,"talyx_recorded_send_commit",send_commit):
                    (base/"admit").touch()
                    if mode=="normal":
                        await p.ready("late");assert await reply(a,"write")=={"n":1}
                        assert seen==pumps and len(pumps)==1 and (base/"write-1").exists()
                        await check_log(p,seen[0],None)
                    else:
                        error="cancelled" if mode in ("cancel","pre-cancel","preflight-cancel") else "provider_restarted" if mode=="provider-close" else "unavailable"
                        await reply(a,"write",error,"unknown" if mode in ("forged-send","lost-send") else "not_started")
                        assert not (base/"write-1").exists() and not pumps
                        if mode in ("pre-cancel","throw"):
                            assert len(seen)==1
                            try:await p.host.calls.lookup([seen[0]])
                            except ContractError as e:assert e.code=="not_found"
                            else:raise AssertionError("unexpected original record")
                        elif mode in ("cancel","after-throw","provider-close","forged-send","lost-send"):
                            assert len(seen)==1;await check_log(p,seen[0],error)
                        else:assert not seen and attempts
                        assert not cancels
                assert nr.pending is None and not r.native_waiting.records
                if mode not in ("forged-send","lost-send"):
                    assert not r.native_waiting.poisoned and not r.native_calls.poisoned
                if mode=="normal":assert prom.recorded_commits==1 and nr.commits==1
                else:assert nr.commits==0
                if mode in ("forged-send","lost-send"):
                    assert conn.is_closing() and r.native_calls.poisoned and not r.native_streams.poisoned
                await no_frame(a)
                print("PASS actual waiting recorded",mode,"exact terminal, marker/pump and original durable log checked; no replay",flush=True)
    finally:f.close()
async def aba():
    from live_streams import ack,end
    f,base=fixture()
    try:
        async with actual(f,True) as p:
            r=p.host.router;nr=r.native_recorded;gate=r.native_send
            async with await authenticated(p) as a,await authenticated(p) as b:
                await recv(a);wb,_=await recv(b);eb=p.host.sessions[wb["session"]]
                late=await start_late(p);conn=late.endpoint.framing
                await invoke(a,"write",1);await queued(p,1)
                original=r.record;seen=[]
                def record(caller,cap,body,hid):
                    original(caller,cap,body,hid)
                    if cap!=CAP:return
                    before=gate._versioned_snapshot(conn.registry_key);rows=list(r.native_calls.records.values())
                    r.receive(eb,{"t":"sub","id":"aba","sub":"aba","cap":"late.native_once","cursor":"aba"},b"{}")
                    after=gate._versioned_snapshot(conn.registry_key)
                    assert before[:9]==after[:9]==[0]*9 and after[9]>before[9] and rows==list(r.native_calls.records.values())
                    seen.append((hid,before[9],after[9]))
                r.record=record;(base/"admit").touch()
                await reply(a,"write","unavailable","not_started");await ack(b,"aba")
                h,body=await recv(b);assert h["sub"]=="aba" and body=={"observed":"aba"};await end(b,"aba")
                assert len(seen)==1 and not (base/"write-1").exists() and not r.native_calls.poisoned
                await check_log(p,seen[0][0],"unavailable")
                print("PASS actual recorded waiting after original CallLog, real authenticated stream FIFO ABA",seen[0][1:], "unchanged counts but changed version: known not_started, original durable log once",flush=True)
    finally:f.close()

async def expiry_restart(expire=False):
    f,base=fixture()
    try:
        async with actual(f,True) as p:
            r=p.host.router;nr=r.native_recorded
            async with await authenticated(p) as a:
                await recv(a);late=await start_late(p);old=r.native_registry.key(late.endpoint)
                await invoke(a,"old",1);await queued(p,1);ticket=next(iter(r.native_waiting.records))
                if expire:
                    # Actual original 30-second waiting deadline, no altered clock.
                    h,b=await recv(a,36)
                    assert h["id"]=="old" and h["t"]=="error" and h["err"]["code"]=="unavailable",h
                else:
                    await p.host.stop_module("late","reload");await reply(a,"old","unavailable")
                assert ticket not in r.native_waiting.records and nr.commits==0 and not (base/"write-1").exists()
                assert not any(x.get("capability")==CAP for x in p.host.calls.recent_calls)
                if not expire:
                    late=await start_late(p);assert r.native_registry.key(late.endpoint)>old
                await invoke(a,"fresh",2);await queued(p,1)
                (base/"admit").touch();await p.ready("late")
                assert await reply(a,"fresh")=={"n":2} and (base/"write-2").exists() and not (base/"write-1").exists()
                assert nr.commits==1 and len([x for x in p.host.calls.recent_calls if x.get("capability")==CAP])==1
                await no_frame(a)
                print("PASS actual recorded waiting",("30-second expiry" if expire else "original stop/restart and old generation"),"no old record or marker, fresh exact SDK write once",flush=True)
    finally:f.close()

async def stale_scope():
    f,base=fixture()
    try:
        async with actual(f,True) as p:
            r=p.host.router;nr=r.native_recorded;original=r.resolve;scopes=[]
            def resolve(cap,caller,kind):
                route=original(cap,caller,kind)
                if cap==CAP:scopes.append((caller,route))
                return route
            r.resolve=resolve
            async with await authenticated(p) as a:
                await recv(a);late=await start_late(p)
                await invoke(a,"stale",1);await queued(p,1)
                assert len(scopes)==1
                _,route=scopes[0];assert route.endpoint is None
                route.effects=("read",) # mutate original captured fixture route only
                (base/"admit").touch();await p.ready("late")
                await reply(a,"stale","unavailable","not_started")
                assert nr.commits==0 and nr.prepared==0 and not (base/"write-1").exists()
                assert not any(x.get("capability")==CAP for x in p.host.calls.recent_calls)
                assert not r.native_waiting.records and not r.native_calls.poisoned
                await invoke(a,"fresh",2);assert await reply(a,"fresh")=={"n":2}
                assert (base/"write-2").exists() and nr.commits==1
                await no_frame(a)
                print("PASS actual selected pending route effects changed after original authorization: no legacy fallback/record/marker, fresh direct original write succeeds",flush=True)
    finally:f.close()

async def pressure(kill=False):
    from live_recorded_send import FANOUT
    f,base=fixture()
    entry=base/"entry.py"
    s=entry.read_text().replace('    READY["at"] = time.time()', '''    transport=ctx.process.writer.transport
    transport.pause_reading()
    asyncio.get_running_loop().call_later(4,transport.resume_reading)
    READY["at"] = time.time()''')
    entry.write_text(s+"""
class LargeInput(Model):
    n:int
    text:str
@module.action(effects=["write"])
async def native_large(input:LargeInput,call:Call)->dict[str,int]:
    "Actual recorded pending SDK write."
    with Path(__file__).with_name("large-received").open("a") as f:f.write(str(input.n)+"\\n")
    return {"n":input.n,"length":len(input.text)}
""");write_contract(f.official/"late")
    entry=f.official/"consumer/backend/entry.py"
    entry.write_text(entry.read_text()+FANOUT.replace("echo.native_large","late.native_large"));write_contract(f.official/"consumer")
    try:
        async with actual(f,True) as p:
            r=p.host.router;nr=r.native_recorded;prom=r.native_promotion
            async with await authenticated(p) as a:
                await recv(a);late=await start_late(p);conn=late.endpoint.framing;count=12 if kill else 56
                logs=[];record=r.record
                def observed(caller,cap,body,hid):
                    if cap=="late.native_large":
                        assert nr.pending.waiting is not None and nr.pending.row.call.record_phase=="unsent"
                        logs.append((hid,json.loads(body)["n"]))
                    return record(caller,cap,body,hid)
                r.record=observed
                await send(a,{"t":"call","id":"fanout","cap":"consumer.native_recorded_fanout"},{"count":count,"size":1024*1024})
                await queued(p,count);assert not logs
                (base/"admit").touch();await p.ready("late")
                if kill:
                    assert nr.commits==count
                    await until(lambda:0<conn._counts()[1]<conn._counts()[2],2)
                    pending,allocated=conn._counts()[1:]
                    old=late.process;ids=ownership(p,"late",True);owned=[identity(pid) for pid in ids]
                    os.kill(ids[1],signal.SIGKILL)
                    h,b=await recv(a,25);assert h["t"]=="result" and h["id"]=="fanout",h
                    rows=b["rows"];assert len(rows)==count and all(not x["ok"] and x["error"]["execution"]=="unknown" and x["error"]["code"]=="provider_restarted" for x in rows),rows
                    records=await p.host.calls.lookup([hid for hid,n in logs])
                    assert len(records)==count and all(x["ok"] is False and x["error"]=="provider_restarted" for x in records)
                    await until(lambda:p.process("late").process is not old and p.process("late").state=="ready",15);await gone(owned)
                    assert not (base/"large-received").exists() and not r.native_calls.poisoned and conn.is_closing()
                    print("PASS actual 12 waiting recorded SDK writes accepted, actual SIGKILL partial prefix",allocated-pending,"pending",pending,"unknown once with exact original durable rows and no replay",flush=True)
                else:
                    h,b=await recv(a,30);assert h["t"]=="result" and h["id"]=="fanout",h
                    rows=b["rows"];assert len(rows)==count
                    ok=[x["n"] for x in rows if x["ok"]];refused=[x["n"] for x in rows if not x["ok"]]
                    assert all(x["error"]["execution"]=="not_started" and x["error"]["effects"]=="none" for x in rows if not x["ok"]),rows
                    assert all(x["value"]=={"n":x["n"],"length":1024*1024} for x in rows if x["ok"])
                    seen=[int(x) for x in (base/"large-received").read_text().splitlines()]
                    assert ok and refused and seen==[n for _,n in logs]==ok,(seen,ok,logs)
                    assert nr.commits==len(ok) and prom.recorded_refusals==len(refused)
                    records=await p.host.calls.lookup([hid for hid,n in logs])
                    assert len(records)==len(ok) and all(x["ok"] is True and x["caller"]["module"]=="consumer" for x in records)
                    assert 30*1024*1024<conn.metrics["max_allocated"]<=32*1024*1024
                    print("PASS actual 56 pending 1MiB recorded SDK writes, admitted",len(ok),"waiting-only FIFO full",len(refused),"max",conn.metrics["max_allocated"],"ordered actual markers and exact original durable rows, no refused log",flush=True)
                assert len(logs)==len(records) and all(sum(y["callId"]==hid for y in p.host.calls.recent_calls)==1 for hid,n in logs)
                assert not r.native_waiting.records and not r.native_waiting.poisoned
                await no_frame(a)
    finally:f.close()

async def main():
    assert ctypes.CDLL(None).prctl(36,1,0,0,0)==0
    if "--pressure" in sys.argv:
        await pressure();await pressure(True);return
    if "--scope" in sys.argv:
        await stale_scope();return
    if "--extra" in sys.argv:
        await aba();await expiry_restart();await expiry_restart(True);return
    for mode in (sys.argv[1:] or ["normal","pre-cancel","cancel","throw","after-throw","provider-close","wrong-generation","preflight-cancel","hidden-prepare","before-promote-ack","lost-promote-ack","forged-send","lost-send"]):
        await case(mode)
if __name__=="__main__":asyncio.run(main())
