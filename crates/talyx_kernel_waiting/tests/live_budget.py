"""Actual original SDK fixture aggregate outbound budget sweep and exact barriers."""
import asyncio,ctypes,json,os,signal,statistics,sys,time
from contextlib import AsyncExitStack
from unittest.mock import patch
from live_calls import actual,authenticated,reply,until,send,recv,no_frame,ownership,identity,gone
from live_promotion import start_late,queued
from live_resources import multi_fixture,Diagnostic
from tests.platform.harness import write_contract
from live_streams import ack
from talyx_sdk.errors import ContractError
from kernel.native_runtime import AggregateQueueUnavailable
import orjson
M=1024*1024
HEADROOM=M
EXTRA_PROVIDER='''
@module.action(effects=["write","delete"])
async def native_resource_legacy(input:ResourceLarge,call:Call)->dict[str,int]:
    "Actual original nonselected effect branch, marker only disposable."
    Path(__file__).with_name("legacy-marker").touch()
    return {"n":input.n,"length":len(input.text)}
from collections.abc import AsyncIterator
@module.stream()
async def native_resource_large_stream(params:ResourceLarge,call:Call)->AsyncIterator[dict[str,int]]:
    "Actual original large input stream marker fixture."
    Path(__file__).with_name("large-stream-marker").touch()
    yield {"n":params.n}
class BudgetReplySize(Model):
    size:int
@module.action(effects=["read"])
async def native_budget_large_reply(input:BudgetReplySize,call:Call)->dict[str,str]:
    "Actual large SDK result, marker only in disposable fixture."
    Path(__file__).with_name("large-reply-marker").touch()
    return {"text":"R"*input.size}
@module.action(effects=["read"])
async def native_budget_emit(input:BudgetReplySize,call:Call)->Empty:
    "Actual original SDK publication of a fixture event."
    await call.process.ctx.publish("pinged",{"text":"E"*input.size})
    return {}

'''
EXTRA_CONSUMER='''
class BudgetForward(Model):
    target:str
    n:int
    size:int
    legacy:bool=False
@module.action(effects=["write"])
async def native_budget_forward(input:BudgetForward,call:Call)->dict[str,int]:
    "Actual original module-origin recorded or legacy fixture call."
    action=".native_resource_legacy" if input.legacy else ".native_resource_write"
    return await CTX.call(input.target+action,{"n":input.n,"text":"X"*input.size})
class BudgetReplyForward(Model):
    size:int
@module.action(effects=["read"])
async def native_budget_reply_forward(input:BudgetReplyForward,call:Call)->dict[str,str]:
    "Actual original SDK read with large response."
    return await CTX.call("echo.native_budget_large_reply",{"size":input.size})
@module.action(effects=["read"])
async def native_budget_event_wait(input:Empty,call:Call)->dict:
    "Actual original SDK event subscription; first item or original terminal."
    sub=await CTX.subscribe("echo.pinged")
    try:
        async for item in sub:return item
    finally:
        await sub.close()
    return {}

'''
def fixture(limit):
    f,bases=multi_fixture(outbound_budget=(limit*M,HEADROOM))
    for m in bases:
        path=bases[m]/"entry.py";path.write_text(path.read_text()+EXTRA_PROVIDER);write_contract(f.official/m)
    path=f.official/"consumer/backend/entry.py";path.write_text(path.read_text()+EXTRA_CONSUMER);write_contract(f.official/"consumer")
    return f,bases
def state(p,label,strict=True):
    r=p.host.router;rt=r.native_registry.runtime;s=rt.budget_state();d=Diagnostic(p).snapshot(strict=strict)
    assert s["allocated"]==d["native"]["allocated"] and s["staged"]==d["native"]["promotion_frame"]+d["native"]["recorded_frame"]
    assert s["allocated"]+s["staged"]<=s["charged"]<=s["limit"]
    print("BUDGET",label,json.dumps({"budget":s,"host_memory":d["host_memory"],"decoder_capacity":d["native"]["decoder_capacity"],
          "python_pending":{k:v for k,v in d["python"].items() if k.startswith("waiting_")}},sort_keys=True),flush=True)
    return s
async def start_all(p,bases):
    await start_late(p);(bases["late"]/"admit").touch();await p.ready("late")
    await p.host.start_module(p.host.catalog.get("sample_ext"));await p.ready("sample_ext")
async def tail(w,label):
    times=[]
    for i in range(20):
        stamp=time.perf_counter();req=f"{label}-{i}"
        await send(w,{"t":"call","id":req,"cap":"consumer.native_resource_tail"},{"n":i});assert await reply(w,req)=={"n":i}
        times.append((time.perf_counter()-stamp)*1000)
    ordered=sorted(times);print("TAIL",label,json.dumps({"count":20,"p50_ms":statistics.median(times),"p95_ms":ordered[18],"max_ms":ordered[-1]}),flush=True)
async def forward(w,req,target,n,size,legacy=False):
    await send(w,{"t":"call","id":req,"cap":"consumer.native_budget_forward"},{"target":target,"n":n,"size":size,"legacy":legacy})
async def sweep(limit,kill=False):
    f,bases=fixture(limit)
    try:
        async with actual(f,True) as p:
            await start_all(p,bases)
            r=p.host.router;g=r.native_send;nr=r.native_recorded
            targets=("echo","late","sample_ext");conns={m:p.process(m).endpoint.framing for m in targets}
            async with AsyncExitStack() as stack:
                windows={m:await stack.enter_async_context(await authenticated(p)) for m in targets}
                healthy=await stack.enter_async_context(await authenticated(p));probe=await stack.enter_async_context(await authenticated(p))
                for w in (*windows.values(),healthy,probe):await recv(w)
                await tail(healthy,f"{limit}-baseline");state(p,f"{limit}-baseline")
                for m in targets:await p.call(m+".native_resource_pause",{"seconds":20})
                count=56;blob="X"*M;results={m:{} for m in targets}
                initial=g.commits+g.refusals;before_budget_refusals=g.budget_refusals
                async def collect(m):
                    for _ in range(count):
                        h,b=await recv(windows[m],35);assert h["id"] not in results[m];results[m][h["id"]]=(h,b)
                readers=[asyncio.create_task(collect(m)) for m in targets]
                # Round-robin genuine authenticated requests, no fabricated rows.
                for n in range(count):
                    await asyncio.gather(*(send(windows[m],{"t":"call","id":f"{m}-{n}","cap":m+".native_resource_page"},{"n":n,"text":blob}) for m in targets))
                await until(lambda:g.commits+g.refusals-initial>=count*len(targets),8)
                peak=state(p,f"{limit}-peak")
                assert all(peak["owners"][c.registry_key]>0 for c in conns.values())
                assert peak["allocated"]>30*M and peak["charged"]<=limit*M
                if limit<96:assert g.budget_refusals>before_budget_refusals
                await tail(healthy,f"{limit}-healthy-pressure")
                assert all(c._counts()[1]>0 for c in conns.values())
                if limit==48:
                    # The selected original recorded write must refuse before
                    # original record; the genuine legacy write records then
                    # raw aggregate enqueue refuses exactly that new frame.
                    c=conns["echo"];before=state(p,"48-before-refusals")
                    assert before["limit"]-before["charged"]<M and c._counts()[2]<29*M
                    previous_nr=nr.budget_refusals
                    await forward(probe,"recorded-full","echo",900,2*M)
                    await reply(probe,"recorded-full","unavailable","not_started")
                    assert nr.budget_refusals==previous_nr+1 and not (bases["echo"]/"resource-written").exists()
                    assert not any(x.get("capability")=="echo.native_resource_write" for x in p.host.calls.recent_calls)
                    before_raw=c.metrics.get("aggregate_refusals",0);old_conn=c.handle
                    await forward(probe,"legacy-full","echo",901,2*M,legacy=True)
                    await reply(probe,"legacy-full","unavailable","not_started")
                    assert c.metrics["aggregate_refusals"]==before_raw+1 and c.handle==old_conn and not (bases["echo"]/"legacy-marker").exists()
                    logs=[x for x in p.host.calls.recent_calls if x.get("capability")=="echo.native_resource_legacy"]
                    assert len(logs)==1
                    record=(await p.host.calls.lookup([logs[0]["callId"]]))[0]
                    assert record["ok"] is False and record["error"]=="unavailable",record
                    assert not r.native_calls.poisoned and not r.native_streams.poisoned
                    print("PASS real recorded aggregate refusal before CallLog; original genuine legacy raw refusal settles only its actual record known not_started and prior FIFO intact",flush=True)
                if kill:
                    c=conns["sample_ext"];old=p.process("sample_ext").process;key=c.registry_key
                    _,pending,allocated=c._counts();assert 0<pending<allocated
                    ids=ownership(p,"sample_ext",True);owned=[identity(pid) for pid in ids];os.kill(ids[1],signal.SIGKILL)
                    await until(lambda:c.is_closing(),10);after=state(p,f"{limit}-one-retired")
                    assert key not in after["owners"] and all(after["owners"][conns[m].registry_key]>0 for m in ("echo","late"))
                    await tail(healthy,f"{limit}-tail-after-retire")
                    await until(lambda:p.process("sample_ext").process is not old and p.process("sample_ext").state=="ready",15);await gone(owned)
                    print("PARTIAL",limit,allocated-pending,pending,flush=True)
                await asyncio.gather(*readers)
                for m in targets:
                    ok=[];refused=[];unknown=[]
                    for n in range(count):
                        h,b=results[m][f"{m}-{n}"]
                        if h["t"]=="result":assert b=={"n":n,"length":M};ok.append(n)
                        elif h["err"]["execution"]=="not_started":assert h["err"]["effects"]=="none";refused.append(n)
                        else:assert h["err"]["execution"]=="unknown";unknown.append(n)
                    assert refused or limit==96
                    if kill and m=="sample_ext":assert unknown and not ok and not (bases[m]/"resource-order").exists()
                    else:
                        assert ok and not unknown and [int(x) for x in (bases[m]/"resource-order").read_text().splitlines()]==ok
                    print("BUDGET_RESULT",limit,m,len(ok),len(refused),len(unknown),flush=True)
                await until(lambda:r.native_registry.runtime.budget_state()["allocated"]==0)
                drained=state(p,f"{limit}-drained")
                assert drained["staged"]==0 and drained["charged"]==len(drained["owners"])*HEADROOM
                assert not r.native_calls.poisoned and not r.native_streams.poisoned
                await tail(healthy,f"{limit}-tail-drained")
                print("PASS actual three slow native SDK aggregate budget",limit,"MiB, peak",peak["allocated"],"charged",peak["charged"],"aggregate refusals",g.budget_refusals-before_budget_refusals,"exact accepted/failed, healthy tail delivered, drained",flush=True)
    finally:f.close()

async def staged():
    f,bases=fixture(48)
    try:
        async with actual(f,True) as p:
            await start_all(p,bases);r=p.host.router;g=r.native_send;nr=r.native_recorded;rt=g.runtime;lib=rt.lib
            conns={m:p.process(m).endpoint.framing for m in ("echo","late","sample_ext")}
            async with AsyncExitStack() as stack:
                windows={m:await stack.enter_async_context(await authenticated(p)) for m in ("late","sample_ext")}
                probe=await stack.enter_async_context(await authenticated(p));other=await stack.enter_async_context(await authenticated(p))
                for w in (*windows.values(),probe):await recv(w)
                welcome,_=await recv(other);other_endpoint=p.host.sessions[welcome["session"]]
                for m in conns:await p.call(m+".native_resource_pause",{"seconds":20})
                blob="X"*M;n=0
                initial=g.commits+g.refusals
                while rt.budget_state()["charged"]<40*M:
                    assert n<55
                    await asyncio.gather(*(send(windows[m],{"t":"call","id":f"{m}-{n}","cap":m+".native_resource_page"},{"n":n,"text":blob}) for m in windows))
                    n+=1
                    await until(lambda:g.commits+g.refusals-initial==2*n,5)
                base=state(p,"staged-two-peer-before")
                assert 40*M<=base["charged"]<43*M and all(conns[m]._counts()[2]<25*M for m in windows)
                original=r.record;abort_seen=[]
                def abort(caller,cap,body,hid):
                    if cap=="echo.native_resource_write":
                        x=state(p,"staged-abort-held")
                        assert x["recorded"][0]==conns["echo"].registry_key and x["recorded"][1]>4*M
                        abort_seen.append(hid);raise ValueError("fixture before actual original record")
                    return original(caller,cap,body,hid)
                with patch.object(r,"record",abort):
                    await forward(probe,"record-abort","echo",910,4*M)
                    await reply(probe,"record-abort","unavailable","not_started")
                after=state(p,"staged-abort-released")
                assert abort_seen and not after["staged"] and after["charged"]<=base["charged"]
                assert not (bases["echo"]/"resource-written").exists() and not any(x.get("capability")=="echo.native_resource_write" for x in p.host.calls.recent_calls)
                seen=[];size_body=orjson.dumps({"n":911,"text":"Y"*6*M})
                def record(caller,cap,body,hid):
                    if cap=="echo.native_resource_write":
                        x=state(p,"staged-real-reservation")
                        assert x["recorded"][0]==conns["echo"].registry_key and x["recorded"][1]>4*M
                        before=dict(x);without=dict(x);usage=dict(x["usage"]);key=conns["echo"].registry_key
                        usage[key]-=x["recorded"][1];without["usage"]=usage
                        without["charged"]=x["charged"]-max(x["headroom"],x["usage"][key])+max(x["headroom"],usage[key])
                        target=conns["late"].registry_key
                        assert rt.budget_allows(without,target,len(size_body)+512)
                        assert not rt.budget_allows(x,target,len(size_body)+512)
                        counter=g.budget_refusals
                        # Actual original authenticated window subscription
                        # reenters during real record callback. No native fake
                        # row. It would fit absent the now-held reservation.
                        r.receive(other_endpoint,{"t":"sub","id":"reservation-denied","sub":"reservation-denied","cap":"late.native_resource_large_stream"},size_body)
                        assert g.budget_refusals==counter+1 and rt.budget_state()==before
                        seen.append(hid)
                    return original(caller,cap,body,hid)
                commit=lib.talyx_recorded_send_commit
                def transfer(h,plan,out):
                    before=rt.budget_state();size=before["recorded"][1];assert size>4*M
                    result=commit(h,plan,out);assert result==1
                    after=state(p,"staged-record-actual-transfer")
                    assert after["recorded"]==(0,0) and after["allocated"]==before["allocated"]+size and after["charged"]==before["charged"]
                    return result
                with patch.object(r,"record",record),patch.object(lib,"talyx_recorded_send_commit",transfer):
                    await forward(probe,"recorded","echo",912,4*M)
                    await ack(other,"reservation-denied","unavailable")
                    h,b=await recv(probe,30);assert h["t"]=="result" and h["id"]=="recorded" and b=={"n":912,"length":4*M}
                assert len(seen)==1 and not (bases["late"]/"large-stream-marker").exists() and (bases["echo"]/"resource-written").exists()
                rows=await p.host.calls.lookup(seen);assert len(rows)==1 and rows[0]["ok"] is True
                for m in windows:
                    received=[]
                    for _ in range(n):
                        h,b=await recv(windows[m],20);assert h["t"]=="result" and b["length"]==M;received.append(b["n"])
                    assert received==list(range(n))
                await until(lambda:rt.budget_state()["allocated"]==0)
                final=state(p,"staged-drained");assert final["staged"]==0 and final["charged"]==4*HEADROOM
                assert not r.native_calls.poisoned and not r.native_streams.poisoned
                print("PASS real private reservation blocks otherwise-fitting authentic reentrant stream, actual record abort releases, actual staged transfer exact charge unchanged; all prior peers drained/no replay",flush=True)
    finally:f.close()

async def pending():
    f,bases=fixture(8)
    try:
        async with actual(f,True) as p:
            r=p.host.router;g=r.native_send;prom=r.native_promotion;nr=r.native_recorded;rt=g.runtime
            late=await start_late(p)
            async with await authenticated(p) as fill,await authenticated(p) as w:
                await recv(fill);await recv(w)
                await p.call("echo.native_resource_pause",{"seconds":15})
                before=g.commits+g.refusals;blob="X"*M;count=20
                for i in range(count):await send(fill,{"t":"call","id":f"fill-{i}","cap":"echo.native_resource_page"},{"n":i,"text":blob})
                await until(lambda:g.commits+g.refusals-before==count,5)
                peak=state(p,"pending-pressure")
                assert peak["charged"]>7*M and g.budget_refusals>0
                # Both true original queued large calls exceed aggregate
                # headroom of the pending exact late owner; small ones fit.
                await send(w,{"t":"call","id":"big-user","cap":"late.native_resource_page"},{"n":100,"text":"X"*(4*M)})
                await queued(p,1)
                await forward(w,"big-recorded","late",101,4*M);await queued(p,2)
                await send(w,{"t":"call","id":"small-user","cap":"late.native_resource_page"},{"n":102})
                await queued(p,3)
                await forward(w,"small-recorded","late",103,64);await queued(p,4)
                before=state(p,"pending-four-original")
                assert before["staged"]==0
                orig_pre=rt.lib.talyx_runtime_promote_recorded_prepare;orig_commit=rt.lib.talyx_runtime_promote_recorded_commit
                receipts=[]
                def prepare(h,*args):
                    plan=orig_pre(h,*args);assert plan
                    out=args[-1];status=out[0];s=state(p,"pending-record-prepare-"+str(status))
                    if status==6:assert s["promotion"]==(0,0)
                    else:assert status==1 and s["promotion"][1]>0
                    receipts.append(status);return plan
                def commit(h,plan,now,out):
                    before=rt.budget_state();res=orig_commit(h,plan,now,out)
                    after=state(p,"pending-record-transfer-"+str(res),strict=False)
                    assert res in (1,6)
                    if res==1:assert after["promotion"]==(0,0) and after["recorded"][1]==before["promotion"][1] and before["charged"]==after["charged"]
                    else:assert after["staged"]==0 and before["charged"]==after["charged"]
                    return res
                with patch.object(rt.lib,"talyx_runtime_promote_recorded_prepare",prepare),patch.object(rt.lib,"talyx_runtime_promote_recorded_commit",commit):
                    (bases["late"]/"admit").touch();await p.ready("late")
                    results={}
                    for _ in range(4):
                        h,b=await recv(w,10);results[h["id"]]=(h,b)
                assert receipts==[6,1],receipts
                for key in ("big-user","big-recorded"):
                    h,b=results[key];assert h["t"]=="error" and h["err"]["execution"]=="not_started",h
                assert results["small-user"][1]=={"n":102,"length":0} and results["small-recorded"][1]=={"n":103,"length":64}
                assert prom.budget_refusals==2 and nr.commits==1
                marks=[int(x) for x in (bases["late"]/"resource-order").read_text().splitlines()]
                assert marks==[102] and (bases["late"]/"resource-written").exists()
                records=[x for x in p.host.calls.recent_calls if x.get("capability")=="late.native_resource_write"]
                assert len(records)==1 and p.host.calls.open.get(records[0]["callId"]) is None
                assert (await p.host.calls.lookup([records[0]["callId"]]))[0]["ok"] is True
                accepted=[];refused=[]
                for _ in range(count):
                    h,b=await recv(fill,25)
                    if h["t"]=="result":accepted.append(b["n"])
                    else:assert h["err"]["execution"]=="not_started";refused.append(h["id"])
                assert accepted and refused and accepted==[int(x) for x in (bases["echo"]/"resource-order").read_text().splitlines()]
                await until(lambda:rt.budget_state()["allocated"]==0);after=state(p,"pending-drained")
                assert after["staged"]==0 and after["charged"]==3*HEADROOM
                assert not r.native_waiting.poisoned and not r.native_calls.poisoned
                print("PASS actual pending user and recorded aggregate refusals waiting-only, small original headroom requests admitted, exact staged recorded transfer and one actual original log; prior slow peer preserved",flush=True)
    finally:f.close()

async def raw_delivery():
    from live_events import event_sub
    f,bases=fixture(48)
    try:
        async with actual(f,True) as p:
            await start_all(p,bases);r=p.host.router;g=r.native_send;rt=g.runtime
            async with AsyncExitStack() as stack:
                windows={m:await stack.enter_async_context(await authenticated(p)) for m in ("late","sample_ext")}
                probe=await stack.enter_async_context(await authenticated(p));other=await stack.enter_async_context(await authenticated(p))
                for w in (*windows.values(),probe):await recv(w)
                welcome,_=await recv(other);other_endpoint=p.host.sessions[welcome["session"]]
                for m in windows:await p.call(m+".native_resource_pause",{"seconds":20})
                blob="X"*M;n=0;initial=g.commits+g.refusals
                while rt.budget_state()["charged"]<40*M:
                    assert n<55
                    await asyncio.gather(*(send(windows[m],{"t":"call","id":f"{m}-{n}","cap":m+".native_resource_page"},{"n":n,"text":blob}) for m in windows))
                    n+=1;await until(lambda:g.commits+g.refusals-initial==2*n,5)
                base=state(p,"raw-result-event-two-peer")
                assert 40*M<=base["charged"]<43*M
                caller_conn=p.process("consumer").endpoint.framing;raw_before=caller_conn.metrics.get("aggregate_refusals",0)
                await send(probe,{"t":"call","id":"result-overbudget","cap":"consumer.native_budget_reply_forward"},{"size":12*M})
                await reply(probe,"result-overbudget","unavailable","unknown")
                assert (bases["echo"]/"large-reply-marker").exists()
                assert caller_conn.metrics["aggregate_refusals"]==raw_before+1 and caller_conn.handle and not r.native_calls.poisoned
                await event_sub(other,"watch","watch")
                await send(probe,{"t":"call","id":"event-overbudget","cap":"consumer.native_budget_event_wait"})
                await until(lambda:any(e.event.capability=="echo.pinged" and e.event.origin.module=="consumer" for e in r.native_events.records.values()))
                raw_before=caller_conn.metrics.get("aggregate_refusals",0)
                await send(other,{"t":"call","id":"publish","cap":"echo.native_budget_emit"},{"size":12*M})
                received=set()
                for _ in range(2):
                    h,b=await recv(other,15)
                    if h["t"]=="item":assert h["sub"]=="watch" and len(b["text"])==12*M and b["text"][:1]=="E";received.add("item")
                    else:assert h["t"]=="result" and h["id"]=="publish";received.add("result")
                assert received=={"item","result"}
                await reply(probe,"event-overbudget","unavailable","unknown")
                assert caller_conn.metrics["aggregate_refusals"]==raw_before+1 and not r.native_events.poisoned
                assert any(e.event.origin is other_endpoint for e in r.native_events.records.values())
                await send(other,{"t":"unsub","sub":"watch"})
                await until(lambda:not any(e.event.origin is other_endpoint for e in r.native_events.records.values()))
                state(p,"raw-result-event-failures")
                for m in windows:
                    received=[]
                    for _ in range(n):
                        h,b=await recv(windows[m],30);assert h["t"]=="result";received.append(b["n"])
                    assert received==list(range(n))
                await until(lambda:rt.budget_state()["allocated"]==0)
                state(p,"raw-result-event-drained")
                print("PASS genuine accepted large SDK result and actual event rejected raw budget; smaller exact unknown terminal reaches healthy SDK, independent original window event intact, no ledger poison and prior peers drain",flush=True)
    finally:f.close()

async def main():
    assert ctypes.CDLL(None).prctl(36,1,0,0,0)==0
    if "--raw" in sys.argv:await raw_delivery();return
    if "--pending" in sys.argv:await pending();return
    if "--staged" in sys.argv:await staged();await pending();return
    for value in (sys.argv[1:] or ["48","64","96"]):
        await sweep(int(value),int(value)==64)
if __name__=="__main__":asyncio.run(main())
