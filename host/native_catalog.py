"""Explicit local Rust read-only Host catalog backend.

Original Python v5 schema/guide/locale/preview/contract validation, module
registration, process registry, permissions and mutation paths remain the
authority. The selected native backend receives only catalog facts/JSON
or the two configured discovery roots; no worker code or credentials.
"""
from __future__ import annotations

from contextlib import contextmanager
import hashlib
import json
import os
from pathlib import Path
import re
import stat
import subprocess
import sys
import logging
import math
import select
import struct
import threading
import time

from talyx_sdk.errors import ContractError

MAX_MESSAGE=64*1024*1024
MAX_BINARY=32*1024*1024
MAX_MODULES=4096
REQUEST_TIMEOUT=8.0
FRAME_HEADER=struct.Struct(">QI")
MAX_SEQUENCE=(1<<64)-1
log=logging.getLogger("talyx.catalog.native")

class NativeCatalogUnavailable(ContractError):
    def __init__(self):
        super().__init__("unavailable","Selected native Host catalog unavailable; no Python fallback")

class NativeCatalog:
    def __init__(self,binary:Path,sha256:str,*,persistent:bool=False):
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
        self.persistent=bool(persistent)
        self._lock=threading.Lock()
        self._child=None
        self._closed=False
        self._broken=False
        self._sequence=0

    @classmethod
    def configured(cls,binary,sha256,*,persistent=False):
        if binary is None and sha256 is None and not persistent:return None
        if binary is None or sha256 is None:raise NativeCatalogUnavailable()
        return cls(binary,sha256,persistent=persistent)

    @contextmanager
    def _sealed(self):
        # Execute only these exact preflighted bytes. Only the executable
        # descriptor is extra, and it is irrevocably sealed.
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
            yield fd
        except (OSError,AttributeError) as exc:
            raise NativeCatalogUnavailable() from exc
        finally:
            if fd is not None:os.close(fd)

    def _run(self,raw):
        # Original one-shot transport.
        try:
            with self._sealed() as fd:
                return subprocess.run([f"/proc/self/fd/{fd}"],input=raw,capture_output=True,pass_fds=(fd,),
                                      cwd="/tmp",env={"LANG":"C.UTF-8"},timeout=REQUEST_TIMEOUT,check=False)
        except (OSError,AttributeError,subprocess.TimeoutExpired) as exc:
            raise NativeCatalogUnavailable() from exc

    def _stop_locked(self):
        child=self._child
        if child is None:return
        # Pure/read-only owned child: no transaction is lost.
        try:
            if child.poll() is None:child.kill()
        except ProcessLookupError:pass
        for stream in (child.stdin,child.stdout):
            if stream is not None:
                try:stream.close()
                except OSError:pass
        try:
            child.wait(timeout=1)
            self._child=None
        except subprocess.TimeoutExpired:
            # No reuse. Retain ownership for another cleanup attempt.
            log.warning("Selected native catalog child did not exit after termination")

    def _start_locked(self):
        if self._closed or self._broken:raise NativeCatalogUnavailable()
        if self._child is not None:
            if self._child.poll() is not None:
                self._broken=True;self._stop_locked()
                raise NativeCatalogUnavailable()
            return
        try:
            with self._sealed() as fd:
                self._child=subprocess.Popen([f"/proc/self/fd/{fd}","--serve-private",str(os.getpid())],
                    stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,
                    bufsize=0,close_fds=True,pass_fds=(fd,),cwd="/tmp",env={"LANG":"C.UTF-8"})
            os.set_blocking(self._child.stdin.fileno(),False)
            os.set_blocking(self._child.stdout.fileno(),False)
        except (OSError,AttributeError,NativeCatalogUnavailable) as exc:
            self._broken=True;self._stop_locked()
            raise NativeCatalogUnavailable() from exc

    def start(self):
        # Host.start calls this from owning thread before worker requests.
        # Direct pure test clients may open lazily.
        if self.persistent:
            with self._lock:self._start_locked()

    def close(self):
        if not self.persistent:return
        # Stop accepting work. The active pipe poll notices closure within
        # 100ms. No lock-free PID signaling or new request races.
        self._closed=True
        with self._lock:self._stop_locked()

    def _wait_pipe(self,fd,mask,deadline):
        poll=select.poll();poll.register(fd,mask)
        while True:
            remaining=deadline-time.monotonic()
            if self._closed or remaining<=0:raise NativeCatalogUnavailable()
            if poll.poll(max(1,math.ceil(min(remaining,.1)*1000))):return

    def _write(self,fd,data,deadline):
        view=memoryview(data)
        while view:
            self._wait_pipe(fd,select.POLLOUT,deadline)
            try:written=os.write(fd,view)
            except (BlockingIOError,InterruptedError):continue
            if written<=0:raise NativeCatalogUnavailable()
            view=view[written:]

    def _read(self,fd,length,deadline):
        data=bytearray()
        while len(data)<length:
            self._wait_pipe(fd,select.POLLIN,deadline)
            try:chunk=os.read(fd,min(length-len(data),128*1024))
            except (BlockingIOError,InterruptedError):continue
            if not chunk:raise NativeCatalogUnavailable()
            data.extend(chunk)
        return data

    @staticmethod
    def _unique_object(pairs):
        value={}
        for key,item in pairs:
            if key in value:raise ValueError("Duplicate native response key")
            value[key]=item
        return value

    @staticmethod
    def _bad_constant(_):
        raise ValueError("Invalid native response constant")

    def _persistent_exchange(self,raw):
        deadline=time.monotonic()+REQUEST_TIMEOUT
        if self._closed or not self._lock.acquire(timeout=REQUEST_TIMEOUT):
            raise NativeCatalogUnavailable()
        try:
            reject=False
            try:
                self._start_locked()
                if self._sequence>=MAX_SEQUENCE or self._closed:raise NativeCatalogUnavailable()
                self._sequence+=1;sequence=self._sequence
                outfd=self._child.stdin.fileno();infd=self._child.stdout.fileno()
                self._write(outfd,FRAME_HEADER.pack(sequence,len(raw)),deadline)
                self._write(outfd,raw,deadline)
                reply_sequence,length=FRAME_HEADER.unpack(self._read(infd,FRAME_HEADER.size,deadline))
                if reply_sequence!=sequence or not 0<length<=MAX_MESSAGE:raise NativeCatalogUnavailable()
                response=json.loads(self._read(infd,length,deadline),
                    object_pairs_hook=self._unique_object,parse_constant=self._bad_constant)
                if (not isinstance(response,dict) or type(response.get("version")) is not int
                    or response["version"]!=1 or response.get("requestSha256")!=hashlib.sha256(raw).hexdigest()
                    or time.monotonic()>deadline or self._closed):raise NativeCatalogUnavailable()
                keys=set(response)
                if keys=={"version","requestSha256","rejected"} and response["rejected"] is True:
                    reject=True
                elif keys!={"version","requestSha256","result"}:raise NativeCatalogUnavailable()
                if self._child.poll() is not None:raise NativeCatalogUnavailable()
            except (OSError,ValueError,OverflowError,UnicodeError,RecursionError,struct.error,NativeCatalogUnavailable) as exc:
                # Wire/identity/deadline/child failure is terminal for this
                # Host lifetime. No implicit respawn or alternate backend.
                self._broken=True;self._stop_locked()
                raise NativeCatalogUnavailable() from exc
            # Bound rejection is an operation refusal, not wire corruption.
            if reject:raise NativeCatalogUnavailable()
            return response
        finally:
            self._lock.release()

    def request(self,operation,payload):
        try:
            # No sorting: original manifest order is meaningful in later
            # dependencies and extension delivery. Standard finite JSON only.
            raw=json.dumps({"version":1,"operation":operation,"payload":payload},
                           ensure_ascii=True,separators=(",",":"),allow_nan=False).encode("ascii")
            if not 0<len(raw)<=MAX_MESSAGE:raise NativeCatalogUnavailable()
            if self.persistent:
                response=self._persistent_exchange(raw)
            else:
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

    def ai_tool_projection(self,schemas,definitions):
        # Only static AI-visible input/output schemas selected by original
        # Python filtering and their public shared definitions. Slots bind
        # the ordered return to the original visible inventory.
        result=self.request("ai-tool-projection",{"schemas":schemas,"definitions":definitions})
        if not isinstance(result,list) or len(result)!=len(schemas):raise NativeCatalogUnavailable()
        for index,row in enumerate(result):
            if (not isinstance(row,dict) or set(row)!={"index","input","summaryPaths"}
                or type(row["index"]) is not int or row["index"]!=index
                or not isinstance(row["input"],dict) or not isinstance(row["summaryPaths"],list)):
                raise NativeCatalogUnavailable()
            paths=row["summaryPaths"]
            if (any(not isinstance(path,list) or any(not isinstance(key,str) for key in path) for path in paths)
                or paths!=[list(path) for path in sorted(set(map(tuple,paths)))]):
                raise NativeCatalogUnavailable()
        return result

    def ai_output_fields(self,output,definitions):
        result=self.request("ai-output-fields",{"output":output,"definitions":definitions})
        if (not isinstance(result,list) or any(not isinstance(row,dict)
            or set(row)!={"name","type","unit"} or not isinstance(row["name"],str)
            or not isinstance(row["type"],str) for row in result)
            or len({row["name"] for row in result})!=len(result)):
            raise NativeCatalogUnavailable()
        return result

    def zip_member(self,member,case):
        result=self.request("zip-member",{"member":member,"case":case})
        if not isinstance(result,dict):raise NativeCatalogUnavailable()
        kind=result.get("kind")
        if kind=="ok" and set(result)=={"kind","relative"} and isinstance(result["relative"],str):
            return result
        if kind in ("outside","invalid-name","empty-path","reserved","unsupported") and set(result)=={"kind"}:
            return result
        raise NativeCatalogUnavailable()

    def zip_scan(self,count,max_files,entries):
        result=self.request("zip-scan",{"count":count,"maxFiles":max_files,"entries":entries})
        if result=={"kind":"too-many"} and count>max_files:return result
        if (count>max_files or not isinstance(result,dict) or set(result)!={"kind","plans","declaredTotal"}
            or result["kind"]!="scan" or not isinstance(result["plans"],list) or len(result["plans"])>count):
            raise NativeCatalogUnavailable()
        plans=result["plans"];terminal=False
        for index,entry in enumerate(plans):
            if terminal or not isinstance(entry,dict) or type(entry.get("index")) is not int or entry["index"]!=index:
                raise NativeCatalogUnavailable()
            kind=entry.get("kind")
            if kind in ("ok","duplicate","case-collision"):
                if set(entry)!={"index","kind","relative"} or not isinstance(entry["relative"],str):
                    raise NativeCatalogUnavailable()
            elif kind in ("skip","symlink","outside","invalid-name","empty-path","reserved","unsupported"):
                if set(entry)!={"index","kind"}:raise NativeCatalogUnavailable()
            else:raise NativeCatalogUnavailable()
            terminal=kind not in ("ok","skip")
        total=result["declaredTotal"]
        if terminal:
            if total is not None:raise NativeCatalogUnavailable()
        elif len(plans)!=count or (total is not None and (type(total) is not int or total<0)):
            raise NativeCatalogUnavailable()
        return result

    def check_ready(self,contract,ready):
        # Explicit canonical projection only: no routes, worker implementation
        # metadata, endpoint/PID, tokens, other body fields or private values.
        if not isinstance(contract,dict) or not isinstance(ready,dict):
            raise NativeCatalogUnavailable()
        def facts(source,declared):
            result={}
            for kind in ("actions","streams"):
                value=source.get(kind,{}) if declared else source.get(kind)
                if not isinstance(value,dict if declared else list) or any(not isinstance(k,str) for k in value):
                    raise NativeCatalogUnavailable()
                result[kind]=sorted(set(value))
            changes=source.get("changes",False)
            if type(changes) is not bool:
                raise NativeCatalogUnavailable()
            result["changes"]=changes
            for kind in ("deleteWorkspace","migration"):
                value=source.get(kind,False)
                if not declared and type(value) is not bool:
                    raise NativeCatalogUnavailable()
                result[kind]=bool(value)
            return result
        result=self.request("check-ready",{"declared":facts(contract,True),"served":facts(ready,False)})
        if (not isinstance(result,dict) or set(result)!={"problems"}
                or not isinstance(result["problems"],list) or any(not isinstance(v,str) for v in result["problems"])):
            raise NativeCatalogUnavailable()
        return result["problems"]

    def compare_package_versions(self,candidate,existing):
        if not isinstance(candidate,str) or not isinstance(existing,str):
            raise NativeCatalogUnavailable()
        # Preserve Python strip/lstrip precisely, including Unicode spaces and
        # multiple v/V prefixes; only normalized version facts go over IPC.
        result=self.request("compare-package-versions",{
            "candidate":candidate.strip().lstrip("vV"),
            "existing":existing.strip().lstrip("vV")})
        if (isinstance(result,dict) and set(result)=={"kind","order"} and result["kind"]=="ok"
                and type(result["order"]) is int and result["order"] in (-1,0,1)):
            return result
        if (isinstance(result,dict) and set(result)=={"kind","operand"} and result["kind"]=="invalid"
                and result["operand"] in ("candidate","existing")):
            return result
        raise NativeCatalogUnavailable()
