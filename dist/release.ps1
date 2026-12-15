# Builds the release zip from target\release: VideoPizza.exe, videopizza-mcp.exe, FFmpeg, guide,
# readme, licence, icon, example show and test media. Used by .github/workflows/release.yml.
#   powershell -ExecutionPolicy Bypass -File dist\release.ps1 -Version v0.2.0 [-FfmpegDir <folder with ffmpeg.exe>] [-Out <folder>]
# Without -FfmpegDir, FFmpeg (release essentials, GPL) is downloaded from gyan.dev.
param([Parameter(Mandatory)][string]$Version, [string]$FfmpegDir, [string]$Out)
$ErrorActionPreference = 'Stop'
$app = Split-Path $PSScriptRoot -Parent
if (-not $Out) { $Out = Join-Path $app 'target\release-zip' }
New-Item -ItemType Directory -Force $Out | Out-Null
$d = Join-Path $Out "VideoPizza-$Version"
if (Test-Path $d) { throw "already exists: $d" }
$media = Join-Path $d 'Test media'
New-Item -ItemType Directory -Force $d, $media | Out-Null

$rel = Join-Path $app 'target\release'
Copy-Item (Join-Path $rel 'videopizza.exe') (Join-Path $d 'VideoPizza.exe')
Copy-Item (Join-Path $rel 'videopizza-mcp.exe') $d
Copy-Item (Join-Path $app 'guide\VideoPizza Guide.pdf'), (Join-Path $app 'LICENSE'), (Join-Path $app 'README.md') $d
Copy-Item (Join-Path $app 'assets\videopizza.ico') (Join-Path $d 'VideoPizza.ico')
Copy-Item (Join-Path $PSScriptRoot 'READ-ME-FIRST.txt') $d
# test media, with English names
foreach ($m in @(@('video-prova.mp4', 'test-video.mp4'), @('immagine.png', 'picture.png'), @('musica.mp3', 'music.mp3'), @('tono.wav', 'tone.wav'))) {
    Copy-Item (Join-Path $app "test-media\$($m[0])") (Join-Path $media $m[1])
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
if (Test-Path $lic) { Copy-Item $lic (Join-Path $d 'FFmpeg-LICENSE.txt') } else { Write-Warning "FFmpeg licence not found in $lic" }

# the example show (built-in content only)
$example = Join-Path $d 'Example.videopizza'
Start-Process -Wait -FilePath (Join-Path $d 'VideoPizza.exe') -ArgumentList '--save-demo', "`"$example`""
if (-not (Test-Path $example)) { throw 'Example.videopizza was not made' }

$zipOut = "$d.zip"
Compress-Archive -Path (Join-Path $d '*') -DestinationPath $zipOut -CompressionLevel Optimal
Get-ChildItem $d -Recurse -File | ForEach-Object { '{0,12:N0}  {1}' -f $_.Length, $_.FullName.Substring($d.Length + 1) }
'zip: {0:N0} bytes  {1}' -f (Get-Item $zipOut).Length, $zipOut
if ($env:GITHUB_ENV) { "ZIP=$zipOut" | Out-File -Append -Encoding utf8 $env:GITHUB_ENV }
