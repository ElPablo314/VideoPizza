# Local try of dist\release.ps1 with the FFmpeg installed by winget (no download).
$ErrorActionPreference = 'Stop'
$app = Split-Path $PSScriptRoot -Parent
$ff = Get-ChildItem "$env:LOCALAPPDATA\Microsoft\WinGet\Packages" -Recurse -Filter ffmpeg.exe -ErrorAction SilentlyContinue | Select-Object -First 1
$out = Join-Path $app 'target\release-zip'
$v = 'prova-locale-' + (Get-Date -Format 'HHmmss')
& (Join-Path $app 'dist\release.ps1') -Version $v -FfmpegDir $ff.DirectoryName -Out $out
