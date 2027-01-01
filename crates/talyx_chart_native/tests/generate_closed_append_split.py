"""Original Outbox.split oracle with a deliberately tiny test-only budget.
No provider or backend changes. The last fragment contains exactly one row.
Run from repo root with Python/orjson:
  python crates/talyx_chart_native/tests/generate_closed_append_split.py
"""
import asyncio
import importlib.util
import pathlib

import orjson

ROOT = pathlib.Path(__file__).resolve().parents[3]
SOURCE = ROOT / "modules/chart/backend/streams.py"
SPEC = importlib.util.spec_from_file_location("actual_chart_streams", SOURCE)
assert SPEC and SPEC.loader
streams = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(streams)
count = 101
times = [1700000000000 + i * 60000 for i in range(count)]
opens = [100 + i % 127 * 0.025 for i in range(count)]
closes = [x + 0.1 for x in opens]
item = {
    "type": "bars",
    "op": "replace",
    "replay": False,
    "time": times,
    "closeTime": [t + 60000 for t in times],
    "open": opens,
    "high": [x + 0.5 for x in closes],
    "low": [x - 0.5 for x in opens],
    "close": closes,
    "volume": [i % 300 + 1 for i in range(count)],
    "priceFormat": {"precision": 2, "minMove": 0.01},
}
# Same source algorithm; scale only the byte threshold of this tiny test.
original_budget = streams.FRAME_BUDGET
streams.FRAME_BUDGET = 890
pieces = streams.split(item)
assert [len(piece["time"]) for piece in pieces] == [10] * 10 + [1]
assert pieces[0]["op"] == "replace" and pieces[0]["windowRows"] == count
assert all(piece["op"] == "append" and "windowRows" not in piece for piece in pieces[1:])
target = pathlib.Path(__file__).parent / "fixtures/closed_append_split_golden.ndjson"
target.write_bytes(b"\n".join(orjson.dumps(piece) for piece in pieces) + b"\n")

# Actual Outbox ordering and same-time replacement. Restore the original
# default source budget for this small complete initial snapshot.
streams.FRAME_BUDGET = original_budget


def forming(i, delta):
    t = 1700000000000 + i * 60000
    o = 100 + i % 127 * 0.025
    c = o + delta
    return {
        "type": "update", "replay": False,
        "bar": {"time": t, "closeTime": t + 60000, "open": o,
                "high": max(o, c) + 0.5, "low": min(o, c) - 0.5,
                "close": c, "volume": i % 300 + 1},
    }


async def ordered():
    outbox = streams.Outbox()
    outbox.put(item)
    outbox.put(forming(count, 0.05))
    final = forming(count, 0.1)["bar"]
    outbox.put({"type": "bars", "op": "append", "replay": False,
                **{k: [value] for k, value in final.items()}})
    outbox.put(forming(count + 1, 0.03))
    outbox.put(forming(count + 1, 0.05))
    outbox.end()
    return [frame async for frame in outbox]


ordered_frames = asyncio.run(ordered())
assert [frame["type"] for frame in ordered_frames] == ["bars", "update", "bars", "update"]
assert ordered_frames[0]["op"] == "replace" and ordered_frames[2]["op"] == "append"
assert ordered_frames[-1] == forming(count + 1, 0.05)
target = pathlib.Path(__file__).parent / "fixtures/closed_append_order_golden.ndjson"
target.write_bytes(b"\n".join(orjson.dumps(frame) for frame in ordered_frames) + b"\n")
