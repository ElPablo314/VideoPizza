# Talks to videopizza-mcp.exe like an MCP client would and prints the answers.
param([string]$Exe, [string]$Out, [string]$Mode = "normal")
$psi = New-Object System.Diagnostics.ProcessStartInfo
$psi.FileName = $Exe
$psi.UseShellExecute = $false
$psi.RedirectStandardInput = $true
$psi.RedirectStandardOutput = $true
$psi.StandardOutputEncoding = [System.Text.Encoding]::UTF8
$p = [System.Diagnostics.Process]::Start($psi)
$utf8 = New-Object System.Text.UTF8Encoding($false)
$w = New-Object System.IO.StreamWriter($p.StandardInput.BaseStream, $utf8)
$log = @()
$id = 0
function Send($method, $params) {
    $script:id++
    $msg = @{ jsonrpc = "2.0"; id = $script:id; method = $method; params = $params } | ConvertTo-Json -Depth 10 -Compress
    $w.WriteLine($msg); $w.Flush()
    $line = $p.StandardOutput.ReadLine()
    if ($line.Length -gt 600) { $line = $line.Substring(0, 600) + " …(" + $line.Length + " caratteri)" }
    $script:log += ">> $method $(($params | ConvertTo-Json -Depth 10 -Compress))"
    $script:log += "<< $line"
}
Send "initialize" @{ protocolVersion = "2025-06-18"; capabilities = @{}; clientInfo = @{ name = "test"; version = "1" } }
$w.WriteLine('{"jsonrpc":"2.0","method":"notifications/initialized"}'); $w.Flush()
if ($Mode -eq "show") {
    Send "tools/call" @{ name = "videopizza_status"; arguments = @{} }
    Send "tools/call" @{ name = "list_layers"; arguments = @{} }
    Send "tools/call" @{ name = "play"; arguments = @{} }
    Send "tools/call" @{ name = "set_layer_value"; arguments = @{ layer = "Strobo finale"; key = "opacity"; value = 0.2 } }
    Send "tools/call" @{ name = "delete_layer"; arguments = @{ layer = "Grana" } }
    Send "tools/call" @{ name = "screenshot"; arguments = @{} }
    $w.Close(); $p.WaitForExit(5000) | Out-Null
    $log | Out-File -FilePath $Out -Encoding utf8
    exit
}
Send "tools/list" @{}
Send "tools/call" @{ name = "videopizza_status"; arguments = @{} }
Send "tools/call" @{ name = "set_layer_value"; arguments = @{ layer = "Strobo finale"; key = "opacity"; value = 0.5 } }
Send "tools/call" @{ name = "goto"; arguments = @{ bar = "9.1" } }
Send "tools/call" @{ name = "play"; arguments = @{} }
Send "tools/call" @{ name = "add_layer"; arguments = @{ kind = "Colore"; start_beat = 4; row = 0 } }
Send "tools/call" @{ name = "screenshot"; arguments = @{} }
$w.Close()
$p.WaitForExit(5000) | Out-Null
$log | Out-File -FilePath $Out -Encoding utf8
