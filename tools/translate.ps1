# Applies exact text replacements from a list: each line "file¦old¦new" (file relative
# to app/). Every occurrence is replaced; lines that match nothing are reported.
#   powershell -ExecutionPolicy Bypass -File tools\translate.ps1 target\tr\model.tsv
param([Parameter(Mandatory)][string]$List)
$ErrorActionPreference = 'Stop'
$app = Split-Path $PSScriptRoot -Parent
$utf8 = New-Object System.Text.UTF8Encoding($false)
$lines = [IO.File]::ReadAllLines((Resolve-Path (Join-Path $app $List)), $utf8)
$files = @{}
$miss = 0; $done = 0
foreach ($ln in $lines) {
    if (-not $ln.Trim() -or $ln.StartsWith('#')) { continue }
    $p = $ln.Split([char]0xA6)
    if ($p.Count -ne 3) { Write-Output "BAD LINE: $ln"; $miss++; continue }
    $f = Join-Path $app $p[0]
    if (-not $files.ContainsKey($f)) { $files[$f] = [IO.File]::ReadAllText($f, $utf8) }
    $t = $files[$f]
    $n = ([regex]::Matches($t, [regex]::Escape($p[1]))).Count
    if ($n -eq 0) { Write-Output "NOT FOUND [$($p[0])]: $($p[1])"; $miss++; continue }
    $files[$f] = $t.Replace($p[1], $p[2])
    $done += $n
}
foreach ($f in $files.Keys) { [IO.File]::WriteAllText($f, $files[$f], $utf8) }
"replaced $done, not found $miss"
