//! 本地会话存储：只存云空间网页会话 cookie（权限 0600），不存账号密码。

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Session {
    /// cloud.huawei.com / .cloud.huawei.com 的 cookie，name -> value。
    #[serde(default)]
    pub cookies: BTreeMap<String, String>,
    /// 当前 CSRFToken（响应头轮换后的最新值）。
    #[serde(default)]
    pub csrf_token: String,
    #[serde(default)]
    pub user_id: String,
    #[serde(default)]
    pub device_id: Option<String>,
    #[serde(default)]
    pub updated_at: u64,
}

pub fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn default_config_dir() -> PathBuf {
    if let Ok(d) = std::env::var("HWGALLERY_CONFIG_DIR") {
        if !d.is_empty() {
            return PathBuf::from(d);
        }
    }
    if let Ok(x) = std::env::var("XDG_CONFIG_HOME") {
        if !x.is_empty() {
            return PathBuf::from(x).join("hwgallery");
        }
    }
    PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| ".".into())).join(".config/hwgallery")
}

pub fn default_session_path() -> PathBuf {
    default_config_dir().join("session.json")
}

fn ensure_private_dir(dir: &Path) -> Result<()> {
    if !dir.exists() {
        fs::create_dir_all(dir).with_context(|| format!("创建目录失败: {}", dir.display()))?;
    }
    // 只收紧我们自己的配置目录权限；父目录如果是 ~/.config 不动它。
    let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
    Ok(())
}

impl Session {
    pub fn csrf(&self) -> &str {
        if !self.csrf_token.is_empty() {
            return &self.csrf_token;
        }
        self.cookies
            .get("CSRFToken")
            .or_else(|| self.cookies.get("shareToken"))
            .map(String::as_str)
            .unwrap_or("")
    }

    pub fn cookie_header(&self) -> String {
        self.cookies
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("; ")
    }

    /// 会话是否具备图库所需的登录态（已登录 + 设备已受信任 + 有 userId/CSRF）。
    pub fn is_trusted_login(&self) -> bool {
        let logged = self
            .cookies
            .get("isLogin")
            .map(|s| s == "1")
            .unwrap_or(false);
        let level = self
            .cookies
            .get("loginSecLevel")
            .map(|s| s == "2")
            .unwrap_or(false);
        let uid = if !self.user_id.is_empty() {
            true
        } else {
            self.cookies
                .get("userId")
                .map(|s| !s.is_empty())
                .unwrap_or(false)
        };
        logged && level && uid && !self.csrf().is_empty()
    }

    pub fn validate(&self) -> Result<()> {
        if !self.is_trusted_login() {
            let level = self
                .cookies
                .get("loginSecLevel")
                .cloned()
                .unwrap_or_default();
            if level == "0" || level.is_empty() {
                bail!(
                    "当前会话未登录或设备未受信任（loginSecLevel={}）。请运行 `hwgallery login` 重新登录。",
                    if level.is_empty() { "无" } else { &level }
                );
            }
            bail!("当前会话缺少登录 cookie（isLogin/userId/CSRFToken）。请运行 `hwgallery login` 重新登录。");
        }
        Ok(())
    }

    pub fn load(path: &Path) -> Result<Self> {
        let text = match fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                bail!(
                    "尚未登录：找不到会话文件 {}。请先运行 `hwgallery login`。",
                    path.display()
                )
            }
            Err(e) => {
                return Err(e).with_context(|| format!("读取会话文件失败: {}", path.display()))
            }
        };
        serde_json::from_str(&text).with_context(|| format!("解析会话文件失败: {}", path.display()))
    }

    /// 原子写入，权限 0600；目录不存在时创建并设为 0700。
    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(dir) = path.parent() {
            ensure_private_dir(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        let data = serde_json::to_vec_pretty(self)?;
        {
            let mut f = OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .mode(0o600)
                .open(&tmp)
                .with_context(|| format!("写入临时会话文件失败: {}", tmp.display()))?;
            f.write_all(&data)?;
            f.flush()?;
        }
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
        fs::rename(&tmp, path).with_context(|| format!("保存会话文件失败: {}", path.display()))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trusted_login_requires_login_cookie_and_trust_level() {
        let mut s = Session::default();
        assert!(!s.is_trusted_login());
        s.cookies.insert("isLogin".into(), "1".into());
        s.cookies.insert("loginSecLevel".into(), "2".into());
        s.cookies.insert("userId".into(), "u1".into());
        s.csrf_token = "tok".into();
        assert!(s.is_trusted_login());
        s.cookies.insert("loginSecLevel".into(), "0".into());
        assert!(!s.is_trusted_login());
        assert!(s.validate().is_err());
    }

    #[test]
    fn save_sets_private_permissions_and_roundtrips() {
        let dir = std::env::temp_dir().join(format!("hwgallery-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("session.json");
        let mut s = Session::default();
        s.cookies.insert("isLogin".into(), "1".into());
        s.csrf_token = "t".into();
        s.save(&path).unwrap();
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let loaded = Session::load(&path).unwrap();
        assert_eq!(loaded.cookies.get("isLogin").unwrap(), "1");
        assert_eq!(loaded.csrf_token, "t");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn cookie_header_joins_pairs() {
        let mut s = Session::default();
        s.cookies.insert("a".into(), "1".into());
        s.cookies.insert("b".into(), "2".into());
        assert_eq!(s.cookie_header(), "a=1; b=2");
    }
}
