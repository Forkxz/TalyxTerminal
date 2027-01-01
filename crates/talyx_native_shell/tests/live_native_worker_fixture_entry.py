"""Copied ONLY into an isolated official Chart fixture's backend entry.

Not imported by the shipped Chart module. No HTTP/WS/action registration.
The original module and its real ChartApp/Store/flows run in the worker.
A local test-owned control directory admits one explicitly confirmed hline
checkpoint with actual owner identity and exits the process after the
selected bounded storage phase. No live cache publication.
"""
from __future__ import annotations

import asyncio
import base64
import json
import hashlib
import os
from pathlib import Path
import re
import time
from uuid import uuid4
import orjson

from . import entry
from .document import ChartDocument, drawing_group, MAX_UNDO
from .wire import ChartSave
from talyx_sdk.errors import ContractError
from host.native_save import chart_manifest
from host.native_journal import Journal, MAX_JOURNAL
from host.native_transaction import identity
from talyx_sdk.atomic import write_atomic
from talyx_sdk.native_save_fence import (
    HOST_MARKER, CHART_LEDGER, CHART_RECEIPT_TABLE, _host_marker, _chart_marker, admission_state, database_receipt, CHART_DATABASE,
)

module = entry.module
PUBLICATION_FAULTS={"publish-before-cache","publish-before-onsaved","publish-after-onsaved","publish-after-stream","publish-success"}
FAULTS = {"before-begin", "receipt-uncommitted", "rows-uncommitted", "database-committed", "dual-store", "dual-terminal"} | PUBLICATION_FAULTS


def _require(test, reason):
    if not test:
        raise ValueError(reason)


def _hex(value, size):
    return isinstance(value, str) and re.fullmatch(r"[0-9a-f]{%d}" % size, value) is not None


def _rows(db, ws):
    return tuple(db.execute("SELECT id,workspace,revision,document,saved_revision,saved_document "
                            "FROM charts WHERE workspace=? ORDER BY id", (ws,)))


def _atomic(path, value):
    write_atomic(path, json.dumps(value, separators=(",", ":")).encode(), fsync=True)


def _checkpoint(control, intent, phase, fault):
    _atomic(control/"checkpoint.json", {"transaction":intent.txn,"phase":phase,"pid":os.getpid()})
    if phase == fault:
        # Deliberate stop at the actual worker's transaction boundary. Parent
        # SIGKILLs this exact PID. Never proceed if the test controller vanishes.
        deadline = time.monotonic()+15
        while time.monotonic()<deadline:
            time.sleep(.02)
        os._exit(87)


def _candidate(intent):
    _require(len(intent.before.rows)==len(intent.after.rows)==1,"Only one fixture chart")
    old,new=intent.before.rows[0],intent.after.rows[0]
    _require(new[0]==old[0] and new[1]==old[1] and new[2]==old[2]+1, "Wrong candidate revision")
    a,b=json.loads(old[3]),json.loads(new[3])
    da,db=ChartDocument.model_validate(a),ChartDocument.model_validate(b)
    _require(da.id==db.id==old[0] and not da.layers and not db.layers, "Unsupported candidate")
    # The only admitted test mutation is addition of one independent hline,
    # whose canonical document was captured from a genuine ordinary worker.
    ga,gb=a.pop("drawings"),b.pop("drawings")
    _require(a==b,"Candidate changed unrelated chart fields")
    group=drawing_group(da)
    _require(set(gb)==set(ga)|{group},"Candidate changed drawing groups")
    for key in ga:
        if key!=group:
            _require(ga[key]==gb[key],"Candidate changed other drawings")
    previous=ga.get(group,[])
    added=gb[group]
    _require(len(added)==len(previous)+1 and added[:-1]==previous and added[-1]["tool"]=="hline"
             and added[-1].get("sync") is None, "Only one independent hline addition")
    return old,new


def _verify(app, root, intent, owner):
    old,new=_candidate(intent)
    ws=intent.workspace
    _require(intent.pid==os.getpid() and app.store.path.resolve()==(root/"modules/chart/chart.db").resolve(),
             "Wrong actual worker")
    found=app.charts.native_module_identities.get(ws)
    _require(found is not None and (owner is None or found is owner)
             and found.owner_generation==intent.owner and found.generation==intent.module
             and found.chart_id==old[0] and found.revision==old[2]
             and app.charts.native_module_reservations.get(ws) is found.reservation
             and not found.reservation.is_set(),"Actual native owner identity revoked/mismatched")
    _require(not app.opening.get(ws)
             and not any(k[0]==ws and flows for registry in (app.flows,app.preview_flows) for k,flows in registry.items())
             and not (ws in app.charts.writer_reservations and not app.charts.writer_reservations[ws].is_set()),
             "Ordinary flow or pending opening wins")
    app.charts.check_native_save(ws,[{"chartId":old[0],"revision":old[2]}])
    _require(_rows(app.store.db,ws)==intent.before.rows
             and (root/"platform/snapshots"/(intent.snapshot_id+".json")).read_bytes()==intent.before.snapshot,
             "Exact saved rows/snapshot changed")
    _require(app.store.db.execute("SELECT type FROM sqlite_schema WHERE name=?",(CHART_RECEIPT_TABLE,)).fetchone() is None,
             "Receipt already present")
    return found,old,new


async def _commit(app,root,control,journal,owner,fault):
    intent=journal.intent
    _verify(app,root,intent,owner)
    marker=identity(intent)
    # Verify actual durable Host guard + full journal and independent Chart
    # ledger before any SQLite write. Host fixture holds its real snapshot lock
    # and checks actual boot/digest/session/module generation.
    persisted=Journal.decode((root/"platform/native-save-live-fixture-journal.json").read_bytes())
    _require(persisted==journal and journal.phase=="prepared" and _host_marker(root/HOST_MARKER)==marker
             and _chart_marker(root/CHART_LEDGER)==marker and admission_state(root)=="pending",
             "Durable participant identity mismatch")
    db=app.store.db
    _require(not db.in_transaction,"Store transaction already active")
    db.execute("PRAGMA synchronous=FULL")
    _checkpoint(control,intent,"before-begin",fault)
    applied=False
    try:
        db.execute("BEGIN IMMEDIATE")
        current,old,new=_verify(app,root,intent,owner)
        # No await from this final owner check through SQLite commit. Revoke
        # all native readers before change; process will exit, never expose
        # stale caches or accept another ordinary mutation after partial save.
        app.charts.revoke_writer_reservations()
        db.execute(f"CREATE TABLE {CHART_RECEIPT_TABLE}(singleton INTEGER PRIMARY KEY CHECK(singleton=1), marker BLOB NOT NULL)")
        db.execute(f"INSERT INTO {CHART_RECEIPT_TABLE} VALUES(1,?)",(marker.encode(),))
        _checkpoint(control,intent,"receipt-uncommitted",fault)
        changed=db.execute("UPDATE charts SET revision=?,document=?,saved_revision=?,saved_document=? "
                           "WHERE id=? AND workspace=? AND revision=? AND document=? AND saved_revision=? AND saved_document=?",
                           (new[2],new[3],new[4],new[5],*old)).rowcount
        _require(changed==1 and _rows(db,intent.workspace)==intent.after.rows,"Scoped Chart CAS failed")
        _checkpoint(control,intent,"rows-uncommitted",fault)
        db.execute("COMMIT")
        applied=True
        _checkpoint(control,intent,"database-committed",fault)
        if fault in ("dual-store","dual-terminal") or fault in PUBLICATION_FAULTS:
            # Keep the actual worker event loop stopped: no stale, newly
            # committed cache can serve ordinary operations before the Host
            # decision, and no other event handler can mutate its live Store.
            # No worker endpoint or production path invokes this controller.
            deadline=time.monotonic()+15
            while time.monotonic()<deadline:
                persisted=Journal.decode((root/"platform/native-save-live-fixture-journal.json").read_bytes())
                _require(persisted.intent==intent and persisted.phase in ("prepared","database","snapshot","committed"),
                         "Host journal identity/ordering changed")
                if persisted.phase=="committed" and (control/"decision.json").exists():
                    _require(json.loads((control/"decision.json").read_bytes())=={"transaction":intent.txn,
                             "identity":marker.intent_hash,"decision":"committed"},"Host decision acknowledgement mismatch")
                    break
                time.sleep(.02)
            else:
                os._exit(87)
            _require((root/"platform/snapshots"/(intent.snapshot_id+".json")).read_bytes()==intent.after.snapshot
                     and _host_marker(root/HOST_MARKER)==marker and _chart_marker(root/CHART_LEDGER)==marker,
                     "No exact durable Host decision")
            db.execute("BEGIN IMMEDIATE")
            _require(_rows(db,intent.workspace)==intent.after.rows,"Chart changed before terminal receipt")
            changed=db.execute(f"UPDATE {CHART_RECEIPT_TABLE} SET marker=? WHERE singleton=1 AND marker=?",
                               (identity(intent,"committed").encode(),marker.encode())).rowcount
            _require(changed==1,"Receipt CAS failed")
            db.execute("COMMIT")
            _checkpoint(control,intent,"dual-terminal",fault)
            if fault in PUBLICATION_FAULTS:
                await _publish_after_decision(app,root,control,journal,owner,fault)
        # No production release; terminate this
        # isolated actual worker instead of reusing the stale in-memory Entry.
        os._exit(86)
    except BaseException:
        try:
            if db.in_transaction:
                db.execute("ROLLBACK")
        finally:
            if applied:
                # Fail closed after any postcommit error, including rollback
                # itself; do not return to ordinary worker event handling.
                os._exit(88)
        raise


async def _publish_after_decision(app,root,control,journal,owner,fault):
    """One explicit copied-fixture cache/onSaved/real-flow handoff.

    Worker remains synchronous until the exact current/saved cache and
    original backend save handler agree. No production route, native owner
    grant, live startup release or frontend onSaved is implemented here.
    """
    intent=journal.intent
    old,new=_candidate(intent)
    ws,cid=intent.workspace,old[0]
    marker=identity(intent,"committed")
    _require(Journal.decode((root/"platform/native-save-live-fixture-journal.json").read_bytes())==Journal(intent,"committed")
             and database_receipt(root/CHART_DATABASE)==marker
             and (root/"platform/snapshots"/(intent.snapshot_id+".json")).read_bytes()==intent.after.snapshot
             and _rows(app.store.db,ws)==intent.after.rows
             and owner.reservation.is_set() and owner.owner_generation==intent.owner
             and owner.generation==intent.module and owner.chart_id==cid and owner.revision==old[2],
             "No exact terminal storage/owner proof for publication")
    _checkpoint(control,intent,"publish-before-cache",fault)
    cached=app.charts.entries.get(cid)
    previous=ChartDocument.model_validate(json.loads(old[3]))
    document=ChartDocument.model_validate(json.loads(new[3]))
    _require(cached is not None and cached.workspace==ws and cached.revision==cached.saved_revision==old[2]
             and cached.document==cached.saved_document==previous,"Stale or foreign original cache")
    manifest=chart_manifest(json.loads(intent.after.snapshot)["workspace"])
    _require(manifest==[{"chartId":cid,"revision":new[2]}]
             and set(app.store.charts(ws))=={cid},"Incomplete onSaved manifest")
    # The existing Entry identity is retained, with exact after current and
    # saved document from atomically persisted raw rows. Existing undo behavior
    # mirrors the ordinary Charts.commit_resolved history transition.
    cached.document,cached.revision=document,new[2]
    cached.saved_document,cached.saved_revision=document,new[4]
    cached.undo=[*cached.undo,previous][-MAX_UNDO:]
    cached.redo=[]
    app.charts.check_native_save(ws,manifest)
    _require(app.charts.entry(ws,cid) is cached,"Chart Entry identity changed")
    _checkpoint(control,intent,"publish-before-onsaved",fault)
    # Actual same-process workspace stream subscription before invoking the
    # original backend onSaved target (ChartApp.save -> Charts.save). No
    # synthetic saved event and no adoption/deletion of unspecified panels.
    events=app.workspace_stream(ws)
    _require((await anext(events))["type"]=="snapshot","Workspace subscription not ready")
    try:
        _require(await app.save(ws,ChartSave.model_validate({"charts":manifest}))=={},"Backend save failed")
        app.charts.check_native_save(ws,manifest)
        _require(_rows(app.store.db,ws)==intent.after.rows and database_receipt(root/CHART_DATABASE)==marker,
                 "Backend onSaved changed exact terminal state")
        # This fixture has not proved ordinary mutation arbitration after
        # terminal commit. For the bounded async read-only observation below,
        # explicitly refuse Store writes until it terminates. Not a production
        # admission mechanism, and does not change the shipped worker.
        def readonly():
            raise ContractError("conflict","Disposable terminal publication fixture remains quarantined")
        app.store.before_write=readonly
        event=await anext(events)
        _require(event=={"type":"chart","chartId":cid,"revision":new[2],"saved":True},
                 "Wrong real workspace onSaved event")
        _atomic(control/"onsaved.json",{"transaction":intent.txn,"identity":marker.intent_hash,
                 "pid":os.getpid(),"event":event})
        _checkpoint(control,intent,"publish-after-onsaved",fault)
    finally:
        await events.aclose()
    # Now the event loop may run: old native generation was already revoked
    # and its exact dedicated flow/listener must be fully removed first.
    async with asyncio.timeout(5):
        while (ws in app.charts.native_module_identities or ws in app.charts.native_module_reservations
               or app.charts.listeners.get(cid)):
            await asyncio.sleep(.02)
    _require(not app.flows.get((ws,cid)) and not app.preview_flows.get((ws,cid)),
             "Unexpected competing ordinary/preview stream")
    # Original document notification path follows drawing changes, not a
    # fabricated stream packet. No revoked generation is re-used.
    app.charts._notify(cached,previous)
    try:
        await app.charts.commit(ws,cid,old[2],[])
    except ContractError as exc:
        _require(exc.code=="conflict","Stale revision did not conflict")
    else:
        raise ValueError("Stale ordinary revision accepted")
    if fault=="publish-success":
        # Ask the actual Host fixture to exercise real ordinary actions with
        # stale and current revisions, while the actual worker is alive and
        # its copied-fixture-only write barrier remains installed.
        probe={"transaction":intent.txn,"identity":marker.intent_hash,"pid":os.getpid(),"revision":new[2]}
        _atomic(control/"probe-ready.json",probe)
        async with asyncio.timeout(10):
            while not (control/"probe-done.json").exists():
                await asyncio.sleep(.02)
        _require(json.loads((control/"probe-done.json").read_bytes())==probe
                 and _rows(app.store.db,ws)==intent.after.rows
                 and app.charts.entry(ws,cid) is cached and cached.document==document
                 and cached.revision==cached.saved_revision==new[2],"Ordinary action changed committed state")
    # Actual fresh worker ChartFlow through the original private stream
    # method, on deterministic fixture Market data. This is local to the copied
    # fixture (not a new Host observer grant, owner, or actual socket).
    stream=await app.chart_stream(ws,cid,preview=True)
    flow=app.preview_flows[(ws,cid)][0]
    try:
        observed=None
        async with asyncio.timeout(8):
            async for item in stream:
                if item["type"]=="document":
                    _require(item["revision"]==new[2] and item["document"]==document.for_view(),
                             "Stale/foreign fresh document")
                    observed=item
                elif item["type"]=="bars" and item["op"]=="replace" and item.get("time"):
                    _require(observed is not None and flow.latest_revision==flow.wanted_revision==flow.feed_revision==new[2]
                             and flow.latest_document==document and flow.current,"Fresh feed did not match document revision")
                    _atomic(control/"publication.json",{"transaction":intent.txn,"identity":marker.intent_hash,
                             "pid":os.getpid(),"oldOwnerGeneration":intent.owner,"oldModuleGeneration":intent.module,
                             "chartId":cid,"revision":new[2],"feedRevision":flow.feed_revision,"bars":len(item["time"]),
                             "documentHash":hashlib.sha256(orjson.dumps(observed["document"],option=orjson.OPT_SORT_KEYS)).hexdigest(),
                             "drawings":observed["document"]["drawings"],"oldOwnerReleased":True,"writeAuthorized":False})
                    break
            else:
                raise ValueError("Fresh Chart stream ended before bars")
        _require((control/"publication.json").exists(),"No actual publication proof")
        _checkpoint(control,intent,"publish-after-stream",fault)
    finally:
        await stream.aclose()
    _require(not app.preview_flows.get((ws,cid)) and not app.charts.listeners.get(cid)
             and _rows(app.store.db,ws)==intent.after.rows,"Fixture flow did not release/exact rows changed")


async def _control(app,root,control,token):
    prepared=None
    seen=set()
    while True:
        path=control/"request.json"
        if not path.exists():
            await asyncio.sleep(.02)
            continue
        # Single local test controller; never imported by production module.
        raw=path.read_bytes()
        path.unlink()
        request=json.loads(raw)
        request_id=request.get("requestId")
        if not _hex(request_id,32):
            continue
        result={"ok":False,"reason":"Fixture request refused"}
        try:
            _require(request_id not in seen and request.get("token")==token and len(seen)<32,
                     "Controller identity/replay")
            seen.add(request_id)
            _require(set(request)=={"requestId","token","op","journal","prepared","confirm","fault"},
                     "Unsupported control payload")
            encoded=request["journal"]
            _require(isinstance(encoded,str) and len(encoded)<MAX_JOURNAL*2,"Oversized fixture journal")
            journal=Journal.decode(base64.b64decode(encoded,validate=True))
            _require(journal.phase=="prepared","Wrong journal phase")
            intent=journal.intent
            # Independently obtain the actual worker's current Host definition
            # through the original SDK connection, not caller assertions.
            definitions=await app.ctx.call("platform.modules.definitions",{"module":"chart"})
            _require(len(definitions)==1 and definitions[0]["id"]=="chart"
                     and definitions[0]["source"]=="official" and definitions[0]["enabled"]
                     and definitions[0]["state"]=="ready" and definitions[0]["pid"]==intent.pid
                     and definitions[0]["digest"]==intent.digest,"Actual Host worker definition mismatch")
            if request["op"]=="prepare":
                _require(request["prepared"] is None and request["confirm"] is False and request["fault"] is None
                         and admission_state(root)=="clear","Prepare context refused")
                owner,_,_=_verify(app,root,intent,None)
                prepared=(uuid4().hex,journal,owner,time.monotonic()+5)
                result={"ok":True,"prepareId":prepared[0],"identity":identity(intent).intent_hash,
                        "pid":os.getpid(),"writeAuthorized":False}
            elif request["op"]=="cancel":
                candidate=prepared
                prepared=None
                _require(candidate is not None and request["prepared"]==candidate[0]
                         and journal==candidate[1] and request["confirm"] is False and request["fault"] is None,
                         "Exact cancel identity required")
                result={"ok":True,"writeAuthorized":False}
            elif request["op"]=="commit":
                candidate=prepared
                prepared=None  # one-shot even on failed confirmation
                _require(candidate is not None and request["prepared"]==candidate[0]
                         and journal==candidate[1] and time.monotonic()<candidate[3] and request["confirm"] is True
                         and request["fault"] in FAULTS,"Explicit exact fixture confirmation required")
                await _commit(app,root,control,journal,candidate[2],request["fault"])
            else:
                raise ValueError("Unsupported fixture action")
        except Exception as exc:
            result={"ok":False,"reason":str(exc)[:200]}
        _atomic(control/f"reply-{request_id}.json",result)


@module.on_start
async def start_fixture_control(ctx):
    # This entry is copied only into the temporary fixture catalog. No env
    # flag or request body can select it in the shipped module manifest.
    data=entry.app.data_dir.resolve()
    root=data.parent.parent
    control=data/"native-live-fixture-control"
    config=json.loads((control/"config.json").read_bytes())
    _require(set(config)=={"dataRoot","token","fixture"} and config["dataRoot"]==str(root)
             and config["fixture"]=="isolated-native-live-receipt-v1"
             and _hex(config["token"],64) and any(p.startswith("talyx-native-live-receipt-") for p in root.parts),
             "Not a disposable live-native fixture profile")
    entry.app._native_fixture_task=asyncio.create_task(_control(entry.app,root,control,config["token"]))
