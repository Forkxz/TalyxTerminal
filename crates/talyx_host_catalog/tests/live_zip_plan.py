"""Actual original authenticated local ZIP install/upgrade and config inspect-only."""
from __future__ import annotations

import asyncio
import copy
import hashlib
import json
from pathlib import Path
import tempfile
import warnings
import zipfile
from unittest.mock import patch

import websockets

from live_host_catalog import actual_host,setup
from live_host_manifest import package
from zip_plan_parity import SYMLINK
from host.migration.archive import build_archive_zip
from host.native_catalog import NativeCatalogUnavailable
from talyx_sdk.errors import ContractError
from tests.platform.test_window import Window

def append(path,entries):
    with warnings.catch_warnings():
        warnings.filterwarnings("ignore",category=UserWarning,message="Duplicate name")
        with zipfile.ZipFile(path,"a") as z:
            for name,attr,body in entries:
                info=zipfile.ZipInfo(name);info.create_system=3;info.external_attr=attr
                z.writestr(info,body)
    return path

def unsafe_cases(module_id,base,version):
    prefix=f"{module_id}-{version}/"
    return [
        ("traversal",[("../../fixture-escaped.txt",0,b"fixture")],"writes outside"),
        ("absolute",[(str(base/"fixture-absolute.txt"),0,b"fixture")],"writes outside"),
        ("drive",[("C:/fixture.txt",0,b"fixture")],"writes outside"),
        ("ads",[(prefix+"name:stream",0,b"fixture")],"invalid filename"),
        ("trailing",[(prefix+"trailing.",0,b"fixture")],"invalid filename"),
        ("reserved",[(prefix+"CON.txt",0,b"fixture")],"reserved Windows filename"),
        ("symlink",[(prefix+"link",SYMLINK,b"fixture-target")],"symbolic link"),
        ("duplicate",[(prefix+"talyx.module.json",0,b"fixture duplicate")],"duplicate path entry"),
        ("unicode-case",[(prefix+"K.txt",0,b"one"),(prefix+"K.txt",0,b"two")],"case-insensitive"),
        ("normalization-collision",[(prefix+"dir/x.txt",0,b"one"),(prefix+"dir\\x.txt",0,b"two")],"duplicate path entry"),
    ]

def snapshot_directory(path):
    return {p.relative_to(path).as_posix():hashlib.sha256(p.read_bytes()).hexdigest()
            for p in sorted(path.rglob("*")) if p.is_file() and not p.is_symlink() and "__pycache__" not in p.parts}

def stage_clean(h):
    assert not any(x.name.startswith((".stage-",".install-")) for x in h.catalog.installed_root.iterdir())
    assert not (h.catalog.installed_root/"fixture-escaped.txt").exists()

async def refuse(p,window,cap,path,code,text,base):
    # Actual authenticated Window rejection plus same real original internal
    # router's user-call diagnostic, not a mocked extraction path.
    try:await window.call(cap,{"path":str(path)})
    except RuntimeError as exc:assert str(exc)==code,(cap,str(exc),code)
    else:raise AssertionError("Unsafe fixture admitted through actual WS")
    try:await p.call(cap,{"path":str(path)})
    except ContractError as exc:
        assert exc.code==code and text in exc.message,(cap,exc.to_dict(),text)
        return exc.message.replace(str(base),"<fixture-base>")
    raise AssertionError("Unsafe fixture admitted through actual internal router")

async def config_inspect(p,window,base,selected,ops):
    h=p.host;src=base/"cfg-src";(src/"platform").mkdir(parents=True)
    settings=b'{"global":{"fixture":"static config"},"workspaces":{}}'
    (src/"platform/settings.json").write_bytes(settings)
    good=base/"cfg-valid.zip"
    build_archive_zip(src,{"platformFormatVersion":h.migration._platform_format_version(),"modules":{},"includedPlatformExtras":[]},good)
    unsafe=base/"cfg-unsafe.zip";unsafe.write_bytes(good.read_bytes())
    append(unsafe,[("../fixture-config-escaped.txt",0,b"fixture")])
    tampered=base/"cfg-tampered.zip"
    with zipfile.ZipFile(good) as a,zipfile.ZipFile(tampered,"w") as b:
        for info in a.infolist():b.writestr(info,b'{"different":true}' if info.filename=="platform/settings.json" else a.read(info))
    live=h.config.data_dir/"platform/settings.json"
    before=live.read_bytes() if live.exists() else None
    count=ops["zip-scan"]
    errors=[]
    errors.append(await refuse(p,window,"platform.migration.inspect_import",unsafe,"invalid_input","writes outside",base))
    errors.append(await refuse(p,window,"platform.migration.inspect_import",tampered,"invalid_input","Checksum",base))
    assert not h.migration._staged
    preview=await window.call("platform.migration.inspect_import",{"path":str(good)})
    token=preview["stagingToken"];staged=h.migration._staged[token]
    assert (staged.stage_dir/"platform/settings.json").read_bytes()==settings
    assert preview["schemaVersion"]==1 and preview["compatible"] is True
    # Original restage helper only, no apply_import or live config write.
    old=staged.stage_dir;staged.needs_reextract=True
    await h.migration._ensure_stage_dir_ready(staged)
    assert staged.stage_dir!=old and not old.exists() and (staged.stage_dir/"platform/settings.json").read_bytes()==settings
    assert (live.read_bytes() if live.exists() else None)==before
    assert not (h.config.data_dir/"platform/fixture-config-escaped.txt").exists()
    if selected:assert ops["zip-scan"]-count==6,(ops,count) # two WS/internal rejects each + valid inspect + restage
    print("PASS actual authenticated original config inspect unsafe/checksum refusals, valid preview and original restaging exact; no apply or live profile change",flush=True)
    return errors,{"schemaVersion":preview["schemaVersion"],"platformFormatVersion":preview["platformFormatVersion"],
        "compatible":preview["compatible"],"estimatedUnpackedBytes":preview["estimatedUnpackedBytes"],"modules":preview["modules"]}

async def exercise(base,mode):
    official,user=setup(base);packages=base/"packages";selected=mode!="python";persistent=mode=="persistent"
    seen=[]
    def observe(op,payload):
        if op.startswith("zip-"):
            assert op=="zip-scan" and set(payload)=={"count","maxFiles","entries"}
            for row in payload["entries"]:
                assert set(row)=={"member","case","externalAttr","fileSize","directory"}
                if row["case"] is not None:
                    assert set(row["case"])=={"relative","lower","upperStems"}
            seen.append(copy.deepcopy(payload))
    async with actual_host(base,official,user,selected,persistent=persistent,observe_request=observe) as (p,ops):
        h=p.host;origin=h.config.ui_url.rstrip("/");errors=[]
        async with websockets.connect(f"ws://127.0.0.1:{p.port}/ws/bridge",origin=origin,proxy=None,max_size=None) as ws:
            window=Window(ws);welcome=await window.start();assert welcome["session"]
            for name,entries,text in unsafe_cases("sample_ext",base,"1.0.0"):
                path=append(package(packages,"1.0.0",f"unsafe-install-{name}"),entries)
                errors.append(await refuse(p,window,"platform.modules.install",path,"invalid_module",text,base))
                assert "sample_ext" not in h.catalog.modules and not (h.catalog.installed_root/"sample_ext").exists()
                stage_clean(h);assert not (base/"fixture-absolute.txt").exists()
            # Actual resource limits still Python, with small test-only caps.
            path=package(packages,"1.0.0","limit")
            with zipfile.ZipFile(path) as z:assert len(z.infolist())>1
            for key,cap,text in [("MAX_ZIP_FILES",1,"too many files"),("MAX_ZIP_BYTES",path.stat().st_size-1,"size limit"),
                                ("MAX_UNZIPPED_BYTES",1,"extracted archive exceeds")]:
                with patch("host.module_packages."+key,cap):
                    errors.append(await refuse(p,window,"platform.modules.install",path,"invalid_module",text,base))
                assert "sample_ext" not in h.catalog.modules;stage_clean(h)
            good=append(package(packages,"1.0.0","legitimate"),[
                ("sample_ext-1.0.0/文档/Écho.txt",0,b"fixture legitimate"),
                ("sample_ext-1.0.0/extra\\file.txt",0,b"fixture normalized")])
            result=await window.call("platform.modules.install",{"path":str(good)})
            assert result["version"]=="1.0.0";await p.ready("sample_ext")
            item=h.catalog.get("sample_ext")
            assert (item.directory/"文档/Écho.txt").read_bytes()==b"fixture legitimate"
            assert (item.directory/"extra/file.txt").read_bytes()==b"fixture normalized"
            await window.call("sample_ext.save_note",{"text":"zip-fixture-keep"})
            old_pid=p.process("sample_ext").endpoint.pid;old_files=snapshot_directory(item.directory)
            for name,entries,text in unsafe_cases("sample_ext",base,"1.1.0"):
                path=append(package(packages,"1.1.0",f"unsafe-upgrade-{name}"),entries)
                errors.append(await refuse(p,window,"platform.modules.upgrade",path,"invalid_module",text,base))
                assert p.process("sample_ext").endpoint.pid==old_pid
                assert h.catalog.get("sample_ext").manifest["version"]=="1.0.0" and snapshot_directory(item.directory)==old_files
                stage_clean(h);assert not (base/"fixture-absolute.txt").exists()
            assert (await window.call("sample_ext.info",{}))["note"]=="zip-fixture-keep"
            good_up=append(package(packages,"1.1.0","legitimate-upgrade"),[("sample_ext-1.1.0/文档/Écho.txt",0,b"fixture upgraded")])
            result=await window.call("platform.modules.upgrade",{"path":str(good_up)})
            assert result["version"]=="1.1.0";await p.ready("sample_ext")
            item=h.catalog.get("sample_ext")
            assert (item.directory/"文档/Écho.txt").read_bytes()==b"fixture upgraded"
            assert (await window.call("sample_ext.info",{}))["note"]=="zip-fixture-keep"
            crash=package(packages,"1.2.0","original-crash",crash=True)
            try:await p.call("platform.modules.upgrade",{"path":str(crash)})
            except ContractError as exc:assert "rolled back to 1.1.0" in exc.message
            else:raise AssertionError("Original worker crash failed to roll back")
            await p.ready("sample_ext")
            restored=await window.call("sample_ext.info",{})
            assert restored["version"]=="1.1.0" and restored["note"]=="zip-fixture-keep"
            assert (h.catalog.get("sample_ext").directory/"文档/Écho.txt").read_bytes()==b"fixture upgraded"
            stage_clean(h)
            if selected:
                pid=p.process("sample_ext").endpoint.pid;before=snapshot_directory(h.catalog.get("sample_ext").directory)
                would_be_valid=package(packages,"1.3.0","native-unavailable")
                with patch.object(h.native_catalog,"zip_scan",side_effect=NativeCatalogUnavailable()):
                    try:await window.call("platform.modules.upgrade",{"path":str(would_be_valid)})
                    except RuntimeError as exc:assert str(exc)=="unavailable"
                    else:raise AssertionError("Selected unavailable planner fell back")
                assert p.process("sample_ext").endpoint.pid==pid and snapshot_directory(h.catalog.get("sample_ext").directory)==before
                stage_clean(h)
            config_errors,preview=await config_inspect(p,window,base,selected,ops)
            assert "chart" not in h.supervisor.processes and "market" not in h.supervisor.processes
            if selected:
                assert ops["zip-scan"]>=25 and seen
                assert any(req["count"]>req["maxFiles"] and not req["entries"] for req in seen)
                assert any(row["case"] is not None for req in seen for row in req["entries"])
                print("PASS actual selected native ZIP central-directory-only boundary operations",json.dumps(ops,sort_keys=True),flush=True)
            else:assert not ops and not seen
            print("PASS actual authenticated original local ZIP install/upgrade unsafe paths and size/count, legitimate Unicode/normalized package, old worker untouched, actual rollback",mode,len(errors),"diagnostics",flush=True)
            return errors,config_errors,preview,restored

async def main():
    with tempfile.TemporaryDirectory(prefix="talyx-live-zip-plan-") as path:
        root=Path(path);baseline=await exercise(root/"default","python")
        for mode in ("one-shot","persistent"):
            current=await exercise(root/mode,mode)
            assert current==baseline,(mode,current,baseline)
        print("PASS actual original three-mode local package/config-scan diagnostics and lifecycle outcomes exact; no config apply or provider access",flush=True)

if __name__=="__main__":asyncio.run(main())
