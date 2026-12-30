# UnzipLite

**[简体中文](README.md) | English**

A simple, clean, offline open-source archive extractor for Windows. Built natively with **Rust + Slint** — no browser engine (no Electron / WebView / Tauri) and no external tools such as 7-Zip, WinRAR, or PowerShell for core extraction.

> Current version: **v0.5.20** · Windows 10 / 11 x64 · License: **GPL-3.0-only**

## Download

| Type | Description | Download |
| --- | --- | --- |
| **Installer (recommended)** | Choose **简体中文 / English** during setup; the wizard switches to the selected language and writes `language.txt` for the app. Creates desktop and Start Menu shortcuts, includes an uninstaller, and optionally registers Explorer right-click / Send To entries for the current user (no admin rights required). | [UnzipLite-v0.5.20-installer.exe](../../releases/download/v0.5.20/UnzipLite-v0.5.20-installer.exe) |
| **Portable ZIP** | Extract and run — no registry entries, no shortcuts; delete the folder to remove it. | [UnzipLite-v0.5.20-win-x64.zip](../../releases/download/v0.5.20/UnzipLite-v0.5.20-win-x64.zip) |

Checksums: [SHA256SUMS.txt](../../releases/download/v0.5.20/SHA256SUMS.txt) · Release notes: [RELEASE_NOTES-v0.5.20.md](../../releases/download/v0.5.20/RELEASE_NOTES-v0.5.20.md) · [English notes](RELEASE_NOTES-v0.5.20.en.md)

### Installer vs. portable

- **Installer**: the first screen lets you choose Simplified Chinese or English; the default location is `%LocalAppData%\Programs\UnzipLite`. Optional tasks add a desktop shortcut and the "Extract with UnzipLite" right-click menu. Uninstalling removes the app, shortcuts, and Explorer entries while keeping your settings and encrypted password vault in `%APPDATA%\UnzipLite`.
- **Portable**: Chinese by default. For English, create `language.txt` containing `en` next to `UnzipLite.exe`, pass `--lang=en`, or set the `UNZIPLITE_LANG=en` environment variable.
- Both packages contain only the app, documentation, and licenses — no personal settings or password data.

## Features

- **Full bilingual UI**: every screen, menu, dialog, status bar message, and error message is available in Simplified Chinese and English.
- **Native Windows app**: single executable, offline, no telemetry; keyboard and mouse side-button history navigation.
- **Open from anywhere**: browse This PC and drives in-app, drag and drop archives onto the window, or open via Explorer context menu / "Open with" / Send To.
- **Tabs & recent archives**: keep up to 6 archives open in tabs; "Recent archives" groups what you opened today and earlier.
- **Archive browsing**: folder tree, breadcrumb path bar, in-archive search, sorting by name or size, "Show in Folder", and "Copy Path".
- **Smart extraction**: extract all or selected items, batch extraction of multiple archives, extract into a separate folder by default, progress with current file and percentage, cancel with automatic cleanup of partial files.
- **Passwords**: encrypted ZIP (ZipCrypto / AES) and 7Z (including header encryption) are supported; the password dialog can reveal the password, and verified passwords can be saved to the Password Vault encrypted with Windows DPAPI for the current user.
- **Conflict handling**: ask before overwriting — overwrite, skip, keep both (auto-rename), or cancel, with "apply to all remaining files".
- **ZIP filename encoding**: switch between Auto / GBK / UTF-8 / Raw for garbled filenames.
- **Split archives**: `.001/.002/...` continuous volumes and `.z01/.z02/.../.zip` ZIP volumes; clear messages when a volume is missing.
- **Preview & file actions**: PDF first-page thumbnails and Word (`.docx`) text thumbnails; open local or archived files with the default app; drag files out to Explorer or copy them to the clipboard with Ctrl+C; delete local items to the Recycle Bin.
- **Optional UnRAR module**: encrypted RAR requires the optional `UnRAR.exe`, downloadable from RARLAB inside **Help → About UnzipLite**; use **Check UnRAR Update** there to follow RARLAB's official releases. The main program neither bundles nor calls UnRAR unless you install it.
- **Built-in updates**: **Help → About UnzipLite** can check the latest stable GitHub release, download the installer, verify its SHA-256 checksum, and upgrade in place (installed builds). Startup update checks are on by default and only notify — they never install automatically.
- **Optional local antivirus scan**: disabled by default; can be enabled from the Help menu and only runs the local `MpCmdRun.exe` scan and shows its report — no network access, no automatic deletion.
- **Extraction only**: UnzipLite does not create archives.

## Supported formats

| Format | Notes |
| --- | --- |
| ZIP | Standard ZIP, `.z01/.z02/.../.zip` volumes, ZipCrypto, AES-256; Deflate / Deflate64 / BZip2 / LZMA / PPMd / XZ / Zstd; UTF-8 / GBK filename detection |
| 7Z | Standard, AES-256 data encryption, header encryption (`-mhe=on`) |
| TAR / TAR.GZ / TGZ / TAR.BZ2 / TAR.XZ / TAR.ZST | Archive and single-stream compression, including `.tbz2`, `.tbz`, `.txz`, `.tzst` |
| GZ / BZ2 / XZ / ZST | Single-file streams (output name strips the compressed suffix) |
| RAR / RAR5 | Regular RAR via the bundled BSD-2-Clause `rar-reader`; encrypted RAR requires the optional UnRAR module |
| Split volumes | `.zip.001`, `.7z.001`, `.rar.001`, `.tar.001`, `.tar.gz.001`, etc. — keep all parts in the same folder |

## Security and privacy

- Blocks path traversal, absolute paths, and Windows reserved names.
- Never silently overwrites an existing file.
- Passwords that are not saved live only in memory and are never logged or written to disk.
- Saved passwords are encrypted with Windows DPAPI (`%APPDATA%\UnzipLite\passwords.dat`) and cannot be decrypted by another user or computer.
- Corrupted or truncated archives produce an error message instead of crashing.

## Build from source

Requirements: Windows x64, Rust (MSVC toolchain), and the Visual Studio C++ build tools.

```powershell
cargo build --release -p unzip-lite
```

The installer script is in `installer/UnzipLite.iss` (Inno Setup 6). Release packages are built into `dist/`.

## Documentation

- [docs/architecture.md](docs/architecture.md) — architecture overview
- [docs/third-party-licenses.md](docs/third-party-licenses.md) — third-party components and licenses
- [docs/m2-clean-machine.md](docs/m2-clean-machine.md) — clean Windows verification notes

## License

GPL-3.0-only. See [LICENSE](LICENSE) and [docs/third-party-licenses.md](docs/third-party-licenses.md).