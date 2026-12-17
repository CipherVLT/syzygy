"""Syzygy theme engine: renders ``design/tokens.toml`` into one QSS stylesheet.

Appearance has three independent axes (see ``syzygy.design``): colour **scheme**
(System/Light/Dark), **material** (Solid/Translucent) and **backdrop** (Auto/Compositor
blur/None). "Glass" is just Translucent material, available with Light or Dark.

Qt can only make a window see-through when ``WA_TranslucentBackground`` is set before it is
first shown, so the *window* material is decided once at startup. Translucent -> Solid works at
runtime (the root frame just paints opaque); Solid -> Translucent is applied on next start.
Dialogs, menus and tooltips are always opaque so two translucent layers never stack on a
compositor that already blurs.

Overrides for testing: ``SYZYGY_SCHEME``, ``SYZYGY_MATERIAL``, ``SYZYGY_BACKDROP`` and the
legacy ``SYZYGY_GLASS=0`` (= solid).
"""

from __future__ import annotations

import logging
import os
from string import Template

from PySide6.QtCore import QObject, QSettings, Qt
from PySide6.QtGui import QColor, QPalette
from PySide6.QtWidgets import QApplication

from syzygy import design
from syzygy.core import desktop_blur
from syzygy.design import Appearance, Effective

logger = logging.getLogger(__name__)

_QSS = Template("""
* { outline: none; }
QWidget {
    background: transparent;
    color: $text;
    font-family: "Inter", "Cantarell", "Noto Sans", sans-serif;
    font-size: 13px;
}
QMainWindow { background: transparent; }
QDialog, QMessageBox, QFileDialog, QInputDialog { background-color: $dialog_bg; }
QDialog#taskDialog { background-color: $dialog_bg; }

/* ---------- window chrome ------------------------------------------------------------ */
QFrame#glassRoot {
    background-color: $window_bg;
    border: 1px solid $root_border;
    border-radius: $root_radius;
}
QFrame#dialogRoot {
    background-color: $dialog_bg;
    border: 1px solid $dialog_border;
    border-radius: 0px;
}
QLabel#appTitle { color: $accent; font-size: 15px; font-weight: 700; letter-spacing: 0.5px; }
QLabel#appSubtitle { color: $muted; font-size: 12px; }

QPushButton#navPill {
    background-color: $pill_bg;
    color: $subtext;
    border: 1px solid $border;
    border-radius: 16px;
    padding: 6px 15px;
    min-height: 20px;
    font-weight: 600;
}
QPushButton#navPill:hover { background-color: $pill_hover; color: $text; border-color: $border_strong; }
QPushButton#navPill:checked {
    background-color: $accent;
    color: $accent_text;
    border: 1px solid $accent;
}
QPushButton#utilityPill {
    background-color: $pill_bg;
    color: $subtext;
    border: 1px solid $border;
    border-radius: 14px;
    padding: 4px 12px;
    min-height: 20px;
}
QPushButton#utilityPill:hover { color: $text; background-color: $pill_hover; }

/* ---------- typography ----------------------------------------------------------------- */
QLabel#pageTitle { font-size: 20px; font-weight: 700; color: $text; }
QLabel#sectionTitle { font-size: 15px; font-weight: 700; color: $accent; padding-top: 6px; }
QLabel#hintText, QLabel#cardMeta { color: $muted; }
QLabel#statusText { color: $subtext; }
QLabel#warningText { color: $warning; }
QLabel#errorText { color: $danger; }
QLabel#emptyState { color: $muted; font-size: 14px; padding: 48px; }
QLabel#cardName { font-size: 14px; font-weight: 700; color: $text; }
QLabel#cardTitleLink { font-size: 14px; font-weight: 600; color: $accent; }
QLabel#cardVersion { color: $subtext; font-family: "JetBrains Mono", monospace; font-size: 12px; }
QLabel#cardSummary { color: $subtext; }
QLabel#cardMeta { font-size: 11px; }
QLabel#detailTitle { color: $accent; font-size: 13px; font-weight: 600; }

/* ---------- buttons (pill shaped) ------------------------------------------------------ */
QPushButton {
    background-color: $surface;
    color: $text;
    border: 1px solid $border;
    border-radius: 15px;
    padding: 6px 16px;
    min-height: 18px;
}
QPushButton:hover { background-color: $surface_hover; border-color: $border_strong; }
QPushButton:pressed { background-color: $pill_hover; }
QPushButton:disabled { color: $muted; background-color: $pill_bg; border-color: $border; }
QPushButton[primary="true"] {
    background-color: $accent;
    color: $accent_text;
    border: 1px solid $accent;
    font-weight: 600;
}
QPushButton[primary="true"]:hover { background-color: $accent_hover; border-color: $accent_hover; }
QPushButton[danger="true"] {
    background-color: transparent;
    color: $danger;
    border: 1px solid $danger;
    font-weight: 600;
}
QPushButton[danger="true"]:hover { background-color: $danger_soft; }
QPushButton[primary="true"]:disabled, QPushButton[danger="true"]:disabled {
    background-color: $pill_bg;
    color: $muted;
    border: 1px solid $border;
}

/* ---------- inputs --------------------------------------------------------------------- */
QLineEdit, QComboBox, QSpinBox {
    background-color: $input_bg;
    border: 1px solid $border;
    border-radius: 12px;
    padding: 6px 12px;
    selection-background-color: $accent;
    selection-color: $accent_text;
}
QLineEdit:focus, QComboBox:focus, QSpinBox:focus { border: 1px solid $accent_border; }
QComboBox::drop-down { border: none; width: 24px; }
QComboBox QAbstractItemView {
    background-color: $popup_bg;
    border: 1px solid $border_strong;
    border-radius: 8px;
    selection-background-color: $selection;
    selection-color: $text;
    padding: 4px;
}
QCheckBox { spacing: 8px; }
QCheckBox::indicator, QTableWidget::indicator, QListView::indicator {
    width: 16px; height: 16px;
    border-radius: 5px;
    border: 1px solid $border_strong;
    background-color: $input_bg;
}
QCheckBox::indicator:checked, QTableWidget::indicator:checked {
    background-color: $accent;
    border: 1px solid $accent;
}
QCheckBox:disabled { color: $muted; }

/* ---------- cards ---------------------------------------------------------------------- */
QFrame#packageCard, QFrame#card, QFrame#propertyCard {
    background-color: $surface;
    border: 1px solid $border;
    border-radius: 12px;
}
QFrame#packageCard:hover, QFrame#card:hover {
    background-color: $surface_hover;
    border: 1px solid $accent_border;
}
QFrame#card[accent="blue"] { border-left: 3px solid $accent; }
QFrame#card[accent="green"] { border-left: 3px solid $success; }
QFrame#card[accent="yellow"] { border-left: 3px solid $warning; }
QFrame#card[accent="red"] { border-left: 3px solid $danger; }
QFrame#card QLineEdit, QFrame#card QComboBox { background-color: $input_bg; }

QFrame#propRow { border-radius: 8px; background: transparent; }
QFrame#propRow[alt="true"] { background-color: $row_alt; }
QLabel#propKey { color: $subtext; font-size: 12px; min-width: 140px; }
QLabel#propValue { color: $text; font-size: 12px; }
QLabel#propValue[accent="true"] { color: $accent; }

/* ---------- sidebar -------------------------------------------------------------------- */
QListWidget#sidebar {
    background-color: $sidebar_bg;
    border: 1px solid $border;
    border-radius: 14px;
    padding: 8px 6px;
}
QListWidget#sidebar::item {
    background-color: $pill_bg;
    border: 1px solid $border;
    border-radius: 14px;
    color: $text;
    padding: 6px 12px;
    margin: 2px 2px;
}
QListWidget#sidebar::item:hover { background-color: $pill_hover; border-color: $border_strong; }
QListWidget#sidebar::item:selected {
    background-color: $accent;
    color: $accent_text;
    border: 1px solid $accent;
}
QListWidget#sidebar::item:disabled {
    background: transparent;
    border: none;
    color: $subtext;
    padding: 12px 6px 2px 6px;
    font-weight: 600;
}

/* ---------- segmented sub-tabs --------------------------------------------------------- */
QTabWidget::pane { border: none; background: transparent; }
QTabBar::tab {
    background-color: $pill_bg;
    color: $subtext;
    border: 1px solid $border;
    border-radius: 14px;
    padding: 6px 16px;
    margin-right: 6px;
    margin-bottom: 8px;
}
QTabBar::tab:hover:!selected { background-color: $pill_hover; color: $text; }
QTabBar::tab:selected { background-color: $accent_soft; color: $accent; border-color: $accent_border; }

/* ---------- tables & lists ------------------------------------------------------------- */
QTableWidget, QAbstractItemView {
    background-color: $table_bg;
    alternate-background-color: $table_alt;
    border: 1px solid $border;
    border-radius: 12px;
    gridline-color: transparent;
    selection-background-color: $selection;
    selection-color: $text;
}
QTableWidget::item { padding: 5px 8px; border: none; }
QHeaderView { background: transparent; }
QHeaderView::section {
    background-color: $surface;
    color: $subtext;
    border: none;
    border-bottom: 1px solid $border;
    padding: 8px 10px;
    font-weight: 600;
}
QTableCornerButton::section { background: transparent; border: none; }

/* ---------- terminal / text ------------------------------------------------------------ */
QPlainTextEdit, QTextEdit {
    background-color: $terminal_bg;
    color: $terminal_text;
    border: 1px solid $border;
    border-radius: 12px;
    padding: 6px;
    font-family: "JetBrains Mono", "Fira Code", monospace;
    font-size: 12px;
    selection-background-color: $selection;
}
QFrame#terminal {
    background-color: $terminal_bg;
    border: 1px solid $border;
    border-radius: 12px;
}
QLabel#terminalTitle {
    color: $muted;
    font-family: "JetBrains Mono", monospace;
    font-size: 11px;
    padding: 8px 14px 6px 14px;
    border-bottom: 1px solid $border;
}
QTextEdit#terminalOutput {
    background: transparent;
    border: none;
    border-radius: 0px;
    padding: 8px 14px;
}
QLabel#dialogTitle { font-size: 17px; font-weight: 700; color: $accent; }
QLabel#dialogTitle[state="success"] { color: $success; }
QLabel#dialogTitle[state="failure"] { color: $danger; }
QLabel#dialogStatus { color: $subtext; }
QLabel#dialogStatus[state="running"] { color: $accent; }
QLabel#dialogStatus[state="success"] { color: $success; }
QLabel#dialogStatus[state="failure"] { color: $danger; }

/* ---------- misc ----------------------------------------------------------------------- */
QProgressBar { background-color: $pill_bg; border: none; border-radius: 2px; max-height: 3px; }
QProgressBar::chunk { background-color: $accent; border-radius: 2px; }
QScrollArea { border: none; }
QScrollBar:vertical { background: transparent; width: 10px; margin: 2px; }
QScrollBar::handle:vertical { background: $scroll_handle; border-radius: 4px; min-height: 32px; }
QScrollBar:horizontal { background: transparent; height: 10px; margin: 2px; }
QScrollBar::handle:horizontal { background: $scroll_handle; border-radius: 4px; min-width: 32px; }
QScrollBar::add-line, QScrollBar::sub-line { width: 0; height: 0; }
QScrollBar::add-page, QScrollBar::sub-page { background: none; }
QStatusBar { background: transparent; color: $muted; border-top: 1px solid $border; }
QStatusBar::item { border: none; }
QToolTip {
    background-color: $tooltip_bg;
    color: $text;
    border: 1px solid $border_strong;
    border-radius: 6px;
    padding: 5px 8px;
}
QMenu { background-color: $popup_bg; border: 1px solid $border_strong; padding: 4px; }
QMenu::item { padding: 6px 18px; border-radius: 6px; }
QMenu::item:selected { background-color: $selection; }
""")

# ---------------------------------------------------------------------- state
_appearance = Appearance()
_effective = Effective(design.SCHEME_DARK, design.MATERIAL_SOLID, design.BACKDROP_NONE)
_tokens: dict[str, str] = {}
_window_translucent = False  # fixed at startup – see module docstring
_hooked_app: QObject | None = None


def render_qss(eff: Effective) -> str:
    return _QSS.substitute(design.resolve(eff))


def _env_override(name: str, allowed: tuple[str, ...]) -> str | None:
    value = os.environ.get(name, "").strip().lower()
    return value if value in allowed else None


def load_appearance() -> Appearance:
    """Saved choice (QSettings) with environment overrides applied; migrates the old ``theme``."""
    settings = QSettings("Syzygy", "Syzygy")
    if settings.contains("appearance/scheme"):
        a = Appearance(
            str(settings.value("appearance/scheme")),
            str(settings.value("appearance/material")),
            str(settings.value("appearance/backdrop")),
        )
    else:
        legacy = str(settings.value("theme", ""))  # v0.3: glass | mocha | latte
        a = {
            "glass": Appearance(design.SCHEME_DARK, design.MATERIAL_TRANSLUCENT),
            "mocha": Appearance(design.SCHEME_DARK, design.MATERIAL_SOLID),
            "latte": Appearance(design.SCHEME_LIGHT, design.MATERIAL_SOLID),
        }.get(legacy, Appearance())
    a = a.validated()
    scheme = _env_override("SYZYGY_SCHEME", design.SCHEMES) or a.scheme
    material = _env_override("SYZYGY_MATERIAL", design.MATERIALS) or a.material
    backdrop = _env_override("SYZYGY_BACKDROP", design.BACKDROPS) or a.backdrop
    if os.environ.get("SYZYGY_GLASS", "1").strip().lower() in ("0", "false", "no", "off"):
        material = design.MATERIAL_SOLID
    return Appearance(scheme, material, backdrop).validated()


def save_appearance(a: Appearance) -> None:
    settings = QSettings("Syzygy", "Syzygy")
    settings.setValue("appearance/scheme", a.scheme)
    settings.setValue("appearance/material", a.material)
    settings.setValue("appearance/backdrop", a.backdrop)
    settings.remove("theme")


def system_is_dark(app: QApplication | None = None) -> bool | None:
    """OS colour scheme via Qt (xdg-desktop-portal); ``None`` when the platform doesn't say."""
    app = app or QApplication.instance()  # type: ignore[assignment]
    hints = getattr(app, "styleHints", lambda: None)()
    scheme = getattr(hints, "colorScheme", lambda: None)()
    if scheme == Qt.ColorScheme.Dark:
        return True
    if scheme == Qt.ColorScheme.Light:
        return False
    return None


def _compute(app: QApplication, a: Appearance) -> Effective:
    return design.effective(
        a,
        system_dark=system_is_dark(app),
        compositor_blur=desktop_blur.detect_blur_cached().blur,
        window_can_be_translucent=_window_translucent,
    )


def init(app: QApplication) -> Effective:
    """Call once, before the first window exists: fixes window material and applies the theme."""
    global _window_translucent, _hooked_app
    a = load_appearance()
    _window_translucent = a.material == design.MATERIAL_TRANSLUCENT
    hints = app.styleHints()
    if hasattr(hints, "colorSchemeChanged") and _hooked_app is not app:
        hints.colorSchemeChanged.connect(lambda *_: _on_system_scheme_changed(app))
        _hooked_app = app
    return apply_appearance(app, a, save=False)


def _on_system_scheme_changed(app: QApplication) -> None:
    if _appearance.scheme == design.SCHEME_SYSTEM:
        apply_appearance(app, _appearance, save=False)


def apply_appearance(app: QApplication, a: Appearance, *, save: bool = True) -> Effective:
    global _appearance, _effective, _tokens
    _appearance = a.validated()
    _effective = _compute(app, _appearance)
    _tokens = design.resolve(_effective)
    dark = _effective.dark
    app.setStyle("Fusion")
    # Base palette for anything QSS doesn't reach (native dialog bits, disabled text, ...).
    qpal = QPalette()
    qpal.setColor(QPalette.ColorRole.Window, QColor(_tokens["dialog_bg"]))
    qpal.setColor(QPalette.ColorRole.Base, QColor(_tokens["popup_bg"]))
    qpal.setColor(QPalette.ColorRole.Text, QColor(_tokens["text"]))
    qpal.setColor(QPalette.ColorRole.WindowText, QColor(_tokens["text"]))
    qpal.setColor(QPalette.ColorRole.ButtonText, QColor(_tokens["text"]))
    qpal.setColor(QPalette.ColorRole.Highlight, QColor(_tokens["accent"]))
    qpal.setColor(QPalette.ColorRole.HighlightedText, QColor(_tokens["accent_text"]))
    app.setPalette(qpal)
    app.setStyleSheet(render_qss(_effective))
    if save:
        save_appearance(_appearance)
    logger.info(
        "Appearance: %s/%s/%s -> %s %s (backdrop %s, window translucent: %s)",
        _appearance.scheme, _appearance.material, _appearance.backdrop,
        "dark" if dark else "light", _effective.material, _effective.backdrop,
        _window_translucent,
    )
    return _effective


# --------------------------------------------------------------------- queries
def current_appearance() -> Appearance:
    return _appearance


def current_effective() -> Effective:
    return _effective


def current_tokens() -> dict[str, str]:
    return _tokens


def is_translucent() -> bool:
    """True when the main window was created see-through (decided at startup)."""
    return _window_translucent


def restart_required() -> bool:
    """The user asked for Translucent but the window was created opaque."""
    return _appearance.material == design.MATERIAL_TRANSLUCENT and not _window_translucent


def summary() -> str:
    """Short label for the toolbar pill, e.g. ``Dark · Translucent``."""
    eff = _effective
    scheme = design.LABELS[design.SCHEME_DARK if eff.dark else design.SCHEME_LIGHT]
    if _appearance.scheme == design.SCHEME_SYSTEM:
        scheme = f"System ({scheme})"
    return f"{scheme} · {design.LABELS[eff.material]}"
