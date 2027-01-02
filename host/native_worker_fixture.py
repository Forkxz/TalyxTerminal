"""Explicit disposable Linux worker executor, not a production launch route."""
from __future__ import annotations

import asyncio
from contextlib import contextmanager
from dataclasses import dataclass
import hashlib
import os
from pathlib import Path
import re
import secrets
import stat
import struct
import sys
import tempfile

from talyx_sdk.errors import ContractError
from talyx_sdk.jobs import spawn
from .secrets import MemorySecrets

_ALLOWED = frozenset({"echo","consumer","late","sample_ext"})
_PRODUCT = frozenset({"chart","market","quant","agent","developer"})
_MAX_BINARY = 32 * 1024 * 1024
_RECEIPT = struct.Struct(">4sB3x16sIIIIQQQQ")
_RECEIPT_SECONDS = 5.0
_CLEANUP_SECONDS = 5.0
_STOP_SECONDS = 1.0
_STOP = struct.Struct(">4sB3x16s")

class NativeWorkerUnavailable(ContractError):
    def __init__(self):
        super().__init__("unavailable","Selected native fixture worker unavailable; no Python fallback")

def _identity(pid):
    """Only kernel identity fields for exact owned fixture PIDs."""
    try:
        fields=Path(f"/proc/{pid}/stat").read_text().rsplit(") ",1)[1].split()
        if fields[0] in ("Z","X","x"):raise NativeWorkerUnavailable()
        return int(fields[1]),int(fields[2]),int(fields[3]),int(fields[19])
    except (OSError,ValueError,IndexError) as exc:
        raise NativeWorkerUnavailable() from exc

def _inode(path):
    try:
        st=Path(path).stat()
        return st.st_dev,st.st_ino
    except OSError as exc:raise NativeWorkerUnavailable() from exc

@dataclass(frozen=True)
class NativeLaunchReceipt:
    generation: bytes
    parent: int
    wrapper: int
    worker: int
    guardian: int
    starts: tuple[int,int,int,int]
    binary_inode: tuple[int,int]

    @classmethod
    def decode(cls,raw,generation,binary_inode):
        if type(raw) is not bytes or len(raw)!=_RECEIPT.size or raw[5:8]!=b"\0\0\0":
            raise NativeWorkerUnavailable()
        magic,version,nonce,parent,wrapper,worker,guardian,*starts=_RECEIPT.unpack(raw)
        if (magic!=b"TWLR" or version!=1 or nonce!=generation or parent!=os.getpid()
                or len({parent,wrapper,worker,guardian})!=4 or min(parent,wrapper,worker,guardian)<=1
                or any(v<=0 for v in starts)):
            raise NativeWorkerUnavailable()
        return cls(nonce,parent,wrapper,worker,guardian,tuple(starts),binary_inode)

    def verify(self,process,job):
        if (process is None or job is None or job.process is not process or not job.own_process_group
                or process.pid!=self.wrapper or process.returncode is not None):
            raise NativeWorkerUnavailable()
        _,_,_,parent_start=_identity(self.parent)
        if parent_start!=self.starts[0]:raise NativeWorkerUnavailable()
        for pid,ppid,start in ((self.wrapper,self.parent,self.starts[1]),(self.worker,self.wrapper,self.starts[2]),
                               (self.guardian,self.wrapper,self.starts[3])):
            if _identity(pid)!=(ppid,self.wrapper,self.wrapper,start):
                raise NativeWorkerUnavailable()
        if (_inode(f"/proc/{self.wrapper}/exe")!=self.binary_inode or
                _inode(f"/proc/{self.guardian}/exe")!=self.binary_inode or
                _inode(f"/proc/{self.worker}/exe")!=_inode(sys.executable)):
            raise NativeWorkerUnavailable()

class NativeLaunch:
    """One provisional launch before original Host admits hello.
    Shielded prepare owns original spawn; single cleanup task owns failed/
    cancelled generations. No credentials in generation or receipt.
    """
    def __init__(self):
        self.generation=secrets.token_bytes(16)
        self.revoked=asyncio.Event()
        self.admission=asyncio.Event()
        self.hello_seen=asyncio.Event()
        self.hello_pid=None
        self.task=None
        self.cleanup_task=None
        self.process=None
        self.job=None
        self.receipt=None
        self.committed=False
        self.restart_actor=None
        self.restart_slot=None
        self.actor_registered=False
        self.actor_retire_task=None
        self.stop_write=None
        self.stop_ack=None
        self.stop_task=None
        self.stop_outcome=None
        self.framing=None

    def close_stop(self):
        for attr in ("stop_write","stop_ack"):
            fd=getattr(self,attr)
            if fd is not None:
                setattr(self,attr,None)
                os.close(fd)

    async def stop_owned(self,owner):
        """Only original committed stop; native acceptance != completion."""
        if self.stop_task is None:
            if (not self.committed or owner.wanted or owner.native_launch is not self
                    or owner.process is not self.process or owner.job is not self.job
                    or owner.supervisor.processes.get(owner.module_id) not in (None,owner)
                    or not self.revoked.is_set()):
                raise NativeWorkerUnavailable()
            self.stop_task=asyncio.create_task(self._stop_owned())
        await asyncio.shield(self.stop_task)

    async def _stop_owned(self):
        process,job=self.process,self.job
        write,ack=self.stop_write,self.stop_ack
        self.stop_write=self.stop_ack=None
        accepted=False
        try:
            self.receipt.verify(process,job)
            if write is None or ack is None:raise NativeWorkerUnavailable()
            raw=_STOP.pack(b"TWST",1,self.generation)
            if os.write(write,raw)!=len(raw):raise NativeWorkerUnavailable()
            os.close(write);write=None
            reply=await _read_exact(ack,_STOP.size,_STOP_SECONDS)
            if reply!=_STOP.pack(b"TWSA",1,self.generation):raise NativeWorkerUnavailable()
            accepted=True
            await asyncio.wait_for(asyncio.shield(process.wait()),_STOP_SECONDS)
            if process.returncode!=-9:raise NativeWorkerUnavailable()
            self.stop_outcome="native-ack-and-exit"
        except (NativeWorkerUnavailable,OSError,TimeoutError):
            # Original mandatory safety cleanup, only after original
            # authorized stop. Never count missing ACK as native success.
            self.stop_outcome="safety-cleanup-after-ack" if accepted else "safety-cleanup-no-ack"
            if process.returncode is None:job.terminate()
            await process.wait()
        finally:
            for fd in (write,ack):
                if fd is not None:os.close(fd)

    def begin_retire_actor(self):
        if not self.actor_registered:return
        if self.actor_retire_task is None:
            async def retire():
                try:await self.restart_actor.retire(self.restart_slot,self.generation)
                except ContractError:pass # never block/undo original group stop or permit retry
            self.actor_retire_task=asyncio.create_task(retire())

    async def retire_actor(self):
        self.begin_retire_actor()
        if self.actor_retire_task is not None:await asyncio.shield(self.actor_retire_task)

    def revoke(self):
        self.revoked.set()
        self.admission.set()

    def commit(self,owner):
        if (self.revoked.is_set() or self.committed or self.receipt is None
                or self.receipt.generation!=self.generation or owner.native_launch is not self
                or not owner.wanted or owner.supervisor.processes.get(owner.module_id) is not owner):
            raise NativeWorkerUnavailable()
        self.receipt.verify(self.process,self.job)
        if self.hello_seen.is_set() and self.hello_pid!=self.receipt.worker:
            raise NativeWorkerUnavailable()
        self.committed=True
        return self.process,self.job

    def admits(self,owner,pid):
        if (self.revoked.is_set() or not self.committed or self.receipt is None or owner.native_launch is not self
                or not owner.wanted or owner.supervisor.processes.get(owner.module_id) is not owner
                or owner.process is not self.process or owner.job is not self.job or pid!=self.receipt.worker):
            return False
        try:self.receipt.verify(self.process,self.job)
        except NativeWorkerUnavailable:return False
        return True

    async def _cleanup(self):
        # Wait until the shielded prepare task owns the actual Job or fails.
        if self.task is not None:
            await asyncio.gather(self.task,return_exceptions=True)
        if self.committed:return
        self.close_stop()
        if self.process is None:
            await self.retire_actor()
            return
        process,job=self.process,self.job
        async def drain():
            if process.stdout is not None:
                while await process.stdout.read(8192):pass
        try:
            job.terminate()
            await asyncio.wait_for(asyncio.gather(drain(),process.wait()),_CLEANUP_SECONDS)
        except (TimeoutError,OSError) as exc:
            raise NativeWorkerUnavailable() from exc
        finally:
            job.close()
            await self.retire_actor()
        self.process,self.job=None,None

    async def abort(self):
        self.revoke()
        if self.cleanup_task is None:self.cleanup_task=asyncio.create_task(self._cleanup())
        await asyncio.shield(self.cleanup_task)

async def _receive_receipt(fd):
    return await _read_exact(fd,_RECEIPT.size,_RECEIPT_SECONDS)

async def _read_exact(fd,size,seconds):
    result=bytearray()
    deadline=asyncio.get_running_loop().time()+seconds
    loop=asyncio.get_running_loop()
    while True:
        try:chunk=os.read(fd,size+1-len(result))
        except BlockingIOError:
            ready=loop.create_future()
            def readable():
                if not ready.done():ready.set_result(None)
            loop.add_reader(fd,readable)
            try:
                remaining=deadline-loop.time()
                if remaining<=0:raise NativeWorkerUnavailable()
                await asyncio.wait_for(ready,remaining)
            except TimeoutError as exc:raise NativeWorkerUnavailable() from exc
            finally:loop.remove_reader(fd)
            continue
        except OSError as exc:raise NativeWorkerUnavailable() from exc
        if not chunk:break
        result.extend(chunk)
        if len(result)>size:raise NativeWorkerUnavailable()
    if len(result)!=size:raise NativeWorkerUnavailable()
    return bytes(result)

def _verified_binary(binary: Path, digest: str):
    if sys.platform != "linux" or not isinstance(digest,str) or not re.fullmatch(r"[0-9a-f]{64}",digest):
        raise NativeWorkerUnavailable()
    binary=Path(binary)
    if not binary.is_absolute() or binary.is_symlink():
        raise NativeWorkerUnavailable()
    try:
        fd=os.open(binary,os.O_RDONLY|os.O_NOFOLLOW|os.O_NONBLOCK|os.O_CLOEXEC)
        with os.fdopen(fd,"rb") as stream:
            st=os.fstat(stream.fileno())
            if not stat.S_ISREG(st.st_mode) or not 0<st.st_size<=_MAX_BINARY:
                raise NativeWorkerUnavailable()
            raw=stream.read(_MAX_BINARY+1)
        if len(raw)!=st.st_size or hashlib.sha256(raw).hexdigest()!=digest:
            raise NativeWorkerUnavailable()
    except OSError as exc:
        raise NativeWorkerUnavailable() from exc
    return raw

@contextmanager
def _sealed_binary(raw,label):
    import fcntl
    fd=None
    try:
        fd=os.memfd_create(label,os.MFD_CLOEXEC|os.MFD_ALLOW_SEALING)
        with os.fdopen(os.dup(fd),"wb") as stream:
            stream.write(raw);stream.flush()
        os.fchmod(fd,0o500)
        seals=(getattr(fcntl,"F_SEAL_WRITE",0x0008)|getattr(fcntl,"F_SEAL_GROW",0x0004)
               |getattr(fcntl,"F_SEAL_SHRINK",0x0002)|getattr(fcntl,"F_SEAL_SEAL",0x0001))
        fcntl.fcntl(fd,getattr(fcntl,"F_ADD_SEALS",1033),seals)
        if fcntl.fcntl(fd,getattr(fcntl,"F_GET_SEALS",1034))&seals!=seals:
            raise NativeWorkerUnavailable()
        yield fd
    except (OSError,AttributeError) as exc:
        raise NativeWorkerUnavailable() from exc
    finally:
        if fd is not None:os.close(fd)


class NativeWorkerFixture:
    """Own a fresh private temp root; no existing profile can be selected.

    The prior in-process synthetic harness owns its separate temp root.
    The explicit disposable native product launcher may instead supply its
    newly-created private profile and exact five copied official workers.
    No arbitrary installed/production module, profile, executable argument
    or remote activation path is accepted.
    """
    def __init__(self, binary: Path, digest: str, *, restart_binary=None, restart_digest=None, waiting_binary=None, waiting_digest=None, inflight=False, streams=False, events=False, framing=False, native_socket=False, registry=False, coordinated=False, unified=False, promotion=False, owned_sockets=False, direct_send=False, promotion_send=False, recorded_send=False, recorded_waiting=False, module_read_send=False, outbound_budget=None, batched_read_status=False, receive_budget=None, waiting_budget=None, bulk_receive=False, compact_retention=False, retirement_receipt=False, retirement_lifecycle=False, _product_profile=None):
        self._binary=_verified_binary(binary,digest)
        if (waiting_binary is None)!=(waiting_digest is None):raise NativeWorkerUnavailable()
        self._waiting_raw=_verified_binary(waiting_binary,waiting_digest) if waiting_binary is not None else None
        self._waiting_digest=waiting_digest
        self._waiting=None
        if type(inflight) is not bool or (inflight and self._waiting_raw is None):raise NativeWorkerUnavailable()
        self._inflight_enabled=inflight
        self._inflight=None
        if type(streams) is not bool or (streams and self._waiting_raw is None):raise NativeWorkerUnavailable()
        self._streams_enabled=streams
        self._streams=None
        if type(events) is not bool or (events and self._waiting_raw is None):raise NativeWorkerUnavailable()
        self._events_enabled=events
        self._events=None
        if type(framing) is not bool or (framing and self._waiting_raw is None):raise NativeWorkerUnavailable()
        if type(native_socket) is not bool or (native_socket and (framing or self._waiting_raw is None)):raise NativeWorkerUnavailable()
        self.native_socket=native_socket
        if type(registry) is not bool or (registry and not (native_socket and inflight and streams and events)):
            raise NativeWorkerUnavailable()
        if type(coordinated) is not bool or (coordinated and not registry):raise NativeWorkerUnavailable()
        if type(unified) is not bool or (unified and not coordinated):raise NativeWorkerUnavailable()
        if type(promotion) is not bool or (promotion and not unified):raise NativeWorkerUnavailable()
        if type(owned_sockets) is not bool or (owned_sockets and not promotion):raise NativeWorkerUnavailable()
        if type(direct_send) is not bool or (direct_send and not owned_sockets):raise NativeWorkerUnavailable()
        if type(promotion_send) is not bool or (promotion_send and not direct_send):raise NativeWorkerUnavailable()
        if type(recorded_send) is not bool or (recorded_send and not promotion_send):raise NativeWorkerUnavailable()
        if type(recorded_waiting) is not bool or (recorded_waiting and not recorded_send):raise NativeWorkerUnavailable()
        if type(module_read_send) is not bool or (module_read_send and not promotion_send):raise NativeWorkerUnavailable()
        if outbound_budget is not None:
            if (not owned_sockets or type(outbound_budget) is not tuple or len(outbound_budget)!=2
                    or any(type(x) is not int for x in outbound_budget)
                    or not 0<outbound_budget[1]<=min(outbound_budget[0],32*1024*1024)
                    or not 0<outbound_budget[0]<2**63):raise NativeWorkerUnavailable()
        if type(batched_read_status) is not bool or (batched_read_status and not owned_sockets):
            raise NativeWorkerUnavailable()
        if receive_budget is not None:
            if (not owned_sockets or type(receive_budget) is not tuple or len(receive_budget)!=3
                    or any(type(x) is not int for x in receive_budget)
                    or not 0<receive_budget[2]<=receive_budget[1]<=17*1024*1024+64*1024+8
                    or not receive_budget[1]<=receive_budget[0]<2**63):raise NativeWorkerUnavailable()
        if waiting_budget is not None:
            if (not unified or not registry or type(waiting_budget) is not tuple or len(waiting_budget)!=3
                    or any(type(x) is not int for x in waiting_budget)
                    or not 0<waiting_budget[2]<=waiting_budget[1]<=waiting_budget[0]<2**63
                    or waiting_budget[2]>18*1024*1024):raise NativeWorkerUnavailable()
        self._waiting_budget=waiting_budget
        if type(bulk_receive) is not bool or (bulk_receive and receive_budget is None):raise NativeWorkerUnavailable()
        if type(compact_retention) is not bool or (compact_retention and not (unified and owned_sockets)):raise NativeWorkerUnavailable()
        if type(retirement_receipt) is not bool or (retirement_receipt and not (unified and owned_sockets)):raise NativeWorkerUnavailable()
        if type(retirement_lifecycle) is not bool or (retirement_lifecycle and not retirement_receipt):raise NativeWorkerUnavailable()
        self._retirement_lifecycle=retirement_lifecycle
        self._retirement_receipt=retirement_receipt
        self._compact_retention=compact_retention
        self._bulk_receive=bulk_receive
        self._receive_budget=receive_budget
        self._batched_read_status=batched_read_status
        self._outbound_budget=outbound_budget
        self._module_read_send=module_read_send
        self._recorded_waiting=recorded_waiting
        self._recorded_send=recorded_send
        self._promotion_send=promotion_send
        self._direct_send=direct_send
        self._owned_sockets=owned_sockets
        self._promotion_enabled=promotion
        self._unified_enabled=unified
        self._runtime=None
        self._coordinated_enabled=coordinated
        self._registry_enabled=registry
        self._registry=None
        self._framing_enabled=framing
        self._framing_generations=set()
        if (restart_binary is None)!=(restart_digest is None):raise NativeWorkerUnavailable()
        self.restart_actor=None
        if restart_binary is not None:
            from .native_restart_fixture import NativeRestartController
            self.restart_actor=NativeRestartController(restart_binary,restart_digest)
        self._product = _product_profile is not None
        if self._product:
            # The explicit source launcher owns this already-created fresh
            # private profile; never accept an installed/user module root.
            self.root=Path(_product_profile)
            self._temp=None
            if (not self.root.is_absolute() or not self.root.name.startswith("talyx-native-market-preview-")
                    or not self._root_valid()
                    or not (self.root/"host-data").is_dir() or not (self.root/"official").is_dir()
                    or (self.root/"host-data/platform").exists()
                    or set(p.name for p in (self.root/"official").iterdir() if p.is_dir())!=_PRODUCT):
                raise NativeWorkerUnavailable()
        else:
            self._temp=tempfile.TemporaryDirectory(prefix="talyx-worker-fixture-")
            self.root=Path(self._temp.name).resolve()
        self._allowed=_PRODUCT if self._product else _ALLOWED
        self._bound=False
        self._closed=False
        self._launches=set()
        self.data=self.root/("host-data" if self._product else "data")
        self.user=self.data if self._product else self.root/"user"
        self.official=self.root/("official" if self._product else "modules")
        if not self._product:
            for p in (self.data,self.user,self.official):
                p.mkdir(mode=0o700)

    def _root_valid(self):
        try:
            st=self.root.stat()
            return (self.root.resolve()==self.root and stat.S_ISDIR(st.st_mode)
                    and st.st_uid==os.getuid() and stat.S_IMODE(st.st_mode)==0o700)
        except OSError:
            return False

    def bind(self,config):
        if (self._bound or self._closed or not self._root_valid()
                or config.data_dir!=self.data or config.user_dir!=self.user or config.official_root!=self.official
                or any(p.resolve()!=p for p in (self.data,self.user,self.official))
                or config.platform_root!=Path(__file__).resolve().parents[1]
                or config.desktop or config.desktop_token is not None or type(config.secrets_store) is not MemorySecrets
                or not config.only or not set(config.only)<=self._allowed
                or (self._product and set(config.only)!=_PRODUCT)
                or config.ui_url!=f"http://127.0.0.1:{config.port}/" or config.signal_port not in (0,-1)):
            raise NativeWorkerUnavailable()
        self._bound=True

    @contextmanager
    def _sealed(self):
        with _sealed_binary(self._binary,"talyx-fixture-worker") as fd:
            yield fd

    def create_waiting(self):
        if self._waiting_raw is None:return None
        if not self._bound or self._closed or not self._root_valid() or self._waiting is not None:raise NativeWorkerUnavailable()
        from kernel.native_waiting import load,load_library,NativeWaiting
        if self._unified_enabled:
            from kernel.native_runtime import NativeRuntime
            lib=load_library(self._waiting_raw,self._waiting_digest)
            self._runtime=NativeRuntime(lib,budget=self._outbound_budget,batched_read_status=self._batched_read_status,receive_budget=self._receive_budget,waiting_budget=self._waiting_budget,bulk_receive=self._bulk_receive,compact_retention=self._compact_retention,retirement_receipt=self._retirement_receipt,retirement_lifecycle=self._retirement_lifecycle)
            self._waiting=NativeWaiting(lib,runtime=self._runtime)
        else:self._waiting=load(self._waiting_raw,self._waiting_digest)
        return self._waiting

    def create_inflight(self):
        if not self._inflight_enabled:return None
        if not self._bound or self._closed or self._waiting is None or self._inflight is not None:raise NativeWorkerUnavailable()
        from kernel.native_calls import NativeCalls
        self._inflight=NativeCalls(self._waiting.lib,runtime=self._runtime)
        return self._inflight

    def create_streams(self):
        if not self._streams_enabled:return None
        if not self._bound or self._closed or self._waiting is None or self._streams is not None:raise NativeWorkerUnavailable()
        from kernel.native_streams import NativeStreams
        self._streams=NativeStreams(self._waiting.lib,runtime=self._runtime)
        return self._streams

    def create_events(self):
        if not self._events_enabled:return None
        if not self._bound or self._closed or self._waiting is None or self._events is not None:raise NativeWorkerUnavailable()
        from kernel.native_events import NativeEvents
        self._events=NativeEvents(self._waiting.lib,runtime=self._runtime)
        return self._events

    def create_framing(self,process,gate,pid,reader,writer):
        if not self._framing_enabled:return None
        if (not self._bound or self._closed or self._waiting is None
                or process.supervisor.native_worker_fixture is not self
                or gate is not process.native_launch or gate.framing is not None
                or gate.generation in self._framing_generations or len(self._framing_generations)>=65536
                or not gate.admits(process,pid)):
            raise NativeWorkerUnavailable()
        from kernel.native_framing import NativeConnection
        gate.framing=NativeConnection(self._waiting.lib,reader,writer)
        self._framing_generations.add(gate.generation)
        return gate.framing

    def create_socket(self,process,gate,pid,sock):
        if (not self.native_socket or not self._bound or self._closed or self._waiting is None
                or process.supervisor.native_worker_fixture is not self
                or gate is not process.native_launch or gate.framing is not None
                or gate.generation in self._framing_generations or len(self._framing_generations)>=65536
                or not gate.admits(process,pid)):
            raise NativeWorkerUnavailable()
        from kernel.native_socket import NativeSocket
        gate.framing=NativeSocket(self._waiting.lib,sock,runtime=self._runtime if self._owned_sockets else None)
        self._framing_generations.add(gate.generation)
        return gate.framing

    def create_registry(self):
        if not self._registry_enabled:return None
        if not self._bound or self._closed or self._waiting is None or self._registry is not None:
            raise NativeWorkerUnavailable()
        from kernel.native_registry import NativeRegistry
        self._registry=NativeRegistry(self._waiting.lib,runtime=self._runtime)
        self._registry.coordinated=self._coordinated_enabled
        self._registry.promotion=self._promotion_enabled
        self._registry.direct_send=self._direct_send
        self._registry.promotion_send=self._promotion_send
        self._registry.recorded_send=self._recorded_send
        self._registry.recorded_waiting=self._recorded_waiting
        self._registry.module_read_send=self._module_read_send
        return self._registry

    def close_waiting(self):
        if self._waiting is not None:self._waiting.close()
        if self._inflight is not None:self._inflight.close()
        if self._streams is not None:self._streams.close()
        if self._events is not None:self._events.close()
        if self._registry is not None:self._registry.close()
        if self._runtime is not None:self._runtime.close()

    async def start_restart_actor(self):
        if self.restart_actor is not None:
            if not self._bound or self._closed or not self._root_valid():raise NativeWorkerUnavailable()
            await self.restart_actor.start(self.root)

    async def close_restart_actor(self):
        if self.restart_actor is not None:await self.restart_actor.close()

    async def launch(self,process,*,gate=None,env,cwd,stdin,stdout,stderr):
        # Only an actual original Host's one-time registered launch.
        if (not self._bound or self._closed or not self._root_valid()
                or process.supervisor.native_worker_fixture is not self
                or gate is None or gate is not process.native_launch or gate.revoked.is_set()
                or process.module_id not in self._allowed or process.package!=process.module_id
                or process.entry!="backend.entry" or Path(process.python).absolute()!=Path(sys.executable).absolute()
                or not process.wanted or process.state!="starting" or not process.token
                or process.supervisor.tokens.get(process.token) is not process):
            raise NativeWorkerUnavailable()
        directory=Path(process.directory)
        target=self.data/"modules"/process.module_id
        if (directory not in ((self.official/process.module_id,) if self._product else (self.official/process.module_id,self.user/"installed-modules"/process.module_id))
                or directory.resolve()!=directory or not directory.is_dir()
                or process.supervisor.module_data!=self.data/"modules" or target.resolve()!=target):
            raise NativeWorkerUnavailable()
        # Retain only a fingerprint, not the original private launch token.
        fingerprint=hashlib.sha256(process.token.encode()).digest()
        if fingerprint in self._launches:raise NativeWorkerUnavailable()
        self._launches.add(fingerprint)
        if self.restart_actor is not None:
            gate.restart_actor=self.restart_actor
            gate.restart_slot=process.native_restart_slot
            await self.restart_actor.begin(gate.restart_slot,gate.generation,process.failures)
            gate.actor_registered=True
            if gate.revoked.is_set():raise NativeWorkerUnavailable()
        with self._sealed() as fd:
            read_fd,write_fd=os.pipe2(os.O_CLOEXEC|os.O_NONBLOCK)
            stop_read=ack_write=None
            try:
                stop_read,gate.stop_write=os.pipe2(os.O_CLOEXEC|os.O_NONBLOCK)
                gate.stop_ack,ack_write=os.pipe2(os.O_CLOEXEC|os.O_NONBLOCK)
                binary=os.fstat(fd);binary_inode=(binary.st_dev,binary.st_ino)
                try:
                    gate.process,gate.job=await spawn([
                        f"/proc/self/fd/{fd}","--fixture-worker",str(os.getpid()),process.python,
                        str(write_fd),gate.generation.hex(),str(stop_read),str(ack_write)],allow_breakaway=True,env=env,cwd=cwd,
                        stdin=stdin,stdout=stdout,stderr=stderr,pass_fds=(fd,write_fd,stop_read,ack_write))
                except OSError as exc:
                    raise NativeWorkerUnavailable() from exc
                finally:
                    os.close(write_fd);write_fd=None
                    os.close(stop_read);stop_read=None
                    os.close(ack_write);ack_write=None
                if gate.revoked.is_set():raise NativeWorkerUnavailable()
                receive=asyncio.create_task(_receive_receipt(read_fd))
                revoked=asyncio.create_task(gate.revoked.wait())
                try:
                    await asyncio.wait((receive,revoked),return_when=asyncio.FIRST_COMPLETED)
                    if gate.revoked.is_set():raise NativeWorkerUnavailable()
                    raw=receive.result()
                finally:
                    for task in (receive,revoked):
                        if not task.done():task.cancel()
                    await asyncio.gather(receive,revoked,return_exceptions=True)
                gate.receipt=NativeLaunchReceipt.decode(raw,gate.generation,binary_inode)
                gate.receipt.verify(gate.process,gate.job)
            finally:
                for local_fd in (write_fd,stop_read,ack_write,read_fd):
                    if local_fd is not None:os.close(local_fd)

    def close(self):
        # Caller owns original Host lifecycle; close after it has stopped.
        self._closed=True
        self.close_waiting()
        if self._temp is not None:self._temp.cleanup()
