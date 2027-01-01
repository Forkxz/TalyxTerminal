"""Private Host-lifetime native fixture restart actor.

Only opaque slot/generation and original elapsed facts cross the pipe.
No worker launch, token, PID, route, body, or environment authority.
"""
from __future__ import annotations
import asyncio
from dataclasses import dataclass
import math
import os
from pathlib import Path
import struct
import time

from talyx_sdk.errors import ContractError
from talyx_sdk.jobs import spawn
from .files import finish_before_cancel
from .native_worker_fixture import _verified_binary,_sealed_binary,_identity,_inode

_REQUEST=struct.Struct(">4sBBHQ16s16sd")
_REPLY=struct.Struct(">4sBBHQ16s16sB3xI")
_START,_EXIT,_RETIRE=1,2,3
_STARTED,_WAIT,_DUE,_FAILED,_RETIRED,_REFUSED=1,2,3,4,5,6
_SECONDS=3.0

class NativeRestartUnavailable(ContractError):
    def __init__(self):
        super().__init__("unavailable","Selected native fixture restart controller unavailable; no Python fallback")

@dataclass
class _Pending:
    op:int
    seq:int
    slot:bytes
    generation:bytes
    sent:float
    ack:asyncio.Future
    due:asyncio.Future
    reply:tuple|None=None

@dataclass(frozen=True)
class RestartDecision:
    failures:int
    delay_ms:int
    request:_Pending|None

class NativeRestartController:
    def __init__(self,binary:Path,digest:str):
        self._binary=_verified_binary(binary,digest)
        self._process=None
        self._job=None
        self._reader=None
        self._broken=False
        self._closed=False
        self._seq=0
        self._pending={}
        self._write_lock=asyncio.Lock()

    async def start(self,root):
        if self._closed or self._broken or self._process is not None:raise NativeRestartUnavailable()
        with _sealed_binary(self._binary,"talyx-fixture-restart") as fd:
            binary=os.fstat(fd);expected=(binary.st_dev,binary.st_ino)
            work=asyncio.create_task(spawn([f"/proc/self/fd/{fd}","--fixture-controller",str(os.getpid())],
                env={"LANG":"C.UTF-8"},cwd=str(root),stdin=asyncio.subprocess.PIPE,
                stdout=asyncio.subprocess.PIPE,stderr=asyncio.subprocess.DEVNULL,pass_fds=(fd,)))
            try:self._process,self._job=await asyncio.shield(work)
            except asyncio.CancelledError:
                async def cleanup_spawn():
                    try:self._process,self._job=await work
                    except Exception:return
                    await self.close()
                await finish_before_cancel(cleanup_spawn())
                raise
            except OSError as exc:raise NativeRestartUnavailable() from exc
            try:
                pid=self._process.pid
                ppid,pgid,sid,_=_identity(pid)
                if (ppid,pgid,sid)!=(os.getpid(),pid,pid) or not self._job.own_process_group or _inode(f"/proc/{pid}/exe")!=expected:
                    raise NativeRestartUnavailable()
            except ContractError as exc:
                self._poison()
                await self.close()
                raise NativeRestartUnavailable() from exc
        self._reader=asyncio.create_task(self._read())

    def _poison(self):
        self._broken=True
        for pending in self._pending.values():
            if not pending.ack.done():pending.ack.set_result(None)
            if not pending.due.done():pending.due.set_result(None)
        if self._job is not None and self._process.returncode is None:self._job.terminate()

    async def _read(self):
        try:
            while True:
                raw=await self._process.stdout.readexactly(_REPLY.size)
                if raw[49:52]!=b"\0\0\0":raise NativeRestartUnavailable()
                magic,version,kind,reserved,seq,slot,generation,count,delay=_REPLY.unpack(raw)
                pending=self._pending.get(seq)
                if (magic!=b"TWRA" or version!=1 or reserved!=0 or pending is None
                        or pending.slot!=slot or pending.generation!=generation):
                    raise NativeRestartUnavailable()
                if kind==_DUE:
                    if (pending.op!=_EXIT or pending.reply!=(_WAIT,count,delay) or pending.due.done()
                            or time.monotonic()-pending.sent<delay/1000):
                        raise NativeRestartUnavailable()
                    pending.due.set_result(True)
                    continue
                if pending.ack.done():raise NativeRestartUnavailable()
                valid=(kind==_REFUSED and count==0 and delay==0
                    or pending.op==_START and kind==_STARTED and count<=2 and delay==0
                    or pending.op==_EXIT and kind==_WAIT and count<=2 and delay==(200<<count)
                    or pending.op==_EXIT and kind==_FAILED and count==3 and delay==0
                    or pending.op==_RETIRE and kind==_RETIRED and count<=3 and delay==0)
                if not valid:raise NativeRestartUnavailable()
                pending.reply=(kind,count,delay)
                if kind==_RETIRED:
                    # Retire ACK and due cancellation are one reader-side
                    # transition; a DUE after this ACK is invalid even if
                    # the retire caller has not resumed.
                    for old_seq,old in list(self._pending.items()):
                        if old.op==_EXIT and old.slot==slot and old.generation==generation:
                            if not old.due.done():old.due.set_result(False)
                            self._pending.pop(old_seq,None)
                pending.ack.set_result(pending.reply)
        except (asyncio.IncompleteReadError,ConnectionError,OSError,NativeRestartUnavailable):
            if not self._closed:self._poison()
        except asyncio.CancelledError:
            if not self._closed:self._poison()
            raise

    async def _request(self,op,slot,generation,elapsed=0.0):
        if (type(slot) is not bytes or len(slot)!=16 or type(generation) is not bytes or len(generation)!=16
                or not math.isfinite(elapsed) or elapsed<0):raise NativeRestartUnavailable()
        try:
            async with self._write_lock:
                if self._closed or self._broken or self._process is None or self._process.returncode is not None or len(self._pending)>=64:
                    raise NativeRestartUnavailable()
                self._seq+=1
                loop=asyncio.get_running_loop()
                pending=_Pending(op,self._seq,slot,generation,time.monotonic(),loop.create_future(),loop.create_future())
                self._pending[pending.seq]=pending
                self._process.stdin.write(_REQUEST.pack(b"TWRC",1,op,0,pending.seq,slot,generation,elapsed))
                await asyncio.wait_for(self._process.stdin.drain(),_SECONDS)
            reply=await asyncio.wait_for(asyncio.shield(pending.ack),_SECONDS)
            if reply is None:raise NativeRestartUnavailable()
            if reply[0]==_REFUSED:
                self._pending.pop(pending.seq,None)
                raise NativeRestartUnavailable()
            if reply[0]!=_WAIT:self._pending.pop(pending.seq,None)
            return pending,reply
        except (OSError,ConnectionError,TimeoutError,struct.error,RuntimeError) as exc:
            self._poison()
            raise NativeRestartUnavailable() from exc
        except asyncio.CancelledError:
            # Cancellation cannot leave an untracked timer/permission.
            self._poison()
            raise

    async def begin(self,slot,generation,expected):
        _,reply=await self._request(_START,slot,generation)
        if reply!=(_STARTED,expected,0):
            self._poison();raise NativeRestartUnavailable()

    async def exited(self,slot,generation,elapsed,expected):
        pending,reply=await self._request(_EXIT,slot,generation,elapsed)
        if reply==(_FAILED,expected,0) and expected==3:
            return RestartDecision(expected,0,None)
        if expected not in (0,1,2) or reply!=(_WAIT,expected,200<<expected):
            self._poison();raise NativeRestartUnavailable()
        return RestartDecision(expected,reply[2],pending)

    async def wait_due(self,decision):
        pending=decision.request
        if pending is None:raise NativeRestartUnavailable()
        try:
            value=await asyncio.wait_for(asyncio.shield(pending.due),_SECONDS+decision.delay_ms/1000)
            if value is None:raise NativeRestartUnavailable()
            return value is True
        except TimeoutError as exc:
            self._poison();raise NativeRestartUnavailable() from exc
        finally:self._pending.pop(pending.seq,None)

    async def retire(self,slot,generation):
        _,reply=await self._request(_RETIRE,slot,generation)
        if reply[0]!=_RETIRED:self._poison();raise NativeRestartUnavailable()

    async def close(self):
        if self._closed:return
        self._closed=True
        for pending in self._pending.values():
            if not pending.ack.done():pending.ack.set_result(None)
            if not pending.due.done():pending.due.set_result(None)
        if self._process is not None:
            self._process.stdin.close()
            try:await asyncio.wait_for(self._process.wait(),_SECONDS)
            except TimeoutError:
                self._job.terminate()
                await asyncio.wait_for(self._process.wait(),_SECONDS)
            finally:self._job.close()
        if self._reader is not None:await asyncio.gather(self._reader,return_exceptions=True)
        self._pending.clear()
