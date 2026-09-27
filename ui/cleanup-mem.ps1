param([string]$Marker = 'smoke-mem2')
$ErrorActionPreference = 'SilentlyContinue'
Get-CimInstance Win32_Process -Filter "name='crabpad.exe' or name='msedgewebview2.exe' or name='node.exe'" |
  Where-Object { $_.CommandLine -match $Marker } |
  ForEach-Object { Stop-Process -Id $_.ProcessId -Force }
Start-Sleep -Milliseconds 2000
Remove-Item -Recurse -Force -Path 'D:\cache\code_agent\workspace\te\ui\target\smoke-mem2' -ErrorAction SilentlyContinue
if (Test-Path 'D:\cache\code_agent\workspace\te\ui\target\smoke-mem2') { 'STILL_BUSY' } else { 'CLEANED' }
