"""Resource handling that doesn't need Qt: TTL caches and per-key query coalescing."""

from __future__ import annotations

import threading
import time

from syzygy.core import dnf
from syzygy.workers.coalescer import QueryCoalescer


def test_ttl_cache_expires_and_clears():
    calls = []

    @dnf.ttl_cache(0.05)
    def fetch() -> int:
        calls.append(1)
        return len(calls)

    assert fetch() == 1 and fetch() == 1  # cached
    time.sleep(0.06)
    assert fetch() == 2  # expired → recomputed (external dnf changes become visible)
    fetch.cache_clear()  # type: ignore[attr-defined]
    assert fetch() == 3


def test_ttl_cache_single_flight_under_concurrency():
    calls = []

    @dnf.ttl_cache(60)
    def slow() -> str:
        calls.append(1)
        time.sleep(0.05)
        return "value"

    threads = [threading.Thread(target=slow) for _ in range(8)]
    for t in threads:
        t.start()
    for t in threads:
        t.join()
    assert len(calls) == 1  # one rpm -qa, not eight


def test_installed_caches_keep_cache_clear_api():
    # invalidate_caches() is called after every transaction; it must keep working.
    assert callable(dnf.get_installed_names.cache_clear)  # type: ignore[attr-defined]
    assert callable(dnf.get_installed_flatpak_ids.cache_clear)  # type: ignore[attr-defined]
    dnf.invalidate_caches()


def test_coalescer_bounds_work_per_key():
    c: QueryCoalescer[str] = QueryCoalescer()
    assert c.submit("installed", "load-1") is True  # start now
    assert c.submit("installed", "load-2") is False  # queued
    assert c.submit("installed", "load-3") is False  # replaces load-2
    assert c.submit("updates", "check") is True  # other keys are independent
    assert c.complete("installed") == "load-3"  # only the newest pending runs next
    assert c.is_busy("installed") and not c.has_pending("installed")
    assert c.complete("installed") is None
    assert not c.is_busy("installed")
    assert c.complete("updates") is None and not c.is_busy("updates")


def test_coalescer_clear():
    c: QueryCoalescer[int] = QueryCoalescer()
    c.submit("k", 1)
    c.submit("k", 2)
    c.clear()
    assert not c.is_busy("k") and c.submit("k", 3) is True
