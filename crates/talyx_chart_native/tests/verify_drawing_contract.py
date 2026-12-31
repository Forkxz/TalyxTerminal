"""Cross-check the native add-record fixture against the original Python Chart model.
Run from repo root: PYTHONPATH="$PWD/sdk:$PWD" python3 crates/talyx_chart_native/tests/verify_drawing_contract.py
No live Host or user workspace is accessed.
"""
import json
from pathlib import Path

from modules.chart.backend.commands import CommandError, apply
from modules.chart.backend.document import ChartDocument, group_key
from modules.chart.backend.wire import ChartCommit
from tests.unit.chart.fake_market import BTC, series_of

record = json.loads((Path(__file__).parent / "fixtures/native_drawing.json").read_text())
payload = ChartCommit.model_validate({
    "chartId": "chart-1", "baseRevision": 42, "syncChartIds": [],
    "commands": [{"type": "drawing.add", "value": record}],
})
doc = ChartDocument(id=payload.chartId, instrument=BTC, series=series_of(BTC))
commands = [c.model_dump(mode="json", by_alias=True) for c in payload.commands]
old_record = {**record, "id": "existing", "points": [{"time": 1, "price": 9}, {"time": 2, "price": 11}]}
old = apply(doc, [{"type": "drawing.add", "value": old_record}])
group = group_key(old.series, old.chartType)
existing = old.drawings[group][0].model_dump(mode="json", by_alias=True)
new = apply(old, commands)
assert len(new.drawings[group]) == 2
assert old.drawings[group][0].model_dump(mode="json", by_alias=True) == existing
assert new.drawings[group][0].model_dump(mode="json", by_alias=True) == existing
added = new.drawings[group][1].model_dump(mode="json", by_alias=True)
assert added["id"] == record["id"]
assert added["points"] == record["points"]
try:
    apply(new, commands)
except CommandError:
    pass
else:
    raise AssertionError("duplicate native drawing ID accepted")
print("Actual ChartCommit validates the native fixture; appends precisely one drawing; original record unchanged; duplicate ID rejected.")

# Native UI only sends anchor patches, never a reconstructed Drawing.
points = [{"time": 60002, "price": 10.25}, {"time": 120030, "price": 13.0}]
edit_payload = ChartCommit.model_validate({
    "chartId": "chart-1", "baseRevision": 43, "syncChartIds": [],
    "commands": [{"type": "drawing.update", "id": record["id"], "patch": {"points": points}}],
})
edited = apply(new, [c.model_dump(mode="json", by_alias=True, exclude_unset=True) for c in edit_payload.commands])
assert edited.drawings[group][0].model_dump(mode="json", by_alias=True) == existing
assert edited.drawings[group][1].model_dump(mode="json", by_alias=True) == {**added, "points": points}
remove_payload = ChartCommit.model_validate({
    "chartId": "chart-1", "baseRevision": 44, "syncChartIds": [],
    "commands": [{"type": "drawing.delete", "id": record["id"]}],
})
removed = apply(edited, [c.model_dump(mode="json", by_alias=True, exclude_unset=True) for c in remove_payload.commands])
assert [r.model_dump(mode="json", by_alias=True) for r in removed.drawings[group]] == [existing]
assert new.drawings[group][1].model_dump(mode="json", by_alias=True) == added
print("Actual ChartCommit validates exact anchor patch and single removal; unrelated record and all non-anchor fields unchanged.")
