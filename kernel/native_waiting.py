"""Explicit native fixture queue adapter. Python keeps exact callback authority."""
from __future__ import annotations

import ctypes
from dataclasses import dataclass
import itertools
import hashlib
import threading
import sys
import logging
import os

from talyx_sdk.errors import ContractError

_LIMIT = 1000
_lib = None
_digest = None
log = logging.getLogger("talyx.router")
class QueueUnavailable(ContractError):
    def __init__(self):
        super().__init__("unavailable","Selected native waiting ledger unavailable; no Python fallback",execution="not_started")

def load_library(raw,digest):
    # Same process never adopts another library image under a reused
    # dlopen path. Handles are per Router, not global queue state.
    global _lib,_digest
    if sys.platform!="linux" or type(raw) is not bytes or hashlib.sha256(raw).hexdigest()!=digest:raise QueueUnavailable()
    if _lib is not None:
        if digest!=_digest:raise QueueUnavailable()
        return _lib
    from host.native_worker_fixture import _sealed_binary
    try:
        with _sealed_binary(raw,"talyx-fixture-waiting") as fd:
            st=os.fstat(fd)
            lib=ctypes.PyDLL(f"/proc/self/fd/{fd}") # retain GIL for private scalar operation
            fn=lib.talyx_waiting_abi
            address=ctypes.cast(fn,ctypes.c_void_p).value
            # Check the actually mapped symbol belongs to the exact sealed
            # memfd, not an earlier path-cached library.
            mapped=False
            with open("/proc/self/maps",encoding="utf-8") as maps:
                for line in maps:
                    columns=line.split(None,5)
                    if len(columns)<5:continue
                    lo,hi=(int(v,16) for v in columns[0].split("-"))
                    if lo<=address<hi:
                        major,minor=(int(v,16) for v in columns[3].split(":"))
                        mapped=(os.makedev(major,minor),int(columns[4]))==(st.st_dev,st.st_ino)
                        break
            if not mapped:raise QueueUnavailable()
            fn.restype=ctypes.c_uint32;fn.argtypes=[]
            if fn()!=1:raise QueueUnavailable()
            lib.talyx_waiting_new.argtypes=[];lib.talyx_waiting_new.restype=ctypes.c_void_p
            lib.talyx_waiting_apply.argtypes=[ctypes.c_void_p,ctypes.c_uint32]+[ctypes.c_uint64]*6+[ctypes.POINTER(ctypes.c_uint64),ctypes.c_uint32]
            lib.talyx_waiting_apply.restype=ctypes.c_int32
            lib.talyx_waiting_free.argtypes=[ctypes.c_void_p];lib.talyx_waiting_free.restype=None
    except (OSError,ValueError,AttributeError) as exc:raise QueueUnavailable() from exc
    _lib,_digest=lib,digest
    return lib

def load(raw,digest):
    return NativeWaiting(load_library(raw,digest))

@dataclass(frozen=True)
class Record:
    item: object
    ticket: int
    provider: int
    origin: int
    request: int
    kind: int
    deadline: int

class NativeWaiting:
    def __init__(self,lib,runtime=None):
        self.lib=lib
        self.owner_thread=threading.get_ident()
        self.registry=None
        self.runtime=runtime
        self.apply_name='talyx_runtime_waiting_apply' if runtime is not None else 'talyx_waiting_apply'
        self.handle=runtime.claim('waiting') if runtime is not None else lib.talyx_waiting_new()
        if not self.handle:raise QueueUnavailable()
        self.records={}
        self.tokens=itertools.count(1)
        self.poisoned=False
        self.busy=False
        self.promotion_slots=set()
        self.operations=0

    def __iter__(self):
        return (r.item for r in tuple(self.records.values()))

    def __len__(self):return len(self.records)

    def __eq__(self,other):return list(self)==other if isinstance(other,list) else self is other

    def _thread(self):
        if threading.get_ident()!=self.owner_thread:raise QueueUnavailable()

    def _invoke(self,op,*,ticket=0,provider=0,origin=0,request=0,kind=0,deadline=0):
        self._thread()
        if self.poisoned or not self.handle:raise QueueUnavailable()
        out=(ctypes.c_uint64*_LIMIT)()
        values=(ticket,provider,origin,request,kind,deadline)
        if any(type(x) is not int or not 0<=x<2**64 for x in values):raise QueueUnavailable()
        result=getattr(self.lib,self.apply_name)(self.handle,op,*values,out,_LIMIT)
        self.operations+=1
        if result==-2:return None
        if not 0<=result<=_LIMIT:raise QueueUnavailable()
        return list(out[:result])

    def _snapshot(self,expected):
        if self._invoke(5)!=list(expected):raise QueueUnavailable()

    @staticmethod
    def fail(item,error=None):
        try:item.fail(error or QueueUnavailable())
        except Exception:log.warning("Native waiting callback failure; no retry")

    def detach_poison(self):
        if self.poisoned:return []
        self.poisoned=True
        rows=list(self.records.values());self.records.clear()
        return rows

    def deliver_poison(self,rows):
        for record in rows:self.fail(record.item)

    def poison(self):
        self.deliver_poison(self.detach_poison())

    def _allowed(self):
        self._thread()
        if self.busy:self.poison()
        return not self.poisoned and self.handle is not None

    def append(self,item):
        if not self._allowed():return False
        # These private scalar keys exist only while a pending ticket
        # references the underlying exact Python object/string.
        records=self.records.values()
        if self.registry is not None:
            from .native_registry import RegistryUnavailable
            try:
                provider=self.registry.slot(item.module)
                if provider in self.registry.closing_slots or provider in self.promotion_slots:return False
                origin=self.registry.admit(item.origin)
            except RegistryUnavailable:return False
        else:
            provider=next((r.provider for r in records if r.item.module==item.module),None) or next(self.tokens)
            origin=next((r.origin for r in records if r.item.origin is item.origin),None) or next(self.tokens)
        request=next((r.request for r in records if r.item.origin is item.origin and r.item.origin_id==item.origin_id),None) or next(self.tokens)
        ticket=next(self.tokens)
        kind=1 if item.kind=="call" else 2
        record=Record(item,ticket,provider,origin,request,kind,int(item.deadline*1e9))
        try:
            result=self._invoke(1,ticket=ticket,provider=provider,origin=origin,request=request,kind=kind,deadline=record.deadline)
            if result is None and len(self.records)==_LIMIT:
                self._snapshot(self.records);return None
            if result!=[] or len(self.records)>=_LIMIT:raise QueueUnavailable()
            self._snapshot([*self.records,ticket])
            self.records[ticket]=record
            return True
        except Exception:
            self.poison();return False

    def _take(self,op,expected,**keys):
        if not self._allowed():return []
        try:
            # Rust decides the ordered removal; the independent retained
            # callback inventory checks exact membership/order/completeness
            # before any delivery, never acts as fallback selection.
            result=self._invoke(op,**keys)
            if result!=expected:raise QueueUnavailable()
            selected=set(result)
            self._snapshot(k for k in self.records if k not in selected)
            return [self.records.pop(k).item for k in result]
        except Exception:
            self.poison();return []

    def provider(self,module):
        matches=[r for r in self.records.values() if r.item.module==module]
        if not matches:
            self._allowed()
            return []
        return self._take(2,[r.ticket for r in matches],provider=matches[0].provider)

    def origin(self,origin,request=None,kind=None):
        matches=[r for r in self.records.values() if r.item.origin is origin
                 and (request is None or (r.item.origin_id,r.item.kind)==(request,kind))]
        if not matches:
            self._allowed()
            return []
        row=matches[0]
        return self._take(3,[r.ticket for r in matches],origin=row.origin,
                          request=0 if request is None else row.request,kind=0 if request is None else row.kind)

    def remove_exact(self,row):
        # Only selected unified promotion uses the full-record selector.
        if self.records.get(row.ticket) is not row:return []
        return self._take(6,[row.ticket],ticket=row.ticket,provider=row.provider,origin=row.origin,
                          request=row.request,kind=row.kind,deadline=row.deadline)

    def expire(self,item,now):
        row=next((r for r in self.records.values() if r.item is item),None)
        if not row:
            self._allowed()
            return []
        tick=int(now*1e9)
        return self._take(4,[row.ticket] if tick>=row.deadline else [],ticket=row.ticket,deadline=tick)

    def dispatch(self,items,action):
        self._thread()
        if not items:return
        if self.busy:self.poison()
        self.busy=True
        try:
            for i,item in enumerate(items):
                if self.poisoned:self.fail(item);continue
                try:action(item)
                except BaseException:
                    # The current callback may already have sent something.
                    # Do not duplicate it or pretend it was not started.
                    self.poison()
                    for pending in items[i+1:]:self.fail(pending)
                    raise
        finally:self.busy=False

    def close(self):
        self._thread()
        self.poison()
        if self.handle:
            if self.runtime is not None:self.runtime.release('waiting')
            else:self.lib.talyx_waiting_free(self.handle)
            self.handle=None
