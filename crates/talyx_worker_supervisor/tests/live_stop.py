"""Actual original authenticated Host/SDK, private committed native stop."""
import asyncio, ctypes, os, signal, subprocess, sys, time
from live_worker import (BINARY,SHA,NativeWorkerFixture,setup,actual,authenticated,Window,
                         ownership,identity,gone,fixture_child,active)
from host import native_worker_fixture as native

async def main():
    assert ctypes.CDLL(None).prctl(36,1,0,0,0)==0
    sentinel=subprocess.Popen([sys.executable,"-c","import time;time.sleep(120)"],start_new_session=True)
    fixture=NativeWorkerFixture(BINARY,SHA);setup(fixture)
    try:
        async with actual(fixture,True) as p:
            async with await authenticated(p) as socket:
                w=Window(socket);await w.start()
                peer=ownership(p,"consumer",True)
                def check():
                    assert sentinel.poll() is None and ownership(p,"consumer",True)==peer
                async def capture():
                    owner=p.process("echo");ids=ownership(p,"echo",True)
                    child=await fixture_child(w)
                    gate=owner.native_launch
                    private={os.readlink(f"/proc/self/fd/{fd}") for fd in (gate.stop_write,gate.stop_ack)}
                    for pid in (gate.receipt.worker,gate.receipt.guardian,child[0]):
                        from pathlib import Path
                        links=set()
                        for fd in Path(f"/proc/{pid}/fd").iterdir():
                            try:links.add(os.readlink(fd))
                            except FileNotFoundError:pass
                        assert not private & links
                    return owner.native_launch,[identity(x) for x in ids]+[child]
                async def reload():
                    await w.call("platform.modules.reload",{"id":"echo"});await p.ready("echo")
                gate,owned=await capture()
                await reload();await gone(owned);check()
                assert gate.stop_outcome=="native-ack-and-exit",gate.stop_outcome
                print("PASS actual original reload native ACK and exact exit, TERM-resistant descendant gone and reaped, peer/sentinel unchanged",flush=True)
                old_generation=gate.generation
                for fault in ("stale","foreign","truncated","duplicate"):
                    gate,owned=await capture()
                    raw=native._STOP.pack(b"TWST",1,gate.generation)
                    if fault=="stale":raw=native._STOP.pack(b"TWST",1,old_generation)
                    elif fault=="foreign":raw=native._STOP.pack(b"TWST",1,p.process("consumer").native_launch.generation)
                    elif fault=="truncated":raw=raw[:-1]
                    else:raw+=raw
                    assert os.write(gate.stop_write,raw)==len(raw)
                    os.close(gate.stop_write);gate.stop_write=None
                    assert await asyncio.wait_for(native._read_exact(gate.stop_ack,0,1),2)==b""
                    assert all(active(x) for x in owned)
                    assert (await w.call("echo.whoami",{}))["pid"]==gate.receipt.worker
                    await reload();await gone(owned);check()
                    assert gate.stop_outcome=="safety-cleanup-no-ack",gate.stop_outcome
                    print("PASS actual",fault,"private frame refused without signalling, later original authorized reload safety cleanup only",flush=True)
                gate,owned=await capture()
                original=native._read_exact
                async def truncate(fd,size,seconds):
                    raw=await original(fd,size,seconds)
                    return raw[:-1] if size==native._STOP.size else raw
                native._read_exact=truncate
                try:await reload()
                finally:native._read_exact=original
                await gone(owned);check()
                assert gate.stop_outcome=="safety-cleanup-no-ack"
                print("PASS actual native physical stop with deliberately truncated received ACK, never claimed native success",flush=True)
                gate,owned=await capture()
                async def lost(fd,size,seconds):
                    raw=await original(fd,size,seconds)
                    if size==native._STOP.size:raise native.NativeWorkerUnavailable()
                    return raw
                native._read_exact=lost
                try:await reload()
                finally:native._read_exact=original
                await gone(owned);check()
                assert gate.stop_outcome=="safety-cleanup-no-ack"
                print("PASS actual native stop with accepted ACK discarded at Host receive boundary, no false success",flush=True)
                gate,owned=await capture()
                # Real wrapper suspension blocks its control thread; original
                # authorized safety cleanup must end exact owned group.
                os.kill(gate.receipt.wrapper,signal.SIGSTOP)
                start=time.monotonic();await reload();elapsed=time.monotonic()-start
                await gone(owned);check()
                assert gate.stop_outcome=="safety-cleanup-no-ack" and elapsed>=native._STOP_SECONDS
                print("PASS actual suspended wrapper native ACK deadline",round(elapsed,3),"s, original exact-group safety cleanup",flush=True)
                gate,owned=await capture()
                await p.process("echo").stop()
                await gone(owned);check()
                assert gate.stop_outcome=="native-ack-and-exit"
                print("PASS actual original committed stop native ACK and exact exit; no restart",flush=True)
                await reload()
                gate,owned=await capture()
                peer_gate=p.process("consumer").native_launch
                peers=[identity(x) for x in ownership(p,"consumer",True)]
        await gone(owned+peers)
        assert gate.stop_outcome==peer_gate.stop_outcome=="native-ack-and-exit"
        assert sentinel.poll() is None
        print("PASS actual original Host.close native ACK/exit both owned groups, unrelated sentinel unaffected",flush=True)
    finally:
        fixture.close()
        sentinel.terminate();sentinel.wait(timeout=3)

if __name__=="__main__":asyncio.run(main())
