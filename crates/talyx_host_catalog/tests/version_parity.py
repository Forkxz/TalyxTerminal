"""Native package precedence against the independent exact Python SemVer oracle."""
from __future__ import annotations
from collections import Counter
import hashlib
import itertools
import json
import os
from pathlib import Path
from unittest.mock import patch

from host.native_catalog import NativeCatalog, NativeCatalogUnavailable
from host.module_packages import compare_versions, platform_version_satisfies, parse_semver, tag_to_version
from talyx_sdk.errors import ContractError
from talyx_sdk import i18n

VERSIONS=[
    "0.0.0","0.4.10","0.4.11","0.4.11-alpha","0.4.11+metadata","1.0.0-alpha",
    "1.0.0-alpha.1","1.0.0-alpha.2","1.0.0-alpha.10","1.0.0-alpha.beta","1.0.0-beta",
    "1.0.0-beta.2","1.0.0-beta.11","1.0.0-rc.1","1.0.0","1.0.0+abc","1.0.0+27",
    "1.0.0+xyz","1.0.0-alpha+build.001","1.0.0-999999999999999999999999999999999999999",
    "1.0.1","2.0.0","10.0.0","18446744073709551615.0.0"," vVv1.2.3 ",
    "\u2003V1.0.0\u2003","\x1c1.0.0\x1e","1.0.0\n","1.2.3-01a",
    "","1","1.0","01.0.0","1.00.0","1.0.00","1.0.0-01","1.0.0-",
    "1.0.0+","1.0.0-a..b","1.0.0-a_","1.0.0-٠","1.0.0.0","v v1.0.0",
    "18446744073709551616.0.0","1.18446744073709551616.0","1.0.18446744073709551616",
    "１.０.０","١.٢.٣","1.٠.0"
]
def outcome(call):
    try:return ("ok",call())
    except ContractError as e:return ("error",e.code,e.message)
def supported(raw):
    try:version=parse_semver(raw)
    except ContractError:return True # Python-invalid will be refused
    normalized=raw.strip().lstrip("vV")
    return normalized.isascii() and all(x<=2**64-1 for x in (version.major,version.minor,version.patch))

def main():
    binary=Path(os.environ["TALYX_HOST_CATALOG_TEST_BINARY"]);engine=NativeCatalog(binary,hashlib.sha256(binary.read_bytes()).hexdigest(),persistent=os.environ.get("TALYX_HOST_CATALOG_TEST_PERSISTENT")=="1")
    engine.start()
    try:
        real=engine.request;observed=0
        def observe(op,payload):
            nonlocal observed
            assert op=="compare-package-versions" and set(payload)=={"candidate","existing"}
            assert all(isinstance(v,str) for v in payload.values())
            observed+=1
            return real(op,payload)
        engine.request=observe
        count=Counter()
        for lang in ("en","zh-CN"):
            i18n.set_language(lang)
            for a,b in itertools.product(VERSIONS,repeat=2):
                old=outcome(lambda:compare_versions(a,b));new=outcome(lambda:compare_versions(a,b,native=engine))
                if new==old:
                    count["exact-"+old[0]]+=1
                else:
                    assert new[0:2]==("error","unavailable") and (not supported(a) or not supported(b)),(a,b,old,new)
                    count["conservative-unsupported"]+=1
                old_min=outcome(lambda:platform_version_satisfies(b,a));new_min=outcome(lambda:platform_version_satisfies(b,a,native=engine))
                if new_min==old_min:count["exact-min"]+=1
                else:
                    assert new_min[0:2]==("error","unavailable") and (not supported(a) or not supported(b)),(a,b,old_min,new_min)
                    count["conservative-min"]+=1
            # Empty/min omitted is original no-op and must not call helper.
            before=observed;assert platform_version_satisfies(None,"bad",native=engine)
            assert platform_version_satisfies("","bad",native=engine) and observed==before
        i18n.set_language("en")
        # Original remote tag helpers remain untouched by this local gate.
        assert tag_to_version("v01.002.003")=="1.2.3" and tag_to_version("v１.２.３")=="1.2.3"
        assert tag_to_version("v1.2.3-rc.1")=="1.2.3-rc.1"
        for result in [{"kind":"ok","order":0},{"kind":"ok","order":1},{"kind":"invalid","operand":"existing"},{"kind":"ok","order":True},{"kind":"ok","order":0,"extra":True}]:
            with patch.object(engine,"request",return_value=result):
                assert outcome(lambda:compare_versions("1.0.0","2.0.0",native=engine))[0:2]==("error","unavailable")
        with patch.object(engine,"request",return_value={"kind":"ok","order":1}):
            assert outcome(lambda:compare_versions("01.0.0","2.0.0",native=engine))[0:2]==("error","unavailable")
        for method in (lambda:compare_versions("1.0.0","2.0.0",native=engine),lambda:platform_version_satisfies("2.0.0","1.0.0",native=engine)):
            with patch.object(engine,"request",side_effect=NativeCatalogUnavailable()):
                assert outcome(method)[0:2]==("error","unavailable")
        print("PASS exact original SemVer comparison/minimum differential",len(VERSIONS)**2*2,"pairs x2 operations",json.dumps(count,sort_keys=True),"nativeRequests",observed,"forged/failed=8; remote tag unchanged")
    finally:
        i18n.set_language("en");engine.close()
if __name__=="__main__":main()
