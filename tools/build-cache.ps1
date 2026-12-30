# Keep the compiler cache separate from the runnable files in the checkout.
function Get-MateBuildRoot {
    if (Test-Path -LiteralPath 'D:\' -PathType Container) { return 'D:\AI-Mate-Build' }
    return (Join-Path $env:LOCALAPPDATA 'ai-mate-build\cache')
}

function Invoke-MateBuild([scriptblock]$Build) {
    $cache = Get-MateBuildRoot
    $target = Join-Path $cache 'target'
    $scratch = Join-Path $cache ('tmp\' + [guid]::NewGuid().ToString('N'))
    $old = $env:CARGO_HOME, $env:CARGO_TARGET_DIR, $env:CARGO_INCREMENTAL, $env:TEMP, $env:TMP
    New-Item -ItemType Directory -Path $scratch -Force | Out-Null
    try {
        $env:CARGO_HOME = Join-Path $cache 'cargo'
        $env:CARGO_TARGET_DIR = $target
        $env:CARGO_INCREMENTAL = '0'
        $env:TEMP = $env:TMP = $scratch
        # Cargo's own cleaner checks its cache tag and takes the build lock.
        if (Test-Path -LiteralPath "$target\CACHEDIR.TAG") {
            $limit = 10
            if ($env:AI_MATE_CACHE_GIB -match '^[1-9][0-9]{0,3}$') { $limit = [int]$env:AI_MATE_CACHE_GIB }
            $bytes = 0L
            foreach ($file in ([IO.DirectoryInfo]$target).EnumerateFiles('*', 'AllDirectories')) {
                $bytes += $file.Length
                if ($bytes -gt ($limit * 1GB)) {
                    Write-Host "Cleaning compiler cache over $limit GiB: $target"
                    cargo clean --target-dir $target
                    if ($LASTEXITCODE) { throw 'Cargo cache cleanup failed' }
                    break
                }
            }
        }
        & $Build
    } finally {
        $env:CARGO_HOME, $env:CARGO_TARGET_DIR, $env:CARGO_INCREMENTAL, $env:TEMP, $env:TMP = $old
        if ((Resolve-Path -LiteralPath $scratch).Path -eq $scratch -and
            (Split-Path -Parent $scratch) -eq (Join-Path $cache 'tmp')) {
            Remove-Item -LiteralPath $scratch -Recurse -Force
        }
    }
}
