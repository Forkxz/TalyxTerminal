"""Explicit original Worker-local Agent native artifact selection.

The packaged binary is local program code, not user or provider data. The
manifest checks corruption and compatibility; it is not a signature or trust
grant. Only a trusted original program bundle may be installed by its owner.
"""
from __future__ import annotations

import hashlib
import importlib.util
import json
import platform
import sys
import sysconfig
from functools import lru_cache
from pathlib import Path

ABI = 4
MODULE = "talyx_agent_store_native"
# Every migrated domain must be available together. No partial activation.
REQUIRED = (
    "ExecutionCoordinator", "ChildExecution", "ScopedBotMap", "BotRuntime", "ProviderLeases",
    "CheckpointCopyPlan", "GraphAttempt", "GraphStream", "ModelProjection", "conversation",
    "turn", "active", "unread", "seen", "pending_business_turns", "panel_conversation",
    "list", "events", "read", "save_conversation", "event", "save_turn", "card", "state",
    "record_call", "finish_call", "calls", "sent_request", "remember_send", "approval_for",
    "approval", "decide", "consume_approval", "request_approval", "invalidate_approvals",
    "delete", "bot_entries", "bot_entry", "bot_put", "bot_line", "bot_record_line",
    "bot_routine", "bot_write_routine", "bot_schedules", "bot_routines", "bot_recent_posts",
    "bot_message", "bot_due_run", "bot_group_handoff", "bot_queue", "bot_pending_wakes",
    "bot_busy", "bot_pending", "bot_pending_result", "bot_link", "bot_waiting_notices",
    "bot_finish_rows", "bot_terminal_projection", "bot_finish_receipt", "provider_admit",
    "provider_thinking_budget", "provider_search_tools", "history_thread",
    "history_record_branch", "history_boundary", "history_cards_at", "history_dirty",
    "history_trim", "history_copy_answer", "history_copy_child", "child_read", "child_store",
    "child_detail", "child_details", "child_delete", "catalog_connection", "catalog_model",
    "catalog_put_connection", "catalog_put_model", "catalog_delete_model",
    "catalog_delete_connection", "catalog_models", "catalog_connections", "catalog_profiles",
    "catalog_profile", "catalog_price", "catalog_known", "catalog_matching",
    "catalog_read_test", "catalog_save_test", "catalog_invalidate_tests", "knowledge_folders",
    "knowledge_bind", "knowledge_unbind", "knowledge_access", "reference_read",
    "usage_settings", "usage_group_configure", "usage_group_delete", "usage_group_ensure",
    "usage_request_insert", "usage_request_finish", "usage_request_unknown",
    "usage_request_reject", "prefs_overrides", "prefs_global", "prefs_write_override",
    "prefs_write_global", "completion_pending", "completion_record", "completion_groups",
    "completion_consume", "review_sync", "review_decisions", "previous_call",
    "model_process_card", "model_thinking_card", "reviewed_receipt",
    "memory_read", "memory_save", "memory_change", "memory_search", "memory_list", "memory_edit",
    "memory_undo_prepare", "memory_undo_apply", "memory_common", "memory_forget_bot",
    "experience_parse", "experience_merge_metadata", "experience_render", "experience_ledger_count",
    "experience_summary_cache", "experience_cached_summary", "experience_backup_order",
    "attachment_read", "attachment_upload_read", "attachment_write", "attachment_chunk_prepare",
    "attachment_chunk_validate", "attachment_chunk_commit", "attachment_finish_prepare",
    "attachment_remove_prepare", "attachment_remove", "change_keep", "change_add",
    "change_record_file", "change_scan_known", "change_scan_commit", "change_forget_images",
    "change_scan_diff", "change_card", "change_image", "change_revert_rows", "change_revert_mark",
    "config_count", "config_history_bytes", "config_prune", "config_stale_models", "config_pause_routines",
    "experience_upsert_data", "experience_standing_apply", "experience_apply_consolidation",
    "routine_event_fields", "routine_resume_event", "reference_panel_targets", "reference_observed_panels",
    "reference_read_sources", "reference_link", "references_store", "compact_queue", "compact_pending",
    "compact_consume", "compact_release", "memory_card_receipt",
)

def runtime_identity():
    return {
        "implementation": sys.implementation.name,
        "cacheTag": sys.implementation.cache_tag,
        "platform": sys.platform,
        "machine": platform.machine(),
        "extensionSuffix": sysconfig.get_config_var("EXT_SUFFIX"),
    }

def file_sha256(path):
    with Path(path).open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()

def verify_manifest(directory):
    directory = Path(directory)
    metadata = directory / "manifest.json"
    if directory.is_symlink() or metadata.is_symlink() or not metadata.is_file():
        raise RuntimeError("Agent native bundle manifest is missing or not a regular local artifact")
    if metadata.stat().st_size > 16384:
        raise RuntimeError("Agent native bundle manifest too large")
    value = json.loads(metadata.read_text(encoding="utf-8"))
    runtime = runtime_identity()
    suffix = runtime["extensionSuffix"]
    if runtime["implementation"] != "cpython" or not suffix or "/" in suffix or "\\" in suffix:
        raise RuntimeError("Agent native bundle requires an explicit CPython extension ABI")
    filename = MODULE + suffix
    required = {"format", "abi", "runtime", "binary", "sha256", "sourceSha256", "capabilities"}
    if (not isinstance(value, dict) or set(value) != required
            or value["format"] != "talyx-agent-native-store"
            or value["abi"] != ABI or value["runtime"] != runtime
            or value["binary"] != filename or value["capabilities"] != list(REQUIRED)):
        raise RuntimeError("Agent native bundle compatibility mismatch")
    for key in ("sha256", "sourceSha256"):
        v = value[key]
        if not isinstance(v, str) or len(v) != 64 or any(c not in "0123456789abcdef" for c in v):
            raise RuntimeError("Agent native bundle invalid digest")
    binary = directory / filename
    if binary.is_symlink() or not binary.is_file() or file_sha256(binary) != value["sha256"]:
        raise RuntimeError("Agent native bundle binary missing or digest mismatch")
    return binary.resolve(), value

def verify_module(module, manifest):
    if getattr(module, "BUNDLE_ABI", None) != ABI or any(not callable(getattr(module, name, None)) for name in REQUIRED):
        raise RuntimeError("Agent native bundle ABI/domain exports mismatch")
    if getattr(module, "BUNDLE_SOURCE_SHA256", None) != manifest["sourceSha256"]:
        raise RuntimeError("Agent native bundle embedded source digest mismatch")

@lru_cache(maxsize=1)
def load_original_worker_bundle():
    # No environment-provided path, global sys.path lookup, download, fallback,
    # or different extension per local domain. Original Worker owns this path.
    directory = Path(__file__).resolve().parents[1] / "native" / "store"
    if directory.parent.is_symlink():
        raise RuntimeError("Agent native bundle directory cannot be redirected")
    binary, manifest = verify_manifest(directory)
    if MODULE in sys.modules:
        raise RuntimeError("Agent native extension already selected outside the original bundle")
    spec = importlib.util.spec_from_file_location(MODULE, binary)
    if spec is None or spec.loader is None:
        raise RuntimeError("Agent native bundle import specification unavailable")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    verify_module(module, manifest)
    sys.modules[MODULE] = module
    return module
