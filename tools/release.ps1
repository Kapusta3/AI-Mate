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

    & "$PSScriptRoot\version.ps1"
    . "$PSScriptRoot\update\version-format.ps1"
    $release = Read-MateRelease "$PSScriptRoot\..\version.txt"
    $next = $release.Version
    $tags = Invoke-ReleaseGit ls-remote --tags --refs origin 'refs/tags/v*'
    foreach ($tag in $tags) {
        if ($tag -match 'refs/tags/v(.+)$' -and (Test-MateVersion $Matches[1]) -and (Compare-MateVersion $Matches[1] $next) -ge 0) {
            throw "Версия $next уже выпущена или устарела. Укажите номер выше $($Matches[1]) в version.txt."
        }
    }

    Invoke-ReleaseGit add -A
    if (Invoke-ReleaseGit diff --cached --name-only) {
        $messageFile = Join-Path $gitDir "mate-$([guid]::NewGuid()).txt"
        try {
            [IO.File]::WriteAllText($messageFile, $release.Message, [Text.UTF8Encoding]::new($false))
            Invoke-ReleaseGit commit -F $messageFile
        } finally {
            Remove-Item -LiteralPath $messageFile -ErrorAction SilentlyContinue
        }
    } elseif ($remote -eq $head) {
        throw 'Нет изменений для отправки. Проверьте сборку в GitHub Actions или измените version.txt.'
    }
    Send-Release $next
} catch {
    Write-Host "Ошибка: $_" -ForegroundColor Red
    exit 1
} finally {
    if ($lock) { $lock.Dispose() }
}
