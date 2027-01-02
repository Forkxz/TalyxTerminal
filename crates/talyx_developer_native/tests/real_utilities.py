"""Native recovery/history against actual original Developer and real files
inside temporary fixture only. See real_host.py for the exact scoped adapter."""
from __future__ import annotations
import asyncio
import json
from pathlib import Path
import sys
import tempfile
import httpx
from real_host import Native
from tests.platform.harness import running, REPO


async def exercise(binary, root):
    source = root / "fixture"
    source.mkdir()
    a = source / "a.py"
    b = source / "b.py"
    orphan = source / "orphan.py"
    old = b"\xef\xbb\xbfalpha\r\n"
    a.write_bytes(old)
    b.write_text("beta\n", encoding="utf8")
    orphan.write_text("orphan base\n", encoding="utf8")
    data, user = root / "data", root / "user"
    async with running(root, official_root=REPO/"modules", only={"developer"}, wait=("developer",), data_dir=data, user_dir=user) as host:
        workspace=await host.workspace("Disposable recovery/history")
        v=Native(binary,host,workspace)
        try:
            v.intent("restore")
            await v.drain()
            v.intent("open_project",directory=str(source))
            s=await v.drain()
            project=s["activeProjectId"]
            v.intent("open_file",project=project,uri=a.as_uri())
            s=await v.drain()
            doc=s["activeDocumentId"]
            v.intent("edit",id=doc,text="latest version\n")
            v.intent("save",id=doc)
            await v.drain()
            assert a.read_text()=="latest version\n"
            v.intent("history",id=doc)
            s=await v.drain()
            revisions=s["utilities"]["history"]["revisions"]
            assert len(revisions)>=2
            prior, latest = revisions[-1]["revisionId"], revisions[0]["revisionId"]
            v.intent("compare_revision",id=doc,revision=prior)
            s=await v.drain()
            assert s["utilities"]["historyPreview"]["content"]==old.decode("utf-8-sig")
            v.intent("restore_revision",id=doc,revision=prior,confirmed=False,expect=False)
            v.intent("restore_revision",id=doc,revision=prior,confirmed=True)
            s=await v.drain()
            assert s["error"] is None and a.read_bytes()==old, s
            assert s["documents"][doc]["text"]==old.decode("utf-8-sig")
            v.intent("history",id=doc)
            await v.drain()
            v.intent("compare_revision",id=doc,revision=latest)
            await v.drain()
            # A real external modification after comparison makes actual
            # original restore_revision reject the stale saved-file digest.
            a.write_text("external change\n",encoding="utf8")
            v.intent("restore_revision",id=doc,revision=latest,confirmed=True)
            s=await v.drain()
            assert a.read_text()=="external change\n" and s["documents"][doc]["uncertain"]
            v.intent("open_file",project=project,uri=a.as_uri())
            await v.drain()
            v.intent("compare",id=doc)
            await v.drain()
            v.intent("resolve",id=doc,external=False)
            await v.drain()
            v.intent("history",id=doc)
            await v.drain()
            v.intent("compare_revision",id=doc,revision=latest)
            await v.drain()
            v.intent("restore_revision",id=doc,revision=latest,confirmed=True)
            s=await v.drain()
            assert a.read_text()=="latest version\n",s
            assert s["documents"][doc]["text"]=="latest version\n" and not s["documents"][doc]["uncertain"],s
            # Actual orphan recovery draft in original store. A changed version
            # between list/review and discard verification must not be removed.
            orphan_open=await host.call("developer.documents.open",{"source":{"kind":"file","uri":orphan.as_uri(),"projectId":project}},workspace=workspace)
            orphan_id=orphan_open["documentId"]
            changed=await host.call("developer.documents.edit",{"documentId":orphan_id,"expectedVersion":orphan_open["version"],"content":"draft one"},workspace=workspace)
            orphan.unlink() # synthetic fixture only
            v.intent("recovery")
            s=await v.drain()
            assert any(item["documentId"]==orphan_id for item in s["utilities"]["recovery"])
            await host.call("developer.documents.edit",{"documentId":orphan_id,"expectedVersion":changed["version"],"content":"draft changed"},workspace=workspace)
            v.intent("discard_recovery",id=orphan_id,version=changed["version"],confirmed=False,expect=False)
            v.intent("discard_recovery",id=orphan_id,version=changed["version"],confirmed=True)
            s=await v.drain()
            assert "no discard sent" in s["error"]
            assert any(item["documentId"]==orphan_id for item in (await host.call("developer.documents.list",{},workspace=workspace))["documents"])
            v.intent("recovery")
            s=await v.drain()
            row=next(item for item in s["utilities"]["recovery"] if item["documentId"]==orphan_id)
            assert row["content"]=="draft changed"
            v.intent("discard_recovery",id=orphan_id,version=row["version"],confirmed=True)
            verify=v.request()
            v.reply(verify,await v.result(verify))
            discard=v.request()
            assert discard["endpoint"]["body"]=={"expectedVersion":row["version"]}
            # A real concurrent edit after verification but before discard is
            # checked atomically by the original Developer service under lock.
            newer=await host.call("developer.documents.edit",{"documentId":orphan_id,"expectedVersion":row["version"],"content":"draft changed after verify"},workspace=workspace)
            outcome=await v.result(discard)
            assert outcome["status"]=="error",outcome
            v.reply(discard,outcome)
            assert any(item["documentId"]==orphan_id for item in (await host.call("developer.documents.list",{},workspace=workspace))["documents"])
            v.intent("recovery")
            s=await v.drain()
            row=next(item for item in s["utilities"]["recovery"] if item["documentId"]==orphan_id)
            assert row["version"]==newer["version"] and row["content"]=="draft changed after verify"
            v.intent("discard_recovery",id=orphan_id,version=row["version"],confirmed=True)
            s=await v.drain()
            assert not any(item["documentId"]==orphan_id for item in s["utilities"]["recovery"])
            assert not orphan.exists()
            # Legacy existing React no-body POST remains compatible.
            legacy=source/"legacy.py"
            legacy.write_text("fixture",encoding="utf8")
            legacy_doc=await host.call("developer.documents.open",{"source":{"kind":"file","uri":legacy.as_uri(),"projectId":project}},workspace=workspace)
            await host.call("developer.documents.edit",{"documentId":legacy_doc["documentId"],"expectedVersion":legacy_doc["version"],"content":"legacy draft"},workspace=workspace)
            legacy.unlink()
            routes=host.process("developer").ready_info["routes"]
            from urllib.parse import quote
            async with httpx.AsyncClient(timeout=30,trust_env=False) as client:
                reply=await client.post(f"http://127.0.0.1:{routes['port']}/documents/{quote(legacy_doc['documentId'],safe='')}/discard",
                                        headers={"x-talyx-route-secret":routes["secret"],"x-talyx-workspace":workspace})
            assert reply.status_code==200 and reply.json()["removed"] is True,reply.text
            # Recovery reopen of a known unsaved file, not deletion: real
            # original buffer is retained/loaded and saved.
            second=await host.call("developer.documents.open",{"source":{"kind":"file","uri":b.as_uri(),"projectId":project}},workspace=workspace)
            other=second["documentId"]
            await host.call("developer.documents.edit",{"documentId":other,"expectedVersion":second["version"],"content":"beta recovered\n"},workspace=workspace)
            v.intent("recovery")
            s=await v.drain()
            assert any(item["documentId"]==other for item in s["utilities"]["recovery"])
            v.intent("open_recovery",id=other)
            s=await v.drain()
            assert s["documents"][other]["text"]=="beta recovered\n"
            assert b.read_text()=="beta\n"
            v.intent("save",id=other)
            await v.drain()
            assert b.read_text()=="beta recovered\n"
            v.intent("prepare",submission="developer-native:utility-checkpoint")
            s=await v.drain()
            assert s["prepared"],s
            persisted=s["prepared"]["state"]
            v.intent("finish",scope=v.scope,submission="developer-native:utility-checkpoint",accepted=True)
            v.intent("on_saved",scope=v.scope,submission="developer-native:utility-checkpoint")
            s=await v.drain()
            # New original unsaved inputs against the saved workspace version,
            # preserved across actual Host process restart.
            for id,content in ((doc,"a different current input\n"),(other,"b different current input\n")):
                await host.call("developer.documents.edit",{"documentId":id,"expectedVersion":s["documents"][id]["snapshot"]["version"],"content":content},workspace=workspace)
            print(json.dumps({"fileHistoryAndRecovery":{"requests":len(v.requests),"actualSavedBomCrlf":True,
                                                       "staleRevisionRefused":True,"staleOrphanDiscardRefused":True,"atomicRaceRefused":True,"legacyNoBodyPassed":True,"orphanDiscarded":True}}))
        finally:
            v.close()
    async with running(root, official_root=REPO/"modules", only={"developer"}, wait=("developer",), data_dir=data, user_dir=user) as host:
        workspace=await host.workspace("Reopened recovery fixture")
        v=Native(binary,host,workspace,generation=2,state=persisted)
        try:
            v.intent("restore")
            s=await v.drain()
            conflicts=s["utilities"]["checkpointConflicts"]
            assert len(conflicts)==2,s
            assert s["captureState"]==persisted and s["leave"]["decision"]=="confirm"
            v.intent("prepare",submission="blocked",expect=False)
            ca=next(c for c in conflicts if s["documents"][c["documentId"]]["snapshot"]["name"]=="a.py")
            cb=next(c for c in conflicts if c!=ca)
            v.intent("compare_saved",sourceKey=ca["sourceKey"])
            s=await v.drain()
            preview=s["utilities"]["savedPreview"]
            assert preview["savedContent"]=="latest version\n" and preview["currentContent"]=="a different current input\n"
            v.intent("use_saved",sourceKey=ca["sourceKey"],confirmed=False,expect=False)
            v.intent("use_saved",sourceKey=ca["sourceKey"],confirmed=True)
            s=await v.drain()
            assert s["documents"][ca["documentId"]]["text"]=="latest version\n",s
            preserved=s["utilities"]["preservedCheckpoint"]
            assert preserved and len(s["utilities"]["checkpointConflicts"])==1
            listed=await host.call("developer.documents.read_checkpoint",{"checkpoint":preserved},workspace=workspace)
            prior=await host.call("developer.documents.read_checkpoint",{"checkpoint":preserved,"sourceKey":listed["documents"][0]["sourceKey"]},workspace=workspace)
            assert prior["content"]=="a different current input\n"
            v.intent("keep_current",sourceKey=cb["sourceKey"])
            s=await v.drain()
            assert s["documents"][cb["documentId"]]["text"]=="b different current input\n"
            assert not s["utilities"]["checkpointConflicts"] and s["error"] is None
            assert v.intent("paint")["shapes"]>0
            v.intent("prepare",submission="after-explicit-resolution")
            s=await v.drain()
            assert s["prepared"] and b.read_text()=="b different current input\n"
            print(json.dumps({"checkpointRecovery":{"requests":len(v.requests),"actualConflicts":2,"preservedOriginalCurrent":True,"keptOtherInput":True,"preparedAfterReview":True}}))
        finally:
            v.close()


if __name__=="__main__":
    with tempfile.TemporaryDirectory(prefix="talyx-developer-native-utilities-") as tmp:
        asyncio.run(exercise(str(Path(sys.argv[1]).resolve()),Path(tmp)))
