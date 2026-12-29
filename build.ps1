[CmdletBinding(DefaultParameterSetName='Package')]
param(
    [Parameter(ParameterSetName='Package')][switch]$DebugClient,
    [Parameter(ParameterSetName='Package')][string]$OutputDirectory,
    [Parameter(ParameterSetName='Development')][switch]$Development
)
$ErrorActionPreference = 'Stop'
$desktop = Join-Path $PSScriptRoot 'desktop'
$editor = Join-Path $PSScriptRoot 'VRM-editor'
$release = !$Development -and !$DebugClient
$profile = if ($release) { 'release' } else { 'debug' }
$bin = Join-Path $desktop "target\$profile"

Write-Host "[1/3] Building client and UI ($profile)"
& "$desktop\preview.ps1" -BuildOnly -Release:$release
Write-Host '[2/3] Building VRM editor and overlay'
if ($Development) {
    & "$editor\build-windows.ps1" -Development
    Write-Host "[3/3] Ready: $bin\mate-desktop.exe"
    return
}

Add-Type -AssemblyName System.IO.Compression.FileSystem
$dist = if ($OutputDirectory) { [IO.Path]::GetFullPath($OutputDirectory) } else { Join-Path $PSScriptRoot 'dist' }
$stage = Join-Path $dist ([guid]::NewGuid().ToString('N'))
$package = Join-Path $stage 'AI Mate'
$engine = Join-Path $package 'VRM-editor'
$pending = Join-Path $stage 'package.zip'
$name = if ($release) { 'AI-Mate-Windows-x64.zip' } else { 'AI-Mate-Windows-x64-debug.zip' }
$archive = Join-Path $dist $name
New-Item -ItemType Directory -Path $package -Force | Out-Null
try {
    & "$editor\build-windows.ps1" -PackageDirectory $engine
    Copy-Item -LiteralPath "$PSScriptRoot\version.txt" -Destination $package
    if ($release -and $env:GITHUB_REPOSITORY) {
        Copy-Item "$PSScriptRoot\tools\update\update.ps1","$PSScriptRoot\tools\update\version-format.ps1","$PSScriptRoot\tools\update\public.xml" -Destination $package
        @{repository=$env:GITHUB_REPOSITORY} | ConvertTo-Json | Set-Content "$package\channel.json" -Encoding ascii
    }
    New-Item -ItemType Directory -Path "$package\assets" -Force | Out-Null
    Copy-Item -LiteralPath "$PSScriptRoot\assets\memory" -Destination "$package\assets" -Recurse
    New-Item -ItemType Directory -Force -Path "$package\voices" | Out-Null
    Copy-Item -LiteralPath "$PSScriptRoot\voices\LICENSE" -Destination "$package\voices"
    Get-ChildItem -LiteralPath "$PSScriptRoot\voices" -File -Filter '*.json' |
        Copy-Item -Destination "$package\voices"
    foreach ($voice in 'mita.json','sleepy_mita.json','P12.json') {
        if (!(Test-Path -LiteralPath "$package\voices\$voice" -PathType Leaf)) {
            throw "Missing shared voice: $voice"
        }
    }
    # Keep the source tree usable without shipping build caches, credentials or test profiles.
    foreach ($dir in 'core','desktop\src','desktop\ui\src','desktop\icons','desktop\background','desktop\widgets\native','VRM-editor\native') {
        $target = Join-Path $package $dir
        New-Item -ItemType Directory -Force -Path (Split-Path $target) | Out-Null
        Copy-Item -LiteralPath (Join-Path $PSScriptRoot $dir) -Destination $target -Recurse
    }
    foreach ($dir in 'desktop','desktop\ui','VRM-editor') {
        foreach ($file in 'Cargo.toml','Cargo.lock') {
            Copy-Item -LiteralPath "$PSScriptRoot\$dir\$file" -Destination "$package\$dir"
        }
    }
    Get-ChildItem -LiteralPath "$desktop\ui" -File | Where-Object Extension -In '.html','.js','.css','.svg' |
        Copy-Item -Destination "$package\desktop\ui"
    Get-ChildItem -LiteralPath "$desktop\widgets" -File | Where-Object Extension -In '.js','.md' |
        Copy-Item -Destination "$package\desktop\widgets"
    New-Item -ItemType Directory -Path "$package\desktop\widgets\custom" -Force | Out-Null
    foreach ($file in 'README.md','desktop\build.rs','desktop\app.manifest','desktop\tauri.conf.json','VRM-editor\build.rs','VRM-editor\windows.rc','VRM-editor\README.md','VRM-editor\start-hidden.vbs') {
        Copy-Item -LiteralPath "$PSScriptRoot\$file" -Destination "$package\$file"
    }
    foreach ($file in 'desktop\widgets\ss14.js','desktop\widgets\native\widgets.js','desktop\ui\index.html','core\lib.rs','VRM-editor\native\main.rs') {
        if (!(Test-Path -LiteralPath "$package\$file")) { throw "Missing application source: $file" }
    }
    foreach ($item in 'mate-desktop.exe', 'WebView2Loader.dll') {
        Copy-Item -LiteralPath (Join-Path $bin $item) -Destination $package
    }

    Write-Host '[3/3] Checking client and editor before packaging'
    foreach ($item in 'scene.json','config.json','engine.json','sdk\python\frame.py','sdk\python\ai_mate.py','runtime\python\python.exe','mods','assets') {
        if (!(Test-Path -LiteralPath (Join-Path $engine $item))) { throw "Missing editor component: $item" }
    }
    $config = Get-Content -LiteralPath "$engine\engine.json" -Raw -Encoding UTF8 | ConvertFrom-Json
    if ($config.api -eq $false) { throw 'VRM-editor/engine.json disables the local client API.' }
    $reply = '{"method":"status"}' | & "$package\mate-desktop.exe" --core | Out-String
    if ($LASTEXITCODE -ne 0 -or ($reply | ConvertFrom-Json).result -ne 'ready') {
        throw 'Client core failed its startup check.'
    }
    & "$engine\ai-mate.exe" --project $engine --validate | Out-Host
    if ($LASTEXITCODE -ne 0) { throw 'Editor validation failed.' }
    [IO.Compression.ZipFile]::CreateFromDirectory($package, $pending, 'Optimal', $true)
    if ([IO.File]::Exists($archive)) {
        [IO.File]::Replace($pending, $archive, (Join-Path $stage 'previous.zip'))
    } else {
        [IO.File]::Move($pending, $archive)
    }
    Write-Host "Ready: $archive"
} finally {
    $resolved = (Resolve-Path -LiteralPath $stage).Path
    if ((Split-Path -Parent $resolved) -eq (Resolve-Path -LiteralPath $dist).Path -and $resolved -eq $stage) {
        Remove-Item -LiteralPath $resolved -Force -Recurse
    }
}
