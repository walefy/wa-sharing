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

$marker = "$folder\WA Sharing\arquivo-do-usuario.txt"
Set-Content $marker "não apagar"
$update = Start-Process $program -ArgumentList "--install-package", "`"$((Resolve-Path $Package).Path)`"" -Wait -PassThru `
    -NoNewWindow -RedirectStandardError "$folder\update-errors.txt"
Get-Content "$folder\update-errors.txt" -Encoding utf8
if ($update.ExitCode -ne 0) { throw "A atualização falhou: $($update.ExitCode)" }
$retired = "$folder\WA Sharing\.wa-sharing-old"
if (-not (Test-Path "$retired\WA Sharing.exe")) { throw "A atualização não trocou o programa" }
if (-not (Test-Path $marker)) { throw "A atualização apagou um arquivo do usuário" }

$updated = Start-Process $program -PassThru
Start-Sleep 10
$updated.Refresh()
if ($updated.HasExited) { throw "O app atualizado fechou sozinho: $($updated.ExitCode)" }
if (Test-Path $retired) { throw "A versão antiga não foi apagada" }
Write-Output "Atualização instalada e aberta: $($updated.MainWindowTitle)"
$updated.Kill()
