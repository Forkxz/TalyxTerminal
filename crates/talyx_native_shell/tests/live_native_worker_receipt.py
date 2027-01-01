"""Actual official live Chart worker receipt/row transaction, disposable ONLY.

Production worker routes and write fence are unmodified. A test-only entry is
copied into a temporary official module catalog, starts the original ChartApp,
and adds a local fixture controller. Actual Host snapshot lock + module owner
identity fence the one synthetic candidate. Parent SIGKILLs the actual worker
or Host at live SQL and Host snapshot/decision boundaries. No user profile or production writer.
"""
from __future__ import annotations

import asyncio
import base64
from contextlib import closing
from copy import deepcopy
from dataclasses import replace
import json
import hashlib
import multiprocessing
import os
from pathlib import Path
import shutil
import signal
import sys
import tempfile
import time
from uuid import uuid4

import orjson
import psutil

ROOT=Path(__file__).resolve().parents[3]
sys.path.insert(0,str(ROOT/"tests/platform"))
from harness import prepare, running, route
from host.instance import HostInstance, HostAlreadyRunning
from host.native_journal import Image, Journal
from host.native_transaction import decide, identity
from live_native_chart_module import bridge, claim, closed, heartbeat, identity as host_identity
from live_native_durability import connect, durable, fsync_dir, install_fixture, observed, write_rows
from live_native_startup_fence import (
    exited, launch, stop, read_profile, refuse_cli, mark_host, mark_chart, reset_fixture_only, with_offline_lock,
)
from live_native_same_db_receipt import seed_other_workspace, read_other, actual_worker_pids
from talyx_sdk.errors import ContractError
from talyx_sdk.native_save_fence import (
    CHART_DATABASE, CHART_RECEIPT_TABLE, HOST_MARKER, CHART_LEDGER,
    admission_state, database_receipt,
)

JOURNAL="platform/native-save-live-fixture-journal.json"


def control(root):
    return root/"data/modules/chart/native-live-fixture-control"


def request(root,journal,op,prepared=None,confirm=False,fault=None):
    cfg=json.loads((control(root)/"config.json").read_bytes())
    key=uuid4().hex
    payload={"requestId":key,"token":cfg["token"],"op":op,
             "journal":base64.b64encode(journal.encode()).decode(),
             "prepared":prepared,"confirm":confirm,"fault":fault}
    durable(control(root)/"request.json",json.dumps(payload).encode())
    return key


async def reply(root,key):
    path=control(root)/f"reply-{key}.json"
    async with asyncio.timeout(12):
        while not path.exists():
            await asyncio.sleep(.03)
    return json.loads(path.read_bytes())


def worker_info(p):
    return {k:v.process.pid for k,v in p.host.supervisor.processes.items()}


async def host_case(root,pipe,template,fault,ordinary,orphan):
    data=root/"data"
    lock=HostInstance(data)
    lock.acquire({"port":0})
    try:
        async with running(root,official_root=root/"modules",wait=("market","chart")) as p:
            host=p.host
            ws=template.workspace
            cid,_,rev,*_=template.before.rows[0]
            saved=await host.workspaces.load(template.snapshot_id)
            assert orjson.dumps(saved) and read_profile(data,template)==template.before
            b,stamp=await bridge(p)
            owner=await claim(p,"native-window-owner",stamp,host_identity(p,stamp,ws,saved))
            assert owner and not owner[1]["writeAuthorized"]
            beats=asyncio.create_task(heartbeat(*owner))
            mod=await claim(p,"native-chart-module",stamp,
                host_identity(p,stamp,ws,saved,ownerGeneration=owner[1]["generation"],chartId=cid,chartRevision=rev))
            assert mod and mod[1]["streamReady"] and not mod[1]["writeAuthorized"]
            actual=host_identity(p,stamp,ws,saved)
            intent=replace(template,txn=uuid4().hex,boot=stamp["bootId"],pid=actual["pid"],digest=actual["digest"],
                           owner=owner[1]["generation"],module=mod[1]["generation"])
            j=Journal(intent,"prepared")
            process=p.process("chart")
            pids=actual_worker_pids(p)
            created=process_identities(pids)
            # Historical identity alone is not sufficient: actual current
            # connection, exact scope and live worker generation required.
            wrong=Journal(replace(intent,owner=uuid4().hex),"prepared")
            assert not (await reply(root,request(root,wrong,"prepare")))["ok"]
            wrong=Journal(replace(intent,pid=intent.pid+1),"prepared")
            assert not (await reply(root,request(root,wrong,"prepare")))["ok"]
            wrong=Journal(replace(intent,digest="0"*32),"prepared")
            assert not (await reply(root,request(root,wrong,"prepare")))["ok"]
            wrong=Journal(replace(intent,module=uuid4().hex),"prepared")
            assert not (await reply(root,request(root,wrong,"prepare")))["ok"]
            r=await reply(root,request(root,j,"prepare"))
            assert r["ok"] and r["pid"]==intent.pid and r["identity"]==identity(intent).intent_hash and not r["writeAuthorized"]
            # Explicit fixture confirmation is required and consumed on
            # failure; replaying the old preparation is also denied.
            assert not (await reply(root,request(root,j,"commit",r["prepareId"],False,"before-begin")))["ok"]
            assert not (await reply(root,request(root,j,"commit",r["prepareId"],True,"before-begin")))["ok"]
            r=await reply(root,request(root,j,"prepare"))
            assert r["ok"]
            # Cancel consumes the exact preparation; no durable state changes.
            assert (await reply(root,request(root,j,"cancel",r["prepareId"])))["ok"]
            assert not (await reply(root,request(root,j,"commit",r["prepareId"],True,"before-begin")))["ok"]
            r=await reply(root,request(root,j,"prepare"))
            assert r["ok"]
            if fault=="dual-success":
                await asyncio.sleep(5.1)
                assert not (await reply(root,request(root,j,"commit",r["prepareId"],True,"before-begin")))["ok"]
                r=await reply(root,request(root,j,"prepare"))
                assert r["ok"]
            assert read_profile(data,intent)==intent.before and admission_state(data)=="clear"

            if ordinary:
                # Genuine earlier ordinary operation revokes the original
                # module generation even after a successful prepare.
                edited=await p.call("chart.write_chart",{"operation":{"op":"edit","chartId":cid,"baseRevision":rev,
                    "changes":[{"kind":"drawing","tool":"hline",
                    "points":[{"time":"2026-12-31T02:00:00Z","price":141.0}]}]}},workspace=ws)
                layout=deepcopy(saved["workspace"])
                layout["panels"][0]["state"]["state"]["revisions"][cid]=edited["revision"]
                await p.call("platform.workspace.save",{"name":"Ordinary live fixture","workspace":layout,
                    "snapshotId":intent.snapshot_id,"expectedRevision":saved["revision"]},workspace=ws)
                await route(p,"chart","POST","/charts/save",ws,{"charts":[{"chartId":cid,"revision":edited["revision"]}]})
                newer=read_profile(data,intent)
                assert newer!=intent.before and newer!=intent.after
                denied=await reply(root,request(root,j,"commit",r["prepareId"],True,"before-begin"))
                assert not denied["ok"] and "owner" in denied["reason"].lower(),denied
                assert read_profile(data,intent)==newer and database_receipt(data/CHART_DATABASE) is None
                assert admission_state(data)=="clear"
                pipe.send(("ordinary",{"intent":intent,"newer":newer,"pids":list(pids),"created":created}))
            else:
                async with host.workspaces.lock:
                    # Real Host-side live owner/session/snapshot/module checks.
                    presentation=host.workspaces.native_window_owners[ws]
                    module_owner=host.workspaces.native_chart_module_owners[ws]
                    assert presentation.generation==intent.owner and presentation.session==stamp["session"]
                    assert module_owner.presentation is presentation and module_owner.chart_id==cid
                    assert not presentation.revoked.is_set() and not module_owner.revoked.is_set()
                    assert host.sessions.get(stamp["session"]) is not None
                    assert process.endpoint.pid==intent.pid and process.state=="ready"
                    assert host.boot_id==intent.boot and host.catalog.modules["chart"].digest==intent.digest
                    assert not host.workspaces.sessions and not host.workspaces.chart_window_streams.get(ws)
                    assert await host.workspaces.load(intent.snapshot_id)==orjson.loads(intent.before.snapshot)
                    mark_host(data,identity(intent))
                    durable(data/JOURNAL,j.encode())
                    mark_chart(data,identity(intent))
                    assert admission_state(data)=="pending"
                    publishing=fault.startswith("publish-")
                    dual=fault.startswith("host-") or fault.startswith("dual-") or publishing
                    if publishing:
                        worker_fault={"publish-host-after-onsaved":"publish-after-onsaved",
                                      "publish-bad-ack":"publish-success"}.get(fault,fault)
                    else:
                        worker_fault=("dual-terminal" if fault=="dual-terminal" else "dual-store") if dual else fault
                    key=request(root,j,"commit",r["prepareId"],True,worker_fault)
                    pipe.send(("armed",{"intent":intent,"worker":intent.pid,"host":os.getpid(),
                                         "pids":list(pids),"created":created,"requestId":key}))
                    # Hold the actual Host snapshot lock through the live
                    # worker boundary. Parent kills actual worker or Host.
                    old=process.process
                    if dual:
                        # Actual worker's synchronous event loop remains
                        # stopped between SQL commit and Host decision. Scope
                        # and exact current snapshot checked under the genuine
                        # Host Workspaces lock; no public native writer route.
                        async with asyncio.timeout(10):
                            while database_receipt(data/CHART_DATABASE)!=identity(intent):
                                assert old.returncode is None
                                await asyncio.sleep(.02)
                        assert read_profile(data,intent)==Image(intent.before.snapshot,intent.after.rows)
                        durable(data/JOURNAL,Journal(intent,"database").encode())
                        await host_boundary(root,intent,"host-before-replace",fault)
                        # Original Host snapshot write helper (not public save
                        # API); the fixture has already performed the exact raw
                        # CAS and workspace revision check under its real lock.
                        target=host.workspaces._snapshot_path(intent.snapshot_id)
                        assert target.read_bytes()==intent.before.snapshot
                        assert await host.workspaces.load(intent.snapshot_id)==orjson.loads(intent.before.snapshot)
                        record=orjson.loads(intent.after.snapshot)
                        assert orjson.dumps(record)==intent.after.snapshot
                        await host.workspaces._write_snapshot(record)
                        with target.open("rb") as stream:
                            os.fsync(stream.fileno())
                        fsync_dir(target.parent)
                        assert target.read_bytes()==intent.after.snapshot
                        await host_boundary(root,intent,"host-after-replace",fault)
                        durable(data/JOURNAL,Journal(intent,"snapshot").encode())
                        assert read_profile(data,intent)==intent.after
                        durable(data/JOURNAL,Journal(intent,"committed").encode())
                        await host_boundary(root,intent,"host-after-decision",fault)
                        durable(control(root)/"decision.json",json.dumps({"transaction":intent.txn,
                                 "identity":"0"*64 if fault in ("dual-bad-ack","publish-bad-ack") else identity(intent).intent_hash,"decision":"committed"}).encode())
                    if fault=="publish-success":
                        path=control(root)/"probe-ready.json"
                        async with asyncio.timeout(12):
                            while not path.exists():
                                assert old.returncode is None
                                await asyncio.sleep(.02)
                        probe=json.loads(path.read_bytes())
                        rev_after=intent.after.rows[0][2]
                        assert probe=={"transaction":intent.txn,"identity":identity(intent).intent_hash,
                                       "pid":intent.pid,"revision":rev_after}
                        actual=await p.call("chart.read_chart",{"view":"list"},workspace=ws)
                        assert actual["charts"][0]["revision"]==rev_after
                        for base in (rev,rev_after):
                            try:
                                await p.call("chart.write_chart",{"operation":{"op":"edit","chartId":cid,"baseRevision":base,
                                    "changes":[{"kind":"drawing","tool":"hline",
                                    "points":[{"time":"2026-12-31T02:00:00Z","price":149.0}]}]}},workspace=ws)
                            except ContractError as exc:
                                assert exc.code=="conflict",exc
                                if base==rev_after:
                                    assert "quarantined" in exc.message,exc
                            else:
                                raise AssertionError("Ordinary write escaped terminal fixture admission")
                        assert read_profile(data,intent)==intent.after
                        durable(control(root)/"probe-done.json",json.dumps(probe).encode())
                    async with asyncio.timeout(18):
                        while old.returncode is None:
                            if (control(root)/f"reply-{key}.json").exists():
                                raise AssertionError(json.loads((control(root)/f"reply-{key}.json").read_bytes()))
                            await asyncio.sleep(.03)
                # Supervisor attempts real replacement workers. All must fail
                # before module data migration/readiness under durable gate.
                async with asyncio.timeout(35):
                    while process.state!="failed":
                        await asyncio.sleep(.05)
                assert process.process.pid!=intent.pid and process.process.returncode==3
                logs="\n".join(process.output)
                if fault in ("dual-bad-ack","publish-bad-ack"):
                    assert old.returncode==88,"Worker did not fail closed after rejected ack"
                if fault in ("dual-success","publish-success"):
                    assert old.returncode==86
                status="chart-db-only" if orphan else "conflict" if dual and fault not in ("dual-bad-ack","publish-bad-ack") else "pending"
                assert f"Native save recovery required ({status}); Chart startup refused" in logs,logs
                if publishing:
                    # Actual previously authenticated Host module socket
                    # must have closed; no prior-generation operation/read
                    # reply can escape through a revoked native owner.
                    await closed(mod[0])
                    assert ws not in host.workspaces.native_chart_module_owners
                    assert presentation.revoked.is_set()
                replacements=actual_worker_pids(p)
                pipe.send(("quarantined",{"replacement":process.process.pid,"pids":list(replacements),
                                         "created":process_identities(replacements)}))
            beats.cancel()
            await asyncio.gather(beats,return_exceptions=True)
            await mod[0].close();await owner[0].close();await b.close()
    finally:
        lock.close()


async def host_boundary(root,intent,phase,fault):
    durable(control(root)/"host-checkpoint.json",json.dumps({"transaction":intent.txn,"phase":phase,"pid":os.getpid()}).encode())
    if phase==fault:
        await asyncio.sleep(15)
        os._exit(87)


def child_main(root,pipe,template,fault,ordinary=False,orphan=False):
    try:
        asyncio.run(host_case(root,pipe,template,fault,ordinary,orphan))
    except BaseException as exc:
        pipe.send(("error",repr(exc)))
        raise
    finally:
        pipe.close()


def receive(pipe,status,timeout=40):
    assert pipe.poll(timeout),f"Timed out awaiting {status}"
    result=pipe.recv()
    assert result[0]==status,result
    return result[1]


def start_case(root,template,fault,ordinary=False,orphan=False):
    ctx=multiprocessing.get_context("spawn")
    parent,child=ctx.Pipe()
    proc=ctx.Process(target=child_main,args=(root,child,template,fault,ordinary,orphan))
    proc.start();child.close()
    return proc,parent


def checkpoint(root,info,fault):
    host=fault.startswith("host-")
    path=control(root)/("host-checkpoint.json" if host else "checkpoint.json")
    deadline=time.monotonic()+12
    while time.monotonic()<deadline:
        if path.exists():
            value=json.loads(path.read_bytes())
            if value["phase"]==fault:
                assert value=={"transaction":info["intent"].txn,"phase":fault,"pid":info["host"] if host else info["worker"]}
                return
        time.sleep(.03)
    raise AssertionError(f"Actual worker did not reach {fault}")


def process_identities(pids):
    result={}
    for pid in pids:
        try:
            result[pid]=psutil.Process(pid).create_time()
        except psutil.NoSuchProcess:
            pass
    return result


def exact_alive(pid,created):
    if pid not in created:
        return False
    try:
        process=psutil.Process(pid)
        return process.create_time()==created[pid] and process.status()!=psutil.STATUS_ZOMBIE
    except psutil.NoSuchProcess:
        return False


def kill_exact(pid,created):
    assert exact_alive(pid,created),"Test process identity disappeared/reused"
    os.kill(pid,signal.SIGKILL)


def wait_exact_exit(pid,created,timeout=15):
    deadline=time.monotonic()+timeout
    while time.monotonic()<deadline:
        if not exact_alive(pid,created):
            return True
        time.sleep(.03)
    return not exact_alive(pid,created)


def cleanup_process(proc,pipe,known=None):
    if proc.is_alive():
        proc.kill()
        proc.join(10)
    for pid in known or {}:
        if not wait_exact_exit(pid,known,2):
            # Only exact PID + creation time captured from this real
            # temporary profile. Never kill a reused PID.
            if exact_alive(pid,known):
                kill_exact(pid,known)
            assert wait_exact_exit(pid,known)
    pipe.close()


def offline_compensation(root,intent):
    """Narrow offline recovery demonstration after actual live worker kill.

    Host snapshot is still before. Apply same-db receipt/row compensation
    under the real profile lock; no production recovery or release API.
    """
    data=root/"data"
    def reconcile():
        j=Journal.decode((data/JOURNAL).read_bytes())
        assert j==Journal(intent,"prepared")
        snapshot=data/"platform/snapshots"/(intent.snapshot_id+".json")
        assert snapshot.read_bytes()==intent.before.snapshot and admission_state(data)=="pending"
        with closing(connect(data/CHART_DATABASE)) as db:
            db.execute("BEGIN IMMEDIATE")
            current=observed(snapshot,db,intent.workspace)
            receipt=database_receipt(data/CHART_DATABASE)
            decision=decide(j,receipt,current)
            abort=identity(intent,"aborted")
            if decision=="compensate-database":
                write_rows(db,intent.workspace,intent.after.rows,intent.before.rows)
                assert db.execute(f"UPDATE {CHART_RECEIPT_TABLE} SET marker=? WHERE singleton=1 AND marker=?",
                                  (abort.encode(),identity(intent).encode())).rowcount==1
            elif decision=="abort-unapplied":
                db.execute(f"CREATE TABLE {CHART_RECEIPT_TABLE}(singleton INTEGER PRIMARY KEY CHECK(singleton=1),marker BLOB NOT NULL)")
                db.execute(f"INSERT INTO {CHART_RECEIPT_TABLE} VALUES(1,?)",(abort.encode(),))
            else:
                raise AssertionError(decision)
            db.execute("COMMIT")
        durable(data/JOURNAL,Journal(intent,"aborted").encode())
        assert read_profile(data,intent)==intent.before and database_receipt(data/CHART_DATABASE)==abort
        assert decide(Journal(intent,"aborted"),abort,intent.before)=="retain-abort"
    with_offline_lock(data,reconcile)
    # Same-db terminal identity disagrees with pending independent markers;
    # matching terminal identities still quarantine, as does orphan receipt.
    assert admission_state(data)=="conflict"
    refuse_cli(root,"conflict")
    with_offline_lock(data,lambda:(mark_host(data,identity(intent,"aborted")),mark_chart(data,identity(intent,"aborted"))))
    refuse_cli(root,"terminal")
    with_offline_lock(data,lambda:reset_fixture_only(data))
    refuse_cli(root,"chart-db-only")
    # Explicitly discard only this test-owned terminal receipt AFTER proof;
    # never implemented in or exposed by production startup.
    def release():
        assert read_profile(data,intent)==intent.before
        receipt=database_receipt(data/CHART_DATABASE)
        assert decide(Journal.decode((data/JOURNAL).read_bytes()),receipt,intent.before)=="retain-abort"
        with closing(connect(data/CHART_DATABASE)) as db:
            db.execute("BEGIN IMMEDIATE")
            db.execute(f"DROP TABLE {CHART_RECEIPT_TABLE}")
            db.execute("COMMIT")
    with_offline_lock(data,release)
    assert admission_state(data)=="clear"


def verify_reopen(root,original_modules,intent,expected=None,rust_client=False):
    data=root/"data"
    expected=expected or intent.before
    lock=HostInstance(data);lock.acquire({"port":0})
    async def run():
        async with running(root,official_root=original_modules,wait=("market","chart")) as p:
            saved=await p.host.workspaces.load(intent.snapshot_id)
            assert saved==orjson.loads(expected.snapshot)
            rows=await p.call("chart.read_chart",{"view":"list"},workspace=intent.workspace)
            assert rows["charts"][0]["revision"]==expected.rows[0][2]
            if rust_client:
                # Genuine normal original Host startup after exact offline
                # fixture-only terminal reconciliation/release. The native
                # Rust client uses actual Host origin/session/module and
                # dedicated external observer socket, never worker secret.
                assert expected==intent.after and admission_state(data)=="clear"
                env=dict(os.environ,TALYX_NATIVE_DISPOSABLE_HOST="yes",
                    TALYX_NATIVE_TEST_HOST=f"ws://127.0.0.1:{p.port}/ws/bridge",
                    TALYX_NATIVE_TEST_ORIGIN=f"http://127.0.0.1:{p.port}",
                    TALYX_NATIVE_TEST_SAVE_SNAPSHOT=intent.snapshot_id,
                    TALYX_NATIVE_TEST_SAVE_CHART=expected.rows[0][0],
                    TALYX_NATIVE_TEST_SAVE_REVISION=str(expected.rows[0][2]),
                    TALYX_NATIVE_TEST_SAVE_MODE="handoff")
                child=await asyncio.create_subprocess_exec("cargo","test","--locked","--offline","--manifest-path",
                    str(ROOT/"crates/talyx_native_shell/Cargo.toml"),"--test","native_shell","actual_native_save_lifecycle",
                    "--","--ignored","--nocapture",env=env)
                try:assert await asyncio.wait_for(child.wait(),90)==0
                finally:
                    if child.returncode is None:child.kill();await child.wait()
                assert read_profile(data,intent)==expected and admission_state(data)=="clear"
                print("Actual Rust lifecycle and fresh external Host observer verified after real dual-store terminal fixture release/reopen",flush=True)
            return process_identities(actual_worker_pids(p))
    try:
        created=asyncio.run(run())
        # A warmed Pine subprocess may outlive normal Host/worker shutdown.
        # Verify actual PID+creation time, explicitly terminate a known
        # fixture descendant if needed, and keep the profile lock until all
        # known participants are gone. No assumption of automatic reaping.
        for pid in created:
            if not wait_exact_exit(pid,created,3):
                if exact_alive(pid,created):
                    kill_exact(pid,created)
                    print("Terminated lingering known fixture descendant under profile lock",flush=True)
                assert wait_exact_exit(pid,created)
    finally:
        lock.close()


def verify_newer_ordinary(root,original_modules,intent):
    """After isolated terminal reconciliation/reopen, perform a new ordinary
    edit/save with the original worker; retired transaction cannot be replayed.
    """
    data=root/"data"
    lock=HostInstance(data);lock.acquire({"port":0})
    async def run():
        async with running(root,official_root=original_modules,wait=("market","chart")) as p:
            saved=await p.host.workspaces.load(intent.snapshot_id)
            cid,_,rev,*_=intent.after.rows[0]
            assert saved==orjson.loads(intent.after.snapshot)
            edit=await p.call("chart.write_chart",{"operation":{"op":"edit","chartId":cid,"baseRevision":rev,
                    "changes":[{"kind":"drawing","tool":"hline","points":[{"time":"2026-12-31T03:00:00Z","price":151.0}]}]}},
                    workspace=intent.workspace)
            assert edit["revision"]==rev+1
            layout=deepcopy(saved["workspace"])
            layout["panels"][0]["state"]["state"]["revisions"][cid]=edit["revision"]
            await p.call("platform.workspace.save",{"name":saved["name"],"summary":saved["summary"],"workspace":layout,
                         "snapshotId":intent.snapshot_id,"expectedRevision":saved["revision"]},workspace=intent.workspace)
            await route(p,"chart","POST","/charts/save",intent.workspace,{"charts":[{"chartId":cid,"revision":edit["revision"]}]})
            newer=read_profile(data,intent)
            assert newer!=intent.after and newer.rows[0][2]==newer.rows[0][4]==rev+1
            assert database_receipt(data/CHART_DATABASE) is None
            assert decide(Journal.decode((data/JOURNAL).read_bytes()),None,newer)=="conflict"
            return newer,process_identities(actual_worker_pids(p))
    try:
        newer,created=asyncio.run(run())
        for pid in created:
            if not wait_exact_exit(pid,created,3):
                if exact_alive(pid,created):
                    kill_exact(pid,created)
                assert wait_exact_exit(pid,created)
        assert read_profile(data,intent)==newer and admission_state(data)=="clear"
    finally:
        lock.close()


def offline_finalize_and_release(root,intent,expected_receipt):
    """Only a stopped disposable profile; prove explicit decision and
    exact same-DB receipt, then reconcile and release fixture-owned guards.
    No automatic production path or after-image-only authorship assumption.
    """
    data=root/"data"
    def finalize():
        j=Journal.decode((data/JOURNAL).read_bytes())
        assert j==Journal(intent,"committed")
        with closing(connect(data/CHART_DATABASE)) as db:
            db.execute("BEGIN IMMEDIATE")
            current=observed(data/"platform/snapshots"/(intent.snapshot_id+".json"),db,intent.workspace)
            receipt=database_receipt(data/CHART_DATABASE)
            assert receipt==expected_receipt and current==intent.after
            decision=decide(j,receipt,current)
            if decision=="finalize-commit":
                assert db.execute(f"UPDATE {CHART_RECEIPT_TABLE} SET marker=? WHERE singleton=1 AND marker=?",
                                  (identity(intent,"committed").encode(),receipt.encode())).rowcount==1
            else:
                assert decision=="retain-commit"
            db.execute("COMMIT")
        assert decide(j,database_receipt(data/CHART_DATABASE),read_profile(data,intent))=="retain-commit"
        mark_host(data,identity(intent,"committed"));mark_chart(data,identity(intent,"committed"))
    with_offline_lock(data,finalize)
    refuse_cli(root,"terminal")
    def release():
        assert decide(Journal.decode((data/JOURNAL).read_bytes()),database_receipt(data/CHART_DATABASE),
                      read_profile(data,intent))=="retain-commit"
        with closing(connect(data/CHART_DATABASE)) as db:
            db.execute("BEGIN IMMEDIATE")
            db.execute(f"DROP TABLE {CHART_RECEIPT_TABLE}")
            db.execute("COMMIT")
        reset_fixture_only(data)
    with_offline_lock(data,release)
    assert admission_state(data)=="clear"


def main():
    publication_only="--publication-only" in sys.argv
    if sys.platform!="linux":
        raise RuntimeError("Live SIGKILL experiment requires Linux")
    with tempfile.TemporaryDirectory(prefix="talyx-native-live-receipt-") as directory:
        root=Path(directory)
        original=prepare(root/"modules",("market",))
        (original/"chart").symlink_to(ROOT/"modules/chart",target_is_directory=True)
        seed,pipe,ready=launch(root,should_seed=True)
        template=ready["intent"]
        known=[x.pid for x in psutil.Process(ready["host"]).children(recursive=True)]
        stop(seed,pipe)
        assert all(exited(pid) for pid in known)
        other_ws,other_sid,other_image=seed_other_workspace(root)
        actual= root/"worker-fixture-modules"
        actual.mkdir()
        (actual/"market").symlink_to(original/"market",target_is_directory=True)
        shutil.copytree(ROOT/"modules/chart",actual/"chart")
        manifest=actual/"chart/talyx.module.json"
        definition=json.loads(manifest.read_bytes())
        definition["entries"]["backend"]="backend.fixture_receipt_entry"
        manifest.write_text(json.dumps(definition))
        shutil.copyfile(Path(__file__).with_name("live_native_worker_fixture_entry.py"),actual/"chart/backend/fixture_receipt_entry.py")

        def trial(name):
            sub=root/name
            sub.mkdir()
            shutil.copytree(root/"data",sub/"data")
            shutil.copytree(root/"user",sub/"user")
            (sub/"modules").symlink_to(actual,target_is_directory=True)
            data=sub/"data"
            with_offline_lock(data,lambda:install_fixture(data/"platform/snapshots"/(template.snapshot_id+".json"),
                              data/CHART_DATABASE,template))
            c=control(sub);c.mkdir()
            (c/"config.json").write_text(json.dumps({"dataRoot":str(data.resolve()),"token":uuid4().hex+uuid4().hex,
                                                    "fixture":"isolated-native-live-receipt-v1"}))
            assert read_profile(data,template)==template.before and read_other(sub,other_ws,other_sid)==other_image
            return sub

        for fault,host_kill,orphan in (() if publication_only else (("before-begin",False,False),("receipt-uncommitted",False,False),
                                      ("rows-uncommitted",False,False),("database-committed",False,False),
                                      ("rows-uncommitted",True,False),("database-committed",False,True))):
            sub=trial(("host-kill-" if host_kill else "orphan-worker-" if orphan else "worker-kill-")+fault)
            proc,pipe=start_case(sub,template,fault,orphan=orphan)
            info=None
            try:
                info=receive(pipe,"armed")
                assert info["host"]==proc.pid and info["worker"]!=proc.pid
                checkpoint(sub,info,fault)
                if orphan:
                    # Explicit non-cooperating fault injection only: discard
                    # fixture guard files while actual worker is stopped at
                    # its committed SQL checkpoint. The same-DB receipt ALONE
                    # must quarantine the independently restarted worker.
                    assert database_receipt(sub/"data"/CHART_DATABASE)==identity(info["intent"])
                    reset_fixture_only(sub/"data")
                    assert admission_state(sub/"data")=="chart-db-only"
                if host_kill:
                    os.kill(proc.pid,signal.SIGKILL)
                    proc.join(15);assert proc.exitcode==-signal.SIGKILL
                    # A live worker stopped synchronously at a transaction
                    # boundary may outlive the killed Host: prove actual
                    # participant death before offline storage inspection.
                    if not wait_exact_exit(info["worker"],info["created"],1):
                        kill_exact(info["worker"],info["created"])
                else:
                    kill_exact(info["worker"],info["created"])
                    quarantine=receive(pipe,"quarantined",45)
                    assert quarantine["replacement"]!=info["worker"]
                    proc.join(25);assert proc.exitcode==0
                    assert all(wait_exact_exit(pid,quarantine["created"]) for pid in quarantine["pids"])
                assert all(wait_exact_exit(pid,info["created"]) for pid in info["pids"])
                intent=info["intent"];data=sub/"data"
                current=read_profile(data,intent)
                receipt=database_receipt(data/CHART_DATABASE)
                if fault=="database-committed":
                    assert current==Image(intent.before.snapshot,intent.after.rows) and receipt==identity(intent)
                    assert decide(Journal(intent,"prepared"),receipt,current)=="compensate-database"
                else:
                    assert current==intent.before and receipt is None
                    assert decide(Journal(intent,"prepared"),receipt,current)=="abort-unapplied"
                assert read_other(sub,other_ws,other_sid)==other_image
                refuse_cli(sub,"chart-db-only" if orphan else "pending")
                if fault in ("receipt-uncommitted","database-committed") and not host_kill and not orphan:
                    offline_compensation(sub,intent)
                    verify_reopen(sub,original,intent)
                    assert read_profile(data,intent)==intent.before and read_other(sub,other_ws,other_sid)==other_image
                print("Actual live", "Host" if host_kill else "Chart worker", "SIGKILL at",fault,
                      "verified exact scoped rows/receipt and restart quarantine", "orphan" if orphan else "paired",flush=True)
            finally:
                cleanup_process(proc,pipe,info["created"] if info else None)

        # Genuine live two-store checkpoint, with real Host replacement
        # and worker receipt finalization. The fixture never resumes a worker
        # with stale caches or allows live native editing.
        for fault in (() if publication_only else ("host-before-replace","host-after-replace","host-after-decision","dual-terminal","dual-bad-ack","dual-success")):
            sub=trial(fault)
            proc,pipe=start_case(sub,template,fault)
            info=None
            try:
                info=receive(pipe,"armed")
                intent=info["intent"];data=sub/"data"
                if fault.startswith("host-"):
                    checkpoint(sub,info,fault)
                    assert proc.pid==info["host"]
                    os.kill(proc.pid,signal.SIGKILL)
                    proc.join(15);assert proc.exitcode==-signal.SIGKILL
                    if not wait_exact_exit(info["worker"],info["created"],1):
                        kill_exact(info["worker"],info["created"])
                else:
                    if fault=="dual-terminal":
                        checkpoint(sub,info,fault)
                        kill_exact(info["worker"],info["created"])
                    quarantine=receive(pipe,"quarantined",45)
                    assert quarantine["replacement"]!=info["worker"]
                    proc.join(25);assert proc.exitcode==0
                    assert all(wait_exact_exit(pid,quarantine["created"]) for pid in quarantine["pids"])
                assert all(wait_exact_exit(pid,info["created"]) for pid in info["pids"])
                current=read_profile(data,intent)
                receipt=database_receipt(data/CHART_DATABASE)
                j=Journal.decode((data/JOURNAL).read_bytes())
                if fault=="host-before-replace":
                    assert j.phase=="database" and current==Image(intent.before.snapshot,intent.after.rows)
                    assert receipt==identity(intent) and decide(j,receipt,current)=="compensate-database"
                    refuse_cli(sub,"pending")
                elif fault=="host-after-replace":
                    assert j.phase=="database" and current==intent.after and receipt==identity(intent)
                    # Ambiguous snapshot authorship: no automatic compensation
                    # merely because matching after bytes are observed.
                    refuse_cli(sub,"pending")
                elif fault in ("host-after-decision","dual-bad-ack"):
                    assert j.phase=="committed" and current==intent.after and receipt==identity(intent)
                    assert decide(j,receipt,current)=="finalize-commit"
                    refuse_cli(sub,"pending")
                else:
                    assert j.phase=="committed" and current==intent.after and receipt==identity(intent,"committed")
                    assert decide(j,receipt,current)=="retain-commit"
                    refuse_cli(sub,"conflict")
                    with_offline_lock(data,lambda:(mark_host(data,receipt),mark_chart(data,receipt)))
                    refuse_cli(sub,"terminal")
                if fault in ("host-after-decision","dual-success","dual-bad-ack"):
                    offline_finalize_and_release(sub,intent,receipt)
                    verify_reopen(sub,original,intent,expected=intent.after)
                    assert read_profile(data,intent)==intent.after
                assert read_other(sub,other_ws,other_sid)==other_image
                print("Actual live dual-store",fault,"snapshot/receipt/journal and startup quarantine verified",flush=True)
            finally:
                cleanup_process(proc,pipe,info["created"] if info else None)

        # Faults after the exact durable two-store decision, before and
        # after real cache/backend save event and fresh deterministic ChartFlow.
        # Old owner must never receive a newer generation. No production release.
        for fault in ("publish-before-cache","publish-before-onsaved","publish-after-onsaved",
                      "publish-host-after-onsaved","publish-after-stream","publish-bad-ack","publish-success"):
            sub=trial(fault)
            proc,pipe=start_case(sub,template,fault)
            info=None
            try:
                info=receive(pipe,"armed")
                intent=info["intent"];data=sub/"data"
                if fault=="publish-host-after-onsaved":
                    checkpoint(sub,info,"publish-after-onsaved")
                    os.kill(proc.pid,signal.SIGKILL)
                    proc.join(15);assert proc.exitcode==-signal.SIGKILL
                    if not wait_exact_exit(info["worker"],info["created"],1):
                        kill_exact(info["worker"],info["created"])
                else:
                    if fault not in ("publish-bad-ack","publish-success"):
                        checkpoint(sub,info,fault)
                        kill_exact(info["worker"],info["created"])
                    quarantine=receive(pipe,"quarantined",45)
                    assert quarantine["replacement"]!=info["worker"]
                    proc.join(25);assert proc.exitcode==0
                    assert all(wait_exact_exit(pid,quarantine["created"]) for pid in quarantine["pids"])
                assert all(wait_exact_exit(pid,info["created"]) for pid in info["pids"])
                receipt=database_receipt(data/CHART_DATABASE)
                j=Journal.decode((data/JOURNAL).read_bytes())
                assert j==Journal(intent,"committed") and read_profile(data,intent)==intent.after
                events=control(sub)/"onsaved.json"
                frames=control(sub)/"publication.json"
                committed=fault!="publish-bad-ack"
                has_saved=fault in ("publish-after-onsaved","publish-host-after-onsaved","publish-after-stream","publish-success")
                has_frame=fault in ("publish-after-stream","publish-success")
                assert events.exists()==has_saved and frames.exists()==has_frame
                row=intent.after.rows[0]
                if has_saved:
                    assert json.loads(events.read_bytes())=={"transaction":intent.txn,"identity":identity(intent).intent_hash,
                             "pid":intent.pid,"event":{"type":"chart","chartId":row[0],"revision":row[2],"saved":True}}
                if has_frame:
                    frame=json.loads(frames.read_bytes())
                    assert frame["transaction"]==intent.txn and frame["identity"]==identity(intent).intent_hash
                    assert frame["pid"]==intent.pid and frame["oldOwnerGeneration"]==intent.owner
                    assert frame["oldModuleGeneration"]==intent.module and frame["chartId"]==row[0]
                    assert frame["revision"]==frame["feedRevision"]==row[2] and frame["bars"]>0
                    assert frame["drawings"]==json.loads(row[3])["drawings"]
                    assert frame["documentHash"]==hashlib.sha256(orjson.dumps(orjson.loads(row[3]),option=orjson.OPT_SORT_KEYS)).hexdigest()
                    assert frame["oldOwnerReleased"] and not frame["writeAuthorized"]
                    print("Fresh real ChartFlow",row[0],"revision",row[2],"bars",frame["bars"],flush=True)
                assert receipt==identity(intent,"committed" if committed else "pending")
                assert decide(j,receipt,intent.after)==("retain-commit" if committed else "finalize-commit")
                refuse_cli(sub,"conflict" if committed else "pending")
                if fault in ("publish-host-after-onsaved","publish-success","publish-bad-ack"):
                    offline_finalize_and_release(sub,intent,receipt)
                    verify_reopen(sub,original,intent,expected=intent.after,
                                  rust_client=fault=="publish-success" and "--rust-client" in sys.argv)
                    assert read_profile(data,intent)==intent.after
                if fault=="publish-success":
                    verify_newer_ordinary(sub,original,intent)
                assert read_other(sub,other_ws,other_sid)==other_image
                print("Actual live publication",fault,"onSaved",has_saved,"new flow",has_frame,
                      "verified exact committed state and quarantine",flush=True)
            finally:
                cleanup_process(proc,pipe,info["created"] if info else None)

        if publication_only:
            print("Publication-only fixture cases passed",flush=True)
            return

        sub=trial("ordinary-wins")
        proc,pipe=start_case(sub,template,"before-begin",True)
        info=None
        try:
            info=receive(pipe,"ordinary")
            proc.join(25);assert proc.exitcode==0
            assert read_profile(sub/"data",info["intent"])==info["newer"]
            assert database_receipt(sub/"data"/CHART_DATABASE) is None and admission_state(sub/"data")=="clear"
            assert read_other(sub,other_ws,other_sid)==other_image
            assert all(wait_exact_exit(pid,info["created"]) for pid in info["pids"])
        finally:
            cleanup_process(proc,pipe,info["created"] if info else None)
        print("Verified 5 actual live worker SIGKILL trials (including orphan same-DB restart) + actual Host SIGKILL with worker death barrier, "
              "two offline compensated real worker checkpoints/reopens, owner/module/PID/digest mismatch, explicit confirmation/replay refusal, "
              "6 actual live dual-store cases, 7 cache/onSaved/real-flow cases, 6 offline fixture terminal reconciliations/reopens, ordinary newer edit wins, unrelated raw rows and snapshot retained; no shipped native writer.",flush=True)


if __name__=="__main__":
    main()
