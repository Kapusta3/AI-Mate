# Compile on a clean Windows machine after the three application ZIPs exist.
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$dist = Join-Path $root 'dist'
. "$root/tools/update/version-format.ps1"
$version = (Read-MateRelease "$root/version.txt").Version
$iscc = Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'Inno Setup 6\ISCC.exe'
if (!(Test-Path $iscc)) { $iscc = (Get-Command ISCC.exe).Source }
$work = Join-Path $env:TEMP ("mate-" + [guid]::NewGuid())
New-Item -ItemType Directory -Path $work | Out-Null
& curl.exe -fsSL --retry 3 --max-time 900 'https://go.microsoft.com/fwlink/?linkid=2124701' -o "$work\WebView2.exe"
if ($LASTEXITCODE -or (Get-Item "$work\WebView2.exe").Length -lt 100MB) { throw 'Expected offline WebView2 Runtime x64' }
$signature = Get-AuthenticodeSignature "$work\WebView2.exe"
if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Subject -notmatch 'CN=Microsoft Corporation,') { throw 'Invalid WebView2 signature' }

foreach ($edition in 'Lite','Standard','Full') {
    $suffix = if ($edition -eq 'Full') { '' } else { "-$edition" }
    $bundle = Join-Path $work $edition
    [IO.Compression.ZipFile]::ExtractToDirectory("$dist\AI-Mate-Windows-x64$suffix.zip", $bundle)
    $app = "$bundle\AI Mate"
    if ((Get-Content "$app\channel.json" -Raw | ConvertFrom-Json).edition -cne $edition) { throw 'Wrong update channel' }
    Copy-Item "$work\WebView2.exe" $bundle
    if ($edition -eq 'Full') {
        # The worker downloads only pinned files and validates their SHA-256 hashes.
        $old = $env:LOCALAPPDATA
        try {
            $env:LOCALAPPDATA = "$bundle\profile"
            $result = & "$app\mate-tts.exe" --install | ConvertFrom-Json
            if ($LASTEXITCODE -or $result.Ok -ne $true) { throw "TTS failed: $($result.Err)" }
            Move-Item -LiteralPath "$bundle\profile\AI Mate\tts\supertonic-3" -Destination "$bundle\tts"
        } finally { $env:LOCALAPPDATA = $old }
    }
    & $iscc /Qp "/O$dist" "/DEdition=$edition" "/DMateVersion=$version" "/DBundle=$bundle" "$PSScriptRoot\setup.iss"
    if ($LASTEXITCODE) { throw "ISCC failed for $edition" }
    $setup = Get-Item "$dist\AI-Mate-$edition-Setup.exe"
    if ($setup.Length -lt (Get-Item "$work\WebView2.exe").Length) { throw "Incomplete setup for $edition" }
}
