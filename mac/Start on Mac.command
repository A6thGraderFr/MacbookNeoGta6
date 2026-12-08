#!/bin/bash
# larp on a Mac (Apple silicon): starts bin/larp.exe through Wine with Apple's
# D3DMetal (CrossOver 24 or newer, or another Wine 9.0+ with D3DMetal), with
# settings for a low-memory Mac such as the 8 GB MacBook Neo. Whisky and other
# Wine 7.7 / 8.0 builds cannot run it (no memory placeholders).
#
# Double-click it in Finder (first time: right-click > Open). Options:
#   --pick-game      choose the game folder again
#   --textures N     texture detail: 0 full, 1, 2 (default), 3 = lowest
#   --series-x       act as a Series X (needs far more memory; not for 8 GB)
#   --no-hud         no Metal performance HUD
#   --check-copies   test larp's in-process memory copy under this Wine, then stop
# Environment: LARP_WINE=/path/to/wine to use a particular Wine;
#              LARP_ANY_WINE=1 starts even with a Wine older than 9.0.
#
# Experimental. Expect crashes; logs go to logs/ beside this file.

set -u
HERE="$(cd "$(dirname "$0")" && pwd)"
CONF="$HERE/mac-launcher.conf"
LOGS="$HERE/logs"
mkdir -p "$LOGS" "$HERE/cache" "$HERE/data"

TEXTURES=2
CONSOLE=series-s
HUD=1
PICK=0
CHECK=0
while [ $# -gt 0 ]; do
  case "$1" in
    --pick-game) PICK=1 ;;
    --check-copies) CHECK=1 ;;
    --textures) shift; TEXTURES="${1:-2}" ;;
    --series-x) CONSOLE=series-x ;;
    --no-hud) HUD=0 ;;
    *) echo "unknown option: $1" ;;
  esac
  shift
done

say() { printf '\n== %s\n' "$*"; }
die() {
  printf '\nERROR: %s\n' "$*"
  osascript -e "display alert \"larp on Mac\" message \"$(printf '%s' "$*" | sed 's/"/\\"/g')\"" >/dev/null 2>&1
  printf 'Press Return to close.'; read -r _; exit 1
}
# A Mac path as Wine's Z: drive sees it.
winpath() { printf 'Z:%s' "$1" | tr '/' '\\'; }

# --- the Mac ---------------------------------------------------------------
[ "$(uname -s)" = Darwin ] || die "This launcher is for macOS."
[ "$(uname -m)" = arm64 ] || echo "Note: not an Apple silicon Mac; D3DMetal needs Apple silicon."
MACOS="$(sw_vers -productVersion 2>/dev/null)"
RAM_GB=$(( $(sysctl -n hw.memsize 2>/dev/null || echo 0) / 1073741824 ))
say "macOS $MACOS, ${RAM_GB} GB memory, $(sysctl -n machdep.cpu.brand_string 2>/dev/null)"
case "$MACOS" in 1[0-4].*) echo "Warning: macOS 15 or newer is needed for AVX2 under Rosetta; the game will likely stop at once.";; esac

if ! /usr/bin/pgrep -q oahd && ! arch -x86_64 /usr/bin/true 2>/dev/null; then
  say "Rosetta 2 is not installed (needed to run x86-64 Windows code)."
  printf 'Install it now? [y/N] '; read -r a
  case "$a" in y|Y) softwareupdate --install-rosetta --agree-to-license || die "Rosetta install failed.";;
    *) die "Rosetta 2 is required.";; esac
fi

# --- larp's files ----------------------------------------------------------
LARP_EXE="$HERE/bin/larp.exe"
[ -f "$LARP_EXE" ] || die "bin/larp.exe is missing. Download the Mac kit (larp-mac-kit.zip) from the repository's Actions tab, unzip it, and run this from inside it."
[ -d "$HERE/bin/shader-replace" ] || die "bin/shader-replace is missing; use the whole Mac kit zip."

# --- Wine with D3DMetal ----------------------------------------------------
WINE="${LARP_WINE:-}"
KIND=custom
CX_APP=""
if [ -z "$WINE" ]; then
  for app in "/Applications/CrossOver.app" "$HOME/Applications/CrossOver.app"; do
    if [ -x "$app/Contents/SharedSupport/CrossOver/bin/wine" ]; then
      CX_APP="$app"; WINE="$app/Contents/SharedSupport/CrossOver/bin/wine"; KIND=crossover; break
    fi
  done
fi
if [ -z "$WINE" ]; then
  for w in \
    "/Applications/Game Porting Toolkit.app/Contents/Resources/wine/bin/wine64" \
    "$HOME/Library/Application Support/com.isaacmarovitz.Whisky/Libraries/Wine/bin/wine64" \
    "/usr/local/opt/game-porting-toolkit/bin/wine64" \
    "$(command -v wine64 2>/dev/null)" "$(command -v wine 2>/dev/null)"; do
    if [ -n "$w" ] && [ -x "$w" ]; then WINE="$w"; KIND=wine; break; fi
  done
fi
[ -n "$WINE" ] || die "No Wine with D3DMetal found. Install CrossOver 24 or newer (codeweavers.com, free trial), or set LARP_WINE to a Wine 9.0+ with D3DMetal."
say "Wine: $WINE ($KIND)"

# Wine 9.0 or newer: the game's memory is mapped with memory placeholders
# (VirtualAlloc2 MEM_RESERVE_PLACEHOLDER, MapViewOfFile3), which Wine 8.0
# refuses and Wine 7.7 does not have at all. CrossOver 24 is Wine 9.0.
too_old() {
  if [ "${LARP_ANY_WINE:-0}" = 1 ]; then
    echo "Warning: $1 is older than Wine 9.0; starting anyway (LARP_ANY_WINE=1)."
    return
  fi
  die "$1 cannot run the game: it lacks the memory placeholders larp maps the game's memory with (Wine 9.0 and newer have them). Install CrossOver 24 or newer. LARP_ANY_WINE=1 starts anyway."
}
if [ "$KIND" = crossover ]; then
  CX_VERSION="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$CX_APP/Contents/Info.plist" 2>/dev/null)"
  case "${CX_VERSION%%.*}" in
    ''|*[!0-9]*) echo "Note: could not read CrossOver's version; it must be 24 or newer." ;;
    *) [ "${CX_VERSION%%.*}" -ge 24 ] || too_old "CrossOver $CX_VERSION" ;;
  esac
else
  WINE_VERSION="$(WINEDEBUG=-all "$WINE" --version 2>/dev/null | head -n 1)"
  WINE_MAJOR="$(printf '%s' "$WINE_VERSION" | sed -n 's/^wine-\([0-9][0-9]*\)\..*/\1/p')"
  if [ -z "$WINE_MAJOR" ]; then
    echo "Note: could not read this Wine's version (${WINE_VERSION:-no answer}); it must be 9.0 or newer."
  elif [ "$WINE_MAJOR" -lt 9 ]; then
    too_old "This Wine ($WINE_VERSION)"
  else
    echo "$WINE_VERSION"
  fi
fi

PREFIX_ARGS=()
if [ "$KIND" = crossover ]; then
  BOTTLE=larp
  CXBOTTLE="$CX_APP/Contents/SharedSupport/CrossOver/bin/cxbottle"
  if [ ! -d "$HOME/Library/Application Support/CrossOver/Bottles/$BOTTLE" ]; then
    say "Making the CrossOver bottle '$BOTTLE' (Windows 10, 64-bit)"
    "$CXBOTTLE" --bottle "$BOTTLE" --create --template win10_64 || die "Could not make the CrossOver bottle."
    echo "In CrossOver, open bottle '$BOTTLE' > Settings and set Graphics to D3DMetal if it is not already."
  fi
  PREFIX_ARGS=(--bottle "$BOTTLE")
  export CX_GRAPHICS_BACKEND=d3dmetal
else
  export WINEPREFIX="$HOME/Library/Application Support/larp-mac/prefix"
  if [ ! -d "$WINEPREFIX" ]; then
    say "Making the Wine prefix (first time only)"
    mkdir -p "$WINEPREFIX"
    WINEDEBUG=-all "$WINE" wineboot -u >/dev/null 2>&1
  fi
  export WINEDLLOVERRIDES="dxgi,d3d12,d3d11=b;${WINEDLLOVERRIDES:-}"
fi

# --- --check-copies: test the in-process memory copy under this Wine, then stop
if [ "$CHECK" = 1 ]; then
  CHECKER="$HERE/bin/wine-copy-check.exe"
  [ -f "$CHECKER" ] || die "bin/wine-copy-check.exe is missing from this kit."
  say "Checking larp's in-process memory copy under this Wine"
  WINEDEBUG=-all "$WINE" ${PREFIX_ARGS[@]+"${PREFIX_ARGS[@]}"} "$(winpath "$CHECKER")" 2>&1 | tee "$LOGS/check-copies.log"
  status=${PIPESTATUS[0]}
  if [ "$status" = 0 ]; then
    echo "All checks passed. The in-process copy is on by default (LARP_WINE_IN_PLACE=0 turns it off)."
  else
    echo "A check failed (exit $status). Start the game with LARP_WINE_IN_PLACE=0 and send logs/check-copies.log."
  fi
  printf 'Press Return to close.'; read -r _; exit "$status"
fi

# --- the game --------------------------------------------------------------
GAME_DIR=""
[ -f "$CONF" ] && [ "$PICK" = 0 ] && GAME_DIR="$(sed -n 's/^game_dir=//p' "$CONF")"
if [ -z "$GAME_DIR" ] || [ ! -f "$GAME_DIR/game_scarlett_master.exe" ]; then
  GAME_DIR="$(osascript -e 'POSIX path of (choose folder with prompt "Choose your game folder (the one with game_scarlett_master.exe and the .rpf files):")' 2>/dev/null)"
  GAME_DIR="${GAME_DIR%/}"
  [ -n "$GAME_DIR" ] || die "No game folder chosen."
  [ -f "$GAME_DIR/game_scarlett_master.exe" ] || die "game_scarlett_master.exe is not in $GAME_DIR"
  printf 'game_dir=%s\n' "$GAME_DIR" > "$CONF"
fi
say "Game: $GAME_DIR"

# --- low-spec settings (written once; edit data/7952987A/settings.ini later) -
SETTINGS="$HERE/data/7952987A/settings.ini"
if [ ! -f "$SETTINGS" ]; then
  mkdir -p "$(dirname "$SETTINGS")"
  cat > "$SETTINGS" <<'INI'
; Written by the Mac launcher for a low-memory Mac. F10 in game changes these.
[picture]
upscaler = off
scaling_mode = 1/2
texture_detail = 2
frame_generation = off
motion_blur = off
INI
fi

# --- larp's switches ---------------------------------------------------------
export LARP_GAME_DIR="$(winpath "$GAME_DIR")"
export LARP_CACHE_DIR="$(winpath "$HERE/cache")"
export LARP_DATA_DIR="$(winpath "$HERE/data")"
export LARP_SHADER_REPLACE="$(winpath "$HERE/bin/shader-replace")"
export LARP_SDL_PATH="$(winpath "$HERE/bin")"
export LARP_MAC_DEFAULTS=1
export LARP_ENHANCED_BARRIERS=assume
export LARP_TEXTURE_DETAIL="$TEXTURES"
export LARP_FRAME_GENERATION=0
export LARP_HOST_MAX_WAVE=32
export LARP_PRELOAD_THREADS=4
export LARP_DSTORAGE_WORKERS=4
export LARP_KEPT_MIPS_MB=256
export LARP_SKIP_INTRO=1
export LARP_TITLE_WATCHDOG=0
export LARP_PERF_OVERLAY=1
export LARP_NO_ADVISOR=1
# Wine / Rosetta / Metal
export ROSETTA_ADVERTISE_AVX=1
export WINEESYNC=1 WINEMSYNC=1
export WINEDEBUG="${WINEDEBUG:--all}"
[ "$HUD" = 1 ] && export MTL_HUD_ENABLED=1

# Budgets: the title's streaming and the layer's GPU share of unified memory.
if [ "$RAM_GB" -le 8 ]; then STREAM=1024; CARD=3000; else STREAM=2000; CARD=$(( RAM_GB * 1024 * 5 / 10 )); fi

LOG="$LOGS/play-$(date +%Y%m%d-%H%M%S).log"
say "Starting ($CONSOLE, textures $TEXTURES levels down, stream budget ${STREAM} MB, card budget ${CARD} MB)"
echo "The first start translates every shader: on this Mac that can take an hour or more. Nothing is frozen."
echo "Log: $LOG"
cd "$HERE/bin" || exit 1
"$WINE" ${PREFIX_ARGS[@]+"${PREFIX_ARGS[@]}"} "$(winpath "$LARP_EXE")" run "$(winpath "$GAME_DIR/game_scarlett_master.exe")" \
  --execute --console "$CONSOLE" --stream-budget "$STREAM" --card-budget "$CARD" 2>&1 | tee "$LOG"
CODE=${PIPESTATUS[0]}

say "larp exited with $CODE"
case "$CODE" in
  0) ;;
  *) grep -iE "error|host device|enhanced barriers|mesh shaders|device removed|unhandled exception" "$LOG" | tail -15
     echo
     echo "Common causes on a Mac:"
     echo " - 'no enhanced barriers' / no ID3D12Device10: this Wine's D3DMetal is too old; use the newest CrossOver or GPTK 3/4."
     echo " - 'mesh shaders: supported=false': D3DMetal lacks mesh shaders; geometry will be missing."
     echo " - illegal instruction: update macOS (15.4+) so Rosetta runs AVX2."
     echo " - out of memory / device removed: try --textures 3, close every other app."
     ;;
esac
printf '\nPress Return to close.'; read -r _
