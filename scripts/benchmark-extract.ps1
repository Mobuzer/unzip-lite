#requires -Version 7.0
<#
.SYNOPSIS
    UnzipLite 多文件解压资源与速度基准（Windows）。

.DESCRIPTION
    生成一个“大量小文件 + 若干较大文件”的测试 ZIP，用真实 release 版 unzip-lite.exe
    走界面自测入口解压到隔离的临时目录，并采样进程峰值工作集/私有内存与解压耗时。
    结果仅用于同机前后对比，不是所有压缩包的性能上限保证。

.PARAMETER Exe
    release 版 unzip-lite.exe 的路径，默认 target\release\unzip-lite.exe。

.PARAMETER OutDir
    结果输出目录，默认 %TEMP%\UnzipLiteBenchmark。

.PARAMETER SmallFiles
    小文件数量，默认 2000（每个 4 KiB）。
.PARAMETER LargeFiles
    大文件数量，默认 4（每个 16 MiB）。
.PARAMETER Repeat
    重复次数，默认 3，输出每次结果与中位数。

.EXAMPLE
    pwsh -File scripts\benchmark-extract.ps1
#>
param(
    [string]$Exe = "",
    [string]$OutDir = "",
    [int]$SmallFiles = 2000,
    [int]$LargeFiles = 4,
    [int]$Repeat = 3,
    [switch]$KeepWork
)

$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
if (-not $Exe) { $Exe = Join-Path $repo 'target\release\unzip-lite.exe' }
if (-not (Test-Path -LiteralPath $Exe)) {
    throw "找不到可执行文件：$Exe（请先运行 cargo build --release -p unzip-lite）"
}
$Exe = (Resolve-Path -LiteralPath $Exe).Path
if (-not $OutDir) { $OutDir = Join-Path $env:TEMP 'UnzipLiteBenchmark' }
New-Item -ItemType Directory -Path $OutDir -Force | Out-Null
$OutDir = (Resolve-Path -LiteralPath $OutDir).Path
$Repeat = [Math]::Max(1, $Repeat)

Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem

$script:SavedEnv = @{}
$envNames = @(
    'USERPROFILE', 'LOCALAPPDATA', 'APPDATA',
    'UNZIPLITE_SELFTEST_OPEN', 'UNZIPLITE_SELFTEST_DEST_DIR', 'UNZIPLITE_SELFTEST_EXIT_MS',
    'UNZIPLITE_SELFTEST_PASSWORD', 'UNZIPLITE_SELFTEST_DROP', 'UNZIPLITE_LANG',
    'UNZIPLITE_SELFTEST_FREE_BYTES', 'UNZIPLITE_SELFTEST_REPORT'
)
foreach ($n in $envNames) { $script:SavedEnv[$n] = [Environment]::GetEnvironmentVariable($n, 'Process') }

$work = Join-Path $env:TEMP ("UnzipLiteBench-" + [Guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Path $work -Force | Out-Null

function New-UlProfile([string]$Root, [string]$Name) {
    $profileDir = Join-Path $Root $Name
    $cfgDir = Join-Path $profileDir 'AppData\Roaming\UnzipLite'
    New-Item -ItemType Directory -Path $cfgDir -Force | Out-Null
    $text = @(
        'extract_subfolder=1', 'detail_view=0', 'conflict_policy=ask', 'auto_open_folder=0',
        'av_scan_enabled=0', 'update_check=0', 'welcome_seen=1',
        'last_extract_dir=', 'last_open_dir='
    ) -join "`n"
    Set-Content -LiteralPath (Join-Path $cfgDir 'settings.ini') -Value $text -Encoding ascii
    return $profileDir
}

function Set-UlEnv([string]$ProfileDir, [hashtable]$Extra) {
    $env:USERPROFILE = $ProfileDir
    $env:LOCALAPPDATA = Join-Path $ProfileDir 'AppData\Local'
    $env:APPDATA = Join-Path $ProfileDir 'AppData\Roaming'
    New-Item -ItemType Directory -Path $env:LOCALAPPDATA, $env:APPDATA -Force | Out-Null
    foreach ($n in @('UNZIPLITE_SELFTEST_OPEN', 'UNZIPLITE_SELFTEST_DEST_DIR', 'UNZIPLITE_SELFTEST_EXIT_MS',
            'UNZIPLITE_SELFTEST_PASSWORD', 'UNZIPLITE_SELFTEST_DROP', 'UNZIPLITE_LANG',
            'UNZIPLITE_SELFTEST_FREE_BYTES', 'UNZIPLITE_SELFTEST_REPORT')) {
        Remove-Item "Env:$n" -ErrorAction SilentlyContinue
    }
    foreach ($k in $Extra.Keys) { Set-Item "Env:$k" $Extra[$k] }
}

$smallSize = 4096
$largeSize = 16 * 1024 * 1024
$expectedFiles = $SmallFiles + $LargeFiles
$expectedBytes = [int64]$SmallFiles * $smallSize + [int64]$LargeFiles * $largeSize

try {
    foreach ($n in $envNames) { Remove-Item "Env:$n" -ErrorAction SilentlyContinue }

    # 生成测试 ZIP：小文件用 Optimal 压缩，大文件用 Fastest，模拟日常混合压缩包。
    $zipPath = Join-Path $work 'multi-bench.zip'
    Write-Host "生成基准压缩包：$SmallFiles 个小文件（4 KiB）+ $LargeFiles 个大文件（16 MiB）..."
    $fs = [System.IO.File]::Create($zipPath)
    $zip = New-Object System.IO.Compression.ZipArchive($fs, [System.IO.Compression.ZipArchiveMode]::Create)
    try {
        $smallEntryOpts = [System.IO.Compression.CompressionLevel]::Optimal
        # 预先准备几份 4 KiB 文本样本，避免在 PowerShell 里逐字节填充 2000 次。
        $smallSamples = @()
        for ($s = 0; $s -lt 8; $s++) {
            $unit = [System.Text.Encoding]::UTF8.GetBytes(("UnzipLite benchmark small file sample {0}. 多文件解压资源与速度基准。`n" -f $s))
            $buf = New-Object byte[] $smallSize
            for ($p = 0; $p -lt $smallSize; $p += $unit.Length) {
                $n = [Math]::Min($unit.Length, $smallSize - $p)
                [Array]::Copy($unit, 0, $buf, $p, $n)
            }
            $smallSamples += ,$buf
        }
        for ($i = 0; $i -lt $SmallFiles; $i++) {
            $dir = 'small/{0:d2}' -f ($i % 50)
            $name = '{0}/file_{1:d5}.txt' -f $dir, $i
            $entry = $zip.CreateEntry($name, $smallEntryOpts)
            $buf = $smallSamples[$i % $smallSamples.Count]
            $es = $entry.Open()
            $es.Write($buf, 0, $buf.Length)
            $es.Dispose()
        }
        $rng = [System.Random]::new(42)
        $chunk = New-Object byte[] (1024 * 1024)
        $rng.NextBytes($chunk)
        $fastOpts = [System.IO.Compression.CompressionLevel]::Fastest
        for ($j = 0; $j -lt $LargeFiles; $j++) {
            $entry = $zip.CreateEntry(('large/big_{0:d2}.bin' -f $j), $fastOpts)
            $es = $entry.Open()
            for ($m = 0; $m -lt 16; $m++) { $es.Write($chunk, 0, $chunk.Length) }
            $es.Dispose()
        }
    }
    finally {
        $zip.Dispose()
        $fs.Dispose()
    }
    $packedBytes = (Get-Item -LiteralPath $zipPath).Length
    Write-Host ("压缩包大小：{0:N1} MiB，解压后：{1:N1} MiB" -f ($packedBytes / 1MB), ($expectedBytes / 1MB))

    $sentinelRel = 'large\big_{0:d2}.bin' -f ($LargeFiles - 1)
    $results = @()
    for ($run = 1; $run -le $Repeat; $run++) {
        $destRoot = Join-Path $work ("out-{0}" -f $run)
        New-Item -ItemType Directory -Path $destRoot -Force | Out-Null
        $profileDir = New-UlProfile $work ("profile-{0}" -f $run)
        $dest = Join-Path $destRoot 'multi-bench'
        $sentinel = Join-Path $dest $sentinelRel
        Set-UlEnv $profileDir @{
            UNZIPLITE_SELFTEST_OPEN = $zipPath
            UNZIPLITE_SELFTEST_DEST_DIR = $destRoot
            UNZIPLITE_SELFTEST_EXIT_MS = '90000'
        }
        $sw = [System.Diagnostics.Stopwatch]::StartNew()
        $proc = Start-Process -FilePath $Exe -PassThru
        $peakWs = [int64]0
        $peakPrivate = [int64]0
        $done = $false
        $deadline = [DateTime]::UtcNow.AddSeconds(120)
        try {
            while (-not $proc.HasExited -and [DateTime]::UtcNow -lt $deadline) {
                try {
                    $proc.Refresh()
                    if ($proc.WorkingSet64 -gt $peakWs) { $peakWs = $proc.WorkingSet64 }
                    if ($proc.PrivateMemorySize64 -gt $peakPrivate) { $peakPrivate = $proc.PrivateMemorySize64 }
                }
                catch {}
                if (Test-Path -LiteralPath $sentinel) {
                    try {
                        if ((Get-Item -LiteralPath $sentinel).Length -eq $largeSize) { $done = $true; break }
                    }
                    catch {}
                }
                Start-Sleep -Milliseconds 30
            }
            $sw.Stop()
        }
        finally {
            if ($null -ne $proc -and -not $proc.HasExited) {
                try { $proc.Kill(); $proc.WaitForExit(3000) | Out-Null } catch {}
            }
        }
        if (-not $done) { throw "第 $run 次解压超时或进程异常退出（exit=$($proc.ExitCode)）" }

        $files = Get-ChildItem -LiteralPath $dest -Recurse -File
        $gotBytes = ($files | Measure-Object -Property Length -Sum).Sum
        if ($files.Count -ne $expectedFiles -or [int64]$gotBytes -ne $expectedBytes) {
            throw "第 $run 次输出校验失败：文件数 $($files.Count)/$expectedFiles，字节数 $gotBytes/$expectedBytes"
        }
        $elapsedMs = $sw.Elapsed.TotalMilliseconds
        # 自测入口在启动后固定等待 400ms + 1500ms 才开始解压，排掉这段等待便于和手工解压对比。
        $extractMs = [Math]::Max(0.0, $elapsedMs - 1900.0)
        $r = [pscustomobject]@{
            run = $run
            elapsed_ms = [Math]::Round($elapsedMs, 0)
            extract_ms = [Math]::Round($extractMs, 0)
            peak_working_set_mib = [Math]::Round($peakWs / 1MB, 1)
            peak_private_mib = [Math]::Round($peakPrivate / 1MB, 1)
            files = $files.Count
            bytes = [int64]$gotBytes
        }
        $results += $r
        Write-Host ("第 {0} 次：端到端 {1:N0} ms，扣除固定自测等待 {2:N0} ms，峰值工作集 {3:N1} MiB，峰值私有内存 {4:N1} MiB" -f $r.run, $r.elapsed_ms, $r.extract_ms, $r.peak_working_set_mib, $r.peak_private_mib)
    }

    function Get-Median($values) {
        $sorted = @($values | Sort-Object)
        $n = $sorted.Count
        if ($n % 2 -eq 1) { return $sorted[[int]($n / 2)] }
        return ($sorted[$n / 2 - 1] + $sorted[$n / 2]) / 2.0
    }
    $summary = [pscustomobject]@{
        version = (Get-Item -LiteralPath $Exe).VersionInfo.ProductVersion
        small_files = $SmallFiles
        small_file_bytes = $smallSize
        large_files = $LargeFiles
        large_file_bytes = $largeSize
        unpacked_bytes = $expectedBytes
        packed_bytes = $packedBytes
        repeat = $Repeat
        median_elapsed_ms = [Math]::Round((Get-Median ($results.elapsed_ms)), 0)
        median_extract_ms = [Math]::Round((Get-Median ($results.extract_ms)), 0)
        median_peak_working_set_mib = [Math]::Round((Get-Median ($results.peak_working_set_mib)), 1)
        median_peak_private_mib = [Math]::Round((Get-Median ($results.peak_private_mib)), 1)
        runs = $results
    }
    $jsonPath = Join-Path $OutDir 'benchmark-result.json'
    $summary | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $jsonPath -Encoding utf8
    Write-Host ''
    Write-Host ("汇总（{0} 次中位数）：解压约 {1:N0} ms（端到端 {2:N0} ms），峰值工作集 {3:N1} MiB，峰值私有内存 {4:N1} MiB" -f $Repeat, $summary.median_extract_ms, $summary.median_elapsed_ms, $summary.median_peak_working_set_mib, $summary.median_peak_private_mib)
    Write-Host "结果已写入：$jsonPath"
}
finally {
    foreach ($n in $envNames) { [Environment]::SetEnvironmentVariable($n, $script:SavedEnv[$n], 'Process') }
    if (-not $KeepWork -and (Test-Path -LiteralPath $work)) {
        Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
    }
}
