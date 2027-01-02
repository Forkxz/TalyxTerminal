"""Actual isolated original Host/window/SDK active stream ledger."""
import asyncio,ctypes,hashlib,json,os,signal,sys,time
from pathlib import Path
ROOT=Path(__file__).resolve().parents[3]
sys.path.insert(0,str(ROOT/"crates/talyx_worker_supervisor/tests"))
from live_worker import BINARY,SHA,NativeWorkerFixture,setup,actual,authenticated,ownership,identity,gone
from tests.platform.harness import write_contract,prepare
LIB=Path(os.environ["TALYX_KERNEL_WAITING_LIBRARY"]).resolve()
DIGEST=hashlib.sha256(LIB.read_bytes()).hexdigest()
EXTRA="""
import json
NATIVE_STREAM_IDS=set()
class NativeTickParams(Model):
    n:int
class NativeTickOut(Model):
    n:int
    step:int
@module.stream(cursor=True)
async def native_ticks(params:NativeTickParams,call:Call,cursor=None)->AsyncIterator[NativeTickOut]:
    "Synthetic cursor stream with repeat, controlled item and terminal."
    base=Path(__file__).parent
    NATIVE_STREAM_IDS.add(call.request_id)
    (base/f"begin-{params.n}").write_text(json.dumps({"cursor":cursor,"caller":call.caller.origin}))
    try:
        yield {"n":params.n,"step":1},cursor
        yield {"n":params.n,"step":1},cursor
        while not (base/f"next-{params.n}").exists():await asyncio.sleep(.01)
        yield {"n":params.n,"step":2},"next"
        while not (base/f"finish-{params.n}").exists():await asyncio.sleep(.01)
    except asyncio.CancelledError:
        (base/f"cancel-{params.n}").touch()
        raise
    finally:
        (base/f"closed-{params.n}").touch()
@module.action(effects=["read"])
async def native_emit(input:NativeTickParams,call:Call)->Empty:
    "Publish one original event from its actual owner."
    await CTX.publish("pinged",{"n":input.n})
    return {}
if os.environ.get("TALYX_MODULE")=="echo":
    _stream_fixture_frame=wire.frame
    def _duplicate_stream_end(envelope,body=b""):
        raw=_stream_fixture_frame(envelope,body)
        if envelope.get("t")=="end" and envelope.get("sub") in NATIVE_STREAM_IDS:
            NATIVE_STREAM_IDS.discard(envelope["sub"])
            print("NATIVE_DUPLICATE_STREAM_END_EMITTED",flush=True)
            return raw+raw
        return raw
    wire.frame=_duplicate_stream_end
"""
def fixture(selected,registry=False,coordinated=False,unified=False,promotion=False,owned=False):
    f=NativeWorkerFixture(BINARY,SHA,**(({"waiting_binary":LIB,"waiting_digest":DIGEST,"inflight":True,"streams":True} if selected else {}) | ({'native_socket':True,'registry':True,'coordinated':coordinated,'unified':unified,'promotion':promotion,'owned_sockets':owned,'inflight':True,'streams':True,'events':True} if registry else {})))
    setup(f);entry=f.official/"echo/backend/entry.py";entry.write_text(entry.read_text()+EXTRA);write_contract(f.official/"echo")
    prepare(f.official,("late",));late=f.official/"late/backend/entry.py"
    late.write_text(late.read_text().replace("import time","import time\nfrom pathlib import Path\nfrom collections.abc import AsyncIterator").replace(
        "    await asyncio.sleep(2)","    while not Path(__file__).with_name('admit').exists():\n        await asyncio.sleep(.01)")+"""
@module.stream(cursor=True)
async def native_once(params:Empty,call:Call,cursor=None)->AsyncIterator[dict[str,str]]:
    "One synthetic cursor-bearing item after actual worker readiness."
    yield {"observed":str(cursor)},cursor
""")
    write_contract(f.official/"late")
    return f,entry.parent
async def send(ws,head,body=None):await ws.send(json.dumps(head).encode()+b"\n"+json.dumps({} if body is None else body).encode())
async def sub(ws,req,client,n,cursor):
    await send(ws,{"t":"sub","id":req,"sub":client,"cap":"echo.native_ticks","cursor":cursor},{"n":n})
async def recv(ws,seconds=3):
    raw=await asyncio.wait_for(ws.recv(),seconds);head,_,body=raw.partition(b"\n")
    return json.loads(head),json.loads(body) if body else None
async def ack(ws,req,error=None):
    head,body=await recv(ws);assert head.get("id")==req,(head,req)
    if error:assert head["t"]=="error" and head["err"]["code"]==error and head["err"]["execution"]=="not_started" and head["err"]["effects"]=="none",head
    else:assert head["t"]=="result",head
async def item(ws,client,n,step,cursor):
    head,body=await recv(ws)
    assert head["t"]=="item" and head["sub"]==client and head.get("cursor")==cursor and body=={"n":n,"step":step},(head,body)
async def end(ws,client,error=None):
    head,body=await recv(ws);assert head["t"]=="end" and head["sub"]==client,(head,body)
    if error:assert head["err"]["code"]==error and head["err"]["execution"]=="unknown" and head["err"]["effects"]=="may_have_occurred",head
    else:assert "err" not in head,head
async def no_frame(ws):
    try:await recv(ws,.15)
    except TimeoutError:return
    raise AssertionError("unexpected extra frame")
async def until(pred,seconds=8):
    deadline=time.monotonic()+seconds
    while not pred():
        if time.monotonic()>deadline:raise AssertionError("condition timed out")
        await asyncio.sleep(.01)
def active(p,client):
    return [(h,s) for h,s in p.host.router.subscriptions.items() if s.capability=="echo.native_ticks" and s.origin_id==client]
async def repeated(ws,req,client,n,cursor,base):
    await sub(ws,req,client,n,cursor);await ack(ws,req)
    await item(ws,client,n,1,cursor);await item(ws,client,n,1,cursor)
    assert json.loads((base/f"begin-{n}").read_text())=={"cursor":cursor,"caller":"user"}
async def actual_cases(selected,registry=False,coordinated=False,unified=False,promotion=False,owned=False):
    f,base=fixture(selected,registry=registry,coordinated=coordinated,unified=unified,promotion=promotion,owned=owned);mode="native" if selected else "default"
    try:
        async with actual(f,selected) as p:
            q=p.host.router.native_streams
            assert (q is not None)==selected
            async with await authenticated(p) as a,await authenticated(p) as b:
                assert (await recv(a))[0]["t"]==(await recv(b))[0]["t"]=="welcome"
                late=await p.host.start_module(p.host.catalog.get("late"))
                await until(lambda:late.endpoint is not None and late.state=="starting")
                await send(a,{"t":"sub","id":"transition","sub":"ready","cap":"late.native_once","cursor":"ready-cursor"})
                await until(lambda:any(item.origin_id=="ready" for item in p.host.router.waiting))
                assert not any(s.origin_id=="ready" for s in p.host.router.subscriptions.values())
                (f.official/"late/backend/admit").touch();await p.ready("late");await ack(a,"transition")
                head,body=await recv(a);assert head["t"]=="item" and head["sub"]=="ready" and head["cursor"]=="ready-cursor" and body=={"observed":"ready-cursor"}
                await end(a,"ready");assert not any(s.origin_id=="ready" for s in p.host.router.subscriptions.values())
                await p.host.stop_module("late","reload")
                # Original platform stream owner (not a module process) and
                # exact original internal shutdown prefix path.
                await send(a,{"t":"sub","id":"platform-ack","sub":"platform-stream","cap":"platform.modules.changes"})
                await ack(a,"platform-ack");await until(lambda:bool(p.host.change_listeners))
                p.host.modules_changed();head,body=await recv(a)
                assert head["t"]=="item" and head["sub"]=="platform-stream" and body["version"]==p.host.catalog_version
                from talyx_sdk.errors import ContractError
                error=ContractError("unavailable","fixture platform shutdown")
                p.host.router.end_streams("platform.modules.changes",error)
                head,_=await recv(a);assert head["t"]=="end" and head["sub"]=="platform-stream" and head["err"]==error.to_dict()
                assert not any(s.origin_id=="platform-stream" for s in p.host.router.subscriptions.values())
                await p.host.platform.close_tasks()
                await until(lambda:not p.host.change_listeners)
                print("PASS actual",mode,"waiting→active original SDK readiness, exact cursor/end; real platform stream current owner and original shutdown terminal/task cleanup",flush=True)
                await repeated(a,"a","same",1,"cursor-a",base);h1,s1=active(p,"same")[0]
                await repeated(b,"b","same",2,"cursor-b",base)
                h2,s2=next((h,s) for h,s in active(p,"same") if h!=h1)
                assert h1!=h2 and s1.origin is not s2.origin
                await send(b,{"t":"item","sub":h1,"cursor":"forged"},{"n":999,"step":1})
                await send(b,{"t":"end","sub":h1});await no_frame(a)
                assert p.host.router.subscriptions[h1] is s1
                if selected:
                    await sub(a,"dup","same",99,"duplicate");await ack(a,"dup","unavailable")
                    assert not (base/"begin-99").exists() and not q.poisoned
                await send(a,{"t":"unsub","sub":"same"})
                await until(lambda:(base/"cancel-1").exists() and (base/"closed-1").exists())
                assert h1 not in p.host.router.subscriptions and p.host.router.subscriptions[h2] is s2
                assert not (base/"cancel-2").exists()
                (base/"next-2").touch();await item(b,"same",2,2,"next");(base/"finish-2").touch();await end(b,"same")
                await no_frame(b);await until(lambda:any(row[2]=="NATIVE_DUPLICATE_STREAM_END_EMITTED" for row in p.host.supervisor.read_logs("echo",200)[1]))
                assert h2 not in p.host.router.subscriptions
                print("PASS actual",mode,"two authenticated same client IDs, repeated cursor/body preserved, wrong item/end refused, exact unsubscribe source task cancelled, duplicate SDK end observed once",flush=True)
                await send(b,{"t":"sub","id":"evtack","sub":"event","cap":"echo.pinged"});await ack(b,"evtack")
                await p.call("echo.native_emit",{"n":10})
                head,body=await recv(b);assert head["t"]=="item" and head["sub"]=="event" and body=={"n":10}
                await repeated(a,"crash","again",3,"old",base);h3,s3=active(p,"again")[0]
                old=p.process("echo").process;ids=ownership(p,"echo",selected);owned=[identity(x) for x in ids if x]
                os.kill(ids[1],signal.SIGKILL);await end(a,"again","provider_restarted");assert h3 not in p.host.router.subscriptions
                await until(lambda:p.process("echo").process is not old and p.process("echo").state=="ready",15);await gone(owned)
                await repeated(a,"fresh","again",4,"fresh",base);h4,s4=active(p,"again")[0];assert h4!=h3
                await send(b,{"t":"item","sub":h3,"cursor":"stale"},{"n":999,"step":1});await send(b,{"t":"end","sub":h3})
                await no_frame(a);assert p.host.router.subscriptions[h4] is s4
                await a.close();await until(lambda:(base/"cancel-4").exists() and (base/"closed-4").exists())
                assert h4 not in p.host.router.subscriptions
                await p.call("echo.native_emit",{"n":11});head,body=await recv(b)
                assert head["sub"]=="event" and body=={"n":11}
                print("PASS actual",mode,"true SDK SIGKILL/restart ends old provider once unknown, stale frame not reassigned, origin disconnect exact source cancelled; event survives",flush=True)
                if selected:
                    async with await authenticated(p) as c:
                        assert (await recv(c))[0]["t"]=="welcome"
                        await repeated(b,"fault1","s",5,"f1",base);await repeated(c,"fault2","s",6,"f2",base)
                        original=q._invoke
                        def corrupt(op,**kw):
                            value=original(op,**kw);return [2**63-1] if op==2 and value else value
                        q._invoke=corrupt;(base/"next-5").touch()
                        await end(b,"s","unavailable");await end(c,"s","unavailable")
                        await until(lambda:(base/"cancel-5").exists() and (base/"cancel-6").exists() and (base/"closed-5").exists() and (base/"closed-6").exists())
                        assert q.poisoned and not q.records and all(s.event for s in p.host.router.subscriptions.values())
                        await no_frame(c);await no_frame(b)
                        await sub(c,"refused","new",7,"none");await ack(c,"refused","unavailable")
                        assert not (base/"begin-7").exists()
                        await p.call("echo.native_emit",{"n":12});head,body=await recv(b)
                        assert head["sub"]=="event" and body=={"n":12}
                        print("PASS actual native malformed item ticket terminal unavailable unknown once; original exact cleanup cancelled both real SDK tasks, new stream refused pre-send, events/calls unchanged",flush=True)
                await send(b,{"t":"unsub","sub":"event"})
        if selected:assert q.handle is None and not q.records
    finally:f.close()
async def admission_fault():
    f,base=fixture(True)
    try:
        async with actual(f,True) as p:
            q=p.host.router.native_streams
            async with await authenticated(p) as a,await authenticated(p) as b:
                assert (await recv(a))[0]["t"]==(await recv(b))[0]["t"]=="welcome"
                await repeated(a,"existing","x",20,"x",base)
                await send(b,{"t":"sub","id":"event","sub":"evt","cap":"echo.pinged"});await ack(b,"event")
                original=q._invoke
                def corrupt(op,**kw):
                    value=original(op,**kw)
                    return [2**63-1] if op==1 and value==[] else value
                q._invoke=corrupt
                await sub(b,"new","y",21,"y");await ack(b,"new","unavailable")
                await end(a,"x","unavailable")
                await until(lambda:(base/"cancel-20").exists() and (base/"closed-20").exists())
                assert not (base/"begin-21").exists() and q.poisoned and not q.records
                await no_frame(a);await p.call("echo.native_emit",{"n":22})
                head,body=await recv(b);assert head["sub"]=="evt" and body=={"n":22}
                print("PASS actual corrupt native admission before send gives fresh not_started/none, existing already sent unknown terminal and exact source cancellation, no replay/foreign/event impact",flush=True)
    finally:f.close()
async def main():
    assert ctypes.CDLL(None).prctl(36,1,0,0,0)==0
    await actual_cases(False);await actual_cases(True);await admission_fault()
if __name__=="__main__":asyncio.run(main())
