"""Original backend CausalBarProjector and actual bars_item serialization.
Synthetic raw rows only; disposable feed facade with backend wire fields,
not a live Market/Host session. No independent re-projection in the client.
"""
import json
from pathlib import Path
from types import SimpleNamespace
from modules.chart.backend import projection as p
from modules.chart.backend.flow_replay import bars_item
from modules.chart.backend.document import ChartDocument
from generate_projection_golden import FIELDS, row

DEST = Path(__file__).parent / "fixtures"
def encode(v):
    return json.dumps(v, allow_nan=False, separators=(",", ":"))

def raw_rows():
    # Non-monotone successive shoulders and waists across multiple reversals.
    pivots = [100,112,104,118,96,108,88,110,98,124,105,132,113,126,90,105,
              80,108,92,120,100,118,86,112,98,126,110,134,114,128,102,122]
    prices=[pivots[0]]
    for a,b in zip(pivots,pivots[1:]):
        prices.extend(round(a+(b-a)*i/5,2) for i in range(1,6))
    return [row(i,prices[max(0,i-1)],c) for i,c in enumerate(prices)]

def wire(projector, op, start=0, replay=False):
    feed = SimpleNamespace(columns={key:[bar[index] for bar in projector.bars]
                                    for key,index in FIELDS.items()},
                           projected=True, spec=projector.spec,
                           price_format={"precision":2,"minMove":0.01},
                           has_more_before=False,has_more_after=False,limit_reached=False,
                           raw=SimpleNamespace(is_filling=False,live_only=False))
    return bars_item(feed,op,start,replay=replay)

def seed(kind,rows):
    pr=p.CausalBarProjector(p.ProjectionSpec(kind=kind,source="close",box_size=2.0,reversal_boxes=3,minimum_tick=0.01))
    pr.seed(list(map(list,zip(*rows))))
    return pr

def main():
    source=json.loads((DEST/"pine_text_golden.ndjson").read_text().splitlines()[0])
    rows=raw_rows()
    cases=[]
    for kind in ("kagi","point_figure"):
        document=json.loads(encode(source))
        doc=document["document"]
        doc.update(id=f"{kind}-projected-golden",chartType=kind,
                   projection={"source":"close","boxSize":2.0,"reversalBoxes":3,"lineCount":3},
                   display={"appearance":{"up":"#26A69A","down":"#EF5350"}},
                   panes=[{"id":"price","height":1.0}],indicators=[])
        document["document"]=ChartDocument.model_validate(doc).model_dump(mode="json")
        projector=seed(kind,rows)
        steps=[{"frame":wire(projector,"replace"),"expected":wire(projector,"replace")}]
        for raw,closed in [(row(len(rows),122,140),False),
                           (row(len(rows),122,97),False),
                           (row(len(rows),122,101),True),
                           (row(len(rows),122,96),True),
                           (row(len(rows)+1,96,129),True)]:
            start,_=projector.update(raw,closed)
            steps.append({"frame":wire(projector,"splice",start),"expected":wire(projector,"replace")})
        # Simulated replay boundary sends actual backend-generated rows for
        # the historical prefix and then the live replacement with the same
        # pinned box after replay ends. Events themselves follow the wire.
        replay=seed(kind,rows[:80])
        frames=[document,*[s["frame"] for s in steps],
                {"type":"replay","active":True,"at":rows[79][0],"end":False},
                wire(replay,"replace",replay=True),
                {"type":"replay","active":False,"at":None,"end":False},
                wire(projector,"replace")]
        (DEST/f"{kind}_projected_fixture.ndjson").write_text("".join(encode(f)+"\n" for f in frames))
        cases.append({"kind":kind,"document":document,"steps":steps,
                      "replay":wire(replay,"replace",replay=True),"final":wire(projector,"replace")})
        print(f"{kind}: {len(rows)} synthetic raw seed bars; {len(projector.bars)} final original backend display columns; replay {len(replay.bars)}")
    (DEST/"special_projection_golden.json").write_text(encode(cases)+"\n")

if __name__=="__main__":
    main()
