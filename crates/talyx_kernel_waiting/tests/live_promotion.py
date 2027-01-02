"""Actual original authenticated SDK/window atomic waiting promotion fixture."""
import asyncio,ctypes,os,time,sys
from live_calls import fixture,actual,authenticated,hold,reply,until,send,recv,no_frame
from live_streams import EXTRA as STREAM_EXTRA,repeated,ack,end
from tests.platform.harness import write_contract

LATE_STREAM="""
from collections.abc import AsyncIterator
@module.stream(cursor=True)
async def native_once(params:Empty,call:Call,cursor=None)->AsyncIterator[dict[str,str]]:
    "Synthetic cursor-bearing original SDK stream."
    Path(__file__).with_name("stream-"+str(cursor)).touch()
    yield {"observed":str(cursor)},cursor
"""
PARK="""
@module.action(effects=["read"])
async def native_park(input:Empty,call:Call)->Empty:
    "Park one genuine synthetic read call until cancelled."
    await asyncio.Event().wait()
    return {}
@module.stream()
async def native_park_stream(params:Empty,call:Call)->AsyncIterator[dict[str,int]]:
    "Park one genuine synthetic stream until cancelled."
    await asyncio.Event().wait()
    yield {"n":0}
"""
def setup_fixture(*,triple=False,recorded_waiting=False,module_read=False,outbound_budget=None,receive_budget=None,batched_read_status=False,waiting_budget=None,bulk_receive=False):
    f,base=fixture(True,registry=True,coordinated=True,unified=True,promotion=True,owned=triple or "--owned" in sys.argv,direct=triple,triple=triple,recorded=recorded_waiting,recorded_waiting=recorded_waiting,module_read=module_read,outbound_budget=outbound_budget,receive_budget=receive_budget,batched_read_status=batched_read_status,waiting_budget=waiting_budget,bulk_receive=bulk_receive)
    echo=base/"entry.py";echo.write_text(echo.read_text()+STREAM_EXTRA+PARK);write_contract(f.official/"echo")
    late=f.official/"late/backend/entry.py";late.write_text(late.read_text()+LATE_STREAM);write_contract(f.official/"late")
    return f,base,late.parent
async def queued(p,expected):
    await until(lambda:len([x for x in p.host.router.native_waiting.records.values() if x.item.module=="late"])==expected)
async def start_late(p):
    late=await p.host.start_module(p.host.catalog.get("late"))
    await until(lambda:late.endpoint is not None and late.state=="starting")
    return late
async def fifo_reentrant():
    f,base,late_base=setup_fixture()
    try:
        async with actual(f,True) as p:
            r=p.host.router;prom=r.native_promotion;q=r.native_waiting
            async with await authenticated(p) as a,await authenticated(p) as b:
                wa,_=await recv(a);wb,_=await recv(b);ea=p.host.sessions[wa["session"]];eb=p.host.sessions[wb["session"]]
                initial=(prom.commits,prom.refusals);late=await start_late(p);ep=late.endpoint
                await send(a,{"t":"call","id":"first","cap":"late.ping"});await queued(p,1)
                await send(b,{"t":"call","id":"drop-call","cap":"late.ping"});await queued(p,2)
                await send(b,{"t":"sub","id":"drop-req","sub":"drop-stream","cap":"late.native_once","cursor":"drop"});await queued(p,3)
                await send(a,{"t":"sub","id":"keep-req","sub":"keep-stream","cap":"late.native_once","cursor":"keep"});await queued(p,4)
                await send(a,{"t":"sub","id":"dup-req","sub":"keep-stream","cap":"late.native_once","cursor":"dup"});await queued(p,5)
                rows=list(q.records.values());original=ep.deliver;observed=[]
                def reenter(env,body=b""):
                    if env.get("t")=="call" and env.get("cap")=="late.ping":
                        c=r.calls[env["id"]]
                        assert c.origin_id=="first" and q.records.get(rows[0].ticket) is None
                        assert all(q.records.get(x.ticket) is x for x in rows[1:])
                        observed.append(("call",c.origin_id))
                        # Actual synchronous original dispatch callback,
                        # real authenticated other window's exact later tickets.
                        r.receive(eb,{"t":"cancel","id":"drop-call"},b"")
                        r.receive(eb,{"t":"unsub","sub":"drop-stream"},b"")
                        assert q.records.get(rows[1].ticket) is None and q.records.get(rows[2].ticket) is None
                    elif env.get("t")=="sub" and env.get("cap")=="late.native_once":
                        s=r.subscriptions[env["sub"]];observed.append(("sub",s.origin_id))
                        assert s.origin_id=="keep-stream" and q.records.get(rows[3].ticket) is None
                    return original(env,body)
                ep.deliver=reenter
                (late_base/"admit").touch();await p.ready("late")
                await reply(b,"drop-call","cancelled","not_started")
                await reply(b,"drop-req","cancelled","not_started")
                await ack(a,"keep-req");await ack(a,"dup-req","unavailable")
                head,body=await recv(a);assert head["t"]=="item" and head["sub"]=="keep-stream" and body=={"observed":"keep"} and head["cursor"]=="keep"
                await end(a,"keep-stream")
                await until(lambda:(late_base/"began").exists())
                (late_base/"answer").touch();assert (await reply(a,"first"))["readyAt"]
                assert observed==[("call","first"),("sub","keep-stream")] and not (late_base/"stream-drop").exists() and not (late_base/"stream-dup").exists()
                assert not q.records and not q.poisoned and (prom.commits-initial[0],prom.refusals-initial[1])==(3,1),(prom.commits,prom.refusals,initial,list(q.records))
                await no_frame(a);await no_frame(b)
                print("PASS actual mixed FIFO promotion commits waiting+active before original forward, reentrant authenticated cancel/unsub removes later exact tickets, duplicate stream refused not_started, only original first call/keep stream dispatched",flush=True)
    finally:f.close()

async def stop_restart(*,triple=False):
    f,base,late_base=setup_fixture(triple=triple)
    try:
        async with actual(f,True) as p:
            r=p.host.router;prom=r.native_promotion
            async with await authenticated(p) as a:
                await recv(a);initial=prom.commits;late=await start_late(p);old=late.endpoint;old_key=r.native_registry.key(old)
                await send(a,{"t":"call","id":"old","cap":"late.ping"});await queued(p,1)
                old_ticket=next(x.ticket for x in r.native_waiting.records.values() if x.item.origin_id=="old")
                await p.host.stop_module("late","reload");await reply(a,"old","unavailable")
                assert not (late_base/"began").exists() and old_ticket not in r.native_waiting.records
                late=await start_late(p);assert r.native_registry.key(late.endpoint)>old_key
                await send(a,{"t":"call","id":"fresh","cap":"late.ping"});await queued(p,1)
                (late_base/"admit").touch();await p.ready("late");await until(lambda:(late_base/"began").exists())
                (late_base/"answer").touch();assert (await reply(a,"fresh"))["readyAt"]
                await no_frame(a);assert prom.commits-initial==1 and not r.native_waiting.records
                print("PASS actual original stop before ready retires old queued generation, true fresh SDK only receives fresh ticket, no replay",flush=True)
    finally:f.close()

async def expiry_crossing():
    f,base,late_base=setup_fixture()
    try:
        async with actual(f,True) as p:
            r=p.host.router;prom=r.native_promotion
            async with await authenticated(p) as a:
                await recv(a);initial=(prom.commits,prom.refusals);late=await start_late(p)
                await send(a,{"t":"call","id":"expiry","cap":"late.ping"});await queued(p,1)
                row=next(x for x in r.native_waiting.records.values() if x.item.origin_id=="expiry")
                loop=asyncio.get_running_loop()
                real=prom.lib.talyx_runtime_promote_prepare;crossed=[]
                def crossing(*args):
                    plan=real(*args)
                    if args[1]==row.ticket:
                        assert plan
                        # Real monotonic deadline crossing after a nonmutating
                        # native prepare, intentionally delay in fixture boundary.
                        time.sleep(max(0,row.item.deadline-loop.time()+.02));crossed.append(True)
                    return plan
                prom.lib.talyx_runtime_promote_prepare=crossing
                try:
                    await asyncio.sleep(max(0,row.item.deadline-loop.time()-.5))
                    (late_base/"admit").touch();await p.ready("late")
                    await reply(a,"expiry","unavailable","not_started")
                finally:prom.lib.talyx_runtime_promote_prepare=real
                assert crossed and not (late_base/"began").exists() and (prom.commits-initial[0],prom.refusals-initial[1])==(0,1)
                assert not r.native_waiting.poisoned and not r.native_calls.poisoned and not r.native_waiting.records
                await no_frame(a)
                print("PASS actual original 30s deadline crosses after native prepare before commit: abandoned exact plan, original native expiry once not_started, no SDK effect or domain poison",flush=True)
    finally:f.close()

async def corruption(case):
    f,base,late_base=setup_fixture()
    try:
        async with actual(f,True) as p:
            r=p.host.router;prom=r.native_promotion
            async with await authenticated(p) as a:
                await recv(a)
                await repeated(a,"healthy","stream",81,"cursor",base)
                await hold(a,"existing",82);await until(lambda:(base/"begin-82").exists())
                late=await start_late(p)
                await send(a,{"t":"call","id":"queued","cap":"late.ping"});await queued(p,1)
                row=next(x for x in r.native_waiting.records.values() if x.item.origin_id=="queued")
                observed=[]
                prep=prom.lib.talyx_runtime_promote_prepare;commit=prom.lib.talyx_runtime_promote_commit
                def bad_prepare(*args):
                    if args[1]!=row.ticket:return prep(*args)
                    if case=="wrong":
                        bad=list(args);bad[7]=r.native_registry.key(p.process("echo").endpoint)
                        plan=prep(*bad);assert not plan;observed.append("wrong-refused");return plan
                    plan=prep(*args)
                    assert plan;observed.append(plan)
                    if case=="pre":
                        # Hide real unused plan number. Exact owner abort
                        # must free it without a commit or replay.
                        return 0
                    return plan
                def bad_commit(h,plan,now):
                    actual=commit(h,plan,now)
                    if case=="post":observed.append(actual);return -9
                    raise AssertionError("preflight refusal attempted commit")
                prom.lib.talyx_runtime_promote_prepare=bad_prepare
                prom.lib.talyx_runtime_promote_commit=bad_commit
                try:
                    (late_base/"admit").touch();await p.ready("late")
                    # Current pending is unsent; prior admitted call unknown.
                    await reply(a,"queued","unavailable","not_started")
                    await reply(a,"existing","unavailable","unknown")
                finally:
                    prom.lib.talyx_runtime_promote_prepare=prep;prom.lib.talyx_runtime_promote_commit=commit
                assert observed and not (late_base/"began").exists() and r.native_waiting.poisoned and r.native_calls.poisoned
                assert not r.native_streams.poisoned and not r.native_events.poisoned
                if case=="post":assert observed[-1]==1 and prom.ambiguous==1
                else:assert prom.preflight_faults==1 and prom.ambiguous==0
                await send(a,{"t":"unsub","sub":"stream"});await until(lambda:(base/"cancel-81").exists())
                await repeated(a,"fresh","fresh",83,"cursor",base)
                await send(a,{"t":"unsub","sub":"fresh"});await until(lambda:(base/"cancel-83").exists())
                await no_frame(a)
                print("PASS actual",case,"promotion fault: wrong/hidden preflight or true commit lost ACK; unsent queued not_started once, prior admitted call unknown once, healthy actual SDK stream/cancel works, no replay",flush=True)
    finally:f.close()

async def capacity():
    f,base,late_base=setup_fixture()
    try:
        async with actual(f,True) as p:
            r=p.host.router;prom=r.native_promotion
            async with await authenticated(p) as parked,await authenticated(p) as a:
                await recv(parked);await recv(a)
                initial=(prom.commits,prom.refusals);late=await start_late(p)
                await send(a,{"t":"call","id":"full","cap":"late.ping"});await queued(p,1)
                count=4096-len(r.native_calls.records)
                assert count>4000
                for i in range(count):
                    await send(parked,{"t":"call","id":f"park-{i}","cap":"echo.native_park"})
                await until(lambda:len(r.native_calls.records)==4096,25)
                assert len(r.calls)==4096
                (late_base/"admit").touch();await p.ready("late")
                await reply(a,"full","unavailable","not_started")
                assert len(r.calls)==4096 and (prom.commits-initial[0],prom.refusals-initial[1])==(1,1)
                assert not r.native_calls.poisoned and not r.native_waiting.poisoned and not r.native_waiting.records
                assert not (late_base/"began").exists()
                await parked.close();await until(lambda:len(r.calls)<16,20)
                assert (await p.call("echo.whoami"))["pid"]==p.process("echo").endpoint.pid
                print("PASS actual 4096 active call capacity with",count,"real authorized parked SDK calls: native promotion FULL removes only waiting ticket, not_started, no target effect, all parked retired and fresh genuine call succeeds",flush=True)
    finally:f.close()

async def stream_capacity():
    f,base,late_base=setup_fixture()
    try:
        async with actual(f,True) as p:
            r=p.host.router;prom=r.native_promotion
            async with await authenticated(p) as parked,await authenticated(p) as a:
                await recv(parked);await recv(a)
                initial=(prom.commits,prom.refusals);late=await start_late(p)
                await send(a,{"t":"sub","id":"full","sub":"full","cap":"late.native_once","cursor":"full"});await queued(p,1)
                # The real SDK language follower subscribes asynchronously
                # even while late is starting. Count only after the exact
                # original baseline SDK subscriptions have been admitted.
                # Otherwise a legitimate fourth stream races parked #4092.
                await until(lambda:{"echo","consumer","late"}=={
                    x.stream.origin.module for x in r.native_streams.records.values()
                    if x.stream.capability=="platform.settings.changes"
                } and any(x.stream.capability=="echo.ticks" and x.stream.origin.module=="consumer"
                          for x in r.native_streams.records.values()))
                count=4096-len(r.native_streams.records);assert count>4000
                async def acks():
                    for i in range(count):
                        head,_=await recv(parked,15);assert head["t"]=="result" and head["id"]==f"park-{i}",head
                reading=asyncio.create_task(acks())
                for i in range(count):
                    await send(parked,{"t":"sub","id":f"park-{i}","sub":f"park-{i}","cap":"echo.native_park_stream"})
                await asyncio.wait_for(reading,60)
                await until(lambda:len(r.native_streams.records)==4096,20)
                (late_base/"admit").touch();await p.ready("late")
                await ack(a,"full","unavailable")
                assert len(r.native_streams.records)==4096 and (prom.commits-initial[0],prom.refusals-initial[1])==(1,1)
                assert not r.native_streams.poisoned and not r.native_waiting.poisoned and not r.native_waiting.records
                assert not (late_base/"stream-full").exists()
                await parked.close();await until(lambda:len(r.native_streams.records)<16,20)
                await repeated(a,"fresh","fresh",91,"cursor",base)
                await send(a,{"t":"unsub","sub":"fresh"});await until(lambda:(base/"cancel-91").exists())
                print("PASS actual 4096 active stream capacity with",count,"real authorized parked original SDK subscriptions: native promotion FULL removes only waiting, no target source, not_started and fresh actual stream/cancel succeeds",flush=True)
    finally:f.close()

async def main():
    assert ctypes.CDLL(None).prctl(36,1,0,0,0)==0
    await fifo_reentrant();await stop_restart();await expiry_crossing()
    for case in ("wrong","pre","post"):await corruption(case)
    await capacity();await stream_capacity()
    from live_registry import integrated,readiness_fault
    from live_calls import actual_cases as calls
    from live_streams import actual_cases as streams
    from live_events import actual_cases as events
    owned="--owned" in sys.argv
    await integrated(True,True,True,owned=owned);await readiness_fault(True,True,True,owned=owned)
    if owned:
        from live_retirement import reentrant,failure
        await reentrant(True,True,owned=True)
        await failure(False,True,True,owned=True)
        await failure(True,True,True,owned=True)
    await calls(True,registry=True,coordinated=True,unified=True,promotion=True,owned=owned)
    await streams(True,registry=True,coordinated=True,unified=True,promotion=True,owned=owned)
    await events(True,registry=True,coordinated=True,unified=True,promotion=True,owned=owned)
if __name__=="__main__":asyncio.run(main())
