"""Real Market module original read-only list + two actual Chart editor slots.
Protocol oracle; the separate native GUI test must prove physical navigation.
"""
from __future__ import annotations
import asyncio
import copy
import hashlib
import json
import os
from uuid import uuid4
from pathlib import Path
from contextlib import closing
import sqlite3

from websockets.exceptions import ConnectionClosed
from host.native_dirty_save import digest,read_journal
from host.native_mixed_save import inventory
from live_native_dirty_save_fixture import coherent_edit
from live_native_editor_fixture import fixture,mount,rows
from talyx_sdk.native_save_fence import admission_state

def market_contents(root):
    # Actual persisted files excluding transient SQLite -wal/-shm bookkeeping;
    # for SQLite inspect all logical rows including table schema.
    files={}
    for p in sorted(root.rglob("*")):
        if not p.is_file() or p.name.endswith(("-wal","-shm","-journal")):continue
        if p.suffix in (".sqlite",".sqlite3",".db"):
            with closing(sqlite3.connect(p.as_uri()+"?mode=ro",uri=True)) as db:
                db.execute("PRAGMA query_only=ON");files[str(p.relative_to(root))]=[str(v) for v in db.iterdump()]
        else:files[str(p.relative_to(root))]=hashlib.sha256(p.read_bytes()).hexdigest()
    return files

def market_evidence(root):
    # The original Chart stream performs a real bounded synthetic-history
    # read in the original Market worker. That may extend fetched coverage
    # asynchronously after the first coherent bars. Capture the actual JSON
    # as well as every file/SQLite row; never ignore an arbitrary pointer.
    seed=json.loads((root/"native-market-fixture-scope.json").read_text())
    key=f"series/{seed['instrumentId']}/ohlcv.last.continuous.1m/pointer.json"
    pointer=json.loads((root/key).read_text())
    return market_contents(root),key,pointer

def verify_market(root,before):
    files,key,old=before
    current=market_contents(root)
    changes={k:(files.get(k),current.get(k)) for k in files.keys()|current.keys()
             if files.get(k)!=current.get(k)}
    if not changes:return
    assert set(changes)=={key} and key in files and key in current,changes
    path=root/key;new=json.loads(path.read_text())
    changed={field for field in old.keys()|new.keys() if old.get(field)!=new.get(field)}
    print("Original local Chart history read pointer fields",changed,"before",old,"after",new,flush=True)
    assert changed=={"spans"} and new["revision"]==old["revision"]
    # Original SeriesStore "have" describes fetched ranges, not added rows.
    # Exact bounded monotonic coverage only. All parts, hashes, identity,
    # row count and revision are otherwise byte/logically unchanged.
    limit=14*24*3600*10**9
    assert all(s=="have" and a<b and b-a<=limit for a,b,s in new["spans"])
    assert all(s=="have" and any(c<=a<b<=d for c,d,_ in new["spans"]) for a,b,s in old["spans"])
    for name,sha in new.get("partHashes",{}).items():
        assert name in new["parts"].values() and hashlib.sha256((path.parent/name).read_bytes()).hexdigest()==sha

async def case(mode):
    async with fixture(multi=True,save=True,mixed=True,save_fault="abort_after_database" if mode=="abort" else None) as (p,d,a,approved,saved,before,record):
        ws=approved["workspace"];root=d/"data";market=root/"modules/market"
        path=p.host.workspaces._snapshot_path(saved["snapshotId"]);old=path.read_bytes()
        b,stamp,owner,beat,body,connect=await mount(p,a,approved,saved)
        sock=None
        try:
            sock=await connect(body);ready=json.loads(await sock.recv());scope=ready["scope"]
            data=json.loads(await sock.recv())
            assert data["kind"]=="market_inventory" and data["scope"]==scope
            assert digest(data["data"])==scope["market"]["inventoryDigest"]
            assert data["data"]["sources"]["sources"] and data["data"]["watchlists"]["view"]=="list"
            ack=await coherent_edit(sock,scope,record)
            dirty=rows(root,ws);before_market=market_evidence(market)
            loaded=await p.host.workspaces.load(saved["snapshotId"])
            state=copy.deepcopy(loaded["workspace"]["panels"][0]["state"]["state"]);state["revisions"][scope["chart"]]=ack["result"]["revision"]
            market_state=copy.deepcopy(loaded["workspace"]["panels"][1]["state"]["state"]);market_state["area"]="watchlists"
            capture={"operation":uuid4().hex,"sequence":2,"panelDigest":digest(state),"panelState":state,
                     "marketState":market_state,"marketInventoryDigest":scope["market"]["inventoryDigest"],
                     "inventoryDigest":digest(inventory(scope,state,market_state))}
            if mode=="stale_market":capture["marketInventoryDigest"]="0"*64
            if mode=="foreign_state":capture["marketState"]["area"]="screener";capture["inventoryDigest"]=digest(inventory(scope,state,capture["marketState"]))
            await sock.send(json.dumps({"kind":"save","scope":scope,"capture":capture,"confirmed":True}))
            result=None
            async with asyncio.timeout(15):
                try:
                    while result is None:
                        raw=await sock.recv()
                        if isinstance(raw,str):result=json.loads(raw)
                except ConnectionClosed:pass
            if mode in ("stale_market","foreign_state"):
                assert result is None and rows(root,ws)==dirty and path.read_bytes()==old and admission_state(root)=="clear"
            else:
                assert result["marketState"]==market_state and result["inventoryDigest"]==capture["inventoryDigest"]
                j=read_journal(root)
                assert result["decision"]==("committed" if mode=="commit" else "aborted")
                assert j.phase==result["decision"] and admission_state(root)=="terminal"
                if mode=="commit":
                    current=await p.host.workspaces.load(saved["snapshotId"])
                    assert current["workspace"]["panels"][1]["state"]["state"]==market_state
                    assert tuple(rows(root,ws))==j.intent.after_rows and path.read_bytes()==j.intent.after_snapshot
                else:assert rows(root,ws)==dirty and path.read_bytes()==old
            verify_market(market,before_market)
            print("PASS actual mixed Chart+Market save",mode,"read-only Market inventory",len(data["data"]["sources"]["sources"]),len(data["data"]["watchlists"]["watchlists"]),flush=True)
        finally:
            if sock is not None:await sock.close()
            beat.cancel();await asyncio.gather(beat,return_exceptions=True);await owner[0].close();await b.close()

async def main():
    for mode in ("commit","abort","stale_market","foreign_state"):await case(mode)

if __name__=="__main__":asyncio.run(main())
