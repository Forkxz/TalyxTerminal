"""Disposable scalar diagnostic oracle, no Host/API/production admission changes."""
import asyncio,ctypes,gc,json,os,signal,sys,time,statistics
from pathlib import Path
from unittest.mock import patch
import orjson
from live_calls import actual,authenticated,reply,until,send,recv,no_frame,ownership,identity,gone
from live_runtime import pressure as bridge_pressure
from live_promotion import setup_fixture,start_late,queued
from tests.platform.harness import write_contract
from live_streams import ack,end
from live_events import event_sub

FIELDS=("abi","high","slots","live","retired",
        "waiting","waiting_cap_bytes","waiting_high","calls","calls_cap_bytes","calls_high",
        "streams","streams_cap_bytes","streams_high","events","events_cap_bytes","events_high",
        "socket_count","pending","allocated","frames","queue_raw_capacity","queue_descriptor_capacity",
        "decoder_pending","decoder_length","decoder_capacity","poisoned_sockets",
        "max_allocated","max_owner","max_pending","max_frames",
        "promotion_plan","promotion_frame","promotion_frame_capacity","promotion_clone_rows","promotion_clone_bytes",
        "recorded_plan","recorded_frame","recorded_frame_capacity","recorded_clone_rows","recorded_clone_bytes",
        "retirement_plan","retirement_clone_rows","retirement_clone_bytes")
SOCKET_FIELDS=FIELDS[18:27]
def rss():
    # Host process only; kernel TCP buffers and child worker RSS not included.
    result={}
    for line in Path("/proc/self/status").read_text().splitlines():
        if line.startswith(("VmRSS:","VmHWM:")):result[line.split(":")[0]+"_KiB"]=int(line.split()[1])
    try:
        for line in Path("/proc/self/smaps_rollup").read_text().splitlines():
            if line.startswith(("Pss:","Private_Dirty:")):result[line.split(":")[0]+"_KiB"]=int(line.split()[1])
    except OSError:pass
    return result
def closure(fn):
    return dict(zip(fn.__code__.co_freevars,(x.cell_contents for x in fn.__closure__ or ())))
def queued_python(q):
    raw=0;cursor_wire=0;scope_cursor=0;envelope_wire=0
    for row in q.records.values():
        action=closure(row.item.action)["action"]
        captures=closure(action);body=captures["body"];assert isinstance(body,bytes)
        raw+=len(body)
        env=captures.get("envelope")
        if env is not None:
            envelope_wire+=len(orjson.dumps(env))
            if "cursor" in env:cursor_wire+=len(orjson.dumps(env["cursor"]))
        scope=captures.get("read_scope")
        if scope is not None and scope.cursor is not None:scope_cursor+=len(scope.cursor)
    return {"waiting_body_wire_bytes":raw,"waiting_envelope_wire_bytes":envelope_wire,
            "waiting_cursor_wire_bytes_subset":cursor_wire,"waiting_read_scope_cursor_copy_bytes":scope_cursor}
class Diagnostic:
    def __init__(self,p):
        self.p=p;self.r=p.host.router;self.runtime=self.r.native_registry.runtime;lib=self.runtime.lib
        lib.talyx_runtime_resources_abi.argtypes=[];lib.talyx_runtime_resources_abi.restype=ctypes.c_uint32
        assert lib.talyx_runtime_resources_abi()==1
        lib.talyx_runtime_resources.argtypes=[ctypes.c_void_p,ctypes.POINTER(ctypes.c_uint64),ctypes.c_size_t]
        lib.talyx_runtime_resources.restype=ctypes.c_int32
        lib.talyx_runtime_resource_socket.argtypes=[ctypes.c_void_p,ctypes.c_uint64,ctypes.POINTER(ctypes.c_uint64),ctypes.c_size_t]
        lib.talyx_runtime_resource_socket.restype=ctypes.c_int32
    def snapshot(self,*,strict=True):
        r=self.r;reg=r.native_registry;rt=self.runtime;rt._owner()
        raw=(ctypes.c_uint64*len(FIELDS))();assert rt.lib.talyx_runtime_resources(rt.handle,raw,len(raw))==0
        x=dict(zip(FIELDS,raw));assert x["abi"]==1 and tuple(raw[1:5])==reg.inventory()
        sockets={};assert x["socket_count"]==rt.socket_count()==len(rt.sockets)
        for key,conn in rt.sockets.items():
            vals=(ctypes.c_uint64*9)();assert rt.lib.talyx_runtime_resource_socket(rt.handle,key,vals,len(vals))==0
            d=dict(zip(SOCKET_FIELDS,vals));sockets[key]=d
            assert 0<=d["pending"]<=d["allocated"]<=32*1024*1024 and d["frames"]<=4096
            assert d["queue_raw_capacity"]>=d["allocated"] and d["decoder_capacity"]>=d["decoder_length"]>=d["decoder_pending"]
            if not d["poisoned_sockets"] and key in reg.live:
                assert conn._counts()==(d["decoder_pending"],d["pending"],d["allocated"])
                endpoint=reg.live.get(key)
                if endpoint is not None and reg._row(endpoint).ready:
                    snap=r.native_send._versioned_snapshot(key)
                    assert snap[:3]==[d["pending"],d["allocated"],d["frames"]]
        for key in SOCKET_FIELDS:assert x[key]==sum(s[key] for s in sockets.values()),(key,x,sockets)
        assert x["max_allocated"]==max((s["allocated"] for s in sockets.values()),default=0)
        assert x["max_pending"]==max((s["pending"] for s in sockets.values()),default=0)
        assert x["max_frames"]==max((s["frames"] for s in sockets.values()),default=0)
        if x["max_allocated"]:assert sockets[x["max_owner"]]["allocated"]==x["max_allocated"]
        else:assert x["max_owner"]==0
        py={"weak_entries":len(reg.entries),"retirement_completed":len(r.native_retirement.completed),
            "registry_live":len(reg.live),"registry_slots":len(reg.slots),
            "registry_completed_set_shallow_bytes":sys.getsizeof(r.native_retirement.completed),
            "weak_entries_shallow_bytes":sys.getsizeof(reg.entries.data)}
        for name in ("waiting","calls","streams","events"):
            domain=getattr(r,"native_"+name);py[name]=len(domain.records)
            if strict and not domain.poisoned:
                assert x[name]==py[name]
                domain._snapshot(e.ticket for e in domain.records.values())
            if name!="waiting":
                py[name+"_used_ids"]=len(domain.used_host_ids)
                py[name+"_used_set_shallow_bytes"]=sys.getsizeof(domain.used_host_ids)
                py[name+"_used_string_bytes"]=sum(sys.getsizeof(h) for h in domain.used_host_ids)
        py.update(queued_python(r.native_waiting))
        assert x["promotion_frame_capacity"]>=x["promotion_frame"] and x["recorded_frame_capacity"]>=x["recorded_frame"]
        return {"native":x,"python":py,"sockets":sockets,"host_memory":rss()}
    def report(self,label,*,strict=True):
        row=self.snapshot(strict=strict)
        print("RESOURCE",label,json.dumps(row,sort_keys=True),flush=True);return row

EXTRA='''
@module.stream()
async def native_resource_once(params:Empty,call:Call)->AsyncIterator[dict[str,int]]:
    "One genuine resource-fixture item."
    yield {"sample":1}
@module.action(effects=["read"])
async def native_resource_emit(input:Number,call:Call)->Empty:
    "One real fixture publication."
    await CTX.publish("pinged",{"n":int(input.value)})
    return {}
'''
def add_churn(f,base):
    entry=base/"entry.py";entry.write_text(entry.read_text()+EXTRA);write_contract(f.official/"echo")
async def churn():
    samples=[];done=0
    async def observe(p,w,n,phase):
        nonlocal done
        r=p.host.router;d=Diagnostic(p)
        before=d.snapshot();used=before["python"];baseline=before["native"]
        # Genuine completed original call, finite SDK stream, original SDK event
        # publication and exact unsubscribe on one fixed live window.
        for i in range(64):
            req=f"measure-{done+i}"
            await send(w,{"t":"call","id":req,"cap":"echo.whoami"});assert (await reply(w,req))["pid"]==p.process("echo").endpoint.pid
            await send(w,{"t":"sub","id":req+"s","sub":req+"s","cap":"echo.native_resource_once"})
            await ack(w,req+"s");h,b=await recv(w);assert h["sub"]==req+"s" and b=={"sample":1};await end(w,req+"s")
            await event_sub(w,req+"e",req+"e")
            await send(w,{"t":"call","id":req+"emit","cap":"echo.native_resource_emit"},{"value":done+i})
            seen=set()
            for _ in range(2):
                h,b=await recv(w)
                if h["t"]=="item":assert h["sub"]==req+"e" and b=={"n":done+i};seen.add("item")
                else:assert h["t"]=="result" and h["id"]==req+"emit";seen.add("result")
            assert seen=={"item","result"}
            await send(w,{"t":"unsub","sub":req+"e"})
            await until(lambda:not any(x.origin_id==req+"e" for x in r.subscriptions.values()))
        done+=64
        after=d.report(f"churn-{n}-{phase}")
        for name,factor in (("calls",2),("streams",1),("events",1)):
            assert after["python"][name+"_used_ids"]-used[name+"_used_ids"]==64*factor
        assert after["native"]["live"]==baseline["live"] and after["native"]["retired"]==baseline["retired"]
        assert after["python"]["retirement_completed"]==after["native"]["retired"]
        assert after["native"]["calls"]==baseline["calls"] and after["native"]["streams"]==baseline["streams"] and after["native"]["events"]==baseline["events"]
        samples.append((n,after["host_memory"],after["native"]["retired"],after["python"]["calls_used_ids"]))
    await bridge_pressure(observe=observe,setup_extra=add_churn,owned=True)
    print("PASS fixed-live authenticated churn resource samples",len(samples),"actual completed operations per fixture",done,"call count",done*2,"stream/event",done,"first/last",samples[0],samples[-1],flush=True)

MULTI_PROVIDER="""
class ResourceLarge(Model):
    n:int
    text:str=""
class ResourcePause(Model):
    seconds:float
@module.action(effects=["read"])
async def native_resource_pause(input:ResourcePause,call:Call)->Empty:
    "Actual disposable SDK pauses its own reader for bounded test."
    transport=call.process.writer.transport
    transport.pause_reading()
    asyncio.get_running_loop().call_later(input.seconds,transport.resume_reading)
    return {}
@module.action(effects=["read"])
async def native_resource_page(input:ResourceLarge,call:Call)->dict[str,int]:
    "Actual original SDK read marker only in disposable fixture."
    with Path(__file__).with_name("resource-order").open("a") as file:file.write(str(input.n)+"\\n")
    return {"n":input.n,"length":len(input.text)}
@module.action(effects=["write"])
async def native_resource_write(input:ResourceLarge,call:Call)->dict[str,int]:
    "Actual original SDK synthetic recorded write marker in fixture."
    Path(__file__).with_name("resource-written").touch()
    return {"n":input.n,"length":len(input.text)}
"""
MULTI_CONSUMER="""
class ResourceTail(Model):
    n:int
@module.action(effects=["read"])
async def native_resource_tail(input:ResourceTail,call:Call)->dict[str,int]:
    "Healthy actual independent SDK tail read."
    return {"n":input.n}
@module.action(effects=["write"])
async def native_resource_recorded(input:ResourceTail,call:Call)->dict[str,int]:
    "Actual SDK module-origin recorded write while other peers are slow."
    return await CTX.call("echo.native_resource_write",{"n":input.n,"text":"X"*1024*1024})
"""
def multi_fixture(*,outbound_budget=None,receive_budget=None,batched_read_status=False,waiting_budget=None,bulk_receive=False):
    f,base,late=setup_fixture(triple=True,recorded_waiting=True,module_read=True,outbound_budget=outbound_budget,receive_budget=receive_budget,batched_read_status=batched_read_status,waiting_budget=waiting_budget,bulk_receive=bulk_receive)
    for name,dir in (("echo",base),("late",late)):
        path=dir/"entry.py";path.write_text(path.read_text()+MULTI_PROVIDER);write_contract(f.official/name)
    # Another exact existing fixture-approved module ID, not fake registry
    # enrollment. Original Host discovers this local disposable manifest,
    # launches official SDK process and authenticates real IPC.
    folder=f.official/"sample_ext";backend=folder/"backend";backend.mkdir(parents=True)
    (folder/"__init__.py").write_text("");(backend/"__init__.py").write_text("")
    manifest={"manifestVersion":5,"id":"sample_ext","name":"Resource fixture","version":"1.0.0",
              "description":"Disposable native resource fixture","entries":{"backend":"backend.entry"},"requires":{}}
    (folder/"talyx.module.json").write_text(json.dumps(manifest))
    (backend/"entry.py").write_text("from __future__ import annotations\nimport asyncio\nfrom pathlib import Path\nfrom talyx_sdk.declare import Model,Module\nfrom talyx_sdk.process import Call\nmodule=Module('sample_ext')\nclass Empty(Model):pass\n"+MULTI_PROVIDER)
    write_contract(folder)
    entry=f.official/"consumer/backend/entry.py";entry.write_text(entry.read_text()+MULTI_CONSUMER);write_contract(f.official/"consumer")
    return f,{"echo":base,"late":late,"sample_ext":backend}
async def multi():
    from contextlib import AsyncExitStack
    f,bases=multi_fixture()
    try:
        async with actual(f,True) as p:
            late=await start_late(p);(bases["late"]/"admit").touch();await p.ready("late")
            await p.host.start_module(p.host.catalog.get("sample_ext"));await p.ready("sample_ext")
            r=p.host.router;g=r.native_send;nr=r.native_recorded;d=Diagnostic(p)
            targets=("echo","late","sample_ext")
            conns={m:p.process(m).endpoint.framing for m in targets};keys={m:c.registry_key for m,c in conns.items()}
            assert d.snapshot()["native"]["socket_count"]==4
            async with AsyncExitStack() as stack:
                windows={m:await stack.enter_async_context(await authenticated(p)) for m in targets}
                healthy=await stack.enter_async_context(await authenticated(p));recorded=await stack.enter_async_context(await authenticated(p))
                for w in (*windows.values(),healthy,recorded):await recv(w)
                async def tail(label):
                    times=[]
                    for i in range(20):
                        req=f"{label}-{i}";t=time.perf_counter()
                        await send(healthy,{"t":"call","id":req,"cap":"consumer.native_resource_tail"},{"n":i})
                        assert await reply(healthy,req)=={"n":i}
                        times.append((time.perf_counter()-t)*1000)
                    sort=sorted(times)
                    print("TAIL",label,json.dumps({"count":len(times),"p50_ms":statistics.median(times),"p95_ms":sort[18],"max_ms":sort[-1]}),flush=True)
                await tail("baseline")
                baseline=d.report("multi-baseline")
                for m in targets:await p.call(m+".native_resource_pause",{"seconds":20})
                count=56;blob="X"*1024*1024;results={m:{} for m in targets}
                async def issue(m):
                    for n in range(count):await send(windows[m],{"t":"call","id":f"{m}-{n}","cap":m+".native_resource_page"},{"n":n,"text":blob})
                async def collect(m):
                    for _ in range(count):
                        h,b=await recv(windows[m],35);assert h["id"] not in results[m]
                        results[m][h["id"]]=(h,b)
                readers=[asyncio.create_task(collect(m)) for m in targets]
                await asyncio.gather(issue("late"),issue("sample_ext"))
                await until(lambda:all(c._counts()[2]>30*1024*1024 for m,c in conns.items() if m!="echo"),5)
                two=d.report("multi-two-peers")
                assert two["native"]["allocated"]>60*1024*1024
                staged=[];original=r.record
                def record(caller,cap,body,hid):
                    if cap=="echo.native_resource_write":
                        t=nr.pending;assert t is not None and t.row.call.record_phase=="unsent"
                        envelope={"t":"call","id":hid,"cap":cap,"from":caller}
                        head,encoded=conns["echo"].prepare_frame(envelope,body)
                        x=d.report("multi-real-record-staged")
                        assert x["native"]["recorded_plan"]==1 and x["native"]["recorded_frame"]==8+len(head)+len(encoded)
                        assert x["native"]["allocated"]>=60*1024*1024
                        staged.append(x)
                    return original(caller,cap,body,hid)
                with patch.object(r,"record",record):
                    await send(recorded,{"t":"call","id":"record","cap":"consumer.native_resource_recorded"},{"n":999})
                    await until(lambda:len(staged)==1,5)
                await issue("echo")
                await until(lambda:all(c._counts()[2]>30*1024*1024 for c in conns.values()),5)
                peak=d.report("multi-three-peers")
                assert peak["native"]["allocated"]>90*1024*1024 and peak["native"]["recorded_frame"]==0
                await tail("three-slow-peers")
                assert all(c._counts()[1]>0 for c in conns.values())
                old=p.process("sample_ext").process;ids=ownership(p,"sample_ext",True);owned=[identity(pid) for pid in ids]
                pending,allocated=conns["sample_ext"]._counts()[1:];assert 0<pending<allocated
                os.kill(ids[1],signal.SIGKILL)
                await until(lambda:conns["sample_ext"].is_closing(),10)
                after=d.report("multi-one-retired")
                assert keys["sample_ext"] not in after["sockets"] and all(keys[m] in after["sockets"] for m in ("echo","late"))
                assert all(after["sockets"][keys[m]]["pending"]>0 for m in ("echo","late"))
                await tail("after-one-retired")
                await asyncio.gather(*readers)
                assert await reply(recorded,"record")=={"n":999,"length":1024*1024}
                assert (bases["echo"]/"resource-written").exists()
                for m in targets:
                    ok=[];refused=[];unknown=[]
                    for n in range(count):
                        h,b=results[m][f"{m}-{n}"]
                        if h["t"]=="result":assert b=={"n":n,"length":1024*1024};ok.append(n)
                        elif h["err"]["execution"]=="not_started":assert h["err"]["effects"]=="none";refused.append(n)
                        else:assert h["err"]["execution"]=="unknown";unknown.append(n)
                    assert refused
                    if m=="sample_ext":
                        assert unknown and not ok and not (bases[m]/"resource-order").exists()
                    else:
                        assert ok and not unknown
                        seen=[int(x) for x in (bases[m]/"resource-order").read_text().splitlines()];assert seen==ok
                    print("MULTI_RESULT",m,len(ok),len(refused),len(unknown),flush=True)
                await until(lambda:p.process("sample_ext").process is not old and p.process("sample_ext").state=="ready",15);await gone(owned)
                assert p.process("sample_ext").endpoint.framing.registry_key>keys["sample_ext"]
                await until(lambda:all(c._counts()[1]==0 for m,c in conns.items() if m!="sample_ext"))
                final=d.report("multi-drained")
                assert final["native"]["pending"]==0 and final["native"]["allocated"]==0
                assert not (bases["sample_ext"]/"resource-order").exists()
                await tail("drained")
                print("PASS actual three slow SDK peers independent aggregate/staged resource sample and healthy tail; one exact SIGKILL partial",allocated-pending,"pending",pending,"old owner released, other peers drained and received exact order, no replay",flush=True)
    finally:f.close()

async def pending_frames():
    from live_module_read import fixture,READ,STREAM,invoke,no_logs
    f,base,late=fixture()
    try:
        async with actual(f,True) as p:
            r=p.host.router;d=Diagnostic(p);lib=d.runtime.lib;await start_late(p)
            async with await authenticated(p) as w:
                await recv(w)
                text="X"*1024*1024;cursor={"scope":"Y"*65536}
                await send(w,{"t":"call","id":"large","cap":"late."+READ},{"n":1,"text":text})
                await queued(p,1);await invoke(w,"cursor","late",2,2,cursor=cursor);await queued(p,2)
                before=d.report("pending-python-two")
                assert before["native"]["waiting"]==2 and before["native"]["promotion_frame"]==0
                assert before["python"]["waiting_body_wire_bytes"]>len(text)
                assert before["python"]["waiting_read_scope_cursor_copy_bytes"]==len(orjson.dumps(cursor))
                assert before["python"]["waiting_cursor_wire_bytes_subset"]==len(orjson.dumps(cursor))
                prepared=[];committed=[]
                def prep(name,kind):
                    real=getattr(lib,name)
                    def fn(h,*args):
                        plan=real(h,*args);assert plan
                        frame=8+args[-4]+args[-2]
                        x=d.report(f"actual-promotion-{kind}-prepared")
                        assert x["native"]["promotion_plan"]==1 and x["native"]["promotion_frame"]==frame
                        assert x["native"]["waiting"]==x["python"]["waiting"]
                        prepared.append((kind,frame,x["native"]["allocated"]));return plan
                    return fn
                def commit(name,kind):
                    real=getattr(lib,name)
                    def fn(h,plan,now,out):
                        result=real(h,plan,now,out);assert result==1
                        x=d.report(f"actual-promotion-{kind}-committed-before-mirror",strict=False)
                        assert x["native"]["promotion_frame"]==0 and x["native"]["waiting"]+1==x["python"]["waiting"]
                        assert x["native"]["allocated"]==prepared[-1][2]+prepared[-1][1]
                        committed.append(kind);return result
                    return fn
                with patch.object(lib,"talyx_runtime_promote_send_prepare",prep("talyx_runtime_promote_send_prepare",1)),patch.object(lib,"talyx_runtime_promote_read_prepare",prep("talyx_runtime_promote_read_prepare",2)),patch.object(lib,"talyx_runtime_promote_send_commit",commit("talyx_runtime_promote_send_commit",1)),patch.object(lib,"talyx_runtime_promote_read_commit",commit("talyx_runtime_promote_read_commit",2)):
                    (late/"admit").touch();await p.ready("late")
                    results={}
                    for _ in range(2):
                        h,b=await recv(w);assert h["t"]=="result",h;results[h["id"]]=b
                    assert results["large"]=={"n":1,"length":len(text)} and results["cursor"]["cursor"]=={"next":2}
                assert [k for k,frame,prior in prepared]==committed==[1,2]
                after=d.report("pending-drained")
                assert not after["native"]["waiting"] and not after["python"]["waiting_body_wire_bytes"] and not after["native"]["promotion_plan"]
                no_logs(p);await no_frame(w)
                print("PASS actual pending Python body/cursor and distinct scope cursor-copy bytes, native staged frame exact size and transfer to real FIFO then drain",prepared,flush=True)
    finally:f.close()

async def recorded_transfer():
    from live_recorded_waiting import fixture,invoke,check_log,CAP
    f,base=fixture()
    try:
        async with actual(f,True) as p:
            r=p.host.router;nr=r.native_recorded;d=Diagnostic(p);lib=d.runtime.lib;await start_late(p)
            async with await authenticated(p) as w:
                await recv(w);await invoke(w,"recorded",1);await queued(p,1);sizes=[];ids=[]
                prepare=lib.talyx_runtime_promote_recorded_prepare;commit=lib.talyx_runtime_promote_recorded_commit
                original=r.record;send_commit=lib.talyx_recorded_send_commit
                def pre(h,*args):
                    plan=prepare(h,*args);assert plan
                    expected=8+args[-4]+args[-2];x=d.report("recorded-wait-private-promotion")
                    assert x["native"]["promotion_frame"]==expected and x["native"]["recorded_frame"]==0
                    sizes.append(expected);return plan
                def transferred(h,plan,now,out):
                    status=commit(h,plan,now,out);assert status==1
                    x=d.report("recorded-wait-transfer-before-mirror",strict=False)
                    assert x["native"]["promotion_frame"]==0 and x["native"]["recorded_frame"]==sizes[0]
                    assert x["native"]["allocated"]==0 and x["native"]["waiting"]==0 and x["python"]["waiting"]==1
                    return status
                def record(caller,cap,body,hid):
                    if cap==CAP:
                        x=d.report("recorded-wait-original-record")
                        assert x["native"]["recorded_plan"]==1 and x["native"]["recorded_frame"]==sizes[0] and not x["native"]["promotion_plan"]
                        ids.append(hid)
                    return original(caller,cap,body,hid)
                def fifo(h,plan,out):
                    status=send_commit(h,plan,out);assert status==1
                    x=d.report("recorded-wait-real-fifo")
                    assert x["native"]["recorded_frame"]==0 and x["native"]["allocated"]==sizes[0]
                    return status
                with patch.object(lib,"talyx_runtime_promote_recorded_prepare",pre),patch.object(lib,"talyx_runtime_promote_recorded_commit",transferred),patch.object(r,"record",record),patch.object(lib,"talyx_recorded_send_commit",fifo):
                    (base/"admit").touch();await p.ready("late");assert await reply(w,"recorded")=={"n":1}
                assert len(ids)==1 and (base/"write-1").exists();await check_log(p,ids[0],None)
                after=d.report("recorded-wait-drained")
                assert not after["native"]["promotion_plan"] and not after["native"]["recorded_plan"] and not after["native"]["allocated"]
                print("PASS actual recorded waiting selected frame measured once during promotion, exact transfer to recorded plan then original CallLog and actual FIFO, no double-count/no replay",sizes,flush=True)
    finally:f.close()

async def delayed_old():
    from live_module_read import fixture,READ
    f,_,base=fixture()
    try:
        async with actual(f,True) as p:
            r=p.host.router;reg=r.native_registry;rt=reg.runtime;tx=r.native_retirement;d=Diagnostic(p)
            late=await start_late(p);(base/"admit").touch();await p.ready("late")
            ep=late.endpoint;old_key=reg.key(ep);slot=reg.slots["late"];old=late.process
            async with await authenticated(p) as w:
                await recv(w)
                await send(w,{"t":"call","id":"old","cap":"late."+READ},{"n":90,"hold":True})
                await until(lambda:(base/"read-90").exists())
                previous=next(x for x in r.native_calls.records.values() if x.call.origin_id=="old")
                plans=[];actual_prepare=tx.lib.talyx_runtime_retire_prepare;actual_free=tx.lib.talyx_runtime_retire_free
                def prepare(h,k,s,mask,out):
                    plan=actual_prepare(h,k,s,mask,out)
                    if k==old_key:
                        assert plan;plans.append((plan,k,s,mask));x=d.report("retire-actual-old-prepared")
                        assert x["native"]["retirement_plan"]==1 and x["native"]["retirement_clone_rows"]>0
                    return plan
                def free(h,plan):
                    if plans and plan==plans[0][0]:
                        # Actual fault-injected release delay. Original caller
                        # sees success, native retains the exact *used* plan
                        # until explicit delayed free below. No fake admission.
                        x=d.report("retire-old-used-release-delayed",strict=False)
                        assert x["native"]["retirement_plan"]==1
                        return 0
                    return actual_free(h,plan)
                with patch.object(tx.lib,"talyx_runtime_retire_prepare",prepare),patch.object(tx.lib,"talyx_runtime_retire_free",free):
                    ids=ownership(p,"late",True);owned=[identity(pid) for pid in ids]
                    os.kill(ids[1],signal.SIGKILL)
                    await reply(w,"old","provider_restarted","unknown")
                    await until(lambda:p.process("late").process is not old and p.process("late").state=="ready",15);await gone(owned)
                fresh=p.process("late").endpoint;new_key=reg.key(fresh);assert new_key>old_key and reg.key(ep)==old_key
                snap=d.report("retire-old-plan-fresh-generation")
                assert snap["native"]["retired"]>=1 and snap["native"]["retirement_plan"]==1 and old_key not in snap["sockets"] and new_key in snap["sockets"]
                await send(w,{"t":"call","id":"fresh","cap":"late."+READ},{"n":91,"hold":True})
                await until(lambda:(base/"read-91").exists())
                row=next(x for x in r.native_calls.records.values() if x.call.origin_id=="fresh")
                assert row.provider==new_key and previous.host_id not in r.calls
                plan,k,s,mask=plans[0]
                # Actual old plan already used: cannot commit against fresh
                # active inventory or select new generation; exact release only.
                assert tx.lib.talyx_runtime_retire_commit(rt.handle,plan,k,s,mask)==-1
                assert r.calls[row.host_id] is row.call
                r.receive(ep,{"t":"result","id":row.host_id},b'{"n":999}')
                assert r.calls[row.host_id] is row.call
                assert actual_free(rt.handle,plan)==0 and actual_free(rt.handle,plan)==-1
                assert tx.prepare(ep).calls==[] # existing completed guard
                after=d.report("retire-delayed-exact-free")
                assert after["native"]["retirement_plan"]==0 and row.provider==new_key
                # After releasing the used original plan, demonstrate why
                # retained old-key admission still matters for an *uncommitted*
                # delayed exact old retirement prepare. This is test-only
                # original FFI against the genuine retired old key; no fake
                # registrations and no selected old rows.
                from kernel.native_retirement import Output
                out=Output();pending=actual_prepare(rt.handle,old_key,0,2,ctypes.byref(out))
                assert pending and out.counts[2]==0
                clone=d.report("retire-old-unused-prepared-current-live")
                assert clone["native"]["retirement_clone_rows"]>0
                await send(w,{"t":"call","id":"fresh-next","cap":"late."+READ},{"n":92,"hold":True})
                await until(lambda:(base/"read-92").exists())
                nextrow=next(x for x in r.native_calls.records.values() if x.call.origin_id=="fresh-next")
                assert nextrow.provider==new_key
                assert tx.lib.talyx_runtime_retire_commit(rt.handle,pending,old_key,0,2)==-1
                assert r.calls[row.host_id] is row.call and r.calls[nextrow.host_id] is nextrow.call
                assert actual_free(rt.handle,pending)==0
                (base/"release-read-91").touch();assert await reply(w,"fresh")=={"n":91,"length":0}
                (base/"release-read-92").touch();assert await reply(w,"fresh-next")=={"n":92,"length":0}
                await no_frame(w)
                print("PASS genuine old SDK SIGKILL, used native plan retained across new generation and later exact free, old reply/commit/repeated free cannot affect fresh held call; retained old record required while plan outstanding",flush=True)
    finally:f.close()

async def main():
    assert ctypes.CDLL(None).prctl(36,1,0,0,0)==0
    if "--multi" in sys.argv:await multi()
    elif "--staged" in sys.argv:await pending_frames();await recorded_transfer();await delayed_old()
    else:await churn()
if __name__=="__main__":asyncio.run(main())
