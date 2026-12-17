"""Per-key request coalescing (pure Python, no Qt) – bounds background work per data source.

Without this, every refresh/broadcast started another worker even while an identical query was
still running (e.g. several ``rpm -qa`` + ``dnf repoquery`` loads after back-to-back
transactions). With it, each key has at most **one in-flight and one pending** request; a newer
submission replaces an older pending one, so the work done is always "current + the latest".
"""

from __future__ import annotations

from typing import Generic, TypeVar

T = TypeVar("T")


class QueryCoalescer(Generic[T]):
    def __init__(self) -> None:
        self._inflight: set[str] = set()
        self._pending: dict[str, T] = {}

    def submit(self, key: str, item: T) -> bool:
        """Return True if the caller should start ``item`` now, False if it was queued."""
        if key in self._inflight:
            self._pending[key] = item  # replaces any older pending request
            return False
        self._inflight.add(key)
        return True

    def complete(self, key: str) -> T | None:
        """Mark the in-flight request for ``key`` finished.

        Returns the pending item that should be started next (the key stays in flight), or
        None when nothing is waiting.
        """
        if key in self._pending:
            return self._pending.pop(key)
        self._inflight.discard(key)
        return None

    def is_busy(self, key: str) -> bool:
        return key in self._inflight

    def has_pending(self, key: str) -> bool:
        return key in self._pending

    def clear(self) -> None:
        self._inflight.clear()
        self._pending.clear()
