param(
    [string]$FfmpegLibDir = ""
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$Target = "x86_64-pc-windows-msvc"
$PackageName = "Forma-windows-x86_64"

function Assert-CommandSucceeded {
    param(
        [Parameter(Mandatory = $true)]
        [int]$ExitCode,

        [Parameter(Mandatory = $true)]
        [string]$Description
    )

    if ($ExitCode -ne 0) {
        throw "$Description failed with exit code $ExitCode."
    }
}

function Resolve-FfmpegBundle {
    param(
        [Parameter(Mandatory = $true)]
        [string]$BundlePath,

        [Parameter(Mandatory = $true)]
        [string]$ExpectedTarget
    )

    if (-not (Test-Path -LiteralPath $BundlePath -PathType Container)) {
        throw "FFmpeg static library bundle directory does not exist: $BundlePath. Run './scripts/fetch-ffmpeg-libs.ps1' or pass -FfmpegLibDir <path>."
    }

    $resolvedRoot = (Resolve-Path -LiteralPath $BundlePath).Path
    $includeDir = Join-Path $resolvedRoot "include"
    $libDir = Join-Path $resolvedRoot "lib"
    $licensesDir = Join-Path $resolvedRoot "licenses"
    $manifestPath = Join-Path $resolvedRoot "manifest.json"

    foreach ($dir in @($includeDir, $libDir, $licensesDir)) {
        if (-not (Test-Path -LiteralPath $dir -PathType Container)) {
            throw "FFmpeg static bundle is missing required directory: $dir"
        }
    }

    if (-not (Test-Path -LiteralPath $manifestPath -PathType Leaf)) {
        throw "FFmpeg static bundle is missing manifest.json: $manifestPath"
    }

    $manifest = Get-Content -LiteralPath $manifestPath -Raw | ConvertFrom-Json
    if ($null -eq $manifest) {
        throw "Failed to parse manifest.json: $manifestPath"
    }

    foreach ($prop in @("ffmpeg_version", "target", "crt", "link_libs", "system_libs")) {
        if (-not ($manifest.PSObject.Properties.Name -contains $prop)) {
            throw "manifest.json is missing required field '$prop': $manifestPath"
        }
    }

    if ($manifest.target -ne $ExpectedTarget) {
        throw "FFmpeg bundle target mismatch: expected '$ExpectedTarget', got '$($manifest.target)'"
    }

    if ($manifest.crt -ne "/MD") {
        throw "FFmpeg bundle CRT mismatch: expected '/MD', got '$($manifest.crt)'"
    }

    $requiredHeaders = @(
        "libavfilter\avfilter.h",
        "libavformat\avformat.h",
        "libavcodec\avcodec.h",
        "libswscale\swscale.h",
        "libswresample\swresample.h",
        "libavutil\avutil.h"
    )
    foreach ($relHeader in $requiredHeaders) {
        $headerPath = Join-Path $includeDir $relHeader
        if (-not (Test-Path -LiteralPath $headerPath -PathType Leaf)) {
            throw "FFmpeg bundle is missing required header: $headerPath"
        }
    }

    $linkLibs = @($manifest.link_libs)
    if ($linkLibs.Count -eq 0) {
        throw "manifest.json declares an empty link_libs array: $manifestPath"
    }

    foreach ($libName in $linkLibs) {
        $libPath = Join-Path $libDir "$libName.lib"
        if (-not (Test-Path -LiteralPath $libPath -PathType Leaf)) {
            throw "FFmpeg bundle is missing required static library: $libPath"
        }
        if ((Get-Item -LiteralPath $libPath).Length -eq 0) {
            throw "FFmpeg bundle contains an empty static library: $libPath"
        }
    }

    $licenseFiles = @(Get-ChildItem -LiteralPath $licensesDir -File)
    if ($licenseFiles.Count -eq 0) {
        throw "FFmpeg bundle licenses/ directory contains no files: $licensesDir"
    }

    return [PSCustomObject]@{
        Root         = $resolvedRoot
        LicensesDir  = $licensesDir
        LicenseFiles = $licenseFiles
        Manifest     = $manifest
    }
}

$RepositoryRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
if ([string]::IsNullOrWhiteSpace($FfmpegLibDir)) {
    $FfmpegLibDir = Join-Path $RepositoryRoot ".cache\ffmpeg-libs\$Target"
}

$Bundle = Resolve-FfmpegBundle -BundlePath $FfmpegLibDir -ExpectedTarget $Target

$installedTargets = @(& rustup target list --installed 2>&1)
Assert-CommandSucceeded -ExitCode $LASTEXITCODE -Description "Rust target query"
if ($installedTargets -cnotcontains $Target) {
    throw "Rust target '$Target' is not installed. Run 'rustup target add $Target'."
}

$PreviousFfmpegLibDir = $env:FORMA_FFMPEG_LIB_DIR
Push-Location $RepositoryRoot
try {
    $env:FORMA_FFMPEG_LIB_DIR = $Bundle.Root
    & cargo build --release --target $Target --bin forma
    Assert-CommandSucceeded -ExitCode $LASTEXITCODE -Description "Forma release build"
}
finally {
    if ($null -eq $PreviousFfmpegLibDir) {
        Remove-Item Env:FORMA_FFMPEG_LIB_DIR -ErrorAction SilentlyContinue
    }
    else {
        $env:FORMA_FFMPEG_LIB_DIR = $PreviousFfmpegLibDir
    }
    Pop-Location
}

$BuiltExecutable = Join-Path $RepositoryRoot "target\$Target\release\forma.exe"
if (-not (Test-Path -LiteralPath $BuiltExecutable -PathType Leaf)) {
    throw "Release build did not produce the expected executable: $BuiltExecutable"
}

$BuiltExecutableSize = (Get-Item -LiteralPath $BuiltExecutable).Length
if ($BuiltExecutableSize -eq 0) {
    throw "Release build produced an empty executable: $BuiltExecutable"
}

$PackageDirectory = Join-Path $RepositoryRoot "dist\$PackageName"
$PackageLicenseDirectory = Join-Path $PackageDirectory "licenses"
if (Test-Path -LiteralPath $PackageDirectory) {
    Remove-Item -LiteralPath $PackageDirectory -Recurse -Force
}

$null = New-Item -ItemType Directory -Path $PackageLicenseDirectory -Force
Copy-Item -LiteralPath $BuiltExecutable -Destination (Join-Path $PackageDirectory "Forma.exe")

$ExpectedFiles = [System.Collections.Generic.List[string]]::new()
$ExpectedFiles.Add((Join-Path $PackageDirectory "Forma.exe"))

$RepoLicensePath = Join-Path $RepositoryRoot "LICENSE"
if (Test-Path -LiteralPath $RepoLicensePath -PathType Leaf) {
    $FormaLicenseDst = Join-Path $PackageLicenseDirectory "Forma-LICENSE.txt"
    Copy-Item -LiteralPath $RepoLicensePath -Destination $FormaLicenseDst
    $ExpectedFiles.Add($FormaLicenseDst)
}

foreach ($licenseFile in $Bundle.LicenseFiles) {
    $dst = Join-Path $PackageLicenseDirectory $licenseFile.Name
    Copy-Item -LiteralPath $licenseFile.FullName -Destination $dst
    $ExpectedFiles.Add($dst)
}

foreach ($file in $ExpectedFiles) {
    if (-not (Test-Path -LiteralPath $file -PathType Leaf)) {
        throw "Portable package is missing a required file: $file"
    }

    if ((Get-Item -LiteralPath $file).Length -eq 0) {
        throw "Portable package contains an empty required file: $file"
    }
}

$CargoTomlPath = Join-Path $RepositoryRoot "Cargo.toml"
$VersionMatch = Select-String -LiteralPath $CargoTomlPath -Pattern '^version\s*=\s*"([^"]+)"' |
    Select-Object -First 1
if ($null -eq $VersionMatch) {
    throw "Could not parse a version from Cargo.toml: $CargoTomlPath"
}
$CargoVersion = $VersionMatch.Matches[0].Groups[1].Value

$ZipPath = Join-Path $RepositoryRoot "dist\$PackageName-v$CargoVersion.zip"
if (Test-Path -LiteralPath $ZipPath) {
    Remove-Item -LiteralPath $ZipPath -Force
}

# .NET APIs instead of Compress-Archive/Get-FileHash so the script works on
# any PowerShell with .NET 4.5+ (both cmdlets are missing on older hosts).
Add-Type -AssemblyName System.IO.Compression.FileSystem
[System.IO.Compression.ZipFile]::CreateFromDirectory($PackageDirectory, $ZipPath)

$ZipStream = [System.IO.File]::OpenRead($ZipPath)
try {
    $ZipHash = [System.BitConverter]::ToString(
        [System.Security.Cryptography.SHA256]::Create().ComputeHash($ZipStream)
    ).Replace('-', '').ToLowerInvariant()
}
finally {
    $ZipStream.Dispose()
}

$ZipFileName = [System.IO.Path]::GetFileName($ZipPath)
$ChecksumPath = "$ZipPath.sha256"
Set-Content -LiteralPath $ChecksumPath -Value "$ZipHash  $ZipFileName" -Encoding Ascii

$ExeSizeMiB = [Math]::Round($BuiltExecutableSize / 1MB, 2)
$ZipSize = (Get-Item -LiteralPath $ZipPath).Length
$ZipSizeMiB = [Math]::Round($ZipSize / 1MB, 2)

Write-Host "FFmpeg static bundle:     $($Bundle.Root) (FFmpeg $($Bundle.Manifest.ffmpeg_version))"
Write-Host "Statically-linked binary: $BuiltExecutable ($BuiltExecutableSize bytes / $ExeSizeMiB MiB)"
Write-Host "Packaged licenses:        $($Bundle.LicenseFiles.Count) FFmpeg/third-party files"
Write-Host "Created portable package: $PackageDirectory"
Write-Host "Created release archive:  $ZipPath ($ZipSize bytes / $ZipSizeMiB MiB)"
Write-Host "SHA-256:                  $ZipHash"
