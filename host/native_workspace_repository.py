"""Bound physical workspace storage, deliberately not a public action or API."""
from __future__ import annotations

import ctypes
import errno
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import threading

LIMIT = 8 * 1024 * 1024
ABI = 1

def hash_file(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream,"sha256").hexdigest()

def freeze(root, profile):
    crate=root/"crates/talyx_workspace_repository"
    subprocess.run(["cargo","build","--release","--locked","--offline","-j","1"],
                   cwd=crate,check=True)
    artifact=Path(os.environ.get("CARGO_TARGET_DIR",str(crate/"target"))).resolve()/"release/libtalyx_workspace_repository.so"
    manifest={"abi":ABI,"binarySha256":hash_file(artifact),"lockSha256":hash_file(crate/"Cargo.lock")}
    target=profile/"native-workspace-repository.so"
    shutil.copy2(artifact,target)
    if hash_file(target)!=manifest["binarySha256"]:
        raise RuntimeError("Native workspace repository changed")
    (profile/"native-workspace-repository.json").write_text(json.dumps(manifest))
    return manifest

class Repository:
    def __init__(self,profile,instance):
        self.profile=profile
        self.instance=instance
        self.actual=None
        self.handle=None
        self.guard=threading.RLock()
        self.counts={"indexRead":0,"indexWrite":0,"snapshotRead":0,"snapshotWrite":0,"snapshotList":0,"snapshotRemove":0}
        self.manifest=json.loads((profile/"native-workspace-repository.json").read_text())
        path=profile/"native-workspace-repository.so"
        if self.manifest.get("abi")!=ABI or hash_file(path)!=self.manifest.get("binarySha256"):
            raise RuntimeError("Invalid native workspace repository artifact")
        lib=ctypes.CDLL(str(path))
        self.lib=lib
        P=ctypes.c_void_p;I=ctypes.c_int;U=ctypes.c_uint32;N=ctypes.c_size_t;S=ctypes.c_int64
        def sig(name,args,result):
            fn=getattr(lib,"talyx_workspace_repo_"+name);fn.argtypes=args;fn.restype=result;return fn
        if sig("abi",[],U)()!=ABI:raise RuntimeError("Native workspace repository ABI mismatch")
        self._open=sig("open",[I,I],P);self._close=sig("close",[P],None)
        self._read=sig("read",[P,U,P,N,P,N],S)
        self._replace=sig("replace",[P,U,P,N,P,S,P,N],S)
        self._remove=sig("remove",[P,P,N,P,N],S)

    def bind(self,root):
        if self.actual is not None or root!=self.profile/"host-data"/"platform" or self.instance._lock_fd is None:
            raise RuntimeError("Foreign/repeated native workspace storage root")
        root.mkdir(mode=0o700,parents=True,exist_ok=True)
        fd=os.open(root,os.O_RDONLY|os.O_DIRECTORY|os.O_NOFOLLOW|os.O_CLOEXEC)
        try:self.handle=self._open(fd,self.instance._lock_fd)
        finally:os.close(fd)
        if not self.handle:raise RuntimeError("Native workspace repository ownership refused")
        self.actual=root
        return self

    def _result(self,value):
        if value<0:
            if value == -errno.ENOENT:raise FileNotFoundError("Original workspace repository entry missing")
            if value == -errno.EAGAIN:raise OSError(errno.EAGAIN,"Exact native workspace repository preimage changed")
            raise OSError(-value,"Native workspace repository operation refused")
        return value

    def read(self,domain,name=b""):
        with self.guard:
            if self.handle is None:raise RuntimeError("Native workspace repository is closed")
            out=ctypes.create_string_buffer(LIMIT)
            count=self._result(self._read(self.handle,domain,name,len(name),out,LIMIT))
            if not 0<=count<=LIMIT:raise RuntimeError("Native workspace repository invalid byte receipt")
            self.counts[{0:"indexRead",1:"snapshotRead",2:"snapshotList"}[domain]]+=1
            return out.raw[:count]

    def index(self):
        try:return self.read(0)
        except FileNotFoundError:return None

    def snapshot(self,path):
        return self.read(1,os.fsencode(path.name))

    def names(self):
        raw=self.read(2)
        if raw and not raw.endswith(b"\0"):raise RuntimeError("Native inventory framing")
        names=raw.split(b"\0")[:-1]
        if names!=sorted(set(names)) or any(not n.endswith(b".json") or b"/" in n for n in names):
            raise RuntimeError("Native inventory identity")
        return [os.fsdecode(n) for n in names]

    def replace(self,domain,name,old,new):
        with self.guard:
            if self.handle is None:raise RuntimeError("Native workspace repository is closed")
            if self._result(self._replace(self.handle,domain,name,len(name),old,-1 if old is None else len(old),new,len(new)))!=0:
                raise RuntimeError("Native workspace write receipt")
            self.counts[{0:"indexWrite",1:"snapshotWrite"}[domain]]+=1

    def replace_index(self,data):
        with self.guard:self.replace(0,b"",self.index(),data)

    def replace_snapshot(self,path,old,new):
        self.replace(1,os.fsencode(path.name),old,new)

    def remove(self,path,old):
        with self.guard:
            name=os.fsencode(path.name)
            if self.handle is None:raise RuntimeError("Native workspace repository is closed")
            if self._result(self._remove(self.handle,name,len(name),old,len(old)))!=0:raise RuntimeError("Native remove receipt")
            self.counts["snapshotRemove"]+=1

    def close(self):
        with self.guard:
            if self.handle is not None:
                self._close(self.handle)
                self.handle=None
            (self.profile/"native-workspace-repository-proof.json").write_text(json.dumps({
                **self.manifest,"pid":os.getpid(),"exactHostLockAndRoot":self.actual is not None,
                "closed":self.handle is None,"operations":self.counts}))
