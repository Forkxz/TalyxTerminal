"""Workspaces: the open ones, the window showing each, their folders, and their saved states.

A workspace has one id, ``workspaceId``, whether it is open or saved: every call made for it names that id, and
modules keep what belongs to it under that id. Saving stores the workspace's state (its layout and panels, which the
window owns) as a snapshot with its own ``snapshotId``; opening the snapshot later opens the same workspace again.
"""

from __future__ import annotations

import asyncio
import hashlib
import itertools
import re
import shutil
from collections.abc import AsyncIterator, Awaitable, Callable
from contextlib import asynccontextmanager
from dataclasses import dataclass, field
from datetime import UTC, datetime
from pathlib import Path
from uuid import uuid4

import orjson
from talyx_sdk.errors import ContractError
from talyx_sdk.i18n import t
from talyx_sdk.recycle import recycle_directory

from .files import finish_before_cancel, write_atomic, write_json
from .platform.declarations import SavedWorkspace

# A saved workspace's state is the window's layout and panel states: generous, but bounded.
SNAPSHOT_BYTES = 4 * 1024 * 1024


def panel_modules(state: dict) -> set[str]:
    """The modules whose panels a saved state holds: the window saves each panel with kind ``module:<id>``."""
    return {panel["kind"].removeprefix("module:") for panel in state.get("panels", [])}


@dataclass(eq=False)
class NativeChartPreview:
    """One revocable, read-only Chart observer. Never a window registration."""
    workspace_id: str
    session: str = field(repr=False)
    snapshot_id: str
    revision: str
    module_valid: Callable[[], bool] = field(repr=False)
    # Observer path identity only; no new admission or Market permission.
    chart_id: str | None = None
    revoked: asyncio.Event = field(default_factory=asyncio.Event, repr=False)
    reason: str = ""

    def revoke(self, reason: str) -> None:
        if not self.revoked.is_set():
            self.reason = reason
            self.revoked.set()


@dataclass(eq=False)
class NativeWriterReservation:
    """Native candidate reservation, not an editor/window or mutation grant."""
    workspace_id: str
    session: str = field(repr=False)
    revoked: asyncio.Event = field(default_factory=asyncio.Event, repr=False)


@dataclass(eq=False)
class NativeWindowOwner:
    """Presented native workspace generation, not a module or Electron window."""
    workspace_id: str
    session: str = field(repr=False)
    snapshot_id: str
    revision: str
    generation: str = field(default_factory=lambda: uuid4().hex)
    revoked: asyncio.Event = field(default_factory=asyncio.Event, repr=False)
    sequence: int = 0


@dataclass(eq=False)
class NativeChartModuleOwner:
    workspace_id: str
    session: str = field(repr=False)
    presentation: NativeWindowOwner = field(repr=False)
    chart_id: str
    revoked: asyncio.Event = field(default_factory=asyncio.Event, repr=False)


class Workspaces:
    def __init__(self, root: Path, folders_root: Path, private_roots: tuple[Path, ...], *, storage=None):
        self.folders_root, self.private_roots = folders_root, private_roots
        self.path = root / "workspaces.json"
        self.snapshots = root / "snapshots"
        self.storage=storage.bind(root) if storage is not None else None
        self.opened: dict[str, dict] = {}
        self.folders: dict[str, str] = {}
        self.copy_names: dict[str, str] = {}
        self.closing: set[str] = set()
        # Observer admission is distinct from Electron's shown-window registry.
        self.native_chart_previews: dict[str, NativeChartPreview] = {}
        self.native_writer_reservations: dict[str, NativeWriterReservation] = {}
        self.native_window_owners: dict[str, NativeWindowOwner] = {}
        self.native_chart_module_owners: dict[str, NativeChartModuleOwner] = {}
        self.chart_window_streams: dict[str, set[object]] = {}
        self.sessions: dict[str, dict] = {}       # window session -> {workspaceId, moduleInstances, unsaved}
        self._shown_events: dict[str, set[asyncio.Event]] = {}
        self.listeners: set[asyncio.Queue] = set()
        self.change_listeners: set[asyncio.Queue] = set()
        self._rollback_history: dict[str, tuple[str, dict | None, str, str | None]] = {}
        self.lock = asyncio.Lock()
        self.persisting = asyncio.Lock()
        raw=self.storage.index() if self.storage is not None else self.path.read_bytes() if self.path.exists() else None
        if raw is not None:
            state = orjson.loads(raw)
            self.opened, self.folders = state["opened"], state["folders"]

    async def persist(self) -> None:
        """The index as it is now, written off the event loop; a later write always lands after an earlier one."""
        data = orjson.dumps({"opened": self.opened, "folders": self.folders})
        async with self.persisting:
            if self.storage is not None:
                await finish_before_cancel(asyncio.to_thread(self.storage.replace_index,data))
            else:
                await finish_before_cancel(asyncio.to_thread(write_atomic, self.path, data))

    def require(self, workspace_id: str) -> dict:
        if workspace_id not in self.opened or workspace_id in self.closing:
            raise ContractError("target_gone", t("Workspace {workspace_id} is not open", workspace_id=workspace_id))
        return self.opened[workspace_id]

    def is_open(self, workspace_id: str) -> bool:
        return workspace_id in self.opened and workspace_id not in self.closing

    def knows(self, workspace_id: str) -> bool:
        """True if ``workspace_id`` is currently open, being copied, or corresponds to a saved workspace."""
        if self.is_open(workspace_id) or workspace_id in self.copy_names.values():
            return True
        return any(item["workspaceId"] == workspace_id for item in self._all())

    # ── changes ──────────────────────────────────────────────────────────

    def publish(self, change: dict | None, *, track_delivery: bool = False) -> list[asyncio.Event]:
        """A workspace opened, closed or was copied (``None``: only what a window shows changed)."""
        for queue in self.listeners:
            queue.put_nowait(change)
        acks: list[asyncio.Event] = []
        if change is not None:
            for queue in self.change_listeners:
                ack = asyncio.Event() if track_delivery else None
                if ack is not None:
                    acks.append(ack)
                queue.put_nowait((change, ack))
        return acks

    async def changes(self) -> AsyncIterator[dict]:
        queue: asyncio.Queue = asyncio.Queue()
        self.change_listeners.add(queue)
        try:
            while True:
                change, ack = await queue.get()
                try:
                    yield change
                finally:
                    if ack is not None:
                        ack.set()
        finally:
            self.change_listeners.discard(queue)
            while not queue.empty():
                _, pending_ack = queue.get_nowait()
                if pending_ack is not None:
                    pending_ack.set()

    async def windows(self) -> AsyncIterator[dict]:
        """Every open workspace with the window showing it: now, then again whenever anything about that changes."""
        queue: asyncio.Queue = asyncio.Queue()
        self.listeners.add(queue)
        try:
            while True:
                yield {"workspaces": self.shown()}
                await queue.get()
                while not queue.empty():
                    queue.get_nowait()
        finally:
            self.listeners.discard(queue)

    # ── opening and closing ──────────────────────────────────────────────

    async def open(self, args: dict) -> dict:
        """A new workspace, an open one again (``workspaceId``), or a saved one (``snapshotId``: the workspace it is
        a saved state of opens again under its own id)."""
        snapshot_id = args.get("snapshotId")
        workspace_id = args.get("workspaceId")
        if snapshot_id is not None:
            saved = await self.load(snapshot_id)
            workspace_id = saved["workspaceId"]
            args = {"name": saved["name"], **args}
        elif workspace_id and workspace_id not in self.opened and "snapshotId" not in args:
            saved = await self._saved_for(workspace_id)
            if saved is not None:
                args = {"name": saved["name"], "snapshotId": saved["snapshotId"], **args}
        workspace_id = workspace_id or uuid4().hex
        if workspace_id in self.closing:
            raise ContractError("unavailable", t("The workspace is closing"))
        opened = workspace_id not in self.opened
        record = self.opened.setdefault(workspace_id, {"workspaceId": workspace_id, "name": None,
                                                      "snapshotId": None, "presentation": None})
        if any(key in args and args[key] != record.get(key) for key in ("name", "snapshotId", "presentation")):
            self.revoke_native_chart_preview(workspace_id, "Workspace presentation changed")
        record.update({key: args[key] for key in ("name", "snapshotId", "presentation") if key in args})
        await self.persist()
        if opened:
            self.publish({"kind": "opened", "workspaceId": workspace_id})
        else:
            self.publish(None)
        return self._open_record(workspace_id, record)

    def _open_record(self, workspace_id: str, record: dict) -> dict:
        session = self.window_of(workspace_id)
        unsaved_state = self.sessions[session].get("unsaved") if session is not None else None
        if unsaved_state is None:
            presentation = record.get("presentation")
            if (
                isinstance(presentation, dict)
                and isinstance(presentation.get("changes"), int)
                and isinstance(presentation.get("savedChanges"), int)
            ):
                unsaved_state = presentation["changes"] != presentation["savedChanges"]
        return {**record, "hasWindow": session is not None, "unsaved": unsaved_state}

    def open_record(self, workspace_id: str) -> dict:
        return self._open_record(workspace_id, self.require(workspace_id))

    def list_open(self) -> list[dict]:
        return [self._open_record(key, record) for key, record in self.opened.items() if key not in self.closing]

    async def reorder(self, workspace_ids: list[str]) -> list[dict]:
        """Reorder open workspaces according to ``workspace_ids``, keeping unlisted open workspaces in relative order."""
        async with self.lock:
            ordered: dict[str, dict] = {}
            for workspace_id in workspace_ids:
                if workspace_id in self.opened and workspace_id not in ordered:
                    ordered[workspace_id] = self.opened[workspace_id]
            for workspace_id, record in self.opened.items():
                if workspace_id not in ordered:
                    ordered[workspace_id] = record
            if list(ordered.keys()) != list(self.opened.keys()):
                self.opened = ordered
                await self.persist()
                self.publish(None)
        return self.list_open()

    async def closed(self, workspace_id: str) -> None:
        self.revoke_native_chart_preview(workspace_id, "Workspace closed")
        self.opened.pop(workspace_id, None)
        self.closing.discard(workspace_id)
        for session, value in list(self.sessions.items()):
            if value["workspaceId"] == workspace_id:
                del self.sessions[session]
        self._wake_shown(workspace_id)
        await self.persist()
        acks = self.publish({"kind": "closed", "workspaceId": workspace_id}, track_delivery=True)
        if acks:
            try:
                await asyncio.wait_for(asyncio.gather(*(ack.wait() for ack in acks)), 1.0)
            except TimeoutError:
                pass

    # ── which window shows which workspace ───────────────────────────────

    def _wake_shown(self, workspace_id: str) -> None:
        for event in list(self._shown_events.get(workspace_id, ())):
            event.set()

    def show(
        self,
        session: str,
        workspace_id: str,
        module_instances: dict[str, int],
        unsaved: bool | None = None,
    ) -> None:
        self.require(workspace_id)
        self.revoke_native_chart_preview(workspace_id, "Another TALYX window owns this workspace")
        self.sessions.pop(session, None)
        self.sessions[session] = {
            "workspaceId": workspace_id,
            "moduleInstances": dict(module_instances),
            "unsaved": unsaved,
        }
        self._wake_shown(workspace_id)
        self.publish(None)

    async def wait_shown(
        self,
        workspace_id: str,
        timeout: float,
        *,
        exclude_session: str | None = None,
    ) -> str:
        loop = asyncio.get_running_loop()
        deadline = loop.time() + timeout
        while True:
            self.require(workspace_id)
            current = self.window_of(workspace_id, exclude_session=exclude_session)
            if current is not None:
                return current
            remaining = deadline - loop.time()
            if remaining <= 0:
                raise TimeoutError
            event = asyncio.Event()
            waiters = self._shown_events.setdefault(workspace_id, set())
            waiters.add(event)
            try:
                await asyncio.wait_for(event.wait(), remaining)
            finally:
                waiters.discard(event)
                if not waiters:
                    self._shown_events.pop(workspace_id, None)

    def window_closed(self, session: str) -> None:
        for module in list(self.native_chart_module_owners.values()):
            if module.session == session:
                module.revoked.set()
        for owner in list(self.native_window_owners.values()):
            if owner.session == session:
                owner.revoked.set()
        for reservation in list(self.native_writer_reservations.values()):
            if reservation.session == session:
                reservation.revoked.set()
        for lease in list(self.native_chart_previews.values()):
            if lease.session == session:
                lease.revoke("Preview bridge disconnected")
        if self.sessions.pop(session, None) is not None:
            self.publish(None)

    def session_workspace(self, session: str) -> str | None:
        return (self.sessions.get(session) or {}).get("workspaceId")

    def window_of(self, workspace_id: str, *, exclude_session: str | None = None) -> str | None:
        return next(
            (
                session
                for session, value in reversed(self.sessions.items())
                if value["workspaceId"] == workspace_id and session != exclude_session
            ),
            None,
        )

    def shown(self) -> list[dict]:
        result = []
        for workspace_id, record in self.opened.items():
            if workspace_id in self.closing:
                continue
            session = self.window_of(workspace_id)
            result.append({"workspaceId": workspace_id, "name": record["name"], "snapshotId": record["snapshotId"],
                           "sessionId": session,
                           "moduleInstances": self.sessions[session]["moduleInstances"] if session else {}})
        return result

    # ── native Chart observer admission (Host event-loop transaction) ──

    async def acquire_native_chart_preview(self, workspace_id: str, session: str, snapshot_id: str,
                                           revision: str, module_valid: Callable[[], bool],
                                           *, chart_id: str | None = None) -> NativeChartPreview:
        """Read snapshot under the same lock as save/rename; no await between final
        window/module checks and reservation. Existing window admissions never wait
        for or fail because of an observer. Revoked generations cannot be reused."""
        async with self.lock:
            saved = await self.load(snapshot_id)
            record = self.open_record(workspace_id)
            if (saved["workspaceId"] != workspace_id or saved["revision"] != revision
                    or record["snapshotId"] != snapshot_id):
                raise ContractError("conflict", t("The saved workspace changed since it was read"))
            if not module_valid():
                raise ContractError("unavailable", "Preview bridge or Chart module changed")
            previous = self.native_chart_previews.get(workspace_id)
            module = self.native_chart_module_owners.get(workspace_id)
            if module is not None and not module.revoked.is_set():
                raise ContractError("conflict", "Native Chart module is owned")
            writer = self.native_writer_reservations.get(workspace_id)
            if writer is not None and not writer.revoked.is_set():
                raise ContractError("conflict", "A native writer candidate is reserved")
            if (record["hasWindow"] or record["unsaved"] is True or self.chart_window_streams.get(workspace_id)
                    or (previous is not None and not previous.revoked.is_set())):
                raise ContractError("conflict", "Another window or native Chart preview is active")
            lease = NativeChartPreview(workspace_id, session, snapshot_id, revision, module_valid, chart_id=chart_id)
            self.native_chart_previews[workspace_id] = lease
            return lease

    def revoke_native_chart_preview(self, workspace_id: str, reason: str) -> None:
        if (module := self.native_chart_module_owners.get(workspace_id)) is not None:
            module.revoked.set()
        if (owner := self.native_window_owners.get(workspace_id)) is not None:
            owner.revoked.set()
        # Ordinary workspace changes invalidate both independent reservations.
        if (reservation := self.native_writer_reservations.get(workspace_id)) is not None:
            reservation.revoked.set()
        if (lease := self.native_chart_previews.get(workspace_id)) is not None:
            lease.revoke(reason)

    def invalidate_native_chart_modules(self) -> None:
        for module in self.native_chart_module_owners.values():
            module.revoked.set()
        for owner in self.native_window_owners.values():
            owner.revoked.set()
        # A module generation change invalidates native writer candidates.
        for reservation in self.native_writer_reservations.values():
            reservation.revoked.set()
        for lease in list(self.native_chart_previews.values()):
            if not lease.module_valid():
                lease.revoke("Preview bridge or Chart module changed")

    def release_native_window_owner(self, owner: NativeWindowOwner) -> None:
        module = self.native_chart_module_owners.get(owner.workspace_id)
        if module is not None and module.presentation is owner:
            module.revoked.set()
        owner.revoked.set()
        if self.native_window_owners.get(owner.workspace_id) is owner:
            del self.native_window_owners[owner.workspace_id]

    def release_native_chart_preview(self, lease: NativeChartPreview) -> None:
        lease.revoke("Preview closed")
        if self.native_chart_previews.get(lease.workspace_id) is lease:
            del self.native_chart_previews[lease.workspace_id]

    def begin_chart_window_stream(self, workspace_id: str) -> object:
        """An ordinary Electron/Chart stream wins immediately, even before shown."""
        token = object()
        self.chart_window_streams.setdefault(workspace_id, set()).add(token)
        self.revoke_native_chart_preview(workspace_id, "Another TALYX Chart stream is opening")
        return token

    def end_chart_window_stream(self, workspace_id: str, token: object) -> None:
        streams = self.chart_window_streams.get(workspace_id)
        if streams is not None:
            streams.discard(token)
            if not streams:
                del self.chart_window_streams[workspace_id]

    # ── folders ──────────────────────────────────────────────────────────

    def _new_folder(self, name: str | None) -> Path:
        name = re.sub(r'[<>:"/\\|?*\x00-\x1f]', "_", name or "Workspace").strip(" .")[:80]
        return (self.folders_root / f"{name}-{uuid4().hex[:12]}").resolve()

    def own_folder(self, workspace_id: str) -> Path | None:
        """The folder TALYX made for the workspace, if it has one; a folder the user bound is the user's."""
        value = self.folders.get(workspace_id)
        return Path(value) if value is not None and Path(value).parent == self.folders_root.resolve() else None

    async def folder(self, workspace_id: str) -> dict:
        async with self.lock:
            if workspace_id not in self.folders:
                path = self._new_folder(self.require(workspace_id)["name"])
                await asyncio.to_thread(path.mkdir, parents=True, exist_ok=False)
                self.folders[workspace_id] = str(path)
                await self.persist()
            return {"workspaceId": workspace_id, "path": self.folders[workspace_id]}

    async def copy_folder(self, source_id: str, copy_id: str, name: str) -> None:
        """A copy's folder: its own copy of the folder TALYX made for the source, or the folder the user bound."""
        if source_id not in self.folders:
            return      # the source never used a folder: the copy gets its own when first asked
        target = self.folders[source_id]
        if (own := self.own_folder(source_id)) is not None:
            if not own.is_dir():
                return  # the user removed it: nothing to copy, the copy gets its own folder when first asked
            target = self._new_folder(name)
            try:
                await finish_before_cancel(asyncio.to_thread(shutil.copytree, own, target))
            except BaseException:
                if target.exists():
                    await finish_before_cancel(asyncio.to_thread(shutil.rmtree, target))
                raise
        async with self.lock:
            self.folders[copy_id] = str(target)
            await self.persist()

    async def folder_preview(self, workspace_id: str) -> list[str]:
        """The folder deleting the workspace moves to the Recycle Bin: the one TALYX made for it."""
        own = self.own_folder(workspace_id)
        if own is None or not own.is_dir():
            return []
        files = await asyncio.to_thread(lambda: sum(1 for item in own.rglob("*") if item.is_file()))
        if files == 0:
            return []
        if files == 1:
            return [t("Workspace folder (1 file)")]
        return [t("Workspace folder ({count} files)", count=files)]

    async def discard_folder(self, workspace_id: str, *, rollback_copy: bool = False) -> None:
        """A deleted workspace's folder: the one TALYX made goes to the Recycle Bin, one the user bound stays."""
        own = self.own_folder(workspace_id)
        if own is not None and own.is_dir():
            await asyncio.to_thread(shutil.rmtree if rollback_copy else recycle_directory, own)
        async with self.lock:
            self.folders.pop(workspace_id, None)
            await self.persist()

    def _folder_in_use(self, path: Path) -> bool:
        target = path.resolve()
        return any(Path(existing).resolve() == target for existing in self.folders.values())

    @staticmethod
    def _remove_empty_dir(path: Path) -> None:
        try:
            path.rmdir()
        except OSError:
            pass

    async def set_folder(self, workspace_id: str, value: str | None) -> dict:
        self.require(workspace_id)
        if value is None:
            async with self.lock:
                old_own = self.own_folder(workspace_id)
                self.folders.pop(workspace_id, None)
            result = await self.folder(workspace_id)
            async with self.lock:
                can_remove = old_own is not None and not self._folder_in_use(old_own)
            if can_remove and old_own is not None:
                await asyncio.to_thread(self._remove_empty_dir, old_own)
            return result
        path = Path(value)
        if not path.is_absolute() or not path.is_dir():
            raise ContractError("invalid_input", t("Choose an existing folder"))
        path = path.resolve(strict=True)
        # The folders TALYX makes for workspaces are its own too: deleting their workspace recycles them.
        if any(path.is_relative_to(root) or root.is_relative_to(path)
               for root in (*self.private_roots, self.folders_root.resolve())):
            raise ContractError("permission_denied", t("TALYX's own data folders cannot be a workspace folder"))
        async with self.lock:
            old_own = self.own_folder(workspace_id)
            self.folders[workspace_id] = str(path)
            await self.persist()
            can_remove = old_own is not None and not self._folder_in_use(old_own)
        if can_remove and old_own is not None:
            await asyncio.to_thread(self._remove_empty_dir, old_own)
        return {"workspaceId": workspace_id, "path": str(path)}

    # ── saved states ─────────────────────────────────────────────────────

    def _snapshot_path(self, snapshot_id: str) -> Path:
        if not re.fullmatch(r"[0-9a-f]{32}", snapshot_id):
            raise ContractError("not_found", t("No saved workspace {snapshot_id}", snapshot_id=snapshot_id))
        return self.snapshots / f"{snapshot_id}.json"

    def _read(self, path: Path) -> dict:
        try:
            record = orjson.loads(self._snapshot_bytes(path))
            SavedWorkspace.model_validate(record, strict=True)
            if record["snapshotId"] != path.stem:
                raise ValueError("snapshot ID does not match its file")
            return record
        except FileNotFoundError as exc:
            raise ContractError("not_found", t("No saved workspace {stem}", stem=path.stem)) from exc
        except (OSError, ValueError) as exc:
            raise ContractError("workspace_corrupt", t("The saved workspace {stem} cannot be read: {exc}", stem=path.stem, exc=exc)) from exc

    def _snapshot_bytes(self,path):
        return self.storage.snapshot(path) if self.storage is not None else path.read_bytes()

    def _all(self, unreadable: list[str] | None = None) -> list[dict]:
        if self.storage is not None:
            paths=[self.snapshots/name for name in self.storage.names()]
        elif not self.snapshots.exists():
            return []
        else:
            paths=sorted(self.snapshots.glob("*.json"))
        records = []
        for path in paths:
            try:
                records.append(self._read(path))
            except ContractError as exc:
                if exc.code != "not_found" and unreadable is not None:
                    unreadable.append(path.name)
        return records

    async def load(self, snapshot_id: str) -> dict:
        return await asyncio.to_thread(self._read, self._snapshot_path(snapshot_id))

    async def list_saved(self) -> dict:
        unreadable = []
        saved = await asyncio.to_thread(self._all, unreadable)
        summaries = [{key: item[key] for key in ("snapshotId", "workspaceId", "name", "savedAt", "revision", "summary")}
                for item in sorted(saved, key=lambda item: item["savedAt"], reverse=True)]
        return {"saved": summaries, "unreadable": unreadable}

    async def save(self, args: dict, workspace_id: str | None, *, layout_only: Callable[[dict], dict] | None = None, layout_verify: Callable[[dict], None] | None = None, scoped_snapshot: Callable[[dict], dict] | None = None) -> dict:
        """Save a workspace's state under its name: a new snapshot, or (``snapshotId`` with ``expectedRevision``)
        over an existing one. Names are unique. The snapshot is the workspace's and the workspace opens from it. A
        workspace has one saved state."""
        if layout_only is not None and scoped_snapshot is not None:
            raise ValueError("Multiple scoped snapshot writers")
        scoped = layout_only or scoped_snapshot
        name = args["name"].strip()
        if not name:
            raise ContractError("invalid_input", t("Workspace name cannot be empty"))
        if len(orjson.dumps(args["workspace"])) > SNAPSHOT_BYTES:
            raise ContractError("too_large", t("A saved workspace is at most {value} MB", value=SNAPSHOT_BYTES // 1024 // 1024))
        async with self.lock:
            saved = await asyncio.to_thread(self._all)
            snapshot_id = args.get("snapshotId")
            previous: dict | None = None
            if snapshot_id is not None:
                current = await self.load(snapshot_id)
                if current["revision"] != args.get("expectedRevision"):
                    raise ContractError("conflict", t("The saved workspace changed since it was read"))
                workspace_id = current["workspaceId"]
                previous = current
            elif workspace_id is None:
                raise ContractError("invalid_target", t("Save a workspace from its window"))
            elif any(item["workspaceId"] == workspace_id for item in saved):
                raise ContractError("conflict", t("This workspace is saved already: save over its snapshot, or copy the workspace to save it under another name"))
            if workspace_id in self.closing:
                raise ContractError("unavailable", t("The workspace is closing"))
            same_name = [item for item in saved if item["name"].casefold() == name.casefold()
                         and item["snapshotId"] != snapshot_id]
            if name.casefold() in self.copy_names and self.copy_names[name.casefold()] != workspace_id:
                raise ContractError("already_exists", t("A workspace is being copied as {name}", name=name))
            if same_name:
                raise ContractError("already_exists", t("A saved workspace is already called {name}", name=same_name[0]['name']))
            if scoped is not None:
                # Private internal disposable scoped capture adapter, not a
                # public action/body field. Retain exact original snapshot
                # identity and original lock. No module state supplied by UI.
                if previous is None or snapshot_id is None:
                    raise ContractError("invalid_target", "Layout-only save requires exact saved snapshot")
                args = {**args, **scoped(previous)}
                if len(orjson.dumps(args["workspace"])) > SNAPSHOT_BYTES:
                    raise ContractError("too_large", "Saved layout too large")
            record = {"snapshotId": snapshot_id or uuid4().hex, "workspaceId": workspace_id,
                      "name": name, "savedAt": datetime.now(UTC).isoformat(), "summary": args.get("summary"),
                      "workspace": args["workspace"]}
            record["revision"] = hashlib.sha256(orjson.dumps(
                {key: record[key] for key in ("name", "summary", "workspace")}, option=orjson.OPT_SORT_KEYS)).hexdigest()
            previous_open_name = self.opened[workspace_id]["name"] if workspace_id in self.opened else None
            if scoped is None:
                await finish_before_cancel(self._write_snapshot(record,expected=previous))
            else:
                # The selected bounded layout-only guard has already checked
                # ordinary ownership. Atomic file replacement has no await
                # between that guard and the actual filesystem linearization.
                path = self._snapshot_path(record["snapshotId"])
                old_bytes = self._snapshot_bytes(path)
                if orjson.loads(old_bytes) != previous:
                    raise ContractError("conflict", "Exact original layout changed before replacement")
                new_bytes = orjson.dumps(record)
                self.revoke_native_chart_preview(workspace_id, "Saved layout revision changed")
                try:
                    if self.storage is not None:self.storage.replace_snapshot(path,old_bytes,new_bytes)
                    else:write_json(path, record)
                    if self._snapshot_bytes(path) != new_bytes:
                        raise RuntimeError("Exact saved layout replacement mismatch")
                    if layout_verify is not None:
                        layout_verify(record)
                except Exception as error:
                    # Before publication and while still under the original
                    # lock, compensate only our exact replacement: no await
                    # or ordinary Host callback can interleave here. Never
                    # overwrite bytes that match neither exact image.
                    observed = self._snapshot_bytes(path)
                    restored = observed == new_bytes
                    if restored:
                        if self.storage is not None:self.storage.replace_snapshot(path,new_bytes,old_bytes)
                        else:write_atomic(path, old_bytes)
                    elif observed != old_bytes:
                        raise RuntimeError("Unknown saved layout image; no rollback") from error
                    if self._snapshot_bytes(path) != old_bytes:
                        raise RuntimeError("Layout rollback not verified") from error
                    if restored:
                        raise ContractError("layout_rolled_back", "Layout save rolled back; original bytes restored") from error
                    raise ContractError("layout_not_written", "Layout save failed before replacement; original bytes unchanged") from error
                await finish_before_cancel(self.publish_saved_snapshot_metadata(record))
            self._rollback_history[record["snapshotId"]] = (record["revision"], previous, workspace_id, previous_open_name)
        return {key: record[key] for key in ("snapshotId", "workspaceId", "name", "savedAt", "revision")}

    async def snapshot_id_of(self, workspace_id: str) -> str | None:
        opened = self.opened.get(workspace_id)
        if opened is not None and opened.get("snapshotId") is not None:
            return opened["snapshotId"]
        saved = await self._saved_for(workspace_id)
        return saved["snapshotId"] if saved is not None else None

    async def rename_saved(
        self,
        snapshot_id: str,
        name: str,
        expected_revision: str | None = None,
        *,
        workspace_id: str | None = None,
    ) -> dict:
        """Rename a saved workspace in place on disk without requiring the caller to resend its layout JSON."""
        clean_name = name.strip()
        if not clean_name:
            raise ContractError("invalid_input", t("Workspace name cannot be empty"))
        async with self.lock:
            saved = await asyncio.to_thread(self._all)
            current = await self.load(snapshot_id)
            if workspace_id is not None and current["workspaceId"] != workspace_id:
                raise ContractError("invalid_input", t("Snapshot does not belong to workspace {workspace_id}", workspace_id=workspace_id))
            if expected_revision is not None and current["revision"] != expected_revision:
                raise ContractError("conflict", t("The saved workspace changed since it was read"))
            target_ws = current["workspaceId"]
            if target_ws in self.closing:
                raise ContractError("unavailable", t("The workspace is closing"))
            same_name = [
                item for item in saved
                if item["name"].casefold() == clean_name.casefold() and item["snapshotId"] != snapshot_id
            ]
            if clean_name.casefold() in self.copy_names and self.copy_names[clean_name.casefold()] != target_ws:
                raise ContractError("already_exists", t("A workspace is being copied as {name}", name=clean_name))
            if same_name:
                raise ContractError("already_exists", t("A saved workspace is already called {name}", name=same_name[0]["name"]))
            record = {
                **current,
                "name": clean_name,
                "savedAt": datetime.now(UTC).isoformat(),
            }
            record["revision"] = hashlib.sha256(orjson.dumps(
                {key: record[key] for key in ("name", "summary", "workspace")}, option=orjson.OPT_SORT_KEYS
            )).hexdigest()
            was_open = target_ws in self.opened
            await finish_before_cancel(self._write_snapshot(record,expected=current))
            if not was_open:
                self.publish({
                    "kind": "saved",
                    "workspaceId": record["workspaceId"],
                    "snapshotId": record["snapshotId"],
                    "name": record["name"],
                    "revision": record["revision"],
                    "savedAt": record["savedAt"],
                })
        return {key: record[key] for key in ("workspaceId", "snapshotId", "name", "revision", "savedAt")}

    async def rename_open(self, workspace_id: str, name: str) -> dict:
        """Update the name of an open unsaved workspace in the Host index."""
        clean_name = name.strip()
        if not clean_name:
            raise ContractError("invalid_input", t("Workspace name cannot be empty"))
        async with self.lock:
            record = self.require(workspace_id)
            record["name"] = clean_name
            presentation = record.get("presentation")
            if isinstance(presentation, dict):
                presentation["name"] = clean_name
            await self.persist()
        self.publish(None)
        return {
            "workspaceId": workspace_id,
            "snapshotId": record["snapshotId"],
            "name": clean_name,
            "revision": None,
            "savedAt": None,
        }

    async def rollback_save(self, snapshot_id: str, revision: str) -> dict:
        """Restore the previous snapshot after a failed module save, or unlink an unfinished first-save snapshot
        without deleting the workspace's folder or module data."""
        async with self.lock:
            path = self._snapshot_path(snapshot_id)
            current = await asyncio.to_thread(self._read, path)
            if current["revision"] != revision:
                raise ContractError("conflict", t("The saved workspace changed since it was read"))
            entry = self._rollback_history.get(snapshot_id)
            if entry is None or entry[0] != revision:
                raise ContractError("not_found", t("No prior saved state is available to restore"))
            self._rollback_history.pop(snapshot_id, None)
            _, previous, workspace_id, previous_open_name = entry
            if previous is not None:
                await finish_before_cancel(self._write_snapshot(previous,expected=current))
                return {
                    "snapshotId": previous["snapshotId"],
                    "revision": previous["revision"],
                    "savedAt": previous["savedAt"],
                    "name": previous["name"],
                }
            self.revoke_native_chart_preview(workspace_id, "Saved workspace rolled back")
            if self.storage is not None:
                await finish_before_cancel(asyncio.to_thread(self.storage.remove,path,self._expected_bytes(path,current)))
            else:
                await finish_before_cancel(asyncio.to_thread(path.unlink, True))
            if workspace_id in self.opened:
                self.opened[workspace_id]["snapshotId"] = None
                self.opened[workspace_id]["name"] = previous_open_name
                presentation = self.opened[workspace_id].get("presentation")
                if isinstance(presentation, dict):
                    presentation["snapshotId"] = None
                    presentation["snapshotRevision"] = None
                    presentation["lastSavedAt"] = None
                    if previous_open_name is not None:
                        presentation["name"] = previous_open_name
                await self.persist()
                self.publish({
                    "kind": "saved",
                    "workspaceId": workspace_id,
                    "snapshotId": None,
                    "name": previous_open_name,
                    "revision": None,
                    "savedAt": None,
                })
            return {
                "snapshotId": None,
                "revision": None,
                "savedAt": None,
                "name": previous_open_name,
            }

    def _expected_bytes(self,path,expected):
        try:raw=self._snapshot_bytes(path)
        except FileNotFoundError:
            if expected is None:return None
            raise ContractError("conflict",t("The saved workspace changed since it was read"))
        if expected is None or orjson.loads(raw)!=expected:
            raise ContractError("conflict",t("The saved workspace changed since it was read"))
        return raw

    async def _write_snapshot(self, record: dict, *, expected=None) -> None:
        self.revoke_native_chart_preview(record["workspaceId"], "Saved workspace revision changed")
        path=self._snapshot_path(record["snapshotId"])
        if self.storage is not None:
            raw=self._expected_bytes(path,expected)
            await asyncio.to_thread(self.storage.replace_snapshot,path,raw,orjson.dumps(record))
        else:
            await asyncio.to_thread(write_json,path,record)
        await self.publish_saved_snapshot_metadata(record)

    async def publish_saved_snapshot_metadata(self, record: dict) -> None:
        """Original publication, only after a caller's verified snapshot write."""
        if record["workspaceId"] in self.opened:
            opened_entry = self.opened[record["workspaceId"]]
            opened_entry.update(snapshotId=record["snapshotId"], name=record["name"])
            presentation = opened_entry.get("presentation")
            if isinstance(presentation, dict):
                presentation["snapshotId"] = record["snapshotId"]
                presentation["snapshotRevision"] = record["revision"]
                presentation["lastSavedAt"] = record["savedAt"]
                presentation["name"] = record["name"]
            await self.persist()
            # The window holding it follows, whichever window saved or renamed it.
            self.publish({"kind": "saved", "workspaceId": record["workspaceId"], "snapshotId": record["snapshotId"],
                          "name": record["name"], "revision": record["revision"], "savedAt": record["savedAt"]})

    async def _saved_for(self, workspace_id: str) -> dict | None:
        saved = await asyncio.to_thread(self._all)
        return next((item for item in saved if item["workspaceId"] == workspace_id), None)

    async def saved_of(self, workspace_id: str) -> dict:
        """A workspace's saved state."""
        state = await self._saved_for(workspace_id)
        if state is None:
            raise ContractError("not_found", t("Save the workspace before copying it"))
        return state

    @asynccontextmanager
    async def reserve_copy(self, source: dict, copy_id: str, name: str | None):
        async with self.lock:
            taken = self.copy_names.keys() | {item["name"].casefold() for item in await asyncio.to_thread(self._all)}
            if name is None:
                name = next(candidate for index in itertools.count(1)
                            if (candidate := f"{source['name']} copy" + (f" {index}" if index > 1 else "")).casefold()
                            not in taken)
            name = name.strip()
            if name.casefold() in taken:
                raise ContractError("already_exists", t("A saved workspace is already called {name}", name=name))
            self.copy_names[name.casefold()] = copy_id
        try:
            yield name
        finally:
            del self.copy_names[name.casefold()]

    async def delete(self, snapshot_id: str, expected_revision: str | None,
                     cleanup: Callable[[str], Awaitable[None]]) -> None:
        async with self.lock:
            path = self._snapshot_path(snapshot_id)
            current = await asyncio.to_thread(self._read, path)
            if expected_revision is not None and current["revision"] != expected_revision:
                raise ContractError("conflict", t("The saved workspace changed since it was read"))
            workspace_id = current["workspaceId"]
            if workspace_id in self.closing:
                raise ContractError("unavailable", t("The workspace is closing"))
            old_raw=self._expected_bytes(path,current) if self.storage is not None else None
            self.closing.add(workspace_id)
            self.revoke_native_chart_preview(workspace_id, "Saved workspace is closing")
        try:
            await cleanup(workspace_id)
            await self.discard_folder(workspace_id)
            if self.storage is not None:await asyncio.to_thread(self.storage.remove,path,old_raw)
            else:await asyncio.to_thread(path.unlink)
            self._rollback_history.pop(snapshot_id, None)
            await self.closed(workspace_id)
        finally:
            self.closing.discard(workspace_id)
