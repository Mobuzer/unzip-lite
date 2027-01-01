#requires -Version 7.0
<#
.SYNOPSIS
    UnzipLite 图形界面冒烟测试（Windows）。

.DESCRIPTION
    使用 release 版 unzip-lite.exe 在隔离的用户配置目录里运行以下场景，并保存截图：
      1. 解压冲突策略「保留较新」：不覆盖本机较新的同名文件；
      2. 高压缩比压缩包：弹出「解压前请确认」，未确认前不写出文件；
      3. 目标磁盘空间不足：弹出「解压前请确认」，默认取消且不写出文件；
      4. 最近压缩包 →「今日新增」：清空需二次确认，写入 hidden_today，不删除原文件；
      5. 英文界面启动：程序目录 language.txt 为 en 时显示英文，旧 settings.ini 的 language=zh 被忽略；
      6. 中文界面启动：language.txt 为 zh 时显示中文，旧 settings.ini 的 language=en 被忽略；
      7. 单实例：已有主窗口时再次双击只激活已有窗口并退出第二个进程；
      8. 只读便携目录：程序可以启动，目录不可写入。

.PARAMETER Exe
    release 版 unzip-lite.exe 的路径，默认 target\release\unzip-lite.exe。

.PARAMETER OutDir
    截图输出目录，默认 %TEMP%\UnzipLiteSmokeShots。

.PARAMETER KeepWork
    保留临时夹具目录，便于排查失败。

.EXAMPLE
    pwsh -File scripts\smoke-test-gui.ps1
#>
param(
    [string]$Exe = "",
    [string]$OutDir = "",
    [switch]$KeepWork
)

$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
if (-not $Exe) { $Exe = Join-Path $repo 'target\release\unzip-lite.exe' }
if (-not (Test-Path -LiteralPath $Exe)) {
    throw "找不到可执行文件：$Exe（请先运行 cargo build --release -p unzip-lite）"
}
$Exe = (Resolve-Path -LiteralPath $Exe).Path
if (-not $OutDir) { $OutDir = Join-Path $env:TEMP 'UnzipLiteSmokeShots' }
New-Item -ItemType Directory -Path $OutDir -Force | Out-Null
$OutDir = (Resolve-Path -LiteralPath $OutDir).Path

Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem

Add-Type @"
using System;
using System.Text;
using System.Runtime.InteropServices;
public class UlSmokeWin {
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
    public delegate bool EnumProc(IntPtr h, IntPtr l);
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc cb, IntPtr l);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetClassName(IntPtr h, StringBuilder sb, int n);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT rect);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr hWnd, IntPtr hdc, uint flags);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr hWnd, uint msg, IntPtr wParam, IntPtr lParam);
    [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr hWnd, ref POINT p);
    [DllImport("user32.dll")] public static extern bool SetThreadDpiAwarenessContext(IntPtr value);
    public static IntPtr FindWindow(uint pid) {
        IntPtr found = IntPtr.Zero;
        EnumWindows((h, l) => {
            uint p; GetWindowThreadProcessId(h, out p);
            if (p == pid && IsWindowVisible(h)) {
                var c = new StringBuilder(256); GetClassName(h, c, 256);
                if (c.ToString() == "Window Class") { found = h; return false; }
            }
            return true;
        }, IntPtr.Zero);
        return found;
    }
}
"@
try { [void][UlSmokeWin]::SetThreadDpiAwarenessContext([IntPtr](-4)) } catch {}

function Assert-True([bool]$Condition, [string]$Message) {
    if (-not $Condition) { throw $Message }
}

function Wait-UlWindow([int]$ProcessId, [int]$TimeoutMs = 10000) {
    $deadline = [DateTime]::UtcNow.AddMilliseconds($TimeoutMs)
    while ([DateTime]::UtcNow -lt $deadline) {
        $h = [UlSmokeWin]::FindWindow([uint32]$ProcessId)
        if ($h -ne [IntPtr]::Zero) { return $h }
        Start-Sleep -Milliseconds 150
    }
    throw "未找到 UnzipLite 窗口（进程 $ProcessId）"
}

function Save-UlShot([IntPtr]$Hwnd, [string]$Path) {
    $r = New-Object UlSmokeWin+RECT
    [void][UlSmokeWin]::GetWindowRect($Hwnd, [ref]$r)
    $w = $r.Right - $r.Left; $h = $r.Bottom - $r.Top
    Assert-True ($w -gt 0 -and $h -gt 0) "窗口尺寸无效：${w}x${h}"
    $bmp = New-Object System.Drawing.Bitmap($w, $h)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $hdc = $g.GetHdc()
    [void][UlSmokeWin]::PrintWindow($Hwnd, $hdc, 2)
    $g.ReleaseHdc($hdc); $g.Dispose()
    $bmp.Save($Path, [System.Drawing.Imaging.ImageFormat]::Png); $bmp.Dispose()
    Write-Host "  截图：$Path (${w}x${h})"
}

# 参考窗口尺寸下的物理截图坐标（1180x800 逻辑窗口、125% 缩放）。
function Click-UlRef([IntPtr]$Hwnd, [int]$RefX, [int]$RefY, [string]$Label) {
    $wr = New-Object UlSmokeWin+RECT
    [void][UlSmokeWin]::GetWindowRect($Hwnd, [ref]$wr)
    $sx = ($wr.Right - $wr.Left) / 1493.0
    $sy = ($wr.Bottom - $wr.Top) / 1047.0
    $x = [int]([Math]::Round($RefX * $sx))
    $y = [int]([Math]::Round($RefY * $sy))
    $pt = New-Object UlSmokeWin+POINT
    [void][UlSmokeWin]::ClientToScreen($Hwnd, [ref]$pt)
    $cx = $x - ($pt.X - $wr.Left)
    $cy = $y - ($pt.Y - $wr.Top)
    $lp = [IntPtr](($cy -shl 16) -bor ($cx -band 0xFFFF))
    [void][UlSmokeWin]::PostMessage($Hwnd, 0x0200, [IntPtr]::Zero, $lp)
    Start-Sleep -Milliseconds 60
    [void][UlSmokeWin]::PostMessage($Hwnd, 0x0201, [IntPtr]1, $lp)
    Start-Sleep -Milliseconds 60
    [void][UlSmokeWin]::PostMessage($Hwnd, 0x0202, [IntPtr]::Zero, $lp)
    Start-Sleep -Milliseconds 250
    Write-Host "  点击：$Label"
}

function New-UlProfile([string]$Root, [string]$Name, [string]$Conflict = 'ask', [string]$UpdateCheck = '0') {
    $profileDir = Join-Path $Root $Name
    $cfgDir = Join-Path $profileDir 'AppData\Roaming\UnzipLite'
    New-Item -ItemType Directory -Path $cfgDir -Force | Out-Null
    $text = @(
        'extract_subfolder=1',
        'detail_view=0',
        "conflict_policy=$Conflict",
        'auto_open_folder=0',
        'av_scan_enabled=0',
        "update_check=$UpdateCheck",
        'welcome_seen=1',
        'last_extract_dir=',
        'last_open_dir='
    ) -join "`n"
    Set-Content -LiteralPath (Join-Path $cfgDir 'settings.ini') -Value $text -Encoding ascii
    return $profileDir
}

$script:SavedEnv = @{}
$script:EnvNames = @(
    'USERPROFILE', 'LOCALAPPDATA', 'APPDATA',
    'UNZIPLITE_SELFTEST_OPEN', 'UNZIPLITE_SELFTEST_DEST_DIR', 'UNZIPLITE_SELFTEST_EXIT_MS',
    'UNZIPLITE_SELFTEST_PASSWORD', 'UNZIPLITE_SELFTEST_DROP', 'UNZIPLITE_LANG',
    'UNZIPLITE_SELFTEST_FREE_BYTES', 'UNZIPLITE_SELFTEST_REPORT'
)

function Save-Env {
    foreach ($n in $script:EnvNames) { $script:SavedEnv[$n] = [Environment]::GetEnvironmentVariable($n, 'Process') }
}
function Restore-Env {
    foreach ($n in $script:EnvNames) { [Environment]::SetEnvironmentVariable($n, $script:SavedEnv[$n], 'Process') }
}

function Start-UlApp([string]$ExePath, [string]$ProfileDir, [hashtable]$ExtraEnv = @{}) {
    $env:USERPROFILE = $ProfileDir
    $env:LOCALAPPDATA = Join-Path $ProfileDir 'AppData\Local'
    $env:APPDATA = Join-Path $ProfileDir 'AppData\Roaming'
    New-Item -ItemType Directory -Path $env:LOCALAPPDATA, $env:APPDATA -Force | Out-Null
    foreach ($n in @('UNZIPLITE_SELFTEST_OPEN', 'UNZIPLITE_SELFTEST_DEST_DIR', 'UNZIPLITE_SELFTEST_EXIT_MS', 'UNZIPLITE_SELFTEST_PASSWORD', 'UNZIPLITE_SELFTEST_DROP', 'UNZIPLITE_LANG', 'UNZIPLITE_SELFTEST_FREE_BYTES', 'UNZIPLITE_SELFTEST_REPORT')) {
        Remove-Item "Env:$n" -ErrorAction SilentlyContinue
    }
    foreach ($k in $ExtraEnv.Keys) { Set-Item "Env:$k" $ExtraEnv[$k] }
    return Start-Process -FilePath $ExePath -PassThru
}

function Stop-UlApp($Process) {
    if ($null -eq $Process) { return }
    if (-not $Process.HasExited) { try { $Process.Kill(); $Process.WaitForExit(3000) | Out-Null } catch {} }
}

$work = Join-Path $env:TEMP ("UnzipLiteSmoke-" + [Guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Path $work -Force | Out-Null
$roDir = Join-Path $work 'portable-readonly'
$roAclApplied = $false

Save-Env
try {
    # ---------- 1. 冲突策略 keepnewer ----------
    Write-Host '[1/8] 解压冲突：保留较新文件'
    $src = Join-Path $work 'conflict-src'
    New-Item -ItemType Directory -Path $src -Force | Out-Null
    Set-Content -LiteralPath (Join-Path $src 'hello.txt') -Value 'from-archive' -Encoding ascii
    $conflictZip = Join-Path $work 'conflict.zip'
    Compress-Archive -Path (Join-Path $src '*') -DestinationPath $conflictZip -Force
    Start-Sleep -Milliseconds 1100
    $destRoot = Join-Path $work 'out-conflict'
    $destDir = Join-Path $destRoot 'conflict'
    New-Item -ItemType Directory -Path $destDir -Force | Out-Null
    $localFile = Join-Path $destDir 'hello.txt'
    Set-Content -LiteralPath $localFile -Value 'local-newer' -Encoding ascii
    $profile1 = New-UlProfile $work 'p-conflict' -Conflict 'keepnewer'
    $p1 = Start-UlApp $Exe $profile1 @{
        UNZIPLITE_SELFTEST_OPEN = $conflictZip
        UNZIPLITE_SELFTEST_DEST_DIR = $destRoot
        UNZIPLITE_SELFTEST_EXIT_MS = '7000'
    }
    $h1 = Wait-UlWindow $p1.Id
    Start-Sleep -Milliseconds 3800
    Save-UlShot $h1 (Join-Path $OutDir '01-conflict-keepnewer.png')
    Assert-True ((Get-Content -LiteralPath $localFile -Raw).Trim() -eq 'local-newer') '冲突策略没有保留本机较新的文件'
    Assert-True ($p1.WaitForExit(6000)) '解压自测进程未按时退出'
    Assert-True ($p1.ExitCode -eq 0) "解压自测退出码异常：$($p1.ExitCode)"
    Stop-UlApp $p1

    # ---------- 2. 高压缩比预检 ----------
    Write-Host '[2/8] 解压前检查：高压缩比压缩包被拦截'
    $bombZip = Join-Path $work 'Bomb.zip'
    $fs = [System.IO.File]::Create($bombZip)
    $zip = New-Object System.IO.Compression.ZipArchive($fs, [System.IO.Compression.ZipArchiveMode]::Create)
    $entry = $zip.CreateEntry('big.txt', [System.IO.Compression.CompressionLevel]::Fastest)
    $es = $entry.Open()
    $buf = New-Object byte[] (1024 * 1024)
    for ($i = 0; $i -lt 1100; $i++) { $es.Write($buf, 0, $buf.Length) }
    $es.Dispose(); $zip.Dispose(); $fs.Dispose()
    $bombDestRoot = Join-Path $work 'out-bomb'
    $profile2 = New-UlProfile $work 'p-bomb' -Conflict 'ask'
    $p2 = Start-UlApp $Exe $profile2 @{
        UNZIPLITE_SELFTEST_OPEN = $bombZip
        UNZIPLITE_SELFTEST_DEST_DIR = $bombDestRoot
        UNZIPLITE_SELFTEST_EXIT_MS = '5500'
    }
    $h2 = Wait-UlWindow $p2.Id
    Start-Sleep -Milliseconds 4200
    Save-UlShot $h2 (Join-Path $OutDir '02-risk-high-ratio.png')
    Assert-True (-not (Test-Path -LiteralPath (Join-Path $bombDestRoot 'Bomb'))) '风险确认前不应开始写出解压结果'
    Assert-True ($p2.WaitForExit(5000)) '风险预检自测进程未按时退出'
    Stop-UlApp $p2

    # ---------- 3. 磁盘可用空间不足预检（用测试环境变量注入小可用空间，避免真写满磁盘） ----------
    Write-Host '[3/8] 解压前检查：目标磁盘空间不足被拦截'
    $lowDiskDestRoot = Join-Path $work 'out-lowdisk'
    $profileLowDisk = New-UlProfile $work 'p-lowdisk' -Conflict 'ask'
    $pLowDisk = Start-UlApp $Exe $profileLowDisk @{
        UNZIPLITE_SELFTEST_OPEN = $conflictZip
        UNZIPLITE_SELFTEST_DEST_DIR = $lowDiskDestRoot
        UNZIPLITE_SELFTEST_FREE_BYTES = '1'
        UNZIPLITE_SELFTEST_EXIT_MS = '5500'
    }
    $hLowDisk = Wait-UlWindow $pLowDisk.Id
    Start-Sleep -Milliseconds 4200
    Save-UlShot $hLowDisk (Join-Path $OutDir '03-risk-disk-low.png')
    Assert-True (-not (Test-Path -LiteralPath (Join-Path $lowDiskDestRoot 'conflict'))) '磁盘不足风险确认前不应开始写出解压结果'
    Assert-True ($pLowDisk.WaitForExit(5000)) '磁盘不足预检自测进程未按时退出'
    Stop-UlApp $pLowDisk

    # ---------- 4. 最近压缩包 → 今日新增 → 清空二次确认 ----------
    Write-Host '[4/8] 最近压缩包：今日新增清空需二次确认且不删文件'
    $profile3 = New-UlProfile $work 'p-recent' -Conflict 'ask'
    $desktop = Join-Path $profile3 'Desktop'
    New-Item -ItemType Directory -Path $desktop, (Join-Path $profile3 'Downloads') -Force | Out-Null
    $todayZip = Join-Path $desktop 'today.zip'
    Copy-Item -LiteralPath $bombZip -Destination $todayZip
    # 覆盖成小压缩包，避免只清理列表也必须读 10 MB 文件；保留今天创建时间。
    $recentZip = Join-Path $desktop 'recent.zip'
    Copy-Item -LiteralPath $conflictZip -Destination $recentZip
    (Get-Item -LiteralPath $recentZip).LastWriteTime = [datetime]'2025-03-04 05:06'
    $setupText = @(
        'extract_subfolder=1', 'detail_view=0', 'conflict_policy=ask', 'auto_open_folder=0',
        'av_scan_enabled=0', 'update_check=0', 'welcome_seen=1',
        'last_extract_dir=', 'last_open_dir=',
        ("recent_opened={0}`t{1}" -f [DateTimeOffset]::UtcNow.ToUnixTimeSeconds(), $recentZip)
    ) -join "`n"
    Set-Content -LiteralPath (Join-Path $profile3 'AppData\Roaming\UnzipLite\settings.ini') -Value $setupText -Encoding utf8
    $p3 = Start-UlApp $Exe $profile3 @{ UNZIPLITE_SELFTEST_EXIT_MS = '12000' }
    $h3 = Wait-UlWindow $p3.Id
    Start-Sleep -Milliseconds 1500
    Click-UlRef $h3 145 64 '最近压缩包'
    Start-Sleep -Milliseconds 400
    Click-UlRef $h3 1077 234 '今日新增页签'
    Start-Sleep -Milliseconds 400
    Save-UlShot $h3 (Join-Path $OutDir '04-today-list.png')
    Click-UlRef $h3 895 844 '清空列表（第一次）'
    Start-Sleep -Milliseconds 250
    Save-UlShot $h3 (Join-Path $OutDir '05-today-clear-armed.png')
    Click-UlRef $h3 895 844 '清空列表（第二次确认）'
    Start-Sleep -Milliseconds 500
    Save-UlShot $h3 (Join-Path $OutDir '06-today-cleared.png')
    $settings3 = Get-Content -LiteralPath (Join-Path $profile3 'AppData\Roaming\UnzipLite\settings.ini') -Raw
    Assert-True ($settings3 -match '(?m)^hidden_today=') '清空今日列表后 settings.ini 没有保存 hidden_today'
    Assert-True (Test-Path -LiteralPath $todayZip) '清空今日列表不应删除原压缩包文件'
    Stop-UlApp $p3

    # ---------- 5. 安装语言 language.txt 优先：英文界面忽略旧 settings.ini 的 language=zh ----------
    Write-Host '[5/8] 英文界面启动（language.txt=en 优先于旧 settings.ini 的 language=zh）'
    $enBin = Join-Path $work 'en-bin'
    New-Item -ItemType Directory -Path $enBin -Force | Out-Null
    $enExe = Join-Path $enBin 'UnzipLite.exe'
    Copy-Item -LiteralPath $Exe -Destination $enExe
    Set-Content -LiteralPath (Join-Path $enBin 'language.txt') -Value 'en' -Encoding ascii
    $profile4 = New-UlProfile $work 'p-en' -Conflict 'keepnewer'
    $settings4Path = Join-Path $profile4 'AppData\Roaming\UnzipLite\settings.ini'
    Add-Content -LiteralPath $settings4Path -Value 'language=zh' -Encoding ascii
    $report4 = Join-Path $work 'report-en.txt'
    $p4 = Start-UlApp $enExe $profile4 @{ UNZIPLITE_SELFTEST_REPORT = $report4; UNZIPLITE_SELFTEST_EXIT_MS = '3500' }
    $h4 = Wait-UlWindow $p4.Id
    Start-Sleep -Milliseconds 1600
    Save-UlShot $h4 (Join-Path $OutDir '07-english-main.png')
    Assert-True (-not $p4.HasExited) '英文界面进程提前退出'
    Assert-True (Test-Path -LiteralPath $report4) '英文界面未写出语言自测报告'
    Assert-True ((Get-Content -LiteralPath $report4 -Raw).Trim() -eq 'english=true') "language.txt=en 未生效：$(Get-Content -LiteralPath $report4 -Raw)"
    Assert-True ($p4.WaitForExit(5000)) '英文界面自测进程未按时退出'
    Assert-True ($p4.ExitCode -eq 0) "英文界面退出码异常：$($p4.ExitCode)"
    $settings4 = Get-Content -LiteralPath $settings4Path -Raw
    Assert-True ($settings4 -notmatch '(?m)^language=') 'settings.ini 不应再写入或保留旧的 language= 设置'
    Stop-UlApp $p4

    # ---------- 6. 安装语言 language.txt 优先：中文界面忽略旧 settings.ini 的 language=en ----------
    Write-Host '[6/8] 中文界面启动（language.txt=zh 优先于旧 settings.ini 的 language=en）'
    $zhBin = Join-Path $work 'zh-bin'
    New-Item -ItemType Directory -Path $zhBin -Force | Out-Null
    $zhExe = Join-Path $zhBin 'UnzipLite.exe'
    Copy-Item -LiteralPath $Exe -Destination $zhExe
    Set-Content -LiteralPath (Join-Path $zhBin 'language.txt') -Value 'zh' -Encoding ascii
    $profileZh = New-UlProfile $work 'p-zh' -Conflict 'keepnewer'
    $settingsZhPath = Join-Path $profileZh 'AppData\Roaming\UnzipLite\settings.ini'
    Add-Content -LiteralPath $settingsZhPath -Value 'language=en' -Encoding ascii
    $reportZh = Join-Path $work 'report-zh.txt'
    $pZh = Start-UlApp $zhExe $profileZh @{ UNZIPLITE_SELFTEST_REPORT = $reportZh; UNZIPLITE_SELFTEST_EXIT_MS = '3500' }
    $hZh = Wait-UlWindow $pZh.Id
    Start-Sleep -Milliseconds 1600
    Save-UlShot $hZh (Join-Path $OutDir '08-chinese-ignores-old-setting.png')
    Assert-True (Test-Path -LiteralPath $reportZh) '中文界面未写出语言自测报告'
    Assert-True ((Get-Content -LiteralPath $reportZh -Raw).Trim() -eq 'english=false') "language.txt=zh 未生效：$(Get-Content -LiteralPath $reportZh -Raw)"
    Assert-True ($pZh.WaitForExit(5000)) '中文界面自测进程未按时退出'
    Assert-True ($pZh.ExitCode -eq 0) "中文界面退出码异常：$($pZh.ExitCode)"
    $settingsZh = Get-Content -LiteralPath $settingsZhPath -Raw
    Assert-True ($settingsZh -notmatch '(?m)^language=') 'settings.ini 不应再写入或保留旧的 language= 设置'
    Stop-UlApp $pZh

    # ---------- 7. 单实例：再次双击不打开第二个窗口 ----------
    Write-Host '[7/8] 单实例：再次启动只激活已有窗口'
    $profileSingle = New-UlProfile $work 'p-single' -Conflict 'ask'
    $pSingle1 = Start-UlApp $Exe $profileSingle @{ UNZIPLITE_SELFTEST_EXIT_MS = '12000' }
    $hSingle = Wait-UlWindow $pSingle1.Id
    Start-Sleep -Milliseconds 500
    $pSingle2 = Start-UlApp $Exe $profileSingle @{}
    Assert-True ($pSingle2.WaitForExit(6000)) '单实例：第二次启动的进程未及时退出'
    Assert-True ($pSingle2.ExitCode -eq 0) "单实例：第二次启动退出码异常：$($pSingle2.ExitCode)"
    Assert-True (-not $pSingle1.HasExited) '单实例：第二次启动不应关闭已有窗口'
    Assert-True ([UlSmokeWin]::FindWindow([uint32]$pSingle2.Id) -eq [IntPtr]::Zero) '单实例：第二个进程不应创建新窗口'
    Assert-True ([UlSmokeWin]::FindWindow([uint32]$pSingle1.Id) -ne [IntPtr]::Zero) '单实例：已有主窗口不应消失'
    Start-Sleep -Milliseconds 300
    Save-UlShot $hSingle (Join-Path $OutDir '09-single-instance.png')
    Stop-UlApp $pSingle1

    # ---------- 8. 只读便携目录 ----------
    Write-Host '[8/8] 只读便携目录启动'
    New-Item -ItemType Directory -Path $roDir -Force | Out-Null
    $roExe = Join-Path $roDir 'UnzipLite.exe'
    Copy-Item -LiteralPath $Exe -Destination $roExe
    $user = $env:USERNAME
    icacls $roDir /deny "${user}:(OI)(CI)(W,AD,WD,DC)" | Out-Null
    $roAclApplied = $true
    # 目录被拒绝写入时，可执行文件也要保持可读可执行。
    icacls $roExe /inheritance:r /grant "${user}:(RX)" /grant '*S-1-5-18:(F)' /grant '*S-1-5-32-544:(F)' | Out-Null
    $denied = $false
    try { [System.IO.File]::WriteAllText((Join-Path $roDir 'write-probe.txt'), 'x') } catch { $denied = $true }
    Assert-True $denied '只读便携目录仍然可写，测试夹具权限没有生效'
    $profile5 = New-UlProfile $work 'p-readonly' -Conflict 'ask'
    $p5 = Start-UlApp $roExe $profile5 @{ UNZIPLITE_SELFTEST_EXIT_MS = '4000' }
    $h5 = Wait-UlWindow $p5.Id
    Start-Sleep -Milliseconds 1800
    Save-UlShot $h5 (Join-Path $OutDir '10-portable-readonly.png')
    Assert-True (-not $p5.HasExited) '只读便携目录中的程序提前退出'
    Assert-True ($p5.WaitForExit(5000)) '只读便携目录自测进程未按时退出'
    Assert-True ($p5.ExitCode -eq 0) "只读便携目录退出码异常：$($p5.ExitCode)"
    Stop-UlApp $p5

    Write-Host "GUI 冒烟测试全部通过，截图位于：$OutDir"
}
finally {
    if ($roAclApplied -and (Test-Path -LiteralPath $roDir)) {
        & icacls $roDir /reset /T /Q | Out-Null
    }
    Restore-Env
    if (-not $KeepWork -and (Test-Path -LiteralPath $work)) {
        Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
    }
}
