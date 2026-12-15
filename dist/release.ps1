# Builds the release zip from target\release: VideoPizza.exe, videopizza-mcp.exe, FFmpeg, guide,
# readme, licence, icon, example show and test media. Used by .github/workflows/release.yml.
#   powershell -ExecutionPolicy Bypass -File dist\release.ps1 -Version v0.2.0 [-FfmpegDir <cartella con ffmpeg.exe>] [-Out <cartella>]
# Without -FfmpegDir, FFmpeg (release essentials, GPL) is downloaded from gyan.dev.
param([Parameter(Mandatory)][string]$Version, [string]$FfmpegDir, [string]$Out)
$ErrorActionPreference = 'Stop'
$app = Split-Path $PSScriptRoot -Parent
if (-not $Out) { $Out = Join-Path $app 'target\release-zip' }
New-Item -ItemType Directory -Force $Out | Out-Null
$d = Join-Path $Out "VideoPizza-$Version"
if (Test-Path $d) { throw "esiste già: $d" }
New-Item -ItemType Directory -Force $d, (Join-Path $d 'Media di prova') | Out-Null

$rel = Join-Path $app 'target\release'
Copy-Item (Join-Path $rel 'videopizza.exe') (Join-Path $d 'VideoPizza.exe')
Copy-Item (Join-Path $rel 'videopizza-mcp.exe') $d
Copy-Item (Join-Path $app 'guide\Guida VideoPizza.pdf'), (Join-Path $app 'LICENSE'), (Join-Path $app 'README.md') $d
Copy-Item (Join-Path $app 'assets\videopizza.ico') (Join-Path $d 'VideoPizza.ico')
Copy-Item (Join-Path $PSScriptRoot 'LEGGIMI-amico.txt') (Join-Path $d 'LEGGIMI.txt')
foreach ($m in 'video-prova.mp4', 'immagine.png', 'musica.mp3', 'tono.wav') {
    Copy-Item (Join-Path $app "test-media\$m") (Join-Path $d 'Media di prova')
}

# FFmpeg beside the program, to read video and sound
if (-not $FfmpegDir) {
    $zip = Join-Path $Out 'ffmpeg.zip'
    Invoke-WebRequest 'https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip' -OutFile $zip
    Expand-Archive $zip (Join-Path $Out 'ffmpeg') -Force
    $FfmpegDir = (Get-ChildItem (Join-Path $Out 'ffmpeg') -Recurse -Filter ffmpeg.exe | Select-Object -First 1).DirectoryName
}
Copy-Item (Join-Path $FfmpegDir 'ffmpeg.exe'), (Join-Path $FfmpegDir 'ffprobe.exe') $d
$lic = Join-Path (Split-Path $FfmpegDir -Parent) 'LICENSE'
if (Test-Path $lic) { Copy-Item $lic (Join-Path $d 'FFmpeg-LICENZA.txt') } else { Write-Warning "licenza di FFmpeg non trovata in $lic" }

# the example show (built-in content only)
Start-Process -Wait -FilePath (Join-Path $d 'VideoPizza.exe') -ArgumentList '--save-demo', "`"$(Join-Path $d 'Esempio.videopizza')`""
if (-not (Test-Path (Join-Path $d 'Esempio.videopizza'))) { throw 'Esempio.videopizza non creato' }

$zipOut = "$d.zip"
Compress-Archive -Path (Join-Path $d '*') -DestinationPath $zipOut -CompressionLevel Optimal
Get-ChildItem $d -Recurse -File | ForEach-Object { '{0,12:N0}  {1}' -f $_.Length, $_.FullName.Substring($d.Length + 1) }
'zip: {0:N0} byte  {1}' -f (Get-Item $zipOut).Length, $zipOut
if ($env:GITHUB_ENV) { "ZIP=$zipOut" | Out-File -Append -Encoding utf8 $env:GITHUB_ENV }
