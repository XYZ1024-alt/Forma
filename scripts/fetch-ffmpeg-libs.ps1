<#
.SYNOPSIS
    Fetches, verifies (SHA-256), and extracts Forma's prebuilt trimmed FFmpeg 7.1 LTS
    static library dev bundle (`include/`, `lib/`, `licenses/`, `manifest.json`).

.DESCRIPTION
    Supports either:
      1. Downloading a release bundle + `.sha256` from GitHub Releases (or `-ReleaseBaseUrl`), OR
      2. Using a local/CI-downloaded archive via `-ArchivePath`.

    SHA-256 verification is mandatory unless `-SkipChecksum` is explicitly specified.
    Extracts safely via a temporary staging directory with Zip Slip protection and
    validates headers, static libraries, licenses, and `manifest.json` before replacing
    the target directory.

.EXAMPLE
    ./scripts/fetch-ffmpeg-libs.ps1

.EXAMPLE
    ./scripts/fetch-ffmpeg-libs.ps1 -ArchivePath .\Forma-ffmpeg-libs-x86_64-pc-windows-msvc-7.1.5.zip

.EXAMPLE
    ./scripts/fetch-ffmpeg-libs.ps1 -Version 7.1.5 -Tag ffmpeg-libs-7.1.5 -Repository XYZ1024-alt/Forma
#>
[CmdletBinding()]
param(
    [string]$Version = "7.1.5",

    [string]$Target = "x86_64-pc-windows-msvc",

    [string]$Repository = "XYZ1024-alt/Forma",

    [string]$Tag = "",

    [string]$ReleaseBaseUrl = "",

    [string]$ArchivePath = "",

    [string]$Sha256 = "",

    [string]$Destination = "",

    [switch]$Force,

    [switch]$SkipChecksum
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem

function Get-FileSha256Hex {
    param(
        [Parameter(Mandatory = $true)]
        [string]$Path
    )

    $stream = [System.IO.File]::OpenRead($Path)
    try {
        $sha = [System.Security.Cryptography.SHA256]::Create()
        try {
            $hashBytes = $sha.ComputeHash($stream)
            return [System.BitConverter]::ToString($hashBytes).Replace("-", "").ToLowerInvariant()
        }
        finally {
            $sha.Dispose()
        }
    }
    finally {
        $stream.Dispose()
    }
}

function Parse-Sha256Text {
    param(
        [Parameter(Mandatory = $true)]
        [string]$Text,

        [string]$ExpectedFileName = ""
    )

    $lines = $Text -split "`r?`n"
    $fallbackHash = $null

    foreach ($rawLine in $lines) {
        $line = $rawLine.Trim()
        if ([string]::IsNullOrWhiteSpace($line) -or $line.StartsWith("#")) {
            continue
        }

        if ($line -match '^(?<Hash>[0-9a-fA-F]{64})(?:\s+\*?(?<File>.+))?$') {
            $hash = $Matches.Hash.ToLowerInvariant()
            $fileToken = if ($Matches.ContainsKey("File") -and $null -ne $Matches.File) {
                $Matches.File.Trim()
            } else {
                ""
            }

            if (-not [string]::IsNullOrEmpty($ExpectedFileName) -and -not [string]::IsNullOrEmpty($fileToken)) {
                $tokenLeaf = [System.IO.Path]::GetFileName($fileToken)
                if ($tokenLeaf -ieq $ExpectedFileName) {
                    return $hash
                }
            }

            if ($null -eq $fallbackHash) {
                $fallbackHash = $hash
            }
        }
    }

    if ($null -ne $fallbackHash) {
        return $fallbackHash
    }

    throw "Could not parse a valid 64-character SHA-256 hex digest from checksum input."
}

function Invoke-DownloadFile {
    param(
        [Parameter(Mandatory = $true)]
        [string]$Uri,

        [Parameter(Mandatory = $true)]
        [string]$OutFile
    )

    Write-Host "Downloading: $Uri"
    try {
        Invoke-WebRequest -Uri $Uri -OutFile $OutFile -UseBasicParsing -ErrorAction Stop
    }
    catch {
        throw "Failed to download '$Uri': $($_.Exception.Message)"
    }

    if (-not (Test-Path -LiteralPath $OutFile -PathType Leaf) -or (Get-Item -LiteralPath $OutFile).Length -eq 0) {
        throw "Downloaded file is missing or empty: $OutFile"
    }
}

function Expand-ZipSafely {
    param(
        [Parameter(Mandatory = $true)]
        [string]$ZipPath,

        [Parameter(Mandatory = $true)]
        [string]$DestinationPath
    )

    $null = New-Item -ItemType Directory -Path $DestinationPath -Force
    $destFull = [System.IO.Path]::GetFullPath($DestinationPath)
    if (-not $destFull.EndsWith([System.IO.Path]::DirectorySeparatorChar)) {
        $destFull += [System.IO.Path]::DirectorySeparatorChar
    }

    $archive = [System.IO.Compression.ZipFile]::OpenRead($ZipPath)
    try {
        foreach ($entry in $archive.Entries) {
            $normalizedRelative = $entry.FullName.Replace("/", [System.IO.Path]::DirectorySeparatorChar)
            if ([System.IO.Path]::IsPathRooted($normalizedRelative)) {
                throw "Refusing to extract rooted zip entry: '$($entry.FullName)'"
            }

            $targetPath = [System.IO.Path]::GetFullPath((Join-Path $destFull $normalizedRelative))
            $isDirectoryEntry = $entry.FullName.EndsWith("/") -or $entry.FullName.EndsWith("\")

            if ($isDirectoryEntry) {
                $dirWithSep = if ($targetPath.EndsWith([System.IO.Path]::DirectorySeparatorChar)) {
                    $targetPath
                } else {
                    $targetPath + [System.IO.Path]::DirectorySeparatorChar
                }
                if (-not $dirWithSep.StartsWith($destFull, [System.StringComparison]::OrdinalIgnoreCase)) {
                    throw "Refusing to extract zip entry outside destination (Zip Slip): '$($entry.FullName)'"
                }
                $null = New-Item -ItemType Directory -Path $targetPath -Force
                continue
            }

            if (-not $targetPath.StartsWith($destFull, [System.StringComparison]::OrdinalIgnoreCase)) {
                throw "Refusing to extract zip entry outside destination (Zip Slip): '$($entry.FullName)'"
            }

            $parentDir = [System.IO.Path]::GetDirectoryName($targetPath)
            if (-not [string]::IsNullOrEmpty($parentDir)) {
                $null = New-Item -ItemType Directory -Path $parentDir -Force
            }

            [System.IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $targetPath, $true)
        }
    }
    finally {
        $archive.Dispose()
    }
}

function Resolve-ExtractedBundleRoot {
    param(
        [Parameter(Mandatory = $true)]
        [string]$StagingPath
    )

    if (Test-Path -LiteralPath (Join-Path $StagingPath "manifest.json") -PathType Leaf) {
        return $StagingPath
    }

    # Handle archives wrapped in a single top-level directory cleanly.
    $topEntries = @(Get-ChildItem -LiteralPath $StagingPath)
    if ($topEntries.Count -eq 1 -and $topEntries[0].PSIsContainer) {
        $nestedRoot = $topEntries[0].FullName
        if (Test-Path -LiteralPath (Join-Path $nestedRoot "manifest.json") -PathType Leaf) {
            return $nestedRoot
        }
    }

    throw "Extracted bundle is missing manifest.json at root: $StagingPath"
}

function Assert-ValidBundle {
    param(
        [Parameter(Mandatory = $true)]
        [string]$BundleRoot,

        [Parameter(Mandatory = $true)]
        [string]$ExpectedTarget
    )

    $includeDir = Join-Path $BundleRoot "include"
    $libDir = Join-Path $BundleRoot "lib"
    $licensesDir = Join-Path $BundleRoot "licenses"
    $manifestPath = Join-Path $BundleRoot "manifest.json"

    foreach ($dir in @($includeDir, $libDir, $licensesDir)) {
        if (-not (Test-Path -LiteralPath $dir -PathType Container)) {
            throw "Bundle is missing required directory: $dir"
        }
    }

    if (-not (Test-Path -LiteralPath $manifestPath -PathType Leaf)) {
        throw "Bundle is missing required manifest: $manifestPath"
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

    if (-not [string]::IsNullOrEmpty($ExpectedTarget) -and $manifest.target -ne $ExpectedTarget) {
        throw "Bundle target mismatch: expected '$ExpectedTarget', manifest declares '$($manifest.target)'"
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
            throw "Bundle is missing required FFmpeg header: $headerPath"
        }
    }

    $isWindowsMsvc = ($manifest.target -like "*-windows-msvc")
    $linkLibs = @($manifest.link_libs)
    if ($linkLibs.Count -eq 0) {
        throw "manifest.json declares an empty link_libs array."
    }

    $totalLibBytes = [int64]0
    foreach ($libName in $linkLibs) {
        $fileName = if ($isWindowsMsvc) { "$libName.lib" } else { "lib$libName.a" }
        $libPath = Join-Path $libDir $fileName
        if (-not (Test-Path -LiteralPath $libPath -PathType Leaf)) {
            throw "Bundle is missing static library declared in manifest.json: $libPath"
        }
        $size = (Get-Item -LiteralPath $libPath).Length
        if ($size -le 0) {
            throw "Bundle contains an empty static library: $libPath"
        }
        $totalLibBytes += $size
    }

    $licenseFiles = @(Get-ChildItem -LiteralPath $licensesDir -File)
    if ($licenseFiles.Count -eq 0) {
        throw "Bundle licenses/ directory contains no license files: $licensesDir"
    }

    return [PSCustomObject]@{
        Manifest      = $manifest
        LibCount      = $linkLibs.Count
        TotalLibBytes = $totalLibBytes
        LicenseCount  = $licenseFiles.Count
    }
}

# -----------------------------------------------------------------------------
# Main execution
# -----------------------------------------------------------------------------
$RepositoryRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
if ([string]::IsNullOrWhiteSpace($Destination)) {
    $Destination = Join-Path $RepositoryRoot (Join-Path ".cache" (Join-Path "ffmpeg-libs" $Target))
}
$DestinationFull = [System.IO.Path]::GetFullPath($Destination)
$DestinationParent = [System.IO.Path]::GetDirectoryName($DestinationFull)
if (-not [string]::IsNullOrEmpty($DestinationParent)) {
    $null = New-Item -ItemType Directory -Path $DestinationParent -Force
}

$ArchiveName = "Forma-ffmpeg-libs-$Target-$Version.zip"
$EffectiveTag = if ([string]::IsNullOrWhiteSpace($Tag)) { "ffmpeg-libs-$Version" } else { $Tag }
$BaseUrl = if (-not [string]::IsNullOrWhiteSpace($ReleaseBaseUrl)) {
    $ReleaseBaseUrl.TrimEnd("/")
} else {
    "https://github.com/$Repository/releases/download/$EffectiveTag"
}

$WorkTempDir = Join-Path ([System.IO.Path]::GetTempPath()) ("forma-ffmpeg-fetch-$PID-" + [System.Guid]::NewGuid().ToString("N"))
$null = New-Item -ItemType Directory -Path $WorkTempDir -Force

try {
    # 1. Resolve archive source (local -ArchivePath or remote download)
    $resolvedArchivePath = ""
    $effectiveArchiveName = $ArchiveName

    if (-not [string]::IsNullOrWhiteSpace($ArchivePath)) {
        if (-not (Test-Path -LiteralPath $ArchivePath -PathType Leaf)) {
            throw "Specified archive does not exist: $ArchivePath"
        }
        $resolvedArchivePath = (Resolve-Path -LiteralPath $ArchivePath).Path
        $effectiveArchiveName = [System.IO.Path]::GetFileName($resolvedArchivePath)
        Write-Host "Using local archive: $resolvedArchivePath"
    }
    else {
        $resolvedArchivePath = Join-Path $WorkTempDir $ArchiveName
        $downloadUrl = "$BaseUrl/$ArchiveName"
        Invoke-DownloadFile -Uri $downloadUrl -OutFile $resolvedArchivePath
    }

    # 2. Verify SHA-256 (mandatory unless -SkipChecksum is explicitly passed)
    $actualHash = Get-FileSha256Hex -Path $resolvedArchivePath
    if ($SkipChecksum) {
        Write-Warning "Skipping SHA-256 checksum verification (-SkipChecksum was specified). Computed SHA-256: $actualHash"
    }
    else {
        $expectedHash = ""
        if (-not [string]::IsNullOrWhiteSpace($Sha256)) {
            $expectedHash = Parse-Sha256Text -Text $Sha256 -ExpectedFileName $effectiveArchiveName
        }
        elseif (-not [string]::IsNullOrWhiteSpace($ArchivePath)) {
            $sidecarChecksumPath = "$resolvedArchivePath.sha256"
            if (-not (Test-Path -LiteralPath $sidecarChecksumPath -PathType Leaf)) {
                throw "Checksum file not found at '$sidecarChecksumPath'. Provide -Sha256 <hex>, place a sidecar .sha256 file next to the archive, or explicitly pass -SkipChecksum."
            }
            $checksumText = Get-Content -LiteralPath $sidecarChecksumPath -Raw
            $expectedHash = Parse-Sha256Text -Text $checksumText -ExpectedFileName $effectiveArchiveName
        }
        else {
            $downloadedChecksumPath = Join-Path $WorkTempDir "$ArchiveName.sha256"
            $checksumUrl = "$BaseUrl/$ArchiveName.sha256"
            Invoke-DownloadFile -Uri $checksumUrl -OutFile $downloadedChecksumPath
            $checksumText = Get-Content -LiteralPath $downloadedChecksumPath -Raw
            $expectedHash = Parse-Sha256Text -Text $checksumText -ExpectedFileName $effectiveArchiveName
        }

        if ($actualHash -ne $expectedHash) {
            throw "SHA-256 mismatch for '$effectiveArchiveName': expected $expectedHash, got $actualHash"
        }
        Write-Host "SHA-256 verified: $actualHash"
    }

    # 3. Skip re-extraction if destination already holds this exact verified archive (unless -Force)
    $markerPath = Join-Path $DestinationFull ".archive.sha256"
    if (-not $Force -and (Test-Path -LiteralPath $DestinationFull -PathType Container) -and (Test-Path -LiteralPath $markerPath -PathType Leaf)) {
        $installedHash = (Get-Content -LiteralPath $markerPath -Raw).Trim().ToLowerInvariant()
        if ($installedHash -eq $actualHash) {
            $existingInfo = Assert-ValidBundle -BundleRoot $DestinationFull -ExpectedTarget $Target
            Write-Host "Existing bundle at '$DestinationFull' already matches SHA-256 $actualHash (use -Force to re-extract)."
            $validated = $existingInfo
            $skipExtract = $true
        }
        else {
            $skipExtract = $false
        }
    }
    else {
        $skipExtract = $false
    }

    if (-not $skipExtract) {
        # 4. Extract safely into a sibling staging directory and validate before swapping in
        $stagingDir = Join-Path $DestinationParent (".forma-ffmpeg-stage-$PID-" + [System.Guid]::NewGuid().ToString("N"))
        try {
            Write-Host "Extracting archive into staging directory..."
            Expand-ZipSafely -ZipPath $resolvedArchivePath -DestinationPath $stagingDir

            $bundleRoot = Resolve-ExtractedBundleRoot -StagingPath $stagingDir
            $validated = Assert-ValidBundle -BundleRoot $bundleRoot -ExpectedTarget $Target

            Set-Content -LiteralPath (Join-Path $bundleRoot ".archive.sha256") -Value $actualHash -Encoding Ascii

            if (Test-Path -LiteralPath $DestinationFull) {
                Remove-Item -LiteralPath $DestinationFull -Recurse -Force
            }

            if ($bundleRoot -eq $stagingDir) {
                Move-Item -LiteralPath $stagingDir -Destination $DestinationFull
            }
            else {
                Move-Item -LiteralPath $bundleRoot -Destination $DestinationFull
                if (Test-Path -LiteralPath $stagingDir) {
                    Remove-Item -LiteralPath $stagingDir -Recurse -Force
                }
            }
        }
        catch {
            if (Test-Path -LiteralPath $stagingDir) {
                Remove-Item -LiteralPath $stagingDir -Recurse -Force -ErrorAction SilentlyContinue
            }
            throw
        }
    }

    $totalMiB = [Math]::Round($validated.TotalLibBytes / 1MB, 2)
    Write-Host ""
    Write-Host "FFmpeg static dev bundle ready:"
    Write-Host "  Directory:    $DestinationFull"
    Write-Host "  FFmpeg:       $($validated.Manifest.ffmpeg_version)"
    Write-Host "  Target:       $($validated.Manifest.target)"
    Write-Host "  CRT:          $($validated.Manifest.crt)"
    Write-Host "  Libraries:    $($validated.LibCount) archives ($totalMiB MiB total)"
    Write-Host "  Licenses:     $($validated.LicenseCount) files"
    Write-Host ""
    Write-Host "Set FORMA_FFMPEG_LIB_DIR before building Forma:"
    Write-Host "  PowerShell:   `$env:FORMA_FFMPEG_LIB_DIR = '$DestinationFull'"
    Write-Host "  cmd.exe:      set `"FORMA_FFMPEG_LIB_DIR=$DestinationFull`""
    Write-Host "  bash:         export FORMA_FFMPEG_LIB_DIR='$($DestinationFull.Replace('\', '/'))'"
}
finally {
    if (Test-Path -LiteralPath $WorkTempDir) {
        Remove-Item -LiteralPath $WorkTempDir -Recurse -Force -ErrorAction SilentlyContinue
    }
}
