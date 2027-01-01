"""Actual live two-store fixture coordinator, not a shipped route/recovery.
A SQLite saved-column transaction is atomic; cross-store completion is a
durable protocol with explicit rollback and startup quarantine on ambiguity.
"""
from __future__ import annotations
import asyncio
import hashlib
import json
import os
from pathlib import Path

import httpx
import orjson
from talyx_sdk import ContractError
from talyx_sdk.native_save_fence import (HOST_MARKER,CHART_LEDGER,CHART_DATABASE,
    _chart_marker,database_receipt,admission_state)
from host.native_dirty_save import (DirtyIntent,CHECKPOINT,DECISION,captured_record,read_rows,read_edit,
    write_journal,durable_json,durable_bytes,require)

async def checkpoint(root,marker,phase):
    async with asyncio.timeout(6):
        while True:
            path=root/CHECKPOINT
            if path.exists():
                value=json.loads(path.read_bytes())
                if value=={"transaction":marker.transaction,"phase":phase,"pid":marker.pid}:return
            await asyncio.sleep(.02)

async def hold(root,authority,marker,phase):
    if authority.save_fault=="hold_"+phase:
        durable_json(root/"platform/native-dirty-save-host-pause.json",
                     {"transaction":marker.transaction,"phase":phase,"hostPid":os.getpid(),"workerPid":marker.pid})
        authority.database_checkpoint.set()
        await authority.continue_save.wait()

async def coordinate(host,authority,scope,capture,upstream,verify,routes):
    """Called only by the actual authenticated fixture Host after a distinct
    native explicit save confirmation. All ordinary Host saved snapshot writes
    use the same lock. Worker independently quiesces its actual event loop."""
    root=host.config.data_dir
    async with host.workspaces.lock:
        verify()
        require(scope.get("saveFixture") is True and len(scope.get("slots",[]))==2
                and admission_state(root)=="clear","No clear explicit dirty-save fixture scope")
        old=await host.workspaces.load(scope["snapshot"]);verify()
        path=host.workspaces._snapshot_path(scope["snapshot"])
        before_snapshot=path.read_bytes()
        require(orjson.loads(before_snapshot)==old and old["revision"]==scope["snapshotRevision"],"Old exact snapshot changed")
        after=captured_record(old,scope["panel"],capture["panelState"],scope,capture.get("marketState"))
        before_rows=read_rows(root,scope["workspace"])
        after_rows=tuple((*row[:4],row[2],row[3]) for row in before_rows)
        intent=DirtyIntent(scope,capture,before_snapshot,orjson.dumps(after),before_rows,after_rows,read_edit(root,scope["workspace"]))
        intent.validate();marker=intent.marker()
        require(not (root/CHECKPOINT).exists() and not (root/DECISION).exists(),"Save operation already attempted or unresolved")
        write_journal(root,intent,"prepared")
        durable_bytes(root/HOST_MARKER,marker.encode())
        await hold(root,authority,marker,"pre_database")
        await upstream.send(json.dumps({"kind":"save_begin","scope":scope,"capture":capture,"transaction":marker.transaction}))
        await checkpoint(root,marker,"database")
        require(database_receipt(root/CHART_DATABASE)==marker and _chart_marker(root/CHART_LEDGER)==marker
                and read_rows(root,scope["workspace"])==intent.after_rows,"Actual saved-column receipt/image mismatch")
        write_journal(root,intent,"database")
        # A real ordinary peer may revoke the existing owner while the worker
        # is quiescent. It wins before Host replacement, provided exact old
        # snapshot still present. Never overwrite a newer ordinary snapshot.
        await hold(root,authority,marker,"after_database")
        abort=authority.save_fault=="abort_after_database"
        try:verify()
        except ContractError:abort=True
        require(path.read_bytes()==intent.before_snapshot,"Newer ordinary snapshot detected; quarantine only")
        if abort:
            write_journal(root,intent,"abort-requested")
            durable_json(root/DECISION,{"transaction":marker.transaction,"intentHash":marker.intent_hash,"decision":"abort"})
            terminal="aborted"
        else:
            # Same actual Host snapshot location, exact old content hash and
            # raw CAS, durable atomic replacement, then durable commit decision.
            durable_bytes(path,intent.after_snapshot)
            await hold(root,authority,marker,"after_replace")
            write_journal(root,intent,"snapshot")
            require(path.read_bytes()==intent.after_snapshot,"Atomic Host snapshot differs")
            await hold(root,authority,marker,"after_snapshot")
            write_journal(root,intent,"committed")
            await hold(root,authority,marker,"after_commit")
            durable_json(root/DECISION,{"transaction":marker.transaction,"intentHash":marker.intent_hash,"decision":"commit"})
            terminal="committed"
        await checkpoint(root,marker,terminal)
        await hold(root,authority,marker,"after_terminal")
        final=intent.marker(terminal)
        expected=intent.before_rows if abort else intent.after_rows
        expected_snapshot=intent.before_snapshot if abort else intent.after_snapshot
        require(database_receipt(root/CHART_DATABASE)==final and _chart_marker(root/CHART_LEDGER)==final
                and read_rows(root,scope["workspace"])==expected and path.read_bytes()==expected_snapshot
                and read_edit(root,scope["workspace"])==intent.edit,"Actual terminal dirty-save receipt/image mismatch")
        if abort:write_journal(root,intent,"aborted")
        durable_bytes(root/HOST_MARKER,final.encode())
        require(admission_state(root)=="terminal","Terminal markers must remain quarantined")
        result={"kind":"save_result","scope":scope,"operation":capture["operation"],"captureSequence":capture["sequence"],
                "panelDigest":capture["panelDigest"],"state":capture["panelState"],"decision":terminal,
                "workspaceRevision":old["revision"] if abort else after["revision"],
                "saveReceiptHash":hashlib.sha256(final.encode()).hexdigest()}
        if "market" in scope:
            result["marketState"]=capture["marketState"]
            result["marketInventoryDigest"]=capture["marketInventoryDigest"]
            result["inventoryDigest"]=capture["inventoryDigest"]
        if not abort:
            # Actual original worker re-check proves the saved revision in both
            # SQLite and live cache after its onSaved-equivalent publication.
            async with httpx.AsyncClient(trust_env=False,timeout=4) as client:
                response=await client.post(f"http://127.0.0.1:{routes['port']}/charts/native-save-check",
                    headers={"x-talyx-route-secret":routes["secret"],"x-talyx-module":"chart","x-talyx-workspace":scope["workspace"]},
                    json={"charts":[{"chartId":cid,"revision":rev} for cid,rev in capture["panelState"]["revisions"].items()]})
                require(response.status_code==200,"Actual worker saved cache did not verify")
            await host.workspaces.publish_saved_snapshot_metadata(after)
            require(await host.workspaces.load(scope["snapshot"])==after,"Original Host saved snapshot readback mismatch")
        # If owner lost, caller retires without forwarding a success; durable
        # decision remains independently verifiable. No automatic marker cleanup.
        return result
