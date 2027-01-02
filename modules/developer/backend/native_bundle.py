"""Explicit module-local, all-or-none Developer native backend bundle.

This is a trusted process deployment setting, not an editor/document/provider
input. The original per-domain loaders still verify their exact artifact and
ABI; no global Host/installer or alternate authorization path.
"""
from __future__ import annotations

import hashlib
import json
import logging
import os
import platform
import re
import stat
import sys
from functools import lru_cache
from pathlib import Path

SCHEMA_VERSION = 1
# The only supported and qualified fixture target. Future targets need their
# own actual shipping interpreter/artifact qualification, not a guessed suffix.
TARGET = {"system": "linux", "machine": "x86_64", "pythonAbi": "cpython-312"}
DOMAINS = {
    "documents": (3, "ctypes"),
    "journal": (1, "pyo3"),
    "packaging": (2, "pyo3"),
    "storage": (8, "pyo3"),
    "language": (2, "pyo3"),
}
MANIFEST_ENV = "TALYX_DEVELOPER_NATIVE_BUNDLE"
DIGEST_ENV = MANIFEST_ENV + "_SHA256"
GATE_ENV = MANIFEST_ENV + "_DISPOSABLE"
MANIFEST_NAME = "developer-native-bundle.json"


def runtime_target() -> dict:
    return {"system": sys.platform, "machine": platform.machine(), "pythonAbi": sys.implementation.cache_tag}


def artifact_name(domain: str) -> str:
    if domain not in DOMAINS:
        raise RuntimeError("Unknown Developer native domain")
    return f"libtalyx_developer_{domain}.so"


def domain_prefix(domain: str) -> str:
    if domain not in DOMAINS:
        raise RuntimeError("Unknown Developer native domain")
    return f"TALYX_DEVELOPER_{domain.upper()}_NATIVE"


def _hex(value, length: int) -> bool:
    return isinstance(value, str) and re.fullmatch(f"[0-9a-f]{{{length}}}", value) is not None


def _exact_file(path: Path, expected: str, *, read: bool = False):
    if not path.is_absolute() or path.is_symlink() or not _hex(expected, 64):
        raise RuntimeError("Developer native bundle requires exact regular files and SHA-256")
    before = path.stat()
    if not stat.S_ISREG(before.st_mode):
        raise RuntimeError("Developer native bundle member is not a regular file")
    with path.open("rb") as stream:
        opened = os.fstat(stream.fileno())
        identity = lambda s: (s.st_dev, s.st_ino, s.st_size, s.st_mtime_ns)
        if identity(before) != identity(opened):
            raise RuntimeError("Developer native bundle file changed before verification")
        if read:
            if before.st_size > 64 * 1024:
                raise RuntimeError("Developer native bundle manifest is too large")
            data = stream.read()
            actual = hashlib.sha256(data).hexdigest()
        else:
            data = None
            actual = hashlib.file_digest(stream, "sha256").hexdigest()
        ended = os.fstat(stream.fileno())
    after = path.stat()
    if actual != expected or not identity(before) == identity(ended) == identity(after):
        raise RuntimeError("Developer native bundle file did not match the pinned SHA-256")
    return data


def _unique_object(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise RuntimeError("Duplicate field in Developer native bundle")
        result[key] = value
    return result


@lru_cache(maxsize=1)
def native_bundle():
    raw_path, expected, gate = (os.environ.get(k) for k in (MANIFEST_ENV, DIGEST_ENV, GATE_ENV))
    if raw_path is None and expected is None and gate is None:
        return None
    if not raw_path or not expected or gate != "yes":
        raise RuntimeError("Developer native bundle requires an explicit pinned disposable manifest")
    # All-or-none: a partial override must not silently split a bundle.
    for domain in DOMAINS:
        prefix = domain_prefix(domain)
        if any(key in os.environ for key in (prefix, prefix + "_SHA256", prefix.removesuffix("_NATIVE") + "_DISPOSABLE")):
            raise RuntimeError("Developer native bundle cannot be mixed with individual domain deployment settings")
    manifest_path = Path(raw_path)
    if manifest_path.name != MANIFEST_NAME:
        raise RuntimeError("Unexpected Developer native bundle manifest filename")
    payload = _exact_file(manifest_path, expected, read=True)
    try:
        manifest = json.loads(payload, object_pairs_hook=_unique_object)
    except (ValueError, UnicodeError) as exc:
        raise RuntimeError("Invalid Developer native bundle manifest JSON") from exc
    if not isinstance(manifest, dict) or set(manifest) != {"schemaVersion", "moduleId", "source", "target", "domains"}:
        raise RuntimeError("Invalid Developer native bundle manifest shape")
    if type(manifest["schemaVersion"]) is not int or manifest["schemaVersion"] != SCHEMA_VERSION or manifest["moduleId"] != "developer":
        raise RuntimeError("Unsupported Developer native bundle schema or module")
    source = manifest["source"]
    if (not isinstance(source, dict) or set(source) != {"commit", "tree", "profile", "rustTarget"}
            or not _hex(source["commit"], 40) or not _hex(source["tree"], 40)
            or source["profile"] != "dev" or source["rustTarget"] != "x86_64-unknown-linux-gnu"):
        raise RuntimeError("Invalid Developer native bundle source pin")
    if manifest["target"] != TARGET or runtime_target() != TARGET:
        raise RuntimeError("Unqualified Developer native bundle runtime target")
    members = manifest["domains"]
    if not isinstance(members, dict) or set(members) != set(DOMAINS):
        raise RuntimeError("Developer native bundle must select all five original native domains")
    base = manifest_path.parent.resolve(strict=True)
    settings = {}
    for domain, (abi, kind) in DOMAINS.items():
        member = members[domain]
        if (not isinstance(member, dict) or set(member) != {"file", "abi", "kind", "sha256", "crateTree", "cargoLockSha256"}
                or member["file"] != artifact_name(domain) or type(member["abi"]) is not int
                or member["abi"] != abi or member["kind"] != kind
                or not _hex(member["crateTree"], 40) or not _hex(member["cargoLockSha256"], 64)):
            raise RuntimeError(f"Invalid Developer native bundle domain manifest: {domain}")
        artifact = base / member["file"]
        _exact_file(artifact, member["sha256"])
        settings[domain] = (str(artifact), member["sha256"], "yes")
    return {"source": source, "settings": settings, "manifestSha256": expected}


def domain_settings(domain: str):
    bundle = native_bundle()
    if bundle is not None:
        return bundle["settings"][domain]
    prefix = domain_prefix(domain)
    return (os.environ.get(prefix), os.environ.get(prefix + "_SHA256"),
            os.environ.get(prefix.removesuffix("_NATIVE") + "_DISPOSABLE"))


def qualify_native_bundle() -> None:
    """Observe/load every ABI before original Developer project/recovery I/O."""
    bundle = native_bundle()
    if bundle is None:
        return
    # Deferred imports keep the original loaders' standalone paths intact.
    from .documents.native_domain import native_domain
    from .documents.native_journal import native_journal
    from .native_packaging import native_packaging
    from .native_storage import native_storage
    from .language.native_state import native_language

    loaders = (native_domain, native_journal, native_packaging, native_storage, native_language)
    if any(loader() is None for loader in loaders):
        raise RuntimeError("Developer native bundle did not select every original native domain")
    logging.getLogger(__name__).info(
        "Native Developer backend bundle loaded source=%s tree=%s manifest=%s domains=%s",
        bundle["source"]["commit"], bundle["source"]["tree"], bundle["manifestSha256"],
        ",".join(f"{name}:{abi}" for name, (abi, _) in DOMAINS.items()),
    )
