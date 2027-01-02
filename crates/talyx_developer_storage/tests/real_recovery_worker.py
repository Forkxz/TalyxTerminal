"""Genuine original Host/Developer recovery, save/resolve and restart parity."""
from __future__ import annotations
import asyncio
import hashlib
import json
import os
import sys
import tempfile
from pathlib import Path

from talyx_sdk import ContractError
from tests.platform.harness import REPO,running
PATH="TALYX_DEVELOPER_STORAGE_NATIVE";HASH="TALYX_DEVELOPER_STORAGE_NATIVE_SHA256";GATE="TALYX_DEVELOPER_STORAGE_DISPOSABLE"
def mode(lib=None):
    if lib:os.environ[PATH]=str(lib);os.environ[HASH]=hashlib.sha256(lib.read_bytes()).hexdigest();os.environ[GATE]="yes"
    else:
        for key in (PATH,HASH,GATE):os.environ.pop(key,None)
async def run_mode(root,lib=None):
    root.mkdir();mode(lib)
    folder=root/"project";folder.mkdir()
    source=folder/"a.py";source.write_bytes(b"base\r\n")
    sibling=folder/"sibling.txt";sibling.write_text("sibling sentinel")
    data=root/"data";user=root/"user";calls=0;outcomes=[]
    async with running(root,official_root=REPO/"modules",only={"developer"},wait=("developer",),data_dir=data,user_dir=user) as host:
        workspace=await host.workspace("Disposable recovery lifecycle")
        async def call(action,payload):
            nonlocal calls
            calls+=1
            return await host.call("developer."+action,payload,workspace=workspace)
        async def refuse(action,payload,expected):
            try:await call(action,payload)
            except ContractError as error:
                assert error.code==expected,(error.code,expected)
                return (error.code,error.message)
            raise AssertionError(expected)
        opened=await call("documents.open",{"source":{"kind":"file","uri":source.as_uri()}})
        id=opened["documentId"]
        assert any("Native Developer storage loaded ABI 7" in line for line in host.process("developer").output)==bool(lib)
        clean=await call("documents.save",{"documentId":id,"expectedVersion":opened["version"]})
        assert clean["status"]=="clean"
        draft=await call("documents.edit",{"documentId":id,"expectedVersion":opened["version"],"content":"mine\r\n"})
        recovery=list(data.rglob(id.split(":")[1]+".json"))
        assert len(recovery)==1
        recovery=recovery[0]
        draft_bytes=recovery.read_bytes()
        assert json.loads(draft_bytes)["content"]=="mine\r\n"
        outcomes.append(await refuse("documents.save",{"documentId":id,"expectedVersion":opened["version"]},"conflict"))
        assert recovery.read_bytes()==draft_bytes and source.read_bytes()==b"base\r\n"
        source.write_bytes(b"external\r\n")
        saved=await call("documents.save",{"documentId":id,"expectedVersion":draft["version"]})
        assert saved["status"]=="conflict" and source.read_bytes()==b"external\r\n"
        compared=await call("documents.read_versions",{"documentId":id})
        outcomes.append(await refuse("documents.resolve",{"documentId":id,"mode":"mine","expectedVersion":compared["version"],"expectedSourceVersion":"stale-fixture"},"conflict"))
        kept=await call("documents.resolve",{"documentId":id,"mode":"mine","expectedVersion":compared["version"],"expectedSourceVersion":compared["sourceVersion"]})
        mine=await call("documents.read",{"documentId":id,"full":True})
        assert mine["content"]=="mine\r\n" and mine["dirty"] and not mine["conflict"]
        persisted=await call("documents.save",{"documentId":id,"expectedVersion":kept["version"]})
        assert persisted["status"]=="saved" and source.read_bytes()==b"mine\r\n" and not recovery.exists()
        draft=await call("documents.edit",{"documentId":id,"expectedVersion":kept["version"],"content":"pending after restart"})
        pending=recovery.read_bytes()
        outcomes.append((clean["status"],saved["status"],mine["content"],persisted["status"],source.read_bytes().hex()))
    async with running(root,official_root=REPO/"modules",only={"developer"},wait=("developer",),data_dir=data,user_dir=user) as host:
        workspace=await host.workspace("Disposable recovery restart")
        async def call(action,payload):
            nonlocal calls
            calls+=1
            return await host.call("developer."+action,payload,workspace=workspace)
        resumed=await call("documents.read",{"documentId":id,"full":True})
        assert any("Native Developer storage loaded ABI 7" in line for line in host.process("developer").output)==bool(lib)
        assert resumed["documentId"]==id and resumed["version"]==draft["version"]
        assert resumed["content"]=="pending after restart" and resumed["dirty"] and recovery.read_bytes()==pending
        source.write_bytes(b"external after restart\r\n")
        fresh=await call("documents.read_source",{"source":resumed["source"],"full":True})
        assert fresh["dirty"] and fresh["conflict"] and fresh["documentId"]==id
        compared=await call("documents.read_versions",{"documentId":id})
        taken=await call("documents.resolve",{"documentId":id,"mode":"external","expectedVersion":compared["version"],"expectedSourceVersion":compared["sourceVersion"]})
        final=await call("documents.read",{"documentId":id,"full":True})
        assert final["content"]=="external after restart\r\n" and not final["dirty"] and not final["conflict"]
        assert final["version"]==taken["version"] and not recovery.exists()
        assert sibling.read_text()=="sibling sentinel" and source.read_bytes()==b"external after restart\r\n"
        outcomes.append((resumed["content"],fresh["conflict"],final["content"],final["dirty"],final["sourceVersion"]))
    return {"calls":calls,"outcomes":outcomes}
async def main(root,lib):
    original=await run_mode(root/"original")
    native=await run_mode(root/"native",lib)
    assert original==native,(original,native)
    print(json.dumps({"actualOriginalNativeExact":True,"eachWorker":native,"recoveryBytesPreservedAcrossHostRestart":True,
                      "sourceCASAndStaleRefusal":True,"originalRecoveryCleanRemoval":True,"siblingUntouched":True}))
if __name__=="__main__":
    with tempfile.TemporaryDirectory(prefix="talyx-developer-real-recovery-") as temp:
        asyncio.run(main(Path(temp),Path(sys.argv[1]).resolve()))
