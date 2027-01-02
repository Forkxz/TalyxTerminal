"""Actual isolated original Host/window/SDK in-flight native ledger."""
import asyncio,ctypes,hashlib,json,os,signal,sys,time
from pathlib import Path
ROOT=Path(__file__).resolve().parents[3]
sys.path.insert(0,str(ROOT/"crates/talyx_worker_supervisor/tests"))
from live_worker import BINARY,SHA,NativeWorkerFixture,setup,actual,authenticated,ownership,identity,gone
from tests.platform.harness import write_contract,prepare
from kernel.native_waiting import load
from kernel.native_calls import NativeCalls,CallUnavailable
LIB=Path(os.environ["TALYX_KERNEL_WAITING_LIBRARY"]).resolve()
DIGEST=hashlib.sha256(LIB.read_bytes()).hexdigest()
EXTRA="""

# Synthetic disposable effect files, never external or user data.
class HoldInput(Model):
    n:int
    defer_cancel:bool=False
@module.action(effects=["write"])
async def native_hold(input:HoldInput,call:Call)->dict[str,int]:
    "Commit a synthetic begin marker and wait for the test release."
    base=Path(__file__).parent
    (base/f"begin-{input.n}").write_text("begun")
    try:
        while not (base/f"release-{input.n}").exists():await asyncio.sleep(.01)
    except asyncio.CancelledError:
        (base/f"cancel-{input.n}").write_text("cancelled")
        if not input.defer_cancel:raise
        while not (base/f"release-{input.n}").exists():await asyncio.sleep(.01)
    (base/f"done-{input.n}").write_text("done")
    return {"n":input.n}
@module.action(effects=["read"])
async def native_duplicate(input:Empty,call:Call)->dict[str,str]:
    "Return one synthetic duplicated wire result."
    return {"duplicate_fixture":"yes"}
if os.environ.get("TALYX_MODULE")=="echo":
    _old_native_frame=wire.frame
    def _native_fixture_frame(envelope,body=b""):
        raw=_old_native_frame(envelope,body)
        if envelope.get("t")=="result" and b'"duplicate_fixture":"yes"' in body:
            print("NATIVE_DUPLICATE_RESULT_EMITTED",flush=True)
            return raw+raw
        return raw
    wire.frame=_native_fixture_frame
"""
def fixture(selected,registry=False,coordinated=False,unified=False,promotion=False,owned=False,direct=False,triple=False,recorded=False,recorded_waiting=False,module_read=False,outbound_budget=None,receive_budget=None,batched_read_status=False,waiting_budget=None,bulk_receive=False):
    f=NativeWorkerFixture(BINARY,SHA,**(({"waiting_binary":LIB,"waiting_digest":DIGEST,"inflight":True} if selected else {}) | ({'native_socket':True,'registry':True,'coordinated':coordinated,'unified':unified,'promotion':promotion,'owned_sockets':owned,'direct_send':direct,'promotion_send':triple,'recorded_send':recorded,'recorded_waiting':recorded_waiting,'module_read_send':module_read,'outbound_budget':outbound_budget,'receive_budget':receive_budget,'batched_read_status':batched_read_status,'waiting_budget':waiting_budget,'bulk_receive':bulk_receive,'inflight':True,'streams':True,'events':True} if registry else {})))
    setup(f);entry=f.official/"echo/backend/entry.py";entry.write_text(entry.read_text()+EXTRA);write_contract(f.official/"echo")
    consumer=f.official/"consumer/backend/entry.py"
    consumer.write_text(consumer.read_text()+"""
class ForwardInput(Model):
    n:int
@module.action(effects=["write"])
async def native_forward(input:ForwardInput,call:Call)->dict[str,int]:
    "Forward a fixture action as the actual consumer module."
    return await CTX.call("echo.native_hold",{"n":input.n})
""")
    write_contract(f.official/"consumer")
    prepare(f.official,("late",))
    late=f.official/"late/backend/entry.py"
    late.write_text(late.read_text().replace("import time","import time\nfrom pathlib import Path").replace(
        "    await asyncio.sleep(2)","    while not Path(__file__).with_name('admit').exists():\n        await asyncio.sleep(.01)").replace(
        '    return {"readyAt": READY["at"]}', '    Path(__file__).with_name("began").touch()\n    while not Path(__file__).with_name("answer").exists():\n        await asyncio.sleep(.01)\n    return {"readyAt": READY["at"]}'))
    write_contract(f.official/"late")
    return f,entry.parent
async def send(ws,head,body=None):await ws.send(json.dumps(head).encode()+b"\n"+json.dumps({} if body is None else body).encode())
async def hold(ws,req,n,defer=False):await send(ws,{"t":"call","id":req,"cap":"echo.native_hold"},{"n":n,"defer_cancel":defer})
async def recv(ws,seconds=3):
    raw=await asyncio.wait_for(ws.recv(),seconds);head,_,body=raw.partition(b"\n")
    return json.loads(head),json.loads(body) if body else None
async def reply(ws,req,err=None,execution=None):
    head,body=await recv(ws);assert head.get("id")==req,(head,req)
    if err is None:assert head["t"]=="result",head
    else:
        assert head["t"]=="error" and head["err"]["code"]==err,head
        if execution:assert head["err"]["execution"]==execution and head["err"]["effects"]==("may_have_occurred" if execution=="unknown" else "none"),head
    return body
async def until(pred,seconds=8):
    end=time.monotonic()+seconds
    while not pred():
        if time.monotonic()>end:raise AssertionError("condition timed out")
        await asyncio.sleep(.01)
async def no_frame(ws):
    try:await recv(ws,.15)
    except TimeoutError:return
    raise AssertionError("unexpected extra frame")
def watch(p,req,terminal,cap="echo.native_hold"):
    matches=[(h,c) for h,c in p.host.router.calls.items() if c.origin_id==req and c.capability==cap]
    assert len(matches)==1,matches
    host_id,call=matches[0]
    prev=call.on_end
    def ended(body,error):
        terminal.append((host_id,body,error))
        if prev:prev(body,error)
    call.on_end=ended
    return host_id,call
async def actual_cases(selected,registry=False,coordinated=False,unified=False,promotion=False,owned=False):
    f,base=fixture(selected,registry=registry,coordinated=coordinated,unified=unified,promotion=promotion,owned=owned);mode="native" if selected else "default";terminal=[]
    try:
        async with actual(f,selected) as p:
            q=p.host.router.native_calls
            assert (q is not None)==selected
            async with await authenticated(p) as a,await authenticated(p) as b:
                assert (await recv(a))[0]["t"]== (await recv(b))[0]["t"]=="welcome"
                # Real earlier waiting queue owns this call until original
                # SDK ready; then exactly one in-flight entry before send.
                late_base=f.official/"late/backend"
                late=await p.host.start_module(p.host.catalog.get("late"))
                await until(lambda:late.endpoint is not None and late.state=="starting")
                await send(a,{"t":"call","id":"transition","cap":"late.ping"})
                await until(lambda:any(item.origin_id=="transition" for item in p.host.router.waiting))
                assert not any(c.origin_id=="transition" for c in p.host.router.calls.values())
                (late_base/"admit").touch();await p.ready("late");await until(lambda:(late_base/"began").exists())
                assert not any(item.origin_id=="transition" for item in p.host.router.waiting)
                admitted=[(h,c) for h,c in p.host.router.calls.items() if c.origin_id=="transition"]
                assert len(admitted)==1 and admitted[0][1].provider is late.endpoint
                if selected:assert q.records[admitted[0][0]].call is admitted[0][1]
                (late_base/"answer").touch();assert (await reply(a,"transition"))["readyAt"]
                assert admitted[0][0] not in p.host.router.calls
                await p.host.stop_module("late","reload")
                print("PASS actual",mode,"waiting-to-in-flight handoff only after original SDK ready, exact current provider and one reply",flush=True)
                await send(a,{"t":"call","id":"two-hop","cap":"consumer.native_forward"},{"n":20})
                await until(lambda:(base/"begin-20").exists())
                inner=[h for h,c in p.host.router.calls.items() if c.capability=="echo.native_hold" and c.caller.get("module")=="consumer"]
                assert len(inner)==1 and inner[0] in p.host.calls.open
                (base/"release-20").touch();assert await reply(a,"two-hop")=={"n":20}
                row=(await p.host.calls.lookup(inner))[0]
                assert row["ok"] is True and row["caller"]["module"]=="consumer" and row["capability"]=="echo.native_hold"
                assert sum(r["callId"]==inner[0] for r in p.host.calls.recent_calls)==1
                print("PASS actual",mode,"real authenticated module-to-module write and original durable CallLog exact caller/result once",flush=True)
                await hold(a,"same",1,True);await until(lambda:(base/"begin-1").exists())
                h1,c1=watch(p,"same",terminal)
                await hold(b,"same",2);await until(lambda:(base/"begin-2").exists())
                h2=next(h for h,c in p.host.router.calls.items() if c.origin_id=="same" and h!=h1)
                c2=p.host.router.calls[h2];c2.on_end=lambda body,error:terminal.append((h2,body,error))
                assert h1!=h2 and c1.origin is not c2.origin
                # Actual other authenticated window may return only its
                # own original window actions, not another provider's.
                await send(b,{"t":"result","id":h1},{"n":999})
                await no_frame(a);assert p.host.router.calls.get(h1) is c1
                await send(a,{"t":"cancel","id":"same"});await until(lambda:(base/"cancel-1").exists())
                assert p.host.router.calls.get(h1) is c1 and p.host.router.calls.get(h2) is c2
                assert not (base/"cancel-2").exists()
                (base/"release-1").touch();(base/"release-2").touch()
                assert await reply(a,"same")=={"n":1};assert await reply(b,"same")=={"n":2}
                assert [x[0] for x in terminal].count(h1)==[x[0] for x in terminal].count(h2)==1
                assert (base/"done-1").exists() and (base/"done-2").exists()
                # Genuine duplicate original SDK wire response, one result.
                await send(a,{"t":"call","id":"duplicate","cap":"echo.native_duplicate"})
                assert await reply(a,"duplicate")=={"duplicate_fixture":"yes"};await no_frame(a)
                await until(lambda:any(row[2]=="NATIVE_DUPLICATE_RESULT_EMITTED" for row in p.host.supervisor.read_logs("echo",200)[1]))
                print("PASS actual",mode,"two authenticated same request ids, foreign reply ignored, exact cancel retained to provider result, peer unchanged, SDK duplicate response delivered once; callbacks once",flush=True)
                await hold(a,"cancel",3);await until(lambda:(base/"begin-3").exists())
                h3,c3=watch(p,"cancel",terminal);await send(a,{"t":"cancel","id":"cancel"})
                await reply(a,"cancel","cancelled","unknown")
                assert [x[0] for x in terminal].count(h3)==1 and (base/"cancel-3").exists()
                assert not (base/"done-3").exists()
                await hold(a,"crash",4);await until(lambda:(base/"begin-4").exists())
                h4,c4=watch(p,"crash",terminal);old=p.process("echo").process
                ids=ownership(p,"echo",selected);owned=[identity(pid) for pid in ids if pid]
                os.kill(ids[1],signal.SIGKILL)
                await reply(a,"crash","provider_restarted","unknown")
                assert [x[0] for x in terminal].count(h4)==1 and h4 not in p.host.router.calls
                await until(lambda:p.process("echo").process is not old and p.process("echo").state=="ready",15)
                await gone(owned)
                await hold(a,"crash",5);await until(lambda:(base/"begin-5").exists())
                h5,c5=watch(p,"crash",terminal);assert h5!=h4
                await send(b,{"t":"result","id":h4},{"n":999})
                await no_frame(a);assert p.host.router.calls.get(h5) is c5
                (base/"release-5").touch();assert await reply(a,"crash")=={"n":5}
                assert not (base/"done-4").exists() and [x[0] for x in terminal].count(h5)==1
                print("PASS actual",mode,"ordinary SDK cancel unknown, exact worker SIGKILL/restart provider_restarted unknown, stale old reply not assigned to fresh call; callbacks once",flush=True)
                await hold(a,"disconnect",6,True);await until(lambda:(base/"begin-6").exists())
                h6,c6=watch(p,"disconnect",terminal);await a.close()
                await until(lambda:(base/"cancel-6").exists() and h6 not in p.host.router.calls)
                assert [x[0] for x in terminal].count(h6)==1 and terminal[-1][2]["execution"]=="unknown"
                (base/"release-6").touch();await until(lambda:(base/"done-6").exists())
                assert [x[0] for x in terminal].count(h6)==1
                await send(b,{"t":"call","id":"peer","cap":"echo.whoami"})
                assert (await reply(b,"peer"))["pid"]==p.process("echo").endpoint.pid
                print("PASS actual",mode,"origin disconnect cancelled exact running SDK, terminal once/late reply ignored, independent peer authenticated",flush=True)
                if selected:
                    async with await authenticated(p) as c:
                        assert (await recv(c))[0]["t"]=="welcome"
                        await send(b,{"t":"call","id":"fault1","cap":"consumer.native_forward"},{"n":7})
                        await until(lambda:(base/"begin-7").exists());h7,_=watch(p,"fault1",terminal,"consumer.native_forward")
                        inner=[h for h,call in p.host.router.calls.items() if call.capability=="echo.native_hold" and call.caller.get("module")=="consumer"]
                        assert len(inner)==1 and inner[0] in p.host.calls.open
                        await hold(c,"fault2",8);await until(lambda:(base/"begin-8").exists());h8,_=watch(p,"fault2",terminal)
                        original=q._invoke
                        def corrupt(op,**kw):
                            value=original(op,**kw)
                            return [2**63-1] if op==2 and value else value
                        q._invoke=corrupt
                        (base/"release-7").touch();await until(lambda:(base/"done-7").exists())
                        await reply(b,"fault1","unavailable","unknown");await reply(c,"fault2","unavailable","unknown")
                        assert q.poisoned and not p.host.router.calls
                        row=(await p.host.calls.lookup(inner))[0]
                        assert row["ok"] is False and row["error"]=="unavailable" and row["caller"]["module"]=="consumer"
                        assert sum(r["callId"]==inner[0] for r in p.host.calls.recent_calls)==1
                        assert [x[0] for x in terminal].count(h7)==[x[0] for x in terminal].count(h8)==1
                        (base/"release-8").touch();await until(lambda:(base/"done-8").exists())
                        await no_frame(c)
                        await hold(c,"rejected",9);await reply(c,"rejected","unavailable","not_started")
                        assert not (base/"begin-9").exists() and [x[0] for x in terminal].count(h8)==1
                        print("PASS actual native corrupt reply ticket after real effect, all admitted unknown (not false not_started), original actual module CallLog error exactly once, late effect uncertain/no retry; fresh pre-send rejected not_started with zero effect",flush=True)
        if selected:assert q.handle is None and not q.records
    finally:f.close()
async def local_contract():
    from kernel.router import Router,Route
    from tests.unit.test_router_waiting import Box
    q=load(LIB.read_bytes(),DIGEST);calls=NativeCalls(q.lib)
    a,b=Box("a"),Box("b")
    r=Router(lambda *x:Route("b",b),lambda *x:None,native_waiting=q,native_calls=calls)
    ended=[]
    r.call(a,{"id":"a","cap":"b.write"},b"{}",host_id="exact",on_end=lambda body,error:ended.append(error))
    r.call(a,{"id":"duplicate","cap":"b.write"},b"{}",host_id="exact",on_end=lambda body,error:ended.append(error))
    assert len(b.frames)==1 and len(r.calls)==1 and ended[0]["execution"]=="not_started"
    r.answer(b,{"t":"result","id":"exact"},b"{}");r.answer(b,{"t":"result","id":"exact"},b"{}")
    assert len(ended)==2 and ended[1] is None and len(r.calls)==0
    r.call(a,{"id":"retired-reuse","cap":"b.write"},b"{}",host_id="exact",on_end=lambda body,error:ended.append(error))
    assert len(b.frames)==1 and ended[-1]["execution"]=="not_started" and not r.calls
    r.answer(b,{"t":"result","id":"exact"},b"{}");assert len(ended)==3
    # Same endpoint as origin and provider: provider-before-origin.
    r.call(b,{"id":"loop","cap":"b.write"},b"{}",on_end=lambda body,error:ended.append(error))
    r.endpoint_closed(b);assert ended[-1]["code"]=="provider_restarted"
    calls.close();q.close()
    print("PASS native duplicate exact host id rejected pre-send, duplicate answer ignored, disconnect role provider precedence, terminal once",flush=True)
async def main():
    assert ctypes.CDLL(None).prctl(36,1,0,0,0)==0
    await local_contract();await actual_cases(False);await actual_cases(True)
if __name__=="__main__":asyncio.run(main())
