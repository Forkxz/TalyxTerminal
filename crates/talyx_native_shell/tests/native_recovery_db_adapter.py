"""Actual Rust SQLite saved-only recovery executor for exact stopped disposable profile."""
from contextlib import closing
import hashlib
import os
import select
import sqlite3
import stat
import subprocess

import orjson

from host.native_dirty_save import read_rows, read_edit
from talyx_sdk.native_save_fence import CHART_DATABASE, CHART_LEDGER, _chart_marker, database_receipt
from native_recovery_rust_adapter import canonical, sealed_run, sealed_executable, verified_binary
from native_recovery_persist_adapter import private_root, check_persistence_fixture

DB_ENGINE="TALYX_NATIVE_RECOVERY_DB"
DB_BINARY="TALYX_NATIVE_DB_BINARY"
DB_SHA="TALYX_NATIVE_DB_BINARY_SHA256"

def check_db_fixture(root,lock):
    mode=os.environ.get(DB_ENGINE)
    if mode is None:return False
    if mode!="rust" or not check_persistence_fixture(root,lock):
        raise ValueError("Explicit Rust decision, persistence and database recovery required")
    verified_binary(DB_BINARY,DB_SHA)
    return True

def private_chart_fd(root):
    root=private_root(root)
    if (root/"modules").is_symlink():raise ValueError("Chart directory parent differs")
    fd=os.open(root/"modules/chart",os.O_RDONLY|os.O_DIRECTORY|os.O_NOFOLLOW|os.O_CLOEXEC)
    if os.fstat(fd).st_uid!=os.getuid():
        os.close(fd);raise ValueError("Not an owned chart directory")
    return fd

def edit_raw(root,i):
    path=root/CHART_DATABASE
    x=path.lstat()
    if not stat.S_ISREG(x.st_mode) or x.st_uid!=os.getuid() or x.st_nlink!=1:
        raise ValueError("Wrong chart database identity")
    with closing(sqlite3.connect(path.as_uri()+"?mode=ro",uri=True)) as db:
        db.execute("PRAGMA query_only=ON")
        db.execute("PRAGMA trusted_schema=OFF")
        rows=db.execute("SELECT operation,workspace,receipt FROM native_editor_fixture_receipts WHERE workspace=? LIMIT 2",(i.scope["workspace"],)).fetchall()
    if len(rows)!=1 or rows[0][:2]!=(i.edit["operation"],i.scope["workspace"]) or not isinstance(rows[0][2],str) or orjson.loads(rows[0][2])!=i.edit:
        raise ValueError("Exact raw edit receipt differs")
    return rows[0][2]

def request(fd,lock_fd,i,action,raw_edit,hold=None,archive=None,ledger=None):
    i.validate()
    phase="committed" if action in ("finalize-commit","retire-commit","unlink-ledger-commit","sync-ledger-commit") else "aborted"
    if action not in ("abort-unapplied","compensate-old","finalize-commit","retire-commit","retire-abort","unlink-ledger-commit","unlink-ledger-abort","sync-ledger-commit","sync-ledger-abort"):
        raise ValueError("Unsupported Rust database recovery action")
    out={"version":1,"directoryFd":fd,"lockFd":lock_fd,"action":action,
        "pendingMarker":i.marker().encode().decode(),"terminalMarker":i.marker(phase).encode().decode(),
        "beforeRows":i.before_rows,"afterRows":i.after_rows,"expectedEditRaw":raw_edit,"hold":hold}
    if action.startswith(("retire-","unlink-ledger-","sync-ledger-")):
        if not isinstance(archive,bytes) or not 0<len(archive)<=128*1024*1024:
            raise ValueError("Exact bounded terminal release archive required")
        out["archiveSha256"]=hashlib.sha256(archive).hexdigest()
    elif archive is not None:raise ValueError("Archive authority only for retirement")
    if action.startswith("unlink-ledger-"):
        if not isinstance(ledger,dict):raise ValueError("Exact ledger inode image required")
        out["ledgerImage"]=ledger
    elif ledger is not None:raise ValueError("Ledger image only for unlink")
    return out

def fault_run(binary,raw,fd,lock_fd,fault):
    phase,notify=fault
    with sealed_executable(binary) as exe:
        proc=subprocess.Popen([f"/proc/self/fd/{exe}"],stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.PIPE,
            pass_fds=(exe,fd,lock_fd),cwd="/tmp",env={"LANG":"C.UTF-8"})
        try:
            proc.stdin.write(raw);proc.stdin.close();proc.stdin=None
            if not select.select([proc.stdout],[],[],10)[0]:
                raise ValueError("Rust database fault checkpoint timed out")
            line=proc.stdout.readline()
            if line!=f"FIXTURE_RUST_DB_HOLD {phase}\n".encode():
                raise ValueError(f"Rust database did not reach exact checkpoint: {line!r}")
            notify(proc.pid)
            out,err=proc.communicate(timeout=5)
            return subprocess.CompletedProcess(proc.args,proc.returncode,out,err)
        finally:
            if proc.poll() is None:proc.kill();proc.wait()

def recover_db_fixture(root,lock,i,action,rows,prior,final,fault=None):
    if not check_db_fixture(root,lock):raise ValueError("Rust database recovery not selected")
    if rows!=(i.before_rows if action=="abort-unapplied" else i.after_rows) or prior!=(None if action=="abort-unapplied" else i.marker()) or final!=i.marker("committed" if action=="finalize-commit" else "aborted"):
        raise ValueError("Exact original database recovery evidence differs")
    binary,digest=verified_binary(DB_BINARY,DB_SHA)
    raw_edit=edit_raw(root,i);fd=private_chart_fd(root)
    try:
        raw=canonical(request(fd,lock._lock_fd,i,action,raw_edit,None if fault is None else fault[0]))
        if not 0<len(raw)<=32*1024*1024:raise ValueError("Bounded database request exceeded")
        result=sealed_run(binary,raw,extra_fds=(fd,lock._lock_fd),timeout=12) if fault is None else fault_run(binary,raw,fd,lock._lock_fd,fault)
        if result.returncode or not 0<len(result.stdout)<=1024:
            raise ValueError("Rust database recovery refused or unacknowledged; no fallback")
        out=orjson.loads(result.stdout)
        post=i.after_rows if action=="finalize-commit" else i.before_rows
        expected={"version":1,"requestSha256":hashlib.sha256(raw).hexdigest(),"action":action,
            "postRowsSha256":hashlib.sha256(canonical(post)).hexdigest(),"receiptSha256":hashlib.sha256(final.encode()).hexdigest()}
        if (not isinstance(out,dict) or set(out)!=set(expected)|{"sqliteVersion"}
            or any(out[k]!=v for k,v in expected.items()) or not isinstance(out["sqliteVersion"],str)
            or read_rows(root,i.scope["workspace"])!=post or read_edit(root,i.scope["workspace"])!=i.edit
            or edit_raw(root,i)!=raw_edit or database_receipt(root/CHART_DATABASE)!=final):
            raise ValueError("Rust database acknowledgement/readback differs; no retry")
        print("FIXTURE_RUST_DB_RECOVERY",canonical(dict(out,binarySha256=digest)).decode(),flush=True)
    finally:os.close(fd)


def retire_db_fixture(root,lock,i,rows,final,archive,fault=None):
    """Actual fixed same-DB terminal receipt retirement, separately authorized
    and archive-validated by the original release controller."""
    if not check_db_fixture(root,lock):raise ValueError("Rust DB retirement not selected")
    phase=final.phase
    if phase not in ("committed","aborted") or final!=i.marker(phase) or rows!=(i.after_rows if phase=="committed" else i.before_rows):
        raise ValueError("Exact terminal retirement evidence differs")
    action="retire-commit" if phase=="committed" else "retire-abort"
    history=root/"platform/release-fixture-history.json"
    if history.is_symlink() or history.read_bytes()!=archive or database_receipt(root/CHART_DATABASE)!=final:
        raise ValueError("Exact durable archive or terminal receipt differs")
    binary,digest=verified_binary(DB_BINARY,DB_SHA)
    raw_edit=edit_raw(root,i);fd=private_chart_fd(root)
    try:
        raw=canonical(request(fd,lock._lock_fd,i,action,raw_edit,None if fault is None else fault[0],archive))
        if not 0<len(raw)<=32*1024*1024:raise ValueError("Bounded retirement request exceeded")
        result=sealed_run(binary,raw,extra_fds=(fd,lock._lock_fd),timeout=12) if fault is None else fault_run(binary,raw,fd,lock._lock_fd,fault)
        if result.returncode or not 0<len(result.stdout)<=1024:
            raise ValueError("Rust DB retirement refused or unacknowledged; no fallback")
        out=orjson.loads(result.stdout)
        expected={"version":1,"requestSha256":hashlib.sha256(raw).hexdigest(),"action":action,
            "postRowsSha256":hashlib.sha256(canonical(rows)).hexdigest(),"receiptSha256":None,
            "archiveSha256":hashlib.sha256(archive).hexdigest()}
        if (not isinstance(out,dict) or set(out)!=set(expected)|{"sqliteVersion"}
            or any(out[k]!=v for k,v in expected.items()) or not isinstance(out["sqliteVersion"],str)
            or read_rows(root,i.scope["workspace"])!=rows or read_edit(root,i.scope["workspace"])!=i.edit
            or edit_raw(root,i)!=raw_edit or database_receipt(root/CHART_DATABASE) is not None
            or history.read_bytes()!=archive):
            raise ValueError("Rust DB retirement acknowledgement/readback differs; no retry")
        print("FIXTURE_RUST_DB_RETIRE",canonical(dict(out,binarySha256=digest)).decode(),flush=True)
    finally:os.close(fd)


def ledger_image(root):
    path=root/CHART_LEDGER
    fd=os.open(path,os.O_RDONLY|os.O_NOFOLLOW|os.O_NONBLOCK|os.O_CLOEXEC)
    with os.fdopen(fd,"rb") as f:
        st=os.fstat(f.fileno());at=path.lstat()
        if not stat.S_ISREG(st.st_mode) or st.st_uid!=os.getuid() or st.st_nlink!=1 or not 0<st.st_size<=1024*1024 or (at.st_dev,at.st_ino)!=(st.st_dev,st.st_ino):
            raise ValueError("Exact original ledger inode required")
        raw=f.read(st.st_size+1);at=path.lstat()
        if len(raw)!=st.st_size or (at.st_dev,at.st_ino)!=(st.st_dev,st.st_ino):
            raise ValueError("Original ledger image changed")
        return {"dev":st.st_dev,"inode":st.st_ino,"length":len(raw),"sha256":hashlib.sha256(raw).hexdigest()}

def retire_ledger_fixture(root,lock,i,rows,final,archive,present,fault=None):
    if not check_db_fixture(root,lock):raise ValueError("Rust ledger release not selected")
    phase=final.phase
    if phase not in ("committed","aborted") or final!=i.marker(phase) or rows!=(i.after_rows if phase=="committed" else i.before_rows):
        raise ValueError("Exact terminal ledger retirement evidence differs")
    action=("unlink-ledger-" if present else "sync-ledger-")+("commit" if phase=="committed" else "abort")
    history=root/"platform/release-fixture-history.json"
    path=root/CHART_LEDGER
    if history.is_symlink() or history.read_bytes()!=archive or database_receipt(root/CHART_DATABASE) is not None or _chart_marker(path)!=(final if present else None):
        raise ValueError("Exact original archived ledger prefix differs")
    if any(os.path.lexists(str(path)+suffix) for suffix in ("-wal","-shm","-journal")):
        raise ValueError("Original ledger sidecars present")
    image=ledger_image(root) if present else None
    binary,digest=verified_binary(DB_BINARY,DB_SHA)
    raw_edit=edit_raw(root,i);fd=private_chart_fd(root)
    try:
        raw=canonical(request(fd,lock._lock_fd,i,action,raw_edit,None if fault is None else fault[0],archive,image))
        if not 0<len(raw)<=32*1024*1024:raise ValueError("Bounded ledger retirement request exceeded")
        result=sealed_run(binary,raw,extra_fds=(fd,lock._lock_fd),timeout=12) if fault is None else fault_run(binary,raw,fd,lock._lock_fd,fault)
        if result.returncode or not 0<len(result.stdout)<=1024:
            raise ValueError("Rust ledger retirement refused or unacknowledged; no fallback")
        out=orjson.loads(result.stdout)
        expected={"version":1,"requestSha256":hashlib.sha256(raw).hexdigest(),"action":action,
            "postRowsSha256":hashlib.sha256(canonical(rows)).hexdigest(),"receiptSha256":None,
            "archiveSha256":hashlib.sha256(archive).hexdigest(),"ledgerAbsent":True}
        if present:expected["retiredLedger"]=image
        if (not isinstance(out,dict) or set(out)!=set(expected)|{"sqliteVersion"}
            or any(out[k]!=v for k,v in expected.items()) or not isinstance(out["sqliteVersion"],str)
            or read_rows(root,i.scope["workspace"])!=rows or read_edit(root,i.scope["workspace"])!=i.edit
            or edit_raw(root,i)!=raw_edit or database_receipt(root/CHART_DATABASE) is not None
            or history.read_bytes()!=archive or _chart_marker(path) is not None
            or any(os.path.lexists(str(path)+suffix) for suffix in ("","-wal","-shm","-journal"))):
            raise ValueError("Rust ledger retirement acknowledgement/readback differs; no retry")
        print("FIXTURE_RUST_LEDGER_RETIRE",canonical(dict(out,binarySha256=digest)).decode(),flush=True)
    finally:os.close(fd)
