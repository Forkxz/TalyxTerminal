"""Genuine original Host/Developer authorized tree and document reads on disposable files."""
from __future__ import annotations
import asyncio
import hashlib
import json
import os
import sys
import tempfile
from pathlib import Path

from talyx_sdk import ContractError
from tests.platform.harness import REPO,running

PATH="TALYX_DEVELOPER_STORAGE_NATIVE";HASH="TALYX_DEVELOPER_STORAGE_NATIVE_SHA256";GATE="TALYX_DEVELOPER_STORAGE_DISPOSABLE"
def mode(lib=None):
    if lib:os.environ[PATH]=str(lib);os.environ[HASH]=hashlib.sha256(lib.read_bytes()).hexdigest();os.environ[GATE]="yes"
    else:
        for key in (PATH,HASH,GATE):os.environ.pop(key,None)

async def run_mode(root,library=None):
    root.mkdir();mode(library)
    folder=root/"project";folder.mkdir()
    sub=folder/"Sub";sub.mkdir()
    source=sub/"a.py";source.write_bytes(b"\xef\xbb\xbf"+"新\r\n".encode("utf8"))
    literal=folder/"literal%20.py";literal.write_text("percent source")
    binary=folder/"binary.py";binary.write_bytes(b"\xff")
    large=folder/"large.py"
    with large.open("wb") as stream:stream.truncate(16*1024*1024+1)
    outside=root/"outside";outside.mkdir()
    sentinel=outside/"secret-fixture.txt";sentinel.write_text("outside sentinel")
    (folder/"outside-dir-link").symlink_to(outside,target_is_directory=True)
    (folder/"outside-file-link").symlink_to(sentinel)
    (folder/"in-link.py").symlink_to(source)
    calls=0
    async with running(root,official_root=REPO/"modules",only={"developer"},wait=("developer",)) as host:
        ws=await host.workspace("Disposable project path read")
        async def call(action,payload):
            nonlocal calls
            calls+=1
            return await host.call("developer."+action,payload,workspace=ws)
        project=await call("projects.open",{"directory":str(folder)})
        pid=project["projectId"]
        assert any("Native Developer storage loaded ABI 4" in line for line in host.process("developer").output)==bool(library)
        all_rows=[];cursor=None
        while True:
            request={"projectId":pid,"path":"","limit":2}
            if cursor:request["cursor"]=cursor
            reply=await call("projects.read_tree",request)
            all_rows.extend(reply["entries"])
            cursor=reply["nextCursor"]
            if not cursor:break
        assert [x["path"] for x in all_rows]==["Sub","binary.py","in-link.py","large.py","literal%20.py","outside-dir-link","outside-file-link"]
        for name in ("outside-dir-link","outside-file-link"):
            entry=next(x for x in all_rows if x["path"]==name)
            assert entry=={"path":name,"uri":(folder/name).as_uri(),"kind":"unavailable","size":0}
        assert next(x for x in all_rows if x["path"]=="in-link.py")["uri"]==source.as_uri()
        nested=await call("projects.read_tree",{"projectId":pid,"path":"Sub"})
        assert nested["entries"]==[{"path":"Sub/a.py","uri":source.as_uri(),"kind":"file","size":len(source.read_bytes())}]
        async def refuse(action,params,expected):
            try:await call(action,params)
            except ContractError as error:
                assert error.code==expected,(error.code,expected,error.message)
                return (error.code,error.message)
            raise AssertionError(f"Expected {expected}")
        errors=[]
        for path,code in (("../outside","invalid_input"),("outside-dir-link","permission_denied")):
            errors.append(await refuse("projects.read_tree",{"projectId":pid,"path":path},code))
        def src(path):return {"kind":"file","uri":path.as_uri(),"projectId":pid}
        for path,code in ((binary,"binary_resource"),(large,"resource_too_large"),(folder/"outside-file-link","source_unavailable")):
            errors.append(await refuse("documents.read_source",{"source":src(path),"full":True},code))
        opened=await call("documents.open",{"source":src(source)})
        read=await call("documents.read",{"documentId":opened["documentId"],"full":True})
        assert read["content"]=="新\r\n" and read["sourceVersion"]==hashlib.sha256(source.read_bytes()).hexdigest()
        percent=await call("documents.read_source",{"source":src(literal),"full":True})
        assert percent["content"]=="percent source"
        assert len((await call("projects.list",{}))["projects"])==1
        moved=root/"moved";folder.rename(moved);folder.mkdir()
        (folder/"replacement.txt").write_text("replacement sentinel")
        errors.append(await refuse("projects.read_tree",{"projectId":pid,"path":""},"source_replaced"))
        assert (moved/"Sub/a.py").read_bytes()==b"\xef\xbb\xbf"+"新\r\n".encode("utf8")
        assert sentinel.read_text()=="outside sentinel"
        return {"calls":calls,"rows":[(item["path"],item["kind"],None if item["kind"]=="directory" else item["size"]) for item in all_rows],
                "errors":errors,"source":(read["content"],read["sourceVersion"]),"percent":percent["content"]}
async def main(root,lib):
    original=await run_mode(root/"original"); native=await run_mode(root/"native",lib)
    assert original==native,(original,native)
    print(json.dumps({"actualOriginalNativeExact":True,"eachWorker":native,
                      "nativeLoaderVerified":True,"outsideSentinelPreserved":True,"onlySelectedProjectRegistered":True}))
if __name__=="__main__":
    with tempfile.TemporaryDirectory(prefix="talyx-developer-real-path-") as temp:
        asyncio.run(main(Path(temp),Path(sys.argv[1]).resolve()))
