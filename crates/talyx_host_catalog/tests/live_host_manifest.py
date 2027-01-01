"""Actual original Host full selected manifest/contract validation lifecycle."""
from __future__ import annotations

import asyncio
from contextlib import nullcontext
import json
from pathlib import Path
import shutil
import sys
import tempfile
from unittest.mock import patch
import zipfile

import websockets

ROOT=Path(__file__).resolve().parents[3]
sys.path.insert(0,str(ROOT))
from host import catalog
from talyx_sdk.errors import ContractError
from tests.platform.test_window import Window
from tests.unit.test_module_lifecycle import _make_external_module_zip
from live_host_catalog import setup,actual_host,SHA,verify_loaded_order

def package(base,version,label,*,module_id="sample_ext",mutate=None,contract=None,crash=False):
    base.mkdir(parents=True,exist_ok=True)
    p=base/f"{module_id}-{version}-{label}.zip"
    _make_external_module_zip(p,module_id=module_id,version=version,include_contract=contract is not None,crash_on_start=crash)
    with zipfile.ZipFile(p) as inp:entries=[(i,inp.read(i)) for i in inp.infolist()]
    with zipfile.ZipFile(p,"w") as out:
        for info,raw in entries:
            if info.filename.endswith("/talyx.module.json") and mutate:
                value=json.loads(raw);mutate(value);raw=json.dumps(value).encode()
            if info.filename.endswith("/public/contract.json") and contract is not None:
                raw=json.dumps(contract).encode()
            out.writestr(info,raw)
    return p

async def refuse(p,cap,value,message):
    try:await p.call(cap,value)
    except ContractError as e:
        assert e.code=="invalid_module" and message in e.message,(cap,e.to_dict())
        return e.message
    raise AssertionError("Invalid original lifecycle input accepted: "+cap)

def no_python_success(selected):
    return (patch.object(catalog,"_manifest_schema",side_effect=AssertionError("Python v5 success validator invoked"))
            if selected else nullcontext())

async def exercise(base,selected):
    base.mkdir()
    official,user=setup(base)
    packages=base/"packages"
    async with actual_host(base,official,user,selected) as (p,calls):
        h=p.host;verify_loaded_order(p)
        origin=h.config.ui_url.rstrip("/")
        async with websockets.connect(f"ws://127.0.0.1:{p.port}/ws/bridge",origin=origin,proxy=None,max_size=None) as socket:
            window=Window(socket);welcome=await window.start()
            assert welcome["t"]=="welcome" and welcome["session"]
            listing=await window.call("platform.modules.list",{})
            failed={row["id"]:row["problem"] for row in listing if row["state"]=="failed"}
            assert set(failed)=={"official:bad_contract","official:bad_json","official:bad_schema","installed:duplicate_echo"}
            assert set(h.supervisor.processes)=={"echo","consumer"}
            errors=list(failed.items())
            bad=package(packages,"1.0.0","bad-preview",mutate=lambda m:m.update(preview="frontend/../bad.png"))
            errors.append(("install-schema",await refuse(p,"platform.modules.install",{"path":str(bad)},"preview:")))
            assert "sample_ext" not in h.catalog.modules and not (h.catalog.installed_root/"sample_ext").exists()
            good=package(packages,"1.0.0","good",mutate=lambda m:m.update(preview="frontend/not-present.png"))
            with no_python_success(selected):
                result=await window.call("platform.modules.install",{"path":str(good)})
            assert result["version"]=="1.0.0";await p.ready("sample_ext")
            assert h.catalog.get("sample_ext").manifest["preview"] is None # original normalization remains authority
            await window.call("sample_ext.save_note",{"text":"schema-keep"})
            old_pid=p.process("sample_ext").endpoint.pid
            bad_up=package(packages,"1.1.0","bad-schema",mutate=lambda m:m.update(requires={"echo":{"optional":"yes"}}))
            errors.append(("upgrade-schema",await refuse(p,"platform.modules.upgrade",{"path":str(bad_up)},"requires.echo.optional:")))
            assert p.process("sample_ext").endpoint.pid==old_pid
            assert h.catalog.get("sample_ext").manifest["version"]=="1.0.0"
            wrong=package(packages,"1.1.0","bad-contract",contract={"module":"foreign"})
            errors.append(("upgrade-contract",await refuse(p,"platform.modules.upgrade",{"path":str(wrong)},"the contract belongs to foreign")))
            assert p.process("sample_ext").endpoint.pid==old_pid
            assert (await window.call("sample_ext.info",{}))["note"]=="schema-keep"
            # Invalid proposed reload manifest refused before stopping original PID.
            path=h.catalog.get("sample_ext").directory/"talyx.module.json";old=path.read_bytes()
            value=json.loads(old);value["unknown_extra"]=1
            path.write_text(json.dumps(value))
            try:errors.append(("reload-schema",await refuse(p,"platform.modules.reload",{"id":"sample_ext"},"Additional properties are not allowed")))
            finally:path.write_bytes(old)
            assert p.process("sample_ext").endpoint.pid==old_pid
            good_up=package(packages,"1.1.0","good-up")
            with no_python_success(selected):
                up=await window.call("platform.modules.upgrade",{"path":str(good_up)})
            assert up["version"]=="1.1.0"
            note=await window.call("sample_ext.info",{})
            assert note["version"]=="1.1.0" and note["note"]=="schema-keep"
            crash=package(packages,"1.2.0","crash",crash=True)
            try:await p.call("platform.modules.upgrade",{"path":str(crash)})
            except ContractError as e:assert "rolled back to 1.1.0" in e.message
            else:raise AssertionError("Actual crashing worker was not rolled back")
            await p.ready("sample_ext")
            note=await window.call("sample_ext.info",{})
            assert note["version"]=="1.1.0" and note["note"]=="schema-keep"
            # Actual original in-place module folder install, not package staging.
            inzip=package(packages,"1.0.0","inplace",module_id="inplace_fixture")
            unpack=base/"inplace-unpack"
            with zipfile.ZipFile(inzip) as z:z.extractall(unpack) # controlled own fixture ZIP
            source=next(unpack.iterdir());target=h.catalog.installed_root/"inplace_fixture"
            shutil.copytree(source,target)
            mp=target/"talyx.module.json";valid=mp.read_bytes()
            invalid=json.loads(valid);invalid["platforms"]=["linux","linux"];mp.write_text(json.dumps(invalid))
            errors.append(("inplace-schema",await refuse(p,"platform.modules.install",{"path":str(target)},"platforms:")))
            assert target.is_dir() and "inplace_fixture" not in h.catalog.modules
            mp.write_bytes(valid)
            with no_python_success(selected):
                result=await window.call("platform.modules.install",{"path":str(target)})
            assert result["version"]=="1.0.0";await p.ready("inplace_fixture")
            assert (await window.call("inplace_fixture.info",{}))["version"]=="1.0.0"
            if selected:
                assert calls["validate-manifest-v5"]>=20 and calls["contract-identity"]>=12,calls
                print("PASS actual selected Rust manifest/contract operations",json.dumps(calls,sort_keys=True),flush=True)
            else:assert not calls
            print("PASS actual original Host startup, invalid manifest install/upgrade/reload/inplace, contract identity refusal before old PID stop, valid workers and actual rollback", "rust" if selected else "python",flush=True)
            return errors

async def main():
    with tempfile.TemporaryDirectory(prefix="talyx-host-manifest-live-") as name:
        base=Path(name)
        a=await exercise(base/"default",False)
        b=await exercise(base/"native",True)
        assert a==b,(a,b)
        print("PASS actual original default/Rust manifest+contract diagnostics exact, original validation and worker authority unchanged",flush=True)

if __name__=="__main__":asyncio.run(main())
