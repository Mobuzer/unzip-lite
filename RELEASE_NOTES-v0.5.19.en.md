# UnzipLite v0.5.19 — Release Notes

Released: 2026-12-30 · For Windows 10 / 11 x64

This release introduces **complete Simplified Chinese / English bilingual support** and an official installer with a language picker, and packages previously completed improvements such as tabs, recent archives, document thumbnails, Recycle Bin deletion, and the optional local antivirus scan.

## What's new

- **Complete bilingual UI**: a runtime translation layer adds full English support alongside Simplified Chinese. The main window, toolbar, file list, context menus, Recent archives, Password Vault and password dialog, extraction completion / error messages, overwrite conflicts, delete confirmation, About window, Help Guide body, and status bar are all covered — no Chinese text is left in English mode.
- **Switching languages**: Simplified Chinese is the default. You can use `--lang=en` / `--lang zh`, set `UNZIPLITE_LANG=en`, or put `en` / `zh` in `language.txt` next to the executable; priority decreases in that order.
- **Installer (new)**: a per-user Inno Setup installer that offers **简体中文 / English** at startup and switches the whole wizard to the chosen language. It writes `language.txt` so the app starts in the selected language. Supports a custom install folder, desktop shortcut, Start Menu entry, uninstall, and optional Explorer right-click / Send To registration (current user HKCU only, no administrator rights). Uninstalling removes shortcuts and Explorer entries as well.
- **Installer and portable packages**: every release ships as both an installer exe and a portable zip. The portable package writes no registry entries and creates no shortcuts; delete the folder to clean up. Neither package carries personal settings or password data.
- **UI text and layout fixes**: English widths and wrapping were adjusted for Recent archives tabs, empty-state text, Password Vault buttons, overwrite and delete dialogs, preventing truncated labels. Drive letters are shown as `C: Drive`.
- **Previously completed features included**: multi-tab browsing (up to 6 archives), Recent / Today archives, PDF and Word (`.docx`) thumbnails, delete to Recycle Bin, optional local antivirus scan entry; all existing capabilities (split volumes, ZIP encoding switching, Password Vault, batch extraction, drag-out / copy files, sorting, extraction progress) remain unchanged.
- **Version**: stays at `0.5.19`.

## Getting started

- **Fresh install**: run `UnzipLite-v0.5.19-installer.exe`, choose Simplified Chinese or English on the language screen, and follow the wizard.
- **Portable**: unzip `UnzipLite-v0.5.19-win-x64.zip` and run `UnzipLite.exe`. Chinese is the default; for English, create `language.txt` containing `en` in the same folder.
- **Upgrading from an older portable build**: replace `UnzipLite.exe` and the docs with the new package; settings and the encrypted password vault in `%APPDATA%\UnzipLite` are preserved.
- **Changing language**: edit `language.txt` next to the executable to `en` or `zh`, then restart the app. The installer also supports `--lang=en` / `--lang=zh`.

## Release assets

- `UnzipLite-v0.5.19-installer.exe` — installer with language picker, shortcuts, uninstall, optional Explorer menu
- `UnzipLite-v0.5.19-win-x64.zip` — portable package (`UnzipLite.exe`, `README.md`, `LICENSE`, third-party notices, `scripts\install-context-menu.ps1`)
- `RELEASE_NOTES-v0.5.19.md` — Chinese release notes
- `RELEASE_NOTES-v0.5.19.en.md` — English release notes (this file)
- `SHA256SUMS.txt` — SHA-256 checksums

## Notes

- The installer is not code-signed, so Windows SmartScreen may show "Unknown publisher" on first run; choose "Run anyway".
- Encrypted RAR requires the optional UnRAR module, downloadable from **Help → About UnzipLite**. The main program does not bundle UnRAR.
- This app only extracts archives; it does not create them.