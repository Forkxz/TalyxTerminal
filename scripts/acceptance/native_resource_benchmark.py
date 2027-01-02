"""Stage90 matched selected resource modes and actual legal-frame qualification.

No production feature flag, provider or new authentic identity. Existing
disposable original echo+consumer active and late/sample_ext quiet SDK owners.
"""
from __future__ import annotations
import asyncio,ctypes,json,sys
from pathlib import Path
from unittest.mock import patch
import orjson
ROOT=Path(__file__).resolve().parents[2]
sys.path[:0]=[str(ROOT),str(ROOT/"sdk"),str(ROOT/"crates/talyx_kernel_waiting/tests")]
from native_runtime_baseline import RECEIVE_CAP,WAITING_CAP,M,RESOURCE_MODES
from live_resources import multi_fixture
from live_budget import start_all
from live_promotion import start_late,queued
from live_worker import actual,authenticated,ownership
from live_calls import send,recv,reply,until,no_frame
from tests.platform.harness import write_contract
from kernel.native_socket import NativeSocket

def resource_fixture(mode):
    assert mode in RESOURCE_MODES
    return multi_fixture(outbound_budget=(48*M,M),batched_read_status=True,
                         receive_budget=RECEIVE_CAP if mode!="resource-off" else None,
                         waiting_budget=WAITING_CAP if mode.startswith("resource-both") else None,bulk_receive=mode.endswith("-bulk"))

def inspect_resources(p,mode,owners):
    q=p.host.router.native_waiting;rt=q.runtime
    names=("echo","consumer","late","sample_ext") if owners==4 else ("echo","consumer")
    assert rt.socket_count()==owners
    assert rt.batched_read_status and rt.budget==(48*M,M)
    assert rt.receive_budget==(RECEIVE_CAP if mode!="resource-off" else None)
    assert rt.waiting_budget==(WAITING_CAP if mode.startswith("resource-both") else None)
    assert rt.bulk_receive==mode.endswith("-bulk")
    current={}
    for m in names:
        proc=p.process(m);conn=proc.endpoint.framing
        wrapper,worker,guardian=ownership(p,m,True)
        assert conn.runtime is rt and rt.sockets[conn.registry_key] is conn and proc.state=="ready"
        current[m]={"key":conn.registry_key,"pid":worker}
        assert proc.native_launch.receipt.worker==worker
    assert len({x["key"] for x in current.values()})==owners
    recv_state=rt.receive_budget_state()
    waiting=q.resource_snapshot()
    assert not q.poisoned and not q.records
    return {"owners":current,"outbound":rt.budget,"receive":rt.receive_budget,"waiting":rt.waiting_budget,
            "receive_charge":recv_state["charged"] if recv_state else None,
            "waiting_total":waiting["total"] if waiting else None}

async def ready_resources(p,bases,mode,owners):
    assert owners in (2,4)
    if owners==4:await start_all(p,bases)
    return inspect_resources(p,mode,owners)

MAX_SOURCE='''
import orjson
from collections.abc import AsyncIterator
@module.stream(cursor=True)
async def fixture_exact_max(params:Empty,call:Call,cursor=None)->AsyncIterator[dict[str,str]]:
    "Actual SDK typed stream, exactly 1MiB header and 16MiB body on module IPC."
    size=1024*1024-len(orjson.dumps({"t":"item","sub":call.request_id,"cursor":""}))
    text="R"*(16*1024*1024-len(orjson.dumps({"text":""})))
    yield {"text":text},"Q"*size
'''
LATE_SOURCE='''
from collections.abc import AsyncIterator
class MaxInput(Model):
    text:str
@module.stream(cursor=True)
async def fixture_max_wait(params:MaxInput,call:Call,cursor=None)->AsyncIterator[dict[str,int]]:
    "Actual provider observes complete accepted original waiting payload."
    yield {"text":len(params.text),"cursor":len(cursor)},None
'''
CONSUMER_SOURCE='''
from talyx_sdk import wire
@module.action(effects=["read"])
async def fixture_max_wait_forward(input:Empty,call:Call)->dict[str,int]:
    "Actual module creates legal maximum body and near maximum cursor."
    cursor="C"*(1024*1024-1024)
    text="W"*(16*1024*1024-len(wire.encode({"text":""})))
    sub=await CTX.subscribe("late.fixture_max_wait",{"text":text},cursor=cursor)
    try:
        async for item in sub:return item
    finally:await sub.close()
    raise RuntimeError("missing item")
'''
def add_max_fixture(f):
    for name,extra in (("echo",MAX_SOURCE),("late",LATE_SOURCE),("consumer",CONSUMER_SOURCE)):
        p=f.official/name/"backend/entry.py";p.write_text(p.read_text()+extra);write_contract(f.official/name)

async def legal_max():
    f,bases=resource_fixture("resource-both-bulk" if "--bulk" in sys.argv else "resource-both")
    add_max_fixture(f)
    try:
        async with actual(f,True) as p:
            await start_late(p);rt=p.host.router.native_registry.runtime;q=p.host.router.native_waiting
            async with await authenticated(p) as a,await authenticated(p) as healthy:
                await recv(a);await recv(healthy)
                observed=[];orig=NativeSocket._native
                def probe(self,name,*args):
                    result=orig(self,name,*args)
                    if name=="peek_counts" and result==1 and args[0][1]==16*M:
                        observed.append((self.registry_key,int(args[0][0]),int(args[0][1])))
                    return result
                with patch.object(NativeSocket,"_native",probe):
                    await send(a,{"t":"call","id":"max-wait","cap":"consumer.fixture_max_wait_forward"})
                    await queued(p,1)
                    row=next(iter(q.records.values()));copy=1*M-1024+2
                    assert row.charge==(16*M,copy,copy),row.charge
                    assert q.resource_snapshot()["total"]==16*M+2*copy
                    assert row.origin==p.process("consumer").endpoint.framing.registry_key
                    pending=q.resource_snapshot()
                    await send(healthy,{"t":"call","id":"healthy","cap":"echo.whoami"})
                    assert (await reply(healthy,"healthy"))["pid"]==p.process("echo").endpoint.pid
                    (bases["late"]/"admit").touch();await p.ready("late")
                    assert await reply(a,"max-wait")=={"text":16*M-len(orjson.dumps({"text":""})),"cursor":M-1024}
                    await until(lambda:not q.records)
                    assert q.resource_snapshot()["total"]==0
                    await send(a,{"t":"sub","id":"max-head","sub":"max-head","cap":"echo.fixture_exact_max"})
                    got=set();cursor_len=None
                    for _ in range(3):
                        raw=await asyncio.wait_for(a.recv(),12);head,_,body=raw.partition(b"\n");h=orjson.loads(head)
                        if h["t"]=="item":
                            assert h["sub"]=="max-head" and len(body)==16*M
                            assert orjson.loads(body)=={"text":"R"*(16*M-len(orjson.dumps({"text":""})))}
                            cursor_len=len(h["cursor"])
                        elif h["t"]=="result":assert h["id"]=="max-head"
                        else:assert h["t"]=="end" and h["sub"]=="max-head" and not h.get("err"),h
                        got.add(h["t"])
                    assert got=={"item","result","end"}
                assert any(h==M and b==16*M for _,h,b in observed),observed
                assert any(h<M and b==16*M for _,h,b in observed),observed
                post=rt.receive_budget_state()
                assert all(cap<=M for _,cap in post["owners"].values()),post
                await no_frame(a)
                print(json.dumps({"waiting_legal_max":pending,"actual_native_frame_lengths":observed,
                    "original_window_body":16*M,"original_cursor_len":cursor_len,
                    "receive_after":post,"max_owner":RECEIVE_CAP[1]},sort_keys=True),flush=True)
        assert not rt.handle and not rt.sockets
        print("PASS actual legal maximum typed SDK header/body and maximum raw waiting body/near-max cursor copied length, healthy peer and exact refund",flush=True)
    finally:f.close()

if __name__=="__main__":
    assert ctypes.CDLL(None).prctl(36,1,0,0,0)==0
    asyncio.run(legal_max())
