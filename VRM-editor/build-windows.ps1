param(
    [string]$PackageDirectory,
    [switch]$Development
)
$ErrorActionPreference = 'Stop'
& "$PSScriptRoot\..\tools\version.ps1"

$buildTools = Join-Path $env:LOCALAPPDATA 'ai-mate-build'
$cargoHome = Join-Path $buildTools 'cargo'
$rustupHome = Join-Path $buildTools 'rustup'
$cargo = Join-Path $cargoHome 'bin\cargo.exe'
$mingw = Join-Path $buildTools 'mingw64\bin'
$python = Join-Path $buildTools 'python'
. "$PSScriptRoot\..\tools\build-cache.ps1"
$packageTarget = Join-Path (Get-MateBuildRoot) 'target'

if (!(Test-Path -LiteralPath $cargo) -or !(Test-Path -LiteralPath (Join-Path $mingw 'gcc.exe'))) {
    throw "Rust or MinGW is missing from $buildTools"
}
if (!(Test-Path -LiteralPath (Join-Path $python 'python.exe'))) {
    throw "Bundled Python is missing from $python"
}

$previousCargoHome = $env:CARGO_HOME
$previousRustupHome = $env:RUSTUP_HOME
$previousPath = $env:Path
Push-Location -LiteralPath $PSScriptRoot
try {
    $env:CARGO_HOME = $cargoHome
    $env:RUSTUP_HOME = $rustupHome
    $env:Path = "$(Split-Path -Parent $cargo);$mingw;$previousPath"
    Invoke-MateBuild {
        & $cargo +stable-x86_64-pc-windows-gnu build --release --locked
        if ($LASTEXITCODE -ne 0) {
            throw "Cargo build failed (exit code $LASTEXITCODE)"
        }
    }
}
finally {
    $env:CARGO_HOME = $previousCargoHome
    $env:RUSTUP_HOME = $previousRustupHome
    $env:Path = $previousPath
    Pop-Location
}

$builtExe = Join-Path $packageTarget 'release\ai-mate.exe'
if ($Development) {
    $liveExe = Join-Path $PSScriptRoot 'target\release\ai-mate.exe'
    if (Test-Path -LiteralPath $liveExe) {
        if ((Get-FileHash -LiteralPath $liveExe).Hash -eq (Get-FileHash -LiteralPath $builtExe).Hash) { return }
        if ((Get-Process -Name ai-mate -ErrorAction SilentlyContinue).Path -contains $liveExe) {
            throw 'Close the running editor and overlay before updating the development build.'
        }
    }
    $null = New-Item -ItemType Directory -Force -Path (Split-Path -Parent $liveExe)
    $next = "$liveExe.next"
    try {
        Copy-Item -LiteralPath $builtExe -Destination $next -Force
        if ([IO.File]::Exists($liveExe)) {
            [IO.File]::Replace($next, $liveExe, [System.Management.Automation.Language.NullString]::Value)
        } else {
            [IO.File]::Move($next, $liveExe)
        }
    } finally {
        if (Test-Path -LiteralPath $next) { Remove-Item -LiteralPath $next }
    }
    return
}

function Copy-EditorPackage([string]$Destination) {
    if (Test-Path -LiteralPath $Destination) {
        throw "Package directory must be new: $Destination"
    }
    New-Item -ItemType Directory -Path (Join-Path $Destination 'sdk\python'), (Join-Path $Destination 'runtime') -Force | Out-Null
    foreach ($item in 'assets', 'mods', 'scene.json', 'config.json', 'engine.json') {
        Copy-Item -LiteralPath (Join-Path $PSScriptRoot $item) -Destination $Destination -Recurse
    }
    Copy-Item -LiteralPath $builtExe -Destination $Destination
    Get-ChildItem -LiteralPath (Join-Path $PSScriptRoot 'sdk\python') -File -Filter '*.py' |
        Copy-Item -Destination (Join-Path $Destination 'sdk\python')
    Copy-Item -LiteralPath $python -Destination (Join-Path $Destination 'runtime') -Recurse
}

if ($PackageDirectory) {
    Copy-EditorPackage $PackageDirectory
    return
}

Add-Type -AssemblyName System.IO.Compression.FileSystem
$dist = Join-Path $PSScriptRoot 'dist'
$archive = Join-Path $dist 'AI-Mate-Windows-x64.zip'
$stage = Join-Path $dist ([guid]::NewGuid().ToString())
$package = Join-Path $stage 'AI Mate'
$pendingZip = Join-Path $stage 'package.zip'
try {
    Copy-EditorPackage $package
    [IO.Compression.ZipFile]::CreateFromDirectory($package, $pendingZip, 'Optimal', $true)
    if ([IO.File]::Exists($archive)) {
        [IO.File]::Replace($pendingZip, $archive, (Join-Path $stage 'previous.zip'))
    } else {
        [IO.File]::Move($pendingZip, $archive)
    }
    Write-Host "Ready to share: $archive"
}
finally {
    if (Test-Path -LiteralPath $stage) {
        $resolvedStage = (Resolve-Path -LiteralPath $stage).Path
        $resolvedDist = (Resolve-Path -LiteralPath $dist).Path
        if ((Split-Path -Parent $resolvedStage) -eq $resolvedDist) {
            Remove-Item -LiteralPath $resolvedStage -Recurse -Force
        }
    }
}
