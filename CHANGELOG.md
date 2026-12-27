# Changelog

All notable changes to Akulav Launcher are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/). Older versions are described on the
[releases page](https://github.com/Akulav/akulav-mc-launcher/releases).

## [Unreleased]

## [12.2.2] - 2026-12-27

### Fixed

- Settings → About: "Check for updates" stuck out of its card.
- The nickname was missing from its box in Settings in a small window.
- The console's filter buttons broke into two rows in a small window.

## [12.2.1] - 2026-12-27

### Changed

- Everyone adds their own modpack list: a new launcher asks for its link on the Play page instead of showing an error. A link you already set is kept.

### Removed

- The built-in modpack list. Its link no longer worked. If you never set a list of your own, add one to see your packs again; installed packs stay on disk.

## [12.2.0] - 2026-12-27

### Changed

- **A flatter, calmer look, matching Fast Apps**: one near-black (or light) background with the title bar in the same colour, the page in a rounded panel, one solid blue for what matters, and no outlines or gradients on the controls. Pack settings are a panel of their own beside the Play page. The Linux window has the same colours and corners.
- "Check for updates" says so when there is nothing new or the check failed.
- The console stops following new lines when you scroll up.
- Reset settings keeps your play time.

### Fixed

- The launcher didn't come back after the game closed when it was set to minimise.
- With "Close launcher", or when closing the window during a game, the launcher hung until the game ended. It closes at once now.
- Clicks went through dialogs and notifications to what was behind them.
- An install or repair that was interrupted left a half-replaced pack that was then started. It is installed again now.
- When a pack update couldn't be downloaded, the old files were started with the new version's mod loader.
- Pack downloads showed no percentage or time left.
- Cancel could take up to a minute when a server had stopped answering.
- Clearing the cache during a game deleted files the game was using, and an already downloaded launcher update.
- Clearing the cache and uninstalling a pack froze the window while they ran.
- The nickname could be missing from its box in Settings.
- After a reset, the skin stayed on "Looking up skin…".
- A slow answer from an earlier modpack source could replace the list of the current one.
- The window's place wasn't remembered with "Close launcher".
- Text typed with an input method (Japanese, Chinese and others) could crash a text box.

## [12.1.1] - 2026-12-27

### Changed

- Releases have one file per system. The second copies under the names from before 12.1.0 are gone: Akulav Launcher older than 12.1.0 can't update itself any more, download the current file once.

## [12.1.0] - 2026-12-22

### Changed

- Release files are named the same way in every Akulav project: `akulav-mc-launcher-X.Y.Z-windows-x64-setup.exe`, `akulav-mc-launcher-X.Y.Z-linux-x64` and `akulav-mc-launcher-X.Y.Z-SHA256SUMS.txt`. The app looks for these names from now on. This release also carries the old names, so installed copies update to it as usual.

### Removed

- macOS builds: releases are for Windows and Linux only. Installed macOS copies keep working but get no more updates.

## [12.0.2] - 2026-12-21

### Added

- [docs/API.md](docs/API.md): the full API reference (modpack list and pack formats, services, command line, update check).
- [docs/RELEASING.md](docs/RELEASING.md): versions, the changelog and how a tag becomes a release with checksums.

### Changed

- Releases follow the convention shared by every Akulav app ([docs/RELEASING.md](docs/RELEASING.md)): pushing a `vX.Y.Z` tag publishes the release (a push to `main` only runs the checks), and `SHA256SUMS.txt` now also lists the SHA-256 of the source archives. The workflows are `ci.yml` (checks and builds) and `release.yml`. The release file names are unchanged, so installed copies keep updating.

## [12.0.1] - 2026-12-12

### Changed
- **Pack settings are a docked side sheet** in the Windows window: full height against the right edge, with the
  Play page making room for it instead of a card floating over it. Settings sit in grouped rows like the Settings
  page, window sizes are an even 2 × 2 grid, "When the game starts" is a list, and Folder, Repair and Uninstall
  are pinned to the bottom. Below 1100 px of width the sheet lies over the page instead. The pack settings button
  shows when the sheet is open.

### Fixed
- The play bar's status text no longer wraps one letter per line when the page is narrow.
- Memory saved on a computer with more RAM (or edited by hand) is kept within what this computer has when the game
  starts, so Java no longer refuses to start; a custom window size of 0 is ignored instead of passed to the game.
- An unreadable `settings.json` or `installed.json` is kept as `*.bad.json` instead of being silently replaced with
  defaults on the next save.
- Old Minecraft versions' asset copy skips names that would leave the assets folder.
- The download counter can't wrap around when a failed attempt rolls its bytes back.

## [12.0.0] - 2026-11-29

### Changed
- **A new window on Windows**, built with GPUI (the UI framework of the Zed editor) instead of egui. It keeps
  Windows' own title bar, so the minimise, maximise and close buttons are full size, with snap layouts on maximise,
  and it is only redrawn when something changes: idle on the Play page it uses about 2% of one core instead of
  about 19%, and about 121 MB of memory instead of 166 MB. Linux and macOS keep the egui window for now;
  `--legacy-ui` opens it on Windows too.
- **New look, shared with Akulav's other apps**: blue-grey surfaces, a blue accent and the brand gradient on the
  Play button, 16 px cards and 10 px controls, Segoe UI Variable, light and dark following Windows.
- Recommended memory leaves at least 3 GB for the system (8 GB computers get 4 GB, 6 GB computers 3 GB).
- In the new window the Play page's wallpaper is still: its animation was the main reason the old window kept the
  CPU busy (the egui window keeps the "Animated background" switch).

### Added
- **Interrupted downloads resume** where they stopped (a dropped connection, Cancel, or closing the launcher)
  instead of starting over. Every file is still checked against its hash.
- **Mojang's version list and Java runtime list are kept** and revalidated (an unchanged list costs no download),
  so installed packs start without internet and launches no longer wait on them.
- **Java found on your computer**: with "Use my own Java" on, the Java installations on this computer (from
  `JAVA_HOME`, `PATH`, the registry and the usual folders) are listed with their versions, one click to use.
- **Gaming laptops**: with a fast GPU next to built-in graphics, Minecraft is asked to run on the fast one
  (Windows' per-app graphics setting; PRIME offload on Linux). Settings → Game → Graphics lists the GPUs and has
  the switch.
- Keyboard shortcuts: Ctrl+1/2/3 for the pages, Ctrl+Enter to play, F5 to reload the pack list, Ctrl+F to filter
  the console, Esc to close a dialog or the pack settings. Settings → Launcher lists them.

### Fixed
- Files from downloaded version and pack data can no longer be written outside the launcher's folders: library
  paths and version names with `..` or a drive are refused, and native libraries whose names contain a backslash
  are skipped instead of extracted outside the natives folder.

## [11.3.0] - 2026-11-21

### Changed
- **Centred pages that grow with the window:** Play, Console and Settings sit in a centred column instead of hugging
  the left edge (the wallpaper still fills the window).
- **Settings in tabs:** Account, Game (modpack source, Java, downloads), Launcher (sounds, background, storage) and
  About, so each fits on one screen.

## [11.2.0] - 2026-11-21

### Changed
- **New look:** Windows 11's dark style, like Akulav's other apps: a flat #202020 window, #2b2b2b cards with hairline
  borders, the Windows accent blue (black text on the Play button), 4 px controls and 8 px cards, Windows-style
  switches and navigation, and Segoe UI on Windows (Inter elsewhere). No more glows, gradients or the glowing Play
  button; errors are shown in red instead of the old red accent.

### Removed
- Upgrading straight from launchers older than 11.0 (the 9.x C# launcher and the self-updating 10.x launcher):
  the launcher no longer moves data from `%APPDATA%\AkulavLauncher` / `~/.local/share/AkulavLauncher`, no longer
  cleans up `C:\AkulavLauncher` or the old *Apps* entry, the 10.x Linux `bin/` layout is no longer moved, the setup
  no longer restarts itself when started as `AkulavLauncher.exe`, and releases no longer ship `version.txt`.
  Update to 11.1.1 first, or install fresh.
- Unused code: the skin model flag, the stored game PID and version chain, and other leftovers.

## [11.1.1] - 2026-11-20

### Changed
- Docs: a new `docs/ARCHITECTURE.md` (how the launcher prepares and starts a pack), linked from the README.

## [11.1.0] - 2026-11-12

### Changed
- **The system's own title bar and window buttons** (minimise, maximise, close, snapping, drag to move) instead of custom-drawn ones. The app's name and update status moved into the sidebar.
- **New look**, in the style of Akulav's Hyve and Lumen: a deep blue-black background with soft glows, the sidebar as a floating glass panel with the app name at the top, glass cards, the current page highlighted with a gradient, softer translucent buttons and a clear accent ring around the focused text field. The Play page keeps its redstone wallpaper.

## [11.0.1] - 2026-11-12

### Fixed
- Everything now really stays in the folder you installed to. When the launcher is installed on another drive
  (for example `D:\Games\AkulavLauncher`), modpacks, worlds and Java go there too; before, data from older launchers
  that could not be moved across drives kept being used from `%APPDATA%\AkulavLauncher`.
- Old launcher data is now moved into the install folder even when it is on a different drive (it is copied, then the
  old copy is removed).
- The window size and position are saved in the install folder (`window.ron`) instead of `%APPDATA%` /
  `~/.local/share`.
- In-app updates download the new setup into the install folder (`cache\update`) instead of the system temp folder.
- A copy that is not installed keeps its data next to the program instead of in `%APPDATA%`.
- Minecraft and the Forge/NeoForge installers use `cache\tmp` in the install folder as their temp folder instead of the
  system temp folder.

### Changed
- The uninstaller also removes the downloaded update and the saved window position.
