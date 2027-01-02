"""Exact original/native URI/project/reference admission from one synthetic root."""
from __future__ import annotations
import hashlib
import json
import os
import sys
import tempfile
from pathlib import Path
from unittest.mock import patch

from talyx_sdk import ContractError
from modules.developer.backend.native_storage import native_storage
from modules.developer.backend.projects.service import ProjectService
from modules.developer.backend.projects import service as implementation

PATH="TALYX_DEVELOPER_STORAGE_NATIVE";HASH="TALYX_DEVELOPER_STORAGE_NATIVE_SHA256";GATE="TALYX_DEVELOPER_STORAGE_DISPOSABLE"
def mode(lib=None):
    if lib:os.environ[PATH]=str(lib);os.environ[HASH]=hashlib.sha256(lib.read_bytes()).hexdigest();os.environ[GATE]="yes"
    else:
        for key in (PATH,HASH,GATE):os.environ.pop(key,None)
    native_storage.cache_clear()
    assert bool(native_storage())==bool(lib)

def denied(fn,code):
    try:fn()
    except ContractError as e:
        assert e.code==code,(e.code,code);return (e.code,e.message)
    raise AssertionError(code)

def fixture(root,folder,external,previous,lib=None):
    mode(lib)
    svc=ProjectService(root)
    sub=folder/"nested"
    child=svc.open(str(sub),name="Nested")
    parent=svc.open(str(folder),name="Parent")
    child_id=child["projectId"];parent_id=parent["projectId"]
    target=sub/"literal%20.py"
    outcomes=[]
    deepest=svc.locate(target.as_uri())
    assert deepest["project"]["projectId"]==child_id and deepest["path"]=="literal%20.py"
    explicit=svc.locate(target.as_uri(),parent_id)
    assert explicit["project"]["projectId"]==parent_id and explicit["path"]=="nested/literal%20.py"
    for value in (deepest,explicit):
        outcomes.append((value["project"]["name"],value["path"],value["uri"]))
    # URI is decoded once; localhost equivalent to local file.
    local=svc.locate(target.as_uri().replace("file:///","file://localhost/",1))
    assert local==deepest
    assert deepest["uri"]==target.as_uri() and "%2520" in deepest["uri"]
    # Restored saved tabs/checkpoints can carry prior registered root alias;
    # only explicit project ID is allowed to use this original remap.
    svc.projects[child_id]["previousRoot"]=str(previous)
    svc._persist()
    stale=(previous/"literal%20.py").as_uri()
    remapped=svc.locate(stale,child_id)
    assert remapped["path"]=="literal%20.py" and remapped["uri"]==target.as_uri()
    outcomes.append((remapped["path"],remapped["uri"]))
    outcomes.append(denied(lambda:svc.locate(stale),"source_unavailable"))
    for uri in ("https://example.invalid/file","file://remote.invalid/path"):
        outcomes.append(denied(lambda u=uri:svc.locate(u),"invalid_input"))
    outcomes.append(denied(lambda:svc.locate(external.as_uri()),"source_unavailable"))
    reference=svc.locate(external.as_uri(),register=True,reference=True)
    refid=reference["project"]["projectId"]
    assert reference["project"]["readOnly"] and refid.startswith("reference-")
    assert len(svc.list())==2 and refid not in svc.projects
    assert svc.locate(external.as_uri())==reference
    # Original selected path can never read sibling file. Explicit locate
    # without register cannot expand this reference context.
    outcomes.append(denied(lambda:svc.locate((external.parent/"sibling.txt").as_uri(),refid),"source_unavailable"))
    with patch.object(implementation,"read_bytes_shared",side_effect=AssertionError("Sibling raw data read")):
        outcomes.append(denied(lambda:svc.read(refid,"sibling.txt"),"permission_denied"))
    expected=svc.read(refid,external.name)
    assert expected["content"]=="reference sentinel"
    assert not svc.history._directory(refid).exists()
    reopened=ProjectService(root)
    assert refid not in reopened.references
    restored=reopened.locate(external.as_uri(),refid)
    assert restored==reference
    outcomes.extend([(refid,reference["path"],reference["uri"],reference["project"]["contextId"]),
                     (restored["project"]["projectId"],expected["content"])])
    return refid,outcomes

if __name__=="__main__":
    with tempfile.TemporaryDirectory(prefix="talyx-developer-locate-") as temp:
        root=Path(temp); folder=root/"selected";folder.mkdir();nested=folder/"nested";nested.mkdir()
        (nested/"literal%20.py").write_text("percent source")
        previous=root/"prior-root"
        outside=root/"reference-parent";outside.mkdir()
        external=outside/"reference.txt";external.write_text("reference sentinel")
        (outside/"sibling.txt").write_text("sibling sentinel")
        lib=Path(sys.argv[1]).resolve()
        old_id,old=fixture(root/"old-index",folder,external,previous)
        new_id,new=fixture(root/"native-index",folder,external,previous,lib)
        assert old_id==new_id and old==new,(old,new)
        displaced=root/"displaced-reference";outside.rename(displaced);outside.mkdir()
        external.write_text("replacement sentinel")
        mode()
        rejected_old=denied(lambda:ProjectService(root/"old-index").locate(external.as_uri(),old_id),"source_replaced")
        mode(lib)
        rejected_new=denied(lambda:ProjectService(root/"native-index").locate(external.as_uri(),new_id),"source_replaced")
        assert rejected_old==rejected_new and external.read_text()=="replacement sentinel"
        assert (displaced/"reference.txt").read_text()=="reference sentinel"
        print(json.dumps({"actualOriginalNativeExact":True,"comparedOutcomes":len(new)+1,
                          "deepestAndExplicitProject":True,"priorRootExplicitOnly":True,"literalPercentAndLocalhost":True,
                          "readOnlyReferenceSameIdAndRestart":True,"referenceSiblingAndReplacedRefused":True}))
    mode()
