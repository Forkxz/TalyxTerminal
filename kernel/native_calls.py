"""Private selected native in-flight call ledger; exact Python callbacks."""
from __future__ import annotations
import ctypes
from dataclasses import dataclass
import itertools
import threading
from talyx_sdk.errors import ContractError

_LIMIT=4096
# Never evict a used host correlation ID on this explicitly bounded fixture.
# When exhausted, refuse new dispatches instead of allowing stale reply reuse.
_USED_LIMIT=65536

class CallUnavailable(ContractError):
    def __init__(self,started=False):
        super().__init__("unavailable","Selected native in-flight ledger unavailable; no Python fallback",
                         execution="unknown" if started else "not_started",
                         effects="may_have_occurred" if started else "none")

@dataclass(frozen=True)
class Entry:
    host_id:str
    call:object
    ticket:int
    provider:int
    origin:int
    request:int

class NativeCalls:
    def __init__(self,lib,runtime=None):
        self.lib=lib
        self.owner_thread=threading.get_ident()
        self.registry=None
        lib.talyx_calls_abi.argtypes=[];lib.talyx_calls_abi.restype=ctypes.c_uint32
        if lib.talyx_calls_abi()!=1:raise CallUnavailable()
        lib.talyx_calls_new.argtypes=[];lib.talyx_calls_new.restype=ctypes.c_void_p
        lib.talyx_calls_apply.argtypes=[ctypes.c_void_p,ctypes.c_uint32]+[ctypes.c_uint64]*4+[ctypes.POINTER(ctypes.c_uint64),ctypes.c_uint32]
        lib.talyx_calls_apply.restype=ctypes.c_int32
        lib.talyx_calls_free.argtypes=[ctypes.c_void_p];lib.talyx_calls_free.restype=None
        self.runtime=runtime
        self.apply_name='talyx_runtime_calls_apply' if runtime is not None else 'talyx_calls_apply'
        self.handle=runtime.claim('calls') if runtime is not None else lib.talyx_calls_new()
        if not self.handle:raise CallUnavailable()
        self.records={}
        self.used_host_ids=set()
        self.tokens=itertools.count(1)
        self.poisoned=False
        self.operations=0
        self.mirror=None
        self.uncertain=None
        self.closing=[]
        self.recorded_enabled=False

    def _thread(self):
        if threading.get_ident()!=self.owner_thread:raise CallUnavailable()

    def bind(self,mirror,uncertain):
        self._thread()
        if self.mirror is not None or mirror:raise CallUnavailable()
        self.mirror=mirror
        self.uncertain=uncertain

    def _invoke(self,op,*,ticket=0,provider=0,origin=0,request=0):
        self._thread()
        if self.poisoned or not self.handle or self.mirror is None:raise CallUnavailable(True)
        values=(ticket,provider,origin,request)
        if any(type(x) is not int or not 0<=x<2**64 for x in values):raise CallUnavailable(True)
        out=(ctypes.c_uint64*_LIMIT)()
        count=getattr(self.lib,self.apply_name)(self.handle,op,*values,out,_LIMIT)
        self.operations+=1
        if count==-2:return None
        if not 0<=count<=_LIMIT:raise CallUnavailable(True)
        return list(out[:count])

    def _validate(self):
        if list(self.mirror)!=list(self.records) or any(self.mirror[k] is not r.call for k,r in self.records.items()):
            raise CallUnavailable(True)

    def _snapshot(self,expected,*,provisional=None):
        expected=list(expected)
        if self._invoke(5)!=expected:raise CallUnavailable(True)
        if self.recorded_enabled:
            pending=({r.ticket for r in self.records.values() if r.call.record_phase=="unsent"}
                     if provisional is None else set(provisional))
            if self._invoke(6)!=[ticket*2+int(ticket in pending) for ticket in expected]:raise CallUnavailable(True)

    def detach_poison(self):
        self._thread()
        if self.poisoned:return []
        self.poisoned=True
        active=list(self.records.values());self.records.clear()
        if self.mirror is not None:self.mirror.clear()
        return active

    def deliver_poison(self,active):
        for entry in active:self.uncertain(entry.host_id,entry.call)

    def poison(self):
        self.deliver_poison(self.detach_poison())

    def _key(self,endpoint):
        if self.registry is not None:return self.registry.key(endpoint)
        for r in self.records.values():
            if r.call.origin is endpoint:return r.origin
            if r.call.provider is endpoint:return r.provider
        return next(self.tokens)

    def _request(self,origin,request):
        return next((r.request for r in self.records.values()
                     if r.call.origin is origin and r.call.origin_id==request),None) or next(self.tokens)

    def candidate(self,host_id,call):
        self._thread()
        if self.registry is not None:
            from .native_registry import RegistryUnavailable
            try:
                self.registry.admit(call.origin)
                self.registry.admit(call.provider,provider=True)
            except RegistryUnavailable:return None
        if (self.poisoned or not self.handle or type(host_id) is not str or host_id in self.used_host_ids
                or len(self.used_host_ids)>=_USED_LIMIT
                or any(x is call.origin or x is call.provider for x in self.closing)):
            return None
        self._validate()
        origin=self._key(call.origin)
        provider=origin if call.provider is call.origin else self._key(call.provider)
        request=self._request(call.origin,call.origin_id)
        ticket=next(self.tokens)
        if ticket>=2**63:raise CallUnavailable()
        return Entry(host_id,call,ticket,provider,origin,request)

    def install(self,row):
        self.used_host_ids.add(row.host_id)
        self.records[row.host_id]=row;self.mirror[row.host_id]=row.call

    def add(self,host_id,call):
        self._thread()
        try:
            row=self.candidate(host_id,call)
            if row is None:return False
            result=self._invoke(1,ticket=row.ticket,provider=row.provider,origin=row.origin,request=row.request)
            if result is None and len(self.records)==_LIMIT:
                self._snapshot(r.ticket for r in self.records.values());return False
            if result!=[] or len(self.records)>=_LIMIT:raise CallUnavailable()
            self._snapshot([*(r.ticket for r in self.records.values()),row.ticket])
            self.install(row)
            return True
        except Exception:
            self.poison();return False

    def _select(self,op,expected,*,remove=True,encoded=False,**keys):
        self._thread()
        if self.poisoned or not self.handle:return []
        try:
            self._validate()
            expect=[r.ticket*2+role if encoded else r.ticket for r,role in expected]
            result=self._invoke(op,**keys)
            if result!=expect:raise CallUnavailable(True)
            selected={r.ticket for r,_ in expected} if remove else set()
            self._snapshot(r.ticket for r in self.records.values() if r.ticket not in selected)
            # Exact native order/membership/role verified before touching
            # the Python mirror or delivering any terminal callback.
            if remove:
                for r,_ in expected:
                    del self.records[r.host_id];del self.mirror[r.host_id]
            return [(r.host_id,r.call,role) for r,role in expected]
        except Exception:
            self.poison();return []

    def reply(self,host_id,provider):
        self._thread()
        row=self.records.get(host_id)
        # Unknown/stale ids have no native live ticket. The monotonically
        # fresh unused key cannot select any admitted call.
        ticket=row.ticket if row else next(self.tokens)
        expected=[(row,0)] if row and row.call.provider is provider and getattr(row.call,"record_phase",None) not in ("unsent","attempted") else []
        items=self._select(2,expected,ticket=ticket,provider=self._key(provider))
        return items[0][1] if items else None

    def cancel(self,origin,request):
        self._thread()
        expected=[(r,0) for r in self.records.values() if r.call.origin is origin and r.call.origin_id==request]
        return self._select(3,expected,remove=False,origin=self._key(origin),request=self._request(origin,request))

    def endpoint(self,endpoint):
        self._thread()
        expected=[(r,1 if r.call.provider is endpoint else 0) for r in self.records.values()
                  if r.call.provider is endpoint or r.call.origin is endpoint]
        return self._select(4,expected,encoded=True,origin=self._key(endpoint))

    def close(self):
        self.poison()
        if self.handle:
            if self.runtime is not None:self.runtime.release('calls')
            else:self.lib.talyx_calls_free(self.handle)
            self.handle=None
        self.used_host_ids.clear()
