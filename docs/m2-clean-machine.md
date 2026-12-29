# M2 干净 Windows 独立运行核查

日期：2026-12-29　版本：v0.5.19（提交 1b1f6e6）

## 已完成的准备

- 通过仓库根目录 `.cargo/config.toml` 给 `x86_64-pc-windows-msvc` 加上 `-C target-feature=+crt-static`，Release 构建把 MSVC C/C++ 运行库静态链接进 exe。
- 用 `dumpbin /dependents` 检查 `UnzipLite程序\UnzipLite.exe`：不再依赖 `VCRUNTIME140.dll` 和 `api-ms-win-crt-*.dll`，只剩 Windows 自带系统 DLL（KERNEL32、USER32、GDI32、COMCTL32、SHELL32、DWMAPI、DWRITE、ole32、CRYPT32、bcryptprimitives 等）。
- `cargo test -p unzip-core -p unzip-lite` 全部通过（unzip-core 10 项 + 集成 6 项、unzip-lite 13 项通过 / 1 项忽略）。

## 本机实测

- 部署的静态运行库 exe 能正常启动并创建主窗口（标题 UnzipLite）。
- 用隔离的临时 APPDATA 模拟首次使用：拖入 `good1.zip` 与 `good2.tar` 批量解压成功，输出 6 个文件，中文目录名正常。
- 预设 `last_open_dir` 后点击工具栏「打开」，系统文件对话框直接定位到 `D:\解压软件\_zt\batch`，列出 `good1.zip`、`good2.tar`。
- 窗口位置、大小与上次打开目录写入 `settings.ini`，重启后恢复；越界坐标会被夹回屏幕范围。

## 仍需在真实干净机器确认

当前开发机没有可用的 Windows Sandbox/WSL，无法在本机验证真正的“无开发环境 Windows”。在干净 Windows 11 x64 机器上只需：

1. 只拷贝 `UnzipLite程序` 文件夹，不安装 Rust、VC++ Redistributable 或任何运行库；
2. 双击 `UnzipLite.exe`，确认主窗口出现、盘符列表正常；
3. 打开一个 ZIP、解压一次，确认中文文件名与完成弹窗正常。