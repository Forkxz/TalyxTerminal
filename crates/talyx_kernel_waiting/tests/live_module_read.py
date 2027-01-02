"""Actual original authenticated module-origin unrecorded READ + stream."""
import asyncio,ctypes,json,os,signal,sys
from unittest.mock import patch
from live_calls import actual,authenticated,reply,until,send,recv,no_frame,ownership,identity,gone
from live_promotion import setup_fixture,queued,start_late
from tests.platform.harness import write_contract
READ="native_read_fixture"
STREAM="native_read_stream_fixture"
PROVIDER='''
import json
from collections.abc import AsyncIterator
class ReadFixtureInput(Model):
    n:int
    hold:bool=False
    text:str=""
@module.action(effects=["read"])
async def native_read_fixture(input:ReadFixtureInput,call:Call)->dict[str,int]:
    "Read disposable synthetic fixture, marker only for test observation."
    base=Path(__file__).parent
    (base/f"read-{input.n}").write_text(json.dumps({"origin":call.caller.origin,"module":call.caller.module}))
    with (base/"read-order").open("a") as out:out.write(str(input.n)+"\\n")
    try:
        if input.hold:
            while not (base/f"release-read-{input.n}").exists():await asyncio.sleep(.01)
    except asyncio.CancelledError:
        (base/f"cancel-read-{input.n}").touch();raise
    return {"n":input.n,"length":len(input.text)}
@module.action(effects=["read"],callers=["user"])
async def native_user_only_fixture(input:ReadFixtureInput,call:Call)->dict[str,int]:
    "Original permission declaration denies any module-origin call."
    Path(__file__).with_name("denied-marker").touch()
    return {"n":input.n}
@module.stream(cursor=True)
async def native_read_stream_fixture(params:ReadFixtureInput,call:Call,cursor=None)->AsyncIterator[dict[str,int]]:
    "Synthetic original cursor stream, preserve repeated items and unsubscribe."
    base=Path(__file__).parent
    with (base/f"stream-{params.n}").open("a") as f:
        f.write(json.dumps({"cursor":cursor,"origin":call.caller.origin,"module":call.caller.module})+"\\n")
    try:
        yield {"n":params.n,"step":1},{"next":params.n}
        if not params.hold:
            yield {"n":params.n,"step":1},{"next":params.n}
        else:
            while not (base/f"release-stream-{params.n}").exists():await asyncio.sleep(.01)
            yield {"n":params.n,"step":2},{"next":params.n+1}
        await asyncio.Event().wait()
    except asyncio.CancelledError:
        (base/f"cancel-stream-{params.n}").touch();raise
'''
CONSUMER='''
class ReadForwardInput(Model):
    target:str
    n:int
    hold:bool=False
    cursor:dict|None=None
    denied:bool=False
@module.action(effects=["read"])
async def native_module_read_forward(input:ReadForwardInput,call:Call)->dict[str,int]:
    "Actual original SDK module call to declared read action."
    return await CTX.call(input.target+(".native_user_only_fixture" if input.denied else ".native_read_fixture"),{"n":input.n,"hold":input.hold})
@module.action(effects=["read"])
async def native_module_stream_forward(input:ReadForwardInput,call:Call)->dict:
    "Actual original SDK cursor subscription, stop after repeated items."
    stream=await CTX.subscribe(input.target+".native_read_stream_fixture",{"n":input.n,"hold":input.hold},cursor=input.cursor)
    items=[]
    try:
        async for item in stream:
            items.append(item)
            if len(items)==2:return {"items":items,"cursor":stream.cursor}
    finally:
        await stream.close()
    return {"items":items,"cursor":stream.cursor}
'''
def fixture():
    f,base,late=setup_fixture(triple=True,recorded_waiting=True,module_read=True)
    for name,dir in (("echo",base),("late",late)):
        path=dir/"entry.py";path.write_text(path.read_text()+PROVIDER);write_contract(f.official/name)
    path=f.official/"consumer/backend/entry.py";path.write_text(path.read_text()+CONSUMER);write_contract(f.official/"consumer")
    return f,base,late
def no_logs(p):
    for records in (p.host.calls.recent_calls,p.host.calls.open.values()):
        assert not any(any(x.get("capability","").endswith("."+n) for n in (READ,STREAM,"native_user_only_fixture")) for x in records)
async def invoke(a,req,target,n,kind=1,**kw):
    await send(a,{"t":"call","id":req,"cap":"consumer.native_module_read_forward" if kind==1 else "consumer.native_module_stream_forward"},{"target":target,"n":n,**kw})
async def normal(waiting):
    f,echo,late_base=fixture()
    try:
        async with actual(f,True) as p:
            r=p.host.router;g=r.native_send;prom=r.native_promotion
            async with await authenticated(p) as a:
                await recv(a)
                target="late" if waiting else "echo";base=late_base if waiting else echo
                process=await start_late(p) if waiting else p.process("echo")
                ep=process.endpoint;conn=ep.framing;pumps=[]
                deliver=ep.deliver;pump=conn.pump_accepted_frame
                def track(env,body=b""):
                    assert not (env.get("t") in ("call","sub") and env.get("cap") in (target+"."+READ,target+"."+STREAM) and env.get("from",{}).get("module")=="consumer"),"duplicate legacy delivery"
                    return deliver(env,body)
                ep.deliver=track
                def observed(size):
                    snap=g._versioned_snapshot(conn.registry_key)
                    if snap[3]:
                        rows=r.native_calls.records.values() if snap[3]==1 else r.native_streams.records.values()
                        row=next(x for x in rows if x.ticket==snap[4]);value=row.call if snap[3]==1 else row.stream
                        if value.capability in (target+"."+READ,target+"."+STREAM):
                            assert value.origin.module=="consumer" and row.provider==conn.registry_key
                            assert row.origin==r.native_registry.key(value.origin)
                            pumps.append((snap[3],row.host_id))
                    return pump(size)
                conn.pump_accepted_frame=observed
                initial=(g.module_read_commits,prom.module_read_commits)
                cursor={"token":"start","position":7}
                if waiting:
                    await invoke(a,"denied-while-starting",target,3,denied=True)
                    await reply(a,"denied-while-starting","permission_denied")
                    assert not r.native_waiting.records and not (base/"denied-marker").exists()
                    no_logs(p)
                await invoke(a,"read",target,1)
                if waiting:await queued(p,1)
                else:assert await reply(a,"read")=={"n":1,"length":0}
                await invoke(a,"stream",target,2,2,cursor=cursor)
                if waiting:
                    await queued(p,2);assert not (base/"read-1").exists() and not (base/"stream-2").exists()
                    (base/"admit").touch();await p.ready("late")
                    assert await reply(a,"read")=={"n":1,"length":0}
                assert await reply(a,"stream")=={"items":[{"n":2,"step":1}]*2,"cursor":{"next":2}}
                await until(lambda:(base/"cancel-stream-2").exists())
                assert json.loads((base/"read-1").read_text())=={"origin":"module","module":"consumer"}
                assert [json.loads(x) for x in (base/"stream-2").read_text().splitlines()]==[{"cursor":cursor,"origin":"module","module":"consumer"}]
                assert [k for k,_ in pumps]==[1,2] and len(set(h for k,h in pumps))==2,pumps
                assert (g.module_read_commits-initial[0],prom.module_read_commits-initial[1])==((0,2) if waiting else (2,0)),(initial,g.module_read_commits,prom.module_read_commits)
                assert r.native_recorded.pending is None;no_logs(p)
                before=(g.module_read_commits,prom.module_read_commits)
                await invoke(a,"denied",target,3,denied=True);await reply(a,"denied","permission_denied")
                assert not (base/"denied-marker").exists() and before==(g.module_read_commits,prom.module_read_commits)
                no_logs(p);await no_frame(a)
                print("PASS actual original authenticated module READ+cursor",("waiting" if waiting else "direct"),"exact shared tagged FIFOs, actual original caller+cursor/repeated items/unsubscribe, denied original caller no marker/CallLog",flush=True)
    finally:f.close()
async def cancellation(waiting,kind):
    f,echo,late_base=fixture()
    try:
        async with actual(f,True) as p:
            r=p.host.router;g=r.native_send;prom=r.native_promotion
            async with await authenticated(p) as a:
                await recv(a);target="late" if waiting else "echo";base=late_base if waiting else echo
                process=await start_late(p) if waiting else p.process("echo")
                await invoke(a,"cancel",target,10,kind,hold=True,cursor={"test":1})
                cap=target+"."+(READ if kind==1 else STREAM)
                if waiting:
                    await queued(p,1);row=next(x for x in r.native_waiting.records.values() if x.item.module=="late")
                    assert row.item.origin.module=="consumer"
                else:await until(lambda:(base/(("read-" if kind==1 else "stream-")+"10")).exists())
                # Actual authenticated outer cancellation propagates through
                # original SDK's request.cancel or Subscription.close.
                await send(a,{"t":"cancel","id":"cancel"})
                h,b=await recv(a);assert h["id"]=="cancel" and h["t"]=="error" and h["err"]["code"]=="cancelled",h
                if waiting:
                    await queued(p,0);(base/"admit").touch();await p.ready("late")
                    assert not (base/(("read-" if kind==1 else "stream-")+"10")).exists()
                else:await until(lambda:(base/(("cancel-read-" if kind==1 else "cancel-stream-")+"10")).exists())
                # Handler creates its cancellation marker before SDK terminal
                # frame/reply reaches the Host. Await exact original retirement.
                await until(lambda:not any(x.capability==cap for x in (*r.calls.values(),*r.subscriptions.values())))
                no_logs(p);await no_frame(a)
                print("PASS actual original SDK cancel propagation",("waiting" if waiting else "direct"),kind,"exact pending removed/no marker, or active original cancel/unsubscribe marker once; no log",flush=True)
    finally:f.close()

async def restart():
    f,echo,_=fixture()
    try:
        async with actual(f,True) as p:
            r=p.host.router;g=r.native_send;prom=r.native_promotion
            async with await authenticated(p) as a:
                await recv(a);ep=p.process("echo").endpoint;old=p.process("echo").process
                old_key=r.native_registry.key(ep);initial=(g.module_read_commits,prom.module_read_commits)
                await invoke(a,"resume","echo",21,2,hold=True,cursor={"start":21})
                path=echo/"stream-21"
                await until(lambda:path.exists() and len(path.read_text().splitlines())==1)
                row=next(x for x in r.native_streams.records.values() if x.stream.capability=="echo."+STREAM)
                # Wait for actual original SDK first item delivery before kill.
                await asyncio.sleep(.15)
                ids=ownership(p,"echo",True);owned=[identity(pid) for pid in ids]
                os.kill(ids[1],signal.SIGKILL)
                await until(lambda:p.process("echo").process is not old and p.process("echo").state=="ready",15);await gone(owned)
                h,b=await recv(a,10);assert h["id"]=="resume" and h["t"]=="result",h
                assert b=={"items":[{"n":21,"step":1}]*2,"cursor":{"next":21}},b
                assert [json.loads(x) for x in path.read_text().splitlines()]==[
                    {"cursor":{"start":21},"origin":"module","module":"consumer"},
                    {"cursor":{"next":21},"origin":"module","module":"consumer"}]
                assert r.native_registry.key(p.process("echo").endpoint)>old_key
                assert row.host_id not in r.subscriptions and not r.native_streams.poisoned
                assert (g.module_read_commits+prom.module_read_commits)-(initial[0]+initial[1])>=2
                no_logs(p);await no_frame(a)
                print("PASS actual module stream provider SIGKILL; original SDK explicitly opens new subscription at received cursor on new generation; exact two source observations, old host ID retired, no native replay",flush=True)
    finally:f.close()

async def stale_scope(kind):
    f,echo,base=fixture()
    try:
        async with actual(f,True) as p:
            r=p.host.router;g=r.native_send;prom=r.native_promotion;original=r.resolve;seen=[]
            target="late."+ (READ if kind==1 else STREAM)
            def resolve(cap,caller,k):
                route=original(cap,caller,k)
                if cap==target:seen.append(route)
                return route
            r.resolve=resolve
            async with await authenticated(p) as a:
                await recv(a);await start_late(p);initial=prom.module_read_commits
                await invoke(a,"stale","late",30,kind,hold=True,cursor={"old":1});await queued(p,1)
                assert len(seen)==1
                seen[0].effects=("write",)
                (base/"admit").touch();await p.ready("late")
                await reply(a,"stale","unavailable","not_started")
                assert not (base/"read-30").exists() and not (base/"stream-30").exists()
                assert prom.module_read_commits==initial and not r.native_waiting.poisoned
                no_logs(p);await no_frame(a)
                print("PASS actual module pending",kind,"original authorized route mutated, fail closed known not_started, no marker/record/legacy fallback",flush=True)
    finally:f.close()

async def ambiguity(waiting,kind,case):
    f,echo,late_base=fixture()
    try:
        async with actual(f,True) as p:
            r=p.host.router;g=r.native_send;prom=r.native_promotion;lib=g.lib
            async with await authenticated(p) as a:
                await recv(a);target="late" if waiting else "echo";base=late_base if waiting else echo
                process=await start_late(p) if waiting else p.process("echo");conn=process.endpoint.framing
                origin=p.process("consumer").endpoint;orig=origin.deliver;inner=[];calls=[]
                def deliver(env,body=b""):
                    if env.get("t")=="error" and env.get("err",{}).get("execution") in ("unknown","not_started"):
                        inner.append(env)
                    return orig(env,body)
                origin.deliver=deliver
                if waiting:
                    await invoke(a,"bad",target,40,kind,hold=True,cursor={"bad":1});await queued(p,1)
                    row=next(x for x in r.native_waiting.records.values() if x.item.module=="late")
                    name="talyx_runtime_promote_read_commit";real=getattr(lib,name)
                    def fault(h,plan,now,out):
                        calls.append(plan)
                        if case=="post":assert real(h,plan,now,out)==1
                        return 1 if case=="pre" else -1
                    with patch.object(lib,name,fault):
                        (base/"admit").touch()
                        h,b=await recv(a,10)
                else:
                    name="talyx_runtime_read_send";real=getattr(lib,name)
                    def fault(h,k,t,o,pkey,request,*args):
                        calls.append(t)
                        if case=="post":assert real(h,k,t,o,pkey,request,*args)==1
                        return 1 if case=="pre" else -1
                    with patch.object(lib,name,fault):
                        await invoke(a,"bad",target,40,kind,hold=True,cursor={"bad":1})
                        h,b=await recv(a,10)
                assert h["id"]=="bad" and h["t"]=="error" and h["err"]["execution"]=="unknown",h
                assert calls and inner and any(x["err"]["execution"]=="unknown" for x in inner),inner
                assert conn.is_closing() and not (base/"read-40").exists() and not (base/"stream-40").exists()
                assert (r.native_calls.poisoned if kind==1 else r.native_streams.poisoned)
                no_logs(p);await no_frame(a)
                print("PASS actual module",("waiting" if waiting else "direct"),kind,case,"forged/lost FIFO ACK: exact current unknown, old owner closed before pump, no marker/log/replay",flush=True)
    finally:f.close()

async def pressure(waiting,kill=False):
    f,echo,late_base=fixture()
    target="late" if waiting else "echo";base=late_base if waiting else echo
    path=base/"entry.py"
    if waiting:
        src=path.read_text().replace('    READY["at"] = time.time()', """    transport=ctx.process.writer.transport
    transport.pause_reading()
    asyncio.get_running_loop().call_later(4,transport.resume_reading)
    READY["at"] = time.time()""")
    else:
        src=path.read_text()+"""
@module.action(effects=["read"])
async def native_pause_module_read(input:Empty,call:Call)->Empty:
    "Pause actual disposable SDK reader."
    tr=CTX.process.writer.transport
    tr.pause_reading()
    asyncio.get_running_loop().call_later(4,tr.resume_reading)
    return {}
"""
    path.write_text(src);write_contract(f.official/target)
    path=f.official/"consumer/backend/entry.py"
    path.write_text(path.read_text()+"""
class ReadFanout(Model):
    target:str
    count:int
    size:int
@module.action(effects=["read"])
async def native_module_read_fanout(input:ReadFanout,call:Call)->dict:
    "Actual original SDK concurrent read fanout."
    async def one(n):
        try:
            value=await CTX.call(input.target+".native_read_fixture",{"n":n,"text":"X"*input.size})
            return {"n":n,"ok":True,"value":value}
        except Exception as exc:
            return {"n":n,"ok":False,"error":exc.to_dict()}
    return {"rows":await asyncio.gather(*(one(n) for n in range(input.count)))}
""");write_contract(f.official/"consumer")
    try:
        async with actual(f,True) as p:
            r=p.host.router;g=r.native_send;prom=r.native_promotion
            async with await authenticated(p) as a:
                await recv(a);process=await start_late(p) if waiting else p.process(target);conn=process.endpoint.framing
                if not waiting:await p.call("echo.native_pause_module_read")
                initial=g.module_read_commits+prom.module_read_commits
                count=12 if kill else 56
                await send(a,{"t":"call","id":"fanout","cap":"consumer.native_module_read_fanout"},{"target":target,"count":count,"size":1024*1024})
                if waiting:
                    await queued(p,count);assert not (base/"read-order").exists()
                    (base/"admit").touch();await p.ready("late")
                if kill:
                    await until(lambda:g.module_read_commits+prom.module_read_commits-initial==count,4)
                    await until(lambda:0<conn._counts()[1]<conn._counts()[2],2)
                    pending,allocated=conn._counts()[1:];old=process.process
                    ids=ownership(p,target,True);owned=[identity(pid) for pid in ids]
                    os.kill(ids[1],signal.SIGKILL)
                    h,b=await recv(a,25);assert h["t"]=="result" and h["id"]=="fanout",h
                    rows=b["rows"];assert len(rows)==count and all(not x["ok"] and x["error"]["execution"]=="unknown" and x["error"]["code"]=="provider_restarted" for x in rows),rows
                    await until(lambda:p.process(target).process is not old and p.process(target).state=="ready",15);await gone(owned)
                    assert conn.is_closing() and not (base/"read-order").exists()
                    print("PASS actual",("waiting" if waiting else "direct"),"12 accepted module reads actual provider SIGKILL partial",allocated-pending,"pending",pending,"unknown once, no marker/CallLog/replay",flush=True)
                else:
                    h,b=await recv(a,30);assert h["t"]=="result" and h["id"]=="fanout",h
                    rows=b["rows"];assert len(rows)==count
                    ok=[x["n"] for x in rows if x["ok"]];refused=[x["n"] for x in rows if not x["ok"]]
                    assert ok and refused and all(x["error"]["execution"]=="not_started" and x["error"]["effects"]=="none" for x in rows if not x["ok"]),rows
                    assert all(x["value"]=={"n":x["n"],"length":1024*1024} for x in rows if x["ok"])
                    seen=[int(x) for x in (base/"read-order").read_text().splitlines()]
                    assert seen==ok and not any((base/f"read-{n}").exists() for n in refused),(seen,ok,refused)
                    assert g.module_read_commits+prom.module_read_commits-initial==len(ok)
                    assert 30*1024*1024<conn.metrics["max_allocated"]<=32*1024*1024
                    print("PASS actual",("waiting" if waiting else "direct"),"56x1MiB module reads admitted",len(ok),"FIFO full not_started",len(refused),"max",conn.metrics["max_allocated"],"exact ordered markers/no refused marker or log",flush=True)
                assert not r.native_waiting.records and not r.native_waiting.poisoned and not r.native_calls.poisoned
                no_logs(p);await no_frame(a)
    finally:f.close()

async def expiry():
    f,echo,base=fixture()
    try:
        async with actual(f,True) as p:
            r=p.host.router;prom=r.native_promotion
            async with await authenticated(p) as a:
                await recv(a);await start_late(p);before=prom.module_read_commits
                await invoke(a,"expire-call","late",50,1);await queued(p,1)
                await invoke(a,"expire-stream","late",51,2,cursor={"late":51});await queued(p,2)
                replies={}
                for _ in range(2):
                    h,b=await recv(a,35);replies[h["id"]]=h
                assert set(replies)=={"expire-call","expire-stream"}
                assert all(h["t"]=="error" and h["err"]["code"]=="unavailable" for h in replies.values()),replies
                assert not r.native_waiting.records and before==prom.module_read_commits
                (base/"admit").touch();await p.ready("late")
                assert not (base/"read-50").exists() and not (base/"stream-51").exists()
                await invoke(a,"fresh","late",52);assert await reply(a,"fresh")=={"n":52,"length":0}
                no_logs(p);await no_frame(a)
                print("PASS actual 30-second module READ and cursor waiting expiry, no stale marker/no log, fresh authorized direct SDK read",flush=True)
    finally:f.close()

async def wrong_generation(kind):
    f,base,_=fixture()
    try:
        async with actual(f,True) as p:
            r=p.host.router;g=r.native_send;name="talyx_runtime_read_send";real=getattr(g.lib,name);seen=[]
            def wrong(h,k,t,o,provider,request,*args):
                # Actual selected direct call must reject a foreign origin
                # even though provider is live. Exact native state unchanged.
                assert k==kind
                result=real(h,k,t,65536,provider,request,*args)
                assert result==-1;seen.append((o,provider));return result
            async with await authenticated(p) as a:
                await recv(a)
                with patch.object(g.lib,name,wrong):
                    await invoke(a,"wrong","echo",60,kind,cursor={"wrong":60})
                    await reply(a,"wrong","unavailable","not_started")
                assert len(seen)==1 and not (base/"read-60").exists() and not (base/"stream-60").exists()
                assert not r.native_calls.poisoned and not r.native_streams.poisoned
                await invoke(a,"fresh","echo",61,kind,cursor={"fresh":61})
                result=await reply(a,"fresh")
                assert result==({"n":61,"length":0} if kind==1 else {"items":[{"n":61,"step":1}]*2,"cursor":{"next":61}})
                no_logs(p);await no_frame(a)
                print("PASS actual module direct",kind,"foreign origin generation rejected known not_started, no marker/log, fresh exact original SDK works",flush=True)
    finally:f.close()

async def prepare_cancel(kind):
    f,_,base=fixture()
    try:
        async with actual(f,True) as p:
            r=p.host.router;g=r.native_send;prom=r.native_promotion;name="talyx_runtime_promote_read_prepare";real=getattr(g.lib,name)
            async with await authenticated(p) as a:
                await recv(a);await start_late(p);before=prom.module_read_commits
                await invoke(a,"cancel-prepare","late",70,kind,cursor={"cancel":70});await queued(p,1)
                row=next(x for x in r.native_waiting.records.values() if x.item.module=="late");seen=[]
                def cancel(h,*args):
                    plan=real(h,*args);assert plan
                    req={"t":"cancel","id":row.item.origin_id} if kind==1 else {"t":"unsub","sub":row.item.origin_id}
                    r.receive(row.item.origin,req,b"");seen.append(plan);return plan
                with patch.object(g.lib,name,cancel):
                    (base/"admit").touch()
                    await reply(a,"cancel-prepare","cancelled","not_started")
                assert seen and before==prom.module_read_commits and not r.native_waiting.records
                assert not r.native_waiting.poisoned and not r.native_calls.poisoned and not r.native_streams.poisoned
                assert not (base/"read-70").exists() and not (base/"stream-70").exists()
                no_logs(p);await no_frame(a)
                print("PASS actual module pending",kind,"reentrant actual authenticated cancel/unsubscribe during native unused plan, exact no FIFO/marker/CallLog",flush=True)
    finally:f.close()

async def main():
    assert ctypes.CDLL(None).prctl(36,1,0,0,0)==0
    if "--preflight" in sys.argv:
        for kind in (1,2):await wrong_generation(kind);await prepare_cancel(kind)
        return
    if "--pressure" in sys.argv:
        await pressure(False);await pressure(True);await pressure(True,True);return
    if "--expiry" in sys.argv:
        await expiry();return
    if "--faults" in sys.argv:
        for waiting in (False,True):
            for kind in (1,2):
                for case in ("pre","post"):await ambiguity(waiting,kind,case)
        return
    if "--lifecycle" in sys.argv:
        for waiting in (False,True):
            for kind in (1,2):await cancellation(waiting,kind)
        await restart();await stale_scope(1);await stale_scope(2);return
    await normal(False);await normal(True)
if __name__=="__main__":asyncio.run(main())
