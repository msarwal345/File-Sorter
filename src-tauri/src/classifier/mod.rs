//! Maps files to categories by extension (case-insensitive), with an optional
//! MIME hint for platforms that supply one (e.g. Android's document provider).
//! File contents are never read here.

use std::collections::HashMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::filesystem::paths::validate_component;

const DEFAULT_RULES_JSON: &str = include_str!("../../../shared/default-categories.json");

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CategoryRule {
    pub name: String,
    #[serde(default)]
    pub icon: String,
    pub extensions: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CategoryConfig {
    pub other_category: String,
    pub categories: Vec<CategoryRule>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DefaultFile {
    other_category: String,
    categories: Vec<CategoryRule>,
}

pub fn default_config() -> CategoryConfig {
    let parsed: DefaultFile =
        serde_json::from_str(DEFAULT_RULES_JSON).expect("shared/default-categories.json is valid");
    CategoryConfig {
        other_category: parsed.other_category,
        categories: parsed.categories,
    }
}

/// Normalizes a user-entered extension: trims, strips leading dots, lowercases.
pub fn normalize_extension(raw: &str) -> Option<String> {
    let e = raw.trim().trim_start_matches('.').to_lowercase();
    if e.is_empty() || e.contains(['/', '\\', ' ']) {
        None
    } else {
        Some(e)
    }
}

/// Lowercased last extension, or None for extensionless names and dotfiles like `.bashrc`.
pub fn extension_of(path: &Path) -> Option<String> {
    let name = path.file_name()?.to_str()?;
    let trimmed = name.trim_start_matches('.');
    let (_, ext) = trimmed.rsplit_once('.')?;
    normalize_extension(ext)
}

#[derive(Debug, Clone)]
pub struct Classifier {
    by_ext: HashMap<String, String>,
    other: String,
    /// Extensions that appeared in more than one category; the first one listed won.
    pub duplicates: Vec<(String, String, String)>,
}

impl Classifier {
    pub fn new(config: &CategoryConfig) -> Result<Self, String> {
        validate_component(&config.other_category)
            .map_err(|e| format!("Invalid name for the 'other' category: {e}"))?;
        let mut by_ext: HashMap<String, String> = HashMap::new();
        let mut duplicates = Vec::new();
        let mut seen_names: Vec<String> = Vec::new();
        for rule in &config.categories {
            validate_component(&rule.name)
                .map_err(|e| format!("Invalid category name '{}': {e}", rule.name))?;
            let lower = rule.name.to_lowercase();
            if seen_names.contains(&lower) || lower == config.other_category.to_lowercase() {
                return Err(format!("Category '{}' is listed more than once", rule.name));
            }
            seen_names.push(lower);
            for raw in &rule.extensions {
                let Some(ext) = normalize_extension(raw) else {
                    return Err(format!("Invalid extension '{raw}' in '{}'", rule.name));
                };
                match by_ext.get(&ext) {
                    Some(existing) if existing != &rule.name => {
                        duplicates.push((ext, existing.clone(), rule.name.clone()));
                    }
                    Some(_) => {}
                    None => {
                        by_ext.insert(ext, rule.name.clone());
                    }
                }
            }
        }
        Ok(Self {
            by_ext,
            other: config.other_category.clone(),
            duplicates,
        })
    }

    pub fn other(&self) -> &str {
        &self.other
    }

    pub fn classify(&self, path: &Path, mime: Option<&str>) -> String {
        if let Some(cat) = extension_of(path).and_then(|e| self.by_ext.get(&e)) {
            return cat.clone();
        }
        if let Some(cat) = mime.and_then(|m| self.category_for_mime(m)) {
            return cat;
        }
        self.other.clone()
    }

    /// Only used when the extension is unknown and the platform gave us a MIME type.
    fn category_for_mime(&self, mime: &str) -> Option<String> {
        let mime = mime.to_lowercase();
        let probe = match mime.split('/').next()? {
            "image" => "png",
            "video" => "mp4",
            "audio" => "mp3",
            "font" => "ttf",
            _ if mime == "application/pdf" => "pdf",
            _ if mime == "application/zip" => "zip",
            _ => return None,
        };
        self.by_ext.get(probe).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn c() -> Classifier {
        Classifier::new(&default_config()).unwrap()
    }

    #[test]
    fn default_mapping_has_no_duplicates() {
        assert!(c().duplicates.is_empty(), "{:?}", c().duplicates);
    }

    #[test]
    fn classifies_common_types_case_insensitively() {
        let c = c();
        let cases = [
            ("report.PDF", "Documents"),
            ("photo.JpEg", "Images"),
            ("clip.mkv", "Videos"),
            ("song.flac", "Audio"),
            ("data.csv", "Spreadsheets"),
            ("deck.key", "Presentations"),
            ("backup.tar.gz", "Archives"),
            ("main.rs", "Code"),
            ("setup.exe", "Executables"),
            ("installer.dmg", "Disk Images"),
            ("font.woff2", "Fonts"),
            ("part.STL", "3D and CAD"),
            ("novel.azw3", "Ebooks"),
            ("novel.epub", "Documents"),
            ("mystery.xyz", "Other"),
            ("README", "Other"),
            (".bashrc", "Other"),
        ];
        for (name, want) in cases {
            assert_eq!(c.classify(&PathBuf::from(name), None), want, "{name}");
        }
    }

    #[test]
    fn mime_hint_only_used_for_unknown_extensions() {
        let c = c();
        assert_eq!(c.classify(Path::new("IMG_0001"), Some("image/jpeg")), "Images");
        assert_eq!(c.classify(Path::new("a.pdf"), Some("image/png")), "Documents");
        assert_eq!(c.classify(Path::new("x"), Some("application/x-foo")), "Other");
    }

    #[test]
    fn first_category_wins_and_duplicates_are_reported() {
        let mut cfg = default_config();
        cfg.categories.push(CategoryRule {
            name: "Mine".into(),
            icon: String::new(),
            extensions: vec![".PDF".into(), "foo".into()],
        });
        let c = Classifier::new(&cfg).unwrap();
        assert_eq!(c.classify(Path::new("a.pdf"), None), "Documents");
        assert_eq!(c.classify(Path::new("a.foo"), None), "Mine");
        assert_eq!(c.duplicates.len(), 1);
    }

    #[test]
    fn rejects_unsafe_category_names() {
        for bad in ["..", "a/b", "", "CON", "x\\y", "trailing."] {
            let mut cfg = default_config();
            cfg.categories[0].name = bad.into();
            assert!(Classifier::new(&cfg).is_err(), "{bad:?} should be rejected");
        }
    }
}
