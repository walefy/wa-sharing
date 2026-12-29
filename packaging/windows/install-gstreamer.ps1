$ErrorActionPreference = "Stop"

$version = "1.26.11"
$packages = @{
    "gstreamer-1.0-msvc-x86_64-$version.msi" = "31cbc21fa0950b5c1e79c80959b2799805cb05a7a35953a13a9f790776137605"
    "gstreamer-1.0-devel-msvc-x86_64-$version.msi" = "af0a0720692052aaf5fb0cf2847ef34a87016ef0f914328d516f049e6c86f587"
}
$installDirectory = "C:\gstreamer"

foreach ($package in $packages.GetEnumerator()) {
    $file = Join-Path $env:RUNNER_TEMP $package.Key
    $url = "https://gstreamer.freedesktop.org/data/pkg/windows/$version/msvc/$($package.Key)"
    curl.exe -fsSL --retry 3 -o $file $url
    if ($LASTEXITCODE -ne 0) { throw "Falha ao baixar $($package.Key)" }

    $hash = (Get-FileHash $file -Algorithm SHA256).Hash
    if ($hash -ne $package.Value) { throw "Arquivo alterado: $($package.Key)" }

    $arguments = "/i `"$file`" /qn /norestart INSTALLDIR=$installDirectory ADDLOCAL=ALL"
    $installer = Start-Process msiexec -ArgumentList $arguments -Wait -PassThru
    if ($installer.ExitCode -ne 0) { throw "Falha ao instalar $($package.Key): $($installer.ExitCode)" }
}

$pkgConfig = Get-ChildItem $installDirectory -Recurse -Filter "gstreamer-1.0.pc" | Select-Object -First 1
if (-not $pkgConfig) { throw "GStreamer não encontrado em $installDirectory" }
$root = $pkgConfig.Directory.Parent.Parent.FullName

"GSTREAMER_ROOT=$root" >> $env:GITHUB_ENV
"PKG_CONFIG_PATH=$root\lib\pkgconfig" >> $env:GITHUB_ENV
"$root\bin" >> $env:GITHUB_PATH
