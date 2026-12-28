$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$version = [IO.File]::ReadAllText("$root/version.txt").Trim()
if ($version -notmatch '^(0|[1-9][0-9]{0,4})\.(0|[1-9][0-9]{0,4})\.(0|[1-9][0-9]{0,4})$' -or
    ($version.Split('.') | Where-Object { [int]$_ -gt 65535 })) {
    throw 'Invalid version.txt. Expected X.Y.Z, e.g. 0.1.3 (each number 0-65535).'
}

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

$packages = @{ 'desktop' = 'mate-desktop'; 'desktop/ui' = 'mate-ui'; 'VRM-editor' = 'ai-mate' }
foreach ($dir in $packages.Keys) {
    $name = $packages[$dir]
    $field = '(?m)(^name = "' + $name + '"\r?\nversion = ")\d+\.\d+\.\d+(?=")'
    Set-VersionField "$dir/Cargo.toml" $field $version
    Set-VersionField "$dir/Cargo.lock" $field $version
}
Set-VersionField 'desktop/tauri.conf.json' '(?m)(^\s*"version"\s*:\s*")\d+\.\d+\.\d+(?=")' $version
Set-VersionField 'VRM-editor/windows.rc' '(?m)(^(?:FILE|PRODUCT)VERSION +)\d+,\d+,\d+,\d+' ($version.Replace('.', ',') + ',0') 2
Set-VersionField 'VRM-editor/windows.rc' '(VALUE "(?:File|Product)Version", ")\d+\.\d+\.\d+(?=")' $version 2
foreach ($path in $changes.Keys) { [IO.File]::WriteAllText($path, $changes[$path], $utf8) }
Write-Host "AI Mate $version"
