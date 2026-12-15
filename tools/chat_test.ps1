# Real test of "Chat con Claude": a test VideoPizza (example show, own data folder) sends one
# message to Claude Code at start and takes a screenshot later, showing the answer.
param([string]$Message = "How many screens are on the stage? Then set the master fade of the Right LED to 0.5", [int]$Frame = 12000, [switch]$Files)
if ($Files) { $Message = "Put the videos of the test-media folder one after another on the timeline; the folder is in$((Resolve-Path (Join-Path $PSScriptRoot '..\test-media')).Path)" }
$app = Join-Path $PSScriptRoot "..\target\release"
$data = Join-Path $env:TEMP "vp-chat-test"
if (-not (Test-Path $data)) { New-Item -ItemType Directory $data | Out-Null }
$si = New-Object System.Diagnostics.ProcessStartInfo (Join-Path $app "videopizza.exe")
$si.Arguments = '--screenshot "' + (Join-Path $app "chat_test.png") + '"'
$si.UseShellExecute = $false
$si.EnvironmentVariables["APPDATA"] = $data
$si.EnvironmentVariables["PALCO_CHAT"] = $Message
$si.EnvironmentVariables["PALCO_SHOT_FRAME"] = "$Frame"
$p = [System.Diagnostics.Process]::Start($si)
$p.WaitForExit(240000) | Out-Null
"exited: $($p.HasExited)"
$t = Join-Path $data "VideoPizza\chat\transcript.txt"
if (Test-Path $t) { Get-Content $t | Select-Object -Last 40 }
