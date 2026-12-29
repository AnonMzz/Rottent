param([string]$Destination)
$ErrorActionPreference = 'Stop'
$cache = Join-Path (Get-Location) 'target/native'
New-Item $cache -ItemType Directory -Force | Out-Null
$zip = Join-Path $cache 'vlc-3.0.24-win64.zip'
if (-not (Test-Path $zip)) {
    Invoke-WebRequest 'https://download.videolan.org/pub/videolan/vlc/3.0.24/win64/vlc-3.0.24-win64.zip' -OutFile "$zip.part"
    Move-Item "$zip.part" $zip
}
if ((Get-FileHash $zip -Algorithm SHA256).Hash -ne 'fcf30850371ad10c9373cc4f0f4501e7dee49e3e9ae9f20c72fb2661a1ca6323') {
    throw 'Unexpected VLC archive checksum'
}
$stage = Join-Path $cache ([guid]::NewGuid().ToString())
try {
    Expand-Archive -LiteralPath $zip -DestinationPath $stage
    $src = Join-Path $stage 'vlc-3.0.24'
    New-Item $Destination -ItemType Directory -Force | Out-Null
    Copy-Item "$src/libvlc*.dll", "$src/*.txt", "$PSScriptRoot/NOTICE.txt" -Destination $Destination -Force
    $plugins = (Resolve-Path "$src/plugins").Path
    & "$src/vlc-cache-gen.exe" $plugins
    if ($LASTEXITCODE -ne 0 -or (Get-Item "$plugins/plugins.dat").Length -lt 1024) { throw "VLC module index missing" }
    Copy-Item "$src/plugins" -Destination $Destination -Recurse -Force
} finally {
    if (Test-Path $stage) { Remove-Item -Recurse -Force -LiteralPath $stage }
}
