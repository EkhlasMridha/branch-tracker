<#
.SYNOPSIS
    Builds `track` and installs it for the current Windows user, adding it to PATH.

.DESCRIPTION
    1. Checks for git and the Rust toolchain (cargo).
    2. Builds an optimised release binary (skip with -NoBuild).
    3. Copies track.exe to the install folder (default: %LOCALAPPDATA%\Programs\track\bin).
    4. Adds that folder to your user PATH (no admin rights needed) and to this session.

.EXAMPLE
    .\install.ps1                 # build + install + add to PATH
.EXAMPLE
    .\install.ps1 -NoBuild        # install an already built target\release\track.exe
.EXAMPLE
    .\install.ps1 -Uninstall      # remove track.exe and the PATH entry
#>
[CmdletBinding()]
param(
    [string]$InstallDir = (Join-Path $env:LOCALAPPDATA 'Programs\track\bin'),
    [switch]$NoBuild,
    [switch]$NoPath,
    [switch]$Uninstall
)

$ErrorActionPreference = 'Stop'
$ProjectDir = $PSScriptRoot
$ExeName = 'track.exe'

function Write-Step($msg) { Write-Host "==> $msg" -ForegroundColor Cyan }
function Write-Ok($msg)   { Write-Host "    $msg" -ForegroundColor Green }
function Write-Warn2($msg) { Write-Host "    $msg" -ForegroundColor Yellow }

function Get-UserPath {
    # Read the raw value so entries like %USERPROFILE%\bin stay unexpanded.
    $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment')
    try {
        return [string]$key.GetValue('Path', '', [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
    } finally { $key.Close() }
}

function Set-UserPath([string]$value) {
    $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)
    try {
        $key.SetValue('Path', $value, [Microsoft.Win32.RegistryValueKind]::ExpandString)
    } finally { $key.Close() }
    # Setting and clearing a dummy variable broadcasts WM_SETTINGCHANGE,
    # so newly started terminals and Explorer pick up the new PATH.
    [Environment]::SetEnvironmentVariable('TRACK_INSTALL_REFRESH', '1', 'User')
    [Environment]::SetEnvironmentVariable('TRACK_INSTALL_REFRESH', $null, 'User')
}

function Split-PathList([string]$value) {
    return @($value -split ';' | Where-Object { $_.Trim() -ne '' })
}

function Test-SameDir([string]$a, [string]$b) {
    $norm = { param($p) [Environment]::ExpandEnvironmentVariables($p).Trim().TrimEnd('\').ToLowerInvariant() }
    return (& $norm $a) -eq (& $norm $b)
}

# ---------------------------------------------------------------- uninstall
if ($Uninstall) {
    Write-Step "Uninstalling track"
    $exe = Join-Path $InstallDir $ExeName
    if (Test-Path $exe) {
        Remove-Item $exe -Force
        Write-Ok "removed $exe"
    } else {
        Write-Warn2 "$exe not found"
    }
    if ((Test-Path $InstallDir) -and -not (Get-ChildItem $InstallDir -Force)) {
        Remove-Item $InstallDir -Force
    }
    $parts = Split-PathList (Get-UserPath)
    $kept = @($parts | Where-Object { -not (Test-SameDir $_ $InstallDir) })
    if ($kept.Count -ne $parts.Count) {
        Set-UserPath ($kept -join ';')
        Write-Ok "removed $InstallDir from your user PATH"
    }
    Write-Host ""
    Write-Host "Done. Your config (%APPDATA%\track\config.toml) was left in place." -ForegroundColor Green
    exit 0
}

# ---------------------------------------------------------------- checks
Write-Step "Checking requirements"
$git = Get-Command git -ErrorAction SilentlyContinue
if (-not $git) {
    throw "git was not found on PATH. Install Git for Windows: https://git-scm.com/download/win"
}
$gitText = & git --version
Write-Ok "git: $gitText"
$m = [regex]::Match($gitText, '(\d+)\.(\d+)')
if ($m.Success) {
    $maj = [int]$m.Groups[1].Value; $min = [int]$m.Groups[2].Value
    if ($maj -lt 2 -or ($maj -eq 2 -and $min -lt 31)) {
        Write-Warn2 "track needs git 2.31 or newer (2.41+ recommended); please update git."
    }
}

$builtExe = Join-Path $ProjectDir "target\release\$ExeName"
if (-not $NoBuild) {
    $cargo = Get-Command cargo -ErrorAction SilentlyContinue
    if (-not $cargo) {
        $cargoHome = Join-Path $env:USERPROFILE '.cargo\bin\cargo.exe'
        if (Test-Path $cargoHome) { $cargo = Get-Command $cargoHome }
    }
    if (-not $cargo) {
        throw "cargo (Rust) was not found. Install it from https://rustup.rs, open a new terminal, and run this script again."
    }
    Write-Ok "cargo: $(& $cargo.Source --version)"

    # ------------------------------------------------------------ build
    Write-Step "Building release binary (this takes a minute or two the first time)"
    Push-Location $ProjectDir
    try {
        & $cargo.Source build --release --locked
        if ($LASTEXITCODE -ne 0) {
            # Cargo.lock may be missing or outdated: retry without --locked.
            & $cargo.Source build --release
            if ($LASTEXITCODE -ne 0) { throw "cargo build failed (exit code $LASTEXITCODE)" }
        }
    } finally { Pop-Location }
}
if (-not (Test-Path $builtExe)) {
    throw "$builtExe not found. Run without -NoBuild to build it."
}

# ---------------------------------------------------------------- install
Write-Step "Installing to $InstallDir"
New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
$target = Join-Path $InstallDir $ExeName
try {
    Copy-Item $builtExe $target -Force
} catch {
    throw "could not replace $target; close any terminal that is running track and try again. ($_)"
}
Write-Ok "copied $ExeName"

# ---------------------------------------------------------------- PATH
if ($NoPath) {
    Write-Warn2 "skipping PATH changes (-NoPath)"
} else {
    Write-Step "Adding to your user PATH"
    $parts = Split-PathList (Get-UserPath)
    if ($parts | Where-Object { Test-SameDir $_ $InstallDir }) {
        Write-Ok "already on PATH"
    } else {
        Set-UserPath ((@($parts) + $InstallDir) -join ';')
        Write-Ok "added $InstallDir"
    }
    # Make it usable in this session too.
    if (-not ((Split-PathList $env:Path) | Where-Object { Test-SameDir $_ $InstallDir })) {
        $env:Path = "$env:Path;$InstallDir"
    }

    # Warn if another track.exe would win (e.g. one installed by `cargo install`).
    $found = Get-Command track -All -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($found -and -not (Test-SameDir (Split-Path $found.Source) $InstallDir)) {
        Write-Warn2 "another track.exe comes first on PATH: $($found.Source)"
        Write-Warn2 "remove it (cargo uninstall track) or move it later in PATH."
    }
}

# ---------------------------------------------------------------- verify
Write-Step "Verifying"
$version = & $target --version
Write-Ok $version

Write-Host ""
Write-Host "track is installed." -ForegroundColor Green
Write-Host "Open a NEW terminal (or keep using this one) and run:"
Write-Host "    cd <your repo>"
Write-Host "    track config     # choose your source branches"
Write-Host "    track            # show where the current branch came from"
