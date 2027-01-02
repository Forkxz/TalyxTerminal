"""Original public Worker checkpoint workflow, default vs selected Rust ABI8."""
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
from tests.platform.test_processes import restart

PREFIX="TALYX_DEVELOPER_STORAGE_NATIVE"
def configure(lib):
    for key in (PREFIX,PREFIX+"_SHA256","TALYX_DEVELOPER_STORAGE_DISPOSABLE"):
        os.environ.pop(key,None)
    if lib:
        os.environ[PREFIX]=str(lib)
        os.environ[PREFIX+"_SHA256"]=hashlib.sha256(lib.read_bytes()).hexdigest()
        os.environ["TALYX_DEVELOPER_STORAGE_DISPOSABLE"]="yes"

async def exercise(root,lib=None):
    root.mkdir(); configure(lib)
    project=root/"project"; project.mkdir()
    source=project/"main.py"; initial=b"base\r\n";source.write_bytes(initial)
    untouched=project/"sentinel.txt";untouched.write_bytes(b"sentinel")
    data=root/"data";calls=0; results=[]
    async with running(root,official_root=REPO/"modules",only={"developer"},wait=("developer",),data_dir=data,user_dir=root/"user") as host:
        workspace=await host.workspace("Disposable checkpoint lifecycle")
        async def call(action,**payload):
            nonlocal calls
            calls+=1
            return await host.call("developer."+action,payload,workspace=workspace)
        async def reject(code,action,**payload):
            try:
                await call(action,**payload)
            except ContractError as err:
                assert err.code==code,(err.code,code,err.message)
                return (err.code,err.message)
            raise AssertionError(code)
        def observed():
            assert any("Native Developer storage loaded ABI 8" in line for line in host.process("developer").output)==bool(lib)
        observed()
        await call("projects.open",directory=str(project))
        opened=await call("documents.open",source={"kind":"file","uri":source.as_uri()})
        doc=opened["documentId"]
        edited=await call("documents.edit",documentId=doc,expectedVersion=opened["version"],content="checkpoint α\n")
        selection=[{"documentId":doc,"expectedVersion":edited["version"]}]
        fixed=await call("documents.create_checkpoint",submissionId="fixture",documents=selection)
        ref=fixed["checkpoint"];key=fixed["documents"][0]["sourceKey"]
        path=list(data.rglob(ref["checkpointId"]+".json"))
        assert len(path)==1
        path=path[0]; fixed_bytes=path.read_bytes()
        assert (await call("documents.create_checkpoint",submissionId="fixture",documents=selection))==fixed
        results.append(await reject("conflict","documents.create_checkpoint",submissionId="fixture",documents=[{"documentId":doc,"expectedVersion":opened["version"]}]))
        listed=await call("documents.read_checkpoint",checkpoint=ref,sourceKey=key)
        assert (listed["content"],listed["baseContent"])==("checkpoint α\n","base\r\n")
        assert source.read_bytes()==initial
        later=await call("documents.edit",documentId=doc,expectedVersion=edited["version"],content="later β\n")
        conflict=await call("documents.restore_checkpoint",checkpoint=ref)
        assert conflict["documents"][0]["status"]=="conflict"
        assert path.read_bytes()==fixed_bytes and source.read_bytes()==initial
        await restart(host,"developer")
        observed()
        current=await call("documents.read",documentId=doc,full=True)
        assert current["content"]=="later β\n" and current["version"]==later["version"]
        assert path.read_bytes()==fixed_bytes
        conflict=await call("documents.restore_checkpoint",checkpoint=ref)
        assert conflict["documents"][0]["status"]=="conflict"
        restored=await call("documents.restore_checkpoint",checkpoint=ref,resolutions=[{"sourceKey":key,"expectedVersion":current["version"],"expectedSourceVersion":current["sourceVersion"]}])
        outcome=restored["documents"][0]
        assert outcome["status"]=="restored"
        preserved=await call("documents.read_checkpoint",checkpoint=outcome["preservedCheckpoint"],sourceKey=key)
        assert preserved["content"]=="later β\n"
        unchanged=await call("documents.restore_checkpoint",checkpoint=ref)
        assert unchanged["documents"][0]["status"]=="unchanged"
        assert source.read_bytes()==initial and untouched.read_bytes()==b"sentinel"
        assert path.read_bytes()==fixed_bytes
        results.extend([conflict["documents"][0]["status"],outcome["status"],unchanged["documents"][0]["status"],preserved["content"]])
        results.append(await reject("checkpoint_damaged","documents.read_checkpoint",checkpoint={**ref,"digest":"0"*64}))
        results.append(await reject("source_unavailable","documents.read_checkpoint",checkpoint=ref,sourceKey="f"*64))
    return {"calls":calls,"outcomes":results,"originalSourceUnchanged":True,"checkpointExactAcrossRestart":True,"preservedLaterBuffer":True}
async def main(root,lib):
    original=await exercise(root/"default")
    native=await exercise(root/"native",lib)
    assert original==native,(original,native)
    print(json.dumps({"actualOriginalNativeExact":True,"eachWorker":native}))
if __name__=="__main__":
    with tempfile.TemporaryDirectory(prefix="talyx-developer-checkpoint-") as temp:
        asyncio.run(main(Path(temp),Path(sys.argv[1]).resolve()))
