from __future__ import annotations

import logging
import os
import sys

from PySide6.QtCore import Qt, QThreadPool
from PySide6.QtWidgets import QApplication

from syzygy.ui import theme
from syzygy.ui.main_window import MainWindow
from syzygy.workers import function_worker

logger = logging.getLogger(__name__)

SHUTDOWN_GRACE_MS = 2000

# Benign Qt warnings on Fedora/Wayland:
#  * qt.qpa.services – portal can't map app-id "syzygy" until syzygy.desktop is installed
#    (./build.sh --desktop installs it);
#  * qt.qpa.wayland.textinput – text-input-v3 focus bookkeeping spam on every focus change.
_QUIET_QT_CATEGORIES = (
    "qt.qpa.services=false",
    "qt.qpa.wayland.textinput=false",
    "qt.qpa.wayland.textinput.debug=false",
)


def _silence_benign_qt_warnings() -> None:
    existing = os.environ.get("QT_LOGGING_RULES", "")
    rules = [r for r in existing.split(";") if r.strip()]
    # User-supplied rules come last so they win (later rules override earlier ones).
    os.environ["QT_LOGGING_RULES"] = ";".join([*_QUIET_QT_CATEGORIES, *rules])


def _drain_thread_pool(timeout_ms: int = SHUTDOWN_GRACE_MS) -> bool:
    """Stop background queries before Python tears down (True if the pool emptied in time).

    Queued queries are dropped, running ones are cancelled (no results delivered to widgets
    being destroyed). A query blocked in a subprocess (e.g. a 300 s `dnf check-update`) can't
    be interrupted, so we wait briefly instead of forever.
    """
    pool = QThreadPool.globalInstance()
    cancelled = function_worker.cancel_all()
    pool.clear()
    done = pool.waitForDone(timeout_ms)
    if cancelled or not done:
        logger.info("Shutdown: cancelled %d background queries; pool idle=%s", cancelled, done)
    return done


def main() -> int:
    _silence_benign_qt_warnings()
    logging.basicConfig(
        level=logging.INFO,
        format="%(asctime)s [%(levelname)s] %(name)s: %(message)s",
        datefmt="%H:%M:%S",
    )

    QApplication.setHighDpiScaleFactorRoundingPolicy(
        Qt.HighDpiScaleFactorRoundingPolicy.PassThrough
    )

    app = QApplication(sys.argv)
    app.setApplicationName("Syzygy")
    app.setApplicationVersion("0.3.7")
    app.setOrganizationName("Syzygy")
    app.setDesktopFileName("syzygy")

    # Translucency must be decided before the first window is created.
    theme.set_translucent(theme.translucency_requested())
    theme.apply_theme(app)  # last used theme, Glass by default

    window = MainWindow()
    window.show()

    code = app.exec()
    if not _drain_thread_pool():
        # Worker threads still blocked in a subprocess would run Python code during interpreter
        # finalization and can crash it. What's left is read-only queries, or a transaction the
        # user chose to abandon with "Quit now" ("Close when finished" waits for those).
        logger.warning("Background queries still running at exit; exiting immediately")
        logging.shutdown()
        sys.stdout.flush()
        sys.stderr.flush()
        os._exit(code)
    return code
