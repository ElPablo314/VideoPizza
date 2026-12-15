# Test of list_files / add_files through videopizza-mcp.exe on a test VideoPizza (own data folder).
$ErrorActionPreference = "Stop"
$app = Join-Path $PSScriptRoot "..\target\release"
$media = Resolve-Path (Join-Path $PSScriptRoot "..\test-media")
$data = Join-Path $env:TEMP "vp-files-test"
New-Item -ItemType Directory -Force (Join-Path $data "VideoPizza") | Out-Null
if (Test-Path "$data\VideoPizza\remote.json") { Set-Content "$data\VideoPizza\remote.json" "" }

$si = New-Object System.Diagnostics.ProcessStartInfo (Join-Path $app "videopizza.exe")
$si.Arguments = '--screenshot "' + (Join-Path $app "files_after.png") + '"'
$si.UseShellExecute = $false
$si.EnvironmentVariables["APPDATA"] = $data
$si.EnvironmentVariables["PALCO_SHOT_FRAME"] = "700"
$si.EnvironmentVariables["PALCO_MCP_WIN"] = "0"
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
    $txt = ([string]$r.result.content[0].text) -replace "\s+", " "
    if ($txt.Length -gt 600) { $txt = $txt.Substring(0, 600) + "..." }
    $err = if ($r.result.isError) { "ERROR" } else { "ok" }
    "== $name [$err]: $txt"
}
$mcp.StandardInput.WriteLine('{"jsonrpc":"2.0","id":0,"method":"tools/list"}'); $mcp.StandardInput.Flush()
$tl = $mcp.StandardOutput.ReadLine() | ConvertFrom-Json
"tools: $($tl.result.tools.Count)"
Call "list_files" @{}
Call "list_files" @{ folder = "$media"; with_duration = $true }
Call "list_files" @{ folder = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path; recursive = $true; filter = "prova"; kinds = "video" }
Call "list_files" @{ folder = "C:\folder-that-does-not-exist" }
Call "add_files" @{ folder = "$media"; layout = "sequence"; row = 0; start_beat = 0 }
Call "add_files" @{ files = @("C:\non-esiste.mp4") }
Call "list_layers" @{}
$mcp.StandardInput.Close()
$mcp.WaitForExit(3000) | Out-Null
$vp.WaitForExit(60000) | Out-Null
"app exit: $($vp.HasExited)"
