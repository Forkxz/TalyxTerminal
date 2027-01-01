"""Actual original authenticated Host/SDK activation, reload failure, rollback."""
from __future__ import annotations
import asyncio
import json
from pathlib import Path
import tempfile
import time
from unittest.mock import patch

import websockets
from live_host_catalog import setup, actual_host
from live_host_manifest import package
from tests.platform.harness import write_contract
from tests.platform.test_window import Window
from talyx_sdk.errors import ContractError
from host.native_catalog import NativeCatalogUnavailable
from talyx_sdk.contract import check_ready

MALFORMED="""

@module.on_start
async def malformed_fixture_ready(ctx):
    # A real authenticated worker sends an invalid readiness declaration.
    from talyx_sdk import wire
    send=ctx.process.send
    def altered(envelope,body=b""):
        if envelope.get("t")=="ready":
            ready=wire.decode(body)
            ready["actions"]="malformed"
            body=wire.encode(ready)
        return send(envelope,body)
    ctx.process.send=altered
"""

async def failed(p,mid,needle):
    until=time.monotonic()+15
    while time.monotonic()<until:
        proc=p.process(mid)
        if proc.state=="failed" and proc.endpoint is None:
            assert needle in proc.problem,(needle,proc.problem)
            return proc.problem
        await asyncio.sleep(.05)
    raise AssertionError(f"{mid} did not stop in failed activation")

async def exercise(base,selected,persistent):
    base.mkdir();official,user=setup(base);projections=[]
    def observe(op,payload):
        if op=="check-ready":
            assert set(payload)=={"declared","served"}
            assert all(set(facts)=={"actions","streams","changes","deleteWorkspace","migration"} for facts in payload.values())
            projections.append(payload)
    async with actual_host(base,official,user,selected,persistent=persistent,observe_request=observe) as (p,calls):
        h=p.host
        async with websockets.connect(f"ws://127.0.0.1:{p.port}/ws/bridge",origin=h.config.ui_url.rstrip("/"),proxy=None,max_size=None) as socket:
            w=Window(socket);await w.start()
            old=p.process("echo").endpoint
            assert (await w.call("echo.whoami",{}))["pid"]
            path=official/"echo/backend/entry.py";original=path.read_text()
            path.write_text(original+"""
@module.action(effects=["read"])
async def extra_ready_case(input: Empty, call: Call) -> Empty:
    "Fixture extra action without regenerated contract."
    return {}
""")
            await w.call("platform.modules.reload",{"id":"echo"})
            mismatch=await failed(p,"echo","action extra_ready_case has a handler but is not in the contract")
            try:await w.call("echo.whoami",{})
            except RuntimeError as e:assert str(e)=="unavailable"
            else:raise AssertionError("Failed worker was routable")
            path.write_text(original+MALFORMED)
            await w.call("platform.modules.reload",{"id":"echo"})
            await failed(p,"echo","Selected native readiness declaration check unavailable or malformed" if selected else "is in the contract but has no handler")
            path.write_text(original)
            await w.call("platform.modules.reload",{"id":"echo"});await p.ready("echo")
            assert p.process("echo").endpoint is not old
            if selected:
                # Valid actual worker declaration + forged helper success must
                # never admit a mismatched worker, independent original guard.
                path.write_text(original+"""
@module.action(effects=["read"])
async def extra_ready_case(input: Empty, call: Call) -> Empty:
    "Fixture extra action without regenerated contract."
    return {}
""")
                with patch.object(h.native_catalog,"check_ready",return_value=[]):
                    await w.call("platform.modules.reload",{"id":"echo"})
                    await failed(p,"echo","Selected native readiness declaration check unavailable or malformed")
                path.write_text(original)
                with patch.object(h.native_catalog,"check_ready",side_effect=NativeCatalogUnavailable()):
                    await w.call("platform.modules.reload",{"id":"echo"})
                    await failed(p,"echo","Selected native readiness declaration check unavailable or malformed")
                await w.call("platform.modules.reload",{"id":"echo"});await p.ready("echo")
            good=package(base/"packages","1.0.0","good")
            assert (await w.call("platform.modules.install",{"path":str(good)}))["version"]=="1.0.0"
            await p.ready("sample_ext")
            await w.call("sample_ext.save_note",{"text":"ready-keep"})
            c=json.loads((h.catalog.get("sample_ext").directory/"public/contract.json").read_text())
            c["actions"]["missing_ready_fixture"]=c["actions"]["info"]
            old_dir=h.catalog.get("sample_ext").directory
            old_contract=(old_dir/"public/contract.json").read_bytes()
            bad=package(base/"packages","1.1.0","mismatch",contract=c)
            try:await p.call("platform.modules.upgrade",{"path":str(bad)})
            except ContractError as e:
                assert "rolled back to 1.0.0" in e.message and "missing_ready_fixture" in e.message,e.message
            else:raise AssertionError("Mismatched upgrade activated")
            await p.ready("sample_ext")
            assert (await w.call("sample_ext.info",{}))["note"]=="ready-keep"
            assert (await w.call("sample_ext.info",{}))["version"]=="1.0.0"
            assert (old_dir/"public/contract.json").read_bytes()==old_contract
            if selected:assert calls["check-ready"]>=7 and len(projections)>=calls["check-ready"]
            print("PASS actual readiness clean worker, mismatched reload stopped/unroutable, malformed authenticated ready, exact recovery, mismatch upgrade rollback preserving old contract/version/note", "persistent" if persistent else "one-shot" if selected else "default",f"nativeCalls={calls['check-ready']}",flush=True)
            return mismatch

async def main():
    with tempfile.TemporaryDirectory(prefix="ready-live-") as name:
        base=Path(name)
        values=[await exercise(base/m,selected,persistent) for m,selected,persistent in [("default",False,False),("one-shot",True,False),("persistent",True,True)]]
        assert values[0]==values[1]==values[2]
        print("PASS exact three-mode activation mismatch diagnostic, selected malformed/forged/failed helper refusal, no fallback")

if __name__=="__main__":asyncio.run(main())
