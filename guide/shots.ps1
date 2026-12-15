# Takes the pictures for the guide: each one is VideoPizza started with a test switch and
# --screenshot, then saved as JPEG in guide\img.
param([string]$Exe, [string]$Media)
$img = Join-Path $PSScriptRoot "img"
New-Item -ItemType Directory -Force $img | Out-Null
$shots = [ordered]@{
    "01-stage"      = @{ PALCO_VIEW = "stage" }
    "02-editor"     = @{ PALCO_GUIDE = "1" }
    "03-side"       = @{ PALCO_VIEW = "stage"; PALCO_SIDE = "1"; PALCO_SETTINGS_TAB = "0" }
    "04-side-low"   = @{ PALCO_VIEW = "stage"; PALCO_SIDE = "1"; PALCO_SETTINGS_TAB = "2" }
    "05-tracks"     = @{ PALCO_TRACKS = "1" }
    "06-objmenu"    = @{ PALCO_VIEW = "stage"; PALCO_MENU_TEST = "screen" }
    "07-projmenu"   = @{ PALCO_VIEW = "stage"; PALCO_MENU_TEST = "projector1" }
    "08-newlayer"   = @{ PALCO_VIEW = "stage"; PALCO_GUIDE_MENU = "newlayer" }
    "09-layout"     = @{ PALCO_VIEW = "stage"; PALCO_GUIDE_MENU = "layout" }
    "10-import"     = @{ PALCO_VIEW = "stage"; PALCO_IMPORT = "$Media\video-prova.mp4;$Media\immagine.png;$Media\musica.mp3"; PALCO_IMPORT_AT = "2,1" }
    "11-mapping"    = @{ PALCO_OUTPUTS = "map" }
    "12-deform"     = @{ PALCO_OUTPUTS = "map"; PALCO_DEFORM = "1" }
    "13-outputs"    = @{ PALCO_OUTPUTS = "1" }
    "14-mcp"        = @{ PALCO_VIEW = "stage"; PALCO_MCP_WIN = "1" }
    "15-video"      = @{ PALCO_VIEW = "stage"; PALCO_TEST_VIDEO = "$Media\video-prova.mp4" }
    "16-chat"       = @{ PALCO_VIEW = "stage"; PALCO_CHAT = "1"; PALCO_CHAT_INPUT = "Metti uno dopo l'altro i video della cartella Concerto sul desktop, poi abbassa la luminosit$([char]0xE0) del LED destro a met$([char]0xE0)" }
    "17-ndi"        = @{ PALCO_TEST_LIVE = "ndi"; PALCO_SHOT_FRAME = "700" }
}
Add-Type -AssemblyName System.Drawing
$codec = [System.Drawing.Imaging.ImageCodecInfo]::GetImageEncoders() | Where-Object { $_.MimeType -eq "image/jpeg" }
$prm = New-Object System.Drawing.Imaging.EncoderParameters(1)
$prm.Param[0] = New-Object System.Drawing.Imaging.EncoderParameter([System.Drawing.Imaging.Encoder]::Quality, [long]86)
foreach ($name in $shots.Keys) {
    $png = Join-Path $env:TEMP "vp-guide-$name.png"
    if (Test-Path $png) { Remove-Item $png }
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $Exe
    $psi.Arguments = "--screenshot `"$png`""
    $psi.UseShellExecute = $false
    foreach ($k in @($psi.EnvironmentVariables.Keys)) { if ($k -like "PALCO_*") { $psi.EnvironmentVariables.Remove($k) } }
    foreach ($kv in $shots[$name].GetEnumerator()) { $psi.EnvironmentVariables[$kv.Key] = $kv.Value }
    $p = [System.Diagnostics.Process]::Start($psi)
    if (-not $p.WaitForExit(60000)) { $p.Kill() }
    if (Test-Path $png) {
        $bmp = [System.Drawing.Image]::FromFile($png)
        $bmp.Save((Join-Path $img "$name.jpg"), $codec, $prm)
        $bmp.Dispose()
        "ok  $name"
    } else {
        "NO  $name"
    }
}
# close-ups cut from the full pictures
function Crop($src, $dst, $x, $y, $w, $h) {
    $b = [System.Drawing.Image]::FromFile((Join-Path $img $src))
    $c = New-Object System.Drawing.Bitmap($w, $h)
    $g = [System.Drawing.Graphics]::FromImage($c)
    $g.DrawImage($b, (New-Object System.Drawing.Rectangle(0, 0, $w, $h)), (New-Object System.Drawing.Rectangle($x, $y, $w, $h)), [System.Drawing.GraphicsUnit]::Pixel)
    $c.Save((Join-Path $img $dst), $codec, $prm)
    $g.Dispose(); $c.Dispose(); $b.Dispose()
    "ok  $dst"
}
Crop "01-stage.jpg" "c1-topbar.jpg" 0 0 1920 34
Crop "01-stage.jpg" "c2-transport.jpg" 0 716 1920 64
Crop "14-mcp.jpg" "c3-mcp.jpg" 0 676 740 280
Crop "05-tracks.jpg" "c4-tracks.jpg" 325 175 1110 215
Crop "02-editor.jpg" "c5-editor.jpg" 1395 75 525 735
Crop "16-chat.jpg" "c6-chat.jpg" 0 90 580 590
