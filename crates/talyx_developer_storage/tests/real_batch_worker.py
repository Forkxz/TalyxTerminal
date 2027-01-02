"""Actual original public Developer batch/restore entrypoints in both modes."""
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
def mode(lib=None):
    if lib:
        os.environ[PATH]=str(lib);os.environ[HASH]=hashlib.sha256(lib.read_bytes()).hexdigest();os.environ[GATE]="yes"
    else:
        for key in (PATH,HASH,GATE):os.environ.pop(key,None)

async def run_mode(root,lib=None):
    root.mkdir();mode(lib);project=root/"project";project.mkdir()
    a,b,new=[project/name for name in ("a.py","b.py","new.py")]
    old=b"\xef\xbb\xbfa\r\n";a.write_bytes(old);b.write_bytes(b"b\n")
    async with running(root,official_root=REPO/"modules",only={"developer"},wait=("developer",)) as host:
        ws=await host.workspace("Disposable batch source")
        count=0
        async def call(name,value):
            nonlocal count;count+=1
            return await host.call("developer."+name,value,workspace=ws)
        opened=[await call("documents.open",{"source":{"kind":"file","uri":path.as_uri()}}) for path in (a,b,new)]
        snapshots=[await call("documents.read",{"documentId":d["documentId"],"full":True}) for d in opened]
        edits=[{"documentId":d["documentId"],"expectedVersion":d["version"],"expectedSourceVersion":snap["sourceVersion"],"content":content}
               for d,snap,content in zip(opened,snapshots,["new-a\r\n",None,"\ufeffcreated\n"])]
        invalid=[dict(e) for e in edits];invalid[1]["expectedSourceVersion"]="stale"
        try:await call("documents.replace_files",{"files":invalid})
        except ContractError as e:assert e.code=="conflict"
        else:raise AssertionError("Stale batch accepted")
        assert a.read_bytes()==old and b.read_bytes()==b"b\n" and not new.exists()
        applied=await call("documents.replace_files",{"files":edits})
        assert len(applied)==3 and a.read_bytes()==b"new-a\r\n" and not b.exists() and new.read_bytes()==b"\xef\xbb\xbfcreated\n"
        assert any("Native Developer storage loaded ABI 7" in line for line in host.process("developer").output)==bool(lib)
        after=[await call("documents.read",{"documentId":d["documentId"],"full":True}) for d in opened]
        assert after[1]["externalState"]=="deleted" and after[1]["sourceVersion"] is None
        assert after[2]["content"]=="created\n"
        project_id=snapshots[0]["context"]["projectId"]
        revisions=(await call("projects.file_history",{"projectId":project_id,"path":"a.py"}))["revisions"]
        revision=revisions[-1]["revisionId"]
        saved=await call("projects.file_history",{"projectId":project_id,"path":"a.py","revisionId":revision})
        assert saved["content"]=="a\r\n"
        stale=await call("projects.restore_revision",{"projectId":project_id,"path":"a.py","revisionId":revision,"expectedVersion":"stale"})
        assert stale["status"]=="conflict" and a.read_bytes()==b"new-a\r\n"
        restored=await call("projects.restore_revision",{"projectId":project_id,"path":"a.py","revisionId":revision,"expectedVersion":hashlib.sha256(b"new-a\r\n").hexdigest()})
        assert restored["status"]=="saved" and a.read_bytes()==old
        refreshed=await call("documents.read",{"documentId":opened[0]["documentId"],"full":True})
        assert refreshed["content"]=="a\r\n" and not refreshed["dirty"]
        fields=("content","externalState","sourceVersion","version","dirty")
        return {"calls":count,"after":[{k:d[k] for k in fields} for d in after],
                "finalRestored":{k:refreshed[k] for k in fields},"staleBatchNoWrites":True,
                "deletedFixture":True,"createdFixtureBomExact":True,"originalHistoryBOMRestored":True}

async def main(root,lib):
    old=await run_mode(root/"original");new=await run_mode(root/"native",lib)
    assert old==new,(old,new)
    print(json.dumps({"actualOriginalNativeExact":True,"eachWorker":new,"nativeLoaderVerified":True}))

if __name__=="__main__":
    with tempfile.TemporaryDirectory(prefix="talyx-developer-real-batch-") as temp:
        asyncio.run(main(Path(temp),Path(sys.argv[1]).resolve()))
