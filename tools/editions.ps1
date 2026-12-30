# The same configuration drives Cargo, staging and the packaged smoke check.
function Get-MateEdition([ValidateSet('Session','Lite','Standard','Full')][string]$Edition, [string[]]$Without = @()) {
    $modules = @('assistant','windows','widgets')
    $features = @($modules | Where-Object { $_ -notin $Without })
    $excluded = @($modules | Where-Object { $_ -in $Without })
    $folder = if ($excluded.Count) { "$Edition-without-$($excluded -join '-')" } elseif ($Edition -ne 'Full') { $Edition }
    $workers = @()
    if ($Edition -ne 'Session') { $features += 'sqlite' }
    if ($Edition -in 'Standard','Full') {
        $features += 'documents'
        $workers += 'mate-memory'
    }
    if ($Edition -eq 'Full') {
        $features += 'portraits'
        $workers += 'mate-tts'
    }
    [pscustomobject]@{
        Folder = $folder
        Features = $features
        Workers = $workers
        Editor = $Edition -eq 'Full'
    }
}
