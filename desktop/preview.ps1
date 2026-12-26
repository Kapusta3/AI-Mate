param([switch]$BuildOnly, [switch]$Release)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$previous = $env:Path, $env:CARGO_HOME, $env:RUSTUP_HOME
Push-Location "$PSScriptRoot\ui"
try {
    if (Test-Path "$root\.tools\cargo\bin\cargo.exe") {
        $env:CARGO_HOME = "$root\.tools\cargo"
        $env:RUSTUP_HOME = "$root\.tools\rustup"
        $env:Path = "$env:CARGO_HOME\bin;$env:Path"
    }
    $env:Path = "$root\.tools\trunk;$env:LOCALAPPDATA\ai-mate-build\mingw64\bin;$env:Path"
    $flags = @('--locked')
    $profile = 'debug'
    if ($Release) {
        $flags += '--release'
        $profile = 'release'
    }
    $oldColor = $env:NO_COLOR
    try {
        $env:NO_COLOR = "true"
        trunk build @flags
    } finally { $env:NO_COLOR = $oldColor }
    if ($LASTEXITCODE) { throw 'Trunk build failed' }
    Set-Location $PSScriptRoot
    cargo build @flags
    if ($LASTEXITCODE) { throw 'Desktop build failed' }
    if (!$BuildOnly) { & ".\target\$profile\mate-desktop.exe" }
} finally {
    Pop-Location
    $env:Path, $env:CARGO_HOME, $env:RUSTUP_HOME = $previous
}

