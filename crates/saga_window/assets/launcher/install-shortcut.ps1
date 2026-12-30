# Adds Saga to this user's Start menu, starting the saga-window.exe beside this file.
$ErrorActionPreference = 'Stop'
$program = Join-Path $PSScriptRoot 'saga-window.exe'
if (-not (Test-Path -LiteralPath $program)) { throw "saga-window.exe is not in $PSScriptRoot" }
$programs = [Environment]::GetFolderPath('Programs')
$shortcut = (New-Object -ComObject WScript.Shell).CreateShortcut((Join-Path $programs 'Saga.lnk'))
$shortcut.TargetPath = $program
$shortcut.WorkingDirectory = $PSScriptRoot
$shortcut.Save()
