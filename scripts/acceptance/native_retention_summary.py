"""Reproduce the Stage93 two actual counterbalanced churn pairs."""
from __future__ import annotations
import argparse,json,re
from pathlib import Path

BLOCKS=("p0-map","p0-compact","p1-compact","p1-map")
COUNTS=[*range(0,65536,4096),65528]
def summarize(directory):
    alloc_text=(directory/"rust-final.log").read_text()
    requested={k.lower():json.loads(re.search(fr"RETENTION_ALLOC_REQUESTED_BYTES_{k} (\[[^\]]+\])",alloc_text)[1]) for k in ("MAP","INDEXED")}
    assert len(requested["map"])==len(requested["indexed"])==len(COUNTS)
    rows={}
    for block in BLOCKS:
        assert (directory/f"{block}.status").read_text().strip()=="0"
        raw=(directory/f"{block}.log").read_text()
        mode=block.split("-")[1]
        assert f"PASS exact compact retention diagnostic {str(mode=='compact')} churn" in raw
        assert "last key 65536 next clean close 1013; prior admitted real SDK call settles once" in raw
        assert "PASS actual exhausted Host teardown no owned socket" in raw
        assert "PASS actual fresh original Host has new independent runtime capacity" in raw
        assert "resource samples 17 actual completed operations per fixture 1088 call count 2176 stream/event 1088" in raw
        samples=[json.loads(line.split(" ",2)[2]) for line in raw.splitlines() if line.startswith("RETENTION ")]
        diag=[json.loads(line.split(" ",2)[2]) for line in raw.splitlines() if line.startswith("RESOURCE ")]
        assert len(samples)==len(diag)==17
        assert [x["retired"] for x in samples]==COUNTS
        for i,(x,y) in enumerate(zip(samples,diag)):
            n,p=y["native"],y["python"]
            assert n["retired"]==x["retired"]==p["retirement_completed"]==x["completed"]
            assert n["live"]==5 and n["slots"]==2 and n["socket_count"]==2 and p["weak_entries"]==5
            assert n["high"]==x["high"]==x["retired"]+7
            assert x["mode"]==mode
            assert p["calls_used_ids"]==131+128*i
            assert x["host_memory"]==y["host_memory"]
            x["native_requested_bytes_test_only"]=requested["indexed" if mode=="compact" else "map"][i]
            x["rate_since_prev_retired_s"]=(x["retired"]-samples[i-1]["retired"])/(x["elapsed_s"]-samples[i-1]["elapsed_s"]) if i else None
            x["python_completed_total_shallow_bytes"]=x["python_completed_shallow_bytes"]+(x["python_bitmap_backing_shallow_bytes"] or 0)
        elapsed=float(re.search(r"last key.*elapsed ([0-9.]+) s",raw)[1])
        first,last=samples[0],samples[-1]
        mem={k:{"initial":first["host_memory"][k],"near_cap":last["host_memory"][k],
                   "growth":last["host_memory"][k]-first["host_memory"][k]} for k in ("Pss_KiB","VmRSS_KiB")}
        rows[block]={"mode":mode,"retired":65528,"sample_count":17,"elapsed_s":elapsed,"retired_per_s":65528/elapsed,
                     "memory":mem,"samples":samples}
    paired={}
    for pair in (0,1):
        old,new=rows[f"p{pair}-map"],rows[f"p{pair}-compact"]
        paired[pair]={"elapsed_delta_s":new["elapsed_s"]-old["elapsed_s"],
                      "rate_delta_pct":100*(new["retired_per_s"]/old["retired_per_s"]-1),
                      "memory":{k:{part:new["memory"][k][part]-old["memory"][k][part] for part in ("initial","near_cap","growth")} for k in old["memory"]}}
    return {"blocks":rows,"paired":paired,"isolated_test_requested_native_bytes":requested}
if __name__=="__main__":
    ap=argparse.ArgumentParser();ap.add_argument("directory",type=Path);ap.add_argument("--out",type=Path,required=True)
    a=ap.parse_args();data=summarize(a.directory);a.out.write_text(json.dumps(data,indent=2))
    print(json.dumps(data["paired"],sort_keys=True))
    print("PASS four exact complete full-cap paired churn blocks")
