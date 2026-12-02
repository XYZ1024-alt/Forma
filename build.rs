//! Compiles Forma's C17 media engine (`csrc/forma_media.c`), links the
//! trimmed static FFmpeg 7.1 LTS libraries from `FORMA_FFMPEG_LIB_DIR` (or the
//! local `.cache/ffmpeg-libs/<TARGET>` bundle), and embeds Windows resources.

use std::{
    collections::BTreeMap,
    env, fs,
    path::{Path, PathBuf},
    process::exit,
};

fn main() {
    println!("cargo:rerun-if-env-changed=FORMA_FFMPEG_LIB_DIR");
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rerun-if-changed=assets/forma.ico");
    println!("cargo:rerun-if-changed=csrc/forma_media.h");
    println!("cargo:rerun-if-changed=csrc/forma_media.c");

    let manifest_dir = PathBuf::from(
        env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR is set by cargo"),
    );
    let target = env::var("TARGET").expect("TARGET is set by cargo");
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();

    let bundle_dir = resolve_ffmpeg_lib_dir(&manifest_dir, &target);
    let include_dir = bundle_dir.join("include");
    let lib_dir = bundle_dir.join("lib");
    let manifest_path = bundle_dir.join("manifest.json");

    if !include_dir.is_dir() {
        fail(format!(
            "FFmpeg static bundle is missing include/ directory: {}",
            include_dir.display()
        ));
    }
    if !lib_dir.is_dir() {
        fail(format!(
            "FFmpeg static bundle is missing lib/ directory: {}",
            lib_dir.display()
        ));
    }
    if !manifest_path.is_file() {
        fail(format!(
            "FFmpeg static bundle is missing manifest.json: {}",
            manifest_path.display()
        ));
    }
    println!("cargo:rerun-if-changed={}", manifest_path.display());

    let manifest = parse_bundle_manifest(&manifest_path);
    if manifest.target != target {
        fail(format!(
            "FFmpeg static bundle target mismatch: Cargo target is '{target}', but {} declares '{}'",
            manifest_path.display(),
            manifest.target
        ));
    }
    if target_os == "windows" && target_env == "msvc" && manifest.crt != "/MD" {
        fail(format!(
            "FFmpeg static bundle CRT mismatch: expected '/MD' for x86_64-pc-windows-msvc, but {} declares '{}'",
            manifest_path.display(),
            manifest.crt
        ));
    }

    let is_msvc = target_os == "windows" && target_env == "msvc";
    for lib_name in &manifest.link_libs {
        let archive_name = if is_msvc {
            format!("{lib_name}.lib")
        } else {
            format!("lib{lib_name}.a")
        };
        let archive_path = lib_dir.join(&archive_name);
        if !archive_path.is_file() {
            fail(format!(
                "FFmpeg static bundle is missing library '{archive_name}' declared in manifest.json: {}",
                archive_path.display()
            ));
        }
    }

    let c_source = manifest_dir.join("csrc").join("forma_media.c");
    let c_header = manifest_dir.join("csrc").join("forma_media.h");
    if !c_source.is_file() || !c_header.is_file() {
        fail(format!(
            "Missing C17 media engine sources ({} and {})",
            c_header.display(),
            c_source.display()
        ));
    }

    let mut build = cc::Build::new();
    build
        .file(&c_source)
        .include(&include_dir)
        .include(manifest_dir.join("csrc"))
        .std("c17")
        .warnings(true);

    if is_msvc {
        // Match Rust's dynamic release CRT (/MD) and UTF-8 source/execution charset.
        build
            .static_crt(false)
            .flag("/utf-8")
            .define("_CRT_SECURE_NO_WARNINGS", None);
    }

    // Compile and emit `cargo:rustc-link-lib=static=forma_media` FIRST so that
    // the dependent object library precedes the FFmpeg static archives on the linker line.
    build.compile("forma_media");

    println!("cargo:rustc-link-search=native={}", lib_dir.display());
    for lib_name in &manifest.link_libs {
        println!("cargo:rustc-link-lib=static={lib_name}");
    }
    for sys_lib in &manifest.system_libs {
        let trimmed = sys_lib.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(framework) = trimmed.strip_prefix("framework=") {
            println!("cargo:rustc-link-lib=framework={framework}");
        } else {
            println!("cargo:rustc-link-lib={trimmed}");
        }
    }

    write_version_resource();
}

fn resolve_ffmpeg_lib_dir(manifest_dir: &Path, target: &str) -> PathBuf {
    let fetch_hint = if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        "./scripts/fetch-ffmpeg-libs.ps1"
    } else {
        "./scripts/fetch-ffmpeg-libs.sh"
    };

    if let Some(configured) = env::var_os("FORMA_FFMPEG_LIB_DIR")
        && !configured.is_empty()
    {
        let mut path = PathBuf::from(configured);
        if path.is_relative() {
            path = manifest_dir.join(path);
        }
        if path.is_dir() {
            return path;
        }
        fail(format!(
            "FORMA_FFMPEG_LIB_DIR is set, but the directory does not exist: {}\n\
             Hint: fetch the prebuilt bundle with `{fetch_hint}` or point FORMA_FFMPEG_LIB_DIR to a valid bundle directory.",
            path.display()
        ));
    }

    let default_cache = manifest_dir.join(".cache").join("ffmpeg-libs").join(target);
    if default_cache.is_dir() {
        return default_cache;
    }

    fail(format!(
        "Could not locate Forma's trimmed FFmpeg static library bundle for target '{target}'.\n\
         Checked:\n\
           1. FORMA_FFMPEG_LIB_DIR environment variable (not set)\n\
           2. Default local cache: {}\n\
         \n\
         To fetch the prebuilt bundle automatically, run:\n\
           {fetch_hint}\n\
         Or set FORMA_FFMPEG_LIB_DIR to an existing bundle containing include/, lib/, and manifest.json.",
        default_cache.display()
    ));
}

fn fail(message: String) -> ! {
    eprintln!("error: {message}");
    exit(1);
}

struct BundleManifest {
    target: String,
    crt: String,
    link_libs: Vec<String>,
    system_libs: Vec<String>,
}

fn parse_bundle_manifest(path: &Path) -> BundleManifest {
    let text = fs::read_to_string(path)
        .unwrap_or_else(|error| fail(format!("Failed to read {}: {error}", path.display())));

    let root = match JsonParser::new(&text).parse_document() {
        Ok(JsonValue::Object(map)) => map,
        Ok(_) => fail(format!(
            "Expected top-level JSON object in {}",
            path.display()
        )),
        Err(error) => fail(format!("Failed to parse {}: {error}", path.display())),
    };

    let target = require_string(&root, "target", path);
    let crt = require_string(&root, "crt", path);
    let link_libs = require_string_array(&root, "link_libs", path);
    let system_libs = require_string_array(&root, "system_libs", path);

    if link_libs.is_empty() {
        fail(format!(
            "manifest.json declares an empty link_libs array: {}",
            path.display()
        ));
    }

    BundleManifest {
        target,
        crt,
        link_libs,
        system_libs,
    }
}

fn require_string(object: &BTreeMap<String, JsonValue>, key: &str, path: &Path) -> String {
    match object.get(key) {
        Some(JsonValue::String(value)) => value.clone(),
        _ => fail(format!(
            "manifest.json is missing string field '{key}': {}",
            path.display()
        )),
    }
}

fn require_string_array(
    object: &BTreeMap<String, JsonValue>,
    key: &str,
    path: &Path,
) -> Vec<String> {
    let Some(JsonValue::Array(items)) = object.get(key) else {
        fail(format!(
            "manifest.json is missing array field '{key}': {}",
            path.display()
        ));
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        match item {
            JsonValue::String(value) => out.push(value.clone()),
            _ => fail(format!(
                "manifest.json field '{key}' must contain only strings: {}",
                path.display()
            )),
        }
    }
    out
}

enum JsonValue {
    Null,
    Bool,
    Number,
    String(String),
    Array(Vec<JsonValue>),
    Object(BTreeMap<String, JsonValue>),
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn new(input: &'a str) -> Self {
        Self {
            bytes: input.as_bytes(),
            pos: 0,
        }
    }

    fn parse_document(&mut self) -> Result<JsonValue, String> {
        self.skip_ws();
        let value = self.parse_value()?;
        self.skip_ws();
        if self.pos != self.bytes.len() {
            return Err(format!("trailing characters at byte {}", self.pos));
        }
        Ok(value)
    }

    fn skip_ws(&mut self) {
        while let Some(&b) = self.bytes.get(self.pos) {
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn parse_value(&mut self) -> Result<JsonValue, String> {
        self.skip_ws();
        match self.peek() {
            Some(b'{') => self.parse_object(),
            Some(b'[') => self.parse_array(),
            Some(b'"') => self.parse_string().map(JsonValue::String),
            Some(b't') => self.expect_literal(b"true").map(|()| JsonValue::Bool),
            Some(b'f') => self.expect_literal(b"false").map(|()| JsonValue::Bool),
            Some(b'n') => self.expect_literal(b"null").map(|()| JsonValue::Null),
            Some(b'-' | b'0'..=b'9') => self.parse_number(),
            Some(other) => Err(format!(
                "unexpected byte '{}' at offset {}",
                other as char, self.pos
            )),
            None => Err("unexpected end of JSON input".to_owned()),
        }
    }

    fn parse_object(&mut self) -> Result<JsonValue, String> {
        self.pos += 1; // '{'
        let mut map = BTreeMap::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(JsonValue::Object(map));
        }
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                return Err(format!("expected object key string at offset {}", self.pos));
            }
            let key = self.parse_string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(format!(
                    "expected ':' after key '{key}' at offset {}",
                    self.pos
                ));
            }
            self.pos += 1;
            let value = self.parse_value()?;
            map.insert(key, value);
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(JsonValue::Object(map));
                }
                _ => {
                    return Err(format!("expected ',' or '}}' at offset {}", self.pos));
                }
            }
        }
    }

    fn parse_array(&mut self) -> Result<JsonValue, String> {
        self.pos += 1; // '['
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(JsonValue::Array(items));
        }
        loop {
            let value = self.parse_value()?;
            items.push(value);
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b']') => {
                    self.pos += 1;
                    return Ok(JsonValue::Array(items));
                }
                _ => {
                    return Err(format!("expected ',' or ']' at offset {}", self.pos));
                }
            }
        }
    }

    fn parse_string(&mut self) -> Result<String, String> {
        self.pos += 1; // opening '"'
        let mut out = String::new();
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if b == b'"' {
                self.pos += 1;
                return Ok(out);
            }
            if b == b'\\' {
                self.pos += 1;
                let Some(&esc) = self.bytes.get(self.pos) else {
                    return Err("unterminated escape sequence in string".to_owned());
                };
                self.pos += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\u{0008}'),
                    b'f' => out.push('\u{000C}'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let code = self.parse_hex4()?;
                        if (0xD800..=0xDBFF).contains(&code) {
                            if self.bytes.get(self.pos..self.pos + 2) != Some(b"\\u") {
                                return Err("unpaired high surrogate in string".to_owned());
                            }
                            self.pos += 2;
                            let low = self.parse_hex4()?;
                            if !(0xDC00..=0xDFFF).contains(&low) {
                                return Err("invalid low surrogate in string".to_owned());
                            }
                            let combined = 0x10000
                                + (((u32::from(code) - 0xD800) << 10) | (u32::from(low) - 0xDC00));
                            let ch = char::from_u32(combined)
                                .ok_or_else(|| "invalid unicode scalar in string".to_owned())?;
                            out.push(ch);
                        } else {
                            let ch = char::from_u32(u32::from(code))
                                .ok_or_else(|| "invalid unicode escape in string".to_owned())?;
                            out.push(ch);
                        }
                    }
                    other => {
                        return Err(format!(
                            "invalid escape '\\{}' at offset {}",
                            other as char, self.pos
                        ));
                    }
                }
                continue;
            }
            if b < 0x20 {
                return Err(format!(
                    "unescaped control character in string at offset {}",
                    self.pos
                ));
            }
            // Advance over UTF-8 sequence starting at self.pos
            let rest = std::str::from_utf8(&self.bytes[self.pos..])
                .map_err(|_| "invalid UTF-8 in JSON string".to_owned())?;
            let ch = rest
                .chars()
                .next()
                .ok_or_else(|| "unexpected EOF in string".to_owned())?;
            out.push(ch);
            self.pos += ch.len_utf8();
        }
        Err("unterminated JSON string".to_owned())
    }

    fn parse_hex4(&mut self) -> Result<u16, String> {
        let Some(slice) = self.bytes.get(self.pos..self.pos + 4) else {
            return Err("incomplete \\uXXXX escape".to_owned());
        };
        let text = std::str::from_utf8(slice).map_err(|_| "invalid \\uXXXX escape".to_owned())?;
        let value = u16::from_str_radix(text, 16)
            .map_err(|_| format!("invalid hex digits in \\u{text}"))?;
        self.pos += 4;
        Ok(value)
    }

    fn expect_literal(&mut self, literal: &[u8]) -> Result<(), String> {
        if self.bytes.get(self.pos..self.pos + literal.len()) == Some(literal) {
            self.pos += literal.len();
            Ok(())
        } else {
            Err(format!("invalid literal at offset {}", self.pos))
        }
    }

    fn parse_number(&mut self) -> Result<JsonValue, String> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => self.pos += 1,
            Some(b'1'..=b'9') => {
                self.pos += 1;
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return Err(format!("invalid number at offset {start}")),
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(format!("invalid fraction in number at offset {}", self.pos));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(format!("invalid exponent in number at offset {}", self.pos));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        Ok(JsonValue::Number)
    }
}

/// Embeds the Windows application icon, DPI/ComCtl manifest, and file-version
/// metadata so Explorer displays the Forma icon and reports the Cargo.toml version.
#[cfg(windows)]
fn write_version_resource() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let version = env::var("CARGO_PKG_VERSION").expect("CARGO_PKG_VERSION is set by cargo");
    let mut segments = version.split('.');
    let major = segments.next().unwrap_or("0");
    let minor = segments.next().unwrap_or("0");
    let patch = segments.next().unwrap_or("0");

    let manifest_dir = PathBuf::from(
        env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR is set by cargo"),
    );
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR is set by cargo"));
    let icon_src = manifest_dir.join("assets").join("forma.ico");
    let icon_dst = out_dir.join("forma.ico");
    fs::copy(&icon_src, &icon_dst).expect("failed to copy assets/forma.ico into OUT_DIR");

    let manifest_path = out_dir.join("forma.manifest.xml");
    let manifest = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0" xmlns:asmv3="urn:schemas-microsoft-com:asm.v3">
    <asmv3:application>
        <asmv3:windowsSettings>
            <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true</dpiAware>
            <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
        </asmv3:windowsSettings>
    </asmv3:application>
    <dependency>
        <dependentAssembly>
            <assemblyIdentity type="win32"
                name="Microsoft.Windows.Common-Controls"
                version="6.0.0.0"
                processorArchitecture="*"
                publicKeyToken="6595b64144ccf1df" />
        </dependentAssembly>
    </dependency>
</assembly>
"#;
    fs::write(&manifest_path, manifest).expect("failed to write the Windows application manifest");

    let rc_path = out_dir.join("forma-version.rc");
    let rc = format!(
        r#"#include <winres.h>

1 ICON "forma.ico"

#define RT_MANIFEST 24
1 RT_MANIFEST "forma.manifest.xml"

VS_VERSION_INFO VERSIONINFO
FILEVERSION {major},{minor},{patch},0
PRODUCTVERSION {major},{minor},{patch},0
FILEFLAGSMASK 0x3fL
FILEFLAGS 0x0L
FILEOS 0x40004L
FILETYPE 0x1L
FILESUBTYPE 0x0L
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904b0"
        BEGIN
            VALUE "CompanyName", "Forma contributors"
            VALUE "FileDescription", "Forma media converter"
            VALUE "FileVersion", "{version}"
            VALUE "InternalName", "forma"
            VALUE "OriginalFilename", "Forma.exe"
            VALUE "ProductName", "Forma"
            VALUE "ProductVersion", "{version}"
            VALUE "LegalCopyright", "Copyright (c) 2026 Forma contributors"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x409, 1200
    END
END
"#
    );
    fs::write(&rc_path, rc).expect("failed to write the Windows version resource");
    embed_resource::compile(&rc_path, embed_resource::NONE)
        .manifest_optional()
        .expect("failed to compile the Windows version resource");
}

#[cfg(not(windows))]
fn write_version_resource() {}
