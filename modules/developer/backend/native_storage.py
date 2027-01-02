"""Explicit fixture-only native storage on the original storage boundary."""
from __future__ import annotations

import hashlib
import importlib.util
import logging
import os
import re
from functools import lru_cache
from pathlib import Path


@lru_cache(maxsize=1)
def native_storage():
    path = os.environ.get("TALYX_DEVELOPER_STORAGE_NATIVE")
    expected = os.environ.get("TALYX_DEVELOPER_STORAGE_NATIVE_SHA256")
    if path is None and expected is None:
        return None
    if os.environ.get("TALYX_DEVELOPER_STORAGE_DISPOSABLE") != "yes":
        raise RuntimeError("Native Developer storage currently requires a disposable fixture")
    if not path or not Path(path).is_absolute() or not expected or not re.fullmatch(r"[0-9a-f]{64}", expected):
        raise RuntimeError("Native Developer storage requires an absolute artifact and exact SHA-256")
    artifact = Path(path).resolve(strict=True)
    before = artifact.stat()
    with artifact.open("rb") as stream:
        actual = hashlib.file_digest(stream, "sha256").hexdigest()
    after = artifact.stat()
    if actual != expected or (before.st_dev, before.st_ino, before.st_size, before.st_mtime_ns) != (
            after.st_dev, after.st_ino, after.st_size, after.st_mtime_ns):
        raise RuntimeError("Native Developer storage binary did not match pinned artifact")
    # Explicit source-pinned extension only; no module/path chosen by a
    # document, public action, provider, or Python import search.
    spec = importlib.util.spec_from_file_location("talyx_developer_storage", artifact)
    if spec is None or spec.loader is None:
        raise RuntimeError("Native Developer storage artifact is not a compatible Python extension")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    if module.abi_version() != 3:
        raise RuntimeError("Unsupported native Developer storage ABI")
    logging.getLogger(__name__).info("Native Developer storage loaded ABI 3")
    return module
