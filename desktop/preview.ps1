param([ValidateSet('assistant','windows','widgets')][string[]]$Without = @(), [switch]$BuildOnly, [switch]$Release, [ValidateSet('Session','Lite','Standard','Full')][string]$Edition='Full')
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
& "$root\tools\version.ps1"
. "$root\tools\build-cache.ps1"
. "$root\tools\editions.ps1"
$spec = Get-MateEdition $Edition $Without
if ($spec.Workers -contains 'mate-memory') { & "$root\tools\prepare-memory.ps1" }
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
    $native = @('-p','mate-desktop','--no-default-features')
    $files = @('WebView2Loader.dll','mate-desktop.exe')
    $bin = Join-Path $PSScriptRoot "target\$profile"
    if ($spec.Folder) { $bin = Join-Path $bin $spec.Folder }
    foreach ($worker in $spec.Workers) {
        $native += @('-p',$worker)
        $files += "$worker.exe"
    }
    if ($spec.Features.Count) {
        $features = $spec.Features | ForEach-Object { "mate-desktop/$_" }
        $native += @('--features', ($features -join ','))
    }
    Invoke-MateBuild {
        $oldColor = $env:NO_COLOR
        try {
            $env:NO_COLOR = "true"
            trunk build @flags
        } finally { $env:NO_COLOR = $oldColor }
        if ($LASTEXITCODE) { throw 'Trunk build failed' }
        Set-Location $PSScriptRoot
        cargo build @flags @native
        if ($LASTEXITCODE) { throw 'Desktop build failed' }
        $wasm = @(Get-ChildItem -LiteralPath "$PSScriptRoot\ui\dist" -Filter '*.wasm' -File)
        if ($wasm.Count -ne 1) { throw 'Expected one UI WASM module' }
        $hash = & "$env:CARGO_TARGET_DIR\$profile\mate-desktop.exe" --check-ui | Out-String
        if ($LASTEXITCODE -or $hash.Trim() -ne (Get-FileHash -LiteralPath $wasm[0].FullName).Hash) {
            throw 'The embedded WebAssembly module is missing, corrupt or outdated'
        }
        New-Item -ItemType Directory -Force -Path $bin | Out-Null
        foreach ($name in $files) {
            $source = Join-Path $env:CARGO_TARGET_DIR "$profile\$name"
            $dest = Join-Path $bin $name
            if ((Test-Path -LiteralPath $dest) -and
                (Get-FileHash -LiteralPath $dest).Hash -eq (Get-FileHash -LiteralPath $source).Hash) { continue }
            Copy-Item -LiteralPath $source -Destination $dest -Force
        }
    }
    if (!$BuildOnly) { & "$bin\mate-desktop.exe" }
} finally {
    Pop-Location
    $env:Path, $env:CARGO_HOME, $env:RUSTUP_HOME = $previous
}

