"""Explicit disposable Linux raw listener and single owned native IPC socket.

The original supervisor authorizes the exact hello before the only fd handoff.
The asyncio selector observes readiness only after handoff, with no socket IO.
"""
from __future__ import annotations
import asyncio
import ctypes
import socket
import orjson
from talyx_sdk import wire
from talyx_sdk.errors import ContractError
from talyx_sdk.i18n import platform_t
from .native_runtime import AggregateQueueUnavailable,RuntimeUnavailable
from .native_framing import FrameUnavailable,NativeConnection,_HEAD,_BODY,_BUFFER,_CHUNK

_QUEUE=32*1024*1024

class ExactHelloReader:
    def __init__(self,sock):
        self.sock=sock;self.bytes_read=0
    async def readexactly(self,n):
        if not 0<=n<=_HEAD+_BODY:raise FrameUnavailable("hello-size")
        data=bytearray()
        while len(data)<n:
            chunk=await asyncio.get_running_loop().sock_recv(self.sock,n-len(data))
            if not chunk:raise asyncio.IncompleteReadError(bytes(data),n)
            data.extend(chunk)
        if self.bytes_read==0:
            if n!=8:raise FrameUnavailable("hello-header")
            h,b=wire.HEADER.unpack(data)
            if not 0<h<=_HEAD or b>_BODY:raise FrameUnavailable("hello-size")
        self.bytes_read+=n
        return bytes(data)

class RawListener:
    """Only the selected disposable fixture uses raw accepts."""
    def __init__(self,handler):
        self.handler=handler
        self.sock=socket.socket(socket.AF_INET,socket.SOCK_STREAM)
        self.sock.setblocking(False);self.sock.bind(("127.0.0.1",0));self.sock.listen(100)
        self.sockets=(self.sock,)
        self.tasks={};self.closed=False;self.errors=0
        self.accept=asyncio.create_task(self._accept())
    async def _accept(self):
        loop=asyncio.get_running_loop()
        while not self.closed:
            sock,_=await loop.sock_accept(self.sock)
            # Keep hello tasks bounded too, independent of native generation cap.
            if len(self.tasks)>=128:sock.close();continue
            t=asyncio.create_task(self.handler(sock));self.tasks[t]=sock;t.add_done_callback(self._done)
    def _done(self,t):
        sock=self.tasks.pop(t,None)
        if sock is not None:sock.close() # detached or never-started holder
        if not t.cancelled() and t.exception() is not None:self.errors+=1
    def close(self):
        self.closed=True;self.accept.cancel()
        for t in list(self.tasks):t.cancel()
    async def wait_closed(self):
        await asyncio.gather(self.accept,*list(self.tasks),return_exceptions=True)
        # Accept cancellation has retired its selector registration before drop.
        self.sock.close()

class NativeSocket:
    """Own one fd via Rust. No Python socket reads, writes or duplicate after detach."""
    def __init__(self,lib,sock,*,runtime=None):
        self.lib=lib
        self.loop=asyncio.get_running_loop()
        lib.talyx_socket_abi.argtypes=[];lib.talyx_socket_abi.restype=ctypes.c_uint32
        if lib.talyx_socket_abi()!=1 or wire.MAX_BODY!=_BODY or wire.HEADER.format!="<II":raise FrameUnavailable("socket-abi")
        lib.talyx_socket_adopt.argtypes=[ctypes.c_int];lib.talyx_socket_adopt.restype=ctypes.c_void_p
        for name in ("recv","pump"):
            f=getattr(lib,"talyx_socket_"+name);f.argtypes=[ctypes.c_void_p];f.restype=ctypes.c_int32
        for name in ("peek","counts"):
            f=getattr(lib,"talyx_socket_"+name);f.argtypes=[ctypes.c_void_p,ctypes.POINTER(ctypes.c_uint32)];f.restype=ctypes.c_int32
        lib.talyx_socket_take.argtypes=[ctypes.c_void_p,ctypes.c_void_p,ctypes.c_size_t];lib.talyx_socket_take.restype=ctypes.c_int32
        lib.talyx_socket_enqueue.argtypes=[ctypes.c_void_p,ctypes.c_void_p,ctypes.c_size_t,ctypes.c_void_p,ctypes.c_size_t];lib.talyx_socket_enqueue.restype=ctypes.c_int32
        lib.talyx_socket_free.argtypes=[ctypes.c_void_p];lib.talyx_socket_free.restype=None
        self.runtime=runtime;self.raw=None
        self.fd=sock.fileno();self.handle=None
        if runtime is None:
            self.fd=sock.detach()
            self.handle=lib.talyx_socket_adopt(self.fd) # consumes even on refusal
            if not self.handle:raise FrameUnavailable("socket-adopt")
        else:
            # Original authenticated pending endpoint is registered before the
            # single detach. No post-hello Python reads/writes.
            runtime._owner()
            self.raw=sock
            for name in ("recv","peek","take","enqueue","pump","counts"):
                old=getattr(lib,"talyx_socket_"+name);typed=getattr(lib,"talyx_runtime_socket_"+name)
                typed.argtypes=[ctypes.c_void_p,ctypes.c_uint64,*old.argtypes[1:]];typed.restype=old.restype
        self.reason=None;self.reading=False;self.read_ready=asyncio.Event();self.drained=asyncio.Event();self.drained.set()
        self.read_registered=False;self.write_registered=False
        self.metrics={k:0 for k in ("chunks","read_bytes","frames","partial_reads","coalesced_frames","max_pending","encoded_frames","encoded_bytes","max_queued","max_allocated","read_waits","write_waits")}
    @property
    def can_bind(self):return bool(self.handle or self.raw is not None)
    def _native(self,name,*args):
        if self.runtime is None:return getattr(self.lib,"talyx_socket_"+name)(self.handle,*args)
        self.runtime._owner()
        if self.registry_key not in self.runtime.sockets or self.runtime.sockets[self.registry_key] is not self:
            self._fail("runtime-socket-owner")
        return getattr(self.lib,"talyx_runtime_socket_"+name)(self.runtime.handle,self.registry_key,*args)
    def bind_registry_key(self,key):
        if self.runtime is not None:
            if not self.can_bind or self.raw is None or hasattr(self,"registry_key") or asyncio.get_running_loop() is not self.loop:
                self._fail("registry-rebind")
            self.registry_key=key
            raw=self.raw;self.raw=None
            self.runtime.adopt_socket(key,self,raw.detach())
            self.handle=self.runtime.handle # owner, not a socket pointer
            return
        self._check()
        if hasattr(self,"registry_key"):self._fail("registry-rebind")
        self.lib.talyx_socket_bind_generation.argtypes=[ctypes.c_void_p,ctypes.c_uint64]
        self.lib.talyx_socket_bind_generation.restype=ctypes.c_int32
        self.lib.talyx_socket_generation.argtypes=[ctypes.c_void_p]
        self.lib.talyx_socket_generation.restype=ctypes.c_int32
        self._status(self.lib.talyx_socket_bind_generation(self.handle,key))
        if self.lib.talyx_socket_generation(self.handle)!=key:self._fail("registry-generation")
        self.registry_key=key
    def _check(self):
        if asyncio.get_running_loop() is not self.loop or not self.handle:raise FrameUnavailable(self.reason or "closed")
    def _fail(self,reason):
        if self.reason is None:self.reason=reason
        self.close()
        raise FrameUnavailable(reason)
    def _status(self,status):
        if status==0:return
        self._fail({-2:"oversize",-3:"truncated",-4:"clean-eof",-5:"socket-io",-6:"queue-capacity",-8:"receive-capacity"}.get(status,"native-socket"))
    def _receive_state(self):
        if self.runtime is None or self.runtime.receive_budget is None:return None
        try:
            state=self.runtime.receive_budget_state()
            if self.registry_key not in state["owners"]:raise RuntimeUnavailable()
            return state
        except RuntimeUnavailable:self._fail("receive-budget-receipt")
    def _receive_verified(self,prior,n,take=False):
        if prior is None:return
        after=self._receive_state()
        key=self.registry_key
        p,c=prior["owners"][key];q,d=after["owners"][key]
        peers={k:v for k,v in prior["owners"].items() if k!=key}
        if {k:v for k,v in after["owners"].items() if k!=key}!=peers:self._fail("receive-budget-peer")
        if take:
            expected=0 if p==n and c>prior["headroom"] else c
            if q!=p-n or d!=expected:self._fail("receive-budget-consume")
        elif n>=0:
            if q!=p+n or not c<=d<=self.runtime.receive_allowance(prior,key):self._fail("receive-budget-growth")
            if n==0 and d!=c:self._fail("receive-budget-idle")
        elif n==-8:
            # The native read consumed a bounded stack chunk but never
            # granted decoder growth beyond the exact live allowance.
            if d>c or q!=0:self._fail("receive-budget-refusal")
        self.metrics["max_decoder_capacity"]=max(self.metrics.get("max_decoder_capacity",0),d)
    def _counts(self,values=None):
        self._check()
        if values is None:
            values=(ctypes.c_uint32*3)()
            self._status(self._native("counts",values))
        a,b,c=values
        if a>_BUFFER or not 0<=b<=c<=_QUEUE:self._fail("native-count")
        self.metrics["max_pending"]=max(self.metrics["max_pending"],a)
        self.metrics["max_queued"]=max(self.metrics["max_queued"],b)
        self.metrics["max_allocated"]=max(self.metrics["max_allocated"],c)
        return a,b,c
    def get_write_buffer_size(self):
        return self._counts()[1] if self.handle else 0
    @property
    def transport(self):return self
    def is_closing(self):return not self.handle
    async def read_frame(self):
        self._check()
        if self.reading:self._fail("dual-reader")
        self.reading=True
        try:
            while True:
                self._check()
                before=None
                if self.runtime is not None and self.runtime.batched_read_status:
                    receipt=(ctypes.c_uint32*5)()
                    status=self._native("peek_counts",receipt,5)
                    if status not in (0,1):self._status(status)
                    h,b=lengths=receipt[:2]
                    if status==0 and (h or b):self._fail("native-length")
                    # Original independent count bounds and metrics; only the
                    # two consecutive native queries have been combined.
                    before=self._counts(receipt[2:])[0]
                else:
                    lengths=(ctypes.c_uint32*2)()
                    status=self._native("peek",lengths)
                if status==1:
                    h,b=lengths
                    if before is None:before=self._counts()[0]
                    if not 0<h<=_HEAD or not 0<=b<=_BODY or before<8+h+b:self._fail("native-length")
                    raw=bytearray(h+b);out=(ctypes.c_ubyte*len(raw)).from_buffer(raw)
                    resource=self._receive_state()
                    if resource is not None and resource["owners"][self.registry_key][0]!=before:self._fail("receive-budget-pending")
                    self._status(self._native("take",out,len(raw)))
                    self._receive_verified(resource,8+h+b,take=True)
                    after=self._counts()[0]
                    if before-after!=8+h+b:self._fail("native-consume")
                    if after:self.metrics["coalesced_frames"]+=1
                    try:
                        env=orjson.loads(memoryview(raw)[:h])
                        if type(env) is not dict:raise ValueError("object")
                    except ValueError:self._fail("invalid-envelope")
                    self.metrics["frames"]+=1
                    return env,bytes(memoryview(raw)[h:])
                self._status(status)
                if (self._counts()[0] if before is None else before):self.metrics["partial_reads"]+=1
                resource=self._receive_state()
                n=self._native("recv")
                if n>=0 or n==-8:self._receive_verified(resource,n)
                if n<0:self._status(n)
                if n:
                    if n>_CHUNK:self._fail("native-read")
                    self.metrics["chunks"]+=1;self.metrics["read_bytes"]+=n;continue
                self.read_ready.clear()
                self.loop.add_reader(self.fd,self.read_ready.set);self.read_registered=True
                self.metrics["read_waits"]+=1
                try:await self.read_ready.wait()
                finally:
                    if self.read_registered:self.loop.remove_reader(self.fd);self.read_registered=False
        finally:self.reading=False
    def _pump(self):
        if not self.handle:return
        try:
            self._status(self._native("pump"))
            pending=self._counts()[1]
            if pending:
                self.drained.clear()
                if not self.write_registered:
                    self.loop.add_writer(self.fd,self._pump);self.write_registered=True;self.metrics["write_waits"]+=1
            else:
                if self.write_registered:self.loop.remove_writer(self.fd);self.write_registered=False
                self.drained.set()
        except FrameUnavailable:
            # A selector callback cannot report to the original sender; waking
            # the read loop retires that exact original endpoint and pending calls.
            pass
    def prepare_frame(self,envelope,body=b""):
        head=orjson.dumps(envelope)
        if len(body)>wire.MAX_BODY:
            raise ContractError("too_large",platform_t("A frame carries at most {MAX_BODY} bytes; this one has {value}. Page the result or hand over a file reference",MAX_BODY=wire.MAX_BODY,value=len(body)),{"bytes":len(body)},execution="failed")
        if len(head)>_HEAD:raise ContractError("too_large","Selected native frame envelope exceeds 1 MiB",{"bytes":len(head)},execution="failed")
        if not isinstance(body,(bytes,bytearray,memoryview)):raise TypeError("body must be bytes-like")
        if type(body) is not bytes:body=bytes(body)
        return head,body
    def pump_accepted_frame(self,size):
        """Only after verified original runtime send barrier, no second enqueue."""
        self._check()
        self.metrics["encoded_frames"]+=1;self.metrics["encoded_bytes"]+=size
        self._counts();self._pump();self._check()
    def deliver_frame(self,envelope,body=b""):
        head,body=self.prepare_frame(envelope,body)
        try:
            self._check()
            budget=self.runtime.budget_state() if self.runtime is not None else None
            status=self._native("enqueue",NativeConnection._ptr(head),len(head),NativeConnection._ptr(body),len(body))
            if status==-7:
                size=8+len(head)+len(body)
                if budget is None or self.runtime.budget_allows(budget,self.registry_key,size) or self.runtime.budget_state()!=budget:
                    self._fail("aggregate-receipt")
                self.metrics["aggregate_refusals"]=self.metrics.get("aggregate_refusals",0)+1
                # Exact non-enqueued frame; preserve earlier owned FIFO. An
                # undeliverable final error/end cannot be silently dropped:
                # retire only that destination by existing endpoint failure.
                if envelope.get("t") in ("error","end"):self.close()
                raise AggregateQueueUnavailable()
            self._status(status)
            if budget is not None:
                after=self.runtime.budget_state()
                if (after["owners"].get(self.registry_key)!=budget["owners"][self.registry_key]+8+len(head)+len(body)
                        or after["promotion"]!=budget["promotion"] or after["recorded"]!=budget["recorded"]):
                    self._fail("aggregate-commit-receipt")
            self.metrics["encoded_frames"]+=1;self.metrics["encoded_bytes"]+=8+len(head)+len(body)
            self._counts();self._pump();self._check()
        except FrameUnavailable:
            raise ContractError("unavailable","Selected native socket unavailable; no fallback",execution="unknown",effects="may_have_occurred") from None
    async def drain(self):
        self._check();await self.drained.wait();self._check()
    def close(self):
        if self.raw is not None:
            if asyncio.get_running_loop() is not self.loop:raise FrameUnavailable("loop")
            self.raw.close();self.raw=None
        if not self.handle:return
        if asyncio.get_running_loop() is not self.loop:raise FrameUnavailable("loop")
        # Remove selector registrations *before* native socket drop, avoiding
        # fd reuse and stale callbacks. Old read waiter sees closed handle.
        if self.read_registered:self.loop.remove_reader(self.fd);self.read_registered=False
        if self.write_registered:self.loop.remove_writer(self.fd);self.write_registered=False
        handle=self.handle;self.handle=None
        if self.runtime is None:self.lib.talyx_socket_free(handle)
        else:self.runtime.free_socket(self.registry_key,self)
        if self.reason is None:self.reason="closed"
        self.read_ready.set();self.drained.set()
