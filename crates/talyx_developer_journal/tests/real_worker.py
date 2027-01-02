"""Real authorized original AI call journal, Developer worker restart,
undo/redo preserving a later source edit, workspace-specific cleanup."""
from __future__ import annotations
import asyncio
import hashlib
import json
import os
import sqlite3
import sys
import tempfile
from contextlib import closing
from pathlib import Path

from tests.platform.harness import REPO,running
from tests.platform.test_processes import restart

PATH="TALYX_DEVELOPER_JOURNAL_NATIVE"
HASH="TALYX_DEVELOPER_JOURNAL_NATIVE_SHA256"
GATE="TALYX_DEVELOPER_JOURNAL_DISPOSABLE"

def mode(lib=None):
    if lib:os.environ[PATH]=str(lib);os.environ[HASH]=hashlib.sha256(lib.read_bytes()).hexdigest();os.environ[GATE]="yes"
    else:
        for key in (PATH,HASH,GATE):os.environ.pop(key,None)

async def exercise(root,lib=None):
    root.mkdir();source=root/"project";source.mkdir()
    path=source/"model.py"
    original=b"\xef\xbb\xbfcoefficient = 1\r\n";path.write_bytes(original)
    mode(lib)
    # Match the original one-Developer fixture without starting any other
    # official plugin, and keep the original workspace-delete hook reachable.
    official=root/"official";official.mkdir()
    (official/"developer").symlink_to(REPO/"modules"/"developer",target_is_directory=True)
    async with running(root,official_root=official,only={"developer"},wait=("developer",)) as host:
        assert any("Native Developer journal loaded ABI 1" in line for line in host.process("developer").output)==bool(lib)
        ws=await host.workspace("Disposable journal source")
        await host.call("platform.workspace.set_folder",{"workspaceId":ws,"path":str(source)})
        caller={"module":"agent","origin":"module","workspaceId":ws}
        async def ai(name,value):
            return await host.call("platform.ai.call",{"workspaceId":ws,"client":"editor","conversation":"saved","action":name,"input":value},caller=caller)
        opened=(await ai("developer.documents.open",{"source":{"kind":"file","uri":path.as_uri()}}))["result"]
        edited=await ai("developer.documents.edit",{"documentId":opened["documentId"],"expectedVersion":opened["version"],"content":"coefficient = 2\n"})
        saved=await ai("developer.documents.save",{"documentId":opened["documentId"],"expectedVersion":edited["result"]["version"]})
        assert saved["result"]["status"]=="saved" and path.read_bytes()==b"coefficient = 2\n"
        changes=(await ai("platform.changes.list",{"callIds":[edited["callId"],saved["callId"]]}))["result"]
        assert len(changes)==2 and all(c["kind"]=="updated" for c in changes)
        paths=list((root/"data").rglob("document-changes.sqlite3"))
        assert len(paths)==1,paths
        def rows():
            # Independent read-only observer, never a second writer.
            with closing(sqlite3.connect(f"file:{paths[0]}?mode=ro",uri=True)) as db:
                return db.execute("SELECT call_id,operation,original,changed,workspace FROM changes ORDER BY call_id").fetchall()
        before=rows()
        assert {r[0] for r in before}=={edited["callId"],saved["callId"]}
        old_redo=json.loads(next(r for r in before if r[0]==saved["callId"])[3])
        later=b"coefficient = 3\n";path.write_bytes(later)
        prior_loads=sum("Native Developer journal loaded ABI 1" in line for line in host.process("developer").output)
        await restart(host,"developer")
        current_loads=sum("Native Developer journal loaded ABI 1" in line for line in host.process("developer").output)
        assert current_loads-prior_loads==int(bool(lib)),(prior_loads,current_loads)
        await ai("platform.changes.revert",{"callId":saved["callId"],"direction":"undo"})
        assert path.read_bytes()==original
        new_redo=json.loads(next(r for r in rows() if r[0]==saved["callId"])[3])
        assert new_redo!=old_redo
        await ai("platform.changes.revert",{"callId":saved["callId"],"direction":"redo"})
        assert path.read_bytes()==later
        changes=(await ai("platform.changes.list",{"callIds":[edited["callId"],saved["callId"]]}))["result"]
        assert len(changes)==2
        sibling_workspace=await host.workspace("Sibling journal")
        sibling_folder=root/"sibling";sibling_folder.mkdir()
        sibling_path=sibling_folder/"other.py";sibling_path.write_text("other = 1\n",encoding="utf8")
        async def sibling_ai(name,value):
            return await host.call("platform.ai.call",{"workspaceId":sibling_workspace,"client":"editor","conversation":"other","action":name,"input":value},
                                   caller={"module":"agent","origin":"module","workspaceId":sibling_workspace})
        sibling=(await sibling_ai("developer.documents.open",{"source":{"kind":"file","uri":sibling_path.as_uri()}}))["result"]
        sibling_edit=await sibling_ai("developer.documents.edit",{"documentId":sibling["documentId"],"expectedVersion":sibling["version"],"content":"other = 2\n"})
        all_rows=rows()
        assert len(all_rows)==3
        owned=[json.loads(ref)["checkpointId"] for r in all_rows if r[4]==ws for ref in r[2:4]]
        other=[json.loads(ref)["checkpointId"] for r in all_rows if r[4]==sibling_workspace for ref in r[2:4]]
        cp_root=paths[0].parent/"document-checkpoints-v1"
        assert all((cp_root/(i+".json")).exists() for i in owned+other)
        await host.call("platform.workspace.close",{"workspaceId":ws})
        assert [r[0] for r in rows()]==[sibling_edit["callId"]]
        assert all(not (cp_root/(i+".json")).exists() for i in owned)
        assert all((cp_root/(i+".json")).exists() for i in other)
        assert path.read_bytes()==later and sibling_path.read_text()=="other = 1\n"
        return {"recordedCalls":len(before),"actualWorkspaceCleanup":True,"siblingJournalRetained":True,"originalBOMRestored":True,"laterUserEditPreservedByRedo":True,
                "redoReferenceChanged":True,"actualRestart":True,"originalReadOnlyObserver":True,"listProjection":sorted(c["kind"] for c in changes)}

async def main(root,lib):
    original=await exercise(root/"original")
    native=await exercise(root/"native",lib)
    assert original==native
    print(json.dumps({"actualOriginalNativeExact":True,"eachWorker":native,"nativeLoaderVerified":True}))

if __name__=="__main__":
    with tempfile.TemporaryDirectory(prefix="talyx-developer-journal-worker-") as temp:
        asyncio.run(main(Path(temp),Path(sys.argv[1]).resolve()))
