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

## 2026-12-29 验收前补验（ec6b113 之后）

- ZIP64 实测：生成 4,300,000,000 字节（4.0 GiB）STORED 样本并在尾部再带一个小文件；界面列表正确显示 `big.bin` 为 4.0 GB；自动解压显示完成弹窗“已解压 2 个文件，共 4.0 GB”，输出文件大小、全零内容与尾部文件内容均校验一致。
- 弹窗与进度实际截图检查：密码框、同名冲突、压缩包信息、打开失败、解压进度、解压完成均排版正常，无文字裁切或按钮遮挡。
- 中途失败回滚实测：对目标子目录拒绝写入后解压，第二项失败时弹出中文权限不足提示；本次新建的 `ok.txt` 与临时文件已清理，原有目录保留。
- 真磁盘写满仍未在实机复现：当前会话无管理员权限挂载小容量 VHD；磁盘满（错误码 112/39/28）的中文文案由单元测试覆盖，写入失败清理与上述权限失败走同一回滚逻辑。