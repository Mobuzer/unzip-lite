# UnzipLite v0.5.21 — 更新说明

发布时间：2027-01-01 · 适用：Windows 10 / 11 x64

> **使用前必读**
> - **只解压，不创建压缩包。** 需要打包压缩文件请使用 7-Zip、Bandizip 等工具。
> - **仍是早期版本（0.5.x）**，解压重要数据前请先备份。
> - 安装程序未做商业代码签名，SmartScreen 可能提示「未知发布者」，请选择「更多信息 → 仍要运行」，并建议按下方片段校验 SHA-256。

本版根据发布反馈集中补强了首次使用提示、加密 RAR 的一键安装引导、联网检查更新说明、安装包校验方法和内存占用参考。

## 本版改动

- **首次启动提示（新增）**：第一次启动会弹出欢迎提示，醒目写明「只支持解压，不创建压缩包；如需打包压缩，请使用 7-Zip 等工具」以及「当前为早期版本，解压重要数据前请先备份」。底部默认勾选「不再提示」，点「我知道了」关闭；设置保存在 `%APPDATA%\UnzipLite\settings.ini` 的 `welcome_seen`。中英文界面都支持。
- **加密 RAR 一键下载 UnRAR（改进）**：未安装 UnRAR 时，打开、测试或解压加密 RAR 的提示窗口除了文字说明，还直接提供「一键下载 UnRAR」按钮。点击后会自动打开「关于」窗口并从 RARLAB 官网下载、解包、安装到 `%APPDATA%\UnzipLite\unrar`；安装完成后即可解压加密 RAR。下载中途遇到网络断开时会自动重试（最多 3 次），不再需要用户自己去官网找文件。
- **启动时自动检查更新文案（改进）**：关于窗口的选项明确写为「启动时自动检查更新（联网获取版本号，仅提示，不上传任何个人数据，不自动安装）」，英文界面同步更新，并调整了行高，避免文字换行后与复选框错位。
- **README / 下载页（改进）**：首页醒目标注「只解压、不创建压缩包」「早期版本，重要数据请先备份」「安装包未签名」；补充复制即可运行的 PowerShell SHA-256 校验片段（中英文）；补充启动时联网检查的说明；补充实测内存数据。
- **内存占用参考（实测）**：Windows 11 x64、v0.5.21 release 构建、隔离的干净配置目录下：空闲工作集约 **84 MB**；解压单个 1 GB 文件（全零数据，Deflate 快速压缩成的普通 ZIP）时峰值工作集约 **91 MB**，输出校验为 1,073,741,824 字节，耗时约 3.7 秒。格式、分卷、条目数量、加密和并发会影响实际占用，该数据为数量级参考。
- **文档与版本号**：版本号更新为 `0.5.21`，README / README.en 同步更新到 v0.5.21。

## 下载后校验（PowerShell）

安装包未做商业代码签名，建议下载后核对 SHA-256。以下片段假设安装包保存在默认的「下载」文件夹；如果保存在别处，改第一行 `$dir` 即可：

```powershell
$dir = "$env:USERPROFILE\Downloads"
$file = "UnzipLite-v0.5.21-installer.exe"
Invoke-WebRequest "https://github.com/Mobuzer/unzip-lite/releases/download/v0.5.21/SHA256SUMS.txt" -OutFile "$dir\SHA256SUMS.txt"
$line = (Select-String -Path "$dir\SHA256SUMS.txt" -Pattern ([regex]::Escape($file))).Line
$expected = ($line -split '\s+')[0].ToLower()
$actual = (Get-FileHash "$dir\$file" -Algorithm SHA256).Hash.ToLower()
if ($actual -eq $expected) { "校验通过：$actual" } else { "校验失败：期望 $expected，实际 $actual" }
```

## 升级与获取方式

- **已有旧版安装版**：运行本版安装程序覆盖安装即可，个人设置与密码库保留在 `%APPDATA%\UnzipLite`，不会被覆盖。
- **首次安装**：运行 `UnzipLite-v0.5.21-installer.exe`，在「选择安装语言」中选择简体中文或 English，按向导完成安装。
- **便携使用**：解压 `UnzipLite-v0.5.21-win-x64.zip` 后直接运行 `UnzipLite.exe`；默认中文，如需英文可在同目录新建 `language.txt` 并写入 `en`。
- **从旧便携版升级**：用新包覆盖旧目录中的 `UnzipLite.exe` 和文档即可；便携版的「立即更新」会打开发布页，不会自动覆盖程序。

## 发布包说明

- `UnzipLite-v0.5.21-installer.exe`：安装程序（含语言选择、快捷方式、卸载、可选右键菜单，支持内置更新）
- `UnzipLite-v0.5.21-win-x64.zip`：便携包（`UnzipLite.exe`、`README.md`、`LICENSE`、`第三方许可清单.md`、`scripts\install-context-menu.ps1`）
- `RELEASE_NOTES-v0.5.21.md`：本更新说明
- `RELEASE_NOTES-v0.5.21.en.md`：英文更新说明
- `SHA256SUMS.txt`：发布包 SHA-256 校验和

## 已知说明

- 安装程序未做代码签名，首次运行 Windows SmartScreen 可能提示「未知发布者」，选择「仍要运行」即可；建议用上方 PowerShell 片段核对校验和。
- 检查更新需要访问 GitHub；勾选启动时自动检查后，只在启动时联网获取最新版本号，不上传任何本机文件、路径、密码或使用数据，且只提示、不自动安装。
- 加密 RAR 需要可选 UnRAR 模块：提示窗口内可一键下载，也可在「帮助 → 关于 UnzipLite」中下载或检查更新；主程序本身不捆绑 UnRAR，不安装时完全不会调用它。
- 本版只解压，不创建压缩包；仍是早期版本，解压重要数据前请先备份。
