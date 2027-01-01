"""Actual original Host+worker two-store save/abort protocol from real
simultaneously mounted dirty Charts. Protocol client only; separate native
UI test proves actual shared capture and verified receipt. No user data.
"""
from __future__ import annotations
import asyncio
import copy
import json
import os
from urllib.parse import urlencode
from uuid import uuid4

import websockets
from websockets.exceptions import ConnectionClosed
from host.native_dirty_save import digest,read_journal,CHECKPOINT
from talyx_sdk.native_save_fence import admission_state,database_receipt,CHART_DATABASE
from live_native_editor_fixture import fixture,mount,edit,rows,receipts
from live_native_multi_editor_fixture import frame
from live_native_chart_module import bridge,wait_for

async def coherent_edit(sock,scope,record):
    docs=set();bars=set()
    async with asyncio.timeout(15):
        while len(docs)!=2 or len(bars)!=2:
            slot,item=frame(await sock.recv(),scope)
            if item.get("type")=="document":docs.add(slot["chart"])
            if item.get("type")=="bars" and item.get("op")=="replace" and item.get("time"):bars.add(slot["chart"])
    assert docs==bars=={v["chart"] for v in scope["slots"]}
    await sock.send(json.dumps(edit(scope,record)))
    ack=None;changed=False
    async with asyncio.timeout(15):
        while ack is None or not changed:
            raw=await sock.recv()
            if isinstance(raw,str):ack=json.loads(raw);assert ack["kind"]=="ack" and ack["result"]["syncedCharts"]==[]
            else:
                slot,item=frame(raw,scope)
                if item.get("type")=="document" and slot["chart"]==scope["chart"] and item["revision"]==scope["baseRevision"]+1:changed=True
    return ack

async def case(mode):
    fault={"abort":"abort_after_database","ordinary_conflict":"hold_after_database","worker_crash":"hold_after_database"}.get(mode)
    async with fixture(multi=True,save=True,save_fault=fault) as (p,d,authority,approved,saved,before,record):
        ws=approved["workspace"];root=d/"data";path=p.host.workspaces._snapshot_path(saved["snapshotId"]);old_snapshot=path.read_bytes()
        b,stamp,owner,beat,body,connect=await mount(p,authority,approved,saved)
        sock=None
        try:
            sock=await connect(body);ready=json.loads(await sock.recv());scope=ready["scope"]
            assert scope["saveFixture"] is True and ready["workspaceSaveAuthorized"] is False
            ack=await coherent_edit(sock,scope,record)
            dirty=rows(root,ws);assert len(receipts(root,ws))==1
            old_by={r[0]:r for r in before};dirty_by={r[0]:r for r in dirty}
            target=scope["chart"];peer=scope["slots"][1]["chart"]
            assert dirty_by[peer]==old_by[peer] and dirty_by[target][2]==old_by[target][2]+1 and dirty_by[target][4:]==old_by[target][4:]
            state=copy.deepcopy((await p.host.workspaces.load(saved["snapshotId"]))["workspace"]["panels"][0]["state"]["state"])
            state["revisions"][target]=ack["result"]["revision"]
            capture={"operation":uuid4().hex,"sequence":2,"panelDigest":digest(state),"panelState":state}
            if mode=="stale_capture":capture["panelDigest"]="0"*64
            await sock.send(json.dumps({"kind":"save","scope":scope,"capture":capture,"confirmed":True}))
            if mode=="stale_capture":
                async with asyncio.timeout(8):
                    try:
                        while True:await sock.recv()
                    except ConnectionClosed:pass
                assert rows(root,ws)==dirty and path.read_bytes()==old_snapshot and admission_state(root)=="clear"
            elif mode=="ordinary_conflict":
                await asyncio.wait_for(authority.database_checkpoint.wait(),8)
                ob,ostamp=await bridge(p)
                try:
                    url=f"ws://127.0.0.1:{p.port}/m/chart/streams/chart/{peer}?"+urlencode({"talyx-session":ostamp["session"],"talyx-workspace":ws})
                    async def open_ordinary():return await websockets.connect(url)
                    task=asyncio.create_task(open_ordinary())
                    await wait_for(lambda:owner[0].state.name=="CLOSED" or ws not in p.host.workspaces.native_window_owners or p.host.workspaces.native_window_owners[ws].revoked.is_set())
                    authority.continue_save.set()
                    ordinary=await asyncio.wait_for(task,10)
                    await asyncio.wait_for(ordinary.recv(),8);await ordinary.close()
                    await wait_for(lambda:admission_state(root)=="terminal")
                finally:await ob.close()
                j=read_journal(root)
                assert j.phase=="aborted" and rows(root,ws)==dirty and path.read_bytes()==old_snapshot and database_receipt(root/CHART_DATABASE)==j.intent.marker("aborted")
            elif mode=="worker_crash":
                await asyncio.wait_for(authority.database_checkpoint.wait(),8)
                os.kill(scope["pid"],9)
                # Host waits for the real terminal worker receipt; a restart
                # cannot be admitted while independent pending markers exist.
                await wait_for(lambda:p.process("chart").endpoint is None or p.process("chart").endpoint.pid!=scope["pid"])
                authority.continue_save.set()
                async with asyncio.timeout(12):
                    try:
                        while True:
                            value=await sock.recv()
                            assert not isinstance(value,str),"Unexpected success after actual worker loss"
                    except ConnectionClosed:pass
                j=read_journal(root)
                assert admission_state(root) in ("pending","conflict","terminal") and j.phase!="committed"
                assert path.read_bytes()==old_snapshot and database_receipt(root/CHART_DATABASE)==j.intent.marker()
                assert tuple(rows(root,ws))==j.intent.after_rows
            else:
                result=None
                async with asyncio.timeout(15):
                    while result is None:
                        raw=await sock.recv()
                        if isinstance(raw,str):result=json.loads(raw)
                assert result["kind"]=="save_result" and result["operation"]==capture["operation"]
                assert result["captureSequence"]==2 and result["panelDigest"]==capture["panelDigest"] and result["state"]==state
                j=read_journal(root);expected="aborted" if mode=="abort" else "committed"
                assert result["decision"]==expected and j.phase==expected and admission_state(root)=="terminal"
                assert database_receipt(root/CHART_DATABASE)==j.intent.marker(expected)
                if mode=="abort":
                    assert rows(root,ws)==dirty and path.read_bytes()==old_snapshot and result["workspaceRevision"]==saved["revision"]
                else:
                    assert tuple(rows(root,ws))==tuple((*r[:4],r[2],r[3]) for r in dirty)
                    new=await p.host.workspaces.load(saved["snapshotId"])
                    assert new["revision"]==result["workspaceRevision"]!=saved["revision"] and path.read_bytes()==j.intent.after_snapshot
                    assert new["workspace"]["panels"][0]["state"]["state"]==state
            print("PASS actual two-store dirty native editor save",mode,flush=True)
        finally:
            if sock is not None:await sock.close()
            beat.cancel();await asyncio.gather(beat,return_exceptions=True);await owner[0].close();await b.close()

async def main():
    assert os.environ.get("TALYX_NATIVE_DISPOSABLE_EDITOR")=="yes"
    for mode in ("stale_capture","commit","abort","ordinary_conflict","worker_crash"):await case(mode)

if __name__=="__main__":asyncio.run(main())
