#!/usr/bin/env bash
# =============================================================================
# Forma Prebuilt FFmpeg 7.1 LTS Static Library Fetcher (macOS & Linux)
#
# Fetches, verifies (SHA-256), safely extracts, and validates Forma's prebuilt
# trimmed FFmpeg 7.1 LTS static dev bundle (`include/`, `lib/`, `licenses/`,
# `manifest.json`) into `.cache/ffmpeg-libs/<target>`.
#
# Supports:
#   1. Pulling OCI artifacts directly from GitHub Packages (GHCR, default):
#      `ghcr.io/<owner>/<repo>-ffmpeg-libs:<version>-<target>` (pure HTTPS, no Docker/ORAS)
#   2. Downloading from GitHub Releases (`--source release`) or `--release-base-url`
#   3. Installing from a local archive via `--archive <path>`
#
# SHA-256 verification is mandatory unless `--skip-checksum` is explicitly set.
# =============================================================================

set -euo pipefail

VERSION="7.1.5"
TARGET=""
REPOSITORY="XYZ1024-alt/Forma"
SOURCE="ghcr"
OCI_REGISTRY="ghcr.io"
OCI_REPO=""
OCI_TAG=""
TAG=""
RELEASE_BASE_URL=""
ARCHIVE_PATH=""
SHA256_INPUT=""
DESTINATION=""
GITHUB_TOKEN_INPUT=""
FORCE=0
SKIP_CHECKSUM=0

log() {
  printf '[fetch-ffmpeg-libs] %s\n' "$*" >&2
}

die() {
  printf '[fetch-ffmpeg-libs] ERROR: %s\n' "$*" >&2
  exit 1
}

usage() {
  cat <<'EOF'
Usage: scripts/fetch-ffmpeg-libs.sh [options]

Options:
  --version <ver>           FFmpeg bundle version (default: 7.1.5)
  --target <triple>         Target triple (default: auto-detected host target)
  --repo <owner/repo>       GitHub repository (default: XYZ1024-alt/Forma)
  --source <ghcr|release>   Download source (default: ghcr)
  --oci-registry <host>     OCI registry host (default: ghcr.io)
  --oci-repo <owner/name>   OCI repository path (default: <repo-lower>-ffmpeg-libs)
  --oci-tag <tag>           OCI artifact tag (default: <version>-<target>)
  --tag <tag>               GitHub Release tag when --source release (default: ffmpeg-libs-<version>)
  --release-base-url <url>  Custom base URL for archive + .sha256 downloads
  --archive <path>          Use a local .tar.gz archive instead of downloading
  --sha256 <hex>            Expected SHA-256 hex digest (overrides sidecar/remote .sha256)
  --destination <dir>       Install destination (default: .cache/ffmpeg-libs/<target>)
  --github-token <token>    GitHub token (defaults to GH_TOKEN / GITHUB_TOKEN env)
  --force                   Re-extract even if destination matches .archive.sha256
  --skip-checksum           Skip SHA-256 verification (not recommended)
  -h, --help                Show this help message
EOF
}

detect_host_target() {
  local uname_s uname_m
  uname_s="$(uname -s)"
  uname_m="$(uname -m)"
  case "$uname_s" in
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
      die "Unsupported host OS for fetch-ffmpeg-libs.sh: $uname_s (on Windows, use scripts/fetch-ffmpeg-libs.ps1)"
      ;;
  esac
}

compute_sha256() {
  local file="$1"
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$file" | awk '{print tolower($1)}'
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$file" | awk '{print tolower($1)}'
  elif command -v openssl >/dev/null 2>&1; then
    openssl dgst -sha256 "$file" | awk '{print tolower($NF)}'
  else
    die "No SHA-256 tool found (expected sha256sum, shasum, or openssl)"
  fi
}

parse_sha256_text() {
  local text="$1"
  local expected_name="${2:-}"
  local fallback=""
  local line trimmed hash rest leaf

  while IFS= read -r line || [[ -n "$line" ]]; do
    trimmed="$(printf '%s' "$line" | tr -d '\r' | sed -E 's/^[[:space:]]+//; s/[[:space:]]+$//')"
    [[ -z "$trimmed" || "$trimmed" == \#* ]] && continue
    if [[ "$trimmed" =~ ^([0-9a-fA-F]{64})([[:space:]]+\*?(.+))?$ ]]; then
      hash="$(printf '%s' "${BASH_REMATCH[1]}" | tr '[:upper:]' '[:lower:]')"
      rest="${BASH_REMATCH[3]:-}"
      if [[ -n "$expected_name" && -n "$rest" ]]; then
        leaf="$(basename "$rest")"
        if [[ "$leaf" == "$expected_name" ]]; then
          printf '%s' "$hash"
          return 0
        fi
      fi
      if [[ -z "$fallback" ]]; then
        fallback="$hash"
      fi
    fi
  done <<<"$text"

  if [[ -n "$fallback" ]]; then
    printf '%s' "$fallback"
    return 0
  fi
  die "Could not parse a valid 64-character SHA-256 hex digest from checksum input."
}

download_file() {
  local url="$1"
  local out="$2"
  local max_attempts="${3:-3}"
  local attempt
  for ((attempt = 1; attempt <= max_attempts; attempt++)); do
    log "Downloading: ${url} (attempt ${attempt}/${max_attempts})"
    rm -f "$out"
    if curl -fsSL --connect-timeout 30 --max-time 300 -o "$out" "$url" && [[ -s "$out" ]]; then
      return 0
    fi
    rm -f "$out"
    if [[ "$attempt" -lt "$max_attempts" ]]; then
      sleep $((2 * attempt))
    fi
  done
  return 1
}

download_with_auth_redirect() {
  local url="$1"
  local out="$2"
  shift 2
  local auth_headers=("$@")
  local max_attempts=3
  local attempt headers_file status location

  headers_file="${WORK_TMP}/redirect-headers.$$.txt"
  for ((attempt = 1; attempt <= max_attempts; attempt++)); do
    log "Downloading authenticated blob: ${url} (attempt ${attempt}/${max_attempts})"
    rm -f "$out" "$headers_file"
    status="$(curl -sS --connect-timeout 30 --max-time 60 \
      -D "$headers_file" \
      -o "$out" \
      -w '%{http_code}' \
      ${auth_headers[@]+"${auth_headers[@]}"} \
      "$url" || true)"
    case "$status" in
      301|302|303|307|308)
        location="$(awk 'tolower($1)=="location:" { sub(/^[^:]+:[[:space:]]*/, ""); sub(/\r$/, ""); print; exit }' "$headers_file")"
        rm -f "$headers_file" "$out"
        # Follow signed CDN redirect WITHOUT forwarding the registry/GitHub Authorization header.
        if [[ -n "$location" ]] && download_file "$location" "$out" 1; then
          return 0
        fi
        ;;
      200)
        rm -f "$headers_file"
        if [[ -s "$out" ]]; then
          return 0
        fi
        ;;
      *)
        rm -f "$headers_file" "$out"
        log "Authenticated request returned HTTP ${status:-unknown}"
        ;;
    esac
    if [[ "$attempt" -lt "$max_attempts" ]]; then
      sleep $((2 * attempt))
    fi
  done
  return 1
}

extract_json_token() {
  local json_file="$1"
  if command -v python3 >/dev/null 2>&1; then
    python3 - "$json_file" <<'PY'
import json, sys
with open(sys.argv[1], "r", encoding="utf-8") as fh:
    data = json.load(fh)
tok = data.get("token", "")
if not tok:
    sys.exit(1)
print(tok)
PY
  elif command -v jq >/dev/null 2>&1; then
    jq -er '.token' "$json_file"
  else
    sed -nE 's/.*"token"[[:space:]]*:[[:space:]]*"([^"]+)".*/\1/p' "$json_file" | head -n 1
  fi
}

get_oci_bearer_token() {
  local registry="$1"
  local oci_repo="$2"
  local gh_token="${3:-}"
  local token_url="https://${registry}/token?service=${registry}&scope=repository:${oci_repo}:pull"
  local token_json="${WORK_TMP}/oci-token.json"
  local bearer=""

  if [[ -n "$gh_token" ]]; then
    local basic
    basic="$(printf 'token:%s' "$gh_token" | base64 | tr -d '\r\n')"
    if curl -fsSL --connect-timeout 30 --max-time 60 \
      -H "Authorization: Basic ${basic}" \
      -H "User-Agent: Forma-fetch-ffmpeg-libs" \
      -o "$token_json" \
      "$token_url" 2>/dev/null; then
      bearer="$(extract_json_token "$token_json" || true)"
      if [[ -n "$bearer" ]]; then
        printf '%s' "$bearer"
        return 0
      fi
    fi
    log "Authenticated GHCR token exchange failed; retrying anonymous pull..."
  fi

  if curl -fsSL --connect-timeout 30 --max-time 60 \
    -H "User-Agent: Forma-fetch-ffmpeg-libs" \
    -o "$token_json" \
    "$token_url"; then
    bearer="$(extract_json_token "$token_json" || true)"
    if [[ -n "$bearer" ]]; then
      printf '%s' "$bearer"
      return 0
    fi
  fi

  die "Failed to obtain GHCR pull token for '${registry}/${oci_repo}'. Ensure the package exists and is Public (or provide GITHUB_TOKEN/GH_TOKEN with read:packages)."
}

download_from_ghcr() {
  local registry="$1"
  local oci_repo="$2"
  local oci_tag="$3"
  local archive_name="$4"
  local out_archive="$5"
  local out_checksum="$6"
  local gh_token="${7:-}"

  log "Fetching OCI manifest: ${registry}/${oci_repo}:${oci_tag}"
  local bearer
  bearer="$(get_oci_bearer_token "$registry" "$oci_repo" "$gh_token")"

  local manifest_file="${WORK_TMP}/oci-manifest.json"
  local manifest_url="https://${registry}/v2/${oci_repo}/manifests/${oci_tag}"
  curl -fsSL --connect-timeout 30 --max-time 60 \
    -H "Authorization: Bearer ${bearer}" \
    -H "Accept: application/vnd.oci.image.manifest.v1+json, application/vnd.docker.distribution.manifest.v2+json" \
    -H "User-Agent: Forma-fetch-ffmpeg-libs" \
    -o "$manifest_file" \
    "$manifest_url" || die "Failed to fetch OCI manifest '${registry}/${oci_repo}:${oci_tag}'."

  local parsed
  if command -v python3 >/dev/null 2>&1; then
    parsed="$(python3 - "$manifest_file" "$archive_name" <<'PY'
import json, sys
with open(sys.argv[1], "r", encoding="utf-8") as fh:
    manifest = json.load(fh)
archive_name = sys.argv[2]
archive_digest = ""
checksum_digest = ""
for layer in manifest.get("layers", []):
    ann = layer.get("annotations") or {}
    title = ann.get("org.opencontainers.image.title", "")
    digest = layer.get("digest", "")
    if title == archive_name:
        archive_digest = digest
    elif title == f"{archive_name}.sha256":
        checksum_digest = digest
    elif not archive_digest and not title.endswith(".sha256"):
        archive_digest = digest
if not archive_digest:
    raise SystemExit(f"Archive layer '{archive_name}' not found in OCI manifest")
print(archive_digest)
print(checksum_digest)
PY
)"
  elif command -v jq >/dev/null 2>&1; then
    local ad cd
    ad="$(jq -r --arg name "$archive_name" '(.layers[] | select((.annotations["org.opencontainers.image.title"] // "") == $name) | .digest), (.layers[] | select(((.annotations["org.opencontainers.image.title"] // "") | endswith(".sha256")) | not) | .digest)' "$manifest_file" | head -n 1)"
    cd="$(jq -r --arg name "${archive_name}.sha256" '.layers[] | select((.annotations["org.opencontainers.image.title"] // "") == $name) | .digest' "$manifest_file" | head -n 1)"
    [[ -n "$ad" ]] || die "Archive layer '${archive_name}' not found in OCI manifest"
    parsed="$(printf '%s\n%s\n' "$ad" "$cd")"
  else
    die "Either python3 or jq is required to parse OCI manifests from GHCR."
  fi

  local archive_digest checksum_digest
  archive_digest="$(sed -n '1p' <<<"$parsed")"
  checksum_digest="$(sed -n '2p' <<<"$parsed")"

  download_with_auth_redirect \
    "https://${registry}/v2/${oci_repo}/blobs/${archive_digest}" \
    "$out_archive" \
    -H "Authorization: Bearer ${bearer}" \
    -H "User-Agent: Forma-fetch-ffmpeg-libs" \
    || die "Failed to download OCI archive blob '${archive_digest}' from '${registry}/${oci_repo}'."

  local sidecar_hash=""
  if [[ -n "$checksum_digest" ]]; then
    download_with_auth_redirect \
      "https://${registry}/v2/${oci_repo}/blobs/${checksum_digest}" \
      "$out_checksum" \
      -H "Authorization: Bearer ${bearer}" \
      -H "User-Agent: Forma-fetch-ffmpeg-libs" \
      || die "Failed to download OCI checksum blob '${checksum_digest}' from '${registry}/${oci_repo}'."
    sidecar_hash="$(parse_sha256_text "$(cat "$out_checksum")" "$archive_name")"
  fi

  local manifest_hash=""
  if [[ "$archive_digest" =~ ^sha256:([0-9a-fA-F]{64})$ ]]; then
    manifest_hash="$(printf '%s' "${BASH_REMATCH[1]}" | tr '[:upper:]' '[:lower:]')"
  fi

  if [[ -n "$manifest_hash" && -n "$sidecar_hash" && "$manifest_hash" != "$sidecar_hash" ]]; then
    die "OCI manifest digest (${manifest_hash}) disagrees with bundled .sha256 sidecar (${sidecar_hash})."
  fi

  if [[ -n "$sidecar_hash" ]]; then
    DISCOVERED_EXPECTED_HASH="$sidecar_hash"
  else
    DISCOVERED_EXPECTED_HASH="$manifest_hash"
  fi
}

lookup_release_asset_api_url() {
  local release_json="$1"
  local asset_name="$2"
  if command -v python3 >/dev/null 2>&1; then
    python3 - "$release_json" "$asset_name" <<'PY'
import json, sys
with open(sys.argv[1], "r", encoding="utf-8") as fh:
    data = json.load(fh)
for asset in data.get("assets", []):
    if asset.get("name") == sys.argv[2]:
        print(asset.get("url", ""))
        sys.exit(0)
sys.exit(1)
PY
  elif command -v jq >/dev/null 2>&1; then
    jq -er --arg name "$asset_name" '.assets[] | select(.name == $name) | .url' "$release_json" | head -n 1
  else
    die "Either python3 or jq is required to parse GitHub Release API metadata when using a token."
  fi
}

download_release_asset() {
  local asset_name="$1"
  local out_file="$2"

  if [[ -n "$RELEASE_BASE_URL" ]]; then
    download_file "${RELEASE_BASE_URL%/}/${asset_name}" "$out_file" 3 \
      || die "Failed to download ${asset_name} from ${RELEASE_BASE_URL}"
    return 0
  fi

  if [[ -n "$EFFECTIVE_TOKEN" ]]; then
    if [[ ! -s "$RELEASE_META_FILE" ]]; then
      local meta_url="https://api.github.com/repos/${REPOSITORY}/releases/tags/${EFFECTIVE_TAG}"
      log "Querying GitHub Release metadata: ${meta_url}"
      curl -fsSL --connect-timeout 30 --max-time 60 \
        -H "Authorization: Bearer ${EFFECTIVE_TOKEN}" \
        -H "Accept: application/vnd.github+json" \
        -H "User-Agent: Forma-fetch-ffmpeg-libs" \
        -H "X-GitHub-Api-Version: 2022-11-28" \
        -o "$RELEASE_META_FILE" \
        "$meta_url" || die "Failed to query GitHub Release '${EFFECTIVE_TAG}' in '${REPOSITORY}'."
    fi
    local asset_api_url
    asset_api_url="$(lookup_release_asset_api_url "$RELEASE_META_FILE" "$asset_name" || true)"
    [[ -n "$asset_api_url" ]] \
      || die "Release '${EFFECTIVE_TAG}' in '${REPOSITORY}' does not contain asset '${asset_name}'."
    download_with_auth_redirect "$asset_api_url" "$out_file" \
      -H "Authorization: Bearer ${EFFECTIVE_TOKEN}" \
      -H "Accept: application/octet-stream" \
      -H "User-Agent: Forma-fetch-ffmpeg-libs" \
      -H "X-GitHub-Api-Version: 2022-11-28" \
      || die "Failed to download asset '${asset_name}' via GitHub API."
    return 0
  fi

  local public_url="https://github.com/${REPOSITORY}/releases/download/${EFFECTIVE_TAG}/${asset_name}"
  if download_file "$public_url" "$out_file" 2; then
    return 0
  fi

  if command -v gh >/dev/null 2>&1; then
    log "Direct download failed; falling back to authenticated 'gh release download'..."
    local out_dir
    out_dir="$(dirname "$out_file")"
    if gh release download "$EFFECTIVE_TAG" --repo "$REPOSITORY" --pattern "$asset_name" --dir "$out_dir" --clobber \
      && [[ -s "$out_file" ]]; then
      return 0
    fi
  fi

  die "Failed to download '${asset_name}' from '${REPOSITORY}' tag '${EFFECTIVE_TAG}'. If '${REPOSITORY}' is private, pass --github-token, set GH_TOKEN/GITHUB_TOKEN, or authenticate with 'gh'."
}

extract_tar_safely() {
  local archive="$1"
  local dest="$2"
  mkdir -p "$dest"

  local entry
  while IFS= read -r entry; do
    [[ -z "$entry" ]] && continue
    if [[ "$entry" == /* || "$entry" =~ (^|/)\.\.(/|$) ]]; then
      die "Refusing to extract unsafe archive path: '${entry}'"
    fi
  done < <(tar -tzf "$archive")

  tar -xzf "$archive" -C "$dest"
}

resolve_bundle_root() {
  local staging="$1"
  if [[ -f "${staging}/manifest.json" ]]; then
    printf '%s' "$staging"
    return 0
  fi

  local count=0 candidate=""
  local entry
  for entry in "$staging"/*; do
    [[ -e "$entry" ]] || continue
    count=$((count + 1))
    candidate="$entry"
  done
  if [[ "$count" -eq 1 && -d "$candidate" && -f "${candidate}/manifest.json" ]]; then
    printf '%s' "$candidate"
    return 0
  fi
  die "Extracted bundle is missing manifest.json at root: ${staging}"
}

validate_bundle() {
  local root="$1"
  local expected_target="$2"

  local dir
  for dir in include lib licenses; do
    [[ -d "${root}/${dir}" ]] || die "Bundle is missing required directory: ${root}/${dir}"
  done
  [[ -f "${root}/manifest.json" ]] || die "Bundle is missing required manifest: ${root}/manifest.json"

  local hdr
  for hdr in \
    libavfilter/avfilter.h \
    libavformat/avformat.h \
    libavcodec/avcodec.h \
    libswscale/swscale.h \
    libswresample/swresample.h \
    libavutil/avutil.h; do
    [[ -f "${root}/include/${hdr}" ]] || die "Bundle is missing required FFmpeg header: ${root}/include/${hdr}"
  done

  local license_count
  license_count="$(find "${root}/licenses" -maxdepth 1 -type f | wc -l | tr -d '[:space:]')"
  [[ "$license_count" -gt 0 ]] || die "Bundle licenses/ directory contains no files: ${root}/licenses"

  local manifest_target manifest_version manifest_crt
  local link_libs=()
  if command -v python3 >/dev/null 2>&1; then
    local parsed
    parsed="$(python3 - "${root}/manifest.json" <<'PY'
import json, sys
with open(sys.argv[1], "r", encoding="utf-8") as fh:
    m = json.load(fh)
for key in ("ffmpeg_version", "target", "crt", "link_libs", "system_libs"):
    if key not in m:
        raise SystemExit(f"manifest.json is missing required field '{key}'")
print(m["target"])
print(m["ffmpeg_version"])
print(m["crt"])
for lib in m["link_libs"]:
    print("LIB:" + str(lib))
PY
)"
    manifest_target="$(sed -n '1p' <<<"$parsed")"
    manifest_version="$(sed -n '2p' <<<"$parsed")"
    manifest_crt="$(sed -n '3p' <<<"$parsed")"
    while IFS= read -r line; do
      [[ "$line" == LIB:* ]] && link_libs+=("${line#LIB:}")
    done <<<"$parsed"
  else
    manifest_target="$(sed -nE 's/.*"target"[[:space:]]*:[[:space:]]*"([^"]+)".*/\1/p' "${root}/manifest.json" | head -n 1)"
    manifest_version="$(sed -nE 's/.*"ffmpeg_version"[[:space:]]*:[[:space:]]*"([^"]+)".*/\1/p' "${root}/manifest.json" | head -n 1)"
    manifest_crt="$(sed -nE 's/.*"crt"[[:space:]]*:[[:space:]]*"([^"]+)".*/\1/p' "${root}/manifest.json" | head -n 1)"
    local raw_libs
    raw_libs="$(sed -nE 's/.*"link_libs"[[:space:]]*:[[:space:]]*\[([^]]+)\].*/\1/p' "${root}/manifest.json" | head -n 1)"
    raw_libs="$(printf '%s' "$raw_libs" | tr -d ' "')"
    IFS=',' read -r -a link_libs <<<"$raw_libs"
  fi

  [[ -n "$manifest_target" && -n "$manifest_version" && -n "$manifest_crt" ]] \
    || die "Failed to parse required fields from ${root}/manifest.json"
  if [[ -n "$expected_target" && "$manifest_target" != "$expected_target" ]]; then
    die "Bundle target mismatch: expected '${expected_target}', manifest declares '${manifest_target}'"
  fi
  [[ "${#link_libs[@]}" -gt 0 ]] || die "manifest.json declares an empty link_libs array."

  local total_bytes=0 lib_name lib_file sz
  for lib_name in "${link_libs[@]}"; do
    if [[ "$manifest_target" == *-windows-msvc ]]; then
      lib_file="${root}/lib/${lib_name}.lib"
    else
      lib_file="${root}/lib/lib${lib_name}.a"
    fi
    [[ -s "$lib_file" ]] || die "Bundle is missing or has empty static library: ${lib_file}"
    sz="$(wc -c <"$lib_file" | tr -d '[:space:]')"
    total_bytes=$((total_bytes + sz))
  done

  VALIDATED_VERSION="$manifest_version"
  VALIDATED_TARGET="$manifest_target"
  VALIDATED_CRT="$manifest_crt"
  VALIDATED_LIB_COUNT="${#link_libs[@]}"
  VALIDATED_TOTAL_BYTES="$total_bytes"
  VALIDATED_LICENSE_COUNT="$license_count"
}

# -----------------------------------------------------------------------------
# Parse arguments
# -----------------------------------------------------------------------------
while [[ $# -gt 0 ]]; do
  case "$1" in
    --version)          [[ $# -ge 2 ]] || die "$1 requires a value"; VERSION="$2"; shift 2 ;;
    --target)           [[ $# -ge 2 ]] || die "$1 requires a value"; TARGET="$2"; shift 2 ;;
    --repo)             [[ $# -ge 2 ]] || die "$1 requires a value"; REPOSITORY="$2"; shift 2 ;;
    --source)           [[ $# -ge 2 ]] || die "$1 requires a value"; SOURCE="$2"; shift 2 ;;
    --oci-registry)     [[ $# -ge 2 ]] || die "$1 requires a value"; OCI_REGISTRY="$2"; shift 2 ;;
    --oci-repo)         [[ $# -ge 2 ]] || die "$1 requires a value"; OCI_REPO="$2"; shift 2 ;;
    --oci-tag)          [[ $# -ge 2 ]] || die "$1 requires a value"; OCI_TAG="$2"; shift 2 ;;
    --tag)              [[ $# -ge 2 ]] || die "$1 requires a value"; TAG="$2"; shift 2 ;;
    --release-base-url) [[ $# -ge 2 ]] || die "$1 requires a value"; RELEASE_BASE_URL="$2"; shift 2 ;;
    --archive)          [[ $# -ge 2 ]] || die "$1 requires a value"; ARCHIVE_PATH="$2"; shift 2 ;;
    --sha256)           [[ $# -ge 2 ]] || die "$1 requires a value"; SHA256_INPUT="$2"; shift 2 ;;
    --destination)      [[ $# -ge 2 ]] || die "$1 requires a value"; DESTINATION="$2"; shift 2 ;;
    --github-token)     [[ $# -ge 2 ]] || die "$1 requires a value"; GITHUB_TOKEN_INPUT="$2"; shift 2 ;;
    --force)            FORCE=1; shift ;;
    --skip-checksum)    SKIP_CHECKSUM=1; shift ;;
    -h|--help)          usage; exit 0 ;;
    *)                  die "Unknown option: $1 (use --help)" ;;
  esac
done

case "$SOURCE" in
  ghcr|release) ;;
  *) die "Unsupported --source '${SOURCE}' (expected 'ghcr' or 'release')" ;;
esac

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"

if [[ -z "$TARGET" ]]; then
  TARGET="$(detect_host_target)"
fi
if [[ -z "$DESTINATION" ]]; then
  DESTINATION="${REPO_ROOT}/.cache/ffmpeg-libs/${TARGET}"
fi
mkdir -p "$(dirname "$DESTINATION")"
DEST_PARENT="$(cd "$(dirname "$DESTINATION")" && pwd)"
DEST_FULL="${DEST_PARENT}/$(basename "$DESTINATION")"

ARCHIVE_NAME="Forma-ffmpeg-libs-${TARGET}-${VERSION}.tar.gz"
EFFECTIVE_TAG="${TAG:-ffmpeg-libs-${VERSION}}"
REPO_LOWER="$(printf '%s' "$REPOSITORY" | tr '[:upper:]' '[:lower:]')"
EFFECTIVE_OCI_REPO="$(printf '%s' "${OCI_REPO:-${REPO_LOWER}-ffmpeg-libs}" | tr '[:upper:]' '[:lower:]')"
EFFECTIVE_OCI_TAG="${OCI_TAG:-${VERSION}-${TARGET}}"
EFFECTIVE_TOKEN="${GITHUB_TOKEN_INPUT:-${GH_TOKEN:-${GITHUB_TOKEN:-}}}"

WORK_TMP="$(mktemp -d "${TMPDIR:-/tmp}/forma-ffmpeg-fetch.XXXXXX")"
RELEASE_META_FILE="${WORK_TMP}/release.json"
STAGING_DIR=""
DISCOVERED_EXPECTED_HASH=""

cleanup() {
  rm -rf "$WORK_TMP"
  if [[ -n "$STAGING_DIR" && -d "$STAGING_DIR" ]]; then
    rm -rf "$STAGING_DIR"
  fi
}
trap cleanup EXIT

# 1. Resolve archive source
if [[ -n "$ARCHIVE_PATH" ]]; then
  [[ -f "$ARCHIVE_PATH" ]] || die "Specified archive does not exist: ${ARCHIVE_PATH}"
  RESOLVED_ARCHIVE="$(cd "$(dirname "$ARCHIVE_PATH")" && pwd)/$(basename "$ARCHIVE_PATH")"
  EFFECTIVE_ARCHIVE_NAME="$(basename "$RESOLVED_ARCHIVE")"
  log "Using local archive: ${RESOLVED_ARCHIVE}"
elif [[ -n "$RELEASE_BASE_URL" || "$SOURCE" == "release" ]]; then
  RESOLVED_ARCHIVE="${WORK_TMP}/${ARCHIVE_NAME}"
  EFFECTIVE_ARCHIVE_NAME="$ARCHIVE_NAME"
  download_release_asset "$ARCHIVE_NAME" "$RESOLVED_ARCHIVE"
else
  RESOLVED_ARCHIVE="${WORK_TMP}/${ARCHIVE_NAME}"
  EFFECTIVE_ARCHIVE_NAME="$ARCHIVE_NAME"
  download_from_ghcr \
    "$OCI_REGISTRY" \
    "$EFFECTIVE_OCI_REPO" \
    "$EFFECTIVE_OCI_TAG" \
    "$ARCHIVE_NAME" \
    "$RESOLVED_ARCHIVE" \
    "${WORK_TMP}/${ARCHIVE_NAME}.sha256" \
    "$EFFECTIVE_TOKEN"
fi

# 2. Verify SHA-256
ACTUAL_HASH="$(compute_sha256 "$RESOLVED_ARCHIVE")"
if [[ "$SKIP_CHECKSUM" -eq 1 ]]; then
  log "WARNING: Skipping SHA-256 verification (--skip-checksum). Computed SHA-256: ${ACTUAL_HASH}"
else
  EXPECTED_HASH=""
  if [[ -n "$SHA256_INPUT" ]]; then
    EXPECTED_HASH="$(parse_sha256_text "$SHA256_INPUT" "$EFFECTIVE_ARCHIVE_NAME")"
  elif [[ -n "$DISCOVERED_EXPECTED_HASH" ]]; then
    EXPECTED_HASH="$DISCOVERED_EXPECTED_HASH"
  elif [[ -n "$ARCHIVE_PATH" ]]; then
    SIDECAR="${RESOLVED_ARCHIVE}.sha256"
    [[ -f "$SIDECAR" ]] || die "Checksum file not found at '${SIDECAR}'. Pass --sha256 <hex>, place a sidecar .sha256 file next to the archive, or pass --skip-checksum."
    EXPECTED_HASH="$(parse_sha256_text "$(cat "$SIDECAR")" "$EFFECTIVE_ARCHIVE_NAME")"
  else
    REMOTE_SHA="${WORK_TMP}/${ARCHIVE_NAME}.sha256"
    download_release_asset "${ARCHIVE_NAME}.sha256" "$REMOTE_SHA"
    EXPECTED_HASH="$(parse_sha256_text "$(cat "$REMOTE_SHA")" "$EFFECTIVE_ARCHIVE_NAME")"
  fi

  if [[ "$ACTUAL_HASH" != "$EXPECTED_HASH" ]]; then
    die "SHA-256 mismatch for '${EFFECTIVE_ARCHIVE_NAME}': expected ${EXPECTED_HASH}, got ${ACTUAL_HASH}"
  fi
  log "SHA-256 verified: ${ACTUAL_HASH}"
fi

# 3. Skip re-extraction if destination already matches this verified archive
MARKER_FILE="${DEST_FULL}/.archive.sha256"
SKIP_EXTRACT=0
if [[ "$FORCE" -eq 0 && -d "$DEST_FULL" && -f "$MARKER_FILE" ]]; then
  INSTALLED_HASH="$(tr -d '[:space:]' <"$MARKER_FILE" | tr '[:upper:]' '[:lower:]')"
  if [[ "$INSTALLED_HASH" == "$ACTUAL_HASH" ]]; then
    validate_bundle "$DEST_FULL" "$TARGET"
    log "Existing bundle at '${DEST_FULL}' already matches SHA-256 ${ACTUAL_HASH} (use --force to re-extract)."
    SKIP_EXTRACT=1
  fi
fi

# 4. Extract into staging directory and validate before swapping in
if [[ "$SKIP_EXTRACT" -eq 0 ]]; then
  STAGING_DIR="$(mktemp -d "${DEST_PARENT}/.forma-ffmpeg-stage.XXXXXX")"
  log "Extracting archive into staging directory..."
  extract_tar_safely "$RESOLVED_ARCHIVE" "$STAGING_DIR"

  BUNDLE_ROOT="$(resolve_bundle_root "$STAGING_DIR")"
  validate_bundle "$BUNDLE_ROOT" "$TARGET"
  printf '%s\n' "$ACTUAL_HASH" >"${BUNDLE_ROOT}/.archive.sha256"

  rm -rf "$DEST_FULL"
  mv "$BUNDLE_ROOT" "$DEST_FULL"
  if [[ -d "$STAGING_DIR" ]]; then
    rm -rf "$STAGING_DIR"
  fi
  STAGING_DIR=""
fi

TOTAL_MIB="$(awk -v b="$VALIDATED_TOTAL_BYTES" 'BEGIN { printf "%.2f", b / 1048576 }')"
cat <<EOF

FFmpeg static dev bundle ready:
  Directory:    ${DEST_FULL}
  FFmpeg:       ${VALIDATED_VERSION}
  Target:       ${VALIDATED_TARGET}
  CRT:          ${VALIDATED_CRT}
  Libraries:    ${VALIDATED_LIB_COUNT} archives (${TOTAL_MIB} MiB total)
  Licenses:     ${VALIDATED_LICENSE_COUNT} files

Set FORMA_FFMPEG_LIB_DIR before building Forma:
  export FORMA_FFMPEG_LIB_DIR='${DEST_FULL}'
EOF
