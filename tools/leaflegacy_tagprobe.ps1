# leaflegacy_tagprobe.ps1 — retail tagged-content capture harness.
#
# Derived from leaflegacy_cadenceprobe.ps1 with two additions:
#   -PatchedSdt PATH      overlays a patched SDT.PAK into the staging after
#                         hardlinking (the original archive is never modified —
#                         the staged hardlink is deleted and replaced by a copy).
#                         Build patched archives with leaflegacy_tagprobe_build.py:
#                         00000.SDT gets an 8-byte LOADSCRIPT overwrite at the
#                         instruction-stream base that jumps straight into any
#                         target script (skipping the ~6-minute montage ride),
#                         and exact-length string replacement patches arbitrary
#                         test content into print instructions.
#   -BlackoutSeconds N    suppresses ALL advance clicks for the first N capture
#                         seconds — required whenever the measurement target is
#                         the first print: the pre-print black-screen pause is
#                         static longer than the 2s detector threshold, so
#                         unprotected runs fast-forward the print after ~1 glyph.
#
# Boots the owner-local retail Routes DVD binary in a disposable hardlink
# staging, clicks through the opening movies (never ctrl — a latched ctrl-skip
# makes all printing instant and invalidates cadence measurement), starts the
# game, and records a 60fps gdigrab video of the 800x600 client area.
#
# During measurement the harness watches the lower client area and clicks the
# advance zone ONLY after the screen has been static for 2+ seconds, so a
# typewriter print in progress is never interrupted (clicks instant-complete
# prints in this engine). Static means no more than StaticTolerance of the
# 26x13 sparse sample points changed bucket — the animated click-wait
# indicator (a ~20x20 px glyph at the text cursor) perturbs at most 2-4
# points, while printing/page turns/transitions perturb dozens, so click-waits
# no longer stall the rider. Every click is logged with a capture-relative
# timestamp so interrupted prints can be discarded in offline analysis.
#
# Usage:
#   powershell -File leaflegacy_cadenceprobe.ps1 -OutDir D:\tmp\cadence\run3 `
#     [-MsgWait 2] [-CaptureSeconds 110] [-KeepGame]
#
# Evidence rules: the owner install is never modified; staging hardlinks the
# large archives. Registry option values are restored at the end.

param(
    [string]$GameDir = 'D:\Devin\game-sources\Routes DVD\disc1\INSTALL',
    [string]$StageDir = 'D:\tmp\cadence\stage',
    [string]$OutDir = 'D:\tmp\cadence\run3',
    [string]$Ffmpeg = 'D:\Devin\kotohako\workspace\runtime\downloads\ffmpeg.exe',
    [int]$MsgWait = -1,
    [int]$CaptureSeconds = 110,
    [string]$PatchedSdt = '',
    [int]$BlackoutSeconds = 0,
    [int]$FastPhaseSeconds = 90,
    [int]$StaticTolerance = 3,
    [int]$CtrlSkipSeconds = 0,
    [switch]$KeepGame
)

Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @"
using System;
using System.Text;
using System.Runtime.InteropServices;
public class Cad {
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint dx, uint dy, uint data, int extra);
    [DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint flags, int extra);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hwnd, out RECT rect);
    [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr hwnd, ref POINT pt);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc cb, IntPtr lparam);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowTextW(IntPtr hwnd, StringBuilder sb, int max);
    public delegate bool EnumProc(IntPtr hwnd, IntPtr lparam);
    public struct RECT { public int Left; public int Top; public int Right; public int Bottom; }
    public struct POINT { public int X; public int Y; }
    public static void Click(int x, int y) {
        SetCursorPos(x, y);
        mouse_event(0x02, 0, 0, 0, 0);
        System.Threading.Thread.Sleep(60);
        mouse_event(0x04, 0, 0, 0, 0);
    }
    public static IntPtr WindowForPid(uint wantPid) {
        IntPtr found = IntPtr.Zero;
        EnumProc cb = (hwnd, lp) => {
            uint pid;
            GetWindowThreadProcessId(hwnd, out pid);
            if (pid == wantPid && IsWindowVisible(hwnd)) {
                var sb = new StringBuilder(256);
                GetWindowTextW(hwnd, sb, 256);
                if (sb.Length > 0) { found = hwnd; return false; }
            }
            return true;
        };
        EnumWindows(cb, IntPtr.Zero);
        return found;
    }
}
"@

function Write-Log($msg) {
    $line = '{0:HH:mm:ss.fff} {1}' -f (Get-Date), $msg
    Write-Host $line
    Add-Content -Path $script:LogPath -Value $line
}

# PowerShell registry-provider caching makes keys written/deleted externally
# invisible within a session; reg.exe always hits the live registry.
function Reg-Set($keyPath, $name, $value) {
    $winPath = $keyPath -replace '^HKCU:\\', 'HKCU\'
    & reg.exe add $winPath /v $name /t REG_DWORD /d $value /f | Out-Null
}
function Reg-Get($keyPath, $name) {
    $winPath = $keyPath -replace '^HKCU:\\', 'HKCU\'
    $out = & reg.exe query $winPath /v $name 2>$null
    if ($LASTEXITCODE -ne 0) { return $null }
    foreach ($line in $out) {
        if ($line -match 'REG_DWORD\s+0x([0-9a-fA-F]+)') {
            return [int]("0x" + $Matches[1])
        }
    }
    return $null
}

New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$script:LogPath = Join-Path $OutDir 'cadence-log.txt'
if (Test-Path $LogPath) { Remove-Item $LogPath }
Write-Log "cadence probe v2: msgwait=$MsgWait capture=$CaptureSeconds s (no ctrl, adaptive advance)"

# --- staging: hardlink everything, copy the exe, fix movie filenames ---
if (Test-Path $StageDir) { Remove-Item -Recurse -Force $StageDir }
New-Item -ItemType Directory -Force -Path $StageDir | Out-Null
foreach ($f in Get-ChildItem -Path $GameDir -File) {
    $dest = Join-Path $StageDir $f.Name
    if ($f.Name -match 'ROUTES~2\.EX_$') {
        Copy-Item $f.FullName (Join-Path $StageDir 'RoutesDVD.exe')
    } else {
        New-Item -ItemType HardLink -Path $dest -Target $f.FullName | Out-Null
    }
}
foreach ($dir in Get-ChildItem -Path $GameDir -Directory) {
    $targetDir = Join-Path $StageDir $dir.Name
    New-Item -ItemType Directory -Force -Path $targetDir | Out-Null
    foreach ($f in Get-ChildItem -Path $dir.FullName -File) {
        New-Item -ItemType HardLink -Path (Join-Path $targetDir $f.Name) -Target $f.FullName | Out-Null
    }
}
# disc layout uses 8.3 names; the game looks up long install names (INF-confirmed)
$movDir = Join-Path $StageDir 'MOV'
if (Test-Path $movDir) {
    $renames = @{
        'ROUTES~1.MPG' = 'routesOP320_1MVBR.mpg'
        'ROUTES~2.MPG' = 'routesOP640_3MVBR.mpg'
        'ROUTES~1.WMV' = 'routesop_max.wmv'
    }
    foreach ($short in $renames.Keys) {
        $src = Join-Path $movDir $short
        if (Test-Path $src) {
            $dst = Join-Path $movDir $renames[$short]
            if (-not (Test-Path $dst)) {
                New-Item -ItemType HardLink -Path $dst -Target $src | Out-Null
            }
        }
    }
}
Write-Log 'staging complete'
if ($PatchedSdt -ne '' -and (Test-Path $PatchedSdt)) {
    $stagedSdt = Join-Path $StageDir 'SDT.PAK'
    if (Test-Path $stagedSdt) { Remove-Item -Force $stagedSdt }
    Copy-Item $PatchedSdt $stagedSdt
    Write-Log "patched SDT.PAK overlaid from $PatchedSdt"
}

# --- registry: windowed at 100,100; remember prior values for restore ---
$regPath = 'HKCU:\Software\Leaf\Routes\config'
$regParent = 'HKCU:\Software\Leaf\Routes'
$prevScreen = Reg-Get $regPath screen
$prevMovLv = Reg-Get $regPath mov_lv
$prevMsgWait = Reg-Get $regPath msg_wait
$prevPosX = Reg-Get $regParent pos_x
$prevPosY = Reg-Get $regParent pos_y
Reg-Set $regPath screen 1
Reg-Set $regPath mov_lv 0
if ($MsgWait -ge 0) {
    Reg-Set $regPath msg_wait $MsgWait
}
Reg-Set $regParent pos_x 100
Reg-Set $regParent pos_y 100
Write-Log "registry set (prev: screen=$prevScreen mov_lv=$prevMovLv msg_wait=$prevMsgWait pos=$prevPosX,$prevPosY)"

# --- launch ---
$env:__COMPAT_LAYER = 'WinXPsp3'
$proc = Start-Process -FilePath (Join-Path $StageDir 'RoutesDVD.exe') -WorkingDirectory $StageDir -PassThru
Write-Log "launched pid=$($proc.Id)"

$hwnd = [IntPtr]::Zero
foreach ($i in 1..40) {
    Start-Sleep -Milliseconds 500
    $hwnd = [Cad]::WindowForPid($proc.Id)
    if ($hwnd -ne [IntPtr]::Zero) { break }
}
if ($hwnd -eq [IntPtr]::Zero) { Write-Log 'FATAL: no window'; exit 1 }
[Cad]::SetForegroundWindow($hwnd) | Out-Null
Start-Sleep -Milliseconds 300
[Cad]::SetForegroundWindow($hwnd) | Out-Null

# client geometry — measured after the window has had time to lay out
Start-Sleep -Seconds 2
$pt = New-Object Cad+POINT
$pt.X = 0; $pt.Y = 0
[Cad]::ClientToScreen($hwnd, [ref]$pt) | Out-Null
Write-Log "client origin: $($pt.X),$($pt.Y)"
$script:hwnd = $hwnd

function SamplePixel($fx, $fy) {
    $bmp = New-Object System.Drawing.Bitmap 1, 1
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $sx = $pt.X + [int](800 * $fx)
    $sy = $pt.Y + [int](600 * $fy)
    $g.CopyFromScreen($sx, $sy, 0, 0, (New-Object System.Drawing.Size 1, 1))
    $px = $bmp.GetPixel(0, 0)
    $g.Dispose(); $bmp.Dispose()
    return $px
}

# sparse-grid fingerprint of the lower client area; used for static detection
# so the advance click never lands mid-print. Captures client x 0.20-0.85,
# y 0.30-0.95 (520x390 px — the whole region text prints in) and hashes a
# sparse 26x13 sample grid.
function Sample-GridHash {
    $w = 520; $h = 390
    $sx = $pt.X + [int](800 * 0.20)
    $sy = $pt.Y + [int](600 * 0.30)
    $bmp = New-Object System.Drawing.Bitmap $w, $h
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen($sx, $sy, 0, 0, (New-Object System.Drawing.Size $w, $h))
    $sb = New-Object System.Text.StringBuilder
    foreach ($gy in 0..12) {
        foreach ($gx in 0..25) {
            $px = $bmp.GetPixel([int]($gx * ($w - 1) / 25), [int]($gy * ($h - 1) / 12))
            [void]$sb.Append((($px.R + $px.G + $px.B) -shr 7).ToString())
        }
    }
    $g.Dispose(); $bmp.Dispose()
    return $sb.ToString()
}

# --- boot phase: click through leaf logo + movies; NEVER touch ctrl ---
Write-Log 'boot phase: click-through movies (no ctrl)'
$centerX = $pt.X + 400
$centerY = $pt.Y + 500
$brightCount = 0
$booted = $false
foreach ($t in 1..60) {
    $px = SamplePixel 0.62 0.375
    $lum = ($px.R + $px.G + $px.B) / 3.0
    if ($lum -gt 100) {
        $brightCount++
        if ($brightCount -ge 2) { $booted = $true; break }
    } else {
        $brightCount = 0
        [Cad]::SetForegroundWindow($hwnd) | Out-Null
        [Cad]::Click($centerX, $centerY)
    }
    Start-Sleep -Milliseconds 1400
}
if ($booted) {
    Write-Log "title detected after boot clicks"
} else {
    Write-Log 'WARNING: title never detected in boot phase; proceeding anyway'
}

# re-measure the client origin immediately before capture (window layout is
# settled by now; boot-phase measurement can race the initial positioning)
$pt.X = 0; $pt.Y = 0
[Cad]::ClientToScreen($hwnd, [ref]$pt) | Out-Null
Write-Log "client origin re-measured: $($pt.X),$($pt.Y)"

# --- start video capture of the client area ---
$videoPath = Join-Path $OutDir 'cadence-capture.mkv'
if (Test-Path $videoPath) { Remove-Item $videoPath }
$ffargs = @(
    '-hide_banner', '-loglevel', 'error',
    '-f', 'gdigrab', '-framerate', '60',
    '-offset_x', "$($pt.X)", '-offset_y', "$($pt.Y)",
    '-video_size', '800x600',
    '-i', 'desktop',
    '-t', "$CaptureSeconds",
    '-c:v', 'libx264', '-preset', 'ultrafast', '-qp', '12',
    '-y', $videoPath
)
$capT0 = Get-Date
$ffproc = Start-Process -FilePath $Ffmpeg -ArgumentList $ffargs -PassThru -WindowStyle Hidden
Write-Log "ffmpeg capture started pid=$($ffproc.Id)"

# --- menu phase ---
$menuX = $pt.X + [int](800 * 0.66)
$menuY = $pt.Y + [int](600 * 0.385)
Write-Log "menu target: $menuX,$menuY"
$state = 'wait_title'
$brightCount = 0
$darkCount = 0
$clicks = 0
$inGame = $false
foreach ($t in 1..30) {
    Start-Sleep -Seconds 1
    $px = SamplePixel 0.62 0.375
    $lum = ($px.R + $px.G + $px.B) / 3.0
    Write-Log ("t+{0} state={1} lum={2}" -f $t, $state, [int]$lum)
    if ($state -eq 'wait_title') {
        if ($lum -gt 100) {
            $brightCount++
            if ($brightCount -ge 2) {
                [Cad]::SetForegroundWindow($hwnd) | Out-Null
                [Cad]::Click($menuX, $menuY)
                $clicks++
                Write-Log "menu click #$clicks"
                $state = 'wait_scene'
                $darkCount = 0
            }
        } else {
            $brightCount = 0
        }
    } elseif ($state -eq 'wait_scene') {
        if ($lum -lt 60) {
            $darkCount++
            if ($darkCount -ge 2) {
                $inGame = $true
                Write-Log 'scene entry confirmed; adaptive-advance measurement begins'
                break
            }
        } else {
            $darkCount = 0
            if (($t % 6) -eq 0 -and $clicks -lt 5) {
                [Cad]::SetForegroundWindow($hwnd) | Out-Null
                [Cad]::Click($menuX, $menuY)
                $clicks++
                Write-Log "menu re-click #$clicks"
            }
        }
    }
}
if (-not $inGame) { Write-Log 'WARNING: scene entry never confirmed' }

# --- measurement phase: adaptive click-advance ---
# 2Hz sampling; a click fires after 4 consecutive static samples (2s of zero
# change) with a minimum 3s inter-click gap. A typewriter print never sits
# static for 2s mid-print, so prints complete uncorrupted; clicks that do
# land inside a wait-tag pause are timestamped for offline discard.
$advX = $pt.X + 400
$advY = $pt.Y + 300
$observeEnd = (Get-Date).AddSeconds($CaptureSeconds - ((Get-Date) - $capT0).TotalSeconds - 2)
$lastHash = ''
$staticCount = 0
$lastClick = (Get-Date).AddSeconds(-10)
$advanceClicks = 0
# phase 1 (fast): the opening montage is pre-rendered image pages (60 op*.bmp
# in GRP.PAK — none of its dialogue exists as script text), so rapid clicking
# only flips pages faster and cannot corrupt typewriter measurement. fixed
# 1.2s clicks for FastPhaseSeconds.
# phase 2 (gentle): adaptive static-detection clicking that never interrupts
# an in-progress print — for the engine-printed narration that follows.
$ctrlDown = $false
while ((Get-Date) -lt $observeEnd) {
    Start-Sleep -Milliseconds 500
    $rel = ((Get-Date) - $capT0).TotalSeconds
    $sinceClick = ((Get-Date) - $lastClick).TotalSeconds
    if ($CtrlSkipSeconds -gt 0 -and $rel -lt $CtrlSkipSeconds) {
        if (-not $ctrlDown) {
            [Cad]::SetForegroundWindow($hwnd) | Out-Null
            [Cad]::keybd_event(0x11, 0, 0, 0)
            $ctrlDown = $true
            Write-Log ("ctrl DOWN at capture t+{0:N1}s" -f $rel)
        }
        continue
    }
    if ($ctrlDown) {
        [Cad]::SetForegroundWindow($hwnd) | Out-Null
        [Cad]::keybd_event(0x11, 0, 2, 0)
        $ctrlDown = $false
        Write-Log ("ctrl UP at capture t+{0:N1}s" -f $rel)
        Start-Sleep -Milliseconds 300
        [Cad]::keybd_event(0x11, 0, 2, 0)
    }
    if ($rel -lt $BlackoutSeconds) {
        continue
    }
    if ($rel -lt $FastPhaseSeconds) {
        if ($sinceClick -gt 1.2) {
            [Cad]::SetForegroundWindow($hwnd) | Out-Null
            [Cad]::Click($advX, $advY)
            $advanceClicks++
            Write-Log ("fast click #{0} at capture t+{1:N1}s" -f $advanceClicks, $rel)
            $lastClick = Get-Date
        }
        continue
    }
    $h = Sample-GridHash
    $diffs = 0
    if ($h.Length -eq $lastHash.Length) {
        for ($i = 0; $i -lt $h.Length; $i++) {
            if ($h[$i] -ne $lastHash[$i]) { $diffs++ }
        }
    } else {
        $diffs = 999
    }
    if ($diffs -le $StaticTolerance) {
        $staticCount++
    } else {
        $staticCount = 0
    }
    $lastHash = $h
    if ($staticCount -ge 4 -and $sinceClick -gt 3) {
        [Cad]::SetForegroundWindow($hwnd) | Out-Null
        [Cad]::Click($advX, $advY)
        $advanceClicks++
        Write-Log ("advance click #{0} at capture t+{1:N1}s" -f $advanceClicks, $rel)
        $lastClick = Get-Date
        $staticCount = 0
    }
}
Write-Log "measurement complete: $advanceClicks advance clicks"

# --- shutdown: ffmpeg self-terminates at -t; wait briefly then close the game ---
if (-not $ffproc.HasExited) {
    $ffproc.WaitForExit(10000) | Out-Null
}
if (-not $ffproc.HasExited) { $ffproc.Kill() }
Write-Log 'capture stopped'

if (-not $KeepGame) {
    if (-not $proc.HasExited) { $proc.CloseMainWindow() | Out-Null; Start-Sleep -Milliseconds 600 }
    if (-not $proc.HasExited) { $proc.Kill() }
    Write-Log 'game closed'
}

# --- restore registry ---
if ($null -ne $prevScreen) { Reg-Set $regPath screen $prevScreen }
if ($null -ne $prevMovLv) { Reg-Set $regPath mov_lv $prevMovLv }
if ($null -ne $prevMsgWait) { Reg-Set $regPath msg_wait $prevMsgWait }
if ($null -ne $prevPosX) { Reg-Set $regParent pos_x $prevPosX }
if ($null -ne $prevPosY) { Reg-Set $regParent pos_y $prevPosY }

# --- metadata ---
$meta = @{
    msg_wait_setting = $MsgWait
    msg_wait_effective = Reg-Get $regPath msg_wait
    capture_seconds = $CaptureSeconds
    client_origin = @($pt.X, $pt.Y)
    advance_clicks = $advanceClicks
    video = 'cadence-capture.mkv'
    timestamp = (Get-Date -Format 'yyyy-MM-ddTHH:mm:ss')
} | ConvertTo-Json
Set-Content -Path (Join-Path $OutDir 'cadence-meta.json') -Value $meta
Write-Log 'cadence probe done'
