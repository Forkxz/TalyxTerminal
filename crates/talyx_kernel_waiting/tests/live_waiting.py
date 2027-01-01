"""Disposable original Host/window/SDK native queue integration."""
import asyncio, ctypes, hashlib, json, os, sys, time
from pathlib import Path
ROOT=Path(__file__).resolve().parents[3]
sys.path.insert(0,str(ROOT/"crates/talyx_worker_supervisor/tests"))
from live_worker import BINARY,SHA,NativeWorkerFixture,setup,actual,authenticated
from tests.platform.harness import prepare,write_contract
from kernel.native_waiting import load
LIB=Path(os.environ["TALYX_KERNEL_WAITING_LIBRARY"]).resolve()
DIGEST=hashlib.sha256(LIB.read_bytes()).hexdigest()
EXTRA="""
from pathlib import Path
from collections.abc import AsyncIterator
SEEN=[]
class Number(Model):
    n: int
@module.action(effects=["read"])
async def record(input: Number, call: Call) -> Number:
    "Record one synthetic integer."
    SEEN.append(input.n)
    return input
@module.action(effects=["read"])
async def seen(input: Empty, call: Call) -> list[int]:
    "Return synthetic integers observed."
    return SEEN
@module.stream()
async def once(params: Number, call: Call) -> AsyncIterator[Number]:
    "Record one synthetic stream parameter."
    SEEN.append(params.n)
    yield params
"""
def prepared(selected):
    f=NativeWorkerFixture(BINARY,SHA,**({"waiting_binary":LIB,"waiting_digest":DIGEST} if selected else {}))
    setup(f);prepare(f.official,("late",));entry=f.official/"late/backend/entry.py"
    entry.write_text(entry.read_text().replace("    await asyncio.sleep(2)","    while not Path(__file__).with_name('release').exists():\n        await asyncio.sleep(.02)")+EXTRA)
    write_contract(f.official/"late")
    return f,entry.with_name("release")
async def send(sock,head,body=None):
    await sock.send(json.dumps(head).encode()+b"\n"+json.dumps({} if body is None else body).encode())
async def call(sock,req,n=0):await send(sock,{"t":"call","id":req,"cap":"late.record"},{"n":n})
async def recv(sock,seconds=3):
    raw=await asyncio.wait_for(sock.recv(),seconds);head,_,body=raw.partition(b"\n")
    return json.loads(head),json.loads(body) if body else None
async def result(sock,req,code=None,seconds=3):
    while True:
        head,body=await recv(sock,seconds)
        if head["t"] in ("item","end"):continue
        assert head.get("id")==req,(head,req)
        assert (head.get("err",{}).get("code") if head["t"]=="error" else None)==code,(head,code)
        return body
async def until(pred,seconds=6):
    end=time.monotonic()+seconds
    while not pred():
        if time.monotonic()>end:raise AssertionError("condition timed out")
        await asyncio.sleep(.01)
async def start_late(p,release):
    release.unlink(missing_ok=True);proc=await p.host.start_module(p.host.catalog.get("late"))
    await until(lambda:proc.endpoint is not None and proc.state=="starting")
    assert "late" not in p.host.router.ready
    return proc
async def stop_late(p):
    if "late" in p.host.supervisor.processes:await p.host.stop_module("late","reload")
async def actual_cases(selected):
    f,release=prepared(selected);mode="native" if selected else "default"
    try:
        async with actual(f,selected) as p:
            q=lambda:p.host.router.waiting
            if selected:assert q() is f._waiting and not q().poisoned
            async with await authenticated(p) as sock:
                assert (await recv(sock))[0]["t"]=="welcome"
                await start_late(p,release)
                await call(sock,"a",1);await call(sock,"b",2)
                await send(sock,{"t":"sub","id":"sa","sub":"s1","cap":"late.once"},{"n":3})
                await send(sock,{"t":"sub","id":"sb","sub":"s2","cap":"late.once"},{"n":4})
                await until(lambda:len(q())==4)
                await send(sock,{"t":"cancel","id":"a"});await result(sock,"a","cancelled")
                await send(sock,{"t":"unsub","sub":"s1"});await result(sock,"sa","cancelled")
                async with await authenticated(p) as other:
                    assert (await recv(other))[0]["t"]=="welcome"
                    await call(other,"disconnect",5);await until(lambda:len(q())==3)
                await until(lambda:len(q())==2)
                await send(sock,{"t":"call","id":"forged","cap":"late.record","from":{"origin":"module","module":"late"}},{"n":999})
                await result(sock,"forged","permission_denied");assert len(q())==2
                release.touch();await p.ready("late")
                received={}
                while len(received)<2:
                    head,body=await recv(sock)
                    if head["t"]=="result":received[head["id"]]=body
                assert set(received)=={"b","sb"} and len(q())==0
                await until(lambda:not p.host.router.calls)
                assert await p.call("late.seen")==[2,4]
                print("PASS actual",mode,"authenticated window exact SDK FIFO [2,4]; cancel/unsub/disconnect/forged caller",flush=True)
                await stop_late(p);await start_late(p,release)
                for i in range(1001):await call(sock,f"cap{i}",100+i)
                await until(lambda:len(q())==1000,12)
                await result(sock,"cap1000","unavailable",12)
                await sock.close();await until(lambda:len(q())==0,8)
                release.touch();await p.ready("late")
                assert await p.call("late.seen")==[]
                print("PASS actual",mode,"global capacity 1000/1001st unavailable, disconnect removed all, no SDK deliveries",flush=True)
                await stop_late(p)
            async with await authenticated(p) as sock:
                assert (await recv(sock))[0]["t"]=="welcome"
                await start_late(p,release);await call(sock,"expires",6);await until(lambda:len(q())==1)
                start=time.monotonic();await result(sock,"expires","unavailable",33)
                elapsed=time.monotonic()-start
                assert 29<=elapsed<=32 and len(q())==0
                release.touch();await p.ready("late");assert await p.call("late.seen")==[]
                print("PASS actual",mode,"real unchanged 30s expiry",round(elapsed,3),"s, late SDK no replay",flush=True)
                await stop_late(p);await start_late(p,release)
                await call(sock,"stop",7);await until(lambda:len(q())==1)
                await stop_late(p);await result(sock,"stop","unavailable");assert len(q())==0
                proc=await start_late(p,release);await call(sock,"old",8);await until(lambda:len(q())==1)
                await p.host.reload("late");await result(sock,"old","unavailable")
                await until(lambda:p.process("late") is not proc and p.process("late").endpoint is not None)
                await call(sock,"new",9);await until(lambda:len(q())==1)
                release.touch();await p.ready("late")
                assert await result(sock,"new")=={"n":9} and await p.call("late.seen")==[9]
                print("PASS actual",mode,"original stop/reload retired old queued generation, fresh SDK got only [9]",flush=True)
                if selected:
                    await stop_late(p);await start_late(p,release)
                    await call(sock,"poison1",10);await call(sock,"poison2",11);await until(lambda:len(q())==2)
                    original=q()._invoke
                    def corrupt(op,**kw):
                        value=original(op,**kw);return value[::-1] if op==2 else value
                    q()._invoke=corrupt
                    release.touch();await p.ready("late")
                    await result(sock,"poison1","unavailable");await result(sock,"poison2","unavailable")
                    assert q().poisoned and not len(q()) and await p.call("late.seen")==[]
                    assert await p.call("late.record",{"n":12})=={"n":12}
                    await stop_late(p);await start_late(p,release)
                    await call(sock,"after-poison",13);await result(sock,"after-poison","unavailable")
                    release.touch();await p.ready("late");assert await p.call("late.seen")==[]
                    print("PASS actual native corrupt ordered response rejected before dispatch, all senders unavailable, no fallback; direct authorized call unchanged",flush=True)
                await stop_late(p)
                if selected:assert q().operations>1000
        if selected:assert f._waiting.handle is None and not len(f._waiting)
    finally:f.close()
async def reentrant_check():
    from tests.unit.test_router_waiting import Box
    from kernel.router import Router,Route
    from talyx_sdk.errors import ContractError
    q=load(LIB.read_bytes(),DIGEST);origin=Box("origin");provider=Box("late")
    r=Router(lambda *a:Route("late",None),lambda *a:None,native_waiting=q);ended=[]
    def reenter(body,error):
        ended.append(error["code"]);r.receive(origin,{"t":"cancel","id":"second"},b"")
    r.call(origin,{"id":"first","cap":"late.record"},b"{}",on_end=reenter)
    r.call(origin,{"id":"second","cap":"late.record"},b"{}",on_end=lambda b,e:ended.append(e["code"]))
    r.provider_failed("late",ContractError("unavailable","fixture stopped"))
    assert ended==["unavailable","unavailable"] and q.poisoned and len(q)==0
    r.provider_ready("late",provider);assert not provider.frames;q.close()
    print("PASS reentrant original callback/cancel fails exact unsent tickets once, no stale dispatch",flush=True)
async def fault_cases():
    from kernel.native_waiting import QueueUnavailable
    try:load(LIB.read_bytes(),"0"*64)
    except QueueUnavailable:pass
    else:raise AssertionError("wrong digest reused loaded library")
    for case in ("foreign","duplicate","omission","unavailable"):
        f,release=prepared(True)
        try:
            async with actual(f,True) as p:
                q=p.host.router.waiting
                async with await authenticated(p) as sock:
                    assert (await recv(sock))[0]["t"]=="welcome"
                    await start_late(p,release)
                    await call(sock,"x",21);await call(sock,"y",22);await until(lambda:len(q)==2)
                    original=q._invoke
                    def fault(op,**kw):
                        if op==2 and case=="unavailable":raise QueueUnavailable()
                        value=original(op,**kw)
                        if op!=2:return value
                        if case=="foreign":return [value[0],2**64-1]
                        if case=="duplicate":return [value[0],value[0]]
                        return value[:1]
                    q._invoke=fault
                    release.touch();await p.ready("late")
                    await result(sock,"x","unavailable");await result(sock,"y","unavailable")
                    assert q.poisoned and not len(q) and await p.call("late.seen")==[]
                await stop_late(p)
            assert q.handle is None
            print("PASS actual native",case,"ticket response failclosed; every pending authenticated sender failed once, original worker saw []",flush=True)
        finally:f.close()

async def main():
    assert ctypes.CDLL(None).prctl(36,1,0,0,0)==0
    await reentrant_check();await actual_cases(False);await actual_cases(True);await fault_cases()
if __name__=="__main__":asyncio.run(main())
