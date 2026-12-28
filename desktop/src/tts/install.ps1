[Console]::OutputEncoding = [Text.UTF8Encoding]::new()
$ErrorActionPreference = 'Stop'
$root = Join-Path $env:LOCALAPPDATA 'AI Mate\tts\supertonic-3'
$source = 'https://huggingface.co/Supertone/supertonic-3/resolve/3cadd1ee6394adea1bd021217a0e650ede09a323'
function Get-VoiceFile($Url, $Relative, $Hash) {
    $file = if ($Relative.StartsWith('voice_styles/')) {
        Join-Path $env:MATE_VOICES (Split-Path -Leaf $Relative)
    } else { Join-Path $root $Relative }
    if ((Test-Path -LiteralPath $file) -and (Get-FileHash -LiteralPath $file).Hash -eq $Hash) { return }
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $file) | Out-Null
    $pending = "$file.part"
    & "$env:SystemRoot\System32\curl.exe" --disable --fail --silent --show-error --location --proto '=https' --retry 2 --connect-timeout 20 --max-time 1200 --output $pending $Url
    if ($LASTEXITCODE -or (Get-FileHash -LiteralPath $pending).Hash -ne $Hash) { throw "Download failed: $Relative" }
    Move-Item -LiteralPath $pending -Destination $file -Force
}
$runtime = 'onnxruntime-win-x64-1.23.2'
$dll = Join-Path $root "$runtime\lib\onnxruntime.dll"
if (!(Test-Path -LiteralPath $dll) -or (Get-FileHash -LiteralPath $dll).Hash -ne $env:MATE_ORT_HASH) {
    Get-VoiceFile "https://github.com/microsoft/onnxruntime/releases/download/v1.23.2/$runtime.zip" "$runtime.zip" '0B38DF9AF21834E41E73D602D90DB5CB06DBD1CA618948B8F1D66D607AC9F3CD'
    # Keep notices and CPU binaries only. Debug symbols alone take over 370 MB.
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $archive = Join-Path $root "$runtime.zip"
    $zip = [IO.Compression.ZipFile]::OpenRead($archive)
    try {
        New-Item -ItemType Directory -Force -Path (Split-Path -Parent $dll) | Out-Null
        foreach ($name in 'LICENSE','ThirdPartyNotices.txt','lib/onnxruntime_providers_shared.dll','lib/onnxruntime.dll') {
            $entry = $zip.GetEntry("$runtime/$name")
            $dest = Join-Path $root "$runtime/$name"
            [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, "$dest.part", $true)
            Move-Item -LiteralPath "$dest.part" -Destination $dest -Force
        }
    } finally { $zip.Dispose() }
    Remove-Item -LiteralPath $archive
}
foreach ($line in ($env:MATE_VOICE_FILES -split '\r?\n')) {
    if (!$line) { continue }
    $hash, $relative = $line -split ' ', 2
    Get-VoiceFile "$source/$relative" $relative $hash
}
