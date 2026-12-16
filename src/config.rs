//! 非敏感本地配置（主题、图库目录、缓存上限、下载并发）。

use crate::download::default_library_dir;
use crate::session::default_config_dir;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

fn default_theme() -> String {
    "system".into()
}
fn default_library() -> String {
    default_library_dir().display().to_string()
}
fn default_cache_mb() -> u64 {
    2048
}
fn default_concurrency() -> usize {
    2
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Config {
    #[serde(default = "default_theme")]
    pub theme: String, // system | light | dark
    #[serde(default = "default_library")]
    pub library_dir: String,
    #[serde(default = "default_cache_mb")]
    pub cache_limit_mb: u64,
    #[serde(default = "default_concurrency")]
    pub download_concurrency: usize,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            theme: default_theme(),
            library_dir: default_library(),
            cache_limit_mb: default_cache_mb(),
            download_concurrency: default_concurrency(),
        }
    }
}

pub fn config_path() -> PathBuf {
    default_config_dir().join("config.json")
}

impl Config {
    pub fn load() -> Self {
        let path = config_path();
        match std::fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_default(),
            Err(_) => Self::default(),
        }
    }
    pub fn save(&self) -> Result<()> {
        let path = config_path();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)
                .with_context(|| format!("创建配置目录失败: {}", dir.display()))?;
        }
        std::fs::write(&path, serde_json::to_vec_pretty(self)?)
            .with_context(|| format!("保存配置失败: {}", path.display()))
    }
}

/// 把 theme 设置解析成 dark bool；system 时尝试读 GNOME color-scheme，读不到默认深色。
pub fn resolve_dark(theme: &str) -> bool {
    match theme {
        "light" => false,
        "dark" => true,
        _ => detect_system_dark(),
    }
}

fn detect_system_dark() -> bool {
    if let Ok(theme) = std::env::var("GTK_THEME") {
        if theme.to_ascii_lowercase().contains("dark") {
            return true;
        }
    }
    if let Ok(out) = std::process::Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "color-scheme"])
        .output()
    {
        let s = String::from_utf8_lossy(&out.stdout);
        if s.contains("prefer-light") {
            return false;
        }
        if s.contains("prefer-dark") {
            return true;
        }
    }
    true
}

/// 缓存目录：`~/.cache/hwgallery`（尊重 XDG_CACHE_HOME）。
pub fn cache_dir() -> PathBuf {
    if let Ok(x) = std::env::var("XDG_CACHE_HOME") {
        if !x.is_empty() {
            return PathBuf::from(x).join("hwgallery");
        }
    }
    PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".into()))
        .join(".cache")
        .join("hwgallery")
}
