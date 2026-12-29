# Capture only our test window, with a temporary home and a transport with no networking.
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class Preview {
    [StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr w, IntPtr dc, uint flags);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr w, out Rect result);
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr w, out Rect result);
    [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr w, int x, int y, int width, int height, bool repaint);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr w);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr w, uint msg, int wParam, int lParam);
}
'@
[void][Preview]::SetProcessDPIAware()
$base = Join-Path $env:RUNNER_TEMP ("rottent-" + [guid]::NewGuid())
$store = Join-Path $base 'AppData/Local/Rottent'
New-Item $store -ItemType Directory -Force | Out-Null
New-Item screenshots -ItemType Directory -Force | Out-Null
# Exercise the packaged companion on native Windows before replacing it
# with the offline preview fixture. No profile, torrent or credentials.
$session = Join-Path $PWD 'dist/Rottent/RottentSession.exe'
$rejected = 'invalid' | & $session --direct $base | ConvertFrom-Json
if ($rejected.event -ne 'fatal' -or $rejected.reason -ne 'profile') {
    throw 'Direct mode did not reject an invalid handshake'
}
$ready = @('direct-v1', '{"op":"quit"}') | & $session --direct $base | ConvertFrom-Json
if ($ready.event -ne 'ready') { throw "Direct session unavailable ($($ready.reason))" }
Write-Host 'Direct session started and stopped without a VPN profile'

Copy-Item dist/Rottent/Rottent.exe $base
rustc --edition 2024 tests/support/preview.rs -o "$base/RottentSession.exe"
$profilePath = Join-Path $base "demo.ovpn"
"remote 192.0.2.1 1194 udp`n<ca>`ndemo`n</ca>" | Set-Content $profilePath -Encoding utf8NoBOM
$items = @()
$names = @("Linux Mint 22.3 Cinnamon x86_64.iso", "Blender 5.0 · Windows x64.zip", "Debian 13.2.0 amd64 netinst.iso")
foreach ($n in 1..3) {
    $id = $n.ToString('x40')
    $items += @{id=$id; name=$names[$n-1]; source=@{Magnet="magnet:?xt=urn:btih:$id"}; paused=($n -eq 2); finished=($n -eq 3); total=@(3624000000,487112000,804372480)[$n-1]; done=@(2360000000,151000000,804372480)[$n-1]}
}
@{profile=$profilePath; items=$items} | ConvertTo-Json -Depth 6 | Set-Content "$store/library.json" -Encoding utf8NoBOM
$p = Start-Process -FilePath "$base/Rottent.exe" -Environment @{USERPROFILE=$base;LOCALAPPDATA="$base/AppData/Local";HOME=$base} -PassThru
try {
    for ($i=0; $i -lt 100; $i++) {
        $p.Refresh()
        if ($p.HasExited) { throw "Window process exited with $($p.ExitCode)" }
        if ($p.MainWindowHandle -ne 0) { break }
        Start-Sleep -Milliseconds 150
    }
    $w = $p.MainWindowHandle
    if ($w -eq 0) {throw "No window"}
    [void][Preview]::MoveWindow($w,0,0,1024,760,$true)
    [void][Preview]::SetForegroundWindow($w)
    Start-Sleep -Seconds 4
    $bounds = New-Object Preview+Rect
    [void][Preview]::GetWindowRect($w, [ref]$bounds)
    $width = $bounds.Right - $bounds.Left
    $height = $bounds.Bottom - $bounds.Top
    function Save-RottentView([string]$name) {
        # Restrict the capture to this specific HWND, even when another window overlaps it.
        $bmp = [Drawing.Bitmap]::new($width,$height)
        $ctx = [Drawing.Graphics]::FromImage($bmp)
        try {
            $dc = $ctx.GetHdc()
            try {
                if (![Preview]::PrintWindow($w, $dc, 2)) { throw "Cannot capture the preview window" }
            } finally { $ctx.ReleaseHdc($dc) }
            $bmp.Save("$PWD/screenshots/$name.png",[Drawing.Imaging.ImageFormat]::Png)
        } finally { $ctx.Dispose(); $bmp.Dispose() }
    }
    Save-RottentView 'Rottent-window'
    $client = New-Object Preview+Rect
    [void][Preview]::GetClientRect($w,[ref]$client)
    $at = (375 -shl 16) -bor ($client.Right - 132)
    # Six seconds of the running GPUI view, including the peer list transition.
    $clock = [Diagnostics.Stopwatch]::StartNew()
    for ($i=0; $i -lt 90; $i++) {
        $delay = [int]($i * 1000 / 15) - $clock.ElapsedMilliseconds
        if ($delay -gt 0) { Start-Sleep -Milliseconds $delay }
        if ($i -eq 28) { [void][Preview]::PostMessage($w,0x200,0,$at) }
        if ($i -eq 33) { [void][Preview]::PostMessage($w,0x201,1,$at) }
        if ($i -eq 35) { [void][Preview]::PostMessage($w,0x202,0,$at) }
        Save-RottentView ('frame-{0:D3}' -f $i)
    }
    Save-RottentView 'Pairs-window'
    function Invoke-RottentClick([int]$x, [int]$y) {
        $position = ($y -shl 16) -bor $x
        [void][Preview]::PostMessage($w,0x200,0,$position)
        Start-Sleep -Milliseconds 120
        [void][Preview]::PostMessage($w,0x201,1,$position)
        Start-Sleep -Milliseconds 100
        [void][Preview]::PostMessage($w,0x202,0,$position)
        Start-Sleep -Milliseconds 600
    }
    Invoke-RottentClick ($client.Right - 70) ($client.Bottom - 26)
    Save-RottentView 'Destination'
    Invoke-RottentClick 80 80
    Invoke-RottentClick ($client.Right - 229) 34
    Save-RottentView 'Recherche'
    Invoke-RottentClick ($client.Right / 2) ($client.Bottom / 2 + 60)
    Save-RottentView 'Torznab'
} finally {
    if (!$p.HasExited) { $p.Kill() }
}
