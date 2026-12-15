//! Lazy item-icon catalog used by the observer JSON responses.
//!
//! Mirrors `itemIconFor` in `WorldObserverServer.js`: exact item id first,
//! then a normalized-name/category lookup, with the `c4-client` table taking
//! precedence by id.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde_json::Value;

#[derive(Clone, Debug)]
pub struct IconEntry {
    file: String,
    source: String,
}

#[derive(Clone, Debug)]
pub struct IconRef {
    pub url: String,
    pub source: String,
    pub match_kind: &'static str,
}

pub struct IconCatalog {
    by_id: HashMap<u32, IconEntry>,
    by_name: HashMap<String, Vec<IconEntry>>,
}

pub struct IconCache {
    dir: PathBuf,
    catalog: OnceLock<Option<IconCatalog>>,
}

impl IconCache {
    pub fn new(static_dir: PathBuf) -> Self {
        Self {
            dir: static_dir.join("item-icons"),
            catalog: OnceLock::new(),
        }
    }

    pub fn get(&self) -> Option<&IconCatalog> {
        self.catalog
            .get_or_init(|| load_catalog(&self.dir))
            .as_ref()
    }

    pub fn icon_for(&self, self_id: u32, name: &str, kind: &str) -> Option<IconRef> {
        self.get()?.icon_for(self_id, name, kind)
    }
}

fn load_json(path: &Path) -> Option<Value> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str::<Value>(&text).ok()
}

fn basename(value: &str) -> Option<String> {
    let name = value.rsplit(['/', '\\']).next().unwrap_or("").trim();
    if name.is_empty() || name == "." || name == ".." {
        return None;
    }
    Some(name.to_string())
}

fn entry_from_object(value: &Value, default_source: &str) -> Option<(u32, IconEntry, Option<String>, Option<String>)> {
    let file = value
        .get("localFile")
        .and_then(Value::as_str)
        .and_then(basename)?;
    let source = value
        .get("localSource")
        .and_then(Value::as_str)
        .unwrap_or(default_source)
        .to_string();
    let self_id = value
        .get("selfId")
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .unwrap_or(0);
    let name = value
        .get("normalizedName")
        .and_then(Value::as_str)
        .or_else(|| value.get("name").and_then(Value::as_str))
        .map(normalize_item_name);
    let category = value
        .get("category")
        .and_then(Value::as_str)
        .map(|s| s.to_string());
    Some((self_id, IconEntry { file, source }, name, category))
}

fn load_catalog(dir: &Path) -> Option<IconCatalog> {
    let index = load_json(&dir.join("index.json"));
    let supplemental = load_json(&dir.join("supplemental.json"));
    let client = load_json(&dir.join("c4-client.json"));
    if index.is_none() && supplemental.is_none() && client.is_none() {
        return None;
    }

    let mut by_id: HashMap<u32, IconEntry> = HashMap::new();
    let mut by_name: HashMap<String, Vec<IconEntry>> = HashMap::new();
    let mut add = |value: &Value, default_source: &str| {
        if let Some((self_id, entry, name, category)) = entry_from_object(value, default_source) {
            if self_id > 0 {
                by_id.insert(self_id, entry.clone());
            }
            if let Some(name) = name {
                let key = format!("{}|{}", category.as_deref().unwrap_or("any"), name);
                by_name.entry(key).or_default().push(entry);
            }
        }
    };

    if let Some(index) = &index {
        if let Some(items) = index.get("items").and_then(Value::as_object) {
            for value in items.values() {
                add(value, "l2hub");
            }
        }
    }
    if let Some(supplemental) = &supplemental {
        if let Some(items) = supplemental.get("items").and_then(Value::as_object) {
            for value in items.values() {
                add(value, "l2hub");
            }
        }
    }

    if let Some(client) = &client {
        if let Some(items) = client.get("items").and_then(Value::as_object) {
            for (key, value) in items {
                let Some(file) = value.as_str().and_then(basename) else {
                    continue;
                };
                let Some(self_id) = key.parse::<u32>().ok() else {
                    continue;
                };
                by_id.insert(
                    self_id,
                    IconEntry {
                        file,
                        source: "c4-client".to_string(),
                    },
                );
            }
        }
    }

    Some(IconCatalog { by_id, by_name })
}

impl IconCatalog {
    pub fn icon_for(&self, self_id: u32, name: &str, kind: &str) -> Option<IconRef> {
        if self_id > 0 {
            if let Some(entry) = self.by_id.get(&self_id) {
                return Some(entry.ref_for("selfId"));
            }
        }
        let normalized = normalize_item_name(name);
        if normalized.is_empty() {
            return None;
        }
        let category = item_icon_category(kind);
        let mut candidates: Vec<&IconEntry> = Vec::new();
        if let Some(category) = category {
            if let Some(bucket) = self.by_name.get(&format!("{category}|{normalized}")) {
                candidates.extend(bucket.iter());
            }
        }
        if let Some(bucket) = self.by_name.get(&format!("any|{normalized}")) {
            candidates.extend(bucket.iter());
        }
        candidates.first().map(|entry| entry.ref_for("name"))
    }
}

impl IconEntry {
    fn ref_for(&self, match_kind: &'static str) -> IconRef {
        IconRef {
            url: format!("/observer/item-icons/{}", encode_uri_component(&self.file)),
            source: self.source.clone(),
            match_kind,
        }
    }
}

pub fn encode_uri_component(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        let keep = byte.is_ascii_alphanumeric()
            || matches!(byte, b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')');
        if keep {
            out.push(byte as char);
        } else {
            out.push('%');
            out.push_str(&format!("{:02X}", byte));
        }
    }
    out
}

pub fn item_icon_category(kind: &str) -> Option<&'static str> {
    let normalized = kind.trim().to_ascii_lowercase();
    if normalized.starts_with("weapon.") {
        Some("weapon")
    } else if normalized == "armor.shield" {
        Some("shield")
    } else if normalized == "armor.jewel" {
        Some("jewelry")
    } else if normalized.starts_with("armor.") {
        Some("armor")
    } else {
        None
    }
}

pub fn normalize_item_name(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut last_space = false;
    for ch in value.trim().chars() {
        let ch = match ch {
            '\u{2019}' | '\u{2018}' => '\'',
            _ => ch,
        };
        if ch.is_whitespace() {
            if !last_space && !out.is_empty() {
                out.push(' ');
                last_space = true;
            }
        } else {
            out.extend(ch.to_lowercase());
            last_space = false;
        }
    }
    out.trim().to_string()
}
