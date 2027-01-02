"""Exact private native Host settings store. No public API or generic paths."""
from __future__ import annotations
import ctypes
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import threading
import orjson

ABI=1
LIMIT=8*1024*1024

def hash_file(path):
    with path.open("rb") as stream:return hashlib.file_digest(stream,"sha256").hexdigest()

def freeze(root,profile):
    crate=root/"crates/talyx_host_settings"
    subprocess.run(["cargo","build","--release","--locked","--offline","-j","1"],cwd=crate,check=True)
    source=Path(os.environ.get("CARGO_TARGET_DIR",str(crate/"target"))).resolve()/"release/libtalyx_host_settings.so"
    target=profile/"native-host-settings.so"
    manifest={"abi":ABI,"binarySha256":hash_file(source),"lockSha256":hash_file(crate/"Cargo.lock")}
    shutil.copy2(source,target)
    if hash_file(target)!=manifest["binarySha256"]:raise RuntimeError("Native Host settings artifact changed")
    (profile/"native-host-settings.json").write_text(json.dumps(manifest))
    return manifest

class NativeSettings:
    def __init__(self,profile,instance):
        self.profile,self.instance=profile,instance
        self.bound=False;self.handle=None
        self.guard=threading.RLock()
        self.counts={k:0 for k in ("snapshot","read","write","reset","copy","delete","commit","abandon","status")}
        self.manifest=json.loads((profile/"native-host-settings.json").read_text())
        path=profile/"native-host-settings.so"
        if self.manifest.get("abi")!=ABI or hash_file(path)!=self.manifest.get("binarySha256"):
            raise RuntimeError("Native Host settings artifact identity changed")
        lib=ctypes.CDLL(str(path));self.lib=lib
        P=ctypes.c_void_p;I=ctypes.c_int;N=ctypes.c_size_t;S=ctypes.c_int64;U=ctypes.c_uint32
        def sig(name,args,result):
            fn=getattr(lib,"talyx_host_settings_"+name);fn.argtypes=args;fn.restype=result;return fn
        if sig("abi",[],U)()!=ABI:raise RuntimeError("Native Host settings ABI mismatch")
        self._open=sig("open",[I,I],P)
        self._close=sig("close",[P],None)
        self._call=sig("call",[P,P,N,P,N],S)

    def bind(self,path):
        root=self.profile/"host-data"/"platform"
        if self.bound or path!=root/"settings.json" or self.instance._lock_fd is None:
            raise RuntimeError("Native Host settings foreign or repeated bind")
        root.mkdir(mode=0o700,parents=True,exist_ok=True)
        fd=os.open(root,os.O_RDONLY|os.O_DIRECTORY|os.O_NOFOLLOW|os.O_CLOEXEC)
        try:self.handle=self._open(fd,self.instance._lock_fd)
        finally:os.close(fd)
        if not self.handle:raise RuntimeError("Native Host settings owner refused")
        self.bound=True
        return self

    def call(self,op,**kwargs):
        with self.guard:
            if self.handle is None:raise RuntimeError("Native Host settings closed")
            data=orjson.dumps({"op":op,**kwargs})
            out=ctypes.create_string_buffer(LIMIT)
            n=self._call(self.handle,data,len(data),out,LIMIT)
            if n<0:raise OSError(-n,"Native Host settings operation refused")
            if not 0<n<=LIMIT:raise RuntimeError("Invalid native Host settings receipt")
            value=orjson.loads(out.raw[:n])
            self.counts[op]+=1
            return value

    def snapshot(self):return self.call("snapshot")
    def read(self,module,scope,specs):return self.call("read",module=module,workspaceId=scope,specs=specs)
    def write(self,module,scope,values):return self.call("write",module=module,workspaceId=scope,values=values)
    def reset(self,module,scope,keys):return self.call("reset",module=module,workspaceId=scope,keys=keys)
    def copy(self,source,copy):return self.call("copy",source=source,copy=copy)
    def delete(self,scope):return self.call("delete",workspaceId=scope)
    def commit(self,seq):
        if type(seq) is not int or seq<=0 or self.call("commit",seq=seq)!=seq:
            raise RuntimeError("Invalid native Host settings commit receipt")
    def abandon(self,seq):self.call("abandon",seq=seq)
    def close(self):
        with self.guard:
            status=self.call("status") if self.handle else None
            if self.handle:
                self._close(self.handle);self.handle=None
            (self.profile/"native-host-settings-proof.json").write_text(json.dumps({
                **self.manifest,"pid":os.getpid(),"exactOriginalLockAndRoot":self.bound,
                "closed":self.handle is None,"status":status,"operations":self.counts}))
            if status is not None and status.get("pending")!=0:raise RuntimeError("Native Host settings pending commits at close")
