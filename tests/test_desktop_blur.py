"""Compositor blur detection – mangowm first (the author's desktop), then the rest."""

from __future__ import annotations

from pathlib import Path

from syzygy.core import desktop_blur as db


def reader(files: dict[str, str]):
    return lambda path: files.get(str(path))


MANGO_ENV = {"XDG_CURRENT_DESKTOP": "mango", "HOME": "/home/u", "XDG_CONFIG_HOME": "/home/u/.config"}
CONF = "/home/u/.config/mango/config.conf"


def test_identify_desktops():
    none = lambda: set()  # noqa: E731
    assert db.identify_desktop({"XDG_CURRENT_DESKTOP": "mangowc"}, none) == "mangowm"
    assert db.identify_desktop({"XDG_CURRENT_DESKTOP": "Hyprland"}, none) == "hyprland"
    assert db.identify_desktop({"HYPRLAND_INSTANCE_SIGNATURE": "x"}, none) == "hyprland"
    assert db.identify_desktop({"XDG_CURRENT_DESKTOP": "GNOME"}, none) == "gnome"
    assert db.identify_desktop({"XDG_CURRENT_DESKTOP": "KDE"}, none) == "kde"
    assert db.identify_desktop({"SWAYSOCK": "/run/s"}, none) == "sway"
    assert db.identify_desktop({}, none) == ""


def test_mango_detected_from_process_when_env_is_empty():
    env = {"WAYLAND_DISPLAY": "wayland-0"}
    assert db.identify_desktop(env, lambda: {"mango", "foot"}) == "mangowm"
    assert db.identify_desktop({}, lambda: {"mango"}) == ""  # no Wayland session


def test_mango_blur_on():
    r = db.detect_mangowm(MANGO_ENV, reader({CONF: "# fx\nblur=1\nblur_layer=1\n"}))
    assert r.blur is True and r.desktop == "mangowm" and "blur=1" in r.detail


def test_mango_blur_defaults_to_off_and_last_value_wins():
    assert db.detect_mangowm(MANGO_ENV, reader({CONF: "shadows=1\n"})).blur is False
    assert db.detect_mangowm(MANGO_ENV, reader({CONF: "blur=1\nblur=0  # off\n"})).blur is False
    assert db.detect_mangowm(MANGO_ENV, reader({CONF: "blur = 1\n"})).blur is True


def test_mango_noblur_rule_for_syzygy():
    conf = "blur=1\nwindowrule=noblur:1,appid:^syzygy$\n"
    r = db.detect_mangowm(MANGO_ENV, reader({CONF: conf}))
    assert r.blur is False and "noblur" in r.detail


def test_mango_noblur_rule_for_other_apps_is_ignored():
    conf = "blur=1\nwindowrule=noblur:1,appid:slurp\nwindowrule=noblur:0,appid:syzygy\n"
    assert db.detect_mangowm(MANGO_ENV, reader({CONF: conf})).blur is True


def test_mango_falls_back_to_system_config_and_follows_source():
    files = {"/etc/mango/config.conf": "blur=1\n"}
    assert db.detect_mangowm(MANGO_ENV, reader(files)).blur is True
    files = {CONF: "source=/home/u/fx.conf\n", "/home/u/fx.conf": "blur=1\n"}
    assert db.detect_mangowm(MANGO_ENV, reader(files)).blur is True


def test_mango_without_any_config_is_off():
    assert db.detect_mangowm(MANGO_ENV, reader({})).blur is False


def test_hyprland_via_hyprctl():
    on = db.detect_hyprland(lambda argv: '{"option":"decoration:blur:enabled","int":1}')
    off = db.detect_hyprland(lambda argv: '{"option":"decoration:blur:enabled","int":0}')
    assert on.blur is True and off.blur is False
    assert db.detect_hyprland(lambda argv: None).blur is None
    assert db.detect_hyprland(lambda argv: "not json").blur is None


def test_detect_blur_dispatch_and_unknowns():
    kw = {"run": lambda a: None, "read": reader({}), "proc_names": lambda: set()}
    assert db.detect_blur({"XDG_CURRENT_DESKTOP": "GNOME"}, **kw).blur is False
    assert db.detect_blur({"XDG_CURRENT_DESKTOP": "KDE"}, **kw).blur is None
    assert db.detect_blur({"SWAYSOCK": "x"}, **kw).blur is None
    assert db.detect_blur({}, **kw).blur is None
    assert db.detect_blur(MANGO_ENV, run=kw["run"], read=reader({CONF: "blur=1"}),
                          proc_names=kw["proc_names"]).blur is True


def test_parse_ignores_comments_and_blank_lines():
    pairs = db.parse_mango_config(Path(CONF), reader({CONF: "\n# c\nblur=1 # on\nbad line\n"}))
    assert pairs == [("blur", "1")]
