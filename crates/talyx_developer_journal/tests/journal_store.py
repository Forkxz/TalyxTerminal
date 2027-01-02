"""Actual original DocumentChanges storage, same SQLite schema/connection,
deterministic synthetic checkpoints and transaction rollback. No user files."""
from __future__ import annotations
import hashlib
import json
import os
import sqlite3
import sys
import tempfile
from contextlib import closing
from pathlib import Path
from types import SimpleNamespace

from talyx_sdk import ContractError
from modules.developer.backend.documents.changes import DocumentChanges
from modules.developer.backend.documents.checkpoints import CheckpointStore
from modules.developer.backend.documents.native_journal import native_journal

PATH="TALYX_DEVELOPER_JOURNAL_NATIVE"
HASH="TALYX_DEVELOPER_JOURNAL_NATIVE_SHA256"
GATE="TALYX_DEVELOPER_JOURNAL_DISPOSABLE"

def mode(lib=None):
    if lib:
        os.environ[PATH]=str(lib);os.environ[HASH]=hashlib.sha256(lib.read_bytes()).hexdigest();os.environ[GATE]="yes"
    else:
        for key in (PATH,HASH,GATE):os.environ.pop(key,None)
    native_journal.cache_clear()

def caller(id,workspace,run=None,origin="module"):
    return SimpleNamespace(call_id=id,workspace_id=workspace,caller=SimpleNamespace(workspace_id=workspace,origin=origin,run={"id":run} if run else None))

def record(name,content,version=1,uri=None):
    uri=uri or "file:///fixture/"+name
    source={"kind":"file","uri":uri} if uri.startswith("file:") else {"kind":"contribution","providerId":"fixture:source","sourceKey":name,"target":{"opaque":2**100}}
    return {"documentId":"doc:"+name,"uri":uri,"source":source,"name":name,
            "content":content,"baseContent":"saved","version":version,"baseVersion":2**100}

def query(path):
    with closing(sqlite3.connect(f"file:{path}?mode=ro",uri=True)) as db:
        rows=db.execute("SELECT * FROM changes ORDER BY call_id").fetchall()
        schema=db.execute("SELECT sql FROM sqlite_master WHERE name='changes'").fetchone()[0]
        columns=db.execute("PRAGMA table_info(changes)").fetchall()
        assert db.execute("PRAGMA integrity_check").fetchone()==("ok",)
        return rows,schema,columns

def fixture(root,lib=None):
    mode(lib)
    cp=CheckpointStore(root);journal=DocumentChanges(root,cp)
    assert bool(journal._native)==bool(lib)
    before=record("a.py","before")
    after=record("a.py","new",2)
    journal.remember(caller("c1","w1","r1"),before,after,"edit")
    journal.remember(caller("c2","w1","r1"),before,after,"save")
    journal.remember(caller("c3","w2","r2"),record("b.py","old"),record("b.py","new",2),"create")
    journal.remember(caller("c4","w2","r2"),record("virtual","old",uri="talyx-source:/fixture"),record("virtual","new",2,uri="talyx-source:/fixture"),"edit")
    journal.remember(caller("user","w1",origin="user"),before,after,"edit")
    journal.remember(caller("no-workspace",None),before,after,"edit")
    rows,schema,columns=query(journal.path)
    assert [r[0] for r in rows]==["c1","c2","c3","c4"]
    listing=journal.list(["c3","c1","c1","c2","c4"],None)
    assert {r["callId"] for r in listing}=={"c1","c2","c3","c4"}
    assert {r["callId"] for r in journal.list(["c1","c2","c3"],"r1")}=={"c1","c2"}
    assert journal.list([],"r1")==[]
    for item in listing:
        if item["callId"]=="c4":assert item["openTarget"] is None
        else:assert item["openTarget"]["module"]=="developer" and item["openTarget"]["objectId"].startswith("file:file:")
    assert journal.read_pair("c1")[0] is False
    assert journal.read_pair("c2")[0] is True
    assert journal.read("c2","undo")[1]["content"]=="before"
    assert journal.read("c2","redo")[1]["content"]=="new"
    try:journal.read_pair("missing")
    except ContractError as e:assert e.code=="not_found"
    else:raise AssertionError("Missing call accepted")
    # Duplicate insert rolls back through original Python transaction.
    try:journal.remember(caller("c1","w1","r1"),before,after,"edit")
    except sqlite3.IntegrityError:pass
    else:raise AssertionError("Duplicate call unexpectedly accepted")
    assert query(journal.path)[0]==rows
    # Direct native insert neither creates another connection nor commits.
    # Same original database cursor/transaction, forced rollback.
    if lib:
        with closing(journal._connect()) as db:
            try:
                with db:
                    journal._native.insert(db,("rollback","w1",None,"doc","file:/x","name","save","{}","{}"))
                    assert db.in_transaction
                    raise RuntimeError("fixture rollback")
            except RuntimeError as e:assert str(e)=="fixture rollback"
        assert query(journal.path)[0]==rows
    old_ref=json.loads(next(r for r in rows if r[0]=="c2")[8])
    journal.update_redo("c2",{"capturedDocumentId":after["documentId"],"source":after["source"],"name":after["name"],
                              "content":"post-AI input","baseContent":"saved","version":3,"sourceVersion":2**100})
    assert journal.read("c2","redo")[1]["content"]=="post-AI input"
    assert not (cp.root/(old_ref["checkpointId"]+".json")).exists()
    assert journal.read("c2","undo")[1]["content"]=="before"
    journal.update_redo("missing",{})
    # Reopen the exact same database under the other backend mode; verify
    # durable metadata and original checkpoint references can be read.
    db_path=journal.path
    del journal
    mode(None if lib else library)
    reopened=DocumentChanges(root,CheckpointStore(root))
    assert reopened.read("c2","redo")[1]["content"]=="post-AI input"
    assert reopened.list(["c1","c2","c3"],"r2")[0]["callId"]=="c3"
    # Original same-owner workspace forget releases only its checkpoints and
    # deletes only its rows; sibling workspace remains.
    before_delete=query(db_path)[0]
    doomed=[json.loads(ref)["checkpointId"] for r in before_delete if r[1]=="w1" for ref in r[-2:]]
    surviving=[json.loads(ref)["checkpointId"] for r in before_delete if r[1]=="w2" for ref in r[-2:]]
    reopened.forget_workspace("w1")
    assert [r[0] for r in query(db_path)[0]]==["c3","c4"]
    assert all(not (cp.root/(id+".json")).exists() for id in doomed)
    assert all((cp.root/(id+".json")).exists() for id in surviving)
    # Deterministic original SQL rows from before the random redo checkpoint
    # creation compare byte-for-byte across original and native modes.
    return rows,schema,columns,listing

if __name__=="__main__":
    library=Path(sys.argv[1]).resolve()
    with tempfile.TemporaryDirectory(prefix="talyx-developer-journal-") as tmp:
        root=Path(tmp)
        mode(library);os.environ[HASH]="0"*64;native_journal.cache_clear()
        bad=root/"bad-artifact"
        try:DocumentChanges(bad,CheckpointStore(bad))
        except RuntimeError:pass
        else:raise AssertionError("Wrong artifact accepted")
        assert not bad.exists()
        mode(library);os.environ.pop(GATE);native_journal.cache_clear()
        try:DocumentChanges(root/"not-disposable",CheckpointStore(root/"not-disposable"))
        except RuntimeError:pass
        else:raise AssertionError("Missing fixture gate accepted")
        assert not (root/"not-disposable").exists()
        old=fixture(root/"old")
        new=fixture(root/"new",library)
        assert old==new,(old,new)
    mode()
    print(json.dumps({"sameRowsSchemaAndProjection":True,"nonFileProjectionPreserved":True,"originalTransactionRollback":True,"duplicateIntegrityError":True,
                      "undoRedoCheckpointPreserved":True,"crossModeReopen":True,"workspaceCleanupExact":True,
                      "wrongArtifactAndMissingFixtureGateRefusedBeforeDatabase":True}))
