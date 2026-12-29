# UnzipLite 资源管理器集成脚本（只写当前用户 HKCU，不需要管理员权限，不涉及 COM）
# 功能：
#   1. 右键菜单（经典 verb，Win11 在“显示更多选项”/Shift+右键中可见）：
#        “解压到当前文件夹 (UnzipLite)”  -> --extract-here
#        “解压到单独文件夹 (UnzipLite)”  -> --extract-folder
#   2. “打开方式”登记（Applications\UnzipLite.exe + OpenWithProgids）：
#        右键压缩包 → 打开方式 里出现 UnzipLite；选“选择其他应用 → 在电脑上选择应用”也能选到 exe
#        并可通过“始终使用”设为默认（这一步由 Windows 弹窗完成，不由本脚本强行写）
#   3. “发送到”菜单快捷方式（支持多选压缩包批量解压）：
#        右键压缩包 → 发送到 → “解压到单独文件夹 (UnzipLite)” / “解压到当前文件夹 (UnzipLite)”
# 用法：
#   powershell -ExecutionPolicy Bypass -File scripts\install-context-menu.ps1
#   powershell -ExecutionPolicy Bypass -File scripts\install-context-menu.ps1 -ExePath "D:\路径\UnzipLite.exe"
#   powershell -ExecutionPolicy Bypass -File scripts\install-context-menu.ps1 -Uninstall
param(
    [string]$ExePath = "",
    [switch]$Uninstall
)

$ErrorActionPreference = "Stop"

$exts = @(
    ".zip", ".7z", ".rar", ".tar", ".gz", ".tgz", ".bz2", ".tbz2", ".tbz",
    ".xz", ".txz", ".zst", ".tzst"
)

if ($Uninstall) {
    $sendTo = [Environment]::GetFolderPath('SendTo')
    foreach ($name in @("解压到单独文件夹 (UnzipLite).lnk", "解压到当前文件夹 (UnzipLite).lnk")) {
        Remove-Item -LiteralPath (Join-Path $sendTo $name) -Force -ErrorAction SilentlyContinue
    }
    foreach ($ext in $exts) {
        $base = "HKCU:\Software\Classes\SystemFileAssociations\$ext"
        Remove-Item -LiteralPath "$base\shell\UnzipLite.Here" -Recurse -Force -ErrorAction SilentlyContinue
        Remove-Item -LiteralPath "$base\shell\UnzipLite.Folder" -Recurse -Force -ErrorAction SilentlyContinue
        Remove-ItemProperty -LiteralPath "$base\OpenWithProgids" -Name "UnzipLite.Archive" -Force -ErrorAction SilentlyContinue
    }
    Remove-Item -LiteralPath "HKCU:\Software\Classes\Applications\UnzipLite.exe" -Recurse -Force -ErrorAction SilentlyContinue
    Remove-Item -LiteralPath "HKCU:\Software\Classes\UnzipLite.Archive" -Recurse -Force -ErrorAction SilentlyContinue
    Write-Host "已移除 UnzipLite 的右键菜单和打开方式登记。"
    exit 0
}

if ([string]::IsNullOrWhiteSpace($ExePath)) {
    $root = Split-Path -Parent $PSScriptRoot
    $candidates = @()
    foreach ($dir in @((Join-Path $root "dist"), (Join-Path (Split-Path -Parent $root) "UnzipLite程序"))) {
        if (Test-Path -LiteralPath $dir) {
            $candidates += Get-ChildItem -Path $dir -Recurse -Filter "UnzipLite.exe" -ErrorAction SilentlyContinue
        }
    }
    $candidate = $candidates | Sort-Object LastWriteTime -Descending | Select-Object -First 1
    if ($candidate) {
        $ExePath = $candidate.FullName
    } elseif (Test-Path -LiteralPath (Join-Path $root "target\release\unzip-lite.exe")) {
        $ExePath = Join-Path $root "target\release\unzip-lite.exe"
    } else {
        throw "找不到 UnzipLite.exe，请用 -ExePath 指定程序路径。"
    }
}

if (-not (Test-Path -LiteralPath $ExePath)) {
    throw "找不到程序：$ExePath"
}
$exe = (Resolve-Path -LiteralPath $ExePath).Path
$icon = "$exe,0"

# ---------- 1. 右键解压菜单 ----------
$items = @(
    @{ Key = "UnzipLite.Here";   Label = "解压到当前文件夹 (UnzipLite)"; Arg = "--extract-here" },
    @{ Key = "UnzipLite.Folder"; Label = "解压到单独文件夹 (UnzipLite)"; Arg = "--extract-folder" }
)

foreach ($ext in $exts) {
    foreach ($item in $items) {
        $regPath = "HKCU:\Software\Classes\SystemFileAssociations\$ext\shell\$($item.Key)"
        New-Item -Path $regPath -Force | Out-Null
        Set-ItemProperty -Path $regPath -Name "(default)" -Value $item.Label
        Set-ItemProperty -Path $regPath -Name "Icon" -Value $icon
        New-Item -Path "$regPath\command" -Force | Out-Null
        Set-ItemProperty -Path "$regPath\command" -Name "(default)" -Value "`"$exe`" $($item.Arg) `"%1`""
    }
}

# ---------- 2. 打开方式登记 ----------
$appKey = "HKCU:\Software\Classes\Applications\UnzipLite.exe"
New-Item -Path "$appKey\shell\open\command" -Force | Out-Null
Set-ItemProperty -Path $appKey -Name "(default)" -Value "UnzipLite"
Set-ItemProperty -Path $appKey -Name "FriendlyAppName" -Value "UnzipLite 解压工具"
Set-ItemProperty -Path $appKey -Name "DefaultIcon" -Value $icon
Set-ItemProperty -Path "$appKey\shell\open\command" -Name "(default)" -Value "`"$exe`" `"%1`""
New-Item -Path "$appKey\SupportedTypes" -Force | Out-Null
foreach ($ext in $exts) {
    New-ItemProperty -Path "$appKey\SupportedTypes" -Name $ext -Value "" -PropertyType String -Force | Out-Null
}

$progId = "HKCU:\Software\Classes\UnzipLite.Archive"
New-Item -Path "$progId\shell\open\command" -Force | Out-Null
Set-ItemProperty -Path $progId -Name "(default)" -Value "UnzipLite 压缩包"
Set-ItemProperty -Path $progId -Name "DefaultIcon" -Value $icon
Set-ItemProperty -Path "$progId\shell\open\command" -Name "(default)" -Value "`"$exe`" `"%1`""

foreach ($ext in $exts) {
    $ow = "HKCU:\Software\Classes\SystemFileAssociations\$ext\OpenWithProgids"
    New-Item -Path $ow -Force | Out-Null
    New-ItemProperty -Path $ow -Name "UnzipLite.Archive" -Value "" -PropertyType String -Force | Out-Null
}

# ---------- 3. “发送到”菜单（支持资源管理器里多选压缩包批量解压） ----------
# 选中一个或多个压缩包 → 右键“发送到”→ 对应快捷方式；Windows 会把选中的所有文件追加到快捷方式参数后面。
$sendTo = [Environment]::GetFolderPath('SendTo')
$ws = New-Object -ComObject WScript.Shell
$sendToItems = @(
    @{ Name = "解压到单独文件夹 (UnzipLite).lnk"; Args = "--batch-folder"; Desc = "把选中的压缩包分别解压到各自的同名文件夹（可多选）" },
    @{ Name = "解压到当前文件夹 (UnzipLite).lnk"; Args = "--batch-here"; Desc = "把选中的压缩包解压到各自所在的文件夹（可多选）" }
)
foreach ($item in $sendToItems) {
    $lnk = $ws.CreateShortcut((Join-Path $sendTo $item.Name))
    $lnk.TargetPath = $exe
    $lnk.Arguments = $item.Args
    $lnk.WorkingDirectory = Split-Path -Parent $exe
    $lnk.IconLocation = $icon
    $lnk.Description = $item.Desc
    $lnk.Save()
}

Write-Host "已注册 UnzipLite 右键解压菜单、打开方式和“发送到”批量解压（Win11 右键解压请在“显示更多选项”里找）。"
Write-Host "程序路径：$exe"
Write-Host "提示：移动 UnzipLite.exe 后请重新运行本脚本。"