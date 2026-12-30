# Windows integration test. Use only a locally built, trusted application ZIP.
param([string]$Archive, [ValidateSet('Lite','Standard','Full')][string]$Edition='Full')
$suffix = if ($Edition -eq 'Full') { '' } else { "-$Edition" }
if (!$Archive) { $Archive = "$PSScriptRoot\..\dist\AI-Mate-Windows-x64$suffix.zip" }
$ErrorActionPreference = 'Stop'
$tools = (Resolve-Path "$PSScriptRoot\..\tools\update").Path
. "$tools\version-format.ps1"
$order = '0.1.3','0.1.4','0.1.4-Hotfix','0.1.4-Hotfix.2','0.1.4-Hotfix.10','0.1.5'
for ($i=1; $i -lt $order.Count; $i++) {
    if ((Compare-MateVersion $order[$i-1] $order[$i]) -ge 0) { throw 'Incorrect release order' }
}
foreach ($invalid in '01.2.3','65536.0.0','1.2.3-','1.2.3-beta.01','1.2.3-../test') {
    if (Test-MateVersion $invalid) { throw "Accepted $invalid" }
}

$parentDir = (Resolve-Path "$PSScriptRoot\..").Path
$test = Join-Path $parentDir ('.tools\update-' + [guid]::NewGuid().ToString('N'))
$app = "$test\AI Mate"
$local = $env:LOCALAPPDATA
$zip = (Resolve-Path -LiteralPath $Archive).Path
$rsa = New-Object Security.Cryptography.RSACryptoServiceProvider
$rsa.PersistKeyInCsp = $false
try {
    New-Item -ItemType Directory -Path "$app\voices","$app\VRM-editor\mods" -Force | Out-Null
    $env:LOCALAPPDATA = $test
    'local' | Set-Content "$app\voices\mine.json"
    'saved' | Set-Content "$app\VRM-editor\mods\marker.txt"
    'old' | Set-Content "$app\version.txt"
    $channel = @{repository='test/mate'}
    if ($suffix) { $channel.edition = $Edition }
    $channel | ConvertTo-Json | Set-Content "$app\channel.json" -Encoding ascii
    Copy-Item "$tools\version-format.ps1" $app
    $rsa.ToXmlString($false) | Set-Content "$app\public.xml" -Encoding ascii
    $hash = (Get-FileHash -LiteralPath $zip).Hash
    $sig = $rsa.SignData([Text.Encoding]::UTF8.GetBytes("test/mate$suffix|0.1.4-Hotfix|$hash"),'SHA256')
    @{version='0.1.4-Hotfix';sha256=$hash;signature=[Convert]::ToBase64String($sig);size=(Get-Item $zip).Length} |
        ConvertTo-Json | Set-Content "$test\latest.json" -Encoding ascii
    $zip | Set-Content "$test\source.txt" -Encoding UTF8
    # Replace network and client process boundaries in the disposable copy only.
    $transport = @'
    if ($tag) {
        Copy-Item -LiteralPath (Get-Content "$env:LOCALAPPDATA\source.txt" -Encoding UTF8) -Destination $target
    } else {
        Copy-Item "$env:LOCALAPPDATA\latest.json" $target
    }
    return
'@
    $source = [IO.File]::ReadAllText("$tools\update.ps1")
    # Simulate a process still exiting after the first INSTALL command.
    $busyOnce = 'if (!$script:retried) { $script:retried = $true; return $true }'
    $source.Replace('    $info = New-Object Diagnostics.ProcessStartInfo',$transport).
        Replace('function Test-EngineRunning {',"function Test-EngineRunning { $busyOnce").
        Replace('if (!$parent.WaitForExit(15000))','if ($false)').
        Replace('Start-Process @params','Write-Output "RESTART"') |
        Set-Content "$app\update.ps1" -Encoding UTF8
    function Invoke-TestUpdate($action, $current) {
        $out = $action | powershell.exe -NoProfile -ExecutionPolicy Bypass -File "$app\update.ps1" $PID $current
        if (Test-Path "$test\AI-Mate-update.log") { throw (Get-Content "$test\AI-Mate-update.log" -Raw) }
        if (Get-ChildItem -LiteralPath $test -Filter '.mate-*') { throw 'Unexpected folder beside installation' }
        return $out -join ' '
    }
    if ((Invoke-TestUpdate CANCEL '0.1.4-Hotfix') -ne 'CURRENT') { throw 'Same version offered again' }
    $first = Invoke-TestUpdate CANCEL '0.1.4'
    if ($first -notmatch 'DOWNLOAD .* READY' -or !(Test-Path "$app\.updates\AI-Mate-Windows-x64$suffix.zip")) { throw $first }
    Remove-Item -LiteralPath "$test\source.txt"
    $retry = Invoke-TestUpdate @('INSTALL','INSTALL') '0.1.4'
    if ($retry -match 'DOWNLOAD' -or $retry -notmatch 'READY .* READY OVERLAY INSTALL RESTART') { throw $retry }
    $expected = @('voices\mine.json','VRM-editor\mods\marker.txt','mate-desktop.exe')
    if ($Edition -ne 'Lite') { $expected += 'mate-memory.exe' }
    if ($Edition -eq 'Full') { $expected += 'mate-tts.exe' }
    foreach ($path in $expected) {
        if (!(Test-Path -LiteralPath "$app\$path")) { throw "Missing $path" }
    }
    if (!(Get-ChildItem "$app\.updates" -Directory -Filter '*.previous')) { throw 'No backup' }
    Write-Output 'Version, signature, ZIP reuse, installation, backup and data migration passed'
} finally {
    $env:LOCALAPPDATA = $local
    $rsa.Dispose()
    if ((Test-Path -LiteralPath $test) -and (Resolve-Path -LiteralPath $test).Path -eq $test -and
        (Split-Path -Parent $test) -eq "$parentDir\.tools") {
        Remove-Item -LiteralPath $test -Recurse -Force
    }
}
