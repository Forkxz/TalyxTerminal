"""Actual original Host/Developer history retention and checkpoint selection
under both backend modes. All real writes are to disposable source fixtures."""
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

PATH="TALYX_DEVELOPER_DOCUMENTS_NATIVE"
HASH="TALYX_DEVELOPER_DOCUMENTS_NATIVE_SHA256"

async def run_mode(root,lib=None):
    root.mkdir();project=root/"source";project.mkdir()
    source=project/"a.py";source.write_text("seed\n",encoding="utf8")
    sibling=project/"b.py";sibling.write_text("sibling\n",encoding="utf8")
    if lib:
        os.environ[PATH]=str(lib);os.environ[HASH]=hashlib.sha256(lib.read_bytes()).hexdigest()
    else:os.environ.pop(PATH,None);os.environ.pop(HASH,None)
    async with running(root,official_root=REPO/"modules",only={"developer"},wait=("developer",)) as host:
        assert any("Native Developer document domain loaded ABI 3" in line for line in host.process("developer").output)==bool(lib)
        ws=await host.workspace("Disposable native metadata fixture")
        count=0
        async def call(name,value):
            nonlocal count
            count+=1
            return await host.call("developer."+name,value,workspace=ws)
        async def open_file(path):return await call("documents.open",{"source":{"kind":"file","uri":path.as_uri()}})
        opened=await open_file(source);other=await open_file(sibling)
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
        return {"calls":count,"retainedCount":len(revisions),"oldestAndNewest":selected,
                "checkpointCount":len(keys),"selectedTexts":[captured_a["content"],captured_b["content"]],"seedEvicted":True}

async def main(root,lib):
    original=await run_mode(root/"original")
    native=await run_mode(root/"native",lib)
    assert original==native,(original,native)
    print(json.dumps({"actualOriginalNativeExact":True,"eachWorker":native,"nativeLoaderVerified":True}))

if __name__=="__main__":
    with tempfile.TemporaryDirectory(prefix="talyx-developer-real-metadata-") as temp:
        asyncio.run(main(Path(temp),Path(sys.argv[1]).resolve()))
