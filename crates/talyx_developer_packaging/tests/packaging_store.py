"""Exact original/native archive bytes and stage cleanup on disposable files."""
from __future__ import annotations
import asyncio
import hashlib
import json
import os
import random
import sys
import tempfile
import zipfile
from pathlib import Path
from unittest.mock import patch

from talyx_sdk import ContractError
from modules.developer.backend import packaging,templates
from modules.developer.backend.native_packaging import native_packaging

PATH="TALYX_DEVELOPER_PACKAGING_NATIVE"
HASH="TALYX_DEVELOPER_PACKAGING_NATIVE_SHA256"
GATE="TALYX_DEVELOPER_PACKAGING_DISPOSABLE"

def mode(lib=None):
    if lib:
        os.environ[PATH]=str(lib);os.environ[HASH]=hashlib.sha256(lib.read_bytes()).hexdigest();os.environ[GATE]="yes"
    else:
        for key in (PATH,HASH,GATE):os.environ.pop(key,None)
    native_packaging.cache_clear()

def fixture(root):
    root.mkdir()
    for relative,content in [("a.py",b"fixture\r\n"),("ß.txt","中文😀".encode()),("dist/ui.js",b"asset"),("dist/old.zip",b"exclude"),
                             ("dist/referenced.zip",b"include"),("build/hidden",b"exclude"),(".git/hidden",b"exclude"),("__pycache__/x.pyc",b"exclude"),
                             ("x.tmp",b"exclude"),("data.bin",random.Random(117).randbytes(160000))]:
        path=root/relative;path.parent.mkdir(parents=True,exist_ok=True);path.write_bytes(content)
    outside=root.parent/"outside";outside.mkdir();(outside/"sentinel").write_text("never include",encoding="utf8")
    if os.name!="nt":
        (root/"outside-dir").symlink_to(outside,target_is_directory=True)
        (root/"outside-file").symlink_to(outside/"sentinel")
    return outside

def archive(root,output,lib=None):
    mode(lib);assert bool(native_packaging())==bool(lib)
    warnings=[]
    result=packaging._write_archive(root,"fixture",output,warnings,{os.path.normcase(str((root/"dist").resolve()))},
                                    {os.path.normcase(str((root/"dist/referenced.zip").resolve()))})
    raw=output.read_bytes()
    assert result==(5,len(raw),hashlib.sha256(raw).hexdigest()),result
    with zipfile.ZipFile(output) as zf:
        assert zf.namelist()==["fixture/a.py","fixture/data.bin","fixture/ß.txt","fixture/dist/referenced.zip","fixture/dist/ui.js"],zf.namelist()
        assert zf.testzip() is None
        assert zf.read("fixture/data.bin")== (root/"data.bin").read_bytes()
    assert len(raw)>65536
    if os.name!="nt":assert len(warnings)==2 and all("symlink" in w for w in warnings)
    old_write=zipfile.ZipFile.write
    seen=0
    def fail(zf,path,name):
        nonlocal seen;seen+=1
        if seen==3:raise OSError("disposable archive write failure")
        return old_write(zf,path,name)
    with patch.object(zipfile.ZipFile,"write",fail):
        try:packaging._write_archive(root,"fixture",output,[],{os.path.normcase(str((root/"dist").resolve()))},set())
        except OSError as e:assert str(e)=="disposable archive write failure"
        else:raise AssertionError("Injected archive failure was swallowed")
    assert output.read_bytes()==raw and not list(output.parent.glob(".pkg-*"))
    return result,raw,warnings

async def template_stage(root,lib=None):
    mode(lib)
    async def generate(directory):
        # Deterministic fixture only; no executing generated code in this test.
        target=directory/"public"/"contract.json";target.parent.mkdir()
        target.write_text('{"fixture":true}\n',encoding="utf8")
    rendered=templates.backend_module_files("fixture_module","Fixture")
    rendered["nested/中文.txt"]="one\r\n二😀\n"
    _,directory=await templates.create_module(root,"Fixture","fixture_module",rendered_files=rendered,generate_contract_fn=generate)
    files={p.relative_to(directory).as_posix():p.read_bytes() for p in directory.rglob("*") if p.is_file()}
    assert files["nested/中文.txt"]=="one\r\n二😀\n".encode()
    assert files["public/contract.json"]==b'{"fixture":true}\n'
    assert not list(root.glob(".new-*"))
    invalid={**rendered,"../must-not-write":"no"}
    try:await templates.create_module(root,"Invalid","invalid_module",rendered_files=invalid,generate_contract_fn=generate)
    except ContractError as e:assert e.code=="invalid_module"
    else:raise AssertionError("Invalid relative path accepted")
    assert not (root/"must-not-write").exists() and not (root/"invalid_module").exists()
    original_write=Path.write_text
    def fail(target,*args,**kwargs):
        if target.name=="entry.py":raise OSError("disposable template write failure")
        return original_write(target,*args,**kwargs)
    with patch.object(Path,"write_text",fail):
        try:await templates.create_module(root,"Write failure","fail_write",rendered_files=rendered,generate_contract_fn=generate)
        except OSError as e:assert str(e)=="disposable template write failure"
        else:raise AssertionError("Injected template failure was swallowed")
    assert not (root/"fail_write").exists() and not list(root.glob(".new-*"))
    async def failed_contract(directory):
        raise ContractError("invalid_module","disposable contract failure")
    try:await templates.create_module(root,"Contract failure","fail_contract",rendered_files=rendered,generate_contract_fn=failed_contract)
    except ContractError:pass
    else:raise AssertionError("Injected contract failure was swallowed")
    assert not (root/"fail_contract").exists() and not list(root.glob(".new-*"))
    return files

async def main(root,lib):
    source=root/"fixture";outside=fixture(source)
    output=root/"output"/"same.zip"
    original=archive(source,output)
    native=archive(source,output,lib)
    assert original==native
    old_stage=await template_stage(root/"old")
    new_stage=await template_stage(root/"native",lib)
    assert old_stage==new_stage
    sentinel=outside/"sentinel";assert sentinel.read_text()=="never include"
    mode(lib);os.environ[HASH]="0"*64;native_packaging.cache_clear()
    try:packaging._write_archive(source,"fixture",root/"bad"/"bad.zip",[])
    except RuntimeError:pass
    else:raise AssertionError("Wrong artifact accepted")
    assert not (root/"bad").exists()
    mode(lib);os.environ.pop(GATE);native_packaging.cache_clear()
    try:await templates.create_module(root/"bad-stage","Bad","bad")
    except RuntimeError:pass
    else:raise AssertionError("Missing fixture gate accepted")
    assert not (root/"bad-stage").exists()
    mode()
    print(json.dumps({"archiveBytesDigestWarningsAndOrderExact":True,"archiveMembers":original[0][0],"multiChunkDigestExact":True,
                      "existingArchivePreservedOnWriteFailure":True,"temporaryCleanupExact":True,
                      "templateFileBytesExact":True,"templateFiles":len(old_stage),"invalidPathRefused":True,
                      "templateWriteAndContractFailureRollbackExact":True,"wrongArtifactAndFixtureGateRefusedBeforeWrite":True,
                      "externalSymlinkSentinelUntouched":True}))

if __name__=="__main__":
    with tempfile.TemporaryDirectory(prefix="talyx-developer-packaging-") as tmp:
        asyncio.run(main(Path(tmp),Path(sys.argv[1]).resolve()))
