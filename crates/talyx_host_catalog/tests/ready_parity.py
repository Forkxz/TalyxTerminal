"""Native activation declaration agreement, exact independent original SDK oracle."""
from __future__ import annotations
import itertools
import json
from pathlib import Path
import os
import hashlib
from collections import Counter
from unittest.mock import patch

from host.native_catalog import NativeCatalog, NativeCatalogUnavailable
from talyx_sdk.contract import check_ready

def main():
    binary=Path(os.environ["TALYX_HOST_CATALOG_TEST_BINARY"])
    native=NativeCatalog(binary,hashlib.sha256(binary.read_bytes()).hexdigest(),persistent=os.environ.get("TALYX_HOST_CATALOG_TEST_PERSISTENT")=="1")
    native.start()
    try:
        calls=Counter();real=native.request
        def observe(op,payload):
            assert op=="check-ready" and set(payload)=={"declared","served"}
            for facts in payload.values():
                assert set(facts)=={"actions","streams","changes","deleteWorkspace","migration"}
                assert all(type(facts[k]) is bool for k in ("changes","deleteWorkspace","migration"))
                assert all(isinstance(v,str) for k in ("actions","streams") for v in facts[k])
            assert "sentinel" not in json.dumps(payload)
            calls[op]+=1
            return real(op,payload)
        native.request=observe
        valid=0;invalid=0
        root=Path(__file__).resolve().parents[3]
        for p in sorted((root/"modules").glob("*/public/contract.json")):
            contract=json.loads(p.read_text())
            ready={k:list(contract.get(k,{})) for k in ("actions","streams")}
            ready.update({k:bool(contract.get(k,False)) for k in ("changes","deleteWorkspace","migration")})
            ready["routes"]={"secret":"sentinel"}
            assert native.check_ready(contract,ready)==check_ready(contract,ready)==[]
            for k in ("actions","streams"):
                broken={**ready,k:[*ready[k],"中.extra","β.extra"]}
                assert native.check_ready(contract,broken)==check_ready(contract,broken)
                invalid+=1
            valid+=1
        official=valid
        sets=[[],["z"],["a","β"],["中","a","a"]]
        for da,sa,ds,ss,flags in itertools.product(sets,sets,sets,sets,range(8)):
            contract={"actions":dict.fromkeys(da,{"metadata":"sentinel"}),"streams":dict.fromkeys(ds,{"metadata":"sentinel"}),"changes":bool(flags&1),"deleteWorkspace":{"secret":"sentinel"} if flags&2 else None,"migration":{"secret":"sentinel"} if flags&4 else None}
            ready={"actions":sa,"streams":ss,"changes":False,"deleteWorkspace":False,"migration":False,"routes":{"private":"sentinel"}}
            expected=check_ready(contract,ready)
            assert native.check_ready(contract,ready)==expected
            if expected:invalid+=1
            else:valid+=1
        baseline={"actions":[],"streams":[]}
        for malformed in [None,{},{"actions":"abc","streams":[]},{"actions":[1],"streams":[]},{"actions":[],"streams":{}},{**baseline,"changes":1},{**baseline,"deleteWorkspace":{}},{**baseline,"migration":"false"}]:
            try:native.check_ready({},malformed)
            except NativeCatalogUnavailable:pass
            else:raise AssertionError("Malformed selected ready accepted")
        for malformed in [[],{"problems":None},{"problems":[True]},{"problems":[],"routes":{}}]:
            with patch.object(native,"request",return_value=malformed):
                try:native.check_ready({},baseline)
                except NativeCatalogUnavailable:pass
                else:raise AssertionError("Malformed response accepted")
        print(f"PASS exact readiness differential official={official} valid={valid} mismatches={invalid} nativeRequests={calls['check-ready']} canonical malformed=8 wrong-response=4 metadata-only")
    finally:native.close()

if __name__=="__main__":main()
