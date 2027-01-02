"""Selected direct authenticated window→module native send admission.
Original authorization, fresh route, endpoint identity, envelope and callback
stay Python. Native sole owned socket/ledger transaction never pumps.
"""
import ctypes
from dataclasses import dataclass
import orjson
from .native_calls import CallUnavailable
from .native_runtime import AggregateQueueUnavailable
from .native_streams import StreamUnavailable
from .native_framing import NativeConnection
from .native_socket import NativeSocket,_QUEUE

_LIMIT=4096

@dataclass(frozen=True)
class ReadScope:
    origin:object
    caller:dict
    caller_snapshot:dict
    route:object
    module:str
    effects:tuple
    capability:str
    origin_id:str
    kind:int
    request_id:object
    cursor:object
    waiting:bool

class NativeSend:
    def __init__(self,router):
        self.router=router;self.registry=router.native_registry
        self.runtime=self.registry.runtime;self.lib=self.runtime.lib
        if any(x.runtime is not self.runtime for x in (router.native_calls,router.native_streams)):
            raise ValueError("mixed send owners")
        lib=self.lib
        lib.talyx_runtime_send_abi.argtypes=[];lib.talyx_runtime_send_abi.restype=ctypes.c_uint32
        if lib.talyx_runtime_send_abi()!=1:raise ValueError("send ABI")
        lib.talyx_runtime_send.argtypes=[ctypes.c_void_p]+[ctypes.c_uint64]*5+[ctypes.c_void_p,ctypes.c_size_t,ctypes.c_void_p,ctypes.c_size_t,ctypes.POINTER(ctypes.c_uint64)]
        lib.talyx_runtime_send.restype=ctypes.c_int32
        lib.talyx_runtime_send_snapshot.argtypes=[ctypes.c_void_p,ctypes.c_uint64,ctypes.POINTER(ctypes.c_uint64)]
        lib.talyx_runtime_send_snapshot.restype=ctypes.c_int32
        lib.talyx_runtime_send_versioned_snapshot.argtypes=lib.talyx_runtime_send_snapshot.argtypes
        lib.talyx_runtime_send_versioned_snapshot.restype=ctypes.c_int32
        self.module_read_enabled=getattr(self.registry,"module_read_send",False)
        if self.module_read_enabled:
            lib.talyx_runtime_read_send.argtypes=lib.talyx_runtime_send.argtypes
            lib.talyx_runtime_read_send.restype=ctypes.c_int32
        self.commits=0;self.refusals=0;self.ambiguous=0
        self.module_read_commits=0
        self.budget_refusals=0

    @staticmethod
    def selected(origin,endpoint,caller,route,*,waiting=False):
        # Narrow original direct route only. Module/AI/code CallLog, Host
        # internal/window target, event, waiting promotion remain unchanged.
        from host.server import WindowEndpoint
        from host.supervisor import ModuleEndpoint
        return (type(origin) is WindowEndpoint and caller["origin"]=="user"
                and route.endpoint is (None if waiting else endpoint) and isinstance(endpoint,ModuleEndpoint))

    def read_scope(self,origin,caller,route,envelope,kind):
        # Called only after original Host.authorize and Host.resolve. For
        # actions, exact declared READ; ordinary streams have no effects or
        # CallLog branch. Extension implementation, event and self routes
        # are not part of this selection.
        from host.supervisor import ModuleEndpoint
        capability=envelope["cap"];owner,_,name=capability.partition(".")
        if (not self.module_read_enabled or type(origin) is not ModuleEndpoint
                or caller.get("origin")!="module" or caller.get("module")!=origin.module
                or origin.process.state!="ready" or route.event or not name or ":" in name
                or owner!=route.module or owner in ("platform",origin.module)
                or tuple(route.effects)!=(("read",) if kind==1 else ())):
            return None
        origin_id=envelope["id" if kind==1 else "sub"]
        return ReadScope(origin,caller,dict(caller),route,route.module,tuple(route.effects),capability,
                         origin_id,kind,envelope.get("id",origin_id),
                         orjson.dumps(envelope["cursor"]) if kind==2 and "cursor" in envelope else None,
                         route.endpoint is None)

    @staticmethod
    def _read_frame(scope,envelope):
        if scope is None:return True
        return (envelope["t"]==("call" if scope.kind==1 else "sub") and envelope["cap"]==scope.capability
                and envelope["from"] is scope.caller and envelope["from"]==scope.caller_snapshot
                and (scope.kind==1 or (orjson.dumps(envelope["cursor"]) if "cursor" in envelope else None)==scope.cursor))

    def _module_current(self,value,conn,route,scope,waiting):
        from host.supervisor import ModuleEndpoint
        origin=value.origin;provider=value.provider;reg=self.registry
        if (not self.module_read_enabled or scope.waiting!=waiting or scope.origin is not origin
                or type(origin) is not ModuleEndpoint or type(provider) is not ModuleEndpoint
                or origin is provider or origin.module==provider.module
                or scope.route is not route or route.event or route.module!=scope.module
                or route.module!=provider.module or route.endpoint is not (None if waiting else provider)
                or tuple(route.effects)!=scope.effects or value.caller is not scope.caller
                or value.caller!=scope.caller_snapshot or value.capability!=scope.capability
                or value.origin_id!=scope.origin_id
                or (scope.kind==1 and tuple(value.effects)!=scope.effects)
                or (scope.kind==2 and (value.event or value.request_id!=scope.request_id))):
            return False
        for ep,owned in ((origin,origin.framing),(provider,conn)):
            if (not self.router._native_stream_current(ep) or ep.writer is not owned or ep.framing is not owned
                    or not isinstance(owned,NativeSocket) or owned.runtime is not self.runtime
                    or owned.handle!=self.runtime.handle or owned.is_closing() or not reg.known(ep)
                    or self.runtime.sockets.get(reg.key(ep)) is not owned or owned.registry_key!=reg.key(ep)):
                return False
        return True

    def _current(self,value,conn,route,*,waiting=False,read_scope=None):
        if read_scope is not None:return self._module_current(value,conn,route,read_scope,waiting)
        origin=value.origin;provider=value.provider;reg=self.registry
        return (route.endpoint is (None if waiting else provider) and route.module==provider.module
                and (not waiting or self.router._native_stream_current(provider))
                and origin.host.sessions.get(origin.session) is origin
                and provider.process.endpoint is provider
                and self.router.ready.get(provider.module) is provider
                and provider.framing is conn and provider.writer is conn
                and isinstance(conn,NativeSocket) and conn.runtime is self.runtime
                and conn.handle==self.runtime.handle and not conn.is_closing()
                and reg.known(origin) and reg.known(provider)
                and self.runtime.sockets.get(reg.key(provider)) is conn
                and conn.registry_key==reg.key(provider))

    def _snapshot(self,key):
        self.runtime._owner()
        out=(ctypes.c_uint64*9)()
        if self.lib.talyx_runtime_send_snapshot(self.runtime.handle,key,out)!=0:raise ValueError("socket snapshot")
        return self._validate_snapshot(list(out))
    def _versioned_snapshot(self,key):
        self.runtime._owner()
        out=(ctypes.c_uint64*10)()
        if self.lib.talyx_runtime_send_versioned_snapshot(self.runtime.handle,key,out)!=0:raise ValueError("versioned socket snapshot")
        self._validate_snapshot(list(out[:9]))
        return list(out)
    @staticmethod
    def _validate_snapshot(row):
        pending,allocated,count=row[:3]
        if not 0<=pending<=allocated<=_QUEUE or not 0<=count<=_LIMIT:raise ValueError("queue range")
        if (not count and any(row)) or (count and not 0<row[8]<=allocated):raise ValueError("queue tail")
        if row[3] not in (0,1,2) or (row[3]==0 and any(row[4:8])) or (row[3] and not all(row[4:8])):raise ValueError("queue fact")
        return row

    def _failure(self,kind,host_id,value,unknown):
        if kind==1:self.router._native_failure(host_id,value,CallUnavailable(unknown))
        else:
            if unknown:value.sent=True
            self.router._native_stream_failure(host_id,value,StreamUnavailable(unknown))

    def dispatch(self,ledger,host_id,value,envelope,body,route,*,read_scope=None):
        kind=1 if ledger is self.router.native_calls else 2
        conn=value.provider.framing
        candidate=None;attempted=False;ledger_verified=False;queue_check=False
        # Known prequeue rejection: no original deliver or fallback.
        try:
            if not self._current(value,conn,route,read_scope=read_scope) or not self._read_frame(read_scope,envelope):
                self.refusals+=1;self._failure(kind,host_id,value,False);return
            candidate=ledger.candidate(host_id,value)
            if candidate is None:
                self.refusals+=1;self._failure(kind,host_id,value,False);return
            before=list(ledger.records.values())
            ledger._snapshot(x.ticket for x in before);ledger_verified=True
            head,body=conn.prepare_frame(envelope,body)
            queue_check=True
            snapshot=self._versioned_snapshot if read_scope is not None or self.runtime.budget is not None else self._snapshot
            beforeq=snapshot(candidate.provider);queue_check=False
            size=8+len(head)+len(body)
            fact=[kind,candidate.ticket,candidate.origin,candidate.provider,
                  candidate.request if kind==1 else candidate.subscription]
            budget=self.runtime.budget_state()
            expected=3 if kind==2 and ledger.duplicate(candidate) else 2 if len(before)>=_LIMIT else 4 if beforeq[1]+size>_QUEUE or beforeq[2]>=_LIMIT else 1
            if expected==1 and not self.runtime.budget_allows(budget,candidate.provider,size):expected=5
            out=(ctypes.c_uint64*9)()
            attempted=True
            status=(self.lib.talyx_runtime_read_send if read_scope is not None else self.lib.talyx_runtime_send)(self.runtime.handle,*fact,NativeConnection._ptr(head),len(head),NativeConnection._ptr(body),len(body),out)
            ledger._snapshot([*(x.ticket for x in before),*([candidate.ticket] if status==1 else [])])
            afterq=snapshot(candidate.provider)
            afterbudget=self.runtime.budget_state()
            if (not self._current(value,conn,route,read_scope=read_scope) or len(ledger.records)!=len(before)
                    or any(a is not b for a,b in zip(ledger.records.values(),before))):
                raise ValueError("send mirror changed")
            ledger._validate()
            if status==expected and status in (2,3,4,5):
                if afterq!=beforeq or any(out) or budget!=afterbudget:raise ValueError("refusal changed queue/budget")
                if status==5:self.budget_refusals+=1
                self.refusals+=1;self._failure(kind,host_id,value,False);return
            if status==-1 and afterq==beforeq and not any(out) and budget==afterbudget:
                # Actual native prequeue rejection independently verified
                # unchanged ordered ledger AND exact FIFO state.
                self.refusals+=1;self._failure(kind,host_id,value,False);return
            expectq=[beforeq[0]+size,beforeq[1]+size,beforeq[2]+1,*fact,size]
            expect_state=expectq+[beforeq[9]+1] if read_scope is not None or self.runtime.budget is not None else expectq
            if status!=1 or expected!=1 or list(out)!=expectq or afterq!=expect_state:
                raise ValueError("send acknowledgement/queue mismatch")
            if budget is not None and (afterbudget["owners"].get(candidate.provider)!=budget["owners"][candidate.provider]+size
                   or afterbudget["promotion"]!=budget["promotion"] or afterbudget["recorded"]!=budget["recorded"]):
                raise ValueError("committed aggregate owner mismatch")
            ledger.install(candidate)
            if kind==2:value.sent=True
            self.commits+=1
            if read_scope is not None:self.module_read_commits+=1
            # Actual existing native readiness/pump, not original deliver:
            # bytes are already in FIFO. No yield or callback before install.
            conn.pump_accepted_frame(size)
            if kind==2 and self.router.subscriptions.get(host_id) is value:
                try:self.router._native_stream_ack(value)
                except AggregateQueueUnavailable:self.router._native_stream_budget_failure(host_id,value)
        except Exception:
            if attempted:
                self.ambiguous+=1
                # Native may have accepted bytes or pump partially wrote.
                # Remove exact socket/selectors BEFORE terminal callbacks;
                # never replay or emit a second enqueue. Close only old owner.
                try:conn.close()
                except Exception:pass
                if kind==2:value.sent=True
                # Includes current only if original mirror was installed.
                ledger.poison()
                self._failure(kind,host_id,value,True)
            else:
                # No attempted queue mutation; prior ledger corruption can
                # have made other admitted operations uncertain.
                # Original frame validation failure alone isn't ledger fault.
                self.refusals+=1
                if not ledger_verified:ledger.poison()
                if queue_check:
                    try:conn.close()
                    except Exception:pass
                self._failure(kind,host_id,value,False)
