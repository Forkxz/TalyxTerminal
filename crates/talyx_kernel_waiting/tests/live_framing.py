"""Original authenticated module IPC; synthetic isolated SDK/Host only."""
import asyncio,ctypes,hashlib,json,os,signal,statistics,struct,sys,time
from pathlib import Path
from unittest.mock import patch
ROOT=Path(__file__).resolve().parents[3]
sys.path.insert(0,str(ROOT/"crates/talyx_worker_supervisor/tests"))
from live_worker import BINARY,SHA,NativeWorkerFixture,setup,actual,authenticated,ownership,identity,gone
from live_streams import EXTRA as STREAM_EXTRA,send,recv,ack,item,end,no_frame,until,repeated
from tests.platform.harness import write_contract
from talyx_sdk import wire
from talyx_sdk.errors import ContractError
from kernel.native_framing import NativeConnection
LIB=Path(os.environ["TALYX_KERNEL_WAITING_LIBRARY"]).resolve()
DIGEST=hashlib.sha256(LIB.read_bytes()).hexdigest()
EXTRA="""
import struct
class FrameFault(Model):
    kind: str
@module.action(effects=["read"])
async def native_fragment(input:Empty,call:Call)->Empty:
    "Write controlled fragments on the actual original SDK writer."
    writer=call.process.writer
    raw=wire.frame({"t":"event","cap":"echo.pinged"},b'{ "n" : 31 }')
    for part in (raw[:2],raw[2:7],raw[7:12],raw[12:]):
        writer.write(part);await writer.drain();await asyncio.sleep(.025)
    writer.write(wire.frame({"t":"event","cap":"echo.pinged"},b'{"n":32}')+
                 wire.frame({"t":"event","cap":"echo.pinged"},b'{"n":33}'))
    await writer.drain()
    return {}
@module.action(effects=["read"])
async def native_frame_fault(input:FrameFault,call:Call)->Empty:
    "Inject one disposable original SDK pipe fault."
    writer=call.process.writer
    if input.kind=="oversize-body":
        raw=struct.pack("<II",2,wire.MAX_BODY+1)+b"{}"
    elif input.kind=="oversize-head":
        raw=struct.pack("<II",1024*1024+1,0)
    elif input.kind=="bad-json":
        raw=struct.pack("<II",1,0)+b"{"
    elif input.kind=="truncated":
        raw=struct.pack("<II",12,8)+b'{"t":'
    elif input.kind=="clean-eof":
        raw=b""
    else:raise ValueError("fixture kind")
    if raw:writer.write(raw);await writer.drain()
    if input.kind in ("truncated","clean-eof"):
        writer.close();await writer.wait_closed()
    await asyncio.sleep(10)
    return {}
@module.action(effects=["write"])
async def native_encode_probe(input:Empty,call:Call)->Empty:
    "Synthetic marker if a real original request gets to the SDK."
    Path(__file__).with_name("encode-probe-began").touch()
    return {}
@module.action(effects=["read"])
async def native_pause_read(input:Empty,call:Call)->Empty:
    "Temporarily pause the actual original SDK socket reader."
    transport=call.process.writer.transport
    transport.pause_reading()
    asyncio.get_running_loop().call_later(1.5,transport.resume_reading)
    return {}
# Actual hello and first post-hello valid frame use one original SDK write.
# Only in copied SDK process, never contract generation or Host.
if os.environ.get("TALYX_MODULE")=="echo":
    _after_stream_frame=wire.frame
    def _coalesced_hello(envelope,body=b""):
        raw=_after_stream_frame(envelope,body)
        if envelope.get("t")=="hello":
            return raw+_after_stream_frame({"t":"event","cap":"echo.pinged"},b'{"n":-1}')
        return raw
    wire.frame=_coalesced_hello
"""
def fixture(framing,bench=False,native_socket=False,owned=False,unified_socket=False):
    unified_socket=owned or unified_socket
    f=NativeWorkerFixture(BINARY,SHA,waiting_binary=LIB,waiting_digest=DIGEST,inflight=True,streams=True,events=True,framing=framing,native_socket=native_socket,registry=unified_socket,coordinated=unified_socket,unified=unified_socket,promotion=unified_socket,owned_sockets=owned)
    setup(f);entry=f.official/"echo/backend/entry.py"
    if not bench:
        entry.write_text(entry.read_text()+STREAM_EXTRA+EXTRA);write_contract(f.official/"echo")
        consumer=f.official/"consumer/backend/entry.py"
        consumer.write_text(consumer.read_text().replace('STATE["tasks"] = [asyncio.create_task(_follow(ctx)), asyncio.create_task(_call_late(ctx))]','STATE["tasks"] = []'))
        write_contract(f.official/"consumer")
    return f,entry.parent
def percentile(values,p):
    ordered=sorted(values);return round(ordered[max(0,min(len(ordered)-1,int(len(ordered)*p)-1))],3) if ordered else None
async def real_cases(framing):
    f,base=fixture(framing);mode="native" if framing else "original"
    seen={};buffered={}
    exact_class=NativeConnection.read_frame
    exact_create=f.create_framing
    async def observe(self):
        env,body=await exact_class(self)
        seen.setdefault(self,(env.get("t"),env.get("cap"))) # no raw frame or credentials
        return env,body
    def create(process,gate,pid,reader,writer):
        result=exact_create(process,gate,pid,reader,writer)
        if result is not None:buffered[result]=len(reader._buffer) # fixture-only observation, read not modified
        return result
    f.create_framing=create
    try:
        with patch.object(NativeConnection,"read_frame",observe):
            async with actual(f,True) as p:
                echo=p.process("echo");gate=echo.native_launch;endpoint=echo.endpoint
                conn=gate.framing
                assert (conn is not None)==framing
                if framing:
                    assert conn is endpoint.framing and gate.receipt.worker==endpoint.pid
                    assert seen[conn]==("event","echo.pinged") and buffered[conn]>0,(seen.get(conn),buffered.get(conn))
                    try:f.create_framing(echo,gate,endpoint.pid,conn.reader,conn.writer)
                    except ContractError:pass
                    else:raise AssertionError("duplicate connection codec admitted")
                    before=len(f._framing_generations)
                    # Unknown synthetic token: original auth rejects before codec.
                    reader,writer=await asyncio.open_connection("127.0.0.1",p.host.supervisor.port)
                    writer.write(wire.frame({"t":"hello","module":"echo","pid":os.getpid(),"token":"fixture-invalid"})+
                                 wire.frame({"t":"event","cap":"echo.pinged"},b'{"n":-999}'))
                    await writer.drain();assert await asyncio.wait_for(reader.read(),3)==b""
                    writer.close();await writer.wait_closed();assert len(f._framing_generations)==before
                    print("PASS actual post-hello buffered",buffered[conn],"bytes first original event retained, native codec exact current receipt/PID; duplicate and unauth hello refused before native",flush=True)
                async with await authenticated(p) as ws:
                    assert (await recv(ws))[0]["t"]=="welcome"
                    await send(ws,{"t":"sub","id":"evt","sub":"event","cap":"echo.pinged"});await ack(ws,"evt")
                    if framing:before=dict(conn.metrics)
                    await p.call("echo.native_fragment")
                    for expected in (b'{ "n" : 31 }',b'{"n":32}',b'{"n":33}'):
                        raw=await asyncio.wait_for(ws.recv(),3);head,_,body=raw.partition(b"\n");head=json.loads(head)
                        assert head["t"]=="item" and head["sub"]=="event" and body==expected,(head,len(body))
                    if framing:
                        assert conn.metrics["partial_reads"]>before["partial_reads"]
                        assert conn.metrics["coalesced_frames"]>before["coalesced_frames"]
                        print("PASS actual native fragmented/coalesced original SDK writes",conn.metrics["partial_reads"]-before["partial_reads"],conn.metrics["coalesced_frames"]-before["coalesced_frames"],"observed native split/coalesced boundaries",flush=True)
                    # Existing sender too-large error unchanged, no write.
                    bad=b"X"*(wire.MAX_BODY+1)
                    expected_error=None
                    try:wire.frame({"t":"call"},bad)
                    except ContractError as exc:expected_error=exc.to_dict()
                    before_size=endpoint.writer.transport.get_write_buffer_size()
                    try:endpoint.deliver({"t":"call"},bad)
                    except ContractError as exc:assert exc.to_dict()==expected_error and expected_error["code"]=="too_large"
                    else:raise AssertionError("outbound oversize admitted")
                    assert endpoint.writer.transport.get_write_buffer_size()==before_size
                    del bad
                    assert await p.call("consumer.echo_twice")=={"text":"hi"}
                    await repeated(ws,"s","stream",40,"cursor",base)
                    (base/"next-40").touch();await item(ws,"stream",40,2,"next")
                    (base/"finish-40").touch();await end(ws,"stream");await no_frame(ws)
                    print("PASS actual",mode,"original-authenticated bidirectional calls, byte-exact opaque event payloads including whitespace, original outbound too-large error/no write, exact cursor/stream and duplicate terminal unchanged",flush=True)
                    # Original writer/drain is retained. Pause the real SDK
                    # transport and drive enough actual call frames to queue.
                    await p.call("echo.native_pause_read")
                    payload="X"*1024*1024
                    started=time.monotonic()
                    calls=[asyncio.create_task(p.call("echo.echo",{"text":payload})) for _ in range(24)]
                    await until(lambda:endpoint.writer.transport.get_write_buffer_size()>0,2)
                    queued=endpoint.writer.transport.get_write_buffer_size()
                    flushing=asyncio.create_task(endpoint.flush(timeout=5))
                    await asyncio.sleep(.05)
                    assert not flushing.done() and not all(x.done() for x in calls)
                    results=await asyncio.wait_for(asyncio.gather(*calls),12);await flushing
                    assert len(results)==24 and all(row=={"text":payload} for row in results)
                    print("PASS actual",mode,"slow SDK reader original writer queued",queued,"bytes, actual drain waited, all 24x1MiB replies exact",round(time.monotonic()-started,3),"s",flush=True)
                    if framing:
                        cases=(("oversize-body","oversize"),("oversize-head","oversize"),("bad-json","invalid-envelope"),("truncated","truncated"),("clean-eof","clean-eof"))
                        for fault,reason in cases:
                            process=p.process("echo");old=process.process;g=process.native_launch;codec=g.framing
                            old_ids=ownership(p,"echo",True);owned=[identity(x) for x in old_ids if x]
                            try:await asyncio.wait_for(p.call("echo.native_frame_fault",{"kind":fault}),6)
                            except ContractError as e:assert e.code=="provider_restarted" and e.execution=="unknown",(fault,e.to_dict())
                            else:raise AssertionError("malformed connection admitted")
                            await until(lambda:codec.handle is None)
                            assert codec.reason==reason,(fault,codec.reason)
                            await until(lambda:p.process("echo").process is not old and p.process("echo").state=="ready",15);await gone(owned)
                            fresh=p.process("echo").native_launch
                            assert fresh.framing is not codec and fresh.generation!=g.generation
                            assert (await p.call("echo.whoami"))["pid"]==fresh.receipt.worker
                            print("PASS actual native",fault,reason,"original endpoint closed, pending call unknown, exact old handle gone and fresh original authenticated generation",flush=True)
                            # Reset original restart budget via original reload.
                            await p.host.reload("echo");await p.ready("echo")
                        assert conn.metrics["encoded_frames"]>0 and conn.metrics["read_bytes"]>0
                    await send(ws,{"t":"unsub","sub":"event"})
    finally:f.close()
async def corrupt_encode():
    f,base=fixture(True)
    try:
        async with actual(f,True) as p:
            old=p.process("echo").process;gate=p.process("echo").native_launch;conn=gate.framing
            owned=[identity(x) for x in ownership(p,"echo",True)]
            before=conn.metrics["encoded_frames"]
            original=conn.lib.talyx_framing_encode
            def corrupt(handle,head,h,body,b,out,length):
                result=original(handle,head,h,body,b,out,length)
                if handle==conn.handle and result==0:
                    out[0]^=1 # test fault in exact returned native bytes
                return result
            conn.lib.talyx_framing_encode=corrupt
            try:
                try:await asyncio.wait_for(p.call("echo.native_encode_probe"),5)
                except ContractError as e:assert e.code=="unavailable" and e.execution=="unknown",e.to_dict()
                else:raise AssertionError("corrupt frame appeared authorized")
            finally:conn.lib.talyx_framing_encode=original
            await until(lambda:conn.handle is None)
            assert conn.reason=="native-encode" and conn.metrics["encoded_frames"]==before and not (base/"encode-probe-began").exists()
            await until(lambda:p.process("echo").process is not old and p.process("echo").state=="ready",15);await gone(owned)
            assert p.process("echo").native_launch.framing is not conn
            print("PASS actual native malformed returned encode bytes caught before original writer, already-admitted unknown, SDK synthetic action marker absent, exact fresh authenticated generation",flush=True)
    finally:f.close()
async def benchmark(framing,native_socket=False,owned=False,unified_socket=False):
    f,_=fixture(framing,bench=True,native_socket=native_socket,owned=owned,unified_socket=unified_socket);lags=[];stop=asyncio.Event()
    async def probe():
        while not stop.is_set():
            start=time.perf_counter();await asyncio.sleep(.005);lags.append((time.perf_counter()-start-.005)*1000)
    try:
        async with actual(f,True) as p:
            await p.call("consumer.bench",{"rows":10000,"calls":5})
            t=asyncio.create_task(probe());start=time.perf_counter()
            try:r=await p.call("consumer.bench",{"rows":10000,"calls":300})
            finally:stop.set();await t
            elapsed=time.perf_counter()-start
            assert len(r["pages"])==300 and r["ticks"]
            result={"framing":"runtime-socket" if owned else "unified-separate-socket" if unified_socket else "native-socket" if native_socket else "native" if framing else "original","pages":300,"rows_per_page":10000,"elapsed_s":round(elapsed,3),"pages_per_s":round(300/elapsed,2),"ticks":len(r["ticks"]),"lag_samples":len(lags)}
            for name,values in (("page_ms",r["pages"]),("tick_ms",r["ticks"]),("loop_lag_ms",lags)):
                result[name]={f"p{int(p*100)}":percentile(values,p) for p in (.5,.95,.99)}
            print("PASS matched actual original two-hop benchmark "+json.dumps(result,sort_keys=True),flush=True)
    finally:f.close()
async def main():
    assert ctypes.CDLL(None).prctl(36,1,0,0,0)==0
    await real_cases(False);await real_cases(True)
    await corrupt_encode()
    await benchmark(False);await benchmark(True);await benchmark(True);await benchmark(False)
if __name__=="__main__":asyncio.run(main())
