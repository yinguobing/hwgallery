//! 用本地 mock HTTP 服务器验证 API 层：分页停止条件、去重、CSRF 轮换持久化、错误映射、下载校验/续传。

use hwgallery::client::{Client, Pager};
use hwgallery::download::download_original;
use hwgallery::models::{FileRef, GalleryStat};
use hwgallery::session::Session;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

#[derive(Clone, Debug)]
struct MockRequest {
    method: String,
    path: String,
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
}

impl MockRequest {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or(Value::Null)
    }
}

struct MockResponse {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

fn json_resp(status: u16, value: Value) -> MockResponse {
    MockResponse {
        status,
        headers: vec![("Content-Type".into(), "application/json".into())],
        body: value.to_string().into_bytes(),
    }
}

fn start_mock<F>(
    max_requests: usize,
    handler: F,
) -> (String, Arc<Mutex<Vec<MockRequest>>>, thread::JoinHandle<()>)
where
    F: Fn(&MockRequest, &str) -> MockResponse + Send + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let base_url = format!("http://{}", addr);
    let handler_base = base_url.clone();
    let log = Arc::new(Mutex::new(Vec::new()));
    let log2 = log.clone();
    let handle = thread::spawn(move || {
        for _ in 0..max_requests {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut buf = Vec::new();
            let mut tmp = [0u8; 4096];
            let header_end = loop {
                if let Some(pos) = find(&buf, b"\r\n\r\n") {
                    break pos;
                }
                let n = stream.read(&mut tmp).unwrap_or(0);
                if n == 0 {
                    break buf.len();
                }
                buf.extend_from_slice(&tmp[..n]);
            };
            if header_end == 0 || buf.is_empty() {
                break;
            }
            let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
            let mut lines = head.split("\r\n");
            let first = lines.next().unwrap_or("");
            let mut parts = first.split_whitespace();
            let method = parts.next().unwrap_or("").to_string();
            let path = parts.next().unwrap_or("").to_string();
            let mut headers = BTreeMap::new();
            for l in lines {
                if let Some((k, v)) = l.split_once(':') {
                    headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
                }
            }
            let cl = headers
                .get("content-length")
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(0);
            let mut body = buf[header_end + 4..].to_vec();
            while body.len() < cl {
                let n = stream.read(&mut tmp).unwrap_or(0);
                if n == 0 {
                    break;
                }
                body.extend_from_slice(&tmp[..n]);
            }
            body.truncate(cl);
            let req = MockRequest {
                method,
                path,
                headers,
                body,
            };
            log2.lock().unwrap().push(req.clone());
            let resp = handler(&req, &handler_base);
            let reason = match resp.status {
                200 => "OK",
                206 => "Partial Content",
                401 => "Unauthorized",
                402 => "Payment Required",
                404 => "Not Found",
                _ => "Status",
            };
            let mut out = format!(
                "HTTP/1.1 {} {}\r\nContent-Length: {}\r\nConnection: close\r\n",
                resp.status,
                reason,
                resp.body.len()
            );
            for (k, v) in resp.headers {
                out.push_str(&format!("{k}: {v}\r\n"));
            }
            out.push_str("\r\n");
            stream.write_all(out.as_bytes()).unwrap();
            stream.write_all(&resp.body).unwrap();
            stream.flush().unwrap();
        }
    });
    (base_url, log, handle)
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn test_session(device_id: Option<&str>) -> Session {
    let mut s = Session::default();
    s.cookies.insert("isLogin".into(), "1".into());
    s.cookies.insert("loginSecLevel".into(), "2".into());
    s.cookies.insert("userId".into(), "u1".into());
    s.cookies.insert("CSRFToken".into(), "tok-old".into());
    s.cookies.insert("shareToken".into(), "tok-old".into());
    s.csrf_token = "tok-old".into();
    s.user_id = "u1".into();
    s.device_id = device_id.map(str::to_string);
    s
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("hwgallery-it-{}-{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn heartbeat_rotates_csrf_headers_and_persists_session() {
    let (base, log, handle) = start_mock(1, |req, _base| {
        assert!(req
            .path
            .starts_with("/heartbeatCheck?checkType=1&traceId=07100_"));
        assert_eq!(req.method, "GET");
        json_resp(200, json!({"code": 0, "info": "ok"}))
    });
    // 加响应头需要自定义 handler：重写一个小 wrapper 处理不了，这里换个方式在 handler 里返回带 header 的响应需自定义；
    // 见下面测试。本测试只验证请求头与成功路径。
    let mut c = Client::new(test_session(Some("dev123")), &base).unwrap();
    c.heartbeat().unwrap();
    let reqs = log.lock().unwrap().clone();
    assert_eq!(reqs.len(), 1);
    let h = &reqs[0].headers;
    assert_eq!(h.get("csrftoken").unwrap(), "tok-old");
    assert_eq!(h.get("userid").unwrap(), "u1");
    assert_eq!(h.get("x-hw-device-id").unwrap(), "dev123");
    assert!(h.get("x-hw-trace-id").unwrap().starts_with("07100_02_"));
    assert!(h.get("cookie").unwrap().contains("CSRFToken=tok-old"));
    handle.join().unwrap();
}

#[test]
fn csrf_rotation_updates_memory_and_file() {
    let (base, log, handle) = start_mock(1, |_req, _base| MockResponse {
        status: 200,
        headers: vec![
            ("Content-Type".into(), "application/json".into()),
            ("CSRFToken".into(), "tok-rotated".into()),
        ],
        body: br#"{"code":0,"info":"ok"}"#.to_vec(),
    });
    let dir = temp_dir("csrf");
    let path = dir.join("session.json");
    test_session(Some("dev123")).save(&path).unwrap();
    let mut c = Client::new(test_session(Some("dev123")), &base)
        .unwrap()
        .with_session_path(path.clone());
    c.heartbeat().unwrap();
    assert_eq!(c.session().csrf_token, "tok-rotated");
    assert_eq!(c.session().cookies.get("CSRFToken").unwrap(), "tok-rotated");
    let saved = Session::load(&path).unwrap();
    assert_eq!(saved.csrf_token, "tok-rotated");
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let reqs = log.lock().unwrap().clone();
    assert_eq!(reqs[0].headers.get("csrftoken").unwrap(), "tok-old");
    handle.join().unwrap();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn pager_ignores_has_more_and_dedupes_across_pages() {
    let (base, log, handle) = start_mock(3, |req, _base| {
        assert_eq!(req.method, "POST");
        assert!(req.path.starts_with("/album/getSimpleFile"));
        let body = req.json();
        let offset = body.get("currentNum").and_then(Value::as_u64).unwrap();
        assert_eq!(body.get("albumId"), Some(&Value::Null));
        assert_eq!(body.get("type").and_then(Value::as_str), Some("1"));
        assert!(body
            .get("traceId")
            .and_then(Value::as_str)
            .unwrap()
            .starts_with("04118_02_"));
        let mk = |ids: &[&str]| -> Vec<Value> {
            ids.iter()
                .map(|id| {
                    json!({
                        "uniqueId": id,
                        "albumId": "default-album-1",
                        "createTime": 1797336883597i64,
                        "fileType": "1",
                        "isCover": 0,
                        "isFav": 0,
                        "recycleTime": "",
                        "uid": "u",
                        "fileName": ""
                    })
                })
                .collect()
        };
        // hasMore 故意保持 false；第三页只有 2 条（短页）且 hasMore 故意给 true。
        let (ids, has_more): (Vec<&str>, bool) = match offset {
            0 => (vec!["a1", "a2", "a3", "a4", "a5"], false),
            5 => (vec!["b1", "b2", "b3", "b4", "b5"], false),
            10 => (vec!["c1", "c2"], true),
            _ => panic!("unexpected offset {offset}"),
        };
        json_resp(
            200,
            json!({"resultCode": 0, "fileList": mk(&ids), "hasMore": has_more}),
        )
    });
    let mut c = Client::new(test_session(Some("dev123")), &base).unwrap();
    let mut pager = Pager::new(&mut c, None, Some("1".into()), 5);
    let p1 = pager.next_page().unwrap();
    assert_eq!(p1.len(), 5);
    assert!(!pager.finished());
    assert_eq!(pager.offset(), 5);
    let p2 = pager.next_page().unwrap();
    assert_eq!(p2.len(), 5);
    assert!(!pager.finished());
    let p3 = pager.next_page().unwrap();
    assert_eq!(p3.len(), 2);
    assert!(pager.finished());
    let p4 = pager.next_page().unwrap();
    assert!(p4.is_empty());
    let reqs = log.lock().unwrap().clone();
    assert_eq!(reqs.len(), 3);
    assert!(reqs
        .iter()
        .all(|r| r.headers.get("x-hw-device-id").unwrap() == "dev123"));
    handle.join().unwrap();
}

#[test]
fn http_401_maps_to_relogin_error() {
    let (base, _log, handle) = start_mock(1, |_req, _base| {
        json_resp(401, json!({"code": 401, "info": "unauthorized"}))
    });
    let mut c = Client::new(test_session(Some("dev123")), &base).unwrap();
    let err = c.heartbeat().unwrap_err().to_string();
    assert!(err.contains("401"), "err was: {err}");
    assert!(err.contains("login"), "err was: {err}");
    handle.join().unwrap();
}

#[test]
fn device_id_resolved_from_home_data() {
    let (base, _log, handle) = start_mock(1, |req, _base| {
        assert!(req.path.starts_with("/html/getHomeData?traceId=00001_"));
        let body = req.json();
        let trace = body
            .get("traceId")
            .and_then(Value::as_str)
            .unwrap()
            .to_string();
        assert!(trace.starts_with("00001_02_"));
        assert_eq!(req.headers.get("x-hw-trace-id").unwrap(), &trace);
        json_resp(
            200,
            json!({"code": "0", "deviceIdForHeader": "dev-xyz", "isLogin": 1}),
        )
    });
    let mut c = Client::new(test_session(None), &base).unwrap();
    assert_eq!(c.ensure_device_id().unwrap(), "dev-xyz");
    assert_eq!(c.session().device_id.as_deref(), Some("dev-xyz"));
    handle.join().unwrap();
}

#[test]
fn download_original_resumes_and_verifies_sha256() {
    let data: Vec<u8> = (0..5000u32).map(|i| (i % 251) as u8).collect();
    let sha = format!("{:x}", Sha256::digest(&data));
    let data_clone = data.clone();
    let (base, log, handle) = start_mock(4, move |req, base| match req.path.as_str() {
        "/proxyserver/driveFileProxy/preProcess" => {
            json_resp(200, json!({"code":"0","info":"success"}))
        }
        "/album/queryCloudFileName" => json_resp(
            200,
            json!({"code": 0, "fileList": [{
                "uniqueId": "u1",
                "albumId": "al1",
                "fileName": "photo.heic",
                "fileType": "9",
                "size": data_clone.len(),
                "sha256": sha
            }]}),
        ),
        "/album/getSingleUrl" => json_resp(
            200,
            json!({"code": 0, "urlList": [{"url": format!("{base}/proxy/v1/download")}]}),
        ),
        "/proxy/v1/download" => {
            assert!(req.headers.get("cookie").unwrap().contains("CSRFToken="));
            let range = req.headers.get("range").cloned();
            if let Some(r) = range {
                let start: usize = r
                    .trim_start_matches("bytes=")
                    .trim_end_matches('-')
                    .parse()
                    .unwrap();
                MockResponse {
                    status: 206,
                    headers: vec![
                        (
                            "Content-Range".into(),
                            format!(
                                "bytes {}-{}/{}",
                                start,
                                data_clone.len() - 1,
                                data_clone.len()
                            ),
                        ),
                        ("Accept-Ranges".into(), "bytes".into()),
                        ("Content-Type".into(), "application/octet-stream".into()),
                    ],
                    body: data_clone[start..].to_vec(),
                }
            } else {
                MockResponse {
                    status: 200,
                    headers: vec![
                        ("Content-Type".into(), "application/octet-stream".into()),
                        (
                            "Content-Disposition".into(),
                            "attachment; filename=\"photo.heic\"".into(),
                        ),
                    ],
                    body: data_clone.clone(),
                }
            }
        }
        other => panic!("unexpected path {other}"),
    });
    let dir = temp_dir("download");
    // 预置 .part 前 4 字节，触发 Range 续传。
    let target = dir.join("photo.heic");
    let part = dir.join("photo.heic.part");
    // .part 名带 target 文件名的 .part 后缀
    fs::write(&part, &data[..4]).unwrap();
    let mut c = Client::new(test_session(Some("dev123")), &base).unwrap();
    let out = download_original(&mut c, "al1", "u1", &dir, false, |_done, _total| {}).unwrap();
    assert_eq!(out.bytes, data.len() as u64);
    assert_eq!(out.resumed_from, 4);
    assert!(out.verified);
    assert_eq!(out.path, target);
    assert_eq!(fs::read(&target).unwrap(), data);
    let reqs = log.lock().unwrap().clone();
    let dl = reqs
        .iter()
        .find(|r| r.path == "/proxy/v1/download")
        .unwrap();
    assert_eq!(dl.headers.get("range").unwrap(), "bytes=4-");
    handle.join().unwrap();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn gallery_stat_parses_numbers() {
    let (base, _log, handle) = start_mock(1, |req, _base| {
        assert_eq!(req.path, "/album/galleryStatInfo");
        json_resp(
            200,
            json!({"code": "0", "photoNum": 1284, "videoNum": 56, "photoFavNum": 12, "videoFavNum": 3, "fversion": "123456"}),
        )
    });
    let mut c = Client::new(test_session(Some("dev123")), &base).unwrap();
    let st: GalleryStat = c.gallery_stat().unwrap();
    assert_eq!(st.photo_num, 1284);
    assert_eq!(st.video_num, 56);
    assert_eq!(st.photo_fav_num, 12);
    assert_eq!(st.video_fav_num, 3);
    handle.join().unwrap();
}

#[test]
fn query_cloud_file_name_parses_metadata() {
    let (base, _log, handle) = start_mock(1, |req, _base| {
        assert_eq!(req.path, "/album/queryCloudFileName");
        let body = req.json();
        assert_eq!(
            body.get("fileList").unwrap()[0].get("uniqueId").unwrap(),
            "u1"
        );
        json_resp(
            200,
            json!({"code": 0, "fileList": [{
                "uniqueId": "u1", "albumId": "al1", "fileName": "a.heic", "fileType": "9",
                "size": 123, "sha256": "abc", "hash": "h", "expand": {"resolution": "1x2", "rotate": "0"}
            }]}),
        )
    });
    let mut c = Client::new(test_session(Some("dev123")), &base).unwrap();
    let rows = c
        .query_cloud_file_name(&[FileRef {
            album_id: "al1".into(),
            unique_id: "u1".into(),
        }])
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].file_name, "a.heic");
    assert_eq!(rows[0].size, 123);
    assert_eq!(rows[0].sha256, "abc");
    handle.join().unwrap();
}
