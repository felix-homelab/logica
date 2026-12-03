# Renders the mockups to PNG with headless Chrome, so they can be looked at without opening a
# browser. Usage: powershell -File design/mockups/render.ps1
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$chrome = "C:\Program Files\Google\Chrome\Application\chrome.exe"
$profileDir = Join-Path $env:TEMP "logica-mockup-chrome"
$base = "file:///" + ($here -replace '\\', '/')
New-Item -ItemType Directory -Force (Join-Path $here "shots") | Out-Null
$pages = "1-workbench", "2-workbench-panels", "3-device-panel", "4-start", "5-analysis", "6-activity"
$shots = @()
foreach ($p in $pages) {
  $shots += , @("$p.html", "$p-dark")
  $shots += , @("$p.html?theme=light", "$p-light")
}
$shots += , @("logos.html", "logos")
foreach ($s in $shots) {
  $out = Join-Path $here ("shots\" + $s[1] + ".png")
  Start-Process -FilePath $chrome -Wait -NoNewWindow -RedirectStandardError "$env:TEMP\logica-mockup-chrome.log" -ArgumentList `
    "--headless=new", "--disable-gpu", "--hide-scrollbars", "--window-size=1440,900", `
    "--user-data-dir=$profileDir", "--screenshot=$out", ($base + "/" + $s[0])
  Write-Output ("{0}  {1} bytes" -f $s[1], (Get-Item $out).Length)
}
