"""Actual original Host HTTP/WS + real Python worker native catalog parity."""
from __future__ import annotations

import asyncio
from collections import Counter
from contextlib import asynccontextmanager
import copy
import hashlib
import json
import os
from pathlib import Path
import shutil
import sys
import tempfile
from unittest.mock import patch

import uvicorn
import websockets

ROOT=Path(__file__).resolve().parents[3]
sys.path.insert(0,str(ROOT))
from host.app import Host,HostConfig
from host.instance import HostInstance
from host.native_catalog import NativeCatalog,NativeCatalogUnavailable
from host.secrets import MemorySecrets
from host.server import create_app,server_options
from tests.platform.harness import prepare,write_contract,free_port,Running
from tests.platform.test_window import Window

BINARY=Path(os.environ["TALYX_HOST_CATALOG_TEST_BINARY"]).resolve()
SHA=hashlib.sha256(BINARY.read_bytes()).hexdigest()

def dump(path,value):
    path.parent.mkdir(parents=True,exist_ok=True)
    path.write_text(json.dumps(value,ensure_ascii=False,indent=1),encoding="utf-8")

def installed_copy(source,target,module_id,*,provides=False):
    shutil.copytree(source,target)
    manifest=json.loads((target/"talyx.module.json").read_text())
    manifest["id"]=module_id
    manifest["name"]="Fixture "+module_id+" 中文"
    manifest["description"]="Synthetic catalog fixture"
    manifest["provides"]=({"echo.greeter":[{"id":"addon","descriptor":{"nested":{"z":1,"a":"中文"}}}]}
                          if provides else {})
    dump(target/"talyx.module.json",manifest)
    contract=json.loads((target/"public/contract.json").read_text())
    contract["module"]=module_id
    dump(target/"public/contract.json",contract)

def setup(base):
    official=prepare(base/"modules",("echo","consumer","late"))
    # Extend only an isolated copied original test worker with an actual
    # native SDK extension watcher. The repository fixture remains unchanged.
    entry=official/"echo/backend/entry.py"
    text=entry.read_text(encoding="utf-8").replace("    CTX = ctx\n","    CTX = ctx\n    ctx.watch_extensions('greeter', _record_catalog_extension)\n",1)
    text+="""

_CATALOG_EVENTS = []
def _record_catalog_extension(payload):
    _CATALOG_EVENTS.append(payload)

@module.action(effects=["read"])
async def catalog_probe(input: Empty, call: Call) -> dict[str, Any]:
    "Observed SDK extension notifications and direct current catalog."
    return {"events": _CATALOG_EVENTS, "direct": await CTX.extensions("greeter")}
"""
    entry.write_text(text,encoding="utf-8");write_contract(official/"echo")
    # Actual repository Chart/Market manifests, contracts, previews, locales,
    # guide/docs read unchanged. Never start either provider/business module.
    for name in ("chart","market"):
        (official/name).symlink_to(ROOT/"modules"/name,target_is_directory=True)
    broken=official/"bad_json";broken.mkdir();(broken/"talyx.module.json").write_text('{"id":')
    dump(official/"bad_schema"/"talyx.module.json",{"manifestVersion":5,"id":"bad_schema"})
    bad_contract=official/"bad_contract";bad_contract.mkdir()
    dump(bad_contract/"talyx.module.json",{"manifestVersion":5,"id":"bad_contract","version":"1.0.0","name":"Bad contract","entries":{}})
    (bad_contract/"public").mkdir();(bad_contract/"public/contract.json").write_text('{"module":')
    (official/"no_manifest").mkdir()
    (official/".hidden").mkdir();(official/".hidden/talyx.module.json").write_text('{}')
    user=base/"user";installed=user/"installed-modules";installed.mkdir(parents=True)
    shutil.copytree(official/"echo",installed/"duplicate_echo")
    installed_copy(official/"consumer",installed/"disabled_fixture","disabled_fixture",provides=True)
    installed_copy(official/"consumer",installed/"other_fixture","other_fixture",provides=True)
    for mode in ("python","rust"):
        dump(base/mode/"platform/modules.json",{"disabled":["echo","disabled_fixture"],"thirdPartyWarningAccepted":False})
    return official,user

@asynccontextmanager
async def actual_host(base,official,user,selected,*,persistent=None,observe_request=None):
    if persistent is None:persistent=selected and os.environ.get('TALYX_HOST_CATALOG_TEST_PERSISTENT')=='1'
    mode="rust" if selected else "python";data=base/mode;port=free_port()
    conf=HostConfig(data_dir=data,user_dir=user,official_root=official,
                    port=port,ui_url=f"http://127.0.0.1:{port}/",
                    secrets_store=MemorySecrets(),only={"echo","consumer"},signal_port=0,
                    native_catalog_binary=BINARY if selected else None,
                    native_catalog_sha256=SHA if selected else None,native_catalog_persistent=persistent)
    lock=HostInstance(data);lock.acquire({"port":port,"fixture":"read-only-catalog-"+mode})
    host=None;server=None;serving=None;child=None
    try:
        host=Host(conf)
        operations=Counter()
        if selected:
            native=host.native_catalog;real=native.request
            def observed(op,payload):
                if observe_request is not None:observe_request(op,payload)
                val=real(op,payload);operations[op]+=1;return val
            native.request=observed
        server=uvicorn.Server(uvicorn.Config(create_app(host),**server_options(port)))
        serving=asyncio.create_task(server.serve())
        while not server.started:
            if serving.done():serving.result()
            await asyncio.sleep(.02)
        p=Running(host,port);await p.ready("echo","consumer")
        if persistent:
            child=host.native_catalog._child
            assert child is not None and child.poll() is None
        yield p,operations
    finally:
        if server is not None:server.should_exit=True
        if serving is not None:await serving
        if child is not None:assert child.poll() is not None and host.native_catalog._child is None
        lock.close()

def normalize(snapshot):
    """Cross-process PID/installed fresh digest are expected to differ.
    These exact values are verified against each live supervisor/catalog
    separately before normalizing only those two genuine differences."""
    out=copy.deepcopy(snapshot)
    for rows in (out["list"],out["definitions"]):
        for row in rows:
            if row.get("pid") is not None:row["pid"]="<actual worker pid>"
            if row.get("source")=="installed" and "digest" in row:
                row["digest"]="<fresh installed digest>"
                row["assetBase"]=f"/api/modules/{row['id']}/files/<fresh installed digest>/"
    return out

def exact_ordered_value(actual,expected):
    # Dict equality alone would miss manifest/contract key order, especially
    # requires/provides and ordered user-owned descriptor objects.
    if isinstance(expected,dict):
        assert isinstance(actual,dict) and list(actual)==list(expected)
        for key in expected:exact_ordered_value(actual[key],expected[key])
    elif isinstance(expected,list):
        assert isinstance(actual,list) and len(actual)==len(expected)
        for a,e in zip(actual,expected,strict=True):exact_ordered_value(a,e)
    else:assert actual==expected

def verify_loaded_order(p):
    for item in p.host.catalog.modules.values():
        original=json.loads((item.directory/"talyx.module.json").read_text(encoding="utf-8"))
        # Existing original preview normalization happens after native lexical
        # decode. Allow only its original None replacement.
        for key in ("preview","previewLight"):
            if key in original and item.manifest.get(key) is None:original[key]=None
        exact_ordered_value(item.manifest,original)
        exact_ordered_value(item.contract,json.loads((item.directory/"public/contract.json").read_text(encoding="utf-8")))

def direct_projection():
    engine=NativeCatalog(BINARY,SHA,persistent=os.environ.get('TALYX_HOST_CATALOG_TEST_PERSISTENT')=='1');__import__('atexit').register(engine.close)
    # Bounded genuine native process tests for every process state, Python
    # truthiness fallback of empty problem, and unstarted worker PID.
    def module(mid,process,env=None):
        return {"id":mid,"source":"official","enabled":True,"manifest":{"id":mid,"name":mid,"version":"1.0.0"},
            "contract":{"module":mid},"digest":"digest","process":process,"environmentProblem":env}
    facts=[module("a",None,"env"),module("b",{"state":"starting","problem":"","pid":None},"fallback"),
           module("c",{"state":"failed","problem":"bad","pid":None},"ignored"),
           module("d",{"state":"ready","problem":None,"pid":42}),
           module("e",{"state":"stopped","problem":None,"pid":None})]
    rows=engine.projection("list",{"modules":facts,"skipped":[]})
    assert [(r["state"],r["problem"],r["pid"]) for r in rows]==[
        ("stopped","env",None),("starting","fallback",None),("failed","bad",None),
        ("ready",None,42),("stopped",None,None)]
    # Rust flags an unknown operation and duplicate loaded module identity
    # without ever invoking Python state or permission fallback.
    for operation,payload in [("not-an-op",{}),("list",{"modules":[facts[0],facts[0]],"skipped":[]})]:
        try:engine.request(operation,payload)
        except NativeCatalogUnavailable:pass
        else:raise AssertionError("Invalid native operation accepted")
    print("PASS direct sealed Rust process states/problem fallback and unknown/duplicate request refusal",flush=True)

def verify_original_exact(p,listing,definitions,extensions):
    host=p.host
    for row in listing:
        if row["id"] in ("echo","consumer"):
            assert row["state"]=="ready" and row["pid"]==host.supervisor.processes[row["id"]].endpoint.pid
            assert row["pid"]>0
    # Exact same-instant original Python implementation as an independent
    # oracle, not a runtime fallback. No await/worker dispatch while switched.
    saved_native=host.native_catalog;saved_catalog=host.catalog.native
    try:
        host.native_catalog=None;host.catalog.native=None
        assert listing==host.modules_list()
        assert definitions==host.definitions()
        assert extensions==host.catalog.implementations("echo.greeter")
    finally:host.native_catalog=saved_native;host.catalog.native=saved_catalog

async def exercise(base,official,user,selected):
    async with actual_host(base,official,user,selected) as (p,calls):
        h=p.host
        verify_loaded_order(p)
        assert set(h.supervisor.processes)=={"echo","consumer"}
        origin=h.config.ui_url.rstrip("/")
        async with websockets.connect(f"ws://127.0.0.1:{p.port}/ws/bridge",origin=origin,proxy=None,max_size=None) as socket:
            window=Window(socket);welcome=await window.start()
            assert welcome["t"]=="welcome" and welcome["session"]
            listing=await window.call("platform.modules.list",{})
            defs=await window.call("platform.modules.definitions",{})
            extensions=await window.call("platform.catalog.implementations",{"point":"echo.greeter"})
            assert await window.call("platform.modules.definitions",{"module":"chart"})==[next(row for row in defs if row["id"]=="chart")]
            assert await window.call("platform.modules.definitions",{"module":"missing"})==[]
            assert await window.call("platform.catalog.implementations",{"point":"unknown.foo"})==[]
            verify_original_exact(p,listing,defs,extensions)
            ids=[row["id"] for row in listing]
            assert ids==["chart","consumer","echo","late","market","disabled_fixture","other_fixture",
                         "official:bad_contract","official:bad_json","official:bad_schema","installed:duplicate_echo"],ids
            states={row["id"]:row for row in listing}
            assert states["disabled_fixture"]["enabled"] is False and states["disabled_fixture"]["state"]=="stopped"
            assert states["chart"]["state"]==states["market"]["state"]=="stopped"
            assert states["echo"]["enabled"] and states["installed:duplicate_echo"]["state"]=="failed"
            assert all(states[k]["problem"] for k in ids if ":" in k)
            assert [x["id"] for x in defs]==ids[:7]+["platform"]
            assert [x["moduleId"] for x in extensions]==["consumer","consumer","echo","other_fixture"]
            assert await window.call("echo.whoami",{})==await p.call("echo.whoami",{})
            try:await window.call("echo.whoami",{},**{"from":{"origin":"ai","module":"echo"}})
            except RuntimeError as exc:assert str(exc)=="permission_denied"
            else:raise AssertionError("Original window caller protection weakened")
            worker=await window.call("echo.catalog_probe",{})
            assert worker["direct"]==extensions
            greeting=await window.call("echo.greet_all",{})
            assert greeting["echo:own"]=={"text":"Hi Ann"} and greeting["consumer:polite"]=={"text":"Hello Ann"}
            assert greeting["consumer:rude"]=={"error":"invalid_output"}
            before={"list":listing,"definitions":defs,"extensions":extensions,"greet":greeting}
            # Existing original lifecycle operation on isolated fixture only.
            # Native catalog neither authorizes nor implements the mutation.
            disabled=await window.call("platform.modules.disable",{"id":"other_fixture"})
            assert disabled["enabled"] is False
            ext_after=await window.call("platform.catalog.implementations",{"point":"echo.greeter"})
            assert [v["moduleId"] for v in ext_after]==["consumer","consumer","echo"]
            deadline=asyncio.get_running_loop().time()+5
            while True:
                probe=await window.call("echo.catalog_probe",{})
                if probe["events"] and probe["events"][-1]==ext_after:break
                assert asyncio.get_running_loop().time()<deadline,"Actual worker extension notification missing"
                await asyncio.sleep(.04)
            assert probe["direct"]==ext_after
            la=await window.call("platform.modules.list",{});da=await window.call("platform.modules.definitions",{})
            verify_original_exact(p,la,da,ext_after)
            if selected:
                assert calls["discover"]==1 and calls["decode-json"]>=12 and all(calls[k]>0 for k in ("list","definitions","implementations")),calls
                native=h.native_catalog
                # Selected process refusal must produce unavailable, never
                # a Python publication fallback. Inject transport failure
                # only for this negative; actual normal path runs real Rust.
                with patch.object(native,"_persistent_exchange" if native.persistent else "_run",side_effect=NativeCatalogUnavailable()):
                    try:await window.call("platform.modules.list",{})
                    except RuntimeError as exc:assert str(exc)=="unavailable"
                    else:raise AssertionError("Native failure silently used Python")
                assert await window.call("echo.words",{})==await p.call("echo.words",{})
                assert native.decode_json('{"z":1,"a":123456789012345678901234567890,"z":2}')=={"z":2,"a":123456789012345678901234567890}
                assert list(native.decode_json('{"z":1,"a":2,"z":3}'))==["z","a"]
                for text in ('{bad','NaN','{"\\u0024serde_json::private::Number":"123"}'):
                    try:native.decode_json(text)
                    except ValueError:pass
                    else:raise AssertionError("Invalid/unsupported JSON accepted")
                print("PASS actual selected Host Rust operations",json.dumps(calls,sort_keys=True),flush=True)
            else:assert not calls
            print("PASS actual original Host WS", "rust" if selected else "python",
                  "11 list rows, 8 definitions, exact same-host Python oracle, actual extension worker delivery",flush=True)
            return normalize(before),normalize({"list":la,"definitions":da,"extensions":ext_after})

async def main():
    with tempfile.TemporaryDirectory(prefix="talyx-host-catalog-parity-") as name:
        base=Path(name)
        direct_projection()
        official,user=setup(base)
        wrong=base/"wrong-binary"
        try:Host(HostConfig(data_dir=wrong,user_dir=user,official_root=official,
            secrets_store=MemorySecrets(),native_catalog_binary=BINARY,native_catalog_sha256="0"*64))
        except NativeCatalogUnavailable:pass
        else:raise AssertionError("Wrong binary SHA accepted")
        assert not wrong.exists()
        old=await exercise(base,official,user,False)
        new=await exercise(base,official,user,True)
        assert old==new,"Cross-process default/Rust catalog parity differed"
        print("PASS exact Python/Rust catalog parity before/after actual worker lifecycle (only genuine PID/fresh installed digest normalized); wrong SHA before store writes",flush=True)

if __name__=="__main__":asyncio.run(main())
