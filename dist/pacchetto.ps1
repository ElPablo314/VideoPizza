# Builds the folder to give VideoPizza to someone else, and a zip of it.
#   powershell -ExecutionPolicy Bypass -File dist\pacchetto.ps1 -Dest "<cartella>"
param([string]$Dest, [string]$FfmpegDir)
$app = Split-Path $PSScriptRoot -Parent
$rel = Join-Path $app "target\release"
if (-not $FfmpegDir) {
    $ff = Get-ChildItem "$env:LOCALAPPDATA\Microsoft\WinGet\Packages" -Recurse -Filter ffmpeg.exe -ErrorAction SilentlyContinue | Select-Object -First 1
    $FfmpegDir = Split-Path $ff.FullName -Parent
}
New-Item -ItemType Directory -Force $Dest | Out-Null
New-Item -ItemType Directory -Force (Join-Path $Dest "Media di prova") | Out-Null
Copy-Item (Join-Path $rel "videopizza.exe") (Join-Path $Dest "VideoPizza.exe") -Force
Copy-Item (Join-Path $rel "videopizza-mcp.exe") $Dest -Force
Copy-Item (Join-Path $FfmpegDir "ffmpeg.exe"), (Join-Path $FfmpegDir "ffprobe.exe") $Dest -Force
Copy-Item (Join-Path (Split-Path $FfmpegDir -Parent) "LICENSE") (Join-Path $Dest "FFmpeg-LICENZA.txt") -Force
Copy-Item (Join-Path $app "guide\Guida VideoPizza.pdf") $Dest -Force
Copy-Item (Join-Path $app "guide\img\icona.png") $Dest -Force
Copy-Item (Join-Path $app "assets\videopizza.ico") (Join-Path $Dest "VideoPizza.ico") -Force
Copy-Item (Join-Path $PSScriptRoot "LEGGIMI-amico.txt") (Join-Path $Dest "LEGGIMI.txt") -Force
foreach ($m in "video-prova.mp4", "immagine.png", "musica.mp3", "tono.wav") {
    Copy-Item (Join-Path $app "test-media\$m") (Join-Path $Dest "Media di prova") -Force
}
# the example show (built-in content only)
$p = Start-Process -PassThru -Wait -FilePath (Join-Path $Dest "VideoPizza.exe") -ArgumentList "--save-demo", "`"$(Join-Path $Dest 'Esempio.videopizza')`""
Get-ChildItem $Dest -Recurse -File | ForEach-Object { "{0,12:N0}  {1}" -f $_.Length, $_.FullName.Substring($Dest.Length + 1) }
$zip = "$Dest.zip"
if (Test-Path $zip) { Rename-Item $zip ("{0}-vecchio-{1}.zip" -f [IO.Path]::GetFileNameWithoutExtension($zip), (Get-Date -Format HHmmss)) }
Compress-Archive -Path (Join-Path $Dest "*") -DestinationPath $zip -CompressionLevel Optimal
"zip: {0:N0} byte  {1}" -f (Get-Item $zip).Length, $zip
