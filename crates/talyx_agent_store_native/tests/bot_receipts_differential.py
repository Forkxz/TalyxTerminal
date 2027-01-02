"""Original BotWorker dispatch/finish receipt flow with inert local adapters.
No worker loop, provider, tools, real notification or external action starts.
"""
import asyncio
import itertools
import json
import os
from pathlib import Path
import sys
import tempfile
from types import SimpleNamespace
from unittest.mock import patch
ROOT=Path(__file__).resolve().parents[3]
sys.path[:0]=[str(ROOT/"sdk"),str(ROOT/"modules"),str(Path(sys.argv[1]).resolve())]
from agent.backend import store as original
from agent.backend.bots.service import Bots
from agent.backend.bots.records import SCHEMA
from agent.backend.bots import worker
from talyx_sdk import ContractError
import talyx_agent_store_native as native
assert os.getenv("TALYX_NATIVE_DISPOSABLE_AGENT")=="yes"

async def fixture(root,enabled):
    os.environ["TALYX_AGENT_NATIVE_STORE"]="1" if enabled else "0"
    clock=itertools.count();ids=itertools.count(1);notices=[];admitted=[];changed=[];events=[];results=[]
    def keep(v):results.append(json.loads(json.dumps(v)));return v
    with patch.object(original.time,"time",side_effect=lambda:1700000000+next(clock)*.001), patch.object(original,"uuid4",side_effect=lambda:SimpleNamespace(hex=f"{next(ids):032x}")):
        store=original.ConversationStore(root,on_event=events.append)
        bots=Bots.__new__(Bots);bots.store,bots.db=store,store.db;bots.db.executescript(SCHEMA)
        bots.visible={};bots.sources={}
        async def inert_wake(cid,ws,text,*,cause,request_id):
            admitted.append((cid,ws,text,cause,request_id))
            if text=="refusal":raise ContractError("model_missing","Synthetic model unavailable")
            # Receipt fixture only, no original scheduler/model/provider starts.
            return store.new_turn(cid,ws,text,wake=cause)
        def inert_send(cid,ws,text,view,selected,*,supplemental):
            admitted.append((cid,ws,text,"user",supplemental))
            return store.new_turn(cid,ws,text,view=view,attachments=selected)
        async def inert_notice(*a,**kw):notices.append([a,kw])
        bots.agent=SimpleNamespace(wake=inert_wake,send_admitted=inert_send,
            usage=SimpleNamespace(group_status=lambda bot:{"paused":bot=="budget"}),
            attachment=lambda *a: (_ for _ in ()).throw(AssertionError("No attachments")))
        bots.changed=changed.append;bots.notify=inert_notice
        w=worker.BotWorker(bots);bots.worker=w
        defs={}
        for id in ["alpha","paused","budget","missing"]:
            b={"id":id,"name":id,"model":None,"permission":"read_only","memoryOn":False,"intro":"Fixture","duty":"Fixture","paused":id=="paused","failures":0}
            with store.transaction():bots.put("w","bot",b)
            defs[id]=b
        def queue(id,bot=None,ws="w",text="fixture",kind="schedule"):
            cid=store.create(ws,title=id,kind="bot" if bot else "chat",bot_id=bot,line_id=bot)["id"]
            with store.transaction():w.queue(ws,bot,bot or cid,cid,{"kind":kind},text,original.time.time(),key=id)
            return cid
        c=queue("completed","alpha");queue("quiet");queue("skip","budget");queue("paused","paused")
        queue("refused","missing",text="refusal");queue("foreign",ws="foreign")
        queue("user",kind="you")
        await w.dispatch("w")
        rows=lambda:[tuple(x) for x in store.db.execute("SELECT id,turn_id,result FROM bot_wakes ORDER BY rowid")]
        keep(rows());assert {r[0]:r[2] for r in rows()}["skip"]=="skipped"
        assert {r[0]:r[2] for r in rows()}["refused"]=="failed"
        assert not any(x[1] for x in rows() if x[0] in {"paused","foreign"})
        turn_ids={x[0]:x[1] for x in rows() if x[1]}
        assert set(turn_ids)=={"completed","quiet","user"}
        # Original approval pseudo-event receives only an inert notification
        # adapter. No approval is granted and no tool is called.
        t=turn_ids["completed"]
        store.state(t,"running")
        approval=store.request_approval(t,"fixture-call","fixture-action","fixture_no_execution",{},{"risks":["write"]})
        await w.finish("w");await w.finish("w")
        assert len([n for n in notices if n[0][4]==approval["id"]])==1
        with store.transaction():
            store.decide(approval["id"],"w",approval["version"],"deny","Synthetic refusal")
        store.card(c,t,{"id":"answer-fixture","type":"answer","role":"assistant","text":"  Fixture result  ","references":[],"sources":[],"view":None,"attachments":[]})
        store.state(t,"completed")
        store.state(turn_ids["quiet"],"completed")
        store.state(turn_ids["user"],"cancelled")
        await w.finish("w");keep(rows())
        assert {r[0]:r[2] for r in rows()}=={"completed":"done","quiet":"quiet","skip":"skipped","paused":None,"refused":"failed","foreign":None,"user":"stopped"}
        previous=list(notices);await w.finish("w");assert notices==previous
        if enabled:
            def refuse(fn):
                try:
                    with store.transaction():fn()
                except RuntimeError:return
                raise AssertionError("foreign/stale receipt accepted")
            turn=store.turn(t)
            try:native.bot_pending_result(store,"w","foreign","failed")
            except RuntimeError:pass
            else:raise AssertionError("write outside original transaction")
            assert not store.db.in_transaction
            refuse(lambda:native.bot_link(store,"foreign","foreign",c,turn))
            refuse(lambda:native.bot_link(store,"w","completed",c,turn))
            refuse(lambda:native.bot_finish_receipt(store,"w","completed",turn,"done"))
            refuse(lambda:native.bot_pending_result(store,"w","foreign","failed"))
        # Additional terminal receipts seeded directly; no scheduler/dispatch.
        for state,expected in [("failed","failed"),("interrupted","stopped"),("budget_exceeded","skipped"),("completed","quiet")]:
            wid="terminal-"+state;cid=queue(wid)
            receipt=store.new_turn(cid,"w","Synthetic terminal",wake={"kind":"schedule"})
            if state=="completed":
                store.card(cid,receipt["id"],{"id":"answer-no-reply","type":"answer","role":"assistant","text":" NO_REPLY ","references":[],"sources":[],"view":None,"attachments":[]})
            with store.transaction():
                if enabled:
                    native.bot_link(store,"w",wid,cid,receipt)
                else:
                    store.db.execute("UPDATE bot_wakes SET turn_id=? WHERE id=?",(receipt["id"],wid))
            terminal=store.state(receipt["id"],state)
            if enabled:
                refuse(lambda:native.bot_finish_receipt(store,"w",wid,{**terminal,"state":"running"},expected))
                refuse(lambda:native.bot_finish_receipt(store,"w",wid,terminal,"invalid"))
            # Original finish must own the same transaction; rollback a
            # prepared result and then settle once by the real path.
            try:
                with store.transaction():
                    if enabled:native.bot_finish_receipt(store,"w",wid,terminal,expected)
                    else:store.db.execute("UPDATE bot_wakes SET result=? WHERE id=?",(expected,wid))
                    raise RuntimeError("fixture rollback")
            except RuntimeError:pass
            assert store.db.execute("SELECT result FROM bot_wakes WHERE id=?",(wid,)).fetchone()[0] is None,(enabled,state,store.db.in_transaction,store.db.execute("SELECT result FROM bot_wakes WHERE id=?",(wid,)).fetchone()[0])
            await w.finish("w")
            keep(dict(store.db.execute("SELECT id,turn_id,result FROM bot_wakes WHERE id=?",(wid,)).fetchone()))
            assert results[-1]["result"]==expected
        keep(admitted);keep(notices);keep(changed)
        tables=store.db.execute("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name").fetchall()
        raw={row[0]:[tuple(r) for r in store.db.execute(f"SELECT * FROM {row[0]} ORDER BY rowid")] for row in tables}
        store.close()
        return results,events,raw

async def main():
    with tempfile.TemporaryDirectory(prefix="talyx-native-bot-receipts-") as td:
        root=Path(td);a=await fixture(root/"old",False);b=await fixture(root/"native",True)
        for i,(x,y) in enumerate(zip(a[0],b[0])):assert x==y,(i,x,y)
        assert a[1]==b[1]
        for n,v in a[2].items():assert v==b[2][n],n
        print(f"PASS {len(b[0])} exact Bot receipt/inert adapter comparisons, {len(b[1])} original event notices, {len(b[2])} raw SQLite tables")
        print("PASS original pending/paused/budget/refused/foreign/terminal and approval notice bookkeeping; stale/foreign commit refused; no real dispatch/provider/notifications")
asyncio.run(main())
