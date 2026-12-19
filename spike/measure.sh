#!/usr/bin/env bash
# Syzygy spike benchmark. Builds the spikes, runs them on THIS machine and writes
# results/<timestamp>/{env.txt,results.jsonl,summary.md}. Paste summary.md back to me.
#
#   ./measure.sh              all spikes, default settings
#   ./measure.sh dnf          only Spike 1 (dnf5daemon probe)
#   ./measure.sh ui           only Spike 2 (iced + gpui + the current Qt app as baseline)
#   ./measure.sh manual       open each UI once per backdrop mode for a visual check (no numbers)
#   SECS=20 RUNS=5 ./measure.sh ui        longer/more runs
#   SKIP_GPUI=1 ./measure.sh              skip a toolkit that doesn't build yet
set -uo pipefail
cd "$(dirname "$0")"

SECS="${SECS:-15}"      # auto-scroll seconds per run
RUNS="${RUNS:-3}"       # repeats per configuration
IDLE="${IDLE:-8}"       # seconds before sampling idle RSS
STAMP="$(date +%Y%m%d-%H%M%S)"
OUT="results/$STAMP"
MODE="${1:-all}"
mkdir -p "$OUT"
JSONL="$OUT/results.jsonl"
: > "$JSONL"

say()  { printf '\033[1;34m==>\033[0m %s\n' "$*"; }
warn() { printf '\033[1;33m!!\033[0m  %s\n' "$*" >&2; }
have() { command -v "$1" >/dev/null 2>&1; }

# ------------------------------------------------------------------------ environment
{
  echo "date:        $(date -Is)"
  echo "kernel:      $(uname -r)"
  echo "desktop:     ${XDG_CURRENT_DESKTOP:-?} / session ${XDG_SESSION_TYPE:-?} / WAYLAND_DISPLAY=${WAYLAND_DISPLAY:-unset}"
  echo "rustc:       $(rustc --version 2>&1)"
  echo "cargo:       $(cargo --version 2>&1)"
  have lspci && echo "gpu:         $(lspci 2>/dev/null | grep -Ei 'vga|3d|display' | head -3 | tr '\n' ';')"
  have nvidia-smi && echo "nvidia:      $(nvidia-smi --query-gpu=name,driver_version --format=csv,noheader 2>&1 | head -1)"
  have wlr-randr && echo "outputs:     $(wlr-randr 2>/dev/null | grep -E 'scale|current' | tr '\n' ' ')"
  echo "mango blur:  $(grep -hE '^\s*blur\s*=' "${XDG_CONFIG_HOME:-$HOME/.config}/mango/config.conf" 2>/dev/null | tail -1)"
  have rpm && echo "dnf5daemon:  $(rpm -q dnf5daemon-server 2>&1)"
} | tee "$OUT/env.txt"

# ------------------------------------------------------------------------ helpers
preflight_gpui() {
  local missing=()
  for lib in xkbcommon xkbcommon-x11 wayland-client xcb freetype2 fontconfig; do
    pkg-config --exists "$lib" 2>/dev/null || missing+=("$lib")
  done
  if ((${#missing[@]})); then
    warn "GPUI needs development files for: ${missing[*]}"
    warn "try: sudo dnf install libxkbcommon-devel libxkbcommon-x11-devel wayland-devel libxcb-devel freetype-devel fontconfig-devel"
    return 1
  fi
}
build() {  # build <crate>; returns 0 if the binary exists afterwards
  say "building $1 (release)…"
  if cargo build --release -p "$1" 2>"$OUT/build-$1.log"; then return 0; fi
  warn "$1 failed to build – see $OUT/build-$1.log (last lines below)"
  tail -n 8 "$OUT/build-$1.log" >&2
  return 1
}

# Start a UI binary, wait IDLE seconds, read its memory from /proc, kill it.
idle_rss() {  # idle_rss <label> <cmd...>
  local label="$1"; shift
  "$@" >/dev/null 2>&1 & local pid=$!
  sleep "$IDLE"
  if kill -0 "$pid" 2>/dev/null; then
    local rss hwm
    rss=$(awk '/VmRSS/{printf "%.1f",$2/1024}' "/proc/$pid/status" 2>/dev/null)
    hwm=$(awk '/VmHWM/{printf "%.1f",$2/1024}' "/proc/$pid/status" 2>/dev/null)
    # include child processes (Qt WebEngine etc. – not used today, but be honest)
    echo "{\"kind\":\"idle\",\"label\":\"$label\",\"rss_mb\":${rss:-0},\"peak_rss_mb\":${hwm:-0}}" | tee -a "$JSONL"
    kill "$pid" 2>/dev/null; wait "$pid" 2>/dev/null
  else
    warn "$label exited before $IDLE s – no idle sample"
  fi
}

bench_ui() {  # bench_ui <crate> <label> <args...>
  local crate="$1" label="$2"; shift 2
  local bin="target/release/$crate"
  for i in $(seq 1 "$RUNS"); do
    local line
    line=$("$bin" --bench "$SECS" "$@" 2>>"$OUT/run-$crate.log" | tail -n 1)
    if [[ "$line" == "{"* ]]; then
      echo "${line%\}},\"kind\":\"bench\",\"label\":\"$label\",\"run\":$i}" | tee -a "$JSONL"
    else
      warn "$crate [$label] run $i produced no result (see $OUT/run-$crate.log)"
    fi
  done
}

# ------------------------------------------------------------------------ Spike 1
if [[ "$MODE" == all || "$MODE" == dnf ]]; then
  say "Spike 1: dnf5daemon-server over D-Bus"
  if build dnf-probe; then
    ./target/release/dnf-probe --repeat 3 2>"$OUT/dnf-probe.log" | tee -a "$JSONL"
    tail -n 8 "$OUT/dnf-probe.log"
    ./target/release/dnf-probe --installed --repeat 2 2>>"$OUT/dnf-probe.log" | tee -a "$JSONL"
    # what Syzygy does today, for comparison (cached metadata only, no refresh)
    if have dnf5; then
      s=$(date +%s.%N); dnf5 check-upgrade --cacheonly >/dev/null 2>&1; e=$(date +%s.%N)
      echo "{\"probe\":\"dnf5-cli\",\"cmd\":\"check-upgrade --cacheonly\",\"total_ms\":$(awk -v a="$s" -v b="$e" 'BEGIN{printf "%.0f",(b-a)*1000}')}" | tee -a "$JSONL"
    fi
  fi
fi

# ------------------------------------------------------------------------ Spike 2
if [[ "$MODE" == all || "$MODE" == ui ]]; then
  say "Spike 2: sidebar + 300-row list"
  [[ -z "${WAYLAND_DISPLAY:-}" ]] && warn "WAYLAND_DISPLAY is not set – run this from your Wayland session"

  # baseline: the Python/Qt app that ships today
  if have syzygy; then say "baseline: current Qt app (idle $IDLE s)"; idle_rss "qt-syzygy" syzygy; fi

  CFGS=(
    "dark-translucent-compositor|--scheme dark --material translucent --backdrop compositor"
    "dark-translucent-none|--scheme dark --material translucent --backdrop none"
    "light-translucent-compositor|--scheme light --material translucent --backdrop compositor"
    "dark-solid|--scheme dark --material solid"
  )
  for crate in ui-iced ui-gpui; do
    [[ "$crate" == ui-iced && -n "${SKIP_ICED:-}" ]] && continue
    [[ "$crate" == ui-gpui && -n "${SKIP_GPUI:-}" ]] && continue
    [[ "$crate" == ui-gpui ]] && ! preflight_gpui && continue
    build "$crate" || continue
    idle_rss "$crate" "target/release/$crate" --scheme dark --material translucent --backdrop compositor
    for cfg in "${CFGS[@]}"; do
      bench_ui "$crate" "${cfg%%|*}" ${cfg#*|}
    done
  done
  # GPUI only: ask the compositor for blur through the Wayland protocol
  if [[ -x target/release/ui-gpui ]]; then
    bench_ui ui-gpui "dark-translucent-request-blur" --scheme dark --material translucent --backdrop request
  fi
fi

# ------------------------------------------------------------------------ manual
if [[ "$MODE" == manual ]]; then
  cat <<'TXT'
Visual check – each window stays open until you press Q in it.
Keys: L = Light/Dark   M = Solid (one way)   B = compositor blur / none   Q = quit
Look for: (1) does the frosted look match what the Python app shows? (2) any double-blur
mud with "Compositor blur" on a compositor that already blurs? (3) text sharpness at your
scale factor, (4) resize/drag feel, (5) type in the compositor's IME if you use one.
TXT
  for crate in ui-iced ui-gpui; do
    build "$crate" || continue
    for b in compositor none; do
      say "$crate  --backdrop $b   (press Q to continue)"
      "target/release/$crate" --scheme dark --material translucent --backdrop "$b" || true
    done
  done
  exit 0
fi

# ------------------------------------------------------------------------ summary
python3 - "$JSONL" "$OUT/summary.md" <<'PY'
import json, statistics as st, sys, collections
rows = [json.loads(l) for l in open(sys.argv[1]) if l.startswith("{")]
out = ["# Syzygy spike results", ""]
env = open(sys.argv[1].replace("results.jsonl", "env.txt")).read()
out += ["```", env.strip(), "```", ""]
idle = [r for r in rows if r.get("kind") == "idle"]
if idle:
    out += ["## Idle memory (after a few seconds, window open)", "", "| app | RSS MB | peak MB |", "|---|---|---|"]
    out += [f"| {r['label']} | {r['rss_mb']} | {r['peak_rss_mb']} |" for r in idle] + [""]
by = collections.defaultdict(list)
for r in rows:
    if r.get("kind") == "bench":
        by[(r["toolkit"], r["label"])].append(r)
if by:
    out += ["## Auto-scroll benchmark (median of runs)", "",
            "| toolkit | config | first frame ms | avg frame ms | p95 | p99 | max | frames | RSS MB | peak MB |",
            "|---|---|---|---|---|---|---|---|---|---|"]
    for (tk, label), rs in sorted(by.items()):
        m = lambda k: round(st.median(r[k] for r in rs), 2)
        out.append(f"| {tk} | {label} | {m('first_frame_ms')} | {m('avg_frame_ms')} | {m('p95_frame_ms')} | "
                   f"{m('p99_frame_ms')} | {m('max_frame_ms')} | {int(m('frames'))} | {m('rss_mb')} | {m('peak_rss_mb')} |")
    out.append("")
dnf = [r for r in rows if r.get("probe")]
if dnf:
    out += ["## dnf probes", "", "```"] + [json.dumps(r) for r in dnf] + ["```", ""]
open(sys.argv[2], "w").write("\n".join(out))
print("\n".join(out))
PY
ln -sfn "$STAMP" results/latest
say "done → $OUT/summary.md   (also results/latest/)"
