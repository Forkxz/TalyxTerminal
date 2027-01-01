"""Original Python decision/codec oracle versus actual standalone Rust binary.

This is protocol differential coverage only, not Host/process-kill proof.
The separate live recovery/release suites execute the Rust-selected action
under the original real lock and verify actual DB/snapshot state and restart.
"""
from __future__ import annotations

from dataclasses import replace
import hashlib
import itertools
import json
import os
from pathlib import Path
import subprocess
from types import SimpleNamespace

import orjson

from host.native_dirty_recovery import classify
from talyx_sdk.native_save_fence import FenceMarker,InvalidFence
from native_recovery_rust_adapter import (
    request, canonical, rust_binary, rust_decide, classify_fixture, BINARY, BINARY_SHA, ENGINE)

class IntentOracle:
    """Only for pure phase-matrix comparison; no claimed actual Host data."""
    def __init__(self, marker):
        self.expected=marker
        self.before_snapshot=b'old snapshot'
        self.after_snapshot=b'new snapshot'
        self.before_rows=(("old",),)
        self.after_rows=(("new",),)
        self.edit={"prior":"exact"}
    def validate(self):
        assert self.expected.phase=="pending"
        assert self.before_snapshot!=self.after_snapshot and self.before_rows!=self.after_rows
    def marker(self,phase="pending"):
        return replace(self.expected,phase=phase)

def direct(path, value=None, raw=None, must_refuse=False):
    raw=canonical(value) if raw is None else raw
    result=subprocess.run([str(path)],input=raw,capture_output=True,timeout=4,check=False)
    if must_refuse:
        assert result.returncode!=0 and not result.stdout,(result.returncode,result.stdout,result.stderr)
        return
    assert result.returncode==0,(result.returncode,result.stderr)
    result=orjson.loads(result.stdout)
    assert set(result)=={"version","requestSha256","decision"} and result["version"]==1
    assert result["requestSha256"]==hashlib.sha256(raw).hexdigest()
    return result["decision"]

def main():
    assert os.environ.get(ENGINE)=="rust"
    binary,digest=rust_binary();path=Path(os.environ[BINARY])
    assert hashlib.sha256(binary).hexdigest()==digest
    marker=FenceMarker("1"*32,"工作区\n\\🚀\u2028","2"*32,"3"*64,"boot",42,
                       "worker","4"*32,"5"*32,"pending")
    original=marker.encode()
    assert FenceMarker.decode(original)==marker
    i=IntentOracle(marker)
    j=SimpleNamespace(intent=i,phase="prepared")
    base=(j,marker,None,None,i.before_snapshot,i.before_rows,i.edit,None,None)
    good=request(*base)
    # Actual Rust decoding of original Unicode/canonical marker. Sealed exact
    # binary adapter also executes the real subprocess without fallback.
    assert direct(path,good)==classify(*base)==rust_decide(good,log=False)=="abort-unapplied"
    markers=(None,marker,replace(marker,phase="committed"),replace(marker,phase="aborted"))
    decisions=(None,{"transaction":marker.transaction,"intentHash":marker.intent_hash,"decision":"commit"},
               {"transaction":marker.transaction,"intentHash":marker.intent_hash,"decision":"abort"})
    phases=("prepared","database","snapshot","committed","abort-requested","aborted")
    plan={"transaction":marker.transaction,"intentHash":marker.intent_hash,
          "sourcePhase":"prepared","kind":"abort-unapplied"}
    counts={}
    for phase,h,l,r,s,rows,d in itertools.product(phases,markers,markers,markers,
            (i.before_snapshot,i.after_snapshot),(i.before_rows,i.after_rows),decisions):
        j=SimpleNamespace(intent=i,phase=phase)
        e=(j,h,l,r,s,rows,i.edit,d,None)
        expected=classify(*e)
        actual=direct(path,request(*e))
        assert actual==expected,(phase,h,l,r,s,rows,d,expected,actual)
        counts[expected]=counts.get(expected,0)+1
    # Every marker phase/presence combination for the exact durable interrupted
    # no-effect abort plan, and malformed/nonexact plan.
    j=SimpleNamespace(intent=i,phase="abort-requested")
    for h,l,r,p in itertools.product(markers,markers,markers,(plan,plan|{"foreign":True})):
        e=(j,h,l,r,i.before_snapshot,i.before_rows,i.edit,None,p)
        expected=classify(*e);actual=direct(path,request(*e));assert expected==actual
        counts[expected]=counts.get(expected,0)+1
    # Same raw images but foreign PID/owner/transaction/hash cannot confer
    # authority. Conflicting exact images or changed prior edit are denied.
    for phase in phases:
        j=SimpleNamespace(intent=i,phase=phase)
        for foreign in (replace(marker,pid=43),replace(marker,owner="6"*32),
                        replace(marker,transaction="7"*32),replace(marker,intent_hash="8"*64),
                        replace(marker,boot="another"),replace(marker,module="9"*32)):
            e=(j,marker,marker,foreign,i.before_snapshot,i.before_rows,i.edit,None,None)
            assert classify(*e)==direct(path,request(*e))=="conflict"
            counts["conflict"]+=1
        for s,rows,edit,d in ((b"other",i.before_rows,i.edit,None),
            (i.before_snapshot,(("other",),),i.edit,None),
            (i.before_snapshot,i.before_rows,{"prior":"other"},None),
            (i.before_snapshot,i.before_rows,i.edit,decisions[1]|{"transaction":"0"*32}),
            (i.before_snapshot,i.before_rows,i.edit,decisions[2]|{"decision":"unknown"})):
            e=(j,marker,marker,marker,s,rows,edit,d,None)
            assert classify(*e)==direct(path,request(*e))=="conflict"
            counts["conflict"]+=1
    # Python re-encoding permits only original canonical exact marker bytes.
    # Malformed marker, checksum, fields and noncanonical request all refuse.
    envelope=orjson.loads(original)
    malformed=[original+b" ",original.replace(b'"pid":42',b'"pid":true'),
               original.replace(b'"version":1',b'"version":2'),
               original.replace(b'"pid":42',b'"pid":0'),
               original.replace(b'"pid":42',b'"pid":42,"pid":42'),
               original.replace(b'"checksum":',b'"extra":0,"checksum":'),
               canonical(envelope|{"checksum":"0"*64})]
    for raw in malformed:
        try:FenceMarker.decode(raw)
        except (InvalidFence,ValueError):pass
        else:raise AssertionError("Oracle accepted malformed marker")
        direct(path,good|{"host":raw.decode()},must_refuse=True)
    for bad in (b"",canonical(good)+b" ",canonical(good)[:-1]+b',"version":1}',
                canonical(good|{"version":2}),canonical(good|{"unsafe":True}),
                canonical({k:v for k,v in good.items() if k!="ledger"}),b" "*(64*1024+1)):
        direct(path,raw=bad,must_refuse=True)
    # Actual sealed adapter refuses exact-binary mismatch / bad protocol /
    # unsupported explicit engine instead of calling Python oracle.
    saved=os.environ[BINARY_SHA]
    try:
        os.environ[BINARY_SHA]="0"*64
        try:classify_fixture(*base)
        except ValueError:pass
        else:raise AssertionError("Wrong binary digest accepted")
    finally:os.environ[BINARY_SHA]=saved
    try:rust_decide(good|{"host":(original+b" ").decode()},log=False)
    except ValueError:pass
    else:raise AssertionError("Malformed marker accepted by adapter")
    try:
        os.environ[ENGINE]="unknown"
        try:classify_fixture(*base)
        except ValueError:pass
        else:raise AssertionError("Unknown engine fell back")
    finally:os.environ[ENGINE]="rust"
    print("PASS original Python/Rust recovery phase matrix",sum(counts.values()),json.dumps(counts,sort_keys=True),flush=True)
    print("PASS original Unicode marker codec, malformed/noncanonical protocol refusal, exact sealed Rust subprocess, binary mismatch/no fallback",flush=True)

if __name__=="__main__":main()
