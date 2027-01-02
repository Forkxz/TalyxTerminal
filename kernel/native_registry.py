"""Selected Host-lifetime native identities. Original object/auth authority stays Python."""
from __future__ import annotations
import ctypes
import threading
import weakref
from dataclasses import dataclass
from talyx_sdk.errors import ContractError

UNKNOWN=(1<<64)-1
_LIFETIME=65536
_LIVE=4096
_SLOTS=1024
class RegistryUnavailable(ContractError):
    def __init__(self):
        super().__init__("unavailable","Selected native endpoint registry unavailable; no Python fallback",execution="not_started",effects="none")
@dataclass
class Entry:
    key:int
    slot:int
    ready:bool
    owner:weakref.ReferenceType
    active:bool=True

class NativeRegistry:
    def __init__(self,lib,runtime=None):
        self.lib=lib;self.thread=threading.get_ident()
        lib.talyx_registry_abi.argtypes=[];lib.talyx_registry_abi.restype=ctypes.c_uint32
        if lib.talyx_registry_abi()!=1:raise RegistryUnavailable()
        lib.talyx_registry_new.argtypes=[];lib.talyx_registry_new.restype=ctypes.c_void_p
        lib.talyx_registry_apply.argtypes=[ctypes.c_void_p,ctypes.c_uint32,ctypes.c_uint64,ctypes.c_uint64];lib.talyx_registry_apply.restype=ctypes.c_int64
        lib.talyx_registry_free.argtypes=[ctypes.c_void_p];lib.talyx_registry_free.restype=None
        self.runtime=runtime
        self.apply_name='talyx_runtime_registry_apply' if runtime is not None else 'talyx_registry_apply'
        self.handle=runtime.claim('registry') if runtime is not None else lib.talyx_registry_new()
        if not self.handle:raise RegistryUnavailable()
        self.entries=weakref.WeakKeyDictionary() # live objects retained by original Host/ledger ownership
        self.live={};self.slots={};self.current={};self.closing_slots=set();self.high=0;self.poisoned=False;self.operations=0
    def _invoke(self,op,a=0,b=0):
        if threading.get_ident()!=self.thread or self.poisoned or not self.handle:raise RegistryUnavailable()
        try:
            result=getattr(self.lib,self.apply_name)(self.handle,op,a,b);self.operations+=1
            return result
        except Exception:
            self.poisoned=True;raise RegistryUnavailable() from None
    def _expect(self,op,a,b,expected):
        if self._invoke(op,a,b)!=expected:
            self.poisoned=True;raise RegistryUnavailable()
    def _allocate(self,op,a=0,b=0):
        expected=self.high+1
        if expected>_LIFETIME:raise RegistryUnavailable()
        result=self._invoke(op,a,b)
        if result!=expected:
            self.poisoned=True;raise RegistryUnavailable()
        self.high=result;return result
    def slot(self,module):
        if module in self.slots:return self.slots[module]
        if len(self.slots)>=_SLOTS:raise RegistryUnavailable()
        key=self._allocate(1);self.slots[module]=key;return key
    def register(self,endpoint,module=None):
        if endpoint in self.entries or len(self.live)>=_LIVE:raise RegistryUnavailable()
        slot=self.slot(module) if module is not None else 0
        if slot and slot in self.current:raise RegistryUnavailable()
        key=self._allocate(2,slot,1 if slot else 2)
        self._expect(4,key,0,1 if slot else 2)
        row=Entry(key,slot,not slot,weakref.ref(endpoint))
        self.entries[endpoint]=row;self.live[key]=endpoint
        if slot:self.current[slot]=endpoint
        return key
    def _row(self,endpoint):
        try:row=self.entries.get(endpoint)
        except TypeError:return None
        return row if row is not None and row.owner() is endpoint else None
    def known(self,endpoint):
        row=self._row(endpoint)
        return bool(row and row.active and self.live.get(row.key) is endpoint)
    def key(self,endpoint):
        # Exact previously verified identity used only for ledger lookup and
        # retirement; unknown never selects a live row, no allocation.
        row=self._row(endpoint)
        return row.key if row is not None else UNKNOWN
    def admit(self,endpoint,*,provider=False):
        row=self._row(endpoint)
        if not self.known(endpoint) or (provider and not row.ready):raise RegistryUnavailable()
        self._expect(4,row.key,0,2 if row.ready else 1)
        if provider and row.slot:self._expect(6,row.slot,0,row.key)
        return row.key
    def ready(self,module,endpoint):
        row=self._row(endpoint)
        if not self.known(endpoint) or not row.slot or self.slots.get(module)!=row.slot or self.current.get(row.slot) is not endpoint:raise RegistryUnavailable()
        self._expect(3,row.key,row.slot,0);self._expect(4,row.key,0,2);self._expect(6,row.slot,0,row.key)
        row.ready=True
    def retire(self,endpoint):
        row=self._row(endpoint)
        if not self.known(endpoint):return
        # Retire local admission before any external callback. The original
        # exact ledger cleanup can still select its immutable old key.
        row.active=False;self.live.pop(row.key)
        if row.slot and self.current.get(row.slot) is endpoint:del self.current[row.slot]
        if not self.poisoned:
            try:
                self._expect(5,row.key,row.slot,0);self._expect(4,row.key,0,0)
                if row.slot:self._expect(6,row.slot,0,0)
            except RegistryUnavailable:
                self.poisoned=True
    def inventory(self):
        if self.runtime is None:raise RegistryUnavailable()
        actual=self.runtime.inventory()
        expected=(self.high,len(self.slots),len(self.live),self.high-len(self.slots)-len(self.live))
        if actual!=expected:
            self.poisoned=True;raise RegistryUnavailable()
        return actual
    def close(self):
        self.poisoned=True;self.live.clear();self.current.clear()
        if self.handle:
            if self.runtime is not None:self.runtime.release('registry')
            else:self.lib.talyx_registry_free(self.handle)
            self.handle=None
