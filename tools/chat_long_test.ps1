# Look of "Chat con Claude" with a very long message typed (it must not make the window taller).
$app = Join-Path $PSScriptRoot "..\target\release"
$long = (1..40 | ForEach-Object { "Riga $_ di un messaggio molto lungo per Claude: crea schermi, mappa i layer e prepara le uscite virtuali." }) -join "`n"
$si = New-Object System.Diagnostics.ProcessStartInfo (Join-Path $app "videopizza.exe")
$si.Arguments = '--screenshot "' + (Join-Path $app "chat_long.png") + '"'
$si.UseShellExecute = $false
$si.EnvironmentVariables["APPDATA"] = Join-Path $env:TEMP "vp-chat-test"
$si.EnvironmentVariables["PALCO_CHAT"] = "1"
$si.EnvironmentVariables["PALCO_CHAT_INPUT"] = $long
$p = [System.Diagnostics.Process]::Start($si)
$p.WaitForExit(60000) | Out-Null
"exited: $($p.HasExited)"
