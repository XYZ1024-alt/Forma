#!/usr/bin/env bash
# =============================================================================
# Forma macOS Release Packager (.app bundle + ad-hoc codesign + .dmg + .sha256)
#
# Builds the release `forma` binary statically linked against Forma's trimmed
# FFmpeg 7.1 LTS bundle, wraps it into an ad-hoc signed `Forma.app` menu-bar
# bundle with multi-resolution `forma.icns` and GPLv2+/third-party licenses,
# and creates `dist/Forma-macos-<arch>-v<version>.dmg` + `.sha256`.
# =============================================================================

set -euo pipefail

TARGET=""
FFMPEG_LIB_DIR=""
DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-11.0}"

log() {
  printf '[package-macos] %s\n' "$*" >&2
}

die() {
  printf '[package-macos] ERROR: %s\n' "$*" >&2
  exit 1
}

usage() {
  cat <<'EOF'
Usage: scripts/package-macos.sh [options]

Options:
  --target <triple>             Rust target triple (default: auto-detected macOS host)
                                Supported: aarch64-apple-darwin, x86_64-apple-darwin
  --ffmpeg-lib-dir <dir>        FFmpeg static bundle directory (default: .cache/ffmpeg-libs/<target>)
  --deployment-target <ver>     MACOSX_DEPLOYMENT_TARGET (default: 11.0)
  -h, --help                    Show this help message
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --target)            [[ $# -ge 2 ]] || die "$1 requires a value"; TARGET="$2"; shift 2 ;;
    --ffmpeg-lib-dir)    [[ $# -ge 2 ]] || die "$1 requires a value"; FFMPEG_LIB_DIR="$2"; shift 2 ;;
    --deployment-target) [[ $# -ge 2 ]] || die "$1 requires a value"; DEPLOYMENT_TARGET="$2"; shift 2 ;;
    -h|--help)           usage; exit 0 ;;
    *)                   die "Unknown option: $1 (use --help)" ;;
  esac
done

[[ "$(uname -s)" == "Darwin" ]] || die "scripts/package-macos.sh must be run on macOS."

if [[ -z "$TARGET" ]]; then
  case "$(uname -m)" in
    arm64|aarch64) TARGET="aarch64-apple-darwin" ;;
    x86_64)        TARGET="x86_64-apple-darwin" ;;
    *)             die "Unsupported macOS architecture: $(uname -m)" ;;
  esac
fi

case "$TARGET" in
  aarch64-apple-darwin) ARCH="aarch64" ;;
  x86_64-apple-darwin)  ARCH="x86_64" ;;
  *)                    die "Unsupported macOS target triple: ${TARGET}" ;;
esac

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"

if [[ -z "$FFMPEG_LIB_DIR" ]]; then
  FFMPEG_LIB_DIR="${REPO_ROOT}/.cache/ffmpeg-libs/${TARGET}"
fi

[[ -d "$FFMPEG_LIB_DIR" ]] \
  || die "FFmpeg static bundle directory does not exist: ${FFMPEG_LIB_DIR}. Run './scripts/fetch-ffmpeg-libs.sh --target ${TARGET}' or pass --ffmpeg-lib-dir <path>."
BUNDLE_ROOT="$(cd "$FFMPEG_LIB_DIR" && pwd)"

# 1. Validate FFmpeg static dev bundle
for dir in include lib licenses; do
  [[ -d "${BUNDLE_ROOT}/${dir}" ]] || die "FFmpeg static bundle is missing directory: ${BUNDLE_ROOT}/${dir}"
done
[[ -f "${BUNDLE_ROOT}/manifest.json" ]] || die "FFmpeg static bundle is missing manifest.json"

for hdr in \
  libavfilter/avfilter.h \
  libavformat/avformat.h \
  libavcodec/avcodec.h \
  libswscale/swscale.h \
  libswresample/swresample.h \
  libavutil/avutil.h; do
  [[ -f "${BUNDLE_ROOT}/include/${hdr}" ]] || die "FFmpeg bundle is missing header: ${BUNDLE_ROOT}/include/${hdr}"
done

BUNDLE_META="$(python3 - "${BUNDLE_ROOT}/manifest.json" "$TARGET" <<'PY'
import json, sys
with open(sys.argv[1], "r", encoding="utf-8") as fh:
    m = json.load(fh)
for key in ("ffmpeg_version", "target", "crt", "link_libs", "system_libs"):
    if key not in m:
        raise SystemExit(f"manifest.json missing '{key}'")
if m["target"] != sys.argv[2]:
    raise SystemExit(f"target mismatch: expected '{sys.argv[2]}', got '{m['target']}'")
if not m["link_libs"]:
    raise SystemExit("manifest.json link_libs is empty")
print(m["ffmpeg_version"])
for lib in m["link_libs"]:
    print("LIB:" + str(lib))
PY
)"
FFMPEG_VERSION="$(sed -n '1p' <<<"$BUNDLE_META")"
while IFS= read -r line; do
  [[ "$line" == LIB:* ]] || continue
  lib_name="${line#LIB:}"
  lib_file="${BUNDLE_ROOT}/lib/lib${lib_name}.a"
  [[ -s "$lib_file" ]] || die "FFmpeg bundle is missing or has empty static library: ${lib_file}"
done <<<"$BUNDLE_META"

LICENSE_COUNT="$(find "${BUNDLE_ROOT}/licenses" -maxdepth 1 -type f | wc -l | tr -d '[:space:]')"
[[ "$LICENSE_COUNT" -gt 0 ]] || die "FFmpeg bundle licenses/ directory contains no files"

# 2. Verify Rust target & build release binary
if command -v rustup >/dev/null 2>&1; then
  if ! rustup target list --installed | grep -Fxq "$TARGET"; then
    die "Rust target '${TARGET}' is not installed. Run 'rustup target add ${TARGET}'."
  fi
fi

log "Building release binary for ${TARGET} (MACOSX_DEPLOYMENT_TARGET=${DEPLOYMENT_TARGET})..."
(
  cd "$REPO_ROOT"
  export FORMA_FFMPEG_LIB_DIR="$BUNDLE_ROOT"
  export MACOSX_DEPLOYMENT_TARGET="$DEPLOYMENT_TARGET"
  cargo build --release --target "$TARGET" --bin forma
)

BUILT_BIN="${REPO_ROOT}/target/${TARGET}/release/forma"
[[ -s "$BUILT_BIN" ]] || die "Release build did not produce expected binary: ${BUILT_BIN}"
BIN_BYTES="$(wc -c <"$BUILT_BIN" | tr -d '[:space:]')"

# Audit dynamic dependencies: ensure zero Homebrew / local FFmpeg dylibs leaked in.
OTOOL_OUT="$(otool -L "$BUILT_BIN")"
if grep -Eq '(/opt/homebrew|/usr/local/Cellar|/usr/local/opt|libav(codec|format|filter|util)|libsw(scale|resample)|libx264|libvpx|libdav1d)' <<<"$OTOOL_OUT"; then
  printf '%s\n' "$OTOOL_OUT" >&2
  die "Unexpected non-system dynamic library dependency detected in ${BUILT_BIN}."
fi

# 3. Parse version from Cargo.toml
CARGO_VERSION="$(sed -nE 's/^version[[:space:]]*=[[:space:]]*"([^"]+)".*/\1/p' "${REPO_ROOT}/Cargo.toml" | head -n 1)"
[[ -n "$CARGO_VERSION" ]] || die "Could not parse package version from Cargo.toml"

# 4. Build multi-resolution forma.icns from assets/forma.png
WORK_TMP="$(mktemp -d "${TMPDIR:-/tmp}/forma-pkg-macos.XXXXXX")"
cleanup() {
  rm -rf "$WORK_TMP"
}
trap cleanup EXIT

ICON_PNG="${REPO_ROOT}/assets/forma.png"
[[ -f "$ICON_PNG" ]] || die "Missing app icon PNG: ${ICON_PNG}"
ICONSET_DIR="${WORK_TMP}/forma.iconset"
ICNS_PATH="${WORK_TMP}/forma.icns"
mkdir -p "$ICONSET_DIR"

sips -z 16 16   "$ICON_PNG" --out "${ICONSET_DIR}/icon_16x16.png" >/dev/null
sips -z 32 32   "$ICON_PNG" --out "${ICONSET_DIR}/icon_16x16@2x.png" >/dev/null
sips -z 32 32   "$ICON_PNG" --out "${ICONSET_DIR}/icon_32x32.png" >/dev/null
sips -z 64 64   "$ICON_PNG" --out "${ICONSET_DIR}/icon_32x32@2x.png" >/dev/null
sips -z 128 128 "$ICON_PNG" --out "${ICONSET_DIR}/icon_128x128.png" >/dev/null
sips -z 256 256 "$ICON_PNG" --out "${ICONSET_DIR}/icon_128x128@2x.png" >/dev/null
sips -z 256 256 "$ICON_PNG" --out "${ICONSET_DIR}/icon_256x256.png" >/dev/null
iconutil -c icns "$ICONSET_DIR" -o "$ICNS_PATH"
[[ -s "$ICNS_PATH" ]] || die "Failed to generate ${ICNS_PATH}"

# 5. Assemble Forma.app bundle
PACKAGE_NAME="Forma-macos-${ARCH}"
STAGE_DIR="${REPO_ROOT}/dist/${PACKAGE_NAME}"
APP_DIR="${STAGE_DIR}/Forma.app"
rm -rf "$STAGE_DIR"
mkdir -p "${APP_DIR}/Contents/MacOS" "${APP_DIR}/Contents/Resources/licenses" "${STAGE_DIR}/licenses"

cp -f "$BUILT_BIN" "${APP_DIR}/Contents/MacOS/forma"
chmod 0755 "${APP_DIR}/Contents/MacOS/forma"
cp -f "$ICNS_PATH" "${APP_DIR}/Contents/Resources/forma.icns"

if [[ -f "${REPO_ROOT}/LICENSE" ]]; then
  cp -f "${REPO_ROOT}/LICENSE" "${APP_DIR}/Contents/Resources/licenses/Forma-LICENSE.txt"
  cp -f "${REPO_ROOT}/LICENSE" "${STAGE_DIR}/licenses/Forma-LICENSE.txt"
fi
cp -f "${BUNDLE_ROOT}/licenses/"* "${APP_DIR}/Contents/Resources/licenses/"
cp -f "${BUNDLE_ROOT}/licenses/"* "${STAGE_DIR}/licenses/"

cat >"${APP_DIR}/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleDisplayName</key>
  <string>Forma</string>
  <key>CFBundleExecutable</key>
  <string>forma</string>
  <key>CFBundleIconFile</key>
  <string>forma</string>
  <key>CFBundleIdentifier</key>
  <string>io.github.xyz1024.forma</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>Forma</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>${CARGO_VERSION}</string>
  <key>CFBundleVersion</key>
  <string>${CARGO_VERSION}</string>
  <key>LSMinimumSystemVersion</key>
  <string>${DEPLOYMENT_TARGET}</string>
  <key>LSUIElement</key>
  <true/>
  <key>NSHighResolutionCapable</key>
  <true/>
  <key>NSSupportsAutomaticGraphicsSwitching</key>
  <true/>
</dict>
</plist>
EOF

# 6. Ad-hoc sign Forma.app (required on Apple Silicon macOS)
log "Ad-hoc signing Forma.app..."
codesign --force --deep --sign - "$APP_DIR"
codesign --verify --deep --strict "$APP_DIR"

# 7. Create compressed .dmg with /Applications symlink + .sha256 checksum
DMG_STAGE="${WORK_TMP}/dmg-stage"
mkdir -p "$DMG_STAGE"
cp -R "$APP_DIR" "${DMG_STAGE}/Forma.app"
cp -R "${STAGE_DIR}/licenses" "${DMG_STAGE}/licenses"
ln -s /Applications "${DMG_STAGE}/Applications"

DMG_NAME="${PACKAGE_NAME}-v${CARGO_VERSION}.dmg"
DMG_PATH="${REPO_ROOT}/dist/${DMG_NAME}"
CHECKSUM_PATH="${DMG_PATH}.sha256"
rm -f "$DMG_PATH" "$CHECKSUM_PATH"

log "Creating compressed DMG -> ${DMG_PATH}"
DMG_CREATED=0
for attempt in 1 2 3; do
  rm -f "$DMG_PATH"
  if hdiutil create \
    -volname "Forma ${CARGO_VERSION}" \
    -srcfolder "$DMG_STAGE" \
    -ov \
    -format UDZO \
    "$DMG_PATH" >/dev/null; then
    DMG_CREATED=1
    break
  fi
  log "hdiutil create failed on attempt ${attempt}/3; retrying..."
  sleep 3
done
[[ "$DMG_CREATED" -eq 1 ]] || die "hdiutil failed to create ${DMG_PATH} after 3 attempts"

[[ -s "$DMG_PATH" ]] || die "hdiutil did not produce ${DMG_PATH}"
DMG_BYTES="$(wc -c <"$DMG_PATH" | tr -d '[:space:]')"
DMG_HASH="$(shasum -a 256 "$DMG_PATH" | awk '{print tolower($1)}')"
printf '%s  %s\n' "$DMG_HASH" "$DMG_NAME" >"$CHECKSUM_PATH"

BIN_MIB="$(awk -v b="$BIN_BYTES" 'BEGIN { printf "%.2f", b / 1048576 }')"
DMG_MIB="$(awk -v b="$DMG_BYTES" 'BEGIN { printf "%.2f", b / 1048576 }')"

cat <<EOF
FFmpeg static bundle:     ${BUNDLE_ROOT} (FFmpeg ${FFMPEG_VERSION})
Statically-linked binary: ${BUILT_BIN} (${BIN_BYTES} bytes / ${BIN_MIB} MiB)
Packaged licenses:        ${LICENSE_COUNT} FFmpeg/third-party files
Created app bundle:       ${APP_DIR}
Created release DMG:      ${DMG_PATH} (${DMG_BYTES} bytes / ${DMG_MIB} MiB)
SHA-256:                  ${DMG_HASH}
EOF
