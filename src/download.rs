//! 原图下载：带会话 Cookie、Range 断点续传、size + sha256 校验、不覆盖已有文件。

use crate::client::Client;
use crate::models::{FileRef, MediaKind};
use anyhow::{bail, Context, Result};
use reqwest::header::{CONTENT_DISPOSITION, CONTENT_LENGTH, CONTENT_RANGE};
use sha2::{Digest, Sha256};
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct DownloadOutcome {
    pub path: PathBuf,
    pub bytes: u64,
    pub sha256: String,
    pub verified: bool,
    pub skipped_existing: bool,
    pub resumed_from: u64,
}

/// 本地图库默认目录：`~/Pictures/华为云图库`（明确不放 Downloads）。
pub fn default_library_dir() -> PathBuf {
    if let Ok(d) = std::env::var("HWGALLERY_LIBRARY_DIR") {
        if !d.is_empty() {
            return PathBuf::from(d);
        }
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    PathBuf::from(home).join("Pictures").join("华为云图库")
}

pub fn sha256_file(path: &Path) -> Result<String> {
    let mut f =
        fs::File::open(path).with_context(|| format!("打开文件失败: {}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 256 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex(&hasher.finalize()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// 文件名清洗：只保留单层文件名，去掉路径分隔符和控制字符。
pub fn sanitize_file_name(file_name: &str, file_type: &str, unique_id: &str) -> String {
    let cleaned: String = file_name
        .trim()
        .chars()
        .map(|c| match c {
            '/' | '\\' | '\0' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let cleaned = cleaned.trim().trim_start_matches('.').trim().to_string();
    let kind = MediaKind::from_file_type(file_type);
    let prefix = if kind.is_video() { "VID" } else { "IMG" };
    let ext = kind.default_ext();
    if cleaned.is_empty() {
        let short: String = unique_id.chars().take(12).collect();
        format!("{prefix}_{short}.{ext}")
    } else if cleaned.contains('.') {
        cleaned
    } else {
        format!("{cleaned}.{ext}")
    }
}

/// 目标文件已存在时，不覆盖，改为 `name (1).ext` 这类新名字。
pub fn unique_destination(out_dir: &Path, file_name: &str) -> PathBuf {
    let first = out_dir.join(file_name);
    if !first.exists() {
        return first;
    }
    let p = Path::new(file_name);
    let stem = p
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| file_name.to_string());
    let ext = p.extension().map(|s| s.to_string_lossy().to_string());
    for n in 1..=10_000u32 {
        let candidate = match &ext {
            Some(e) => format!("{stem} ({n}).{e}"),
            None => format!("{stem} ({n})"),
        };
        let path = out_dir.join(candidate);
        if !path.exists() {
            return path;
        }
    }
    out_dir.join(format!(
        "{stem} (overflow).{}",
        ext.unwrap_or_else(|| "bin".into())
    ))
}

fn existing_matches(path: &Path, expected_size: u64, expected_sha: &str) -> Result<bool> {
    if !path.is_file() {
        return Ok(false);
    }
    if expected_size > 0 && fs::metadata(path)?.len() != expected_size {
        return Ok(false);
    }
    if !expected_sha.is_empty() {
        if sha256_file(path)?.to_ascii_lowercase() != expected_sha.to_ascii_lowercase() {
            return Ok(false);
        }
    }
    Ok(expected_size > 0 || !expected_sha.is_empty())
}

fn parse_content_range_total(v: &str) -> Option<u64> {
    let slash = v.rsplit_once('/')?;
    slash.1.trim().parse::<u64>().ok()
}

fn parse_content_range_start(v: &str) -> Option<u64> {
    let rest = v.trim().strip_prefix("bytes")?.trim();
    let (start, _) = rest.split_once('-')?;
    start.trim().parse::<u64>().ok()
}

/// 下载一张原图到 out_dir，校验通过才落成最终文件。
///
/// progress(done, total)：total 未知时为 None。
pub fn download_original<F>(
    client: &mut Client,
    album_id: &str,
    unique_id: &str,
    out_dir: &Path,
    force: bool,
    mut progress: F,
) -> Result<DownloadOutcome>
where
    F: FnMut(u64, Option<u64>),
{
    let refs = [FileRef {
        album_id: album_id.to_string(),
        unique_id: unique_id.to_string(),
    }];
    let infos = client.query_cloud_file_name(&refs)?;
    let info = infos
        .into_iter()
        .find(|i| i.unique_id == unique_id || i.unique_id.is_empty())
        .ok_or_else(|| anyhow::anyhow!("queryCloudFileName 没有返回该文件的元数据"))?;

    let expected_size = info.size;
    let expected_sha = info.sha256.trim().to_ascii_lowercase();
    let file_name = sanitize_file_name(&info.file_name, &info.file_type, unique_id);

    fs::create_dir_all(out_dir)
        .with_context(|| format!("创建图库目录失败: {}", out_dir.display()))?;

    let mut target = out_dir.join(&file_name);
    if target.exists() {
        if !force && existing_matches(&target, expected_size, &expected_sha)? {
            let bytes = fs::metadata(&target)?.len();
            let sha = if expected_sha.is_empty() {
                sha256_file(&target)?
            } else {
                expected_sha.clone()
            };
            return Ok(DownloadOutcome {
                path: target,
                bytes,
                sha256: sha,
                verified: true,
                skipped_existing: true,
                resumed_from: 0,
            });
        }
        target = unique_destination(out_dir, &file_name);
    }

    let part_name = format!(
        "{}.part",
        target
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| file_name.clone())
    );
    let part_path = out_dir.join(part_name);
    if force {
        let _ = fs::remove_file(&part_path);
    }

    let mut resume_from = 0u64;
    let mut hasher = Sha256::new();
    if part_path.exists() {
        let plen = fs::metadata(&part_path)?.len();
        if expected_size > 0 && plen > expected_size {
            let _ = fs::remove_file(&part_path);
        } else if plen > 0 {
            resume_from = plen;
            let mut pf = fs::File::open(&part_path)?;
            let mut buf = [0u8; 256 * 1024];
            loop {
                let n = pf.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                hasher.update(&buf[..n]);
            }
        }
    }

    let url = client.get_single_url(
        album_id,
        unique_id,
        if info.file_name.is_empty() {
            None
        } else {
            Some(&info.file_name)
        },
    )?;
    let mut resp = client.open_download(
        &url,
        if resume_from > 0 {
            Some(resume_from)
        } else {
            None
        },
    )?;
    let status = resp.status().as_u16();

    if status == 206 {
        if let Some(cr) = resp
            .headers()
            .get(CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
        {
            if let Some(start) = parse_content_range_start(cr) {
                if start != resume_from {
                    bail!("服务端 Content-Range 起点不符：请求 {resume_from}，返回 {start}");
                }
            }
        }
    } else if resume_from > 0 {
        // 服务端忽略了 Range：从头下，丢弃旧 .part。
        let _ = fs::remove_file(&part_path);
        resume_from = 0;
        hasher = Sha256::new();
    }

    let total = if expected_size > 0 {
        Some(expected_size)
    } else {
        resp.headers()
            .get(CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
            .and_then(parse_content_range_total)
            .or_else(|| {
                resp.headers()
                    .get(CONTENT_LENGTH)
                    .and_then(|v| v.to_str().ok())
                    .and_then(|s| s.parse::<u64>().ok())
                    .map(|c| c + resume_from)
            })
    };

    // 文件名以元数据为准；若元数据没有名字，Content-Disposition 只作兜底提示，不改目标名。
    if let Some(cd) = resp
        .headers()
        .get(CONTENT_DISPOSITION)
        .and_then(|v| v.to_str().ok())
    {
        if info.file_name.is_empty() {
            eprintln!("(服务端文件名提示: {cd})");
        }
    }

    let mut file = if resume_from > 0 {
        OpenOptions::new().append(true).open(&part_path)?
    } else {
        OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&part_path)?
    };

    let mut done = resume_from;
    if let Some(t) = total {
        progress(done, Some(t));
    }
    let mut buf = [0u8; 128 * 1024];
    loop {
        let n = resp.read(&mut buf)?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])?;
        hasher.update(&buf[..n]);
        done += n as u64;
        progress(done, total);
    }
    file.flush()?;
    drop(file);

    if expected_size > 0 && done != expected_size {
        bail!("下载大小不一致：期望 {expected_size} 字节，实际 {done} 字节；已保留 .part 供续传。");
    }
    let sha = hex(&hasher.finalize());
    if !expected_sha.is_empty() && sha != expected_sha {
        let _ = fs::remove_file(&part_path);
        bail!(
            "sha256 校验失败：期望 {}，实际 {}；已删除损坏的 .part。",
            expected_sha,
            sha
        );
    }
    let verified = (expected_size > 0 && done == expected_size)
        || (!expected_sha.is_empty() && sha == expected_sha);
    fs::rename(&part_path, &target)
        .with_context(|| format!("重命名下载文件失败: {}", target.display()))?;
    Ok(DownloadOutcome {
        path: target,
        bytes: done,
        sha256: sha,
        verified,
        skipped_existing: false,
        resumed_from: resume_from,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_strips_paths_and_defaults_extension() {
        assert_eq!(
            sanitize_file_name("../../etc/passwd", "1", "abc"),
            "_.._etc_passwd"
        );
        assert_eq!(
            sanitize_file_name("", "9", "0123456789abcdef"),
            "IMG_0123456789ab.heic"
        );
        assert_eq!(sanitize_file_name("clip", "4", "x"), "clip.mp4");
        assert_eq!(sanitize_file_name("photo.jpg", "1", "x"), "photo.jpg");
    }

    #[test]
    fn unique_destination_avoids_overwrite() {
        let dir = std::env::temp_dir().join(format!("hwgallery-dl-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("a.heic"), b"x").unwrap();
        assert_eq!(unique_destination(&dir, "a.heic"), dir.join("a (1).heic"));
        assert_eq!(unique_destination(&dir, "b.heic"), dir.join("b.heic"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn content_range_parse() {
        assert_eq!(parse_content_range_start("bytes 0-0/1048576"), Some(0));
        assert_eq!(
            parse_content_range_total("bytes 0-0/1048576"),
            Some(1048576)
        );
    }
}
