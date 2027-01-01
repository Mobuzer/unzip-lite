# UnzipLite

**简体中文 | [English](README.en.md)**

简单、干净、离线可用的开源 Windows 解压工具。使用 **Rust + Slint** 原生实现，不依赖浏览器内核（无 Electron / WebView / Tauri），核心解压不调用 7-Zip、WinRAR、PowerShell 等外部程序。

> **使用前必读**
>
> - UnzipLite **只支持解压，不创建压缩包**。如果你需要打包、压缩文件，请使用 7-Zip、Bandizip 等工具。
> - 当前仍为**早期版本（0.5.x）**，解压软件最容易出问题的是超大文件、异常分卷和损坏/恶意构造的压缩包。**解压重要数据前请先备份**。
> - 首次启动会弹出同样的提示；勾选「不再提示」后不再显示。

> 当前状态：**v0.5.21**（首次启动提示只解压不打包与早期版本备份提醒；未安装 UnRAR 时打开/测试/解压加密 RAR 的提示内提供「一键下载 UnRAR」按钮；「关于」窗口更新检查选项明确标注联网获取版本号、不上传个人数据；本机浏览默认隐藏 Windows 隐藏/系统文件和点开头的隐藏项；解压完成后弹窗可直接「打开文件夹」；本机普通文件和压缩包内普通文件支持双击打开；密码框可勾选「显示密码」，密码库自动匹配与保存；同名冲突可勾选“后面都这样处理”并在后续解压中继续生效；ZIP 中文文件名可手动切换编码；支持 `.001` 连续分卷和 `.z01/.z02/.../.zip` 命名分卷；压缩包内和本机文件可拖到资源管理器，也可 Ctrl+C 或右键「复制文件」复制到剪贴板；列表点击「文件名 / 大小」表头可切换排序；解压时状态栏显示当前文件与百分比进度；工具栏「关闭压缩包」可返回本机浏览；「关于」窗口提供 UnRAR 可选模块下载按钮（可跟随 RARLAB 官方检查更新），安装后支持加密 RAR；「关于」窗口支持检查 GitHub 最新正式版并在校验 SHA-256 后原位升级，也可勾选启动时自动检查更新（联网获取版本号，只提示，不上传任何个人数据，不自动安装）；密码库查看/复制/删除/清空及手动添加、批量解压、资源管理器「发送到」批量解压、程序内多选解压、设置记忆（上次解压位置与「解压到单独的文件夹」勾选状态）、拖入多个压缩包批量解压；窗口位置大小与上次打开目录记忆；取消解压自动清理半成品与临时文件、磁盘满/权限不足/损坏包/缺分卷中文提示、黑白简约界面、目录树/列表右键菜单与键盘/鼠标侧键历史导航）。
>
> 其他功能：多标签页（最多同时打开 6 个压缩包，重复打开自动切到已有标签）；「最近压缩包」和「今日压缩包」入口；PDF 第一页缩略图与 Word（.docx）正文缩略图预览；本机文件/文件夹右键「删除到回收站」；默认关闭的可选「本机安全中心扫描」入口（帮助菜单开启，只调用本机 `MpCmdRun.exe` 扫描报告，不联网、不自动删除）。
> 许可证：**GPL-3.0-only**（与 Slint 的开源许可选项一致）。

## 下载

当前版本：**v0.5.21**（Windows 10 / 11 x64）。**只解压、不创建压缩包；早期版本，重要数据请先备份。**

| 类型 | 说明 | 下载 |
| --- | --- | --- |
| **安装程序（推荐）** | 安装时可选 **简体中文 / English**；按所选语言写入界面语言，支持创建桌面快捷方式、开始菜单项、卸载，以及可选资源管理器右键菜单（当前用户，无需管理员权限） | [UnzipLite-v0.5.21-installer.exe](../../releases/download/v0.5.21/UnzipLite-v0.5.21-installer.exe) |
| **便携包** | 解压即用，不写注册表、不创建快捷方式，移动或删除文件夹即可清理 | [UnzipLite-v0.5.21-win-x64.zip](../../releases/download/v0.5.21/UnzipLite-v0.5.21-win-x64.zip) |

校验文件：[SHA256SUMS.txt](../../releases/download/v0.5.21/SHA256SUMS.txt) · 更新说明：[中文](../../releases/download/v0.5.21/RELEASE_NOTES-v0.5.21.md) / [English](../../releases/download/v0.5.21/RELEASE_NOTES-v0.5.21.en.md)

> **安装包未做商业代码签名**：Windows SmartScreen 可能显示「Unknown publisher」，请点「更多信息 → 仍要运行」。下载后建议用下面的 PowerShell 片段核对 SHA-256（假设安装包保存在默认的「下载」文件夹；如不在，改第一行的 `$dir` 即可）。

```powershell
$dir = "$env:USERPROFILE\Downloads"
$file = "UnzipLite-v0.5.21-installer.exe"
Invoke-WebRequest "https://github.com/Mobuzer/unzip-lite/releases/download/v0.5.21/SHA256SUMS.txt" -OutFile "$dir\SHA256SUMS.txt"
$line = (Select-String -Path "$dir\SHA256SUMS.txt" -Pattern ([regex]::Escape($file))).Line
$expected = ($line -split '\s+')[0].ToLower()
$actual = (Get-FileHash "$dir\$file" -Algorithm SHA256).Hash.ToLower()
if ($actual -eq $expected) { "校验通过：$actual" } else { "校验失败：期望 $expected，实际 $actual" }
```

### 启动时自动检查更新（联网说明）

- 「关于」窗口可勾选「启动时自动检查更新（联网获取版本号，仅提示，不上传任何个人数据，不自动安装）」。默认关闭；勾选后每次启动会向 GitHub Releases 请求最新正式版号，**只获取版本号并比较，不上传任何本机文件、路径、密码或使用数据**。
- 发现有新版本时只在界面提示，不会自动下载或安装；是否更新由你手动确认。取消勾选后程序不再发起这项检查。

### 安装程序与便携包的区别

- **安装程序**：启动后先选择安装语言（简体中文 / English），安装向导随所选语言切换；默认安装到 `%LocalAppData%\Programs\UnzipLite`，安装结束时把语言选择写入程序目录的 `language.txt`，程序按该语言显示全部界面、菜单、弹窗、状态栏和错误提示；可在任务步骤勾选桌面快捷方式与「用 UnzipLite 解压」右键菜单。卸载会移除程序、快捷方式和右键菜单，保留 `%APPDATA%\UnzipLite` 里的个人设置与加密密码库。
- **便携包**：默认中文界面；想用英文可在程序目录放一个内容为 `en` 的 `language.txt`，或启动时加参数 `--lang=en`，也可设置环境变量 `UNZIPLITE_LANG=en`。
- 两种包都只包含程序本体、说明与许可，不携带个人设置或密码数据。

### 界面语言

- 默认简体中文；`--lang en` / `--lang=en`、环境变量 `UNZIPLITE_LANG`、程序目录 `language.txt` 三者的优先级依次生效。
- 安装程序会按安装时选择的语言自动配置；之后想切换，把安装目录下 `language.txt` 的内容改成 `en`（英文）或 `zh`（中文）后重启程序即可。

## 特性（M0 / M1 已验证）

- 首次启动弹出「使用前提示」：醒目说明只支持解压、不创建压缩包，并提醒当前为早期版本、解压重要数据前请先备份；可勾选「不再提示」，之后可在 `%APPDATA%\UnzipLite\settings.ini` 的 `welcome_seen` 重置。
- 原生 Windows 11 x64 单程序，支持**简体中文 / English** 全部界面与提示，离线无遥测，面向新手尽量少操作。
- 打开压缩包或直接拖入窗口（同时拖入多个压缩包会批量解到各自同名文件夹）；列出条目（名称 / 备注 / 大小，加密条目有标记）。
- 启动默认显示本机磁盘：「此电脑」下直接列出 C盘、D盘等盘符，点盘符/文件夹可逐层浏览，点击本机压缩包直接打开查看；顶部搜索框在当前文件夹内筛选，也可把压缩包拖入或点「打开压缩包」。本机浏览（文件列表、目录树、搜索结果）自动隐藏 Windows 隐藏/系统属性文件和点开头的隐藏项，不显示 `$RECYCLE.BIN`、`System Volume Information`、`pagefile.sys`、`desktop.ini` 等。
- 打开压缩包后进入压缩包浏览模式：
- 内置文件夹目录树（类似 7-Zip）：左侧显示压缩包内所有文件夹并按层级缩进，点任意文件夹即可跳转；右侧只显示当前文件夹内容，点击文件夹进入，「上一级」返回上级，顶部显示「全部文件 / 子目录 / …」路径。
- 搜索框：按文件名在整个压缩包里搜索（不区分大小写，中文/英文均可），结果显示完整路径；清空搜索框回到目录浏览。
- 加密压缩包（ZIP AES / 7Z 数据或头加密）：先自动用密码库里的密码尝试（用过的优先，其次已保存的）；匹配成功直接解压；全部不匹配才弹密码框，密码错误有中文提示并可重试。未保存的密码只在内存中，不写日志、不落盘。密码框可手动输入后按回车或点「确定」提交，打开时自动聚焦输入框，按 Esc 或「取消」关闭（已修复输入法吞字和焦点导致的首次点击失效）。
- 点「全部解压」选位置即可；默认勾选「解压到单独的文件夹」，文件不会散落一地。程序会记住上次选择的位置和这个勾选状态，同时记住上次打开压缩包所在文件夹以及窗口位置和大小（下次启动恢复，窗口保证落在屏幕内）；这些设置保存在 `%APPDATA%\UnzipLite\settings.ini`。
- 只想解压其中几个：列表里 Ctrl 点选多项或 Shift 连选一段，或按 Ctrl+A 全选，右键「解压所选…」；选中文件夹会连带解压里面全部内容；右键空白处也有「全选」。
- 同名文件不静默处理：解压时遇到目标位置已有同名文件，弹窗让用户选「覆盖 / 跳过 / 保留两份（自动改名）/ 取消」，可勾选“后面遇到同名都这样处理”。
- 批量解压：在资源管理器里选中多个压缩包 → 右键「发送到」→「解压到单独文件夹 (UnzipLite)」（每个包解到各自的同名文件夹）或「解压到当前文件夹 (UnzipLite)」；也可以在程序的本机文件列表里 Ctrl / Shift 多选压缩包，右键「批量解压所选…」选一个位置，统一解到那里各自的同名文件夹。完成后弹一次汇总（成功几个、失败几个）。加密压缩包会先自动尝试密码库里的密码；都不匹配时才逐个弹密码框（提示“密码库里的密码都不对，请手动输入密码”），输错可重试、点取消只跳过当前包继续下一个；损坏的包或加密 RAR 会跳过并列出原因。
- 密码库：工具栏点「密码库」查看「用过的密码」（本次运行中验证正确的密码，仅保存在内存里，关闭程序后清空）和「已保存的密码」（在密码框里勾选「保存到密码库」且密码验证正确后才会保存；密码框默认已勾选保存，下次可以直接自动匹配）。密码库弹窗里可复制密码、删除已保存的密码、清空用过记录，底部还可在手动输入框里添加任意密码（自动去重）；已保存的密码使用 Windows DPAPI 按当前 Windows 用户加密，存放在 `%APPDATA%\UnzipLite\passwords.dat`，文件里不是明文，换用户或换电脑无法解密。
- 双击打开：本机文件列表里的普通文件双击后用系统默认程序打开；压缩包内双击普通文件会先解到临时预览位置再打开（加密条目自动尝试密码库，需要密码时弹密码框）。预览临时文件保存在 `%TEMP%\UnzipLite\preview`，程序启动时会自动清理超过 7 天的旧文件。
- 拖出 / 复制文件：压缩包里的文件或本机当前目录选中的文件可以直接拖到资源管理器 / 桌面等位置（压缩包内文件会先解到临时预览位置再拖出）；选中后按 Ctrl+C（或右键「复制文件」）会把文件列表复制到系统剪贴板，可直接粘贴到资源管理器。
- 排序：文件列表默认按名称升序，点击表头「文件名」或「大小」可切换升序/降序（文件夹始终排在前面）。
- 解压进度：解压时状态栏实时显示当前文件与百分比（如 `正在解压：part3.bin（34%）`），工具栏「取消」可中断。
- 关闭压缩包：工具栏「关闭压缩包」按钮可关闭当前压缩包并返回本机浏览。
- ZIP 文件名编码：打开 ZIP 分卷/普通 ZIP 后，信息栏的「文件名编码」按钮可在 自动 → GBK → UTF-8 → 原始 之间切换，解决中文文件名乱码。
- 分卷压缩包：支持 `.zip.001` / `.7z.001` / `.rar.001` / `.tar.001` / `.tar.gz.001` 等连续 `.001/.002/...` 分卷自动拼接；也支持 `.z01/.z02/.../.zip` 命名的分卷 ZIP（打开 `.zip` 或 `.z01` 均可，缺少某个分卷时会中文提示具体缺哪一卷）；`.partN.rar` 交给 UnRAR（如已安装）处理。
- 异常场景提示与清理：解压中取消会删除本次产生的半成品、已写出的新文件和新建目录（原有文件保留），不留空目录或 `.tmp`；磁盘空间不足、没有权限、压缩包损坏/被截断、ZIP 使用了暂不支持的压缩方式、缺少分卷等，都会用中文提示原因；批量解压有失败项时会在汇总里列出每个失败包的原因。
- 解压完成后弹出中文提示，写明解压了几个文件、保存在哪里，并提供「打开文件夹」按钮。
- 保留原始修改时间：解压 ZIP / 7Z / TAR / RAR 时自动恢复文件在压缩包里记录的修改时间（ZIP 优先用扩展时间戳或 NTFS 时间，没有时退回 DOS 时间并按本机时区换算；时间缺失或无效时保持解压时的当前时间，不影响解压成功）；用 UnRAR 模块解压的加密 RAR 同样保留。
- 支持格式：

| 格式 | 说明 |
|---|---|
| ZIP | 普通、`.z01/.z02/.../.zip` 命名分卷、ZipCrypto 加密、AES-256 加密；Deflate/Deflate64/BZip2/LZMA/PPMd/XZ/Zstd；中文文件名自动识别 UTF-8 / GBK |
| 7Z | 普通、AES-256 数据加密、头加密（-mhe=on） |
| TAR / TAR.GZ / TGZ / TAR.BZ2 / TAR.XZ / TAR.ZST | 归档与单层压缩 |
| GZ / BZ2 / XZ / ZST | 单文件流解压（输出名去掉压缩后缀） |
| RAR / RAR5 | 普通压缩包由 BSD-2-Clause 的 libarchive 移植 `rar-reader` 处理；安装可选 UnRAR 模块后支持普通与加密 RAR（RAR4 / RAR5） |

- **加密 RAR / 可选 UnRAR 模块说明**：主程序不包含 UnRAR 源码或绑定，保持 GPL-3.0 干净开源。未安装 UnRAR 时，打开、测试或解压加密 RAR 的提示窗口内直接提供「一键下载 UnRAR」按钮：点一下会打开「关于」窗口并自动从 RARLAB 官网下载、校验并安装独立的 `UnRAR.exe` 到 `%APPDATA%\UnzipLite\unrar`（同时附 UnRAR 许可声明；下载中途断开时自动重试），安装完成后即可解压加密 RAR。也可在「帮助 → 关于 UnzipLite」点「下载 UnRAR」或「检查 UnRAR 更新」跟随 RARLAB 官方地址升级。未下载/未安装时主程序完全不调用 UnRAR。UnRAR 仅用于解压，不用于创建 RAR。
- 安全：路径穿越 / 绝对路径 / Windows 保留名一律拦截；同名文件默认弹窗询问，不静默覆盖；未保存的密码只在内存里，不写日志、不落盘；密码框默认勾选“保存到密码库”，用户可取消勾选，勾选保存的密码用 Windows DPAPI 加密后写入本机用户目录；损坏归档不崩溃。

## 资源占用参考（v0.5.21，实测）

Slint 框架本身很轻（官方给出的运行时内存低于 300 KiB），但完整程序还包括字体、图标、图片解码与工作线程等，实际占用以下面的整进程数据为准：

| 场景 | 工作集（Windows 任务管理器口径，近似 RSS） |
| --- | --- |
| 空闲，只打开主界面 | 约 84 MB（83.5 MB） |
| 解压 1 GB ZIP 时的峰值 | 约 91 MB（91.3 MB） |

- 测试环境：Windows 11 x64，UnzipLite v0.5.21 release 构建，测试隔离的干净配置目录；样本为单个 1 GB 文件（全零数据）用 Deflate 快速压缩成的普通 ZIP（压缩后约 10 MB），从程序内解压并校验输出 1,073,741,824 字节，耗时约 3.7 秒。
- 峰值内存主要受压缩格式、分卷数量、条目数量和解压并发影响：多文件、固实压缩、加密压缩包或超大分卷可能高于上表数值；上表用于提供数量级参考，不是所有压缩包的上限保证。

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

Release 构建通过 `.cargo/config.toml` 静态链接 MSVC 运行库（`+crt-static`），生成的 exe 不依赖 VC++ Redistributable，仅依赖 Windows 自带系统 DLL，可直接拷贝到没有 Rust 环境和开发工具的 Windows 11 x64 电脑运行。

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
- 核心库测试：单元测试（含磁盘满/权限不足中文错误映射等）+ 集成测试（取消响应 <1s 且取消后无半成品残留、不静默覆盖、`.z01` 分卷 ZIP 目录与解压等）。
- 桌面程序自测环境变量（仅开发验证用）：`UNZIPLITE_PERF_TEST=1`（5000 条目列表）、`UNZIPLITE_SELFTEST_DROP=<压缩包路径>`（模拟资源管理器拖入）、`UNZIPLITE_SELFTEST_EXIT_MS=<毫秒>`（定时退出）、`UNZIPLITE_SELFTEST_PASSWORD=<密码>`（开发自动化测试时自动填入密码框）。

## 文档

- [docs/m0-report.md](docs/m0-report.md) — M0 验证报告与结论（含 RAR/libarchive 结论）
- [docs/m1-report.md](docs/m1-report.md) — M1 进展与验收记录
- [docs/architecture.md](docs/architecture.md) — 架构说明（≤3 页）
- [docs/third-party-licenses.md](docs/third-party-licenses.md) — 第三方组件与许可证清单
- [docs/risks.md](docs/risks.md) — 风险清单
- [docs/m2-clean-machine.md](docs/m2-clean-machine.md) — M2 干净 Windows 独立运行核查记录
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

- 有真实干净 Windows 机器时，按 [docs/m2-clean-machine.md](docs/m2-clean-machine.md) 做一次最终双击启动验收；静态运行库改造已完成，exe 仅依赖 Windows 系统 DLL。

## 许可

GPL-3.0-only，详见 [LICENSE](LICENSE) 与 [docs/third-party-licenses.md](docs/third-party-licenses.md)。