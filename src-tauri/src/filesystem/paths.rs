//! Path validation: safe folder names, containment checks and protected locations.

use std::path::{Component, Path, PathBuf};

const WINDOWS_RESERVED: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// A single folder name we are willing to create. Rules are the union of what
/// Windows, macOS, Linux, Android and iOS accept, so a config works everywhere.
pub fn validate_component(name: &str) -> Result<(), String> {
    if name.trim().is_empty() {
        return Err("name is empty".into());
    }
    if name == "." || name == ".." {
        return Err("name cannot be '.' or '..'".into());
    }
    if name.len() > 255 {
        return Err("name is longer than 255 bytes".into());
    }
    if let Some(c) = name
        .chars()
        .find(|c| matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control())
    {
        return Err(format!("name contains a forbidden character {c:?}"));
    }
    if name.ends_with('.') || name.ends_with(' ') || name.starts_with(' ') {
        return Err("name cannot start with a space or end with a space or dot".into());
    }
    let stem = name.split('.').next().unwrap_or("").to_ascii_uppercase();
    if WINDOWS_RESERVED.contains(&stem.as_str()) {
        return Err(format!("'{name}' is a reserved name on Windows"));
    }
    Ok(())
}

/// Lexically normalizes `.` and `..` without touching the filesystem.
pub fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// True when `child` is `root` or inside it, after lexical normalization.
pub fn is_within(root: &Path, child: &Path) -> bool {
    normalize(child).starts_with(normalize(root))
}

/// Joins validated components under `root` and refuses anything that escapes it.
pub fn safe_join(root: &Path, parts: &[&str]) -> Result<PathBuf, String> {
    let mut p = root.to_path_buf();
    for part in parts {
        validate_component(part)?;
        p.push(part);
    }
    if !is_within(root, &p) {
        return Err("destination escapes the chosen folder".into());
    }
    Ok(p)
}

/// Returns why a folder is protected (OS- or app-managed), if it is. The user
/// may still proceed after an explicit confirmation in the UI.
pub fn protected_reason(path: &Path, home: Option<&Path>) -> Option<String> {
    let p = normalize(path);
    if p.parent().is_none() {
        return Some("This is the root of a drive. Sorting it would touch system files.".into());
    }
    // Per-user temp folders live under system paths on macOS (/var -> /private/var).
    for ok in ["/private/var/folders", "/var/folders", "/private/tmp", "/tmp"] {
        if p.starts_with(ok) && p != Path::new(ok) {
            return None;
        }
    }
    // Android shared storage: the volume root is "everything on the phone", and
    // Android/ holds other apps' data.
    let comps: Vec<String> = p.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
    if comps.get(1).map(String::as_str) == Some("storage") || comps.get(1).map(String::as_str) == Some("sdcard") {
        let root_len = match (comps.get(1).map(String::as_str), comps.get(2).map(String::as_str)) {
            (Some("sdcard"), _) => 2,
            (_, Some("emulated")) => 4,
            _ => 3,
        };
        if comps.len() <= root_len {
            return Some("This is the whole storage of the device. Pick a specific folder such as Download instead.".into());
        }
        if comps.get(root_len).is_some_and(|c| c == "Android") {
            return Some("Android/ holds data that belongs to other apps.".into());
        }
        return None;
    }
    if p.starts_with("/data") {
        return Some("This is Android's private app data.".into());
    }
    let unix_system = [
        "/System", "/Library", "/usr", "/bin", "/sbin", "/etc", "/var", "/private", "/opt",
        "/Applications", "/boot", "/proc", "/sys", "/dev", "/lib", "/lib64", "/snap", "/cores",
    ];
    for s in unix_system {
        if p.starts_with(s) {
            return Some(format!("{s} is managed by the operating system or by installed apps."));
        }
    }
    let lower = p.to_string_lossy().to_lowercase().replace('/', "\\");
    for s in [
        "c:\\windows",
        "c:\\program files",
        "c:\\program files (x86)",
        "c:\\programdata",
        "c:\\$recycle.bin",
        "c:\\system volume information",
    ] {
        if lower.starts_with(s) {
            return Some("This folder is managed by Windows or by installed apps.".into());
        }
    }
    if let Some(home) = home {
        let home = normalize(home);
        if p == home {
            return Some(
                "This is your whole home folder. Pick a specific folder such as Downloads instead."
                    .into(),
            );
        }
        for sub in ["Library", "AppData", ".config", ".local", ".cache", "Applications"] {
            if p.starts_with(home.join(sub)) {
                return Some(format!("~/{sub} holds app settings and data."));
            }
        }
    }
    // App bundles and package directories look like folders but must stay intact.
    if p.components().any(|c| {
        let s = c.as_os_str().to_string_lossy().to_lowercase();
        PACKAGE_DIR_SUFFIXES.iter().any(|suf| s.ends_with(suf))
    }) {
        return Some("This is inside an application or package bundle.".into());
    }
    None
}

/// Directories that are really single documents/apps on macOS and must not be entered.
pub const PACKAGE_DIR_SUFFIXES: &[&str] = &[
    ".app", ".bundle", ".framework", ".photoslibrary", ".musiclibrary", ".plugin", ".kext",
    ".xcodeproj", ".xcworkspace", ".pages", ".numbers", ".logicx", ".fcpbundle", ".imovielibrary",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn components_are_validated() {
        assert!(validate_component("Documents").is_ok());
        assert!(validate_component("3D and CAD").is_ok());
        for bad in ["", " ", ".", "..", "a/b", "a\\b", "a:b", "nul", "Com1.txt", "x.", "\u{0}"] {
            assert!(validate_component(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn traversal_is_rejected() {
        let root = Path::new("/tmp/root");
        assert!(safe_join(root, &["Images", "2026"]).is_ok());
        assert!(safe_join(root, &[".."]).is_err());
        assert!(safe_join(root, &["../etc"]).is_err());
        assert!(!is_within(root, Path::new("/tmp/root/../other")));
        assert!(is_within(root, Path::new("/tmp/root/a/../b")));
    }

    #[test]
    fn protected_locations_are_flagged() {
        let home = Path::new("/Users/me");
        assert!(protected_reason(Path::new("/"), Some(home)).is_some());
        assert!(protected_reason(Path::new("/System/Library"), Some(home)).is_some());
        assert!(protected_reason(Path::new("/Users/me"), Some(home)).is_some());
        assert!(protected_reason(Path::new("/Users/me/Library/Caches"), Some(home)).is_some());
        assert!(protected_reason(Path::new("/Users/me/Foo.app/Contents"), Some(home)).is_some());
        assert!(protected_reason(Path::new("C:\\Windows\\System32"), None).is_some());
        assert!(protected_reason(Path::new("/Users/me/Downloads"), Some(home)).is_none());
        assert!(protected_reason(Path::new("/private/var/folders/k4/abc/T/demo"), Some(home)).is_none());
        assert!(protected_reason(Path::new("/private/var/db"), Some(home)).is_some());
        // Android
        assert!(protected_reason(Path::new("/storage/emulated/0"), None).is_some());
        assert!(protected_reason(Path::new("/storage/emulated/0/Android/data/x"), None).is_some());
        assert!(protected_reason(Path::new("/storage/emulated/0/Download"), None).is_none());
        assert!(protected_reason(Path::new("/storage/1A2B-3C4D"), None).is_some());
        assert!(protected_reason(Path::new("/storage/1A2B-3C4D/DCIM"), None).is_none());
        assert!(protected_reason(Path::new("/sdcard"), None).is_some());
    }
}
