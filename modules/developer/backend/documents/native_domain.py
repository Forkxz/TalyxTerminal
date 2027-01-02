"""Optional pure Rust document domain loaded only by a trusted installation.

The Developer worker keeps the original lock, authorization and file/history
writer. Nothing in the document API selects a library or native operation.
The unconfigured release path uses the existing Python implementation.
"""
from __future__ import annotations

import copy
import ctypes
import hashlib
import json
import logging
import os
import re
from functools import lru_cache
from pathlib import Path

from talyx_sdk import ContractError
from talyx_sdk.i18n import t


class NativeDocuments:
    def __init__(self, path: Path, expected_sha: str):
        # Only an explicit, trusted process deployment setting can enable this
        # feature. Verify the exact built artifact before loading; never
        # search PATH or accept a library selected by an editor/document.
        if not path.is_absolute() or not re.fullmatch(r"[0-9a-f]{64}", expected_sha):
            raise RuntimeError("Native Developer document domain requires an absolute path and exact SHA-256")
        path = path.resolve(strict=True)
        before = path.stat()
        with path.open("rb") as stream:
            actual = hashlib.file_digest(stream, "sha256").hexdigest()
        after = path.stat()
        if actual != expected_sha or (before.st_dev, before.st_ino, before.st_size, before.st_mtime_ns) != (
                after.st_dev, after.st_ino, after.st_size, after.st_mtime_ns):
            raise RuntimeError("Native Developer document domain binary did not match the pinned artifact")
        library = ctypes.CDLL(str(path))
        library.talyx_developer_documents_abi.argtypes = []
        library.talyx_developer_documents_abi.restype = ctypes.c_uint32
        if library.talyx_developer_documents_abi() != 3:
            raise RuntimeError("Unsupported Developer document domain ABI")
        self._call = library.talyx_developer_documents_call
        self._call.argtypes = [ctypes.c_uint32, ctypes.c_void_p, ctypes.c_size_t]
        self._call.restype = ctypes.c_void_p
        self._free = library.talyx_developer_documents_free
        self._free.argtypes = [ctypes.c_void_p]
        self._free.restype = None
        # Keep library alive as long as the function addresses are held.
        self._library = library
        logging.getLogger(__name__).info("Native Developer document domain loaded ABI 3")

    def _decode(self, code: int, payload: bytes):
        ptr = self._call(code, payload, len(payload))
        if not ptr:
            raise RuntimeError("Native Developer document domain returned no receipt")
        try:
            result = json.loads(ctypes.string_at(ptr))
        finally:
            self._free(ptr)
        if isinstance(result, dict) and set(result) == {"ok"}:
            return result["ok"]
        error = result.get("error") if isinstance(result, dict) else None
        if code == 1 and error == "invalid_input":
            raise ContractError("invalid_input", t("Line edits must cover existing, non-overlapping lines"))
        if code in (6, 11) and error == "binary_resource":
            raise UnicodeError()
        if code == 8 and error == "duplicate_source":
            raise ContractError("invalid_input", t("Capture each document source only once."))
        if code == 9 and error == "source_unavailable":
            raise ContractError("source_unavailable", t("A selected document is absent from this source checkpoint."))
        raise RuntimeError("Native Developer document domain refused its internal input")

    def _json(self, code: int, value):
        return self._decode(code, json.dumps(value, ensure_ascii=False, separators=(",", ":"), allow_nan=False).encode("utf-8"))

    @staticmethod
    def _source_version(value):
        # A source version is an opaque str | int | null. Represent it as a
        # typed canonical string across the ABI, even for integers wider than
        # u64. The original value is retained in Python, never converted.
        return json.dumps(value, ensure_ascii=True, separators=(",", ":"))

    def replace_lines(self, content, edits):
        return self._json(1, {"content": content, "edits": edits})

    def snapshot(self, record):
        # Source/context may contain provider metadata with arbitrary nested
        # order or wide integer. Those opaque fields never cross the ABI.
        value = self._json(2, {"record": {**record, "source": None, "context": None, "baseVersion": None}})
        value.update(source=copy.deepcopy(record["source"]), context=copy.deepcopy(record["context"]),
                     sourceVersion=record["baseVersion"])
        return value

    def reloaded(self, record, loaded):
        candidate = {k: record[k] for k in ("content", "baseContent", "baseVersion", "externalState", "version")}
        candidate["baseVersion"] = self._source_version(record["baseVersion"])
        received = {k: loaded[k] for k in ("content", "stat", "exists") if k in loaded}
        received["version"] = self._source_version(loaded["version"])
        result = self._json(3, {"record": candidate, "loaded": received})
        if "baseVersion" in result["patch"]:
            result["patch"]["baseVersion"] = loaded["version"]
        return result

    def edit_patch(self, record, content):
        return self._json(4, {"record": {k: record[k] for k in ("content", "version")}, "content": content})

    def saved_patch(self, content, receipt, stat):
        # The source version from the original source owner is opaque; the
        # Rust reducer selects whether to update it, not its representation.
        candidate = {"status": receipt["status"]}
        if "version" in receipt:
            candidate["version"] = self._source_version(receipt["version"])
        patch = self._json(5, {"content": content, "receipt": candidate, "stat": stat})
        if "baseVersion" in patch:
            patch["baseVersion"] = receipt["version"]
        return patch

    @staticmethod
    def _positions(positions, size, *, sorted_order=True):
        if not isinstance(positions, list) or any(type(i) is not int or not 0 <= i < size for i in positions):
            raise RuntimeError("Native Developer metadata returned an invalid selection")
        if len(set(positions)) != len(positions) or (sorted_order and sorted(positions) != positions):
            raise RuntimeError("Native Developer metadata returned duplicate or unordered positions")
        return positions

    def history_plan(self, files, max_bytes, max_revisions):
        plan = self._json(7, {"files": [[{k: revision[k] for k in ("revisionId", "version", "createdAt", "size")}
                                        for revision in revisions] for revisions in files],
                              "maxBytes": max_bytes, "maxRevisions": max_revisions})
        if not isinstance(plan, list) or len(plan) != len(files):
            raise RuntimeError("Native Developer history plan did not match its exact file inventory")
        return [self._positions(positions, len(revisions)) for positions, revisions in zip(plan, files)]

    def checkpoint_order(self, source_keys):
        order = self._positions(self._json(8, {"sourceKeys": source_keys}), len(source_keys), sorted_order=False)
        if len(order) != len(source_keys):
            raise RuntimeError("Native Developer checkpoint order was incomplete")
        return order

    def checkpoint_select(self, source_keys, selected):
        return self._positions(self._json(9, {"sourceKeys": source_keys, "selected": selected}), len(source_keys))

    def history_select(self, revision_ids, revision_id):
        selected = self._json(10, {"revisionIds": revision_ids, "revisionId": revision_id})
        if selected is None:
            return None
        if type(selected) is not int or not 0 <= selected < len(revision_ids) or revision_ids[selected] != revision_id:
            raise RuntimeError("Native Developer history selection was invalid")
        return selected

    def project_summary(self, project_id, available, identity_matches, read_only, reference_exists):
        return self._json(12, {"projectId": project_id, "available": available,
                               "identityMatches": identity_matches, "readOnly": read_only,
                               "referenceExists": reference_exists})

    def tree_order(self, items):
        result = self._positions(self._json(13, {"items": items}), len(items), sorted_order=False)
        if len(result) != len(items):
            raise RuntimeError("Native Developer tree order was incomplete")
        return result

    def portal_catalog(self, registered, candidates, installed, source_ids):
        plan = self._json(14, {"registered": registered, "candidates": candidates, "installed": installed, "sourceIds": source_ids})
        local = plan.get("local") if isinstance(plan, dict) else None
        if not isinstance(local, list):
            raise RuntimeError("Native Developer portal returned invalid local inventory")
        selected = set()
        for item in local:
            kind, index = item.get("kind"), item.get("index")
            size = len(registered) if kind == "registered" else len(candidates) if kind == "candidate" else -1
            if type(index) is not int or not 0 <= index < size or (kind,index) in selected:
                raise RuntimeError("Native Developer portal returned invalid local position")
            selected.add((kind,index))
        if any(("registered",i) not in selected for i in range(len(registered))):
            raise RuntimeError("Native Developer portal dropped a registered project")
        return {"local":local,"external":self._positions(plan.get("external"),len(installed),sorted_order=False)}

    def decode_source(self, data: bytes, *, keep_bom=False):
        return self._decode(11 if keep_bom else 6, data)


@lru_cache(maxsize=1)
def native_domain():
    path = os.environ.get("TALYX_DEVELOPER_DOCUMENTS_NATIVE")
    expected = os.environ.get("TALYX_DEVELOPER_DOCUMENTS_NATIVE_SHA256")
    if path is None and expected is None:
        return None
    if not path or not expected:
        raise RuntimeError("Native Developer document domain is only enabled with both deployment settings")
    return NativeDocuments(Path(path), expected)
