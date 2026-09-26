param([string]$Marker = 'smoke-preview')
$ErrorActionPreference = 'SilentlyContinue'
Get-CimInstance Win32_Process -Filter "name='crabpad.exe' or name='msedgewebview2.exe'" |
  Where-Object { $_.ExecutablePath -match $Marker -or $_.CommandLine -match $Marker } |
  ForEach-Object { Stop-Process -Id $_.ProcessId -Force }
Start-Sleep -Milliseconds 1500
if (Test-Path "D:\cache\code_agent\workspace\te\ui\target\$Marker") { 'STILL_BUSY' } else { 'CLEANED' }
