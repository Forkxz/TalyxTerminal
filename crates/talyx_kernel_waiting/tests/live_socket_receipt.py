"""Reuse genuine original receipt fault/cancel fixture against the raw listener."""
import asyncio,ctypes,subprocess,sys
from live_framing import fixture,actual,authenticated,ownership
from live_receipt import (gate_delayed,cancelled_spawn,cancelled_stop,superseded,malformed,interrupted,wrong_hello)
from tests.platform.harness import prepare
from tests.platform.test_window import Window
async def main():
    assert ctypes.CDLL(None).prctl(36,1,0,0,0)==0
    owned="--owned" in sys.argv
    f,_=fixture(False,native_socket=True,bench=True,owned=owned)
    prepare(f.official,("late",))
    # Reuse original receipt oracle with the same selected waiting ledger,
    # other three optional ledgers off.
    if not owned:f._inflight_enabled=f._streams_enabled=f._events_enabled=False
    sentinel=subprocess.Popen([sys.executable,"-c","import time; time.sleep(120)"],start_new_session=True,stdin=subprocess.DEVNULL,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
    adopted=[];original=f.create_socket
    def create(process,gate,pid,sock):
        c=original(process,gate,pid,sock)
        if owned:
            bind=c.bind_registry_key
            def observed(key):
                assert c.raw is sock and c.handle is None
                bind(key)
                assert sock.fileno()==-1 and f._runtime.sockets[key] is c
                adopted.append(gate.generation)
            c.bind_registry_key=observed
        else:adopted.append(gate.generation)
        return c
    f.create_socket=create
    try:
        async with actual(f,True) as p:
            async with await authenticated(p) as socket:
                w=Window(socket);await w.start()
                echo=ownership(p,"echo",True);consumer=ownership(p,"consumer",True)
                raws=[]
                n=len(adopted);await gate_delayed(p,w,raws);assert len(adopted)==n+1
                n=len(adopted);await cancelled_spawn(p,w);assert len(adopted)==n
                await cancelled_stop(p,w);assert len(adopted)==n
                await superseded(p,w,True);assert len(adopted)==n
                await superseded(p,w,False);assert len(adopted)==n+1
                n=len(adopted);await malformed(p,w,raws,sentinel);assert len(adopted)==n
                await interrupted(p,w,sentinel);assert len(adopted)==n
                await wrong_hello(p,w);assert len(adopted)==n
                assert ownership(p,"echo",True)==echo and ownership(p,"consumer",True)==consumer
                assert sentinel.poll() is None
                print("PASS actual raw socket auth/receipt/cancellation shared original policy; zero native adopters for all denied generations, only two acknowledged authorized late workers",flush=True)
    finally:f.close();sentinel.terminate();sentinel.wait(timeout=5)
if __name__=="__main__":asyncio.run(main())
