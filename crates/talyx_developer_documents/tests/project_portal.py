"""Pure native project/portal metadata against original Python facts."""
from __future__ import annotations
import hashlib
import itertools
import json
import random
import sys
from pathlib import Path

from modules.developer.backend.documents.native_domain import NativeDocuments
from modules.developer.backend.portal_metadata import catalog_python

def main(lib):
    native=NativeDocuments(lib,hashlib.sha256(lib.read_bytes()).hexdigest())
    rng=random.Random(111)
    for available,matched,reference,exists in itertools.product([False,True],repeat=4):
        expected="available" if available else "unavailable"
        if available and not matched:expected="replaced"
        if reference and expected=="available":expected="reference" if exists else "unavailable"
        assert native.project_summary("fixture",available,matched,reference,exists)=={"status":expected,"contextId":"project:fixture"}
    names=["Σ","ς","ß","ss","中","Ａ","a","A","🙂",""]
    for _ in range(500):
        items=[{"directory":rng.choice([True,False]),"sortKey":rng.choice(names).casefold()} for _ in range(rng.randrange(20))]
        expected=sorted(range(len(items)),key=lambda i:(not items[i]["directory"],items[i]["sortKey"]))
        assert native.tree_order(items)==expected
    for _ in range(1800):
        registered=[{"rootKey":str(rng.randrange(6)),"moduleId":rng.choice([None,"","a","b","c"]),"lastOpened":str(rng.randrange(3)),
                     "nameKey":rng.choice(names).casefold()} for _ in range(rng.randrange(10))]
        candidates=[{"rootKey":str(rng.randrange(6)),"moduleId":rng.choice(["","a","b","c","d"]),"lastOpened":"",
                     "nameKey":rng.choice(names).casefold()} for _ in range(rng.randrange(10))]
        installed=[{"moduleId":rng.choice(["","a","b","c","d","e"]),"nameKey":rng.choice(names).casefold()} for _ in range(rng.randrange(10))]
        sources=rng.sample(["a","b","c","d","e"],rng.randrange(6))
        expected=catalog_python(registered,candidates,installed,sources)
        assert native.portal_catalog(registered,candidates,installed,sources)==expected,(registered,candidates,installed,sources)
    print(json.dumps({"projectSummaryCases":16,"treeOrderCases":500,"portalClassificationCases":1800,"unicodeCasefoldAndStableTies":True,"allExact":True}))

if __name__=="__main__":main(Path(sys.argv[1]).resolve())
