# Copyright (C) 2026 the Nordath Control contributors (AUTHORS.md). SPDX-License-Identifier: GPL-3.0-only
<#
.SYNOPSIS
    One command, one file: runs the gates and builds release\setup-<version>.exe, the setup that carries the program (the only file of a release).

.DESCRIPTION
    The version comes from the VERSION file and from nowhere else: it is stamped into the file name and the exe's version resource.
    The program asks Windows for administrator rights when it starts (turning a USB device off needs them); the setup does not.
#>
param([switch]$SkipGates)

$ErrorActionPreference = "Stop"
$root = Split-Path $PSScriptRoot -Parent
$Version = (Get-Content (Join-Path $root "VERSION") -TotalCount 1).Trim()
if ($Version -cnotmatch '^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$') {
    throw "VERSION must be strict SemVer MAJOR.MINOR.PATCH (e.g. 0.1.4), got: '$Version'. See docs\VERSIONING.md"
}

function Invoke-Cargo {
    param([string[]]$CargoArgs)
    # cargo prints its progress on stderr, which PowerShell would turn into a terminating error under "Stop"
    $previous = $ErrorActionPreference
    $ErrorActionPreference = "Continue"
    try {
        & cargo @CargoArgs 2>&1 | ForEach-Object { Write-Output "$_" }
        $exit = $LASTEXITCODE
    } finally { $ErrorActionPreference = $previous }
    if ($exit -ne 0) { throw "cargo $($CargoArgs -join ' ') failed" }
}

Push-Location (Join-Path $root "rust")
try {
    if (-not $SkipGates) {
        Write-Output "Gates: fmt, clippy, tests ..."
        Invoke-Cargo @("fmt", "--check")
        Invoke-Cargo @("clippy", "--all-targets", "--locked", "--", "-D", "warnings")
        Invoke-Cargo @("test", "--workspace", "--locked")
    }
    Write-Output "Building (cargo build --release) ..."
    Invoke-Cargo @("build", "--release", "--locked")
} finally { Pop-Location }

# The program, as built above: the setup carries it.
$built = Join-Path $root "rust\target\release\nordath-control.exe"
if (-not (Test-Path $built)) { throw "expected build output not found: $built" }

# The setup wizard (installer\): the one file of a release. It carries the program (compressed, with its SHA-256), so nothing is downloaded.
Push-Location (Join-Path $root "installer")
try {
    $env:NORDATH_PAYLOAD = $built
    if (-not $SkipGates) {
        Write-Output "Installer gates: fmt, clippy, tests ..."
        Invoke-Cargo @("fmt", "--check")
        Invoke-Cargo @("clippy", "--all-targets", "--locked", "--", "-D", "warnings")
        Invoke-Cargo @("test", "--locked")
    }
    Write-Output "Building the setup (cargo build --release) ..."
    Invoke-Cargo @("build", "--release", "--locked")
} finally { Pop-Location; Remove-Item Env:NORDATH_PAYLOAD -ErrorAction SilentlyContinue }
$setupBuilt = Join-Path $root "installer\target\release\nordath-setup.exe"
if (-not (Test-Path $setupBuilt)) { throw "expected build output not found: $setupBuilt" }

$out = Join-Path $root "release"
if (Test-Path $out) { Remove-Item (Join-Path $out "*") -Force -Recurse }
New-Item -ItemType Directory -Path $out -Force | Out-Null
$setup = Join-Path $out "setup-$Version.exe"
Copy-Item $setupBuilt $setup -Force
$hash = (Get-FileHash $setup -Algorithm SHA256).Hash.ToLowerInvariant()
Write-Output "release: $setup"
Write-Output "sha256:  $hash"
