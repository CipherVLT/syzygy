"""Run a plain (Qt-free) callable on the thread pool and hand its return value back."""

from __future__ import annotations

import logging
import threading
import weakref
from collections.abc import Callable
from typing import Any

from PySide6.QtCore import Signal, Slot

from syzygy.workers.base_worker import BaseWorker, WorkerSignals

logger = logging.getLogger(__name__)

# Workers currently inside run(). Weak, so the registry never keeps a worker alive.
_ACTIVE: weakref.WeakSet[FunctionWorker] = weakref.WeakSet()
_ACTIVE_LOCK = threading.Lock()


def cancel_all() -> int:
    """Cancel every running FunctionWorker (used at app shutdown); returns how many.

    Cancelling can't interrupt a subprocess already in flight, but it guarantees no result is
    emitted towards widgets that are being destroyed.
    """
    with _ACTIVE_LOCK:
        workers = list(_ACTIVE)
    for worker in workers:
        worker.cancel()
    return len(workers)


def active_count() -> int:
    with _ACTIVE_LOCK:
        return len(_ACTIVE)


class FunctionWorkerSignals(WorkerSignals):
    # (request_id, return value) – request_id lets callers discard stale results.
    result = Signal(int, object)
    # (request_id, error message)
    failed = Signal(int, str)


class FunctionWorker(BaseWorker):
    """Execute ``fn()`` off the UI thread.

    Intended for read-only queries (``repoquery``, ``flatpak list`` …) whose output is parsed by
    ``syzygy.core``. Mutations should go through ``CommandWorker`` + ``TaskDialog`` instead.

    The worker is created with ``autoDelete`` disabled: the owner keeps a Python reference until
    ``done`` is True, so the signals object can never be collected while results are in flight.
    """

    def __init__(self, fn: Callable[[], Any], *, request_id: int = 0) -> None:
        super().__init__()
        self.signals: FunctionWorkerSignals = FunctionWorkerSignals()
        self.setAutoDelete(False)
        self._fn: Callable[[], Any] | None = fn
        self.request_id = request_id
        self.done = False

    @Slot()
    def run(self) -> None:
        with _ACTIVE_LOCK:
            _ACTIVE.add(self)
        fn, self._fn = self._fn, None  # don't keep closures (e.g. package snapshots) alive
        self.signals.started.emit()
        try:
            if fn is None or self.is_cancelled:
                return  # cancelled before it started (app shutdown): emit nothing
            value = fn()
        except Exception as exc:
            logger.exception("FunctionWorker %s failed", self.request_id)
            if not self.is_cancelled:
                self.signals.failed.emit(self.request_id, str(exc))
            self._emit_error(str(exc))
        else:
            if not self.is_cancelled:
                self.signals.result.emit(self.request_id, value)
            self._emit_finished(True, "")
        finally:
            fn = None
            self.done = True
            with _ACTIVE_LOCK:
                _ACTIVE.discard(self)
