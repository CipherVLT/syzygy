"""FunctionWorker lifecycle (needs PySide6; skipped where it isn't installed)."""

from __future__ import annotations

import gc
import weakref

import pytest

pytest.importorskip("PySide6")

from syzygy.workers import function_worker  # noqa: E402
from syzygy.workers.function_worker import FunctionWorker  # noqa: E402


class _Payload:
    pass


def test_worker_releases_closure_after_run():
    payload = _Payload()
    ref = weakref.ref(payload)
    results = []
    worker = FunctionWorker(lambda p=payload: id(p), request_id=7)
    worker.signals.result.connect(lambda rid, value: results.append((rid, value)))
    del payload
    worker.run()  # synchronous; same thread → direct signal delivery
    gc.collect()
    assert results and results[0][0] == 7
    assert ref() is None  # the snapshot captured by the closure is no longer retained
    assert worker.done and function_worker.active_count() == 0


def test_cancelled_worker_emits_nothing():
    calls, results = [], []
    worker = FunctionWorker(lambda: calls.append(1))
    worker.signals.result.connect(lambda *a: results.append(a))
    worker.signals.failed.connect(lambda *a: results.append(a))
    worker.cancel()
    worker.run()
    assert calls == [] and results == [] and worker.done


def test_cancel_all_reaches_running_workers():
    seen = {}

    def body():
        seen["cancelled"] = function_worker.cancel_all()
        return "late"

    results = []
    worker = FunctionWorker(body)
    worker.signals.result.connect(lambda *a: results.append(a))
    worker.run()
    assert seen["cancelled"] == 1
    assert results == []  # result suppressed after cancellation (shutdown path)
