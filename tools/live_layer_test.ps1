# Pictures of the live/NDI layer menus and of an Ingresso NDI layer receiving our own NDI output.
$ErrorActionPreference = 'Continue'
$exe = Join-Path $PSScriptRoot '..\target\release\videopizza.exe'
$out = Join-Path $PSScriptRoot '..\target\vp-live-test'
New-Item -ItemType Directory -Force $out | Out-Null

$env:PALCO_GUIDE_MENU = '1'
& $exe --screenshot (Join-Path $out 'menu.png') | Out-Null
Remove-Item Env:PALCO_GUIDE_MENU

$env:PALCO_TEST_LIVE = 'ndi'
$env:PALCO_SHOT_FRAME = '700'
& $exe --screenshot (Join-Path $out 'ndi.png') | Out-Null
Remove-Item Env:PALCO_TEST_LIVE
Remove-Item Env:PALCO_SHOT_FRAME

Get-ChildItem $out | Format-Table Name, Length
$src = Join-Path $env:TEMP 'vp-ndi-sources.txt'
if (Test-Path $src) { 'sorgenti NDI:'; Get-Content $src }
