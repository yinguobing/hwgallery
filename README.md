# hwgallery · 云图库

中文名 **云图库**。华为云图库 Linux **只读**桌面客户端（个人自用，非官方）。

![云图库界面预览](docs/screenshot.jpg)

> 界面预览来自实际应用；为保护隐私，侧栏相册名与统计数字已替换为示例值。

## 功能

- **浏览**：图片和视频 / 所有照片 / 所有视频 / 我的收藏 / 回收站，以及相册列表；按月分组、6 列自适应网格、虚拟滚动与懒加载
- **查看器**：全窗口左右布局、大图预览、右侧信息栏（时间/类型/大小/分辨率/相册）；已下载原图时读取本地 EXIF（设备、光圈/快门/ISO、焦距、GPS）
- **下载**：原图 `.part` 断点续传、`size` + `sha256` 校验、并发 1–4、队列抽屉、失败重试；下载中按钮本体显示进度
- **只读**：没有上传、删除、移动、收藏写入等任何云端写接口
- **登录**：弹出临时 Chromium 窗口完成华为账号登录（含新设备验证）；会话只存本机（`session.json`，权限 `0600`），不保存密码
- **HEIC**：内置 libheif + libde265 静态解码，无需系统 heif 工具
- 亮/暗双模式（设置中切换）；应用图标与桌面菜单项（「云图库」）

## 安装

从 [Releases](https://github.com/yinguobing/hwgallery/releases) 下载 `.deb`：

```bash
sudo apt install ./hwgallery_0.1.0_amd64.deb
```

安装后在应用菜单搜索「云图库」。依赖 `libc6`、`libstdc++6`、`libgcc-s1`，推荐 `xdg-utils`；建议安装 `fonts-lxgw-wenkai`（标题楷体，缺失时回退系统字体）。

从源码构建（需要 Rust、cmake、g++）：

```bash
cargo build --release      # 产物：target/release/hwgallery
bash scripts/build-deb.sh  # 打包：dist/hwgallery_<version>_<arch>.deb
```

## 使用

```bash
hwgallery                         # 打开图形界面
hwgallery login                   # 弹出浏览器登录
hwgallery logout                  # 删除本地会话
hwgallery stat                    # 图库统计
hwgallery albums                  # 相册列表
hwgallery list photos --limit 20  # all/photos/videos/favorites/recycle 或相册名
hwgallery url <albumId> <uniqueId>
hwgallery download <albumId> <uniqueId> [--out DIR] [--force]
```

首次使用运行 `hwgallery`，在欢迎页点击「打开浏览器登录」，完成华为账号登录和设备验证后窗口自动关闭。会话保存在 `~/.config/hwgallery/session.json`，靠后台心跳保活，过期后在界面中重新登录。

可选环境变量：`HWGALLERY_AUTH_BROWSER` 指定浏览器；`HWGALLERY_CONFIG_DIR` 覆盖配置目录；`HWGALLERY_LIBRARY_DIR` 覆盖下载目录（默认 `~/Pictures/华为云图库`）。

## 说明与限制

- 非官方接口，华为改版后可能失效；请勿用于批量抓取、绕过配额或分享账号会话。
- 视频播放（mpv）尚未接入：查看器目前显示视频封面并支持下载。
- 下载前不做磁盘空间预检，不自动全量同步。
- 设置里的图库目录暂为文本输入框；窗口尺寸/布局记忆未做。
- 更多协议与设计记录见 `docs/` 和 `design/ui-spec.md`。

## 开发

```bash
cargo test --release
```

CI：[`.github/workflows/ci.yml`](.github/workflows/ci.yml) 跑测试；推送 `v*` tag 时 [`.github/workflows/release.yml`](.github/workflows/release.yml) 自动构建并发布 `.deb`、tarball 和校验和。

## 许可证

- 本项目：GPL-3.0-or-later，见 [LICENSE](LICENSE)。
- `third_party/libheif`、`third_party/libde265`：LGPL-3.0-or-later，见各自 `COPYING`。`.deb` 随附 GPL/LGPL 许可证全文；源码、`Cargo.lock` 与构建脚本可用于重新编译/重新链接。
- 应用图标与设计稿占位插画为本仓库自制；字体（LXGW WenKai、HarmonyOS Sans SC、Chivo Mono）不随仓库分发。
