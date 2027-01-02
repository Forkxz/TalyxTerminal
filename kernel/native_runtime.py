"""One private Rust Kernel owner, no independently allocated domain handles."""
from __future__ import annotations
import ctypes
import threading
from talyx_sdk.errors import ContractError

class AggregateQueueUnavailable(ContractError):
    """Exact selected aggregate rejection of *this frame*, not its parent operation."""
    def __init__(self):
        super().__init__("unavailable","Selected native aggregate outbound budget full; frame not queued",
                         execution="unknown",effects="may_have_occurred")

class RuntimeUnavailable(ContractError):
    def __init__(self):
        super().__init__("unavailable","Selected native Kernel runtime unavailable; no Python fallback",execution="not_started",effects="none")

_DOMAINS=frozenset(("waiting","calls","streams","events","registry"))
class NativeRuntime:
    def __init__(self,lib,*,budget=None,batched_read_status=False,receive_budget=None,waiting_budget=None,bulk_receive=False,compact_retention=False,retirement_receipt=False,retirement_lifecycle=False):
        if type(retirement_lifecycle) is not bool or (retirement_lifecycle and not retirement_receipt) or type(retirement_receipt) is not bool or type(compact_retention) is not bool or type(batched_read_status) is not bool or type(bulk_receive) is not bool or (bulk_receive and receive_budget is None):raise RuntimeUnavailable()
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
        self.budget=budget
        self.receive_budget=receive_budget
        self.bulk_receive=bulk_receive
        self.compact_retention=compact_retention
        self.retirement_receipt=retirement_receipt
        if retirement_receipt:
            try:
                lib.talyx_runtime_retirement_receipt_abi.argtypes=[];lib.talyx_runtime_retirement_receipt_abi.restype=ctypes.c_uint32
                lib.talyx_runtime_retirement_receipt_configure.argtypes=[ctypes.c_void_p];lib.talyx_runtime_retirement_receipt_configure.restype=ctypes.c_int32
                if lib.talyx_runtime_retirement_receipt_abi()!=1 or lib.talyx_runtime_retirement_receipt_configure(self.handle)!=0:raise RuntimeUnavailable()
            except (AttributeError,RuntimeUnavailable):
                lib.talyx_runtime_free(self.handle);self.handle=None;raise RuntimeUnavailable() from None
        self.retirement_lifecycle=retirement_lifecycle
        self.lifecycle_faults=0
        if retirement_lifecycle:
            try:
                lib.talyx_runtime_retirement_lifecycle_abi.argtypes=[];lib.talyx_runtime_retirement_lifecycle_abi.restype=ctypes.c_uint32
                lib.talyx_runtime_retirement_lifecycle_configure.argtypes=[ctypes.c_void_p];lib.talyx_runtime_retirement_lifecycle_configure.restype=ctypes.c_int32
                if lib.talyx_runtime_retirement_lifecycle_abi()!=1 or lib.talyx_runtime_retirement_lifecycle_configure(self.handle)!=0:raise RuntimeUnavailable()
                for name,args in (
                    ("view",[ctypes.c_void_p,ctypes.c_uint64,ctypes.POINTER(ctypes.c_uint64),ctypes.c_size_t]),
                    ("delivery_begin",[ctypes.c_void_p,ctypes.c_uint64,ctypes.c_uint64,ctypes.POINTER(ctypes.c_uint32),ctypes.c_size_t]),
                    ("delivery_finish",[ctypes.c_void_p,ctypes.c_uint64,ctypes.c_uint64,ctypes.POINTER(ctypes.c_uint32),ctypes.c_size_t,ctypes.c_uint32]),
                    ("delivery_fault",[ctypes.c_void_p,ctypes.c_uint64,ctypes.c_uint64]),
                    ("socket_claim",[ctypes.c_void_p,ctypes.c_uint64]),
                    ("socket_fault",[ctypes.c_void_p,ctypes.c_uint64])):
                    op=getattr(lib,"talyx_runtime_retirement_"+("lifecycle_view" if name=="view" else name))
                    op.argtypes=args;op.restype=ctypes.c_int32
            except (AttributeError,RuntimeUnavailable):
                lib.talyx_runtime_free(self.handle);self.handle=None;raise RuntimeUnavailable() from None
        if compact_retention:
            try:
                lib.talyx_runtime_retention_abi.argtypes=[];lib.talyx_runtime_retention_abi.restype=ctypes.c_uint32
                lib.talyx_runtime_retention_configure.argtypes=[ctypes.c_void_p];lib.talyx_runtime_retention_configure.restype=ctypes.c_int32
                if lib.talyx_runtime_retention_abi()!=1 or lib.talyx_runtime_retention_configure(self.handle)!=0:raise RuntimeUnavailable()
            except (AttributeError,RuntimeUnavailable):
                lib.talyx_runtime_free(self.handle);self.handle=None;raise RuntimeUnavailable() from None
        self.waiting_budget=waiting_budget
        self.batched_read_status=batched_read_status
        if batched_read_status:
            try:
                lib.talyx_runtime_socket_peek_counts_abi.argtypes=[]
                lib.talyx_runtime_socket_peek_counts_abi.restype=ctypes.c_uint32
                lib.talyx_runtime_socket_peek_counts.argtypes=[ctypes.c_void_p,ctypes.c_uint64,ctypes.POINTER(ctypes.c_uint32),ctypes.c_size_t]
                lib.talyx_runtime_socket_peek_counts.restype=ctypes.c_int32
                if lib.talyx_runtime_socket_peek_counts_abi()!=1:raise RuntimeUnavailable()
            except (AttributeError,RuntimeUnavailable):
                lib.talyx_runtime_free(self.handle);self.handle=None;raise RuntimeUnavailable() from None
        if budget is not None:
            lib.talyx_runtime_budget_abi.argtypes=[];lib.talyx_runtime_budget_abi.restype=ctypes.c_uint32
            lib.talyx_runtime_budget_configure.argtypes=[ctypes.c_void_p,ctypes.c_uint64,ctypes.c_uint64]
            lib.talyx_runtime_budget_configure.restype=ctypes.c_int32
            lib.talyx_runtime_budget_snapshot.argtypes=[ctypes.c_void_p,ctypes.POINTER(ctypes.c_uint64),ctypes.c_size_t]
            lib.talyx_runtime_budget_snapshot.restype=ctypes.c_int32
            lib.talyx_runtime_resource_socket.argtypes=[ctypes.c_void_p,ctypes.c_uint64,ctypes.POINTER(ctypes.c_uint64),ctypes.c_size_t]
            lib.talyx_runtime_resource_socket.restype=ctypes.c_int32
            lib.talyx_runtime_resources.argtypes=[ctypes.c_void_p,ctypes.POINTER(ctypes.c_uint64),ctypes.c_size_t]
            lib.talyx_runtime_resources.restype=ctypes.c_int32
            if lib.talyx_runtime_budget_abi()!=1 or lib.talyx_runtime_budget_configure(self.handle,*budget)!=0:
                lib.talyx_runtime_free(self.handle);self.handle=None;raise RuntimeUnavailable()

        if receive_budget is not None:
            try:
                lib.talyx_runtime_receive_budget_abi.argtypes=[];lib.talyx_runtime_receive_budget_abi.restype=ctypes.c_uint32
                lib.talyx_runtime_receive_budget_configure.argtypes=[ctypes.c_void_p]+[ctypes.c_uint64]*3
                lib.talyx_runtime_receive_budget_configure.restype=ctypes.c_int32
                lib.talyx_runtime_receive_budget_snapshot.argtypes=[ctypes.c_void_p,ctypes.POINTER(ctypes.c_uint64),ctypes.c_size_t]
                lib.talyx_runtime_receive_budget_snapshot.restype=ctypes.c_int32
                lib.talyx_runtime_resource_socket.argtypes=[ctypes.c_void_p,ctypes.c_uint64,ctypes.POINTER(ctypes.c_uint64),ctypes.c_size_t]
                lib.talyx_runtime_resource_socket.restype=ctypes.c_int32
                lib.talyx_runtime_resources.argtypes=[ctypes.c_void_p,ctypes.POINTER(ctypes.c_uint64),ctypes.c_size_t]
                lib.talyx_runtime_resources.restype=ctypes.c_int32
                if lib.talyx_runtime_receive_budget_abi()!=1 or lib.talyx_runtime_receive_budget_configure(self.handle,*receive_budget)!=0:raise RuntimeUnavailable()
                if bulk_receive:
                    lib.talyx_runtime_receive_bulk_abi.argtypes=[];lib.talyx_runtime_receive_bulk_abi.restype=ctypes.c_uint32
                    lib.talyx_runtime_receive_bulk.argtypes=[ctypes.c_void_p,ctypes.POINTER(ctypes.c_uint64),ctypes.c_size_t]
                    lib.talyx_runtime_receive_bulk.restype=ctypes.c_int32
                    if lib.talyx_runtime_receive_bulk_abi()!=1:raise RuntimeUnavailable()
            except (AttributeError,RuntimeUnavailable):
                lib.talyx_runtime_free(self.handle);self.handle=None;raise RuntimeUnavailable() from None
        if waiting_budget is not None:
            try:
                lib.talyx_runtime_waiting_budget_abi.argtypes=[];lib.talyx_runtime_waiting_budget_abi.restype=ctypes.c_uint32
                lib.talyx_runtime_waiting_budget_configure.argtypes=[ctypes.c_void_p]+[ctypes.c_uint64]*3
                lib.talyx_runtime_waiting_budget_configure.restype=ctypes.c_int32
                lib.talyx_runtime_waiting_budget_snapshot.argtypes=[ctypes.c_void_p,ctypes.POINTER(ctypes.c_uint64),ctypes.c_size_t]
                lib.talyx_runtime_waiting_budget_snapshot.restype=ctypes.c_int32
                lib.talyx_runtime_waiting_budget_admit.argtypes=[ctypes.c_void_p]+[ctypes.c_uint64]*9
                lib.talyx_runtime_waiting_budget_admit.restype=ctypes.c_int32
                if lib.talyx_runtime_waiting_budget_abi()!=1 or lib.talyx_runtime_waiting_budget_configure(self.handle,*waiting_budget)!=0:raise RuntimeUnavailable()
            except (AttributeError,RuntimeUnavailable):
                lib.talyx_runtime_free(self.handle);self.handle=None;raise RuntimeUnavailable() from None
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
    def budget_state(self):
        """Fixture-only independent scalar sum versus exact native owners.
        No original endpoint or queue mutation, no body data.
        """
        if self.budget is None:return None
        self._owner();raw=(ctypes.c_uint64*10)()
        if self.lib.talyx_runtime_budget_snapshot(self.handle,raw,10)!=0:raise RuntimeUnavailable()
        limit,reserve,allocated,staged,charge,count,po,pn,ro,rn=raw
        if (limit,reserve)!=self.budget or count!=self.socket_count():raise RuntimeUnavailable()
        owners={}
        for key in self.sockets:
            row=(ctypes.c_uint64*9)()
            if self.lib.talyx_runtime_resource_socket(self.handle,key,row,9)!=0:raise RuntimeUnavailable()
            if not 0<=row[0]<=row[1]<=32*1024*1024:raise RuntimeUnavailable()
            owners[key]=int(row[1])
        resources=(ctypes.c_uint64*44)()
        if self.lib.talyx_runtime_resources(self.handle,resources,44)!=0:raise RuntimeUnavailable()
        if (resources[17]!=count or resources[19]!=allocated or resources[32]!=pn or resources[37]!=rn
                or (po==0)!=(pn==0) or (ro==0)!=(rn==0)):raise RuntimeUnavailable()
        reservations=((po,pn),(ro,rn))
        used={k:n+sum(x for owner,x in reservations if owner==k) for k,n in owners.items()}
        charged=sum(max(n,reserve) for n in used.values())+sum(n for key,n in reservations if key not in owners)
        if allocated!=sum(owners.values()) or staged!=pn+rn or charge!=charged or not allocated+staged<=charge<=limit:raise RuntimeUnavailable()
        return {"limit":limit,"headroom":reserve,"allocated":allocated,"staged":staged,"charged":charge,
                "owners":owners,"usage":used,"promotion":(po,pn),"recorded":(ro,rn)}

    def receive_budget_state(self):
        # Independently sum the exact immutable scalar resource projection;
        # native owns all allocations and no payload is sent to this query.
        if self.receive_budget is None:return None
        if self.bulk_receive:return self._receive_bulk_state()
        self._owner();raw=(ctypes.c_uint64*6)()
        if self.lib.talyx_runtime_receive_budget_snapshot(self.handle,raw,6)!=0:raise RuntimeUnavailable()
        limit,owner,headroom,allocated,charge,count=raw
        if (limit,owner,headroom)!=self.receive_budget or count!=self.socket_count():raise RuntimeUnavailable()
        owners={}
        for key in self.sockets:
            row=(ctypes.c_uint64*9)()
            if self.lib.talyx_runtime_resource_socket(self.handle,key,row,9)!=0:raise RuntimeUnavailable()
            if not 0<=row[5]<=row[6]<=row[7]<=owner:raise RuntimeUnavailable()
            owners[key]=(int(row[5]),int(row[7]))
        cap=sum(c for _,c in owners.values());used=sum(max(c,headroom) for _,c in owners.values())
        allrows=(ctypes.c_uint64*44)()
        if self.lib.talyx_runtime_resources(self.handle,allrows,44)!=0:raise RuntimeUnavailable()
        if (allrows[17]!=count or allrows[23]!=sum(p for p,_ in owners.values()) or allrows[25]!=cap
                or allocated!=cap or charge!=used or not cap<=charge<=limit):raise RuntimeUnavailable()
        return {"limit":limit,"per_owner":owner,"headroom":headroom,"allocated":allocated,"charged":charge,"owners":owners}
    def _receive_bulk_state(self):
        self._owner()
        keys=sorted(self.sockets)
        if len(keys)>65536:raise RuntimeUnavailable()
        n=9+4*len(keys)
        raw=(ctypes.c_uint64*n)()
        if self.lib.talyx_runtime_receive_bulk(self.handle,raw,n)!=0:raise RuntimeUnavailable()
        limit,owner,headroom,allocated,charge,count,count2,pending,cap2=raw[:9]
        if (limit,owner,headroom)!=self.receive_budget or count!=count2 or count!=len(keys):raise RuntimeUnavailable()
        owners={}
        for i,key in enumerate(keys):
            got,p,l,c=raw[9+4*i:13+4*i]
            if got!=key or not 0<=p<=l<=c<=owner:raise RuntimeUnavailable()
            owners[key]=(p,c)
        cap=sum(c for _,c in owners.values())
        used=sum(max(c,headroom) for _,c in owners.values())
        if (pending!=sum(p for p,_ in owners.values()) or cap2!=cap or allocated!=cap
                or charge!=used or not cap<=charge<=limit):raise RuntimeUnavailable()
        return {"limit":limit,"per_owner":owner,"headroom":headroom,"allocated":allocated,"charged":charge,"owners":owners}
    @staticmethod
    def receive_allowance(state,key):
        own=state["owners"][key][1]
        return min(state["per_owner"],state["limit"]-state["charged"]+max(own,state["headroom"]))

    @staticmethod
    def budget_allows(state,key,size):
        if state is None:return True
        if key not in state["usage"]:return False
        usage=state["usage"][key];head=state["headroom"]
        extra=max(head,usage+size)-max(head,usage)
        return state["charged"]+extra<=state["limit"]

    def budget_stage(self,name,key,size):
        if self.budget is not None:
            state=self.budget_state()
            expected=(key,size) if size else (0,0)
            if state[name]!=expected:raise RuntimeUnavailable()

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
    def lifecycle_view(self,key):
        self._owner()
        if not self.retirement_lifecycle:raise RuntimeUnavailable()
        raw=(ctypes.c_uint64*27)()
        if self.lib.talyx_runtime_retirement_lifecycle_view(self.handle,key,raw,27)!=0 or raw[26]!=key:
            raise RuntimeUnavailable()
        return tuple(raw)
    def lifecycle_fault(self,key,plan=None):
        self.lifecycle_faults+=1
        try:
            if plan is None:self.lib.talyx_runtime_retirement_socket_fault(self.handle,key)
            else:self.lib.talyx_runtime_retirement_delivery_fault(self.handle,key,plan)
        except Exception:pass # no retry, no change to original callback/dispatch
    def free_socket(self,key,conn):
        self._owner()
        if self.sockets.get(key) is not conn:raise RuntimeUnavailable()
        if not self.retirement_lifecycle:
            if self.lib.talyx_runtime_socket_free(self.handle,key)!=0:raise RuntimeUnavailable()
            del self.sockets[key];return
        # Original NativeSocket.close already unregistered exact selector and
        # cleared handle; check this prior to claiming local owner release.
        try:
            if conn.handle or conn.read_registered or conn.write_registered:raise RuntimeUnavailable()
            if self.lib.talyx_runtime_socket_free(self.handle,key)!=0:raise RuntimeUnavailable()
            if self.lib.talyx_runtime_socket_count(self.handle)!=len(self.sockets)-1:
                raise RuntimeUnavailable()
        except Exception:
            self.lifecycle_fault(key);raise
        del self.sockets[key]
        # Evidence failure after verified original free is not a second free,
        # and cannot turn a successful physical local drop into replay.
        try:
            view=self.lifecycle_view(key)
            if view[2]!=2 or view[3]&2:raise RuntimeUnavailable()
            if self.lib.talyx_runtime_retirement_socket_claim(self.handle,key)!=0:
                raise RuntimeUnavailable()
            view=self.lifecycle_view(key)
            if view[2]!=3 or view[3]&2:raise RuntimeUnavailable()
        except Exception:self.lifecycle_fault(key)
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
