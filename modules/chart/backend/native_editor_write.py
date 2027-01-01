"""Narrow, internal one-shot native editor storage participant.

No shipped route constructs this permit. A disposable fixture exercises this
path through an actual Host-authenticated owner and original ChartFlow. Ordinary
writes retain Store.before_write; this permit may only replace the exact
existing drawing anchors in one already-saved Chart, preserving saved columns.
"""
from __future__ import annotations

import asyncio
from dataclasses import dataclass
import hashlib
import os
import re
from typing import TYPE_CHECKING

import orjson
from talyx_sdk import ContractError
from .document import drawing_group
from .store import dumps

if TYPE_CHECKING:
    from .charts import Charts, Entry
    from .document import ChartDocument

TABLE = "native_editor_fixture_receipts"

def require(ok, message):
    if not ok:
        raise ContractError("conflict", message)

def digest(value):
    return hashlib.sha256(orjson.dumps(value, option=orjson.OPT_SORT_KEYS)).hexdigest()

@dataclass(frozen=True, eq=False)
class NativeEditorIdentity:
    workspace: str
    snapshot: str
    snapshot_revision: str
    boot: str
    pid: int
    digest: str
    owner: str
    module: str
    writer: str
    panel: str
    chart: str
    base: int
    drawing: str
    epoch: int
    reservation: asyncio.Event

@dataclass(frozen=True)
class NativeEditorWrite:
    identity: NativeEditorIdentity
    operation: str
    sequence: int
    command_hash: str

    def verify(self, charts: Charts, entry: Entry):
        i = self.identity
        require(i.pid == os.getpid() and i.epoch == 1 and self.sequence == 1
                and re.fullmatch(r"[a-f0-9]{32}", self.operation) is not None,
                "Invalid native editor operation identity")
        require(not i.reservation.is_set() and charts.native_module_reservations.get(i.workspace) is i.reservation
                and charts.native_module_identities.get(i.workspace) is i
                and entry.workspace == i.workspace and entry.id == i.chart
                and entry.revision == entry.saved_revision == i.base
                and entry.document == entry.saved_document,
                "Native editor ownership or exact saved base retired")

    def verify_command(self, charts, entry, commands, sync_ids):
        self.verify(charts, entry)
        require(not sync_ids and len(commands)==1 and digest(commands)==self.command_hash,
                "Native editor permits just one reviewed drawing update")
        cmd=commands[0]
        require(set(cmd)=={"type","id","patch"} and cmd["type"]=="drawing.update"
                and cmd["id"]==self.identity.drawing and set(cmd["patch"])=={"points"},
                "Only exact existing drawing anchors may change")
        group=drawing_group(entry.document)
        records=entry.document.drawings.get(group,[])
        found=[r for r in records if r.id==self.identity.drawing]
        require(len(found)==1 and found[0].sync is None and not found[0].locked,
                "Drawing not independently editable in exact live group")
        require(len(cmd["patch"]["points"])==len(found[0].points),"Anchor count changed")

    def write(self, charts, entry, revision, document):
        self.verify(charts, entry)
        require(revision==self.identity.base+1,"Native revision did not advance once")
        # Existing authoritative command reducer already built document. Verify
        # the result only changed the one approved record's points.
        old=entry.document.model_dump(mode="json",by_alias=True)
        new=document.model_dump(mode="json",by_alias=True)
        group=drawing_group(entry.document)
        from copy import deepcopy
        before,after=deepcopy(old),deepcopy(new)
        old_records=before["drawings"][group];new_records=after["drawings"][group]
        selected=[k for k,r in enumerate(old_records) if r["id"]==self.identity.drawing]
        require(len(selected)==1 and len(old_records)==len(new_records),"Drawing inventory changed")
        k=selected[0]
        require(old_records[k]["points"]!=new_records[k]["points"],"No anchor change")
        new_records[k]["points"]=old_records[k]["points"]
        require(before==after,"Unrelated chart document changed")
        db=charts.store.db
        require(not db.in_transaction,"Native editor transaction already active")
        # No await between actual owner verification, SQL CAS+receipt and commit.
        # The ordinary Store.before_write path is NOT disabled or replaced.
        # Revoke any *other* existing native candidate before our exact write.
        for reservation in (*charts.native_module_reservations.values(),*charts.writer_reservations.values()):
            if reservation is not self.identity.reservation:
                reservation.set()
        original=db.execute("PRAGMA synchronous").fetchone()[0]
        db.execute("PRAGMA synchronous=FULL")
        applied=False
        try:
            db.execute("BEGIN IMMEDIATE")
            self.verify(charts,entry)
            i=self.identity
            row=db.execute("SELECT workspace,revision,document,saved_revision,saved_document FROM charts WHERE id=?",(i.chart,)).fetchone()
            require(row is not None and row[0]==i.workspace and row[1]==row[3]==i.base
                    and orjson.loads(row[2])==orjson.loads(row[4])==old,"Chart row changed before native write")
            db.execute(f"CREATE TABLE IF NOT EXISTS {TABLE}(operation TEXT PRIMARY KEY,workspace TEXT NOT NULL UNIQUE,receipt TEXT NOT NULL)")
            require(db.execute(f"SELECT 1 FROM {TABLE} WHERE workspace=?",(i.workspace,)).fetchone() is None,
                    "One-shot editor receipt already exists")
            receipt={"operation":self.operation,"sequence":self.sequence,"workspace":i.workspace,
                "snapshot":i.snapshot,"snapshotRevision":i.snapshot_revision,"boot":i.boot,"pid":i.pid,
                "workerDigest":i.digest,"owner":i.owner,"module":i.module,"writer":i.writer,
                "panel":i.panel,"chart":i.chart,"baseRevision":i.base,"revision":revision,
                "drawing":i.drawing,"epoch":i.epoch,"commandHash":self.command_hash,
                "beforeDigest":digest(old),"afterDigest":digest(new)}
            changed=db.execute("UPDATE charts SET revision=?,document=? WHERE id=? AND workspace=? AND revision=? AND document=? AND saved_revision=? AND saved_document=?",
                               (revision,dumps(new),i.chart,*row)).rowcount
            require(changed==1,"Exact scoped native edit CAS failed")
            db.execute(f"INSERT INTO {TABLE} VALUES(?,?,?)",(self.operation,i.workspace,dumps(receipt)))
            db.execute("COMMIT")
            applied=True
        finally:
            if db.in_transaction:db.execute("ROLLBACK")
            db.execute(f"PRAGMA synchronous={original}")
            if not applied:self.identity.reservation.set()
