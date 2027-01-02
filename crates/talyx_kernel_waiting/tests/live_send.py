"""Real authenticated original Host/window/SDK direct native FIFO barrier."""
import asyncio,ctypes,os,signal
from unittest.mock import patch
from live_calls import fixture,actual,authenticated,hold,reply,watch,until,send,recv,no_frame,ownership,identity,gone
from live_streams import EXTRA as STREAM_EXTRA,repeated,sub,ack,item,end
from tests.platform.harness import write_contract

EXTRA="""
class LargeInput(Model):
    n:int
    text:str
@module.action(effects=["write"])
async def native_large(input:LargeInput,call:Call)->dict[str,int]:
    "Actual synthetic receipt of exactly one large fixture message."
    base=Path(__file__).parent
    with (base/"direct-large-received").open("a") as f:f.write(str(input.n)+"\\n")
    return {"n":input.n,"length":len(input.text)}
@module.action(effects=["read"])
async def native_pause_direct(input:Empty,call:Call)->Empty:
    "Temporarily pause original SDK socket reader for actual backpressure."
    transport=call.process.writer.transport
    transport.pause_reading()
    asyncio.get_running_loop().call_later(4,transport.resume_reading)
    return {}
"""
def setup_fixture():
    f,base=fixture(True,registry=True,coordinated=True,unified=True,promotion=True,owned=True,direct=True)
    entry=base/"entry.py";entry.write_text(entry.read_text()+STREAM_EXTRA+EXTRA);write_contract(f.official/"echo")
    return f,base

async def direct():
    f,base=setup_fixture()
    try:
        async with actual(f,True) as p:
            r=p.host.router;ns=r.native_send;echo=p.process("echo");ep=echo.endpoint;conn=ep.framing
            staged=[];forwarded=[];orig_pump=conn.pump_accepted_frame;orig_deliver=ep.deliver
            def observe_pump(size):
                snapshot=ns._snapshot(conn.registry_key);kind,ticket,origin,provider,request=snapshot[3:8]
                ledger=r.native_calls if kind==1 else r.native_streams
                matches=[row for row in ledger.records.values() if row.ticket==ticket]
                assert len(matches)==1 and matches[0].origin==origin and matches[0].provider==provider==conn.registry_key
                assert size==snapshot[-1] and snapshot[0]>=size
                staged.append((kind,ticket,origin,provider,request))
                orig_pump(size)
            def observe_deliver(env,body=b""):
                if env.get("t") in ("call","sub") and env.get("from",{}).get("origin")=="user":forwarded.append(env.get("cap"))
                return orig_deliver(env,body)
            conn.pump_accepted_frame=observe_pump;ep.deliver=observe_deliver
            async with await authenticated(p) as a,await authenticated(p) as b:
                wa,_=await recv(a);wb,_=await recv(b)
                initial=ns.commits
                await send(a,{"t":"call","id":"spoof","cap":"echo.native_hold","from":{"origin":"platform"}},{"n":100})
                h,_=await recv(a);assert h["id"]=="spoof" and h["err"]["code"]=="permission_denied"
                assert ns.commits==initial and not (base/"begin-100").exists()
                await hold(a,"same",1,True);await until(lambda:(base/"begin-1").exists())
                terminal=[];h1,c1=watch(p,"same",terminal)
                await hold(b,"same",2);await until(lambda:(base/"begin-2").exists())
                assert ns.commits==initial+2 and len(staged)==2 and staged[0][2]!=staged[1][2]
                assert forwarded==[]
                await send(b,{"t":"result","id":h1},{"n":99});await no_frame(a)
                await send(a,{"t":"cancel","id":"same"});await until(lambda:(base/"cancel-1").exists())
                assert not (base/"cancel-2").exists()
                (base/"release-1").touch();(base/"release-2").touch()
                assert await reply(a,"same")=={"n":1};assert await reply(b,"same")=={"n":2}
                assert len(terminal)==1
                await repeated(a,"stream","same",3,"exact-cursor",base)
                await sub(a,"duplicate","same",4,"wrong");await ack(a,"duplicate","unavailable")
                assert not (base/"begin-4").exists() and not r.native_streams.poisoned
                await send(a,{"t":"unsub","sub":"same"});await until(lambda:(base/"cancel-3").exists())
                assert ns.commits==initial+3 and staged[-1][0]==2 and forwarded==[]
                # Real native rejection of wrong generation, original target
                # queue and ordered active ledger independently unchanged.
                orig=ns.lib.talyx_runtime_send
                def wrong(h,kind,ticket,origin,provider,request,*args):
                    assert provider==conn.registry_key
                    return orig(h,kind,ticket,origin,65536,request,*args)
                with patch.object(ns.lib,"talyx_runtime_send",wrong):
                    await hold(a,"wrong",5);await reply(a,"wrong","unavailable","not_started")
                assert not (base/"begin-5").exists() and conn.handle and not r.native_calls.poisoned
                await hold(a,"current",6);await until(lambda:(base/"begin-6").exists())
                (base/"release-6").touch();assert await reply(a,"current")=={"n":6}
                # Real provider restart with an accepted active call, no
                # stale response or forwarded replay to replacement.
                await hold(a,"reload",7);await until(lambda:(base/"begin-7").exists())
                old=echo.process;oldkey=conn.registry_key
                owned=[identity(pid) for pid in ownership(p,"echo",True)]
                await p.host.reload("echo");await p.ready("echo");await gone(owned)
                await reply(a,"reload","unavailable","unknown")
                fresh=p.process("echo").endpoint.framing
                assert fresh.registry_key!=oldkey and conn.handle is None
                await send(a,{"t":"call","id":"fresh","cap":"echo.whoami"})
                assert (await reply(a,"fresh"))["pid"]==p.process("echo").endpoint.pid
                assert not (base/"done-7").exists() and ns.commits==initial+6
                # Actual module-to-module write retains original durable
                # CallLog and original separate admission/delivery.
                await send(a,{"t":"call","id":"two-hop","cap":"consumer.native_forward"},{"n":8})
                await until(lambda:(base/"begin-8").exists())
                inner=[h for h,c in r.calls.items() if c.capability=="echo.native_hold" and c.caller.get("module")=="consumer"]
                assert len(inner)==1 and inner[0] in p.host.calls.open and ns.commits==initial+7
                (base/"release-8").touch();assert await reply(a,"two-hop")=={"n":8}
                row=(await p.host.calls.lookup(inner))[0]
                assert row["ok"] is True and row["caller"]["module"]=="consumer"
                assert sum(x["callId"]==inner[0] for x in p.host.calls.recent_calls)==1
                # Real pending provider follows Stage76 promotion exactly;
                # no implicit reuse of Stage78 direct admission.
                late_base=f.official/"late/backend"
                late=await p.host.start_module(p.host.catalog.get("late"))
                await until(lambda:late.endpoint is not None and late.state=="starting")
                old_promotions=r.native_promotion.commits
                await send(a,{"t":"call","id":"waiting","cap":"late.ping"})
                await until(lambda:any(x.origin_id=="waiting" for x in r.waiting))
                assert ns.commits==initial+7
                (late_base/"admit").touch();await p.ready("late")
                await until(lambda:(late_base/"began").exists())
                (late_base/"answer").touch();assert (await reply(a,"waiting"))["readyAt"]
                assert ns.commits==initial+7 and r.native_promotion.commits==old_promotions+1
                await p.host.stop_module("late","reload")
                print("PASS actual same Stage78-selected Host retains original module write CallLog exactly once and prior Stage76 waiting promotion without direct barrier reuse",flush=True)
                print("PASS actual direct original user calls+cursor stream exact active ticket and actual FIFO bytes visible before pump, two authenticated same IDs/cancel/foreign result, duplicate/stale/unauthorized not_started/no marker, original delivery not duplicated, exact reload/new generation no replay",flush=True)
    finally:f.close()

async def ack_fault(after,kind):
    f,base=setup_fixture()
    try:
        async with actual(f,True) as p:
            r=p.host.router;ns=r.native_send;ep=p.process("echo").endpoint;conn=ep.framing
            old=ep.process.process;prior=[];seen=[];orig=ns.lib.talyx_runtime_send
            async with await authenticated(p) as a,await authenticated(p) as b:
                await recv(a);await recv(b)
                if kind==1:
                    await hold(b,"prior",10);await until(lambda:(base/"begin-10").exists())
                    watch(p,"prior",prior)
                else:await repeated(b,"prior","prior",10,"prior",base)
                def corrupt(h,k,ticket,origin,provider,request,head,n,body,bn,out):
                    assert k==kind and provider==conn.registry_key
                    if after:
                        ret=orig(h,k,ticket,origin,provider,request,head,n,body,bn,out)
                        assert ret==1
                        actual=ns._snapshot(provider)
                        assert actual[3:8]==[k,ticket,origin,provider,request] and actual[0]>=actual[-1]
                        seen.append(actual)
                        out[8]+=1 # genuine native commit, corrupted acknowledgement
                    return 1 # forged success without queue commit when before
                with patch.object(ns.lib,"talyx_runtime_send",corrupt):
                    if kind==1:await hold(a,"fault",11)
                    else:await sub(a,"fault","fault",11,"fault")
                    await reply(a,"fault","unavailable","unknown")
                if kind==1:
                    await reply(b,"prior","unavailable","unknown");assert len(prior)==1
                else:await end(b,"prior","unavailable")
                assert len(seen)==int(after) and ns.ambiguous==1 and conn.handle is None
                assert not conn.read_registered and not conn.write_registered
                assert not (base/"begin-11").exists() and not (base/"done-11").exists()
                await until(lambda:p.process("echo").process is not old and p.process("echo").state=="ready",15)
                await no_frame(a);await no_frame(b)
                assert not (base/"begin-11").exists()
                # Other ledger is usable at fresh scope. No replay of fault.
                if kind==1:
                    await repeated(a,"healthy","healthy",12,"ok",base)
                    await send(a,{"t":"unsub","sub":"healthy"})
                else:
                    await hold(a,"healthy",12);await until(lambda:(base/"begin-12").exists())
                    (base/"release-12").touch();assert await reply(a,"healthy")=={"n":12}
                print("PASS actual direct native",("true queue+ledger commit malformed ACK" if after else "forged precommit success"),"kind",kind,"current and prior unknown once, exact socket closed before further pump, no current SDK marker/replay, healthy unrelated domain works",flush=True)
    finally:f.close()

async def backpressure():
    f,base=setup_fixture()
    try:
        async with actual(f,True) as p:
            r=p.host.router;ns=r.native_send;conn=p.process("echo").endpoint.framing
            async with await authenticated(p) as a:
                await recv(a)
                await p.call("echo.native_pause_direct")
                initial=ns.commits;refusals=ns.refusals
                result={}
                async def collect():
                    for _ in range(56):
                        h,b=await recv(a,25);assert h["id"] not in result
                        result[h["id"]]=(h,b)
                reader=asyncio.create_task(collect())
                blob="X"*1024*1024
                for n in range(56):await send(a,{"t":"call","id":f"large-{n}","cap":"echo.native_large"},{"n":n,"text":blob})
                await asyncio.wait_for(reader,30)
                ok=[];refused=[]
                for n in range(56):
                    h,b=result[f"large-{n}"]
                    if h["t"]=="result":assert b=={"n":n,"length":len(blob)};ok.append(n)
                    else:
                        assert h["err"]["execution"]=="not_started" and h["err"]["effects"]=="none",h
                        refused.append(n)
                observed=[int(x) for x in (base/"direct-large-received").read_text().splitlines()]
                assert ok and refused and observed==ok and ns.commits-initial==len(ok) and ns.refusals-refusals==len(refused),(ok,refused,observed)
                assert conn.metrics["max_allocated"]<=32*1024*1024 and conn.metrics["max_allocated"]>30*1024*1024
                assert conn.handle and not r.native_calls.poisoned and not conn.write_registered
                await send(a,{"t":"call","id":"fresh","cap":"echo.whoami"})
                assert (await reply(a,"fresh"))["pid"]==p.process("echo").endpoint.pid
                print("PASS actual direct paused original SDK 56x1MiB, accepted FIFO exactly",len(ok),"known prequeue refusals",len(refused),"no SDK markers for refused, max allocated",conn.metrics["max_allocated"],"prior accepted bytes retained/drained, healthy generation",flush=True)
    finally:f.close()

async def partial_loss():
    f,base=setup_fixture()
    try:
        async with actual(f,True) as p:
            r=p.host.router;ns=r.native_send;conn=p.process("echo").endpoint.framing
            async with await authenticated(p) as a:
                await recv(a);await p.call("echo.native_pause_direct")
                initial=ns.commits
                blob="Y"*1024*1024
                for n in range(12):await send(a,{"t":"call","id":f"partial-{n}","cap":"echo.native_large"},{"n":100+n,"text":blob})
                await until(lambda:ns.commits-initial==12,3)
                await until(lambda:0<conn._counts()[1]<conn._counts()[2],2)
                pending,allocated=conn._counts()[1:]
                assert pending>0 and allocated>pending
                old=p.process("echo").process
                ids=ownership(p,"echo",True);owned=[identity(pid) for pid in ids]
                os.kill(ids[1],signal.SIGKILL)
                replies={}
                for _ in range(12):
                    h,b=await recv(a,10)
                    assert h["t"]=="error" and h["err"]["code"]=="provider_restarted" and h["err"]["execution"]=="unknown",h
                    assert h["id"] not in replies;replies[h["id"]]=h
                assert set(replies)=={f"partial-{n}" for n in range(12)}
                await until(lambda:p.process("echo").process is not old and p.process("echo").state=="ready",15)
                await gone(owned)
                fresh=p.process("echo").endpoint.framing
                assert fresh.registry_key!=conn.registry_key and conn.handle is None and not conn.read_registered and not conn.write_registered
                await send(a,{"t":"call","id":"fresh","cap":"echo.whoami"})
                assert (await reply(a,"fresh"))["pid"]==p.process("echo").endpoint.pid
                await no_frame(a)
                # Original worker was deliberately paused before all sends,
                # genuine queue admitted and partially handed to OS, no replay.
                assert not (base/"direct-large-received").exists()
                print("PASS actual SDK SIGKILL with accepted pending queue",pending,"allocated",allocated,"partial prefix",allocated-pending,"12 exact unknown terminals, no synthetic effect marker or replay, fresh actual generation works",flush=True)
    finally:f.close()

async def main():
    assert ctypes.CDLL(None).prctl(36,1,0,0,0)==0
    await direct()
    for after,kind in ((False,1),(True,1),(True,2)):await ack_fault(after,kind)
    await backpressure();await partial_loss()
if __name__=="__main__":asyncio.run(main())
