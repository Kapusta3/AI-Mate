$ErrorActionPreference = 'Stop'
$base = "$env:LOCALAPPDATA\ai-mate-build"
New-Item -ItemType Directory -Force $base,.tools/trunk | Out-Null
function Fetch-Tool($url,$hash,$path) {
    Invoke-WebRequest $url -OutFile $path
    if ((Get-FileHash $path).Hash -ne $hash) { throw "Invalid checksum for $url" }
}
Fetch-Tool 'https://www.python.org/ftp/python/3.13.9/python-3.13.9-embed-amd64.zip' '91D828C2DA3A029B41699E918674A0CB379C02CF20DAB9C501306885F837402A' .tools/python.zip
Expand-Archive .tools/python.zip "$base\python"
Fetch-Tool 'https://github.com/trunk-rs/trunk/releases/download/v0.21.14/trunk-x86_64-pc-windows-msvc.zip' 'CD6AC15B9DAFF0365E5695036791EF2CE3C63F61C014F5A8C532363266E4569C' .tools/trunk.zip
Expand-Archive .tools/trunk.zip .tools/trunk
Fetch-Tool 'https://github.com/wasm-bindgen/wasm-bindgen/releases/download/0.2.131/wasm-bindgen-0.2.131-x86_64-pc-windows-msvc.tar.gz' '35616827D8492F35AACA103A83EF0FE8A8F6B09B0F3996B892A79B80E5AEBAE2' .tools/bindgen.tar.gz
tar -xzf .tools/bindgen.tar.gz -C .tools/trunk --strip-components=1
if ($LASTEXITCODE) { throw 'Cannot extract wasm-bindgen' }

$toolchain = 'stable-x86_64-pc-windows-gnu'
rustup toolchain install $toolchain --profile minimal --target wasm32-unknown-unknown
if ($LASTEXITCODE) { throw 'Rust setup failed' }
$env:RUSTUP_TOOLCHAIN = $toolchain
$gcc = (Get-Command gcc.exe).Source
if ((& $gcc -dumpmachine) -notmatch 'x86_64-w64-mingw32') { throw 'Expected MinGW x64' }
$links = @{
    mingw64 = Split-Path (Split-Path $gcc)
    rustup = rustup show home
    cargo = Split-Path (Split-Path (Get-Command rustup.exe).Source)
}
foreach ($entry in $links.GetEnumerator()) {
    New-Item -ItemType Junction -Path "$base\$($entry.Key)" -Target $entry.Value | Out-Null
}
# App-local VC runtime for the embedded Python and ONNX Runtime in Full.
$vswhere = Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'Microsoft Visual Studio/Installer/vswhere.exe'
$vs = & $vswhere -latest -products '*' -property installationPath
$env:AI_MATE_CRT = (Get-Item "$vs/VC/Redist/MSVC/*/x64/Microsoft.VC143.CRT" | Sort-Object FullName -Descending | Select-Object -First 1).FullName
if (!$env:AI_MATE_CRT) { throw 'VC runtime not found' }
foreach ($edition in 'Lite','Standard','Full') {
    ./build.ps1 -Edition $edition
}
