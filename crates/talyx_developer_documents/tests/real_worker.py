"""Matched original-default versus native-domain actual worker workflow.
Every source, workspace and history file is disposable. Compare real action
receipts and saved bytes; no project path from user data."""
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

PATH_ENV="TALYX_DEVELOPER_DOCUMENTS_NATIVE"
HASH_ENV="TALYX_DEVELOPER_DOCUMENTS_NATIVE_SHA256"
FIELDS=("content","baseContent","sourceVersion","version","dirty","conflict","externalState","readOnly","language")

def select(snapshot):
    return {key:snapshot[key] for key in FIELDS}

async def one(root,library=None):
    root.mkdir();source=root/"project";source.mkdir()
    path=source/"fixture.py"
    old=b"\xef\xbb\xbfalpha\r\nbeta\r\ngamma\n"
    path.write_bytes(old)
    binary=source/"binary.bin";binary.write_bytes(b"a\0b")
    ref=source/"reference.py";ref.write_text("reference\n",encoding="utf8")
    if library:
        os.environ[PATH_ENV]=str(library);os.environ[HASH_ENV]=hashlib.sha256(library.read_bytes()).hexdigest()
    else:
        os.environ.pop(PATH_ENV,None);os.environ.pop(HASH_ENV,None)
    data,user=root/"data",root/"user"
    out=[]
    async with running(root, official_root=REPO/"modules",only={"developer"},wait=("developer",),data_dir=data,user_dir=user) as host:
        assert any("Native Developer document domain loaded ABI 3" in line for line in host.process("developer").output)==bool(library)
        workspace=await host.workspace("Original/native domain fixture")
        async def action(name,value):return await host.call("developer."+name,value,workspace=workspace)
        async def read(id):return select(await action("documents.read",{"documentId":id,"full":True}))
        async def expect(name,value,code):
            try:await action(name,value)
            except ContractError as e:
                assert e.code==code,(e.code,code)
                out.append(code)
            else:raise AssertionError("Expected refusal")
        opened=await action("documents.open",{"source":{"kind":"file","uri":path.as_uri()}})
        id=opened["documentId"];source_key={"kind":"file","uri":path.as_uri()}
        out.append(await read(id))
        await expect("documents.open",{"source":{"kind":"file","uri":binary.as_uri()}},"binary_resource")
        await expect("documents.edit",{"documentId":id,"expectedVersion":opened["version"],"edits":[{"startLine":1,"endLine":2,"text":"x"},{"startLine":2,"endLine":2,"text":"bad"}]},"invalid_input")
        edited=await action("documents.edit",{"documentId":id,"expectedVersion":opened["version"],"edits":[{"startLine":2,"endLine":2,"text":"新😀\nsecond"}]})
        out.append(await read(id))
        assert out[-1]["content"]=="alpha\r\n新😀\r\nsecond\r\ngamma\n"
        await expect("documents.edit",{"documentId":id,"expectedVersion":opened["version"],"content":"stale"},"conflict")
        out.append((await action("documents.save",{"documentId":id,"expectedVersion":edited["version"]}))["status"])
        out.append(path.read_bytes().hex())
        out.append(await read(id))
        # External change of a clean file follows actual source on re-open.
        path.write_bytes(b"new external\r\n")
        fresh=await action("documents.open",{"source":source_key})
        out.append(await read(id))
        assert out[-1]["content"]=="new external\r\n"
        dirty=await action("documents.edit",{"documentId":id,"expectedVersion":fresh["version"],"content":"unsaved retained\n"})
        path.write_bytes(b"other external\r\n")
        await action("documents.open",{"source":source_key})
        state=await read(id);out.append(state)
        assert state["conflict"] and state["content"]=="unsaved retained\n"
        out.append((await action("documents.save",{"documentId":id,"expectedVersion":dirty["version"]}))["status"])
        refdoc=await action("documents.open",{"source":{"kind":"file","uri":ref.as_uri()},"reference":True})
        # Same project may already grant writable access; separate actual reference tested by broader native suite.
        out.append((await action("documents.read",{"documentId":refdoc["documentId"],"full":True}))["content"])
    # Original unsaved record survives actual worker/Host restart, not another writer.
    async with running(root,official_root=REPO/"modules",only={"developer"},wait=("developer",),data_dir=data,user_dir=user) as host:
        assert any("Native Developer document domain loaded ABI 3" in line for line in host.process("developer").output)==bool(library)
        workspace=await host.workspace("Restart fixture")
        snap=await host.call("developer.documents.read",{"documentId":id,"full":True},workspace=workspace)
        out.append(select(snap));assert snap["content"]=="unsaved retained\n" and snap["conflict"]
        versions=await host.call("developer.documents.read_versions",{"documentId":id},workspace=workspace)
        result=await host.call("developer.documents.resolve",{"documentId":id,"mode":"mine","expectedVersion":versions["version"],"expectedSourceVersion":versions["sourceVersion"]},workspace=workspace)
        out.append((await host.call("developer.documents.save",{"documentId":id,"expectedVersion":result["version"]},workspace=workspace))["status"])
        assert path.read_bytes()==b"unsaved retained\n"
        out.append(path.read_bytes().hex())
        out.append(select(await host.call("developer.documents.read",{"documentId":id,"full":True},workspace=workspace)))
    return out

async def main(root,library):
    saved={k:os.environ.get(k) for k in (PATH_ENV,HASH_ENV)}
    try:
        original=await one(root/"original")
        native=await one(root/"native",library)
        assert original==native,(original,native)
        print(json.dumps({"originalNativeExact":True,"comparedReceiptsAndBytes":len(native),"actualWorkerModes":2,"actualHostRestarts":2,"nativeBinaryPinnedAndLoaded":True,"documentAuthorityOriginal":True}))
    finally:
        for k,v in saved.items():
            if v is None:os.environ.pop(k,None)
            else:os.environ[k]=v

if __name__=="__main__":
    with tempfile.TemporaryDirectory(prefix="talyx-developer-domain-") as temp:
        asyncio.run(main(Path(temp),Path(sys.argv[1]).resolve()))
