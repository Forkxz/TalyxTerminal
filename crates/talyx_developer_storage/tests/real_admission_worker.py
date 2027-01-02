"""Genuine original Host/Developer file and reference buffer admission/restart."""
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
    source=folder/"literal%20.py";source.write_text("first",encoding="utf8")
    refs=root/"reference";refs.mkdir();reference=refs/"guide.md";reference.write_text("read only fixture")
    sibling=refs/"sibling.txt";sibling.write_text("sibling sentinel")
    data=root/"data";user=root/"user"
    calls=0;outcomes=[]
    async with running(root,official_root=REPO/"modules",only={"developer"},wait=("developer",),data_dir=data,user_dir=user) as host:
        ws=await host.workspace("Disposable document admission")
        async def call(action,payload):
            nonlocal calls
            calls+=1
            return await host.call("developer."+action,payload,workspace=ws)
        project=await call("projects.open",{"directory":str(folder)});pid=project["projectId"]
        assert any("Native Developer storage loaded ABI 5" in line for line in host.process("developer").output)==bool(lib)
        request={"source":{"kind":"file","uri":source.as_uri(),"projectId":pid}}
        opened=await call("documents.open",request)
        read=await call("documents.read_source",{**request,"full":True})
        assert read["documentId"]==opened["documentId"] and read["content"]=="first" and read["uri"]==source.as_uri()
        # Clean shared buffer follows actual external source; same ID and version advancement.
        source.write_text("second")
        reloaded=await call("documents.read_source",{**request,"full":True})
        assert reloaded["documentId"]==opened["documentId"] and reloaded["content"]=="second" and reloaded["version"]>=2
        draft=await call("documents.edit",{"documentId":opened["documentId"],"expectedVersion":reloaded["version"],"content":"unsaved fixture"})
        source.rename(folder/"moved.txt")
        dirty=await call("documents.read_source",{**request,"full":True})
        assert dirty["documentId"]==opened["documentId"] and dirty["version"]==draft["version"]
        assert dirty["dirty"] and dirty["conflict"] and dirty["externalState"]=="deleted" and dirty["content"]=="unsaved fixture"
        outcome=(read["content"],reloaded["content"],dirty["content"],dirty["externalState"],dirty["dirty"],dirty["conflict"])
        outcomes.append(outcome)
        async def refuse(action,payload,code):
            try:await call(action,payload)
            except ContractError as e:
                assert e.code==code,(e.code,code);return (e.code,e.message)
            raise AssertionError(code)
        outcomes.append(await refuse("documents.read_source",{"source":{"kind":"file","uri":(folder/"absent.py").as_uri(),"projectId":pid},"full":True},"not_found"))
        outcomes.append(await refuse("documents.read_source",{"source":{"kind":"file","uri":reference.as_uri()},"full":True},"source_unavailable"))
        ref=await call("documents.open",{"source":{"kind":"file","uri":reference.as_uri()},"reference":True})
        ref_read=await call("documents.read",{"documentId":ref["documentId"],"full":True})
        refid=ref_read["source"]["projectId"]
        assert refid.startswith("reference-") and ref_read["readOnly"] and ref_read["content"]=="read only fixture"
        outcomes.append(await refuse("documents.edit",{"documentId":ref_read["documentId"],"expectedVersion":ref_read["version"],"content":"must not write"},"permission_denied"))
        outcomes.append(await refuse("documents.read_source",{"source":{"kind":"file","uri":sibling.as_uri(),"projectId":refid},"full":True},"source_unavailable"))
        assert len((await call("projects.list",{}))["projects"])==1
        assert reference.read_text()=="read only fixture" and sibling.read_text()=="sibling sentinel"
        outcomes.append((ref_read["content"],ref_read["readOnly"]))
    async with running(root,official_root=REPO/"modules",only={"developer"},wait=("developer",),data_dir=data,user_dir=user) as host:
        ws=await host.workspace("Disposable admission restart")
        async def call(action,payload):
            nonlocal calls
            calls+=1
            return await host.call("developer."+action,payload,workspace=ws)
        restored=await call("documents.read_source",{**request,"full":True})
        assert restored["documentId"]==dirty["documentId"] and restored["version"]==dirty["version"]
        assert restored["dirty"] and restored["conflict"] and restored["externalState"]=="deleted" and restored["content"]==dirty["content"]
        restored_ref=await call("documents.read_source",{"source":{"kind":"file","uri":reference.as_uri(),"projectId":refid},"full":True})
        assert restored_ref["source"]["projectId"]==refid and restored_ref["readOnly"] and restored_ref["content"]==ref_read["content"]
        assert any("Native Developer storage loaded ABI 5" in line for line in host.process("developer").output)==bool(lib)
        assert len((await call("projects.list",{}))["projects"])==1
        assert reference.read_text()=="read only fixture" and sibling.read_text()=="sibling sentinel"
        assert (folder/"moved.txt").read_text()=="second"
        outcomes.append((restored["content"],restored["externalState"],restored["dirty"],restored_ref["content"],restored_ref["readOnly"]))
    return {"calls":calls,"outcomes":outcomes}
async def main(root,lib):
    original=await run_mode(root/"original")
    native=await run_mode(root/"native",lib)
    assert original==native,(original,native)
    print(json.dumps({"actualOriginalNativeExact":True,"eachWorker":native,"originalDirtyBufferIdentityAfterHostRestart":True,
                      "referenceIdentityRecreatedAfterHostRestart":True,"nativeLoaderVerified":True,"sourceAndReferenceSentinelsPreserved":True}))
if __name__=="__main__":
    with tempfile.TemporaryDirectory(prefix="talyx-developer-real-admission-") as temp:
        asyncio.run(main(Path(temp),Path(sys.argv[1]).resolve()))
