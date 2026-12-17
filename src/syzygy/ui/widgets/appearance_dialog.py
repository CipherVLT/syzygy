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
        self.material = self._section(layout, "Material", design.MATERIALS, a.material,
                                      "Translucent is the glass effect; it works with Light and Dark.")
        self.backdrop = self._section(layout, "Backdrop", design.BACKDROPS, a.backdrop,
                                      "Who blurs what is behind the window. Only the compositor can.")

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

        for seg in (self.scheme, self.material, self.backdrop):
            seg.changed.connect(self._apply)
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
        return Appearance(self.scheme.value, self.material.value, self.backdrop.value)

    def _apply(self, *_: object) -> None:
        app = QApplication.instance()
        if isinstance(app, QApplication):
            theme.apply_appearance(app, self.current_choice())
        self._refresh()

    def _refresh(self) -> None:
        eff = theme.current_effective()
        solid = self.material.value == design.MATERIAL_SOLID
        self.backdrop.setEnabled(not solid)
        report = desktop_blur.detect_blur_cached()
        if solid:
            how = "Solid: nothing is blended with the desktop."
        elif self.backdrop.value == design.BACKDROP_AUTO:
            resolved = "compositor blur" if eff.backdrop == design.BACKDROP_COMPOSITOR else "no blur (tint)"
            how = f"Auto → {resolved}. Detected: {report.detail}."
        elif eff.backdrop == design.BACKDROP_COMPOSITOR:
            how = "Assuming your compositor blurs this window. Make sure it does, or it just looks faint."
        else:
            how = "No blur assumed: the window is a nearly opaque tint."
        self.info.setText(f"Now showing: {theme.summary()}.  {how}")
        if theme.restart_required():
            self.note.setText("Restart Syzygy to make the window translucent "
                              "(Qt fixes this when the window is created).")
        elif solid and theme.is_translucent():
            self.note.setText("Restart Syzygy so the compositor stops treating the window as "
                              "see-through (it may still blur it until then).")
        else:
            self.note.setText("")
        self.note.setVisible(bool(self.note.text()))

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
