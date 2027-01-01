#requires -Version 7.0
<#
.SYNOPSIS
    UnzipLite 多格式多文件解压资源与速度基准（Windows）。

.DESCRIPTION
    由 bench_gen 生成相同目录结构的 ZIP / 7Z / TAR / TAR.GZ / TAR.BZ2 / TAR.XZ / TAR.ZST
    测试包（大量小文件 + 若干较大文件），再用真实 release 版 unzip-lite.exe 走界面自测
    入口逐个解压到隔离临时目录，记录端到端耗时、扣除固定自测等待后的解压耗时，以及
    进程峰值工作集/私有内存。结果用于同机前后对比，不代表所有压缩包的极限性能。

.PARAMETER Exe
    release 版 unzip-lite.exe 的路径，默认 target\release\unzip-lite.exe。

.PARAMETER OutDir
    结果输出目录，默认 %TEMP%\UnzipLiteBenchmark。

.PARAMETER SmallFiles
    小文件数量，默认 2000（每个 4 KiB）。
.PARAMETER LargeFiles
    大文件数量，默认 4（每个 16 MiB）。
.PARAMETER Repeat
    每种格式重复次数，默认 3，输出每次结果与中位数。
.PARAMETER Formats
    要测试的格式列表，默认全部：zip,7z,tar,tar.gz,tar.bz2,tar.xz,tar.zst。
.PARAMETER KeepWork
    保留生成的压缩包与解压输出目录（默认每个格式每次解压完清理输出以节省磁盘）。

.EXAMPLE
    pwsh -File scripts\benchmark-extract.ps1

.EXAMPLE
    pwsh -File scripts\benchmark-extract.ps1 -Formats zip,7z,tar.zst -Repeat 3
#>
param(
    [string]$Exe = "",
    [string]$OutDir = "",
    [int]$SmallFiles = 2000,
    [int]$LargeFiles = 4,
    [int]$Repeat = 3,
    [string[]]$Formats = @('zip', '7z', 'tar', 'tar.gz', 'tar.bz2', 'tar.xz', 'tar.zst'),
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
$SmallFiles = [Math]::Max(0, $SmallFiles)
$LargeFiles = [Math]::Max(1, $LargeFiles)

$formatDefs = [ordered]@{
    'zip'     = @{ label = 'ZIP';     file = 'multi-bench.zip';     gen = 'zip' }
    '7z'      = @{ label = '7Z';      file = 'multi-bench.7z';      gen = '7z' }
    'tar'     = @{ label = 'TAR';     file = 'multi-bench.tar';     gen = 'tar' }
    'tar.gz'  = @{ label = 'TAR.GZ';  file = 'multi-bench.tar.gz';  gen = 'tar.gz' }
    'tar.bz2' = @{ label = 'TAR.BZ2'; file = 'multi-bench.tar.bz2'; gen = 'tar.bz2' }
    'tar.xz'  = @{ label = 'TAR.XZ';  file = 'multi-bench.tar.xz';  gen = 'tar.xz' }
    'tar.zst' = @{ label = 'TAR.ZST'; file = 'multi-bench.tar.zst'; gen = 'tar.zst' }
}
$Formats = @($Formats | ForEach-Object { $_.Trim().ToLowerInvariant() } | Where-Object { $_ })
foreach ($f in $Formats) {
    if (-not $formatDefs.Contains($f)) { throw "不支持的基准格式：$f" }
}

$generator = Join-Path $repo 'target\release\bench_gen.exe'
if (-not (Test-Path -LiteralPath $generator)) {
    $cargo = Get-Command cargo -ErrorAction SilentlyContinue
    if (-not $cargo) {
        throw "找不到 $generator，请先运行：cargo build --release -p unzip-core --bin bench_gen"
    }
    Write-Host '首次运行：编译多格式基准样本生成器 bench_gen...'
    Push-Location $repo
    try {
        & $cargo.Source build --release -p unzip-core --bin bench_gen
        if ($LASTEXITCODE -ne 0) { throw '编译 bench_gen 失败' }
    }
    finally { Pop-Location }
}
$generator = (Resolve-Path -LiteralPath $generator).Path

$script:SavedEnv = @{}
$envNames = @(
    'USERPROFILE', 'LOCALAPPDATA', 'APPDATA',
    'UNZIPLITE_SELFTEST_OPEN', 'UNZIPLITE_SELFTEST_DEST_DIR', 'UNZIPLITE_SELFTEST_EXIT_MS',
    'UNZIPLITE_SELFTEST_PASSWORD', 'UNZIPLITE_SELFTEST_DROP', 'UNZIPLITE_LANG',
    'UNZIPLITE_SELFTEST_FREE_BYTES', 'UNZIPLITE_SELFTEST_REPORT', 'UNZIPLITE_SELFTEST_EXTRACT_MARKER'
)
foreach ($n in $envNames) { $script:SavedEnv[$n] = [Environment]::GetEnvironmentVariable($n, 'Process') }

$work = Join-Path $env:TEMP ("UnzipLiteBench-" + [Guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Path $work -Force | Out-Null
$archivesDir = Join-Path $work 'archives'
New-Item -ItemType Directory -Path $archivesDir -Force | Out-Null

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
            'UNZIPLITE_SELFTEST_FREE_BYTES', 'UNZIPLITE_SELFTEST_REPORT', 'UNZIPLITE_SELFTEST_EXTRACT_MARKER')) {
        Remove-Item "Env:$n" -ErrorAction SilentlyContinue
    }
    foreach ($k in $Extra.Keys) { Set-Item "Env:$k" $Extra[$k] }
}

function Get-Median($values) {
    $sorted = @($values | Sort-Object)
    $n = $sorted.Count
    $mid = [int][Math]::Floor($n / 2)
    if ($n % 2 -eq 1) { return $sorted[$mid] }
    return ($sorted[$mid - 1] + $sorted[$mid]) / 2.0
}

$smallSize = 4096
$largeSize = 16 * 1024 * 1024
$expectedFiles = $SmallFiles + $LargeFiles
$expectedBytes = [int64]$SmallFiles * $smallSize + [int64]$LargeFiles * $largeSize
$sentinelRel = 'large\big_{0:d2}.bin' -f ($LargeFiles - 1)
$formatSummaries = @()

try {
    foreach ($n in $envNames) { Remove-Item "Env:$n" -ErrorAction SilentlyContinue }

    Write-Host ("生成 {0} 种格式的基准压缩包：{1} 个小文件（4 KiB）+ {2} 个大文件（16 MiB）..." -f $Formats.Count, $SmallFiles, $LargeFiles)
    & $generator $archivesDir $SmallFiles $smallSize $LargeFiles 16 ($Formats -join ',')
    if ($LASTEXITCODE -ne 0) { throw "bench_gen 生成失败（exit=$LASTEXITCODE）" }
    Write-Host ("解压后总计：{0:N1} MiB / {1} 个文件" -f ($expectedBytes / 1MB), $expectedFiles)

    foreach ($fmt in $Formats) {
        $def = $formatDefs[$fmt]
        $archivePath = Join-Path $archivesDir $def.file
        if (-not (Test-Path -LiteralPath $archivePath)) { throw "缺少基准压缩包：$archivePath" }
        $packedBytes = (Get-Item -LiteralPath $archivePath).Length
        Write-Host ''
        Write-Host ("=== {0}：压缩包 {1:N1} MiB ===" -f $def.label, ($packedBytes / 1MB))
        $results = @()
        for ($run = 1; $run -le $Repeat; $run++) {
            $destRoot = Join-Path $work ("out-{0}-{1}" -f $fmt.Replace('.', '-'), $run)
            New-Item -ItemType Directory -Path $destRoot -Force | Out-Null
            $profileDir = New-UlProfile $work ("profile-{0}-{1}" -f $fmt.Replace('.', '-'), $run)
            $dest = Join-Path $destRoot 'multi-bench'
            $sentinel = Join-Path $dest $sentinelRel
            $markerPath = Join-Path $work ("start-{0}-{1}.txt" -f $fmt.Replace(".", "-"), $run)
            Remove-Item -LiteralPath $markerPath -Force -ErrorAction SilentlyContinue
            Set-UlEnv $profileDir @{
                UNZIPLITE_SELFTEST_OPEN = $archivePath
                UNZIPLITE_SELFTEST_DEST_DIR = $destRoot
                UNZIPLITE_SELFTEST_EXIT_MS = '180000'
                UNZIPLITE_SELFTEST_EXTRACT_MARKER = $markerPath
            }
            $sw = [System.Diagnostics.Stopwatch]::StartNew()
            $proc = Start-Process -FilePath $Exe -PassThru
            $peakWs = [int64]0
            $peakPrivate = [int64]0
            $done = $false
            $doneMs = 0.0
            $extractStartMs = $null
            $deadline = [DateTime]::UtcNow.AddSeconds(180)
            try {
                while (-not $proc.HasExited -and [DateTime]::UtcNow -lt $deadline) {
                    try {
                        $proc.Refresh()
                        if ($proc.WorkingSet64 -gt $peakWs) { $peakWs = $proc.WorkingSet64 }
                        if ($proc.PrivateMemorySize64 -gt $peakPrivate) { $peakPrivate = $proc.PrivateMemorySize64 }
                    }
                    catch {}
                    if ($null -eq $extractStartMs -and (Test-Path -LiteralPath $markerPath)) {
                        $extractStartMs = $sw.Elapsed.TotalMilliseconds
                    }
                    if (Test-Path -LiteralPath $sentinel) {
                        try {
                            if ((Get-Item -LiteralPath $sentinel).Length -eq $largeSize) {
                                $doneMs = $sw.Elapsed.TotalMilliseconds
                                $done = $true
                                break
                            }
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
            if (-not $done) { throw "$($def.label) 第 $run 次解压超时或进程异常退出（exit=$($proc.ExitCode)）" }

            $files = Get-ChildItem -LiteralPath $dest -Recurse -File
            $gotBytes = ($files | Measure-Object -Property Length -Sum).Sum
            if ($files.Count -ne $expectedFiles -or [int64]$gotBytes -ne $expectedBytes) {
                throw "$($def.label) 第 $run 次输出校验失败：文件数 $($files.Count)/$expectedFiles，字节数 $gotBytes/$expectedBytes"
            }
            if ($null -eq $extractStartMs) { throw "$($def.label) 第 $run 次未检测到解压开始标记" }
            $elapsedMs = $doneMs
            # 以应用写入“开始解压”标记的时刻为起点，排除启动、打开与列目录耗时。
            $extractMs = [Math]::Max(0.0, $doneMs - [double]$extractStartMs)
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
            Write-Host ("  第 {0} 次：端到端 {1:N0} ms，解压实际耗时 {2:N0} ms，峰值工作集 {3:N1} MiB，峰值私有 {4:N1} MiB" -f $r.run, $r.elapsed_ms, $r.extract_ms, $r.peak_working_set_mib, $r.peak_private_mib)
            if (-not $KeepWork) {
                Remove-Item -LiteralPath $destRoot -Recurse -Force -ErrorAction SilentlyContinue
                Remove-Item -LiteralPath $profileDir -Recurse -Force -ErrorAction SilentlyContinue
            }
        }
        $summary = [pscustomobject]@{
            format = $fmt
            label = $def.label
            archive = $def.file
            packed_bytes = $packedBytes
            unpacked_bytes = $expectedBytes
            files = $expectedFiles
            median_elapsed_ms = [Math]::Round((Get-Median ($results.elapsed_ms)), 0)
            median_extract_ms = [Math]::Round((Get-Median ($results.extract_ms)), 0)
            median_peak_working_set_mib = [Math]::Round((Get-Median ($results.peak_working_set_mib)), 1)
            median_peak_private_mib = [Math]::Round((Get-Median ($results.peak_private_mib)), 1)
            runs = $results
        }
        $formatSummaries += $summary
        Write-Host ("  {0} 汇总：中位解压 {1:N0} ms，峰值工作集 {2:N1} MiB，峰值私有 {3:N1} MiB" -f $def.label, $summary.median_extract_ms, $summary.median_peak_working_set_mib, $summary.median_peak_private_mib)
    }

    $exeHash = (Get-FileHash -LiteralPath $Exe -Algorithm SHA256).Hash.ToLowerInvariant()
    $overall = [pscustomobject]@{
        version = (Get-Item -LiteralPath $Exe).VersionInfo.ProductVersion
        exe_sha256 = $exeHash
        generated_at = [DateTime]::Now.ToString('yyyy-MM-dd HH:mm:ss')
        small_files = $SmallFiles
        small_file_bytes = $smallSize
        large_files = $LargeFiles
        large_file_bytes = $largeSize
        unpacked_bytes = $expectedBytes
        repeat = $Repeat
        formats = $formatSummaries
    }
    $jsonPath = Join-Path $OutDir 'benchmark-result.json'
    $overall | ConvertTo-Json -Depth 7 | Set-Content -LiteralPath $jsonPath -Encoding utf8
    Write-Host ''
    Write-Host ("多格式基准完成，结果已写入：{0}" -f $jsonPath)
}
finally {
    foreach ($n in $envNames) { [Environment]::SetEnvironmentVariable($n, $script:SavedEnv[$n], 'Process') }
    if (-not $KeepWork -and (Test-Path -LiteralPath $work)) {
        Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
    }
}
