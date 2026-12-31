"""Generate offline golden wire frames from the original Talyx Python projector.
Run from repository root with NumPy/SciPy available:
python crates/talyx_chart_native/tests/generate_projection_golden.py
"""
import json
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT))
from modules.chart.backend import projection as p

FIELDS = {"time": p.TIME, "closeTime": p.CLOSE_TIME, "open": p.OPEN,
          "high": p.HIGH, "low": p.LOW, "close": p.CLOSE, "volume": p.VOLUME,
          "sourceTime": p.SOURCE_TIME}
BASE = 1767225600000


def row(index, opening, closing):
    time = BASE + index * 60000
    return (time, time + 59999, float(opening), float(max(opening, closing)+1),
            float(min(opening, closing)-1), float(closing), 50.0)


def frame(op, projected, start=None):
    value = {"type": "bars", "op": op, "replay": False}
    value.update({name: [bar[index] for bar in projected] for name, index in FIELDS.items()})
    if start is not None:
        value["start"] = start
    return value


def main():
    rows = [row(i, previous, close) for i, (previous, close) in enumerate(
        zip([100, 100, 103, 107, 102, 98, 101], [100, 103, 107, 102, 98, 101, 105])
    )]
    cases = []
    for kind in p.ALGORITHMS:
        spec = p.ProjectionSpec(kind=kind, box_size=2.0, reversal_boxes=3, line_count=3)
        projector = p.CausalBarProjector(spec)
        projector.seed(list(map(list, zip(*rows))))
        sequence = [{"frame": frame("replace", projector.bars), "expected": frame("replace", projector.bars)}]
        # A provisional update generates bricks; a revision rolls them back; closing
        # and revising the same raw bar must yield the exact Python projected state.
        for raw, closed in [(row(7,105,113),False),(row(7,105,100),False),
                            (row(7,105,101),True),(row(7,105,97),True),(row(8,97,105),True)]:
            start, projected = projector.update(raw, closed)
            sequence.append({"frame":frame("splice", projected, start), "expected":frame("replace", projector.bars)})
        cases.append({"kind":kind, "frames":sequence})
    out=Path(__file__).with_name("fixtures")/"projection_golden.json"
    out.write_text(json.dumps(cases, separators=(",",":"))+"\n")
    print(f"Generated {len(cases)} original backend projection cases → {out}")


if __name__ == "__main__":
    main()
