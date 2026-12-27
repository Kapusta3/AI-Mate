$ErrorActionPreference = 'Stop'
Set-Location -LiteralPath (Split-Path $PSScriptRoot)
$repo = 'https://github.com/Kapusta3/AI-Mate'
$env:PATH += ";$env:LOCALAPPDATA\Programs\MinGit\cmd"

function Invoke-ReleaseGit {
    & git.exe @args
    if ($LASTEXITCODE) { throw "Команда git $($args[0]) завершилась с ошибкой." }
}

function Send-Release([string]$version) {
    Write-Host "Отправляю версию $version в main..."
    Invoke-ReleaseGit push origin HEAD:refs/heads/main
    Write-Host "Версия $version отправлена. GitHub Actions соберёт и опубликует релиз." -ForegroundColor Green
    Write-Host "Сборка: $repo/actions"
    Write-Host "После публикации: $repo/releases/tag/v$version"
}

try {
    if ((Invoke-ReleaseGit branch --show-current) -ne 'main') {
        throw 'Для выпуска переключитесь на ветку main.'
    }
    if ((Invoke-ReleaseGit remote get-url --push origin) -notin @($repo, "$repo.git", 'git@github.com:Kapusta3/AI-Mate.git')) {
        throw 'Проверьте адрес origin. Ожидается Kapusta3/AI-Mate.'
    }
    $gitDir = Invoke-ReleaseGit rev-parse --absolute-git-dir
    $lock = [IO.File]::Open("$gitDir/ai-mate-release.lock", 'OpenOrCreate', 'ReadWrite', 'None')
    foreach ($state in 'MERGE_HEAD','CHERRY_PICK_HEAD','REVERT_HEAD','rebase-merge','rebase-apply') {
        if (Test-Path -LiteralPath "$gitDir/$state") { throw 'Сначала завершите текущую операцию Git.' }
    }
    Write-Host 'Проверяю main на GitHub...'
    Invoke-ReleaseGit fetch origin main
    $remote = Invoke-ReleaseGit rev-parse FETCH_HEAD
    $head = Invoke-ReleaseGit rev-parse HEAD
    if ((Invoke-ReleaseGit merge-base $remote $head) -ne $remote) {
        throw 'В main на GitHub есть новые изменения. Сначала синхронизируйте ветку.'
    }

    $patterns = [ordered]@{
        'desktop/tauri.conf.json' = '(?m)^\s*"version"\s*:\s*"(?<v>\d+\.\d+\.\d+)"'
        'desktop/Cargo.toml' = '(?m)^\[package\]\r?\nname = "mate-desktop"\r?\nversion = "(?<v>\d+\.\d+\.\d+)"'
        'desktop/Cargo.lock' = '(?m)^\[\[package\]\]\r?\nname = "mate-desktop"\r?\nversion = "(?<v>\d+\.\d+\.\d+)"'
    }
    $original = @{}
    $updated = @{}
    $utf8 = [Text.UTF8Encoding]::new($false, $true)
    foreach ($file in $patterns.Keys) {
        $original[$file] = $utf8.GetString([IO.File]::ReadAllBytes("$PWD/$file"))
        $hits = [regex]::Matches($original[$file], $patterns[$file])
        if ($hits.Count -ne 1) { throw "Не удалось определить версию в $file." }
        $v = $hits[0].Groups['v']
        if (!$current) {
            $current = [version]$v.Value
            $next = "$($current.Major).$($current.Minor).$($current.Build + 1)"
        }
        if ($v.Value -cne $current.ToString()) { throw "Версии не совпадают. Проверьте $file." }
        $updated[$file] = $original[$file].Remove($v.Index, $v.Length).Insert($v.Index, $next)
    }

    # Retry a failed push without creating another version.
    if ($remote -ne $head -and (Invoke-ReleaseGit log -1 --format=%s) -eq "Release AI Mate v$current") {
        Send-Release $current
        if (Invoke-ReleaseGit status --porcelain) { Write-Host 'Для новых изменений запустите release.bat ещё раз.' }
        return
    }
    Write-Host "AI Mate $current -> $next"
    Invoke-ReleaseGit add -A
    try {
        foreach ($file in $patterns.Keys) { [IO.File]::WriteAllText("$PWD/$file", $updated[$file], $utf8) }
        Invoke-ReleaseGit add -- @($patterns.Keys)
        Invoke-ReleaseGit commit -m "Release AI Mate v$next"
    } catch {
        if ((Invoke-ReleaseGit rev-parse HEAD) -eq $head) {
            foreach ($file in $patterns.Keys) { [IO.File]::WriteAllText("$PWD/$file", $original[$file], $utf8) }
            Invoke-ReleaseGit add -- @($patterns.Keys)
        }
        throw
    }
    Send-Release $next
} catch {
    Write-Host "Ошибка: $_" -ForegroundColor Red
    exit 1
} finally {
    if ($lock) { $lock.Dispose() }
}
