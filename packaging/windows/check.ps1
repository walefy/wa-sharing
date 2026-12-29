param([Parameter(Mandatory)] [string] $Package)
$ErrorActionPreference = "Stop"

$folder = Join-Path $env:RUNNER_TEMP "check"
Expand-Archive $Package $folder -Force
$program = "$folder\WA Sharing\WA Sharing.exe"

$env:PATH = "$env:SystemRoot\System32;$env:SystemRoot"
Get-ChildItem env: | Where-Object Name -match "^(GST|GSTREAMER)_" | ForEach-Object { Remove-Item "env:$($_.Name)" }

$check = Start-Process $program -ArgumentList "--self-check" -Wait -PassThru -NoNewWindow `
    -RedirectStandardOutput "$folder\output.txt" -RedirectStandardError "$folder\errors.txt"
Get-Content "$folder\output.txt", "$folder\errors.txt" -Encoding utf8
if ($check.ExitCode -ne 0) { throw "A verificação falhou: $($check.ExitCode)" }

$app = Start-Process $program -PassThru
Start-Sleep 10
$app.Refresh()
if ($app.HasExited) { throw "O app fechou sozinho: $($app.ExitCode)" }
if ($app.MainWindowTitle -ne "WA Sharing") { throw "A janela não abriu: '$($app.MainWindowTitle)'" }
Write-Output "Janela aberta: $($app.MainWindowTitle)"
$app.Kill()
