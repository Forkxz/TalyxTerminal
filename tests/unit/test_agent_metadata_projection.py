"""Metadata branch must not read active-turn or conversation-content tables."""
import asyncio
import json
import sqlite3
from types import SimpleNamespace

from modules.agent.backend import entry
from modules.agent.backend.store import ConversationStore


def test_metadata_reads_only_conversation_projection_without_turn_or_context(tmp_path, monkeypatch):
    store=ConversationStore(tmp_path/"agent")
    try:
        existing=store.create("workspace",title="Research fixture")
        foreign=store.create("foreign",title="Foreign secret title")
        store.new_turn(existing["id"],"workspace","SYNTHETIC PRIVATE TURN",view={"summary":"SYNTHETIC PRIVATE VIEW"})
        with store.transaction():
            value=store.conversation(existing["id"],"workspace")
            value["context"]={"secret":"SYNTHETIC PRIVATE CONTEXT"}
            store.save_conversation(value)
        # Prove the original generic list contains content we must not load.
        old=store.list("workspace")["items"][0]
        assert old["activeTurn"]["text"]=="SYNTHETIC PRIVATE TURN"
        assert old["context"]["secret"]=="SYNTHETIC PRIVATE CONTEXT"
        before=tuple(store.db.iterdump())
        seen=[]
        def only_conversation_projection(action,arg1,arg2,database,trigger):
            if action==sqlite3.SQLITE_READ:
                seen.append((arg1,arg2))
                if arg1!="conversations":return sqlite3.SQLITE_DENY
            if action in (sqlite3.SQLITE_INSERT,sqlite3.SQLITE_UPDATE,sqlite3.SQLITE_DELETE):
                return sqlite3.SQLITE_DENY
            return sqlite3.SQLITE_OK
        store.db.set_authorizer(only_conversation_projection)
        monkeypatch.setattr(entry,"service",SimpleNamespace(store=store))
        spec=entry.module.actions["chat"]
        assert spec.effect_branches.path=="operation.op"
        assert spec.effect_branches.branches["list_metadata"].effects==["read"]
        value=spec.input.model_validate({"operation":{"op":"list_metadata","offset":0}})
        result=asyncio.run(spec.handler(value,SimpleNamespace(workspace_id="workspace")))
        store.db.set_authorizer(None)
        assert set(result)=={"result"}
        rows=result["result"]["items"]
        assert len(rows)==1 and set(rows[0])=={"id","workspaceId","title","kind","pinned","archived","updatedAt"}
        assert rows[0]["id"]==existing["id"] and result["result"]["nextOffset"] is None
        assert foreign["id"] not in json.dumps(result) and "SYNTHETIC PRIVATE" not in json.dumps(result)
        assert seen and {r[0] for r in seen}=={"conversations"}
        assert tuple(store.db.iterdump())==before
        assert not (tmp_path/"agent"/"results").exists()
    finally:
        store.close()
