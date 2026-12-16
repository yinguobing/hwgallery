# hwgallery · 云图库

中文名：**云图库**（桌面菜单、窗口标题）。命令、包名与源码名仍为 `hwgallery`。

华为云图库 Linux **只读**客户端（个人自用，非官方）。

当前状态：**M3 GUI 第一版** —— CLI + 图形界面都已可用（`hwgallery` 不带子命令即打开窗口）；`design/ui-spec.md` 是界面规格。

## 构建

```bash
cd hwgallery
cargo build --release
# 产物：target/release/hwgallery
```

Rust 1.100 编译通过（其它较新版本应亦可）。无第三方系统库要求（reqwest 使用 rustls）。

HEIC 解码已内置：仓库 `third_party/libheif` + `third_party/libde265`（均为 LGPL-3.0，许可证文件随源码保留）由 `build.rs` 用 cmake + C++ 编译器静态链接进二进制，**运行时不依赖系统 heif-convert / libheif**；构建机需要 `cmake` 和 `g++`。

## deb 安装包

```bash
# 构建：dist/hwgallery_<version>_<arch>.deb（版本号取自 Cargo.toml）
bash scripts/build-deb.sh

# 安装（自动解决依赖）
sudo apt install ./dist/hwgallery_0.1.0_amd64.deb

# 或仅解包查看
dpkg-deb -x dist/hwgallery_0.1.0_amd64.deb /tmp/hwgallery-deb
```

包内容：`/usr/bin/hwgallery`、桌面菜单项（显示名「云图库」，`hwgallery.desktop`）、hicolor 图标 16–512 + scalable SVG、`/usr/share/doc/hwgallery/`。依赖：`libc6, libstdc++6, libgcc-s1`；推荐 `xdg-utils`；建议 `fonts-lxgw-wenkai`（楷体字体）。安装后应用菜单里搜索「云图库」即可启动。

## GUI（M3 第一版）

```bash
# 直接打开图形界面（无子命令时默认 GUI；也可写 hwgallery gui）
target/release/hwgallery
# 首次启动会显示欢迎/登录页，点击「打开浏览器登录」弹出临时浏览器完成登录
# 会话过期时主界面顶部出现提示条，点击「重新登录」
```

缩略图/查看器预览走：`getSingleUrl` `type="2"` → 带 Cookie GET；**部分 HEIC 原图的 type2 返回仍是 HEIC（不是 JPEG）**，客户端检测到 HEIC 魔数后用**内置的 libheif + libde265**（源码在 `third_party/`，build.rs 静态编进二进制，不依赖系统 heif-convert/libheif）解码；所有代理下载前会先调 `/proxyserver/driveFileProxy/preProcess` 预热（实测不调会 403 `settings ... not found in token service`）。网格按居中裁剪显示，缩略图解码后缩到 360、查看器预览缩到 1280 以控内存；照片（非视频）按 `expand.rotate` 的 EXIF orientation 枚举自动转正，视频海报服务端已转正不再旋转；缓存文件名带旋转枚举 `r{orient}`。

已实现（方向 A · 墨与朱，亮/暗双模式，主题切换在设置里）：
- 登录欢迎页、弹出浏览器登录、会话过期（401）/设备未受信任（402）提示条
- 侧栏：图片和视频（默认，混合）/ 所有照片 / 所有视频 / 我的收藏 / 回收站（只读）/ 32 相册；状态、下载队列图标（带活动徽标）、设置齿轮在左下角（无主题切换按钮；顶栏无下载队列按钮）
- 顶栏：标题+统计、搜索（仅已加载/缓存元数据中的文件名）
- 主区：按月日期分组、虚拟滚动 6 列缩略图网格、懒加载翻页（忽略 hasMore/短页停止/去重）、悬停勾选多选、右上角批量「下载选中」
- 查看器：**全窗口无侧栏的左右两列**（左侧舞台列含 72px 顶栏：返回+面包屑、舞台列居中序号；右侧信息栏通高从窗口顶到底，内容避让顶栏；桌面右上窗口按钮位置不变）、大图预览（大图缩略图+1px 描边）、信息栏两组以空白分隔（无组标题：时间/类型/大小/分辨率/相册；仅已下载时从原图 EXIF 追加 设备/曝光（光圈·快门·ISO）/焦距/GPS 坐标；可拖宽 280–640，窄栏值自动省略，超出可滚轮滚动）、←/→ 切换、Esc 返回、D 下载、底部主按钮（未下载「下载原图」/ 排队「等待下载…」/ 下载中按钮本体作进度条显示「下载中 N%」 / 失败「重试下载」/ 已下载「打开原图」）+「打开所在文件夹」（在文件管理器中打开并选中该文件）
- 下载队列抽屉：并发 2（可设 1–4）、进度、Range 续传、size+sha256 校验、失败重试、打开文件夹、完成 toast
- 设置：主题三选（跟随系统/浅色/深色）、图库目录、缓存上限选项与清理、下载并发、会话状态/重新登录/退出本地会话
- 退出后重新打开会读本地缩略图缓存（已缓存的缩略图不重复拉）
- 应用图标：墨色圆角方 + 米白相片卡（远山/太阳）+ 朱砂播放徽标，`assets/icon.svg` 矢量母版，`assets/icons/hicolor/` 各尺寸 PNG（16–512），窗口已通过 `with_icon` 设置图标

已知未完成 / 限制（下一轮补）：
- **视频 mpv 播放尚未接入**：查看器目前只显示视频缩略图 + 下载；`mpv` 播放待做
- 缓存上限只保存设置，**尚未自动按 LRU 清理**（可手动清理）
- 下载前**未预检磁盘剩余空间**（目标磁盘剩余有限，注意）
- 设置里的图库目录是文本输入框，未接系统文件夹选择器；窗口尺寸/布局记忆未做
- 窗口：无系统标题栏、不占单独标题栏；最小化/最大化/关闭按钮（32×24，hover/按下反馈）锚定整窗视口坐标并首页/查看器/登录页共用，不重复显示云图库标题；侧栏品牌区/主区标题区可拖动、双击最大化，边缘可拉伸；顶栏高度 token 72，toast 顶部居中位于顶栏之下
- 仅只读：没有上传/删除/移动/收藏写入

## CLI 用法

```bash
# 弹出浏览器登录（临时 Chromium profile + CDP；不读取主浏览器 profile、不碰密码）
hwgallery login

# 图库统计
hwgallery stat
# 照片：1284（收藏 12）
# 视频：56（收藏 3）

# 相册列表（ID、名称、照片数、创建时间）
hwgallery albums

# 列出文件：all / photos / videos / favorites / recycle，或相册 ID / 相册名
hwgallery list photos --limit 20
hwgallery list 相机 --limit 20
hwgallery list videos --page-size 50 --limit 10

# 查看某个文件的原图信息与下载 URL
hwgallery url <albumId> <uniqueId>

# 下载原图到默认图库目录（~/Pictures/华为云图库），校验 size + sha256
hwgallery download <albumId> <uniqueId>
# 指定输出目录
hwgallery download <albumId> <uniqueId> --out ~/Pictures/华为云图库
# 已存在且校验一致时重新下载（仍不覆盖已有文件，会另存为 name (1).ext）
hwgallery download <albumId> <uniqueId> --force

# 删除本地会话（不退出网页会话）
hwgallery logout
```

### 登录说明

- `hwgallery login` 会启动一个临时的 Chromium/Chrome 窗口并打开 `https://cloud.huawei.com/home`。
- 用户在窗口内完成登录（新设备可能需短信/邮箱验证）；脚本等待 `isLogin=1` + `loginSecLevel=2`（设备受信任）后通过 CDP `Network.getAllCookies` 抓取会话，关闭窗口并删除临时 profile。
- 会话保存到 `~/.config/hwgallery/session.json`，目录权限 `0700`、文件权限 `0600`；**不保存账号密码**。
- 会话 cookie 是 session-only，靠心跳（~300s，GUI 阶段）保活；过期后重新 `hwgallery login`。
- 可用 `HWGALLERY_AUTH_BROWSER=/path/to/chrome` 指定浏览器；`HWGALLERY_CONFIG_DIR` 可覆盖配置目录（测试用）。

### 只读边界

CLI 只会调用：`getHomeData`、`heartbeatCheck`、`galleryStatInfo`、`queryAlbumInfo`、`getSimpleFile`、`queryCloudFileName`、`getSingleUrl`、`getThumbLcdUrl`，以及带 Cookie 的 GET 下载。**没有任何上传、删除、移动、收藏、分享等写接口。**

## 已验证的接口要点（详见 docs/research.md）

- `getSimpleFile` 请求参数 `type` 是虚拟相册选择：1 所有照片 / 2 所有视频 / 3 我的收藏 / 4 回收站；指定具体 `albumId` 时 `type` 被忽略。
- 返回项 `fileType`：1 照片、4 视频、5 动态照片、9 HEIC。
- `hasMore` 不可信（永远 false）；按 `currentNum += 本页条数` 翻到短页/空页，`uniqueId` 去重。
- 缩略图只能用 `getThumbLcdUrl` + `lcd` 嵌套 body（hwcloudpd 的扁平写法返回 code=2）。
- 原图下载 URL 是 `cloud.huawei.com/proxy/v1/...` 代理地址，**必须带会话 Cookie**（无 Cookie 401），支持 Range（206）；下载后可用 `queryCloudFileName` 的 `size` 和 `sha256` 校验。
- 响应头会轮换 `CSRFToken`；客户端已处理并写回会话文件。

## 测试

```bash
cargo test
```

- 单元测试（10）：traceId 形态、会话存储权限/校验、下载文件名清洗、Content-Range 解析、CDP cookies 解析。
- mock HTTP 集成测试（8）：分页忽略 hasMore 并在短页停止、跨页去重、CSRF 轮换落盘、401 映射、device_id 解析、下载续传与 sha256 校验等。默认不打真实网络。

## 目录

```
src/main.rs      CLI 入口（login/logout/stat/albums/list/url/download）
src/lib.rs       库入口
src/browser.rs   弹出浏览器登录（Chromium/Chrome + CDP）
src/session.rs   会话存储（0600）、校验
src/client.rs    只读 API 客户端、分页 Pager、带 Cookie 下载流
src/models.rs    数据模型与 fileType/type 语义映射
src/download.rs  原图下载、.part 续传、size+sha256 校验、不覆盖已有文件
docs/plan.md     项目计划（M0-M5）
docs/research.md 接口调研与只读 POC 记录
tests/mock_api.rs mock HTTP 集成测试
```

## 许可证

- 本项目自身代码：**GPL-3.0-or-later**，全文见 [LICENSE](LICENSE)。
- `third_party/libheif`、`third_party/libde265`：**LGPL-3.0-or-later**，许可证全文见各自目录下的 `COPYING`。
- 本项目静态链接上述 LGPL 库；发布二进制（如 `.deb`）时随附 GPL/LGPL 许可证全文，完整源码、依赖锁定（`Cargo.lock`）与构建脚本（`scripts/build-deb.sh`、`build.rs`）均在本仓库公开，可按说明重新编译/重新链接。
- 第三方应用图标/设计稿中的占位插画为本仓库自制；字体（LXGW WenKai、HarmonyOS Sans SC、Chivo Mono）不随仓库分发，运行时按各自许可证从系统加载。

## 限制与风险

- 非官方接口，华为改版即可能失效；请勿用于批量抓取、绕过配额或分享账号会话。
- 下载前不做磁盘空间预检，不要自动全量同步；CLI 只下载指定项。
- HEIC 原图下载后由系统查看器打开（GUI 阶段再处理预览）；动态照片按普通文件下载。
- `getSimpleFile` 偏移分页在删除时会错位；翻页用 `uniqueId` 去重，必要时刷新。
- 没有 `hwcloudpd` 代码复用（其仓库无 LICENSE）；实现依据实测协议行为与公开的 Cloud-Space-API 文档。
