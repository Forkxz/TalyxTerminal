"""Explicit disposable Linux worker executor, not a production launch route."""
from __future__ import annotations

from contextlib import contextmanager
import hashlib
import os
from pathlib import Path
import re
import stat
import sys
import tempfile

from talyx_sdk.errors import ContractError
from talyx_sdk.jobs import spawn
from .secrets import MemorySecrets

_ALLOWED = frozenset({"echo","consumer","late","sample_ext"})
_MAX_BINARY = 32 * 1024 * 1024

class NativeWorkerUnavailable(ContractError):
    def __init__(self):
        super().__init__("unavailable","Selected native fixture worker unavailable; no Python fallback")

class NativeWorkerFixture:
    """Own a fresh private temp root; no existing profile can be selected.

    Only the in-process disposable test constructor accepts this object.
    No CLI/environment/remote option, generic executable or arguments,
    or production Market/Chart/provider worker path.
    """
    def __init__(self, binary: Path, digest: str):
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
        self._binary=raw
        self._temp=tempfile.TemporaryDirectory(prefix="talyx-worker-fixture-")
        self.root=Path(self._temp.name).resolve()
        self._bound=False
        self._closed=False
        self._launches=set()
        self.data=self.root/"data"
        self.user=self.root/"user"
        self.official=self.root/"modules"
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
                or not config.only or not set(config.only)<=_ALLOWED
                or config.ui_url!=f"http://127.0.0.1:{config.port}/" or config.signal_port not in (0,-1)):
            raise NativeWorkerUnavailable()
        self._bound=True

    @contextmanager
    def _sealed(self):
        import fcntl
        fd=None
        try:
            fd=os.memfd_create("talyx-fixture-worker",os.MFD_CLOEXEC|os.MFD_ALLOW_SEALING)
            with os.fdopen(os.dup(fd),"wb") as stream:
                stream.write(self._binary);stream.flush()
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

    async def launch(self,process,*,env,cwd,stdin,stdout,stderr):
        # Only an actual original Host's one-time registered launch.
        if (not self._bound or self._closed or not self._root_valid()
                or process.supervisor.native_worker_fixture is not self
                or process.module_id not in _ALLOWED or process.package!=process.module_id
                or process.entry!="backend.entry" or Path(process.python).absolute()!=Path(sys.executable).absolute()
                or not process.wanted or process.state!="starting" or not process.token
                or process.supervisor.tokens.get(process.token) is not process):
            raise NativeWorkerUnavailable()
        directory=Path(process.directory)
        target=self.data/"modules"/process.module_id
        if (directory not in (self.official/process.module_id,self.user/"installed-modules"/process.module_id)
                or directory.resolve()!=directory or not directory.is_dir()
                or process.supervisor.module_data!=self.data/"modules" or target.resolve()!=target):
            raise NativeWorkerUnavailable()
        # Retain only a fingerprint, not the original private launch token.
        fingerprint=hashlib.sha256(process.token.encode()).digest()
        if fingerprint in self._launches:raise NativeWorkerUnavailable()
        self._launches.add(fingerprint)
        with self._sealed() as fd:
            try:
                return await spawn([f"/proc/self/fd/{fd}","--fixture-worker",str(os.getpid()),process.python],
                    allow_breakaway=True,env=env,cwd=cwd,stdin=stdin,stdout=stdout,stderr=stderr,pass_fds=(fd,))
            except OSError as exc:
                raise NativeWorkerUnavailable() from exc

    def close(self):
        # Caller owns original Host lifecycle; close after it has stopped.
        self._closed=True
        self._temp.cleanup()
