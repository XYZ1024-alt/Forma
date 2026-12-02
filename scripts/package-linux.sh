#!/usr/bin/env bash
# =============================================================================
# Forma Linux Release Packager (portable .tar.gz + .desktop + install.sh + .sha256)
#
# Builds the release `forma` binary statically linked against Forma's trimmed
# FFmpeg 7.1 LTS bundle, stages `forma`, `forma.png`, `forma.desktop`, a
# user-local `install.sh` helper, and all GPLv2+/third-party licenses, and
# produces `dist/Forma-linux-<arch>-v<version>.tar.gz` + `.sha256`.
# =============================================================================

set -euo pipefail

TARGET=""
FFMPEG_LIB_DIR=""

log() {
  printf '[package-linux] %s\n' "$*" >&2
}

die() {
  printf '[package-linux] ERROR: %s\n' "$*" >&2
  exit 1
}

usage() {
  cat <<'EOF'
Usage: scripts/package-linux.sh [options]

Options:
  --target <triple>       Rust target triple (default: auto-detected Linux host)
                          Supported: x86_64-unknown-linux-gnu, aarch64-unknown-linux-gnu
  --ffmpeg-lib-dir <dir>  FFmpeg static bundle directory (default: .cache/ffmpeg-libs/<target>)
  -h, --help              Show this help message
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --target)         [[ $# -ge 2 ]] || die "$1 requires a value"; TARGET="$2"; shift 2 ;;
    --ffmpeg-lib-dir) [[ $# -ge 2 ]] || die "$1 requires a value"; FFMPEG_LIB_DIR="$2"; shift 2 ;;
    -h|--help)        usage; exit 0 ;;
    *)                die "Unknown option: $1 (use --help)" ;;
  esac
done

[[ "$(uname -s)" == "Linux" ]] || die "scripts/package-linux.sh must be run on Linux."

if [[ -z "$TARGET" ]]; then
  case "$(uname -m)" in
    x86_64)        TARGET="x86_64-unknown-linux-gnu" ;;
    aarch64|arm64) TARGET="aarch64-unknown-linux-gnu" ;;
    *)             die "Unsupported Linux architecture: $(uname -m)" ;;
  esac
fi

case "$TARGET" in
  x86_64-unknown-linux-gnu)  ARCH="x86_64" ;;
  aarch64-unknown-linux-gnu) ARCH="aarch64" ;;
  *)                         die "Unsupported Linux target triple: ${TARGET}" ;;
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

log "Building release binary for ${TARGET}..."
(
  cd "$REPO_ROOT"
  export FORMA_FFMPEG_LIB_DIR="$BUNDLE_ROOT"
  cargo build --release --target "$TARGET" --bin forma
)

BUILT_BIN="${REPO_ROOT}/target/${TARGET}/release/forma"
[[ -s "$BUILT_BIN" ]] || die "Release build did not produce expected binary: ${BUILT_BIN}"
BIN_BYTES="$(wc -c <"$BUILT_BIN" | tr -d '[:space:]')"

# Audit dynamic dependencies: ensure FFmpeg & codecs are statically linked.
if command -v ldd >/dev/null 2>&1; then
  LDD_OUT="$(ldd "$BUILT_BIN" || true)"
  if grep -Eq 'libav(codec|format|filter|util)|libsw(scale|resample)|libx264|libvpx|libdav1d|libwebp|libmp3lame|libopus|libvorbis' <<<"$LDD_OUT"; then
    printf '%s\n' "$LDD_OUT" >&2
    die "Unexpected dynamic link to FFmpeg/codec shared library detected in ${BUILT_BIN}."
  fi
fi

# 3. Parse version from Cargo.toml
CARGO_VERSION="$(sed -nE 's/^version[[:space:]]*=[[:space:]]*"([^"]+)".*/\1/p' "${REPO_ROOT}/Cargo.toml" | head -n 1)"
[[ -n "$CARGO_VERSION" ]] || die "Could not parse package version from Cargo.toml"

# 4. Stage portable directory
PACKAGE_NAME="Forma-linux-${ARCH}"
STAGE_DIR="${REPO_ROOT}/dist/${PACKAGE_NAME}"
rm -rf "$STAGE_DIR"
mkdir -p "${STAGE_DIR}/licenses"

cp -f "$BUILT_BIN" "${STAGE_DIR}/forma"
chmod 0755 "${STAGE_DIR}/forma"
cp -f "${REPO_ROOT}/assets/forma.png" "${STAGE_DIR}/forma.png"

if [[ -f "${REPO_ROOT}/LICENSE" ]]; then
  cp -f "${REPO_ROOT}/LICENSE" "${STAGE_DIR}/licenses/Forma-LICENSE.txt"
fi
cp -f "${BUNDLE_ROOT}/licenses/"* "${STAGE_DIR}/licenses/"

cat >"${STAGE_DIR}/forma.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Name=Forma
Comment=Lightweight system-tray media converter and quick video editor
Exec=forma
Icon=forma
Terminal=false
Categories=AudioVideo;AudioVideoEditing;Utility;
StartupWMClass=forma
EOF

cat >"${STAGE_DIR}/install.sh" <<'EOF'
#!/usr/bin/env bash
# User-local installer for Forma (~/.local/bin, ~/.local/share/applications, icons, licenses)
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PREFIX="${HOME}/.local"
BIN_DIR="${PREFIX}/bin"
APP_DIR="${PREFIX}/share/applications"
ICON_DIR="${PREFIX}/share/icons/hicolor/256x256/apps"
LIC_DIR="${PREFIX}/share/licenses/forma"

if [[ "${1:-}" == "--uninstall" ]]; then
  rm -f "${BIN_DIR}/forma" "${APP_DIR}/forma.desktop" "${ICON_DIR}/forma.png"
  rm -rf "${LIC_DIR}"
  if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "${APP_DIR}" >/dev/null 2>&1 || true
  fi
  printf 'Uninstalled Forma from %s\n' "$PREFIX"
  exit 0
fi

mkdir -p "$BIN_DIR" "$APP_DIR" "$ICON_DIR" "$LIC_DIR"
install -m 0755 "${SCRIPT_DIR}/forma" "${BIN_DIR}/forma"
install -m 0644 "${SCRIPT_DIR}/forma.png" "${ICON_DIR}/forma.png"
cp -f "${SCRIPT_DIR}/licenses/"* "${LIC_DIR}/"

sed "s|^Exec=forma$|Exec=${BIN_DIR}/forma|" "${SCRIPT_DIR}/forma.desktop" >"${APP_DIR}/forma.desktop"
chmod 0644 "${APP_DIR}/forma.desktop"

if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database "${APP_DIR}" >/dev/null 2>&1 || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -q -t -f "${PREFIX}/share/icons/hicolor" >/dev/null 2>&1 || true
fi

printf 'Installed Forma to %s/forma\n' "$BIN_DIR"
printf 'Desktop entry:     %s/forma.desktop\n' "$APP_DIR"
printf 'To uninstall:      %s --uninstall\n' "$0"
EOF
chmod 0755 "${STAGE_DIR}/install.sh"

# 5. Create .tar.gz + .sha256
TAR_NAME="${PACKAGE_NAME}-v${CARGO_VERSION}.tar.gz"
TAR_PATH="${REPO_ROOT}/dist/${TAR_NAME}"
CHECKSUM_PATH="${TAR_PATH}.sha256"
rm -f "$TAR_PATH" "$CHECKSUM_PATH"

log "Creating release archive -> ${TAR_PATH}"
tar -czf "$TAR_PATH" -C "${REPO_ROOT}/dist" "$PACKAGE_NAME"
[[ -s "$TAR_PATH" ]] || die "tar did not produce ${TAR_PATH}"

TAR_BYTES="$(wc -c <"$TAR_PATH" | tr -d '[:space:]')"
TAR_HASH="$(sha256sum "$TAR_PATH" | awk '{print tolower($1)}')"
printf '%s  %s\n' "$TAR_HASH" "$TAR_NAME" >"$CHECKSUM_PATH"

BIN_MIB="$(awk -v b="$BIN_BYTES" 'BEGIN { printf "%.2f", b / 1048576 }')"
TAR_MIB="$(awk -v b="$TAR_BYTES" 'BEGIN { printf "%.2f", b / 1048576 }')"

cat <<EOF
FFmpeg static bundle:     ${BUNDLE_ROOT} (FFmpeg ${FFMPEG_VERSION})
Statically-linked binary: ${BUILT_BIN} (${BIN_BYTES} bytes / ${BIN_MIB} MiB)
Packaged licenses:        ${LICENSE_COUNT} FFmpeg/third-party files
Created portable package: ${STAGE_DIR}
Created release archive:  ${TAR_PATH} (${TAR_BYTES} bytes / ${TAR_MIB} MiB)
SHA-256:                  ${TAR_HASH}
EOF
