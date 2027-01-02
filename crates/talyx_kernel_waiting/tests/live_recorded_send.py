"""Actual original authenticated module→module recorded write, no user data."""
import asyncio,ctypes,os,signal,sys,json
from unittest.mock import patch
from live_calls import fixture,actual,authenticated,reply,until,send,recv,no_frame,ownership,identity,gone
from live_streams import EXTRA as STREAM_EXTRA,ack,end,repeated
from tests.platform.harness import write_contract
from talyx_sdk.errors import ContractError

def setup_fixture():
    f,base=fixture(True,registry=True,coordinated=True,unified=True,promotion=True,owned=True,direct=True,triple=True,recorded=True)
    entry=base/"entry.py";entry.write_text(entry.read_text()+STREAM_EXTRA);write_contract(f.official/"echo")
    return f,base

async def invoke(a,req,n):
    await send(a,{"t":"call","id":req,"cap":"consumer.native_forward"},{"n":n})

async def record_row(p,host_id,error=None):
    rows=await p.host.calls.lookup([host_id]);assert len(rows)==1,rows
    row=rows[0];assert row["callId"]==host_id and row["capability"]=="echo.native_hold" and row["caller"]["origin"]=="module" and row["caller"]["module"]=="consumer"
    assert row["ok"]==(error is None) and row["error"]==error and isinstance(row["endedAt"],str)
    assert sum(x["callId"]==host_id for x in p.host.calls.recent_calls)==1 and host_id not in p.host.calls.open
    return row

async def normal():
    f,base=setup_fixture()
    try:
        async with actual(f,True) as p:
            r=p.host.router;nr=r.native_recorded;gate=r.native_send;ep=p.process("echo").endpoint;conn=ep.framing
            orig=r.record;actual_pump=conn.pump_accepted_frame;actual_deliver=ep.deliver;observed=[];pumps=[]
            def record(caller,capability,body,host_id):
                if capability!="echo.native_hold":return orig(caller,capability,body,host_id)
                tx=nr.pending;call=r.calls[host_id]
                assert tx.row.call is call and call.record_phase=="unsent" and host_id not in p.host.calls.open
                assert gate._versioned_snapshot(conn.registry_key)[:9]==[0]*9
                # A forged premature result from the *exact* original
                # authenticated provider cannot retire the provisional ticket.
                r.receive(ep,{"t":"result","id":host_id},b'{"n":999}')
                assert r.calls[host_id] is call and not call.ended
                orig(caller,capability,body,host_id)
                assert nr._attached_exact(tx) and host_id in p.host.calls.open and not (base/"begin-1").exists()
                observed.append(host_id)
            def pump(size):
                snap=gate._versioned_snapshot(conn.registry_key)
                if snap[3]==1:
                    row=next(x for x in r.native_calls.records.values() if x.ticket==snap[4])
                    if row.call.capability=="echo.native_hold":
                        assert row.call.record_phase=="sent" and p.host.calls.open[row.host_id] is nr.pending.record
                        assert nr._attached_exact(nr.pending) and not (base/"begin-1").exists()
                        pumps.append(row.host_id)
                actual_pump(size)
            def no_duplicate(env,body=b""):
                assert not (env.get("t")=="call" and env.get("cap")=="echo.native_hold" and env.get("from",{}).get("module")=="consumer")
                actual_deliver(env,body)
            r.record=record;conn.pump_accepted_frame=pump;ep.deliver=no_duplicate
            async with await authenticated(p) as a:
                await recv(a);await invoke(a,"two-hop",1);await until(lambda:(base/"begin-1").exists())
                assert observed==pumps and len(pumps)==1 and nr.commits==1 and nr.pending is None
                host_id=observed[0];assert host_id in p.host.calls.open
                (base/"release-1").touch();assert await reply(a,"two-hop")=={"n":1}
                row=await record_row(p,host_id)
                assert '"n":1' in row["summary"].replace(" ","")
                await no_frame(a)
                # User waiting path remains the original Stage79 selected
                # triple promotion even with recorded gate enabled.
                prom=r.native_promotion;before=prom.send_commits
                late=await p.host.start_module(p.host.catalog.get("late"))
                await until(lambda:late.endpoint is not None and late.state=="starting")
                late_base=f.official/"late/backend"
                await send(a,{"t":"call","id":"user-wait","cap":"late.ping"})
                await until(lambda:any(x.origin_id=="user-wait" for x in r.waiting))
                (late_base/"admit").touch();await p.ready("late")
                await until(lambda:(late_base/"began").exists())
                (late_base/"answer").touch();assert (await reply(a,"user-wait"))["readyAt"]
                assert prom.send_commits-before==1 and nr.commits==1
                await p.host.stop_module("late","reload")
                print("PASS same recorded-selected Host preserves original user direct outer and Stage79 waiting triple promotion without recorded reuse",flush=True)
                print("PASS actual original module recorded write provisional native row/empty FIFO, forged premature reply ignored, exact original CallLog callback attached before actual tagged FIFO pump, durable terminal DB record once, no duplicate delivery",flush=True)
    finally:f.close()

async def unsent(case):
    f,base=setup_fixture()
    try:
        async with actual(f,True) as p:
            r=p.host.router;nr=r.native_recorded;ep=p.process("echo").endpoint;actual_deliver=ep.deliver
            original=r.record;begin=p.host.calls.begin;seen=[];cancels=[];old=p.process("echo").process
            def cancel(call):
                r.receive(call.origin,{"t":"cancel","id":call.origin_id},b"")
            def track_deliver(env,body=b""):
                if env.get("t")=="cancel":cancels.append(env["id"])
                return actual_deliver(env,body)
            ep.deliver=track_deliver
            def record(caller,capability,body,host_id):
                if capability!="echo.native_hold":return original(caller,capability,body,host_id)
                call=r.calls[host_id];assert call.record_phase=="unsent";seen.append(host_id)
                if case=="pre-record":cancel(call);return original(caller,capability,body,host_id)
                if case=="record-throws":raise RuntimeError("fixture before original record")
                original(caller,capability,body,host_id)
                if case=="cancel":cancel(call)
                if case=="provider-close":ep.process._disconnected(stopped=False)
                if case=="origin-close":call.origin.process._disconnected(stopped=False)
                if case=="after-record-throws":raise RuntimeError("fixture after original record")
            def begin_fault(caller,capability,body,host_id):
                if capability!="echo.native_hold":return begin(caller,capability,body,host_id)
                call=r.calls[host_id]
                if case=="before-begin-cancel":cancel(call)
                begin(caller,capability,body,host_id)
                if case=="after-begin-cancel":cancel(call)
                if case=="begin-throws":raise RuntimeError("fixture after actual begin before callback attach")
            r.record=record;p.host.calls.begin=begin_fault
            async with await authenticated(p) as a:
                await recv(a);await invoke(a,"write",2)
                if case=="origin-close":
                    await reply(a,"write","provider_restarted","unknown")
                else:
                    err="cancelled" if "cancel" in case or case=="pre-record" else "provider_restarted" if case=="provider-close" else "unavailable"
                    await reply(a,"write",err,"not_started")
                assert seen and len(seen)==1;hid=seen[0]
                assert nr.pending is None and nr.commits==0 and hid not in r.calls and hid not in p.host.calls.open
                assert hid not in cancels and not (base/"begin-2").exists()
                if case in ("pre-record","record-throws"):
                    try:await p.host.calls.lookup([hid])
                    except ContractError as e:assert e.code=="not_found"
                    else:raise AssertionError("unexpected record")
                else:
                    await record_row(p,hid,"cancelled" if "cancel" in case or case=="origin-close" else "provider_restarted" if case=="provider-close" else "unavailable")
                if case=="provider-close":
                    await until(lambda:p.process("echo").process is not old and p.process("echo").state=="ready",15)
                    assert not (base/"begin-2").exists()
                assert not r.native_calls.poisoned
                await no_frame(a)
                print("PASS actual recorded unsent",case,"no provider cancel/SDK marker, original terminal log exactly once if begun/no log otherwise, no poisoned active ledger",flush=True)
    finally:f.close()

async def wrong_generation():
    f,base=setup_fixture()
    try:
        async with actual(f,True) as p:
            r=p.host.router;nr=r.native_recorded;real=nr.lib.talyx_recorded_send_prepare;seen=[]
            def wrong(h,ticket,origin,provider,request,*args):
                assert origin!=provider
                plan=real(h,ticket,origin,65536,request,*args);assert plan==0
                seen.append(ticket);return plan
            async with await authenticated(p) as a:
                await recv(a)
                with patch.object(nr.lib,"talyx_recorded_send_prepare",wrong):
                    await invoke(a,"wrong",3);await reply(a,"wrong","unavailable","not_started")
                assert seen and nr.commits==0 and not r.native_calls.poisoned and not (base/"begin-3").exists()
                await invoke(a,"fresh",4);await until(lambda:(base/"begin-4").exists())
                (base/"release-4").touch();assert await reply(a,"fresh")=={"n":4}
                assert nr.commits==1;await no_frame(a)
                print("PASS actual recorded wrong native provider generation rejected before call record/FIFO, original fresh SDK write succeeds",flush=True)
    finally:f.close()

async def original_association(case):
    f,base=setup_fixture()
    try:
        async with actual(f,True) as p:
            r=p.host.router;nr=r.native_recorded;gate=r.native_send;ep=p.process("echo").endpoint;conn=ep.framing
            original=r.record;seen=[]
            async with await authenticated(p) as a,await authenticated(p) as b:
                await recv(a);wb,_=await recv(b);eb=p.host.sessions[wb["session"]]
                def record(caller,capability,body,host_id):
                    if capability!="echo.native_hold":return original(caller,capability,body,host_id)
                    call=r.calls[host_id];seen.append(host_id)
                    if case=="missing":return
                    original(caller,capability,body,host_id)
                    if case=="wrong-callback":
                        call.on_end=lambda *_:None
                    elif case=="wrong-route":
                        nr.pending.route.module="foreign-fixture"
                    else:
                        before=gate._versioned_snapshot(conn.registry_key)
                        calls=list(r.native_calls.records.values())
                        # Original second authenticated window's actual direct
                        # stream enqueues and pumps on same provider. No call
                        # inventory change; queue counts return to equal.
                        r.receive(eb,{"t":"sub","id":"aba","sub":"aba","cap":"echo.native_ticks","cursor":"aba"},b'{"n":31}')
                        after=gate._versioned_snapshot(conn.registry_key)
                        assert before[:9]==after[:9]==[0]*9 and after[9]>before[9]
                        assert list(r.native_calls.records.values())==calls
                        seen.append((before[9],after[9]))
                with patch.object(r,"record",record):
                    await invoke(a,"unsent",3);await reply(a,"unsent","unavailable","not_started")
                hid=seen[0]
                assert not (base/"begin-3").exists() and not r.native_calls.poisoned
                assert nr.commits==0 and nr.pending is None and hid not in p.host.calls.open
                if case=="missing":
                    try:await p.host.calls.lookup([hid])
                    except ContractError as e:assert e.code=="not_found"
                    else:raise AssertionError("unexpected missing-callback record")
                else:await record_row(p,hid,"unavailable")
                if case=="aba":
                    await ack(b,"aba");h,body=await recv(b);assert h["sub"]=="aba" and body["n"]==31
                    h,body=await recv(b);assert h["sub"]=="aba" and body["n"]==31
                    await send(b,{"t":"unsub","sub":"aba"});await until(lambda:(base/"cancel-31").exists())
                await no_frame(a)
                print("PASS actual original recorded",case,"association/callback or real FIFO version mismatch known not_started, original log reconciled once if begun, no marker; no domain poison",flush=True)
    finally:f.close()

async def commit_fault(case):
    f,base=setup_fixture()
    try:
        async with actual(f,True) as p:
            r=p.host.router;nr=r.native_recorded;gate=r.native_send;conn=p.process("echo").endpoint.framing;old=p.process("echo").process
            real=nr.lib.talyx_recorded_send_commit;free=nr.lib.talyx_recorded_send_free
            seen=[]
            def corrupt(h,plan,out):
                t=nr.pending;hid=t.row.host_id
                assert nr._attached_exact(t);seen.append(hid)
                if case=="forged":return 1
                actual=real(h,plan,out);assert actual==1
                assert list(out)==gate._versioned_snapshot(conn.registry_key) and out[3]==1
                if case=="post":out[9]+=1
                return actual
            def release(h,plan):
                status=free(h,plan)
                if case=="release":assert status==0;return -1
                return status
            async with await authenticated(p) as a:
                await recv(a)
                with patch.object(nr.lib,"talyx_recorded_send_commit",corrupt),patch.object(nr.lib,"talyx_recorded_send_free",release):
                    await invoke(a,"fault",4);await reply(a,"fault","unavailable","unknown")
                assert seen and nr.ambiguous==1 and conn.handle is None and not conn.read_registered and not conn.write_registered
                assert not (base/"begin-4").exists() and r.native_calls.poisoned
                await record_row(p,seen[0],"unavailable")
                await until(lambda:p.process("echo").process is not old and p.process("echo").state=="ready",15)
                assert not (base/"begin-4").exists()
                # Unrelated native stream domain remains usable after restart.
                await repeated(a,"fresh","fresh",32,"ok",base)
                await send(a,{"t":"unsub","sub":"fresh"});await no_frame(a)
                print("PASS actual recorded",case,"commit/release acknowledgement ambiguous, current durable log unavailable once, exact socket closed before pump, no marker/replay, fresh other domain usable",flush=True)
    finally:f.close()

FANOUT="""
class RecordedFanout(Model):
    count:int
    size:int
@module.action(effects=["write"])
async def native_recorded_fanout(input:RecordedFanout,call:Call)->dict:
    "Actual original SDK fanout of independent module writes."
    async def one(n):
        try:
            value=await CTX.call("echo.native_large",{"n":n,"text":"X"*input.size})
            return {"n":n,"ok":True,"value":value}
        except Exception as exc:
            return {"n":n,"ok":False,"error":exc.to_dict()}
    return {"rows":await asyncio.gather(*(one(n) for n in range(input.count)))}
"""
async def load_pressure(*,kill=False):
    from live_send import EXTRA as LARGE
    f,base=setup_fixture()
    entry=base/"entry.py";entry.write_text(entry.read_text()+LARGE);write_contract(f.official/"echo")
    entry=f.official/"consumer/backend/entry.py";entry.write_text(entry.read_text()+FANOUT);write_contract(f.official/"consumer")
    try:
        async with actual(f,True) as p:
            r=p.host.router;nr=r.native_recorded;conn=p.process("echo").endpoint.framing
            original=r.record;seen=[]
            def record(caller,capability,body,host_id):
                if capability=="echo.native_large":
                    assert nr.pending.row.call.record_phase=="unsent"
                    seen.append((host_id,json.loads(body)["n"]))
                return original(caller,capability,body,host_id)
            r.record=record
            async with await authenticated(p) as a:
                await recv(a)
                await p.call("echo.native_pause_direct")
                initial=(nr.commits,nr.refusals);count=12 if kill else 56
                await send(a,{"t":"call","id":"fanout","cap":"consumer.native_recorded_fanout"},{"count":count,"size":1024*1024})
                if kill:
                    await until(lambda:nr.commits-initial[0]==count,3)
                    await until(lambda:0<conn._counts()[1]<conn._counts()[2],2)
                    pending,allocated=conn._counts()[1:]
                    old=p.process("echo").process;ids=ownership(p,"echo",True);owned=[identity(pid) for pid in ids]
                    os.kill(ids[1],signal.SIGKILL)
                    h,b=await recv(a,20);assert h["t"]=="result" and h["id"]=="fanout",h
                    rows=b["rows"];assert len(rows)==count and all(not x["ok"] and x["error"]["execution"]=="unknown" and x["error"]["code"]=="provider_restarted" for x in rows),rows
                    logrows=await p.host.calls.lookup([hid for hid,n in seen])
                    assert len(logrows)==count and all(x["ok"] is False and x["error"]=="provider_restarted" for x in logrows)
                    assert all(sum(y["callId"]==hid for y in p.host.calls.recent_calls)==1 for hid,n in seen)
                    await until(lambda:p.process("echo").process is not old and p.process("echo").state=="ready",15)
                    await gone(owned)
                    assert not (base/"direct-large-received").exists() and not r.native_calls.poisoned
                    await no_frame(a)
                    print("PASS actual recorded 12 accepted large module writes, actual SDK SIGKILL partial prefix",allocated-pending,"pending",pending,"12 original durable unknown terminal rows once, no marker/replay",flush=True)
                    return
                h,b=await recv(a,30);assert h["t"]=="result" and h["id"]=="fanout",h
                rows=b["rows"];assert len(rows)==count
                ok=[x["n"] for x in rows if x["ok"]];refused=[x["n"] for x in rows if not x["ok"]]
                assert all(x["error"]["execution"]=="not_started" and x["error"]["effects"]=="none" for x in rows if not x["ok"]),rows
                assert all(x["value"]=={"n":x["n"],"length":1024*1024} for x in rows if x["ok"])
                observed=[int(x) for x in (base/"direct-large-received").read_text().splitlines()]
                assert ok and refused and observed==[n for _,n in seen]==ok
                assert nr.commits-initial[0]==len(ok) and nr.refusals-initial[1]==len(refused)
                logrows=await p.host.calls.lookup([hid for hid,n in seen])
                assert len(logrows)==len(ok) and all(x["ok"] is True and x["caller"]["module"]=="consumer" for x in logrows)
                assert all(sum(y["callId"]==hid for y in p.host.calls.recent_calls)==1 for hid,n in seen)
                assert conn.metrics["max_allocated"]<=32*1024*1024 and conn.metrics["max_allocated"]>30*1024*1024 and conn.handle and not r.native_calls.poisoned
                print("PASS actual paused SDK 56 genuine module-origin recorded 1MiB writes, FIFO accepted/recorded",len(ok),"prequeue refused with no log or marker",len(refused),"max",conn.metrics["max_allocated"],"exact terminal durable rows and original ordered markers",flush=True)
    finally:f.close()

async def main():
    assert ctypes.CDLL(None).prctl(36,1,0,0,0)==0
    await normal()
    for case in ("pre-record","record-throws","cancel","before-begin-cancel","after-begin-cancel","begin-throws","after-record-throws","provider-close","origin-close"):
        await unsent(case)
    await wrong_generation()
    for case in ("missing","wrong-callback","wrong-route","aba"):await original_association(case)
    for case in ("forged","post","release"):await commit_fault(case)
    await load_pressure();await load_pressure(kill=True)
if __name__=="__main__":asyncio.run(main())
