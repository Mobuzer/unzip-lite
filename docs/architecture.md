# UnzipLite 架构说明（M0 初稿）

> 版本：0.1.0 · 状态：M0（需求冻结 + 可行性验证）· 许可：GPL-3.0-only

## 1. 定位与原则

UnzipLite 是一款 Windows 11 x64 原生、离线、开源的图形化解压工具（首版只解压、不创建压缩包）。

- **原生**：Rust + Slint，直接编译为单个 `.exe`，不使用 Electron / WebView / Tauri，不捆绑浏览器内核。
- **干净**：核心解压能力全部由纯 Rust 库完成，不调用 7-Zip / WinRAR / PowerShell / 系统 tar 等外部程序。
- **离线**：运行时零联网、零遥测、零账号。
- **安全**：路径穿越 / 绝对路径 / Windows 保留名一律拦截；同名文件禁止静默覆盖；密码只存在于内存，不写日志、不落盘。
- **简单**：主窗口只有三个动作——打开（或拖入）、查看列表、全部解压。

## 2. 分层结构

```
┌──────────────────────────────────────────────────────────────┐
│  unzip-app（Slint 桌面程序，bin: unzip-lite）                  │
│  ui/app.slint  ←→  src/main.rs（事件 → 后台线程 → 回主线程）    │
│  src/win_drop.rs（Win32 WM_DROPFILES 拖放）                     │
├──────────────────────────────────────────────────────────────┤
│  unzip-core（纯逻辑库，不含任何 UI 依赖，可单测）                │
│  formats/  格式识别与适配：zip / sevenz / rar / tar / 单文件流   │
│  safety    路径净化、落盘归并                                   │
│  encoding  文件名编码识别（UTF-8 / GBK / 原始字节）               │
│  error     统一错误类型（中文文案）                              │
├──────────────────────────────────────────────────────────────┤
│  第三方解压库：zip · sevenz-rust2 · rar-reader(libarchive 移植) │
│               tar · flate2 · bzip2 · xz2 · zstd               │
└──────────────────────────────────────────────────────────────┘
```

数据流（单向、无全局可变状态）：

1. **打开**：用户点「打开压缩包」或把文件拖到窗口 → `win_drop` 把路径送入通道 → `main.rs` 在后台线程调用 `unzip_core::formats::list(path, 密码)` → 结果通过 `slint::invoke_from_event_loop` 回到 UI 线程，写入 `entries` 模型。
2. **解压**：点「全部解压」→ `rfd` 弹出文件夹选择框 → 后台线程调用 `unzip_core::formats::extract(path, &ExtractOptions, 进度回调)` → 进度回调节流（约 100ms）回主线程刷新进度条；回调返回 `false` 即取消，实际在 64KB 分块边界内生效。
3. **取消**：UI「取消」按钮只是把共享的 `AtomicBool` 置位，格式适配器在下一个分块/条目边界退出，返回 `UnzipError::Cancelled`。

## 3. 核心抽象

- `Format`：`Zip / SevenZ / Rar / Tar / TarGz / TarBz2 / TarXz / TarZst / Gz / Bz2 / Xz / Zst`，由 `detect_format` 按文件名后缀（含 `.tar.gz` `.tgz` 等复合后缀）判定。
- `formats::list / extract`：唯一对外入口，内部按格式分发。每种格式实现「列出条目」与「流式解压」。
- `ExtractOptions`：目标目录、密码（仅内存）、`OverwritePolicy`（`Ask / Overwrite / Skip / Rename`）、可选条目索引集合。
- `ExtractSink`：所有格式共用的落盘器。先 `sanitize_entry_path` 净化路径，再 `join_under_root` 拼到目标目录下；遇同名按策略处理（默认 `Rename` 生成 `名字 (1).ext`）；写入先落到目标文件，分块拷贝并上报字节进度。
- `Progress`：`files_done / files_total / current_name / bytes_done / bytes_total`，与 UI 无关。
- `UnzipError`：`Io / UnsupportedFormat / Corrupt / PasswordRequired / WrongPassword / RarEncrypted / UnsafePath / Conflict / Cancelled / Other`，全部带中文提示。

## 4. 格式适配要点

| 格式 | 后端库 | 说明 |
|---|---|---|
| ZIP | `zip` 9.x（MIT） | ZipCrypto、AES-256、Deflate/Deflate64/BZip2/LZMA/PPMd/XZ/Zstd；中文名 UTF-8 优先，失败回退 GBK |
| 7Z | `sevenz-rust2`（Apache-2.0） | LZMA/LZMA2/BCJ 等 + AES-256 数据/头加密；目录在归档中排在前，条目元数据按「名字」而非索引匹配 |
| RAR/RAR5 | `rar-reader`（BSD-2-Clause，libarchive 3.8.11 的纯 Rust 移植） | 仅普通（非加密）RAR4/RAR5；加密归档识别后返回 `RarEncrypted`，提示需要外置可选模块 |
| TAR 系列 | `tar` + `flate2` / `bzip2` / `xz2` / `zstd` | 两遍扫描：先统计总量，再解压 |
| 单文件流（.gz/.bz2/.xz/.zst） | 同上 | 输出去掉压缩后缀（如 `a.txt.gz` → `a.txt`） |

## 5. 安全设计

- **路径净化**（`safety.rs`）：拒绝空路径、NUL、绝对路径、含 `..` 的段、含 `:` 的段、Windows 保留设备名（CON/PRN/AUX/NUL/COM1-9/LPT1-9）、结尾为点或空格的名字。校验失败返回 `UnsafePath`，整包中止，绝不写出越界文件。
- **禁止静默覆盖**：`OverwritePolicy` 默认不覆盖；`Ask` 遇冲突返回 `Conflict` 交给 UI 决策，`Skip` 跳过，`Overwrite` 显式覆盖，`Rename` 自动改名。
- **密码**：只以 `&str` 形参传入，不写入日志、不落盘、不进命令行参数。
- **健壮性**：损坏归档统一返回 `Corrupt`，不 panic；取消在分块粒度内生效。

## 6. 拖放实现说明

Slint 1.19 的 winit 后端未处理系统级文件拖放事件（`DroppedFile / HoveredFile`），因此在 `win_drop.rs` 中用 Win32 `DragAcceptFiles` + 窗口子类化拦截 `WM_DROPFILES`，解析路径后经通道交给主逻辑。这是平台原生实现，不引入额外依赖。

## 7. RAR 与许可边界

- 主程序不包含 UnRAR 源码或绑定；RAR 由 BSD-2-Clause 的 `rar-reader` 提供**普通**解压。
- 加密 RAR（数据/文件名加密）及 `rar-reader` 不覆盖的 RAR 特性，计划通过**外置可选模块**（用户自备、运行时加载，源码不入主仓库，仅解压、附 UnRAR 许可声明）提供，详见 `docs/m0-report.md` 与 `docs/risks.md`。
- 主程序整体按 GPL-3.0-only 发布（与 Slint 的 GPL 开源选项一致）。

## 8. 目录结构

```
UnzipLite/
├─ Cargo.toml / Cargo.lock        # workspace（unzip-core、unzip-app）
├─ LICENSE                        # GPL-3.0 全文
├─ README.md
├─ crates/
│  ├─ unzip-core/                 # 纯逻辑库 + m0_probe 等验证工具
│  └─ unzip-app/                  # Slint 桌面程序
├─ scripts/make_fixtures.py       # M0 测试样本生成
└─ docs/                          # 架构、报告、许可清单、风险清单
```