//! 华为云图库的数据模型与语义映射。
//!
//! 语义来自 2026-12-16 的只读实测（见 docs/research.md）：
//! - `getSimpleFile` 请求参数 `type` 是虚拟相册选择：1 所有照片、2 所有视频、3 我的收藏、4 回收站；
//!   指定具体 `albumId` 时 `type` 会被忽略。
//! - 返回项的 `fileType`：1 照片、4 视频、5 动态照片、9 HEIC 照片。

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

fn de_str<'de, D>(d: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    let v = Value::deserialize(d)?;
    Ok(match v {
        Value::Null => String::new(),
        Value::String(s) => s,
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        other => other.to_string(),
    })
}

fn de_i64<'de, D>(d: D) -> Result<i64, D::Error>
where
    D: Deserializer<'de>,
{
    let v = Value::deserialize(d)?;
    Ok(match v {
        Value::Null => 0,
        Value::Number(n) => n
            .as_i64()
            .or_else(|| n.as_f64().map(|f| f as i64))
            .unwrap_or(0),
        Value::Bool(b) => i64::from(b),
        Value::String(s) => s.trim().parse().unwrap_or(0),
        _ => 0,
    })
}

fn de_u64<'de, D>(d: D) -> Result<u64, D::Error>
where
    D: Deserializer<'de>,
{
    let v = Value::deserialize(d)?;
    Ok(match v {
        Value::Null => 0,
        Value::Number(n) => n
            .as_u64()
            .or_else(|| n.as_f64().map(|f| f as u64))
            .unwrap_or(0),
        Value::Bool(b) => u64::from(b),
        Value::String(s) => s.trim().parse().unwrap_or(0),
        _ => 0,
    })
}

/// `getSimpleFile` 返回的文件 stub（fileName 为空，需要 queryCloudFileName 补齐）。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileStub {
    #[serde(default, deserialize_with = "de_str")]
    pub unique_id: String,
    #[serde(default, deserialize_with = "de_str")]
    pub album_id: String,
    #[serde(default, deserialize_with = "de_i64")]
    pub create_time: i64,
    #[serde(default, deserialize_with = "de_str")]
    pub file_type: String,
    #[serde(default, deserialize_with = "de_i64")]
    pub is_cover: i64,
    #[serde(default, deserialize_with = "de_i64")]
    pub is_fav: i64,
    #[serde(default, deserialize_with = "de_str")]
    pub recycle_time: String,
    #[serde(default, deserialize_with = "de_str")]
    pub uid: String,
    #[serde(default, deserialize_with = "de_str")]
    pub file_name: String,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, Value>,
}

impl FileStub {
    pub fn from_value(v: &Value) -> Self {
        serde_json::from_value(v.clone()).unwrap_or_default()
    }
    pub fn kind(&self) -> MediaKind {
        MediaKind::from_file_type(&self.file_type)
    }
    pub fn is_favorite(&self) -> bool {
        self.is_fav != 0
    }
    pub fn in_recycle(&self) -> bool {
        !self.recycle_time.trim().is_empty()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Album {
    #[serde(default, deserialize_with = "de_str")]
    pub album_id: String,
    #[serde(default, deserialize_with = "de_str")]
    pub album_name: String,
    #[serde(default, deserialize_with = "de_u64")]
    pub photo_num: u64,
    #[serde(default, deserialize_with = "de_i64")]
    pub create_time: i64,
    #[serde(default, deserialize_with = "de_str")]
    pub album_version: String,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, Value>,
}

impl Album {
    pub fn from_value(v: &Value) -> Self {
        serde_json::from_value(v.clone()).unwrap_or_default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaKind {
    Photo,
    Video,
    LivePhoto,
    Heic,
    Unknown,
}

impl MediaKind {
    pub fn from_file_type(t: &str) -> Self {
        match t {
            "1" => MediaKind::Photo,
            "4" => MediaKind::Video,
            "5" => MediaKind::LivePhoto,
            "9" => MediaKind::Heic,
            _ => MediaKind::Unknown,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            MediaKind::Photo => "照片",
            MediaKind::Video => "视频",
            MediaKind::LivePhoto => "动态照片",
            MediaKind::Heic => "HEIC",
            MediaKind::Unknown => "未知",
        }
    }
    pub fn is_video(self) -> bool {
        matches!(self, MediaKind::Video)
    }
    /// 服务端是 HEIC 原图时用 .heic；照片/动态照片用 .jpg；视频用 .mp4。
    pub fn default_ext(self) -> &'static str {
        match self {
            MediaKind::Video => "mp4",
            MediaKind::Heic => "heic",
            MediaKind::Photo | MediaKind::LivePhoto | MediaKind::Unknown => "jpg",
        }
    }
}

/// 虚拟相册（`getSimpleFile` 的 `type` 参数）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VirtualAlbum {
    All,
    Photos,
    Videos,
    Favorites,
    Recycle,
}

impl VirtualAlbum {
    pub fn from_keyword(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "all" | "全部" | "全部文件" | "图片和视频" | "图片视频" | "media" => {
                Some(VirtualAlbum::All)
            }
            "photos" | "photo" | "照片" | "所有照片" => Some(VirtualAlbum::Photos),
            "videos" | "video" | "视频" | "所有视频" => Some(VirtualAlbum::Videos),
            "favorites" | "favorite" | "fav" | "收藏" | "我的收藏" => {
                Some(VirtualAlbum::Favorites)
            }
            "recycle" | "trash" | "回收站" | "最近删除" => Some(VirtualAlbum::Recycle),
            _ => None,
        }
    }
    pub fn api_type(self) -> Option<&'static str> {
        match self {
            VirtualAlbum::All => None,
            VirtualAlbum::Photos => Some("1"),
            VirtualAlbum::Videos => Some("2"),
            VirtualAlbum::Favorites => Some("3"),
            VirtualAlbum::Recycle => Some("4"),
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            VirtualAlbum::All => "全部",
            VirtualAlbum::Photos => "所有照片",
            VirtualAlbum::Videos => "所有视频",
            VirtualAlbum::Favorites => "我的收藏",
            VirtualAlbum::Recycle => "回收站",
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GalleryStat {
    #[serde(default, deserialize_with = "de_u64")]
    pub photo_num: u64,
    #[serde(default, deserialize_with = "de_u64")]
    pub video_num: u64,
    #[serde(default, deserialize_with = "de_u64")]
    pub photo_fav_num: u64,
    #[serde(default, deserialize_with = "de_u64")]
    pub video_fav_num: u64,
    #[serde(default, deserialize_with = "de_str")]
    pub fversion: String,
}

/// `queryCloudFileName` 返回的完整元数据。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileInfo {
    #[serde(default, deserialize_with = "de_str")]
    pub unique_id: String,
    #[serde(default, deserialize_with = "de_str")]
    pub album_id: String,
    #[serde(default, deserialize_with = "de_str")]
    pub file_name: String,
    #[serde(default, deserialize_with = "de_str")]
    pub file_type: String,
    #[serde(default, deserialize_with = "de_u64")]
    pub size: u64,
    #[serde(default, deserialize_with = "de_str")]
    pub sha256: String,
    #[serde(default, deserialize_with = "de_str")]
    pub hash: String,
    #[serde(default)]
    pub expand: Option<Value>,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, Value>,
}

impl FileInfo {
    pub fn from_value(v: &Value) -> Self {
        serde_json::from_value(v.clone()).unwrap_or_default()
    }
}

/// `getThumbLcdUrl` 返回的缩略图信息。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ThumbInfo {
    #[serde(default, deserialize_with = "de_str")]
    pub unique_id: String,
    #[serde(default, deserialize_with = "de_str")]
    pub file_url: String,
    #[serde(default, deserialize_with = "de_str")]
    pub lcd_url: String,
    #[serde(default, deserialize_with = "de_str")]
    pub thumb_url: String,
    #[serde(default, deserialize_with = "de_str")]
    pub file_name: String,
    #[serde(default, deserialize_with = "de_u64")]
    pub size: u64,
    #[serde(default, deserialize_with = "de_str")]
    pub sha256: String,
    #[serde(default)]
    pub expand: Option<Value>,
    #[serde(flatten)]
    pub extra: serde_json::Map<String, Value>,
}

impl ThumbInfo {
    pub fn from_value(v: &Value) -> Self {
        serde_json::from_value(v.clone()).unwrap_or_default()
    }
}

/// 请求文件元数据时用的最小引用。
#[derive(Clone, Debug)]
pub struct FileRef {
    pub album_id: String,
    pub unique_id: String,
}

/// 取响应里的业务 code：顶层 `code` / `resultCode`，或嵌套 `Result.code` / `result.resultCode`。
pub fn de_value_code(data: &Value) -> String {
    fn as_code(v: Option<&Value>) -> Option<String> {
        match v {
            Some(Value::String(s)) => Some(s.clone()),
            Some(Value::Number(n)) => Some(n.to_string()),
            _ => None,
        }
    }
    if let Some(c) = as_code(data.get("code")) {
        return c;
    }
    if let Some(c) = as_code(data.get("resultCode")) {
        return c;
    }
    if let Some(c) = data.get("Result").and_then(|r| as_code(r.get("code"))) {
        return c;
    }
    if let Some(c) = data
        .get("result")
        .and_then(|r| as_code(r.get("resultCode")))
    {
        return c;
    }
    String::new()
}
