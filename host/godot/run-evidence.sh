#!/usr/bin/env bash
# Headless evidence run of the Godot leaf-legacy host spike.
#
# Pumps the engine through scripted click-throughs against owner-local retail
# game files and writes a JSON evidence report with per-stop RGBA SHA-256
# hashes, for comparison against the validated Rust harness evidence.
#
# Required environment:
#   GODOT          Godot 4.5.1 mono Linux editor binary
#   DOTNET_ROOT    directory containing the .NET 9 dotnet executable
#   LL_GAME_DIR    owner-local retail game directory (BAK.PAK/GRP.PAK/SDT.PAK)
#   LL_FONT        Unicode TTF/OTF fallback font path
#
# Optional:
#   LL_EVIDENCE_OUT   evidence JSON output path (default /tmp/godot-evidence.json)
#   LL_INPUT_ADVANCES scripted clicks before stopping (default 200)
#   LL_FFI            path to libleaflegacy_ffi.so (default: project copy)

set -euo pipefail

: "${GODOT:?set GODOT to the Godot 4.5.1 mono editor binary}"
: "${DOTNET_ROOT:?set DOTNET_ROOT to the .NET SDK directory}"
: "${LL_GAME_DIR:?set LL_GAME_DIR to the owner-local retail game directory}"
: "${LL_FONT:?set LL_FONT to a Unicode TTF/OTF font path}"

PROJECT_DIR=$(cd "$(dirname "$0")" && pwd)
export LL_EVIDENCE_OUT=${LL_EVIDENCE_OUT:-/tmp/godot-evidence.json}
export LL_INPUT_ADVANCES=${LL_INPUT_ADVANCES:-200}

if [[ -n ${LL_FFI:-} ]]; then
  cp "$LL_FFI" "$PROJECT_DIR/libleaflegacy_ffi.so"
fi
[[ -f $PROJECT_DIR/libleaflegacy_ffi.so ]] || {
  echo "missing libleaflegacy_ffi.so in $PROJECT_DIR; build leaflegacy-ffi and copy it, or set LL_FFI" >&2
  exit 1
}

cd "$PROJECT_DIR"
export PATH="$DOTNET_ROOT:$PATH"

# Build the managed assembly through the editor so .godot/mono/temp is fresh.
"$GODOT" --headless --build-solutions --path . --quit >/dev/null 2>&1 || true

rm -f "$LL_EVIDENCE_OUT"
exec stdbuf -oL -eL "$GODOT" --headless --path .
