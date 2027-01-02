"""Private passive event ledger, original owner check/body/order retained."""
from __future__ import annotations
import ctypes
from dataclasses import dataclass
import itertools
import threading
from talyx_sdk.errors import ContractError

_LIMIT=4096
_USED_LIMIT=65536

class EventUnavailable(ContractError):
    def __init__(self,registered=False):
        super().__init__("unavailable","Selected native event ledger unavailable; no Python fallback",
                         execution="unknown" if registered else "not_started",
                         effects="may_have_occurred" if registered else "none")

@dataclass(frozen=True)
class Entry:
    host_id:str
    event:object
    ticket:int
    origin:int
    subscription:int
    capability:int

class NativeEvents:
    def __init__(self,lib,runtime=None):
        self.lib=lib
        self.owner_thread=threading.get_ident()
        self.registry=None
        lib.talyx_events_abi.argtypes=[];lib.talyx_events_abi.restype=ctypes.c_uint32
        if lib.talyx_events_abi()!=1:raise EventUnavailable()
        lib.talyx_events_new.argtypes=[];lib.talyx_events_new.restype=ctypes.c_void_p
        lib.talyx_events_apply.argtypes=[ctypes.c_void_p,ctypes.c_uint32]+[ctypes.c_uint64]*4+[ctypes.POINTER(ctypes.c_uint64),ctypes.c_uint32]
        lib.talyx_events_apply.restype=ctypes.c_int32
        lib.talyx_events_free.argtypes=[ctypes.c_void_p];lib.talyx_events_free.restype=None
        self.runtime=runtime
        self.apply_name='talyx_runtime_events_apply' if runtime is not None else 'talyx_events_apply'
        self.handle=runtime.claim('events') if runtime is not None else lib.talyx_events_new()
        if not self.handle:raise EventUnavailable()
        self.records={}
        self.used_host_ids=set()
        self.tokens=itertools.count(1)
        self.poisoned=False
        self.operations=0
        self.mirror=None
        self.index=None
        self.uncertain=None

    def _thread(self):
        if threading.get_ident()!=self.owner_thread:raise EventUnavailable()

    def bind(self,mirror,index,uncertain):
        self._thread()
        if self.mirror is not None or mirror or index:raise EventUnavailable()
        self.mirror=mirror;self.index=index;self.uncertain=uncertain

    def _invoke(self,op,*,ticket=0,origin=0,subscription=0,capability=0):
        self._thread()
        if self.poisoned or not self.handle or self.mirror is None:raise EventUnavailable(True)
        values=(ticket,origin,subscription,capability)
        if any(type(x) is not int or not 0<=x<2**64 for x in values):raise EventUnavailable(True)
        out=(ctypes.c_uint64*_LIMIT)()
        count=getattr(self.lib,self.apply_name)(self.handle,op,*values,out,_LIMIT)
        self.operations+=1
        if count==-2:return "full"
        if count==-3:return "duplicate"
        if not 0<=count<=_LIMIT:raise EventUnavailable(True)
        return list(out[:count])

    def _validate(self):
        if ([k for k,v in self.mirror.items() if v.event]!=list(self.records)
                or any(self.mirror[k] is not r.event for k,r in self.records.items())):
            raise EventUnavailable(True)
        expected={}
        for k,r in self.records.items():expected.setdefault(r.event.capability,set()).add(k)
        if {k:v for k,v in self.index.items() if v}!=expected:raise EventUnavailable(True)

    def _snapshot(self,expected):
        if self._invoke(5)!=list(expected):raise EventUnavailable(True)

    def detach_poison(self):
        self._thread()
        if self.poisoned:return []
        self.poisoned=True
        active=list(self.records.values());self.records.clear()
        # Only passive event mirror/index; active streams/calls untouched.
        if self.mirror is not None:
            for k,v in list(self.mirror.items()):
                if v.event:del self.mirror[k]
            self.index.clear()
        return active

    def deliver_poison(self,active):
        for entry in active:self.uncertain(entry.host_id,entry.event)

    def poison(self):
        self.deliver_poison(self.detach_poison())

    def _origin(self,origin):
        if self.registry is not None:return self.registry.key(origin)
        return next((r.origin for r in self.records.values() if r.event.origin is origin),None) or next(self.tokens)

    def _subkey(self,origin,subscription):
        return next((r.subscription for r in self.records.values()
                     if r.event.origin is origin and r.event.origin_id==subscription),None) or next(self.tokens)

    def _capability(self,capability):
        return next((r.capability for r in self.records.values() if r.event.capability==capability),None) or next(self.tokens)

    def add(self,host_id,event):
        self._thread()
        if self.registry is not None:
            from .native_registry import RegistryUnavailable
            try:
                self.registry.admit(event.origin)
            except RegistryUnavailable:return False
        if (self.poisoned or not self.handle or type(host_id) is not str or host_id in self.used_host_ids
                or len(self.used_host_ids)>=_USED_LIMIT or host_id in self.mirror or not event.event or event.provider is not None):
            return False
        try:
            self._validate()
            origin=self._origin(event.origin)
            subscription=self._subkey(event.origin,event.origin_id)
            capability=self._capability(event.capability)
            duplicate=any(r.event.origin is event.origin and r.event.origin_id==event.origin_id for r in self.records.values())
            ticket=next(self.tokens)
            row=Entry(host_id,event,ticket,origin,subscription,capability)
            result=self._invoke(1,ticket=ticket,origin=origin,subscription=subscription,capability=capability)
            if (result=="duplicate" and duplicate) or (result=="full" and not duplicate and len(self.records)==_LIMIT):
                self._snapshot(r.ticket for r in self.records.values());return False
            if result!=[] or duplicate or len(self.records)>=_LIMIT:raise EventUnavailable()
            self._snapshot([*(r.ticket for r in self.records.values()),ticket])
            self.used_host_ids.add(host_id)
            self.records[host_id]=row;self.mirror[host_id]=event
            self.index.setdefault(event.capability,set()).add(host_id)
            return True
        except Exception:
            self.poison();return False

    def _select(self,op,expected,*,remove=True,**keys):
        self._thread()
        if self.poisoned or not self.handle:return []
        try:
            self._validate()
            result=self._invoke(op,**keys)
            if result!=[r.ticket for r in expected]:raise EventUnavailable(True)
            selected={r.ticket for r in expected} if remove else set()
            self._snapshot(r.ticket for r in self.records.values() if r.ticket not in selected)
            if remove:
                for r in expected:
                    del self.records[r.host_id];del self.mirror[r.host_id]
                    group=self.index[r.event.capability];group.remove(r.host_id)
                    if not group:del self.index[r.event.capability]
            return [(r.host_id,r.event) for r in expected]
        except Exception:
            self.poison();return []

    def publication(self,capability):
        self._thread()
        if self.poisoned or not self.handle:return []
        original_order=list(self.index.get(capability,()))
        expected=[r for r in self.records.values() if r.event.capability==capability]
        selected=self._select(2,expected,remove=False,capability=self._capability(capability))
        if self.poisoned:return []
        # Native membership and exact callback mirror were verified.
        # Original set snapshot remains delivery-order policy, not fallback.
        by_id=dict(selected)
        if set(original_order)!=set(by_id):
            self.poison();return []
        return [(k,by_id[k]) for k in original_order]

    def unsubscribe(self,origin,subscription):
        self._thread()
        expected=[r for r in self.records.values() if r.event.origin is origin and r.event.origin_id==subscription]
        return self._select(3,expected,origin=self._origin(origin),subscription=self._subkey(origin,subscription))

    def endpoint(self,origin):
        self._thread()
        expected=[r for r in self.records.values() if r.event.origin is origin]
        return self._select(4,expected,origin=self._origin(origin))

    def drop(self,host_id,event):
        self._thread()
        row=self.records.get(host_id)
        if row is None or row.event is not event:return None
        items=self._select(6,[row],ticket=row.ticket,origin=row.origin,subscription=row.subscription,capability=row.capability)
        return items[0][1] if items else None

    def close(self):
        self.poison()
        if self.handle:
            if self.runtime is not None:self.runtime.release('events')
            else:self.lib.talyx_events_free(self.handle)
            self.handle=None
        self.used_host_ids.clear()
