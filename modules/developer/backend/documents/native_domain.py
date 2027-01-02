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
        if library.talyx_developer_documents_abi() != 1:
            raise RuntimeError("Unsupported Developer document domain ABI")
        self._call = library.talyx_developer_documents_call
        self._call.argtypes = [ctypes.c_uint32, ctypes.c_void_p, ctypes.c_size_t]
        self._call.restype = ctypes.c_void_p
        self._free = library.talyx_developer_documents_free
        self._free.argtypes = [ctypes.c_void_p]
        self._free.restype = None
        # Keep library alive as long as the function addresses are held.
        self._library = library
        logging.getLogger(__name__).info("Native Developer document domain loaded ABI 1")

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
        if code == 6 and error == "binary_resource":
            raise UnicodeError()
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

    def decode_source(self, data: bytes):
        return self._decode(6, data)


@lru_cache(maxsize=1)
def native_domain():
    path = os.environ.get("TALYX_DEVELOPER_DOCUMENTS_NATIVE")
    expected = os.environ.get("TALYX_DEVELOPER_DOCUMENTS_NATIVE_SHA256")
    if path is None and expected is None:
        return None
    if not path or not expected:
        raise RuntimeError("Native Developer document domain is only enabled with both deployment settings")
    return NativeDocuments(Path(path), expected)
