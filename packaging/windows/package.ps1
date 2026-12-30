param(
    [Parameter(Mandatory)] [string] $Program,
    [Parameter(Mandatory)] [string] $Output
)
$ErrorActionPreference = "Stop"

$gstreamerPlugins = @(
    "app", "audioconvert", "audiomixer", "audioresample", "audiotestsrc", "coreelements", "d3d11", "dtls",
    "libav", "mediafoundation", "nice", "nvcodec", "amfcodec", "opus", "qsv", "rtp", "rtpmanager", "sctp",
    "srtp", "videoconvertscale", "videoparsersbad", "videorate", "videotestsrc", "volume", "wasapi2",
    "webrtc", "x264"
)

$visualStudio = & "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -latest -property installationPath
$dumpbin = Get-ChildItem "$visualStudio\VC\Tools\MSVC\*\bin\Hostx64\x64\dumpbin.exe" | Select-Object -Last 1
$runtimeLibraries = Get-ChildItem "$visualStudio\VC\Redist\MSVC\*\x64\Microsoft.VC*.CRT\*.dll"

$folder = Join-Path $env:RUNNER_TEMP "package\WA Sharing"
$pluginFolder = Join-Path $folder "gstreamer-plugins"
New-Item -ItemType Directory -Force $pluginFolder | Out-Null

function Get-Dependencies([string] $file) {
    & $dumpbin.FullName /nologo /dependents $file |
        ForEach-Object { $_.Trim() } |
        Where-Object { $_ -match "^[^\s]+\.dll$" }
}

function Copy-WithDependencies([string[]] $files) {
    $pending = [System.Collections.Generic.Queue[string]]::new($files)
    while ($pending.Count -gt 0) {
        foreach ($name in Get-Dependencies $pending.Dequeue()) {
            $library = Join-Path "$env:GSTREAMER_ROOT\bin" $name
            $destination = Join-Path $folder $name
            if ((Test-Path $library) -and -not (Test-Path $destination)) {
                Copy-Item $library $destination
                $pending.Enqueue($library)
            }
        }
    }
}

Copy-Item $Program "$folder\WA Sharing.exe"
foreach ($plugin in $gstreamerPlugins) {
    Copy-Item "$env:GSTREAMER_ROOT\lib\gstreamer-1.0\gst$plugin.dll" $pluginFolder
}
$plugins = Get-ChildItem $pluginFolder | ForEach-Object FullName
Copy-WithDependencies (@($Program) + $plugins)
$runtimeLibraries | Copy-Item -Destination $folder -Force

New-Item -ItemType Directory -Force (Split-Path $Output) | Out-Null
Compress-Archive -Path $folder -DestinationPath $Output -Force
