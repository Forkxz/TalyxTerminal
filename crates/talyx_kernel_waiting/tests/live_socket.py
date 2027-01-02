"""Actual original SDK via isolated single-owner native socket, not a mock."""
import asyncio,contextlib,ctypes,fcntl,os,struct,sys,time
from unittest.mock import patch
from live_framing import (fixture,benchmark,actual,authenticated,ownership,identity,gone,recv,send,ack,repeated,item,end,no_frame,until,wire,ContractError)
from kernel.native_socket import NativeSocket,_QUEUE

async def real_socket(owned=False):
    f,base=fixture(False,native_socket=True,owned=owned)
    seen={};adopted={}
    original_read=NativeSocket.read_frame
    original_create=f.create_socket
    async def observe(self):
        env,body=await original_read(self)
        seen.setdefault(self,(env.get("t"),env.get("cap")))
        return env,body
    def create(process,gate,pid,sock):
        n=struct.unpack("I",fcntl.ioctl(sock,0x541B,struct.pack("I",0)))[0] # Linux FIONREAD; no payload read
        inode=os.fstat(sock.fileno()).st_ino
        result=original_create(process,gate,pid,sock)
        if owned:
            assert sock.fileno()==result.fd and result.handle is None and result.raw is sock
            assert result not in f._runtime.sockets.values()
        else:assert sock.fileno()==-1 and os.fstat(result.fd).st_ino==inode
        adopted[result]=(n,inode)
        return result
    f.create_socket=create
    try:
        with patch.object(NativeSocket,"read_frame",observe):
            async with actual(f,True) as p:
                echo=p.process("echo");g=echo.native_launch;ep=echo.endpoint;conn=g.framing
                assert isinstance(conn,NativeSocket) and conn is ep.writer is ep.framing
                assert g.receipt.worker==ep.pid and seen[conn]==("event","echo.pinged") and adopted[conn][0]>0
                assert conn.read_registered and conn.fd in conn.loop._selector.get_map()
                if owned:
                    assert conn.raw is None and os.fstat(conn.fd).st_ino==adopted[conn][1]
                    assert conn.handle==f._runtime.handle and f._runtime.sockets[conn.registry_key] is conn
                    assert f._runtime.socket_count()==2
                    # Wrong/unregistered generation lookup does not touch either
                    # existing independently authenticated worker.
                    assert conn.lib.talyx_runtime_socket_recv(f._runtime.handle,65536)==-1
                    print("PASS actual runtime-owned socket deferred until registered pending generation, same inode, exact owner inventory 2; foreign key refused",flush=True)
                before=len(f._framing_generations)
                r,w=await asyncio.open_connection("127.0.0.1",p.host.supervisor.port)
                w.write(wire.frame({"t":"hello","module":"echo","pid":os.getpid(),"token":"fixture-invalid"})+
                        wire.frame({"t":"event","cap":"echo.pinged"},b'{"n":-999}'))
                await w.drain()
                with contextlib.suppress(ConnectionResetError):assert await asyncio.wait_for(r.read(),3)==b""
                w.close()
                with contextlib.suppress(ConnectionResetError):await w.wait_closed()
                assert len(f._framing_generations)==before
                # Explicit selected preauth cap and partial EOF, no frame or
                # credential body handed to Rust.
                for raw in (struct.pack("<II",1024*1024+1,0),struct.pack("<II",2,wire.MAX_BODY+1),b"\x02\0\0"):
                    r,w=await asyncio.open_connection("127.0.0.1",p.host.supervisor.port)
                    w.write(raw);await w.drain();w.write_eof()
                    with contextlib.suppress(ConnectionResetError):assert await asyncio.wait_for(r.read(),3)==b""
                    w.close()
                    with contextlib.suppress(ConnectionResetError):await w.wait_closed()
                assert len(f._framing_generations)==before
                print("PASS actual native socket single detached same inode, exact receipt PID, kernel",adopted[conn][0],"post-hello bytes retained, unauthenticated hello, oversize and short preauth refused before adoption",flush=True)
                async with await authenticated(p) as ws:
                    assert (await recv(ws))[0]["t"]=="welcome"
                    await send(ws,{"t":"sub","id":"evt","sub":"event","cap":"echo.pinged"});await ack(ws,"evt")
                    prior=dict(conn.metrics);await p.call("echo.native_fragment")
                    for expected in (b'{ "n" : 31 }',b'{"n":32}',b'{"n":33}'):
                        raw=await asyncio.wait_for(ws.recv(),3);head,_,body=raw.partition(b"\n");assert body==expected
                    assert conn.metrics["partial_reads"]>prior["partial_reads"] and conn.metrics["coalesced_frames"]>prior["coalesced_frames"]
                    bad=b"X"*(wire.MAX_BODY+1)
                    try:wire.frame({"t":"call"},bad)
                    except ContractError as e:expected=e.to_dict()
                    n=conn.metrics["encoded_frames"]
                    try:ep.deliver({"t":"call"},bad)
                    except ContractError as e:assert e.to_dict()==expected
                    else:raise AssertionError("oversize admitted")
                    assert conn.metrics["encoded_frames"]==n
                    del bad
                    assert await p.call("consumer.echo_twice")=={"text":"hi"}
                    await repeated(ws,"s","stream",40,"cursor",base)
                    (base/"next-40").touch();await item(ws,"stream",40,2,"next")
                    (base/"finish-40").touch();await end(ws,"stream");await no_frame(ws)
                    print("PASS actual native-owned bidirectional calls, exact fragmented/coalesced opaque event bytes, cursor/stream once terminal and original too-large error/no write",flush=True)
                    await p.call("echo.native_pause_read")
                    payload="X"*1024*1024;started=time.monotonic()
                    calls=[asyncio.create_task(p.call("echo.echo",{"text":payload})) for _ in range(24)]
                    await until(lambda:conn.get_write_buffer_size()>0,2)
                    queued=conn.get_write_buffer_size()
                    flush=asyncio.create_task(ep.flush(timeout=5))
                    await asyncio.sleep(.05);assert not flush.done() and not all(x.done() for x in calls)
                    results=await asyncio.wait_for(asyncio.gather(*calls),12);await flush
                    assert all(row=={"text":payload} for row in results)
                    assert conn.metrics["max_allocated"]<=_QUEUE and conn.get_write_buffer_size()==0 and not conn.write_registered
                    print("PASS actual slow original SDK native queue",queued,"max allocated",conn.metrics["max_allocated"],"bytes, drain waited, 24x1MiB replies exact",round(time.monotonic()-started,3),"s",flush=True)
                    for fault,reason in (("oversize-body","oversize"),("oversize-head","oversize"),("bad-json","invalid-envelope"),("truncated","truncated"),("clean-eof","clean-eof")):
                        process=p.process("echo");old=process.process;g=process.native_launch;c=g.framing
                        owned_processes=[identity(x) for x in ownership(p,"echo",True)]
                        try:await asyncio.wait_for(p.call("echo.native_frame_fault",{"kind":fault}),6)
                        except ContractError as e:assert e.code=="provider_restarted" and e.execution=="unknown",(fault,e.to_dict())
                        else:raise AssertionError("fault admitted")
                        await until(lambda:c.handle is None)
                        assert c.reason==reason and not c.read_registered and not c.write_registered,(fault,c.reason)
                        await until(lambda:p.process("echo").process is not old and p.process("echo").state=="ready",15);await gone(owned_processes)
                        fresh=p.process("echo").native_launch
                        if owned:
                            assert c.registry_key not in f._runtime.sockets
                            assert f._runtime.socket_count()==2
                            assert fresh.framing.registry_key!=c.registry_key
                            assert c.lib.talyx_runtime_socket_recv(f._runtime.handle,c.registry_key)==-1
                            assert c.lib.talyx_runtime_socket_free(f._runtime.handle,c.registry_key)==-1
                        assert fresh.framing is not c and fresh.generation!=g.generation
                        assert (await p.call("echo.whoami"))["pid"]==fresh.receipt.worker
                        print("PASS actual native socket",fault,"old readiness unregistered/dropped, pending unknown, fresh exact generation",flush=True)
                        await p.host.reload("echo");await p.ready("echo")
                    await send(ws,{"t":"unsub","sub":"event"})
                # Ensure normal Host close also closes the exact owned sockets.
                current=[p.process(m).native_launch.framing for m in ("echo","consumer")]
                listener=p.host.supervisor.server
            assert all(c.handle is None and not c.read_registered and not c.write_registered for c in current)
            assert listener.closed and listener.sock.fileno()==-1 and not listener.tasks
            if owned:assert not f._runtime.sockets and not f._runtime.handle
            print("PASS actual original Host.close native sockets/selector/accept and all accepted tasks retired",flush=True)
    finally:f.close()

async def overflow(owned=False):
    f,base=fixture(False,native_socket=True,owned=owned)
    try:
        async with actual(f,True) as p:
            echo=p.process("echo");old=echo.process;g=echo.native_launch;c=g.framing
            peer=p.process("consumer").native_launch.framing
            await p.call("echo.native_pause_read")
            payload="Q"*1024*1024
            calls=[asyncio.create_task(p.call("echo.echo",{"text":payload})) for _ in range(56)]
            results=await asyncio.wait_for(asyncio.gather(*calls,return_exceptions=True),15)
            assert c.reason=="queue-capacity" and c.handle is None and not c.read_registered and not c.write_registered
            assert c.metrics["max_allocated"]<=_QUEUE and c.metrics["max_allocated"]>_QUEUE-2*1024*1024
            errors=[x for x in results if isinstance(x,ContractError)]
            assert errors and any(x.execution=="unknown" for x in errors)
            assert peer.handle is not None
            await until(lambda:p.process("echo").process is not old and p.process("echo").state=="ready",15)
            assert p.process("echo").native_launch.framing is not c
            print("PASS actual native queue overflow failclosed",c.metrics["max_allocated"],"of",_QUEUE,"allocated bytes; terminal errors",len(errors),"unknown",sum(x.execution=="unknown" for x in errors),"old fd unregistered, peer alive, fresh generation no replay",flush=True)
    finally:f.close()
async def cancelled_close(owned=False):
    f,_=fixture(False,native_socket=True,bench=True,owned=owned)
    try:
        async with actual(f,True) as p:
            conns=[p.process(m).native_launch.framing for m in ("echo","consumer")]
            listener=p.host.supervisor.server
            # Genuine original worker stop is paused before execution so
            # caller cancellation is deterministic; actual shutdown still runs.
            process=p.process("echo");original=process.stop
            started=asyncio.Event();release=asyncio.Event()
            async def delayed():
                started.set();await release.wait();return await original()
            with patch.object(process,"stop",delayed):
                stopping=asyncio.create_task(p.host.supervisor.stop_all())
                await asyncio.wait_for(started.wait(),2);stopping.cancel()
                await asyncio.sleep(.05);assert not stopping.done()
                release.set()
                try:await asyncio.wait_for(stopping,8)
                except asyncio.CancelledError:pass
                else:raise AssertionError("cancelled shutdown reported success")
                assert all(c.handle is None and not c.read_registered and not c.write_registered for c in conns)
                assert listener.closed and listener.sock.fileno()==-1 and not listener.tasks
                if owned:assert f._runtime.socket_count()==0
            print("PASS actual cancelled original stop_all waits owned socket/reader/writer/accept task retirement before cancellation returned",flush=True)
    finally:f.close()

async def main():
    assert ctypes.CDLL(None).prctl(36,1,0,0,0)==0
    owned="--owned" in sys.argv
    await real_socket(owned);await overflow(owned);await cancelled_close(owned)
    if owned:
        for mode in (False,True,True,False):
            await benchmark(False,native_socket=True,owned=mode,unified_socket=True)
        return
    for framing,socket in ((False,False),(True,False),(False,True),(False,True),(True,False),(False,False)):
        await benchmark(framing,native_socket=socket)
if __name__=="__main__":asyncio.run(main())
