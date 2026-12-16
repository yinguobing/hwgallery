//! hwgallery — 华为云图库 Linux 只读客户端（个人自用，非官方）。

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};
use hwgallery::browser;
use hwgallery::client::{Client, Pager};
use hwgallery::download::{default_library_dir, download_original};
use hwgallery::models::{FileRef, VirtualAlbum};
use hwgallery::session;
use std::io::Write;
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    name = "hwgallery",
    version,
    about = "华为云图库 Linux 只读客户端（个人自用，非官方）",
    after_help = "只读白名单：统计、相册、列表、元数据、缩略图/下载 URL、带 Cookie 下载、心跳。不包含任何云端写操作。"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// 弹出浏览器登录华为账号，保存云空间会话（权限 0600）
    Login,
    /// 删除本地保存的会话
    Logout,
    /// 图库统计（照片/视频/收藏数量）
    Stat,
    /// 列出相册（ID、名称、照片数、创建时间）
    Albums,
    /// 列出文件：all/photos/videos/favorites/recycle，或相册 ID / 相册名
    List {
        /// 虚拟相册关键字（all/photos/videos/favorites/recycle）或相册 ID/相册名
        album: String,
        /// 最多列出的条数
        #[arg(long, default_value_t = 20)]
        limit: usize,
        /// 每次请求的条数
        #[arg(long, default_value_t = 50)]
        page_size: u32,
    },
    /// 打印原图下载 URL
    Url {
        /// 相册 ID（list 输出里的 albumId）
        album_id: String,
        /// 文件 uniqueId（list 输出里的 uniqueId）
        unique_id: String,
    },
    /// 打开图形界面（不带子命令时默认打开 GUI）
    Gui,
    /// 下载原图到本地图库目录（默认 ~/Pictures/华为云图库），校验 size + sha256
    Download {
        /// 相册 ID（list 输出里的 albumId）
        album_id: String,
        /// 文件 uniqueId（list 输出里的 uniqueId）
        unique_id: String,
        /// 输出目录（默认 ~/Pictures/华为云图库）
        #[arg(long)]
        out: Option<PathBuf>,
        /// 忽略已存在且校验一致的文件，重新下载；仍不覆盖已有文件
        #[arg(long)]
        force: bool,
    },
}

fn main() {
    if let Err(e) = run() {
        eprintln!("错误: {e:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let cli = Cli::parse();
    match cli.cmd {
        None | Some(Cmd::Gui) => hwgallery::gui::run(),
        Some(Cmd::Login) => cmd_login(),
        Some(Cmd::Logout) => cmd_logout(),
        Some(Cmd::Stat) => cmd_stat(),
        Some(Cmd::Albums) => cmd_albums(),
        Some(Cmd::List {
            album,
            limit,
            page_size,
        }) => cmd_list(&album, limit, page_size),
        Some(Cmd::Url {
            album_id,
            unique_id,
        }) => cmd_url(&album_id, &unique_id),
        Some(Cmd::Download {
            album_id,
            unique_id,
            out,
            force,
        }) => cmd_download(&album_id, &unique_id, out, force),
    }
}

fn connect() -> Result<Client> {
    let path = session::default_session_path();
    let mut c = Client::load(&path)?;
    c.bootstrap()?;
    Ok(c)
}

fn cmd_login() -> Result<()> {
    let session = browser::login_via_browser()?;
    let path = session::default_session_path();
    session.save(&path)?;
    println!("登录成功，会话已保存：{}", path.display());
    println!("会话文件权限 0600；不保存账号密码。");
    Ok(())
}

fn cmd_logout() -> Result<()> {
    let path = session::default_session_path();
    match std::fs::remove_file(&path) {
        Ok(()) => println!("已删除本地会话：{}", path.display()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            println!("本地没有会话文件：{}", path.display())
        }
        Err(e) => return Err(e).context("删除会话文件失败"),
    }
    Ok(())
}

fn cmd_stat() -> Result<()> {
    let mut c = connect()?;
    let st = c.gallery_stat()?;
    println!("照片：{}（收藏 {}）", st.photo_num, st.photo_fav_num);
    println!("视频：{}（收藏 {}）", st.video_num, st.video_fav_num);
    println!("fversion：{}", st.fversion);
    Ok(())
}

fn cmd_albums() -> Result<()> {
    let mut c = connect()?;
    let albums = c.query_album_info()?;
    println!("{}\t{}\t{}\t{}", "albumId", "name", "photos", "created");
    for a in &albums {
        println!(
            "{}\t{}\t{}\t{}",
            a.album_id,
            a.album_name,
            a.photo_num,
            format_time_ms(a.create_time)
        );
    }
    println!("共 {} 个相册", albums.len());
    Ok(())
}

fn resolve_target(c: &mut Client, spec: &str) -> Result<(Option<String>, Option<String>)> {
    if let Some(v) = VirtualAlbum::from_keyword(spec) {
        return Ok((None, v.api_type().map(str::to_string)));
    }
    let albums = c.query_album_info()?;
    if let Some(a) = albums.iter().find(|a| a.album_id == spec) {
        return Ok((Some(a.album_id.clone()), None));
    }
    if let Some(a) = albums.iter().find(|a| a.album_name == spec) {
        return Ok((Some(a.album_id.clone()), None));
    }
    if !spec.is_empty() {
        let matches: Vec<_> = albums
            .iter()
            .filter(|a| a.album_name.contains(spec))
            .collect();
        if matches.len() == 1 {
            return Ok((Some(matches[0].album_id.clone()), None));
        }
        if matches.len() > 1 {
            let names: Vec<_> = matches.iter().map(|a| a.album_name.as_str()).collect();
            bail!(
                "相册名「{spec}」匹配到多个：{}；请用更完整的名称或相册 ID。",
                names.join("、")
            );
        }
    }
    bail!("未知相册或虚拟相册关键字：{spec}。可用 all/photos/videos/favorites/recycle、相册 ID 或相册名。");
}

fn cmd_list(album: &str, limit: usize, page_size: u32) -> Result<()> {
    let mut c = connect()?;
    let (album_id, vtype) = resolve_target(&mut c, album)?;
    let page_size = page_size.clamp(1, 1000);
    let mut pager = Pager::new(&mut c, album_id, vtype, page_size);
    println!("index\talbumId\tuniqueId\tfileType\tkind\tcreateTime\tfav");
    let mut printed = 0usize;
    while printed < limit {
        let page = pager.next_page()?;
        if page.is_empty() {
            break;
        }
        for f in page {
            if printed >= limit {
                break;
            }
            printed += 1;
            println!(
                "{}\t{}\t{}\t{}\t{}\t{}\t{}",
                printed,
                f.album_id,
                f.unique_id,
                f.file_type,
                f.kind().label(),
                format_time_ms(f.create_time),
                if f.is_favorite() { "*" } else { "" }
            );
        }
        if pager.finished() {
            break;
        }
    }
    if printed >= limit && !pager.finished() {
        eprintln!("已达到 --limit {limit}，可能还有更多（调大 --limit 继续）。");
    }
    if printed == 0 {
        eprintln!("没有文件。");
    }
    Ok(())
}

fn cmd_url(album_id: &str, unique_id: &str) -> Result<()> {
    let mut c = connect()?;
    let refs = [FileRef {
        album_id: album_id.to_string(),
        unique_id: unique_id.to_string(),
    }];
    let infos = c.query_cloud_file_name(&refs)?;
    let info = infos.iter().find(|i| i.unique_id == unique_id).or_else(|| {
        if infos.len() == 1 && infos[0].unique_id.is_empty() {
            infos.first()
        } else {
            None
        }
    });
    let (file_name, size, sha) = info
        .map(|i| (i.file_name.clone(), i.size, i.sha256.clone()))
        .unwrap_or_default();
    let url = c.get_single_url(
        album_id,
        unique_id,
        if file_name.is_empty() {
            None
        } else {
            Some(&file_name)
        },
    )?;
    println!("fileName: {file_name}");
    println!("size: {size}");
    println!("sha256: {sha}");
    println!("url: {url}");
    Ok(())
}

fn cmd_download(album_id: &str, unique_id: &str, out: Option<PathBuf>, force: bool) -> Result<()> {
    let mut c = connect()?;
    let out_dir = out.unwrap_or_else(default_library_dir);
    let mut last_marked = u64::MAX;
    let outcome = download_original(
        &mut c,
        album_id,
        unique_id,
        &out_dir,
        force,
        |done, total| {
            // 每 1 MiB 或完成时刷新一次进度
            let mark = done / (1024 * 1024);
            if mark != last_marked || Some(done) == total {
                last_marked = mark;
                let total_s = total
                    .map(|t| format!(" / {} MiB", t / (1024 * 1024)))
                    .unwrap_or_default();
                eprint!("\r下载中：{} MiB{}", done / (1024 * 1024), total_s);
                let _ = std::io::stderr().flush();
            }
        },
    )?;
    eprintln!();
    if outcome.skipped_existing {
        println!("已存在且校验一致，跳过：{}", outcome.path.display());
    } else {
        println!(
            "下载完成：{}（{} 字节，sha256 {}，校验{}）",
            outcome.path.display(),
            outcome.bytes,
            outcome.sha256,
            if outcome.verified {
                "通过"
            } else {
                "未做（元数据无 sha256/size）"
            }
        );
    }
    Ok(())
}

fn format_time_ms(ms: i64) -> String {
    use chrono::TimeZone;
    if ms <= 0 {
        return String::new();
    }
    match chrono::Local.timestamp_millis_opt(ms).single() {
        Some(dt) => dt.format("%Y-%m-%d %H:%M:%S").to_string(),
        None => ms.to_string(),
    }
}
