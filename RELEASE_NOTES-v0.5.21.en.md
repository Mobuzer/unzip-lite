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
