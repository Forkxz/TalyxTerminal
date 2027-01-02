"""Quant local native program bundle manifest and corruption gates."""
import json
from pathlib import Path
import shutil
import subprocess
import sys

import pytest

from modules.quant.native import rank_bundle, rank_core

@pytest.fixture
def genuine(tmp_path):
    parent=Path(rank_core.__file__).parent/"_rank_bundle"
    if not parent.is_dir():
        pytest.skip("build Quant program bundle first")
    dest=tmp_path/"_rank_bundle";shutil.copytree(parent,dest)
    return dest

def test_valid_bundle_and_selected_module(genuine):
    path,m=rank_bundle.verify_bundle(genuine,rank_core.ABI_VERSION,rank_core.source_hash())
    assert path.name == rank_bundle.MODULE+rank_bundle.runtime_identity()["extensionSuffix"]
    assert m["sha256"]==rank_bundle.file_sha256(path)
    assert rank_core.provenance()["mode"]=="bundle"
    assert rank_core.provenance()["sha256"]==m["sha256"]

@pytest.mark.parametrize("field,value",[
    ("format","other"),("abi",999),("sourceSha256","a"*64),
    ("sha256","a"*64),("binary","../outside.so"),("runtime",{}),("capabilities",[]),
])
def test_rejected_mutated_manifest(genuine,field,value):
    p=genuine/"manifest.json";m=json.loads(p.read_text());m[field]=value;p.write_text(json.dumps(m))
    with pytest.raises(RuntimeError):
        rank_bundle.verify_bundle(genuine,rank_core.ABI_VERSION,rank_core.source_hash())

def test_rejected_binary_corruption(genuine):
    p,m=rank_bundle.verify_bundle(genuine,rank_core.ABI_VERSION,rank_core.source_hash())
    with p.open("ab") as f:f.write(b"corrupt")
    with pytest.raises(RuntimeError,match="digest"):
        rank_bundle.verify_bundle(genuine,rank_core.ABI_VERSION,rank_core.source_hash())

def test_selected_corrupt_bundle_fails_closed(genuine,tmp_path):
    # Isolated copy of only the real original program loader, not an installed
    # runtime or user package. Even if the loose original extension is present,
    # an explicitly selected malformed bundle may not silently fall back.
    pkg=tmp_path/"isolated_rank";pkg.mkdir()
    (pkg/"__init__.py").write_text("")
    origin=Path(rank_core.__file__).parent
    for name in ("rank_core.py","rank_bundle.py"):shutil.copyfile(origin/name,pkg/name)
    loose=origin/"_talyx_quant_rank.so"
    if loose.is_file():shutil.copyfile(loose,pkg/loose.name)
    shutil.copytree(genuine,pkg/"_rank_bundle")
    manifest=pkg/"_rank_bundle"/"manifest.json"
    data=json.loads(manifest.read_text());data["abi"]=999;manifest.write_text(json.dumps(data))
    run=subprocess.run([sys.executable,"-I","-c","import sys;sys.path.insert(0, sys.argv[1]);from isolated_rank.rank_core import load;load()",str(tmp_path)],capture_output=True,text=True)
    assert run.returncode!=0 and "incompatible ABI" in run.stderr
