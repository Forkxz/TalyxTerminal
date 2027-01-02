"""Reproduce Stage90 formal pair-wise summaries from six complete raw blocks."""
from __future__ import annotations
import argparse,json,statistics
from pathlib import Path
MODES=("resource-off","resource-receive","resource-both")
METRICS=("rate","host","tree","page95","page99","tick95","tick99","pss","lag99")
COUNTS=("pages","emitted","end","drained","missing","dup","reorder")
def analyze(directory):
    rows=[]
    for owner in (2,4):
        for block in range(3):
            records=json.loads((directory/f"o{owner}-b{block}.json").read_text())
            assert len(records)==3
            assert tuple(r["mode"] for r in records)==MODES[block:]+MODES[:block]
            for r in records:
                assert r["exitcode"]==0 and r["owners_requested"]==owner and r["run"]==block
                ready,begin,end,tick=r["events"]
                assert (ready["event"],begin["event"],end["event"],tick["event"])==("ready","start","result","ticks")
                mode=r["mode"];rs=ready["resources"];after=tick["resources_after_work"]
                assert len(rs["owners"])==owner and rs["owners"]==after["owners"]
                assert rs["outbound"]==[48*2**20,2**20]
                assert rs["receive"]==([64*2**20,17*2**20+65536+8,2**20] if mode!="resource-off" else None)
                assert rs["waiting"]==([72*2**20,64*2**20,18*2**20] if mode=="resource-both" else None)
                assert after["waiting_total"]==(0 if mode=="resource-both" else None)
                assert end["elapsed_s"]>=30 and end["rows_per_page"]==10000
                work=[s for s in r["samples"] if begin["at_s"]<=s["at_s"]<=end["at_s"] and s["complete"]]
                ids=set(work[0]["processes"]);same=[s for s in work if set(s["processes"])==ids];assert len(same)>1
                host=next(k for k in ids if k.partition(":")[0]==str(ready["host_pid"]))
                host_cpu=(same[-1]["processes"][host][2]-same[0]["processes"][host][2])*1000/end["pages"]
                tree=(same[-1]["cpu_s"]-same[0]["cpu_s"])*1000/end["pages"]
                row={"owners":owner,"block":block,"mode":mode,"pages":end["pages"],"rate":end["pages_per_s"],"host":host_cpu,"tree":tree,
                     "page95":end["page_ms"]["p95"],"page99":end["page_ms"]["p99"],"tick95":tick["joined_tick_ms"]["p95"],
                     "tick99":tick["joined_tick_ms"]["p99"],"pss":max(s["pss_bytes"] for s in work)/2**20,
                     "emitted":tick["emitted"],"end":tick["received_by_work_end"],"drained":tick["received_after_bounded_drain"],
                     "missing":tick["missing_after_bounded_drain"],"dup":tick["duplicates"],"reorder":tick["reordered"],
                     "lag99":end["event_loop_lag_ms"]["p99"],"processes":len(ids),"sample_interval_s":same[-1]["at_s"]-same[0]["at_s"]}
                assert row["drained"]+row["missing"]==row["emitted"] and row["end"]<=row["drained"]
                rows.append(row)
    out={"rows":rows,"totals":{k:sum(r[k] for r in rows) for k in COUNTS},"medians":{},"paired":{}}
    for owner in (2,4):
        out["medians"][owner]={}
        for mode in MODES:
            subset=[r for r in rows if r["owners"]==owner and r["mode"]==mode]
            out["medians"][owner][mode]={"medians":{k:statistics.median(r[k] for r in subset) for k in METRICS},
                                      "counts":{k:sum(r[k] for r in subset) for k in COUNTS}}
        out["paired"][owner]={}
        for a,b in ((MODES[0],MODES[1]),(MODES[0],MODES[2]),(MODES[1],MODES[2])):
            pairs=[]
            for block in range(3):
                base=next(r for r in rows if r["owners"]==owner and r["block"]==block and r["mode"]==a)
                test=next(r for r in rows if r["owners"]==owner and r["block"]==block and r["mode"]==b)
                pairs.append({k:100*(test[k]/base[k]-1) for k in METRICS})
            out["paired"][owner][b+" vs "+a]={"blocks":pairs,"median_pct":{k:statistics.median(d[k] for d in pairs) for k in METRICS}}
    return out
if __name__=="__main__":
    ap=argparse.ArgumentParser();ap.add_argument("directory",type=Path);ap.add_argument("--out",type=Path,required=True)
    args=ap.parse_args();data=analyze(args.directory);args.out.write_text(json.dumps(data,indent=2))
    print(json.dumps(data["totals"],sort_keys=True))
    print("PASS six actual complete counterbalanced blocks and paired metrics")
