# UnzipLite v0.5.20 — Release Notes

Released: 2026-12-30 · For: Windows 10 / 11 x64

This release adds a **built-in update channel**: you can check for and install the latest stable release from **Help → About UnzipLite**, and the optional UnRAR module can now update directly from RARLAB's official download. It also fixes several alignment and spacing issues in the About window.

## What's changed

- **Built-in app updates (new)**: In **Help → About UnzipLite**, click **Check for Updates** to query the latest stable GitHub release; the dialog shows the new version, the current version, and a summary of the release notes.
- **Verified download and in-place upgrade**: On installed builds, **Update Now** downloads only the installer and `SHA256SUMS.txt` from that release, verifies the installer's SHA-256 checksum, and only then launches the installer for an in-place upgrade. A checksum mismatch is rejected with an explanation. Portable builds never force the installer; they open the release page instead.
- **Automatic check on startup (new)**: The About window adds **Check for updates on startup (notify only, never install automatically)**, enabled by default. If a newer version is found, a prompt appears with **View Update** to jump to the About window. The preference is stored in `settings.ini`.
- **UnRAR module follows official releases (new)**: The UnRAR section in the About window now uses **Check UnRAR Update**. It downloads the official package from RARLAB and reads the bundled `UnRAR.exe` version; it replaces the local module only when a newer version is available, and otherwise reports the installed version as up to date.
- **Single window on relaunch**: double-clicking the program icon keeps a single main window. If the app is already running, the existing window is restored and brought to the foreground instead of opening a second window. Launching with a file argument (opening an archive or extracting from the Explorer menu) keeps its existing behavior.
- **About window layout fixes**: The startup-check checkbox is vertically centered with its label; the muted note under the encrypted-RAR status now sits directly beneath it with no empty gap; the window height adapts when an update is available; all left-hand text aligns to one edge and the right-hand buttons align with **Close**; the Chinese and English layouts are both covered.
- **Version**: bumped to `0.5.20`.

## Upgrade and download

- **Existing v0.5.19 installed build**: run this version's installer over the old one. Your settings and password vault in `%APPDATA%\UnzipLite` are preserved.
- **Fresh install**: run `UnzipLite-v0.5.20-installer.exe`, choose Simplified Chinese or English on the language screen, and follow the wizard.
- **Portable**: unzip `UnzipLite-v0.5.20-win-x64.zip` and run `UnzipLite.exe`. Chinese is the default; for English, create `language.txt` containing `en` in the same folder.
- **Upgrading an older portable copy**: overwrite `UnzipLite.exe` and the docs with the new package. **Update Now** on a portable build opens the release page and will not overwrite the program automatically.

## Release assets

- `UnzipLite-v0.5.20-installer.exe` — installer with language picker, shortcuts, optional Explorer menu, and built-in updates
- `UnzipLite-v0.5.20-win-x64.zip` — portable package (`UnzipLite.exe`, `README.md`, `LICENSE`, third-party notices, `scripts\install-context-menu.ps1`)
- `RELEASE_NOTES-v0.5.20.md` — Chinese release notes
- `RELEASE_NOTES-v0.5.20.en.md` — these English release notes
- `SHA256SUMS.txt` — SHA-256 checksums for the release packages

## Notes

- The installer is not code-signed, so Windows SmartScreen may show "Unknown publisher" on first run; choose **Run anyway**.
- Update checks require access to GitHub. If the network is unavailable or the request fails, an error is shown and extraction continues to work normally.
- Encrypted RAR archives require the optional UnRAR module, downloadable on demand from **Help → About UnzipLite**. The main program does not bundle UnRAR.
- Extraction only — UnzipLite does not create archives.