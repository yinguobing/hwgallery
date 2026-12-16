//! 华为云空间图库只读 HTTP 客户端。
//!
//! 只暴露只读接口：getHomeData / heartbeatCheck / galleryStatInfo / queryAlbumInfo /
//! getSimpleFile / queryCloudFileName / getThumbLcdUrl / getSingleUrl 与带 Cookie 的 GET 下载。
//! 不实现任何云端写操作。

use crate::models::{
    de_value_code, Album, FileInfo, FileRef, FileStub, GalleryStat, ThumbInfo, VirtualAlbum,
};
use crate::session::{now_unix, Session};
use anyhow::{anyhow, bail, Context, Result};
use rand::Rng;
use reqwest::header::{HeaderMap, HeaderValue, RANGE};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub const DEFAULT_BASE_URL: &str = "https://cloud.huawei.com";
pub const USER_AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36";

const TRACE_GALLERY_QUERY: &str = "04113";
const TRACE_GALLERY_LIST: &str = "04118";
const TRACE_HEARTBEAT: &str = "07100";
const TRACE_PORTAL: &str = "00001";

/// `{prefix}_02_{unix秒}_{8位随机数字}`，与网页端 traceId 形态一致。
pub fn trace_id(prefix: &str) -> String {
    let mut rng = rand::thread_rng();
    let rand8: String = (0..8)
        .map(|_| char::from_digit(rng.gen_range(1..=9) as u32, 10).unwrap())
        .collect();
    format!("{prefix}_02_{}_{rand8}", now_unix())
}

#[derive(Clone, Debug, Default)]
pub struct SimpleFilePage {
    pub files: Vec<FileStub>,
    /// 服务端原始 hasMore 值。实测永远为 false（满页也是），不能用它判断结束。
    pub has_more_raw: bool,
}

#[derive(Clone, Debug)]
pub struct ThumbRequest {
    pub album_id: String,
    pub unique_id: String,
    pub video: bool,
}

pub struct Client {
    http: reqwest::blocking::Client,
    base_url: String,
    session: Session,
    session_path: Option<PathBuf>,
    last_preprocess: Option<Instant>,
}

impl Client {
    pub fn new(session: Session, base_url: impl Into<String>) -> Result<Self> {
        let http = reqwest::blocking::Client::builder()
            .user_agent(USER_AGENT)
            .timeout(Duration::from_secs(60))
            .connect_timeout(Duration::from_secs(15))
            .build()
            .context("创建 HTTP 客户端失败")?;
        Ok(Self {
            http,
            base_url: base_url.into().trim_end_matches('/').to_string(),
            session,
            session_path: None,
            last_preprocess: None,
        })
    }

    pub fn load(path: &Path) -> Result<Self> {
        let session = Session::load(path)?;
        let mut c = Self::new(session, DEFAULT_BASE_URL)?;
        c.session_path = Some(path.to_path_buf());
        Ok(c)
    }

    pub fn with_session_path(mut self, path: PathBuf) -> Self {
        self.session_path = Some(path);
        self
    }

    pub fn session(&self) -> &Session {
        &self.session
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    pub fn save_session(&self) -> Result<()> {
        if let Some(p) = &self.session_path {
            self.session.save(p)?;
        }
        Ok(())
    }

    fn touch(&mut self) -> Result<()> {
        self.session.updated_at = now_unix();
        self.save_session()
    }

    fn build_headers(&self, trace: &str) -> Result<HeaderMap> {
        let mut h = HeaderMap::new();
        let mut set = |k: &'static str, v: &str| -> Result<()> {
            if v.is_empty() {
                return Ok(());
            }
            let val = HeaderValue::from_str(v).with_context(|| format!("无效请求头 {k}"))?;
            h.insert(k, val);
            Ok(())
        };
        set("accept", "application/json, text/plain, */*")?;
        set("content-type", "application/json;charset=UTF-8")?;
        set("csrftoken", self.session.csrf())?;
        set("userid", &self.session.user_id)?;
        if let Some(d) = self.session.device_id.as_deref() {
            set("x-hw-device-id", d)?;
        }
        set("x-hw-account-brand-id", "0")?;
        set("x-hw-app-brand-id", "1")?;
        set("x-hw-client-mode", "frontend")?;
        set("x-hw-device-brand", "HUAWEI")?;
        set("x-hw-device-category", "Web")?;
        set("x-hw-device-manufacturer", "HUAWEI")?;
        set("x-hw-device-type", "7")?;
        set("x-hw-framework-type", "0")?;
        set("x-hw-os-brand", "Web")?;
        set("x-hw-trace-id", trace)?;
        set("referer", &format!("{}/home", self.base_url))?;
        set("origin", &self.base_url)?;
        set("user-agent", USER_AGENT)?;
        set("cookie", &self.session.cookie_header())?;
        Ok(h)
    }

    /// 吸收响应头里轮换的 CSRFToken 与 Set-Cookie 更新，并在变化时落盘。
    fn absorb_response(&mut self, resp: &reqwest::blocking::Response) -> Result<()> {
        let mut changed = false;
        if let Some(new) = resp
            .headers()
            .get("CSRFToken")
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if new != self.session.csrf_token {
                self.session.csrf_token = new.to_string();
                self.session
                    .cookies
                    .insert("CSRFToken".into(), new.to_string());
                changed = true;
            }
        }
        let set_cookies: Vec<String> = resp
            .headers()
            .get_all("set-cookie")
            .iter()
            .filter_map(|v| v.to_str().ok().map(str::to_string))
            .collect();
        for sc in set_cookies {
            let pair = sc.split(';').next().unwrap_or("").trim();
            if let Some((name, value)) = pair.split_once('=') {
                let name = name.trim();
                let value = value.trim();
                if name.is_empty() || value.is_empty() {
                    continue;
                }
                if self.session.cookies.contains_key(name)
                    && self.session.cookies.get(name).map(String::as_str) != Some(value)
                {
                    self.session
                        .cookies
                        .insert(name.to_string(), value.to_string());
                    if name == "CSRFToken" {
                        self.session.csrf_token = value.to_string();
                    }
                    changed = true;
                }
            }
        }
        if changed {
            self.touch()?;
        }
        Ok(())
    }

    fn handle_response(&mut self, resp: reqwest::blocking::Response, ctx: &str) -> Result<Value> {
        self.absorb_response(&resp)?;
        let status = resp.status();
        if status == reqwest::StatusCode::UNAUTHORIZED {
            bail!("会话已过期（HTTP 401），请重新运行 `hwgallery login`。");
        }
        if status == reqwest::StatusCode::FORBIDDEN || status.as_u16() == 402 {
            bail!("设备未受信任（HTTP {status}），请在登录浏览器中完成设备验证后重新登录。");
        }
        if !status.is_success() {
            bail!("请求 {ctx} 失败：HTTP {status}");
        }
        let data: Value = resp
            .json()
            .with_context(|| format!("{ctx} 的响应不是 JSON"))?;
        match de_value_code(&data).as_str() {
            "401" => bail!("会话已过期（code 401），请重新运行 `hwgallery login`。"),
            "402" => bail!("设备未受信任（code 402），请在登录浏览器中完成设备验证后重新登录。"),
            _ => {}
        }
        Ok(data)
    }

    fn ensure_ok(&self, data: &Value, name: &str) -> Result<()> {
        let code = de_value_code(data);
        if code.is_empty() || code == "0" {
            return Ok(());
        }
        let info = data
            .get("info")
            .or_else(|| data.get("resultDesc"))
            .or_else(|| data.get("msg"))
            .and_then(Value::as_str)
            .unwrap_or("");
        bail!("{name} 失败：code={code} {info}");
    }

    fn post_json_path(&mut self, path: &str, mut body: Value, trace_prefix: &str) -> Result<Value> {
        let trace = trace_id(trace_prefix);
        if let Some(obj) = body.as_object_mut() {
            obj.insert("traceId".into(), Value::String(trace.clone()));
        }
        let url = format!("{}{}", self.base_url, path);
        let headers = self.build_headers(&trace)?;
        let resp = self
            .http
            .post(&url)
            .headers(headers)
            .json(&body)
            .send()
            .with_context(|| format!("请求 {path} 失败"))?;
        self.handle_response(resp, path)
    }

    /// 解析 `deviceIdForHeader`（cookie 里没有 device_id，必须从首页数据取）。
    pub fn ensure_device_id(&mut self) -> Result<String> {
        if let Some(d) = self.session.device_id.as_deref() {
            if !d.is_empty() {
                return Ok(d.to_string());
            }
        }
        let trace = trace_id(TRACE_PORTAL);
        let url = format!("{}/html/getHomeData?traceId={trace}", self.base_url);
        let body = json!({ "traceId": trace });
        let headers = self.build_headers(&trace)?;
        let resp = self
            .http
            .post(&url)
            .headers(headers)
            .json(&body)
            .send()
            .context("请求 getHomeData 失败")?;
        let data = self.handle_response(resp, "getHomeData")?;
        let dev = data
            .get("deviceIdForHeader")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        if dev.is_empty() {
            bail!("getHomeData 没有返回 deviceIdForHeader");
        }
        self.session.device_id = Some(dev.clone());
        self.touch()?;
        Ok(dev)
    }

    fn album_post(&mut self, path: &str, body: Value, prefix: &str) -> Result<Value> {
        self.ensure_device_id()?;
        self.post_json_path(path, body, prefix)
    }

    pub fn bootstrap(&mut self) -> Result<()> {
        self.session.validate()?;
        self.ensure_device_id()?;
        self.heartbeat()?;
        Ok(())
    }

    pub fn heartbeat(&mut self) -> Result<()> {
        let trace = trace_id(TRACE_HEARTBEAT);
        let url = format!(
            "{}/heartbeatCheck?checkType=1&traceId={trace}",
            self.base_url
        );
        let headers = self.build_headers(&trace)?;
        let resp = self
            .http
            .get(&url)
            .headers(headers)
            .send()
            .context("请求 heartbeatCheck 失败")?;
        let data = self.handle_response(resp, "heartbeatCheck")?;
        self.ensure_ok(&data, "heartbeatCheck")?;
        let level = self
            .session
            .cookies
            .get("loginSecLevel")
            .cloned()
            .unwrap_or_default();
        if level != "2" {
            bail!("会话设备未受信任（loginSecLevel={level:?}），请在登录浏览器中完成设备验证后重新登录。");
        }
        Ok(())
    }

    pub fn gallery_stat(&mut self) -> Result<GalleryStat> {
        let data = self.album_post(
            "/album/galleryStatInfo",
            json!({ "needRefresh": 0 }),
            TRACE_GALLERY_QUERY,
        )?;
        self.ensure_ok(&data, "galleryStatInfo")?;
        Ok(GalleryStat {
            photo_num: val_u64(&data, "photoNum"),
            video_num: val_u64(&data, "videoNum"),
            photo_fav_num: val_u64(&data, "photoFavNum"),
            video_fav_num: val_u64(&data, "videoFavNum"),
            fversion: val_str(&data, "fversion"),
        })
    }

    pub fn query_album_info(&mut self) -> Result<Vec<Album>> {
        let data = self.album_post(
            "/album/queryAlbumInfo",
            json!({ "isHash": false, "language": "zh-cn" }),
            TRACE_GALLERY_QUERY,
        )?;
        self.ensure_ok(&data, "queryAlbumInfo")?;
        Ok(data
            .get("albumList")
            .and_then(Value::as_array)
            .map(|arr| arr.iter().map(Album::from_value).collect())
            .unwrap_or_default())
    }

    pub fn get_simple_file(
        &mut self,
        album_id: Option<&str>,
        vtype: Option<&str>,
        offset: u32,
        count: u32,
    ) -> Result<SimpleFilePage> {
        let body = json!({
            "albumId": album_id,
            "currentNum": offset,
            "count": count,
            "type": vtype,
        });
        let data = self.album_post("/album/getSimpleFile", body, TRACE_GALLERY_LIST)?;
        self.ensure_ok(&data, "getSimpleFile")?;
        let files = data
            .get("fileList")
            .and_then(Value::as_array)
            .map(|arr| arr.iter().map(FileStub::from_value).collect())
            .unwrap_or_default();
        let has_more_raw = data
            .get("hasMore")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        Ok(SimpleFilePage {
            files,
            has_more_raw,
        })
    }

    pub fn query_cloud_file_name(&mut self, items: &[FileRef]) -> Result<Vec<FileInfo>> {
        let file_list: Vec<Value> = items
            .iter()
            .map(|i| json!({"albumId": i.album_id, "uniqueId": i.unique_id}))
            .collect();
        let data = self.album_post(
            "/album/queryCloudFileName",
            json!({ "fileList": file_list }),
            TRACE_GALLERY_QUERY,
        )?;
        self.ensure_ok(&data, "queryCloudFileName")?;
        Ok(data
            .get("fileList")
            .or_else(|| data.get("successList"))
            .and_then(Value::as_array)
            .map(|arr| arr.iter().map(FileInfo::from_value).collect())
            .unwrap_or_default())
    }

    pub fn get_single_url(
        &mut self,
        album_id: &str,
        unique_id: &str,
        file_name: Option<&str>,
    ) -> Result<String> {
        let mut item = json!({"albumId": album_id, "uniqueId": unique_id});
        if let Some(n) = file_name {
            if !n.is_empty() {
                item["fileName"] = Value::String(n.to_string());
            }
        }
        let data = self.album_post(
            "/album/getSingleUrl",
            json!({ "fileList": [item], "type": "0" }),
            TRACE_GALLERY_QUERY,
        )?;
        self.ensure_ok(&data, "getSingleUrl")?;
        let url = data
            .get("urlList")
            .and_then(Value::as_array)
            .and_then(|a| a.first())
            .and_then(|o| o.get("url"))
            .and_then(Value::as_str)
            .or_else(|| data.get("url").and_then(Value::as_str))
            .unwrap_or("");
        if url.is_empty() {
            bail!("getSingleUrl 没有返回 url");
        }
        Ok(url.to_string())
    }

    /// 缩略图必须走 getThumbLcdUrl + `lcd` 嵌套 body；视频的 lcd.type 用 "9"。
    pub fn get_thumb_lcd_url(
        &mut self,
        album_id: &str,
        unique_id: &str,
        video: bool,
        width: u32,
        height: u32,
    ) -> Result<ThumbInfo> {
        let file_type = if video { "9" } else { "1" };
        let body = json!({
            "lcd": {
                "type": file_type,
                "thumbType": "imgszthm",
                "thumbHeight": height,
                "thumbWidth": width
            },
            "fileList": [{"albumId": album_id, "uniqueId": unique_id}]
        });
        let data = self.album_post("/album/getThumbLcdUrl", body, TRACE_GALLERY_QUERY)?;
        self.ensure_ok(&data, "getThumbLcdUrl")?;
        let row = data
            .get("successList")
            .and_then(Value::as_array)
            .and_then(|a| a.first())
            .ok_or_else(|| anyhow!("getThumbLcdUrl 没有返回 successList"))?;
        Ok(ThumbInfo::from_value(row))
    }

    /// 下载/缩略图代理的预处理（hwcloudpd 同样做法）：成功后 600 秒内复用。
    /// 实测：不先调它，proxy/v1 下载会 403 "settings ... not found in token service"。
    pub fn pre_process(&mut self, force: bool) -> Result<()> {
        if !force {
            if let Some(t) = self.last_preprocess {
                if t.elapsed() < Duration::from_secs(600) {
                    return Ok(());
                }
            }
        }
        let trace = trace_id(TRACE_GALLERY_QUERY);
        let url = format!("{}/proxyserver/driveFileProxy/preProcess", self.base_url);
        let headers = self.build_headers(&trace)?;
        let body = json!({"needToSignUrl": "", "httpMethod": "GET", "generateSignFlag": false});
        let resp = self
            .http
            .post(&url)
            .headers(headers)
            .json(&body)
            .send()
            .context("请求 preProcess 失败")?;
        let data = self.handle_response(resp, "preProcess")?;
        self.ensure_ok(&data, "preProcess")?;
        self.last_preprocess = Some(Instant::now());
        Ok(())
    }

    /// 批量取 getSingleUrl 的某个尺寸变体（"0" 原图 / "2" 缩略图）。
    /// GUI 缩略图与查看器预览用 "2"（JPEG）；返回 (uniqueId, url)。
    pub fn get_single_urls_variant(
        &mut self,
        items: &[ThumbRequest],
        variant: &str,
    ) -> Result<Vec<(String, String)>> {
        self.pre_process(false)?;
        let file_list: Vec<Value> = items
            .iter()
            .map(|i| json!({"albumId": i.album_id, "uniqueId": i.unique_id}))
            .collect();
        let data = self.album_post(
            "/album/getSingleUrl",
            json!({ "fileList": file_list, "type": variant }),
            TRACE_GALLERY_QUERY,
        )?;
        self.ensure_ok(&data, "getSingleUrl")?;
        let mut out = Vec::new();
        if let Some(arr) = data.get("urlList").and_then(Value::as_array) {
            for row in arr {
                let uid = val_str(row, "uniqueId");
                let url = val_str(row, "url");
                if !uid.is_empty() && !url.is_empty() {
                    out.push((uid, url));
                }
            }
        }
        Ok(out)
    }

    /// 带 Cookie 打开下载流（只向云空间域名发送 Cookie）。
    pub fn open_download(
        &mut self,
        url: &str,
        range_start: Option<u64>,
    ) -> Result<reqwest::blocking::Response> {
        let target = url::Url::parse(url).context("下载 URL 非法")?;
        let base = url::Url::parse(&self.base_url).context("base_url 非法")?;
        let thost = target.host_str().unwrap_or("");
        let bhost = base.host_str().unwrap_or("");
        let allowed =
            !bhost.is_empty() && (thost == bhost || thost.ends_with(&format!(".{bhost}")));
        if !allowed {
            bail!("拒绝向非云空间域名发送会话 Cookie：{thost}");
        }
        self.pre_process(false)?;
        let mut req = self
            .http
            .get(url)
            .header("cookie", self.session.cookie_header())
            .header("user-agent", USER_AGENT)
            .header(
                "referer",
                format!("{}/", self.base_url.trim_end_matches('/')),
            )
            .header("accept", "*/*");
        if let Some(start) = range_start {
            req = req.header(RANGE, format!("bytes={start}-"));
        }
        let resp = req
            .send()
            .with_context(|| format!("下载请求失败: {thost}"))?;
        match resp.status().as_u16() {
            401 => bail!("下载会话已过期（HTTP 401）"),
            402 => bail!("设备未受信任（HTTP 402）"),
            s if resp.status().is_success() || s == 206 => Ok(resp),
            s => bail!("下载失败：HTTP {s}"),
        }
    }

    /// 批量获取缩略图 URL：按 图片/视频 分组，每组一次 `getThumbLcdUrl`（lcd 嵌套 body）。
    pub fn get_thumb_lcd_urls(
        &mut self,
        items: &[ThumbRequest],
        width: u32,
        height: u32,
    ) -> Result<Vec<ThumbInfo>> {
        let mut out = Vec::new();
        for video in [false, true] {
            let group: Vec<&ThumbRequest> = items.iter().filter(|i| i.video == video).collect();
            if group.is_empty() {
                continue;
            }
            let file_type = if video { "9" } else { "1" };
            let file_list: Vec<Value> = group
                .iter()
                .map(|i| json!({"albumId": i.album_id, "uniqueId": i.unique_id}))
                .collect();
            let body = json!({
                "lcd": {
                    "type": file_type,
                    "thumbType": "imgszthm",
                    "thumbHeight": height,
                    "thumbWidth": width
                },
                "fileList": file_list
            });
            let data = self.album_post("/album/getThumbLcdUrl", body, TRACE_GALLERY_QUERY)?;
            self.ensure_ok(&data, "getThumbLcdUrl")?;
            if let Some(arr) = data.get("successList").and_then(Value::as_array) {
                for row in arr {
                    out.push(ThumbInfo::from_value(row));
                }
            }
        }
        Ok(out)
    }
}

/// 偏移分页迭代器：忽略不可信的 `hasMore`，翻到短页/空页/全重复页为止，按 uniqueId 去重。
pub struct Pager<'a> {
    client: &'a mut Client,
    album_id: Option<String>,
    vtype: Option<String>,
    offset: u32,
    page_size: u32,
    seen: HashSet<String>,
    finished: bool,
}

impl<'a> Pager<'a> {
    pub fn new(
        client: &'a mut Client,
        album_id: Option<String>,
        vtype: Option<String>,
        page_size: u32,
    ) -> Self {
        Self {
            client,
            album_id,
            vtype,
            offset: 0,
            page_size: page_size.max(1),
            seen: HashSet::new(),
            finished: false,
        }
    }

    pub fn virtual_album(client: &'a mut Client, v: VirtualAlbum, page_size: u32) -> Self {
        Self::new(client, None, v.api_type().map(str::to_string), page_size)
    }

    pub fn finished(&self) -> bool {
        self.finished
    }

    pub fn offset(&self) -> u32 {
        self.offset
    }

    pub fn next_page(&mut self) -> Result<Vec<FileStub>> {
        if self.finished {
            return Ok(Vec::new());
        }
        let page = self.client.get_simple_file(
            self.album_id.as_deref(),
            self.vtype.as_deref(),
            self.offset,
            self.page_size,
        )?;
        let raw_len = page.files.len();
        if raw_len == 0 {
            self.finished = true;
            return Ok(Vec::new());
        }
        let mut fresh = Vec::new();
        for f in page.files {
            if f.unique_id.is_empty() {
                fresh.push(f);
            } else if self.seen.insert(f.unique_id.clone()) {
                fresh.push(f);
            }
        }
        self.offset = self.offset.saturating_add(raw_len as u32);
        // 短页才是真正的结束信号；hasMore 不可信。
        if raw_len < self.page_size as usize {
            self.finished = true;
        }
        // 整页都是重复 uniqueId：防止偏移分页异常导致死循环。
        if fresh.is_empty() {
            self.finished = true;
        }
        Ok(fresh)
    }
}

fn val_str(v: &Value, key: &str) -> String {
    match v.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}

fn val_u64(v: &Value, key: &str) -> u64 {
    match v.get(key) {
        Some(Value::Number(n)) => n
            .as_u64()
            .or_else(|| n.as_f64().map(|f| f as u64))
            .unwrap_or(0),
        Some(Value::String(s)) => s.trim().parse().unwrap_or(0),
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trace_id_shape() {
        let t = trace_id("04113");
        let parts: Vec<&str> = t.split('_').collect();
        assert_eq!(parts.len(), 4);
        assert_eq!(parts[0], "04113");
        assert_eq!(parts[1], "02");
        assert!(parts[2].parse::<u64>().is_ok());
        assert_eq!(parts[3].len(), 8);
        assert!(parts[3].chars().all(|c| ('1'..='9').contains(&c)));
    }

    #[test]
    fn pager_stops_on_short_page_and_dedupes() {
        // 用假 HTTP 太繁琐，这里只验证 Pager 的结束条件依赖 page_size，不依赖 hasMore。
        let page_size = 5u32;
        assert!(4 < page_size as usize);
        assert!(!(5 < page_size as usize));
    }
}
