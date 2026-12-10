#!/bin/bash
# mac-loader on a Mac (Apple silicon): starts bin/mac-loader.exe through Wine with Apple's
# D3DMetal, with settings for a low-memory Mac such as the 8 GB MacBook Neo.
# No CrossOver needed: the free Game Porting Toolkit build (Wine 7.7 with
# D3DMetal 3.0, installed with Homebrew; this offers to install it) is used
# first. CrossOver 24 or newer works too, and Whisky.
#
# Double-click it in Finder (first time: right-click > Open). Options:
#   --crossover      use CrossOver even when the free toolkit is installed
#   --pick-game      choose the game folder again
#   --textures N     texture detail: 0 full, 1, 2 (default), 3 = lowest
#   --series-x       act as a Series X (needs far more memory; not for 8 GB)
#   --no-hud         no Metal performance HUD
#   --check-copies   test mac-loader's in-process memory copy under this Wine, then stop
# Environment: MAC_LOADER_WINE=/path/to/wine to use a particular Wine.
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
PREFER_CX=0
while [ $# -gt 0 ]; do
  case "$1" in
    --crossover) PREFER_CX=1 ;;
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
  osascript -e "display alert \"mac-loader on Mac\" message \"$(printf '%s' "$*" | sed 's/"/\\"/g')\"" >/dev/null 2>&1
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

# --- mac-loader's files ----------------------------------------------------------
MAC_LOADER_EXE="$HERE/bin/mac-loader.exe"
[ -f "$MAC_LOADER_EXE" ] || die "bin/mac-loader.exe is missing. Download the Mac kit (mac-loader-mac-kit.zip) from the repository's Actions tab, unzip it, and run this from inside it."
[ -d "$HERE/bin/shader-replace" ] || die "bin/shader-replace is missing; use the whole Mac kit zip."

# --- Wine with D3DMetal ----------------------------------------------------
# The free toolkit build first (no CrossOver); CrossOver first with --crossover.
GPTK_APPS=("/Applications/Game Porting Toolkit.app" "$HOME/Applications/Game Porting Toolkit.app")
find_crossover() {
  for app in "/Applications/CrossOver.app" "$HOME/Applications/CrossOver.app"; do
    if [ -x "$app/Contents/SharedSupport/CrossOver/bin/wine" ]; then
      CX_APP="$app"; WINE="$app/Contents/SharedSupport/CrossOver/bin/wine"; KIND=crossover; return 0
    fi
  done
  return 1
}
find_free() {
  for w in \
    "${GPTK_APPS[0]}/Contents/Resources/wine/bin/wine64" \
    "${GPTK_APPS[1]}/Contents/Resources/wine/bin/wine64" \
    "$HOME/Library/Application Support/com.isaacmarovitz.Whisky/Libraries/Wine/bin/wine64" \
    "/usr/local/opt/game-porting-toolkit/bin/wine64"; do
    if [ -x "$w" ]; then WINE="$w"; KIND=wine; return 0; fi
  done
  return 1
}
find_other() {
  for w in \
    "/Applications/Wine Stable.app/Contents/Resources/wine/bin/wine" \
    "/Applications/Wine Devel.app/Contents/Resources/wine/bin/wine" \
    "$(command -v wine64 2>/dev/null)" "$(command -v wine 2>/dev/null)"; do
    if [ -n "$w" ] && [ -x "$w" ]; then WINE="$w"; KIND=wine; return 0; fi
  done
  return 1
}
WINE="${MAC_LOADER_WINE:-}"
KIND=custom
CX_APP=""
if [ -z "$WINE" ]; then
  if [ "$PREFER_CX" = 1 ]; then
    find_crossover || find_free || find_other
  else
    find_free || find_crossover || find_other
  fi
fi
if [ -z "$WINE" ]; then
  say "No Wine with D3DMetal found."
  echo "The free one is Apple's Game Porting Toolkit (Wine 7.7 with D3DMetal 3.0), packaged by Gcenx for Homebrew."
  if command -v brew >/dev/null 2>&1; then
    printf 'Install it now with Homebrew (about 1 GB)? [y/N] '; read -r a
    case "$a" in
      y|Y)
        brew tap gcenx/wine || die "Could not add the gcenx/wine tap."
        brew trust gcenx/wine >/dev/null 2>&1 || true
        brew install --cask gcenx/wine/game-porting-toolkit || die "Homebrew could not install game-porting-toolkit."
        find_free || die "The toolkit installed, but its wine64 was not found in /Applications/Game Porting Toolkit.app."
        ;;
      *) die "A Wine with D3DMetal is needed. Free: brew install --cask gcenx/wine/game-porting-toolkit (or CrossOver 24+)." ;;
    esac
  else
    die "A Wine with D3DMetal is needed. Install Homebrew (brew.sh), then: brew install --cask gcenx/wine/game-porting-toolkit (free). Or CrossOver 24 or newer."
  fi
fi
say "Wine: $WINE ($KIND)"

# Wine 9.0 or newer maps the game's memory with memory placeholders
# (MapViewOfFile3); older ones (the free toolkit's 7.7, CrossOver 22 and 23)
# get plain reservations instead, and lack bcryptprimitives.dll, which
# mac-loader.exe's Rust runtime imports: the kit's stand-in (compat/) goes next to
# mac-loader.exe for them.
OLD_WINE=0
if [ "$KIND" = crossover ]; then
  CX_VERSION="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$CX_APP/Contents/Info.plist" 2>/dev/null)"
  case "${CX_VERSION%%.*}" in
    ''|*[!0-9]*) echo "Note: could not read CrossOver's version." ;;
    *) echo "CrossOver $CX_VERSION"; [ "${CX_VERSION%%.*}" -ge 24 ] || OLD_WINE=1 ;;
  esac
else
  WINE_VERSION="$(WINEDEBUG=-all "$WINE" --version 2>/dev/null | head -n 1)"
  WINE_MAJOR="$(printf '%s' "$WINE_VERSION" | sed -n 's/^wine-\([0-9][0-9]*\)\..*/\1/p')"
  echo "${WINE_VERSION:-Wine version unknown}"
  if [ -n "$WINE_MAJOR" ] && [ "$WINE_MAJOR" -lt 9 ]; then OLD_WINE=1; fi
  # D3DMetal is in the Wine's lib/external (the toolkit's layout).
  WINE_LIB="$(cd "$(dirname "$WINE")/.." && pwd)/lib"
  if [ ! -e "$WINE_LIB/external/D3DMetal.framework" ] && [ ! -e "$WINE_LIB/external/libd3dshared.dylib" ]; then
    GPTK_DMG="$(ls -d /Volumes/*/redist/lib 2>/dev/null | head -n 1)"
    if [ -n "$GPTK_DMG" ] && [ -d "$GPTK_DMG/external" ]; then
      say "D3DMetal is not in this Wine; copying it from the mounted toolkit ($GPTK_DMG)"
      ditto "$GPTK_DMG" "$WINE_LIB" || die "Could not copy D3DMetal into $WINE_LIB."
    else
      echo "Warning: no D3DMetal in this Wine ($WINE_LIB/external). Without it the game's Direct3D 12 goes"
      echo "through vkd3d, which lacks what it needs. Download the Game Porting Toolkit from"
      echo "developer.apple.com/games (free Apple account), open its .dmg, and start this again: it copies"
      echo "redist/lib into the Wine for you."
    fi
  fi
fi
# Whether this Wine has its own bcryptprimitives.dll: asked of its files where
# they can be seen, else read from its version.
NEED_PRNG="$OLD_WINE"
PE_DIR="$(cd "$(dirname "$WINE")/.." && pwd)/lib/wine/x86_64-windows"
if [ -d "$PE_DIR" ]; then
  if [ -e "$PE_DIR/bcryptprimitives.dll" ]; then NEED_PRNG=0; else NEED_PRNG=1; fi
fi
if [ "$OLD_WINE" = 1 ]; then
  echo "Note: Wine before 9.0: no memory placeholders, so mac-loader maps the game's memory without them (experimental)."
fi
COMPAT_DLL="$HERE/compat/bcryptprimitives.dll"
if [ "$NEED_PRNG" = 1 ]; then
  if [ -f "$COMPAT_DLL" ]; then
    cp -f "$COMPAT_DLL" "$HERE/bin/" || die "Could not copy compat/bcryptprimitives.dll into bin/."
  else
    die "compat/bcryptprimitives.dll is missing from this kit; this Wine needs it. Download the newest Mac kit."
  fi
else
  rm -f "$HERE/bin/bcryptprimitives.dll"
fi

PREFIX_ARGS=()
if [ "$KIND" = crossover ]; then
  BOTTLE=mac-loader
  CXBOTTLE="$CX_APP/Contents/SharedSupport/CrossOver/bin/cxbottle"
  if [ ! -d "$HOME/Library/Application Support/CrossOver/Bottles/$BOTTLE" ]; then
    say "Making the CrossOver bottle '$BOTTLE' (Windows 10, 64-bit)"
    "$CXBOTTLE" --bottle "$BOTTLE" --create --template win10_64 || die "Could not make the CrossOver bottle."
    echo "In CrossOver, open bottle '$BOTTLE' > Settings and set Graphics to D3DMetal if it is not already."
  fi
  PREFIX_ARGS=(--bottle "$BOTTLE")
  export CX_GRAPHICS_BACKEND=d3dmetal
else
  export WINEPREFIX="$HOME/Library/Application Support/mac-loader-mac/prefix"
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
  say "Checking mac-loader's in-process memory copy under this Wine"
  WINEDEBUG=-all "$WINE" ${PREFIX_ARGS[@]+"${PREFIX_ARGS[@]}"} "$(winpath "$CHECKER")" 2>&1 | tee "$LOGS/check-copies.log"
  status=${PIPESTATUS[0]}
  if [ "$status" = 0 ]; then
    echo "All checks passed. The in-process copy is on by default (MAC_LOADER_WINE_IN_PLACE=0 turns it off)."
  else
    echo "A check failed (exit $status). Start the game with MAC_LOADER_WINE_IN_PLACE=0 and send logs/check-copies.log."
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

# --- mac-loader's switches ---------------------------------------------------------
export MAC_LOADER_GAME_DIR="$(winpath "$GAME_DIR")"
export MAC_LOADER_CACHE_DIR="$(winpath "$HERE/cache")"
export MAC_LOADER_DATA_DIR="$(winpath "$HERE/data")"
export MAC_LOADER_SHADER_REPLACE="$(winpath "$HERE/bin/shader-replace")"
export MAC_LOADER_SDL_PATH="$(winpath "$HERE/bin")"
export MAC_LOADER_MAC_DEFAULTS=1
export MAC_LOADER_ENHANCED_BARRIERS=assume
export MAC_LOADER_TEXTURE_DETAIL="$TEXTURES"
export MAC_LOADER_FRAME_GENERATION=0
export MAC_LOADER_HOST_MAX_WAVE=32
export MAC_LOADER_PRELOAD_THREADS=4
export MAC_LOADER_DSTORAGE_WORKERS=4
export MAC_LOADER_KEPT_MIPS_MB=256
export MAC_LOADER_SKIP_INTRO=1
export MAC_LOADER_TITLE_WATCHDOG=0
export MAC_LOADER_PERF_OVERLAY=1
export MAC_LOADER_NO_ADVISOR=1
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
"$WINE" ${PREFIX_ARGS[@]+"${PREFIX_ARGS[@]}"} "$(winpath "$MAC_LOADER_EXE")" run "$(winpath "$GAME_DIR/game_scarlett_master.exe")" \
  --execute --console "$CONSOLE" --stream-budget "$STREAM" --card-budget "$CARD" 2>&1 | tee "$LOG"
CODE=${PIPESTATUS[0]}

say "mac-loader exited with $CODE"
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
