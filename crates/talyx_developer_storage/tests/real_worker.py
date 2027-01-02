"""Original authenticated Developer source CAS/save and immutable checkpoint
writer comparison on disposable sources, including real Host restart."""
from __future__ import annotations
import asyncio
import hashlib
import json
import os
import sys
import tempfile
from pathlib import Path

from talyx_sdk import ContractError
from modules.developer.backend.documents.checkpoints import digest
from tests.platform.harness import REPO,running

PATH="TALYX_DEVELOPER_STORAGE_NATIVE"
HASH="TALYX_DEVELOPER_STORAGE_NATIVE_SHA256"
GATE="TALYX_DEVELOPER_STORAGE_DISPOSABLE"

def mode(lib=None):
    if lib:os.environ[PATH]=str(lib);os.environ[HASH]=hashlib.sha256(lib.read_bytes()).hexdigest();os.environ[GATE]="yes"
    else:
        for key in (PATH,HASH,GATE):os.environ.pop(key,None)

async def run_mode(root,lib=None):
    root.mkdir();mode(lib);project=root/"project";project.mkdir()
    source=project/"a.py";source.write_bytes(b"\xef\xbb\xbfalpha\r\n")
    before=source.read_bytes();data=root/"data";user=root/"user";steps=[]
    async with running(root,official_root=REPO/"modules",only={"developer"},wait=("developer",),data_dir=data,user_dir=user) as host:
        ws=await host.workspace("Original native storage fixture")
        async def call(name,value):return await host.call("developer."+name,value,workspace=ws)
        opened=await call("documents.open",{"source":{"kind":"file","uri":source.as_uri()}})
        id=opened["documentId"]
        changed=await call("documents.edit",{"documentId":id,"expectedVersion":opened["version"],"content":"新😀\r\n"})
        saved=await call("documents.save",{"documentId":id,"expectedVersion":changed["version"]})
        assert saved["status"]=="saved" and source.read_bytes()=="新😀\r\n".encode()
        assert any("Native Developer storage loaded ABI 5" in line for line in host.process("developer").output)==bool(lib)
        state=await call("documents.read",{"documentId":id,"full":True})
        assert state["sourceVersion"]==hashlib.sha256(source.read_bytes()).hexdigest()
        steps.append((state["version"],state["sourceVersion"],state["content"],source.read_bytes().hex()))
        request={"submissionId":"fixed-fixture","documents":[{"documentId":id,"expectedVersion":state["version"]}]}
        cp=await call("documents.create_checkpoint",request)
        assert await call("documents.create_checkpoint",request)==cp
        ref=cp["checkpoint"];key=cp["documents"][0]["sourceKey"]
        paths=list(data.rglob(ref["checkpointId"]+".json"))
        assert len(paths)==1
        fixed=json.loads(paths[0].read_text());assert digest(fixed["documents"])==ref["digest"]
        steps.append((fixed["documents"][0]["content"],fixed["documents"][0]["sourceVersion"]))
        local=await call("documents.edit",{"documentId":id,"expectedVersion":state["version"],"content":"new draft\n"})
        # Explicit original restore resolution preserves the current draft in
        # another original immutable checkpoint before replacing it.
        restored=await call("documents.restore_checkpoint",{"checkpoint":ref,"sourceKeys":[key],"resolutions":[
            {"sourceKey":key,"expectedVersion":local["version"],"expectedSourceVersion":state["sourceVersion"]}]})
        result=restored["documents"][0];assert result["status"]=="restored" and result["preservedCheckpoint"]
        preserved=await call("documents.read_checkpoint",{"checkpoint":result["preservedCheckpoint"]})
        saved_draft=await call("documents.read_checkpoint",{"checkpoint":result["preservedCheckpoint"],"sourceKey":preserved["documents"][0]["sourceKey"]})
        assert saved_draft["content"]=="new draft\n"
        steps.append((result["status"],saved_draft["content"]))
        state=await call("documents.read",{"documentId":id,"full":True})
        assert state["content"]=="新😀\r\n"
        candidate=await call("documents.edit",{"documentId":id,"expectedVersion":state["version"],"content":"candidate must not overwrite external\n"})
        source.write_bytes(b"late external")
        stale=await call("documents.save",{"documentId":id,"expectedVersion":candidate["version"]})
        # Original save may detect the new source at the worker watcher or
        # direct CAS. In either case it may never overwrite external bytes.
        assert stale["status"]=="conflict" and source.read_bytes()==b"late external"
        steps.append(source.read_bytes().hex())
    async with running(root,official_root=REPO/"modules",only={"developer"},wait=("developer",),data_dir=data,user_dir=user) as host:
        ws=await host.workspace("Restart fixture")
        async def call(name,value):return await host.call("developer."+name,value,workspace=ws)
        captured=await call("documents.read_checkpoint",{"checkpoint":ref,"sourceKey":key})
        assert captured["content"]=="新😀\r\n"
        fresh=await call("documents.open",{"source":{"kind":"file","uri":source.as_uri()}})
        state=await call("documents.read",{"documentId":fresh["documentId"],"full":True})
        assert state["conflict"] and state["content"]=="candidate must not overwrite external\n"
        versions=await call("documents.read_versions",{"documentId":fresh["documentId"]})
        await call("documents.resolve",{"documentId":fresh["documentId"],"mode":"external","expectedVersion":versions["version"],"expectedSourceVersion":versions["sourceVersion"]})
        state=await call("documents.read",{"documentId":fresh["documentId"],"full":True})
        edited=await call("documents.edit",{"documentId":fresh["documentId"],"expectedVersion":state["version"],"content":"after restart\n"})
        saved=await call("documents.save",{"documentId":fresh["documentId"],"expectedVersion":edited["version"]})
        assert saved["status"]=="saved" and source.read_bytes()==b"after restart\n"
        assert any("Native Developer storage loaded ABI 5" in line for line in host.process("developer").output)==bool(lib)
        again=await call("documents.create_checkpoint",{"submissionId":"after-restart","documents":[{"documentId":fresh["documentId"],"expectedVersion":saved["version"]}]})
        fixed=await call("documents.read_checkpoint",{"checkpoint":again["checkpoint"],"sourceKey":again["documents"][0]["sourceKey"]})
        assert fixed["content"]=="after restart\n"
        steps.append((captured["content"],fixed["content"],source.read_bytes().hex()))
    return steps

async def main(root,lib):
    old=await run_mode(root/"original")
    new=await run_mode(root/"native",lib)
    assert old==new,(old,new)
    print(json.dumps({"actualOriginalNativeExact":True,"comparedStatesAndSourceBytes":len(new),"originalAuthorizationAndLocks":True,
                      "sameDigestAndCheckpointContent":True,"actualRestorePreservedPreviousInput":True,"actualHostRestart":True,"nativeLoaderVerified":True}))

if __name__=="__main__":
    with tempfile.TemporaryDirectory(prefix="talyx-developer-real-source-storage-") as temp:
        asyncio.run(main(Path(temp),Path(sys.argv[1]).resolve()))
