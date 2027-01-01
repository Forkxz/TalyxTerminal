"""Shared strict handshake for the native Chart module operation preflight.
No generic capability invocation or mutation authority is provided.
"""
from dataclasses import dataclass, field
from typing import Literal
from pydantic import BaseModel, ConfigDict, Field
from .errors import ContractError


class NativeModuleClaim(BaseModel):
    model_config = ConfigDict(strict=True, extra="forbid")
    ownerGeneration: str = Field(pattern=r"^[a-f0-9]{32}$")
    chartId: str = Field(pattern=r"^[A-Za-z0-9_-]{1,160}$")
    chartRevision: int = Field(ge=0, lt=2**53)


class NativeModuleOperation(BaseModel):
    model_config = ConfigDict(strict=True, extra="forbid")
    generation: str = Field(pattern=r"^[a-f0-9]{32}$")
    sequence: int = Field(ge=1, le=512)
    op: Literal["prepare", "commit", "cancel"]
    operationId: str = Field(pattern=r"^[a-f0-9]{32}$")
    action: Literal["read_chart", "write_chart"]
    chartRevision: int = Field(ge=0, lt=2**53)
    confirmed: bool | None = None


@dataclass
class NativeOperationFence:
    """One connection epoch, one outstanding intent, bounded anti-replay history."""
    generation: str
    revision: int
    sequence: int = 0
    prepared: tuple[str, str] | None = None
    seen: set[str] = field(default_factory=set)

    def apply(self, value: NativeModuleOperation) -> dict:
        def refused():
            raise ContractError("permission_denied", "Native module operation fence refused")
        if (value.generation != self.generation or value.sequence != self.sequence + 1
                or value.chartRevision != self.revision):
            refused()
        identity = (value.operationId, value.action)
        if value.op == "prepare":
            if value.confirmed is not None or self.prepared is not None or value.operationId in self.seen:
                refused()
            self.prepared = identity
            self.seen.add(value.operationId)
        else:
            if self.prepared != identity:
                refused()
            if value.op == "commit":
                # No write implementation exists. This is not a writer grant.
                if value.confirmed is not True or value.action != "read_chart":
                    refused()
            elif value.confirmed is not None:
                refused()
            self.prepared = None
        self.sequence = value.sequence
        return {**value.model_dump(exclude_none=True), "writeAuthorized": False}
