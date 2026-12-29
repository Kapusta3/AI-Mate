$ErrorActionPreference = 'Stop'
. "$PSScriptRoot/version-format.ps1"
$version = (Read-MateRelease "$PSScriptRoot/../../version.txt").Version
if ((Get-Content desktop/tauri.conf.json -Raw | ConvertFrom-Json).version -cne $version -or
    !(Select-String -Path desktop/Cargo.toml -SimpleMatch -Pattern "version = `"$version`"" -Quiet)) {
    throw 'Check desktop version'
}
$hash = (Get-FileHash dist/AI-Mate-Windows-x64.zip).Hash
$rsa = [Security.Cryptography.RSA]::Create()
$rsa.FromXmlString($env:RELEASE_KEY)
if ($rsa.ToXmlString($false) -cne (Get-Content tools/update/public.xml -Raw).Trim()) { throw 'Unexpected signing key' }
$bytes = [Text.Encoding]::UTF8.GetBytes("$env:GITHUB_REPOSITORY|$version|$hash")
$sig = $rsa.SignData($bytes, [Security.Cryptography.HashAlgorithmName]::SHA256, [Security.Cryptography.RSASignaturePadding]::Pkcs1)
@{ version=$version; size=(Get-Item dist/AI-Mate-Windows-x64.zip).Length; sha256=$hash; signature=[Convert]::ToBase64String($sig) } |
    ConvertTo-Json | Set-Content dist/latest.json -Encoding ascii
