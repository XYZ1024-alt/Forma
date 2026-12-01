//! Embeds the FFmpeg executable into Forma.exe when the build is configured
//! with `FORMA_FFMPEG_PATH` (the packaging script does this). Development
//! builds without the variable embed nothing and fall back to the classic
//! sidecar / PATH lookup at runtime.

use std::{env, fs, path::PathBuf, process::exit};

fn main() {
    println!("cargo:rerun-if-env-changed=FORMA_FFMPEG_PATH");
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rerun-if-changed=assets/forma.ico");

    let Some(configured) = env::var_os("FORMA_FFMPEG_PATH") else {
        emit_empty();
        write_version_resource();
        return;
    };

    let mut source = PathBuf::from(configured);
    if !source.is_file() {
        eprintln!(
            "FORMA_FFMPEG_PATH is set but the file does not exist: {}",
            source.display()
        );
        exit(1);
    }
    // `include_bytes!` resolves relative paths against the *source file's*
    // directory, so the emitted path must always be absolute.
    if source.is_relative() {
        source = env::current_dir()
            .expect("failed to get the current directory")
            .join(source);
    }

    let bytes = fs::read(&source).expect("failed to read the configured FFmpeg binary");
    println!("cargo:rerun-if-changed={}", source.display());

    let digest = sha256_hex(&bytes);
    emit_path(source);
    println!("cargo:rustc-env=FORMA_FFMPEG_SHA256={digest}");

    write_version_resource();
}

/// Embeds the Windows application icon, DPI/ComCtl manifest, and file-version
/// metadata so Explorer displays the Forma icon and reports the Cargo.toml version.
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

/// Configures the build so `include_bytes!` resolves to an existing empty
/// file: development builds compile without a bundled FFmpeg.
fn emit_empty() {
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR is set by cargo"));
    let stub = out_dir.join("forma-ffmpeg-empty.bin");
    fs::write(&stub, []).expect("failed to write the empty FFmpeg stub");
    emit_path(stub);
    println!("cargo:rustc-env=FORMA_FFMPEG_SHA256=");
}

fn emit_path(path: PathBuf) {
    // Forward slashes so the path survives string-literal unescaping in
    // `include_bytes!(env!("FORMA_FFMPEG_BYTES"))` on Windows.
    let normalized = path.to_string_lossy().replace('\\', "/");
    println!("cargo:rustc-env=FORMA_FFMPEG_BYTES={normalized}");
}

fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];

    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let bit_length = (data.len() as u64).wrapping_mul(8);
    let mut padded = data.to_vec();
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_length.to_be_bytes());

    for chunk in padded.chunks_exact(64) {
        let mut w = [0u32; 64];
        for (i, word) in chunk.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..64 {
            let sigma0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let sigma1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(sigma0)
                .wrapping_add(w[i - 7])
                .wrapping_add(sigma1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;

        for i in 0..64 {
            let big_sigma1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let temp1 = hh
                .wrapping_add(big_sigma1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let big_sigma0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = big_sigma0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        h = [
            h[0].wrapping_add(a),
            h[1].wrapping_add(b),
            h[2].wrapping_add(c),
            h[3].wrapping_add(d),
            h[4].wrapping_add(e),
            h[5].wrapping_add(f),
            h[6].wrapping_add(g),
            h[7].wrapping_add(hh),
        ];
    }

    let mut hex = String::with_capacity(64);
    for word in h {
        hex.push_str(&format!("{word:08x}"));
    }
    hex
}
