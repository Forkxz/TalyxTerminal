"""Shared ZIP archive safety primitives used by module installation and configuration migration."""

from __future__ import annotations

import re
import stat
import zipfile
from pathlib import Path
from .native_catalog import NativeCatalog, NativeCatalogUnavailable

from talyx_sdk.errors import ContractError
from talyx_sdk.i18n import t

WINDOWS_RESERVED_NAMES = frozenset({
    "CON", "PRN", "AUX", "NUL",
    *(f"COM{i}" for i in range(1, 10)),
    *(f"LPT{i}" for i in range(1, 10)),
})

_DRIVE_RE = re.compile(r"^[A-Za-z]:")


def is_zip_symlink(info: zipfile.ZipInfo) -> bool:
    """True when a ZIP entry encodes a Unix symbolic link mode."""
    mode = info.external_attr >> 16
    return stat.S_ISLNK(mode) or (mode & 0o170000) == 0o120000


def _unicode_case(member: str) -> dict | None:
    """Exact original Python Unicode casing facts, only for non-ASCII names.

    Rust owns lexical decisions; never assume its Unicode table/casefold
    matches Python's contextual lower() and uppercase stem transformation.
    Scope the facts to the original normalized relative components.
    """
    if member.isascii():
        return None
    parts = [part for part in member.replace("\\", "/").split("/") if part]
    rel = "/".join(parts)
    return {"relative": rel, "lower": rel.lower(),
            "upperStems": [part.split(".", 1)[0].rstrip(" .").upper() for part in parts]}


def _plan_error(kind: str, member: str, error_code: str) -> None:
    if kind == "outside":
        raise ContractError(error_code, t("The archive writes outside its folder: {member}", member=member))
    if kind == "invalid-name":
        raise ContractError(error_code, t("The archive contains an invalid filename: {member}", member=member))
    if kind == "empty-path":
        raise ContractError(error_code, t("The archive contains an empty path entry."))
    if kind == "reserved":
        raise ContractError(error_code, t("The archive contains a reserved Windows filename: {member}", member=member))
    if kind == "symlink":
        raise ContractError(error_code, t("The archive contains a symbolic link, which is not allowed: {member}", member=member))
    if kind == "duplicate":
        raise ContractError(error_code, t("The archive contains a duplicate path entry: {member}", member=member))
    if kind == "case-collision":
        raise ContractError(error_code, t("The archive contains paths that collide on case-insensitive filesystems: {member}", member=member))
    raise NativeCatalogUnavailable()


def _resolved_target(member: str, parts: list[str], destination: Path, error_code: str) -> Path:
    target = (destination / Path(*parts)).resolve()
    if not target.is_relative_to(destination.resolve()):
        raise ContractError(error_code, t("The archive writes outside its folder: {member}", member=member))
    return target


def _native_target(member: str, rel: str, destination: Path, error_code: str) -> Path:
    # Defense in depth: an admitted native plan cannot supply its own path
    # or bypass the original final Python lexical/physical containment.
    # This is an independent extraction admission check, never fallback
    # for native refusal or an incomplete result.
    expected, target = validate_zip_member_path(member, destination, error_code=error_code)
    if rel != expected:
        raise NativeCatalogUnavailable()
    return target


def validate_zip_member_path(
    member: str,
    destination: Path,
    *,
    error_code: str = "invalid_input",
    native: NativeCatalog | None = None,
) -> tuple[str, Path]:
    """Validate a ZIP member path against traversal, drive/root paths, ADS, trailing dots/spaces, and reserved names."""
    if native is not None:
        plan = native.zip_member(member, _unicode_case(member))
        if plan["kind"] != "ok":
            _plan_error(plan["kind"], member, error_code)
        return plan["relative"], _native_target(member, plan["relative"], destination, error_code)
    normalized = member.replace("\\", "/")
    if not normalized or normalized.startswith("/") or _DRIVE_RE.match(normalized):
        raise ContractError(error_code, t("The archive writes outside its folder: {member}", member=member))
    if "\x00" in normalized or ":" in normalized:
        raise ContractError(error_code, t("The archive contains an invalid filename: {member}", member=member))
    parts = [part for part in normalized.split("/") if part]
    if not parts:
        raise ContractError(error_code, t("The archive contains an empty path entry."))
    for part in parts:
        if part in (".", ".."):
            raise ContractError(error_code, t("The archive writes outside its folder: {member}", member=member))
        if part.endswith((" ", ".")):
            raise ContractError(error_code, t("The archive contains an invalid filename: {member}", member=member))
        stem = part.split(".", 1)[0].rstrip(" .").upper()
        if stem in WINDOWS_RESERVED_NAMES:
            raise ContractError(
                error_code,
                t("The archive contains a reserved Windows filename: {member}", member=member),
            )
    rel_posix = "/".join(parts)
    return rel_posix, _resolved_target(member, parts, destination, error_code)


def _scan_native(infos, destination: Path, max_files: int, error_code: str,
                 too_many_files_message: str | None, native: NativeCatalog):
    count = len(infos)
    # Do not serialize a too-large inventory; the exact count plan decides
    # the original count diagnostic before looking at any entry.
    entries = [] if count > max_files else [
        {"member": info.filename, "case": _unicode_case(info.filename),
         "externalAttr": info.external_attr, "fileSize": info.file_size,
         "directory": info.is_dir()} for info in infos
    ]
    result = native.zip_scan(count, max_files, entries)
    if result["kind"] == "too-many":
        msg = too_many_files_message or t("The archive contains too many files (maximum {limit}).", limit=max_files)
        raise ContractError(error_code, msg)
    validated = []
    seen_lower = {}
    for plan in result["plans"]:
        info = infos[plan["index"]]
        kind = plan["kind"]
        if kind in ("ok", "duplicate", "case-collision", "skip") and is_zip_symlink(info):
            # Defensive actual-archive admission, not a new native path.
            raise NativeCatalogUnavailable()
        if kind == "skip":
            if info.filename.replace("\\", "/").rstrip("/"):
                raise NativeCatalogUnavailable()
            continue
        if kind in ("ok", "duplicate", "case-collision"):
            rel = plan["relative"]
            # Exactly original order: physical containment for this entry
            # is checked BEFORE its duplicate/case-collision diagnostic.
            target = _native_target(info.filename, rel, destination, error_code)
            lowered = rel.lower()
            previous = seen_lower.get(lowered)
            expected_kind = ("ok" if previous is None else
                             "duplicate" if previous == rel else "case-collision")
            if kind != expected_kind:
                raise NativeCatalogUnavailable()
            if kind == "ok":
                seen_lower[lowered] = rel
                validated.append((info, rel, target))
                continue
        _plan_error(kind, info.filename, error_code)
    # A native response cannot omit a declared size or choose a different
    # file count/size. Original Python later enforces both limits and actual
    # streamed extracted bytes; this is metadata-only independent checking.
    declared_total = sum(max(0, info.file_size) for info, _, _ in validated if not info.is_dir())
    if result["declaredTotal"] != declared_total:
        raise NativeCatalogUnavailable()
    return validated


def scan_zip_entries(
    archive: zipfile.ZipFile,
    destination: Path,
    *,
    max_files: int,
    error_code: str = "invalid_input",
    too_many_files_message: str | None = None,
    native: NativeCatalog | None = None,
) -> list[tuple[zipfile.ZipInfo, str, Path]]:
    """Validate every entry in ``archive`` for count limit, symlinks, safe paths, duplicates, and case collisions."""
    infos = archive.infolist()
    if native is not None:
        return _scan_native(infos, destination, max_files, error_code, too_many_files_message, native)
    if len(infos) > max_files:
        msg = too_many_files_message or t("The archive contains too many files (maximum {limit}).", limit=max_files)
        raise ContractError(error_code, msg)

    seen_lower: dict[str, str] = {}
    validated: list[tuple[zipfile.ZipInfo, str, Path]] = []
    for info in infos:
        if is_zip_symlink(info):
            raise ContractError(
                error_code,
                t("The archive contains a symbolic link, which is not allowed: {member}", member=info.filename),
            )
        raw_stripped = info.filename.replace("\\", "/").rstrip("/")
        if not raw_stripped:
            continue
        rel_posix, target = validate_zip_member_path(info.filename, destination, error_code=error_code)
        lowered = rel_posix.lower()
        previous = seen_lower.get(lowered)
        if previous is not None:
            if previous == rel_posix:
                raise ContractError(
                    error_code,
                    t("The archive contains a duplicate path entry: {member}", member=info.filename),
                )
            raise ContractError(
                error_code,
                t(
                    "The archive contains paths that collide on case-insensitive filesystems: {member}",
                    member=info.filename,
                ),
            )
        seen_lower[lowered] = rel_posix
        validated.append((info, rel_posix, target))
    return validated
