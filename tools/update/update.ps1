param([int]$ParentId, [version]$Current, [switch]$Autostart)
$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot
$channel = Get-Content -Raw -LiteralPath "$root\channel.json" | ConvertFrom-Json
$repo = $channel.repository
if ($repo -notmatch '^[\w-]+/[\w.-]+$') { return }
$stage = Join-Path (Split-Path $root) ('.mate-' + [guid]::NewGuid().ToString('N'))
$backup = "$stage.previous"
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
    foreach ($name in 'scene.json','config.json','engine.json','editor-settings.json') {
        if (Test-Path -LiteralPath "$root\VRM-editor\$name") {
            Copy-Item -LiteralPath "$root\VRM-editor\$name" -Destination "$next\VRM-editor" -Force
        }
    }
}

try {
    $parent = Get-Process -Id $ParentId
    [void][IO.Directory]::CreateDirectory($stage)
    Download-Asset '' latest.json 6
    $manifest = Get-Content -Raw -LiteralPath "$stage\latest.json" | ConvertFrom-Json
    $version = $manifest.version
    if ($version -notmatch '^\d+\.\d+\.\d+$') { throw 'Invalid version' }
    if ([version]$version -le $Current) { [Console]::WriteLine('CURRENT'); return }
    $hash = $manifest.sha256
    $rsa = New-Object Security.Cryptography.RSACryptoServiceProvider
    $rsa.FromXmlString([IO.File]::ReadAllText("$root\public.xml"))
    $bytes = [Text.Encoding]::UTF8.GetBytes("$repo|$version|$hash")
    if (!$rsa.VerifyData($bytes, 'SHA256', [Convert]::FromBase64String($manifest.signature))) {
        throw 'Invalid release signature'
    }
    $file = 'AI-Mate-Windows-x64.zip'
    $size = [long]$manifest.size
    [Console]::WriteLine("DOWNLOAD $version 0 $size")
    Download-Asset "v$version" $file 300
    [Console]::WriteLine("VERIFY $version")
    if ((Get-FileHash -LiteralPath "$stage\$file").Hash -ne $hash) { throw 'Invalid archive hash' }
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    [IO.Compression.ZipFile]::ExtractToDirectory("$stage\$file", $stage)
    if (!(Test-Path -LiteralPath "$next\mate-desktop.exe")) { throw 'Incomplete release' }
    [Console]::WriteLine("READY $version")
    if ([Console]::ReadLine() -cne 'INSTALL') { return }
    if (Get-Process -Name ai-mate -ErrorAction SilentlyContinue | Where-Object Path -eq "$root\VRM-editor\ai-mate.exe") { [Console]::WriteLine("EDITOR"); return }
    Preserve-Data
    $reply = '{"method":"status"}' | & "$next\mate-desktop.exe" --core | Out-String
    if ($LASTEXITCODE -or ($reply | ConvertFrom-Json).result -ne 'ready') { throw 'Core check failed' }
    & "$next\VRM-editor\ai-mate.exe" --project "$next\VRM-editor" --validate | Out-Null
    if ($LASTEXITCODE) { throw 'Editor check failed' }

    [Console]::WriteLine('INSTALL')
    if (!$parent.WaitForExit(15000)) { throw 'Client still running' }
    $install = $true
    [IO.Directory]::Move($root, $backup)
    try {
        [IO.Directory]::Move($next, $root)
    } catch {
        [IO.Directory]::Move($backup, $root)
        throw
    }
} catch {
    Add-Content -LiteralPath "$env:LOCALAPPDATA\AI-Mate-update.log" -Value "$(Get-Date -Format s) $_"
} finally {
    if ($install) {
        $env:AI_MATE_RESTART = '1'
        $params = @{FilePath="$root\mate-desktop.exe";WorkingDirectory=$root}
        if ($Autostart) { $params.ArgumentList = '--autostart' }
        Start-Process @params
    }
    if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Recurse -Force }
}
