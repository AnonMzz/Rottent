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
    go build -mod=readonly -trimpath -ldflags '-s -w -H=windowsgui' -o "$root/RottentUpdater.exe" ./cmd/updater
} finally {
    Pop-Location
}
$probe = 'invalid' | & "$root/RottentSession.exe" $root 192.0.2.1 1194 udp | ConvertFrom-Json
if ($probe.event -ne 'fatal' -or $probe.reason -ne 'profile') { throw 'Invalid session response' }
& "$PSScriptRoot/videolan/windows.ps1" -Destination "$root/VideoLAN"
Copy-Item README.md "$root/README.md" -Force
Compress-Archive -Path $root -DestinationPath "dist/Rottent-$version-Windows-x64.zip" -Force
