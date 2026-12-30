param([int]$ParentId, [string]$Current, [switch]$Autostart)
$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot
. "$root\version-format.ps1"
$channel = Get-Content -Raw -LiteralPath "$root\channel.json" | ConvertFrom-Json
$repo = $channel.repository
$edition = if ($channel.edition) { $channel.edition } else { 'Full' }
if ($edition -cnotin 'Full','Lite','Standard') { throw 'Unknown edition' }
$suffix = if ($edition -eq 'Full') { '' } else { "-$edition" }
if ($repo -notmatch '^[\w-]+/[\w.-]+$') { return }
$cache = Join-Path $root '.updates'
$id = [guid]::NewGuid().ToString('N')
$stage = Join-Path $cache $id
$backup = Join-Path (Split-Path $root) ".mate-$id.previous"
$next = "$stage\AI Mate"
$install = $false

function Download-Asset($tag, $file, $seconds) {
    $path = if ($tag) { "download/$tag" } else { 'latest/download' }
    $url = "https://github.com/$repo/releases/$path/$file"
    $target = "$stage\$file"
    $info = New-Object Diagnostics.ProcessStartInfo
    $info.FileName = "$env:SystemRoot\System32\curl.exe"
    $info.UseShellExecute = $false
    $info.CreateNoWindow = $true
    $info.Arguments = '-q --fail --silent --location --proto =https --connect-timeout 5 --max-time {0} --output "{1}" "{2}"' -f $seconds,$target,$url
    $curl = [Diagnostics.Process]::Start($info)
    try {
        while (!$curl.WaitForExit(350)) {
            if ($parent.HasExited) { $curl.Kill(); $curl.WaitForExit(); throw 'Client closed' }
            if ($tag -and (Test-Path -LiteralPath $target)) {
                $count = (Get-Item -LiteralPath $target).Length
                [Console]::WriteLine("DOWNLOAD $version $count $size")
            }
        }
        if ($curl.ExitCode) { throw "Cannot fetch $file (curl $($curl.ExitCode))" }
    } finally { $curl.Dispose() }

}

function Test-EngineRunning {
    # Editor and overlay share an executable. Allow time for process teardown.
    $engine = Get-Process -Name ai-mate -ErrorAction SilentlyContinue |
        Where-Object Path -eq "$root\VRM-editor\ai-mate.exe"
    foreach ($process in $engine) {
        if (!$process.WaitForExit(5000)) { return $true }
    }
    return $false
}

function Preserve-Data {
    foreach ($path in 'assets','voices','desktop\background','desktop\widgets\custom','VRM-editor\assets','VRM-editor\mods') {
        if (Test-Path -LiteralPath "$root\$path") {
            & "$env:SystemRoot\System32\robocopy.exe" "$root\$path" "$next\$path" /E /XJ /R:0 /W:0 /IS /IT > $null
            if ($LASTEXITCODE -ge 8) { throw "Cannot preserve $path" }
        }
    }
    if (Test-Path -LiteralPath "$root\assets\background") {
        & "$env:SystemRoot\System32\robocopy.exe" "$root\assets\background" "$next\desktop\background" /E /XJ /R:0 /W:0 /XC /XN /XO > $null
        if ($LASTEXITCODE -ge 8) { throw 'Cannot migrate backgrounds' }
    }
    if ($edition -ne 'Full') { return }
    foreach ($name in 'scene.json','config.json','engine.json','editor-settings.json') {
        if (Test-Path -LiteralPath "$root\VRM-editor\$name") {
            Copy-Item -LiteralPath "$root\VRM-editor\$name" -Destination "$next\VRM-editor" -Force
        }
    }
}

try {
    $parent = Get-Process -Id $ParentId
    [void][IO.Directory]::CreateDirectory($stage)
    Download-Asset '' "latest$suffix.json" 6
    $manifest = Get-Content -Raw -LiteralPath "$stage\latest$suffix.json" | ConvertFrom-Json
    $version = [string]$manifest.version
    if ((Compare-MateVersion $version $Current) -le 0) { [Console]::WriteLine('CURRENT'); return }
    $hash = $manifest.sha256
    $rsa = New-Object Security.Cryptography.RSACryptoServiceProvider
    $rsa.FromXmlString([IO.File]::ReadAllText("$root\public.xml"))
    $bytes = [Text.Encoding]::UTF8.GetBytes("$repo$suffix|$version|$hash")
    if (!$rsa.VerifyData($bytes, 'SHA256', [Convert]::FromBase64String($manifest.signature))) {
        throw 'Invalid release signature'
    }
    $file = "AI-Mate-Windows-x64$suffix.zip"
    $size = [long]$manifest.size
    $archive = Join-Path $cache $file
    [Console]::WriteLine("VERIFY $version")
    if (![IO.File]::Exists($archive) -or (Get-FileHash -LiteralPath $archive).Hash -ne $hash) {
        [Console]::WriteLine("DOWNLOAD $version 0 $size")
        Download-Asset "v$version" $file 300
        [Console]::WriteLine("VERIFY $version")
        if ((Get-FileHash -LiteralPath "$stage\$file").Hash -ne $hash) { throw 'Invalid archive hash' }
        if ([IO.File]::Exists($archive)) { [IO.File]::Delete($archive) }
        [IO.File]::Move("$stage\$file", $archive)
    }
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    [IO.Compression.ZipFile]::ExtractToDirectory($archive, $stage)
    if (!(Test-Path -LiteralPath "$next\mate-desktop.exe")) { throw 'Incomplete release' }
    [Console]::WriteLine("READY $version")
    while ($true) {
        if ([Console]::ReadLine() -cne 'INSTALL') { return }
        if (!(Test-EngineRunning)) { break }
        [Console]::WriteLine('READY OVERLAY')
    }
    Preserve-Data
    $reply = '{"method":"status"}' | & "$next\mate-desktop.exe" --core | Out-String
    if ($LASTEXITCODE -or ($reply | ConvertFrom-Json).result -ne 'ready') { throw "Core check failed: exit=$LASTEXITCODE reply=$reply" }
    if ($edition -eq 'Full') {
        & "$next\VRM-editor\ai-mate.exe" --project "$next\VRM-editor" --validate | Out-Null
        if ($LASTEXITCODE) { throw 'Editor check failed' }
    }

    [Console]::WriteLine('INSTALL')
    if (!$parent.WaitForExit(15000)) { throw 'Client still running' }
    $install = $true
    [IO.Directory]::Move($root, $backup)
    try {
        # The staged tree moved along with the old installation.
        [IO.Directory]::Move("$backup\.updates\$id\AI Mate", $root)
    } catch {
        [IO.Directory]::Move($backup, $root)
        throw
    }
    [IO.Directory]::Move("$backup\.updates", $cache)
    [IO.File]::Delete($archive)
    [IO.Directory]::Move($backup, "$cache\$id.previous")
} catch {
    Add-Content -LiteralPath "$env:LOCALAPPDATA\AI-Mate-update.log" -Value "$(Get-Date -Format s) $_"
} finally {
    if ($install) {
        $env:AI_MATE_RESTART = '1'
        $params = @{FilePath="$root\mate-desktop.exe";WorkingDirectory=$root}
        if ($Autostart) { $params.ArgumentList = '--autostart' }
        Start-Process @params
    }
    if ((Test-Path -LiteralPath $stage) -and (Resolve-Path -LiteralPath $stage).Path -eq "$root\.updates\$id") {
        Remove-Item -LiteralPath $stage -Recurse -Force
    }
}
