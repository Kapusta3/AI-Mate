# Model files are cached in the workspace and packaged alongside the EXE.
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$assets = Join-Path $root 'assets\memory'
$files = @{
    'pq.bin' = '53D2F93177888BDB5E15600EE41B12E7AA6AC2A4B696277E7FC23F15106D8235'
    'vocab.bin' = 'A248840ACEC4AE85CB0DBC626FBF63FFDF57DFD1AE2AFF10BD5B01EBF0D1DFFA'
}
function Test-MemoryVectors($folder) {
    foreach ($name in $files.Keys) {
        $path = Join-Path $folder $name
        if (!(Test-Path -LiteralPath $path) -or (Get-FileHash -LiteralPath $path).Hash -ne $files[$name]) { return $false }
    }
    return $true
}
if (Test-MemoryVectors $assets) { return }
$work = Join-Path $assets ([guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Force -Path $work | Out-Null
try {
    $tar = Join-Path $work 'navec.tar'
    & curl.exe -fsSL --retry 2 --max-time 180 -o $tar 'https://storage.yandexcloud.net/natasha-navec/packs/navec_hudlit_v1_12B_500K_300d_100q.tar'
    if ($LASTEXITCODE -or (Get-FileHash -LiteralPath $tar).Hash -ne '0A89EC8198D0AE9EE3BBB31BBF2C0115BF033E56A337B74D6CA1FE5623165446') { throw 'Navec download or checksum failed' }
    & tar.exe -xf $tar -C $work vocab.bin pq.bin
    if ($LASTEXITCODE -or !(Test-MemoryVectors $work)) { throw 'Navec extraction failed' }
    foreach ($name in $files.Keys) { Move-Item -LiteralPath (Join-Path $work $name) -Destination (Join-Path $assets $name) -Force }
} finally {
    foreach ($name in 'navec.tar','vocab.bin','pq.bin') {
        Remove-Item -LiteralPath (Join-Path $work $name) -Force -ErrorAction SilentlyContinue
    }
    Remove-Item -LiteralPath $work -Force
}
