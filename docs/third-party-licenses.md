# 第三方组件与许可证清单（M0）

> UnzipLite 本体按 **GPL-3.0-only** 发布。以下列出直接依赖（及关键传递依赖）的版本与许可证。
> 版本以 `Cargo.lock` 为准；许可证字段取自各 crate 的 `Cargo.toml`。

## 1. 应用层（unzip-app）

| 组件 | 版本 | 许可证 | 用途 / 说明 |
|---|---|---|---|
| slint | 1.19.1 | GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0（三选一） | UI 框架。UnzipLite 选择 **GPL-3.0-only** 选项，因此本体整体按 GPL-3.0-only 发布 |
| slint-build | 1.19.1 | 同上（构建期） | 编译 `.slint` 界面 |
| rfd | 0.18.0 | MIT | 系统原生「打开文件 / 选择文件夹」对话框 |
| windows-sys | 0.59.0 | MIT OR Apache-2.0 | Win32 `WM_DROPFILES` 系统拖放实现 |
| raw-window-handle | 0.6.2 | MIT OR Apache-2.0 OR Zlib | 从 Slint 窗口获取 Win32 `HWND` |
| log | 0.4.35 | MIT OR Apache-2.0 | 日志门面 |
| serde_json | 1.0.157 | MIT OR Apache-2.0 | 解析 GitHub Releases 更新接口返回的 JSON |
| sha2 | 0.11.3 | MIT OR Apache-2.0 | 校验下载的安装程序 SHA-256 |

## 2. 核心库（unzip-core）

| 组件 | 版本 | 许可证 | 用途 / 说明 |
|---|---|---|---|
| zip | 9.10.1 | MIT | ZIP 解析/解压（ZipCrypto、AES-256、Deflate/Deflate64/BZip2/LZMA/PPMd/XZ/Zstd） |
| sevenz-rust2 | 0.30.0 | Apache-2.0 | 7Z 解析/解压（LZMA/LZMA2/BCJ 等 + AES-256） |
| rar-reader | 0.1.0 | BSD-2-Clause | RAR4/RAR5 读取器，libarchive 3.8.11 的纯 Rust 移植；**仅普通（非加密）压缩包** |
| tar | 0.4.47 | MIT OR Apache-2.0 | TAR 解析 |
| flate2 | 1.2.0 | MIT OR Apache-2.0 | GZ / Deflate 解码 |
| bzip2 | 0.6.1 | MIT OR Apache-2.0 | BZ2 解码 |
| xz2 | 0.1.7 | MIT/Apache-2.0 | XZ 解码 |
| zstd | 0.14.6 | BSD-3-Clause | ZST 解码 |
| encoding_rs | 0.8.44 | (Apache-2.0 OR MIT) AND BSD-3-Clause | 文件名 GBK 等编码识别与转换 |
| thiserror | 1.0.69 | MIT OR Apache-2.0 | 错误类型派生 |

## 3. 关键传递依赖说明

完整传递依赖树由 `Cargo.lock` 固定，可用以下命令自行复核：

```
cargo install cargo-license
cargo license --avoid-build-deps
cargo tree
```

传递依赖以宽松许可（MIT / Apache-2.0 / BSD / Zlib / Unicode-3.0 等）为主。已知需注意的项：

- **`unrar` / `unrar-sys` / `unrar-ng`：未引入**。UnzipLite 源码不包含、不链接 UnRAR，主程序按 GPL-3.0-only 分发。加密 RAR 通过「关于」窗口可选下载 RARLAB 官方独立 `UnRAR.exe` 作为外置可选模块，运行时不链接、只调用进程解压（不创建 RAR），单独遵守 RARLAB 的 UnRAR 许可声明（随模块附带 `license.txt`）；未安装时主程序完全不调用它。
- **Windows SDK / MSVC 运行库**：由 Rust MSVC 工具链静态链接系统库，不随项目再分发额外二进制。
- **Slint 的渲染/后端依赖**：`i-slint-backend-winit`、`winit`、`femtovg`、`softbuffer` 等随 `slint` 以同一组三选一许可引入，本项目按 GPL-3.0-only 履行义务。

## 4. 许可证义务（GPL-3.0-only）摘要

- 源码公开并提供完整对应源码（含 `Cargo.lock` 与构建脚本）。
- 分发二进制时随附 `LICENSE`（GPL-3.0 全文）与本清单。
- 不额外附加限制性条款；衍生作品同样以 GPL-3.0-only 发布。
- 本清单仅为工程记录，不构成法律意见。