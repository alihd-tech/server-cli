param(
    [string]$Version = "latest",
    [string]$InstallDir = ""
)

$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$Repository = "alihd-tech/serveros-cli"
$Target = "x86_64-pc-windows-msvc"

if ([string]::IsNullOrWhiteSpace($InstallDir)) {
    if ([string]::IsNullOrWhiteSpace($env:LOCALAPPDATA)) {
        throw "LOCALAPPDATA is unavailable. Pass -InstallDir explicitly."
    }
    $InstallDir = Join-Path $env:LOCALAPPDATA "Programs\ServerOS\bin"
}

if ($Version -eq "latest") {
    try {
        $release = Invoke-RestMethod -Uri "https://api.github.com/repos/$Repository/releases/latest" -Headers @{ "User-Agent" = "serveros-cli-installer" }
    }
    catch {
        if ($_.Exception.Response -and [int]$_.Exception.Response.StatusCode -eq 404) {
            throw "No published binary release found. Build from source: https://github.com/$Repository#build-from-source"
        }
        throw
    }
    $Version = [string]$release.tag_name
}
elseif (-not $Version.StartsWith("v")) {
    $Version = "v$Version"
}

if ($Version -notmatch '^v[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$') {
    throw "Invalid release version: $Version"
}

$Asset = "serveros-$Version-$Target.zip"
$BaseUrl = "https://github.com/$Repository/releases/download/$Version"
$TempDir = Join-Path ([System.IO.Path]::GetTempPath()) "serveros-cli-install-$PID"

try {
    New-Item -ItemType Directory -Path $TempDir -Force | Out-Null
    $ArchivePath = Join-Path $TempDir $Asset
    $ChecksumsPath = Join-Path $TempDir "SHA256SUMS"

    Write-Host "Downloading Server OS CLI $Version for Windows..."
    try {
        Invoke-WebRequest -Uri "$BaseUrl/$Asset" -OutFile $ArchivePath -UseBasicParsing
    }
    catch {
        if ($_.Exception.Response -and [int]$_.Exception.Response.StatusCode -eq 404) {
            throw "Could not download $Asset. Check https://github.com/$Repository/releases/tag/$Version or build from source."
        }
        throw
    }
    Invoke-WebRequest -Uri "$BaseUrl/SHA256SUMS" -OutFile $ChecksumsPath -UseBasicParsing

    $ExpectedHashes = @()
    foreach ($line in Get-Content -LiteralPath $ChecksumsPath) {
        if ($line -match '^([0-9a-fA-F]{64})\s+\*?(.+)$') {
            if ($Matches[2] -ceq $Asset) {
                $ExpectedHashes += $Matches[1]
            }
        }
    }

    if ($ExpectedHashes.Count -ne 1) {
        throw "Release checksum entry is missing or ambiguous for $Asset"
    }

    $ActualHash = (Get-FileHash -LiteralPath $ArchivePath -Algorithm SHA256).Hash
    if ($ActualHash -ine $ExpectedHashes[0]) {
        throw "SHA-256 verification failed for $Asset"
    }

    $ExtractDir = Join-Path $TempDir "package"
    Expand-Archive -LiteralPath $ArchivePath -DestinationPath $ExtractDir -Force
    $Executable = Join-Path $ExtractDir "serveros.exe"
    if (-not (Test-Path -LiteralPath $Executable -PathType Leaf)) {
        throw "Release archive does not contain serveros.exe"
    }

    New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null
    $Destination = Join-Path $InstallDir "serveros.exe"
    Copy-Item -LiteralPath $Executable -Destination $Destination -Force

    Write-Host "Installed Server OS CLI $Version at $Destination"
    & $Destination --version
    if ($LASTEXITCODE -ne 0) {
        throw "The installed executable could not be started."
    }

    $CurrentPath = [Environment]::GetEnvironmentVariable("Path", "User")
    if (($CurrentPath -split ';') -notcontains $InstallDir) {
        Write-Host "Add this directory to your user PATH to run serveros from any terminal:"
        Write-Host $InstallDir
    }
    Write-Host "Run: serveros init"
}
finally {
    if (Test-Path -LiteralPath $TempDir) {
        Remove-Item -LiteralPath $TempDir -Recurse -Force
    }
}
