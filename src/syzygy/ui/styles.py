"""Backward-compatible wrapper – the theme engine lives in ``syzygy.ui.theme``."""

from __future__ import annotations

from PySide6.QtWidgets import QApplication

from syzygy import design
from syzygy.design import Appearance
from syzygy.ui import theme


def apply_theme(app: QApplication, dark: bool = True) -> None:
    scheme = design.SCHEME_DARK if dark else design.SCHEME_LIGHT
    theme.apply_appearance(app, Appearance(scheme, theme.current_appearance().material))
