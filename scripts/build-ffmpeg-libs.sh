#!/usr/bin/env bash
# =============================================================================
# Forma Trimmed FFmpeg 7.1 LTS Static Library Builder
#
# Builds reproducible, aggressively trimmed static libraries for:
#   libavfilter, libavformat, libavcodec, libswscale, libswresample, libavutil
# plus all required external static C libraries:
#   zlib, libogg, libvorbis, opus, libwebp (libwebp + libwebpmux + libsharpyuv),
#   lame (libmp3lame), x264 (GPLv2+), libvpx (VP9 encoder), dav1d (AV1 decoder).
#
# Primary Stage 1 target:
#   x86_64-pc-windows-msvc  (MSVC /MD dynamic release CRT, zero /MT conflicts)
#
# Extensible target architecture:
#   aarch64-apple-darwin, x86_64-apple-darwin, x86_64-unknown-linux-gnu
#
# Output bundle layout (<output-dir>):
#   include/       FFmpeg public headers (libav*, libsw*)
#   lib/           Normalized static libraries (<name>.lib on MSVC, lib<name>.a on Unix)
#   licenses/      FFmpeg GPLv2+ & LGPLv2.1 + all third-party library licenses
#   manifest.json  Machine-readable target, CRT, link order, system libs, inventory
#
# License note:
#   Combined binary includes --enable-gpl and libx264 (GPLv2+). Distribute all
#   files under licenses/ alongside any binary statically linked with this bundle.
# =============================================================================

set -euo pipefail

# -----------------------------------------------------------------------------
# Pinned upstream versions & verified official source URLs
# -----------------------------------------------------------------------------
readonly FFMPEG_VERSION="7.1.5"
readonly FFMPEG_URLS=(
  "https://ffmpeg.org/releases/ffmpeg-${FFMPEG_VERSION}.tar.xz"
  "https://github.com/FFmpeg/FFmpeg/archive/refs/tags/n${FFMPEG_VERSION}.tar.gz"
)

readonly ZLIB_VERSION="1.3.2"
readonly ZLIB_URLS=(
  "https://github.com/madler/zlib/archive/refs/tags/v${ZLIB_VERSION}.tar.gz"
  "https://github.com/madler/zlib/releases/download/v${ZLIB_VERSION}/zlib-${ZLIB_VERSION}.tar.xz"
)

readonly OGG_VERSION="1.3.6"
readonly OGG_URLS=(
  "https://downloads.xiph.org/releases/ogg/libogg-${OGG_VERSION}.tar.xz"
  "https://github.com/xiph/ogg/releases/download/v${OGG_VERSION}/libogg-${OGG_VERSION}.tar.xz"
  "https://github.com/xiph/ogg/archive/refs/tags/v${OGG_VERSION}.tar.gz"
)

readonly VORBIS_VERSION="1.3.7"
readonly VORBIS_URLS=(
  "https://downloads.xiph.org/releases/vorbis/libvorbis-${VORBIS_VERSION}.tar.xz"
  "https://github.com/xiph/vorbis/releases/download/v${VORBIS_VERSION}/libvorbis-${VORBIS_VERSION}.tar.xz"
  "https://github.com/xiph/vorbis/archive/refs/tags/v${VORBIS_VERSION}.tar.gz"
)

readonly OPUS_VERSION="1.5.2"
readonly OPUS_URLS=(
  "https://downloads.xiph.org/releases/opus/opus-${OPUS_VERSION}.tar.gz"
  "https://github.com/xiph/opus/releases/download/v${OPUS_VERSION}/opus-${OPUS_VERSION}.tar.gz"
)

readonly WEBP_VERSION="1.6.0"
readonly WEBP_URLS=(
  "https://storage.googleapis.com/downloads.webmproject.org/releases/webp/libwebp-${WEBP_VERSION}.tar.gz"
  "https://github.com/webmproject/libwebp/archive/refs/tags/v${WEBP_VERSION}.tar.gz"
)

readonly LAME_VERSION="3.100"
readonly LAME_URLS=(
  "https://downloads.sourceforge.net/project/lame/lame/${LAME_VERSION}/lame-${LAME_VERSION}.tar.gz"
  "https://deb.debian.org/debian/pool/main/l/lame/lame_${LAME_VERSION}.orig.tar.gz"
  "https://ftp.osuosl.org/pub/blfs/conglomeration/lame/lame-${LAME_VERSION}.tar.gz"
)

# VideoLAN x264 stable branch pinned commit (use GitHub mirror tarball first to
# avoid code.videolan.org HTTP anti-bot challenge, with git clone fallback).
readonly X264_COMMIT="b35605ace3ddf7c1a5d67a2eb553f034aef41d55"
readonly X264_VERSION="stable-${X264_COMMIT:0:12}"
readonly X264_URLS=(
  "https://github.com/mirror/x264/archive/${X264_COMMIT}.tar.gz"
)
readonly X264_GIT_URL="https://code.videolan.org/videolan/x264.git"

readonly VPX_VERSION="1.15.2"
readonly VPX_URLS=(
  "https://github.com/webmproject/libvpx/archive/refs/tags/v${VPX_VERSION}.tar.gz"
)

readonly DAV1D_VERSION="1.5.5"
readonly DAV1D_URLS=(
  "https://downloads.videolan.org/pub/videolan/dav1d/${DAV1D_VERSION}/dav1d-${DAV1D_VERSION}.tar.xz"
  "https://github.com/videolan/dav1d/archive/refs/tags/${DAV1D_VERSION}.tar.gz"
)

# -----------------------------------------------------------------------------
# Component inventory (cross-checked against src/formats.rs & src/video_edit.rs)
# -----------------------------------------------------------------------------
# All 15 Forma encoders (+ libwebp_anim for animated WebP + rawvideo for RGBA preview)
readonly FFMPEG_ENCODERS=(
  mjpeg
  png
  libwebp
  libwebp_anim
  bmp
  tiff
  gif
  libx264
  aac
  libvpx_vp9
  libopus
  mpeg4
  libmp3lame
  pcm_s16le
  flac
  libvorbis
  rawvideo
)

# Curated practical decoders (software AV1 via libdav1d; built-in av1 is hwaccel-only)
readonly FFMPEG_DECODERS=(
  # Video & image
  h264
  hevc
  vp8
  vp9
  libdav1d
  mpeg4
  mpeg2video
  prores
  mjpeg
  png
  webp
  bmp
  tiff
  gif
  rawvideo
  # Audio
  aac
  mp3
  mp3float
  opus
  vorbis
  flac
  ac3
  eac3
  alac
  pcm_s16le
  pcm_s16be
  pcm_s24le
  pcm_s24be
  pcm_s32le
  pcm_s32be
  pcm_u8
  pcm_f32le
  pcm_f64le
)

# Output container muxers (.m4a maps to ipod; .webp maps to webp; stills map to image2)
readonly FFMPEG_MUXERS=(
  mp4
  mov
  ipod
  matroska
  webm
  avi
  gif
  mp3
  wav
  flac
  ogg
  opus
  image2
  webp
  rawvideo
  null
)

# Input container & pipe demuxers
readonly FFMPEG_DEMUXERS=(
  mov
  matroska
  avi
  gif
  mp3
  wav
  flac
  aac
  ogg
  image2
  image2pipe
  image_jpeg_pipe
  image_png_pipe
  image_webp_pipe
  image_bmp_pipe
  image_tiff_pipe
  image_gif_pipe
  mjpeg
  rawvideo
  mpegts
  mpegps
  ivf
  h264
  hevc
)

readonly FFMPEG_PARSERS=(
  h264
  hevc
  vp8
  vp9
  av1
  mpeg4video
  mpegvideo
  mjpeg
  png
  webp
  bmp
  gif
  aac
  mpegaudio
  opus
  vorbis
  flac
  ac3
)

# Note: configure name `dump_extradata` registers runtime BSF name `"dump_extra"`.
readonly FFMPEG_BSFS=(
  aac_adtstoasc
  h264_mp4toannexb
  hevc_mp4toannexb
  extract_extradata
  dump_extradata
  vp9_superframe
  vp9_superframe_split
  av1_frame_split
  av1_frame_merge
  null
)

# Note: buffer, buffersink, abuffer, abuffersink are unconditionally compiled into
# libavfilter in FFmpeg 7.1.x (double-space extern in libavfilter/allfilters.c),
# and are verified at runtime by scripts/ffmpeg-smoke-test.c.
readonly FFMPEG_FILTERS=(
  # Video filters used by src/formats.rs and src/video_edit.rs
  scale
  crop
  pad
  transpose
  hflip
  vflip
  fps
  split
  palettegen
  paletteuse
  setpts
  # Audio filters used by src/video_edit.rs
  volume
  atempo
  # Auto-inserted & C-API filtergraph plumbing filters
  aresample
  format
  aformat
  null
  anull
  nullsink
  anullsink
  trim
  atrim
  asetpts
  asetnsamples
  setsar
)

readonly FFMPEG_PROTOCOLS=(
  file
  pipe
)

# Canonical static library link order (dependents first -> dependencies last)
readonly BUNDLE_LINK_LIBS=(
  avfilter
  avformat
  avcodec
  swscale
  swresample
  avutil
  x264
  vpx
  dav1d
  webpmux
  webp
  sharpyuv
  mp3lame
  opus
  vorbisenc
  vorbis
  ogg
  zlib
)

# -----------------------------------------------------------------------------
# Logging & helper utilities
# -----------------------------------------------------------------------------
log() {
  printf '[build-ffmpeg-libs] %s\n' "$*" >&2
}

die() {
  printf '[build-ffmpeg-libs] ERROR: %s\n' "$*" >&2
  exit 1
}

usage() {
  cat <<'EOF'
Usage: scripts/build-ffmpeg-libs.sh [options]

Options:
  --target <triple>     Target triple (default: auto-detected host target)
                        Supported: x86_64-pc-windows-msvc (Stage 1 primary),
                                   aarch64-apple-darwin, x86_64-apple-darwin,
                                   x86_64-unknown-linux-gnu
  --output <dir>        Output bundle directory (default: dist/ffmpeg-libs/<target>)
  --work-dir <dir>      Build scratch directory (default: .work/ffmpeg-build/<target>)
  --cache-dir <dir>     Source tarball cache directory (default: .work/ffmpeg-sources)
  --jobs <N>            Parallel build jobs (default: detected CPU count)
  --print-version       Print pinned FFmpeg version and exit
  -h, --help            Show this help message
EOF
}

detect_host_target() {
  local uname_s uname_m
  uname_s="$(uname -s)"
  uname_m="$(uname -m)"
  case "$uname_s" in
    MINGW*|MSYS*|CYGWIN*)
      printf 'x86_64-pc-windows-msvc'
      ;;
    Darwin)
      case "$uname_m" in
        arm64|aarch64) printf 'aarch64-apple-darwin' ;;
        x86_64)        printf 'x86_64-apple-darwin' ;;
        *)             die "Unsupported macOS architecture: $uname_m" ;;
      esac
      ;;
    Linux)
      case "$uname_m" in
        x86_64)        printf 'x86_64-unknown-linux-gnu' ;;
        aarch64|arm64) printf 'aarch64-unknown-linux-gnu' ;;
        *)             die "Unsupported Linux architecture: $uname_m" ;;
      esac
      ;;
    *)
      die "Unsupported host OS: $uname_s"
      ;;
  esac
}

detect_jobs() {
  if command -v nproc >/dev/null 2>&1; then
    nproc
  elif command -v sysctl >/dev/null 2>&1 && sysctl -n hw.ncpu >/dev/null 2>&1; then
    sysctl -n hw.ncpu
  elif [[ -n "${NUMBER_OF_PROCESSORS:-}" ]]; then
    printf '%s' "$NUMBER_OF_PROCESSORS"
  else
    printf '4'
  fi
}

to_native_path() {
  local p="$1"
  if [[ "$TARGET_KIND" == "windows-msvc" ]]; then
    cygpath -m "$p"
  else
    printf '%s' "$p"
  fi
}

# -----------------------------------------------------------------------------
# Argument parsing
# -----------------------------------------------------------------------------
TARGET=""
OUTPUT_DIR=""
WORK_DIR=""
CACHE_DIR=""
JOBS=""

while [[ $# -gt 0 ]]; do
  case "$1" in
    --target)
      [[ $# -ge 2 ]] || die "--target requires a value"
      TARGET="$2"
      shift 2
      ;;
    --output)
      [[ $# -ge 2 ]] || die "--output requires a value"
      OUTPUT_DIR="$2"
      shift 2
      ;;
    --work-dir)
      [[ $# -ge 2 ]] || die "--work-dir requires a value"
      WORK_DIR="$2"
      shift 2
      ;;
    --cache-dir)
      [[ $# -ge 2 ]] || die "--cache-dir requires a value"
      CACHE_DIR="$2"
      shift 2
      ;;
    --jobs)
      [[ $# -ge 2 ]] || die "--jobs requires a value"
      JOBS="$2"
      shift 2
      ;;
    --print-version)
      printf '%s\n' "$FFMPEG_VERSION"
      exit 0
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      die "Unknown option: $1 (use --help)"
      ;;
  esac
done

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"

if [[ -z "$TARGET" ]]; then
  TARGET="$(detect_host_target)"
fi
if [[ -z "$JOBS" ]]; then
  JOBS="$(detect_jobs)"
fi

case "$TARGET" in
  x86_64-pc-windows-msvc)
    TARGET_KIND="windows-msvc"
    TARGET_ARCH="x86_64"
    CRT_MODE="/MD"
    LIB_EXT=".lib"
    ;;
  aarch64-apple-darwin)
    TARGET_KIND="macos"
    TARGET_ARCH="aarch64"
    CRT_MODE="system"
    LIB_EXT=".a"
    ;;
  x86_64-apple-darwin)
    TARGET_KIND="macos"
    TARGET_ARCH="x86_64"
    CRT_MODE="system"
    LIB_EXT=".a"
    ;;
  x86_64-unknown-linux-gnu)
    TARGET_KIND="linux"
    TARGET_ARCH="x86_64"
    CRT_MODE="glibc"
    LIB_EXT=".a"
    ;;
  aarch64-unknown-linux-gnu)
    TARGET_KIND="linux"
    TARGET_ARCH="aarch64"
    CRT_MODE="glibc"
    LIB_EXT=".a"
    ;;
  *)
    die "Unsupported target triple: $TARGET"
    ;;
esac

if [[ -z "$OUTPUT_DIR" ]]; then
  OUTPUT_DIR="${REPO_ROOT}/dist/ffmpeg-libs/${TARGET}"
fi
if [[ -z "$WORK_DIR" ]]; then
  WORK_DIR="${REPO_ROOT}/.work/ffmpeg-build/${TARGET}"
fi
if [[ -z "$CACHE_DIR" ]]; then
  CACHE_DIR="${REPO_ROOT}/.work/ffmpeg-sources"
fi

mkdir -p "$OUTPUT_DIR" "$WORK_DIR" "$CACHE_DIR"
OUTPUT_DIR="$(cd "$OUTPUT_DIR" && pwd)"
WORK_DIR="$(cd "$WORK_DIR" && pwd)"
CACHE_DIR="$(cd "$CACHE_DIR" && pwd)"

SRC_ROOT="${WORK_DIR}/src"
BUILD_ROOT="${WORK_DIR}/build"
PREFIX="${WORK_DIR}/prefix"
WRAPPER_BIN="${WORK_DIR}/bin"

mkdir -p "$SRC_ROOT" "$BUILD_ROOT" "$PREFIX/include" "$PREFIX/lib/pkgconfig" "$WRAPPER_BIN"

PREFIX_NATIVE="$(to_native_path "$PREFIX")"

log "Target:     ${TARGET} (${TARGET_KIND}, arch=${TARGET_ARCH}, crt=${CRT_MODE})"
log "FFmpeg:     ${FFMPEG_VERSION}"
log "Output dir: ${OUTPUT_DIR}"
log "Work dir:   ${WORK_DIR}"
log "Cache dir:  ${CACHE_DIR}"
log "Jobs:       ${JOBS}"

# -----------------------------------------------------------------------------
# Toolchain validation & Windows MSVC environment guards
# -----------------------------------------------------------------------------
require_tool() {
  local tool="$1"
  command -v "$tool" >/dev/null 2>&1 || die "Required tool not found on PATH: $tool"
}

setup_windows_msvc_env() {
  require_tool cl.exe
  require_tool lib.exe
  require_tool dumpbin.exe
  require_tool msbuild.exe
  require_tool cmake
  require_tool ninja
  require_tool meson
  require_tool nasm
  require_tool make
  require_tool perl
  require_tool curl
  require_tool tar
  require_tool pkg-config

  # CRITICAL GUARD: MSYS2 ships /usr/bin/link.exe (GNU coreutils hardlink tool),
  # which shadows Microsoft's link.exe if /usr/bin precedes the MSVC bin directory.
  local msvc_bin_dir resolved_link
  msvc_bin_dir="$(dirname "$(command -v cl.exe)")"
  export PATH="${msvc_bin_dir}:${PATH}"

  resolved_link="$(command -v link.exe || true)"
  if [[ -z "$resolved_link" || "$resolved_link" == "/usr/bin/link"* ]]; then
    die "MSVC link.exe is shadowed by MSYS2 (${resolved_link:-missing}). Ensure MSVC DevShell x64 bin directory precedes /usr/bin on PATH."
  fi
  local link_banner
  link_banner="$(MSYS2_ARG_CONV_EXCL='*' link.exe 2>&1 || true)"
  if ! grep -qi "Microsoft" <<<"$link_banner"; then
    die "Resolved link.exe (${resolved_link}) is not Microsoft's linker."
  fi
  log "Verified MSVC cl.exe:   $(command -v cl.exe)"
  log "Verified MSVC link.exe: ${resolved_link}"
  log "Verified nasm:          $(command -v nasm) ($(nasm -v))"

  # Detect active Visual Studio PlatformToolset for libvpx MSBuild generation.
  # libvpx --target=x86_64-win64-vs17 emits v143, which fails on VS 18 (v145) unless overridden.
  if [[ -z "${FORMA_MSVC_TOOLSET:-}" ]]; then
    case "${VisualStudioVersion:-}" in
      18.*) FORMA_MSVC_TOOLSET="v145" ;;
      17.*) FORMA_MSVC_TOOLSET="v143" ;;
      16.*) FORMA_MSVC_TOOLSET="v142" ;;
      *)
        if [[ -n "${VSINSTALLDIR:-}" ]]; then
          local vs_dir_posix toolset_dir
          vs_dir_posix="$(cygpath -u "$VSINSTALLDIR")"
          toolset_dir="$(find "${vs_dir_posix}/MSBuild/Microsoft/VC" -maxdepth 5 -type d -path '*/Platforms/x64/PlatformToolsets/v14*' 2>/dev/null | sort -V | tail -n 1 || true)"
          if [[ -n "$toolset_dir" ]]; then
            FORMA_MSVC_TOOLSET="$(basename "$toolset_dir")"
          fi
        fi
        ;;
    esac
  fi
  FORMA_MSVC_TOOLSET="${FORMA_MSVC_TOOLSET:-}"
  export FORMA_MSVC_TOOLSET
  if [[ -n "$FORMA_MSVC_TOOLSET" ]]; then
    log "Detected MSVC PlatformToolset: ${FORMA_MSVC_TOOLSET} (VS ${VisualStudioVersion:-unknown})"
  fi

  # Create an MSVC-safe pkg-config wrapper for FFmpeg configure:
  #   - Always honors explicit Windows prefix= in .pc files (--dont-define-prefix)
  #   - Normalizes any POSIX /c/... drive paths in -I/-L flags to C:/...
  #   - Strips Unix-only -lm / -lpthread / -ldl flags that FFmpeg's msvc_common_flags
  #     would otherwise translate into nonexistent m.lib / pthread.lib / dl.lib
  local real_pkg_config
  real_pkg_config="$(command -v pkg-config)"
  PKG_CONFIG_WRAPPER="${WRAPPER_BIN}/pkg-config-msvc"
  cat >"$PKG_CONFIG_WRAPPER" <<EOF
#!/usr/bin/env bash
set -euo pipefail
out="\$("${real_pkg_config}" --dont-define-prefix "\$@")" || exit \$?
if [[ -z "\$out" ]]; then
  exit 0
fi
# Normalize slashes and MSYS drive paths (/d/...) to D:/..., and strip Unix-only libs.
normalized="\$(printf '%s\n' "\$out" | sed -E -e 's#\\\\#/#g' -e 's#(-[IL])/([a-zA-Z])/#\1\U\2\E:/#g')"
set -f
filtered=()
for tok in \$normalized; do
  case "\$tok" in
    -lm|-lpthread|-pthread|-ldl) continue ;;
    *) filtered+=("\$tok") ;;
  esac
done
set +f
if [[ \${#filtered[@]} -gt 0 ]]; then
  printf '%s\n' "\${filtered[*]}"
fi
EOF
  chmod +x "$PKG_CONFIG_WRAPPER"
  # Keep PKG_CONFIG_WRAPPER unexported so native Windows cmake.exe/meson.exe do not
  # attempt to CreateProcess a POSIX-path bash script; pass it explicitly to FFmpeg only.
  export PKG_CONFIG_PATH="${PREFIX}/lib/pkgconfig"
}

setup_unix_env() {
  require_tool cc
  require_tool c++
  require_tool ar
  require_tool cmake
  require_tool ninja
  require_tool meson
  require_tool make
  require_tool perl
  require_tool curl
  require_tool tar
  require_tool pkg-config
  if [[ "$TARGET_ARCH" == "x86_64" ]]; then
    require_tool nasm
  fi
  if [[ "$TARGET_KIND" == "macos" ]]; then
    export MACOSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-11.0}"
    log "macOS deployment target: ${MACOSX_DEPLOYMENT_TARGET}"
  fi
  # Keep pkg-config strictly hermetic so Homebrew / system libraries never leak in.
  export PKG_CONFIG_LIBDIR="${PREFIX}/lib/pkgconfig"
  export PKG_CONFIG_PATH="${PREFIX}/lib/pkgconfig"
  PKG_CONFIG_WRAPPER="$(command -v pkg-config)"
}

if [[ "$TARGET_KIND" == "windows-msvc" ]]; then
  setup_windows_msvc_env
else
  setup_unix_env
fi

# -----------------------------------------------------------------------------
# Download & extraction helpers
# -----------------------------------------------------------------------------
is_html_file() {
  local file="$1"
  local snippet
  snippet="$(head -c 512 "$file" 2>/dev/null | LC_ALL=C tr '\0' ' ')"
  LC_ALL=C grep -Eaiq '<!doctype html|<html([[:space:]>]|$)' <<<"$snippet"
}

download_archive() {
  local name="$1"
  shift
  local urls=("$@")
  local url filename cached tmpfile

  for url in "${urls[@]}"; do
    filename="${name}-$(basename "${url%%\?*}")"
    cached="${CACHE_DIR}/${filename}"
    if [[ -s "$cached" ]] && ! is_html_file "$cached"; then
      printf '%s' "$cached"
      return 0
    fi
    rm -f "$cached"

    tmpfile="${cached}.tmp.$$"
    local attempt
    for attempt in 1 2 3; do
      log "Downloading ${name} from ${url} (attempt ${attempt}/3)"
      if curl -fsSL --retry 3 --retry-delay 3 --connect-timeout 30 -o "$tmpfile" "$url"; then
        if [[ -s "$tmpfile" ]] && ! is_html_file "$tmpfile"; then
          mv -f "$tmpfile" "$cached"
          printf '%s' "$cached"
          return 0
        fi
        log "WARNING: Downloaded response from ${url} appears empty or HTML"
      else
        log "WARNING: Failed to download ${url} (attempt ${attempt}/3)"
      fi
      rm -f "$tmpfile"
      if [[ "$attempt" -lt 3 ]]; then
        sleep 3
      fi
    done
    log "WARNING: Exhausted attempts for ${url}; trying next mirror"
  done

  return 1
}

extract_archive() {
  local archive="$1"
  local dest="$2"
  rm -rf "$dest"
  mkdir -p "$dest"
  case "$archive" in
    *.tar.xz|*.txz)  tar -xJf "$archive" -C "$dest" --strip-components=1 ;;
    *.tar.gz|*.tgz)  tar -xzf "$archive" -C "$dest" --strip-components=1 ;;
    *.tar.bz2|*.tbz) tar -xjf "$archive" -C "$dest" --strip-components=1 ;;
    *)               die "Unsupported archive format: $archive" ;;
  esac
}

fetch_source() {
  local name="$1"
  local dest="$2"
  shift 2
  local archive
  archive="$(download_archive "$name" "$@")" || die "Unable to download ${name} from any configured URL"
  log "Extracting ${name} -> ${dest}"
  extract_archive "$archive" "$dest"
}

sanitize_pc_file() {
  local pc="$1"
  [[ -f "$pc" ]] || return 0
  local tmp="${pc}.tmp.$$"
  if [[ "$TARGET_KIND" == "windows-msvc" ]]; then
    sed -E \
      -e 's#\\#/#g' \
      -e "s#^prefix=.*#prefix=${PREFIX_NATIVE}#" \
      -e 's/(^|[[:space:]])(-l(m|pthread|dl)|-pthread)([[:space:]]|$)/\1\4/g' \
      -e 's/(^|[[:space:]])(-l(m|pthread|dl)|-pthread)([[:space:]]|$)/\1\4/g' \
      "$pc" >"$tmp"
  else
    sed -E \
      -e "s#^prefix=.*#prefix=${PREFIX}#" \
      "$pc" >"$tmp"
  fi
  mv -f "$tmp" "$pc"
}

run_cmake_build() {
  local src_dir="$1"
  local build_dir="$2"
  shift 2
  rm -rf "$build_dir"
  mkdir -p "$build_dir"

  local src_arg build_arg
  src_arg="$(to_native_path "$src_dir")"
  build_arg="$(to_native_path "$build_dir")"

  local common_args=(
    -S "$src_arg"
    -B "$build_arg"
    -G Ninja
    -DCMAKE_BUILD_TYPE=Release
    -DBUILD_SHARED_LIBS=OFF
    -DCMAKE_INSTALL_PREFIX="$PREFIX_NATIVE"
    -DCMAKE_PREFIX_PATH="$PREFIX_NATIVE"
    -DCMAKE_INSTALL_LIBDIR=lib
    -DCMAKE_POLICY_VERSION_MINIMUM=3.5
  )

  if [[ "$TARGET_KIND" == "windows-msvc" ]]; then
    common_args+=(
      -DCMAKE_POLICY_DEFAULT_CMP0091=NEW
      -DCMAKE_MSVC_RUNTIME_LIBRARY=MultiThreadedDLL
      -DCMAKE_C_COMPILER=cl
      -DCMAKE_CXX_COMPILER=cl
      "-DCMAKE_C_FLAGS_RELEASE=-MD -O2 -Ob2 -DNDEBUG"
      "-DCMAKE_CXX_FLAGS_RELEASE=-MD -O2 -Ob2 -DNDEBUG"
    )
    MSYS2_ARG_CONV_EXCL='*' cmake "${common_args[@]}" "$@"
    MSYS2_ARG_CONV_EXCL='*' cmake --build "$build_arg" --parallel "$JOBS"
    MSYS2_ARG_CONV_EXCL='*' cmake --install "$build_arg"
  else
    common_args+=(
      -DCMAKE_POSITION_INDEPENDENT_CODE=ON
    )
    if [[ "$TARGET_KIND" == "macos" ]]; then
      local osx_arch="arm64"
      if [[ "$TARGET_ARCH" == "x86_64" ]]; then
        osx_arch="x86_64"
      fi
      common_args+=(
        -DCMAKE_OSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET}"
        -DCMAKE_OSX_ARCHITECTURES="${osx_arch}"
      )
    fi
    cmake "${common_args[@]}" "$@"
    cmake --build "$build_arg" --parallel "$JOBS"
    cmake --install "$build_arg"
  fi
}

# -----------------------------------------------------------------------------
# 1. zlib
# -----------------------------------------------------------------------------
build_zlib() {
  local src="${SRC_ROOT}/zlib"
  local bld="${BUILD_ROOT}/zlib"
  log "=== Building zlib ${ZLIB_VERSION} ==="
  fetch_source "zlib-${ZLIB_VERSION}" "$src" "${ZLIB_URLS[@]}"

  run_cmake_build "$src" "$bld" \
    -DZLIB_BUILD_SHARED=OFF \
    -DZLIB_BUILD_STATIC=ON \
    -DZLIB_BUILD_TESTING=OFF \
    -DZLIB_INSTALL=ON

  if [[ "$TARGET_KIND" == "windows-msvc" ]]; then
    # Remove any accidental DLLs; normalize zlib 1.3.2 static output name (zs.lib /
    # zlibstatic.lib / z.lib) to zlib.lib, which FFmpeg's msvc_common_flags expects for -lz.
    rm -f "${PREFIX}/bin"/zlib*.dll "${PREFIX}/lib"/zlib*.dll
    local found_lib=""
    for candidate in "${PREFIX}/lib/zlib.lib" "${PREFIX}/lib/zs.lib" "${PREFIX}/lib/zlibstatic.lib" "${PREFIX}/lib/z.lib"; do
      if [[ -f "$candidate" ]]; then
        found_lib="$candidate"
        break
      fi
    done
    [[ -n "$found_lib" ]] || die "Could not locate built static zlib library under ${PREFIX}/lib"
    if [[ "$found_lib" != "${PREFIX}/lib/zlib.lib" ]]; then
      cp -f "$found_lib" "${PREFIX}/lib/zlib.lib"
    fi
    cat >"${PREFIX}/lib/pkgconfig/zlib.pc" <<EOF
prefix=${PREFIX_NATIVE}
exec_prefix=\${prefix}
libdir=\${exec_prefix}/lib
includedir=\${prefix}/include

Name: zlib
Description: zlib compression library
Version: ${ZLIB_VERSION}
Libs: -L\${libdir} -lz
Cflags: -I\${includedir}
EOF
  else
    local found_lib=""
    for candidate in "${PREFIX}/lib/libz.a" "${PREFIX}/lib/libzs.a" "${PREFIX}/lib/libzlibstatic.a" "${PREFIX}/lib/libzlib.a"; do
      if [[ -f "$candidate" ]]; then
        found_lib="$candidate"
        break
      fi
    done
    [[ -n "$found_lib" ]] || die "Could not locate built static zlib library under ${PREFIX}/lib"
    if [[ ! -f "${PREFIX}/lib/libz.a" ]]; then
      cp -f "$found_lib" "${PREFIX}/lib/libz.a"
    fi
    if [[ ! -f "${PREFIX}/lib/libzlib.a" ]]; then
      cp -f "$found_lib" "${PREFIX}/lib/libzlib.a"
    fi
    sanitize_pc_file "${PREFIX}/lib/pkgconfig/zlib.pc"
  fi
}

# -----------------------------------------------------------------------------
# 2. libogg
# -----------------------------------------------------------------------------
build_ogg() {
  local src="${SRC_ROOT}/libogg"
  local bld="${BUILD_ROOT}/libogg"
  log "=== Building libogg ${OGG_VERSION} ==="
  fetch_source "libogg-${OGG_VERSION}" "$src" "${OGG_URLS[@]}"

  run_cmake_build "$src" "$bld" \
    -DINSTALL_DOCS=OFF \
    -DINSTALL_PKG_CONFIG_MODULE=ON \
    -DBUILD_TESTING=OFF

  sanitize_pc_file "${PREFIX}/lib/pkgconfig/ogg.pc"
}

# -----------------------------------------------------------------------------
# 3. libvorbis
# -----------------------------------------------------------------------------
build_vorbis() {
  local src="${SRC_ROOT}/libvorbis"
  local bld="${BUILD_ROOT}/libvorbis"
  log "=== Building libvorbis ${VORBIS_VERSION} ==="
  fetch_source "libvorbis-${VORBIS_VERSION}" "$src" "${VORBIS_URLS[@]}"

  # Upstream libvorbis 1.3.7 unconditionally appends vorbisenc.c and *.def to
  # VORBIS_SOURCES under if(WIN32) even when BUILD_SHARED_LIBS=OFF, duplicating
  # ~1.2 MiB into both vorbis.lib and vorbisenc.lib and risking LNK2005 collisions.
  if [[ "$TARGET_KIND" == "windows-msvc" ]]; then
    local vorbis_lib_cmake="${src}/lib/CMakeLists.txt"
    sed -E 's/^if\(WIN32\)[[:space:]]*$/if(WIN32 AND BUILD_SHARED_LIBS)/' \
      "$vorbis_lib_cmake" >"${vorbis_lib_cmake}.tmp.$$"
    mv -f "${vorbis_lib_cmake}.tmp.$$" "$vorbis_lib_cmake"
    grep -Fq 'if(WIN32 AND BUILD_SHARED_LIBS)' "$vorbis_lib_cmake" \
      || die "Failed to patch libvorbis lib/CMakeLists.txt WIN32 static guard"
  fi

  run_cmake_build "$src" "$bld"

  local vorbis_libs_private=""
  if [[ "$TARGET_KIND" != "windows-msvc" ]]; then
    vorbis_libs_private="Libs.private: -lm"
  fi

  # Ensure clean static .pc files exist even if a CMake build skips them.
  cat >"${PREFIX}/lib/pkgconfig/vorbis.pc" <<EOF
prefix=${PREFIX_NATIVE}
exec_prefix=\${prefix}
libdir=\${exec_prefix}/lib
includedir=\${prefix}/include

Name: vorbis
Description: vorbis is the primary Ogg Vorbis library
Version: ${VORBIS_VERSION}
Requires.private: ogg
Libs: -L\${libdir} -lvorbis
${vorbis_libs_private}
Cflags: -I\${includedir}
EOF
  cat >"${PREFIX}/lib/pkgconfig/vorbisenc.pc" <<EOF
prefix=${PREFIX_NATIVE}
exec_prefix=\${prefix}
libdir=\${exec_prefix}/lib
includedir=\${prefix}/include

Name: vorbisenc
Description: vorbisenc is a library that provides a convenient API for setting up an encoding environment using libvorbis
Version: ${VORBIS_VERSION}
Requires.private: vorbis
Libs: -L\${libdir} -lvorbisenc
${vorbis_libs_private}
Cflags: -I\${includedir}
EOF
}

# -----------------------------------------------------------------------------
# 4. opus
# -----------------------------------------------------------------------------
build_opus() {
  local src="${SRC_ROOT}/opus"
  local bld="${BUILD_ROOT}/opus"
  log "=== Building opus ${OPUS_VERSION} ==="
  fetch_source "opus-${OPUS_VERSION}" "$src" "${OPUS_URLS[@]}"

  run_cmake_build "$src" "$bld" \
    -DOPUS_BUILD_SHARED_LIBRARY=OFF \
    -DOPUS_BUILD_PROGRAMS=OFF \
    -DOPUS_BUILD_TESTING=OFF \
    -DOPUS_INSTALL_PKG_CONFIG_MODULE=ON

  sanitize_pc_file "${PREFIX}/lib/pkgconfig/opus.pc"
}

# -----------------------------------------------------------------------------
# 5. libwebp (libwebp + libwebpmux + libsharpyuv)
# -----------------------------------------------------------------------------
build_webp() {
  local src="${SRC_ROOT}/libwebp"
  local bld="${BUILD_ROOT}/libwebp"
  log "=== Building libwebp ${WEBP_VERSION} ==="
  fetch_source "libwebp-${WEBP_VERSION}" "$src" "${WEBP_URLS[@]}"

  run_cmake_build "$src" "$bld" \
    -DWEBP_BUILD_ANIM_UTILS=OFF \
    -DWEBP_BUILD_CWEBP=OFF \
    -DWEBP_BUILD_DWEBP=OFF \
    -DWEBP_BUILD_GIF2WEBP=OFF \
    -DWEBP_BUILD_IMG2WEBP=OFF \
    -DWEBP_BUILD_VWEBP=OFF \
    -DWEBP_BUILD_WEBPINFO=OFF \
    -DWEBP_BUILD_LIBWEBPMUX=ON \
    -DWEBP_BUILD_WEBPMUX=OFF \
    -DWEBP_BUILD_EXTRAS=OFF \
    -DWEBP_BUILD_WEBP_JS=OFF \
    -DWEBP_UNICODE=ON

  sanitize_pc_file "${PREFIX}/lib/pkgconfig/libsharpyuv.pc"
  sanitize_pc_file "${PREFIX}/lib/pkgconfig/libwebp.pc"
  sanitize_pc_file "${PREFIX}/lib/pkgconfig/libwebpmux.pc"
}

# -----------------------------------------------------------------------------
# 6. LAME (libmp3lame encoder-only static library)
# -----------------------------------------------------------------------------
build_lame() {
  local src="${SRC_ROOT}/lame"
  local bld="${BUILD_ROOT}/lame"
  log "=== Building lame ${LAME_VERSION} ==="
  fetch_source "lame-${LAME_VERSION}" "$src" "${LAME_URLS[@]}"

  # LAME 3.100 (2017) ships an obsolete Makefile.MSVC and autotools config.guess
  # that fails on Apple Silicon (arm64-apple-darwin). Compile the libmp3lame
  # encoder C sources directly via a self-contained CMakeLists.txt across all
  # platforms (no mpglib decoder since FFmpeg uses native mp3/mp3float decoders).
  rm -rf "$bld"
  mkdir -p "$bld"

  local sizeof_long="8"
  local sizeof_long_double="8"
  local unix_headers=""
  local xmm_source=""
  local platform_defs=""

  if [[ "$TARGET_KIND" == "windows-msvc" ]]; then
    sizeof_long="4"
    sizeof_long_double="8"
    platform_defs="WIN32 _WINDOWS _CRT_SECURE_NO_WARNINGS _CRT_SECURE_NO_DEPRECATE _CRT_NONSTDC_NO_DEPRECATE"
  else
    sizeof_long="8"
    if [[ "$TARGET_ARCH" == "x86_64" ]]; then
      sizeof_long_double="16"
    else
      sizeof_long_double="8"
    fi
    unix_headers=$'#define HAVE_UNISTD_H 1\n#define HAVE_INTTYPES_H 1\n#define HAVE_SYS_TYPES_H 1\n#define HAVE_STDLIB_H 1\n#define HAVE_STRING_H 1'
  fi

  local lame_src_native lame_bld_native
  lame_src_native="$(to_native_path "$src")"
  lame_bld_native="$(to_native_path "$bld")"

  if [[ "$TARGET_ARCH" == "x86_64" ]]; then
    xmm_source="\"${lame_src_native}/libmp3lame/vector/xmm_quantize_sub.c\""
  fi

  cat >"${bld}/config.h" <<EOF
#ifndef LAME_CONFIG_H
#define LAME_CONFIG_H

#define SIZEOF_DOUBLE 8
#define SIZEOF_FLOAT 4
#define SIZEOF_INT 4
#define SIZEOF_LONG ${sizeof_long}
#define SIZEOF_LONG_DOUBLE ${sizeof_long_double}
#define SIZEOF_SHORT 2
#define SIZEOF_UNSIGNED_INT 4
#define SIZEOF_UNSIGNED_LONG ${sizeof_long}
#define SIZEOF_UNSIGNED_SHORT 2

#define STDC_HEADERS 1
#define HAVE_STDINT_H 1
#define HAVE_ERRNO_H 1
#define HAVE_FCNTL_H 1
#define HAVE_LIMITS_H 1
#define HAVE_STRCHR 1
#define HAVE_MEMCPY 1
${unix_headers}

#define PACKAGE "lame"
#define PROTOTYPES 1
#define USE_FAST_LOG 1
#define LAME_LIBRARY_BUILD 1

#include <stdint.h>

#if defined(_MSC_VER)
#pragma warning(disable : 4305)
#endif

typedef float float32_t;
typedef double float64_t;
typedef long double ieee854_float80_t;
typedef double ieee754_float64_t;
typedef float ieee754_float32_t;

#if defined(_M_X64) || defined(__x86_64__)
#define HAVE_XMMINTRIN_H 1
#endif

#endif /* LAME_CONFIG_H */
EOF

  cat >"${bld}/CMakeLists.txt" <<EOF
cmake_minimum_required(VERSION 3.15)
project(mp3lame C)

add_library(mp3lame STATIC
  "${lame_src_native}/libmp3lame/VbrTag.c"
  "${lame_src_native}/libmp3lame/bitstream.c"
  "${lame_src_native}/libmp3lame/encoder.c"
  "${lame_src_native}/libmp3lame/fft.c"
  "${lame_src_native}/libmp3lame/gain_analysis.c"
  "${lame_src_native}/libmp3lame/id3tag.c"
  "${lame_src_native}/libmp3lame/lame.c"
  "${lame_src_native}/libmp3lame/newmdct.c"
  "${lame_src_native}/libmp3lame/presets.c"
  "${lame_src_native}/libmp3lame/psymodel.c"
  "${lame_src_native}/libmp3lame/quantize.c"
  "${lame_src_native}/libmp3lame/quantize_pvt.c"
  "${lame_src_native}/libmp3lame/reservoir.c"
  "${lame_src_native}/libmp3lame/set_get.c"
  "${lame_src_native}/libmp3lame/tables.c"
  "${lame_src_native}/libmp3lame/takehiro.c"
  "${lame_src_native}/libmp3lame/util.c"
  "${lame_src_native}/libmp3lame/vbrquantize.c"
  "${lame_src_native}/libmp3lame/version.c"
  ${xmm_source}
)

target_include_directories(mp3lame PRIVATE
  "${lame_bld_native}"
  "${lame_src_native}/include"
  "${lame_src_native}/libmp3lame"
)

target_compile_definitions(mp3lame PRIVATE
  HAVE_CONFIG_H
  NDEBUG
  ${platform_defs}
)

install(TARGETS mp3lame ARCHIVE DESTINATION lib)
install(FILES "${lame_src_native}/include/lame.h" DESTINATION include/lame)
EOF

  run_cmake_build "$bld" "${bld}/out"
}

# -----------------------------------------------------------------------------
# 7. x264 (GPLv2+, 8-bit H.264 encoder with NASM SIMD)
# -----------------------------------------------------------------------------
build_x264() {
  local src="${SRC_ROOT}/x264"
  local bld="${BUILD_ROOT}/x264"
  local archive=""
  log "=== Building x264 ${X264_VERSION} (${X264_COMMIT}) ==="

  if ! archive="$(download_archive "x264-${X264_COMMIT}" "${X264_URLS[@]}")"; then
    log "Mirror tarball unavailable; cloning x264 from ${X264_GIT_URL} at ${X264_COMMIT}"
    rm -rf "$src"
    mkdir -p "$src"
    (
      cd "$src"
      git init -q
      git remote add origin "$X264_GIT_URL"
      git fetch --depth 1 origin "$X264_COMMIT"
      git checkout -q FETCH_HEAD
    )
  else
    extract_archive "$archive" "$src"
  fi

  rm -rf "$bld"
  mkdir -p "$bld"

  if [[ "$TARGET_KIND" == "windows-msvc" ]]; then
    (
      cd "$bld"
      CC=cl "${src}/configure" \
        --prefix="$PREFIX_NATIVE" \
        --enable-static \
        --disable-cli \
        --disable-opencl \
        --disable-avs \
        --disable-swscale \
        --disable-lavf \
        --disable-ffms \
        --disable-gpac \
        --disable-lsmash \
        --bit-depth=8 \
        --extra-cflags="-MD"
      make -j"$JOBS"
      make install-lib-static
    )
    [[ -f "${PREFIX}/lib/libx264.lib" ]] || die "x264 build did not produce ${PREFIX}/lib/libx264.lib"
  else
    local x264_extra=()
    if [[ "$TARGET_KIND" == "macos" ]]; then
      x264_extra+=(
        "--extra-cflags=-mmacosx-version-min=${MACOSX_DEPLOYMENT_TARGET}"
        "--extra-ldflags=-mmacosx-version-min=${MACOSX_DEPLOYMENT_TARGET}"
      )
    fi
    (
      cd "$bld"
      "${src}/configure" \
        --prefix="$PREFIX" \
        --enable-static \
        --enable-pic \
        --disable-cli \
        --disable-opencl \
        --disable-avs \
        --disable-swscale \
        --disable-lavf \
        --disable-ffms \
        --disable-gpac \
        --disable-lsmash \
        --bit-depth=8 \
        ${x264_extra[@]+"${x264_extra[@]}"}
      make -j"$JOBS"
      make install-lib-static
    )
  fi

  sanitize_pc_file "${PREFIX}/lib/pkgconfig/x264.pc"
}

# -----------------------------------------------------------------------------
# 8. libvpx (VP9 encoder static library; FFmpeg uses native vp8/vp9 decoders)
# -----------------------------------------------------------------------------
build_vpx() {
  local src="${SRC_ROOT}/libvpx"
  local bld="${BUILD_ROOT}/libvpx"
  log "=== Building libvpx ${VPX_VERSION} ==="
  fetch_source "libvpx-${VPX_VERSION}" "$src" "${VPX_URLS[@]}"

  rm -rf "$bld"
  mkdir -p "$bld"

  if [[ "$TARGET_KIND" == "windows-msvc" ]]; then
    # Omitting --enable-static-msvcrt selects dynamic release CRT (/MD -> vpxmd.lib).
    # Do NOT pass --enable-external-build explicitly: doing so makes configure's
    # check_cmd() succeed unconditionally and append GCC -O3 to CFLAGS, which
    # gen_msvs_vcxproj.sh rejects. With CC unset, x86_64-win64-vs17 enables
    # CONFIG_EXTERNAL_BUILD + CONFIG_MSVS automatically after toolchain checks.
    (
      cd "$bld"
      env -u CC -u CXX -u CFLAGS -u CXXFLAGS "${src}/configure" \
        --target=x86_64-win64-vs17 \
        --enable-static \
        --disable-shared \
        --disable-examples \
        --disable-tools \
        --disable-docs \
        --disable-unit-tests \
        --disable-vp8 \
        --disable-vp9-decoder \
        --enable-vp9-encoder \
        --enable-vp9-highbitdepth \
        --enable-pic \
        --disable-dependency-tracking \
        --as=nasm
      make dist
      local msbuild_args=(
        vpx.vcxproj
        "/p:Configuration=Release"
        "/p:Platform=x64"
        "/p:WholeProgramOptimization=false"
        /m /nologo /v:minimal
      )
      if [[ -n "${FORMA_MSVC_TOOLSET:-}" ]]; then
        msbuild_args+=("/p:PlatformToolset=${FORMA_MSVC_TOOLSET}")
      fi
      if [[ -n "${WindowsSDKVersion:-}" ]]; then
        local win_sdk_ver="${WindowsSDKVersion%\\}"
        win_sdk_ver="${win_sdk_ver%/}"
        if [[ -n "$win_sdk_ver" ]]; then
          msbuild_args+=("/p:WindowsTargetPlatformVersion=${win_sdk_ver}")
        fi
      fi
      MSYS2_ARG_CONV_EXCL='*' msbuild.exe "${msbuild_args[@]}"
    )

    local built_lib
    built_lib="$(find "$bld" -type f -iname 'vpxmd.lib' | head -n 1 || true)"
    [[ -n "$built_lib" ]] || die "libvpx MSBuild did not produce vpxmd.lib under ${bld}"

    local dist_inc
    dist_inc="$(find "$bld" -maxdepth 3 -type d -path '*/include/vpx' | head -n 1 || true)"
    [[ -n "$dist_inc" ]] || die "libvpx make dist did not stage include/vpx headers under ${bld}"

    mkdir -p "${PREFIX}/include/vpx"
    cp -f "${dist_inc}"/*.h "${PREFIX}/include/vpx/"
    cp -f "$built_lib" "${PREFIX}/lib/vpx.lib"

    cat >"${PREFIX}/lib/pkgconfig/vpx.pc" <<EOF
prefix=${PREFIX_NATIVE}
exec_prefix=\${prefix}
libdir=\${exec_prefix}/lib
includedir=\${prefix}/include

Name: vpx
Description: WebM Project VPx codec implementation
Version: ${VPX_VERSION}
Libs: -L\${libdir} -lvpx
Cflags: -I\${includedir}
EOF
  else
    local vpx_target="generic-gnu"
    case "$TARGET" in
      x86_64-unknown-linux-gnu)  vpx_target="x86_64-linux-gcc" ;;
      aarch64-unknown-linux-gnu) vpx_target="arm64-linux-gcc" ;;
      x86_64-apple-darwin)       vpx_target="x86_64-darwin20-gcc" ;;
      aarch64-apple-darwin)      vpx_target="arm64-darwin20-gcc" ;;
    esac
    local vpx_extra=()
    if [[ "$TARGET_ARCH" == "x86_64" ]]; then
      vpx_extra+=(--as=nasm)
    fi
    (
      cd "$bld"
      "${src}/configure" \
        --prefix="$PREFIX" \
        --target="$vpx_target" \
        --enable-static \
        --disable-shared \
        --disable-examples \
        --disable-tools \
        --disable-docs \
        --disable-unit-tests \
        --disable-vp8 \
        --disable-vp9-decoder \
        --enable-vp9-encoder \
        --enable-vp9-highbitdepth \
        --enable-pic \
        ${vpx_extra[@]+"${vpx_extra[@]}"}
      make -j"$JOBS"
      make install
    )
    sanitize_pc_file "${PREFIX}/lib/pkgconfig/vpx.pc"
  fi
}

# -----------------------------------------------------------------------------
# 9. dav1d (software AV1 decoder with NASM SIMD)
# -----------------------------------------------------------------------------
build_dav1d() {
  local src="${SRC_ROOT}/dav1d"
  local bld="${BUILD_ROOT}/dav1d"
  log "=== Building dav1d ${DAV1D_VERSION} ==="
  fetch_source "dav1d-${DAV1D_VERSION}" "$src" "${DAV1D_URLS[@]}"

  rm -rf "$bld"
  local meson_args=(
    --prefix="$PREFIX_NATIVE"
    --libdir=lib
    --default-library=static
    --buildtype=release
    -Denable_asm=true
    -Denable_tools=false
    -Denable_examples=false
    -Denable_tests=false
    -Denable_docs=false
    -Dtestdata_tests=false
    -Dtrim_dsp=if-release
  )

  if [[ "$TARGET_KIND" == "windows-msvc" ]]; then
    meson_args+=(-Db_vscrt=md)
    CC=cl MSYS2_ARG_CONV_EXCL='*' meson setup "$(to_native_path "$bld")" "$(to_native_path "$src")" "${meson_args[@]}"
    MSYS2_ARG_CONV_EXCL='*' ninja -C "$(to_native_path "$bld")" -j"$JOBS"
    MSYS2_ARG_CONV_EXCL='*' meson install -C "$(to_native_path "$bld")" --no-rebuild

    # Meson on MSVC often installs static archives as libdav1d.a while dav1d.pc emits -ldav1d
    # (which FFmpeg's msvc_common_flags resolves to dav1d.lib). Normalize to dav1d.lib.
    if [[ ! -f "${PREFIX}/lib/dav1d.lib" && -f "${PREFIX}/lib/libdav1d.a" ]]; then
      cp -f "${PREFIX}/lib/libdav1d.a" "${PREFIX}/lib/dav1d.lib"
    fi
    [[ -f "${PREFIX}/lib/dav1d.lib" ]] || die "Could not locate built static dav1d.lib under ${PREFIX}/lib"
  else
    meson setup "$bld" "$src" "${meson_args[@]}"
    ninja -C "$bld" -j"$JOBS"
    meson install -C "$bld" --no-rebuild
  fi

  sanitize_pc_file "${PREFIX}/lib/pkgconfig/dav1d.pc"
}

# -----------------------------------------------------------------------------
# 10. Trimmed FFmpeg 7.1 LTS static libraries
# -----------------------------------------------------------------------------
build_ffmpeg() {
  local src="${SRC_ROOT}/ffmpeg"
  local bld="${BUILD_ROOT}/ffmpeg"
  log "=== Building trimmed FFmpeg ${FFMPEG_VERSION} ==="
  fetch_source "ffmpeg-${FFMPEG_VERSION}" "$src" "${FFMPEG_URLS[@]}"

  rm -rf "$bld"
  mkdir -p "$bld"

  local cfg=(
    --prefix="$PREFIX"
    --enable-static
    --disable-shared
    --enable-gpl
    --disable-everything
    --disable-programs
    --disable-doc
    --disable-network
    --disable-avdevice
    --disable-postproc
    --disable-hwaccels
    --disable-autodetect
    --disable-debug
    --enable-asm
    --enable-zlib
    --enable-libx264
    --enable-libvpx
    --enable-libwebp
    --enable-libmp3lame
    --enable-libopus
    --enable-libvorbis
    --enable-libdav1d
    --pkg-config="$PKG_CONFIG_WRAPPER"
    --pkg-config-flags="--static"
  )

  if [[ "$TARGET_ARCH" == "x86_64" ]]; then
    cfg+=(--enable-x86asm)
  fi

  if [[ "$TARGET_KIND" == "windows-msvc" ]]; then
    # Note: --disable-autodetect disables threads unless explicitly re-enabled!
    cfg+=(
      --toolchain=msvc
      --target-os=win64
      --arch=x86_64
      --enable-w32threads
      "--extra-cflags=-MD -I${PREFIX_NATIVE}/include"
      "--extra-ldflags=-LIBPATH:${PREFIX_NATIVE}/lib"
    )
  else
    local ff_cflags="-I${PREFIX}/include"
    local ff_ldflags="-L${PREFIX}/lib"
    if [[ "$TARGET_KIND" == "macos" ]]; then
      ff_cflags+=" -mmacosx-version-min=${MACOSX_DEPLOYMENT_TARGET}"
      ff_ldflags+=" -mmacosx-version-min=${MACOSX_DEPLOYMENT_TARGET}"
    fi
    cfg+=(
      --enable-pthreads
      --enable-pic
      "--extra-cflags=${ff_cflags}"
      "--extra-ldflags=${ff_ldflags}"
    )
    if [[ "$TARGET_KIND" == "macos" ]]; then
      cfg+=(--target-os=darwin --arch="$TARGET_ARCH")
    else
      cfg+=(--target-os=linux --arch="$TARGET_ARCH")
    fi
  fi

  local item
  for item in "${FFMPEG_ENCODERS[@]}";  do cfg+=("--enable-encoder=${item}");  done
  for item in "${FFMPEG_DECODERS[@]}";  do cfg+=("--enable-decoder=${item}");  done
  for item in "${FFMPEG_MUXERS[@]}";    do cfg+=("--enable-muxer=${item}");    done
  for item in "${FFMPEG_DEMUXERS[@]}";  do cfg+=("--enable-demuxer=${item}");  done
  for item in "${FFMPEG_PARSERS[@]}";   do cfg+=("--enable-parser=${item}");   done
  for item in "${FFMPEG_BSFS[@]}";      do cfg+=("--enable-bsf=${item}");      done
  for item in "${FFMPEG_FILTERS[@]}";   do cfg+=("--enable-filter=${item}");   done
  for item in "${FFMPEG_PROTOCOLS[@]}"; do cfg+=("--enable-protocol=${item}"); done

  log "Configuring FFmpeg with ${#FFMPEG_ENCODERS[@]} encoders, ${#FFMPEG_DECODERS[@]} decoders, ${#FFMPEG_MUXERS[@]} muxers, ${#FFMPEG_DEMUXERS[@]} demuxers, ${#FFMPEG_FILTERS[@]} explicit filters..."
  (
    cd "$bld"
    if [[ "$TARGET_KIND" == "windows-msvc" ]]; then
      # Prevent MSYS2 from mangling MSVC's /std:c11 flag emitted by FFmpeg configure's
      # msvc_common_flags, while preserving normal POSIX->Windows path conversion for ${src}.
      export MSYS2_ARG_CONV_EXCL="/std:"
    fi
    if ! "${src}/configure" "${cfg[@]}"; then
      echo "=== FFmpeg ffbuild/config.log tail ===" >&2
      tail -n 120 ffbuild/config.log >&2 || true
      die "FFmpeg configure failed"
    fi
    make -j"$JOBS"
    make install
  )
}

# -----------------------------------------------------------------------------
# Bundle staging, CRT audit, license collection, and manifest generation
# -----------------------------------------------------------------------------
copy_required_file() {
  local src="$1"
  local dst="$2"
  [[ -f "$src" ]] || die "Expected file missing: $src"
  cp -f "$src" "$dst"
}

stage_bundle() {
  log "=== Staging dev bundle -> ${OUTPUT_DIR} ==="
  rm -rf "${OUTPUT_DIR}/include" "${OUTPUT_DIR}/lib" "${OUTPUT_DIR}/licenses" "${OUTPUT_DIR}/manifest.json"
  mkdir -p "${OUTPUT_DIR}/include" "${OUTPUT_DIR}/lib" "${OUTPUT_DIR}/licenses"

  # 1. Public FFmpeg headers
  local hdr_dir
  for hdr_dir in libavfilter libavformat libavcodec libswscale libswresample libavutil; do
    [[ -d "${PREFIX}/include/${hdr_dir}" ]] || die "Missing FFmpeg header directory: ${PREFIX}/include/${hdr_dir}"
    cp -R "${PREFIX}/include/${hdr_dir}" "${OUTPUT_DIR}/include/${hdr_dir}"
  done

  # 2. Normalized static libraries
  if [[ "$TARGET_KIND" == "windows-msvc" ]]; then
    # FFmpeg --toolchain=msvc installs static COFF archives as lib<name>.a
    local ff_lib
    for ff_lib in avfilter avformat avcodec swscale swresample avutil; do
      if [[ -f "${PREFIX}/lib/lib${ff_lib}.a" ]]; then
        copy_required_file "${PREFIX}/lib/lib${ff_lib}.a" "${OUTPUT_DIR}/lib/${ff_lib}.lib"
      else
        copy_required_file "${PREFIX}/lib/${ff_lib}.lib" "${OUTPUT_DIR}/lib/${ff_lib}.lib"
      fi
    done

    # External static libraries normalized to <name>.lib matching manifest.json link_libs
    copy_required_file "${PREFIX}/lib/libx264.lib"    "${OUTPUT_DIR}/lib/x264.lib"
    copy_required_file "${PREFIX}/lib/vpx.lib"        "${OUTPUT_DIR}/lib/vpx.lib"
    copy_required_file "${PREFIX}/lib/dav1d.lib"      "${OUTPUT_DIR}/lib/dav1d.lib"
    copy_required_file "${PREFIX}/lib/libwebpmux.lib" "${OUTPUT_DIR}/lib/webpmux.lib"
    copy_required_file "${PREFIX}/lib/libwebp.lib"    "${OUTPUT_DIR}/lib/webp.lib"
    copy_required_file "${PREFIX}/lib/libsharpyuv.lib" "${OUTPUT_DIR}/lib/sharpyuv.lib"
    copy_required_file "${PREFIX}/lib/mp3lame.lib"    "${OUTPUT_DIR}/lib/mp3lame.lib"
    copy_required_file "${PREFIX}/lib/opus.lib"       "${OUTPUT_DIR}/lib/opus.lib"
    copy_required_file "${PREFIX}/lib/vorbisenc.lib"  "${OUTPUT_DIR}/lib/vorbisenc.lib"
    copy_required_file "${PREFIX}/lib/vorbis.lib"     "${OUTPUT_DIR}/lib/vorbis.lib"
    copy_required_file "${PREFIX}/lib/ogg.lib"        "${OUTPUT_DIR}/lib/ogg.lib"
    copy_required_file "${PREFIX}/lib/zlib.lib"       "${OUTPUT_DIR}/lib/zlib.lib"
  else
    local lib_name
    for lib_name in "${BUNDLE_LINK_LIBS[@]}"; do
      copy_required_file "${PREFIX}/lib/lib${lib_name}.a" "${OUTPUT_DIR}/lib/lib${lib_name}.a"
    done
  fi

  # Verify every single library in BUNDLE_LINK_LIBS exists and is non-empty
  local lib_name expected_file
  for lib_name in "${BUNDLE_LINK_LIBS[@]}"; do
    if [[ "$TARGET_KIND" == "windows-msvc" ]]; then
      expected_file="${OUTPUT_DIR}/lib/${lib_name}.lib"
    else
      expected_file="${OUTPUT_DIR}/lib/lib${lib_name}.a"
    fi
    [[ -s "$expected_file" ]] || die "Staged static library missing or empty: ${expected_file}"
  done

  # 3. Windows MSVC CRT (/MD) verification across ALL staged .lib files
  if [[ "$TARGET_KIND" == "windows-msvc" ]]; then
    log "Auditing MSVC CRT directives (/MD only; rejecting /MT, /MTd, /MDd)..."
    local libfile msvcrt_hits=0
    local directives_file="${WORK_DIR}/dumpbin-directives.$$.txt"
    for libfile in "${OUTPUT_DIR}/lib"/*.lib; do
      MSYS2_ARG_CONV_EXCL='*' dumpbin.exe -nologo -directives "$(cygpath -w "$libfile")" >"$directives_file" \
        || { rm -f "$directives_file"; die "dumpbin.exe failed while auditing CRT directives of $(basename "$libfile")"; }
      if grep -Eqi 'DEFAULTLIB:(")?(LIBCMT|LIBCMTD|MSVCRTD)(")?' "$directives_file"; then
        rm -f "$directives_file"
        die "CRT mismatch detected in $(basename "$libfile"): contains forbidden LIBCMT/LIBCMTD/MSVCRTD directive (must be /MD MSVCRT only)"
      fi
      if grep -Eqi 'DEFAULTLIB:(")?MSVCRT(")?' "$directives_file"; then
        msvcrt_hits=$((msvcrt_hits + 1))
      fi
    done
    rm -f "$directives_file"
    [[ "$msvcrt_hits" -gt 0 ]] || die "CRT audit found zero MSVCRT directives across staged .lib files"
    log "CRT audit passed: all ${#BUNDLE_LINK_LIBS[@]} static libraries are compatible with /MD (${msvcrt_hits} with explicit MSVCRT directives)."
  fi

  # 4. Collect ALL FFmpeg & third-party licenses (mandatory for GPLv2+ compliance)
  copy_required_file "${SRC_ROOT}/ffmpeg/LICENSE.md"                  "${OUTPUT_DIR}/licenses/FFmpeg-LICENSE.md"
  copy_required_file "${SRC_ROOT}/ffmpeg/COPYING.GPLv2"               "${OUTPUT_DIR}/licenses/FFmpeg-COPYING.GPLv2.txt"
  copy_required_file "${SRC_ROOT}/ffmpeg/COPYING.LGPLv2.1"            "${OUTPUT_DIR}/licenses/FFmpeg-COPYING.LGPLv2.1.txt"
  copy_required_file "${SRC_ROOT}/zlib/LICENSE"                       "${OUTPUT_DIR}/licenses/zlib-LICENSE.txt"
  copy_required_file "${SRC_ROOT}/libogg/COPYING"                     "${OUTPUT_DIR}/licenses/libogg-COPYING.txt"
  copy_required_file "${SRC_ROOT}/libvorbis/COPYING"                  "${OUTPUT_DIR}/licenses/libvorbis-COPYING.txt"
  copy_required_file "${SRC_ROOT}/opus/COPYING"                       "${OUTPUT_DIR}/licenses/opus-COPYING.txt"
  copy_required_file "${SRC_ROOT}/libwebp/COPYING"                    "${OUTPUT_DIR}/licenses/libwebp-COPYING.txt"
  copy_required_file "${SRC_ROOT}/libwebp/PATENTS"                    "${OUTPUT_DIR}/licenses/libwebp-PATENTS.txt"
  copy_required_file "${SRC_ROOT}/lame/COPYING"                       "${OUTPUT_DIR}/licenses/lame-COPYING.txt"
  copy_required_file "${SRC_ROOT}/lame/LICENSE"                       "${OUTPUT_DIR}/licenses/lame-LICENSE.txt"
  copy_required_file "${SRC_ROOT}/x264/COPYING"                       "${OUTPUT_DIR}/licenses/x264-COPYING.GPLv2.txt"
  copy_required_file "${SRC_ROOT}/libvpx/LICENSE"                     "${OUTPUT_DIR}/licenses/libvpx-LICENSE.txt"
  copy_required_file "${SRC_ROOT}/libvpx/PATENTS"                     "${OUTPUT_DIR}/licenses/libvpx-PATENTS.txt"
  copy_required_file "${SRC_ROOT}/libvpx/third_party/x86inc/LICENSE"  "${OUTPUT_DIR}/licenses/libvpx-x86inc-LICENSE.txt"
  copy_required_file "${SRC_ROOT}/dav1d/COPYING"                      "${OUTPUT_DIR}/licenses/dav1d-COPYING.txt"

  # 5. Determine required system libraries (merge baseline + FFmpeg config.mak EXTRALIBS)
  local system_libs=()
  if [[ "$TARGET_KIND" == "windows-msvc" ]]; then
    system_libs=(bcrypt ole32 user32 secur32 advapi32 shell32)
    local config_mak="${BUILD_ROOT}/ffmpeg/ffbuild/config.mak"
    if [[ -f "$config_mak" ]]; then
      local token norm existing found
      while IFS= read -r token; do
        norm="$(printf '%s' "$token" | tr -d '\r' | tr '[:upper:]' '[:lower:]' | sed -E 's/\.lib$//')"
        case "$norm" in
          ""|msvcrt|oldnames|kernel32|ucrt|vcruntime|av*|sw*|x264|libx264|vpx|dav1d|webp|libwebp|webpmux|libwebpmux|sharpyuv|libsharpyuv|mp3lame|opus|vorbis*|ogg|zlib|z)
            continue
            ;;
        esac
        found=0
        for existing in "${system_libs[@]}"; do
          if [[ "$existing" == "$norm" ]]; then
            found=1
            break
          fi
        done
        if [[ "$found" -eq 0 ]]; then
          system_libs+=("$norm")
        fi
      done < <(
        grep -E '^EXTRALIBS-(avfilter|avformat|avcodec|swscale|swresample|avutil)=' "$config_mak" \
          | sed -E 's/^[^=]+=//' \
          | tr ' ' '\n' \
          | grep -Ei '\.lib$' || true
      )
    fi
  elif [[ "$TARGET_KIND" == "macos" ]]; then
    system_libs=(m pthread iconv)
  else
    system_libs=(m pthread dl)
  fi

  if [[ "$TARGET_KIND" != "windows-msvc" ]]; then
    local config_mak="${BUILD_ROOT}/ffmpeg/ffbuild/config.mak"
    if [[ -f "$config_mak" ]]; then
      local prev="" token norm existing found
      while IFS= read -r token; do
        token="$(printf '%s' "$token" | tr -d '\r')"
        if [[ "$prev" == "-framework" ]]; then
          norm="framework=${token}"
          prev=""
        elif [[ "$token" == "-framework" ]]; then
          prev="-framework"
          continue
        elif [[ "$token" == -l* ]]; then
          norm="${token#-l}"
        else
          prev=""
          continue
        fi
        case "$norm" in
          ""|c|gcc*|av*|sw*|x264|vpx|dav1d|webp*|sharpyuv|mp3lame|opus|vorbis*|ogg|z|zlib)
            continue
            ;;
        esac
        found=0
        for existing in "${system_libs[@]}"; do
          if [[ "$existing" == "$norm" ]]; then
            found=1
            break
          fi
        done
        if [[ "$found" -eq 0 ]]; then
          system_libs+=("$norm")
        fi
      done < <(
        grep -E '^EXTRALIBS-(avfilter|avformat|avcodec|swscale|swresample|avutil)=' "$config_mak" \
          | sed -E 's/^[^=]+=//' \
          | tr ' ' '\n' || true
      )
    fi
  fi

  # 6. Write manifest.json
  json_string_array() {
    local first=1 item
    printf '['
    for item in "$@"; do
      if [[ "$first" -eq 1 ]]; then
        first=0
      else
        printf ', '
      fi
      printf '"%s"' "$item"
    done
    printf ']'
  }

  local built_at
  built_at="$(date -u '+%Y-%m-%dT%H:%M:%SZ')"

  local total_lib_bytes=0
  local f sz
  for f in "${OUTPUT_DIR}/lib"/*"${LIB_EXT}"; do
    sz="$(wc -c <"$f" | tr -d '[:space:]')"
    total_lib_bytes=$((total_lib_bytes + sz))
  done

  cat >"${OUTPUT_DIR}/manifest.json" <<EOF
{
  "schema_version": 1,
  "ffmpeg_version": "${FFMPEG_VERSION}",
  "target": "${TARGET}",
  "crt": "${CRT_MODE}",
  "license": "GPL-2.0-or-later",
  "built_at_utc": "${built_at}",
  "static_lib_extension": "${LIB_EXT}",
  "total_lib_bytes": ${total_lib_bytes},
  "link_libs": $(json_string_array "${BUNDLE_LINK_LIBS[@]}"),
  "system_libs": $(json_string_array "${system_libs[@]}"),
  "libraries": {
    "ffmpeg": "${FFMPEG_VERSION}",
    "zlib": "${ZLIB_VERSION}",
    "libogg": "${OGG_VERSION}",
    "libvorbis": "${VORBIS_VERSION}",
    "opus": "${OPUS_VERSION}",
    "libwebp": "${WEBP_VERSION}",
    "lame": "${LAME_VERSION}",
    "x264": "${X264_COMMIT}",
    "libvpx": "${VPX_VERSION}",
    "dav1d": "${DAV1D_VERSION}"
  },
  "components": {
    "encoders": $(json_string_array "${FFMPEG_ENCODERS[@]}"),
    "decoders": $(json_string_array "${FFMPEG_DECODERS[@]}"),
    "muxers": $(json_string_array "${FFMPEG_MUXERS[@]}"),
    "demuxers": $(json_string_array "${FFMPEG_DEMUXERS[@]}"),
    "parsers": $(json_string_array "${FFMPEG_PARSERS[@]}"),
    "bsfs": $(json_string_array "${FFMPEG_BSFS[@]}"),
    "filters": $(json_string_array "${FFMPEG_FILTERS[@]}" buffer buffersink abuffer abuffersink),
    "protocols": $(json_string_array "${FFMPEG_PROTOCOLS[@]}")
  }
}
EOF

  log "=== Build complete ==="
  log "Total static library size: ${total_lib_bytes} bytes"
  ls -lh "${OUTPUT_DIR}/lib"
}

# -----------------------------------------------------------------------------
# Main build pipeline (dependency order)
# -----------------------------------------------------------------------------
build_zlib
build_ogg
build_vorbis
build_opus
build_webp
build_lame
build_x264
build_vpx
build_dav1d
build_ffmpeg
stage_bundle
