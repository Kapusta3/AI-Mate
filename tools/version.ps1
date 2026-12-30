$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
. "$PSScriptRoot/update/version-format.ps1"
$version = (Read-MateRelease "$root/version.txt").Version
$quotedVersion = '\d+\.\d+\.\d+(?:-[A-Za-z0-9.-]+)?(?=")'

# Change only the application packages, never dependencies with the same version.
$utf8 = [Text.UTF8Encoding]::new($false, $true)
$changes = @{}
function Set-VersionField($file, $pattern, $value, $count = 1) {
    $path = Join-Path $root $file
    $text = if ($changes.ContainsKey($path)) { $changes[$path] } else {
        $utf8.GetString([IO.File]::ReadAllBytes($path))
    }
    if ([regex]::Matches($text, $pattern).Count -ne $count) { throw "Missing or ambiguous version in $file" }
    $updated = [regex]::Replace($text, $pattern, '${1}' + $value)
    if ($updated -cne $text) { $changes[$path] = $updated }
}

$packages = @{ 'modules/assistant' = 'mate-assistant'; 'modules/windows' = 'mate-windows'; 'modules/widgets' = 'mate-widgets'; 'desktop' = 'mate-desktop'; 'desktop/ui' = 'mate-ui'; 'core' = 'ai-mate-core'; 'shared/contracts' = 'mate-contracts'; 'shared/memory' = 'mate-memory-api'; 'modules/storage' = 'mate-storage'; 'modules/avatar' = 'mate-avatar'; 'modules/feeds' = 'mate-feeds' }
if (Test-Path "$root/modules/memory/Cargo.toml") { $packages['modules/memory'] = 'mate-memory' }
if (Test-Path "$root/modules/tts/Cargo.toml") { $packages['modules/tts'] = 'mate-tts' }
if (Test-Path "$root/VRM-editor/Cargo.toml") { $packages['VRM-editor'] = 'ai-mate' }
foreach ($dir in $packages.Keys) {
    $name = $packages[$dir]
    $field = '(?m)(^name = "' + $name + '"\r?\nversion = ")' + $quotedVersion
    Set-VersionField "$dir/Cargo.toml" $field $version
    if ($dir -in 'desktop/ui','VRM-editor') { $lock = "$dir/Cargo.lock" } else { $lock = "Cargo.lock" }
    Set-VersionField $lock $field $version
}
Set-VersionField 'desktop/tauri.conf.json' ('(?m)(^\s*"version"\s*:\s*")' + $quotedVersion) $version
if ($packages.ContainsKey('VRM-editor')) {
    Set-VersionField 'VRM-editor/windows.rc' '(?m)(^(?:FILE|PRODUCT)VERSION +)\d+,\d+,\d+,\d+' ($version.Split('-')[0].Replace('.', ',') + ',0') 2
    Set-VersionField 'VRM-editor/windows.rc' ('(VALUE "(?:File|Product)Version", ")' + $quotedVersion) $version 2
}
foreach ($path in $changes.Keys) { [IO.File]::WriteAllText($path, $changes[$path], $utf8) }
Write-Host "AI Mate $version"
