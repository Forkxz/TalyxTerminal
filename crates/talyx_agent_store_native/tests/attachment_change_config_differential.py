"""Original local attachment, content-addressed change journal, and config
archive data parity. Inert bytes and disposable temp scope only; no model,
tool, provider, actual external capability, or original ACL changes."""
from __future__ import annotations
import asyncio,base64,itertools,json,os,sqlite3,sys,tempfile,time
from pathlib import Path
from types import MethodType,SimpleNamespace
from unittest.mock import patch
ROOT=Path(__file__).resolve().parents[3]
sys.path[:0]=[str(ROOT),str(ROOT/"sdk"),str(ROOT/"modules"),str(Path(sys.argv[1]).resolve())]
from agent.backend import store as storage,service as service_module,changes,migration
from agent.backend.service import AgentService
from talyx_sdk import ContractError
from talyx_sdk.migration import PostImportContext
import talyx_agent_store_native as native
assert os.getenv("TALYX_NATIVE_DISPOSABLE_AGENT")=="yes"
def clone(v):return json.loads(json.dumps(v,ensure_ascii=False))
def raw(db,root=None):
    def item(v):
        return v.replace(str(root),"<tmp>") if root is not None and isinstance(v,str) else v
    return {r[0]:sorted((tuple(item(v) for v in row) for row in db.execute(f"SELECT * FROM {r[0]}")),key=repr) for r in db.execute("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name")}
def fixture(root,enabled):
    os.environ["TALYX_AGENT_NATIVE_STORE"]="1" if enabled else "0"
    ids=itertools.count(1);clock=itertools.count();result=[]
    def keep(v):result.append(clone(v));return v
    def refuse(code,fn):
        try:fn()
        except ContractError as e:assert e.code==code;keep(e.to_dict())
        else:raise AssertionError(code)
    uid=lambda:SimpleNamespace(hex=f"{next(ids):032x}")
    async def work():
        s=storage.ConversationStore(root)
        a=s.create("a",title="synthetic")["id"];b=s.create("b")["id"];other=s.create("a")["id"]
        obj=SimpleNamespace(store=s,root=root,runtime_card=lambda turn,value:s.card(turn["conversationId"],turn["id"],value))
        for name in ("attach","attachment","attachment_bytes","upload_start","upload_chunk","upload_finish","remove_attachment"):
            setattr(obj,name,MethodType(getattr(AgentService,name),obj))
        c=changes.Changes(obj);assert (c._native is native)==enabled
        ref=keep(obj.attach(a,"a","fixture.txt","text/plain",b"synthetic text"));aid=ref["id"]
        keep(obj.attachment(aid,a));assert obj.attachment_bytes(ref)==b"synthetic text"
        refuse("target_gone",lambda:obj.attachment(aid,b));refuse("target_gone",lambda:obj.remove_attachment(other,"a",aid))
        refuse("invalid_input",lambda:obj.attach(a,"a","../escape.txt","text/plain",b"x"))
        refuse("invalid_input",lambda:obj.attach(a,"a","invalid.txt","text/plain",b"\xff"))
        refuse("unsupported",lambda:obj.attach(a,"a","x.bin","application/octet-stream",b"x"))
        payload=b"x"*(128*1024)+b"tail"
        upload=keep(obj.upload_start(a,"a","synthetic.png","image/png",len(payload)));uid_=upload["id"]
        refuse("conflict",lambda:obj.attachment(uid_,a));refuse("target_gone",lambda:obj.upload_chunk(b,"b",uid_,0,""))
        refuse("conflict",lambda:obj.upload_chunk(a,"a",uid_,1,""));refuse("invalid_input",lambda:obj.upload_chunk(a,"a",uid_,0,"%%%"))
        refuse("invalid_input",lambda:obj.upload_chunk(a,"a",uid_,0,base64.b64encode(b"x"*262145).decode()))
        refuse("conflict",lambda:obj.upload_finish(a,"a",uid_))
        keep(obj.upload_chunk(a,"a",uid_,0,base64.b64encode(payload[:-4]).decode()))
        refuse("conflict",lambda:obj.upload_chunk(a,"a",uid_,0,""))
        keep(obj.upload_chunk(a,"a",uid_,len(payload)-4,base64.b64encode(payload[-4:]).decode()))
        completed=keep(obj.upload_finish(a,"a",uid_));assert obj.attachment_bytes(completed)==payload
        keep(obj.upload_finish(a,"a",uid_))
        # Original sent-user-card reference makes the attachment immutable.
        sent=s.new_turn(a,"a","Synthetic sent",attachments=(aid,))
        refuse("conflict",lambda:obj.remove_attachment(a,"a",aid))
        keep(obj.remove_attachment(a,"a",uid_))
        refuse("target_gone",lambda:obj.attachment(uid_,a))
        # Actual upload changed on disk must be refused, not silently resumed.
        broken=keep(obj.upload_start(a,"a","broken.txt","text/plain",1));(root/"attachments"/broken["id"]).write_bytes(b"foreign")
        refuse("conflict",lambda:obj.upload_chunk(a,"a",broken["id"],0,"YQ=="))
        keep(obj.remove_attachment(a,"a",broken["id"]))
        # Actual authorized workspace scan uses original filesystem walk and
        # never reads a >10MiB file; fixed stat times allow raw row comparison.
        ws=root/"workspace";ws.mkdir();file=ws/"f.txt";file.write_bytes(b"v1")
        big=ws/"big.bin";big.touch()
        with big.open("r+b") as f:f.truncate(changes.MAX_SNAPSHOT_BYTES+1)
        stamp=1767225600000000000
        for p in (file,big):os.utime(p,ns=(stamp,stamp))
        before=await c.scan("a",ws);keep(dict(before));assert str(before["big.bin"]).startswith("oversized:")
        file.write_bytes(b"v2");os.utime(file,ns=(stamp+1_000_000_000,stamp+1_000_000_000))
        with big.open("ab") as f:f.write(b"z")
        os.utime(big,ns=(stamp+1_000_000_000,stamp+1_000_000_000))
        after=await c.scan("a",ws);keep(dict(after))
        turn=s.new_turn(a,"a","Synthetic change scan")
        c.record_run(turn,"synthetic-call",ws,before,after)
        c.card(turn);first=s.read(a,"a");keep([v for v in first["cards"] if v["type"]=="changes"])
        assert s.db.execute("SELECT COUNT(*) FROM file_images WHERE length(content)>?",(changes.MAX_SNAPSHOT_BYTES,)).fetchone()[0]==0
        # Original local user-directed undo/redo uses only temp files and
        # original atomic writes; no ToolExecutor/provider or external module.
        await c.revert("a",a,turn["id"],"undo");assert file.read_bytes()==b"v1" and big.stat().st_size==changes.MAX_SNAPSHOT_BYTES+2
        keep([v for v in s.read(a,"a")["cards"] if v["type"]=="changes"])
        await c.revert("a",a,turn["id"],"redo");assert file.read_bytes()==b"v2"
        keep([v for v in s.read(a,"a")["cards"] if v["type"]=="changes"])
        try:await c.revert("b",a,turn["id"],"undo")
        except ContractError as e:assert e.code=="target_gone";keep(e.to_dict())
        else:raise AssertionError("foreign replay")
        # Created/deleted in same turn omitted, different call IDs collapse to
        # one object; memory changes omitted from the change card.
        turn2=s.new_turn(a,"a","Synthetic coalescence")
        p=ws/"transient.txt"
        c.record_file(turn2,"create","/workspace/transient.txt",p,None,b"x")
        c.record_file(turn2,"delete","/workspace/transient.txt",p,b"x",None)
        with s.transaction():c.add(turn2,"memory",{"callId":"memory-synthetic","objectId":"m","kind":"created","label":"inert","reversible":True})
        c.card(turn2);keep([v for v in s.read(a,"a")["cards"] if v["type"]=="changes"])
        with s.transaction():
            c.keep(b"orphan");c.forget_images()
        assert not s.db.execute("SELECT 1 FROM file_images WHERE content=?",(b"orphan",)).fetchone()
        snapshot=raw(s.db,root);s.close();return result,snapshot
    with patch.object(storage.time,"time",side_effect=lambda:1700000000+next(clock)*0.001),patch.object(storage,"uuid4",side_effect=uid),patch.object(service_module,"uuid4",side_effect=uid):
        return asyncio.run(work())

def archive_fixture(root, modes=(False,True)):
    # Seed one actual original Agent state from the repository's own local
    # migration test harness, then export/copy the same source both modes.
    os.environ["TALYX_AGENT_NATIVE_STORE"]="0"
    from tests.unit.agent.test_agent_migration import _seed_agent_state,WORKSPACE
    seeded=_seed_agent_state(root/"src")
    result=[]
    try:
        data=root/"src/data";user=root/"src/user"
        target=root/"target";target.mkdir()
        now=time.time()
        for serial, enabled in enumerate(modes):
            os.environ["TALYX_AGENT_NATIVE_STORE"]="1" if enabled else "0"
            snapshot=[]
            for with_history in (False,True):
                dst=root/f"archive-{serial}-{int(with_history)}"
                meta=migration._export_bundle_sync(data,user,dst,[migration.CHAT_HISTORY_EXTRA] if with_history else [],2)
                snapshot.append(meta.model_dump(mode="json"))
                snapshot.append(migration._count_agent_items(dst/"data"))
                snapshot.append(migration._estimate_conversations_split(dst/"data/conversations.sqlite"))
                # Original archive data bytes and SQLite raw data (without
                # machine-specific SQLite header/page-level differences).
                files={}
                for path in sorted(dst.rglob("*")):
                    if not path.is_file():continue
                    if path.suffix==".sqlite":
                        with sqlite3.connect(path) as db:files[path.relative_to(dst).as_posix()]=raw(db)
                    else:files[path.relative_to(dst).as_posix()]=path.read_bytes()
                snapshot.append(files)
                db=sqlite3.connect(dst/"data/conversations.sqlite")
                try:
                    context=PostImportContext(sourceWorkspaceFolders={WORKSPACE:str(seeded["ws_dir"])},targetWorkspaceFolders={WORKSPACE:str(target)})
                    with patch.object(migration.time,"time",return_value=now),db:
                        paused,unbound,mapped=migration._pause_routines_and_fix_folders_in_db(db,context)
                    snapshot.append((paused,[v.model_dump(mode="json") for v in unbound],mapped,raw(db)))
                finally:db.close()
            result.append(snapshot)
        assert result[0]==result[1],[(i,type(a).__name__) for i,(a,b) in enumerate(zip(*result)) if a!=b]
        return len(result[1])
    finally:seeded["svc"].close()

def main():
    with tempfile.TemporaryDirectory(prefix="agent-attachment-change-config-") as td:
        r=Path(td);a=fixture(r/"old",False);b=fixture(r/"native",True)
        assert a[0]==b[0],[(i,x,y) for i,(x,y) in enumerate(zip(a[0],b[0])) if x!=y]
        assert a[1]==b[1],[k for k in a[1] if a[1][k]!=b[1][k]]
        n=archive_fixture(r/"archive")
        print(f"PASS {len(b[0])} exact original attachment/change journal scope/offset/immutable/file replay outcomes, {len(b[1])} raw SQLite tables")
        print(f"PASS {n} exact original archive pruned/full export/import data/metadata/SQLite+file snapshots; original SDK safe path, storage and transaction; no external execution")
if __name__=="__main__":main()
