[CmdletBinding(DefaultParameterSetName='Package')]
param(
    [Parameter(ParameterSetName='Package')][switch]$DebugClient,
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
$dist = Join-Path $PSScriptRoot 'dist'
$stage = Join-Path $dist ([guid]::NewGuid().ToString('N'))
$package = Join-Path $stage 'AI Mate'
$engine = Join-Path $package 'VRM-editor'
$pending = Join-Path $stage 'package.zip'
$name = if ($release) { 'AI-Mate-Windows-x64.zip' } else { 'AI-Mate-Windows-x64-debug.zip' }
$archive = Join-Path $dist $name
New-Item -ItemType Directory -Path $package -Force | Out-Null
try {
    & "$editor\build-windows.ps1" -PackageDirectory $engine
    if ($release -and $env:GITHUB_REPOSITORY) {
        Copy-Item "$PSScriptRoot\tools\update\update.ps1","$PSScriptRoot\tools\update\public.xml" -Destination $package
        @{repository=$env:GITHUB_REPOSITORY} | ConvertTo-Json | Set-Content "$package\channel.json" -Encoding ascii
    }
    New-Item -ItemType Directory -Path "$package\assets" -Force | Out-Null
    Copy-Item -LiteralPath "$PSScriptRoot\assets\background" -Destination "$package\assets" -Recurse
    Copy-Item -LiteralPath "$PSScriptRoot\assets\memory" -Destination "$package\assets" -Recurse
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
