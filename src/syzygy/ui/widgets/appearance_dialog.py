"""Appearance settings: colour scheme, material and backdrop – three independent choices."""

from __future__ import annotations

import logging

from PySide6.QtCore import Qt, Signal, Slot
from PySide6.QtWidgets import (
    QApplication,
    QButtonGroup,
    QDialog,
    QHBoxLayout,
    QLabel,
    QPushButton,
    QVBoxLayout,
    QWidget,
)

from syzygy import design
from syzygy.core import desktop_blur
from syzygy.design import Appearance
from syzygy.ui import theme
from syzygy.workers.function_worker import FunctionWorker

logger = logging.getLogger(__name__)


class _Segmented(QWidget):
    """A row of exclusive pill buttons; ``value`` is the selected option key."""

    changed = Signal(str)

    def __init__(self, options: tuple[str, ...], current: str) -> None:
        super().__init__()
        row = QHBoxLayout(self)
        row.setContentsMargins(0, 0, 0, 0)
        row.setSpacing(6)
        self._group = QButtonGroup(self)
        self._group.setExclusive(True)
        self._buttons: dict[str, QPushButton] = {}
        for key in options:
            btn = QPushButton(design.LABELS[key])
            btn.setObjectName("navPill")
            btn.setCheckable(True)
            btn.setCursor(Qt.CursorShape.PointingHandCursor)
            btn.setChecked(key == current)
            btn.clicked.connect(lambda _=False, k=key: self.changed.emit(k))
            self._group.addButton(btn)
            self._buttons[key] = btn
            row.addWidget(btn)
        row.addStretch()

    @property
    def value(self) -> str:
        return next(k for k, b in self._buttons.items() if b.isChecked())


class AppearanceDialog(QDialog):
    """Changes apply live; nothing to confirm."""

    def __init__(self, parent: QWidget | None = None) -> None:
        super().__init__(parent)
        self.setObjectName("appearanceDialog")
        self.setWindowTitle("Appearance")
        self.setModal(True)
        self.setMinimumWidth(520)
        a = theme.current_appearance()

        layout = QVBoxLayout(self)
        layout.setContentsMargins(22, 20, 22, 18)
        layout.setSpacing(8)

        title = QLabel("Appearance")
        title.setObjectName("dialogTitle")
        layout.addWidget(title)

        self.scheme = self._section(layout, "Colour scheme", design.SCHEMES, a.scheme,
                                    "System follows your desktop's light/dark setting.")

        self.info = QLabel()
        self.info.setObjectName("hintText")
        self.info.setWordWrap(True)
        layout.addSpacing(6)
        layout.addWidget(self.info)

        self.note = QLabel()
        self.note.setObjectName("warningText")
        self.note.setWordWrap(True)
        layout.addWidget(self.note)

        buttons = QHBoxLayout()
        self.btn_detect = QPushButton("Re-detect blur")
        self.btn_detect.clicked.connect(self._redetect)
        close = QPushButton("Done")
        close.setProperty("primary", True)
        close.clicked.connect(self.accept)
        buttons.addWidget(self.btn_detect)
        buttons.addStretch()
        buttons.addWidget(close)
        layout.addSpacing(6)
        layout.addLayout(buttons)

        self.scheme.changed.connect(self._apply)
        self._refresh()

    @staticmethod
    def _section(layout: QVBoxLayout, label: str, options: tuple[str, ...], current: str,
                 hint: str) -> _Segmented:
        head = QLabel(label)
        head.setObjectName("sectionTitle")
        layout.addWidget(head)
        seg = _Segmented(options, current)
        layout.addWidget(seg)
        sub = QLabel(hint)
        sub.setObjectName("hintText")
        layout.addWidget(sub)
        return seg

    # ------------------------------------------------------------------ behaviour
    def current_choice(self) -> Appearance:
        a = theme.current_appearance()
        return Appearance(self.scheme.value, a.material, a.backdrop)

    def _apply(self, *_: object) -> None:
        app = QApplication.instance()
        if isinstance(app, QApplication):
            theme.apply_appearance(app, self.current_choice())
        self._refresh()

    def _refresh(self) -> None:
        eff = theme.current_effective()
        report = desktop_blur.detect_blur_cached()
        if not eff.translucent:
            glass = "Glass is off (SYZYGY_GLASS/SYZYGY_MATERIAL override)."
        elif eff.backdrop == design.BACKDROP_COMPOSITOR:
            glass = f"Glass: your compositor does the blurring. {report.detail}."
        else:
            glass = f"Glass: tinted, no blur ({report.detail}). Enable blur in your compositor for the frosted look."
        self.info.setText(f"Now showing: {theme.summary()}.  {glass}")
        self.note.setText("")
        self.note.setVisible(False)

    @Slot()
    def _redetect(self) -> None:
        from PySide6.QtCore import QThreadPool

        self.btn_detect.setEnabled(False)
        self.btn_detect.setText("Detecting…")
        worker = FunctionWorker(lambda: desktop_blur.detect_blur_cached(refresh=True))
        self._worker = worker  # keep alive until done
        worker.signals.result.connect(self._detected)
        worker.signals.failed.connect(self._detected_failed)
        QThreadPool.globalInstance().start(worker)

    @Slot(int, object)
    def _detected(self, _rid: int, _report: object) -> None:
        self._finish_detect()

    @Slot(int, str)
    def _detected_failed(self, _rid: int, message: str) -> None:
        logger.warning("Blur detection failed: %s", message)
        self._finish_detect()

    def _finish_detect(self) -> None:
        self.btn_detect.setEnabled(True)
        self.btn_detect.setText("Re-detect blur")
        self._apply()  # Auto may now resolve differently
