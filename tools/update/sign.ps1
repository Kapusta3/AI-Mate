$ErrorActionPreference = 'Stop'
. "$PSScriptRoot/version-format.ps1"
$version = (Read-MateRelease "$PSScriptRoot/../../version.txt").Version
if ((Get-Content desktop/tauri.conf.json -Raw | ConvertFrom-Json).version -cne $version -or
    !(Select-String -Path desktop/Cargo.toml -SimpleMatch -Pattern "version = `"$version`"" -Quiet)) {
    throw 'Check desktop version'
}
$rsa = [Security.Cryptography.RSA]::Create()
$rsa.FromXmlString($env:RELEASE_KEY)
if ($rsa.ToXmlString($false) -cne (Get-Content tools/update/public.xml -Raw).Trim()) { throw 'Unexpected signing key' }
foreach ($suffix in '','-Lite','-Standard') {
$path = "dist/AI-Mate-Windows-x64$suffix.zip"
$hash = (Get-FileHash $path).Hash
$bytes = [Text.Encoding]::UTF8.GetBytes("${env:GITHUB_REPOSITORY}$suffix|$version|$hash")
$sig = $rsa.SignData($bytes, [Security.Cryptography.HashAlgorithmName]::SHA256, [Security.Cryptography.RSASignaturePadding]::Pkcs1)
@{ version=$version; size=(Get-Item $path).Length; sha256=$hash; signature=[Convert]::ToBase64String($sig) } |
    ConvertTo-Json | Set-Content "dist/latest$suffix.json" -Encoding ascii
}
