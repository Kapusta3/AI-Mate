# Inspect production dependencies only. Tests may use SQLite to prepare a fixture.
$ErrorActionPreference = 'Stop'
Push-Location (Split-Path $PSScriptRoot)
try {
    function Test-MateDependencies([string]$Package, [string[]]$Features, [string[]]$Forbidden) {
        $options = @('--locked','-p',$Package,'--no-default-features','-e','normal','--prefix','none','--format','{p}')
        if ($Features.Count) { $options += @('--features', ($Features -join ',')) }
        $tree = cargo tree @options
        if ($LASTEXITCODE) { throw "Cannot inspect $Package" }
        $found = $tree | ForEach-Object { ($_ -split ' ',2)[0] } |
            Where-Object { $_ -in $Forbidden } | Sort-Object -Unique
        if ($found) { throw "$Package [$Features] unexpectedly depends on $found" }
    }

    $workers = @('mate-memory','rust-stemmers','rmp-serde','petgraph','mate-tts','ort','rodio')
    $sqlite = @('rusqlite','libsqlite3-sys')
    Test-MateDependencies 'ai-mate-core' @('documents') ($workers + $sqlite + 'mate-storage' + 'tauri')
    Test-MateDependencies 'mate-storage' @() $sqlite
    $optional = @('mate-assistant','mate-windows','mate-widgets','scraper','fasteval','chrono-tz','clipboard-win')
    Test-MateDependencies 'mate-desktop' @() ($workers + $sqlite + $optional + 'pdf-extract' + 'gltf')
    Test-MateDependencies 'mate-desktop' @('assistant') ($workers + $sqlite + 'mate-widgets' + 'mate-windows')
    Test-MateDependencies 'mate-desktop' @('windows','widgets') ($workers + $sqlite + 'mate-assistant')
    Test-MateDependencies 'mate-assistant' @() @('mate-windows','mate-widgets','tauri','rusqlite')
    Test-MateDependencies 'mate-windows' @() @('mate-assistant','mate-widgets','tauri')
    Test-MateDependencies 'mate-widgets' @() @('mate-windows','mate-assistant','mate-storage','tauri')
    Test-MateDependencies 'mate-desktop' @('sqlite') ($workers + 'pdf-extract' + 'gltf')
    Test-MateDependencies 'mate-desktop' @('sqlite','documents','portraits','assistant','windows','widgets') $workers
    Write-Output 'Module dependency checks passed'
} finally {
    Pop-Location
}
