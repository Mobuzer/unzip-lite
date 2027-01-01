# UnzipLite v0.5.21 — Release Notes

Released: 2027-01-01 · Windows 10 / 11 x64

> **Read before use**
> - **Extraction only — UnzipLite does not create archives.** Use 7-Zip, Bandizip, or similar tools for packing/compressing files.
> - **Early version (0.5.x)** — back up important data before extracting it.
> - The installer is not commercially code-signed, so SmartScreen may show "Unknown publisher". Choose "More info → Run anyway", and verify the SHA-256 with the snippet below.

This release addresses publishing feedback by strengthening the first-run notice, encrypted-RAR install guidance, network disclosure for update checks, checksum instructions, and memory usage reference.

## Icon update (2027-01-01, in-place refresh of v0.5.21)

- **New app icon**: adopts the RunReady L2 unified icon set — a light rounded tile with black line art on a transparent outer area, keeping the folder, zipper, and emerging-document motif.
- **Multi-size Windows icon**: `icon.ico` now includes 9 sizes (16 / 20 / 24 / 32 / 40 / 48 / 64 / 128 / 256), all 32-bit color; the executable, title bar, taskbar, installer, and shortcuts all use the new icon.
- **Updated preview asset**: `crates/unzip-app/assets/icon-preview.png` is now a 256×256 transparent PNG, and the obsolete old icon generator script was removed.
- **Same version, same features**: the version stays `0.5.21`; only the GitHub Release assets were replaced in place with no new version release. Existing users can install the updated installer over their current build to refresh the icon.

## What's new

- **First-launch notice (new)**: on first launch a welcome dialog clearly states "Extraction only — does not create archives. For packing/compressing, use 7-Zip or similar tools." and "This is an early version — back up important data before extracting." The "Don't show again" checkbox is ticked by default; click "Got it" to close. The choice is stored as `welcome_seen` in `%APPDATA%\UnzipLite\settings.ini`. Both Chinese and English UIs are supported.
- **One-click UnRAR download (improved)**: when UnRAR is not installed, the prompt shown for opening, testing, or extracting an encrypted RAR now includes a **Download UnRAR** button. Clicking it opens About and automatically downloads, extracts, and installs UnRAR from RARLAB into `%APPDATA%\UnzipLite\unrar`; encrypted RAR can then be extracted. If the download connection drops, it retries automatically (up to 3 retries) instead of asking you to find the file yourself.
- **Startup update wording (improved)**: the About option now reads "Check for updates on startup (online version check only; no personal data uploaded, notify only, never install automatically)". The English UI is updated to match, and row height was adjusted so wrapped text stays aligned with the checkbox.
- **README / download page (improved)**: prominent notices that the app is extraction-only, an early version requiring backups, and the installer is unsigned; a copy-and-run PowerShell SHA-256 verification snippet (Chinese and English); an explanation of the startup network check; and measured memory figures.
- **Memory usage reference (measured, final build)**: on Windows 11 x64 with the v0.5.21 release build and an isolated clean settings directory: idle working set about **32.2 MB** (private memory 11.0 MB); peak while extracting a 2,004-entry multi-file ZIP (75.3 MB unpacked) about **35.8 MB** working set (13.4 MB private); 5000-entry list about 36.8 MB / 15.1 MB. The final build uses pure software rendering and a shared entry table; see "Tests, benchmark, and code structure" below for seven-format timings and peaks. Format, split volumes, entry count, encryption, and concurrency can change actual usage — treat this as an order-of-magnitude reference.
- **Docs and version**: bumped to `0.5.21`; README and README.en updated for v0.5.21.

## Additional improvements (same v0.5.21 release)

- **Richer extraction progress**: status bar now shows the current file, percentage, `Extracted X / Total Y`, speed, and ETA.
- **Conflict policy upgrade**: the dialog adds **Keep newer** (compare modified time); the Extract All menu can set the default policy to keep the newer file by modified time.
- **Completion/failure summary**: shows files written, size, skipped count, failed count, elapsed time, saved/target location; failures include the reason and a suggested fix.
- **Recent archives improvements**: added a modified-time column; right-click a record to show it in its folder, remove one record, or clear all records without deleting files.
- **Classified errors**: checksum/CRC mismatch, truncated archives, missing volumes, and unsafe paths are classified with targeted advice.
- **Long paths & special characters**: paths over 260 characters use the `\\?\` extended form; Chinese, spaces, and `#&%+()[]` work normally; characters invalid in Windows filenames are replaced with underscores.
- **Read-only portable notice**: explains that replacement in place is impossible and guides you to a new portable package in a writable folder.
- **Shortcuts**: `Ctrl+O` opens an archive, `F5` refreshes the current list/recent archives, `Esc` closes dialogs (existing `Ctrl+A`, `Ctrl+C`, `Alt+←/→`, `Delete` kept).
- **Chinese / English UI**: choose Simplified Chinese or English in the installer; the choice is written to `language.txt`. The app itself does not provide an in-app language switch button.
- **README / FAQ**: Chinese and English docs now cover known limitations and common questions (CRC errors, missing volumes, SmartScreen, UnRAR licensing, portable updates, garbled filenames, language switching).

## Further polish (same v0.5.21 release)

- **Removed the in-app language switch**: the About dialog no longer shows an English / 中文 button and settings.ini no longer stores `language=`; the UI language follows the installer's `language.txt` choice.


- **Pre-extraction risk check (new)**: checks free space on the destination drive and warns when unpacked size is at least 1 GiB with a compression ratio of 100x or more. **Cancel** is selected by default; **Extract anyway** is available. Both Chinese and English UIs are supported.
- **Elapsed time excludes waiting**: elapsed time in the progress/summary dialog no longer includes time spent waiting in conflict or risk-confirmation dialogs.
- **Recent archives details**: in **Added Today**, right-click a record to hide it ("Hide from Added Today") or clear the list; a visible footer button also clears the list after a second confirmation click. Cross-year timestamps show the full year, and hiding/clearing never deletes archive files.
- **Automatic renaming for special filenames**: Windows reserved device names (such as `CON.txt`, `AUX`) get an underscore appended, and trailing dots/spaces on file or folder names are trimmed, so one problematic name no longer fails the whole archive; `..` and absolute paths remain blocked.
- **About page version wording fixed**: when the running build is newer than the latest public release, About shows "Current version is newer than the latest release (current 0.5.21, online 0.5.20)" and explains that this is a newer development/pre-release build instead of claiming it is already the latest version. The read-only portable notice on new versions is still explicit.
- **Compiler warnings cleaned up**: removed unused code and invalid layout properties; the release build has no warnings.
- **Stronger automated checks**: added unit tests for pre-extraction risk decisions, cross-year time formatting, and About update views for installed/read-only portable builds; added a Chinese/English translation coverage check scanning Chinese `tr`/`trf!` literals in app sources and Chinese lines in Slint, plus filled historical missing entries; added `scripts/smoke-test-gui.ps1`, covering keep-newer conflicts, high-ratio pre-check blocking, two-step Added Today clearing, English startup, and launching from a read-only portable folder, with screenshots.
- **README / docs**: documented the pre-extraction check, automatic renaming, Added Today hiding/clearing, and automated test commands; updated the security description.

## Tests, benchmark, and code structure (same v0.5.21 release)

- **Multi-entry memory optimization**: Slint now uses the pure software renderer (default femtovg/OpenGL disabled), and the archive entry table is shared through `Arc`, so list refreshes, extraction, and preview no longer deep-copy the whole table. Separate memory probe measurements: idle working set / private memory dropped from about 147 MB to **32.2 / 11.0 MB**; 5000-entry list 36.8 / 15.1 MB; 2,004-entry ZIP extraction from about 160 / 167 MB to **35.8 / 13.4 MB**.
- **Further split of `app.rs`**: `crates/unzip-app/src/app.rs` now keeps only shared types and `AppState`; workflows live in 11 modules under `crates/unzip-app/src/app/` (archive, batch, browse, extract, open, preview, scan, selection, settings, test_archive, update_ui), re-exported so existing call sites stay unchanged.
- **Multi-format malformed/corrupted/truncated/mutation/fuzz tests**: `crates/unzip-core/tests/malformed_archives.rs` now has 9 tests and dynamically builds 13 valid samples (ZIP, 7Z, RAR4, RAR5, TAR, TAR.GZ/BZ2/XZ/ZST, GZ, BZ2, XZ, ZST). They cover empty/random/forged-header archives, truncation at several ratios, head/payload/tail single-byte mutations, a fixed-seed deterministic mutation fuzz, TAR `../`/absolute/drive-letter traversal, and a forged CRC; list/extract/verify never panic, write outside the destination, or leave damaged output behind (a bad CRC returns an error and cleans up).
- **Multi-format extraction performance and resource benchmark**: added the `bench_gen` sample generator; `scripts/benchmark-extract.ps1` now generates and tests ZIP / 7Z / TAR / TAR.GZ / TAR.BZ2 / TAR.XZ / TAR.ZST (2,000 × 4 KiB + 4 × 16 MiB; 75,300,864 bytes / 2,004 files unpacked), 3 runs per format. Timing starts from a marker file written when extraction begins, and the median calculation was fixed. On this machine's release build (median): ZIP 1.41 s / 35.8 MiB WS / 13.4 MiB private; 7Z 1.58 s / 68.7 / 65.3 (single-run max 70.3 / 65.6); TAR 1.23 s / 34.9 / 12.5; TAR.GZ 1.46 s / 34.9 / 12.6; TAR.BZ2 4.79 s / 35.8 / 13.6; TAR.XZ 1.42 s / 36.9 / 14.7; TAR.ZST 1.27 s / 36.9 / 14.8.
- **GUI smoke test expanded to 8 scenarios and re-verified**: keep-newer conflicts, high-ratio pre-extraction blocking, low-disk-space pre-extraction blocking, two-step Added Today clearing without deleting files, English and Chinese startup each ignoring a conflicting legacy `language=` in settings.ini (only `language.txt` counts), single-instance relaunch activating the existing window and exiting the second process, and read-only portable launch. All 8 pass on the software-rendered build with screenshots.
- **CI and full checks**: added `.github/workflows/ci.yml`, running `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace` on `windows-latest` for pushes to `main`, pull requests, and manual dispatches. Locally, formatting, zero-warning Clippy, and the full workspace test suite all pass. README and README.en were updated with these figures and structure notes.

## Verify after download (PowerShell)

The installer is not commercially code-signed, so verify its SHA-256 after downloading. This snippet assumes the installer is in your default Downloads folder; change `$dir` on the first line if needed:

```powershell
$dir = "$env:USERPROFILE\Downloads"
$file = "UnzipLite-v0.5.21-installer.exe"
Invoke-WebRequest "https://github.com/Mobuzer/unzip-lite/releases/download/v0.5.21/SHA256SUMS.txt" -OutFile "$dir\SHA256SUMS.txt"
$line = (Select-String -Path "$dir\SHA256SUMS.txt" -Pattern ([regex]::Escape($file))).Line
$expected = ($line -split '\s+')[0].ToLower()
$actual = (Get-FileHash "$dir\$file" -Algorithm SHA256).Hash.ToLower()
if ($actual -eq $expected) { "Checksum OK: $actual" } else { "Checksum MISMATCH: expected $expected, got $actual" }
```

## Upgrade and download

- **Existing installed version**: run the new installer over the old one; settings and the password vault stay in `%APPDATA%\UnzipLite`.
- **First install**: run `UnzipLite-v0.5.21-installer.exe`, choose Simplified Chinese or English on the language screen, then follow the wizard.
- **Portable**: extract `UnzipLite-v0.5.21-win-x64.zip` and run `UnzipLite.exe`. Chinese by default; for English create `language.txt` containing `en` in the same folder.
- **Upgrading an old portable copy**: overwrite `UnzipLite.exe` and the docs with the new package; the portable build's "Update now" opens the release page instead of overwriting the app.

## Release assets

- `UnzipLite-v0.5.21-installer.exe`: installer (language selection, shortcuts, uninstaller, optional context menu, built-in updater)
- `UnzipLite-v0.5.21-win-x64.zip`: portable package (`UnzipLite.exe`, `README.md`, `LICENSE`, `第三方许可清单.md`, `scripts\install-context-menu.ps1`)
- `RELEASE_NOTES-v0.5.21.md`: Chinese release notes
- `RELEASE_NOTES-v0.5.21.en.md`: English release notes
- `SHA256SUMS.txt`: SHA-256 checksums for release assets

## Notes

- The installer is not code-signed; Windows SmartScreen may warn about an unknown publisher — choose "Run anyway", and check the checksum with the snippet above.
- Update checks contact GitHub. When startup checking is enabled, it only fetches the latest version number online and never uploads local files, paths, passwords, or usage data; it only notifies and never installs automatically.
- Encrypted RAR needs the optional UnRAR module, downloadable from the prompt with one click or from **Help → About UnzipLite**; the main app does not bundle UnRAR and never calls it unless installed.
- Extraction only — no archive creation. Early version — back up important data before extracting.
