"""Synthetic model/knowledge/preference/accounting records only: no actual key,
provider calls, exchange-rate fetch, tool, external source or filesystem target
outside the temporary fixture. Exact original and native data parity."""
from __future__ import annotations
import itertools,json,os,sys,tempfile,sqlite3
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch
ROOT=Path(__file__).resolve().parents[3]
sys.path[:0]=[str(ROOT/"sdk"),str(ROOT/"modules"),str(Path(sys.argv[1]).resolve())]
from agent.backend import store as storage,files as file_module
from agent.backend.files import Files
from agent.backend.providers.catalog import ProviderCatalog
from agent.backend.usage import UsageContext,UsageLedger,Price
from agent.backend.references import References
from talyx_sdk import ContractError
import talyx_agent_store_native as native
assert os.getenv("TALYX_NATIVE_DISPOSABLE_AGENT")=="yes"
def raw(db):
    return {r[0]:[tuple(v) for v in db.execute(f"SELECT * FROM {r[0]} ORDER BY rowid")] for r in db.execute("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name")}
def fixture(root,folder,enabled):
    os.environ["TALYX_AGENT_NATIVE_STORE"]="1" if enabled else "0"
    clock=itertools.count();ids=itertools.count(1);result=[]
    def keep(v):result.append(json.loads(json.dumps(v,ensure_ascii=False)));return v
    def refuse(code,f):
        try:f()
        except ContractError as e:assert e.code==code,e;keep(e.to_dict())
        else:raise AssertionError(code)
    uid=lambda:SimpleNamespace(hex=f"{next(ids):032x}")
    with patch.object(storage.time,"time",side_effect=lambda:1700000000+next(clock)*0.001),patch.object(storage,"uuid4",side_effect=uid),patch.object(file_module,"uuid4",side_effect=uid):
        store=storage.ConversationStore(root)
        catalog=ProviderCatalog(root/"models.sqlite")
        ledger=UsageLedger(root/"usage.sqlite",timezone_name="UTC")
        assert all((o._native_core is native)==enabled for o in [store,catalog,ledger])
        keep(store.defaults());keep(store.configure_defaults({"compactAt":70,"memoryEnabled":False}))
        keep(store.configure_defaults({"defaultPermission":"read_only"},"a",kind="chat"))
        keep(store.configure_defaults({"botRoundLimit":17},"a",kind="bot"))
        keep(store.defaults("a",kind="chat"));keep(store.defaults("b",kind="chat"))
        keep(store.defaults("a",kind="bot"))
        keep(store.configure_defaults({},"a",kind="chat",reset="defaultPermission"))
        refuse("invalid_input",lambda:store.configure_defaults({"defaultPermission":"unknown"}))
        a=keep(store.create("a",title="Synthetic metadata title"))["id"];b=keep(store.create("b",title="Foreign metadata title"))["id"]
        # Existing Shell compatibility method stays exact bounded metadata:
        # prove no other table access or writes even with synthetic active content.
        with store.transaction():
            value=store.conversation(a,"a")
            value["context"]={"fixture":"SYNTHETIC PRIVATE CONTEXT"}
            store.save_conversation(value)
        store.new_turn(a,"a","SYNTHETIC PRIVATE TURN")
        before=raw(store.db);seen=[]
        def authorizer(action,x,y,db,trigger):
            if action==sqlite3.SQLITE_READ:
                seen.append(x)
                if x!="conversations":return sqlite3.SQLITE_DENY
            if action in (sqlite3.SQLITE_INSERT,sqlite3.SQLITE_UPDATE,sqlite3.SQLITE_DELETE):return sqlite3.SQLITE_DENY
            return sqlite3.SQLITE_OK
        store.db.set_authorizer(authorizer)
        try:meta=keep(store.list_metadata("a"))
        finally:store.db.set_authorizer(None)
        assert seen and set(seen)=={"conversations"} and raw(store.db)==before
        assert len(meta["items"])==1 and set(meta["items"][0])=={"id","workspaceId","title","kind","pinned","archived","updatedAt"}
        assert "SYNTHETIC PRIVATE" not in json.dumps(meta) and b not in json.dumps(meta)
        files=Files(SimpleNamespace(store=store))
        keep(files.bind(None,str(folder),False));keep(files.bind("a",str(folder),True))
        keep(files.folders(None));keep(files.folders("a"));keep(files.folders("b"))
        kid=files.folders("a")[1]["id"]
        refuse("not_found",lambda:files.unbind("b",kid))
        refuse("invalid_input",lambda:files.bind("a","relative",True))
        # The exact access update is original settings route authority; in this
        # storage oracle use the same transaction and typed fixture operation.
        def access(ws,id,writable):
            with store.transaction():
                if enabled:native.knowledge_access(store,ws,id,writable)
                else:
                    row=store.db.execute("UPDATE knowledge_folders SET writable=? WHERE id=? AND (workspace IS NULL OR workspace=?)",(writable,id,ws))
                    if not row.rowcount:
                        from talyx_sdk.i18n import t
                        raise ContractError("not_found",t("This knowledge folder is unavailable"))
        refuse("not_found",lambda:access("b",kid,False))
        keep(access("a",kid,False));keep(files.folders("a"))
        ref={"id":"fixture-reference","kind":"object","workspaceId":"a","target":{"module":"fixture","panelType":"fixture.panel","objectId":"synthetic"},"label":"Synthetic","href":"talyx://fixture/panel/synthetic"}
        with store.transaction():store.db.execute("INSERT INTO references_data VALUES (?,?,?,?)",(ref["id"],a,"",json.dumps(ref)))
        keep(References(store).read(ref["id"],"a"));refuse("target_gone",lambda:References(store).read(ref["id"],"b"))
        refuse("target_gone",lambda:References(store).read("missing","a"))
        keep(files.unbind("a",kid));keep(files.folders("a"))
        local={"id":"local","name":"Synthetic local","providerId":"ollama","kind":"local","protocol":"ollama","baseUrl":"http://127.0.0.1:9"}
        official={"id":"official","name":"Synthetic official","providerId":"moonshotai","kind":"official","protocol":"openai","baseUrl":"https://api.moonshot.cn/v1","site":"domestic","secretRef":"fixture-reference-not-a-secret"}
        keep(catalog.put_connection(local));keep(catalog.put_connection(official))
        refuse("conflict",lambda:catalog.put_connection({**official,"baseUrl":"https://api.moonshot.ai/v1","site":"international"}))
        refuse("invalid_input",lambda:catalog.put_connection({**local,"baseUrl":"http://user:pass@127.0.0.1:9"}))
        refuse("target_gone",lambda:catalog.connection("missing"))
        catalog.update_profiles({"fixture":{"models":{"synthetic":{"limit":{"context":8192,"output":1024},"tool_call":True,"cost":{"input":2,"output":8}}}}},version="fixture",refreshed=1)
        keep(catalog.profiles("fixture"));keep(catalog.profile("fixture","synthetic"));keep(catalog.known("fixture","synthetic"))
        keep(catalog.put_model({"id":"m","connectionId":"local","model":"synthetic","profileProvider":"fixture","contextWindow":8192}))
        keep(catalog.list_connections());keep(catalog.list_models());keep(catalog.resolve("m"))
        refuse("conflict",lambda:catalog.delete_connection("local"))
        refuse("conflict",lambda:catalog.save_test("m","stale",{"state":"tested","checks":{}}))
        keep(catalog.save_test("m",catalog.fingerprint("m"),{"state":"tested","checks":{"fixture":{"state":"passed"}}}))
        keep(catalog.read_test("m"))
        keep(catalog.credentials_changed("local"));keep(catalog.read_test("m"))
        keep(catalog.put_model({**catalog.model("m").model_dump(),"priceMultiplier":"2"}))
        keep(catalog.resolve("m",billing=True))
        before_model=raw(catalog.db)
        keep(catalog.delete_model("m"));keep(catalog.delete_connection("local"));keep(catalog.list_connections())
        # No actual model dispatch: ledger only. Decimal and rates adapter remain original.
        ledger.rates.store("2025-11-01",{"EUR":"1","USD":"1","CNY":"7"},0)
        keep(ledger.settings());keep(ledger.ensure_group_budgets([("g","a"),("g","a"),("other","b")]))
        keep(ledger.configure_group("g","a",monthly_limit="3",expected_version=1,currency="USD"))
        refuse("conflict",lambda:ledger.configure_group("g","b",monthly_limit="4",expected_version=2))
        refuse("conflict",lambda:ledger.configure_group("g","a",monthly_limit="4",expected_version=1))
        context=UsageContext(workspace_id="a",conversation_id=a,group_id="g",work_run_id="fixture-run")
        price=Price("1","0","fixture","USD")
        keep(ledger.start("r1","fixture","m",price=price,context=context))
        keep(ledger.start("r1","fixture","m",price=price,context=context))
        refuse("conflict",lambda:ledger.start("r1","fixture","wrong",price=None,context=context))
        refuse("permission_denied",lambda:ledger.start("bad","fixture","m",price=None,context=UsageContext(workspace_id="b",group_id="g")))
        keep(ledger.finish("r1",{"input_tokens":1_000_000,"output_tokens":0}));keep(ledger.finish("r1",{"input_tokens":99,"output_tokens":0}))
        keep(ledger.start("r2","fixture","m",price=None,context=context));keep(ledger.unknown("r2"))
        keep(ledger.start("r3","fixture","m",price=None,context=context));keep(ledger.reject("r3"))
        keep(ledger.start("r4","fixture","m",price=price,context=context));keep(ledger.finish("r4",{"input_tokens":2_000_000,"output_tokens":0}))
        keep(ledger.group_status("g"));refuse("budget_exceeded",lambda:ledger.start("r5","fixture","m",price=price,context=context))
        keep(ledger.summary(group_by="day"));keep(ledger.summary(group_by="model",workspace_id="a"))
        keep(ledger.delete_groups("b","other"))
        db={"conversation":raw(store.db),"catalogBeforeDelete":before_model,"catalog":raw(catalog.db),"usage":raw(ledger.db)}
        store.close();catalog.close();ledger.close()
    return result,db
with tempfile.TemporaryDirectory(prefix="talyx-agent-settings-oracle-") as td:
    root=Path(td);folder=root/"fixture-folder";folder.mkdir()
    a=fixture(root/"original",folder,False);b=fixture(root/"native",folder,True)
    assert len(a[0])==len(b[0])
    for i,(x,y) in enumerate(zip(a[0],b[0])):assert x==y,(i,x,y)
    for name,tables in a[1].items():
        for table,records in tables.items():assert records==b[1][name][table],(name,table)
    print(f"PASS {len(b[0])} exact settings/catalog/reference/knowledge/usage returns/refusals, {sum(len(x) for x in b[1].values())} raw table snapshots")
    print("PASS original pricing/admission & scoped knowledge gates, no provider/secret/real file/network action")
