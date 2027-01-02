"""Deterministic oracle across the original and native paths. Only synthetic
SQLite data, no provider, external tool, network or actual approval execution."""
from __future__ import annotations
import itertools
import json
import os
from pathlib import Path
import sys
import tempfile
from types import SimpleNamespace
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[3]
sys.path[:0] = [str(ROOT/"sdk"), str(ROOT/"modules")]
from agent.backend import store as original
from talyx_sdk import ContractError

assert os.getenv("TALYX_NATIVE_DISPOSABLE_AGENT") == "yes"
sys.path.insert(0, str(Path(sys.argv[1]).resolve()))
import talyx_agent_store_native

def exercise(root, native):
    os.environ["TALYX_AGENT_NATIVE_STORE"] = "1" if native else "0"
    counter = itertools.count()
    ids = itertools.count(1)
    notifications = []
    results = []
    def keep(value):
        results.append(json.loads(json.dumps(value, ensure_ascii=False)))
        return value
    def refused(code, action):
        try:action()
        except ContractError as exc:
            assert exc.code == code, exc
            keep(exc.to_dict())
        else:raise AssertionError(f"expected {code}")
    with patch.object(original.time,"time",side_effect=lambda:1700000000 + next(counter)*0.000123), patch.object(original,"uuid4",side_effect=lambda:SimpleNamespace(hex=f"{next(ids):032x}")):
        store = original.ConversationStore(root,on_event=lambda v: notifications.append(v))
        assert (store._native_core is talyx_agent_store_native) == native
        a = keep(store.create("workspace-a", title="会话 α"))["id"]
        b = keep(store.create("workspace-b", title="Other"))["id"]
        for n in range(26):keep(store.create("workspace-a", title=f"page {n}"))
        keep(store.update(a,"workspace-a",{"pinned":True}))
        keep(store.list("workspace-a",0));keep(store.list("workspace-a",25))
        keep(store.panel_conversation("workspace-a",a));keep(store.panel_conversation("workspace-b",a))
        refused("target_gone",lambda:store.conversation(a,"workspace-b"))
        refused("target_gone",lambda:store.turn("missing"))
        refused("target_gone",lambda:store.events(a,"workspace-b"))
        refused("target_gone",lambda:store.read(a,"workspace-b"))
        with store.transaction():
            store.db.execute("INSERT INTO attachments VALUES (?,?,?)",("attachment-1",a,original.encode({"name":"合成材料.txt"})))
        t=keep(store.new_turn(a,"workspace-a","Synthetic α🙂",attachments=("attachment-1",)))["id"]
        keep(store.state(t,"running"))
        with store.transaction():
            keep(store.remember_send(a,"request1","fixture-identity",t))
        keep(store.sent_request(a,"request1","fixture-identity"))
        keep(store.sent_request(b,"request1","fixture-identity"))
        refused("conflict",lambda:store.sent_request(a,"request1","different"))
        keep(store.call(t,"tool1","call1","fixture_no_execution",{"fixture":True}))
        store.finish_call("call1",host_id="synthetic-receipt",result={"fixture":True},response={"ok":True})
        keep(store.call(t,"tool2","call2","fixture_no_execution",{},child_run_id="child-2"))
        store.finish_call("call2",error={"code":"fixture"})
        keep(store.calls(t))
        with store.transaction():
            store.db.execute("INSERT INTO child_runs VALUES (?,?,?,?)",("child-2",a,t,original.encode({"businessRunning":True})))
        keep(store.card(a,t,{"id":"task_1","type":"task","state":"running"}))
        keep(store.pending_business_turns(a));keep(store.pending_business_turns(a,exclude_call_id="1"))
        with store.transaction():
            store.db.execute("DELETE FROM child_runs WHERE id='child-2'")
        keep(store.pending_business_turns(a,exclude_call_id="1"))
        keep(store.active(a));keep(store.unread(a));store.seen(a);keep(store.unread(a))
        group={"id":"process-1","type":"process_group","steps":[{"id":"s1","state":"running"}]}
        keep(store.card(a,t,group))
        # A later arrival preserves prior process-step identity/order.
        group["steps"].append({"id":"s2","state":"running"})
        keep(store.card(a,t,group))
        ap1=keep(store.request_approval(t,"fixture-call1","receipt1","fixture_no_execution",{"synthetic":True},{"fixture":True}))["id"]
        ap2=keep(store.request_approval(t,"fixture-call2","receipt2","fixture_no_execution",{},{}))["id"]
        ap3=keep(store.request_approval(t,"fixture-call3","receipt3","fixture_no_execution",{}, {}, child_run_id="child-1"))["id"]
        keep(store.approval_for(t,"fixture-call2"))
        refused("target_gone",lambda:store.approval(ap1,"workspace-b"))
        refused("target_gone",lambda:store.decide(ap1,"workspace-b",1,"allow"))
        refused("conflict",lambda:store.decide(ap1,"workspace-a",2,"allow"))
        refused("invalid_input",lambda:store.decide(ap1,"workspace-a",1,"unknown"))
        keep(store.decide(ap1,"workspace-a",1,"allow"))
        assert store.turn(t)["state"] == "waiting_approval"
        refused("conflict",lambda:store.decide(ap1,"workspace-a",1,"allow"))
        keep(store.consume_approval(ap1))
        refused("permission_denied",lambda:store.consume_approval(ap1))
        keep(store.decide(ap2,"workspace-a",1,"deny","fixture"))
        store.invalidate_approvals(t,"child stopped",child_run_id="child-1")
        keep(store.approval(ap3,"workspace-a"))
        ap4=keep(store.request_approval(t,"fixture-call4","receipt4","fixture_no_execution",{},{}))["id"]
        keep(store.decide(ap4,"workspace-a",1,"deny","expired fixture",expired=True))
        assert store.turn(t)["state"]=="running"
        refused("conflict",lambda:store.delete(a,"workspace-a"))
        keep(store.state(t,"budget_exceeded",error={"code":"fixture"}))
        assert store.turn(t)["state"]=="budget_exceeded"
        keep(store.state(t,"running")) # terminal cannot revive
        # Standalone approvals retain original terminal-turn exception.
        ap5=keep(store.request_approval(t,"fixture-call5","receipt5","experience_promote_lesson",{}, {}, pause_turn=False))["id"]
        keep(store.decide(ap5,"workspace-a",1,"allow"))
        keep(store.consume_approval(ap5))
        # Many journal rows, one coherent 54-card disclosure crossing the 50 boundary.
        older=keep(store.new_turn(a,"workspace-a","old"))["id"]
        keep(store.card(a,older,{"id":"older-answer","type":"answer","role":"assistant","text":"old"}))
        keep(store.state(older,"completed"))
        large=keep(store.new_turn(a,"workspace-a","large",wake={"kind":"synthetic","events":[{"fixture":True}]}))["id"]
        for n in range(54):keep(store.card(a,large,{"id":f"large-{n}","type":"answer","role":"assistant","text":f"synthetic {n}"}))
        keep(store.state(large,"completed"))
        page=keep(store.read(a,"workspace-a"))
        assert len(page["cards"])==54 and page["nextBefore"] is not None
        assert "events" not in page["turns"][-1]["wake"]
        keep(store.read(a,"workspace-a",before=page["nextBefore"]))
        with store.transaction():
            for n in range(51):store.event(a,None,"fixture",{"n":n})
        journal=keep(store.events(a,"workspace-a"))
        assert len(journal["items"])==100 and journal["nextAfter"] is not None
        keep(store.events(a,"workspace-a",journal["nextAfter"]))
        callbacks_before=len(notifications); seq_before=store.db.execute("SELECT MAX(seq) FROM events").fetchone()[0]
        try:
            with store.transaction():
                store.card(a,large,{"id":"rolled-back","type":"answer","role":"assistant","text":"do not persist"})
                raise RuntimeError("synthetic rollback")
        except RuntimeError:pass
        assert len(notifications)==callbacks_before and not store.pending_events
        assert store.db.execute("SELECT MAX(seq) FROM events").fetchone()[0]==seq_before
        assert store.db.execute("SELECT id FROM cards WHERE id='rolled-back'").fetchone() is None
        # Persist abandoned running turn/approval, then restart and recover.
        abandoned=keep(store.new_turn(a,"workspace-a","restart"))["id"]
        keep(store.state(abandoned,"running"))
        ap6=keep(store.request_approval(abandoned,"fixture-lost","receipt6","fixture_no_execution",{},{}))["id"]
        store.close()
        # Same schema and sole authority on reopen, including the opposite path.
        os.environ["TALYX_AGENT_NATIVE_STORE"]="0" if native else "1"
        store=original.ConversationStore(root,on_event=lambda v:notifications.append(v))
        assert (store._native_core is talyx_agent_store_native) != native
        assert store.turn(abandoned)["state"]=="interrupted"
        assert store.approval(ap6,"workspace-a")["state"]=="interrupted"
        keep(store.read(a,"workspace-a"));keep(store.events(a,"workspace-a",journal["nextAfter"]))
        refused("target_gone",lambda:store.delete(a,"workspace-b"))
        store.delete(b,"workspace-b");keep(store.panel_conversation("workspace-b",b))
        refused("target_gone",lambda:store.conversation(b,"workspace-b"))
        tables=store.db.execute("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name").fetchall()
        database={row[0]:[tuple(r) for r in store.db.execute(f"SELECT * FROM {row[0]} ORDER BY rowid")] for row in tables}
        store.close()
    return results,notifications,database

with tempfile.TemporaryDirectory(prefix="talyx-agent-store-oracle-") as temp:
    root=Path(temp)
    old=exercise(root/"original", False)
    new=exercise(root/"native", True)
    for i,(left,right) in enumerate(zip(old[0],new[0])):
        assert left==right, (i,left,right)
    assert len(old[0])==len(new[0])
    for i,(left,right) in enumerate(zip(old[1],new[1])):
        assert left==right,(i,left,right)
    assert len(old[1])==len(new[1])
    for name,left in old[2].items():
        assert left==new[2][name],name
    counts={k:len(v) for k,v in new[2].items()}
    print(f"PASS {len(new[0])} exact return/refusal results, {len(new[1])} identical committed notifications, {len(new[2])} exact SQLite tables (raw rows including JSON order)")
    print(json.dumps(counts,sort_keys=True))
    # Native opt-in fails closed if not in disposable fixture, before opening DB.
    os.environ["TALYX_AGENT_NATIVE_STORE"]="1"
    os.environ.pop("TALYX_NATIVE_DISPOSABLE_AGENT")
    try:original.ConversationStore(root/"must-not-open")
    except RuntimeError as exc:assert "disposable" in str(exc)
    else:raise AssertionError("fixture guard failed")
    assert not (root/"must-not-open").exists()
    print("PASS fixture-only native opt-in refusal before database open")
    os.environ["TALYX_NATIVE_DISPOSABLE_AGENT"]="yes"
    with patch.dict(sys.modules, {"talyx_agent_store_native":None}):
        try:original.ConversationStore(root/"missing-extension")
        except ModuleNotFoundError:pass
        else:raise AssertionError("missing extension silently fell back")
    assert not (root/"missing-extension").exists()
    print("PASS missing native extension refusal before database open")
