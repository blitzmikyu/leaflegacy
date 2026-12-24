# leaflegacy_retailprobe.ps1 — retail Routes binary automation harness.
# Launches the owner-local retail game in a disposable staging directory,
# drives scripted input, captures screenshots, and cleans up.
#
# Usage:
#   powershell -File leaflegacy_retailprobe.ps1 -StageDir D:\tmp\retailprobe\stage `
#     -OutDir D:\tmp\retailprobe\out [-MutatedSdt <path>] [-Clicks 40] [-SettleSeconds 8]
#
# Evidence rules: the owner install is never modified; staging hardlinks the
# large archives and copies only what is mutated.

param(
    [string]$GameDir = 'D:\Devin\game-sources\Routes DVD\disc1\INSTALL',
    [string]$StageDir = 'D:\tmp\retailprobe\stage',
    [string]$OutDir = 'D:\tmp\retailprobe\out',
    [string]$MutatedSdt = '',
    [int]$Clicks = 40,
    [double]$ClickInterval = 0.45,
    [double]$SettleSeconds = 6.0,
    [double]$BootSeconds = 6.0,
    [switch]$KeepProcess,
    [switch]$EmptyMovieDir,
    [switch]$NoInput
)

Add-Type -AssemblyName System.Drawing
Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public class ProbeInput {
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint dx, uint dy, uint data, int extra);
    [DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint flags, int extra);
    [DllImport("user32.dll")] public static extern IntPtr FindWindow(string cls, string title);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hwnd, out RECT rect);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hwnd);
    public struct RECT { public int Left; public int Top; public int Right; public int Bottom; }
    public const uint MOUSE_LEFTDOWN = 0x02;
    public const uint MOUSE_LEFTUP = 0x04;
    public const byte VK_CONTROL = 0x11;
    public const byte VK_RETURN = 0x0D;
    public const uint KEYUP = 0x02;
    public static void PressEnter() {
        keybd_event(VK_RETURN, 0, 0, 0);
        System.Threading.Thread.Sleep(30);
        keybd_event(VK_RETURN, 0, KEYUP, 0);
    }
    public static void Click(int x, int y) {
        SetCursorPos(x, y);
        mouse_event(MOUSE_LEFTDOWN, 0, 0, 0, 0);
        System.Threading.Thread.Sleep(40);
        mouse_event(MOUSE_LEFTUP, 0, 0, 0, 0);
    }
    public static void CtrlDown() { keybd_event(VK_CONTROL, 0, 0, 0); }
    public static void CtrlUp() { keybd_event(VK_CONTROL, 0, KEYUP, 0); }
    public delegate bool EnumProc(IntPtr hwnd, IntPtr lparam);
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc cb, IntPtr lparam);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassNameW(IntPtr hwnd, System.Text.StringBuilder sb, int max);
    [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr hwnd, int id);

    // Find a visible win32 dialog (#32770) and click its OK button center.
    // Returns true when a dialog was found and clicked.
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr hwnd, uint msg, IntPtr wparam, IntPtr lparam);
    [DllImport("user32.dll")] public static extern bool EnumChildWindows(IntPtr parent, EnumProc cb, IntPtr lparam);
    public const uint BM_CLICK = 0x00F5;
    public const uint WM_COMMAND = 0x0111;

    // Find a visible win32 dialog (#32770) and activate its OK/default button
    // by posting BM_CLICK directly to the button handle — focus-independent,
    // unlike simulated mouse/keyboard input. Returns true when clicked.
    public static bool ClickDialogOk() {
        IntPtr found = IntPtr.Zero;
        EnumProc cb = (hwnd, lp) => {
            var cls = new System.Text.StringBuilder(64);
            GetClassNameW(hwnd, cls, 64);
            if (cls.ToString() == "#32770" && IsWindowVisible(hwnd)) {
                found = hwnd;
                return false;
            }
            return true;
        };
        EnumWindows(cb, IntPtr.Zero);
        if (found == IntPtr.Zero) return false;
        // find the first child Button control
        IntPtr button = IntPtr.Zero;
        EnumProc childCb = (child, lp) => {
            var cls = new System.Text.StringBuilder(64);
            GetClassNameW(child, cls, 64);
            if (cls.ToString() == "Button") {
                button = child;
                return false;
            }
            return true;
        };
        EnumChildWindows(found, childCb, IntPtr.Zero);
        if (button != IntPtr.Zero) {
            PostMessage(button, BM_CLICK, IntPtr.Zero, IntPtr.Zero);
            return true;
        }
        // fallback: WM_COMMAND IDOK to the dialog itself
        PostMessage(found, WM_COMMAND, new IntPtr(1), IntPtr.Zero);
        return true;
    }
}
"@

function Write-Log($msg) {
    $line = '{0:HH:mm:ss.fff} {1}' -f (Get-Date), $msg
    Write-Host $line
    Add-Content -Path $script:LogPath -Value $line
}

New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$script:LogPath = Join-Path $OutDir 'probe-log.txt'
if (Test-Path $LogPath) { Remove-Item $LogPath }
Write-Log "probe starting: stagedir=$StageDir outdir=$OutDir"

# --- 1. staging: hardlink everything, copy the exe, optionally swap SDT.PAK ---
if (Test-Path $StageDir) { Remove-Item -Recurse -Force $StageDir }
New-Item -ItemType Directory -Force -Path $StageDir | Out-Null
$gameFiles = Get-ChildItem -Path $GameDir -File
foreach ($f in $gameFiles) {
    $dest = Join-Path $StageDir $f.Name
    if ($f.Name -eq 'SDT.PAK' -and $MutatedSdt -ne '') {
        Copy-Item $MutatedSdt $dest
        Write-Log "staged mutated SDT.PAK from $MutatedSdt"
    } elseif ($f.Name -match 'ROUTES~2\.EX_$') {
        # the retail PE image must be a real file named .exe for launch
        Copy-Item $f.FullName (Join-Path $StageDir 'RoutesDVD.exe')
        Write-Log 'staged executable RoutesDVD.exe'
    } else {
        New-Item -ItemType HardLink -Path $dest -Target $f.FullName | Out-Null
    }
}
# subdirectories (MOV etc.) hardlink their contents; with -EmptyMovieDir the
# MOV directory is left empty so opening-movie playback is not attempted
foreach ($dir in Get-ChildItem -Path $GameDir -Directory) {
    $targetDir = Join-Path $StageDir $dir.Name
    New-Item -ItemType Directory -Force -Path $targetDir | Out-Null
    if ($EmptyMovieDir -and $dir.Name -eq 'MOV') {
        Write-Log 'MOV staged empty (movie probe)'
        continue
    }
    foreach ($f in Get-ChildItem -Path $dir.FullName -File) {
        New-Item -ItemType HardLink -Path (Join-Path $targetDir $f.Name) -Target $f.FullName | Out-Null
    }
    Write-Log "hardlinked subdirectory $($dir.Name)"
}
$exe = Join-Path $StageDir 'RoutesDVD.exe'
if (-not (Test-Path $exe)) { Write-Log 'FATAL: no executable staged'; exit 1 }
# native DirectDraw in windowed mode is the validated capture path
# (original-engine-0004); no compatibility ddraw shim.

# --- 2. registry: windowed mode ---
$regPath = 'HKCU:\Software\Leaf\Routes\Option'
New-Item -Path $regPath -Force | Out-Null
$prevScreen = (Get-ItemProperty -Path $regPath -Name screen -ErrorAction SilentlyContinue).screen
Set-ItemProperty -Path $regPath -Name screen -Value 1 -Type DWord
Set-ItemProperty -Path $regPath -Name mov_lv -Value 0 -Type DWord
Set-ItemProperty -Path $regPath -Name pos_x -Value 0 -Type DWord
Set-ItemProperty -Path $regPath -Name pos_y -Value 0 -Type DWord
Write-Log "registry windowed mode set (previous screen=$prevScreen)"

# --- 3. launch ---
$env:__COMPAT_LAYER = 'WinXPsp3'
$proc = Start-Process -FilePath $exe -WorkingDirectory $StageDir -PassThru
Write-Log "launched pid=$($proc.Id), settling $BootSeconds s"
[ProbeInput]::CtrlDown()
Start-Sleep -Seconds $BootSeconds

# --- 4. find the game window ---
$hwnd = [IntPtr]::Zero
foreach ($title in @('Routes', 'ROUTES', 'ルーツ')) {
    $hwnd = [ProbeInput]::FindWindow($null, $title)
    if ($hwnd -ne [IntPtr]::Zero) { break }
}
if ($hwnd -eq [IntPtr]::Zero) {
    # fall back: use the process main window
    $proc.Refresh()
    $hwnd = $proc.MainWindowHandle
}
Write-Log "window handle: $hwnd title='$($proc.MainWindowTitle)'"

function Capture($name) {
    $rect = New-Object ProbeInput+RECT
    if ($hwnd -ne [IntPtr]::Zero) {
        [ProbeInput]::GetWindowRect($hwnd, [ref]$rect) | Out-Null
    }
    $w = $rect.Right - $rect.Left; $h = $rect.Bottom - $rect.Top
    if ($w -lt 10 -or $h -lt 10) {
        $w = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds.Width
        $h = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds.Height
        $rect.Left = 0; $rect.Top = 0
    }
    $bmp = New-Object System.Drawing.Bitmap $w, $h
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen($rect.Left, $rect.Top, 0, 0, $bmp.Size)
    $path = Join-Path $OutDir $name
    $bmp.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
    $g.Dispose(); $bmp.Dispose()
    Write-Log "captured $name ($w x $h)"
}

Add-Type -AssemblyName System.Windows.Forms

# --- 5. input sequence: ctrl-skip the opening, click through to text ---
if ($hwnd -ne [IntPtr]::Zero) { [ProbeInput]::SetForegroundWindow($hwnd) | Out-Null }
$rect = New-Object ProbeInput+RECT
[ProbeInput]::GetWindowRect($hwnd, [ref]$rect) | Out-Null
$cx = [int](($rect.Left + $rect.Right) / 2)
$cy = [int](($rect.Top + $rect.Bottom) / 2)
Write-Log "window center: $cx,$cy"

Capture 'probe-boot.png'

if ($NoInput) {
    Write-Log 'NoInput mode: passive observation only'
    Start-Sleep -Seconds 25
    Capture 'probe-passive.png'
    if (-not $proc.HasExited) { $proc.CloseMainWindow() | Out-Null; Start-Sleep -Milliseconds 500 }
    if (-not $proc.HasExited) { $proc.Kill() }
    Write-Log 'probe done (passive)'
    exit 0
}
# ctrl-hold starts immediately (it must already be down when the opening
# movie would start, or the codec-less playback attempt spams warning
# dialogs); it stays held through the title so read-skip fast-forwards.
[ProbeInput]::CtrlDown()
Start-Sleep -Milliseconds 2500
Capture 'probe-after-skip.png'

# Interleaved loop: dialogs get Enter (their default button is OK), the game
# window otherwise gets center clicks. Ctrl is held for the first half so the
# opening fast-forwards, then released so typewriter cadence is observable.
$dialogCount = 0
for ($i = 0; $i -lt $Clicks; $i++) {
    if ([ProbeInput]::ClickDialogOk()) {
        $dialogCount++
        Write-Log "dialog mouse-ok #$dialogCount (step $i)"
    }
    [ProbeInput]::PressEnter()
    [ProbeInput]::Click($cx, $cy)
    Start-Sleep -Milliseconds ([int]($ClickInterval * 1000))
    if ($i -eq 5) { Capture 'probe-title.png' }
    if ($i -eq 15) { Capture 'probe-mid.png' }
    if ($i -eq [int]($Clicks / 2)) {
        [ProbeInput]::CtrlUp()
        Write-Log 'ctrl released'
    }
}
[ProbeInput]::CtrlUp()
Write-Log "dialog total: $dialogCount"
Start-Sleep -Seconds $SettleSeconds
Capture 'probe-final.png'

# --- 6. cleanup ---
if (-not $KeepProcess) {
    if (-not $proc.HasExited) { $proc.CloseMainWindow() | Out-Null; Start-Sleep -Milliseconds 800 }
    if (-not $proc.HasExited) { $proc.Kill() }
    Write-Log 'process closed'
}
if ($null -ne $prevScreen) {
    Set-ItemProperty -Path $regPath -Name screen -Value $prevScreen -Type DWord
}
Write-Log 'probe done'
