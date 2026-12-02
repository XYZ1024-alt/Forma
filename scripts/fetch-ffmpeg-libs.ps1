<#
.SYNOPSIS
    Fetches, verifies (SHA-256), and extracts Forma's prebuilt trimmed FFmpeg 7.1 LTS
    static library dev bundle (`include/`, `lib/`, `licenses/`, `manifest.json`).

.DESCRIPTION
    Supports:
      1. Pulling OCI artifacts directly from GitHub Packages (GHCR, default):
         `ghcr.io/<owner>/<repo>-ffmpeg-libs:<version>-<target>` (pure HTTPS, no Docker/ORAS required)
      2. Downloading from GitHub Releases (`-Source release`) or `-ReleaseBaseUrl`
      3. Using a local/CI-downloaded archive via `-ArchivePath`

    SHA-256 verification is mandatory unless `-SkipChecksum` is explicitly specified.
    Extracts safely via a temporary staging directory with Zip Slip protection and
    validates headers, static libraries, licenses, and `manifest.json` before replacing
    the target directory.

.EXAMPLE
    ./scripts/fetch-ffmpeg-libs.ps1

.EXAMPLE
    ./scripts/fetch-ffmpeg-libs.ps1 -ArchivePath .\Forma-ffmpeg-libs-x86_64-pc-windows-msvc-7.1.5.zip

.EXAMPLE
    ./scripts/fetch-ffmpeg-libs.ps1 -Source release -Version 7.1.5 -Tag ffmpeg-libs-7.1.5
#>
[CmdletBinding()]
param(
    [string]$Version = "7.1.5",

    [string]$Target = "x86_64-pc-windows-msvc",

    [string]$Repository = "XYZ1024-alt/Forma",

    [ValidateSet("ghcr", "release")]
    [string]$Source = "ghcr",

    [string]$OciRegistry = "ghcr.io",

    [string]$OciRepo = "",

    [string]$OciTag = "",

    [string]$Tag = "",

    [string]$ReleaseBaseUrl = "",

    [string]$ArchivePath = "",

    [string]$Sha256 = "",

    [string]$Destination = "",

    [string]$GitHubToken = "",

    [switch]$Force,

    [switch]$SkipChecksum
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem
Add-Type -AssemblyName System.Net.Http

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
        [string]$OutFile,

        [hashtable]$Headers = @{},

        [int]$MaxAttempts = 3
    )

    $lastError = $null
    for ($attempt = 1; $attempt -le $MaxAttempts; $attempt++) {
        Write-Host "Downloading: $Uri (attempt $attempt/$MaxAttempts)"
        try {
            if ($Headers.Count -gt 0) {
                Invoke-WebRequest -Uri $Uri -Headers $Headers -OutFile $OutFile -UseBasicParsing -ErrorAction Stop
            }
            else {
                Invoke-WebRequest -Uri $Uri -OutFile $OutFile -UseBasicParsing -ErrorAction Stop
            }

            if ((Test-Path -LiteralPath $OutFile -PathType Leaf) -and (Get-Item -LiteralPath $OutFile).Length -gt 0) {
                return
            }
            $lastError = "Downloaded file is missing or empty: $OutFile"
        }
        catch {
            $lastError = $_.Exception.Message
        }

        if (Test-Path -LiteralPath $OutFile -PathType Leaf) {
            Remove-Item -LiteralPath $OutFile -Force -ErrorAction SilentlyContinue
        }
        if ($attempt -lt $MaxAttempts) {
            Start-Sleep -Seconds (2 * $attempt)
        }
    }

    throw "Failed to download '$Uri': $lastError"
}

function Invoke-DownloadWithAuthRedirect {
    param(
        [Parameter(Mandatory = $true)]
        [string]$Uri,

        [Parameter(Mandatory = $true)]
        [string]$OutFile,

        [Parameter(Mandatory = $true)]
        [hashtable]$Headers,

        [int]$MaxAttempts = 3
    )

    $lastError = $null
    for ($attempt = 1; $attempt -le $MaxAttempts; $attempt++) {
        Write-Host "Downloading authenticated blob: $Uri (attempt $attempt/$MaxAttempts)"
        $handler = New-Object System.Net.Http.HttpClientHandler
        $handler.AllowAutoRedirect = $false
        $client = New-Object System.Net.Http.HttpClient($handler)
        try {
            $client.Timeout = [TimeSpan]::FromMinutes(5)
            $req = New-Object System.Net.Http.HttpRequestMessage([System.Net.Http.HttpMethod]::Get, $Uri)
            foreach ($key in $Headers.Keys) {
                $req.Headers.TryAddWithoutValidation($key, [string]$Headers[$key]) | Out-Null
            }

            $resp = $client.SendAsync($req, [System.Net.Http.HttpCompletionOption]::ResponseHeadersRead).GetAwaiter().GetResult()
            try {
                $statusCode = [int]$resp.StatusCode
                if ($statusCode -in 301, 302, 303, 307, 308) {
                    $redirectUri = $resp.Headers.Location
                    if ($null -eq $redirectUri) {
                        throw "Server returned HTTP $statusCode without Location header."
                    }
                    $resolvedRedirect = if ($redirectUri.IsAbsoluteUri) {
                        $redirectUri.AbsoluteUri
                    } else {
                        ([Uri]::new([Uri]$Uri, $redirectUri)).AbsoluteUri
                    }
                    # Follow signed blob redirect WITHOUT forwarding the registry/GitHub Authorization header.
                    Invoke-DownloadFile -Uri $resolvedRedirect -OutFile $OutFile -MaxAttempts 1
                    return
                }
                elseif ($resp.IsSuccessStatusCode) {
                    $inStream = $resp.Content.ReadAsStreamAsync().GetAwaiter().GetResult()
                    try {
                        $outStream = [System.IO.File]::Create($OutFile)
                        try {
                            $inStream.CopyTo($outStream)
                        }
                        finally {
                            $outStream.Dispose()
                        }
                    }
                    finally {
                        $inStream.Dispose()
                    }
                    if ((Test-Path -LiteralPath $OutFile -PathType Leaf) -and (Get-Item -LiteralPath $OutFile).Length -gt 0) {
                        return
                    }
                    $lastError = "Downloaded file is missing or empty: $OutFile"
                }
                else {
                    $lastError = "Server returned HTTP $statusCode ($($resp.ReasonPhrase))"
                }
            }
            finally {
                $resp.Dispose()
            }
        }
        catch {
            $lastError = $_.Exception.Message
        }
        finally {
            $client.Dispose()
            $handler.Dispose()
        }

        if (Test-Path -LiteralPath $OutFile -PathType Leaf) {
            Remove-Item -LiteralPath $OutFile -Force -ErrorAction SilentlyContinue
        }
        if ($attempt -lt $MaxAttempts) {
            Start-Sleep -Seconds (2 * $attempt)
        }
    }

    throw "Failed to download '$Uri': $lastError"
}

function Get-OciBearerToken {
    param(
        [Parameter(Mandatory = $true)]
        [string]$Registry,

        [Parameter(Mandatory = $true)]
        [string]$OciRepoName,

        [string]$GitHubToken = ""
    )

    $tokenUri = "https://$Registry/token?service=$Registry&scope=repository:${OciRepoName}:pull"

    if (-not [string]::IsNullOrWhiteSpace($GitHubToken)) {
        try {
            $basic = [Convert]::ToBase64String([System.Text.Encoding]::ASCII.GetBytes("token:$GitHubToken"))
            $headers = @{
                "Authorization" = "Basic $basic"
                "User-Agent"    = "Forma-fetch-ffmpeg-libs"
            }
            $resp = Invoke-RestMethod -Uri $tokenUri -Headers $headers -UseBasicParsing -ErrorAction Stop
            if ($null -ne $resp -and -not [string]::IsNullOrWhiteSpace($resp.token)) {
                return [string]$resp.token
            }
        }
        catch {
            Write-Host "Authenticated GHCR token exchange failed ($($_.Exception.Message)); retrying anonymous pull..."
        }
    }

    try {
        $resp = Invoke-RestMethod -Uri $tokenUri -Headers @{ "User-Agent" = "Forma-fetch-ffmpeg-libs" } -UseBasicParsing -ErrorAction Stop
        if ($null -ne $resp -and -not [string]::IsNullOrWhiteSpace($resp.token)) {
            return [string]$resp.token
        }
    }
    catch {
        throw "Failed to obtain GHCR pull token for '${Registry}/${OciRepoName}': $($_.Exception.Message). Ensure the package exists and is Public (or provide GITHUB_TOKEN/GH_TOKEN with read:packages)."
    }

    throw "GHCR token endpoint returned an empty token for '${Registry}/${OciRepoName}'."
}

function Invoke-DownloadFromGhcr {
    param(
        [Parameter(Mandatory = $true)]
        [string]$Registry,

        [Parameter(Mandatory = $true)]
        [string]$OciRepoName,

        [Parameter(Mandatory = $true)]
        [string]$OciTagName,

        [Parameter(Mandatory = $true)]
        [string]$ArchiveName,

        [Parameter(Mandatory = $true)]
        [string]$OutArchiveFile,

        [Parameter(Mandatory = $true)]
        [string]$OutChecksumFile,

        [string]$GitHubToken = ""
    )

    Write-Host "Fetching OCI manifest: ${Registry}/${OciRepoName}:${OciTagName}"
    $bearer = Get-OciBearerToken -Registry $Registry -OciRepoName $OciRepoName -GitHubToken $GitHubToken

    $manifestUri = "https://$Registry/v2/$OciRepoName/manifests/$OciTagName"
    $manifestHeaders = @{
        "Authorization" = "Bearer $bearer"
        "Accept"        = "application/vnd.oci.image.manifest.v1+json, application/vnd.docker.distribution.manifest.v2+json"
        "User-Agent"    = "Forma-fetch-ffmpeg-libs"
    }
    $manifest = Invoke-RestMethod -Uri $manifestUri -Headers $manifestHeaders -UseBasicParsing -ErrorAction Stop
    $layers = @($manifest.layers)
    if ($layers.Count -eq 0) {
        throw "OCI manifest '${Registry}/${OciRepoName}:${OciTagName}' contains no layers."
    }

    $archiveLayer = $null
    $checksumLayer = $null
    foreach ($layer in $layers) {
        $title = ""
        if ($null -ne $layer.annotations -and ($layer.annotations.PSObject.Properties.Name -contains "org.opencontainers.image.title")) {
            $title = [string]$layer.annotations.'org.opencontainers.image.title'
        }
        if ($title -ieq $ArchiveName) {
            $archiveLayer = $layer
        }
        elseif ($title -ieq "$ArchiveName.sha256") {
            $checksumLayer = $layer
        }
        elseif ($null -eq $archiveLayer -and -not $title.EndsWith(".sha256", [System.StringComparison]::OrdinalIgnoreCase)) {
            $archiveLayer = $layer
        }
    }

    if ($null -eq $archiveLayer -or [string]::IsNullOrWhiteSpace($archiveLayer.digest)) {
        throw "OCI manifest '${Registry}/${OciRepoName}:${OciTagName}' does not contain archive layer '$ArchiveName'."
    }

    $archiveDigest = [string]$archiveLayer.digest
    $blobHeaders = @{
        "Authorization" = "Bearer $bearer"
        "User-Agent"    = "Forma-fetch-ffmpeg-libs"
    }

    $archiveBlobUri = "https://$Registry/v2/$OciRepoName/blobs/$archiveDigest"
    Invoke-DownloadWithAuthRedirect -Uri $archiveBlobUri -OutFile $OutArchiveFile -Headers $blobHeaders

    $sidecarHash = ""
    if ($null -ne $checksumLayer -and -not [string]::IsNullOrWhiteSpace($checksumLayer.digest)) {
        $shaBlobUri = "https://$Registry/v2/$OciRepoName/blobs/$($checksumLayer.digest)"
        Invoke-DownloadWithAuthRedirect -Uri $shaBlobUri -OutFile $OutChecksumFile -Headers $blobHeaders
        $sidecarHash = Parse-Sha256Text -Text (Get-Content -LiteralPath $OutChecksumFile -Raw) -ExpectedFileName $ArchiveName
    }

    $manifestHash = ""
    if ($archiveDigest -match '^sha256:([0-9a-fA-F]{64})$') {
        $manifestHash = $Matches[1].ToLowerInvariant()
    }

    if (-not [string]::IsNullOrEmpty($manifestHash) -and -not [string]::IsNullOrEmpty($sidecarHash) -and $manifestHash -ne $sidecarHash) {
        throw "OCI manifest digest ($manifestHash) disagrees with bundled .sha256 sidecar ($sidecarHash)."
    }

    if (-not [string]::IsNullOrEmpty($sidecarHash)) {
        return $sidecarHash
    }
    return $manifestHash
}

function Invoke-DownloadReleaseAsset {
    param(
        [Parameter(Mandatory = $true)]
        [string]$AssetName,

        [Parameter(Mandatory = $true)]
        [string]$OutFile,

        [Parameter(Mandatory = $true)]
        [string]$Repository,

        [Parameter(Mandatory = $true)]
        [string]$Tag,

        [string]$ReleaseBaseUrl = "",

        [string]$Token = "",

        [hashtable]$ReleaseCache = @{}
    )

    if (-not [string]::IsNullOrWhiteSpace($ReleaseBaseUrl)) {
        Invoke-DownloadFile -Uri "$($ReleaseBaseUrl.TrimEnd('/'))/$AssetName" -OutFile $OutFile
        return
    }

    if (-not [string]::IsNullOrWhiteSpace($Token)) {
        if (-not $ReleaseCache.ContainsKey("release")) {
            $metaUri = "https://api.github.com/repos/$Repository/releases/tags/$Tag"
            $metaHeaders = @{
                "Authorization"        = "Bearer $Token"
                "Accept"               = "application/vnd.github+json"
                "User-Agent"           = "Forma-fetch-ffmpeg-libs"
                "X-GitHub-Api-Version" = "2022-11-28"
            }
            Write-Host "Querying GitHub Release metadata: $metaUri"
            $ReleaseCache["release"] = Invoke-RestMethod -Uri $metaUri -Headers $metaHeaders -UseBasicParsing -ErrorAction Stop
        }

        $asset = @($ReleaseCache["release"].assets) | Where-Object { $_.name -eq $AssetName } | Select-Object -First 1
        if ($null -eq $asset) {
            throw "Release '$Tag' in '$Repository' does not contain asset '$AssetName'."
        }

        $apiHeaders = @{
            "Authorization"        = "Bearer $Token"
            "Accept"               = "application/octet-stream"
            "User-Agent"           = "Forma-fetch-ffmpeg-libs"
            "X-GitHub-Api-Version" = "2022-11-28"
        }
        Invoke-DownloadWithAuthRedirect -Uri $asset.url -OutFile $OutFile -Headers $apiHeaders
        return
    }

    $publicUri = "https://github.com/$Repository/releases/download/$Tag/$AssetName"
    try {
        Invoke-DownloadFile -Uri $publicUri -OutFile $OutFile -MaxAttempts 2
        return
    }
    catch {
        $publicErr = $_.Exception.Message
        $ghCmd = Get-Command gh -ErrorAction SilentlyContinue
        if ($null -eq $ghCmd) {
            throw "$publicErr (If '$Repository' is private, pass -GitHubToken, set GH_TOKEN/GITHUB_TOKEN, or authenticate with the GitHub CLI 'gh'.)"
        }

        Write-Host "Direct download failed ($publicErr); falling back to authenticated 'gh release download'..."
        $outDir = [System.IO.Path]::GetDirectoryName($OutFile)
        & $ghCmd.Source release download $Tag --repo $Repository --pattern $AssetName --dir $outDir --clobber
        if ($LASTEXITCODE -ne 0 -or -not (Test-Path -LiteralPath $OutFile -PathType Leaf) -or (Get-Item -LiteralPath $OutFile).Length -eq 0) {
            throw "Both direct download ($publicErr) and 'gh release download' failed for asset '$AssetName' from '$Repository' tag '$Tag'."
        }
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
            $normalizedRelative = $entry.FullName.Replace("/", [System.IO.Path]::DirectorySeparatorChar).Replace("\", [System.IO.Path]::DirectorySeparatorChar)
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
        "libavfilter/avfilter.h",
        "libavformat/avformat.h",
        "libavcodec/avcodec.h",
        "libswscale/swscale.h",
        "libswresample/swresample.h",
        "libavutil/avutil.h"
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
$EffectiveOciRepo = if ([string]::IsNullOrWhiteSpace($OciRepo)) {
    "$($Repository.ToLowerInvariant())-ffmpeg-libs"
} else {
    $OciRepo.ToLowerInvariant()
}
$EffectiveOciTag = if ([string]::IsNullOrWhiteSpace($OciTag)) {
    "$Version-$Target"
} else {
    $OciTag
}
$EffectiveToken = if (-not [string]::IsNullOrWhiteSpace($GitHubToken)) {
    $GitHubToken
} elseif (-not [string]::IsNullOrWhiteSpace($env:GH_TOKEN)) {
    $env:GH_TOKEN
} elseif (-not [string]::IsNullOrWhiteSpace($env:GITHUB_TOKEN)) {
    $env:GITHUB_TOKEN
} else {
    ""
}
$ReleaseCache = @{}

$WorkTempDir = Join-Path ([System.IO.Path]::GetTempPath()) ("forma-ffmpeg-fetch-$PID-" + [System.Guid]::NewGuid().ToString("N"))
$null = New-Item -ItemType Directory -Path $WorkTempDir -Force

try {
    # 1. Resolve archive source (local -ArchivePath, -ReleaseBaseUrl, GHCR OCI, or GitHub Release)
    $resolvedArchivePath = ""
    $effectiveArchiveName = $ArchiveName
    $discoveredExpectedHash = ""

    if (-not [string]::IsNullOrWhiteSpace($ArchivePath)) {
        if (-not (Test-Path -LiteralPath $ArchivePath -PathType Leaf)) {
            throw "Specified archive does not exist: $ArchivePath"
        }
        $resolvedArchivePath = (Resolve-Path -LiteralPath $ArchivePath).Path
        $effectiveArchiveName = [System.IO.Path]::GetFileName($resolvedArchivePath)
        Write-Host "Using local archive: $resolvedArchivePath"
    }
    elseif (-not [string]::IsNullOrWhiteSpace($ReleaseBaseUrl) -or $Source -eq "release") {
        $resolvedArchivePath = Join-Path $WorkTempDir $ArchiveName
        Invoke-DownloadReleaseAsset -AssetName $ArchiveName -OutFile $resolvedArchivePath `
            -Repository $Repository -Tag $EffectiveTag -ReleaseBaseUrl $ReleaseBaseUrl `
            -Token $EffectiveToken -ReleaseCache $ReleaseCache
    }
    else {
        $resolvedArchivePath = Join-Path $WorkTempDir $ArchiveName
        $downloadedChecksumPath = Join-Path $WorkTempDir "$ArchiveName.sha256"
        $discoveredExpectedHash = Invoke-DownloadFromGhcr `
            -Registry $OciRegistry `
            -OciRepoName $EffectiveOciRepo `
            -OciTagName $EffectiveOciTag `
            -ArchiveName $ArchiveName `
            -OutArchiveFile $resolvedArchivePath `
            -OutChecksumFile $downloadedChecksumPath `
            -GitHubToken $EffectiveToken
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
        elseif (-not [string]::IsNullOrWhiteSpace($discoveredExpectedHash)) {
            $expectedHash = $discoveredExpectedHash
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
            Invoke-DownloadReleaseAsset -AssetName "$ArchiveName.sha256" -OutFile $downloadedChecksumPath `
                -Repository $Repository -Tag $EffectiveTag -ReleaseBaseUrl $ReleaseBaseUrl `
                -Token $EffectiveToken -ReleaseCache $ReleaseCache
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
