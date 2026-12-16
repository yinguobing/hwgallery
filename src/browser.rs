//! 弹出浏览器登录：临时 Chromium/Chrome profile + CDP。
//!
//! 流程：起一个带远程调试端口的临时浏览器窗口 → 打开 cloud.huawei.com/home →
//! 用户在窗口里完成登录（含新设备二次验证，直到 loginSecLevel=2）→
//! 通过 CDP `Network.getAllCookies` 抓取 cookies → 关浏览器、删临时 profile。
//! 不碰用户的主浏览器 profile，也不读密码。

use crate::session::{now_unix, Session};
use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

const LOGIN_URL: &str = "https://cloud.huawei.com/home";
const AUTH_TIMEOUT: Duration = Duration::from_secs(600);

pub fn login_via_browser() -> Result<Session> {
    let bin = browser_binary().ok_or_else(|| {
        anyhow!(
            "没找到 Chromium/Chrome/Edge。装一个，或设置 HWGALLERY_AUTH_BROWSER 指定浏览器路径。"
        )
    })?;
    let profile = std::env::temp_dir().join(format!(
        "hwgallery-auth-{}-{}",
        std::process::id(),
        now_unix()
    ));
    fs::create_dir_all(&profile).context("创建临时浏览器 profile 失败")?;

    let mut cmd = Command::new(&bin);
    cmd.arg(format!("--user-data-dir={}", profile.display()))
        .arg("--remote-debugging-port=0")
        .arg("--remote-debugging-address=127.0.0.1")
        .arg("--no-first-run")
        .arg("--no-default-browser-check")
        .arg("--disable-sync")
        .arg("--disable-background-networking")
        .arg("--disable-extensions")
        // 默认新窗口在部分桌面环境几乎铺满屏幕，登录窗口固定成较小尺寸
        .arg("--window-size=900,700")
        .arg("--new-window")
        .arg("about:blank")
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if std::env::var("HWGALLERY_NO_SANDBOX").is_ok() {
        cmd.arg("--no-sandbox");
    }

    let mut child = cmd.spawn().context("启动登录浏览器失败")?;
    let result = (|| -> Result<Session> {
        let port = wait_for_debug_port(&profile, Duration::from_secs(20))?;
        let ws_url = page_ws_url(port, Duration::from_secs(10))?;
        eprintln!("已打开登录浏览器窗口，请在窗口里登录华为账号（如出现新设备验证请完成设备验证）。登录成功后会自动关闭窗口。");
        let cookies = drive_login(&ws_url)?;
        session_from_cdp_cookies(&cookies)?
            .ok_or_else(|| anyhow!("登录未完成：cookie 里缺少登录态或设备未受信任"))
    })();
    let _ = child.kill();
    let _ = child.wait();
    let _ = fs::remove_dir_all(&profile);
    result
}

fn browser_binary() -> Option<PathBuf> {
    if let Ok(explicit) = std::env::var("HWGALLERY_AUTH_BROWSER") {
        if !explicit.is_empty() {
            let p = PathBuf::from(explicit);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    let path = std::env::var_os("PATH")?;
    for name in [
        "chromium",
        "chromium-browser",
        "google-chrome",
        "google-chrome-stable",
        "microsoft-edge",
        "brave-browser",
    ] {
        for dir in std::env::split_paths(&path) {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn wait_for_debug_port(profile: &Path, timeout: Duration) -> Result<u16> {
    let file = profile.join("DevToolsActivePort");
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if let Ok(body) = fs::read_to_string(&file) {
            if let Some(line) = body.lines().next() {
                if let Ok(port) = line.trim().parse::<u16>() {
                    return Ok(port);
                }
            }
        }
        thread::sleep(Duration::from_millis(50));
    }
    bail!("登录浏览器没有在 {} 秒内就绪", timeout.as_secs());
}

fn page_ws_url(port: u16, timeout: Duration) -> Result<String> {
    let url = format!("http://127.0.0.1:{port}/json/list");
    let http = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(2))
        .build()?;
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if let Ok(resp) = http.get(&url).send() {
            if let Ok(targets) = resp.json::<Value>() {
                if let Some(list) = targets.as_array() {
                    for t in list {
                        if t.get("type").and_then(Value::as_str) == Some("page") {
                            if let Some(ws) = t.get("webSocketDebuggerUrl").and_then(Value::as_str)
                            {
                                if !ws.is_empty() {
                                    return Ok(ws.to_string());
                                }
                            }
                        }
                    }
                }
            }
        }
        thread::sleep(Duration::from_millis(100));
    }
    bail!("拿不到浏览器调试地址")
}

fn send_cdp(
    socket: &mut tungstenite::WebSocket<TcpStream>,
    next_id: &mut u64,
    method: &str,
    params: Value,
) -> Result<u64> {
    let id = *next_id;
    *next_id += 1;
    let msg = json!({"id": id, "method": method, "params": params});
    socket
        .send(tungstenite::Message::text(msg.to_string()))
        .context("发送 CDP 指令失败")?;
    Ok(id)
}

fn connect_ws(ws_url: &str) -> Result<tungstenite::WebSocket<TcpStream>> {
    let parsed = url::Url::parse(ws_url).context("解析 CDP ws 地址失败")?;
    let host = parsed.host_str().unwrap_or("127.0.0.1");
    let port = parsed.port().unwrap_or(80);
    let stream = TcpStream::connect((host, port)).context("连接浏览器调试端口失败")?;
    stream.set_read_timeout(Some(Duration::from_millis(1500)))?;
    stream.set_write_timeout(Some(Duration::from_secs(10)))?;
    let (socket, _) =
        tungstenite::client(ws_url, stream).map_err(|e| anyhow!("连接浏览器调试端口失败：{e}"))?;
    Ok(socket)
}

fn drive_login(ws_url: &str) -> Result<Vec<Value>> {
    use tungstenite::Message;

    let mut socket = connect_ws(ws_url)?;
    let mut next_id = 1u64;
    send_cdp(&mut socket, &mut next_id, "Network.enable", json!({}))?;
    send_cdp(&mut socket, &mut next_id, "Page.enable", json!({}))?;
    send_cdp(
        &mut socket,
        &mut next_id,
        "Page.navigate",
        json!({"url": LOGIN_URL}),
    )?;

    let deadline = Instant::now() + AUTH_TIMEOUT;
    let mut pending_cookies_id: Option<u64> = None;
    loop {
        if Instant::now() > deadline {
            bail!("等了 10 分钟还没完成登录。请重新运行 `hwgallery login`，或设置 HWGALLERY_AUTH_BROWSER 指定浏览器。");
        }
        let msg = match socket.read() {
            Ok(m) => m,
            Err(tungstenite::Error::Io(ref e))
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                if pending_cookies_id.is_none() {
                    pending_cookies_id = Some(send_cdp(
                        &mut socket,
                        &mut next_id,
                        "Network.getAllCookies",
                        json!({}),
                    )?);
                }
                continue;
            }
            Err(e) => return Err(anyhow!("登录窗口关闭或调试连接中断：{e}")),
        };
        match msg {
            Message::Text(text) => {
                let v: Value = match serde_json::from_str(text.as_str()) {
                    Ok(v) => v,
                    Err(_) => continue,
                };
                if let Some(id) = v.get("id").and_then(Value::as_u64) {
                    if Some(id) == pending_cookies_id {
                        pending_cookies_id = None;
                        if let Some(cookies) =
                            v.pointer("/result/cookies").and_then(Value::as_array)
                        {
                            if session_from_cdp_cookies(cookies)?.is_some() {
                                return Ok(cookies.clone());
                            }
                        }
                    }
                } else if v.get("method").is_some() && pending_cookies_id.is_none() {
                    pending_cookies_id = Some(send_cdp(
                        &mut socket,
                        &mut next_id,
                        "Network.getAllCookies",
                        json!({}),
                    )?);
                }
            }
            Message::Close(_) => bail!("登录浏览器窗口已关闭，未完成登录。"),
            _ => {}
        }
    }
}

/// 从 CDP cookies 数组中筛出 cloud.huawei.com / .cloud.huawei.com 的 cookie。
pub fn pick_cloud_cookies(cookies: &[Value]) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for c in cookies {
        let name = c.get("name").and_then(Value::as_str).unwrap_or("");
        let value = c.get("value").and_then(Value::as_str).unwrap_or("");
        let domain = c.get("domain").and_then(Value::as_str).unwrap_or("");
        if name.is_empty() || value.is_empty() {
            continue;
        }
        if domain != "cloud.huawei.com" && domain != ".cloud.huawei.com" {
            continue;
        }
        // 同名时 host-only 优先于 domain cookie。
        if map.contains_key(name) && domain != "cloud.huawei.com" {
            continue;
        }
        map.insert(name.to_string(), value.to_string());
    }
    map
}

/// cookies 满足 isLogin=1、loginSecLevel=2、userId、CSRFToken/shareToken 才算登录完成。
pub fn session_from_cdp_cookies(cookies: &[Value]) -> Result<Option<Session>> {
    let map = pick_cloud_cookies(cookies);
    let logged = map.get("isLogin").map(|s| s == "1").unwrap_or(false);
    let trusted = map.get("loginSecLevel").map(|s| s == "2").unwrap_or(false);
    let user_id = map.get("userId").cloned().unwrap_or_default();
    let csrf = map
        .get("CSRFToken")
        .or_else(|| map.get("shareToken"))
        .cloned()
        .unwrap_or_default();
    if !(logged && trusted && !user_id.is_empty() && !csrf.is_empty()) {
        return Ok(None);
    }
    let s = Session {
        cookies: map,
        csrf_token: csrf,
        user_id,
        device_id: None,
        updated_at: now_unix(),
    };
    s.validate()?;
    Ok(Some(s))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cookie(name: &str, value: &str, domain: &str) -> Value {
        json!({"name": name, "value": value, "domain": domain, "path": "/"})
    }

    #[test]
    fn builds_session_only_when_logged_in_and_trusted() {
        let mut cs = vec![
            cookie("isLogin", "1", ".cloud.huawei.com"),
            cookie("loginSecLevel", "2", ".cloud.huawei.com"),
            cookie("userId", "u1", ".cloud.huawei.com"),
            cookie("CSRFToken", "tok", ".cloud.huawei.com"),
            cookie("JSESSIONID", "j1", "cloud.huawei.com"),
            cookie("CASTGC", "id1", ".id1.cloud.huawei.com"),
        ];
        let s = session_from_cdp_cookies(&cs).unwrap().unwrap();
        assert_eq!(s.user_id, "u1");
        assert_eq!(s.csrf(), "tok");
        assert!(s.cookies.contains_key("JSESSIONID"));
        assert!(!s.cookies.contains_key("CASTGC"));

        cs[1] = cookie("loginSecLevel", "0", ".cloud.huawei.com");
        assert!(session_from_cdp_cookies(&cs).unwrap().is_none());
    }

    #[test]
    fn host_cookie_wins_duplicate_names() {
        let cs = vec![
            cookie("CSRFToken", "domain", ".cloud.huawei.com"),
            cookie("CSRFToken", "host", "cloud.huawei.com"),
        ];
        let m = pick_cloud_cookies(&cs);
        assert_eq!(m.get("CSRFToken").unwrap(), "host");
    }
}
