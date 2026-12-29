# UnzipLite M0 验证报告（需求冻结 + 技术可行性验证）

> 项目：UnzipLite 0.1.0 · 日期：2026-12-29 · 环境：Windows 11 26100 x64，MSVC 14.44，Rust 1.101.0
> 许可：GPL-3.0-only · 结论：**M0 通过（附 1 项需用户确认的 RAR 降级方案）**

## 1. 目标与范围

按《Rust + Slint 解压软件（能用版）开发计划书 V1.0》完成 M0（D1-D2）：

1. 需求冻结：首版只解压、不创建压缩包；中文界面；离线、无遥测。
2. 技术可行性验证：ZIP / 7Z / TAR 系列 / 单文件流 / RAR 的列出、解压、加密、错误路径、安全、取消。
3. 许可证核查与清单；风险清单；架构说明（≤3 页）。

## 2. 验证环境与方式

- 探针程序 `crates/unzip-core/src/bin/m0_probe.rs`，对 `m0_fixtures/` 下样本逐项验证，共 **59 项**，结果见 `docs/m0_results.md`。
- 样本由 `scripts/make_fixtures.py`（7-Zip 26.06）与 `make_zst_fixtures.rs`（zstd crate）生成；RAR 样本取自 `rar-reader` 自带的 libarchive 测试集。
- 核心单元测试：`cargo test -p unzip-core --lib` 6 项通过（路径安全、编码识别）。
- Slint 应用 `unzip-app`：编译通过；拖放自测、5000 条目性能自测、界面目视检查均通过。

## 3. 核心解压能力验证矩阵（59 项，全部通过）

| 类别 | 覆盖项 | 结果 |
|---|---|---|
| 列出条目 | ZIP 普通/GBK/加密、7Z 普通/AES/头加密+密码、TAR/GZ/BZ2/XZ/ZST、单文件流、RAR4/RAR5 普通 | 通过 |
| 解压 + 内容逐字节校验 | ZIP（普通、ZipCrypto、AES-256）、7Z（普通、AES 数据加密、AES 头加密）、TAR/GZ/BZ2/XZ/ZST、单文件 `.gz/.bz2/.xz/.zst`、ZIP GBK 中文名、RAR4（normal/unicode）、RAR5（stored/compressed/multi） | 通过 |
| 密码错误路径 | ZIP ZipCrypto/AES：无密码→`PasswordRequired`，错密码→`WrongPassword`；7Z 数据加密：无密码→`PasswordRequired`，错密码→`WrongPassword`；7Z 头加密：无密码 list/extract→`PasswordRequired`，错密码→`WrongPassword` | 通过 |
| 加密 RAR | `rar4_encrypted`、`rar5_encrypted` 解压→`RarEncrypted`；`rar5_encrypted_names` 列表→`RarEncrypted` | 通过（按预期拒绝） |
| 路径穿越 | `evil_traversal.zip` → `UnsafePath`，未写出越界文件 | 通过 |
| 损坏归档 | `corrupt.zip` → `Corrupt`，不崩溃 | 通过 |
| 取消 | 进度回调返回 `false` → `Cancelled` | 通过 |
| 覆盖策略 | `Rename` 生成 `hello (1).txt`；`Ask` 遇同名 → `Conflict` | 通过 |
| 其他 | RAR 链接条目跳过（rar4 样本 3 写 1 跳）、GBK 文件名解码 | 通过 |

> 排查记录：7Z 依赖库里目录条目排在文件之前，解压回调不携带索引且只遍历有数据条目。已把加密判定/选中过滤从「按索引」改为「按条目名字」，并综合「条目是否加密 + 是否提供密码」把 7Z 解码层的 `PasswordRequired`/`Io` 归类为 `WrongPassword` 或 `PasswordRequired`。修复后探针 59/59。

## 4. 关键结论

### 4.1 RAR / libarchive 结论（重要）

- 核查了 libarchive 的 Rust 移植 **`rar-reader` 0.1.0（BSD-2-Clause，纯 Rust、无 C 依赖）**，其源码明确没有 RAR 解密能力；实测：
  - 普通 RAR4/RAR5（stored、压缩、多文件、Unicode 名、固实）可列出并解压；
  - 加密 RAR（数据加密或文件名加密）**只能识别，返回 `RarEncrypted`，不能解密**。
- 限制：不支持 RAR 1.5/2.x 压缩、RAR4 固实后续文件；不创建符号链接/硬链接（链接条目跳过）。
- 因此按既定决策：
  1. 主程序**不内置、不绑定 UnRAR**，不采购商业授权；
  2. 核心支持 ZIP、7Z、TAR 系列、GZ/BZ2/XZ/ZST，RAR 普通包由 BSD-2-Clause 的 `rar-reader` 提供；
  3. 加密 RAR 及 `rar-reader` 不覆盖的 RAR 特性 → 后续以**外置可选 UnRAR 模块**提供（运行时加载/用户自备，源码与二进制不入主仓库，仅解压，随附 UnRAR 许可声明）。**此降级方案待用户确认。**

### 4.2 Slint 1.19 能力结论

- **编译运行**：`cargo build -p unzip-lite` 通过（零警告），程序可正常启动显示主窗口。
- **大列表**：`ListView` 为虚拟化列表；注入 5000 条中文长文件名，`set_entries(5000)` 耗时 **54.2µs（debug 构建）**，渲染 2.5 秒无崩溃；界面目视正常（表头、备注列、大小列对齐）。
- **系统文件拖放**：实测 Slint 1.19 的 winit 后端不处理资源管理器拖放事件；已用 Win32 `DragAcceptFiles` + `WM_DROPFILES` 子类化实现。自测：模拟拖入 `zip_plain.zip` → 钩子收到路径 → 成功列出 6 个条目；另以 `sevenz_aes.7z` 启动目视检查，界面正确显示「6 个条目（3 个文件，3 个文件夹，3 个加密）」及每个加密条目的「已加密」标记。
- **尚未验证**：点击「全部解压」后 `rfd` 选目录对话框与进度条的实际交互（核心解压已由探针覆盖）；列入 M1 验收。

## 5. M0 验收对照

| 计划书 M0 要求 | 状态 | 证据 |
|---|---|---|
| 各格式列表/解压/加密/错误分类 | 通过 | 探针 59/59 |
| 不联网、无遥测 | 满足 | 无网络依赖代码；`cargo tree` 仅本地库 |
| 中文 UI | 通过 | 界面截图与文案全中文 |
| 路径穿越拦截 | 通过 | 探针 + 单测 |
| 覆盖策略禁静默覆盖 | 核心通过（UI 待接） | 探针 Rename/Ask；UI 固定 Rename |
| 密码仅内存不落盘 | 核心满足 | 密码仅 `Option<&str>` 参数，无日志输出 |
| 1 秒内取消 | 核心机制通过（真实大文件待测） | 探针取消用例；分块 64KB 检查 |
| 5000 条目流畅 | 通过（debug） | 54.2µs 设模型，2.5s 渲染正常 |
| 第三方许可清单 | 完成 | `docs/third-party-licenses.md` |
| 风险清单 | 完成 | `docs/risks.md` |
| 架构说明 ≤3 页 | 完成 | `docs/architecture.md` |
| Git 仓库与提交记录 | **未完成** | 本机未安装 git，M1 前补齐 |
| M0 通过后才进 M1 | 已达条件 | 本报告 |

## 6. 待用户确认

1. 加密 RAR 降级为「外置可选 UnRAR 模块（用户自备、运行时加载、仅解压、不入主仓库）」是否接受。
2. 单文件 `.gz/.bz2/.xz/.zst` 解压输出默认去掉压缩后缀（如 `a.txt.gz` → `a.txt`）是否符合习惯。

## 7. 进入 M1 的清单

- 安装 git 并初始化仓库，提交 M0 成果（含 `Cargo.lock`、文档、样本说明）。
- UI：密码输入与重试、列表加密标记交互、冲突询问对话框、「单独子文件夹」选项、完整错误中文提示。
- 取消：真实大文件 1 秒内取消实测；UI 进度节流与状态栏完善。
- 日志脱敏模块；覆盖策略/编码/路径安全单测扩展。
- 便携发布包与 Release 构建流程。