use crate::{db, notifier};
use rusqlite::Connection;
use std::collections::{HashMap, HashSet};

/// Built-in categories are fixed (names/colors) and cannot be edited or deleted.
pub const BUILTIN_CATEGORIES: &[(&str, &str)] = &[
    ("浏览器", "#007AFF"),
    ("工作", "#5856D6"),
    ("工具", "#32ADE6"),
    ("系统", "#8E8E93"),
    ("社交", "#34C759"),
    ("娱乐", "#FF9F0A"),
    ("游戏", "#FF3B30"),
    ("其他", "#9A9AA0"),
];

/// Default background whitelist kept from v1.0.0; user `allow_bg` rules add to it.
pub const DEFAULT_BG_WHITELIST: &[&str] = &[
    "wechat.exe",
    "weixin.exe",
    "qq.exe",
    "tim.exe",
    "feishu.exe",
    "lark.exe",
    "dingtalk.exe",
    "telegram.exe",
    "discord.exe",
    "slack.exe",
    "cloudmusic.exe",
    "qqmusic.exe",
    "spotify.exe",
    "thunder.exe",
    "qbittorrent.exe",
    "idman.exe",
    "utorrent.exe",
    "steam.exe",
];

#[derive(Clone, Debug)]
pub struct Rule {
    pub id: i64,
    pub kind: String,
    pub pattern: String,
    pub value: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Rules {
    ignore: HashSet<String>,
    allow_bg: HashSet<String>,
    rename: HashMap<String, String>,
    category: HashMap<String, String>,
    merge: HashMap<String, String>,
    custom_categories: Vec<(i64, String, String)>,
}

/// Normalize an exe pattern: trim, lowercase, add `.exe` when missing.
pub fn normalize_exe(input: &str) -> String {
    let mut p = input.trim().to_lowercase();
    if p.is_empty() {
        return p;
    }
    if !p.ends_with(".exe") {
        p.push_str(".exe");
    }
    p
}

impl Rules {
    pub fn load(conn: &Connection) -> Self {
        let mut r = Rules::default();
        if let Ok(mut stmt) = conn.prepare("SELECT kind, pattern, value FROM app_rules") {
            if let Ok(rows) = stmt.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                ))
            }) {
                for (kind, pattern, value) in rows.flatten() {
                    let pattern = pattern.to_lowercase();
                    match kind.as_str() {
                        "ignore" => {
                            r.ignore.insert(pattern);
                        }
                        "allow_bg" => {
                            r.allow_bg.insert(pattern);
                        }
                        "rename" => {
                            if let Some(v) = value {
                                r.rename.insert(pattern, v);
                            }
                        }
                        "category" => {
                            if let Some(v) = value {
                                r.category.insert(pattern, v);
                            }
                        }
                        "merge" => {
                            if let Some(v) = value {
                                r.merge.insert(pattern, v.to_lowercase());
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        if let Ok(mut stmt) = conn.prepare("SELECT id, name, color FROM categories ORDER BY name") {
            if let Ok(rows) = stmt.query_map([], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                ))
            }) {
                r.custom_categories = rows.flatten().collect();
            }
        }
        r
    }

    pub fn custom_categories(&self) -> &[(i64, String, String)] {
        &self.custom_categories
    }

    pub fn is_ignored(&self, app: &str) -> bool {
        self.ignore.contains(&app.to_lowercase())
    }

    /// Map a raw process/notification key to its canonical app, or `None` when ignored.
    /// Merge is single-level and validated on write (no chains / cycles).
    pub fn map_app(&self, app: &str) -> Option<String> {
        let a = app.to_lowercase();
        if self.ignore.contains(&a) {
            return None;
        }
        if let Some(target) = self.merge.get(&a) {
            if self.ignore.contains(target) {
                return None;
            }
            return Some(target.clone());
        }
        Some(a)
    }

    pub fn display_name(&self, app: &str) -> String {
        let a = app.to_lowercase();
        if let Some(name) = self.rename.get(&a) {
            return name.clone();
        }
        db::display_name(&a)
    }

    pub fn notif_name(&self, app: &str) -> String {
        let a = app.to_lowercase();
        if let Some(name) = self.rename.get(&a) {
            return name.clone();
        }
        notifier::notif_name(&a)
    }

    pub fn category(&self, app: &str) -> String {
        let a = app.to_lowercase();
        if let Some(cat) = self.category.get(&a) {
            return cat.clone();
        }
        db::category(&a).to_string()
    }

    pub fn category_color(&self, name: &str) -> String {
        for (n, c) in BUILTIN_CATEGORIES {
            if *n == name {
                return (*c).to_string();
            }
        }
        for (_, n, c) in &self.custom_categories {
            if n == name {
                return c.clone();
            }
        }
        "#9A9AA0".to_string()
    }

    pub fn is_entertainment(&self, app: &str) -> bool {
        matches!(self.category(app).as_str(), "娱乐" | "游戏")
    }

    pub fn category_exists(&self, name: &str) -> bool {
        BUILTIN_CATEGORIES.iter().any(|(n, _)| *n == name)
            || self.custom_categories.iter().any(|(_, n, _)| n == name)
    }

    pub fn is_bg_allowed(&self, app: &str) -> bool {
        let a = app.to_lowercase();
        self.allow_bg.contains(&a)
            || DEFAULT_BG_WHITELIST
                .iter()
                .any(|x| x.eq_ignore_ascii_case(&a))
    }

    pub fn all_categories(&self) -> Vec<serde_json::Value> {
        let mut out = Vec::new();
        for (name, color) in BUILTIN_CATEGORIES {
            out.push(serde_json::json!({
                "id": serde_json::Value::Null,
                "name": name,
                "color": color,
                "builtin": true,
            }));
        }
        for (id, name, color) in &self.custom_categories {
            out.push(serde_json::json!({
                "id": id,
                "name": name,
                "color": color,
                "builtin": false,
            }));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_exe_adds_extension_and_lowercases() {
        assert_eq!(normalize_exe("  Chrome "), "chrome.exe");
        assert_eq!(normalize_exe("msedge.EXE"), "msedge.exe");
    }

    #[test]
    fn map_app_applies_ignore_and_merge() {
        let mut r = Rules::default();
        r.ignore.insert("secret.exe".to_string());
        r.merge.insert("a.exe".to_string(), "b.exe".to_string());
        assert_eq!(r.map_app("secret.exe"), None);
        assert_eq!(r.map_app("A.exe"), Some("b.exe".to_string()));
        assert_eq!(r.map_app("c.exe"), Some("c.exe".to_string()));
    }
}
