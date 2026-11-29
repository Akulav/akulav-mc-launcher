//! What this computer has, found at run time instead of assumed: installed Java runtimes and the
//! graphics adapters (so a laptop with two GPUs can run Minecraft on the fast one).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

// -------------------------------------------------------------------------------------------------
// Java
// -------------------------------------------------------------------------------------------------

/// A Java installation found on this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JavaInstall {
    /// The `java` executable.
    pub path: PathBuf,
    /// Major version (8, 17, 21, …), when it could be read.
    pub major: Option<u32>,
    /// The full version string, e.g. "21.0.4".
    pub version: Option<String>,
}

/// The executable's file name.
fn java_name() -> &'static str {
    if cfg!(windows) {
        "java.exe"
    } else {
        "java"
    }
}

/// `"1.8.0_392"` → 8, `"21.0.4"` → 21, `"17"` → 17.
pub fn java_major(version: &str) -> Option<u32> {
    let mut parts = version.split(|c: char| !c.is_ascii_digit()).filter(|s| !s.is_empty());
    let first: u32 = parts.next()?.parse().ok()?;
    if first == 1 {
        parts.next()?.parse().ok()
    } else {
        Some(first)
    }
}

/// The version from a JDK/JRE's `release` file (`JAVA_VERSION="21.0.4"`), next to `bin/`.
fn release_version(home: &Path) -> Option<String> {
    let text = std::fs::read_to_string(home.join("release")).ok()?;
    text.lines().find_map(|l| l.strip_prefix("JAVA_VERSION=").map(|v| v.trim().trim_matches('"').to_string()))
}

/// The version printed by `java -version` (slower: starts a JVM). Used when there is no `release` file.
fn probe_version(java: &Path) -> Option<String> {
    let mut cmd = Command::new(java);
    cmd.arg("-version");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let out = cmd.output().ok()?;
    let text = String::from_utf8_lossy(&out.stderr);
    let start = text.find('"')? + 1;
    let end = start + text[start..].find('"')?;
    Some(text[start..end].to_string())
}

fn describe(java: PathBuf) -> JavaInstall {
    let home = java.parent().and_then(Path::parent).map(Path::to_path_buf);
    let version = home.as_deref().and_then(release_version).or_else(|| probe_version(&java));
    JavaInstall { major: version.as_deref().and_then(java_major), version, path: java }
}

/// Folders that usually hold several Java installations, one per subfolder.
fn search_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if cfg!(windows) {
        for var in ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"] {
            if let Some(pf) = std::env::var_os(var) {
                let pf = PathBuf::from(pf);
                for vendor in ["Java", "Eclipse Adoptium", "Eclipse Foundation", "Microsoft", "Zulu", "BellSoft", "Amazon Corretto", "Semeru", "OpenJDK"] {
                    roots.push(pf.join(vendor));
                }
            }
        }
    } else if cfg!(target_os = "macos") {
        roots.push(PathBuf::from("/Library/Java/JavaVirtualMachines"));
        if let Some(home) = dirs::home_dir() {
            roots.push(home.join("Library/Java/JavaVirtualMachines"));
        }
    } else {
        roots.extend(["/usr/lib/jvm", "/usr/lib64/jvm", "/usr/java", "/opt/java", "/opt/jdk"].map(PathBuf::from));
    }
    if let Some(home) = dirs::home_dir() {
        roots.push(home.join(".sdkman/candidates/java"));
        roots.push(home.join(".jdks")); // IntelliJ's downloads
    }
    roots
}

/// The `java` executable of a JDK/JRE home folder, if it has one.
fn java_in_home(home: &Path) -> Option<PathBuf> {
    [home.join("bin").join(java_name()), home.join("Contents/Home/bin").join(java_name())].into_iter().find(|p| p.is_file())
}

#[cfg(windows)]
fn registry_homes() -> Vec<PathBuf> {
    use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_64KEY};
    use winreg::RegKey;
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let mut homes = Vec::new();
    // Oracle's keys, and Adoptium / Zulu / Microsoft builds that register the same way.
    for base in [
        r"SOFTWARE\JavaSoft\JDK",
        r"SOFTWARE\JavaSoft\JRE",
        r"SOFTWARE\JavaSoft\Java Development Kit",
        r"SOFTWARE\JavaSoft\Java Runtime Environment",
    ] {
        let Ok(key) = hklm.open_subkey_with_flags(base, KEY_READ | KEY_WOW64_64KEY) else { continue };
        for name in key.enum_keys().flatten() {
            if let Ok(v) = key.open_subkey(&name).and_then(|k| k.get_value::<String, _>("JavaHome")) {
                homes.push(PathBuf::from(v));
            }
        }
    }
    homes
}

#[cfg(not(windows))]
fn registry_homes() -> Vec<PathBuf> {
    Vec::new()
}

/// The real path of a file (links resolved), without the `\\?\` prefix Windows adds, which people
/// don't recognise and some programs don't accept.
pub fn canonical(p: &Path) -> PathBuf {
    let c = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    match c.to_str().and_then(|s| s.strip_prefix(r"\\?\")) {
        Some(rest) if !rest.starts_with("UNC") => PathBuf::from(rest),
        _ => c,
    }
}

/// Every Java installation that can be found: `JAVA_HOME`, `PATH`, the registry (Windows) and the
/// usual install folders. Newest first; the same executable is listed once.
pub fn find_java() -> Vec<JavaInstall> {
    let mut found: BTreeSet<PathBuf> = BTreeSet::new();
    let mut add = |p: PathBuf| {
        if p.is_file() {
            found.insert(canonical(&p));
        }
    };
    if let Some(home) = std::env::var_os("JAVA_HOME") {
        if let Some(j) = java_in_home(Path::new(&home)) {
            add(j);
        }
    }
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            add(dir.join(java_name()));
        }
    }
    for home in registry_homes() {
        if let Some(j) = java_in_home(&home) {
            add(j);
        }
    }
    for root in search_roots() {
        let Ok(rd) = std::fs::read_dir(&root) else { continue };
        for e in rd.flatten() {
            if let Some(j) = java_in_home(&e.path()) {
                add(j);
            }
        }
    }
    // Windows' "Java launcher" stubs in System32/javapath just forward to a real install
    // that is listed anyway.
    let mut list: Vec<JavaInstall> = found
        .into_iter()
        .filter(|p| !p.to_string_lossy().to_ascii_lowercase().contains("javapath"))
        .map(describe)
        .collect();
    list.sort_by(|a, b| b.major.cmp(&a.major).then_with(|| a.path.cmp(&b.path)));
    list
}

// -------------------------------------------------------------------------------------------------
// GPUs
// -------------------------------------------------------------------------------------------------

// macOS lists no GPUs (the system switches between them itself), so most of this is unused there.
#[cfg_attr(target_os = "macos", allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuVendor {
    Nvidia,
    Amd,
    Intel,
    Apple,
    Other,
}

#[cfg_attr(target_os = "macos", allow(dead_code))]
impl GpuVendor {
    /// From a PCI vendor id.
    pub fn from_pci(id: u32) -> Self {
        match id {
            0x10de => GpuVendor::Nvidia,
            0x1002 | 0x1022 => GpuVendor::Amd,
            0x8086 => GpuVendor::Intel,
            0x106b => GpuVendor::Apple,
            _ => GpuVendor::Other,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            GpuVendor::Nvidia => "NVIDIA",
            GpuVendor::Amd => "AMD",
            GpuVendor::Intel => "Intel",
            GpuVendor::Apple => "Apple",
            GpuVendor::Other => "Other",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gpu {
    pub name: String,
    pub vendor: GpuVendor,
    /// Video memory in MiB, when the system says.
    pub vram_mb: Option<u64>,
}

impl Gpu {
    /// A separate card (or a laptop's dedicated chip) rather than graphics built into the CPU.
    /// Intel's integrated parts and AMD's APUs are told apart by name; Intel Arc cards are discrete.
    pub fn discrete(&self) -> bool {
        let n = self.name.to_ascii_lowercase();
        match self.vendor {
            GpuVendor::Nvidia => true,
            GpuVendor::Intel => n.contains("arc a") || n.contains("arc b") || n.contains("arc(tm) a") || n.contains("arc(tm) b"),
            GpuVendor::Amd => !(n.contains("radeon(tm) graphics") || n.contains("radeon graphics") || n.contains("vega") && !n.contains("rx")),
            GpuVendor::Apple | GpuVendor::Other => false,
        }
    }
}

/// The graphics adapters of this computer (display adapters only; no virtual/remote ones).
#[cfg(windows)]
pub fn gpus() -> Vec<Gpu> {
    use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ};
    use winreg::RegKey;
    // The Display adapter class: one numbered subkey per installed adapter.
    const CLASS: &str = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
    let Ok(class) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(CLASS, KEY_READ) else { return Vec::new() };
    let mut out: Vec<Gpu> = Vec::new();
    for sub in class.enum_keys().flatten().filter(|k| k.chars().all(|c| c.is_ascii_digit())) {
        let Ok(key) = class.open_subkey_with_flags(&sub, KEY_READ) else { continue };
        let Ok(name) = key.get_value::<String, _>("DriverDesc") else { continue };
        let device = key.get_value::<String, _>("MatchingDeviceId").unwrap_or_default().to_ascii_lowercase();
        let Some(ven) = device.split("ven_").nth(1).and_then(|v| u32::from_str_radix(&v[..4.min(v.len())], 16).ok()) else {
            continue; // not a PCI adapter (Microsoft Basic Display, remote desktop, virtual displays)
        };
        let vram_mb = key
            .get_raw_value("HardwareInformation.qwMemorySize")
            .ok()
            .and_then(|v| v.bytes.get(..8).map(|b| u64::from_le_bytes(b.try_into().unwrap())))
            .or_else(|| key.get_raw_value("HardwareInformation.MemorySize").ok().and_then(|v| v.bytes.get(..4).map(|b| u32::from_le_bytes(b.try_into().unwrap()) as u64)))
            .map(|b| b / (1024 * 1024))
            .filter(|&m| m > 0);
        let gpu = Gpu { name: name.trim().to_string(), vendor: GpuVendor::from_pci(ven), vram_mb };
        if !out.contains(&gpu) {
            out.push(gpu);
        }
    }
    out
}

#[cfg(target_os = "linux")]
pub fn gpus() -> Vec<Gpu> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir("/sys/class/drm") else { return out };
    let mut cards: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("card") && !n.contains('-')))
        .collect();
    cards.sort();
    for card in cards {
        let dev = card.join("device");
        let read_hex = |f: &str| std::fs::read_to_string(dev.join(f)).ok().and_then(|s| u32::from_str_radix(s.trim().trim_start_matches("0x"), 16).ok());
        let Some(vendor_id) = read_hex("vendor") else { continue };
        let vendor = GpuVendor::from_pci(vendor_id);
        let device = read_hex("device").unwrap_or(0);
        let vram_mb = std::fs::read_to_string(dev.join("mem_info_vram_total")).ok().and_then(|s| s.trim().parse::<u64>().ok()).map(|b| b / (1024 * 1024));
        // The kernel has no marketing name; the vendor and PCI id identify it well enough.
        let mut name = format!("{} GPU ({:04x})", vendor.label(), device);
        if vendor == GpuVendor::Nvidia || vram_mb.is_some_and(|m| m >= 1024) {
            name.push_str(" (dedicated)");
        }
        out.push(Gpu { name, vendor, vram_mb });
    }
    out
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn gpus() -> Vec<Gpu> {
    // macOS: one GPU (or the system switches between them on its own).
    Vec::new()
}

/// Whether this computer has a fast GPU next to a slower one (a gaming laptop), where Windows or
/// the Linux driver may run Java on the slow one unless told otherwise.
pub fn is_hybrid(gpus: &[Gpu]) -> bool {
    gpus.len() > 1 && gpus.iter().any(Gpu::discrete) && gpus.iter().any(|g| !g.discrete())
}

/// Ask the system to run `java` on the high-performance GPU.
///
/// Windows: the same per-app setting as Settings → System → Display → Graphics (a value under
/// `HKCU\Software\Microsoft\DirectX\UserGpuPreferences`). Only the launcher's own process writes
/// it, only for this executable, and only on a computer with two GPUs.
#[cfg(windows)]
pub fn prefer_fast_gpu(java: &Path) -> std::io::Result<()> {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(r"Software\Microsoft\DirectX\UserGpuPreferences")?;
    // the spelling Windows matches against (no \\?\ prefix)
    let exe = canonical(java).to_string_lossy().to_string();
    key.set_value(exe.as_str(), &"GpuPreference=2;")?;
    // javaw.exe sits next to java.exe; packs started by other tools use it
    if let Some(w) = exe.strip_suffix("java.exe") {
        let javaw = format!("{w}javaw.exe");
        if Path::new(&javaw).is_file() {
            key.set_value(javaw.as_str(), &"GpuPreference=2;")?;
        }
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn prefer_fast_gpu(_java: &Path) -> std::io::Result<()> {
    Ok(())
}

/// Environment for the game process that selects the fast GPU (Linux PRIME offload).
pub fn fast_gpu_env(gpus: &[Gpu]) -> Vec<(&'static str, &'static str)> {
    if !cfg!(target_os = "linux") || !is_hybrid(gpus) {
        return Vec::new();
    }
    if gpus.iter().any(|g| g.vendor == GpuVendor::Nvidia) {
        vec![("__NV_PRIME_RENDER_OFFLOAD", "1"), ("__GLX_VENDOR_LIBRARY_NAME", "nvidia"), ("__VK_LAYER_NV_optimus", "NVIDIA_only")]
    } else {
        vec![("DRI_PRIME", "1")]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn java_versions() {
        assert_eq!(java_major("1.8.0_392"), Some(8));
        assert_eq!(java_major("21.0.4"), Some(21));
        assert_eq!(java_major("17"), Some(17));
        assert_eq!(java_major("25-ea"), Some(25));
        assert_eq!(java_major(""), None);
    }

    #[test]
    fn release_file() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("release"), "IMPLEMENTOR=\"Eclipse Adoptium\"\nJAVA_VERSION=\"21.0.4\"\n").unwrap();
        assert_eq!(release_version(dir.path()).as_deref(), Some("21.0.4"));
    }

    #[test]
    fn hybrid_detection() {
        let igpu = Gpu { name: "Intel(R) UHD Graphics 770".into(), vendor: GpuVendor::Intel, vram_mb: Some(128) };
        let nv = Gpu { name: "NVIDIA GeForce RTX 4060 Laptop GPU".into(), vendor: GpuVendor::Nvidia, vram_mb: Some(8192) };
        let apu = Gpu { name: "AMD Radeon(TM) Graphics".into(), vendor: GpuVendor::Amd, vram_mb: Some(512) };
        let rx = Gpu { name: "AMD Radeon RX 7800 XT".into(), vendor: GpuVendor::Amd, vram_mb: Some(16384) };
        let arc = Gpu { name: "Intel(R) Arc(TM) A770 Graphics".into(), vendor: GpuVendor::Intel, vram_mb: Some(16384) };
        assert!(is_hybrid(&[igpu.clone(), nv.clone()]));
        assert!(is_hybrid(&[apu.clone(), rx.clone()]));
        assert!(!is_hybrid(std::slice::from_ref(&nv)));
        assert!(!is_hybrid(&[rx.clone(), nv.clone()]), "two fast cards: nothing to choose");
        assert!(arc.discrete() && !igpu.discrete() && !apu.discrete() && rx.discrete());
        assert_eq!(GpuVendor::from_pci(0x10de), GpuVendor::Nvidia);
    }

    #[test]
    fn finds_without_panicking() {
        // Whatever this machine has; it must not crash on a machine with no Java or no GPU.
        let _ = find_java();
        let _ = gpus();
    }
}
