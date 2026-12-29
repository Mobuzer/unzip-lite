# UnzipLite

简单、干净、离线可用的开源 Windows 解压工具。使用 **Rust + Slint** 原生实现，不依赖浏览器内核（无 Electron / WebView / Tauri），核心解压不调用 7-Zip、WinRAR、PowerShell 等外部程序。

> 当前状态：**v0.5.19**（本机浏览默认隐藏 Windows 隐藏/系统文件和点开头的隐藏项；解压完成后弹窗可直接「打开文件夹」；本机普通文件和压缩包内普通文件支持双击打开；密码框可勾选「显示密码」，密码库自动匹配与保存；同名冲突可勾选“后面都这样处理”并在后续解压中继续生效；ZIP 中文文件名可手动切换编码；支持 `.001` 连续分卷和 `.z01/.z02/.../.zip` 命名分卷；压缩包内和本机文件可拖到资源管理器，也可 Ctrl+C 或右键「复制文件」复制到剪贴板；列表点击「文件名 / 大小」表头可切换排序；解压时状态栏显示当前文件与百分比进度；工具栏「关闭压缩包」可返回本机浏览；「关于」窗口提供 UnRAR 可选模块下载按钮，安装后支持加密 RAR；密码库查看/复制/删除/清空、批量解压、资源管理器「发送到」批量解压、程序内多选解压、黑白简约界面、目录树/列表右键菜单与键盘/鼠标侧键历史导航）。首版只解压、不创建压缩包。
> 许可证：**GPL-3.0-only**（与 Slint 的开源许可选项一致）。

## 特性（M0 / M1 已验证）

- 原生 Windows 11 x64 单程序，中文界面，离线无遥测，面向新手尽量少操作。
- 打开压缩包或直接拖入窗口；列出条目（名称 / 备注 / 大小，加密条目有标记）。
- 启动默认显示本机磁盘：「此电脑」下直接列出 C盘、D盘等盘符，点盘符/文件夹可逐层浏览，点击本机压缩包直接打开查看；顶部搜索框在当前文件夹内筛选，也可把压缩包拖入或点「打开压缩包」。本机浏览（文件列表、目录树、搜索结果）自动隐藏 Windows 隐藏/系统属性文件和点开头的隐藏项，不显示 `$RECYCLE.BIN`、`System Volume Information`、`pagefile.sys`、`desktop.ini` 等。
- 打开压缩包后进入压缩包浏览模式：
- 内置文件夹目录树（类似 7-Zip）：左侧显示压缩包内所有文件夹并按层级缩进，点任意文件夹即可跳转；右侧只显示当前文件夹内容，点击文件夹进入，「上一级」返回上级，顶部显示「全部文件 / 子目录 / …」路径。
- 搜索框：按文件名在整个压缩包里搜索（不区分大小写，中文/英文均可），结果显示完整路径；清空搜索框回到目录浏览。
- 加密压缩包（ZIP AES / 7Z 数据或头加密）：先自动用密码库里的密码尝试（用过的优先，其次已保存的）；匹配成功直接解压；全部不匹配才弹密码框，密码错误有中文提示并可重试。未保存的密码只在内存中，不写日志、不落盘。
- 点「全部解压」选位置即可；默认勾选「解压到单独的文件夹」，文件不会散落一地。
- 只想解压其中几个：列表里 Ctrl 点选多项或 Shift 连选一段，或按 Ctrl+A 全选，右键「解压所选…」；选中文件夹会连带解压里面全部内容；右键空白处也有「全选」。
- 同名文件不静默处理：解压时遇到目标位置已有同名文件，弹窗让用户选「覆盖 / 跳过 / 保留两份（自动改名）/ 取消」，可勾选“后面遇到同名都这样处理”。
- 批量解压：在资源管理器里选中多个压缩包 → 右键「发送到」→「解压到单独文件夹 (UnzipLite)」（每个包解到各自的同名文件夹）或「解压到当前文件夹 (UnzipLite)」；也可以在程序的本机文件列表里 Ctrl / Shift 多选压缩包，右键「批量解压所选…」选一个位置，统一解到那里各自的同名文件夹。完成后弹一次汇总（成功几个、失败几个）。加密压缩包会先自动尝试密码库里的密码；都不匹配时才逐个弹密码框（提示“密码库里的密码都不对，请手动输入密码”），输错可重试、点取消只跳过当前包继续下一个；损坏的包或加密 RAR 会跳过并列出原因。
- 密码库：工具栏点「密码库」查看「用过的密码」（本次运行中验证正确的密码，仅保存在内存里，关闭程序后清空）和「已保存的密码」（在密码框里勾选「保存到密码库」且密码验证正确后才会保存；密码框默认已勾选保存，下次可以直接自动匹配）。密码库弹窗里可复制密码、删除已保存的密码、清空用过记录；已保存的密码使用 Windows DPAPI 按当前 Windows 用户加密，存放在 `%APPDATA%\UnzipLite\passwords.dat`，文件里不是明文，换用户或换电脑无法解密。
- 双击打开：本机文件列表里的普通文件双击后用系统默认程序打开；压缩包内双击普通文件会先解到临时预览位置再打开（加密条目自动尝试密码库，需要密码时弹密码框）。预览临时文件保存在 `%TEMP%\UnzipLite\preview`，程序启动时会自动清理超过 7 天的旧文件。
- 拖出 / 复制文件：压缩包里的文件或本机当前目录选中的文件可以直接拖到资源管理器 / 桌面等位置（压缩包内文件会先解到临时预览位置再拖出）；选中后按 Ctrl+C（或右键「复制文件」）会把文件列表复制到系统剪贴板，可直接粘贴到资源管理器。
- 排序：文件列表默认按名称升序，点击表头「文件名」或「大小」可切换升序/降序（文件夹始终排在前面）。
- 解压进度：解压时状态栏实时显示当前文件与百分比（如 `正在解压：part3.bin（34%）`），工具栏「取消」可中断。
- 关闭压缩包：工具栏「关闭压缩包」按钮可关闭当前压缩包并返回本机浏览。
- ZIP 文件名编码：打开 ZIP 分卷/普通 ZIP 后，信息栏的「文件名编码」按钮可在 自动 → GBK → UTF-8 → 原始 之间切换，解决中文文件名乱码。
- 分卷压缩包：支持 `.zip.001` / `.7z.001` / `.rar.001` / `.tar.001` / `.tar.gz.001` 等连续 `.001/.002/...` 分卷自动拼接；也支持 `.z01/.z02/.../.zip` 命名的分卷 ZIP（打开 `.zip` 或 `.z01` 均可）；`.partN.rar` 交给 UnRAR（如已安装）处理。
- 解压完成后弹出中文提示，写明解压了几个文件、保存在哪里，并提供「打开文件夹」按钮。
- 支持格式：

| 格式 | 说明 |
|---|---|
| ZIP | 普通、`.z01/.z02/.../.zip` 命名分卷、ZipCrypto 加密、AES-256 加密；Deflate/Deflate64/BZip2/LZMA/PPMd/XZ/Zstd；中文文件名自动识别 UTF-8 / GBK |
| 7Z | 普通、AES-256 数据加密、头加密（-mhe=on） |
| TAR / TAR.GZ / TGZ / TAR.BZ2 / TAR.XZ / TAR.ZST | 归档与单层压缩 |
| GZ / BZ2 / XZ / ZST | 单文件流解压（输出名去掉压缩后缀） |
| RAR / RAR5 | 普通压缩包由 BSD-2-Clause 的 libarchive 移植 `rar-reader` 处理；安装可选 UnRAR 模块后支持普通与加密 RAR（RAR4 / RAR5） |

- **加密 RAR / 可选 UnRAR 模块说明**：主程序不包含 UnRAR 源码或绑定，保持 GPL-3.0 干净开源。在程序「帮助 → 关于 UnzipLite」窗口点「下载 UnRAR」可从 RARLAB 官方下载并安装独立的 `UnRAR.exe` 到 `%APPDATA%\UnzipLite\unrar`，同时附 UnRAR 许可声明；未下载/未安装时主程序完全不调用 UnRAR，加密 RAR 会提示需要该模块。UnRAR 仅用于解压，不用于创建 RAR。
- 安全：路径穿越 / 绝对路径 / Windows 保留名一律拦截；同名文件默认弹窗询问，不静默覆盖；未保存的密码只在内存里，不写日志、不落盘；密码框默认勾选“保存到密码库”，用户可取消勾选，勾选保存的密码用 Windows DPAPI 加密后写入本机用户目录；损坏归档不崩溃。

## 右键解压与“打开方式”（v0.2.0）

不需要管理员权限，只写当前用户注册表（HKCU），不涉及 COM 扩展。双击运行脚本即可注册（或用 `-ExePath` 指定程序位置，`-Uninstall` 可完整移除）：

```powershell
powershell -ExecutionPolicy Bypass -File scripts\install-context-menu.ps1
```

注册后：

- 在资源管理器中右键压缩包（`.zip/.7z/.rar/.tar/.gz/.tgz/.bz2/.tbz2/.tbz/.xz/.txz/.zst/.tzst`），Win11 点「显示更多选项」可见两项：
  - 「解压到当前文件夹 (UnzipLite)」→ `UnzipLite.exe --extract-here "<压缩包>"`，解到压缩包所在目录，不建子文件夹；
  - 「解压到单独文件夹 (UnzipLite)」→ `UnzipLite.exe --extract-folder "<压缩包>"`，解到同目录的同名文件夹。
  - 解压过程复用主界面：有进度、有密码弹窗（加密包）、完成后有中文提示。
- 右键压缩包 → 「打开方式」列表里会出现 UnzipLite；也可选「选择其他应用 → 在电脑上选择应用」指到 `UnzipLite.exe`，勾选“始终使用”即可把压缩包默认关联到它。直接给 `UnzipLite.exe "<压缩包>"` 传一个路径时，程序会打开该压缩包并列出内容。
- 批量解压：在资源管理器里选中多个压缩包 → 右键「发送到」→「解压到单独文件夹 (UnzipLite)」或「解压到当前文件夹 (UnzipLite)」；脚本会在当前用户的“发送到”文件夹里创建这两个快捷方式。
- 程序位置移动后重新运行一次脚本即可更新登记。

## 构建

前置：Rust（MSVC 工具链，已验证 1.101.0 + VS Build Tools 14.44）。

```powershell
cargo build --release -p unzip-lite
# 产物：target\release\unzip-lite.exe
```

开发调试：

```powershell
cargo build -p unzip-lite
cargo test -p unzip-core
```

## 验证与自测

生成测试样本（需要本机 7-Zip 26.06；RAR 样本手工从 `rar-reader` 测试集复制，zst 样本由 Rust 生成）：

```powershell
python scripts\make_fixtures.py
cargo run -p unzip-core --bin make_zst_fixtures
cargo run -p unzip-core --bin m0_probe -- m0_fixtures m0_out
```

- 探针 59 项全部通过，明细见 [docs/m0_results.md](docs/m0_results.md)。
- 核心库测试：单元测试 8 项 + 集成测试 3 项（取消响应 <1s、不静默覆盖、`.z01` 分卷 ZIP 目录与解压）。
- 桌面程序自测环境变量（仅开发验证用）：`UNZIPLITE_PERF_TEST=1`（5000 条目列表）、`UNZIPLITE_SELFTEST_DROP=<压缩包路径>`（模拟资源管理器拖入）、`UNZIPLITE_SELFTEST_EXIT_MS=<毫秒>`（定时退出）、`UNZIPLITE_SELFTEST_PASSWORD=<密码>`（开发自动化测试时自动填入密码框）。

## 文档

- [docs/m0-report.md](docs/m0-report.md) — M0 验证报告与结论（含 RAR/libarchive 结论）
- [docs/m1-report.md](docs/m1-report.md) — M1 进展与验收记录
- [docs/architecture.md](docs/architecture.md) — 架构说明（≤3 页）
- [docs/third-party-licenses.md](docs/third-party-licenses.md) — 第三方组件与许可证清单
- [docs/risks.md](docs/risks.md) — 风险清单
- [docs/m0_results.md](docs/m0_results.md) — 探针逐项结果

## 目录结构

```
crates/unzip-core    核心库（格式适配、路径安全、编码、脱敏、错误）+ 探针程序
crates/unzip-app     Slint 桌面程序（ui/app.slint、拖放、密码弹窗、线程与进度）
scripts              测试样本生成脚本
docs                 文档
LICENSE              GPL-3.0 全文
```

## 后续（M2）

- 无 Rust 环境的干净机器独立运行验证

## 许可

GPL-3.0-only，详见 [LICENSE](LICENSE) 与 [docs/third-party-licenses.md](docs/third-party-licenses.md)。