"""Real two simultaneously mounted original Chart flows under one actual
fixture owner. Protocol oracle, not native UI proof. No workspace save.
"""
from __future__ import annotations
import asyncio
import json
import os
from urllib.parse import urlencode
import websockets
from websockets.exceptions import ConnectionClosed
from talyx_sdk import wire
from live_native_editor_fixture import fixture,mount,edit,rows,receipts
from live_native_chart_module import bridge,wait_for,closed
from native_editor_host_fixture import validate_slot_bytes

def frame(raw,scope):
    assert isinstance(raw,bytes)
    slots=scope["slots"];validate_slot_bytes(raw,scope,slots)
    return slots[raw[36]],wire.decode(raw[45:])

async def protocol(mode):
    async with fixture("wrong_epoch" if mode=="wrong_epoch" else None,multi=True) as (p,d,authority,approved,saved,before,record):
        ws=approved["workspace"];snapshot=p.host.workspaces._snapshot_path(saved["snapshotId"]).read_bytes()
        b,stamp,owner,beat,body,connect=await mount(p,authority,approved,saved)
        sock=None
        try:
            # Exact full inventory and distinct epochs are mandatory.
            for bad in (body|{"slots":body["slots"][:1]},body|{"slots":[body["slots"][0],body["slots"][0]]},
                        body|{"slots":[body["slots"][0],body["slots"][1]|{"epoch":1}]}):
                invalid=await connect(bad);await closed(invalid);await invalid.close()
            assert not authority.used and rows(d/"data",ws)==before
            sock=await connect(body);ready=json.loads(await sock.recv());scope=ready["scope"]
            assert scope["slots"]==approved["slots"] and ready["editorAuthorized"] is True
            if mode=="wrong_epoch":
                async with asyncio.timeout(10):
                    try:
                        while True:
                            slot,item=frame(await sock.recv(),scope)
                    except ConnectionClosed:pass
                assert rows(d/"data",ws)==before and not receipts(d/"data",ws)
            else:
                docs={};bars=set()
                async with asyncio.timeout(15):
                    while len(docs)!=2 or len(bars)!=2:
                        slot,item=frame(await sock.recv(),scope)
                        if item.get("type")=="document":
                            assert item["document"]["id"]==slot["chart"] and item["revision"]==slot["revision"]
                            docs[slot["chart"]]=item["document"]
                        if item.get("type")=="bars" and item.get("op")=="replace" and item.get("time"):bars.add(slot["chart"])
                assert set(docs)==bars=={v["chart"] for v in scope["slots"]}
                assert not p.host.workspaces.native_chart_previews and len(p.host.workspaces.native_chart_module_owners)==1
                peer=scope["slots"][1]
                if mode=="ordinary_peer":
                    ob,ostamp=await bridge(p)
                    try:
                        url=f"ws://127.0.0.1:{p.port}/m/chart/streams/chart/{peer['chart']}?"+urlencode({"talyx-session":ostamp["session"],"talyx-workspace":ws})
                        async with websockets.connect(url) as ordinary:
                            await ordinary.recv();await wait_for(lambda:not p.host.workspaces.native_chart_module_owners)
                            await sock.close()
                    finally:await ob.close()
                    assert rows(d/"data",ws)==before and not receipts(d/"data",ws)
                else:
                    command=edit(scope,record);await sock.send(json.dumps(command))
                    ack=None;advanced=None
                    async with asyncio.timeout(15):
                        while ack is None or advanced is None:
                            raw=await sock.recv()
                            if isinstance(raw,str):
                                ack=json.loads(raw)
                                assert ack["scope"]==scope and ack["operation"]==command["operation"] and ack["result"]["syncedCharts"]==[]
                            else:
                                slot,item=frame(raw,scope)
                                if item.get("type")=="document":
                                    if slot["chart"]==peer["chart"]:
                                        assert item["revision"]==peer["revision"] and item["document"]==docs[peer["chart"]]
                                    elif item["revision"]==scope["baseRevision"]+1:advanced=item["document"]
                    original={r[0]:r for r in before};actual={r[0]:r for r in rows(d/"data",ws)}
                    assert actual[peer["chart"]]==original[peer["chart"]]
                    target=scope["chart"]
                    assert actual[target][2]==original[target][2]+1 and actual[target][4:]==original[target][4:]
                    assert json.loads(actual[target][3])==advanced and len(receipts(d/"data",ws))==1
            assert p.host.workspaces._snapshot_path(saved["snapshotId"]).read_bytes()==snapshot
            print("PASS two actual original private Chart flows",mode,flush=True)
        finally:
            if sock is not None:await sock.close()
            beat.cancel();await asyncio.gather(beat,return_exceptions=True);await owner[0].close();await b.close()

async def main():
    assert os.environ.get("TALYX_NATIVE_DISPOSABLE_EDITOR")=="yes"
    for mode in ("wrong_epoch","ordinary_peer","commit"):await protocol(mode)

if __name__=="__main__":asyncio.run(main())
