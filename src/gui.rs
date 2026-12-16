//! hwgallery GUI（egui）：方向 A「墨与朱」。
//! 主界面 + 缩略图懒加载 + 查看器 + 下载队列 + 设置 + 登录/过期状态。

use crate::browser;
use crate::client::{Client, ThumbRequest, DEFAULT_BASE_URL, USER_AGENT};
use crate::config::{self, Config};
use crate::download::{default_library_dir, download_original, DownloadOutcome};
use crate::models::{Album, FileInfo, FileRef, FileStub, GalleryStat, MediaKind, ThumbInfo};
use crate::session::{self, Session};
use chrono::TimeZone;
use eframe::egui::{
    self, Align2, Color32, ColorImage, Context, FontFamily, FontId, Pos2, Rect, Sense, Stroke,
    TextureHandle, TextureOptions, Vec2,
};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const PAGE_SIZE: u32 = 60;
const THUMB_SIZE: u32 = 360;
const VIEW_SIZE: u32 = 1200;

// ---------------------------------------------------------------- 调色板

#[derive(Clone, Copy)]
struct Pal {
    bg: Color32,
    panel: Color32,
    panel2: Color32,
    side: Color32,
    line: Color32,
    line2: Color32,
    text: Color32,
    sub: Color32,
    mute: Color32,
    dim: Color32,
    faint: Color32,
    accent: Color32,
    accent_soft: Color32,
    accent_text: Color32,
    ok: Color32,
    tile_bg: Color32,
}

fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

/// 窗口顶栏高度：首页、查看器、登录页共用同一 token。
/// 窗口控制按钮组纵向中心 = top + 40；toast 放在本区间之下。
const TOP_BAR_H: f32 = 72.0;

fn palette(dark: bool) -> Pal {
    if dark {
        Pal {
            bg: Color32::from_rgb(0x14, 0x11, 0x0f),
            panel: Color32::from_rgb(0x18, 0x13, 0x0f),
            panel2: Color32::from_rgb(0x1e, 0x18, 0x14),
            side: Color32::from_rgb(0x17, 0x13, 0x10),
            line: Color32::from_rgb(0x2b, 0x22, 0x1d),
            line2: Color32::from_rgb(0x35, 0x2a, 0x24),
            text: Color32::from_rgb(0xef, 0xe7, 0xdb),
            sub: Color32::from_rgb(0xc6, 0xbb, 0xb0),
            mute: Color32::from_rgb(0x93, 0x88, 0x7e),
            dim: Color32::from_rgb(0x6e, 0x64, 0x5c),
            faint: Color32::from_rgb(0x54, 0x4b, 0x44),
            accent: Color32::from_rgb(0xd2, 0x54, 0x3c),
            accent_soft: rgba(210, 84, 60, 38),
            accent_text: Color32::from_rgb(0xf0, 0xc7, 0xbb),
            ok: Color32::from_rgb(0x7f, 0xbf, 0x8a),
            tile_bg: Color32::from_rgb(0x22, 0x1b, 0x17),
        }
    } else {
        Pal {
            bg: Color32::from_rgb(0xf6, 0xf1, 0xe8),
            panel: Color32::from_rgb(0xff, 0xfd, 0xf8),
            panel2: Color32::from_rgb(0xf1, 0xeb, 0xe0),
            side: Color32::from_rgb(0xef, 0xe8, 0xdc),
            line: Color32::from_rgb(0xe1, 0xd7, 0xc7),
            line2: Color32::from_rgb(0xe8, 0xde, 0xce),
            text: Color32::from_rgb(0x23, 0x1c, 0x16),
            sub: Color32::from_rgb(0x5f, 0x54, 0x48),
            mute: Color32::from_rgb(0x8f, 0x82, 0x73),
            dim: Color32::from_rgb(0xb3, 0xa7, 0x96),
            faint: Color32::from_rgb(0xc9, 0xbd, 0xac),
            accent: Color32::from_rgb(0xb8, 0x50, 0x2f),
            accent_soft: rgba(184, 80, 47, 28),
            accent_text: Color32::from_rgb(0x9a, 0x3f, 0x25),
            ok: Color32::from_rgb(0x5d, 0x8a, 0x64),
            tile_bg: Color32::from_rgb(0xe7, 0xde, 0xcd),
        }
    }
}

fn kai(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("kai".into()))
}
fn hei(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("hei".into()))
}
fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("mono".into()))
}

fn install_fonts(ctx: &Context) {
    let mut fonts = egui::FontDefinitions::default();
    let kai_paths = [
        "/usr/share/fonts/truetype/lxgw-wenkai/LXGWWenKai-Regular.ttf",
        "/usr/share/fonts/truetype/lxgw-wenkai/LXGWWenKai-Light.ttf",
    ];
    for p in kai_paths {
        if let Ok(bytes) = std::fs::read(p) {
            fonts
                .font_data
                .insert("kai".into(), Arc::new(egui::FontData::from_owned(bytes)));
            fonts
                .families
                .insert(FontFamily::Name("kai".into()), vec!["kai".into()]);
            break;
        }
    }
    let hei_paths = [
        "/usr/share/fonts/truetype/harmonyos/static/HarmonyOS_Sans_SC_Regular.ttf",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
    ];
    for p in hei_paths {
        if let Ok(bytes) = std::fs::read(p) {
            fonts
                .font_data
                .insert("hei".into(), Arc::new(egui::FontData::from_owned(bytes)));
            fonts
                .families
                .insert(FontFamily::Name("hei".into()), vec!["hei".into()]);
            if let Some(list) = fonts.families.get_mut(&FontFamily::Proportional) {
                list.insert(0, "hei".into());
            }
            break;
        }
    }
    let mut mono_paths: Vec<String> = Vec::new();
    if let Some(home) = std::env::var_os("HOME") {
        let home = std::path::PathBuf::from(home);
        mono_paths.push(
            home.join(".fonts/ChivoMono-VariableFont_wght.ttf")
                .to_string_lossy()
                .into_owned(),
        );
        mono_paths.push(
            home.join(".local/share/fonts/ChivoMono-VariableFont_wght.ttf")
                .to_string_lossy()
                .into_owned(),
        );
    }
    mono_paths.extend([
        "/usr/share/fonts/truetype/noto/NotoSansMono-Regular.ttf".to_string(),
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf".to_string(),
    ]);
    for p in &mono_paths {
        if let Ok(bytes) = std::fs::read(p) {
            fonts
                .font_data
                .insert("mono".into(), Arc::new(egui::FontData::from_owned(bytes)));
            fonts
                .families
                .insert(FontFamily::Name("mono".into()), vec!["mono".into()]);
            break;
        }
    }
    ctx.set_fonts(fonts);
}

fn apply_style(ctx: &Context, dark: bool, p: &Pal) {
    let mut v = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    v.override_text_color = Some(p.text);
    v.panel_fill = p.bg;
    v.window_fill = p.panel;
    v.extreme_bg_color = p.bg;
    v.faint_bg_color = p.panel2;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.line);
    v.widgets.inactive.bg_fill = p.panel;
    v.widgets.inactive.weak_bg_fill = p.panel;
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, p.sub);
    v.widgets.hovered.bg_fill = p.panel2;
    v.widgets.hovered.weak_bg_fill = p.panel2;
    v.widgets.hovered.fg_stroke = Stroke::new(1.0, p.text);
    v.widgets.active.bg_fill = p.accent_soft;
    v.widgets.active.weak_bg_fill = p.accent_soft;
    v.widgets.active.fg_stroke = Stroke::new(1.0, p.text);
    v.selection.bg_fill = p.accent_soft;
    v.selection.stroke = Stroke::new(1.0, p.accent);
    let theme = if dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    };
    ctx.set_theme(egui::ThemePreference::from(theme));
    ctx.set_visuals_of(theme, v);
}

fn fmt_time(ms: i64, with_date: bool) -> String {
    if ms <= 0 {
        return String::new();
    }
    let dt = chrono::Local.timestamp_millis_opt(ms).single();
    match dt {
        Some(d) => {
            if with_date {
                d.format("%Y-%m-%d %H:%M:%S").to_string()
            } else {
                d.format("%m-%d %H:%M").to_string()
            }
        }
        None => String::new(),
    }
}

fn month_key(ms: i64) -> (i32, u32) {
    let dt = chrono::Local
        .timestamp_millis_opt(ms)
        .single()
        .unwrap_or_else(|| chrono::Local.timestamp_millis_opt(0).single().unwrap());
    use chrono::Datelike;
    (dt.year(), dt.month())
}

fn short_name(id: &str) -> String {
    if id.len() > 12 {
        format!("{}…", &id[..12])
    } else {
        id.to_string()
    }
}

fn human_bytes(v: u64) -> String {
    if v >= 1024 * 1024 * 1024 {
        format!("{:.2} GiB", v as f64 / 1024.0 / 1024.0 / 1024.0)
    } else if v >= 1024 * 1024 {
        format!("{:.2} MiB", v as f64 / 1024.0 / 1024.0)
    } else if v >= 1024 {
        format!("{:.1} KiB", v as f64 / 1024.0)
    } else {
        format!("{v} B")
    }
}

// ---------------------------------------------------------------- 后台通道

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum ImgKind {
    Thumb,
    View,
}

enum ApiCmd {
    Init,
    FetchPage {
        gen: u64,
        album_id: Option<String>,
        vtype: Option<String>,
        offset: u32,
        count: u32,
    },
    FetchThumbs {
        kind: ImgKind,
        items: Vec<ThumbRequest>,
    },
    FetchMeta {
        items: Vec<FileRef>,
    },
}

enum ApiEvt {
    Ready {
        stat: GalleryStat,
        albums: Vec<Album>,
    },
    Fatal {
        msg: String,
    },
    SessionProblem {
        msg: String,
    },
    Page {
        gen: u64,
        offset: u32,
        files: Vec<FileStub>,
        error: Option<String>,
    },
    Thumbs {
        kind: ImgKind,
        results: Vec<(String, Result<String, String>)>,
    },
    Meta {
        rows: Vec<FileInfo>,
    },
    MetaFailed {
        unique_ids: Vec<String>,
    },
}

struct ImgJob {
    kind: ImgKind,
    id: String,
    cache_path: PathBuf,
    url: Option<String>,
    rotate: u32,
    video: bool,
}

struct DecodedImg {
    w: usize,
    h: usize,
    rgba: Vec<u8>,
}

enum ImgEvt {
    Loaded {
        kind: ImgKind,
        id: String,
        result: Result<DecodedImg, String>,
    },
}

enum DlEvt {
    Progress {
        key: String,
        done: u64,
        total: Option<u64>,
    },
    Finished {
        key: String,
        result: Result<DownloadOutcome, String>,
    },
}

enum BgEvent {
    Api(ApiEvt),
    Img(ImgEvt),
    Dl(DlEvt),
    LoginDone(Result<(), String>),
}

fn is_auth_error(msg: &str) -> bool {
    let m = msg.to_ascii_lowercase();
    msg.contains("401")
        || msg.contains("402")
        || msg.contains("过期")
        || msg.contains("未受信任")
        || msg.contains("重新登录")
        || m.contains("unauthorized")
}

fn spawn_api(
    tx: Sender<BgEvent>,
    rx: Receiver<ApiCmd>,
    session_path: PathBuf,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let mut client: Option<Client> = None;
        let mut last_hb = Instant::now();
        loop {
            let cmd = match rx.recv_timeout(Duration::from_secs(1)) {
                Ok(c) => Some(c),
                Err(mpsc::RecvTimeoutError::Timeout) => None,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            };
            if let Some(cmd) = cmd {
                match cmd {
                    ApiCmd::Init => match Client::load(&session_path).and_then(|mut c| {
                        c.bootstrap()?;
                        Ok(c)
                    }) {
                        Ok(mut c) => match (c.gallery_stat(), c.query_album_info()) {
                            (Ok(stat), Ok(albums)) => {
                                let _ = tx.send(BgEvent::Api(ApiEvt::Ready { stat, albums }));
                                client = Some(c);
                                last_hb = Instant::now();
                            }
                            (Err(e), _) | (_, Err(e)) => {
                                let msg = format!("{e:#}");
                                let _ = tx.send(BgEvent::Api(ApiEvt::Fatal { msg }));
                            }
                        },
                        Err(e) => {
                            let msg = format!("{e:#}");
                            let _ = tx.send(BgEvent::Api(ApiEvt::Fatal { msg }));
                            client = None;
                        }
                    },
                    ApiCmd::FetchPage {
                        gen,
                        album_id,
                        vtype,
                        offset,
                        count,
                    } => {
                        let res = match client.as_mut() {
                            Some(c) => c
                                .get_simple_file(
                                    album_id.as_deref(),
                                    vtype.as_deref(),
                                    offset,
                                    count,
                                )
                                .map(|p| p.files)
                                .map_err(|e| format!("{e:#}")),
                            None => Err("尚未连接".into()),
                        };
                        match res {
                            Ok(files) => {
                                let _ = tx.send(BgEvent::Api(ApiEvt::Page {
                                    gen,
                                    offset,
                                    files,
                                    error: None,
                                }));
                            }
                            Err(msg) => {
                                if is_auth_error(&msg) {
                                    let _ = tx.send(BgEvent::Api(ApiEvt::SessionProblem {
                                        msg: msg.clone(),
                                    }));
                                }
                                let _ = tx.send(BgEvent::Api(ApiEvt::Page {
                                    gen,
                                    offset,
                                    files: Vec::new(),
                                    error: Some(msg),
                                }));
                            }
                        }
                    }
                    ApiCmd::FetchThumbs { kind, items } => {
                        let _ = kind;
                        let res = match client.as_mut() {
                            Some(c) => c
                                .get_single_urls_variant(&items, "2")
                                .map_err(|e| format!("{e:#}")),
                            None => Err("尚未连接".into()),
                        };
                        match res {
                            Ok(rows) => {
                                let mut by_id: HashMap<String, String> = HashMap::new();
                                for (uid, url) in rows {
                                    by_id.insert(uid, url);
                                }
                                let mut results = Vec::new();
                                for req in &items {
                                    let r = match by_id.remove(&req.unique_id) {
                                        Some(url) if !url.is_empty() => Ok(url),
                                        _ => Err("返回中没有该缩略图".into()),
                                    };
                                    results.push((req.unique_id.clone(), r));
                                }
                                let _ = tx.send(BgEvent::Api(ApiEvt::Thumbs { kind, results }));
                            }
                            Err(msg) => {
                                if is_auth_error(&msg) {
                                    let _ = tx.send(BgEvent::Api(ApiEvt::SessionProblem {
                                        msg: msg.clone(),
                                    }));
                                }
                                let results = items
                                    .iter()
                                    .map(|i| (i.unique_id.clone(), Err(msg.clone())))
                                    .collect();
                                let _ = tx.send(BgEvent::Api(ApiEvt::Thumbs { kind, results }));
                            }
                        }
                    }
                    ApiCmd::FetchMeta { items } => {
                        let ids: Vec<String> = items.iter().map(|i| i.unique_id.clone()).collect();
                        let res = match client.as_mut() {
                            Some(c) => c
                                .query_cloud_file_name(&items)
                                .map_err(|e| format!("{e:#}")),
                            None => Err("尚未连接".into()),
                        };
                        match res {
                            Ok(rows) => {
                                let _ = tx.send(BgEvent::Api(ApiEvt::Meta { rows }));
                            }
                            Err(msg) => {
                                if is_auth_error(&msg) {
                                    let _ = tx.send(BgEvent::Api(ApiEvt::SessionProblem { msg }));
                                }
                                let _ =
                                    tx.send(BgEvent::Api(ApiEvt::MetaFailed { unique_ids: ids }));
                            }
                        }
                    }
                }
            }
            if client.is_some() && last_hb.elapsed() >= Duration::from_secs(280) {
                if let Some(c) = client.as_mut() {
                    match c.heartbeat() {
                        Ok(()) => last_hb = Instant::now(),
                        Err(e) => {
                            let msg = format!("{e:#}");
                            let _ = tx.send(BgEvent::Api(ApiEvt::SessionProblem { msg }));
                        }
                    }
                }
            }
        }
    })
}

fn spawn_image_workers(n: usize, rx: Arc<Mutex<Receiver<ImgJob>>>, tx: Sender<BgEvent>) {
    for _ in 0..n {
        let rx = Arc::clone(&rx);
        let tx = tx.clone();
        thread::spawn(move || {
            let http = match reqwest::blocking::Client::builder()
                .timeout(Duration::from_secs(60))
                .connect_timeout(Duration::from_secs(15))
                .build()
            {
                Ok(c) => c,
                Err(_) => return,
            };
            loop {
                let job = {
                    let guard = match rx.lock() {
                        Ok(g) => g,
                        Err(_) => break,
                    };
                    match guard.recv() {
                        Ok(j) => j,
                        Err(_) => break,
                    }
                };
                let result = load_image(&http, &job);
                let _ = tx.send(BgEvent::Img(ImgEvt::Loaded {
                    kind: job.kind,
                    id: job.id,
                    result,
                }));
            }
        });
    }
}

fn load_image(http: &reqwest::blocking::Client, job: &ImgJob) -> Result<DecodedImg, String> {
    let from_cache = job.cache_path.exists();
    let bytes = if from_cache {
        std::fs::read(&job.cache_path).map_err(|e| format!("读取缩略图缓存失败: {e}"))?
    } else {
        let url = job.url.as_ref().ok_or_else(|| "没有下载 URL".to_string())?;
        let target = url::Url::parse(url).map_err(|e| format!("URL 非法: {e}"))?;
        let base = url::Url::parse(DEFAULT_BASE_URL).map_err(|e| e.to_string())?;
        let th = target.host_str().unwrap_or("");
        let bh = base.host_str().unwrap_or("");
        if bh.is_empty() || !(th == bh || th.ends_with(&format!(".{bh}"))) {
            return Err(format!("拒绝向非云空间域名请求：{th}"));
        }
        let session =
            Session::load(&session::default_session_path()).map_err(|e| format!("{e:#}"))?;
        if !session.is_trusted_login() {
            return Err("会话已过期，请重新登录".into());
        }
        let resp = http
            .get(url)
            .header("cookie", session.cookie_header())
            .header("user-agent", USER_AGENT)
            .header("referer", format!("{DEFAULT_BASE_URL}/"))
            .header("accept", "*/*")
            .send()
            .map_err(|e| format!("缩略图请求失败: {e}"))?;
        let status = resp.status();
        if !status.is_success() {
            if status.as_u16() == 401 || status.as_u16() == 402 {
                return Err("会话已过期，请重新登录".into());
            }
            return Err(format!("缩略图请求失败：HTTP {status}"));
        }
        resp.bytes()
            .map_err(|e| format!("读取缩略图失败: {e}"))?
            .to_vec()
    };
    let was_heic = looks_like_heic(&bytes);
    let mut img: image::DynamicImage = if was_heic {
        let (rgba, w, h) = crate::heif::decode_rgba(&bytes)?;
        let buf = image::RgbaImage::from_raw(w, h, rgba)
            .ok_or_else(|| "HEIC 解码输出尺寸非法".to_string())?;
        image::DynamicImage::ImageRgba8(buf)
    } else {
        image::load_from_memory(&bytes).map_err(|e| format!("图片解码失败: {e}"))?
    };
    let max_dim: u32 = match job.kind {
        ImgKind::Thumb => 360,
        ImgKind::View => 1280,
    };
    // 服务端视频海报已按旋转元数据转正，不能再转；照片预览是原始方向，需要按 rotate 枚举转正。
    // 缓存里存的是已经转正并归一化后的 JPEG，从缓存加载时不能再转一次（否则 r3 上下颠倒、r6 再横过来）。
    if !job.video && !from_cache {
        img = apply_orientation(img, job.rotate);
    }
    let oversized = img.width() > max_dim || img.height() > max_dim;
    if oversized {
        img = img.thumbnail(max_dim, max_dim);
    }
    // 缓存统一存「已归一化」的 JPEG：缩略图 <=360、查看器 <=1280。
    // 新下载、HEIC、旧的大尺寸缓存文件都会在首次解码后写成小 JPEG；已归一化的缓存命中只 touch mtime（供 LRU 使用）。
    if !from_cache || was_heic || oversized {
        if let Some(parent) = job.cache_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(mut f) = std::fs::File::create(&job.cache_path) {
            let rgb = img.to_rgb8();
            let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut f, 82);
            let _ = enc.encode_image(&rgb);
        }
    } else {
        if let Ok(f) = std::fs::OpenOptions::new()
            .write(true)
            .open(&job.cache_path)
        {
            let _ = f.set_modified(std::time::SystemTime::now());
        }
    }
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    Ok(DecodedImg {
        w: w as usize,
        h: h as usize,
        rgba: rgba.into_raw(),
    })
}

/// 按 EXIF orientation 把像素转正（与 expand.rotate 枚举一致）。
fn apply_orientation(img: image::DynamicImage, o: u32) -> image::DynamicImage {
    match o {
        2 => img.fliph(),
        3 => img.rotate180(),
        4 => img.flipv(),
        5 => img.rotate90().fliph(),
        6 => img.rotate90(),
        7 => img.rotate270().fliph(),
        8 => img.rotate270(),
        _ => img,
    }
}

fn looks_like_heic(bytes: &[u8]) -> bool {
    if bytes.len() < 12 || &bytes[4..8] != b"ftyp" {
        return false;
    }
    matches!(
        &bytes[8..12],
        b"heic" | b"heix" | b"hevc" | b"hevx" | b"mif1" | b"msf1" | b"heim" | b"heis"
    )
}

/// 按 LRU（mtime 最旧优先）把缓存目录压到上限以内；上限来自设置。
fn enforce_cache_limit(max_bytes: u64) {
    if max_bytes == 0 {
        return;
    }
    let root = config::cache_dir();
    if !root.exists() {
        return;
    }
    fn walk(dir: &Path, out: &mut Vec<(std::time::SystemTime, u64, PathBuf)>) {
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                let p = e.path();
                if let Ok(md) = e.metadata() {
                    if md.is_dir() {
                        walk(&p, out);
                    } else {
                        let t = md.modified().unwrap_or(std::time::SystemTime::UNIX_EPOCH);
                        out.push((t, md.len(), p));
                    }
                }
            }
        }
    }
    let mut files = Vec::new();
    walk(&root, &mut files);
    let total: u64 = files.iter().map(|(_, s, _)| *s).sum();
    if total <= max_bytes {
        return;
    }
    files.sort_by_key(|(t, _, _)| *t);
    let target = max_bytes.saturating_sub(max_bytes / 10); // 清到 90%
    let mut cur = total;
    for (_, size, path) in files {
        if cur <= target {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            cur = cur.saturating_sub(size);
        }
    }
}

fn spawn_download(
    key: String,
    album_id: String,
    unique_id: String,
    out_dir: PathBuf,
    tx: Sender<BgEvent>,
) {
    thread::spawn(move || {
        let res = (|| -> anyhow::Result<DownloadOutcome> {
            let session_path = session::default_session_path();
            let mut client = Client::load(&session_path)?;
            client.ensure_device_id()?;
            let tx2 = tx.clone();
            let key2 = key.clone();
            download_original(
                &mut client,
                &album_id,
                &unique_id,
                &out_dir,
                false,
                move |done, total| {
                    let _ = tx2.send(BgEvent::Dl(DlEvt::Progress {
                        key: key2.clone(),
                        done,
                        total,
                    }));
                },
            )
        })();
        let _ = tx.send(BgEvent::Dl(DlEvt::Finished {
            key,
            result: res.map_err(|e| format!("{e:#}")),
        }));
    });
}

fn cache_path_for(kind: ImgKind, id: &str, rotate: u32) -> PathBuf {
    let dir = config::cache_dir();
    let (sub, size) = match kind {
        ImgKind::Thumb => ("thumbs", THUMB_SIZE),
        ImgKind::View => ("views", VIEW_SIZE),
    };
    let safe: String = id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    dir.join(sub).join(format!("{safe}_{size}_r{rotate}.bin"))
}

// ---------------------------------------------------------------- App 状态

#[derive(Clone)]
struct ViewKey {
    album_id: Option<String>,
    vtype: Option<String>,
    title: String,
    is_recycle: bool,
}

impl ViewKey {
    fn all() -> Self {
        Self {
            album_id: None,
            vtype: None,
            title: "图片和视频".into(),
            is_recycle: false,
        }
    }
    fn photos() -> Self {
        Self {
            album_id: None,
            vtype: Some("1".into()),
            title: "所有照片".into(),
            is_recycle: false,
        }
    }
    fn videos() -> Self {
        Self {
            album_id: None,
            vtype: Some("2".into()),
            title: "所有视频".into(),
            is_recycle: false,
        }
    }
    fn favorites() -> Self {
        Self {
            album_id: None,
            vtype: Some("3".into()),
            title: "我的收藏".into(),
            is_recycle: false,
        }
    }
    fn recycle() -> Self {
        Self {
            album_id: None,
            vtype: Some("4".into()),
            title: "回收站".into(),
            is_recycle: true,
        }
    }
}

#[derive(Clone)]
enum Screen {
    Login,
    Main,
}

#[derive(Clone, PartialEq)]
enum DlStatus {
    Queued,
    Downloading,
    Done,
    Failed,
}

#[derive(Clone)]
struct DownloadItem {
    key: String,
    album_id: String,
    unique_id: String,
    title: String,
    status: DlStatus,
    done: u64,
    total: Option<u64>,
    path: Option<PathBuf>,
    error: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Overlay {
    None,
    Downloads,
    Settings,
}

struct GridLayout {
    width: f32,
    cols: usize,
    tile: f32,
    total_height: f32,
    display: Vec<usize>,  // 展示顺序 -> items 下标
    positions: Vec<Rect>, // 与 display 一一对应，内容坐标
    headers: Vec<(String, f32, usize)>,
}

pub struct App {
    ctx: Context,
    config: Config,
    dark: bool,
    screen: Screen,
    session_path: PathBuf,
    stat: Option<GalleryStat>,
    albums: Vec<Album>,
    session_problem: Option<String>,
    connecting: bool,
    login_waiting: bool,
    login_error: Option<String>,

    api_tx: Sender<ApiCmd>,
    img_tx: Sender<ImgJob>,
    bg_rx: Receiver<BgEvent>,
    bg_tx: Sender<BgEvent>,

    view: ViewKey,
    generation: u64,
    items: Vec<FileStub>,
    meta: HashMap<String, FileInfo>,
    meta_failed: HashSet<String>,
    offset: u32,
    load_done: bool,
    loading_page: bool,
    page_error: Option<String>,

    search: String,
    search_dirty: bool,
    layout: Option<GridLayout>,
    layout_cols: usize,
    layout_tile: f32,

    thumbs: HashMap<String, TextureHandle>,
    thumb_order: VecDeque<String>,
    views_tex: HashMap<String, TextureHandle>,
    thumb_requested: HashSet<String>,
    view_requested: HashSet<String>,
    thumb_failed: HashSet<String>,
    view_failed: HashSet<String>,
    url_requested: HashSet<String>,
    view_url_requested: HashSet<String>,

    selected: HashSet<String>,
    viewer: Option<usize>,
    viewer_panel_w: f32,
    viewer_info_scroll: f32,
    viewer_scroll_id: String,
    copy_flash: Option<(String, Instant)>,
    overlay: Overlay,
    downloads: Vec<DownloadItem>,
    download_active: HashSet<String>,
    toast: Option<(String, Instant)>,
    /// 本地原图 EXIF 解析缓存（key = 本地文件路径；只对已下载的图读取）。
    exif_cache: HashMap<PathBuf, Option<ExifInfo>>,

    // settings edits
    settings_dir: String,
    settings_err: Option<String>,
    last_cache_sweep: Instant,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        install_fonts(&cc.egui_ctx);
        // 缩略图网格里一格 ~170px：默认 40px/行的滚轮步长偏慢，调到 90px。
        cc.egui_ctx
            .options_mut(|o| o.input_options.line_scroll_speed = 90.0);
        let config = Config::load();
        let dark = config::resolve_dark(&config.theme);
        let p = palette(dark);
        apply_style(&cc.egui_ctx, dark, &p);
        let session_path = session::default_session_path();
        let has_session = session_path.exists();

        let (api_tx, api_rx) = mpsc::channel::<ApiCmd>();
        let (bg_tx, bg_rx) = mpsc::channel::<BgEvent>();
        spawn_api(bg_tx.clone(), api_rx, session_path.clone());

        let (img_tx, img_rx) = mpsc::channel::<ImgJob>();
        let shared_rx = Arc::new(Mutex::new(img_rx));
        spawn_image_workers(4, shared_rx, bg_tx.clone());

        if has_session {
            let _ = api_tx.send(ApiCmd::Init);
        }
        let sweep_limit = config.cache_limit_mb.saturating_mul(1024 * 1024);
        thread::spawn(move || enforce_cache_limit(sweep_limit));
        Self {
            ctx: cc.egui_ctx.clone(),
            settings_dir: config.library_dir.clone(),
            config,
            dark,
            screen: if has_session {
                Screen::Main
            } else {
                Screen::Login
            },
            session_path,
            stat: None,
            albums: Vec::new(),
            session_problem: None,
            connecting: has_session,
            login_waiting: false,
            login_error: None,
            api_tx,
            img_tx,
            bg_rx,
            bg_tx,
            view: ViewKey::all(),
            generation: 0,
            items: Vec::new(),
            meta: HashMap::new(),
            meta_failed: HashSet::new(),
            offset: 0,
            load_done: true,
            loading_page: false,
            page_error: None,
            search: String::new(),
            search_dirty: false,
            layout: None,
            layout_cols: 0,
            layout_tile: 0.0,
            thumbs: HashMap::new(),
            thumb_order: VecDeque::new(),
            views_tex: HashMap::new(),
            thumb_requested: HashSet::new(),
            view_requested: HashSet::new(),
            thumb_failed: HashSet::new(),
            view_failed: HashSet::new(),
            url_requested: HashSet::new(),
            view_url_requested: HashSet::new(),
            selected: HashSet::new(),
            viewer: None,
            viewer_panel_w: 330.0,
            viewer_info_scroll: 0.0,
            viewer_scroll_id: String::new(),
            copy_flash: None,
            overlay: Overlay::None,
            downloads: Vec::new(),
            download_active: HashSet::new(),
            toast: None,
            exif_cache: HashMap::new(),
            settings_err: None,
            last_cache_sweep: Instant::now(),
        }
    }

    fn library_dir(&self) -> PathBuf {
        PathBuf::from(&self.config.library_dir)
    }

    fn switch_view(&mut self, view: ViewKey) {
        self.view = view;
        self.generation += 1;
        self.items.clear();
        self.offset = 0;
        self.load_done = false;
        self.loading_page = true;
        self.page_error = None;
        self.layout = None;
        self.selected.clear();
        self.search.clear();
        self.search_dirty = false;
        self.viewer = None;
        if self.session_problem.is_none() {
            let _ = self.api_tx.send(ApiCmd::FetchPage {
                gen: self.generation,
                album_id: self.view.album_id.clone(),
                vtype: self.view.vtype.clone(),
                offset: 0,
                count: PAGE_SIZE,
            });
        }
    }

    fn request_more(&mut self) {
        if self.loading_page
            || self.load_done
            || self.session_problem.is_some()
            || self.connecting
            || !matches!(self.screen, Screen::Main)
        {
            return;
        }
        self.loading_page = true;
        self.page_error = None;
        let _ = self.api_tx.send(ApiCmd::FetchPage {
            gen: self.generation,
            album_id: self.view.album_id.clone(),
            vtype: self.view.vtype.clone(),
            offset: self.offset,
            count: PAGE_SIZE,
        });
    }

    fn retry_login(&mut self) {
        if self.login_waiting {
            return;
        }
        self.login_waiting = true;
        self.login_error = None;
        let tx = self.bg_tx.clone();
        thread::spawn(move || {
            let res = (|| -> anyhow::Result<()> {
                let session = browser::login_via_browser()?;
                let path = session::default_session_path();
                session.save(&path)?;
                Ok(())
            })();
            let _ = tx.send(BgEvent::LoginDone(res.map_err(|e| format!("{e:#}"))));
        });
    }

    fn reload_session(&mut self) {
        self.connecting = true;
        let _ = self.api_tx.send(ApiCmd::Init);
    }

    fn handle_events(&mut self) {
        let events: Vec<BgEvent> = self.bg_rx.try_iter().collect();
        let mut reload_after_login = false;
        for ev in events {
            match ev {
                BgEvent::LoginDone(res) => {
                    self.login_waiting = false;
                    match res {
                        Ok(()) => {
                            self.login_error = None;
                            self.session_problem = None;
                            reload_after_login = true;
                            if matches!(self.screen, Screen::Login) {
                                self.screen = Screen::Main;
                                self.connecting = true;
                            }
                        }
                        Err(e) => {
                            self.login_error = Some(e);
                        }
                    }
                }
                BgEvent::Api(evt) => match evt {
                    ApiEvt::Ready { stat, albums } => {
                        self.stat = Some(stat);
                        self.albums = albums;
                        self.session_problem = None;
                        self.connecting = false;
                        self.screen = Screen::Main;
                        // 初始或重新登录后加载默认视图
                        if self.items.is_empty() && self.generation == 0 {
                            self.generation = 1;
                            self.load_done = false;
                            let _ = self.api_tx.send(ApiCmd::FetchPage {
                                gen: self.generation,
                                album_id: self.view.album_id.clone(),
                                vtype: self.view.vtype.clone(),
                                offset: 0,
                                count: PAGE_SIZE,
                            });
                            self.loading_page = true;
                        } else if self.loading_page || self.page_error.is_some() {
                            self.retry_load_current();
                        }
                    }
                    ApiEvt::Fatal { msg } => {
                        self.connecting = false;
                        self.loading_page = false;
                        self.session_problem = Some(msg);
                        if !self.session_path.exists() {
                            self.screen = Screen::Login;
                        }
                    }
                    ApiEvt::SessionProblem { msg } => {
                        self.session_problem = Some(msg);
                        self.loading_page = false;
                    }
                    ApiEvt::Page {
                        gen,
                        offset,
                        files,
                        error,
                    } => {
                        if gen != self.generation {
                            continue;
                        }
                        self.loading_page = false;
                        if let Some(err) = error {
                            self.page_error = Some(err);
                            continue;
                        }
                        let raw_len = files.len();
                        self.offset = offset.saturating_add(raw_len as u32);
                        if raw_len == 0 {
                            self.load_done = true;
                            continue;
                        }
                        let mut new_refs = Vec::new();
                        let mut added = 0usize;
                        let mut seen: HashSet<String> =
                            self.items.iter().map(|i| i.unique_id.clone()).collect();
                        for f in files {
                            if f.unique_id.is_empty() || seen.insert(f.unique_id.clone()) {
                                if !f.unique_id.is_empty() {
                                    new_refs.push(FileRef {
                                        album_id: f.album_id.clone(),
                                        unique_id: f.unique_id.clone(),
                                    });
                                }
                                self.items.push(f);
                                added += 1;
                            }
                        }
                        if raw_len < PAGE_SIZE as usize {
                            self.load_done = true;
                        }
                        self.layout = None;
                        if added == 0 {
                            self.load_done = true;
                        }
                        if !new_refs.is_empty() {
                            let _ = self.api_tx.send(ApiCmd::FetchMeta { items: new_refs });
                        }
                    }
                    ApiEvt::Meta { rows } => {
                        for r in rows {
                            if !r.unique_id.is_empty() {
                                self.meta_failed.remove(&r.unique_id);
                                self.meta.insert(r.unique_id.clone(), r);
                            }
                        }
                    }
                    ApiEvt::MetaFailed { unique_ids } => {
                        for id in unique_ids {
                            self.meta_failed.insert(id);
                        }
                    }
                    ApiEvt::Thumbs { kind, results } => {
                        for (id, res) in results {
                            match res {
                                Ok(url) => {
                                    if !self.has_image(kind, &id) {
                                        let video = self
                                            .meta
                                            .get(&id)
                                            .map(|m| m.file_type == "4")
                                            .unwrap_or(false);
                                        let rot = if video { 1 } else { self.orient_for(&id) };
                                        self.dispatch_image(kind, id, Some(url), rot, video);
                                    }
                                }
                                Err(e) => {
                                    eprintln!(
                                        "[thumb-url-error] {:?} {}: {}",
                                        kind,
                                        short_name(&id),
                                        e
                                    );
                                    if e.contains("过期") || e.contains("重新登录") {
                                        self.session_problem = Some(e);
                                    }
                                    match kind {
                                        ImgKind::Thumb => {
                                            self.thumb_failed.insert(id);
                                        }
                                        ImgKind::View => {
                                            self.view_url_requested.remove(&id);
                                            self.view_failed.insert(id);
                                        }
                                    }
                                }
                            }
                        }
                    }
                },
                BgEvent::Img(ev) => match ev {
                    ImgEvt::Loaded { kind, id, result } => {
                        match kind {
                            ImgKind::Thumb => {
                                self.thumb_requested.remove(&id);
                                self.thumb_failed.remove(&id);
                            }
                            ImgKind::View => {
                                self.view_requested.remove(&id);
                                self.view_failed.remove(&id);
                            }
                        }
                        match result {
                            Ok(img) => {
                                let color =
                                    ColorImage::from_rgba_unmultiplied([img.w, img.h], &img.rgba);
                                let name = format!("{:?}-{}", kind, id);
                                let h = self.ctx.load_texture(name, color, TextureOptions::LINEAR);
                                match kind {
                                    ImgKind::Thumb => {
                                        self.thumbs.insert(id.clone(), h);
                                        self.thumb_order.push_back(id);
                                        // 限制内存纹理数量，避免长距离滚动后 GPU 显存持续增长拖慢界面
                                        while self.thumb_order.len() > 600 {
                                            if let Some(old) = self.thumb_order.pop_front() {
                                                self.thumbs.remove(&old);
                                            }
                                        }
                                    }
                                    ImgKind::View => {
                                        self.views_tex.insert(id, h);
                                    }
                                }
                            }
                            Err(e) => {
                                eprintln!("[image-error] {:?} {}: {}", kind, short_name(&id), e);
                                if e.contains("过期") || e.contains("重新登录") {
                                    self.session_problem = Some(e);
                                } else {
                                    match kind {
                                        ImgKind::Thumb => {
                                            self.thumb_failed.insert(id);
                                        }
                                        ImgKind::View => {
                                            self.view_failed.insert(id);
                                        }
                                    }
                                }
                            }
                        }
                    }
                },
                BgEvent::Dl(ev) => match ev {
                    DlEvt::Progress { key, done, total } => {
                        if let Some(it) = self.downloads.iter_mut().find(|d| d.key == key) {
                            it.done = done;
                            it.total = total;
                            it.status = DlStatus::Downloading;
                        }
                    }
                    DlEvt::Finished { key, result } => {
                        self.download_active.remove(&key);
                        if let Some(it) = self.downloads.iter_mut().find(|d| d.key == key) {
                            match result {
                                Ok(out) => {
                                    it.status = DlStatus::Done;
                                    it.done = out.bytes;
                                    it.total = Some(out.bytes);
                                    it.path = Some(out.path.clone());
                                    if it.title.starts_with("IMG_")
                                        || it.title.starts_with("VID_")
                                        || it.title.is_empty()
                                    {
                                        if let Some(n) = out.path.file_name() {
                                            it.title = n.to_string_lossy().to_string();
                                        }
                                    }
                                    self.toast = Some((
                                        format!("已下载并校验通过：{}", out.path.display()),
                                        Instant::now(),
                                    ));
                                }
                                Err(e) => {
                                    if e.contains("过期") || e.contains("重新登录") {
                                        self.session_problem = Some(e.clone());
                                    }
                                    it.status = DlStatus::Failed;
                                    it.error = Some(e);
                                }
                            }
                        }
                        self.pump_downloads();
                    }
                },
            }
        }
        if reload_after_login {
            self.generation += 1;
            self.items.clear();
            self.offset = 0;
            self.load_done = false;
            self.loading_page = true;
            self.page_error = None;
            self.layout = None;
            self.connecting = true;
            let _ = self.api_tx.send(ApiCmd::Init);
        }
    }

    fn has_image(&self, kind: ImgKind, id: &str) -> bool {
        match kind {
            ImgKind::Thumb => self.thumbs.contains_key(id),
            ImgKind::View => self.views_tex.contains_key(id),
        }
    }

    fn orient_for(&self, id: &str) -> u32 {
        self.meta
            .get(id)
            .and_then(|m| m.expand.as_ref())
            .and_then(|e| e.get("rotate"))
            .and_then(|v| match v {
                serde_json::Value::String(s) => s.trim().parse::<u32>().ok(),
                serde_json::Value::Number(n) => n.as_u64().map(|x| x as u32),
                _ => None,
            })
            .unwrap_or(1)
    }

    fn dispatch_image(
        &mut self,
        kind: ImgKind,
        id: String,
        url: Option<String>,
        rotate: u32,
        video: bool,
    ) {
        let set = match kind {
            ImgKind::Thumb => &mut self.thumb_requested,
            ImgKind::View => &mut self.view_requested,
        };
        if set.contains(&id) {
            return;
        }
        set.insert(id.clone());
        let _ = self.img_tx.send(ImgJob {
            kind,
            cache_path: cache_path_for(kind, &id, rotate),
            id,
            url,
            rotate,
            video,
        });
    }

    fn ensure_thumb(&mut self, f: &FileStub, pending_urls: &mut Vec<ThumbRequest>) {
        let id = &f.unique_id;
        if id.is_empty()
            || self.thumbs.contains_key(id)
            || self.thumb_requested.contains(id)
            || self.thumb_failed.contains(id)
        {
            return;
        }
        // 旋转枚举来自 queryCloudFileName 的 expand.rotate；等元数据到了再请求图片，避免首次显示方向错误
        if !self.meta.contains_key(id) && !self.meta_failed.contains(id) {
            return;
        }
        let video = f.kind().is_video();
        let rot = if video { 1 } else { self.orient_for(id) };
        let path = cache_path_for(ImgKind::Thumb, id, rot);
        if path.exists() {
            self.dispatch_image(ImgKind::Thumb, id.clone(), None, rot, video);
        } else if !self.url_requested.contains(id) {
            self.url_requested.insert(id.clone());
            pending_urls.push(ThumbRequest {
                album_id: f.album_id.clone(),
                unique_id: id.clone(),
                video: f.kind().is_video(),
            });
        }
    }

    fn ensure_view(&mut self, f: &FileStub) {
        let id = &f.unique_id;
        if id.is_empty()
            || self.views_tex.contains_key(id)
            || self.view_requested.contains(id)
            || self.view_failed.contains(id)
        {
            return;
        }
        if !self.meta.contains_key(id) && !self.meta_failed.contains(id) {
            return;
        }
        let video = f.kind().is_video();
        let rot = if video { 1 } else { self.orient_for(id) };
        let path = cache_path_for(ImgKind::View, id, rot);
        if path.exists() {
            self.dispatch_image(ImgKind::View, id.clone(), None, rot, video);
        } else if !self.view_url_requested.contains(id) {
            self.view_url_requested.insert(id.clone());
            let _ = self.api_tx.send(ApiCmd::FetchThumbs {
                kind: ImgKind::View,
                items: vec![ThumbRequest {
                    album_id: f.album_id.clone(),
                    unique_id: id.clone(),
                    video: f.kind().is_video(),
                }],
            });
        }
    }

    fn enqueue_download(&mut self, f: &FileStub) {
        let key = f.unique_id.clone();
        if key.is_empty() {
            return;
        }
        if self
            .downloads
            .iter()
            .any(|d| d.key == key && d.status != DlStatus::Failed)
        {
            self.toast = Some(("该文件已在下载队列中".into(), Instant::now()));
            return;
        }
        if let Some(it) = self.downloads.iter_mut().find(|d| d.key == key) {
            // 失败后重试
            it.status = DlStatus::Queued;
            it.error = None;
            it.done = 0;
            it.total = None;
        } else {
            let title = self
                .meta
                .get(&key)
                .map(|m| m.file_name.clone())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| format!("IMG_{}", short_name(&key)));
            self.downloads.push(DownloadItem {
                key,
                album_id: f.album_id.clone(),
                unique_id: f.unique_id.clone(),
                title,
                status: DlStatus::Queued,
                done: 0,
                total: None,
                path: None,
                error: None,
            });
        }
        self.pump_downloads();
    }

    fn pump_downloads(&mut self) {
        let max = self.config.download_concurrency.clamp(1, 4);
        while self.download_active.len() < max {
            let next = self.downloads.iter().position(|d| {
                d.status == DlStatus::Queued && !self.download_active.contains(&d.key)
            });
            let Some(pos) = next else { break };
            self.downloads[pos].status = DlStatus::Downloading;
            let key = self.downloads[pos].key.clone();
            let album_id = self.downloads[pos].album_id.clone();
            let unique_id = self.downloads[pos].unique_id.clone();
            self.download_active.insert(key.clone());
            let out_dir = self.library_dir();
            spawn_download(key, album_id, unique_id, out_dir, self.bg_tx.clone());
        }
    }

    fn retry_load_current(&mut self) {
        if self.session_problem.is_some() {
            return;
        }
        self.generation += 1;
        self.items.clear();
        self.offset = 0;
        self.load_done = false;
        self.loading_page = true;
        self.page_error = None;
        self.layout = None;
        let _ = self.api_tx.send(ApiCmd::FetchPage {
            gen: self.generation,
            album_id: self.view.album_id.clone(),
            vtype: self.view.vtype.clone(),
            offset: 0,
            count: PAGE_SIZE,
        });
    }

    fn retry_thumb(&mut self, id: &str) {
        self.thumb_failed.remove(id);
        self.thumb_requested.remove(id);
        self.url_requested.remove(id);
    }

    fn toggle_theme(&mut self) {
        self.dark = !self.dark;
        self.config.theme = if self.dark {
            "dark".into()
        } else {
            "light".into()
        };
        let _ = self.config.save();
    }
}

// ---------------------------------------------------------------- 绘制：主界面

fn paint_button(
    ui: &mut egui::Ui,
    rect: Rect,
    label: &str,
    font: FontId,
    fill: Color32,
    stroke: Color32,
    text_color: Color32,
    id_salt: impl std::hash::Hash + std::fmt::Debug,
) -> egui::Response {
    let id = ui.id().with(id_salt);
    let resp = ui
        .interact(rect, id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let p = ui.painter();
    p.rect_filled(rect, 8.0, fill);
    if stroke != Color32::TRANSPARENT {
        p.rect_stroke(
            rect,
            8.0,
            Stroke::new(1.0, stroke),
            egui::StrokeKind::Inside,
        );
    }
    if resp.hovered() || resp.is_pointer_button_down_on() {
        // 统一点击/悬停反馈：亮底叠白，暗底叠黑，按下时更明显
        let lum = fill.r() as u32 + fill.g() as u32 + fill.b() as u32;
        let alpha = if resp.is_pointer_button_down_on() {
            34
        } else {
            18
        };
        let overlay = if lum > 380 {
            rgba(0, 0, 0, alpha)
        } else {
            rgba(255, 255, 255, alpha)
        };
        p.rect_filled(rect, 8.0, overlay);
    }
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        font,
        text_color,
    );
    resp
}

/// 禁用态按钮：只画外观，不响应 hover/press，不显示手型光标。
fn paint_disabled_button(
    ui: &mut egui::Ui,
    rect: Rect,
    label: &str,
    font: FontId,
    fill: Color32,
    stroke: Color32,
    text_color: Color32,
) {
    let p = ui.painter();
    p.rect_filled(rect, 8.0, fill);
    if stroke != Color32::TRANSPARENT {
        p.rect_stroke(
            rect,
            8.0,
            Stroke::new(1.0, stroke),
            egui::StrokeKind::Inside,
        );
    }
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        font,
        text_color,
    );
}

/// 进度按钮：按钮本体当进度条用——底 `panel2` + 1px `line`，进度从左往右用朱砂填充（圆角内裁剪），
/// 居中文字显示百分比；进度过半后文字改为浅色以保证对比度。禁用交互。
fn paint_progress_button(
    ui: &mut egui::Ui,
    rect: Rect,
    label: &str,
    font: FontId,
    pct: f32,
    p: &Pal,
) {
    let pct = pct.clamp(0.0, 1.0);
    let painter = ui.painter();
    painter.rect_filled(rect, 8.0, p.panel2);
    painter.rect_stroke(
        rect,
        8.0,
        Stroke::new(1.0, p.line),
        egui::StrokeKind::Inside,
    );
    if pct > 0.0 {
        let fill_rect = Rect::from_min_size(rect.min, Vec2::new(rect.width() * pct, rect.height()));
        let fill_painter = painter.with_clip_rect(fill_rect);
        fill_painter.rect_filled(rect, 8.0, p.accent);
    }
    let text_color = if pct >= 0.5 {
        Color32::from_rgb(0xff, 0xf3, 0xe9)
    } else {
        p.sub
    };
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        font,
        text_color,
    );
}

fn draw_sun(painter: &egui::Painter, c: Pos2, r: f32, color: Color32) {
    painter.circle_stroke(c, r * 0.45, Stroke::new(1.6, color));
    for i in 0..8 {
        let a = i as f32 * std::f32::consts::FRAC_PI_4;
        let d = Vec2::new(a.cos(), a.sin());
        painter.line_segment([c + d * r * 0.68, c + d * r], Stroke::new(1.5, color));
    }
}

fn draw_moon(painter: &egui::Painter, c: Pos2, r: f32, color: Color32, bg: Color32) {
    painter.circle_filled(c, r * 0.82, color);
    painter.circle_filled(c + Vec2::new(r * 0.42, -r * 0.28), r * 0.72, bg);
}

fn draw_gear(painter: &egui::Painter, c: Pos2, r: f32, color: Color32) {
    painter.circle_stroke(c, r * 0.55, Stroke::new(1.5, color));
    painter.circle_stroke(c, r * 0.18, Stroke::new(1.4, color));
    for i in 0..8 {
        let a = i as f32 * std::f32::consts::FRAC_PI_4;
        let d = Vec2::new(a.cos(), a.sin());
        painter.line_segment([c + d * r * 0.72, c + d * r], Stroke::new(1.8, color));
    }
}

fn draw_window_edges(ui: &mut egui::Ui, full: Rect) {
    let ctx = ui.ctx().clone();
    let m = 6.0f32;
    let edges = [
        (
            egui::ResizeDirection::North,
            Rect::from_min_size(full.min, Vec2::new(full.width(), m)),
        ),
        (
            egui::ResizeDirection::South,
            Rect::from_min_size(
                Pos2::new(full.left(), full.bottom() - m),
                Vec2::new(full.width(), m),
            ),
        ),
        (
            egui::ResizeDirection::West,
            Rect::from_min_size(
                Pos2::new(full.left(), full.top() + m),
                Vec2::new(m, full.height() - 2.0 * m),
            ),
        ),
        (
            egui::ResizeDirection::East,
            Rect::from_min_size(
                Pos2::new(full.right() - m, full.top() + m),
                Vec2::new(m, full.height() - 2.0 * m),
            ),
        ),
        (
            egui::ResizeDirection::NorthWest,
            Rect::from_min_size(full.min, Vec2::splat(m * 2.0)),
        ),
        (
            egui::ResizeDirection::NorthEast,
            Rect::from_min_size(
                Pos2::new(full.right() - m * 2.0, full.top()),
                Vec2::splat(m * 2.0),
            ),
        ),
        (
            egui::ResizeDirection::SouthWest,
            Rect::from_min_size(
                Pos2::new(full.left(), full.bottom() - m * 2.0),
                Vec2::splat(m * 2.0),
            ),
        ),
        (
            egui::ResizeDirection::SouthEast,
            Rect::from_min_size(
                Pos2::new(full.right() - m * 2.0, full.bottom() - m * 2.0),
                Vec2::splat(m * 2.0),
            ),
        ),
    ];
    for (i, (dir, rect)) in edges.iter().enumerate() {
        let resp = ui.interact(*rect, ui.id().with(("win_resize", i)), Sense::drag());
        if resp.drag_started() {
            ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(*dir));
        }
    }
}

/// 窗口控制按钮组的矩形（最小化/最大化/关闭，整组 104×24）。
/// 只由整窗视口矩形决定，所有页面、任何布局下同一坐标，不从主内容区推算。
fn window_buttons_rect(full: Rect) -> Rect {
    const BTN_W: f32 = 32.0;
    const BTN_H: f32 = 24.0;
    const GAP: f32 = 4.0;
    const GROUP_W: f32 = BTN_W * 3.0 + GAP * 2.0;
    Rect::from_min_size(
        Pos2::new(full.right() - 10.0 - GROUP_W, full.top() + 28.0),
        Vec2::new(GROUP_W, BTN_H),
    )
}

/// 自绘窗口按钮组：锚定整窗视口（见 `window_buttons_rect`），首页/查看器/登录页共用。
fn draw_window_buttons(ui: &mut egui::Ui, ctx: &Context, p: &Pal, full: Rect) {
    let group = window_buttons_rect(full);
    let btn = Vec2::new(32.0, 24.0);
    let min = Rect::from_min_size(group.min, btn);
    let max = Rect::from_min_size(Pos2::new(min.right() + 4.0, min.top()), btn);
    let close = Rect::from_min_size(Pos2::new(max.right() + 4.0, min.top()), btn);
    let draw_btn = |ui: &mut egui::Ui, rect: Rect, kind: u8, id: &'static str| -> egui::Response {
        let resp = ui
            .interact(rect, ui.id().with(id), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let hover = resp.hovered();
        let press = resp.is_pointer_button_down_on();
        let bg = if kind == 2 && press {
            rgba(p.accent.r(), p.accent.g(), p.accent.b(), 220)
        } else if kind == 2 && hover {
            rgba(p.accent.r(), p.accent.g(), p.accent.b(), 150)
        } else if press {
            p.line2
        } else if hover {
            p.panel2
        } else {
            Color32::TRANSPARENT
        };
        if bg != Color32::TRANSPARENT {
            ui.painter().rect_filled(rect, 6.0, bg);
        }
        let col = if kind == 2 && hover {
            Color32::from_rgb(0xff, 0xf3, 0xe9)
        } else if press {
            p.text
        } else {
            p.sub
        };
        let c = rect.center();
        let st = Stroke::new(1.4, col);
        match kind {
            0 => {
                ui.painter()
                    .line_segment([c + Vec2::new(-5.0, 0.0), c + Vec2::new(5.0, 0.0)], st);
            }
            1 => {
                ui.painter().rect_stroke(
                    Rect::from_center_size(c, Vec2::new(10.0, 10.0)),
                    1.0,
                    st,
                    egui::StrokeKind::Inside,
                );
            }
            _ => {
                ui.painter()
                    .line_segment([c + Vec2::new(-5.0, -5.0), c + Vec2::new(5.0, 5.0)], st);
                ui.painter()
                    .line_segment([c + Vec2::new(5.0, -5.0), c + Vec2::new(-5.0, 5.0)], st);
            }
        }
        resp
    };
    if draw_btn(ui, min, 0, "win_min").clicked() {
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
    }
    if draw_btn(ui, max, 1, "win_max").clicked() {
        let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
    }
    if draw_btn(ui, close, 2, "win_close").clicked() {
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}

/// 可拖动窗口的区域；双击最大化/还原。拖动开始后重置 pointer 状态。
fn make_drag_region(ui: &mut egui::Ui, rect: Rect, salt: impl std::hash::Hash + std::fmt::Debug) {
    let ctx = ui.ctx().clone();
    let resp = ui.interact(rect, ui.id().with(salt), Sense::click_and_drag());
    if resp.drag_started() {
        ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
        ctx.stop_dragging();
        ctx.input_mut(|i| i.pointer = egui::PointerState::default());
    }
    if resp.double_clicked() {
        let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
    }
}

fn draw_nav_icon(painter: &egui::Painter, kind: usize, c: Pos2, color: Color32) {
    let st = Stroke::new(1.5, color);
    match kind {
        0 => {
            // 图片和视频：四格
            for dx in [-7.0f32, 1.0] {
                for dy in [-7.0f32, 1.0] {
                    painter.rect_stroke(
                        Rect::from_min_size(c + Vec2::new(dx, dy), Vec2::splat(6.0)),
                        1.0,
                        st,
                        egui::StrokeKind::Inside,
                    );
                }
            }
        }
        1 => {
            // 所有照片：相框 + 山 + 太阳
            painter.rect_stroke(
                Rect::from_center_size(c, Vec2::new(16.0, 13.0)),
                2.0,
                st,
                egui::StrokeKind::Inside,
            );
            painter.circle_stroke(c + Vec2::new(-4.0, -2.5), 1.8, st);
            painter.line_segment([c + Vec2::new(-6.5, 4.5), c + Vec2::new(-1.5, 0.0)], st);
            painter.line_segment([c + Vec2::new(-1.5, 0.0), c + Vec2::new(1.5, 2.8)], st);
            painter.line_segment([c + Vec2::new(1.5, 2.8), c + Vec2::new(4.0, 0.5)], st);
            painter.line_segment([c + Vec2::new(4.0, 0.5), c + Vec2::new(6.5, 4.5)], st);
        }
        2 => {
            // 所有视频：圆角框 + 播放三角
            painter.rect_stroke(
                Rect::from_center_size(c, Vec2::new(17.0, 13.0)),
                3.0,
                st,
                egui::StrokeKind::Inside,
            );
            painter.add(egui::Shape::convex_polygon(
                vec![
                    c + Vec2::new(-2.5, -4.0),
                    c + Vec2::new(4.0, 0.0),
                    c + Vec2::new(-2.5, 4.0),
                ],
                color,
                Stroke::NONE,
            ));
        }
        3 => {
            // 我的收藏：心形（两个圆 + 两条线近似）
            painter.circle_stroke(c + Vec2::new(-3.0, -1.0), 4.0, st);
            painter.circle_stroke(c + Vec2::new(3.0, -1.0), 4.0, st);
            painter.line_segment([c + Vec2::new(-6.5, 3.0), c + Vec2::new(0.0, 7.5)], st);
            painter.line_segment([c + Vec2::new(6.5, 3.0), c + Vec2::new(0.0, 7.5)], st);
        }
        _ => {
            // 回收站：垃圾桶
            painter.line_segment([c + Vec2::new(-6.0, -6.0), c + Vec2::new(6.0, -6.0)], st);
            painter.line_segment([c + Vec2::new(-2.5, -6.0), c + Vec2::new(-2.5, -8.5)], st);
            painter.line_segment([c + Vec2::new(2.5, -6.0), c + Vec2::new(2.5, -8.5)], st);
            painter.rect_stroke(
                Rect::from_min_size(c + Vec2::new(-4.5, -6.0), Vec2::new(9.0, 12.0)),
                1.5,
                st,
                egui::StrokeKind::Inside,
            );
            painter.line_segment([c + Vec2::new(-1.5, -3.0), c + Vec2::new(-1.5, 3.0)], st);
            painter.line_segment([c + Vec2::new(1.5, -3.0), c + Vec2::new(1.5, 3.0)], st);
        }
    }
}

fn album_placeholder_color(seed: u32, p: &Pal) -> Color32 {
    let colors = [p.accent, p.ok, p.panel2, p.line2, p.sub, p.mute];
    let c = colors[(seed as usize) % colors.len()];
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), 190)
}

fn display_album_name(a: &Album) -> String {
    match a.album_id.as_str() {
        "default-album-1" => "相机".into(),
        "default-album-2" => "截屏录屏".into(),
        "default-album-3" => "最近删除".into(),
        "default-album-4" => "隐藏相册".into(),
        _ => {
            if a.album_name.is_empty() || a.album_name == a.album_id {
                "未命名相册".into()
            } else {
                a.album_name.clone()
            }
        }
    }
}

fn hex_fnv(s: &str) -> u32 {
    s.bytes()
        .fold(2166136261u32, |h, b| (h ^ b as u32).wrapping_mul(16777619))
}

impl App {
    fn rebuild_layout(&mut self, width: f32) {
        let cols = (((width + 10.0) / (160.0 + 10.0)).floor() as usize).clamp(3, 8);
        let tile = ((width - 10.0 * (cols as f32 - 1.0)) / cols as f32).max(60.0);
        let q = self.search.trim().to_lowercase();
        let display: Vec<usize> = if q.is_empty() {
            (0..self.items.len()).collect()
        } else {
            self.items
                .iter()
                .enumerate()
                .filter(|(_, f)| {
                    self.meta
                        .get(&f.unique_id)
                        .map(|m| m.file_name.to_lowercase().contains(&q))
                        .unwrap_or(false)
                })
                .map(|(i, _)| i)
                .collect()
        };
        let mut positions = Vec::with_capacity(display.len());
        let mut headers: Vec<(String, f32, usize)> = Vec::new();
        let mut y = 0.0f32;
        let mut col = 0usize;
        let mut last_month: Option<(i32, u32)> = None;
        for &idx in &display {
            let f = &self.items[idx];
            if !self.view.is_recycle {
                let m = month_key(f.create_time);
                if Some(m) != last_month {
                    if col > 0 {
                        y += tile + 10.0;
                        col = 0;
                    }
                    headers.push((format!("{}年{}月", m.0, m.1), y, 0));
                    y += 42.0;
                    last_month = Some(m);
                }
                if let Some(h) = headers.last_mut() {
                    h.2 += 1;
                }
            }
            let x = col as f32 * (tile + 10.0);
            positions.push(Rect::from_min_size(Pos2::new(x, y), Vec2::splat(tile)));
            col += 1;
            if col >= cols {
                col = 0;
                y += tile + 10.0;
            }
        }
        if col > 0 {
            y += tile + 10.0;
        }
        self.layout_cols = cols;
        self.layout_tile = tile;
        self.layout = Some(GridLayout {
            width,
            cols,
            tile,
            total_height: y.max(1.0),
            display,
            positions,
            headers,
        });
    }

    fn sidebar_meta_text(&self) -> String {
        if let Some(st) = &self.stat {
            format!(
                "{} 张照片 · {} 个视频 · {} 个相册",
                st.photo_num,
                st.video_num,
                self.albums.len()
            )
        } else {
            String::new()
        }
    }

    fn view_meta_text(&self) -> String {
        if let Some(id) = &self.view.album_id {
            if let Some(a) = self.albums.iter().find(|a| &a.album_id == id) {
                return format!("{} 张照片 · 相册", a.photo_num);
            }
        }
        self.sidebar_meta_text()
    }

    fn open_viewer(&mut self, idx: usize) {
        self.viewer = Some(idx);
        if let Some(f) = self.items.get(idx).cloned() {
            self.ensure_view(&f);
        }
    }

    fn draw_sidebar(&mut self, ui: &mut egui::Ui, side: Rect, p: &Pal) {
        // brand
        let seal = Rect::from_min_size(side.left_top() + Vec2::new(24.0, 24.0), Vec2::splat(36.0));
        make_drag_region(
            ui,
            Rect::from_min_max(
                Pos2::new(side.left() + 14.0, side.top() + 14.0),
                Pos2::new(side.right() - 14.0, side.top() + 70.0),
            ),
            "drag_sidebar_brand",
        );
        let painter = ui.painter();
        painter.rect_filled(seal, 8.0, p.accent);
        painter.text(
            seal.center(),
            Align2::CENTER_CENTER,
            "云",
            kai(23.0),
            Color32::from_rgb(0x1b, 0x11, 0x0e),
        );
        painter.text(
            Pos2::new(seal.right() + 11.0, seal.top() + 2.0),
            Align2::LEFT_TOP,
            "云图库",
            kai(25.0),
            p.text,
        );
        painter.text(
            Pos2::new(seal.right() + 11.0, seal.top() + 29.0),
            Align2::LEFT_TOP,
            "HUAWEI CLOUD GALLERY",
            mono(8.0),
            p.dim,
        );

        // nav
        let navs: [(&str, Option<ViewKey>, String, usize); 5] = [
            (
                "图片和视频",
                Some(ViewKey::all()),
                self.stat
                    .as_ref()
                    .map(|s| (s.photo_num + s.video_num).to_string())
                    .unwrap_or_default(),
                0,
            ),
            (
                "所有照片",
                Some(ViewKey::photos()),
                self.stat
                    .as_ref()
                    .map(|s| s.photo_num.to_string())
                    .unwrap_or_default(),
                1,
            ),
            (
                "所有视频",
                Some(ViewKey::videos()),
                self.stat
                    .as_ref()
                    .map(|s| s.video_num.to_string())
                    .unwrap_or_default(),
                2,
            ),
            (
                "我的收藏",
                Some(ViewKey::favorites()),
                self.stat
                    .as_ref()
                    .map(|s| (s.photo_fav_num + s.video_fav_num).to_string())
                    .unwrap_or_default(),
                3,
            ),
            ("回收站", Some(ViewKey::recycle()), String::new(), 4),
        ];
        let mut y = seal.bottom() + 24.0;
        let mut pending_view: Option<ViewKey> = None;
        for (i, (label, view, count, icon_kind)) in navs.iter().enumerate() {
            let rect = Rect::from_min_size(
                Pos2::new(side.left() + 16.0, y),
                Vec2::new(side.width() - 32.0, 37.0),
            );
            let active = match view {
                Some(v) => v.title == self.view.title && v.album_id == self.view.album_id,
                None => false,
            };
            let resp = ui.interact(rect, ui.id().with(("nav", i)), Sense::click());
            if active {
                ui.painter().rect_filled(rect, 8.0, p.accent_soft);
                ui.painter().rect_filled(
                    Rect::from_min_size(
                        Pos2::new(rect.left(), rect.top() + 9.0),
                        Vec2::new(2.5, rect.height() - 18.0),
                    ),
                    1.5,
                    p.accent,
                );
            } else if resp.hovered() {
                ui.painter().rect_filled(rect, 8.0, p.panel2);
            }
            let tc = if active { p.text } else { p.sub };
            draw_nav_icon(
                ui.painter(),
                *icon_kind,
                Pos2::new(rect.left() + 21.0, rect.center().y),
                if active { p.sub } else { p.mute },
            );
            ui.painter().text(
                Pos2::new(rect.left() + 38.0, rect.center().y),
                Align2::LEFT_CENTER,
                *label,
                hei(14.0),
                tc,
            );
            if !count.is_empty() {
                ui.painter().text(
                    Pos2::new(rect.right() - 11.0, rect.center().y),
                    Align2::RIGHT_CENTER,
                    count,
                    mono(10.5),
                    p.mute,
                );
            }
            if resp.clicked() {
                if let Some(v) = view {
                    pending_view = Some(v.clone());
                }
            }
            y += 39.0;
        }
        if let Some(v) = pending_view {
            self.switch_view(v);
        }

        // album list heading
        y += 12.0;
        let hdr = Rect::from_min_size(
            Pos2::new(side.left() + 27.0, y),
            Vec2::new(side.width() - 54.0, 20.0),
        );
        ui.painter().text(
            hdr.left_center(),
            Align2::LEFT_CENTER,
            "相册",
            hei(11.0),
            p.dim,
        );
        ui.painter().text(
            hdr.right_center(),
            Align2::RIGHT_CENTER,
            format!("{}", self.albums.len()),
            mono(10.0),
            p.dim,
        );
        y += 26.0;

        let footer_top = side.bottom() - 56.0;
        let album_rect = Rect::from_min_max(
            Pos2::new(side.left() + 10.0, y),
            Pos2::new(side.right() - 10.0, footer_top - 8.0),
        );
        if album_rect.height() > 20.0 {
            let albums: Vec<Album> = self
                .albums
                .iter()
                .filter(|a| a.album_id != "default-album-3")
                .cloned()
                .collect();
            let mut clicked: Option<Album> = None;
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(album_rect));
            child.set_clip_rect(album_rect);
            egui::ScrollArea::vertical()
                .id_salt("album_list")
                .auto_shrink([false, false])
                .show(&mut child, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    let width = ui.available_width();
                    for a in &albums {
                        let (rect, resp) =
                            ui.allocate_exact_size(Vec2::new(width, 36.0), Sense::click());
                        let active = self.view.album_id.as_deref() == Some(a.album_id.as_str());
                        if active {
                            ui.painter().rect_filled(rect, 6.0, p.accent_soft);
                        } else if resp.hovered() {
                            ui.painter().rect_filled(rect, 6.0, p.panel2);
                        }
                        let thumb = Rect::from_min_size(
                            rect.left_top() + Vec2::new(8.0, 6.0),
                            Vec2::splat(24.0),
                        );
                        let c = album_placeholder_color(hex_fnv(&a.album_id), p);
                        ui.painter().rect_filled(thumb, 5.0, c);
                        let initial = display_album_name(a)
                            .chars()
                            .next()
                            .unwrap_or('?')
                            .to_string();
                        ui.painter().text(
                            thumb.center(),
                            Align2::CENTER_CENTER,
                            initial,
                            hei(12.0),
                            p.text,
                        );
                        ui.painter().text(
                            Pos2::new(rect.left() + 40.0, rect.center().y),
                            Align2::LEFT_CENTER,
                            display_album_name(a),
                            hei(13.0),
                            if active { p.text } else { p.sub },
                        );
                        ui.painter().text(
                            Pos2::new(rect.right() - 8.0, rect.center().y),
                            Align2::RIGHT_CENTER,
                            format!("{}", a.photo_num),
                            mono(10.0),
                            p.dim,
                        );
                        if resp.clicked() {
                            clicked = Some(a.clone());
                        }
                    }
                });
            if let Some(a) = clicked {
                self.switch_view(ViewKey {
                    album_id: Some(a.album_id.clone()),
                    vtype: None,
                    title: display_album_name(&a),
                    is_recycle: false,
                });
            }
        }

        // footer: status + icon-only theme + gear
        let painter = ui.painter();
        painter.line_segment(
            [
                Pos2::new(side.left() + 16.0, footer_top),
                Pos2::new(side.right() - 16.0, footer_top),
            ],
            Stroke::new(1.0, p.line),
        );
        let status_y = footer_top + 24.0;
        let (dot_color, status_text, status_color) = if self.session_problem.is_some() {
            (p.accent, "会话已过期 · 点击重新登录", p.accent)
        } else if self.login_waiting {
            (p.accent, "等待浏览器完成登录…", p.sub)
        } else {
            (p.ok, "只读浏览 · 会话正常", p.dim)
        };
        painter.circle_filled(Pos2::new(side.left() + 24.0, status_y), 3.0, dot_color);
        painter.text(
            Pos2::new(side.left() + 34.0, status_y),
            Align2::LEFT_CENTER,
            status_text,
            hei(11.0),
            status_color,
        );
        let status_rect = Rect::from_min_size(
            Pos2::new(side.left() + 16.0, footer_top + 10.0),
            Vec2::new(180.0, 28.0),
        );
        let status_resp = ui.interact(status_rect, ui.id().with("status_click"), Sense::click());
        if status_resp.clicked() && self.session_problem.is_some() {
            self.retry_login();
        }
        // 下载队列（左下角纯图标 + 活动数徽标）
        let queue_rect = Rect::from_min_size(
            Pos2::new(side.right() - 74.0, footer_top + 11.0),
            Vec2::splat(26.0),
        );
        let q_resp = ui.interact(queue_rect, ui.id().with("queue_btn"), Sense::click());
        if q_resp.hovered() {
            painter.rect_filled(queue_rect, 6.0, p.panel2);
        }
        let qc = if q_resp.hovered() { p.sub } else { p.dim };
        let qcx = queue_rect.center();
        painter.line_segment(
            [qcx + Vec2::new(0.0, -6.0), qcx + Vec2::new(0.0, 3.0)],
            Stroke::new(1.5, qc),
        );
        painter.line_segment(
            [qcx + Vec2::new(-3.5, 0.0), qcx + Vec2::new(0.0, 3.5)],
            Stroke::new(1.5, qc),
        );
        painter.line_segment(
            [qcx + Vec2::new(3.5, 0.0), qcx + Vec2::new(0.0, 3.5)],
            Stroke::new(1.5, qc),
        );
        painter.line_segment(
            [qcx + Vec2::new(-5.5, 6.0), qcx + Vec2::new(5.5, 6.0)],
            Stroke::new(1.5, qc),
        );
        let q_badge = self
            .downloads
            .iter()
            .filter(|d| {
                d.status != DlStatus::Done && !(d.status == DlStatus::Failed && d.error.is_none())
            })
            .count();
        if q_badge > 0 {
            let bc = qcx + Vec2::new(8.0, -8.0);
            painter.circle_filled(bc, 6.5, p.accent);
            painter.text(
                bc,
                Align2::CENTER_CENTER,
                q_badge.to_string(),
                mono(7.5),
                Color32::from_rgb(0x1b, 0x11, 0x0e),
            );
        }
        if q_resp.clicked() {
            self.overlay = Overlay::Downloads;
        }
        // settings gear（左下角）
        let gear_rect = Rect::from_min_size(
            Pos2::new(side.right() - 42.0, footer_top + 11.0),
            Vec2::splat(26.0),
        );
        let gear_resp = ui.interact(gear_rect, ui.id().with("settings_btn"), Sense::click());
        if gear_resp.hovered() {
            painter.rect_filled(gear_rect, 6.0, p.panel2);
        }
        draw_gear(
            painter,
            gear_rect.center(),
            7.0,
            if gear_resp.hovered() { p.sub } else { p.dim },
        );
        if gear_resp.clicked() {
            self.overlay = Overlay::Settings;
            self.settings_dir = self.config.library_dir.clone();
            self.settings_err = None;
        }
    }

    fn draw_main(&mut self, ui: &mut egui::Ui, p: &Pal) {
        let full = ui.max_rect();
        let side_rect = Rect::from_min_size(full.min, Vec2::new(264.0, full.height()));
        let main_rect = Rect::from_min_max(Pos2::new(side_rect.right(), full.top()), full.max);
        ui.painter().rect_filled(side_rect, 0.0, p.side);
        ui.painter().rect_filled(main_rect, 0.0, p.bg);
        ui.painter().line_segment(
            [
                Pos2::new(side_rect.right(), full.top()),
                Pos2::new(side_rect.right(), full.bottom()),
            ],
            Stroke::new(1.0, p.line),
        );
        self.draw_sidebar(ui, side_rect, p);

        // top bar
        let title_pos = main_rect.left_top() + Vec2::new(30.0, 20.0);
        ui.painter().text(
            title_pos,
            Align2::LEFT_TOP,
            &self.view.title,
            kai(29.0),
            p.text,
        );
        ui.painter().text(
            Pos2::new(title_pos.x, title_pos.y + 40.0),
            Align2::LEFT_TOP,
            self.view_meta_text(),
            mono(12.0),
            p.mute,
        );
        let top_y = main_rect.top() + 24.0;
        // 窗口控制按钮融入顶栏最右（最小化/最大化/关闭），不另设标题栏
        let win_rect = window_buttons_rect(full);
        draw_window_buttons(ui, &ui.ctx().clone(), p, full);
        let search_rect = Rect::from_min_size(
            Pos2::new(win_rect.left() - 12.0 - 218.0, top_y),
            Vec2::new(218.0, 34.0),
        );
        // 主区标题区域可拖动窗口（双击最大化）
        make_drag_region(
            ui,
            Rect::from_min_max(
                Pos2::new(main_rect.left() + 12.0, main_rect.top() + 6.0),
                Pos2::new(search_rect.left() - 12.0, main_rect.top() + 82.0),
            ),
            "drag_main_title",
        );
        ui.painter().rect_filled(search_rect, 8.0, p.panel);
        ui.painter().rect_stroke(
            search_rect,
            8.0,
            Stroke::new(1.0, p.line),
            egui::StrokeKind::Inside,
        );
        // magnifier
        ui.painter().circle_stroke(
            Pos2::new(search_rect.left() + 15.0, search_rect.center().y - 1.0),
            4.5,
            Stroke::new(1.4, p.dim),
        );
        ui.painter().line_segment(
            [
                Pos2::new(search_rect.left() + 18.5, search_rect.center().y + 2.5),
                Pos2::new(search_rect.left() + 22.0, search_rect.center().y + 6.0),
            ],
            Stroke::new(1.4, p.dim),
        );
        let edit_rect = Rect::from_min_max(
            Pos2::new(search_rect.left() + 28.0, search_rect.top() + 6.0),
            Pos2::new(search_rect.right() - 8.0, search_rect.bottom() - 6.0),
        );
        let search_resp = ui.put(
            edit_rect,
            egui::TextEdit::singleline(&mut self.search)
                .id(egui::Id::new("hwg_search"))
                .frame(egui::Frame::NONE)
                .margin(egui::Margin::symmetric(0, 0))
                .align(egui::Align2::LEFT_CENTER)
                .hint_text(
                    egui::RichText::new("搜索文件名…")
                        .color(p.dim)
                        .font(hei(12.0)),
                )
                .font(hei(12.5)),
        );
        if ui.memory(|m| m.has_focus(egui::Id::new("hwg_search")) == false) {
            // nothing
        }
        if search_resp.changed() {
            self.search_dirty = true;
            self.layout = None;
        }
        if self.search_dirty {
            self.search_dirty = false;
            self.layout = None;
        }

        // content area：72px 窗口栏之后紧接 14px hero 间距
        let top_h = TOP_BAR_H + 14.0;
        let mut content_left = main_rect.left() + 30.0;
        let content_right = main_rect.right() - 30.0;
        let content_top = main_rect.top() + top_h;
        let content_bottom = main_rect.bottom() - 14.0;
        let mut cursor_y = content_top;

        // alert banner
        if let Some(msg) = self.session_problem.clone() {
            let banner = Rect::from_min_size(
                Pos2::new(content_left, cursor_y),
                Vec2::new(content_right - content_left, 48.0),
            );
            ui.painter().rect_filled(banner, 10.0, p.accent_soft);
            ui.painter().rect_stroke(
                banner,
                10.0,
                Stroke::new(1.0, rgba(p.accent.r(), p.accent.g(), p.accent.b(), 130)),
                egui::StrokeKind::Inside,
            );
            ui.painter().circle_filled(
                Pos2::new(banner.left() + 16.0, banner.center().y),
                3.0,
                p.accent,
            );
            let label = if msg.contains("402") || msg.contains("未受信任") {
                "设备未受信任（402）".to_string()
            } else if msg.contains("401") || msg.contains("过期") {
                "会话已过期（HTTP 401）".to_string()
            } else {
                let first = msg.lines().next().unwrap_or(&msg);
                truncate_text(first, 48)
            };
            let tail = if label.starts_with("设备") {
                "　请在登录浏览器中完成设备验证后重新登录。"
            } else {
                "　请重新登录后继续浏览。"
            };
            ui.painter().text(
                Pos2::new(banner.left() + 28.0, banner.center().y),
                Align2::LEFT_CENTER,
                format!("{label}{tail}"),
                hei(12.5),
                p.sub,
            );
            let later = Rect::from_min_size(
                Pos2::new(banner.right() - 172.0, banner.center().y - 14.0),
                Vec2::new(54.0, 28.0),
            );
            let relog = Rect::from_min_size(
                Pos2::new(banner.right() - 110.0, banner.center().y - 14.0),
                Vec2::new(96.0, 28.0),
            );
            if paint_button(
                ui,
                later,
                "稍后",
                hei(11.0),
                p.panel,
                p.line,
                p.sub,
                "alert_later",
            )
            .clicked()
            {
                self.session_problem = None;
            }
            if paint_button(
                ui,
                relog,
                "重新登录",
                hei(11.5),
                p.accent,
                p.accent,
                Color32::from_rgb(0xff, 0xf3, 0xe9),
                "alert_relogin",
            )
            .clicked()
            {
                self.retry_login();
            }
            cursor_y += 58.0;
        } else if self.login_waiting {
            let banner = Rect::from_min_size(
                Pos2::new(content_left, cursor_y),
                Vec2::new(content_right - content_left, 40.0),
            );
            ui.painter().rect_filled(banner, 10.0, p.panel);
            ui.painter().rect_stroke(
                banner,
                10.0,
                Stroke::new(1.0, p.line),
                egui::StrokeKind::Inside,
            );
            ui.painter().text(
                Pos2::new(banner.left() + 14.0, banner.center().y),
                Align2::LEFT_CENTER,
                "等待浏览器完成登录…完成（含设备验证）后会自动返回",
                hei(12.0),
                p.sub,
            );
            cursor_y += 50.0;
        }

        // selection bar
        if !self.selected.is_empty() {
            let bar = Rect::from_min_size(
                Pos2::new(content_left, cursor_y),
                Vec2::new(content_right - content_left, 38.0),
            );
            ui.painter().rect_filled(bar, 8.0, p.panel);
            ui.painter()
                .rect_stroke(bar, 8.0, Stroke::new(1.0, p.line), egui::StrokeKind::Inside);
            ui.painter().text(
                Pos2::new(bar.left() + 12.0, bar.center().y),
                Align2::LEFT_CENTER,
                format!("已选 {} 项", self.selected.len()),
                hei(12.0),
                p.sub,
            );
            let dl_btn = Rect::from_min_size(
                Pos2::new(bar.right() - 184.0, bar.center().y - 13.0),
                Vec2::new(92.0, 26.0),
            );
            let clear_btn = Rect::from_min_size(
                Pos2::new(bar.right() - 84.0, bar.center().y - 13.0),
                Vec2::new(76.0, 26.0),
            );
            if paint_button(
                ui,
                dl_btn,
                "下载选中",
                hei(11.0),
                p.accent,
                p.accent,
                Color32::from_rgb(0xff, 0xf3, 0xe9),
                "sel_dl",
            )
            .clicked()
            {
                let stubs: Vec<FileStub> = self
                    .items
                    .iter()
                    .filter(|f| self.selected.contains(&f.unique_id))
                    .cloned()
                    .collect();
                for f in &stubs {
                    self.enqueue_download(f);
                }
            }
            if paint_button(
                ui,
                clear_btn,
                "清除",
                hei(11.0),
                p.panel,
                p.line,
                p.sub,
                "sel_clear",
            )
            .clicked()
            {
                self.selected.clear();
            }
            cursor_y += 48.0;
        }

        let grid_rect = Rect::from_min_max(
            Pos2::new(content_left, cursor_y),
            Pos2::new(content_right, content_bottom),
        );
        if grid_rect.height() < 20.0 {
            return;
        }
        let _ = &mut content_left;
        let need_relayout = match &self.layout {
            None => true,
            Some(l) => (l.width - grid_rect.width()).abs() > 0.5,
        };
        if need_relayout {
            self.rebuild_layout(grid_rect.width());
        }
        let Some(layout) = self.layout.take() else {
            return;
        };

        // 空/加载状态（尚未有任何条目）
        if layout.display.is_empty() && layout.headers.is_empty() {
            let center = grid_rect.center();
            if self.session_problem.is_some() {
                // 顶部已有过期/未受信任提示条，这里不再显示空相册/加载中
            } else if self.loading_page || self.connecting {
                ui.painter().text(
                    center,
                    Align2::CENTER_CENTER,
                    "正在加载…",
                    hei(13.0),
                    p.mute,
                );
            } else if self.page_error.is_some() {
                let msg = if self.session_problem.is_some() {
                    "会话已过期"
                } else {
                    "加载失败，点击重试"
                };
                ui.painter().text(
                    center - Vec2::new(0.0, 10.0),
                    Align2::CENTER_CENTER,
                    msg,
                    hei(13.0),
                    p.mute,
                );
                let btn =
                    Rect::from_center_size(center + Vec2::new(0.0, 18.0), Vec2::new(96.0, 32.0));
                if paint_button(
                    ui,
                    btn,
                    "重试",
                    hei(12.0),
                    p.accent,
                    p.accent,
                    Color32::from_rgb(0xff, 0xf3, 0xe9),
                    "empty_retry",
                )
                .clicked()
                {
                    self.retry_load_current();
                }
            } else if !self.search.trim().is_empty() {
                ui.painter().text(
                    center,
                    Align2::CENTER_CENTER,
                    "没有找到匹配的文件",
                    hei(13.0),
                    p.mute,
                );
            } else if self.load_done {
                ui.painter().text(
                    center,
                    Align2::CENTER_CENTER,
                    "这个相册里还没有照片",
                    hei(13.0),
                    p.mute,
                );
            }
        }

        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(grid_rect));
        child.set_clip_rect(grid_rect);
        let mut pending_viewer: Option<usize> = None;
        let mut pending_toggle: Option<String> = None;
        let mut pending_urls: Vec<ThumbRequest> = Vec::new();
        let mut near_bottom = false;
        let blocked = self.session_problem.is_some();

        egui::ScrollArea::vertical()
            .id_salt(("grid_scroll", self.generation))
            .auto_shrink([false, false])
            .show_viewport(&mut child, |ui, viewport| {
                ui.set_height(layout.total_height);
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                let origin = ui.max_rect().left_top();
                let painter = ui.painter().clone();
                // headers
                if !self.view.is_recycle {
                    for (label, y, count) in &layout.headers {
                        if *y + 42.0 < viewport.min.y || *y > viewport.max.y {
                            continue;
                        }
                        let pos = origin + Vec2::new(0.0, *y);
                        let galley = painter.layout_no_wrap(label.clone(), kai(18.0), p.text);
                        let w = galley.size().x;
                        let h = galley.size().y;
                        painter.galley(pos + Vec2::new(0.0, 4.0), galley, p.text);
                        let count_text = format!("已加载 {count} 项");
                        painter.text(
                            pos + Vec2::new(w + 12.0, 4.0 + h * 0.5 + 1.0),
                            Align2::LEFT_CENTER,
                            &count_text,
                            mono(10.0),
                            p.dim,
                        );
                        let cw = painter
                            .layout_no_wrap(count_text.clone(), mono(10.0), p.dim)
                            .size()
                            .x;
                        let line_left = pos.x + w + 12.0 + cw + 14.0;
                        let line_right = origin.x + layout.width - 4.0;
                        if line_right > line_left {
                            painter.line_segment(
                                [
                                    Pos2::new(line_left, pos.y + 15.0),
                                    Pos2::new(line_right, pos.y + 15.0),
                                ],
                                Stroke::new(1.0, p.line2),
                            );
                        }
                    }
                }
                // tiles
                for (pos_idx, r0) in layout.positions.iter().enumerate() {
                    if r0.bottom() < viewport.min.y || r0.top() > viewport.max.y {
                        continue;
                    }
                    let item_idx = layout.display[pos_idx];
                    let f = self.items[item_idx].clone();
                    let f = &f;
                    let rect = Rect::from_min_size(origin + r0.min.to_vec2(), r0.size());
                    self.ensure_thumb(f, &mut pending_urls);
                    let resp = ui.interact(rect, ui.id().with(("tile", pos_idx)), Sense::click());
                    let tex = self.thumbs.get(&f.unique_id);
                    if let Some(t) = tex {
                        let ts = t.size_vec2();
                        let uv = if ts.x > ts.y && ts.y > 0.0 {
                            let f = ts.y / ts.x;
                            Rect::from_min_max(
                                Pos2::new((1.0 - f) / 2.0, 0.0),
                                Pos2::new((1.0 + f) / 2.0, 1.0),
                            )
                        } else if ts.y > ts.x && ts.x > 0.0 {
                            let f = ts.x / ts.y;
                            Rect::from_min_max(
                                Pos2::new(0.0, (1.0 - f) / 2.0),
                                Pos2::new(1.0, (1.0 + f) / 2.0),
                            )
                        } else {
                            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0))
                        };
                        ui.put(
                            rect,
                            egui::Image::new((t.id(), rect.size()))
                                .uv(uv)
                                .corner_radius(8.0)
                                .fit_to_exact_size(rect.size()),
                        );
                    } else {
                        painter.rect_filled(rect, 8.0, p.tile_bg);
                        if self.thumb_failed.contains(&f.unique_id) {
                            painter.text(
                                rect.center(),
                                Align2::CENTER_CENTER,
                                "!",
                                hei(18.0),
                                p.dim,
                            );
                        }
                    }
                    // badges (no HEIC)
                    let kind = f.kind();
                    if f.is_favorite() {
                        let b = Rect::from_min_size(
                            rect.left_top() + Vec2::new(7.0, 7.0),
                            Vec2::new(22.0, 18.0),
                        );
                        painter.rect_filled(b, 4.0, rgba(16, 12, 10, 120));
                        painter.text(
                            b.center(),
                            Align2::CENTER_CENTER,
                            "♥",
                            hei(11.0),
                            Color32::from_rgb(0xf0, 0xa4, 0x8f),
                        );
                    }
                    if kind.is_video() {
                        let b = Rect::from_min_size(
                            Pos2::new(rect.right() - 34.0, rect.bottom() - 23.0),
                            Vec2::new(27.0, 16.0),
                        );
                        painter.rect_filled(b, 4.0, rgba(16, 12, 10, 165));
                        painter.text(
                            b.center(),
                            Align2::CENTER_CENTER,
                            "▶",
                            hei(9.0),
                            Color32::from_rgb(0xf2, 0xe9, 0xdd),
                        );
                    }
                    if kind == MediaKind::LivePhoto {
                        let b = Rect::from_min_size(
                            Pos2::new(rect.left() + 7.0, rect.bottom() - 23.0),
                            Vec2::new(32.0, 16.0),
                        );
                        painter.rect_filled(b, 4.0, rgba(16, 12, 10, 130));
                        painter.text(
                            b.center(),
                            Align2::CENTER_CENTER,
                            "LIVE",
                            mono(8.0),
                            Color32::from_rgb(0xf1, 0xc9, 0xb1),
                        );
                    }
                    // hover overlay
                    if resp.hovered() && !blocked {
                        let bottom = Rect::from_min_max(
                            Pos2::new(rect.left(), rect.bottom() - 28.0),
                            rect.max,
                        );
                        painter.rect_filled(bottom, 8.0, rgba(12, 9, 8, 205));
                        let cb = Rect::from_min_size(
                            Pos2::new(rect.left() + 8.0, rect.bottom() - 22.0),
                            Vec2::splat(14.0),
                        );
                        painter.rect_filled(cb, 4.0, p.accent);
                        painter.text(
                            cb.center(),
                            Align2::CENTER_CENTER,
                            "✓",
                            mono(9.0),
                            Color32::from_rgb(0x1b, 0x11, 0x0e),
                        );
                        let time = fmt_time(f.create_time, false);
                        painter.text(
                            Pos2::new(rect.left() + 28.0, rect.bottom() - 15.0),
                            Align2::LEFT_CENTER,
                            time,
                            mono(9.0),
                            Color32::from_rgb(0xf2, 0xe9, 0xdd),
                        );
                    }
                    if self.selected.contains(&f.unique_id) {
                        painter.rect_stroke(
                            rect,
                            8.0,
                            Stroke::new(2.0, p.accent),
                            egui::StrokeKind::Inside,
                        );
                    }
                    if resp.clicked() && !blocked {
                        let pos = ui.input(|i| i.pointer.interact_pos());
                        let checkbox = Rect::from_min_size(
                            Pos2::new(rect.left() + 8.0, rect.bottom() - 26.0),
                            Vec2::new(16.0, 16.0),
                        );
                        if let Some(cp) = pos {
                            if checkbox.contains(cp) {
                                pending_toggle = Some(f.unique_id.clone());
                            } else {
                                pending_viewer = Some(item_idx);
                            }
                        } else {
                            pending_viewer = Some(item_idx);
                        }
                    }
                }
                if viewport.height() > 0.0
                    && viewport.max.y + 2.0 * (layout.tile + 10.0) >= layout.total_height
                {
                    near_bottom = true;
                }
            });
        self.layout = Some(layout);
        if !pending_urls.is_empty() {
            let _ = self.api_tx.send(ApiCmd::FetchThumbs {
                kind: ImgKind::Thumb,
                items: pending_urls,
            });
        }
        if let Some(id) = pending_toggle {
            if self.selected.contains(&id) {
                self.selected.remove(&id);
            } else {
                self.selected.insert(id);
            }
        }
        if let Some(idx) = pending_viewer {
            self.open_viewer(idx);
        }
        if near_bottom {
            self.request_more();
        }

        // bottom hint / error indicator
        if self.page_error.is_some() && !self.items.is_empty() {
            let txt = "加载更多失败，点击重试";
            let pos = Pos2::new(grid_rect.center().x, grid_rect.bottom() - 14.0);
            ui.painter()
                .text(pos, Align2::CENTER_CENTER, txt, hei(11.0), p.accent);
            let resp = ui.interact(
                Rect::from_center_size(pos, Vec2::new(180.0, 24.0)),
                ui.id().with("load_err_retry"),
                Sense::click(),
            );
            if resp.clicked() {
                self.request_more();
            }
        } else if self.loading_page && !self.items.is_empty() {
            ui.painter().text(
                Pos2::new(grid_rect.center().x, grid_rect.bottom() - 14.0),
                Align2::CENTER_CENTER,
                "正在加载更多…",
                hei(11.0),
                p.dim,
            );
        } else if self.load_done && !self.items.is_empty() {
            ui.painter().text(
                Pos2::new(grid_rect.center().x, grid_rect.bottom() - 14.0),
                Align2::CENTER_CENTER,
                "已经到底了",
                hei(11.0),
                p.dim,
            );
        }
    }
}

fn truncate_text(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(max).collect::<String>())
    }
}

/// 按实测字体宽度截断文本并加省略号（宽度不够时退化为单个「…」）。
fn fit_text(painter: &egui::Painter, text: &str, font: FontId, max_w: f32) -> String {
    if max_w <= 0.0 {
        return "…".into();
    }
    let measure = |s: String| {
        painter
            .layout_no_wrap(s, font.clone(), Color32::WHITE)
            .size()
            .x
    };
    if measure(text.to_string()) <= max_w {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut lo = 0usize;
    let mut hi = chars.len();
    while lo < hi {
        let mid = (lo + hi + 1) / 2;
        let s = format!("{}…", chars[..mid].iter().collect::<String>());
        if measure(s) <= max_w {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    if lo == 0 {
        "…".into()
    } else {
        format!("{}…", chars[..lo].iter().collect::<String>())
    }
}

/// 在文件管理器中打开并选中文件：优先 freedesktop FileManager1.ShowItems（GNOME Files 等支持），
/// 失败时回退到打开所在目录。放到后台线程里执行，避免 D-Bus 调用/启动文件管理器卡住 UI。
fn reveal_in_file_manager(path: &Path) {
    let path = path.to_path_buf();
    thread::spawn(move || {
        let mut revealed = false;
        if let Ok(url) = url::Url::from_file_path(&path) {
            let show_items = format!("array:string:{}", url.as_str());
            if let Ok(status) = std::process::Command::new("dbus-send")
                .args([
                    "--session",
                    "--print-reply",
                    "--dest=org.freedesktop.FileManager1",
                    "/org/freedesktop/FileManager1",
                    "org.freedesktop.FileManager1.ShowItems",
                    &show_items,
                    "string:",
                ])
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
            {
                revealed = status.success();
            }
        }
        if !revealed {
            let dir = path
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| PathBuf::from("."));
            let _ = std::process::Command::new("xdg-open").arg(dir).spawn();
        }
    });
}

/// 从本地原图读出的拍摄参数（只在文件已下载到本地时读取；预览图会被服务端剥离 EXIF）。
#[derive(Clone, Default)]
struct ExifInfo {
    rows: Vec<(String, String)>,
}

fn exif_field_ascii(f: &exif::Field) -> Option<String> {
    if let exif::Value::Ascii(parts) = &f.value {
        let bytes = parts.first()?;
        let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
        let s = String::from_utf8_lossy(&bytes[..end]).trim().to_string();
        if s.is_empty() {
            None
        } else {
            Some(s)
        }
    } else {
        None
    }
}

fn exif_field_rational(f: &exif::Field) -> Option<f64> {
    let v = match &f.value {
        exif::Value::Rational(v) => v.first().map(|r| r.to_f64()),
        exif::Value::SRational(v) => v.first().map(|r| r.to_f64()),
        _ => None,
    }?;
    v.is_finite().then_some(v)
}

fn exif_field_dms(f: &exif::Field) -> Option<[f64; 3]> {
    let vals: Vec<f64> = match &f.value {
        exif::Value::Rational(v) => v.iter().map(|r| r.to_f64()).collect(),
        exif::Value::SRational(v) => v.iter().map(|r| r.to_f64()).collect(),
        _ => return None,
    };
    if vals.len() < 3 || vals.iter().any(|x| !x.is_finite()) {
        return None;
    }
    Some([vals[0], vals[1], vals[2]])
}

/// 数字去掉多余的尾随 0（保留最多 `decimals` 位小数）。
fn fmt_trim(v: f64, decimals: usize) -> String {
    let s = format!("{:.*}", decimals, v);
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        s
    }
}

fn fmt_exposure_time(secs: f64) -> Option<String> {
    if !secs.is_finite() || secs <= 0.0 {
        return None;
    }
    if secs < 1.0 {
        let denom = (1.0 / secs).round();
        if denom >= 2.0 {
            return Some(format!("1/{} s", denom as u64));
        }
    }
    Some(format!("{} s", fmt_trim(secs, 2)))
}

fn fmt_dms(v: [f64; 3], hemisphere: &str) -> String {
    let total = v[0] + v[1] / 60.0 + v[2] / 3600.0;
    let mut deg = total.floor();
    let rem_min = (total - deg) * 60.0;
    let mut min = rem_min.floor();
    let mut sec = ((rem_min - min) * 60.0 * 100.0).round() / 100.0;
    if sec >= 60.0 {
        sec = 0.0;
        min += 1.0;
    }
    if min >= 60.0 {
        min = 0.0;
        deg += 1.0;
    }
    format!("{}°{}'{:.2}\"{}", deg as i64, min as i64, sec, hemisphere)
}

fn read_exif_info(path: &Path) -> Option<ExifInfo> {
    let file = std::fs::File::open(path).ok()?;
    let mut reader = std::io::BufReader::new(file);
    // 部分手机照片 EXIF 有小瑕疵，允许尽量解析已读到部分
    let exif = exif::Reader::new()
        .continue_on_error(true)
        .read_from_container(&mut reader)
        .or_else(|e| e.distill_partial_result(|_| {}))
        .ok()?;
    let get = |tag: exif::Tag| exif.get_field(tag, exif::In::PRIMARY);
    let ascii = |tag: exif::Tag| get(tag).and_then(exif_field_ascii);
    let ratio = |tag: exif::Tag| get(tag).and_then(exif_field_rational);
    let uint = |tag: exif::Tag| get(tag).and_then(|f| f.value.get_uint(0));

    let mut rows: Vec<(String, String)> = Vec::new();

    // 设备
    let make = ascii(exif::Tag::Make);
    let model = ascii(exif::Tag::Model);
    let device = match (make, model) {
        (Some(mk), Some(md)) => {
            if md.to_lowercase().contains(&mk.to_lowercase()) {
                md
            } else {
                format!("{mk} {md}")
            }
        }
        (None, Some(md)) => md,
        (Some(mk), None) => mk,
        _ => String::new(),
    };
    if !device.is_empty() {
        rows.push(("设备".into(), device));
    }

    // 拍摄参数：光圈 · 快门 · ISO（有曝光补偿且非 0 时追加）
    let aperture = ratio(exif::Tag::FNumber)
        .or_else(|| ratio(exif::Tag::ApertureValue).map(|v| 2f64.powf(v / 2.0)));
    let exposure = ratio(exif::Tag::ExposureTime)
        .or_else(|| ratio(exif::Tag::ShutterSpeedValue).map(|v| 2f64.powf(-v)));
    let iso = uint(exif::Tag::PhotographicSensitivity);
    let bias = ratio(exif::Tag::ExposureBiasValue);
    let mut params: Vec<String> = Vec::new();
    if let Some(f) = aperture {
        if f > 0.0 && f.is_finite() {
            params.push(format!("f/{}", fmt_trim(f, 1)));
        }
    }
    if let Some(t) = exposure.and_then(fmt_exposure_time) {
        params.push(t);
    }
    if let Some(v) = iso {
        if v > 0 {
            params.push(format!("ISO {v}"));
        }
    }
    if let Some(e) = bias {
        if e.abs() > 0.001 {
            params.push(format!("EV {:+.1}", e));
        }
    }
    if !params.is_empty() {
        rows.push(("曝光".into(), params.join(" · ")));
    }

    // 焦距（含 35mm 等效）
    let focal = ratio(exif::Tag::FocalLength);
    let focal35 = uint(exif::Tag::FocalLengthIn35mmFilm);
    let focal_text = match (focal, focal35) {
        (Some(f), Some(e)) if f > 0.0 && e > 0 => {
            format!("{} mm（等效 {} mm）", fmt_trim(f, 2), e)
        }
        (Some(f), _) if f > 0.0 => format!("{} mm", fmt_trim(f, 2)),
        (_, Some(e)) if e > 0 => format!("等效 {} mm", e),
        _ => String::new(),
    };
    if !focal_text.is_empty() {
        rows.push(("焦距".into(), focal_text));
    }

    // GPS 坐标（度分秒 + 半球）
    let lat = get(exif::Tag::GPSLatitude).and_then(exif_field_dms);
    let lat_ref = ascii(exif::Tag::GPSLatitudeRef);
    let lon = get(exif::Tag::GPSLongitude).and_then(exif_field_dms);
    let lon_ref = ascii(exif::Tag::GPSLongitudeRef);
    if let (Some(lat), Some(lat_ref), Some(lon), Some(lon_ref)) = (lat, lat_ref, lon, lon_ref) {
        let all_zero = lat.iter().all(|x| *x == 0.0) && lon.iter().all(|x| *x == 0.0);
        if !all_zero {
            rows.push((
                "GPS".into(),
                format!("{} {}", fmt_dms(lat, &lat_ref), fmt_dms(lon, &lon_ref)),
            ));
        }
    }

    if rows.is_empty() {
        None
    } else {
        Some(ExifInfo { rows })
    }
}

// ---------------------------------------------------------------- 绘制：查看器

/// 华为图库 expand.rotate 是 EXIF orientation 枚举（实测值 1/3/6），不是角度。
fn rotate_label(v: &str) -> String {
    match v.trim() {
        "1" => "0°".into(),
        "2" => "0°（水平镜像）".into(),
        "3" => "180°".into(),
        "4" => "180°（垂直镜像）".into(),
        "5" => "90°（镜像）".into(),
        "6" => "90°".into(),
        "7" => "270°（镜像）".into(),
        "8" => "270°".into(),
        "" => "—".into(),
        other => format!("未知（{other}）"),
    }
}

fn wrapped_text(
    painter: &egui::Painter,
    text: &str,
    font: FontId,
    color: Color32,
    pos: Pos2,
    width: f32,
) -> f32 {
    let galley = painter.layout(text.to_string(), font, color, width);
    let h = galley.size().y;
    painter.galley(pos, galley, color);
    h
}

fn add_fmt(v: &serde_json::Value, key: &str) -> Option<String> {
    match v.get(key) {
        Some(serde_json::Value::String(s)) => Some(s.clone()),
        Some(serde_json::Value::Number(n)) => Some(n.to_string()),
        _ => None,
    }
}

impl App {
    fn draw_viewer(&mut self, ui: &mut egui::Ui, ctx: &Context, p: &Pal) {
        let full = ui.max_rect();
        // 全窗口沉浸式查看器：不沿用首页侧栏，图片舞台直接贴窗口左边缘
        ui.painter().rect_filled(full, 0.0, p.bg);
        let Some(mut idx) = self.viewer else { return };
        if self.items.is_empty() {
            self.viewer = None;
            return;
        }
        if idx >= self.items.len() {
            idx = self.items.len() - 1;
            self.viewer = Some(idx);
        }
        // 查看器内按键
        let (left, right, dkey) = ctx.input(|i| {
            (
                i.key_pressed(egui::Key::ArrowLeft),
                i.key_pressed(egui::Key::ArrowRight),
                i.key_pressed(egui::Key::D),
            )
        });
        let mut next_idx = idx;
        if left && idx > 0 {
            next_idx = idx - 1;
        }
        if right {
            if idx + 1 < self.items.len() {
                next_idx = idx + 1;
            } else if !self.load_done {
                self.request_more();
            }
        }
        if next_idx != idx {
            self.viewer = Some(next_idx);
            if let Some(f) = self.items.get(next_idx).cloned() {
                self.ensure_view(&f);
            }
            idx = next_idx;
        }
        let f = self.items[idx].clone();
        if dkey {
            self.enqueue_download(&f);
        }
        let meta = self.meta.get(&f.unique_id).cloned();

        // 通高右栏（真正的左右布局）：信息栏从窗口顶边通到底边，左分隔线贯穿整高；
        // 72px 顶栏只属于左侧舞台列。宽度上限按整窗算，保证舞台至少剩 420 宽。
        let min_panel_w = 280.0f32;
        let max_panel_w = (full.width() - 420.0).clamp(min_panel_w + 80.0, 640.0);
        let panel_w = self.viewer_panel_w.clamp(min_panel_w, max_panel_w);
        let panel_left = full.right() - panel_w;
        let panel = Rect::from_min_max(Pos2::new(panel_left, full.top()), full.max);
        let top = Rect::from_min_size(full.min, Vec2::new(panel_left, TOP_BAR_H));
        let stage = Rect::from_min_max(
            Pos2::new(full.left(), top.bottom()),
            Pos2::new(panel_left, full.bottom()),
        );
        let divider = Rect::from_min_max(
            Pos2::new(panel_left - 5.0, full.top()),
            Pos2::new(panel_left + 5.0, full.bottom()),
        );
        let divider_resp = ui
            .interact(divider, ui.id().with("viewer_panel_drag"), Sense::drag())
            .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
        if divider_resp.dragged() || divider_resp.drag_started() {
            if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                self.viewer_panel_w = (full.right() - pos.x).clamp(min_panel_w, max_panel_w);
            }
        }
        // 右栏通高 panel 底；先铺底再画窗口按钮，按钮落在白底之上不被盖住
        ui.painter().rect_filled(panel, 0.0, p.panel);
        let divider_active = divider_resp.hovered() || divider_resp.dragged();
        ui.painter().line_segment(
            [panel.left_top(), panel.left_bottom()],
            Stroke::new(
                if divider_active { 2.0 } else { 1.0 },
                if divider_active { p.accent } else { p.line },
            ),
        );
        // 顶栏底边只画到分隔线，止于通高右栏
        ui.painter().line_segment(
            [
                Pos2::new(full.left(), top.bottom()),
                Pos2::new(panel_left, top.bottom()),
            ],
            Stroke::new(1.0, p.line),
        );
        ui.painter().rect_filled(stage, 0.0, p.bg);
        let mid_y = top.top() + 40.0;
        // back：文字按钮，hover 浅底 / press 更深，热区含左右内边距
        let back_label = "‹ 返回图库";
        let back_w = ui
            .painter()
            .layout_no_wrap(back_label.to_string(), hei(12.5), p.sub)
            .size()
            .x;
        let back_rect = Rect::from_min_size(
            Pos2::new(full.left() + 22.0, mid_y - 14.0),
            Vec2::new(back_w + 16.0, 28.0),
        );
        let back_resp = ui
            .interact(back_rect, ui.id().with("v_back"), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if back_resp.hovered() || back_resp.is_pointer_button_down_on() {
            ui.painter().rect_filled(
                back_rect,
                6.0,
                if back_resp.is_pointer_button_down_on() {
                    p.line2
                } else {
                    p.panel2
                },
            );
        }
        let back_col = if back_resp.hovered() || back_resp.is_pointer_button_down_on() {
            p.text
        } else {
            p.sub
        };
        ui.painter().text(
            back_rect.center(),
            Align2::CENTER_CENTER,
            back_label,
            hei(12.5),
            back_col,
        );
        let crumb = format!("/  {}", self.view.title);
        let crumb_w = ui
            .painter()
            .layout_no_wrap(crumb.clone(), hei(12.5), p.sub)
            .size()
            .x;
        ui.painter().text(
            Pos2::new(back_rect.right() + 4.0, mid_y),
            Align2::LEFT_CENTER,
            crumb,
            hei(12.5),
            p.sub,
        );
        if back_resp.clicked() {
            self.viewer = None;
            return;
        }
        // 序号在舞台列顶栏居中
        ui.painter().text(
            Pos2::new(top.center().x, mid_y),
            Align2::CENTER_CENTER,
            format!("{} / {}", idx + 1, self.items.len()),
            mono(11.0),
            p.mute,
        );
        draw_window_buttons(ui, ctx, p, full);
        make_drag_region(
            ui,
            Rect::from_min_max(
                Pos2::new(back_rect.right() + crumb_w + 20.0, top.top() + 2.0),
                Pos2::new(panel_left - 8.0, top.top() + TOP_BAR_H - 2.0),
            ),
            "drag_viewer_title",
        );

        // 大图
        let tex = self
            .views_tex
            .get(&f.unique_id)
            .or_else(|| self.thumbs.get(&f.unique_id));
        if let Some(t) = tex {
            let avail = Rect::from_min_max(
                stage.left_top() + Vec2::new(44.0, 30.0),
                Pos2::new(stage.right() - 44.0, stage.bottom() - 30.0),
            );
            let ts = t.size_vec2();
            let scale = (avail.width() / ts.x.min(1.0) * 0.0 + 0.0);
            let _ = scale;
            let scale = (avail.width() / ts.x).min(avail.height() / ts.y);
            let size = ts * scale;
            let img_rect = Rect::from_center_size(avail.center(), size);
            ui.put(
                img_rect,
                egui::Image::new((t.id(), img_rect.size()))
                    .corner_radius(10.0)
                    .fit_to_exact_size(img_rect.size()),
            );
            // 浅色主题下照片容易和 bg 融在一起，统一加 1px 内描边
            ui.painter().rect_stroke(
                img_rect,
                10.0,
                Stroke::new(1.0, p.line),
                egui::StrokeKind::Inside,
            );
        } else {
            ui.painter().text(
                stage.center(),
                Align2::CENTER_CENTER,
                "正在加载预览…",
                hei(13.0),
                p.mute,
            );
            if self.view_failed.contains(&f.unique_id) {
                ui.painter().text(
                    stage.center() + Vec2::new(0.0, 26.0),
                    Align2::CENTER_CENTER,
                    "预览加载失败",
                    hei(12.0),
                    p.accent,
                );
            }
        }
        // 左右翻页
        let nav_y = stage.center().y;
        for (dir, x) in [
            (-1i32, stage.left() + 26.0),
            (1i32, stage.right() - 26.0 - 42.0),
        ] {
            let r = Rect::from_min_size(Pos2::new(x, nav_y - 32.0), Vec2::new(42.0, 64.0));
            let resp = ui.interact(r, ui.id().with(("v_nav", dir)), Sense::click());
            ui.painter().rect_filled(r, 10.0, p.panel);
            ui.painter()
                .rect_stroke(r, 10.0, Stroke::new(1.0, p.line), egui::StrokeKind::Inside);
            ui.painter().text(
                r.center(),
                Align2::CENTER_CENTER,
                if dir < 0 { "‹" } else { "›" },
                hei(26.0),
                if resp.hovered() { p.text } else { p.sub },
            );
            if resp.clicked() {
                if dir < 0 && idx > 0 {
                    self.viewer = Some(idx - 1);
                    if let Some(nf) = self.items.get(idx - 1).cloned() {
                        self.ensure_view(&nf);
                    }
                } else if dir > 0 && idx + 1 < self.items.len() {
                    self.viewer = Some(idx + 1);
                    if let Some(nf) = self.items.get(idx + 1).cloned() {
                        self.ensure_view(&nf);
                    }
                }
                return;
            }
        }
        // 信息栏
        let ix = panel.left() + 26.0;
        let iw = panel.width() - 52.0;

        // 底部按钮固定锚定面板底部；中间信息区可滚动（条目多或窗口矮时不压按钮）
        let folder_rect = Rect::from_min_size(
            Pos2::new(ix, panel.bottom() - 20.0 - 34.0),
            Vec2::new(iw, 34.0),
        );
        let dl_rect = Rect::from_min_size(
            Pos2::new(ix, folder_rect.top() - 8.0 - 36.0),
            Vec2::new(iw, 36.0),
        );
        let content_top = panel.top() + TOP_BAR_H + 22.0;
        let info_rect = Rect::from_min_max(
            Pos2::new(panel.left(), content_top),
            Pos2::new(panel.right(), dl_rect.top() - 12.0),
        );

        // ---- 信息区数据准备 ----
        let filename = meta
            .as_ref()
            .map(|m| m.file_name.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("文件 {}", short_name(&f.unique_id)));
        let flash_fn = self
            .copy_flash
            .as_ref()
            .map(|(k, t)| k == "文件名" && t.elapsed() < Duration::from_millis(1500))
            .unwrap_or(false);
        let fh = ui
            .painter()
            .layout(filename.clone(), kai(19.0), p.text, iw)
            .size()
            .y;
        let album_name = self
            .albums
            .iter()
            .find(|a| a.album_id == f.album_id)
            .map(display_album_name)
            .unwrap_or_default();
        let file_size = meta.as_ref().map(|m| m.size).unwrap_or(0);
        let expand = meta.as_ref().and_then(|m| m.expand.as_ref());
        let res = expand.and_then(|e| add_fmt(e, "resolution"));
        let rot = expand.and_then(|e| add_fmt(e, "rotate"));
        let (res_text, rot_text) = match (res, rot) {
            (Some(r), Some(t)) => (r, rotate_label(&t)),
            (Some(r), None) => (r, String::new()),
            _ => ("—".into(), String::new()),
        };
        let size_disp = if file_size > 0 {
            format!(
                "{:>10} B · {}",
                thousands(file_size),
                human_bytes(file_size)
            )
        } else {
            "—".into()
        };
        let res_disp = if rot_text.is_empty() {
            res_text
        } else {
            format!("{} · {}", res_text, rot_text)
        };
        let local_path = meta.as_ref().map(|m| {
            let name =
                crate::download::sanitize_file_name(&m.file_name, &m.file_type, &f.unique_id);
            self.library_dir().join(name)
        });
        let done_dl_path: Option<PathBuf> = self
            .downloads
            .iter()
            .find(|d| d.key == f.unique_id && d.status == DlStatus::Done)
            .and_then(|d| d.path.clone());
        let exists_local = local_path.as_ref().map(|p| p.exists()).unwrap_or(false);
        // 已下载到本地时主按钮改为「打开原图」：用系统默认程序打开本地文件，不再重复下载
        let open_path: Option<PathBuf> = done_dl_path
            .clone()
            .or_else(|| local_path.as_ref().filter(|p| p.exists()).cloned());
        // 只在原图已下载到本地时读取 EXIF（服务端预览图已被重编码并剥离 EXIF）
        let exif_rows: Vec<(String, String)> = if let Some(path) = open_path.as_ref() {
            let info = self
                .exif_cache
                .entry(path.clone())
                .or_insert_with(|| read_exif_info(path));
            info.as_ref().map(|i| i.rows.clone()).unwrap_or_default()
        } else {
            Vec::new()
        };
        let file_rows: Vec<(&str, String, String)> = vec![
            (
                "拍摄时间",
                fmt_time(f.create_time, true),
                fmt_time(f.create_time, true),
            ),
            (
                "类型",
                f.kind().label().to_string(),
                f.kind().label().to_string(),
            ),
            (
                "大小",
                size_disp.clone(),
                format!("{} 字节", thousands(file_size)),
            ),
            ("分辨率 / 旋转", res_disp.clone(), res_disp.clone()),
            ("所在相册", album_name.clone(), album_name.clone()),
        ];
        // 分组不设标题，只用空白间距区分
        let mut groups: Vec<Vec<(&str, String, String)>> = vec![file_rows];
        if !exif_rows.is_empty() {
            let er: Vec<(&str, String, String)> = exif_rows
                .iter()
                .map(|(k, v)| (k.as_str(), v.clone(), v.clone()))
                .collect();
            groups.push(er);
        }

        // 内容总高：文件名 + 副标题 + 分组（行 34 / 组间距 24）+ 状态行
        let mut content_h = fh + 4.0 + 26.0;
        for (gi, gr) in groups.iter().enumerate() {
            if gi > 0 {
                content_h += 24.0;
            }
            content_h += gr.len() as f32 * 34.0;
        }
        let max_scroll = (content_h - info_rect.height()).max(0.0);
        if self.viewer_scroll_id != f.unique_id {
            self.viewer_scroll_id = f.unique_id.clone();
            self.viewer_info_scroll = 0.0;
        }
        let pointer_over_info = ui
            .input(|i| i.pointer.hover_pos())
            .map(|pos| info_rect.contains(pos))
            .unwrap_or(false);
        if pointer_over_info && max_scroll > 0.0 {
            let delta = ui.input(|i| i.smooth_scroll_delta.y);
            if delta != 0.0 {
                self.viewer_info_scroll = (self.viewer_info_scroll - delta).clamp(0.0, max_scroll);
            }
        }
        self.viewer_info_scroll = self.viewer_info_scroll.clamp(0.0, max_scroll);
        let scroll = self.viewer_info_scroll;
        let mut y = content_top + 4.0 - scroll;
        let cp = ui.painter().with_clip_rect(info_rect);

        // 文件名（点击复制）
        wrapped_text(
            &cp,
            &filename,
            kai(19.0),
            if flash_fn { p.ok } else { p.text },
            Pos2::new(ix, y),
            iw,
        );
        let fn_rect = Rect::from_min_size(Pos2::new(ix, y), Vec2::new(iw, fh));
        if fn_rect.intersects(info_rect) {
            let fn_resp = ui
                .interact(fn_rect, ui.id().with("copy_filename_text"), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if fn_resp.hovered() {
                cp.rect_stroke(
                    fn_rect.expand(2.0),
                    4.0,
                    Stroke::new(1.0, rgba(p.accent.r(), p.accent.g(), p.accent.b(), 130)),
                    egui::StrokeKind::Inside,
                );
            }
            if fn_resp.clicked() {
                ui.ctx().copy_text(filename.clone());
                self.copy_flash = Some(("文件名".into(), Instant::now()));
                self.toast = Some((
                    format!("已复制文件名：{}", truncate_text(&filename, 36)),
                    Instant::now(),
                ));
            }
        }
        y += fh + 4.0;
        cp.text(
            Pos2::new(ix, y),
            Align2::LEFT_TOP,
            format!("{} · {}", album_name, f.kind().label()),
            mono(10.0),
            p.mute,
        );
        y += 26.0;

        // 分组行
        let mut row_copy: Option<(String, String)> = None;
        let mut ri = 0usize;
        for (gi, gr) in groups.iter().enumerate() {
            if gi > 0 {
                y += 24.0;
            }
            for (k, v, copy_v) in gr.iter() {
                let row_top = y;
                let row_rect = Rect::from_min_size(Pos2::new(ix, row_top), Vec2::new(iw, 34.0));
                let visible = row_rect.intersects(info_rect);
                let resp = if visible {
                    Some(
                        ui.interact(row_rect, ui.id().with(("copy_row", ri)), Sense::click())
                            .on_hover_cursor(egui::CursorIcon::PointingHand),
                    )
                } else {
                    None
                };
                let hovered = resp.as_ref().map(|r| r.hovered()).unwrap_or(false);
                let flashed = self
                    .copy_flash
                    .as_ref()
                    .map(|(fk, t)| fk == k && t.elapsed() < Duration::from_millis(1500))
                    .unwrap_or(false);
                if hovered {
                    cp.rect_filled(row_rect, 6.0, p.panel2);
                } else if flashed {
                    cp.rect_filled(row_rect, 6.0, p.accent_soft);
                }
                let ty = row_top + 11.0;
                let label_font = hei(12.0);
                let value_font = if k == &"大小"
                    || k == &"拍摄时间"
                    || k == &"曝光"
                    || k == &"焦距"
                    || k == &"GPS"
                {
                    mono(10.5)
                } else {
                    hei(12.0)
                };
                cp.text(
                    Pos2::new(ix + 2.0, ty),
                    Align2::LEFT_TOP,
                    *k,
                    label_font.clone(),
                    if flashed { p.ok } else { p.mute },
                );
                // 窄栏下值放不下时按实测宽度截断加省略号，不和标签相撞
                let label_w = cp
                    .layout_no_wrap(k.to_string(), label_font.clone(), p.mute)
                    .size()
                    .x;
                let value = fit_text(&cp, v, value_font.clone(), iw - label_w - 14.0);
                cp.text(
                    Pos2::new(ix + iw - 2.0, ty),
                    Align2::RIGHT_TOP,
                    value,
                    value_font,
                    if flashed {
                        p.ok
                    } else if hovered {
                        p.text
                    } else {
                        p.sub
                    },
                );
                if let Some(r) = resp {
                    if r.clicked() {
                        row_copy = Some((k.to_string(), copy_v.clone()));
                    }
                }
                y = row_top + 34.0;
                ri += 1;
            }
        }
        if let Some((field, val)) = row_copy {
            ui.ctx().copy_text(val);
            self.copy_flash = Some((field.clone(), Instant::now()));
            self.toast = Some((format!("已复制 {}", field), Instant::now()));
        }
        // 滚动条（内容超出时）
        if max_scroll > 0.0 {
            let track = Rect::from_min_max(
                Pos2::new(panel.right() - 8.0, info_rect.top() + 2.0),
                Pos2::new(panel.right() - 4.0, info_rect.bottom() - 2.0),
            );
            cp.rect_filled(track, 2.0, p.line);
            let frac = (info_rect.height() / content_h).clamp(0.0, 1.0);
            let thumb_h = (track.height() * frac).max(24.0);
            let t = (scroll / max_scroll).clamp(0.0, 1.0);
            let thumb_y = track.top() + (track.height() - thumb_h) * t;
            let thumb = Rect::from_min_size(
                Pos2::new(track.left(), thumb_y),
                Vec2::new(track.width(), thumb_h),
            );
            cp.rect_filled(thumb, 2.0, p.mute);
        }

        // 底部动作（唯一主按钮在这里）：已下载 → 打开原图；排队/下载中 → 禁用态显示进度；失败 → 重试下载
        let dl_item = self.downloads.iter().find(|d| d.key == f.unique_id);
        let in_progress = dl_item
            .map(|d| matches!(d.status, DlStatus::Queued | DlStatus::Downloading))
            .unwrap_or(false);
        if open_path.is_some() {
            if paint_button(
                ui,
                dl_rect,
                "打开原图",
                hei(12.0),
                p.accent,
                p.accent,
                Color32::from_rgb(0xff, 0xf3, 0xe9),
                "viewer_open_local",
            )
            .clicked()
            {
                if let Some(path) = open_path.as_ref() {
                    let _ = std::process::Command::new("xdg-open").arg(path).spawn();
                }
            }
        } else if in_progress {
            let it = dl_item.expect("in_progress implies item");
            if it.status == DlStatus::Queued {
                paint_disabled_button(
                    ui,
                    dl_rect,
                    "等待下载…",
                    hei(12.0),
                    p.panel2,
                    p.line,
                    p.mute,
                );
            } else if let Some(total) = it.total.filter(|t| *t > 0) {
                let pct = (it.done as f64 / total as f64).clamp(0.0, 1.0) as f32;
                let label = format!("下载中 {}%", (pct * 100.0).round() as u32);
                paint_progress_button(ui, dl_rect, &label, hei(12.0), pct, p);
            } else {
                paint_disabled_button(ui, dl_rect, "下载中…", hei(12.0), p.panel2, p.line, p.mute);
            }
        } else {
            let label = if dl_item
                .map(|d| d.status == DlStatus::Failed)
                .unwrap_or(false)
            {
                "重试下载"
            } else {
                "下载原图"
            };
            if paint_button(
                ui,
                dl_rect,
                label,
                hei(12.0),
                p.accent,
                p.accent,
                Color32::from_rgb(0xff, 0xf3, 0xe9),
                "viewer_download",
            )
            .clicked()
            {
                self.enqueue_download(&f);
            }
        }
        let folder_enabled = exists_local
            || done_dl_path
                .as_ref()
                .map(|p| p.parent().map(|x| x.exists()).unwrap_or(false))
                .unwrap_or(false);
        if folder_enabled {
            if paint_button(
                ui,
                folder_rect,
                "打开所在文件夹",
                hei(12.0),
                p.panel,
                p.line,
                p.sub,
                "viewer_folder",
            )
            .clicked()
            {
                if let Some(path) = open_path.as_ref() {
                    reveal_in_file_manager(path);
                } else {
                    let _ = std::process::Command::new("xdg-open")
                        .arg(self.library_dir())
                        .spawn();
                }
            }
        } else {
            paint_disabled_button(
                ui,
                folder_rect,
                "打开所在文件夹",
                hei(12.0),
                p.panel,
                p.line,
                p.dim,
            );
        }
    }
}

fn thousands(v: u64) -> String {
    let s = v.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out.chars().rev().collect()
}

fn dir_size(path: &Path) -> u64 {
    let mut total = 0u64;
    if let Ok(rd) = std::fs::read_dir(path) {
        for e in rd.flatten() {
            let p = e.path();
            if let Ok(md) = e.metadata() {
                if md.is_dir() {
                    total += dir_size(&p);
                } else {
                    total += md.len();
                }
            }
        }
    }
    total
}

impl App {
    fn draw_downloads_overlay(&mut self, ctx: &Context, p: &Pal) {
        let screen = ctx.viewport_rect();
        let mut close = false;
        let mut retry: Option<String> = None;
        let mut action_after = false;
        egui::Area::new(egui::Id::new("hwg_dl_area"))
            .order(egui::Order::Foreground)
            .fixed_pos(Pos2::ZERO)
            .show(ctx, |ui| {
                ui.set_min_size(screen.size());
                let full = Rect::from_min_size(Pos2::ZERO, screen.size());
                let back = ui.interact(full, ui.id().with("dl_backdrop"), Sense::click());
                ui.painter().rect_filled(full, 0.0, rgba(8, 6, 5, 128));
                let drawer =
                    Rect::from_min_max(Pos2::new(screen.right() - 424.0, screen.top()), screen.max);
                let _ = ui.interact(drawer, ui.id().with("dl_panel"), Sense::click());
                ui.painter().rect_filled(drawer, 0.0, p.panel);
                ui.painter().line_segment(
                    [drawer.left_top(), drawer.left_bottom()],
                    Stroke::new(1.0, p.line),
                );
                if back.clicked() {
                    close = true;
                }
                // header
                let hx = drawer.left() + 22.0;
                ui.painter().text(
                    Pos2::new(hx, drawer.top() + 20.0),
                    Align2::LEFT_TOP,
                    "下载队列",
                    kai(22.0),
                    p.text,
                );
                let active_n = self
                    .downloads
                    .iter()
                    .filter(|d| d.status == DlStatus::Downloading || d.status == DlStatus::Queued)
                    .count();
                ui.painter().text(
                    Pos2::new(hx, drawer.top() + 46.0),
                    Align2::LEFT_TOP,
                    format!("{active_n} ACTIVE · {} ITEMS", self.downloads.len()),
                    mono(9.0),
                    p.dim,
                );
                let close_rect = Rect::from_min_size(
                    Pos2::new(drawer.right() - 52.0, drawer.top() + 18.0),
                    Vec2::splat(30.0),
                );
                if paint_button(
                    ui,
                    close_rect,
                    "✕",
                    hei(12.0),
                    p.panel,
                    p.line,
                    p.sub,
                    "dl_close",
                )
                .clicked()
                {
                    close = true;
                }
                ui.painter().line_segment(
                    [
                        Pos2::new(drawer.left(), drawer.top() + 66.0),
                        Pos2::new(drawer.right(), drawer.top() + 66.0),
                    ],
                    Stroke::new(1.0, p.line),
                );
                // summary
                let queued_n = self
                    .downloads
                    .iter()
                    .filter(|d| d.status == DlStatus::Queued)
                    .count();
                let doing_n = self
                    .downloads
                    .iter()
                    .filter(|d| d.status == DlStatus::Downloading)
                    .count();
                let done_n = self
                    .downloads
                    .iter()
                    .filter(|d| d.status == DlStatus::Done)
                    .count();
                let fail_n = self
                    .downloads
                    .iter()
                    .filter(|d| d.status == DlStatus::Failed)
                    .count();
                let summary = format!(
                    "{doing_n} 个下载中   {queued_n} 个等待   {done_n} 个已完成   {fail_n} 个失败"
                );
                ui.painter().text(
                    Pos2::new(hx, drawer.top() + 82.0),
                    Align2::LEFT_TOP,
                    summary,
                    mono(10.0),
                    p.mute,
                );
                ui.painter().line_segment(
                    [
                        Pos2::new(drawer.left(), drawer.top() + 100.0),
                        Pos2::new(drawer.right(), drawer.top() + 100.0),
                    ],
                    Stroke::new(1.0, p.line),
                );
                // items
                let mut y = drawer.top() + 108.0;
                let list_bottom = drawer.bottom() - 78.0;
                for i in 0..self.downloads.len() {
                    if y + 66.0 > list_bottom {
                        break;
                    }
                    let d = self.downloads[i].clone();
                    let row = Rect::from_min_size(
                        Pos2::new(drawer.left() + 14.0, y),
                        Vec2::new(drawer.width() - 28.0, 60.0),
                    );
                    if d.status == DlStatus::Downloading || d.status == DlStatus::Queued {
                        ui.painter().rect_filled(
                            row,
                            9.0,
                            rgba(p.accent.r(), p.accent.g(), p.accent.b(), 18),
                        );
                    }
                    // thumb
                    let tr = Rect::from_min_size(
                        row.left_top() + Vec2::new(8.0, 7.0),
                        Vec2::splat(46.0),
                    );
                    if let Some(t) = self.thumbs.get(&d.unique_id) {
                        ui.put(
                            tr,
                            egui::Image::new((t.id(), tr.size()))
                                .corner_radius(7.0)
                                .fit_to_exact_size(tr.size()),
                        );
                    } else {
                        ui.painter().rect_filled(tr, 7.0, p.tile_bg);
                    }
                    let tx = tr.right() + 12.0;
                    ui.painter().text(
                        Pos2::new(tx, row.top() + 14.0),
                        Align2::LEFT_CENTER,
                        truncate_text(&d.title, 34),
                        hei(12.0),
                        p.text,
                    );
                    let (st_text, st_color, pct) = match d.status {
                        DlStatus::Queued => ("等待中".to_string(), p.mute, 0.0),
                        DlStatus::Downloading => {
                            let pct = d
                                .total
                                .map(|t| {
                                    if t > 0 {
                                        (d.done as f32 / t as f32).min(1.0)
                                    } else {
                                        0.0
                                    }
                                })
                                .unwrap_or(0.0);
                            (format!("下载中 · {:.0}%", pct * 100.0), p.accent, pct)
                        }
                        DlStatus::Done => ("已完成 · 校验通过".to_string(), p.ok, 1.0),
                        DlStatus::Failed => ("失败".to_string(), p.accent, 1.0),
                    };
                    ui.painter().text(
                        Pos2::new(row.right() - 10.0, row.top() + 14.0),
                        Align2::RIGHT_CENTER,
                        &st_text,
                        mono(9.5),
                        st_color,
                    );
                    let meta = match d.status {
                        DlStatus::Downloading => format!(
                            "{} / {}",
                            human_bytes(d.done),
                            d.total.map(human_bytes).unwrap_or_else(|| "?".into())
                        ),
                        DlStatus::Failed => truncate_text(d.error.as_deref().unwrap_or(""), 40),
                        _ => d.total.map(human_bytes).unwrap_or_default(),
                    };
                    ui.painter().text(
                        Pos2::new(tx, row.top() + 31.0),
                        Align2::LEFT_CENTER,
                        meta,
                        mono(9.0),
                        p.mute,
                    );
                    let bar = Rect::from_min_size(
                        Pos2::new(tx, row.bottom() - 13.0),
                        Vec2::new(row.right() - 10.0 - tx, 4.0),
                    );
                    ui.painter().rect_filled(bar, 2.0, p.line);
                    if pct > 0.0 {
                        let fill = Rect::from_min_size(
                            bar.left_top(),
                            Vec2::new(bar.width() * pct, bl(bar.height())),
                        );
                        ui.painter().rect_filled(
                            fill,
                            2.0,
                            if d.status == DlStatus::Done {
                                p.ok
                            } else {
                                p.accent
                            },
                        );
                    }
                    if d.status == DlStatus::Failed {
                        let retry_rect = Rect::from_min_size(
                            Pos2::new(row.right() - 64.0, row.top() + 24.0),
                            Vec2::new(50.0, 22.0),
                        );
                        if paint_button(
                            ui,
                            retry_rect,
                            "重试",
                            hei(10.5),
                            p.panel,
                            p.line,
                            p.accent_text,
                            ("dl_retry", i),
                        )
                        .clicked()
                        {
                            retry = Some(d.key.clone());
                        }
                    }
                    y += 64.0;
                }
                // footer
                ui.painter().line_segment(
                    [
                        Pos2::new(drawer.left(), drawer.bottom() - 70.0),
                        Pos2::new(drawer.right(), drawer.bottom() - 70.0),
                    ],
                    Stroke::new(1.0, p.line),
                );
                ui.painter().text(
                    Pos2::new(hx, drawer.bottom() - 54.0),
                    Align2::LEFT_CENTER,
                    "下载到本地图库后校验 size + sha256",
                    hei(11.0),
                    p.mute,
                );
                let open_rect = Rect::from_min_size(
                    Pos2::new(drawer.right() - 116.0, drawer.bottom() - 66.0),
                    Vec2::new(94.0, 26.0),
                );
                if paint_button(
                    ui,
                    open_rect,
                    "打开文件夹",
                    hei(11.0),
                    p.panel,
                    p.line,
                    p.sub,
                    "dl_open_folder",
                )
                .clicked()
                {
                    let dir = self.library_dir();
                    let _ = std::fs::create_dir_all(&dir);
                    let _ = std::process::Command::new("xdg-open").arg(dir).spawn();
                    action_after = true;
                }
                ui.painter().text(
                    Pos2::new(hx, drawer.bottom() - 28.0),
                    Align2::LEFT_CENTER,
                    format!(
                        "{} · 同时下载 {} 个（可在设置里调整）",
                        self.library_dir().display(),
                        self.config.download_concurrency
                    ),
                    mono(9.0),
                    p.dim,
                );
            });
        if let Some(k) = retry {
            if let Some(it) = self.downloads.iter_mut().find(|d| d.key == k) {
                it.status = DlStatus::Queued;
                it.error = None;
                it.done = 0;
                it.total = None;
            }
            self.pump_downloads();
        }
        if close || action_after {
            self.overlay = Overlay::None;
        }
    }
}

fn bl(v: f32) -> f32 {
    v.max(1.0)
}

impl App {
    fn draw_settings_overlay(&mut self, ctx: &Context, p: &Pal) {
        let screen = ctx.viewport_rect();
        let mut close = false;
        let mut do_relogin = false;
        let mut do_logout = false;
        let mut do_clear_cache = false;
        let mut open_dir = false;
        let cache_used = dir_size(&config::cache_dir());
        let cache_mb = (cache_used as f64 / 1024.0 / 1024.0).round() as u64;
        egui::Area::new(egui::Id::new("hwg_settings_area"))
            .order(egui::Order::Foreground)
            .fixed_pos(Pos2::ZERO)
            .show(ctx, |ui| {
                ui.set_min_size(screen.size());
                let full = Rect::from_min_size(Pos2::ZERO, screen.size());
                let back = ui.interact(full, ui.id().with("set_backdrop"), Sense::click());
                ui.painter().rect_filled(full, 0.0, rgba(8, 6, 5, 140));
                if back.clicked() {
                    close = true;
                }
                let modal = Rect::from_center_size(
                    screen.center() + Vec2::new(0.0, -8.0),
                    Vec2::new(760.0, 660.0),
                );
                let _ = ui.interact(modal, ui.id().with("set_panel"), Sense::click());
                ui.painter().rect_filled(modal, 14.0, p.panel);
                ui.painter().rect_stroke(
                    modal,
                    14.0,
                    Stroke::new(1.0, p.line),
                    egui::StrokeKind::Inside,
                );
                let mx = modal.left() + 28.0;
                let mw = modal.width() - 56.0;
                // header
                ui.painter().text(
                    Pos2::new(mx, modal.top() + 24.0),
                    Align2::LEFT_TOP,
                    "设置",
                    kai(26.0),
                    p.text,
                );
                ui.painter().text(
                    Pos2::new(mx, modal.top() + 56.0),
                    Align2::LEFT_TOP,
                    "HWGALLERY PREFERENCES",
                    mono(9.0),
                    p.dim,
                );
                let close_rect = Rect::from_min_size(
                    Pos2::new(modal.right() - 58.0, modal.top() + 22.0),
                    Vec2::splat(30.0),
                );
                if paint_button(
                    ui,
                    close_rect,
                    "✕",
                    hei(12.0),
                    p.panel,
                    p.line,
                    p.sub,
                    "set_close",
                )
                .clicked()
                {
                    close = true;
                }
                ui.painter().line_segment(
                    [
                        Pos2::new(modal.left(), modal.top() + 74.0),
                        Pos2::new(modal.right(), modal.top() + 74.0),
                    ],
                    Stroke::new(1.0, p.line),
                );
                let mut y = modal.top() + 92.0;
                let row_h = 76.0;
                // 外观
                ui.painter().text(
                    Pos2::new(mx, y),
                    Align2::LEFT_CENTER,
                    "外观",
                    mono(9.5),
                    p.dim,
                );
                y += 22.0;
                ui.painter().text(
                    Pos2::new(mx, y),
                    Align2::LEFT_CENTER,
                    "亮暗模式",
                    hei(13.5),
                    p.text,
                );
                ui.painter().text(
                    Pos2::new(mx, y + 22.0),
                    Align2::LEFT_CENTER,
                    "在这里选择亮暗模式（默认跟随系统）。",
                    hei(11.0),
                    p.mute,
                );
                let seg_w = 64.0;
                let total_w = seg_w * 3.0;
                let sx = modal.right() - 28.0 - total_w;
                let seg_rect =
                    Rect::from_min_size(Pos2::new(sx, y - 15.0), Vec2::new(total_w, 30.0));
                ui.painter().rect_filled(seg_rect, 8.0, p.bg);
                ui.painter().rect_stroke(
                    seg_rect,
                    8.0,
                    Stroke::new(1.0, p.line),
                    egui::StrokeKind::Inside,
                );
                for (i, (label, val)) in
                    [("跟随系统", "system"), ("浅色", "light"), ("深色", "dark")]
                        .iter()
                        .enumerate()
                {
                    let r = Rect::from_min_size(
                        Pos2::new(sx + seg_w * i as f32, y - 15.0),
                        Vec2::new(seg_w, 30.0),
                    );
                    let active = self.config.theme == *val;
                    let resp = ui.interact(r, ui.id().with(("theme_seg", i)), Sense::click());
                    if active {
                        ui.painter().rect_filled(r, 7.0, p.accent_soft);
                    }
                    ui.painter().text(
                        r.center(),
                        Align2::CENTER_CENTER,
                        *label,
                        hei(11.5),
                        if active { p.accent_text } else { p.sub },
                    );
                    if resp.clicked() {
                        self.config.theme = (*val).to_string();
                        self.dark = config::resolve_dark(&self.config.theme);
                        let _ = self.config.save();
                    }
                }
                y += row_h - 8.0;
                ui.painter().line_segment(
                    [Pos2::new(mx, y), Pos2::new(mx + mw, y)],
                    Stroke::new(1.0, p.line),
                );
                y += 20.0;
                // 本地图库
                ui.painter().text(
                    Pos2::new(mx, y),
                    Align2::LEFT_CENTER,
                    "本地图库",
                    mono(9.5),
                    p.dim,
                );
                y += 22.0;
                ui.painter().text(
                    Pos2::new(mx, y),
                    Align2::LEFT_CENTER,
                    "下载目录",
                    hei(13.5),
                    p.text,
                );
                ui.painter().text(
                    Pos2::new(mx, y + 22.0),
                    Align2::LEFT_CENTER,
                    "下载的原始文件都保存到这里，不放在 Downloads；不会自动全量同步。",
                    hei(11.0),
                    p.mute,
                );
                let path_rect = Rect::from_min_size(
                    Pos2::new(modal.right() - 28.0 - 360.0, y - 15.0),
                    Vec2::new(250.0, 30.0),
                );
                ui.painter().rect_filled(path_rect, 8.0, p.bg);
                ui.painter().rect_stroke(
                    path_rect,
                    8.0,
                    Stroke::new(1.0, p.line),
                    egui::StrokeKind::Inside,
                );
                let _ = ui.put(
                    path_rect.shrink2(Vec2::new(8.0, 4.0)),
                    egui::TextEdit::singleline(&mut self.settings_dir)
                        .frame(egui::Frame::NONE)
                        .font(mono(10.5))
                        .text_color(p.sub),
                );
                let open_btn = Rect::from_min_size(
                    Pos2::new(path_rect.right() + 8.0, y - 15.0),
                    Vec2::new(48.0, 30.0),
                );
                let change_btn = Rect::from_min_size(
                    Pos2::new(open_btn.right() + 8.0, y - 15.0),
                    Vec2::new(54.0, 30.0),
                );
                if paint_button(
                    ui,
                    open_btn,
                    "打开",
                    hei(11.0),
                    p.panel,
                    p.line,
                    p.sub,
                    "set_open_dir",
                )
                .clicked()
                {
                    open_dir = true;
                }
                if paint_button(
                    ui,
                    change_btn,
                    "完成",
                    hei(11.0),
                    p.panel,
                    p.line,
                    p.sub,
                    "set_apply_dir",
                )
                .clicked()
                {
                    close = true;
                }
                y += row_h - 8.0;
                ui.painter().line_segment(
                    [Pos2::new(mx, y), Pos2::new(mx + mw, y)],
                    Stroke::new(1.0, p.line),
                );
                y += 20.0;
                // 缓存
                ui.painter().text(
                    Pos2::new(mx, y),
                    Align2::LEFT_CENTER,
                    "缓存",
                    mono(9.5),
                    p.dim,
                );
                y += 22.0;
                ui.painter().text(
                    Pos2::new(mx, y),
                    Align2::LEFT_CENTER,
                    "缩略图缓存上限",
                    hei(13.5),
                    p.text,
                );
                ui.painter().text(
                    Pos2::new(mx, y + 22.0),
                    Align2::LEFT_CENTER,
                    format!(
                        "当前占用 {} MiB；超出后按最久未用清理，删缓存不影响云端。",
                        cache_mb
                    ),
                    hei(11.0),
                    p.mute,
                );
                let cache_opts = [1024u64, 2048, 4096];
                let cw = 58.0;
                let cx = modal.right() - 28.0 - cw * 3.0 - 92.0 - 8.0;
                let cache_rect =
                    Rect::from_min_size(Pos2::new(cx, y - 15.0), Vec2::new(cw * 3.0, 30.0));
                ui.painter().rect_filled(cache_rect, 8.0, p.bg);
                ui.painter().rect_stroke(
                    cache_rect,
                    8.0,
                    Stroke::new(1.0, p.line),
                    egui::StrokeKind::Inside,
                );
                for (i, mb) in cache_opts.iter().enumerate() {
                    let r = Rect::from_min_size(
                        Pos2::new(cx + cw * i as f32, y - 15.0),
                        Vec2::new(cw, 30.0),
                    );
                    let active = self.config.cache_limit_mb == *mb;
                    let resp = ui.interact(r, ui.id().with(("cache_seg", i)), Sense::click());
                    if active {
                        ui.painter().rect_filled(r, 7.0, p.accent_soft);
                    }
                    ui.painter().text(
                        r.center(),
                        Align2::CENTER_CENTER,
                        format!("{} GB", mb / 1024),
                        mono(9.5),
                        if active { p.accent_text } else { p.sub },
                    );
                    if resp.clicked() {
                        self.config.cache_limit_mb = *mb;
                        let _ = self.config.save();
                    }
                }
                let clear_rect = Rect::from_min_size(
                    Pos2::new(cache_rect.right() + 8.0, y - 15.0),
                    Vec2::new(84.0, 30.0),
                );
                if paint_button(
                    ui,
                    clear_rect,
                    "清理缓存",
                    hei(11.0),
                    p.panel,
                    p.line,
                    p.sub,
                    "set_clear_cache",
                )
                .clicked()
                {
                    do_clear_cache = true;
                }
                y += row_h - 8.0;
                ui.painter().line_segment(
                    [Pos2::new(mx, y), Pos2::new(mx + mw, y)],
                    Stroke::new(1.0, p.line),
                );
                y += 20.0;
                // 下载
                ui.painter().text(
                    Pos2::new(mx, y),
                    Align2::LEFT_CENTER,
                    "下载",
                    mono(9.5),
                    p.dim,
                );
                y += 22.0;
                ui.painter().text(
                    Pos2::new(mx, y),
                    Align2::LEFT_CENTER,
                    "同时下载数",
                    hei(13.5),
                    p.text,
                );
                ui.painter().text(
                    Pos2::new(mx, y + 22.0),
                    Align2::LEFT_CENTER,
                    "默认 2 个并发；每个文件下载完后校验 size + sha256。",
                    hei(11.0),
                    p.mute,
                );
                let con_w = 36.0;
                let conx = modal.right() - 28.0 - con_w * 4.0;
                let con_rect =
                    Rect::from_min_size(Pos2::new(conx, y - 15.0), Vec2::new(con_w * 4.0, 30.0));
                ui.painter().rect_filled(con_rect, 8.0, p.bg);
                ui.painter().rect_stroke(
                    con_rect,
                    8.0,
                    Stroke::new(1.0, p.line),
                    egui::StrokeKind::Inside,
                );
                for i in 0..4usize {
                    let n = i + 1;
                    let r = Rect::from_min_size(
                        Pos2::new(conx + con_w * i as f32, y - 15.0),
                        Vec2::new(con_w, 30.0),
                    );
                    let active = self.config.download_concurrency == n;
                    let resp = ui.interact(r, ui.id().with(("con_seg", i)), Sense::click());
                    if active {
                        ui.painter().rect_filled(r, 7.0, p.accent_soft);
                    }
                    ui.painter().text(
                        r.center(),
                        Align2::CENTER_CENTER,
                        format!("{n}"),
                        mono(10.0),
                        if active { p.accent_text } else { p.sub },
                    );
                    if resp.clicked() {
                        self.config.download_concurrency = n;
                        let _ = self.config.save();
                    }
                }
                y += row_h - 8.0;
                ui.painter().line_segment(
                    [Pos2::new(mx, y), Pos2::new(mx + mw, y)],
                    Stroke::new(1.0, p.line),
                );
                y += 20.0;
                // 会话
                ui.painter().text(
                    Pos2::new(mx, y),
                    Align2::LEFT_CENTER,
                    "会话",
                    mono(9.5),
                    p.dim,
                );
                y += 24.0;
                let (dot, stxt) = if self.session_problem.is_some() {
                    (p.accent, "会话已过期 · 需要重新登录")
                } else if self.login_waiting {
                    (p.accent, "等待浏览器完成登录…")
                } else {
                    (p.ok, "已登录 · 设备受信任（loginSecLevel=2）")
                };
                ui.painter().circle_filled(Pos2::new(mx + 3.0, y), 3.0, dot);
                ui.painter().text(
                    Pos2::new(mx + 14.0, y),
                    Align2::LEFT_CENTER,
                    stxt,
                    hei(13.0),
                    p.text,
                );
                ui.painter().text(
                    Pos2::new(mx, y + 22.0),
                    Align2::LEFT_CENTER,
                    "每 ~300 秒自动心跳保活；会话文件权限 0600。",
                    hei(11.0),
                    p.mute,
                );
                let relog_rect = Rect::from_min_size(
                    Pos2::new(modal.right() - 28.0 - 200.0, y - 16.0),
                    Vec2::new(90.0, 32.0),
                );
                let logout_rect = Rect::from_min_size(
                    Pos2::new(relog_rect.right() + 8.0, y - 16.0),
                    Vec2::new(102.0, 32.0),
                );
                if paint_button(
                    ui,
                    relog_rect,
                    "重新登录",
                    hei(11.5),
                    p.panel,
                    p.line,
                    p.sub,
                    "set_relogin",
                )
                .clicked()
                {
                    do_relogin = true;
                }
                if paint_button(
                    ui,
                    logout_rect,
                    "退出本地会话",
                    hei(11.5),
                    p.panel,
                    rgba(p.accent.r(), p.accent.g(), p.accent.b(), 100),
                    p.accent_text,
                    "set_logout",
                )
                .clicked()
                {
                    do_logout = true;
                }
                // footer
                ui.painter().line_segment(
                    [
                        Pos2::new(modal.left(), modal.bottom() - 58.0),
                        Pos2::new(modal.right(), modal.bottom() - 58.0),
                    ],
                    Stroke::new(1.0, p.line),
                );
                ui.painter().text(
                    Pos2::new(mx, modal.bottom() - 30.0),
                    Align2::LEFT_CENTER,
                    "hwgallery 0.1.0 · 非官方只读客户端 · 不包含上传/删除/移动/收藏写入",
                    mono(9.0),
                    p.dim,
                );
                let done_rect = Rect::from_min_size(
                    Pos2::new(modal.right() - 28.0 - 72.0, modal.bottom() - 46.0),
                    Vec2::new(72.0, 32.0),
                );
                if paint_button(
                    ui,
                    done_rect,
                    "完成",
                    hei(11.5),
                    p.accent,
                    p.accent,
                    Color32::from_rgb(0xff, 0xf3, 0xe9),
                    "set_done",
                )
                .clicked()
                {
                    close = true;
                }
            });
        if do_relogin {
            self.overlay = Overlay::None;
            self.retry_login();
        }
        if do_logout {
            let _ = std::fs::remove_file(&self.session_path);
            self.albums.clear();
            self.stat = None;
            self.items.clear();
            self.meta.clear();
            self.session_problem = None;
            self.screen = Screen::Login;
            self.overlay = Overlay::None;
            self.viewer = None;
        }
        if do_clear_cache {
            let _ = std::fs::remove_dir_all(config::cache_dir().join("thumbs"));
            let _ = std::fs::remove_dir_all(config::cache_dir().join("views"));
            self.thumbs.clear();
            self.thumb_order.clear();
            self.views_tex.clear();
            self.thumb_requested.clear();
            self.view_requested.clear();
            self.thumb_failed.clear();
            self.view_failed.clear();
            self.url_requested.clear();
            self.view_url_requested.clear();
        }
        if open_dir {
            let _ = std::process::Command::new("xdg-open")
                .arg(&self.settings_dir)
                .spawn();
        }
        if close {
            let trimmed = self.settings_dir.trim().to_string();
            if trimmed.is_empty() {
                self.settings_err = Some("下载目录不能为空".into());
            } else if self.config.library_dir != trimmed {
                self.config.library_dir = trimmed;
                let _ = self.config.save();
            }
            self.overlay = Overlay::None;
        }
    }

    fn draw_login(&mut self, ui: &mut egui::Ui, ctx: &Context, p: &Pal) {
        let full = ui.max_rect();
        ui.painter().rect_filled(full, 0.0, p.bg);
        let win_rect = window_buttons_rect(full);
        draw_window_buttons(ui, ctx, p, full);
        make_drag_region(
            ui,
            Rect::from_min_max(
                Pos2::new(full.left() + 10.0, full.top() + 2.0),
                Pos2::new(win_rect.left() - 10.0, full.top() + TOP_BAR_H - 6.0),
            ),
            "drag_login_title",
        );
        let cx = full.center().x;
        // brand
        let by = full.top() + 150.0;
        let seal = Rect::from_center_size(Pos2::new(cx - 74.0, by), Vec2::splat(42.0));
        ui.painter().rect_filled(seal, 10.0, p.accent);
        ui.painter().text(
            seal.center(),
            Align2::CENTER_CENTER,
            "云",
            kai(27.0),
            Color32::from_rgb(0x1b, 0x11, 0x0e),
        );
        ui.painter().text(
            Pos2::new(seal.right() + 13.0, by - 4.0),
            Align2::LEFT_CENTER,
            "云图库",
            kai(32.0),
            p.text,
        );
        ui.painter().text(
            Pos2::new(seal.right() + 13.0, by + 22.0),
            Align2::LEFT_CENTER,
            "HUAWEI CLOUD GALLERY",
            mono(8.0),
            p.dim,
        );

        let card = Rect::from_center_size(
            Pos2::new(cx, full.center().y + 40.0),
            Vec2::new(520.0, 450.0),
        );
        ui.painter().rect_filled(card, 16.0, p.panel);
        ui.painter().rect_stroke(
            card,
            16.0,
            Stroke::new(1.0, p.line),
            egui::StrokeKind::Inside,
        );
        let x = card.left() + 34.0;
        let w = card.width() - 68.0;
        let mut y = card.top() + 32.0;
        ui.painter().text(
            Pos2::new(x, y),
            Align2::LEFT_TOP,
            "连接你的华为云图库",
            kai(25.0),
            p.text,
        );
        y += 42.0;
        let lead = "点击下面的按钮，会弹出一个临时浏览器窗口并打开华为账号登录页。登录（含新设备验证）完成后，窗口会自动关闭，会话只保存在这台电脑上。";
        let h = wrapped_text(ui.painter(), lead, hei(12.5), p.sub, Pos2::new(x, y), w);
        y += h + 20.0;
        let steps = [
            ("1", "弹出浏览器登录", "在窗口里完成华为账号登录"),
            ("2", "完成设备验证", "如需短信/邮箱验证，按浏览器提示操作"),
            ("3", "开始浏览", "回到这里只读浏览、查看与下载原图"),
        ];
        for (n, title, desc) in steps {
            let c = Pos2::new(x + 10.0, y + 10.0);
            ui.painter()
                .circle_stroke(c, 10.0, Stroke::new(1.0, p.line));
            ui.painter()
                .text(c, Align2::CENTER_CENTER, n, mono(9.0), p.accent);
            ui.painter().text(
                Pos2::new(x + 30.0, y + 10.0),
                Align2::LEFT_CENTER,
                format!("{title}　{desc}"),
                hei(12.5),
                p.sub,
            );
            y += 28.0;
        }
        y += 14.0;
        let btn_rect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, 44.0));
        let label = if self.login_waiting {
            "等待浏览器完成登录…"
        } else {
            "打开浏览器登录"
        };
        let btn_resp = paint_button(
            ui,
            btn_rect,
            label,
            hei(13.0),
            if self.login_waiting {
                p.panel2
            } else {
                p.accent
            },
            if self.login_waiting { p.line } else { p.accent },
            if self.login_waiting {
                p.mute
            } else {
                Color32::from_rgb(0xff, 0xf3, 0xe9)
            },
            "login_btn",
        );
        if btn_resp.clicked() && !self.login_waiting {
            self.retry_login();
        }
        y += 58.0;
        if let Some(err) = &self.login_error {
            let eh = wrapped_text(
                ui.painter(),
                &format!("登录失败：{err}"),
                hei(11.0),
                p.accent,
                Pos2::new(x, y),
                w,
            );
            y += eh + 6.0;
        }
        let note = "不保存账号密码 · 会话文件权限 0600 · 不读取你的主浏览器 profile。只读浏览，不会上传、删除或移动任何照片。";
        wrapped_text(ui.painter(), note, hei(10.5), p.dim, Pos2::new(x, y), w);

        // footer
        ui.painter().line_segment(
            [
                Pos2::new(full.left() + 34.0, full.bottom() - 46.0),
                Pos2::new(full.right() - 34.0, full.bottom() - 46.0),
            ],
            Stroke::new(1.0, p.line),
        );
        let dot = if self.login_waiting { p.accent } else { p.dim };
        ui.painter().circle_filled(
            Pos2::new(full.left() + 42.0, full.bottom() - 24.0),
            3.0,
            dot,
        );
        ui.painter().text(
            Pos2::new(full.left() + 52.0, full.bottom() - 24.0),
            Align2::LEFT_CENTER,
            if self.login_waiting {
                "等待登录"
            } else {
                "等待登录"
            },
            hei(10.5),
            p.mute,
        );
        ui.painter().text(
            Pos2::new(full.right() - 34.0, full.bottom() - 24.0),
            Align2::RIGHT_CENTER,
            "hwgallery 0.1.0 · 个人自用非官方客户端",
            mono(9.0),
            p.dim,
        );
        let _ = &mut y;
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.handle_events();
        if self.last_cache_sweep.elapsed() > Duration::from_secs(60) {
            self.last_cache_sweep = Instant::now();
            let limit = self.config.cache_limit_mb.saturating_mul(1024 * 1024);
            thread::spawn(move || enforce_cache_limit(limit));
        }
        let p = palette(self.dark);
        apply_style(&ctx, self.dark, &p);

        // 全局按键
        let (ctrl_f, ctrl_comma, esc) = ctx.input(|i| {
            (
                i.modifiers.ctrl && i.key_pressed(egui::Key::F),
                i.modifiers.ctrl && i.key_pressed(egui::Key::Comma),
                i.key_pressed(egui::Key::Escape),
            )
        });
        if ctrl_comma {
            self.overlay = Overlay::Settings;
            self.settings_dir = self.config.library_dir.clone();
        }
        if esc {
            if self.overlay != Overlay::None {
                self.overlay = Overlay::None;
            } else if self.viewer.is_some() {
                self.viewer = None;
            } else if !self.search.is_empty() {
                self.search.clear();
                self.layout = None;
            }
        }
        if ctrl_f && self.viewer.is_none() && self.overlay == Overlay::None {
            ctx.memory_mut(|m| m.request_focus(egui::Id::new("hwg_search")));
        }

        ui.set_clip_rect(ui.max_rect());
        let full = ui.max_rect();
        draw_window_edges(ui, full);
        ui.painter().rect_filled(full, 0.0, p.bg);
        if matches!(self.screen, Screen::Login) {
            self.draw_login(ui, &ctx, &p);
        } else if self.viewer.is_some() {
            self.draw_viewer(ui, &ctx, &p);
        } else {
            self.draw_main(ui, &p);
        }

        match self.overlay {
            Overlay::Downloads => self.draw_downloads_overlay(&ctx, &p),
            Overlay::Settings => self.draw_settings_overlay(&ctx, &p),
            Overlay::None => {}
        }

        if let Some((msg, when)) = self.toast.clone() {
            if when.elapsed() > Duration::from_secs(4) {
                self.toast = None;
            } else {
                let screen = ctx.viewport_rect();
                let painter = ctx.layer_painter(egui::LayerId::new(
                    egui::Order::Tooltip,
                    egui::Id::new("hwg_toast_layer"),
                ));
                // 宽度按实测文本算，不按字符数粗估
                let galley = painter.layout_no_wrap(truncate_text(&msg, 54), hei(12.0), p.text);
                let width = (galley.size().x + 40.0).clamp(240.0, 560.0);
                // 顶部居中，放在 72px 顶栏之下，不压窗口按钮/查看器顶栏
                let rect = Rect::from_min_size(
                    Pos2::new(
                        screen.center().x - width * 0.5,
                        screen.top() + TOP_BAR_H + 12.0,
                    ),
                    Vec2::new(width, 36.0),
                );
                painter.rect_filled(rect, 9.0, p.panel);
                painter.rect_stroke(
                    rect,
                    9.0,
                    Stroke::new(1.0, rgba(p.accent.r(), p.accent.g(), p.accent.b(), 140)),
                    egui::StrokeKind::Inside,
                );
                painter.galley(
                    Pos2::new(
                        rect.center().x - galley.size().x * 0.5,
                        rect.center().y - galley.size().y * 0.5,
                    ),
                    galley,
                    p.text,
                );
            }
        }

        let active = self.connecting
            || self
                .copy_flash
                .as_ref()
                .map(|(_, t)| t.elapsed() < Duration::from_millis(1700))
                .unwrap_or(false)
            || self.loading_page
            || self.login_waiting
            || !self.thumb_requested.is_empty()
            || !self.view_requested.is_empty()
            || !self.download_active.is_empty();
        ctx.request_repaint_after(if active {
            Duration::from_millis(140)
        } else {
            Duration::from_millis(600)
        });
    }
}

pub fn run() -> anyhow::Result<()> {
    let size = std::env::var("HWGALLERY_GUI_SIZE")
        .ok()
        .and_then(|v| {
            let (w, h) = v.split_once('x')?;
            Some([w.trim().parse::<f32>().ok()?, h.trim().parse::<f32>().ok()?])
        })
        .unwrap_or([1440.0, 900.0]);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size(size)
            .with_min_inner_size([1080.0, 720.0])
            .with_app_id("hwgallery")
            .with_icon(app_icon())
            .with_decorations(false)
            .with_title("云图库"),
        ..Default::default()
    };
    eframe::run_native(
        "hwgallery",
        options,
        Box::new(|cc| Ok(Box::new(App::new(cc)))),
    )
    .map_err(|e| anyhow::anyhow!("GUI 启动失败：{e}"))
}

/// 应用图标（256px）：墨色圆角方 + 米白相片卡（远山、太阳）+ 朱砂播放徽标。
fn app_icon() -> egui::IconData {
    let png = include_bytes!("../assets/icons/hicolor/256x256/apps/hwgallery.png");
    match image::load_from_memory(png) {
        Ok(img) => {
            let rgba = img.to_rgba8();
            let (width, height) = rgba.dimensions();
            egui::IconData {
                rgba: rgba.into_raw(),
                width,
                height,
            }
        }
        Err(_) => egui::IconData {
            rgba: vec![0, 0, 0, 0],
            width: 1,
            height: 1,
        },
    }
}

#[cfg(test)]
mod exif_tests {
    use super::*;

    #[test]
    fn exif_exposure_time_text() {
        assert_eq!(fmt_exposure_time(0.03).as_deref(), Some("1/33 s"));
        assert_eq!(fmt_exposure_time(0.5).as_deref(), Some("1/2 s"));
        assert_eq!(fmt_exposure_time(2.0).as_deref(), Some("2 s"));
        assert_eq!(fmt_exposure_time(0.0), None);
    }

    #[test]
    fn exif_gps_dms_text() {
        assert_eq!(fmt_dms([39.0, 54.0, 15.0], "N"), "39°54'15.00\"N");
        assert_eq!(fmt_dms([116.0, 23.0, 59.999], "E"), "116°24'0.00\"E");
    }

    #[test]
    fn exif_number_trim() {
        assert_eq!(fmt_trim(2.2, 1), "2.2");
        assert_eq!(fmt_trim(2.0, 1), "2");
        assert_eq!(fmt_trim(1.68, 2), "1.68");
    }

    /// 缓存文件存的是已转正后的 JPEG；从缓存加载时不能按 rotate 再转一次。
    #[test]
    fn cached_image_is_not_rotated_twice() {
        let dir = std::env::temp_dir().join(format!("hwgallery-rot-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t_360_r3.bin");
        let img = image::RgbImage::from_fn(2, 1, |x, _| {
            if x == 0 {
                image::Rgb([255, 0, 0])
            } else {
                image::Rgb([0, 0, 255])
            }
        });
        let mut f = std::fs::File::create(&path).unwrap();
        image::DynamicImage::ImageRgb8(img)
            .write_to(&mut f, image::ImageFormat::Jpeg)
            .unwrap();
        drop(f);
        let http = reqwest::blocking::Client::new();
        let job = ImgJob {
            kind: ImgKind::Thumb,
            id: "t".into(),
            url: None,
            cache_path: path.clone(),
            rotate: 3,
            video: false,
        };
        let out = load_image(&http, &job).unwrap();
        assert_eq!((out.w, out.h), (2, 1));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
