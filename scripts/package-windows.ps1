$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
Set-Location (Join-Path $PSScriptRoot '..')
$version = (cargo metadata --no-deps --format-version 1 --locked | ConvertFrom-Json).packages[0].version
$root = Join-Path (Get-Location) 'dist/Rottent'
New-Item $root -ItemType Directory -Force | Out-Null
if (-not $env:GPUI_FXC_PATH) {
    $sdk = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits/10/bin'
    $env:GPUI_FXC_PATH = (Get-ChildItem "$sdk/*/x64/fxc.exe" | Sort-Object FullName -Descending | Select-Object -First 1).FullName
}
cargo build --release --locked
Copy-Item target/release/rottent.exe "$root/Rottent.exe" -Force
Push-Location native/windows
try {
    $env:CGO_ENABLED = '0'
    go mod verify
    go test -mod=readonly '-tags=disable_libutp,nosqlite' ./...
    go build -mod=readonly '-tags=disable_libutp,nosqlite' -trimpath -ldflags '-s -w' -o "$root/RottentSession.exe" .
} finally {
    Pop-Location
}
$probe = 'invalid' | & "$root/RottentSession.exe" $root 192.0.2.1 1194 udp | ConvertFrom-Json
if ($probe.event -ne 'fatal' -or $probe.reason -ne 'profile') { throw 'Invalid session response' }
& "$PSScriptRoot/videolan/windows.ps1" -Destination "$root/VideoLAN"
Copy-Item README.md "$root/README.md" -Force
# Stage only release files, even if dist/Rottent contains a previous build.
$stage = Join-Path (Get-Location) "target/package-$([guid]::NewGuid())"
$portable = Join-Path $stage 'Rottent'
try {
    New-Item $portable -ItemType Directory -Force | Out-Null
    Copy-Item "$root/Rottent.exe", "$root/RottentSession.exe", "$root/README.md", "$root/VideoLAN" -Destination $portable -Recurse
    Compress-Archive -Path $portable -DestinationPath "dist/Rottent-$version-manual-Windows-x64.zip" -Force
} finally {
    if (Test-Path $stage) { Remove-Item -Recurse -Force -LiteralPath $stage }
}
