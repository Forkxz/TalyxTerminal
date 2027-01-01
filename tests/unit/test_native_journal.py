"""Pure format/recovery tests; never touch a live profile."""
from dataclasses import replace
import hashlib
from uuid import uuid4

import orjson
import pytest

from host.native_journal import Image, Intent, Journal, JournalConflict, MAX_JOURNAL

WS = "workspace"
SID = "a" * 32
CID = "chart"


def image(revision, *, opaque=None):
    record = {"snapshotId": SID, "workspaceId": WS, "name": "Saved", "savedAt": str(revision),
              "summary": None, "workspace": {"version": 6, "panels": [
                {"id": "panel", "kind": "module:chart", "state": {"panelType": "chart.main",
                  "state": {"version": 1, "layout": {"charts": [CID], "active": CID},
                            "revisions": {CID: revision}, "opaque": opaque}}}],
              "layout": {"panels": {"panel": {}}}}}
    record["revision"] = hashlib.sha256(orjson.dumps({k: record[k] for k in ("name", "summary", "workspace")},
                                         option=orjson.OPT_SORT_KEYS)).hexdigest()
    doc = orjson.dumps({"id": CID, "opaque": [None, revision]}).decode()
    return Image(orjson.dumps(record), ((CID, WS, revision, doc, revision, doc),))


@pytest.fixture
def intent():
    return Intent(uuid4().hex, WS, SID, "boot", 123, "digest", "b"*32, "c"*32,
                  image(1), image(2))


@pytest.mark.parametrize("phase", ("prepared", "database", "snapshot"))
def test_partial_compensation_is_exact_and_conflict_blocks_both(intent, phase):
    j = Journal(intent, phase)
    for snapshot in (intent.before.snapshot, intent.after.snapshot):
        for rows in (intent.before.rows, intent.after.rows):
            assert j.recovery(Image(snapshot, rows)) == "compensate"
    assert j.recovery(Image(image(3).snapshot, intent.after.rows)) == "conflict"
    assert j.recovery(Image(intent.before.snapshot, image(3).rows)) == "conflict"


@pytest.mark.parametrize("phase,expected", (("committed", "after"), ("aborted", "before")))
def test_terminal_never_compensates(intent, phase, expected):
    journal = Journal(intent, phase)
    assert journal.recovery(getattr(intent, expected)) == ("retain-commit" if phase == "committed" else "retain-abort")
    assert journal.recovery(intent.before if expected == "after" else intent.after) == "conflict"
    assert journal.recovery(Image(intent.after.snapshot, intent.before.rows)) == "conflict"


def test_exact_roundtrip_and_checksum(intent):
    journal = Journal(intent, "prepared")
    raw = journal.encode()
    assert Journal.decode(raw) == journal
    with pytest.raises(JournalConflict):
        Journal.decode(raw.replace(b'"phase":"prepared"', b'"phase":"database"'))
    with pytest.raises(JournalConflict):
        Journal.decode(raw + b" ")
    with pytest.raises(JournalConflict):
        Journal.decode(b" " * (MAX_JOURNAL + 1))


@pytest.mark.parametrize("change", [
    {"workspace": "other"}, {"snapshot_id": "0"*32}, {"txn": "not-a-generation"},
    {"pid": True}, {"owner": "invalid"}, {"module": "invalid"},
])
def test_scope_and_owner_bound(intent, change):
    with pytest.raises(JournalConflict):
        Journal(replace(intent, **change), "prepared").encode()


def test_opaque_fields_preserved_and_monotonic(intent):
    for candidate in (image(2, opaque={"lost": True}), image(0), image(1)):
        with pytest.raises(JournalConflict):
            Journal(replace(intent, after=candidate), "prepared").encode()


def test_unflushed_or_cross_scope_row_refused(intent):
    row = intent.after.rows[0]
    for broken in ((row[0], "other", *row[2:]), (*row[:4], 1, row[5]), (*row[:5], "{}")):
        with pytest.raises(JournalConflict):
            Journal(replace(intent, after=replace(intent.after, rows=(broken,))), "prepared").encode()
