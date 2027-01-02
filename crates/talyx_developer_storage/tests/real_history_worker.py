"""Actual original Host/Developer physical history retention, restart and
checkpoint selection under both storage modes. All files are disposable."""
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

PATH="TALYX_DEVELOPER_STORAGE_NATIVE"
HASH="TALYX_DEVELOPER_STORAGE_NATIVE_SHA256"
GATE="TALYX_DEVELOPER_STORAGE_DISPOSABLE"

async def run_mode(root,lib=None):
    root.mkdir();project=root/"source";project.mkdir()
    source=project/"a.py";source.write_text("seed\n",encoding="utf8")
    sibling=project/"b.py";sibling.write_text("sibling\n",encoding="utf8")
    if lib:
        os.environ[PATH]=str(lib);os.environ[HASH]=hashlib.sha256(lib.read_bytes()).hexdigest();os.environ[GATE]="yes"
    else:
        for key in (PATH,HASH,GATE):os.environ.pop(key,None)
    async with running(root,official_root=REPO/"modules",only={"developer"},wait=("developer",)) as host:
        ws=await host.workspace("Disposable native metadata fixture")
        count=0
        async def call(name,value):
            nonlocal count
            count+=1
            return await host.call("developer."+name,value,workspace=ws)
        async def open_file(path):return await call("documents.open",{"source":{"kind":"file","uri":path.as_uri()}})
        opened=await open_file(source);other=await open_file(sibling)
        assert any("Native Developer storage loaded ABI 6" in line for line in host.process("developer").output)==bool(lib)
        doc=opened["documentId"]
        snapshot=await call("documents.read",{"documentId":doc,"full":True})
        project_id=snapshot["context"]["projectId"]
        listed=await call("projects.file_history",{"projectId":project_id,"path":"a.py"})
        seed=listed["revisions"][-1]["revisionId"]
        version=opened["version"]
        for i in range(52):
            content=f"value-{i:02d}\n"
            edited=await call("documents.edit",{"documentId":doc,"expectedVersion":version,"content":content})
            version=edited["version"]
            saved=await call("documents.save",{"documentId":doc,"expectedVersion":version})
            assert saved["status"]=="saved" and source.read_text()==content
        listing=await call("projects.file_history",{"projectId":project_id,"path":"a.py"})
        revisions=listing["revisions"]
        assert len(revisions)==50 and seed not in [r["revisionId"] for r in revisions]
        selected=[]
        for revision in [revisions[0],revisions[-1]]:
            content=await call("projects.file_history",{"projectId":project_id,"path":"a.py","revisionId":revision["revisionId"]})
            selected.append(content["content"])
        assert selected==["value-51\n","value-02\n"],selected
        # Checkpoint ordering and selection is still mediated by the original
        # auth, immutable digest, locks, and original store.
        request=[{"documentId":other["documentId"],"expectedVersion":other["version"]},{"documentId":doc,"expectedVersion":version}]
        cp=await call("documents.create_checkpoint",{"submissionId":"native-history-fixture","documents":request})
        keys=[d["sourceKey"] for d in cp["documents"]]
        assert keys==sorted(keys) and len(keys)==2
        a=next(d for d in cp["documents"] if d["name"]=="a.py")
        b=next(d for d in cp["documents"] if d["name"]=="b.py")
        captured_a=await call("documents.read_checkpoint",{"checkpoint":cp["checkpoint"],"sourceKey":a["sourceKey"]})
        captured_b=await call("documents.read_checkpoint",{"checkpoint":cp["checkpoint"],"sourceKey":b["sourceKey"]})
        assert captured_a["content"]=="value-51\n" and captured_b["content"]=="sibling\n"
        try:await call("documents.read_checkpoint",{"checkpoint":cp["checkpoint"],"sourceKey":"missing"})
        except ContractError as e:assert e.code=="source_unavailable"
        else:raise AssertionError("Missing source should not select anything")
        assert sibling.read_text()=="sibling\n" and source.read_text()=="value-51\n"
        # Physical original index and only referenced content-addressed blobs.
        indexes=list(root.rglob("file-history/"+project_id+"/index.json"))
        assert len(indexes)==1
        index_path=indexes[0]
        index=json.loads(index_path.read_bytes())
        used={r["version"] for entry in index["files"].values() for r in entry["revisions"]}
        blobs=index_path.parent/"blobs"
        assert {p.name for p in blobs.iterdir()}==used
        assert all(hashlib.sha256(p.read_bytes()).hexdigest()==p.name for p in blobs.iterdir())
        physical=sorted(used)
        before=index_path.read_bytes()
        first,last=revisions[0]["revisionId"],revisions[-1]["revisionId"]
    async with running(root,official_root=REPO/"modules",only={"developer"},wait=("developer",)) as host:
        ws=await host.workspace("Disposable history restart fixture")
        async def call(name,value):
            nonlocal count
            count+=1
            return await host.call("developer."+name,value,workspace=ws)
        restarted=await call("projects.file_history",{"projectId":project_id,"path":"a.py"})
        assert restarted==listing
        for identifier,expected in ((first,selected[0]),(last,selected[-1])):
            revision=await call("projects.file_history",{"projectId":project_id,"path":"a.py","revisionId":identifier})
            assert revision["content"]==expected
        assert any("Native Developer storage loaded ABI 6" in line for line in host.process("developer").output)==bool(lib)
        assert index_path.read_bytes()==before and sorted(p.name for p in blobs.iterdir())==physical
        assert sibling.read_text()=="sibling\n" and source.read_text()=="value-51\n"
    return {"calls":count,"retainedCount":len(revisions),"oldestAndNewest":selected,"physicalBlobDigests":physical,
            "checkpointCount":len(keys),"selectedTexts":[captured_a["content"],captured_b["content"]],"seedEvicted":True,
            "actualHostRestartAndIndexByteIdentity":True}

async def main(root,lib):
    original=await run_mode(root/"original")
    native=await run_mode(root/"native",lib)
    assert original==native,(original,native)
    print(json.dumps({"actualOriginalNativeExact":True,"eachWorker":native,"nativeLoaderVerified":True}))

if __name__=="__main__":
    with tempfile.TemporaryDirectory(prefix="talyx-developer-real-physical-history-") as temp:
        asyncio.run(main(Path(temp),Path(sys.argv[1]).resolve()))
