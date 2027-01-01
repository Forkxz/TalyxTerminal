from contextlib import closing
from dataclasses import replace
import sqlite3

import pytest

from talyx_sdk.native_save_fence import (
    CHART_LEDGER, HOST_MARKER, FenceMarker, InvalidFence, NativeSaveAdmissionBlocked,
    admission_state, require_clear,
)


@pytest.fixture
def marker():
    return FenceMarker("a"*32, "workspace", "b"*32, "c"*64, "boot", 42,
                       "digest", "d"*32, "e"*32, "pending")


def file_marker(root, marker):
    path = root / HOST_MARKER
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(marker.encode())
    return path


def db_marker(root, marker):
    path = root / CHART_LEDGER
    path.parent.mkdir(parents=True, exist_ok=True)
    with closing(sqlite3.connect(path)) as db:
        db.execute("CREATE TABLE IF NOT EXISTS native_save_fence(singleton INTEGER PRIMARY KEY, marker BLOB NOT NULL)")
        db.execute("INSERT OR REPLACE INTO native_save_fence VALUES(1,?)", (marker.encode(),))
        db.commit()
    return path


def test_no_markers_no_directory_side_effect(tmp_path):
    assert admission_state(tmp_path) == "clear"
    require_clear(tmp_path, "Host")
    require_clear(tmp_path, "Chart")
    assert not list(tmp_path.iterdir())


def test_host_only(tmp_path, marker):
    p = file_marker(tmp_path, marker)
    raw = p.read_bytes()
    assert admission_state(tmp_path) == "host-only"
    with pytest.raises(NativeSaveAdmissionBlocked, match="host-only"):
        require_clear(tmp_path, "Chart")
    assert p.read_bytes() == raw and not (tmp_path / CHART_LEDGER).exists()


def test_chart_only(tmp_path, marker):
    p = db_marker(tmp_path, marker)
    raw = p.read_bytes()
    assert admission_state(tmp_path) == "chart-only"
    with pytest.raises(NativeSaveAdmissionBlocked, match="chart-only"):
        require_clear(tmp_path, "Host")
    assert p.read_bytes() == raw


@pytest.mark.parametrize("phase,expected", [("pending", "pending"), ("committed", "terminal"), ("aborted", "terminal")])
def test_matching_never_authorizes(tmp_path, marker, phase, expected):
    marker = replace(marker, phase=phase)
    file_marker(tmp_path, marker)
    db_marker(tmp_path, marker)
    assert admission_state(tmp_path) == expected
    for participant in ("Host", "Chart"):
        with pytest.raises(NativeSaveAdmissionBlocked, match=expected):
            require_clear(tmp_path, participant)


@pytest.mark.parametrize("changes", [
    {"transaction": "0"*32}, {"intent_hash": "0"*64}, {"owner": "0"*32},
    {"module": "0"*32}, {"pid": 43}, {"boot": "new-boot"}, {"workspace": "other"},
    {"snapshot": "0"*32}, {"phase": "committed"},
])
def test_same_images_do_not_prove_identity(tmp_path, marker, changes):
    file_marker(tmp_path, marker)
    db_marker(tmp_path, replace(marker, **changes))
    assert admission_state(tmp_path) == "conflict"


def test_corrupt_host_and_schema(tmp_path, marker):
    path = file_marker(tmp_path, marker)
    path.write_bytes(marker.encode() + b" ")
    assert admission_state(tmp_path) == "invalid"
    path.unlink()
    db = db_marker(tmp_path, marker)
    with closing(sqlite3.connect(db)) as connection:
        connection.execute("DELETE FROM native_save_fence")
        connection.commit()
    assert admission_state(tmp_path) == "invalid"


def test_orphan_sidecar_and_symlink(tmp_path, marker):
    path = tmp_path / CHART_LEDGER
    path.parent.mkdir(parents=True)
    sidecar = path.with_name(path.name + "-wal")
    sidecar.write_bytes(b"unknown")
    assert admission_state(tmp_path) == "invalid"
    sidecar.unlink()
    host = tmp_path / HOST_MARKER
    host.parent.mkdir(parents=True)
    host.symlink_to(path)
    assert admission_state(tmp_path) == "invalid"


def test_codec_bounds_and_integrity(marker):
    assert FenceMarker.decode(marker.encode()) == marker
    with pytest.raises(InvalidFence):
        FenceMarker.decode(marker.encode().replace(b'"phase":"pending"', b'"phase":"aborted"'))
    with pytest.raises(InvalidFence):
        FenceMarker.decode(b"x" * 4097)
    with pytest.raises(InvalidFence):
        replace(marker, pid=True).encode()


def test_committed_wal_marker_visible_without_checkpoint(tmp_path, marker):
    path = tmp_path / CHART_LEDGER
    path.parent.mkdir(parents=True)
    with closing(sqlite3.connect(path, isolation_level=None)) as db:
        assert db.execute("PRAGMA journal_mode=WAL").fetchone() == ("wal",)
        db.execute("PRAGMA synchronous=FULL")
        db.execute("PRAGMA wal_autocheckpoint=0")
        db.execute("BEGIN IMMEDIATE")
        db.execute("CREATE TABLE native_save_fence(singleton INTEGER PRIMARY KEY, marker BLOB NOT NULL)")
        db.execute("INSERT INTO native_save_fence VALUES(1,?)", (marker.encode(),))
        db.execute("COMMIT")
        assert path.with_name(path.name + "-wal").stat().st_size > 0
        assert admission_state(tmp_path) == "chart-only"
        file_marker(tmp_path, marker)
        assert admission_state(tmp_path) == "pending"
