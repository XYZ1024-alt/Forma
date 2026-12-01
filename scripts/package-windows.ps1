param(
    [Parameter(Mandatory = $true)]
    [string]$FfmpegPath,

    [Parameter(Mandatory = $true)]
    [string]$FfmpegNoticePath
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$Target = "x86_64-pc-windows-msvc"
$PackageName = "Forma-windows-x86_64"
$RequiredEncoders = @(
    "mjpeg",
    "png",
    "libwebp",
    "bmp",
    "tiff",
    "gif",
    "libx264",
    "aac",
    "libvpx-vp9",
    "libopus",
    "mpeg4",
    "libmp3lame",
    "pcm_s16le",
    "flac",
    "libvorbis"
)

function Resolve-InputFile {
    param(
        [Parameter(Mandatory = $true)]
        [string]$Path,

        [Parameter(Mandatory = $true)]
        [string]$Description
    )

    if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) {
        throw "$Description does not exist: $Path"
    }

    return (Resolve-Path -LiteralPath $Path).Path
}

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

function Assert-Ffmpeg {
    param(
        [Parameter(Mandatory = $true)]
        [string]$Executable
    )

    $null = & $Executable -version 2>&1
    Assert-CommandSucceeded -ExitCode $LASTEXITCODE -Description "FFmpeg version check"

    $encoderOutput = & $Executable -hide_banner -encoders 2>&1
    Assert-CommandSucceeded -ExitCode $LASTEXITCODE -Description "FFmpeg encoder check"

    $availableEncoders = [System.Collections.Generic.HashSet[string]]::new(
        [System.StringComparer]::Ordinal
    )

    foreach ($line in $encoderOutput) {
        $text = $line.ToString()
        if ($text -match "^\s*[VAS][F.][S.][X.][B.][D.]\s+(?<Encoder>\S+)(?:\s|$)") {
            $null = $availableEncoders.Add($Matches.Encoder)
        }
    }

    $missingEncoders = @(
        foreach ($encoder in $RequiredEncoders) {
            if (-not $availableEncoders.Contains($encoder)) {
                $encoder
            }
        }
    )

    if ($missingEncoders.Count -gt 0) {
        throw "FFmpeg is missing required encoders: $($missingEncoders -join ', ')"
    }
}

$RepositoryRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$ResolvedFfmpegPath = Resolve-InputFile -Path $FfmpegPath -Description "FFmpeg executable"
$ResolvedFfmpegNoticePath = Resolve-InputFile `
    -Path $FfmpegNoticePath `
    -Description "FFmpeg license/notice"
$NotoLicensePath = Join-Path $RepositoryRoot "licenses\Noto-OFL.txt"

if (-not (Test-Path -LiteralPath $NotoLicensePath -PathType Leaf)) {
    throw "Bundled Noto license does not exist: $NotoLicensePath"
}

$installedTargets = @(& rustup target list --installed 2>&1)
Assert-CommandSucceeded -ExitCode $LASTEXITCODE -Description "Rust target query"
if ($installedTargets -cnotcontains $Target) {
    throw "Rust target '$Target' is not installed. Run 'rustup target add $Target'."
}

Assert-Ffmpeg -Executable $ResolvedFfmpegPath

Push-Location $RepositoryRoot
try {
    $env:FORMA_FFMPEG_PATH = $ResolvedFfmpegPath
    & cargo build --release --target $Target --bin forma
    Assert-CommandSucceeded -ExitCode $LASTEXITCODE -Description "Forma release build"
}
finally {
    Pop-Location
}

$BuiltExecutable = Join-Path $RepositoryRoot "target\$Target\release\forma.exe"
if (-not (Test-Path -LiteralPath $BuiltExecutable -PathType Leaf)) {
    throw "Release build did not produce the expected executable: $BuiltExecutable"
}

$EmbeddedFfmpegSize = (Get-Item -LiteralPath $ResolvedFfmpegPath).Length
$BuiltExecutableSize = (Get-Item -LiteralPath $BuiltExecutable).Length
if ($BuiltExecutableSize -le $EmbeddedFfmpegSize) {
    throw "Release build does not embed the FFmpeg binary (Forma.exe is $BuiltExecutableSize bytes, expected more than $EmbeddedFfmpegSize). Was FORMA_FFMPEG_PATH set for the build?"
}

$PackageDirectory = Join-Path $RepositoryRoot "dist\$PackageName"
$PackageLicenseDirectory = Join-Path $PackageDirectory "licenses"
if (Test-Path -LiteralPath $PackageDirectory) {
    Remove-Item -LiteralPath $PackageDirectory -Recurse -Force
}

$null = New-Item -ItemType Directory -Path $PackageLicenseDirectory -Force
Copy-Item -LiteralPath $BuiltExecutable -Destination (Join-Path $PackageDirectory "Forma.exe")
Copy-Item -LiteralPath $NotoLicensePath -Destination (Join-Path $PackageLicenseDirectory "Noto-OFL.txt")
Copy-Item `
    -LiteralPath $ResolvedFfmpegNoticePath `
    -Destination (Join-Path $PackageLicenseDirectory "FFmpeg-LICENSE.txt")

$ExpectedFiles = @(
    (Join-Path $PackageDirectory "Forma.exe"),
    (Join-Path $PackageLicenseDirectory "Noto-OFL.txt"),
    (Join-Path $PackageLicenseDirectory "FFmpeg-LICENSE.txt")
)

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

Write-Host "Created portable package: $PackageDirectory"
Write-Host "Created release archive:  $ZipPath"
Write-Host "SHA-256:                  $ZipHash"
