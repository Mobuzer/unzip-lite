# UnzipLite

**[简体中文](README.md) | English**

A simple, clean, offline open-source archive extractor for Windows. Built natively with **Rust + Slint** — no browser engine (no Electron / WebView / Tauri) and no external tools such as 7-Zip, WinRAR, or PowerShell for core extraction.

> **Read this before use**
>
> - UnzipLite **only extracts archives; it does not create archives**. For packing or compressing files, use 7-Zip, Bandizip, or similar tools.
> - This is still an **early version (0.5.x)**. Extraction problems tend to appear with very large files, unusual split volumes, and corrupted or maliciously crafted archives. **Back up important data before extracting it.**
> - The same notice appears on first launch; tick "Don't show again" to skip it in the future.

> Current version: **v0.5.21** · Windows 10 / 11 x64 · License: **GPL-3.0-only**. Highlights: a first-launch notice about extraction-only and early-version backup; the encrypted-RAR prompt now offers a one-click **Download UnRAR** button when UnRAR is missing; the startup update option now explicitly says it only fetches the version number online and uploads no personal data; extraction progress now shows extracted / total size with speed and ETA; same-name conflicts can keep the newer file by modified time; completion and failure summaries show counts, elapsed time, destination and classified error advice; recent archives gain a modified-time column and right-click actions; long paths and special characters are supported; read-only portable folders get a clear update notice; Ctrl+O / F5 / Esc shortcuts; interface language is chosen during installation and stored in `language.txt` (there is no in-app language switcher). This version also switches to Slint's pure software renderer, shares the archive entry table via `Arc` to cut multi-entry memory use, splits app workflows into modules, expands malformed-archive tests and multi-format extraction benchmarks, and adds a Windows CI workflow.

## Download

| Type | Description | Download |
| --- | --- | --- |
| **Installer (recommended)** | Choose **简体中文 / English** during setup; the wizard switches to the selected language and writes `language.txt` for the app. Creates desktop and Start Menu shortcuts, includes an uninstaller, and optionally registers Explorer right-click / Send To entries for the current user (no admin rights required). | [UnzipLite-v0.5.21-installer.exe](../../releases/download/v0.5.21/UnzipLite-v0.5.21-installer.exe) |
| **Portable ZIP** | Extract and run — no registry entries, no shortcuts; delete the folder to remove it. | [UnzipLite-v0.5.21-win-x64.zip](../../releases/download/v0.5.21/UnzipLite-v0.5.21-win-x64.zip) |

Checksums: [SHA256SUMS.txt](../../releases/download/v0.5.21/SHA256SUMS.txt) · Release notes: [RELEASE_NOTES-v0.5.21.md](../../releases/download/v0.5.21/RELEASE_NOTES-v0.5.21.md) · [English notes](RELEASE_NOTES-v0.5.21.en.md)

> **The installer is not commercially code-signed**, so Windows SmartScreen may show "Unknown publisher" — choose "More info → Run anyway". After downloading, verify the SHA-256 with the PowerShell snippet below (it assumes the installer is in your default Downloads folder; change `$dir` if you saved it elsewhere).

```powershell
$dir = "$env:USERPROFILE\Downloads"
$file = "UnzipLite-v0.5.21-installer.exe"
Invoke-WebRequest "https://github.com/Mobuzer/unzip-lite/releases/download/v0.5.21/SHA256SUMS.txt" -OutFile "$dir\SHA256SUMS.txt"
$line = (Select-String -Path "$dir\SHA256SUMS.txt" -Pattern ([regex]::Escape($file))).Line
$expected = ($line -split '\s+')[0].ToLower()
$actual = (Get-FileHash "$dir\$file" -Algorithm SHA256).Hash.ToLower()
if ($actual -eq $expected) { "Checksum OK: $actual" } else { "Checksum MISMATCH: expected $expected, got $actual" }
```

### Startup update check (network disclosure)

- In **About UnzipLite** you can enable "Check for updates on startup (online version check only; no personal data uploaded, notify only, never install automatically)". When enabled, the app requests the latest stable version from GitHub Releases at startup — it only reads the version number and never uploads local files, paths, passwords, or usage data.
- New versions are only announced in the UI; nothing is downloaded or installed until you explicitly confirm. Untick the option to stop the startup request.

### Installer vs. portable

- **Installer**: the first screen lets you choose Simplified Chinese or English; the default location is `%LocalAppData%\Programs\UnzipLite`. Optional tasks add a desktop shortcut and the "Extract with UnzipLite" right-click menu. Uninstalling removes the app, shortcuts, and Explorer entries while keeping your settings and encrypted password vault in `%APPDATA%\UnzipLite`.
- **Portable**: Chinese by default. For English, create `language.txt` containing `en` next to `UnzipLite.exe` and restart.
- Both packages contain only the app, documentation, and licenses — no personal settings or password data.

## Features

- **First-launch notice**: clearly states that UnzipLite only extracts and does not create archives, warns that it is an early version, and asks you to back up important data before extracting. Tick "Don't show again" to dismiss it; reset `welcome_seen` in `%APPDATA%\UnzipLite\settings.ini` to show it again.
- **Full bilingual UI**: every screen, menu, dialog, status bar message, and error message is available in Simplified Chinese and English.
- **Native Windows app**: single executable, offline, no telemetry; keyboard and mouse side-button history navigation.
- **Open from anywhere**: browse This PC and drives in-app, drag and drop archives onto the window, or open via Explorer context menu / "Open with" / Send To.
- **Tabs & recent archives**: keep up to 6 archives open in tabs; "Recent archives" groups what you opened today and earlier.
- **Archive browsing**: folder tree, breadcrumb path bar, in-archive search, sorting by name or size, "Show in Folder", and "Copy Path".
- **Smart extraction**: extract all or selected items, batch extraction of multiple archives, extract into a separate folder by default, progress with current file, percentage, extracted / total size, speed and ETA, cancel with automatic cleanup of partial files.
- **Result summary**: extraction success and failure both show a structured summary dialog with files written and size, skipped count, failed count, elapsed time, destination, and error reason with actionable advice; successful extraction also offers **Open Folder**. Elapsed time excludes time spent waiting in conflict or "Check before extracting" confirmation dialogs.
- **Pre-extraction check**: before extracting, if the known unpacked size exceeds free space on the destination drive, or unpacked size is at least 1 GiB with a compression ratio of 100x or more (a typical zip-bomb trait), a **Check before extracting** dialog shows the required/free space or ratio and sizes. **Cancel** is selected by default, and **Extract anyway** is available for trusted archives.
- **Passwords**: encrypted ZIP (ZipCrypto / AES) and 7Z (including header encryption) are supported; the password dialog can reveal the password, and verified passwords can be saved to the Password Vault encrypted with Windows DPAPI for the current user.
- **Conflict handling**: ask before overwriting — overwrite, skip, keep newer (compare modified time), keep both (auto-rename), or cancel, with "apply to all remaining files"; the default policy menu also offers keep-newer.
- **Recent archives**: shows name, opened time, size, parent folder and modified time (dates from other years include the full year, e.g. `2025-03-04 05:06`); a visible **Clear records / Clear list** button at the bottom requires a second click to confirm, right-click a record to show it in its folder or remove it, and **Added Today** items can be hidden individually ("Hide from Added Today") or all at once ("Hide all listed") without deleting the archive files. Hidden paths are saved as `hidden_today`; F5 refreshes the list.
- **Classified errors**: CRC/checksum mismatch, truncated archives, missing volumes and unsafe paths are classified separately with re-download / completeness / volume tips.
- **Long paths & special characters**: paths beyond 260 characters use the Windows `\\?\` extended form; Chinese, spaces and `#&%+()[]` work normally, while characters invalid in Windows filenames (`? * < > " |` and control characters) are replaced with underscores. Windows reserved device names (`CON`, `PRN`, `AUX`, `NUL`, `COM1`–`COM9`, `LPT1`–`LPT9`, `CONIN$`, `CONOUT$`) get an underscore appended (e.g. `CON.txt` → `CON_.txt`), and trailing dots/spaces on file or folder names are trimmed, so one unusual name no longer fails the whole archive.
- **Portable update notice**: detects whether the portable folder is writable; if it is read-only (for example under Program Files), the update prompt explains that in-place replacement is impossible and guides you to download a new portable package into a writable folder.
- **Shortcuts**: `Ctrl+O` opens an archive, `F5` refreshes the current list or recent archives, `Esc` closes dialogs/clears selection, `Ctrl+A` selects all, `Ctrl+C` copies files, `Alt+←/→` navigates history, `Delete` moves local items to the recycle bin.
- **Language selection**: chosen during installation and written to `language.txt`; the app does not expose an in-app language switch button.
- **ZIP filename encoding**: switch between Auto / GBK / UTF-8 / Raw for garbled filenames.
- **Split archives**: `.001/.002/...` continuous volumes and `.z01/.z02/.../.zip` ZIP volumes; clear messages when a volume is missing.
- **Preview & file actions**: PDF first-page thumbnails and Word (`.docx`) text thumbnails; open local or archived files with the default app; drag files out to Explorer or copy them to the clipboard with Ctrl+C; delete local items to the Recycle Bin.
- **Optional UnRAR module**: encrypted RAR requires the optional `UnRAR.exe`. If it is missing, the prompt shown when opening, testing, or extracting an encrypted RAR includes a one-click **Download UnRAR** button that opens About and automatically downloads, verifies, and installs UnRAR from RARLAB (with automatic retries if the download drops). You can also manage it in **Help → About UnzipLite**. The main program neither bundles nor calls UnRAR unless you install it.
- **Built-in updates**: **Help → About UnzipLite** can check the latest stable GitHub release, download the installer, verify its SHA-256 checksum, and upgrade in place (installed builds). The startup update option is labeled "Check for updates on startup (online version check only; no personal data uploaded, notify only, never install automatically)" — it only notifies and never installs automatically.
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

- Blocks path traversal and absolute paths; Windows reserved device names and trailing dots/spaces are renamed safely before writing.
- Never silently overwrites an existing file.
- Passwords that are not saved live only in memory and are never logged or written to disk.
- Saved passwords are encrypted with Windows DPAPI (`%APPDATA%\UnzipLite\passwords.dat`) and cannot be decrypted by another user or computer.
- Corrupted or truncated archives produce an error message instead of crashing.

## Known limitations

- Extraction only; cannot create, modify, add to, or delete entries inside archives (use 7-Zip, Bandizip, etc. for packing).
- Encrypted RAR (including encrypted headers) requires the optional UnRAR module; the built-in open-source engine can only detect it and explain the requirement, not decrypt it.
- A few rare ZIP volume variants remain unsupported (ZIP64 `.z01` volumes and central directories spanning multiple volumes); the app shows a clear message when it encounters one.
- Single-stream formats (GZ / BZ2 / XZ / ZST) usually carry no original filename or modification time; the output name drops the compressed suffix and the timestamp is the extraction time. ZIP/7Z/TAR/RAR restore original timestamps whenever available.
- Symlink/hardlink entries inside RAR and similar formats are skipped for safety instead of being created as links.
- The installer is not commercially code-signed, so Windows SmartScreen may warn about an unknown publisher.
- The portable build never replaces itself; it opens the release page. If placed in a read-only folder, it clearly explains that in-place replacement is not possible.
- Still an early 0.5.x version — test unusual archives in a scratch folder and back up important data first.

## FAQ

**1. Extraction reports "File checksum failed (CRC mismatch)" — what now?**
The data of an entry does not match its recorded checksum, typically because the download/copy was incomplete, the transfer corrupted data, or the archive was modified. Download the archive again or run **Test Archive**; if only some entries are damaged, obtain a fresh copy of the archive and keep backups of important data.

**2. It says "Missing volume" or "The archive is incomplete or truncated" — what now?**
All volumes of a split archive must be in the same folder with unchanged names: for `.001/.002/...` include every part starting at `.001`; for `.z01/.z02/.../.zip` keep the `.z01` parts together with the final `.zip`. Then reopen the main/first file. For a regular archive this usually means the download was incomplete — download it again.

**3. Why does Windows show "Unknown publisher"?**
The installer has no commercial code-signing certificate. Download only from this repository's Releases, choose **More info → Run anyway**, and verify the SHA-256 with the PowerShell snippet in the README before installing.

**4. Why does encrypted RAR need a separate UnRAR download?**
To keep the main program's GPL-3.0 licensing clean, UnzipLite does not bundle or link UnRAR. Encrypted RAR uses RARLAB's UnRAR module, downloadable with one click from the prompt or **About**, installed under `%APPDATA%\UnzipLite\unrar` and used under the UnRAR license. Unless installed, it is never called; regular archives and regular RAR still work.

**5. Why can't the portable build update itself like the installer?**
The portable build may live in any folder (including a read-only `Program Files`). Click **Open release page**, download the new portable package, and overwrite the old `UnzipLite.exe` and docs; settings and the password vault in `%APPDATA%\UnzipLite` are kept. If the current folder is read-only, extract the new package to a writable folder instead.

**6. Garbled Chinese ZIP filenames?**
Open the ZIP and click the **Filename encoding** button in the info bar to cycle Auto / GBK / UTF-8 / Raw; the list reloads using the chosen encoding.

**7. How do I switch between Chinese and English?**
Choose the language during installation. To change it later, edit `language.txt` in the app folder to `en` or `zh` and restart the app (the same applies to the portable build), or rerun the installer and choose the other language.

**8. Why does progress sometimes show only extracted size, without a total?**
Single-stream formats or archives without size metadata cannot know the total uncompressed size in advance, so only the extracted size and speed are shown. Formats with a readable directory (ZIP/7Z/TAR, etc.) show `Extracted X / Total Y` plus ETA.

## Memory usage reference (v0.5.21, measured)

Slint itself is lightweight (the framework vendors quote under 300 KiB for the runtime), but the complete app also carries fonts, icons, image decoding, and worker threads. Whole-process figures are the useful reference. Starting in v0.5.21 the app uses Slint's pure software renderer (no OpenGL/femtovg) and keeps the archive entry table behind a shared `Arc`, so idle and multi-entry extraction memory are much lower than in earlier builds:

| Scenario | Peak working set (Windows Task Manager, approximate RSS) | Peak private memory |
| --- | --- | --- |
| Idle, main window only | about 32 MB (32.2 MB) | about 11 MB (11.0 MB) |
| 5000-entry list | about 37 MB (36.8 MB) | about 15 MB (15.1 MB) |
| Multi-file ZIP extraction (2,004 entries, 75.3 MB unpacked) | about 36 MB (35.8 MB) | about 13 MB (13.4 MB) |
| Multi-file 7Z extraction (same size) | about 69 MB (68.7 MB; single-run max 70.3 MB) | about 65 MB (65.3 MB; single-run max 65.6 MB) |
| Multi-file TAR / TAR.GZ / TAR.XZ / TAR.ZST extraction (same size) | 34.9–36.9 MB | 12.5–14.8 MB |
| Multi-file TAR.BZ2 extraction (same size, slower bzip2 decompression) | about 36 MB (35.8 MB) | about 14 MB (13.6 MB) |

- Environment: Windows 11 x64, UnzipLite v0.5.21 release build (pure software rendering), isolated clean settings directory; idle and 5000-entry figures were measured with a separate memory probe.
- Multi-format benchmark: `scripts\benchmark-extract.ps1` was run 3 times. Each sample contains 2,000 × 4 KiB small text files plus 4 × 16 MiB incompressible large files (75,300,864 unpacked bytes / 2,004 files), generated by `bench_gen` as ZIP / 7Z / TAR / TAR.GZ / TAR.BZ2 / TAR.XZ / TAR.ZST. Timing starts at the marker file written when extraction begins and ends when the sentinel file is fully written; medians over 3 runs: ZIP 1.41 s, 7Z 1.58 s, TAR 1.23 s, TAR.GZ 1.46 s, TAR.BZ2 4.79 s, TAR.XZ 1.42 s, TAR.ZST 1.27 s.
- Compared with an earlier build's ~160 MB working set / 167 MB private memory for the same-scale ZIP, the current build uses about 36 MB / 13 MB. Most of the old peak came from Slint's default OpenGL/femtovg renderer (about 147 MB while idle) and deep copies of the entry table.
- Peak memory still varies with format, number of volumes, entry count, and extraction concurrency: very large volumes, encrypted archives, or higher concurrency may exceed these figures. Treat the table as an order-of-magnitude reference, not an upper bound for every archive. A 1 GB zero-filled file in a ZIP triggers the pre-extraction high-ratio confirmation and is not re-measured here.

## Build from source

Requirements: Windows x64, Rust (MSVC toolchain), and the Visual Studio C++ build tools.

```powershell
cargo build --release -p unzip-lite
```

The installer script is in `installer/UnzipLite.iss` (Inno Setup 6). Release packages are built into `dist/`.

Automated checks:

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --release -p unzip-lite
pwsh -NoProfile -File scripts\smoke-test-gui.ps1
pwsh -NoProfile -File scripts\benchmark-extract.ps1
```

CI: `.github/workflows/ci.yml` runs the formatting, Clippy, and test commands above on `windows-latest` for pushes to `main`, pull requests, and manual dispatches.

The core integration suite includes `crates/unzip-core/tests/malformed_archives.rs` (9 tests): it dynamically builds 13 valid samples (ZIP, 7Z, RAR4, RAR5, TAR, TAR.GZ/BZ2/XZ/ZST, GZ, BZ2, XZ, ZST) and covers empty/random/forged-header archives, truncation at several ratios, head/payload/tail single-byte mutations, a fixed-seed deterministic mutation fuzz, and hostile traversal/absolute/drive-letter paths plus a forged payload CRC. List/extract/verify must never panic, escape the destination, or leave damaged output behind.

The GUI smoke script runs with isolated profiles and checks 8 scenarios: keep-newer conflict handling, high-ratio pre-extraction blocking, low-disk-space pre-extraction blocking, clearing Added Today with two-step confirmation without deleting files, English and Chinese startup each ignoring a conflicting legacy `language=` in settings.ini, single-instance relaunch activating the existing window, and launching from a read-only portable folder. All 8 pass on the software-rendered build; screenshots are saved to `%TEMP%\UnzipLiteSmokeShots`.

The multi-format benchmark uses `bench_gen` to create ZIP, 7Z, TAR, TAR.GZ, TAR.BZ2, TAR.XZ, and TAR.ZST samples (2,000 × 4 KiB small files + 4 × 16 MiB large files), extracts each format 3 times through the release app, times from a marker written when extraction starts to the sentinel file completing, and reports elapsed time, peak working set, peak private memory, and a JSON result file.

## Documentation

- [docs/architecture.md](docs/architecture.md) — architecture overview
- [docs/third-party-licenses.md](docs/third-party-licenses.md) — third-party components and licenses
- [docs/m2-clean-machine.md](docs/m2-clean-machine.md) — clean Windows verification notes

## License

GPL-3.0-only. See [LICENSE](LICENSE) and [docs/third-party-licenses.md](docs/third-party-licenses.md).