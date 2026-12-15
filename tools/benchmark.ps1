# Benchmark: VideoPizza with 1, 2, 4, 8 video layers playing together on a 3840x2160 LED screen,
# H.264 and HAP, drawn on the graphics card or on the processor (PALCO_CPU). Each run warms up
# 5 s, then measures 10 s (the PALCO_STRESS load test). Results go to target\bench\results.csv
# and results.md, with this computer's graphics card, processor and memory.
#   powershell -ExecutionPolicy Bypass -File tools\benchmark.ps1 -H264 <file.mp4> -Hap <a.mov;b.mov;...>
#   or -HapFolder <folder> to use every .mov in it (default: Desktop\VIDEO PIZZA\HAP).
param([string]$H264, [string]$Hap, [string]$HapFolder, [string]$Exe)
$HapFolder = $HapFolder.Trim('"')
if (-not $Hap -and -not $HapFolder) { $HapFolder = Join-Path ([Environment]::GetFolderPath('Desktop')) 'VIDEO PIZZA\HAP' }
if ($HapFolder) { $Hap = ((Get-ChildItem $HapFolder -Filter *.mov | Sort-Object Name).FullName) -join ';' }
$ErrorActionPreference = 'Stop'
$app = Split-Path $PSScriptRoot -Parent
if (-not $Exe) { $Exe = Join-Path $app 'target\release\videopizza.exe' }
$out = Join-Path $app 'target\bench'
New-Item -ItemType Directory -Force $out | Out-Null
$Exe = (Resolve-Path $Exe).Path
"program: $Exe"

$ffprobe = (Get-Command ffprobe -ErrorAction SilentlyContinue).Source
function Describe($f) {
    if (-not $ffprobe) { return '' }
    $s = & $ffprobe -v error -select_streams v:0 -show_entries stream=codec_name,width,height,r_frame_rate -of csv=p=0 $f
    $p = "$s".Split(',')
    $rate = $p[3].Split('/')
    $fps = if ($rate.Count -eq 2 -and [double]$rate[1] -gt 0) { [math]::Round([double]$rate[0] / [double]$rate[1], 2) } else { $p[3] }
    "{0} {1}x{2} {3} fps" -f $p[0], $p[1], $p[2], $fps
}

$runs = @()
foreach ($n in 1, 2, 4, 8) { $runs += , @('H.264', $H264, $n, 'gpu') }
foreach ($n in 1, 2, 4, 8) { $runs += , @('HAP', $Hap, $n, 'gpu') }
foreach ($n in 1, 2, 4) { $runs += , @('H.264', $H264, $n, 'cpu') }
foreach ($n in 1, 2, 4) { $runs += , @('HAP', $Hap, $n, 'cpu') }

$rows = @()
foreach ($r in $runs) {
    $codec, $files, $n, $where = $r
    $rep = Join-Path $out ("{0}-{1}-{2}.txt" -f ($codec -replace '\W', ''), $where, $n)
    $started = Get-Date
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $Exe
    $psi.WorkingDirectory = $app
    $psi.UseShellExecute = $false
    foreach ($k in @($psi.EnvironmentVariables.Keys)) { if ($k -like 'PALCO_*') { $psi.EnvironmentVariables.Remove($k) } }
    $psi.EnvironmentVariables['PALCO_STRESS'] = $files
    $psi.EnvironmentVariables['PALCO_STRESS_LAYERS'] = "$n"
    $psi.EnvironmentVariables['PALCO_STRESS_REPORT'] = $rep
    $psi.EnvironmentVariables['PALCO_VIEW'] = 'stage'
    if ($where -eq 'cpu') { $psi.EnvironmentVariables['PALCO_CPU'] = '1' }
    $p = [System.Diagnostics.Process]::Start($psi)
    if (-not $p.WaitForExit(90000)) { $p.Kill() }
    Start-Sleep -Seconds 2
    $fps = $up = $ready = $long = $ms = ''
    if ((Test-Path $rep) -and (Get-Item $rep).LastWriteTime -gt $started) {
        $t = Get-Content $rep -Raw
        if ($t -match 'mean fps: ([\d.]+)') { $fps = $Matches[1] }
        if ($t -match 'per second \(all layers\): ([\d.]+)') { $up = $Matches[1] }
        $tt = Get-Content "$rep.tempi" -Raw
        if ($tt -match 'ready in time: (\d+) of (\d+)') { $ready = if ([int]$Matches[2] -gt 0) { [math]::Round(100.0 * [int]$Matches[1] / [int]$Matches[2], 1) } else { '' } }
        if ($tt -match 'long frames \(>1.5 refresh\): (\d+) of (\d+)') { $long = [math]::Round(100.0 * [int]$Matches[1] / [math]::Max(1, [int]$Matches[2]), 1) }
        if ($tt -match 'total ([\d.]+)') { $ms = $Matches[1] }
    }
    $row = [pscustomobject]@{ codec = $codec; drawing = $(if ($where -eq 'gpu') { 'graphics card' } else { 'processor' }); layers = $n; fps = $fps; video_frames_per_s = $up; frames_ready_pct = $ready; long_frames_pct = $long; ms_per_frame = $ms }
    $rows += $row
    "{0,-6} {1,-13} {2} layers: {3} fps, {4} video frames/s, ready {5} %, long {6} %" -f $row.codec, $row.drawing, $n, $fps, $up, $ready, $long
}
$rows | Export-Csv (Join-Path $out 'results.csv') -NoTypeInformation -Encoding utf8

$gpu = ((Get-CimInstance Win32_VideoController).Name) -join ' + '
$cpu = (Get-CimInstance Win32_Processor).Name.Trim()
$ram = [math]::Round((Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory / 1GB)
$disp = Get-CimInstance Win32_VideoController | Where-Object { $_.CurrentRefreshRate } | Select-Object -First 1
$md = @("Computer: $((Get-CimInstance Win32_ComputerSystem).Model), $cpu, $gpu, $ram GB RAM, display $($disp.CurrentHorizontalResolution)x$($disp.CurrentVerticalResolution) $($disp.CurrentRefreshRate) Hz", '')
$md += "H.264 file: $(Describe ($H264.Split(';')[0]))"
$md += "HAP files: $(($Hap.Split(';') | Where-Object { $_ } | ForEach-Object { Describe $_ } | Select-Object -Unique) -join '; ')"
$md += ''
$md += '| Video | Drawing | Layers | Output fps | Video frames/s on the card | Decoded frames on time |'
$md += '|---|---|---:|---:|---:|---:|'
foreach ($r in $rows) {
    $up = if ($r.drawing -eq 'graphics card') { $r.video_frames_per_s } else { '-' }
    $ok = if ("$($r.frames_ready_pct)" -ne '') { "$($r.frames_ready_pct) %" } else { '-' }
    $md += "| $($r.codec) | $($r.drawing) | $($r.layers) | $($r.fps) | $up | $ok |"
}
$md | Set-Content (Join-Path $out 'results.md') -Encoding utf8
$md
