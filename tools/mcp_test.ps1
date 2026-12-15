# End-to-end test of the MCP tools: starts a test VideoPizza (example show, own data folder so the
# VideoPizza you have open is not touched), drives it through videopizza-mcp.exe, prints each answer.
$ErrorActionPreference = "Stop"
$app = Join-Path $PSScriptRoot "..\target\release"
$data = Join-Path $env:TEMP "vp-mcp-test"
New-Item -ItemType Directory -Force (Join-Path $data "VideoPizza") | Out-Null
if (Test-Path "$data\VideoPizza\remote.json") { Set-Content "$data\VideoPizza\remote.json" "" }

$si = New-Object System.Diagnostics.ProcessStartInfo (Join-Path $app "videopizza.exe")
$si.Arguments = '--screenshot "' + (Join-Path $app "mcp_after.png") + '"'
$si.UseShellExecute = $false
$si.EnvironmentVariables["APPDATA"] = $data
$si.EnvironmentVariables["PALCO_MCP_WIN"] = "0"
$si.EnvironmentVariables["PALCO_SHOT_FRAME"] = "900"
$vp = [System.Diagnostics.Process]::Start($si)
for ($i = 0; $i -lt 80; $i++) {
    Start-Sleep -Milliseconds 250
    if ((Test-Path "$data\VideoPizza\remote.json") -and (Get-Content "$data\VideoPizza\remote.json" -Raw) -match "port") { break }
}

$mi = New-Object System.Diagnostics.ProcessStartInfo (Join-Path $app "videopizza-mcp.exe")
$mi.UseShellExecute = $false
$mi.RedirectStandardInput = $true
$mi.RedirectStandardOutput = $true
$mi.EnvironmentVariables["APPDATA"] = $data
$mcp = [System.Diagnostics.Process]::Start($mi)
$script:n = 0
function Call($name, $a) {
    $script:n++
    $req = @{ jsonrpc = "2.0"; id = $script:n; method = "tools/call"; params = @{ name = $name; arguments = $a } } | ConvertTo-Json -Depth 10 -Compress
    $mcp.StandardInput.WriteLine($req); $mcp.StandardInput.Flush()
    $r = $mcp.StandardOutput.ReadLine() | ConvertFrom-Json
    $txt = [string]$r.result.content[0].text
    $txt = $txt -replace "\s+", " "
    if ($txt.Length -gt 330) { $txt = $txt.Substring(0, 330) + "..." }
    $err = if ($r.result.isError) { "ERRORE" } else { "ok" }
    "== $name [$err]: $txt"
}
$mcp.StandardInput.WriteLine('{"jsonrpc":"2.0","id":0,"method":"tools/list"}'); $mcp.StandardInput.Flush()
$tl = $mcp.StandardOutput.ReadLine() | ConvertFrom-Json
"tools: $($tl.result.tools.Count)"

Call "add_screen" @{ name = "LED test"; offset = @(8, 2, 0); rotation = @(0, -30, 0); size = @(3, 2); resolution = @(960, 640); add_to_virtual_output = "new" }
Call "update_screen" @{ screen = "LED test"; kind = "projection"; master_fade = 0.5 }
Call "update_screen" @{ screen = "LED test"; colore = 1 }
Call "update_screen" @{ screen = "LED test"; kind = "led"; master_fade = 1 }
Call "set_layer_screens" @{ layer = "Video barre"; screens = @("LED test") }
Call "get_layer" @{ layer = "Video barre" }
Call "set_layer_screens" @{ layer = "Video barre"; add = "LED centrale" }
Call "set_layer_screens" @{ layer = "Chevron"; screens = "all" }
Call "add_projector" @{ name = "Proj test"; offset = @(8, 6, 6); render_mode = "Beam" }
Call "list_projectors" @{}
Call "add_virtual_output" @{ name = "Uscita test"; screens = @("LED test", "LED centrale") }
Call "get_virtual_output" @{ virtual_output = "Uscita test" }
Call "update_region" @{ virtual_output = "Uscita test"; region = 0; rotation = 1; opacity = 0.8 }
Call "add_region" @{ virtual_output = "Uscita test"; projector = "Proj test" }
Call "delete_region" @{ virtual_output = "Uscita test"; region = 2 }
Call "update_layer" @{ layer = "Chevron"; row = 0; length_beats = 20 }
Call "set_keyframe" @{ layer = "Chevron"; key = "opacity"; bar = "5.1"; value = 0.2 }
Call "set_keyframe" @{ layer = "Chevron"; key = "opacity"; bar = "8.1"; value = 1 }
Call "list_keyframes" @{ layer = "Chevron" }
Call "add_track" @{ name = "Traccia MCP"; bpm = 128; open = $false }
Call "update_track" @{ track = "Traccia MCP"; opacity = 0.5 }
Call "add_cue" @{ bar = "3.1"; note = "Entra LED test"; section = $true; at_end = "Ripeti" }
Call "list_cues" @{}
Call "update_show" @{ master_brightness = 0.9 }
Call "get_show_data" @{ path = "stage.floor_size" }
Call "set_show_data" @{ path = "stage.people"; value = 12 }
Call "set_show_data" @{ path = "stage.people"; value = "tanti" }
Call "delete_track" @{ track = "Traccia MCP" }
Call "undo" @{}
Call "get_show_data" @{ path = "tracks.2.name" }
Call "delete_projector" @{ projector = "Proj test" }
Call "list_screens" @{}

$mcp.StandardInput.Close()
$mcp.WaitForExit(3000) | Out-Null
$vp.WaitForExit(60000) | Out-Null
"app exit: $($vp.HasExited)"
