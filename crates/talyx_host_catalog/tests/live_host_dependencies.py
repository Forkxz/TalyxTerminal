"""Actual original Host dependency decisions, worker lifecycle and rollback."""
from __future__ import annotations

import asyncio
from collections import Counter
from contextlib import asynccontextmanager
import hashlib
import json
import os
from pathlib import Path
import shutil
import sys
import tempfile
from unittest.mock import patch
import zipfile

import uvicorn
import websockets

ROOT=Path(__file__).resolve().parents[3]
sys.path.insert(0,str(ROOT))
from host.app import Host,HostConfig
from host.instance import HostInstance
from host.native_catalog import NativeCatalogUnavailable
from host.secrets import MemorySecrets
from host.server import create_app,server_options
from talyx_sdk.errors import ContractError
from tests.platform.harness import FIXTURES,Running,free_port,write_contract
from tests.platform.test_window import Window
from tests.unit.test_module_lifecycle import _make_external_module_zip

BINARY=Path(os.environ["TALYX_HOST_CATALOG_TEST_BINARY"]).resolve()
SHA=hashlib.sha256(BINARY.read_bytes()).hexdigest()

def dump(path,value):
    path.parent.mkdir(parents=True,exist_ok=True)
    path.write_text(json.dumps(value,indent=1,ensure_ascii=False),encoding="utf-8")

def fixture_module(folder,mid,requires):
    folder.mkdir(parents=True,exist_ok=True)
    directory=folder/mid
    shutil.copytree(FIXTURES/"late",directory)
    manifest=json.loads((directory/"talyx.module.json").read_text())
    manifest.update(id=mid,name="Local "+mid,requires=requires)
    dump(directory/"talyx.module.json",manifest)
    entry=directory/"backend/entry.py"
    entry.write_text(entry.read_text().replace('Module("late")',f'Module("{mid}")').replace("await asyncio.sleep(2)","await asyncio.sleep(0)"),encoding="utf-8")
    sys.path.insert(0,str(folder))
    try:write_contract(directory)
    finally:sys.path.remove(str(folder))
    return directory

def setup(base):
    official=base/"modules";user=base/"user";installed=user/"installed-modules"
    fixture_module(official,"base",{})
    fixture_module(official,"needs_missing",{"z_missing":{},"a_missing":{},"ghost_optional":{"optional":True}})
    fixture_module(official,"needs_disabled",{"disabled_leaf":{}})
    fixture_module(official,"optional_ok",{"absent":{"optional":True},"disabled_leaf":{"optional":True}})
    fixture_module(official,"cycle_a",{"cycle_b":{"optional":True}})
    fixture_module(official,"cycle_b",{"cycle_a":{"optional":True}})
    fixture_module(installed,"provider",{})
    fixture_module(installed,"a_client",{"provider":{}})
    fixture_module(installed,"z_client",{"provider":{}})
    fixture_module(installed,"optional_client",{"provider":{"optional":True}})
    fixture_module(installed,"disabled_leaf",{})
    dump(base/"data/platform/modules.json",{"disabled":["disabled_leaf"],"thirdPartyWarningAccepted":False})
    return official,user

def package(base,version,requires,crash=False,label=""):
    path=base/(f"sample-{version}-{label}.zip")
    _make_external_module_zip(path,version=version,include_contract=False,crash_on_start=crash)
    with zipfile.ZipFile(path) as inp:entries=[(i,inp.read(i)) for i in inp.infolist()]
    with zipfile.ZipFile(path,"w") as out:
        for info,raw in entries:
            if info.filename.rstrip("/").split("/")[-1]=="talyx.module.json":
                manifest=json.loads(raw);manifest["requires"]=requires;raw=json.dumps(manifest).encode()
            out.writestr(info,raw)
    return path

@asynccontextmanager
async def actual(base,selected):
    official,user=setup(base);data=base/"data";port=free_port()
    cfg=HostConfig(data_dir=data,user_dir=user,official_root=official,port=port,
        ui_url=f"http://127.0.0.1:{port}/",secrets_store=MemorySecrets(),signal_port=0,
        native_catalog_binary=BINARY if selected else None,native_catalog_sha256=SHA if selected else None,
        native_catalog_persistent=selected and os.environ.get('TALYX_HOST_CATALOG_TEST_PERSISTENT')=='1')
    lock=HostInstance(data);lock.acquire({"port":port,"fixture":"dependency-graph"})
    server=None;serving=None
    try:
        host=Host(cfg);operations=Counter()
        if selected:
            native=host.native_catalog;real=native.request
            def observed(op,payload):
                ans=real(op,payload);operations[op]+=1;return ans
            native.request=observed
        server=uvicorn.Server(uvicorn.Config(create_app(host),**server_options(port)))
        serving=asyncio.create_task(server.serve())
        while not server.started:
            if serving.done():serving.result()
            await asyncio.sleep(.02)
        p=Running(host,port)
        await p.ready("base","optional_ok","provider","a_client","z_client","optional_client")
        yield p,operations
    finally:
        if server is not None:server.should_exit=True
        if serving is not None:await serving
        lock.close()

async def must_refuse(p,name,value,code,message):
    try:await p.call(name,value)
    except ContractError as exc:
        assert exc.code==code and message in exc.message,(name,exc.to_dict())
        return exc.to_dict()
    raise AssertionError("Original Host call unexpectedly accepted: "+name)

async def socket_refuse(window,name,value,code):
    try:await window.call(name,value)
    except RuntimeError as exc:assert str(exc)==code,(name,exc)
    else:raise AssertionError("Original WS accepted forbidden action: "+name)

async def exercise(base,selected):
    async with actual(base,selected) as (p,calls):
        h=p.host
        origin=h.config.ui_url.rstrip("/")
        async with websockets.connect(f"ws://127.0.0.1:{p.port}/ws/bridge",origin=origin,proxy=None,max_size=None) as socket:
            window=Window(socket);welcome=await window.start()
            assert welcome["t"]=="welcome" and welcome["session"]
            listing=await window.call("platform.modules.list",{})
            states={r["id"]:r for r in listing}
            for mid,msg in {"needs_missing":"needs_missing requires z_missing, a_missing",
                            "needs_disabled":"needs_disabled requires disabled_leaf",
                            "cycle_a":"cycle_a has a circular dependency on cycle_a",
                            "cycle_b":"cycle_b has a circular dependency on cycle_b"}.items():
                assert states[mid]["state"]=="failed" and states[mid]["pid"] is None and states[mid]["problem"]==msg,(mid,states[mid])
            for mid in ("base","optional_ok","provider","a_client","z_client","optional_client"):
                assert states[mid]["state"]=="ready" and states[mid]["pid"]==p.process(mid).endpoint.pid
                assert "readyAt" in await window.call(mid+".ping",{})
            assert states["disabled_leaf"]["enabled"] is False and states["disabled_leaf"]["state"]=="stopped"
            startup={mid:{k:v for k,v in row.items() if k not in ("pid",)} for mid,row in states.items()}
            errors=[]
            provider_pid=p.process("provider").endpoint.pid
            errors.append(await must_refuse(p,"platform.modules.disable",{"id":"provider"},"conflict","a_client, z_client cannot work without provider"))
            await socket_refuse(window,"platform.modules.uninstall",{"id":"provider"},"conflict")
            assert p.process("provider").endpoint.pid==provider_pid
            errors.append(await must_refuse(p,"platform.modules.uninstall",{"id":"provider"},"conflict","a_client, z_client cannot work without provider"))
            before=calls["dependents"]
            await socket_refuse(window,"platform.modules.disable",{"id":"base"},"permission_denied")
            assert calls["dependents"]==before
            for mid in ("a_client","z_client"):
                assert not (await window.call("platform.modules.disable",{"id":mid}))["enabled"]
            assert not (await window.call("platform.modules.disable",{"id":"provider"}))["enabled"]
            assert p.process("optional_client").state=="ready"
            errors.append(await must_refuse(p,"platform.modules.enable",{"id":"a_client"},"unavailable","a_client requires provider"))
            assert not h.catalog.get("a_client").enabled
            await window.call("platform.modules.enable",{"id":"provider"});await p.ready("provider")
            for mid in ("a_client","z_client"):
                await window.call("platform.modules.enable",{"id":mid});await p.ready(mid)
            # Proposed reload replaces existing edges. Refuse before stopping
            # or adopting any mutated fixture manifest; original process stays.
            provider=h.catalog.get("provider")
            path=provider.directory/"talyx.module.json";old=path.read_bytes();changed=json.loads(old)
            changed["requires"]={"a_client":{}};dump(path,changed);pid=p.process("provider").endpoint.pid
            try:
                errors.append(await must_refuse(p,"platform.modules.reload",{"id":"provider"},"conflict","provider has a circular dependency on provider"))
                assert h.catalog.get("provider") is provider and p.process("provider").endpoint.pid==pid
            finally:path.write_bytes(old)
            assert "readyAt" in await window.call("provider.ping",{})
            # Valid proposed optional missing dependency is also admitted by
            # the original reload path, which regenerates/starts the worker.
            optional_reload=json.loads(old);optional_reload["requires"]={"reload_optional":{"optional":True}}
            dump(path,optional_reload)
            reloaded=await window.call("platform.modules.reload",{"id":"provider"})
            assert reloaded["enabled"]
            await p.ready("provider")
            assert h.catalog.get("provider").requires==optional_reload["requires"]
            assert p.process("provider").endpoint.pid!=pid and "readyAt" in await window.call("provider.ping",{})
            # Actual local original package install denied before registration.
            bad=package(base,"1.0.0",{"z_missing":{},"a_missing":{}},label="bad")
            errors.append(await must_refuse(p,"platform.modules.install",{"path":str(bad)},"unavailable","sample_ext requires z_missing, a_missing"))
            assert "sample_ext" not in h.catalog.modules and not (h.catalog.installed_root/"sample_ext").exists()
            good=package(base,"1.0.0",{"provider":{}},label="good")
            installed=await window.call("platform.modules.install",{"path":str(good)})
            assert installed["version"]=="1.0.0";await p.ready("sample_ext")
            await window.call("sample_ext.save_note",{"text":"keep-my-data"})
            old_pid=p.process("sample_ext").endpoint.pid
            bad_upgrade=package(base,"1.1.0",{"z_missing":{},"a_missing":{}},label="bad-up")
            errors.append(await must_refuse(p,"platform.modules.upgrade",{"path":str(bad_upgrade)},"unavailable","sample_ext requires z_missing, a_missing"))
            assert p.process("sample_ext").endpoint.pid==old_pid and h.catalog.get("sample_ext").manifest["version"]=="1.0.0"
            good_upgrade=package(base,"1.1.0",{"provider":{}},label="good-up")
            upgraded=await window.call("platform.modules.upgrade",{"path":str(good_upgrade)})
            assert upgraded["version"]=="1.1.0"
            info=await window.call("sample_ext.info",{})
            assert info["version"]=="1.1.0" and info["note"]=="keep-my-data"
            # Allowed dependency plan, actual crash in the new worker: the
            # original Host owns rollback and restores old process/data.
            crash=package(base,"1.2.0",{"provider":{}},crash=True,label="crash-up")
            try:await p.call("platform.modules.upgrade",{"path":str(crash)})
            except ContractError as exc:assert "rolled back to 1.1.0" in exc.message;errors.append(exc.to_dict())
            else:raise AssertionError("Actual crashing fixture upgrade did not rollback")
            await p.ready("sample_ext")
            restored=await window.call("sample_ext.info",{})
            assert restored["version"]=="1.1.0" and restored["note"]=="keep-my-data"
            assert not (await window.call("platform.modules.disable",{"id":"sample_ext"}))["enabled"]
            disabled=package(base,"1.3.0",{"still_missing":{}},label="disabled-up")
            state=await window.call("platform.modules.upgrade",{"path":str(disabled)})
            assert state["version"]=="1.3.0" and not state["enabled"] and state["state"]=="stopped"
            errors.append(await must_refuse(p,"platform.modules.enable",{"id":"sample_ext"},"unavailable","sample_ext requires still_missing"))
            if selected:
                native=h.native_catalog;real=native.request
                def fail_only_dependency(op,payload):
                    if op=="dependents":raise NativeCatalogUnavailable()
                    return real(op,payload)
                with patch.object(native,"request",side_effect=fail_only_dependency):
                    # Would normally succeed: prove no Python fallback into
                    # the original mutation if the selected planner fails.
                    await socket_refuse(window,"platform.modules.disable",{"id":"optional_client"},"unavailable")
                assert h.catalog.get("optional_client").enabled and p.process("optional_client").state=="ready"
                assert calls["check-dependencies"]>=20 and calls["dependents"]>=5,calls
                print("PASS actual selected native dependency operations",json.dumps(calls,sort_keys=True),flush=True)
            else:assert not calls
            print("PASS actual original Host dependency startup, WS disable/uninstall/enable, reload preflight, local install/upgrade and actual worker rollback", "rust" if selected else "python",flush=True)
            # Exact substantive diagnosis parity; rollback may include
            # actual PID/path text in reason, so record its fixed outcome.
            return startup,[e["message"] for e in errors if "rolled back" not in e["message"]]

async def main():
    with tempfile.TemporaryDirectory(prefix="talyx-host-dependencies-") as name:
        base=Path(name)
        a=await exercise(base/"python",False)
        b=await exercise(base/"rust",True)
        assert a==b,"Original Python vs Rust actual startup or lifecycle diagnostics differed"
        print("PASS original default and selected native real Host lifecycle diagnostics equivalent; no planner mutation authority",flush=True)

if __name__=="__main__":asyncio.run(main())
