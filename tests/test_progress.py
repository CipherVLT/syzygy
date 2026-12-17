from syzygy.core.progress import format_elapsed, parse_step


def test_parse_step():
    assert parse_step("[3/12] Installing foo-1.2-3.fc45") == (3, 12)
    assert parse_step("  [ 3/12]") is None  # padded forms are not matched; stay indeterminate
    assert parse_step("Installing 2/5…") == (2, 5)
    assert parse_step("Downloading [7/7] ") == (7, 7)
    assert parse_step("version 1/2 of something") is None
    assert parse_step("[9/3] odd") is None
    assert parse_step("[0/0]") is None
    assert parse_step("") is None


def test_format_elapsed():
    assert format_elapsed(0) == "0:00"
    assert format_elapsed(75.9) == "1:15"
    assert format_elapsed(3725) == "1:02:05"
    assert format_elapsed(-4) == "0:00"
