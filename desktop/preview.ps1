param([switch]$BuildOnly, [switch]$Release)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
& "$root\tools\version.ps1"
. "$root\tools\build-cache.ps1"
& "$root\tools\prepare-memory.ps1"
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
    Invoke-MateBuild {
        $oldColor = $env:NO_COLOR
        try {
            $env:NO_COLOR = "true"
            trunk build @flags
        } finally { $env:NO_COLOR = $oldColor }
        if ($LASTEXITCODE) { throw 'Trunk build failed' }
        Set-Location $PSScriptRoot
        cargo build @flags
        if ($LASTEXITCODE) { throw 'Desktop build failed' }
        $bin = Join-Path $PSScriptRoot "target\$profile"
        New-Item -ItemType Directory -Force -Path $bin | Out-Null
        foreach ($name in 'WebView2Loader.dll','mate-desktop.exe') {
            $source = Join-Path $env:CARGO_TARGET_DIR "$profile\$name"
            $dest = Join-Path $bin $name
            if ((Test-Path -LiteralPath $dest) -and
                (Get-FileHash -LiteralPath $dest).Hash -eq (Get-FileHash -LiteralPath $source).Hash) { continue }
            Copy-Item -LiteralPath $source -Destination $dest -Force
        }
    }
    if (!$BuildOnly) { & ".\target\$profile\mate-desktop.exe" }
} finally {
    Pop-Location
    $env:Path, $env:CARGO_HOME, $env:RUSTUP_HOME = $previous
}

