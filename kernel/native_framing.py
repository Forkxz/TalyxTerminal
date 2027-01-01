"""One selected original authenticated module connection, no socket ownership."""
from __future__ import annotations
import asyncio
import ctypes
import threading
import orjson
from talyx_sdk import wire
from talyx_sdk.errors import ContractError
from talyx_sdk.i18n import platform_t

_HEAD=1024*1024
_BODY=16*1024*1024
_CHUNK=64*1024
_BUFFER=8+_HEAD+_BODY+_CHUNK
class FrameUnavailable(ConnectionError):
    """No payload, credential or raw framing bytes in error."""

class NativeConnection:
    def __init__(self,lib,reader,writer):
        self.lib=lib
        self.reader,self.writer=reader,writer
        self.owner_thread=threading.get_ident()
        if wire.MAX_BODY!=_BODY or wire.HEADER.format!="<II":raise FrameUnavailable("protocol")
        lib.talyx_framing_abi.argtypes=[];lib.talyx_framing_abi.restype=ctypes.c_uint32
        if lib.talyx_framing_abi()!=1:raise FrameUnavailable("abi")
        lib.talyx_framing_new.argtypes=[];lib.talyx_framing_new.restype=ctypes.c_void_p
        for name in ("feed","take"):
            f=getattr(lib,"talyx_framing_"+name)
            f.argtypes=[ctypes.c_void_p,ctypes.c_void_p,ctypes.c_size_t];f.restype=ctypes.c_int32
        lib.talyx_framing_peek.argtypes=[ctypes.c_void_p,ctypes.POINTER(ctypes.c_uint32)];lib.talyx_framing_peek.restype=ctypes.c_int32
        lib.talyx_framing_pending.argtypes=[ctypes.c_void_p];lib.talyx_framing_pending.restype=ctypes.c_int64
        lib.talyx_framing_finish.argtypes=[ctypes.c_void_p];lib.talyx_framing_finish.restype=ctypes.c_int32
        lib.talyx_framing_encode.argtypes=[ctypes.c_void_p,ctypes.c_void_p,ctypes.c_size_t,ctypes.c_void_p,ctypes.c_size_t,ctypes.c_void_p,ctypes.c_size_t]
        lib.talyx_framing_encode.restype=ctypes.c_int32
        lib.talyx_framing_free.argtypes=[ctypes.c_void_p];lib.talyx_framing_free.restype=None
        self.handle=lib.talyx_framing_new()
        if not self.handle:raise FrameUnavailable("allocation")
        self.reason=None
        self.failed=False
        self.reading=False
        self.metrics={k:0 for k in ("chunks","read_bytes","frames","partial_reads","coalesced_frames","max_pending","encoded_frames","encoded_bytes")}

    def _thread(self):
        if threading.get_ident()!=self.owner_thread:raise FrameUnavailable("thread")

    def _check(self):
        self._thread()
        if not self.handle or self.failed:raise FrameUnavailable(self.reason or "closed")

    def _fail(self,reason):
        if self.reason is None:self.reason=reason
        self.failed=True
        if self.writer is not None:self.writer.close()

    def _status(self,status,expected=0):
        if status==expected:return
        reason={-2:"oversize",-3:"truncated"}.get(status,"native-frame")
        self._fail(reason)
        raise FrameUnavailable(reason)

    def _pending(self):
        value=self.lib.talyx_framing_pending(self.handle)
        if not 0<=value<=_BUFFER:
            self._fail("native-pending");raise FrameUnavailable("native-pending")
        self.metrics["max_pending"]=max(self.metrics["max_pending"],value)
        return value

    @staticmethod
    def _ptr(data):
        return ctypes.cast(ctypes.c_char_p(data),ctypes.c_void_p)

    async def read_frame(self):
        self._check()
        if self.reading:
            self._fail("dual-reader");raise FrameUnavailable("dual-reader")
        self.reading=True
        try:
            while True:
                self._check()
                lengths=(ctypes.c_uint32*2)()
                status=self.lib.talyx_framing_peek(self.handle,lengths)
                if status==1:
                    h,b=lengths
                    before=self._pending()
                    if not 0<h<=_HEAD or not 0<=b<=_BODY or before<8+h+b:
                        self._fail("native-length");raise FrameUnavailable("native-length")
                    raw=bytearray(h+b)
                    output=(ctypes.c_ubyte*len(raw)).from_buffer(raw)
                    self._status(self.lib.talyx_framing_take(self.handle,output,len(raw)))
                    after=self._pending()
                    if before-after!=8+h+b:
                        self._fail("native-consume");raise FrameUnavailable("native-consume")
                    if after:self.metrics["coalesced_frames"]+=1
                    try:
                        envelope=orjson.loads(memoryview(raw)[:h])
                        if type(envelope) is not dict:raise ValueError("not object")
                    except ValueError:
                        self._fail("invalid-envelope");raise FrameUnavailable("invalid-envelope") from None
                    self.metrics["frames"]+=1
                    return envelope,bytes(memoryview(raw)[h:])
                self._status(status)
                if self._pending():self.metrics["partial_reads"]+=1
                try:chunk=await self.reader.read(_CHUNK)
                except ConnectionError:
                    self._fail("connection-error");raise
                self._check()
                if not chunk:
                    self._status(self.lib.talyx_framing_finish(self.handle))
                    self.reason="clean-eof"
                    raise asyncio.IncompleteReadError(b"",8)
                self.metrics["chunks"]+=1;self.metrics["read_bytes"]+=len(chunk)
                self._status(self.lib.talyx_framing_feed(self.handle,self._ptr(chunk),len(chunk)))
                self._pending()
        except (FrameUnavailable,asyncio.IncompleteReadError,ConnectionError,asyncio.CancelledError):
            raise
        except Exception:
            self._fail("native-read");raise FrameUnavailable("native-read") from None
        finally:self.reading=False

    def encode(self,envelope,body=b""):
        head=orjson.dumps(envelope)
        if len(body)>wire.MAX_BODY:
            raise ContractError("too_large",platform_t("A frame carries at most {MAX_BODY} bytes; this one has {value}. Page the result or hand over a file reference",MAX_BODY=wire.MAX_BODY,value=len(body)),{"bytes":len(body)},execution="failed")
        if len(head)>_HEAD:
            raise ContractError("too_large","Selected native frame envelope exceeds 1 MiB",{"bytes":len(head)},execution="failed")
        if not isinstance(body,(bytes,bytearray,memoryview)):raise TypeError("body must be bytes-like")
        if type(body) is not bytes:body=bytes(body)
        try:
            self._check()
            raw=bytearray(8+len(head)+len(body))
            output=(ctypes.c_ubyte*len(raw)).from_buffer(raw)
            self._status(self.lib.talyx_framing_encode(self.handle,self._ptr(head),len(head),self._ptr(body),len(body),output,len(raw)))
            view=memoryview(raw)
            if view[:8]!=wire.HEADER.pack(len(head),len(body)) or view[8:8+len(head)]!=head or view[8+len(head):]!=body:
                self._fail("native-encode");raise FrameUnavailable("native-encode")
            self.metrics["encoded_frames"]+=1;self.metrics["encoded_bytes"]+=len(raw)
            return bytes(raw)
        except Exception:
            self._fail("native-encode")
            raise ContractError("unavailable","Selected native framing unavailable; no Python fallback",execution="unknown",effects="may_have_occurred") from None

    def close(self):
        self._thread()
        if self.handle:
            self.lib.talyx_framing_free(self.handle);self.handle=None
        if self.reason is None:self.reason="closed"
        self.reader=self.writer=None
