use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use super::paths::{load_or_keep_aside, write_atomic, Paths};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum AfterLaunch {
    /// Minimize the launcher while playing and bring it back when the game closes.
    #[default]
    Minimize,
    /// Leave the launcher open (useful to watch the console).
    KeepOpen,
    /// Close the launcher as soon as the game starts.
    Close,
}

impl AfterLaunch {
    pub const ALL: [AfterLaunch; 3] = [AfterLaunch::Minimize, AfterLaunch::KeepOpen, AfterLaunch::Close];
    pub fn label(self) -> &'static str {
        match self {
            AfterLaunch::Minimize => "Minimize launcher",
            AfterLaunch::KeepOpen => "Keep launcher open",
            AfterLaunch::Close => "Close launcher",
        }
    }
}

pub const DEFAULT_JVM_ARGS: &str = "-XX:+UnlockExperimentalVMOptions -XX:+UseG1GC -XX:G1NewSizePercent=20 -XX:G1ReservePercent=20 -XX:MaxGCPauseMillis=50 -XX:G1HeapRegionSize=32M";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PackSettings {
    pub ram_mb: u32,
    pub jvm_args: String,
    pub custom_resolution: bool,
    pub width: u32,
    pub height: u32,
    pub after_launch: AfterLaunch,
    /// Total time spent in game with this pack.
    pub play_seconds: u64,
    pub last_played: Option<chrono::DateTime<chrono::Utc>>,
}

impl Default for PackSettings {
    fn default() -> Self {
        Self {
            ram_mb: 4096,
            jvm_args: DEFAULT_JVM_ARGS.to_string(),
            custom_resolution: false,
            width: 1280,
            height: 720,
            after_launch: AfterLaunch::Minimize,
            play_seconds: 0,
            last_played: None,
        }
    }
}

impl PackSettings {
    /// Sensible default RAM for a modpack given the machine's memory.
    pub fn with_recommended_ram(total_ram_mb: u64) -> Self {
        Self { ram_mb: recommended_ram_mb(total_ram_mb), ..Default::default() }
    }
}

/// The most memory a pack may get: what the computer has minus 1 GB for the system, never below 2 GB.
pub fn max_ram_mb(total_ram_mb: u64) -> u32 {
    total_ram_mb.saturating_sub(1024).clamp(2048, u32::MAX as u64) as u32
}

impl PackSettings {
    /// Memory to start the game with: the saved value kept inside 1 GB ..= [`max_ram_mb`], so a
    /// settings file from a bigger computer (or edited by hand) can't stop Java from starting.
    pub fn launch_ram_mb(&self, total_ram_mb: u64) -> u32 {
        self.ram_mb.clamp(1024, max_ram_mb(total_ram_mb))
    }

    /// The custom window size, if it is on and usable.
    pub fn launch_resolution(&self) -> Option<(u32, u32)> {
        (self.custom_resolution && self.width >= 320 && self.height >= 240).then_some((self.width.min(16384), self.height.min(16384)))
    }
}

/// Half of system memory, but leaving at least 3 GB for the system, clamped to 2–8 GB and rounded
/// to 512 MB (8 GB → 4 GB, 6 GB → 3 GB, 4 GB → 2 GB, 32 GB → 8 GB).
pub fn recommended_ram_mb(total_ram_mb: u64) -> u32 {
    let half = (total_ram_mb / 2).min(total_ram_mb.saturating_sub(3072)).clamp(2048, 8192);
    ((half / 512) * 512) as u32
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub username: String,
    pub selected_pack: Option<String>,
    /// Overrides the default modpack list URL when set.
    pub modpack_list_url: Option<String>,
    /// Use this Java executable instead of the automatically downloaded runtime.
    pub java_path: Option<String>,
    pub click_sound: bool,
    /// Animated wallpaper with embers on the Play page.
    pub animated_background: bool,
    pub concurrent_downloads: usize,
    /// On a computer with two GPUs (a gaming laptop), run the game on the fast one.
    pub prefer_fast_gpu: bool,
    pub packs: HashMap<String, PackSettings>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            username: "Steve".into(),
            selected_pack: None,
            modpack_list_url: None,
            java_path: None,
            click_sound: true,
            animated_background: true,
            concurrent_downloads: 16,
            prefer_fast_gpu: true,
            packs: HashMap::new(),
        }
    }
}

impl Settings {
    pub fn load(paths: &Paths) -> Self {
        load_or_keep_aside(&paths.settings_file())
    }

    pub fn save(&self, paths: &Paths) -> anyhow::Result<()> {
        write_atomic(&paths.settings_file(), &serde_json::to_vec_pretty(self)?)?;
        Ok(())
    }

    /// The defaults again. What isn't a setting stays: the selected pack, and how long and when
    /// each pack was played.
    pub fn reset(&self, total_ram_mb: u64) -> Self {
        let played = |p: &PackSettings| PackSettings { play_seconds: p.play_seconds, last_played: p.last_played, ..PackSettings::with_recommended_ram(total_ram_mb) };
        Self {
            selected_pack: self.selected_pack.clone(),
            packs: self.packs.iter().map(|(name, p)| (name.clone(), played(p))).collect(),
            ..Default::default()
        }
    }

    /// The link of the user's modpack list, if they have added one.
    pub fn list_url(&self) -> Option<String> {
        self.modpack_list_url.as_deref().map(str::trim).filter(|u| !u.is_empty()).map(String::from)
    }

    pub fn pack(&mut self, name: &str, total_ram_mb: u64) -> &mut PackSettings {
        self.packs
            .entry(name.to_string())
            .or_insert_with(|| PackSettings::with_recommended_ram(total_ram_mb))
    }
}

/// Validates a Minecraft offline nickname. Returns a user-facing error message on failure.
pub fn validate_username(name: &str) -> Result<(), &'static str> {
    let len = name.chars().count();
    if len < 3 {
        return Err("Nickname must be at least 3 characters.");
    }
    if len > 16 {
        return Err("Nickname can be at most 16 characters.");
    }
    if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err("Only letters, digits and underscores are allowed.");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_values_stay_usable() {
        let mut ps = PackSettings { ram_mb: 65536, ..Default::default() };
        assert_eq!(ps.launch_ram_mb(16384), 15360);
        ps.ram_mb = 0;
        assert_eq!(ps.launch_ram_mb(16384), 1024);
        assert_eq!(max_ram_mb(2048), 2048);
        assert_eq!(ps.launch_resolution(), None);
        ps.custom_resolution = true;
        assert_eq!(ps.launch_resolution(), Some((1280, 720)));
        ps.width = 0;
        assert_eq!(ps.launch_resolution(), None);
    }

    #[test]
    fn a_reset_keeps_the_play_time() {
        let mut s = Settings { username: "Alex".into(), selected_pack: Some("P".into()), ..Default::default() };
        *s.pack("P", 16384) = PackSettings { ram_mb: 2048, play_seconds: 3600, custom_resolution: true, ..Default::default() };
        let mut r = s.reset(16384);
        assert_eq!((r.username.as_str(), r.selected_pack.as_deref()), ("Steve", Some("P")));
        let p = r.pack("P", 16384);
        assert_eq!((p.play_seconds, p.ram_mb, p.custom_resolution), (3600, 8192, false));
    }

    #[test]
    fn an_update_keeps_the_saved_modpack_list() {
        // a settings.json as 12.2.0 and older wrote it
        let old = r#"{"username":"Alex","selected_pack":"P","modpack_list_url":"https://example.com/mine.json","java_path":null,"click_sound":false}"#;
        let s: Settings = serde_json::from_str(old).unwrap();
        assert_eq!(s.list_url().as_deref(), Some("https://example.com/mine.json"));
        let saved: Settings = serde_json::from_slice(&serde_json::to_vec_pretty(&s).unwrap()).unwrap();
        assert_eq!(saved.list_url().as_deref(), Some("https://example.com/mine.json"));
    }

    #[test]
    fn no_modpack_list_unless_the_user_added_one() {
        let mut s = Settings::default();
        assert_eq!(s.list_url(), None);
        s.modpack_list_url = Some("  ".into());
        assert_eq!(s.list_url(), None);
        s.modpack_list_url = Some(" https://example.com/a.json ".into());
        assert_eq!(s.list_url().as_deref(), Some("https://example.com/a.json"));
        assert_eq!(s.reset(8192).list_url(), None);
    }

    #[test]
    fn usernames() {
        assert!(validate_username("Steve").is_ok());
        assert!(validate_username("a_b_1").is_ok());
        assert!(validate_username("ab").is_err());
        assert!(validate_username("this_name_is_way_too_long").is_err());
        assert!(validate_username("bad name").is_err());
        assert!(validate_username("Ünï").is_err());
    }

    #[test]
    fn ram_recommendation() {
        assert_eq!(recommended_ram_mb(16 * 1024), 8192);
        assert_eq!(recommended_ram_mb(8 * 1024), 4096);
        assert_eq!(recommended_ram_mb(2 * 1024), 2048);
        assert_eq!(recommended_ram_mb(64 * 1024), 8192);
    }

    #[test]
    fn settings_tolerate_missing_fields() {
        let s: Settings = serde_json::from_str(r#"{"username":"Alex"}"#).unwrap();
        assert_eq!(s.username, "Alex");
        assert!(s.click_sound);
        assert_eq!(s.concurrent_downloads, 16);
    }
}
