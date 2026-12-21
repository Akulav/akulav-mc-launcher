# API reference

Akulav Launcher is a desktop Minecraft launcher for a curated list of modpacks. It has no server of its own. Its
interfaces are the **modpack list** it reads (the one format a pack maintainer writes), the **Mojang, loader and
skin services** it downloads from, the **command line**, the **environment variables**, the **files** it keeps and
the **update check**. This page documents each: what it does, how and why. The code is in `src/launcher/`.

| Interface | Where |
|---|---|
| [Modpack list](#modpack-list) | `src/launcher/modpacks.rs` |
| [Pack archives](#pack-archives) | `src/launcher/modpacks.rs` |
| [Mojang and mod-loader services](#mojang-and-mod-loader-services) | `src/launcher/minecraft/`, `src/launcher/skins.rs` |
| [Command line](#command-line---cli) and [start-up flags](#start-up-flags) | `src/cli.rs`, `src/main.rs`, `src/launcher/install/` |
| [Environment variables](#environment-variables) | `src/launcher/paths.rs`, `src/gui/app.rs`, `src/launcher/update.rs` |
| [Files](#files) | `src/launcher/paths.rs`, `settings.rs` |
| [Update check and release files](#update-check) | `src/launcher/update.rs`, `.github/workflows/release.yml` |

---

## Modpack list

A JSON array downloaded from `https://akulav.com/shared/aa7e873115b2344cc291045b` (or the `modpack_list_url`
setting). The field names are capitalised because they match the original launcher's file, which stays compatible.

```json
[
  {
    "Name": "GoldenEra - Ultimate",
    "Version": "7.2.0",
    "API": "neoforge-21.1.248",
    "URL": "https://akulav.com/shared/77a416c8106b356988b3f49b",
    "Description": "optional blurb shown in the launcher"
  }
]
```

| Field | Meaning |
|---|---|
| `Name` | The pack's identity: its instance folder (`instances/<Name>`), its settings and its entry in `installed.json` |
| `Version` | The pack's own version. When it differs from the installed one, the launcher offers an update |
| `API` | The Minecraft version id to launch: vanilla (`1.21.1`), `neoforge-<v>`, Forge (`1.20.1-forge-47.3.0` or `forge-1.20.1-47.3.0`), `fabric-loader-<v>-<mc>` or `quilt-loader-<v>-<mc>`. A missing loader is installed automatically (`loader.rs`) |
| `URL` | Download link of the pack archive (a zip) |
| `Description` | Optional |

**Offline fallback:** every good list is saved as `modpacks_cache.json`; when the list can't be downloaded, the
cached one is used so installed packs still launch.

## Pack archives

`URL` points at a zip. Installing (`install_pack`):

1. The zip is downloaded to `cache/<name>-<version>.zip` with live progress (the size may be unknown up front).
2. On an **update**, the instance's `mods/` and `config/` are wiped first, so mods removed from the pack don't linger.
   Saves, screenshots, options and everything else stay.
3. Entries are extracted with their paths checked (`enclosed_name`, so a crafted zip can't write outside the folder).
   Top-level `versions/`, `libraries/` and `assets/` go to the **shared store** used by every pack; the rest goes to
   `instances/<Name>/`.
4. `installed.json` records the pack's `Version`, `API`, the time and the version id really installed (Forge
   installers can name it differently).

## Mojang and mod-loader services

| Service | Used for |
|---|---|
| `piston-meta.mojang.com/mc/game/version_manifest_v2.json` | The list of Minecraft versions and where each version JSON is |
| version JSONs, `libraries.minecraft.net`, `resources.download.minecraft.net` | Libraries, the client jar, assets and natives. Version JSONs are merged through `inheritsFrom` (loader profiles inherit vanilla) and their OS rules evaluated. Every file has a SHA-1 in its JSON; existing files are checked by size, or **re-hashed with Repair** |
| `launchermeta.mojang.com/.../java-runtime/.../all.json` | The exact Java runtime Mojang ships for that Minecraft version, downloaded into `shared/` (unless `java_path` is set) |
| `meta.fabricmc.net/v2/versions/loader/{mc}/{loader}/profile/json`, `maven.fabricmc.net` | Fabric profiles and libraries |
| `meta.quiltmc.org/v3/versions/loader/{mc}/{loader}/profile/json` | Quilt profiles |
| `maven.minecraftforge.net/.../forge-{full}-installer.jar`, `maven.neoforged.net/.../neoforge-{v}-installer.jar` | Forge and NeoForge installers, run headless to produce their version |
| `api.mojang.com/users/profiles/minecraft/{name}`, `sessionserver.mojang.com/session/minecraft/profile/{id}`, `skinsystem.ely.by/skins/{name}.png` | The avatar's skin: the official profile for that nickname first, then Ely.by, the same order as the packs' CustomSkinLoader. Results, including "no skin", are cached for a few hours |

**Launching** (`launch.rs`): the merged version becomes a Java command line with the pack's RAM (`-Xmx`), extra JVM
arguments and optional resolution. Players are **offline**: `auth_player_name` is the nickname, `auth_uuid` the
offline UUID Minecraft servers expect for that name (`OfflinePlayer:<name>`, MD5, version 3), and the access token,
session and xuid are `0`. On a laptop with two GPUs, `prefer_fast_gpu` asks the system to run Java on the fast one.

## Command line (`--cli`)

Headless mode for troubleshooting and scripting; it uses the same data folder and settings as the window.

```text
AkulavLauncher --cli list
AkulavLauncher --cli launch "<pack name>" [--user NAME] [--ram MB] [--repair] [--prepare-only]
```

| Command | What it does |
|---|---|
| `list` | Prints every pack of the list as `Name<TAB>Version<TAB>API` (`0`, or `1` when no list could be loaded) |
| `launch <pack>` | Installs or updates the pack if needed, prepares the version (Java, loader, libraries, assets) and starts the game, printing logs and progress; `==> game exited with …` at the end. `2` for an unknown pack or missing name |
| `--user NAME` | Nickname for this launch (default: the setting) |
| `--ram MB` | Memory for this launch (default: the pack's setting) |
| `--repair` | Re-hash every file and download what doesn't match |
| `--prepare-only` | Do everything except start the game |

## Start-up flags

| Flag | Effect |
|---|---|
| `--version` | Prints the version and exits |
| `--legacy-ui` | Windows: open the egui window instead of GPUI |
| `--installed`, `--updated-from <version>` | Set by the setup / self-installer / updater; the window greets a first start or says what changed |
| `--portable`, `--here`, `--uninstall` | Run portable; don't offer to install this once; remove the installed app (Linux/macOS) |

## Environment variables

| Variable | Effect |
|---|---|
| `AKULAV_DATA_DIR` | Use this folder for all data (portable copies, tests) |
| `AKULAV_PORTABLE` | Same as `--portable` |
| `AKULAV_UPDATE_URL` | Read the "latest release" JSON from this URL instead of GitHub (testing the updater) |
| `AKULAV_UI_PAGE` | Open the window on a given page (`page` or `page:detail`; screenshots) |
| `AKULAV_TRACE_RENDER` | Print every redraw of the GPUI window (performance work) |

## Files

Everything lives under one data folder: the install folder, next to the program.

| Path | Contents |
|---|---|
| `settings.json` | `username`, `selected_pack`, `modpack_list_url`, `java_path`, `click_sound`, `animated_background`, `concurrent_downloads`, `prefer_fast_gpu`, and per pack (`packs.<Name>`): `ram_mb`, `jvm_args`, `custom_resolution`, `width`, `height`, `after_launch`, `play_seconds`, `last_played` |
| `installed.json` | `packs.<Name>`: `version`, `api`, `installed_at`, `resolved_version` |
| `modpacks_cache.json` | The last good modpack list |
| `shared/` | Versions, libraries, assets and Java runtimes, shared by every pack |
| `instances/<Name>/` | Each pack's game folder (mods, config, saves, screenshots…) |
| `cache/`, `logs/` | Temporary downloads; launcher logs |

`settings.json` and `installed.json` are written atomically; an unreadable file is renamed to `*.bad.json` and defaults are used, so it is never silently overwritten.

## Update check

`GET https://api.github.com/repos/Akulav/akulav-mc-launcher/releases/latest` (or `AKULAV_UPDATE_URL`): drafts and
pre-releases ignored, the tag's `v` dropped, versions compared numerically. An update is offered only when the release
has this system's file and its line in `SHA256SUMS.txt`; the download must match before the setup runs in update mode
(Windows) or the program is swapped in place (Linux, macOS) and restarted with `--updated-from`.

### Release files

Their names are API: installed launchers download them by name. They never change.

| File | System |
|---|---|
| `AkulavLauncher-setup.exe` | Windows x64: Inno Setup, installs and updates the same folder |
| `AkulavLauncher-linux-x64` | Linux x64: the program, installs itself into a folder you pick |
| `AkulavLauncher-macos-arm64` | macOS Apple Silicon: the program, installs itself as an `.app` |
| `SHA256SUMS.txt` | SHA-256 of the three and of the source archives (`akulav-mc-launcher-X.Y.Z.zip`, `.tar.gz`) |

How releases are made: [RELEASING.md](RELEASING.md).
