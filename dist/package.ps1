# Builds the folder to give VideoPizza to someone else, and a zip of it.
#   powershell -ExecutionPolicy Bypass -File dist\package.ps1 -Dest "<folder>"
param([string]$Dest, [string]$FfmpegDir)
$app = Split-Path $PSScriptRoot -Parent
$rel = Join-Path $app "target\release"
if (-not $FfmpegDir) {
    $ff = Get-ChildItem "$env:LOCALAPPDATA\Microsoft\WinGet\Packages" -Recurse -Filter ffmpeg.exe -ErrorAction SilentlyContinue | Select-Object -First 1
    $FfmpegDir = Split-Path $ff.FullName -Parent
}
$media = Join-Path $Dest "Test media"
New-Item -ItemType Directory -Force $Dest, $media | Out-Null
Copy-Item (Join-Path $rel "videopizza.exe") (Join-Path $Dest "VideoPizza.exe") -Force
Copy-Item (Join-Path $rel "videopizza-mcp.exe") $Dest -Force
Copy-Item (Join-Path $FfmpegDir "ffmpeg.exe"), (Join-Path $FfmpegDir "ffprobe.exe") $Dest -Force
Copy-Item (Join-Path (Split-Path $FfmpegDir -Parent) "LICENSE") (Join-Path $Dest "FFmpeg-LICENSE.txt") -Force
Copy-Item (Join-Path $app "guide\VideoPizza Guide.pdf") $Dest -Force
Copy-Item (Join-Path $app "assets\videopizza.ico") (Join-Path $Dest "VideoPizza.ico") -Force
Copy-Item (Join-Path $PSScriptRoot "READ-ME-FIRST.txt") $Dest -Force
foreach ($m in @(@("video-prova.mp4", "test-video.mp4"), @("immagine.png", "picture.png"), @("musica.mp3", "music.mp3"), @("tono.wav", "tone.wav"))) {
    Copy-Item (Join-Path $app "test-media\$($m[0])") (Join-Path $media $m[1]) -Force
}
# the example show (built-in content only)
$p = Start-Process -PassThru -Wait -FilePath (Join-Path $Dest "VideoPizza.exe") -ArgumentList "--save-demo", "`"$(Join-Path $Dest 'Example.videopizza')`""
Get-ChildItem $Dest -Recurse -File | ForEach-Object { "{0,12:N0}  {1}" -f $_.Length, $_.FullName.Substring($Dest.Length + 1) }
$zip = "$Dest.zip"
if (Test-Path $zip) { Rename-Item $zip ("{0}-old-{1}.zip" -f [IO.Path]::GetFileNameWithoutExtension($zip), (Get-Date -Format HHmmss)) }
Compress-Archive -Path (Join-Path $Dest "*") -DestinationPath $zip -CompressionLevel Optimal
"zip: {0:N0} bytes  {1}" -f (Get-Item $zip).Length, $zip
