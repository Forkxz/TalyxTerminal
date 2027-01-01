"""Explicit disposable native editor save checkpoint schema, distinct from
the prior clean-to-new-document demo. No production route/recovery admission.

Before rows are the live *dirty* current document plus old saved columns;
after rows change saved columns only. The same-DB save receipt is distinct
from the prior edit receipt. Exact historical identity is not write authority.
"""
from __future__ import annotations
from dataclasses import dataclass
from datetime import datetime, UTC
import base64
import hashlib
import os
from pathlib import Path
import sqlite3
from contextlib import closing

import orjson
from talyx_sdk.native_save_fence import FenceMarker, CHART_DATABASE
from talyx_sdk.atomic import write_atomic
from .native_journal import MAX_IMAGE,MAX_JOURNAL,JournalConflict
from .native_save import chart_manifest
from .native_mixed_save import manifest,panels,expected_market,inventory

JOURNAL = "platform/native-dirty-save-fixture.json"
CHECKPOINT = "platform/native-dirty-save-checkpoint.json"
DECISION = "platform/native-dirty-save-decision.json"
EDIT_TABLE="native_editor_fixture_receipts"

def canonical(value):return orjson.dumps(value,option=orjson.OPT_SORT_KEYS)
def digest(value):return hashlib.sha256(canonical(value)).hexdigest()
def require(ok,message):
    if not ok:raise JournalConflict(message)

def raw_rows(db,workspace):
    return tuple(db.execute("SELECT id,workspace,revision,document,saved_revision,saved_document FROM charts WHERE workspace=? ORDER BY id",(workspace,)))

def read_rows(root:Path,workspace):
    with closing(sqlite3.connect((root/CHART_DATABASE).resolve().as_uri()+"?mode=ro",uri=True,timeout=.25)) as db:
        db.execute("PRAGMA query_only=ON")
        return raw_rows(db,workspace)

def edit_receipt(db,workspace):
    rows=db.execute(f"SELECT receipt FROM {EDIT_TABLE} WHERE workspace=?",(workspace,)).fetchall()
    require(len(rows)==1,"Exact one prior native edit receipt required")
    return orjson.loads(rows[0][0])

def read_edit(root,workspace):
    with closing(sqlite3.connect((root/CHART_DATABASE).resolve().as_uri()+"?mode=ro",uri=True,timeout=.25)) as db:
        db.execute("PRAGMA query_only=ON")
        return edit_receipt(db,workspace)

def revision(record):
    # Same Host saved snapshot content fingerprint.
    return digest({k:record[k] for k in ("name","summary","workspace")})

def captured_record(old:dict,panel:str,state:dict,scope=None,market=None):
    """Build the exact existing-workspace replacement: no adoption/deletion,
    no changed layout/opaque content except captured current revisions."""
    import copy
    out=copy.deepcopy(old)
    if scope is not None and "market" in scope:
        before,old_market=panels(old["workspace"],scope)
        after,new_market=panels(out["workspace"],scope)
        new_market["state"]["state"]=expected_market(old_market["state"]["state"],market)
    else:
        [before]=old["workspace"]["panels"];[after]=out["workspace"]["panels"]
    require(before["id"]==panel and after["id"]==panel and before["kind"]=="module:chart","Exact existing single panel required")
    original=before["state"]["state"]
    expected=copy.deepcopy(original);expected["revisions"]=state["revisions"]
    require(state==expected and set(state["revisions"])==set(original["revisions"]),"Captured panel changed unrelated/opaque fields")
    after["state"]["state"]=state
    out["savedAt"]=datetime.now(UTC).isoformat()
    out["revision"]=revision(out)
    return out

@dataclass(frozen=True)
class DirtyIntent:
    scope:dict
    capture:dict
    before_snapshot:bytes
    after_snapshot:bytes
    before_rows:tuple
    after_rows:tuple
    edit:dict
    def validate(self):
        s,c=self.scope,self.capture
        fields={"operation","sequence","panelDigest","panelState"}
        mixed="market" in s
        if mixed:fields|={"marketState","marketInventoryDigest","inventoryDigest"}
        require(set(c)==fields and type(c["sequence"]) is int and c["sequence"]>=2
                and c["panelDigest"]==digest(c["panelState"]),"Invalid shared participant capture digest/sequence")
        require(0<len(self.before_snapshot)<=MAX_IMAGE and 0<len(self.after_snapshot)<=MAX_IMAGE,"Snapshot bound")
        old=orjson.loads(self.before_snapshot);new=orjson.loads(self.after_snapshot)
        for record in (old,new):
            require(record["workspaceId"]==s["workspace"] and record["snapshotId"]==s["snapshot"]
                    and record["revision"]==revision(record),"Snapshot scope/content hash mismatch")
        require(old["revision"]==s["snapshotRevision"] and new["revision"]!=old["revision"],"Invalid saved revision advance")
        old_ids={r["chartId"]:r["revision"] for r in manifest(old["workspace"],s)}
        new_ids={r["chartId"]:r["revision"] for r in manifest(new["workspace"],s)}
        require(len(old_ids)==2 and set(old_ids)==set(new_ids)==set(c["panelState"]["revisions"])
                and new_ids==c["panelState"]["revisions"],"Incomplete captured Chart inventory")
        import copy
        expected=copy.deepcopy(old);expected["savedAt"]=new["savedAt"];expected["revision"]=new["revision"]
        if mixed:
            panel,market=panels(expected["workspace"],s)
            require(c["marketInventoryDigest"]==s["market"]["inventoryDigest"]
                    and c["inventoryDigest"]==digest(inventory(s,c["panelState"],c["marketState"])),
                    "Incomplete mixed inventory digest")
            market["state"]["state"]=expected_market(market["state"]["state"],c["marketState"])
        else:[panel]=expected["workspace"]["panels"]
        require(panel["id"]==s["panel"],"Wrong captured panel")
        original=panel["state"]["state"];expected_state=copy.deepcopy(original);expected_state["revisions"]=new_ids
        require(c["panelState"]==expected_state,"Opaque capture changed")
        panel["state"]["state"]=c["panelState"]
        require(expected==new,"Unrelated Host snapshot changed")
        require(len(self.before_rows)==len(self.after_rows)==2 and [r[0] for r in self.before_rows]==sorted(old_ids)
                and [r[0] for r in self.after_rows]==sorted(old_ids),"Raw rows not complete and ordered")
        for before,after in zip(self.before_rows,self.after_rows,strict=True):
            cid,ws,rev,doc,saved_rev,saved_doc=before
            require(ws==s["workspace"] and saved_rev==old_ids[cid] and rev==new_ids[cid] and rev>=saved_rev
                    and isinstance(doc,str) and isinstance(saved_doc,str)
                    and orjson.loads(doc)["id"]==orjson.loads(saved_doc)["id"]==cid,
                    "Dirty current/old saved preimage invalid")
            require(after==(*before[:4],rev,doc),"Save may advance saved columns only")
        target=s["chart"];peer=next(k for k in old_ids if k!=target)
        require(new_ids[target]==old_ids[target]+1 and new_ids[peer]==old_ids[peer],"Exactly one existing dirty Chart expected")
        row=next(r for r in self.before_rows if r[0]==target)
        e=self.edit
        require(all(e[k]==s[k] for k in ("workspace","snapshot","snapshotRevision","boot","pid","workerDigest","owner","module","writer","panel","chart","drawing","epoch"))
                and e["baseRevision"]==row[4] and e["revision"]==row[2]
                and e["beforeDigest"]==digest(orjson.loads(row[5])) and e["afterDigest"]==digest(orjson.loads(row[3])),
                "Prior actual dirty edit receipt identity differs")
        self.marker().encode()

    def payload(self):
        return {"version":1,"scope":self.scope,"capture":self.capture,
                "beforeSnapshot":base64.b64encode(self.before_snapshot).decode(),
                "afterSnapshot":base64.b64encode(self.after_snapshot).decode(),
                "beforeRows":self.before_rows,"afterRows":self.after_rows,"edit":self.edit}

    def marker(self,phase="pending"):
        s=self.scope
        return FenceMarker(self.capture["operation"],s["workspace"],s["snapshot"],digest(self.payload()),
                    s["boot"],s["pid"],s["workerDigest"],s["owner"],s["module"],phase)

@dataclass(frozen=True)
class DirtyJournal:
    intent:DirtyIntent
    phase:str
    def encode(self):
        self.intent.validate()
        require(self.phase in ("prepared","database","snapshot","committed","abort-requested","aborted"),"Unknown dirty save phase")
        body={"intent":self.intent.payload(),"phase":self.phase}
        raw=canonical({"body":body,"checksum":digest(body)})
        require(len(raw)<=MAX_JOURNAL,"Dirty save journal bound")
        return raw
    @classmethod
    def decode(cls,raw):
        require(0<len(raw)<=MAX_JOURNAL,"Dirty save journal bound")
        value=orjson.loads(raw);body=value["body"];i=body["intent"]
        require(set(value)=={"body","checksum"} and canonical(value)==raw and value["checksum"]==digest(body)
                and i["version"]==1,"Malformed dirty save journal")
        intent=DirtyIntent(i["scope"],i["capture"],base64.b64decode(i["beforeSnapshot"],validate=True),
            base64.b64decode(i["afterSnapshot"],validate=True),tuple(tuple(r) for r in i["beforeRows"]),
            tuple(tuple(r) for r in i["afterRows"]),i["edit"])
        result=cls(intent,body["phase"])
        require(result.encode()==raw,"Dirty save journal noncanonical")
        return result

def sync_parent(path:Path):
    # Linux/POSIX disposable fixture only. A fsynced temporary file before
    # rename is not sufficient for durable namespace replacement.
    if not hasattr(os,"O_DIRECTORY"):
        raise JournalConflict("Native dirty-save directory sync unverified on this platform")
    fd=os.open(path.parent,os.O_RDONLY|os.O_DIRECTORY)
    try:os.fsync(fd)
    finally:os.close(fd)

def durable_bytes(path:Path,data:bytes):
    require(path.parent.is_dir(),"Existing save destination directory required")
    write_atomic(path,data,fsync=True)
    sync_parent(path)

def durable_json(path:Path,value):
    durable_bytes(path,canonical(value))

def write_journal(root:Path,intent:DirtyIntent,phase:str):
    durable_bytes(root/JOURNAL,DirtyJournal(intent,phase).encode())

def read_journal(root:Path):
    return DirtyJournal.decode((root/JOURNAL).read_bytes())

def compare_rows(db,expected,replacement):
    for old,new in zip(expected,replacement,strict=True):
        require(old[:4]==new[:4],"Not a saved-only row update")
        changed=db.execute("UPDATE charts SET saved_revision=?,saved_document=? WHERE id=? AND workspace=? AND revision=? AND document=? AND saved_revision=? AND saved_document=?",
                           (new[4],new[5],*old)).rowcount
        require(changed==1,"Saved row CAS failed")
