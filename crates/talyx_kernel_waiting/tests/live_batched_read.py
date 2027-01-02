"""Actual selected batched read status, original SDK/Host and same socket.

Reuses the existing genuine socket/pressure/module-read/budget fixtures via
explicit test constructor selection. No fake entry, new route or user IO.
"""
import asyncio,ctypes,sys
from unittest.mock import patch
from live_socket import real_socket,overflow,cancelled_close
from live_framing import fixture,actual,authenticated,recv,send,ownership,identity,gone,until,ContractError,NativeWorkerFixture

async def malformed_receipt():
    # Original fixture worker actually sends a real response; consumer
    # background subscriptions disabled by existing non-bench fixture.
    for field,reason in ((0,"native-length"),(2,"native-consume"),(3,"native-count")):
        f,_=fixture(False,native_socket=True,owned=True)
        try:
            async with actual(f,True) as p:
                process=p.process("echo");old=process.process;conn=process.endpoint.framing
                peer=p.process("consumer").endpoint.framing
                assert f._runtime.batched_read_status and peer.handle
                old_key=conn.registry_key;workers=[identity(pid) for pid in ownership(p,"echo",True)]
                lib=f._runtime.lib;original=lib.talyx_runtime_socket_peek_counts
                fired=[]
                def corrupt(h,key,out,n):
                    status=original(h,key,out,n)
                    if key==old_key and status==1 and not fired:
                        fired.append(True)
                        if field==0:out[0]=1024*1024+1
                        elif field==2:out[2]+=1
                        else:out[3]=out[4]+1
                    return status
                async with await authenticated(p) as ws:
                    assert (await recv(ws))[0]["t"]=="welcome"
                    with patch.object(lib,"talyx_runtime_socket_peek_counts",corrupt):
                        await send(ws,{"t":"call","id":"malformed","cap":"echo.echo"},{"text":"real original"})
                        h,b=await recv(ws,8)
                        assert h["id"]=="malformed" and h["t"]=="error" and h["err"]["execution"]=="unknown",h
                    assert fired and conn.reason==reason and not conn.handle
                    await until(lambda:p.process("echo").process is not old and p.process("echo").state=="ready",15)
                    await gone(workers)
                    fresh=p.process("echo").endpoint.framing
                    assert fresh.registry_key!=old_key and peer.handle and f._runtime.sockets.get(old_key) is None
                    row=(ctypes.c_uint32*5)(*[0xffffffff]*5)
                    assert original(f._runtime.handle,old_key,row,5)==-1 and list(row)==[0xffffffff]*5
                    await send(ws,{"t":"call","id":"fresh","cap":"echo.echo"},{"text":"fresh"})
                    h,b=await recv(ws);assert h["t"]=="result" and h["id"]=="fresh" and b=={"text":"fresh"}
                    print("PASS genuine malformed combined receipt",reason,"exact old owner closed, current unknown once, independent peer and fresh auth unchanged",flush=True)
        finally:f.close()

async def main():
    assert ctypes.CDLL(None).prctl(36,1,0,0,0)==0
    original=NativeWorkerFixture.__init__
    def selected(self,*args,**kwargs):
        # Explicit fixture-only choice on real owned-socket modes; standalone
        # and all original no-batch modes remain unchanged.
        if kwargs.get("owned_sockets"):kwargs["batched_read_status"]=True
        original(self,*args,**kwargs)
    with patch.object(NativeWorkerFixture,"__init__",selected):
        if "--read" in sys.argv:
            # Original module-read direct and waiting test entry.
            import live_module_read
            await live_module_read.main();return
        if "--faults" in sys.argv:await malformed_receipt();return
        if "--budget" in sys.argv:
            from live_budget import pending,staged,raw_delivery,sweep
            await sweep(48);await sweep(64,True);await staged();await pending();await raw_delivery();return
        await real_socket(True);await overflow(True);await cancelled_close(True);await malformed_receipt()
if __name__=="__main__":asyncio.run(main())
