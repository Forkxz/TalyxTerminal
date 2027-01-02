"""Genuine original Host/Developer listing lifecycle; only disposable local files."""
from __future__ import annotations
import asyncio
import hashlib
import json
import os
import sys
import tempfile
from pathlib import Path

from talyx_sdk import ContractError
from tests.platform.harness import REPO, running

PATH="TALYX_DEVELOPER_STORAGE_NATIVE"
HASH="TALYX_DEVELOPER_STORAGE_NATIVE_SHA256"
GATE="TALYX_DEVELOPER_STORAGE_DISPOSABLE"

def mode(lib=None):
    if lib:
        os.environ[PATH] = str(lib)
        os.environ[HASH] = hashlib.sha256(lib.read_bytes()).hexdigest()
        os.environ[GATE] = "yes"
    else:
        for key in (PATH,HASH,GATE):
            os.environ.pop(key,None)

async def run_mode(root, lib=None):
    root.mkdir(); mode(lib)
    folder=root/"project"; folder.mkdir()
    subdir=folder/"nested"; subdir.mkdir()
    source=folder/"main.py"; source.write_bytes(b"original\r\n")
    (folder/"talyx.module.json").write_text('{"name":" Fixture Name "}', encoding="utf8")
    data=root/"data"; user=root/"user"
    calls=0; outcomes=[]
    async with running(root, official_root=REPO/"modules", only={"developer"}, wait=("developer",), data_dir=data, user_dir=user) as host:
        workspace=await host.workspace("Disposable project lifecycle")
        async def call(action, payload):
            nonlocal calls
            calls+=1
            return await host.call("developer."+action, payload, workspace=workspace)
        assert (await call("projects.list",{}))["projects"]==[]
        initial=await call("projects.open",{"directory":str(folder)})
        assert initial["name"]=="Fixture Name" and initial["status"]=="available"
        assert any("Native Developer storage loaded ABI 6" in line for line in host.process("developer").output)==bool(lib)
        nested=await call("projects.open",{"directory":str(subdir),"name":"Ignore"})
        assert nested==initial
        current=await call("projects.open",{"directory":str(folder),"name":"Renamed"})
        assert current["projectId"]==initial["projectId"] and current["name"]=="Renamed"
        outcomes.append((initial["name"],nested["name"],current["name"],current["status"]))
        request={"projectId":current["projectId"],"mode":"forget","expectedRootUri":current["rootUri"],"rootIdentity":current["rootIdentity"]}
        opened=await call("documents.open",{"source":{"kind":"file","uri":source.as_uri(),"projectId":current["projectId"]}})
        edited=await call("documents.edit",{"documentId":opened["documentId"],"expectedVersion":opened["version"],"content":"user fixture\r\n"})
        try:
            await call("projects.remove",request)
        except ContractError as error:
            assert error.code=="conflict"
        else:
            raise AssertionError("Dirty original buffer allowed forget")
        assert source.read_bytes()==b"original\r\n"
        saved=await call("documents.save",{"documentId":opened["documentId"],"expectedVersion":edited["version"]})
        assert saved["status"]=="saved" and source.read_bytes()==b"user fixture\r\n"
        try:
            await call("projects.remove",{**request,"rootIdentity":"stale-fixture"})
        except ContractError as error:
            assert error.code=="conflict"
        else:
            raise AssertionError("Stale root identity allowed forget")
        assert (await call("projects.list",{}))["projects"]==[current]
        receipt=await call("projects.remove",request)
        assert receipt=={"projectId":current["projectId"],"mode":"forget","removed":True}
        assert (await call("projects.list",{}))["projects"]==[]
        assert source.read_bytes()==b"user fixture\r\n" and folder.is_dir()
        outcomes.append(("dirty_conflict","stale_conflict",receipt["mode"],source.read_bytes().hex()))
        assert set(host.host.supervisor.processes)=={"developer"}
    async with running(root,official_root=REPO/"modules",only={"developer"},wait=("developer",),data_dir=data,user_dir=user) as host:
        workspace=await host.workspace("Disposable project lifecycle restart")
        async def call(action,payload):
            nonlocal calls
            calls+=1
            return await host.call("developer."+action,payload,workspace=workspace)
        assert (await call("projects.list",{}))["projects"]==[]
        reopened=await call("projects.open",{"directory":str(folder),"name":"Do not replace removed metadata"})
        assert reopened==current
        assert any("Native Developer storage loaded ABI 6" in line for line in host.process("developer").output)==bool(lib)
        assert (await call("projects.list",{}))["projects"]==[current]
        assert folder.is_dir() and source.read_bytes()==b"user fixture\r\n"
        outcomes.append((reopened["name"],reopened["status"],source.read_bytes().hex()))
    return {"calls":calls,"outcomes":outcomes}

async def main(root,library):
    old=await run_mode(root/"original")
    new=await run_mode(root/"native",library)
    assert old==new,(old,new)
    print(json.dumps({"actualOriginalNativeExact":True,"eachWorker":old,"sameOriginalProjectIdAfterRestart":True,
                      "dirtyAndStaleRefusal":True,"nativeLoaderVerified":True,"sourceDirectoryNeverRemoved":True}))

if __name__=="__main__":
    with tempfile.TemporaryDirectory(prefix="talyx-developer-real-project-") as temp:
        asyncio.run(main(Path(temp),Path(sys.argv[1]).resolve()))
