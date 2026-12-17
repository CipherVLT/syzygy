"""Pull a ``(done, total)`` step counter out of package-manager output (pure Python).

dnf5/dnf print ``[3/12] pkg-1.2-3.fc45 …`` for every transaction step; flatpak prints
``Installing 2/5…``. When a line carries a counter the dialog shows real progress instead of an
indeterminate bar.
"""

from __future__ import annotations

import re

_STEP = re.compile(r"^\s*(?:Installing|Updating|Removing|Downloading)?\s*\[?(\d{1,5})/(\d{1,5})\]?(?:\s|…|\.|$)")


def parse_step(line: str) -> tuple[int, int] | None:
    match = _STEP.match(line)
    if not match:
        return None
    done, total = int(match.group(1)), int(match.group(2))
    if total <= 0 or done > total:
        return None
    return done, total


def format_elapsed(seconds: float) -> str:
    seconds = max(0, int(seconds))
    minutes, secs = divmod(seconds, 60)
    hours, minutes = divmod(minutes, 60)
    return f"{hours}:{minutes:02d}:{secs:02d}" if hours else f"{minutes}:{secs:02d}"
