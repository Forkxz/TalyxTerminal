"""Original deterministic lesson/routine/reference/compaction workflow parity.
Only synthetic local records/plan; no provider/model call, tool, promotion
authorization, scheduler dispatch or external effects. Original permission
and safe-source predicates remain authority."""
from __future__ import annotations
import asyncio,copy,itertools,json,os,sys,tempfile
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch
ROOT=Path(__file__).resolve().parents[3]
sys.path[:0]=[str(ROOT/"sdk"),str(ROOT/"modules"),str(Path(sys.argv[1]).resolve())]
from agent.backend import store as storage,references,knowledge,changes
from agent.backend.bots import experience_md as codec,service_routines as routines
from agent.backend.memory import service as memory_service
from agent.backend.memory.service import MemoryService
from talyx_sdk import ContractError
import talyx_agent_store_native as native
assert os.getenv("TALYX_NATIVE_DISPOSABLE_AGENT")=="yes"
def clone(x):return json.loads(json.dumps(x,ensure_ascii=False))
def raw(db):return {r[0]:sorted([tuple(v) for v in db.execute(f"SELECT * FROM {r[0]}")],key=repr) for r in db.execute("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name")}

def lesson_fixture(enabled):
    result=[];lessons=[];ts=1767225600.0
    def keep(v):result.append(clone(v));return v
    def record(**fields):
        args=dict(bot_id="synthetic-bot",text="Check inert unit Café 中文",when="local",task_id="task-a",
                  run_id="",source="",state="pending",lesson_id=None,note="",supersedes_id=None,ts=ts)
        args.update(fields)
        if enabled:
            entry,times,tasks,standing,candidate=native.experience_upsert_data(lessons,args,codec)
            # Original policy supplied here expressly false: this fixture never promotes.
            outcome=(entry,times,tasks,standing,candidate,False)
        else:outcome=codec.upsert_lesson(lessons,**args,auto_promote=False)
        return keep(outcome)
    record();record(text="check INERT unit café 中文",task_id="task-b",run_id="r2",ts=ts+1)
    assert record(task_id="task-a",run_id="r3",ts=ts+2)[4] and not lessons[0]["loaded"]
    record(text="Refuted synthetic",state="contradicted",note="inert reason")
    record(text="Replacement synthetic",supersedes_id="L-002")
    record(lesson_id="L-003",text="Edited replacement",state="verified",run_id="r4")
    # Stale snapshot must not overwrite intervening manual edit.
    for i in range(15):
        record(text=f"Local item {i}",task_id=f"t-{i}",ts=ts-40*86400+i)
    for i in lessons[3:]:i["loaded"]=True
    duplicate=copy.deepcopy(lessons[0]);duplicate["id"]="L-999";duplicate["text"]="CHECK inert unit Cafe\u0301 中文"
    # Exact normalize (casefold original, not broad Unicode normalization).
    duplicate2=copy.deepcopy(lessons[0]);duplicate2["id"]="L-998";duplicate2["text"]="check inert unit CAFÉ 中文"
    lessons.extend([duplicate,duplicate2])
    snaps={i["id"]:codec.lesson_signature(i) for i in lessons}
    lessons[0]["text"]="User manually revised after snapshot"
    plan={"merges":[{"keep":"L-001","drop":["L-002"],"text":"stale overwrite"},{"keep":"L-003","drop":["L-999"],"text":"Merged inert"}],
          "updates":[{"id":"L-001","state":"stale","note":"old snapshot"},{"id":"L-003","state":"verified","note":"inert update"},{"id":"L-999","state":"stale"}],
          "demote":["L-001","L-005","missing"]}
    outcome=native.experience_apply_consolidation(lessons,plan,snaps,ts,codec) if enabled else codec.apply_consolidation_items(lessons,plan,snaps,ts)
    keep(outcome);assert outcome[0][0]["text"]=="User manually revised after snapshot"
    assert sum(bool(i.get("loaded")) for i in outcome[0])<=codec.STANDING_LIMIT
    return result

def local_fixture(root,enabled):
    os.environ["TALYX_AGENT_NATIVE_STORE"]="1" if enabled else "0"
    ids=itertools.count(1);clock=itertools.count();result=[]
    uid=lambda:SimpleNamespace(hex=f"{next(ids):032x}")
    def keep(v):result.append(clone(v));return v
    def refuse(code,fn):
        try:fn()
        except ContractError as e:assert e.code==code;keep(e.to_dict())
        else:raise AssertionError(code)
    with patch.object(storage.time,"time",side_effect=lambda:1700000000+next(clock)*.001),patch.object(storage,"uuid4",side_effect=uid),patch.object(references,"uuid4",side_effect=uid),patch.object(memory_service,"uuid4",side_effect=uid):
        s=storage.ConversationStore(root);a=s.create("a")["id"];b=s.create("b")["id"];turn=s.new_turn(a,"a","Synthetic");
        obj=SimpleNamespace(store=s,root=root,runtime_card=lambda turn,value:s.card(turn["conversationId"],turn["id"],value))
        obj.memory=MemoryService(s);k=knowledge.AgentKnowledge(obj);c=changes.Changes(obj);ref=references.References(s)
        assert all((o._native is native)==enabled for o in (k,c,ref,obj.memory))
        s.card(a,turn["id"],{"id":"summary-synthetic","type":"summary","title":"Observed local title",
                              "openTarget":{"module":"quant","panelType":"quant.research","objectId":"object/中文","irrelevant":"discard"}})
        s.card(a,turn["id"],{"id":"answer-synthetic","type":"answer","role":"assistant","text":"Inert",
                              "sources":[{"url":"https://example.invalid/prior"}],"references":[]})
        target={"module":"quant","panelType":"quant.research","objectId":"other"}
        calls=[
            {"state":"completed","action":"platform.panels.open","input":{"type":"chart.chart"},"result":{"panelId":"panel-local"}},
            {"state":"completed","action":"platform.panels.open_target","input":target,"result":{"panelId":"object-panel"}},
            {"state":"completed","action":"agent.search_web","input":{"mode":"page"},"result":{"url":"https://example.invalid/read"}},
            {"state":"completed","action":"agent.search_web","input":{"mode":"search"},"result":{"sources":[{"url":"https://example.invalid/another"}]}},
            {"state":"failed","action":"agent.search_web","input":{"mode":"page"},"result":{"url":"https://example.invalid/failed"}},
        ]
        with s.transaction():
            for i,v in enumerate(calls):s.db.execute("INSERT INTO calls VALUES (?,?,?,?,?)",(f"c{i}",a,turn["id"],f"tool{i}",json.dumps(v)))
            s.db.execute("INSERT INTO calls VALUES (?,?,?,?,?)",("foreign",b,"","t",json.dumps({"state":"completed","action":"agent.search_web","input":{"mode":"page"},"result":{"url":"https://example.invalid/foreign"}})))
        keep(list(ref.panel_targets(a)));panels=keep(ref.observed_panels(a))
        observed=ref.read_sources(a,[{"url":"https://example.invalid/current"},{"url":"https://user:fixture@example.invalid/no"}])
        keep(sorted(observed));assert "https://example.invalid/foreign" not in observed
        text="[Read](https://example.invalid/read) [unseen](https://example.invalid/foreign) [unsafe](https://user:fixture@example.invalid/no) "+ref.panel_url({"module":"quant","panelType":"quant.research","objectId":"object/中文"})+" `panel-local` `object-panel` talyx://unknown/path [old](https://example.invalid/prior)"
        value=keep(asyncio.run(ref.answer(turn,text,[{"url":"https://user:fixture@example.invalid/no"}])))
        assert len(value["references"])==5 and "unseen" in value["text"] and "unsafe" in value["text"] and "talyx://unknown/path" in value["text"]
        for v in value["references"]:keep(ref.read(v["id"],"a"));refuse("target_gone",lambda:ref.read(v["id"],"b"))
        keep(ref.save(turn,"object",target,"Synthetic explicit"))
        for msg,text in [("m1","/compact"),("m2","/compact local"),("m3","ordinary"),("m1","/compact")]:
            with s.transaction():k.queue_compact(turn,{"messageId":msg,"text":text})
        keep(k.compact_pending(turn));k.compact_consumed(["m1"]);keep(k.compact_pending(turn))
        written=obj.memory.write("a",a,"Synthetic memory",scope="workspace")
        card={"id":"remembered","type":"memory","memory":written["memory"],"changeId":written["changeId"]}
        with s.transaction():c.add(turn,"memory",{"callId":written["changeId"],"objectId":written["memory"]["id"],"kind":"created","label":"inert","reversible":True})
        keep(k.memory_decision(turn,card,redo=False));keep(k.memory_decision(turn,card,redo=True))
        refuse("target_gone",lambda:k.release("b",a));k.release("a",a);keep(k.compact_pending(turn))
        fake=SimpleNamespace(store=s,sources={"fixture.events":{"params":{"type":"object","properties":{"key":{"type":"string"}},"additionalProperties":False}}},signal_channels_loaded=False,signal_channels={})
        source={"source":"fixture.events","params":{"key":"old"},"cursor":"c7","subscriptionVersion":4,"subscriptionError":"inert error","subscriptionErrorCode":"inert"}
        for value in ({"source":"fixture.events","params":{"key":"old"}},{"source":"fixture.events","params":{"key":"new"}},{"source":"fixture.events","params":None}):
            rule={};routines._apply_routine_trigger(fake,source,value,rule,"bot",1700000000);keep(rule)
            keep(routines.resume_routine(fake,"a",rule))
        refuse("invalid_input",lambda:routines._apply_routine_trigger(fake,source,{"source":"unknown","params":{}},{},"bot",0))
        refuse("invalid_input",lambda:routines._apply_routine_trigger(fake,source,{"source":"fixture.events","params":{"bad":True}},{},"bot",0))
        tables=raw(s.db);s.close();return result,tables

def main():
    with tempfile.TemporaryDirectory(prefix="agent-workflow-") as td:
        p=Path(td);a=lesson_fixture(False);b=lesson_fixture(True)
        assert a==b,[(i,x,y) for i,(x,y) in enumerate(zip(a,b)) if x!=y]
        c=local_fixture(p/"old",False);d=local_fixture(p/"native",True)
        assert c[0]==d[0],[(i,x,y) for i,(x,y) in enumerate(zip(c[0],d[0])) if x!=y]
        assert c[1]==d[1],[k for k in c[1] if c[1][k]!=d[1][k]]
        print(f"PASS {len(b)} exact original lesson eligibility/upsert/snapshot-consolidation/cap receipts, no promotion")
        print(f"PASS {len(d[0])} exact original scoped references/compaction/memory card/routine metadata results, {len(d[1])} raw tables")
if __name__=="__main__":main()
