[CmdletBinding(DefaultParameterSetName='Package')]
param(
    [ValidateSet('Session','Lite','Standard','Full')][string]$Edition = 'Full',
    [ValidateSet('assistant','windows','widgets')][string[]]$Without = @(),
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

. "$PSScriptRoot\tools\editions.ps1"
$spec = Get-MateEdition $Edition $Without
$full = $spec.Editor
if ($spec.Folder) { $bin = Join-Path $bin $spec.Folder }
Write-Host "[1/3] Building client and UI ($profile)"
& "$desktop\preview.ps1" -BuildOnly -Release:$release -Edition $Edition -Without $Without
Write-Host "[2/3] Preparing $Edition components"
if ($Development) {
    if ($full) { & "$editor\build-windows.ps1" -Development }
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
if ($spec.Folder) { $name = $name.Replace(".zip", "-$($spec.Folder).zip") }
$archive = Join-Path $dist $name
New-Item -ItemType Directory -Path $package -Force | Out-Null
try {
    if ($full) { & "$editor\build-windows.ps1" -PackageDirectory $engine }
    Copy-Item -LiteralPath "$PSScriptRoot\version.txt" -Destination $package
    if ($Edition -ne "Session" -and !$Without.Count -and $release -and $env:GITHUB_REPOSITORY) {
        Copy-Item "$PSScriptRoot\tools\update\update.ps1","$PSScriptRoot\tools\update\version-format.ps1","$PSScriptRoot\tools\update\public.xml" -Destination $package
        @{repository=$env:GITHUB_REPOSITORY;edition=$Edition} | ConvertTo-Json | Set-Content "$package\channel.json" -Encoding ascii
    }
    New-Item -ItemType Directory -Path "$package\assets" -Force | Out-Null
    foreach ($worker in $spec.Workers) {
        Copy-Item -LiteralPath "$bin\$worker.exe" -Destination $package
    }
    if ($spec.Workers -contains 'mate-memory') { Copy-Item -LiteralPath "$PSScriptRoot\assets\memory" -Destination "$package\assets" -Recurse }
    if ($full) {
        New-Item -ItemType Directory -Force -Path "$package\voices" | Out-Null
        if ($env:AI_MATE_CRT) {
            foreach ($dll in 'msvcp140.dll','msvcp140_1.dll','vcruntime140.dll','vcruntime140_1.dll') {
                Copy-Item -LiteralPath "$env:AI_MATE_CRT\$dll" -Destination $package
            }
        }
        Copy-Item -LiteralPath "$PSScriptRoot\voices\LICENSE" -Destination "$package\voices"
        Get-ChildItem -LiteralPath "$PSScriptRoot\voices" -File -Filter '*.json' |
            Where-Object BaseName -Match '^(?:[FM][1-5]|mita|sleepy_mita|P12)$' |
            Copy-Item -Destination "$package\voices"
        foreach ($voice in 'mita.json','sleepy_mita.json','P12.json') {
            if (!(Test-Path -LiteralPath "$package\voices\$voice" -PathType Leaf)) {
                throw "Missing shared voice: $voice"
            }
        }
    }
    New-Item -ItemType Directory -Force -Path "$package\desktop\widgets\custom" | Out-Null
    Copy-Item -LiteralPath "$desktop\background" -Destination "$package\desktop" -Recurse
    if ($spec.Features -contains 'widgets') {
        Get-ChildItem "$desktop\widgets" -File -Filter '*.js' | Copy-Item -Destination "$package\desktop\widgets"
    }
    foreach ($item in 'mate-desktop.exe', 'WebView2Loader.dll') {
        Copy-Item -LiteralPath (Join-Path $bin $item) -Destination $package
    }

    Write-Host '[3/3] Checking client and editor before packaging'
    if ($full) {
        foreach ($item in 'scene.json','config.json','engine.json','sdk\python\frame.py','sdk\python\ai_mate.py','runtime\python\python.exe','mods','assets') {
            if (!(Test-Path -LiteralPath (Join-Path $engine $item))) { throw "Missing editor component: $item" }
        }
        $config = Get-Content -LiteralPath "$engine\engine.json" -Raw -Encoding UTF8 | ConvertFrom-Json
        if ($config.api -eq $false) { throw 'VRM-editor/engine.json disables the local client API.' }
    }
    $report = & "$package\mate-desktop.exe" --modules | ConvertFrom-Json
    if ($LASTEXITCODE -or $report.speech -ne ($spec.Workers -contains 'mate-tts') -or
        $report.memory -ne ($spec.Workers -contains 'mate-memory') -or
        $report.assistant -ne ($spec.Features -contains 'assistant') -or
        $report.windows -ne ($spec.Features -contains 'windows') -or
        $report.widgets -ne ($spec.Features -contains 'widgets') -or
        $report.sqlite -ne ($spec.Features -contains 'sqlite') -or
        $report.documents -ne ($spec.Features -contains 'documents') -or
        $report.portraits -ne ($spec.Features -contains 'portraits')) {
        throw "Unexpected modules in $Edition build"
    }
    $reply = '{"method":"status"}' | & "$package\mate-desktop.exe" --core | Out-String
    if ($LASTEXITCODE -ne 0 -or ($reply | ConvertFrom-Json).result -ne 'ready') {
        throw 'Client core failed its startup check.'
    }
    if ($full) {
        & "$engine\ai-mate.exe" --project $engine --validate | Out-Host
        if ($LASTEXITCODE -ne 0) { throw 'Editor validation failed.' }
    }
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
