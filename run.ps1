$ErrorActionPreference = 'Stop'
& "$PSScriptRoot\build.ps1" -Development
$previous = $env:AI_MATE_PROJECT
try {
    $env:AI_MATE_PROJECT = Join-Path $PSScriptRoot 'VRM-editor'
    Start-Process -FilePath "$PSScriptRoot\desktop\target\debug\mate-desktop.exe" -WorkingDirectory $PSScriptRoot
} finally {
    $env:AI_MATE_PROJECT = $previous
}
