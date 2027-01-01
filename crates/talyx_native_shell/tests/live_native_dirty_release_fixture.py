"""Actual stopped Host/worker reconciliation, release-process SIGKILL at
every deletion prefix, and ordinary original Host+worker reopening.
"""
from __future__ import annotations
import asyncio
import copy
import json
import multiprocessing
import os
from pathlib import Path
import signal
import tempfile
import time

import orjson
from host.instance import HostAlreadyRunning,HostInstance
from host.native_dirty_save import read_journal
from talyx_sdk.native_save_fence import admission_state
from live_native_dirty_recovery_fixture import worker,wait_stopped
from native_dirty_recovery_fixture import authorize,recovery,evidence,stopped
from native_dirty_release_fixture import authorize_release,release,AUTH,ARCHIVE
from live_native_startup_fence import refuse_cli,recv
from live_native_editor_fixture import ROOT
from harness import running,route

def child_release(root,pipe,phase):
    token=pipe.recv()
    def hold(actual):
        if actual==phase:
            pipe.send(("held",actual));pipe.recv()
    result=release(root,token,hold)
    pipe.send(("done",result))

def kill_release(root,phase,token=None):
    context=multiprocessing.get_context("spawn")
    token=token or authorize_release(root)
    parent,child=context.Pipe()
    proc=context.Process(target=child_release,args=(root,child,phase));proc.start();child.close()
    try:
        parent.send(token);assert recv(parent,"held",15)==phase
        try:release(root,token)
        except HostAlreadyRunning:pass
        else:raise AssertionError("Actual concurrent release lock not enforced")
        os.kill(proc.pid,signal.SIGKILL);proc.join(10);assert proc.exitcode==-signal.SIGKILL
    finally:
        if proc.is_alive():proc.kill()
        proc.join(10);parent.close()
    assert not (root/AUTH).exists()
    return admission_state(root)

def seed_recovered(base,phase,expected,mixed=False,main_dock=False):
    root=base/"data"
    context=multiprocessing.get_context("spawn");parent,child=context.Pipe()
    proc=context.Process(target=worker,args=(base,phase,child,mixed,main_dock));proc.start();child.close()
    ready=None
    try:
        ready=recv(parent,"ready",40)
        pause=root/"platform/native-dirty-save-host-pause.json"
        deadline=time.monotonic()+10
        while not pause.exists() and time.monotonic()<deadline:time.sleep(.02)
        assert json.loads(pause.read_bytes())["transaction"]==ready["transaction"]
        token=authorize(root,ready["host"],ready["worker"])
        os.kill(proc.pid,signal.SIGKILL);proc.join(10);assert proc.exitcode==-signal.SIGKILL
        for identity in ready["modules"]:wait_stopped(identity)
        wait_stopped(ready["host"])
        assert recovery(root,token)==expected
        return ready
    finally:
        if proc.is_alive():proc.kill()
        proc.join(10);parent.close()
        if ready:
            for identity in ready["modules"]:
                if not stopped(identity):os.kill(identity[0],signal.SIGKILL);wait_stopped(identity)

async def reopen(base,expected,change=False):
    root=base/"data";i=read_journal(root).intent
    # Original repo Chart module, not old fixture-injected private route.
    modules=base/"original-modules";modules.mkdir(exist_ok=True)
    if not (modules/"chart").exists():
        (modules/"chart").symlink_to(ROOT/"modules/chart",target_is_directory=True)
        (modules/"market").symlink_to(base/"modules/market",target_is_directory=True)
    lock=HostInstance(root);lock.acquire({"fixture":"ordinary-reopen"})
    try:
        async with running(base,official_root=modules,wait=("market","chart")) as p:
            saved=await p.host.workspaces.load(i.scope["snapshot"])
            assert saved==orjson.loads(expected[0])
            listed=await p.call("chart.read_chart",{"view":"list"},workspace=i.scope["workspace"])
            assert {v["chartId"]:v["revision"] for v in listed["charts"]}=={r[0]:r[2] for r in expected[1]}
            assert evidence(root)[4:7]==expected
            assert admission_state(root)=="clear"
            token=authorize_release(root)
            try:release(root,token)
            except HostAlreadyRunning:pass
            else:raise AssertionError("Old release accessed live ordinary Host")
            # Outstanding consumed only after current Host really stops.
            if change:
                target=i.scope["chart"];ws=i.scope["workspace"]
                old=next(row for row in expected[1] if row[0]==target)
                updated=await p.call("chart.write_chart",{"operation":{"op":"edit","chartId":target,"baseRevision":old[2],
                    "changes":[{"kind":"drawing","tool":"hline","points":[{"time":"2026-12-31T03:00:00Z","price":151.0}]}]}},workspace=ws)
                assert updated["revision"]==old[2]+1
                layout=copy.deepcopy(saved["workspace"])
                layout["panels"][0]["state"]["state"]["revisions"][target]=updated["revision"]
                await p.call("platform.workspace.save",{"name":saved["name"],"summary":saved["summary"],"workspace":layout,
                            "snapshotId":i.scope["snapshot"],"expectedRevision":saved["revision"]},workspace=ws)
                # Original onSaved receives the COMPLETE inventory; passing only the
                # edited slot would intentionally delete omitted saved Charts.
                await route(p,"chart","POST","/charts/save",ws,{"charts":[{"chartId":cid,"revision":rev}
                    for cid,rev in layout["panels"][0]["state"]["state"]["revisions"].items()]})
                newer=evidence(root)[4:7]
                assert newer[0]!=expected[0] and newer[2]==expected[2]
                assert next(r for r in newer[1] if r[0]==target)[2:5:2]==(old[2]+1,old[2]+1)
                assert [r for r in newer[1] if r[0]!=target]==[r for r in expected[1] if r[0]!=target]
                expected=newer
    finally:
        lock.close()
    assert release(root,token)=="already-released"
    assert evidence(root)[4:7]==expected
    return expected

def case(committed):
    with tempfile.TemporaryDirectory(prefix="talyx-native-dirty-recovery-",dir="/tmp") as name:
        base=Path(name);root=base/"data"
        seed_recovered(base,"after_commit" if committed else "after_database","finalize-commit" if committed else "compensate-old")
        before=evidence(root)[4:7];assert admission_state(root)=="terminal"
        token=authorize_release(root)
        try:release(root,"wrong-token")
        except ValueError:pass
        else:raise AssertionError("Wrong separate release authority accepted")
        # Wrong token leaves same authorization outstanding.
        if committed:
            if os.environ.get("TALYX_NATIVE_RECOVERY_ENGINE")=="rust":
                before_release=evidence(root)
                key="TALYX_NATIVE_RECOVERY_BINARY_SHA256";original_sha=os.environ[key]
                try:
                    os.environ[key]="0"*64
                    try:release(root,token)
                    except ValueError:pass
                    else:raise AssertionError("Wrong Rust digest released actual profile")
                finally:os.environ[key]=original_sha
                assert evidence(root)==before_release and not (root/ARCHIVE).exists() and admission_state(root)=="terminal"
                print("PASS actual terminal release wrong Rust binary SHA refused; exact durable evidence and fence unchanged",flush=True)
                token=authorize_release(root)
            if os.environ.get("TALYX_NATIVE_RECOVERY_PERSISTENCE")=="rust":
                before_release=evidence(root)
                key="TALYX_NATIVE_PERSIST_BINARY_SHA256";original_sha=os.environ[key]
                try:
                    os.environ[key]="0"*64
                    try:release(root,token)
                    except ValueError:pass
                    else:raise AssertionError("Wrong persistence binary released actual profile")
                finally:os.environ[key]=original_sha
                assert evidence(root)==before_release and not (root/ARCHIVE).exists() and admission_state(root)=="terminal"
                print("PASS actual terminal release wrong Rust persistence SHA refused; exact durable evidence and fence unchanged",flush=True)
                token=authorize_release(root)
            # Use the already granted token for the first process-kill gate.
            for phase,status in (("archive","terminal"),("receipt","terminal"),("ledger","host-only"),("host","clear")):
                assert kill_release(root,phase,token if phase=="archive" else None)==status
                assert evidence(root)[4:7]==before
                if status!="clear":refuse_cli(base,status)
                print("PASS actual release process SIGKILL",phase,status,flush=True)
            token=authorize_release(root);assert release(root,token)=="already-released"
        else:assert release(root,token)=="released"
        archive=(root/ARCHIVE).read_bytes();assert admission_state(root)=="clear"
        # Genuine original Chart/Host reopen, no fake restored state.
        same=asyncio.run(reopen(base,before));assert same==before
        if committed:
            newer=asyncio.run(reopen(base,before,True))
            assert newer!=before and asyncio.run(reopen(base,newer))==newer
        else:assert asyncio.run(reopen(base,before))==before
        assert (root/ARCHIVE).read_bytes()==archive and admission_state(root)=="clear"
        print("PASS actual original Host/Chart reopened", "commit + newer ordinary saved edit" if committed else "abort + retained dirty current",flush=True)

def main():
    case(True);case(False)
    with tempfile.TemporaryDirectory(prefix="talyx-native-dirty-recovery-",dir="/tmp") as name:
        base=Path(name);root=base/"data"
        seed_recovered(base,"after_replace","conflict")
        e=evidence(root)
        try:authorize_release(root)
        except ValueError:pass
        else:raise AssertionError("Ambiguous transaction received release authority")
        assert evidence(root)==e and not (root/ARCHIVE).exists() and admission_state(root)=="pending"
        refuse_cli(base,"pending")
        print("PASS ambiguous actual Host crash remains unreleased",flush=True)

if __name__=="__main__":main()
