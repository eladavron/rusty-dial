#Requires -Version 7
<#
.SYNOPSIS
    Builds the release binary, regenerates third-party licences, and compiles the Inno Setup installer.
.DESCRIPTION
    Output: dist\RustyDial-Setup-<version>.exe
    Requires: Rust (MSVC toolchain), Inno Setup 6 (winget install JRSoftware.InnoSetup),
    and optionally cargo-about (cargo install cargo-about --locked --features cli).
#>
param(
    [switch] $SkipBuild
)

$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
Push-Location $root
try {
    if (-not $SkipBuild) {
        cargo build --release
        if ($LASTEXITCODE) { throw 'cargo build --release failed' }
    }

    if (Get-Command cargo-about -ErrorAction SilentlyContinue) {
        cargo about generate about.hbs -o THIRD-PARTY-LICENSES.html
        if ($LASTEXITCODE) { throw 'cargo about generate failed' }
    } elseif (-not (Test-Path THIRD-PARTY-LICENSES.html)) {
        throw 'THIRD-PARTY-LICENSES.html is missing; install cargo-about to generate it'
    } else {
        Write-Warning 'cargo-about not found; using the existing THIRD-PARTY-LICENSES.html'
    }

    $version = (cargo metadata --no-deps --format-version 1 | ConvertFrom-Json).packages |
        Where-Object name -eq 'rusty-dial' | Select-Object -ExpandProperty version

    # build.rs renders the icon into the build script's OUT_DIR.
    $icon = Get-ChildItem target\release\build -Recurse -Filter rusty-dial.ico |
        Sort-Object LastWriteTime | Select-Object -Last 1
    if (-not $icon) { throw 'generated icon not found; run cargo build --release first' }

    $iscc = @(
        (Get-Command iscc.exe -ErrorAction SilentlyContinue)?.Source
        "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
        "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe"
        "$env:ProgramFiles\Inno Setup 6\ISCC.exe"
    ) | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
    if (-not $iscc) { throw 'Inno Setup 6 not found (winget install JRSoftware.InnoSetup)' }

    & $iscc /Qp "/DAppVersion=$version" "/DIconFile=$($icon.FullName)" installer\rusty-dial.iss
    if ($LASTEXITCODE) { throw 'Inno Setup compilation failed' }

    Get-Item "dist\RustyDial-Setup-$version.exe"
} finally {
    Pop-Location
}
