"""Actual original Bot methods on isolated databases, without starting any
worker, model, tool or network. Compare exact persisted records and pure
calendar/round decisions."""
from __future__ import annotations
import copy
from datetime import datetime
import itertools
import json
import os
from pathlib import Path
import sys
import tempfile
from types import SimpleNamespace
from unittest.mock import patch
from zoneinfo import ZoneInfo

ROOT=Path(__file__).resolve().parents[3]
sys.path[:0]=[str(ROOT/"sdk"),str(ROOT/"modules"),str(Path(sys.argv[1]).resolve())]
from agent.backend import store as original
from agent.backend.bots.service import Bots
from agent.backend.bots.service_routines import build_directory,list_schedules
from agent.backend.bots.records import SCHEMA,group_handoff
from agent.backend.bots.schedules import due_run,next_due
from agent.backend.bots import worker as bot_worker
from talyx_sdk import ContractError
import talyx_agent_store_native as native

assert os.getenv("TALYX_NATIVE_DISPOSABLE_AGENT")=="yes"

def fixture(root, enabled):
    os.environ["TALYX_AGENT_NATIVE_STORE"]="1" if enabled else "0"
    clock=itertools.count();ids=itertools.count(1);wakes=itertools.count(1)
    observed=[];events=[]
    def keep(v):
        observed.append(json.loads(json.dumps(v,ensure_ascii=False)))
        return v
    def refuse(code,f):
        try:f()
        except ContractError as exc:
            assert exc.code==code
            keep(exc.to_dict())
        else:raise AssertionError("refusal expected")
    with patch.object(original.time,"time",side_effect=lambda:1700000000+next(clock)*0.001),patch.object(original,"uuid4", side_effect=lambda:SimpleNamespace(hex=f"{next(ids):032x}")),patch.object(bot_worker,"identity",side_effect=lambda:f"wake-{next(wakes)}"):
        store=original.ConversationStore(root,on_event=events.append)
        assert (store._native_core is native)==enabled
        bots=Bots.__new__(Bots)
        bots.store,bots.db=store,store.db
        bots.agent=SimpleNamespace(
            update_conversation=lambda conv,ws,changes:store.update(conv,ws,changes),
        )
        bots.db.executescript(SCHEMA)
        bots.visible={}
        bots.sources={}
        bots.worker=bot_worker.BotWorker(bots)  # never started
        a={"id":"bot-a","name":"Alpha","model":None,"permission":"read_only","memoryOn":True,"intro":"Fixture","duty":"Synthetic","paused":False}
        b={**a,"id":"bot-b","name":"Beta","paused":True}
        g={"id":"group-1","name":"Group","members":["bot-a","bot-b"],"rounds":0,"limitNotified":False}
        with store.transaction():
            bots.put("ws-a","bot",a);bots.put("ws-a","bot",b);bots.put("ws-a","group",g)
            bots.put("ws-b","bot",{**a,"id":"foreign"})
        keep(bots.entries("ws-a"));keep(bots.entries("ws-b"))
        keep(bots.entry("ws-a","bot-a","bot"))
        refuse("not_found",lambda:bots.entry("ws-b","bot-a"))
        refuse("not_found",lambda:bots.entry("ws-a","bot-a","group"))
        refuse("not_found",lambda:bots.routine("ws-a","missing"))
        with store.transaction():
            line_a=keep(bots.line("ws-a",a,"bot-a"))
            group_a=keep(bots.line("ws-a",a,"group-1"))
            group_b=keep(bots.line("ws-a",b,"group-1"))
            keep(bots.line("ws-a",a,"group-1"))
            refuse("invalid_input",lambda:bots.line("ws-a",{**a,"id":"not-member"},"group-1"))
            bots.message("ws-a","group-1",None,"Synthetic α",mentions=["bot-a"])
            bots.visible["ws-a"]={"panel":"group-1"}
            bots.message("ws-a","group-1","bot-a","reply β",reply={"bot":"bot-a","text":"α"},turn="turn-fixture")
            bots.message("ws-a","bot-a",None,"different line")
        keep(bots.entry("ws-a","group-1"));keep(bots.entry("ws-a","bot-a"))
        keep(bots.recent_posts("ws-a","group-1","bot-b",1700000100))
        keep(bots.recent_posts("ws-b","group-1","bot-b",1700000100))
        chat=keep(store.create("ws-a",title="Chat"))["id"]
        r={"id":"routine-chat","botId":None,"conversationId":chat,"name":"schedule","instruction":"Synthetic; no execution","when":"daily","active":True,"start":1699990000,"nextDue":1700000000,"kind":"schedule","rrule":"FREQ=DAILY","zone":"UTC"}
        rbot={**r,"id":"routine-bot","botId":"bot-b","conversationId":group_b}
        with store.transaction():
            bots.write_routine("ws-a",r);bots.write_routine("ws-a",rbot)
        keep(bots.routine("ws-a",r["id"]));refuse("not_found",lambda:bots.routine("ws-b",r["id"]))
        keep(list_schedules(bots,"ws-a"));keep(build_directory(bots,"ws-a"))
        # Original tick persists queue/coalescing decisions; no run is dispatched.
        entries={a["id"]:a,b["id"]:b}
        first=1700000100
        bots.worker.tick("ws-a",first,False,[r,rbot],entries)
        keep(bots.routine("ws-a",r["id"]));keep(bots.routine("ws-a",rbot["id"]))
        later=max(r["nextDue"],rbot["nextDue"])+1
        bots.worker.tick("ws-a",later,True,[r,rbot],entries)
        keep(bots.routine("ws-a",r["id"]));keep(bots.routine("ws-a",rbot["id"]))
        # Actual bounded external-event backlog is represented by synthetic
        # records only; never subscribe to a source or dispatch to a bot.
        with store.transaction():
            def cause(start,count):
                return {"kind":"event","routineId":"fixture-event","events":[{"seq":n,"payload":{"synthetic":"α"*5000 if n%13==0 else "fixture"}} for n in range(start,start+count)]}
            receipt=keep(bots.worker.queue("ws-a","bot-a","group-1",group_a,cause(1,25),"original instruction",first))
            assert bots.worker.queue("ws-a","bot-a","group-1",group_a,cause(26,17),"ignored changed instruction",later)==receipt
            assert bots.worker.queue("ws-a","bot-a","group-1",group_a,cause(43,4),"ignored",later)==receipt
            record=bots.db.execute("SELECT cause,instruction FROM bot_wakes WHERE id=?",(receipt,)).fetchone()
            parsed=keep(json.loads(record["cause"]))
            assert len(parsed["events"])==20 and parsed["omittedEvents"]==26
            assert parsed["count"]==3 and record["instruction"]=="original instruction"
            keep(bots.worker.queue("ws-a","bot-a","group-1",group_a,{"kind":"mention"},"separate",later,key="fixture-key"))
        # Round limit state is actually implemented in Rust on root worker path too.
        for limit in [0,1,2,5]:
            group=copy.deepcopy(g)
            for _ in range(8):
                result=native.bot_group_handoff(group,limit) if enabled else group_handoff(group,limit)
                keep([result,group])
        tz=ZoneInfo("America/New_York")
        for day in [(2024,3,9),(2024,11,2),(2025,3,8),(2025,11,1)]:
            start=datetime(*day,2,30,tzinfo=tz).timestamp()
            for rule in ["FREQ=DAILY","FREQ=WEEKLY;BYDAY=MO,WE,FR","FREQ=DAILY;COUNT=2"]:
                routine={**r,"start":start,"zone":tz.key,"rrule":rule,"nextDue":start}
                for offset in [-1,0,86400,172800,12*86400]:
                    for returning,paused in [(False,False),(True,False),(True,True)]:
                        now=start+offset
                        result=native.bot_due_run(routine,now,returning,paused,next_due) if enabled else due_run(routine,now,returning,paused)
                        keep(result)
        tables=store.db.execute("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name").fetchall()
        raw={row[0]:[tuple(r) for r in store.db.execute(f"SELECT * FROM {row[0]} ORDER BY rowid")] for row in tables}
        assert len(raw["bot_wakes"])==5  # coalesced schedule, two skipped, event backlog, mention
        assert all(row[8] is None for row in raw["bot_wakes"]) # never dispatched
        store.close()
    return observed,events,raw

with tempfile.TemporaryDirectory(prefix="talyx-bot-native-oracle-") as tmp:
    root=Path(tmp)
    left=fixture(root/"old",False);right=fixture(root/"native",True)
    for i,(a,b) in enumerate(zip(left[0],right[0])):assert a==b,(i,a,b)
    assert len(left[0])==len(right[0])
    assert left[1]==right[1]
    for name,rows in left[2].items():assert rows==right[2][name],name
    print(f"PASS {len(right[0])} exact Bot results/refusals/DST and round decisions, {len(right[1])} identical committed notifications, {len(right[2])} raw SQLite tables")
    print(json.dumps({name:len(rows) for name,rows in right[2].items()},sort_keys=True))
    print("PASS actual original BotWorker tick persists coalesced active and skipped wakes; zero turn IDs or dispatched runs")
