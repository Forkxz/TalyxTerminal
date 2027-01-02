"""Private selected active-stream ledger; events and all bodies stay Python."""
from __future__ import annotations
import ctypes
from dataclasses import dataclass
import itertools
import threading
from talyx_sdk.errors import ContractError

_LIMIT=4096
_USED_LIMIT=65536

class StreamUnavailable(ContractError):
    def __init__(self,started=False):
        super().__init__("unavailable","Selected native stream ledger unavailable; no Python fallback",
                         execution="unknown" if started else "not_started",
                         effects="may_have_occurred" if started else "none")

@dataclass(frozen=True)
class Entry:
    host_id:str
    stream:object
    ticket:int
    provider:int
    origin:int
    subscription:int

class NativeStreams:
    def __init__(self,lib,runtime=None):
        self.lib=lib
        self.owner_thread=threading.get_ident()
        self.registry=None
        lib.talyx_streams_abi.argtypes=[];lib.talyx_streams_abi.restype=ctypes.c_uint32
        if lib.talyx_streams_abi()!=1:raise StreamUnavailable()
        lib.talyx_streams_new.argtypes=[];lib.talyx_streams_new.restype=ctypes.c_void_p
        lib.talyx_streams_apply.argtypes=[ctypes.c_void_p,ctypes.c_uint32]+[ctypes.c_uint64]*4+[ctypes.POINTER(ctypes.c_uint64),ctypes.c_uint32]
        lib.talyx_streams_apply.restype=ctypes.c_int32
        lib.talyx_streams_free.argtypes=[ctypes.c_void_p];lib.talyx_streams_free.restype=None
        self.runtime=runtime
        self.apply_name='talyx_runtime_streams_apply' if runtime is not None else 'talyx_streams_apply'
        self.handle=runtime.claim('streams') if runtime is not None else lib.talyx_streams_new()
        if not self.handle:raise StreamUnavailable()
        self.records={}
        self.used_host_ids=set()
        self.tokens=itertools.count(1)
        self.poisoned=False
        self.operations=0
        self.mirror=None
        self.uncertain=None
        self.closing=[]

    def _thread(self):
        if threading.get_ident()!=self.owner_thread:raise StreamUnavailable()

    def bind(self,mirror,uncertain):
        self._thread()
        if self.mirror is not None or mirror:raise StreamUnavailable()
        self.mirror=mirror
        self.uncertain=uncertain

    def _invoke(self,op,*,ticket=0,provider=0,origin=0,subscription=0):
        self._thread()
        if self.poisoned or not self.handle or self.mirror is None:raise StreamUnavailable(True)
        values=(ticket,provider,origin,subscription)
        if any(type(x) is not int or not 0<=x<2**64 for x in values):raise StreamUnavailable(True)
        out=(ctypes.c_uint64*_LIMIT)()
        count=getattr(self.lib,self.apply_name)(self.handle,op,*values,out,_LIMIT)
        self.operations+=1
        if count==-2:return "full"
        if count==-3:return "duplicate"
        if not 0<=count<=_LIMIT:raise StreamUnavailable(True)
        return list(out[:count])

    def _validate(self):
        if ([k for k,v in self.mirror.items() if not v.event]!=list(self.records)
                or any(self.mirror[k] is not r.stream for k,r in self.records.items())):
            raise StreamUnavailable(True)

    def _snapshot(self,expected):
        if self._invoke(6)!=list(expected):raise StreamUnavailable(True)

    def detach_poison(self):
        self._thread()
        if self.poisoned:return []
        self.poisoned=True
        active=list(self.records.values());self.records.clear()
        # Only original exact active stream entries, never event registry.
        if self.mirror is not None:
            for k,v in list(self.mirror.items()):
                if not v.event:del self.mirror[k]
        return active

    def deliver_poison(self,active):
        for entry in active:self.uncertain(entry.host_id,entry.stream)

    def poison(self):
        self.deliver_poison(self.detach_poison())

    def _key(self,endpoint):
        if self.registry is not None:return self.registry.key(endpoint)
        for r in self.records.values():
            if r.stream.origin is endpoint:return r.origin
            if r.stream.provider is endpoint:return r.provider
        return next(self.tokens)

    def _subkey(self,origin,subscription):
        return next((r.subscription for r in self.records.values()
                     if r.stream.origin is origin and r.stream.origin_id==subscription),None) or next(self.tokens)

    def candidate(self,host_id,stream):
        self._thread()
        if self.registry is not None:
            from .native_registry import RegistryUnavailable
            try:
                self.registry.admit(stream.origin)
                self.registry.admit(stream.provider,provider=True)
            except RegistryUnavailable:return None
        if (self.poisoned or not self.handle or type(host_id) is not str or host_id in self.used_host_ids
                or len(self.used_host_ids)>=_USED_LIMIT or host_id in self.mirror or stream.event
                or stream.provider is None or any(x is stream.origin or x is stream.provider for x in self.closing)):
            return None
        self._validate()
        origin=self._key(stream.origin)
        provider=origin if stream.provider is stream.origin else self._key(stream.provider)
        subscription=self._subkey(stream.origin,stream.origin_id)
        ticket=next(self.tokens)
        if ticket>=2**63:raise StreamUnavailable()
        return Entry(host_id,stream,ticket,provider,origin,subscription)

    def duplicate(self,row):
        return any(r.stream.origin is row.stream.origin and r.stream.origin_id==row.stream.origin_id for r in self.records.values())

    def install(self,row):
        self.used_host_ids.add(row.host_id)
        self.records[row.host_id]=row;self.mirror[row.host_id]=row.stream

    def add(self,host_id,stream):
        self._thread()
        try:
            row=self.candidate(host_id,stream)
            if row is None:return False
            duplicate=self.duplicate(row)
            result=self._invoke(1,ticket=row.ticket,provider=row.provider,origin=row.origin,subscription=row.subscription)
            if (result=="duplicate" and duplicate) or (result=="full" and not duplicate and len(self.records)==_LIMIT):
                self._snapshot(r.ticket for r in self.records.values());return False
            if result!=[] or duplicate or len(self.records)>=_LIMIT:raise StreamUnavailable()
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
            if result!=expect:raise StreamUnavailable(True)
            selected={r.ticket for r,_ in expected} if remove else set()
            self._snapshot(r.ticket for r in self.records.values() if r.ticket not in selected)
            if remove:
                for r,_ in expected:
                    del self.records[r.host_id];del self.mirror[r.host_id]
            return [(r.host_id,r.stream,role) for r,role in expected]
        except Exception:
            self.poison();return []

    def provider_frame(self,host_id,provider,*,end=False):
        self._thread()
        row=self.records.get(host_id)
        ticket=row.ticket if row else next(self.tokens)
        expected=[(row,0)] if row and row.stream.provider is provider else []
        items=self._select(3 if end else 2,expected,remove=end,ticket=ticket,provider=self._key(provider))
        return items[0][1] if items else None

    def unsubscribe(self,origin,subscription):
        self._thread()
        expected=[(r,0) for r in self.records.values() if r.stream.origin is origin and r.stream.origin_id==subscription]
        return self._select(4,expected,origin=self._key(origin),subscription=self._subkey(origin,subscription))

    def endpoint(self,endpoint):
        self._thread()
        expected=[(r,1 if r.stream.provider is endpoint else 0) for r in self.records.values()
                  if r.stream.provider is endpoint or r.stream.origin is endpoint]
        return self._select(5,expected,encoded=True,origin=self._key(endpoint))

    def drop(self,host_id,stream):
        self._thread()
        row=self.records.get(host_id)
        if row is None or row.stream is not stream:return None
        items=self._select(7,[(row,0)],ticket=row.ticket,origin=row.origin,provider=row.provider)
        return items[0][1] if items else None

    def close(self):
        self.poison()
        if self.handle:
            if self.runtime is not None:self.runtime.release('streams')
            else:self.lib.talyx_streams_free(self.handle)
            self.handle=None
        self.used_host_ids.clear()
