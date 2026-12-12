//! Filesystem layout of the launcher.
//!
//! Everything lives under one data folder: the install folder the user chose (see
//! [`super::install::data_root`]), next to the program itself:
//!
//! ```text
//! AkulavLauncher/
//!   settings.json          launcher + per-pack settings
//!   installed.json         which pack versions are installed
//!   modpacks_cache.json    last good modpack list (offline fallback)
//!   shared/                versions, libraries, assets, Java runtimes (shared by all packs)
//!   instances/<pack>/      game directory of each pack (mods, config, saves, ...)
//!   cache/                 temporary downloads
//!   logs/                  launcher logs
//! ```

use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct Paths {
    pub root: PathBuf,
    pub shared: PathBuf,
    pub instances: PathBuf,
    pub cache: PathBuf,
    pub logs: PathBuf,
}

impl Paths {
    /// `AKULAV_DATA_DIR` overrides the location (portable installs, testing).
    pub fn detect() -> anyhow::Result<Self> {
        if let Some(dir) = std::env::var_os("AKULAV_DATA_DIR").filter(|d| !d.is_empty()) {
            return Ok(Self::at(dir.into()));
        }
        let root = super::install::data_root().ok_or_else(|| anyhow::anyhow!("could not locate the user data folder"))?;
        Ok(Self::at(root))
    }

    pub fn at(root: PathBuf) -> Self {
        Self {
            shared: root.join("shared"),
            instances: root.join("instances"),
            cache: root.join("cache"),
            logs: root.join("logs"),
            root,
        }
    }

    pub fn ensure(&self) -> std::io::Result<()> {
        for d in [&self.root, &self.shared, &self.instances, &self.cache, &self.logs] {
            std::fs::create_dir_all(d)?;
        }
        Ok(())
    }

    pub fn settings_file(&self) -> PathBuf {
        self.root.join("settings.json")
    }
    pub fn installed_file(&self) -> PathBuf {
        self.root.join("installed.json")
    }
    /// Java's temp folder (`-Djava.io.tmpdir`) for the game and loader installers, so nothing
    /// they extract lands in the system temp folder.
    pub fn java_tmp(&self) -> PathBuf {
        self.cache.join("tmp")
    }
    /// Mojang's version list and Java runtime index, revalidated with ETags (`net::get_cached_text`).
    pub fn meta_cache(&self) -> PathBuf {
        self.cache.join("meta")
    }
    pub fn modpack_cache_file(&self) -> PathBuf {
        self.root.join("modpacks_cache.json")
    }
    pub fn versions(&self) -> PathBuf {
        self.shared.join("versions")
    }
    pub fn libraries(&self) -> PathBuf {
        self.shared.join("libraries")
    }
    pub fn assets(&self) -> PathBuf {
        self.shared.join("assets")
    }
    pub fn runtimes(&self) -> PathBuf {
        self.shared.join("runtime")
    }
    pub fn version_dir(&self, id: &str) -> PathBuf {
        self.versions().join(id)
    }
    pub fn version_json(&self, id: &str) -> PathBuf {
        self.version_dir(id).join(format!("{id}.json"))
    }
    pub fn version_jar(&self, id: &str) -> PathBuf {
        self.version_dir(id).join(format!("{id}.jar"))
    }
    pub fn instance_dir(&self, pack_name: &str) -> PathBuf {
        self.instances.join(sanitize_dir_name(pack_name))
    }
}

/// Make a pack name safe to use as a folder name on every OS.
pub fn sanitize_dir_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let trimmed = cleaned.trim().trim_end_matches('.').trim();
    if trimmed.is_empty() {
        "pack".to_string()
    } else {
        trimmed.to_string()
    }
}

/// A path from a version or pack file that stays inside the folder it is joined onto: relative,
/// no `..`, no drive or root, either slash. Library paths and version ids come from JSON the
/// launcher downloads (or from a custom pack list), so they are checked before they touch the disk.
pub fn safe_relative(p: &str) -> bool {
    !p.is_empty()
        && !p.starts_with(['/', '\\'])
        && !p.contains(':')
        && p.split(['/', '\\']).all(|c| !c.is_empty() && c != "." && c != "..")
}

/// A single file or folder name (a version id, a native library) with no path in it.
pub fn safe_name(n: &str) -> bool {
    safe_relative(n) && !n.contains(['/', '\\'])
}

/// Write a file atomically (write to a temp file, then rename over the target).
pub fn write_atomic(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, contents)?;
    std::fs::rename(&tmp, path)
}

/// Read a JSON file the app keeps (settings, installed packs). A missing file gives the default;
/// one that can't be read as JSON is renamed to `<name>.bad.json` first, so the next save doesn't
/// silently replace what the user had with defaults.
pub fn load_or_keep_aside<T: serde::de::DeserializeOwned + Default>(path: &Path) -> T {
    let Ok(bytes) = std::fs::read(path) else { return T::default() };
    match serde_json::from_slice(&bytes) {
        Ok(v) => v,
        Err(_) => {
            let _ = std::fs::rename(path, path.with_extension("bad.json"));
            T::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unreadable_json_is_kept_aside() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("settings.json");
        std::fs::write(&f, b"{ not json").unwrap();
        let v: std::collections::HashMap<String, u32> = load_or_keep_aside(&f);
        assert!(v.is_empty());
        assert!(!f.exists());
        assert_eq!(std::fs::read(d.path().join("settings.bad.json")).unwrap(), b"{ not json");
        let missing: std::collections::HashMap<String, u32> = load_or_keep_aside(&d.path().join("nope.json"));
        assert!(missing.is_empty());
    }

    #[test]
    fn paths_from_downloaded_files_stay_inside() {
        assert!(safe_relative("net/minecraft/client/1.21.1/client-1.21.1.jar"));
        assert!(safe_name("neoforge-21.1.172"));
        assert!(safe_name("fabric-loader-0.16.9-1.21.1"));
        for bad in ["../evil.jar", "a/../../b", r"a\..\b", "/etc/passwd", r"\\server\share", "C:/Windows/x.dll", "", "a//b", "./x"] {
            assert!(!safe_relative(bad), "{bad}");
        }
        assert!(!safe_name("a/b"));
        assert!(!safe_name(r"..\evil.dll"));
        assert!(!safe_name(".."));
    }

    #[test]
    fn sanitizes_names() {
        assert_eq!(sanitize_dir_name("GoldenEra - Ultimate"), "GoldenEra - Ultimate");
        assert_eq!(sanitize_dir_name("a:b/c?"), "a_b_c_");
        assert_eq!(sanitize_dir_name("  ..  "), "pack");
        assert_eq!(sanitize_dir_name("Pack."), "Pack");
    }
}
