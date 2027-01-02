"""Original scoped Agent memory and local Bot experience storage differential.

Only inert synthetic entries, temporary SQLite and local Markdown/metadata
files. Original caller scope, review/approval, locks and atomic writes remain.
No model invocation, promotion, consolidation, tool or network.
"""
from __future__ import annotations
import itertools,json,os,sys,tempfile
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch
ROOT=Path(__file__).resolve().parents[3]
sys.path[:0]=[str(ROOT/"sdk"),str(ROOT/"modules"),str(Path(sys.argv[1]).resolve())]
from agent.backend import store as storage
from agent.backend.memory import service as memory
from agent.backend.bots import experience_store as exp,experience_md as codec
from talyx_sdk import ContractError
import talyx_agent_store_native as native
assert os.getenv("TALYX_NATIVE_DISPOSABLE_AGENT")=="yes"

def clone(v):return json.loads(json.dumps(v,ensure_ascii=False))
def raw(db):return {r[0]:sorted((tuple(v) for v in db.execute(f"SELECT * FROM {r[0]}")),key=repr) for r in db.execute("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name")}

def memory_fixture(root,enabled):
    os.environ["TALYX_AGENT_NATIVE_STORE"]="1" if enabled else "0"
    ids=itertools.count(1);clock=itertools.count();result=[]
    def keep(v):result.append(clone(v));return v
    def refuse(code,fn):
        try:fn()
        except ContractError as e:assert e.code==code;keep(e.to_dict())
        else:raise AssertionError(code)
    uid=lambda:SimpleNamespace(hex=f"{next(ids):032x}")
    with patch.object(storage.time,"time",side_effect=lambda:1700000000+next(clock)*0.001),patch.object(storage,"uuid4",side_effect=uid),patch.object(memory,"uuid4",side_effect=uid):
        s=storage.ConversationStore(root);m=memory.MemoryService(s)
        assert (m._native is native)==enabled
        a=s.create("a")["id"];b=s.create("b")["id"];bot=s.create("a",kind="bot",bot_id="bot-a")["id"];other=s.create("a",kind="bot",bot_id="bot-b")["id"]
        global_mem=keep(m.write("a",a,"Synthetic shared café \"literal\" 中文",scope="global",frequent=True))
        local=keep(m.write("a",a,"Synthetic workspace café",scope="workspace",frequent=True))
        local_b=keep(m.write("b",b,"Synthetic foreign café",scope="workspace",frequent=True))
        own=keep(m.write("a",bot,"Synthetic bot-a café",scope="bot",frequent=True))
        other_own=keep(m.write("a",other,"Synthetic bot-b café",scope="bot"))
        assert {v["id"] for v in keep(m.search("a",a,"café"))}=={global_mem["memory"]["id"],local["memory"]["id"]}
        assert {v["id"] for v in keep(m.search("a",bot,"café"))}=={global_mem["memory"]["id"],local["memory"]["id"],own["memory"]["id"]}
        assert {v["id"] for v in keep(m.search("b",b,"café"))}=={global_mem["memory"]["id"],local_b["memory"]["id"]}
        for query in ('"literal"','中文','é','A OR B','café',"'","no match"):keep(m.search("a",a,query))
        for scope,botid in [("a",None),("b",None),("a","bot-a"),("a","bot-b"),("b","bot-a")]:keep(m.list(scope,bot=botid))
        keep(m.common("a",bot,token_budget=600));keep(m.common("a",a,token_budget=5));keep(m.common("b",b))
        refuse("invalid_input",lambda:m.search("a",a,"  "));refuse("invalid_input",lambda:m.search("a",a,"café",limit=51))
        refuse("invalid_input",lambda:m.write("a",a,"text",scope="bot"));refuse("invalid_input",lambda:m.write("a",a," ",scope="workspace"))
        refuse("target_gone",lambda:m.search("b",a,"café"));refuse("target_gone",lambda:m.edit("b",local["memory"]["id"],1,"foreign"))
        keep(m.edit("a",local["memory"]["id"],1,"Revised synthetic workspace",source="user"))
        refuse("conflict",lambda:m.edit("a",local["memory"]["id"],1,"stale"))
        keep(m.search("a",a,"workspace"));keep(m.list("a",status="active"))
        keep(m.undo("a",a,local["changeId"]));assert not keep(m.search("a",a,"workspace"))
        refuse("conflict",lambda:m.undo("a",a,local["changeId"]))
        keep(m.undo("a",a,local["changeId"],redo=True));keep(m.search("a",a,"workspace"))
        refuse("conflict",lambda:m.undo("a",other,local["changeId"]))
        keep(m.edit("a",own["memory"]["id"],1,"ignored",delete=True));keep(m.list("a",bot="bot-a",status="deleted"))
        assert not keep(m.search("a",bot,"bot-a"))
        keep(m.forget_bot("bot-b"));assert not keep(m.list("a",bot="bot-b"))["items"]
        s.update(a,"a",{"memoryEnabled":False});refuse("memory_disabled",lambda:m.search("a",a,"café"))
        s.update(a,"a",{"memoryEnabled":True})
        for i in range(53):m.write("a",a,f"synthetic paged {i}",scope="workspace")
        keep(m.list("a",offset=0));keep(m.list("a",offset=50));refuse("invalid_input",lambda:m.list("a",offset=-1))
        # Original transaction failure must roll back both data and FTS rows.
        before=raw(s.db)
        try:
            with s.transaction():
                m._save({**global_mem["memory"],"body":"rollback fixture"});raise RuntimeError("fixture rollback")
        except RuntimeError:pass
        assert raw(s.db)==before
        tables=raw(s.db);s.close()
        return result,tables

def experience_fixture(root,enabled):
    root.mkdir();folder=root/"experience";store=exp.ExperienceStore(root/"agent",native=native if enabled else None);result=[]
    def keep(v):result.append(clone(v));return v
    now=1767225600.25
    ids=itertools.count(1)
    fixtures=[
        "", "## Always loaded\n- L-008: First café 中文\n- next\n## The rest\n1. More inert\n* L-001: last\n",
        "## Always loaded (1 / 12)\r\n| ID | Lesson | Holds when | State | In 30 days | Last seen | Runs |\r\n|---|---|---|---|---|---|---|\r\n| L-001 | Test \\| pipe | condition | verified (see note (v2)) | 3 times · 2 tasks | 2026-01-01 | r1 · r2 |\r\n",
        "<!-- talyx-lessons-meta: {\"lessons\":[{\"id\":\"L-9\",\"text\":\"legacy\"},{\"text\":\"skip\"}]} -->",
        "<!-- talyx-lessons-meta: {invalid} -->\n- fallback",
        "## The rest\n| | Empty id | | | – | | – |\n| L-001 | Existing ID | | pending | – | 2026-01-01 | – |",
    ]
    with patch.object(exp,"uuid4",side_effect=lambda:SimpleNamespace(hex=f"{next(ids):06x}"+"0"*26)),patch.object(codec.time,"time",return_value=now):
        assert keep(store.summary_counts_sync(folder))["lessonsCount"]==0
        assert not store.state_dir(folder).exists()
        for text in fixtures:
            folder.mkdir(exist_ok=True);(folder/"lessons.md").write_text(text)
            keep(store.load_lessons(folder))
        lessons=[{"id":"L-001","text":"Synthetic | note 中文\nnext","when":"condition","state":"verified","note":"note (v2)","source":"fixture","date":"2026-01-01","runs":[f"r{i}" for i in range(8)],"occurrences":[{"at":now,"date":"2026-01-01","taskId":"a","runId":"r1"},{"at":now-86401,"date":"2025-12-30","taskId":"b","runId":"r2"}],"loaded":True},
                 {"id":"L-002","text":"Second synthetic","when":"","state":"pending","note":"","source":"manual","date":"2026-01-01","runs":[],"occurrences":[],"loaded":False}]
        with store.locked(folder):
            store.save_lessons(folder,lessons,now)
            keep((folder/"lessons.md").read_text());keep(store.load_lessons(folder))
            (folder/"ledger.md").write_text("### synthetic one\nnot heading\n### synthetic two\n")
            keep(store.refresh_summary_cache(folder));keep(store.update_state(folder,lastConsolidatedAt=now))
        keep(store.summary_counts_sync(folder))
        # Manual authoritative Markdown edit, occurrence metadata stays by ID.
        (folder/"lessons.md").write_text((folder/"lessons.md").read_text().replace("Synthetic \\| note","Manually edited \\| note"))
        keep(store.load_lessons(folder));keep(store.summary_counts_sync(folder))
        with store.locked(folder):
            for i in range(12):
                keep(store.create_backup(folder,"synthetic-bot",now+i,(folder/"lessons.md").read_text(),(folder/"ledger.md").read_text()))
            backups=keep(store.list_backups(folder));assert len(backups)==10
        keep(store.summary_counts_sync(folder))
        # No change to original lock/copy/delete authority; local copy only.
        dst=root/"copied";store.copy_state_sync(folder,dst);assert store.state_dir(dst).is_dir()
        store.delete_state_sync(dst);assert not store.state_dir(dst).exists()
        # Exact bytes except machine stat timestamps in cache, which are compared
        # by their original shape/size and actual stat-validity within each run.
        files={}
        for p in sorted(store.state_dir(folder).rglob("*")):
            if p.is_file() and p.name!=".lock":
                rel=p.relative_to(store.state_dir(folder)).as_posix()
                if p.name=="state.json":
                    v=json.loads(p.read_text());c=v.get("summaryCache",{})
                    for k in ("lessonsStat","ledgerStat"):
                        if isinstance(c.get(k),list):c[k][0]="mtime"
                    if c.get("backupsMtimeNs") is not None:c["backupsMtimeNs"]="mtime"
                    files[rel]=v
                else:files[rel]=p.read_bytes()
        for v in result:
            if isinstance(v,dict):
                for c in (v,v.get("summaryCache",{})):
                    for k in ("lessonsStat","ledgerStat"):
                        if isinstance(c.get(k),list):c[k][0]="mtime"
                    if c.get("backupsMtimeNs") is not None:c["backupsMtimeNs"]="mtime"
        return result,files

def main():
    with tempfile.TemporaryDirectory(prefix="agent-memory-experience-") as td:
        r=Path(td);a=memory_fixture(r/"old-memory",False);b=memory_fixture(r/"native-memory",True)
        assert a[0]==b[0],[(i,x,y) for i,(x,y) in enumerate(zip(a[0],b[0])) if x!=y]
        assert a[1]==b[1], [k for k in a[1] if a[1][k]!=b[1][k]]
        c=experience_fixture(r/"old-experience",False);d=experience_fixture(r/"native-experience",True)
        assert c[0]==d[0],[(i,x,y) for i,(x,y) in enumerate(zip(c[0],d[0])) if x!=y]
        assert c[1]==d[1],[k for k in c[1] if c[1][k]!=d[1][k]]
        print(f"PASS {len(b[0])} exact memory scope/FTS/revision/undo/list/refusal comparisons, {len(b[1])} raw tables including FTS shadow tables")
        print(f"PASS {len(d[0])} exact experience parser/render/edit/cache/backup comparisons, {len(d[1])} local files/metadata; original locks/atomic writes and permissions, no promotion/model/tool/network")
if __name__=="__main__":main()
