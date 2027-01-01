"""Genuine Host process-kill boundaries and explicit offline recovery.
Terminal markers remain fenced. This is not automatic power-loss recovery.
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
from uuid import uuid4

from host.instance import HostAlreadyRunning
from host.native_dirty_save import digest,read_journal,DECISION
from talyx_sdk.native_save_fence import admission_state
from live_native_editor_fixture import fixture,mount
from live_native_dirty_save_fixture import coherent_edit
from live_native_startup_fence import refuse_cli,recv
from native_dirty_recovery_fixture import (authorize,recovery,evidence,process_identity,stopped,AUTH)

async def child(root,phase,pipe,mixed=False,main_dock=False):
    async with fixture(multi=True,save=True,save_fault="hold_"+phase,root=root,lock_profile=True,mixed=mixed,main_dock=main_dock) as (p,d,authority,approved,saved,before,record):
        b,stamp,owner,beat,body,connect=await mount(p,authority,approved,saved)
        sock=await connect(body);scope=json.loads(await sock.recv())["scope"]
        if mixed:
            packet=json.loads(await sock.recv())
            assert packet["kind"]=="market_inventory" and packet["scope"]==scope
            assert digest(packet["data"])==scope["market"]["inventoryDigest"]
        ack=await coherent_edit(sock,scope,record)
        state=copy.deepcopy((await p.host.workspaces.load(saved["snapshotId"]))["workspace"]["panels"][0]["state"]["state"])
        state["revisions"][scope["chart"]]=ack["result"]["revision"]
        capture={"operation":uuid4().hex,"sequence":2,"panelDigest":digest(state),"panelState":state}
        if mixed:
            from host.native_mixed_save import inventory
            market=copy.deepcopy((await p.host.workspaces.load(saved["snapshotId"]))["workspace"]["panels"][1]["state"]["state"])
            market["area"]="watchlists"
            capture.update(marketState=market,marketInventoryDigest=scope["market"]["inventoryDigest"],
                           inventoryDigest=digest(inventory(scope,state,market)))
        pipe.send(("ready",{"host":process_identity(os.getpid()),"worker":process_identity(scope["pid"]),
                            "transaction":capture["operation"],
                            "modules":[process_identity(v.process.pid) for v in p.host.supervisor.processes.values()]}))
        await sock.send(json.dumps({"kind":"save","scope":scope,"capture":capture,"confirmed":True}))
        await asyncio.Event().wait()

def worker(root,phase,pipe,mixed=False,main_dock=False):
    try:asyncio.run(child(root,phase,pipe,mixed,main_dock))
    except BaseException as exc:
        pipe.send(("error",repr(exc)))
        raise
    finally:pipe.close()

def wait_stopped(identity,limit=16):
    deadline=time.monotonic()+limit
    while not stopped(identity) and time.monotonic()<deadline:time.sleep(.05)
    assert stopped(identity),f"Historical process remains alive: {identity}"

def run_case(phase,expected,conflict=False):
    with tempfile.TemporaryDirectory(prefix="talyx-native-dirty-recovery-",dir="/tmp") as name:
        base=Path(name);root=base/"data"
        context=multiprocessing.get_context("spawn");parent,pipe=context.Pipe()
        proc=context.Process(target=worker,args=(base,phase,pipe));proc.start();pipe.close()
        ready=None
        try:
            ready=recv(parent,"ready",40);assert ready["host"][0]==proc.pid
            pause=root/"platform/native-dirty-save-host-pause.json"
            deadline=time.monotonic()+10
            while not pause.exists() and time.monotonic()<deadline:time.sleep(.02)
            assert json.loads(pause.read_bytes())=={"transaction":ready["transaction"],"phase":phase,"hostPid":proc.pid,"workerPid":ready["worker"][0]}
            token=authorize(root,ready["host"],ready["worker"])
            before=evidence(root)
            try:recovery(root,token)
            except HostAlreadyRunning:pass
            else:raise AssertionError("Live original Host exclusion lost")
            assert (root/AUTH).exists() and evidence(root)==before
            os.kill(proc.pid,signal.SIGKILL);proc.join(10)
            assert proc.exitcode==-signal.SIGKILL
            for identity in ready["modules"]:wait_stopped(identity)
            wait_stopped(ready["host"])
            assert evidence(root)==before
            if conflict:
                # Inject controlled newer raw snapshot conflict only after
                # stopped Host/worker. No claim of ordinary admission.
                i=before[0].intent;path=root/"platform/snapshots"/(i.scope["snapshot"]+".json")
                path.write_bytes(path.read_bytes()+b" ")
                before=evidence(root)
            status=admission_state(root);assert status!="clear"
            refuse_cli(base,status)
            try:recovery(root,"incorrect")
            except ValueError:pass
            else:raise AssertionError("Wrong one-time token accepted")
            assert evidence(root)==before
            if os.environ.get("TALYX_NATIVE_RECOVERY_ENGINE")=="rust" and phase=="after_database" and not conflict:
                # Real pending saved-only receipt, real stopped Host/worker,
                # correct one-time authority but wrong Rust executable SHA.
                # Authority is consumed as before; no Python fallback or
                # durable mutation/recovery is permitted.
                key="TALYX_NATIVE_RECOVERY_BINARY_SHA256";original_sha=os.environ[key]
                try:
                    os.environ[key]="0"*64
                    try:recovery(root,token)
                    except ValueError:pass
                    else:raise AssertionError("Wrong Rust digest recovered actual profile")
                finally:os.environ[key]=original_sha
                assert not (root/AUTH).exists() and evidence(root)==before and admission_state(root)==status
                print("PASS actual pending recovery wrong Rust binary SHA refused; exact durable evidence unchanged",flush=True)
                token=authorize(root,ready["host"],ready["worker"])
            if os.environ.get("TALYX_NATIVE_RECOVERY_PERSISTENCE")=="rust" and phase=="after_database" and not conflict:
                # Actual Rust decision already selected compensation, but
                # Rust persistence executable identity must preflight before
                # any original DB/metadata mutation, not midway through it.
                key="TALYX_NATIVE_PERSIST_BINARY_SHA256";original_sha=os.environ[key]
                try:
                    os.environ[key]="0"*64
                    try:recovery(root,token)
                    except ValueError:pass
                    else:raise AssertionError("Wrong persistence binary recovered actual profile")
                finally:os.environ[key]=original_sha
                assert not (root/AUTH).exists() and evidence(root)==before and admission_state(root)==status
                print("PASS actual pending recovery wrong Rust persistence SHA refused; exact durable evidence unchanged",flush=True)
                token=authorize(root,ready["host"],ready["worker"])
            if os.environ.get("TALYX_NATIVE_RECOVERY_DB")=="rust" and phase=="after_database" and not conflict:
                key="TALYX_NATIVE_DB_BINARY_SHA256";original_sha=os.environ[key]
                try:
                    os.environ[key]="0"*64
                    try:recovery(root,token)
                    except ValueError:pass
                    else:raise AssertionError("Wrong database executable recovered actual profile")
                finally:os.environ[key]=original_sha
                assert not (root/AUTH).exists() and evidence(root)==before and admission_state(root)==status
                print("PASS actual pending recovery wrong Rust database SHA refused; exact durable evidence unchanged",flush=True)
                token=authorize(root,ready["host"],ready["worker"])
            assert recovery(root,token)==expected
            after=evidence(root);i=after[0].intent
            try:recovery(root,token)
            except ValueError:pass
            else:raise AssertionError("Consumed authority replay accepted")
            if expected=="conflict":
                assert after==before
            else:
                committed=expected in ("finalize-commit","retain-commit")
                assert after[4]==(i.after_snapshot if committed else i.before_snapshot)
                assert after[5]==(i.after_rows if committed else i.before_rows)
                assert after[6]==i.edit and admission_state(root)=="terminal"
                fresh=authorize(root,ready["host"],ready["worker"])
                assert recovery(root,fresh)=="retain-"+("commit" if committed else "abort")
                assert after==evidence(root)
            # Actual original Host refused on repeated start, including exact
            # terminal recovery; release remains explicitly unimplemented.
            for _ in range(2):refuse_cli(base,admission_state(root))
            print("PASS actual Host SIGKILL",phase,"conflict" if conflict else "",expected,
                  "journal",after[0].phase,"current/saved",[(v[2],v[4]) for v in after[5]],flush=True)
        finally:
            if proc.is_alive():proc.kill()
            proc.join(10);parent.close()
            if ready:
                for identity in ready["modules"]:
                    if not stopped(identity):
                        # Only the exact recorded disposable child identity.
                        os.kill(identity[0],signal.SIGKILL);wait_stopped(identity)

def prove_sync():
    # Actual write_atomic and actual fsync of file then parent directory.
    from unittest.mock import patch
    from host.native_dirty_save import durable_bytes
    import stat
    with tempfile.TemporaryDirectory(prefix="talyx-native-dirty-recovery-",dir="/tmp") as name:
        path=Path(name)/"snapshot";seen=[];sync=os.fsync
        def track(fd):
            seen.append(stat.S_IFMT(os.fstat(fd).st_mode));return sync(fd)
        with patch("os.fsync",track):durable_bytes(path,b"exact bytes")
        assert seen==[stat.S_IFREG,stat.S_IFDIR] and path.read_bytes()==b"exact bytes"
        print("PASS actual file fsync then directory fsync",flush=True)

def main():
    prove_sync()
    for phase,expected,conflict in (
        ("pre_database","abort-unapplied",False),
        ("after_database","compensate-old",False),
        ("after_replace","conflict",False),
        ("after_snapshot","conflict",False),
        ("after_commit","finalize-commit",False),
        ("after_terminal","retain-commit",False),
        ("after_database","conflict",True)):
        run_case(phase,expected,conflict)

if __name__=="__main__":main()
