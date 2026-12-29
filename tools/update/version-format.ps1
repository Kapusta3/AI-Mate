# A suffix denotes a follow-up to the same numeric release, e.g. 0.1.4-Hotfix.2.
function Test-MateVersion([string]$Value) {
    if ($Value.Length -gt 80 -or $Value -cnotmatch '\A(?:0|[1-9][0-9]{0,4})(?:\.(?:0|[1-9][0-9]{0,4})){2}(?:-[A-Za-z][A-Za-z0-9-]*(?:\.(?:0|[1-9][0-9]*|[A-Za-z][A-Za-z0-9-]*))*)?\z') {
        return $false
    }
    foreach ($number in $Value.Split('-')[0].Split('.')) {
        if ([int]$number -gt 65535) { return $false }
    }
    return $true
}

function Read-MateRelease([string]$Path) {
    $lines = [IO.File]::ReadAllLines($Path)
    $number = ([string]$lines[0]).Trim()
    if (!(Test-MateVersion $number)) { throw 'Expected X.Y.Z or X.Y.Z-Hotfix on line 1 of version.txt (numbers 0-65535).' }
    $message = ($lines | Select-Object -Skip 1) -join [Environment]::NewLine
    if (!$message.Trim()) { $message = "Release AI Mate v$number" }
    return [pscustomobject]@{Version=$number; Message=$message.Trim()}
}

function Compare-MateVersion([string]$Left, [string]$Right) {
    if (!(Test-MateVersion $Left) -or !(Test-MateVersion $Right)) { throw 'Invalid version' }
    $a = $Left -split '-', 2
    $b = $Right -split '-', 2
    $order = ([version]$a[0]).CompareTo([version]$b[0])
    if ($order) { return $order }
    # Compare digit runs numerically, including Hotfix2 vs Hotfix10.
    $x = [regex]::Matches([string]$a[1], '[0-9]+|[^0-9]+')
    $y = [regex]::Matches([string]$b[1], '[0-9]+|[^0-9]+')
    for ($i=0; $i -lt [Math]::Min($x.Count,$y.Count); $i++) {
        $u = $x[$i].Value
        $v = $y[$i].Value
        if ($u -match '^[0-9]' -and $v -match '^[0-9]' -and $u.Length -ne $v.Length) {
            return $u.Length.CompareTo($v.Length)
        }
        $order = [StringComparer]::OrdinalIgnoreCase.Compare($u,$v)
        if ($order) { return $order }
    }
    return $x.Count.CompareTo($y.Count)
}
