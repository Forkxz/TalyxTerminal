"""Pure Python/original Rust domain differential; generated synthetic input only."""
import copy
import hashlib
import itertools
import random
import sys
from pathlib import Path

from talyx_sdk import ContractError
from modules.developer.backend.documents.native_domain import NativeDocuments,native_domain
from modules.developer.backend.documents.service import DocumentService,_replace_lines_python,SNAPSHOT_KEYS


def result(call):
    try:return ("ok",call())
    except ContractError as e:return ("contract",e.code)
    except UnicodeError:return ("unicode",None)


def main(path):
    assert native_domain() is None, "Run oracle with original default path"
    pinned=hashlib.sha256(path.read_bytes()).hexdigest()
    try:
        NativeDocuments(path,"0"*64)
        raise AssertionError("Invalid artifact was accepted")
    except RuntimeError:pass
    native=NativeDocuments(path,pinned)
    rng=random.Random(1234)
    endings=["\n","\r","\r\n","\v","\f","\x1c","\x1d","\x1e","\x85","\u2028","\u2029",""]
    chunks=["","a","😀","ß","中","\0"]
    line_cases=0
    for i in range(2500):
        content="".join(rng.choice(chunks)+rng.choice(endings) for _ in range(rng.randrange(6)))
        records=[{"startLine":rng.randrange(1,8),"endLine":rng.randrange(1,8),"text":"".join(rng.choice(chunks+endings) for _ in range(rng.randrange(4)))} for _ in range(rng.randrange(4))]
        ref=result(lambda:_replace_lines_python(content,records))
        cand=result(lambda:native.replace_lines(content,records))
        assert ref==cand,(content,records,ref,cand)
        line_cases+=1
    def py_decode(raw):
        text=raw.decode("utf-8-sig")
        if "\0" in text:raise UnicodeError()
        return text
    raws=[b"",b"\xef\xbb\xbf",b"\xef\xbb\xbf"*2,b"\0","😀\r\n".encode(),b"\xff",b"\xed\xa0\x80"]
    raws.extend(bytes(rng.randrange(256) for _ in range(rng.randrange(14))) for _ in range(500))
    for raw in raws:assert result(lambda:py_decode(raw))==result(lambda:native.decode_source(raw)),raw
    record={key:None for key in SNAPSHOT_KEYS}
    record.update(documentId="doc:fixture",uri="file:///fixture/a.py",name="a.py",source={"kind":"file","uri":"file:///fixture/a.py"},context={"z":2**100,"a":[1]},language="python",error=None,readOnly=False,version=17,baseVersion="v",stat=[1,2,3,4],opaque={"unknown":[True,None]})
    transitions=0
    for content,base,loaded_text,state,exists,base_version,loaded_version in itertools.product(["x","😀",""],["x","😀",""],["x","😀",""],["present","deleted"],[True,False],["v",None,7,2**100,-(2**100)],["v",None,7,2**100,-(2**100)]):
        rec={**record,"content":content,"baseContent":base,"externalState":state,"baseVersion":base_version,"conflict":True}
        loaded={"content":loaded_text,"version":loaded_version,"exists":exists,"stat":[7,8,9,10]}
        expected=copy.deepcopy(rec);changed=DocumentService.reloaded(expected,loaded)
        receipt=native.reloaded(rec,loaded);actual={**rec,**receipt["patch"]}
        assert changed==receipt["changed"] and expected==actual,(rec,loaded,expected,actual)
        expected_snapshot=DocumentService.snapshot(rec)
        actual_snapshot=native.snapshot({k:rec[k] for k in (*SNAPSHOT_KEYS,"baseVersion")})
        assert expected_snapshot==actual_snapshot and list(actual_snapshot["context"])==list(expected_snapshot["context"])
        assert native.edit_patch(rec,loaded_text)==(None if loaded_text==content else {"content":loaded_text,"version":18})
        for status in ["saved","conflict","error"]:
            receipt={"status":status,"version":loaded_version}
            expected={"baseContent":loaded_text,"baseVersion":loaded_version,"conflict":False,"externalState":"present","stat":None} if status=="saved" else {"conflict":status=="conflict"}
            assert native.saved_patch(loaded_text,receipt,None)==expected
        transitions+=1
    print({"lineEdits":line_cases,"sourceDecodes":len(raws),"reloadSnapshotEditAndSavePatch":transitions,"wrongArtifactRefused":True,"allExact":True})

if __name__=="__main__":main(Path(sys.argv[1]).resolve())
