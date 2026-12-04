# Downloads the LGPL FFmpeg build that Windows screen sharing uses for NVENC (the `nvenc`
# feature) and unpacks it to -Destination: `include` and `lib` for building, `bin` for the
# DLLs that ship beside accordance.exe.
#
#   pwsh packaging/windows/get-ffmpeg.ps1 -Destination C:\tools\ffmpeg
#   $env:FFMPEG_DIR = 'C:\tools\ffmpeg'                      # for cargo build
#   $env:ACCORDANCE_FFMPEG_DIR = 'C:\tools\ffmpeg\bin'       # for cargo run and tests
#
# The build is BtbN's FFmpeg 9.1 release branch (LGPL, shared). It is rebuilt with each 9.1
# patch release, so the archive's checksum changes; the DLL names, which must match the
# headers the app was built against, do not.

param(
    [Parameter(Mandatory = $true)][string]$Destination
)

$ErrorActionPreference = 'Stop'
$name = 'ffmpeg-n9.1-latest-win64-lgpl-shared-9.1'
$url = "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/$name.zip"
$work = Join-Path ([System.IO.Path]::GetTempPath()) "accordance-ffmpeg-$PID"

New-Item -ItemType Directory -Force $work | Out-Null
try {
    $zip = Join-Path $work 'ffmpeg.zip'
    Invoke-WebRequest $url -OutFile $zip
    Write-Host "FFmpeg archive SHA-256: $((Get-FileHash $zip).Hash.ToLower())"
    Expand-Archive $zip $work
    if (Test-Path $Destination) { Remove-Item -Recurse -Force $Destination }
    Move-Item (Join-Path $work $name) $Destination
}
finally {
    Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
}

# the DLLs the app loads, and the ones they load
foreach ($dll in 'avutil-61', 'avcodec-63', 'avfilter-12', 'avformat-63', 'swresample-7', 'swscale-10') {
    if (-not (Test-Path (Join-Path $Destination "bin\$dll.dll"))) {
        throw "The FFmpeg build has no $dll.dll; its version no longer matches the app"
    }
}
