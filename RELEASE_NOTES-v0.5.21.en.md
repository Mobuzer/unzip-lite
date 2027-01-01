# UnzipLite v0.5.21 — Release Notes

Released: 2027-01-01 · Windows 10 / 11 x64

> **Read before use**
> - **Extraction only — UnzipLite does not create archives.** Use 7-Zip, Bandizip, or similar tools for packing/compressing files.
> - **Early version (0.5.x)** — back up important data before extracting it.
> - The installer is not commercially code-signed, so SmartScreen may show "Unknown publisher". Choose "More info → Run anyway", and verify the SHA-256 with the snippet below.

This release addresses publishing feedback by strengthening the first-run notice, encrypted-RAR install guidance, network disclosure for update checks, checksum instructions, and memory usage reference.

## What's new

- **First-launch notice (new)**: on first launch a welcome dialog clearly states "Extraction only — does not create archives. For packing/compressing, use 7-Zip or similar tools." and "This is an early version — back up important data before extracting." The "Don't show again" checkbox is ticked by default; click "Got it" to close. The choice is stored as `welcome_seen` in `%APPDATA%\UnzipLite\settings.ini`. Both Chinese and English UIs are supported.
- **One-click UnRAR download (improved)**: when UnRAR is not installed, the prompt shown for opening, testing, or extracting an encrypted RAR now includes a **Download UnRAR** button. Clicking it opens About and automatically downloads, extracts, and installs UnRAR from RARLAB into `%APPDATA%\UnzipLite\unrar`; encrypted RAR can then be extracted. If the download connection drops, it retries automatically (up to 3 retries) instead of asking you to find the file yourself.
- **Startup update wording (improved)**: the About option now reads "Check for updates on startup (online version check only; no personal data uploaded, notify only, never install automatically)". The English UI is updated to match, and row height was adjusted so wrapped text stays aligned with the checkbox.
- **README / download page (improved)**: prominent notices that the app is extraction-only, an early version requiring backups, and the installer is unsigned; a copy-and-run PowerShell SHA-256 verification snippet (Chinese and English); an explanation of the startup network check; and measured memory figures.
- **Memory usage reference (measured)**: on Windows 11 x64 with the v0.5.21 release build and an isolated clean settings directory: idle working set about **84 MB**; peak working set while extracting a single 1 GB zero-filled file from a regular ZIP (Deflate Fastest, about 10 MB compressed) about **91 MB**, with 1,073,741,824 output bytes verified in about 3.7 seconds. Format, split volumes, entry count, encryption, and concurrency can change actual usage — treat this as an order-of-magnitude reference.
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

- **Malformed-archive regression tests**: added `crates/unzip-core/tests/malformed_archives.rs`, covering empty files, random data, forged format headers, truncated ZIPs, deterministic single-byte ZIP mutations, traversal/absolute paths, and a forged payload CRC. List/extract/verify never panic or write outside the destination, and a bad CRC returns an error and cleans up output.
- **GUI smoke test expanded to 8 scenarios**: added low-disk-space pre-extraction blocking (injected free space, default Cancel, nothing written), English and Chinese startup each ignoring a conflicting legacy `language=` in settings.ini (only `language.txt` counts), and single-instance relaunch activating the existing window and exiting the second process.
- **Zero Clippy warnings**: fixed `sort_by_key`, needless late initialization, an identity operation, and byte-string literal suggestions; `cargo clippy --all-targets -- -D warnings` passes.
- **Multi-file extraction benchmark**: added `scripts/benchmark-extract.ps1`. On this machine's release build, 2,004 entries (2,000 × 4 KiB small files + 4 × 16 MiB large files, 71.8 MiB unpacked) over 3 runs: median end-to-end about 4.4 s (about 2.5 s net after the fixed 1.9 s self-test delay), peak working set about 160 MiB, peak private memory about 167 MiB. The README memory table now includes this scenario.
- **Split the app-layer sources**: the former ~9,300-line `main.rs` is now `main.rs` (UI entry and callbacks), `app.rs` (state and workflows), `helpers.rs` (helpers), `cli.rs` (arguments and language), and `tests.rs` (app tests), with behavior unchanged.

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
