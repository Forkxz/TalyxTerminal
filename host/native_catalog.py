"""Explicit local Rust read-only Host catalog backend.

Original Python v5 schema/guide/locale/preview/contract validation, module
registration, process registry, permissions and mutation paths remain the
authority. The selected native backend receives only catalog facts/JSON
or the two configured discovery roots; no worker code or credentials.
"""
from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import re
import stat
import subprocess
import sys
import logging

from talyx_sdk.errors import ContractError

MAX_MESSAGE=64*1024*1024
MAX_BINARY=32*1024*1024
MAX_MODULES=4096
log=logging.getLogger("talyx.catalog.native")

class NativeCatalogUnavailable(ContractError):
    def __init__(self):
        super().__init__("unavailable","Selected native Host catalog unavailable; no Python fallback")

class NativeCatalog:
    def __init__(self,binary:Path,sha256:str):
        # Local explicit launch configuration, not a remotely callable route.
        if sys.platform!="linux" or not isinstance(sha256,str) or not re.fullmatch(r"[0-9a-f]{64}",sha256):
            raise NativeCatalogUnavailable()
        binary=Path(binary)
        if not binary.is_absolute() or binary.is_symlink():
            raise NativeCatalogUnavailable()
        try:
            fd=os.open(binary,os.O_RDONLY|os.O_NOFOLLOW|os.O_NONBLOCK|os.O_CLOEXEC)
            with os.fdopen(fd,"rb") as stream:
                st=os.fstat(stream.fileno())
                if not stat.S_ISREG(st.st_mode) or not 0<st.st_size<=MAX_BINARY:
                    raise NativeCatalogUnavailable()
                data=stream.read(MAX_BINARY+1)
            if len(data)!=st.st_size or hashlib.sha256(data).hexdigest()!=sha256:
                raise NativeCatalogUnavailable()
        except OSError as exc:
            raise NativeCatalogUnavailable() from exc
        self.binary=data
        self.digest=sha256

    @classmethod
    def configured(cls,binary,sha256):
        if binary is None and sha256 is None:return None
        if binary is None or sha256 is None:raise NativeCatalogUnavailable()
        return cls(binary,sha256)

    def _run(self,raw):
        # Execute exactly preflighted bytes of a trusted local binary,
        # with no inherited secrets, module paths or broad descriptor set.
        import fcntl
        fd=None
        try:
            fd=os.memfd_create("talyx-host-catalog",os.MFD_CLOEXEC|os.MFD_ALLOW_SEALING)
            with os.fdopen(os.dup(fd),"wb") as stream:
                stream.write(self.binary);stream.flush()
            os.fchmod(fd,0o500)
            seals=(getattr(fcntl,"F_SEAL_WRITE",0x0008)|getattr(fcntl,"F_SEAL_GROW",0x0004)|
                   getattr(fcntl,"F_SEAL_SHRINK",0x0002)|getattr(fcntl,"F_SEAL_SEAL",0x0001))
            fcntl.fcntl(fd,getattr(fcntl,"F_ADD_SEALS",1033),seals)
            if fcntl.fcntl(fd,getattr(fcntl,"F_GET_SEALS",1034))&seals!=seals:
                raise NativeCatalogUnavailable()
            return subprocess.run([f"/proc/self/fd/{fd}"],input=raw,capture_output=True,pass_fds=(fd,),
                                  cwd="/tmp",env={"LANG":"C.UTF-8"},timeout=8,check=False)
        except (OSError,AttributeError,subprocess.TimeoutExpired) as exc:
            raise NativeCatalogUnavailable() from exc
        finally:
            if fd is not None:os.close(fd)

    def request(self,operation,payload):
        try:
            # No sorting: original manifest order is meaningful in later
            # dependencies and extension delivery. Standard finite JSON only.
            raw=json.dumps({"version":1,"operation":operation,"payload":payload},
                           ensure_ascii=True,separators=(",",":"),allow_nan=False).encode("ascii")
            if not 0<len(raw)<=MAX_MESSAGE:raise NativeCatalogUnavailable()
            result=self._run(raw)
            if result.returncode or not 0<len(result.stdout)<=MAX_MESSAGE:
                raise NativeCatalogUnavailable()
            response=json.loads(result.stdout)
        except (ValueError,OverflowError,UnicodeError,RecursionError) as exc:
            raise NativeCatalogUnavailable() from exc
        if (not isinstance(response,dict) or set(response)!={"version","requestSha256","result"}
            or type(response["version"]) is not int or response["version"]!=1
            or response["requestSha256"]!=hashlib.sha256(raw).hexdigest()):
            raise NativeCatalogUnavailable()
        # Diagnostic identity only, no file paths, manifests, contracts,
        # credentials, URLs or raw user profile metadata.
        log.debug("native catalog %s request SHA256=%s binary=%s",operation,response["requestSha256"],self.digest)
        return response["result"]

    def discover(self,official:Path,installed:Path):
        roots={"official":official,"installed":installed}
        data=self.request("discover",{"officialRoot":str(official.absolute()),"installedRoot":str(installed.absolute())})
        if not isinstance(data,list) or len(data)>MAX_MODULES:raise NativeCatalogUnavailable()
        ordered=[];prior=None
        for item in data:
            if not isinstance(item,dict) or set(item)!={"source","directory"}:
                raise NativeCatalogUnavailable()
            source,name=item["source"],item["directory"]
            if not isinstance(source,str) or source not in roots or not isinstance(name,str) or not name or name.startswith(".") or "/" in name or "\x00" in name:
                raise NativeCatalogUnavailable()
            key=(0 if source=="official" else 1,name)
            if prior is not None and key<=prior:raise NativeCatalogUnavailable()
            prior=key;ordered.append((source,roots[source]/name))
        return ordered

    def decode_json(self,text):
        result=self.request("decode-json",{"text":text})
        if isinstance(result,dict) and result.get("parsed") is True and set(result)=={"parsed","value"}:
            return result["value"]
        if result=={"parsed":False}:
            # Preserve exact legacy malformed-JSON exception for ordinary
            # invalid files. Python result is never used as a success path.
            json.loads(text)
            raise ValueError("Native catalog parser does not support this non-standard or over-complex JSON")
        raise NativeCatalogUnavailable()

    def projection(self,operation,payload):
        value=self.request(operation,payload)
        if not isinstance(value,list) or any(not isinstance(item,dict) for item in value):
            raise NativeCatalogUnavailable()
        return value


    def dependency_check(self,module_id,requires,require_enabled,modules):
        result=self.request("check-dependencies",{
            "moduleId":module_id,"requires":requires,"requireEnabled":require_enabled,"modules":modules})
        if result=={"kind":"ok"}:
            return result
        if not isinstance(result,dict):
            raise NativeCatalogUnavailable()
        if set(result)=={"kind","ids"} and result["kind"]=="missing":
            ids=result["ids"]
            if isinstance(ids,list) and ids and all(isinstance(v,str) for v in ids) and len(ids)==len(set(ids)):
                return result
        if set(result)=={"kind","dep"} and result["kind"]=="cycle" and isinstance(result["dep"],str) and result["dep"]:
            return result
        raise NativeCatalogUnavailable()

    def dependents(self,module_id,modules):
        result=self.request("dependents",{"moduleId":module_id,"modules":modules})
        if not isinstance(result,list) or any(not isinstance(v,str) for v in result) or result!=sorted(set(result)):
            raise NativeCatalogUnavailable()
        return result


    def validate_manifest(self,manifest,schema_path:Path) -> bool:
        # Rust embeds the repository's only supported full schema. A stale
        # binary/schema pair is unavailable, never accepted via Python.
        try:sha256=hashlib.sha256(schema_path.read_bytes()).hexdigest()
        except OSError as exc:raise NativeCatalogUnavailable() from exc
        result=self.request("validate-manifest-v5",{"manifest":manifest,"schemaSha256":sha256})
        if (not isinstance(result,dict) or set(result)!={"valid","schemaSha256"}
            or result["schemaSha256"]!=sha256 or type(result["valid"]) is not bool):
            raise NativeCatalogUnavailable()
        return result["valid"]

    def contract_identity(self,contract,module_id:str) -> str:
        result=self.request("contract-identity",{"contract":contract,"moduleId":module_id})
        if (not isinstance(result,dict) or set(result)!={"kind"}
            or result["kind"] not in ("ok","not-object","module-mismatch")):
            raise NativeCatalogUnavailable()
        return result["kind"]

    def route_selection(self,capability,kind,declarations):
        result=self.request("route-selection",{"capability":capability,"kind":kind,"declarations":declarations})
        if (not isinstance(result,dict) or set(result)!={"kind"}
            or result["kind"] not in ("platform-event","platform-call","platform-stream","platform-missing",
                "implementation","module-call","module-event","module-stream","missing-action","missing-stream","missing-module")):
            raise NativeCatalogUnavailable()
        return result["kind"]
