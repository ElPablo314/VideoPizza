# Prints guide\guide.html to "VideoPizza Guide.pdf" with Edge (headless) and counts its pages.
$ErrorActionPreference = 'Stop'
$html = Join-Path $PSScriptRoot 'guide.html'
$pdf = Join-Path $PSScriptRoot 'VideoPizza Guide.pdf'
$edge = @("${env:ProgramFiles(x86)}\Microsoft\Edge\Application\msedge.exe", "$env:ProgramFiles\Microsoft\Edge\Application\msedge.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1
$prof = Join-Path $env:TEMP 'vp-guide-edge'
$url = 'file:///' + ($html -replace '\\', '/')
$p = Start-Process -FilePath $edge -ArgumentList '--headless=new', '--disable-gpu', "--user-data-dir=`"$prof`"", '--no-pdf-header-footer', "--print-to-pdf=`"$pdf`"", "`"$url`"" -PassThru -Wait
$bytes = [IO.File]::ReadAllBytes($pdf)
$txt = [Text.Encoding]::ASCII.GetString($bytes)
$pages = ([regex]::Matches($txt, '/Type\s*/Page[^s]')).Count
"PDF: {0:N0} bytes, {1} pages" -f $bytes.Length, $pages
