# hwgallery 计划（2026-12-16 草案）

> Linux 个人自用、**只读**的华为云图库客户端。目标：浏览时间线/相册 → 看缩略图 → 看大图/视频 → 下载原图到本地。
> 不做：上传、删除、移动、收藏等任何云端写操作；不做常驻同步守护进程；不复制 hwcloudpd 代码（无 LICENSE）。
> 接口依据：`huawei-gallery-research.md`（2026-12-16 只读 POC + 分页 + URL/下载 + 完整下载 sha256 校验，全部通过）。

## 已确认决定（2026-12-16）

- 方案 **B**：自建独立只读客户端 `hwgallery`，不做云端写操作。
- **登录方式**：**弹出浏览器登录**——临时 Chromium/Chrome profile + CDP 抓取登录后的 cookies；不是内嵌 WebView，也不读取主浏览器的 profile。
- **本地图库目录**：不放在 `Downloads`（容易误删）；默认 **`~/Pictures/华为云图库`**，设置里可改。
- **UI 要单独走一轮设计**：先出设计方向和界面规格，确认后再写 GUI 代码（见 M2）。

## 已验证的接口事实（实现时直接照这个，不要重新摸索）

- 基址 `https://cloud.huawei.com`，接口前缀 `/album`；所有请求带 `traceId`（body + `x-hw-trace-id`）与固定 Web 头（`x-hw-device-*`、`csrftoken`、`userid`、`x-hw-device-id`）。
- `device_id` 不在 cookie：先 `POST /html/getHomeData?traceId=...` 取 `deviceIdForHeader`。
- 必带 cookie：`CSRFToken`（或 `shareToken`）、`userId`、`isLogin`、`loginSecLevel`（必须为 `2`，0 表示设备未受信任）、`JSESSIONID` 等。全部是 **session-only**。
- `CSRFToken` 在响应头轮换：每个响应检查 `CSRFToken` 响应头、更新内存 token（`heartbeatCheck` 也会轮换）。
- 只读接口清单：
  - `POST /album/galleryStatInfo` `{"needRefresh":0}` → `photoNum/videoNum/photoFavNum/videoFavNum/fversion`
  - `POST /album/queryAlbumInfo` `{"isHash":false,"language":"zh-cn"}` → `albumList`（含 `albumId/albumName/photoNum/createTime` 等）
  - `POST /album/getSimpleFile` `{"albumId","currentNum","count","type"}` → `fileList`（字段仅 `albumId/createTime/fileName(空)/fileType/isCover/isFav/recycleTime/uid/uniqueId`）
  - `POST /album/queryCloudFileName` `{"fileList":[{albumId,uniqueId}]}` → 补 `fileName/size/sha256/hash/fileType/expand/fileUrl` 等
  - `POST /album/getSingleUrl` `{"fileList":[{albumId,uniqueId,fileName}],"type":"0"}` → 原图代理 URL
  - `POST /album/getThumbLcdUrl` `{"lcd":{"type":"1"图/"9"视频,"thumbType":"imgszthm","thumbHeight":120,"thumbWidth":120},"fileList":[{albumId,uniqueId}]}` → `successList` 含 `fileUrl/lcdUrl/thumbUrl/expand(resolution,rotate)/fileName/size/sha256`
  - `GET /heartbeatCheck?checkType=1&traceId=...` → `code=0`，建议每 ~300s 一次
- 关键坑（都已实测）：
  - `getSimpleFile` 的 `type` 是虚拟相册选择：`1` 所有照片、`2` 所有视频、`3` 我的收藏、`4` 回收站；**传具体 `albumId` 时 `type` 被忽略**；`9` 无效。
  - 返回项 `fileType`：`1` 照片、`4` 视频、`5` 动态照片、`9` HEIC。
  - `hasMore` **永远 false**（满页也 false）→ 不能信；`currentNum += 本页条数` 翻到短页/空页为止，用 `uniqueId` 去重防错位/死循环。
  - 正常列表按 `createTime` 降序，回收站视图不按时间排。
  - 缩略图必须用 `getThumbLcdUrl` 的 `lcd` 嵌套 body；hwcloudpd 的扁平写法返回 `code=2`，`getSingleUrl` 带缩略图参数返回 404。视频用 `lcd.type="9"`。
  - 下载 URL 是 `cloud.huawei.com/proxy/v1/...` 代理地址（无签名 query）；**必须带会话 Cookie**（无 Cookie 401）；支持 `Range`（206）；完整下载已验证 HTTP 200、size 与元数据一致、sha256 与元数据一致。
  - `galleryStatInfo`、`queryAlbumInfo`、`heartbeatCheck` 都会轮换 `CSRFToken`。
- 会话 cookie 全部 session-only；`HW_id*` 设备 cookie 持久到 2026-12~2027-12。会话长期存活未实测，心跳是推荐做法。

## 技术选型（建议）

- **Rust + eframe/egui 0.37**：自绘跨平台界面；已有 Rust 工具链。
- HTTP：`reqwest`（rustls-tls，**保留 TLS 校验**）+ `serde`/`serde_json` + `sha2`；不引入任何关闭验证的写法。
- 图像：`image`（JPEG/PNG/WebP）解码缩略图与大图预览；HEIC 原图不依赖解码库，下载后交 `xdg-open`/系统查看器（后续可选 libheif）。
- 视频：规划用 mpv 播放（只读，本地临时播放）。
- 本地缓存：`~/.cache/hwgallery/`（缩略图磁盘缓存 LRU、相册与列表元数据 JSON 缓存）；配置/会话：`~/.config/hwgallery/`（session 文件权限 `0600`）。
- 不做数据库依赖；元数据用 JSON 文件，刷新按 `fversion` 或手动刷新。
- 独立仓库 `hwgallery`。

## 模块划分

```
src/main.rs        入口、CLI 子命令（stat/albums/list/download/login）
src/session.rs     会话保存/加载（session.json 0600）、心跳、CSRF 轮换、过期/402 处理
src/client.rs      /album/* 只读 API、traceId、固定 headers、分页迭代（去重/短页停止）、错误映射
src/models.rs      Album / MediaItem / MediaKind / Session
src/cache.rs       缩略图磁盘缓存 LRU + 元数据缓存
src/download.rs    原图下载（带 Cookie、Range 续传、.part、size+sha256 校验）
src/gui.rs         egui：侧栏（虚拟相册 + 相册列表）、缩略图墙（虚拟滚动/懒加载）、查看器、下载进度、状态栏
src/mpv.rs         视频播放（mpv，规划中）
src/browser.rs     弹出浏览器登录：临时 Chromium/Chrome profile + CDP，等登录完成抓 cookies
```

## 里程碑

### M0 — 项目骨架与协议固化（0.5 天）
- 建仓库、Cargo 工程、模块空壳、配置目录约定。
- 把本计划和 `huawei-gallery-research.md` 放进仓库 `docs/`（不放任何真实会话值）。
- 验收：`cargo check` 通过，`hwgallery --help` 可用。

### M1 — API 客户端 + CLI（1～1.5 天）
- 弹出浏览器登录：起临时 Chromium profile + CDP，导航到 cloud.huawei.com，等用户完成登录（含新设备二次验证，`loginSecLevel` 到 2）后由 CDP 抓 cookies，存入 `~/.config/hwgallery/session.json` 0600，关浏览器删临时 profile。
- 实现 `getHomeData` 取 device_id、`heartbeatCheck`、`galleryStatInfo`、`queryAlbumInfo`、`getSimpleFile`（分页）、`queryCloudFileName`、`getThumbLcdUrl`、`getSingleUrl`；CSRF 轮换、401/402 错误。
- CLI：`login`、`logout`、`stat`、`albums`、`list <album|virtual>`、`url <albumId> <uniqueId>`、`download <albumId> <uniqueId> [--out dir]`。
- 测试：mock HTTP 服务器覆盖分页去重、hasMore=false 满页继续、CSRF 轮换、401/402；默认不打真实网络。
- 验收：`stat`/`albums` 返回正常；`download` 下载一张 HEIC 且 size/sha256 与 `queryCloudFileName` 一致；CLI 全程只读。

### M2 — UI 专门设计一轮（先设计，后写码）
- 内容：
  - 信息架构：侧栏（所有照片/所有视频/我的收藏/回收站只读/相册列表）、缩略图墙、查看器、下载队列/进度、设置、登录/会话过期/设备未信任等状态页。
  - 视觉方向：2～3 个风格方向（明/暗、密度、字号字重、缩略图比例与圆角、徽标：视频/HEIC/动态照片/收藏、空态/加载/错误态）；确认后定一套。
  - 交互规格：滚动懒加载/预取、多选与单开、查看器键位与缩放、视频控制、批量下载流程与冲突提示、键盘快捷键。
  - 交付物：设计稿（静态效果图）+ 界面规格文档；你确认后才进入 GUI 实现。
- 验收：方向选定 + 关键页面（图库网格/相册/查看器/下载/登录与过期/设置）设计稿和交互规则确认完毕。

### M3 — UI 骨架：侧栏 + 缩略图墙（2～3 天）
- egui 窗口：左侧固定栏（所有照片/所有视频/我的收藏/回收站（只读）/相册列表）；主区缩略图网格。
- 虚拟滚动 + 懒加载：按页拉列表、滚动到底自动下一页（短页停止）、`uniqueId` 去重；缩略图按需下载、磁盘缓存、LRU 上限、并发限制、失败占位。
- 内存与线程：后台 worker 拉图和页数据，UI 线程只贴图；限制并发（如 4～6）与解码尺寸。
- 验收：启动后能浏览相机相册并连续滚动数千项不卡死；相同缩略图二次进入不重复请求；缓存优先，不为展示多打接口；无写接口。

### M4 — 查看器与下载（1～2 天）
- 点击缩略图打开查看器：大图预览（LCD/大图缩略图）、视频用 mpv 播放、左右键切换、Esc 关闭、信息栏显示文件名/时间/大小/类型/相册/分辨率/旋转。
- 单张下载：落到本地图库目录（默认 `~/Pictures/华为云图库`，可改）→ 带 Cookie 下载（.part + Range 续传）→ 校验 size+sha256 → 显示进度与成功/失败。
- 批量下载（选中多张）放 M5 或 M4 尾。
- 验收：查看 HEIC/JPEG、播放视频；下载文件与云端元数据 sha256 一致；错误可见（401 引导重登录、402 提示设备信任）。

### M5 — 打磨与测试（1～2 天）
- 会话过期体验：状态栏/横幅提示 + 一键重新登录；心跳 300s 后台；CSRF 响应头更新。
- 设置：本地图库目录、缓存上限、并发数；窗口尺寸/布局记忆。
- 重试/超时/退避、限速抖动、请求日志（脱敏，绝不打印 token/cookie）。
- 测试：核心逻辑单测 + 若干集成测试（mock）；`cargo test` 通过；README + 安装脚本。
- 验收：重启应用不重复拉全量（缓存），重新登录流程顺畅；文档写清限制与风险。

## 主要风险与对策

- **非官方接口**：华为改版即失效；全部接口收敛在 `client.rs`，错误显式提示；协议细节留在 docs，改版时只改一处。
- **安全**：会话文件 0600、不打印/不提交/不写日志；不外发；只读白名单只允许列表/详情/URL/心跳/getHomeData；不实现任何写接口。
- **设备信任**：`loginSecLevel` 必须为 2；为 0 时 UI 明确提示去浏览器完成设备信任验证（402/受限）。
- **偏移分页错位**：删除后偏移会变；`uniqueId` 去重 + 与统计对账；接受少量偏移但刷新可补齐；不做后台并发翻页。
- **HEIC/动态照片/连拍**：缩略图是服务端 JPEG，墙可显示；查看器 HEIC 原图先系统打开，`fileType=5` 动态照片当普通图并标记；连拍 v1 不展开。
- **性能**：虚拟滚动、缩略图磁盘缓存 + 内存纹理上限、后台并发下载、请求间隔抖动。
- **会话寿命**：全部 session-only，心跳保活；浏览器关闭不影响我们落盘的 session（服务端过期前）；过期需重新导入，UI 做好提示。
- **下载文件重名**：按 `fileName` 落盘；冲突时加 `(1)` 后缀，校验失败不覆盖不删除用户已有文件。
- **磁盘空间**：全量图库可能远超本机剩余空间，下载前显示所需空间/剩余空间，支持只下选中项（v1 不自动全量同步）。

## 仍待确认

1. **技术栈**：Rust + egui（推荐）还是 Python/GTK？
2. **本地图库目录**默认 `~/Pictures/华为云图库` 是否 OK？（可改）
3. **v1 范围确认**：只做浏览（时间线/相册/收藏/回收站只读）+ 查看 + 单张/批量下载；不做上传/删除/移动/收藏/共享。
4. **UI 设计交付形式**：静态效果图（2～3 方向）+ 规格文档，还是还要可交互原型？

## 下一步

登录方式、图库目录、UI 设计轮次已按你的意见改入计划。确认剩余几点（或直接说"按默认来"），我建 `hwgallery` 仓库，从 M0 + M1 开始，先出可运行的 CLI 验证链路；UI 设计在 M1 后单独一轮。

## 进度

- 2026-12-16：M0 + M1 完成，18 个测试通过；CLI 真实接口验证通过（统计、相册、分页、下载 HEIC 且 sha256 一致）；弹出浏览器登录已实跑验证通过。
- 2026-12-16：M2 UI 设计完成。方向 A · 墨与朱已选定；按反馈去掉主区底栏/HEIC 标识、支持亮暗双模式、主题按钮改为左下角纯图标。已出全部页面效果图（主界面/查看器/下载队列/设置/登录/会话过期/状态反馈，各含深浅两版）+ `design/ui-spec.md` 界面规格。下一步：确认规格后开始 M3 GUI 实现。

- 2026-12-16 晚：M3 GUI 第一版实现并编译通过（Rust+egui 0.37，方向 A，亮/暗、侧栏/相册/虚拟滚动网格/懒加载 + 磁盘缩略图缓存/搜索/多选/查看器/下载队列/设置/登录欢迎页/401/402 提示条）。真实数据界面需重新登录后验证（开发中途会话过期）。已知待办：视频 mpv 播放、缓存上限 LRU 自动清理、磁盘空间预检、文件夹选择器、窗口状态记忆。
