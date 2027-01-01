"""Actual local disposable package preview/installation/upgrade rollback in three modes."""
from __future__ import annotations
import asyncio
from pathlib import Path
import tempfile
from unittest.mock import patch

import websockets
from live_host_catalog import setup,actual_host
from live_host_manifest import package
from tests.platform.test_window import Window
from host.native_catalog import NativeCatalogUnavailable
from host.updates import current_version
from talyx_sdk.errors import ContractError

async def error(p,cap,args,code,needle):
    try:await p.call(cap,args)
    except ContractError as e:
        assert e.code==code and needle in e.message,(e.code,e.message,code,needle)
        return e.message
    raise AssertionError("Unexpected package admission "+cap)

async def exercise(base,selected,persistent):
    base.mkdir();official,user=setup(base)
    observed=[]
    def observe(op,data):
        if op=="compare-package-versions":
            assert set(data)=={"candidate","existing"} and all(isinstance(v,str) for v in data.values())
            observed.append(data)
    async with actual_host(base,official,user,selected,persistent=persistent,observe_request=observe) as (p,counts):
        h=p.host;pkgs=base/"pkgs";notes=[]
        mk=lambda version,label,**kw:package(pkgs,version,label,**kw)
        minv=lambda value:lambda manifest:manifest.update(minPlatformVersion=value)
        async with websockets.connect(f"ws://127.0.0.1:{p.port}/ws/bridge",origin=h.config.ui_url.rstrip("/"),proxy=None,max_size=None) as socket:
            w=Window(socket);await w.start()
            inspect=lambda path:w.call("platform.modules.inspect_source",{"source":str(path)})
            impossible=mk("1.0.0","minimum-future",mutate=minv("99.0.0"))
            invalid=mk("1.0.0","minimum-invalid",mutate=minv("01.0.0"))
            for path,required in ((impossible,"99.0.0"),(invalid,"01.0.0")):
                preview=await inspect(path)
                assert preview["action"]=="install" and not preview["compatible"] and required in preview["warnings"][0]
                notes.append(preview["warnings"])
                notes.append(await error(p,"platform.modules.install",{"stagingToken":preview["stagingToken"]},"invalid_module",required))
                assert "sample_ext" not in h.catalog.modules and not (h.catalog.installed_root/"sample_ext").exists()
            good=mk("1.0.0","minimum-equal",mutate=minv(current_version()+"+fixture"))
            preview=await inspect(good);assert preview["compatible"] and preview["action"]=="install"
            assert (await w.call("platform.modules.install",{"stagingToken":preview["stagingToken"]}))["version"]=="1.0.0"
            await p.ready("sample_ext");await w.call("sample_ext.save_note",{"text":"version-keep"})
            old=p.process("sample_ext").endpoint;directory=h.catalog.get("sample_ext").directory
            old_manifest=(directory/"talyx.module.json").read_bytes()
            same=mk("1.0.0+fixture","build-meta")
            preview=await inspect(same);assert preview["action"]=="same" and preview["compatible"]
            h.staging.discard(preview["stagingToken"])
            lower=mk("1.0.0-rc.1","lower-pre")
            preview=await inspect(lower);assert preview["action"]=="downgrade" and "Downgrading" in preview["warnings"][0]
            notes.append(preview["warnings"])
            notes.append(await error(p,"platform.modules.upgrade",{"stagingToken":preview["stagingToken"]},"conflict","older than installed"))
            assert p.process("sample_ext").endpoint is old and (directory/"talyx.module.json").read_bytes()==old_manifest
            bad_min=mk("1.1.0","higher-invalid-min",mutate=minv("99.0.0"))
            preview=await inspect(bad_min);assert preview["action"]=="upgrade" and not preview["compatible"]
            notes.append(await error(p,"platform.modules.upgrade",{"stagingToken":preview["stagingToken"]},"invalid_module","99.0.0"))
            assert p.process("sample_ext").endpoint is old and (directory/"talyx.module.json").read_bytes()==old_manifest
            invalid_version=mk("01.1.0","invalid-version")
            notes.append(await error(p,"platform.modules.upgrade",{"path":str(invalid_version)},"invalid_input","Invalid semantic version"))
            assert p.process("sample_ext").endpoint is old
            # Python's arbitrary-size core version is outside the pinned
            # standard native domain: no actual unsupported write permitted.
            huge=mk("18446744073709551616.0.0","unsupported-core")
            if selected:
                stages_before=set(h.staging._items)
                await error(p,"platform.modules.inspect_source",{"source":str(huge)},"unavailable","no Python fallback")
                assert set(h.staging._items)==stages_before
                await error(p,"platform.modules.upgrade",{"path":str(huge)},"unavailable","no Python fallback")
                for forged in ({"kind":"ok","order":0},{"kind":"ok","order":1}):
                    with patch.object(h.native_catalog,"compare_package_versions",return_value=forged):
                        await error(p,"platform.modules.upgrade",{"path":str(lower)},"unavailable","no Python fallback")
                    assert p.process("sample_ext").endpoint is old
                with patch.object(h.native_catalog,"compare_package_versions",side_effect=NativeCatalogUnavailable()):
                    await error(p,"platform.modules.inspect_source",{"source":str(lower)},"unavailable","no Python fallback")
                    await error(p,"platform.modules.upgrade",{"path":str(lower)},"unavailable","no Python fallback")
                assert set(h.staging._items)==stages_before
            else:
                preview=await inspect(huge);assert preview["action"]=="upgrade";h.staging.discard(preview["stagingToken"])
            assert p.process("sample_ext").endpoint is old and (directory/"talyx.module.json").read_bytes()==old_manifest
            higher=mk("1.1.0","actual-upgrade",mutate=minv("0.4.11-rc.1"))
            preview=await inspect(higher);assert preview["action"]=="upgrade" and preview["compatible"]
            assert (await w.call("platform.modules.upgrade",{"stagingToken":preview["stagingToken"]}))["version"]=="1.1.0"
            await p.ready("sample_ext")
            assert (await w.call("sample_ext.info",{}))["note"]=="version-keep"
            previous=(directory/"talyx.module.json").read_bytes()
            crash=mk("1.2.0","crash",crash=True)
            preview=await inspect(crash);assert preview["action"]=="upgrade"
            notes.append(await error(p,"platform.modules.upgrade",{"stagingToken":preview["stagingToken"]},"invalid_module","rolled back to 1.1.0"))
            await p.ready("sample_ext")
            assert (directory/"talyx.module.json").read_bytes()==previous and (await w.call("sample_ext.info",{}))["note"]=="version-keep"
            preview=await inspect(good);assert preview["action"]=="downgrade"
            restored=await w.call("platform.modules.upgrade",{"stagingToken":preview["stagingToken"],"allowDowngrade":True})
            assert restored["version"]=="1.0.0"
            await p.ready("sample_ext")
            assert (await w.call("sample_ext.info",{}))["note"]=="version-keep"
            if selected:assert len(observed)==counts["compare-package-versions"]>=20
            print("PASS actual original local preview/install minimum invalid/future/equal, build metadata same, prerelease downgrade refusal, invalid candidate, actual upgrade+rollback and explicitly allowed downgrade, old endpoint/files/note retained on rejection", "persistent" if persistent else "one-shot" if selected else "default",f"nativeCalls={counts['compare-package-versions']}",flush=True)
            return notes[:-1] # actual crash diagnostic has per-process log timestamps/paths

async def main():
    with tempfile.TemporaryDirectory(prefix="version-live-") as name:
        base=Path(name)
        result=[await exercise(base/m,s,p) for m,s,p in (("default",False,False),("one-shot",True,False),("persistent",True,True))]
        assert result[0]==result[1]==result[2]
        print("PASS exact three-mode original local lifecycle diagnostics and substantive outcomes; unsupported/forged/unavailable selected refuses without stopping old worker; no remote actions")

if __name__=="__main__":asyncio.run(main())
