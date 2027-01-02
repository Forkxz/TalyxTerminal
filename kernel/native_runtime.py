"""One private Rust Kernel owner, no independently allocated domain handles."""
from __future__ import annotations
import ctypes
import threading
from talyx_sdk.errors import ContractError

class RuntimeUnavailable(ContractError):
    def __init__(self):
        super().__init__("unavailable","Selected native Kernel runtime unavailable; no Python fallback",execution="not_started",effects="none")

_DOMAINS=frozenset(("waiting","calls","streams","events","registry"))
class NativeRuntime:
    def __init__(self,lib):
        self.lib=lib;self.thread=threading.get_ident()
        lib.talyx_runtime_abi.argtypes=[];lib.talyx_runtime_abi.restype=ctypes.c_uint32
        if lib.talyx_runtime_abi()!=1:raise RuntimeUnavailable()
        lib.talyx_runtime_new.argtypes=[];lib.talyx_runtime_new.restype=ctypes.c_void_p
        lib.talyx_runtime_free.argtypes=[ctypes.c_void_p];lib.talyx_runtime_free.restype=None
        lib.talyx_runtime_inventory.argtypes=[ctypes.c_void_p,ctypes.POINTER(ctypes.c_uint64)]
        lib.talyx_runtime_inventory.restype=ctypes.c_int32
        self.handle=lib.talyx_runtime_new()
        if not self.handle:raise RuntimeUnavailable()
        self.claims=set();self.used=set();self.sockets={}
        lib.talyx_runtime_socket_abi.argtypes=[];lib.talyx_runtime_socket_abi.restype=ctypes.c_uint32
        if lib.talyx_runtime_socket_abi()!=1:raise RuntimeUnavailable()
        lib.talyx_runtime_socket_adopt.argtypes=[ctypes.c_void_p,ctypes.c_uint64,ctypes.c_int]
        lib.talyx_runtime_socket_adopt.restype=ctypes.c_int32
        lib.talyx_runtime_socket_free.argtypes=[ctypes.c_void_p,ctypes.c_uint64]
        lib.talyx_runtime_socket_free.restype=ctypes.c_int32
        lib.talyx_runtime_socket_count.argtypes=[ctypes.c_void_p];lib.talyx_runtime_socket_count.restype=ctypes.c_int32
    def _owner(self):
        if threading.get_ident()!=self.thread or not self.handle:raise RuntimeUnavailable()
    def claim(self,domain):
        self._owner()
        if domain not in _DOMAINS or domain in self.used:raise RuntimeUnavailable()
        old=getattr(self.lib,"talyx_"+domain+"_apply")
        typed=getattr(self.lib,"talyx_runtime_"+domain+"_apply")
        typed.argtypes=old.argtypes;typed.restype=old.restype
        self.claims.add(domain);self.used.add(domain)
        return self.handle
    def release(self,domain):
        self._owner()
        if domain not in self.claims:raise RuntimeUnavailable()
        self.claims.remove(domain)
    def inventory(self):
        self._owner()
        out=(ctypes.c_uint64*4)()
        if self.lib.talyx_runtime_inventory(self.handle,out)!=0:raise RuntimeUnavailable()
        return tuple(out)
    def adopt_socket(self,key,conn,fd):
        import os
        from .native_framing import FrameUnavailable
        try:
            self._owner()
            if key in self.sockets:raise RuntimeUnavailable()
        except RuntimeUnavailable:
            os.close(fd);raise FrameUnavailable("runtime-adopt") from None
        if self.lib.talyx_runtime_socket_adopt(self.handle,key,fd)!=0:raise FrameUnavailable("runtime-adopt")
        self.sockets[key]=conn
    def free_socket(self,key,conn):
        self._owner()
        if self.sockets.get(key) is not conn or self.lib.talyx_runtime_socket_free(self.handle,key)!=0:
            raise RuntimeUnavailable()
        del self.sockets[key]
    def socket_count(self):
        self._owner()
        count=self.lib.talyx_runtime_socket_count(self.handle)
        if count!=len(self.sockets):raise RuntimeUnavailable()
        return count
    def close(self):
        if not self.handle:return
        self._owner()
        # Never free while an adapter still borrows this owner.
        if self.claims or self.sockets or self.socket_count():raise RuntimeUnavailable()
        self.lib.talyx_runtime_free(self.handle);self.handle=None
