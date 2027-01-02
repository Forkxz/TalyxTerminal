"""Original ProjectService lookup/stat/scan/read exact parity on one synthetic root."""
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
from modules.developer.backend.projects import service as projects_module
from modules.developer.backend.projects.service import ProjectService

PATH="TALYX_DEVELOPER_STORAGE_NATIVE"; HASH="TALYX_DEVELOPER_STORAGE_NATIVE_SHA256"; GATE="TALYX_DEVELOPER_STORAGE_DISPOSABLE"
def mode(library=None):
    if library:
        os.environ[PATH]=str(library);os.environ[HASH]=hashlib.sha256(library.read_bytes()).hexdigest();os.environ[GATE]="yes"
    else:
        for key in (PATH,HASH,GATE):os.environ.pop(key,None)
    native_storage.cache_clear()
    assert bool(native_storage())==bool(library)
    if library:assert native_storage().abi_version()==7

def refusal(func,code):
    try:func()
    except ContractError as error:
        assert error.code==code,(error.code,code)
        return (error.code,error.message)
    raise AssertionError(f"Expected {code}")

def fixture(root,folder,external,library=None):
    mode(library)
    svc=ProjectService(root)
    pid=svc.open(str(folder))["projectId"]
    outcomes=[]
    names=("", "sub", "sub/Alpha.py", "sub\\Alpha.py", "literal%20.py", "Ä.py", "absent.py", "inside-link", "missing-link")
    for name in names:
        path=svc.path(pid,name)
        assert path.is_relative_to(folder)
        outcomes.append((str(path),svc.stat(pid,name)))
    children=svc.children(pid)
    assert children[0]["kind"]=="directory" and children[0]["path"]=="sub"
    child_names=[x["path"] for x in children]
    assert child_names[1:]==sorted(child_names[1:], key=str.casefold)
    linked=next(x for x in children if x["path"]=="outside-link")
    assert linked=={"path":"outside-link","kind":"unavailable","exists":True,"version":None,"size":0,"uri":(folder/"outside-link").as_uri()}
    outcomes.extend([children,svc.children(pid,"sub")])
    exact=svc.read(pid,"sub/Alpha.py")
    assert exact["content"]=="line 新\r\n" and exact["version"]==hashlib.sha256((folder/"sub/Alpha.py").read_bytes()).hexdigest()
    assert svc.read(pid,"inside-link")["content"]==exact["content"]
    literal=svc.locate((folder/"literal%20.py").as_uri(),pid)
    assert literal["path"]=="literal%20.py" and svc.read(pid,literal["path"])["content"]=="literal percent"
    history=svc.file_history(pid,"sub/Alpha.py")["revisions"]
    assert len(history)==1
    assert svc.history.read(pid,"sub/Alpha.py",history[0]["revisionId"],keep_bom=True)["content"].encode("utf8")== (folder/"sub/Alpha.py").read_bytes()
    outcomes.extend([exact,svc.read(pid,"literal%20.py")])
    # Every denied path/size/directory/missing case must refuse before source
    # content primitive invocation; external fixture sentinel never read here.
    with patch.object(projects_module,"read_bytes_shared",side_effect=AssertionError("Denied path reached raw read")):
        for name in ("../outside.txt", "sub/../../outside.txt","..\\outside.txt","/absolute","c:drive","bad\x00name"):
            outcomes.append(refusal(lambda n=name:svc.read(pid,n),"invalid_input"))
        for name in ("outside-link","outside-dir-link"):
            outcomes.append(refusal(lambda n=name:svc.read(pid,n),"permission_denied"))
        for name in ("sub","absent.py","missing-link"):
            outcomes.append(refusal(lambda n=name:svc.read(pid,n),"source_unavailable"))
        outcomes.append(refusal(lambda:svc.read(pid,"large.py"),"resource_too_large"))
    for name in ("binary.py","invalid_utf8.py"):
        outcomes.append(refusal(lambda n=name:svc.read(pid,n),"binary_resource"))
    outcomes.append(refusal(lambda:svc.children(pid,"sub/Alpha.py"),"source_unavailable"))
    # A selected synthetic reference grants only this exact file, and reading
    # it must not create history or expose any adjacent file.
    ref=svc._reference(external); refid=ref["projectId"]
    assert svc.read(refid,external.name)["content"]=="outside sentinel"
    assert not svc.history._directory(refid).exists()
    with patch.object(projects_module,"read_bytes_shared",side_effect=AssertionError("Adjacent reference reached read")):
        outcomes.append(refusal(lambda:svc.read(refid,"sibling.txt"),"permission_denied"))
    return svc,pid,outcomes

if __name__=="__main__":
    with tempfile.TemporaryDirectory(prefix="talyx-developer-path-read-") as temp:
        root=Path(temp); folder=root/"fixture"; folder.mkdir()
        sub=folder/"sub";sub.mkdir()
        (sub/"Alpha.py").write_bytes(b"\xef\xbb\xbf"+"line 新\r\n".encode())
        (sub/"z.py").write_text("z")
        (folder/"literal%20.py").write_text("literal percent")
        (folder/"Ä.py").write_text("unicode")
        (folder/"binary.py").write_bytes(b"nul\x00text")
        (folder/"invalid_utf8.py").write_bytes(b"\xff")
        with (folder/"large.py").open("wb") as f:f.truncate(16*1024*1024+1)
        other=root/"outside";other.mkdir();external=other/"outside.txt";external.write_text("outside sentinel")
        (other/"sibling.txt").write_text("sibling sentinel")
        (folder/"inside-link").symlink_to(sub/"Alpha.py")
        (folder/"missing-link").symlink_to(folder/"missing-target.py")
        (folder/"outside-link").symlink_to(external)
        (folder/"outside-dir-link").symlink_to(other,target_is_directory=True)
        library=Path(sys.argv[1]).resolve()
        old,old_id,old_outcomes=fixture(root/"original-index",folder,external)
        new,new_id,new_outcomes=fixture(root/"native-index",folder,external,library)
        assert old_outcomes==new_outcomes,(old_outcomes,new_outcomes)
        moved=root/"moved";folder.rename(moved);folder.mkdir()
        (folder/"replacement.txt").write_text("replacement")
        mode()
        replaced_old=refusal(lambda:old.read(old_id,"replacement.txt"),"source_replaced")
        mode(library)
        replaced_new=refusal(lambda:new.read(new_id,"replacement.txt"),"source_replaced")
        assert replaced_old==replaced_new
        assert external.read_text()=="outside sentinel" and (other/"sibling.txt").read_text()=="sibling sentinel"
        assert (moved/"sub/Alpha.py").read_bytes()==b"\xef\xbb\xbf"+"line 新\r\n".encode()
        print(json.dumps({"actualOriginalNativeExact":True,"comparedOutcomes":len(new_outcomes),
                          "exactStatIdentityAndVersion":True,"lexicalUnavailableLinkRow":True,
                          "deniedBeforeRawRead":True,"sameBOMCRLFHistory":True,
                          "readOnlyReferenceNoHistory":True,"replacedRootRefused":True}))
    mode()
