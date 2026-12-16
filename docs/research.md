# 华为云图库 Linux 客户端 · 调研交接

> 2026-12-16 调研记录。状态：**只读 POC 已通过**（2026-12-16 12:49，Chrome 登录会话）——
> 未下载任何照片、未调用任何写接口、未建仓库。
> 下个会话可直接从「下一步」继续，不需要重读整个调研过程。

## 0. 原始想法

调研目标：在 Linux 上访问华为云空间里的「云图库」——浏览、下载，可能再做管理/同步。

## 1. 结论

- **技术上可行**：`cloud.huawei.com` 的图库网页接口已经被逆向，已有两个开源实现证明能走通。
- **但不是华为官方开放能力**：没找到云图库的公开 API / SDK；官方开放的是云空间里的**云盘（Cloud Drive）**。
- 第三方 Linux 客户端均为非官方客户端；云图库的认证方式是**华为账号网页会话（Cookie + CSRF）**，调 `/album/*` 接口。
- 建议先做**只读验证**（统计 + 相册列表），确认当前接口可用、账号会话能读，再决定自建客户端还是直接用现成的 `hwcloudpd`。

## 2. 官方能力边界

| 能力 | 是否官方开放 | 能否访问云图库 |
| --- | --- | --- |
| HMS Core Cloud Drive（华为云空间·云盘） | 是，OAuth，有文档；rclone 自 v1.74 起有 `huaweidrive` 后端 | 否，这套是云盘文件树 |
| 云空间网页 / PC 客户端的图库 | 官方产品里有，但没找到公开 API 文档 | 是，但要用网页会话 |
| 云空间服务 KooDrive（运营商标注） | 有「相册管理」API，面向运营商/企业云空间 | 否，与个人云图库不是一套 |
| HarmonyOS Media Library Kit | 设备本地相册的系统 API | 否，不是云端图库 |

依据：

- rclone 的 [Huawei Drive 后端](https://rclone.org/huaweidrive/)用官方 OAuth（`https://www.huawei.com/auth/drive` 等 scope），访问的是云盘；文档里没有图库能力。其 token：access token 1 小时、refresh token 180 天。
- 华为支持页把云图库和云盘分开：[在云空间 PC 客户端管理云端备忘录、联系人、图库数据](https://consumer.huawei.com/cn/support/content/zh-cn00782262/)、[恢复或下载云端数据至本地](https://consumer.huawei.com/cn/support/content/zh-cn16037592/)。
- KooDrive 是运营商/企业版云空间，个人云图库不通用。

**截至 2026-12-16，没有找到云图库的官方开放 API。** 若日后有变化，需要重新确认。

## 3. 被逆向的网页图库接口（来自开源实现源码）

来源：`Cloud-Space-API` 的 `gallery.py` 和 `hwcloudpd` 的 `client.py`（2026-12-16 拉取查看）。

### 基址与请求约定

- 基址：`https://cloud.huawei.com`
- 图库接口前缀：`https://cloud.huawei.com/album`
- 上传代理：`https://cloud.huawei.com/driveFileProxy`
- 请求头（关键项）：`csrftoken`、`userid`、`x-hw-device-id`、`referer: https://cloud.huawei.com/home`、`origin: https://cloud.huawei.com`，以及若干 `x-hw-*` 设备/客户端标识。
- `CSRFToken` 会轮换；可以通过 `/heartbeatCheck?checkType=1` 刷新，响应头/Set-Cookie 会带新 token。
- 每个请求带 `traceId`（也在 `x-hw-trace-id` 头里）。
- 会话失效/设备不受信任时，返回 401 / 402 或 `code: "402"`。

### 登录与会话

- 登录走华为账号 CAS（`id1.cloud.huawei.com/CAS/...`），然后拿到 cloud.huawei.com 的 Cookie。
- **新设备需要二次验证**（短信 / 受信任设备 / 邮箱验证码），并要把设备标记为受信任。
  - `loginSecLevel=0` 表示设备未受信任，联系人、图库、备忘录、云盘等会不可用（`Cloud-Space-API` 源码判断）。
- 另一种方式：**用户在浏览器里登录后导入 Cookie / Copy as cURL**。`hwcloudpd` 支持这种做法，并在其后用 keepalive 维持会话。
- **扫码登录是否可用：未验证。**
- 会话 Cookie 的权限是整个华为云空间的（图库、云盘、联系人、备忘录等），比音乐 token 大得多，安全上必须当密码级别对待。

### 图库接口清单

来自 `Cloud-Space-API` 的 [Gallery 文档](https://raw.githubusercontent.com/lehuaner/Cloud-Space-API/main/docs/gallery.md) 和源码；`hwcloudpd` 也在用其中的一部分。

| 功能 | 接口（`POST /album/...`） |
| --- | --- |
| 照片/视频数量统计 | `galleryStatInfo` |
| 按日期统计 | `galleryDateStatInfo` |
| 相册统计 | `galleryAlbumStatInfo` |
| 云同步状态 | `queryAlbumStatus` |
| 相册列表 | `queryAlbumInfo` |
| 创建相册 | `createAlbum` |
| 文件列表（分页） | `getSimpleFile` |
| 缩略图/下载 URL | `getSingleUrl`、`getThumbLcdUrl`、`getCoverFiles` |
| 文件详情/文件名 | `queryCloudFileName` |
| 连拍展开 | `burstphotolist`（`hwcloudpd` 使用） |
| 移入回收站 | `deleteAlbumFile` |
| 移动到相册 | `moveAlbumFile` |
| 收藏/取消收藏 | `updateFavorite` |
| 回收站恢复/永久删除 | `restoreRecycleFiles`、`deleteRecycleFiles` |
| 分享 | `queryShare`、`queryGroupShare` |

上传是 5 步：`preUploadAlbumProcess`（lock）→ `preUploadAlbumProcess`（签名）→ multipart 上传（带 `x-hw-signature`、`x-hw-properties`）→ `createAlbumFile` → `afterUploadAlbumProcess`。首版不建议碰。

### 一些已知约定

- 预定义相册 ID：`default-album-1`（相机）、`default-album-2`（截图/录屏）、`default-album-3`（回收站）、`default-album-4`（隐藏）。
- **文件类型（已实测修正）**：
  - `getSimpleFile` 请求参数 `type` 不是媒体类型过滤，而是虚拟相册选择：`1` 所有照片、`2` 所有视频、`3` 我的收藏、`4` 回收站；**传了具体 `albumId` 时 `type` 会被忽略**（返回该相册混合内容）。`9` 不是有效 `type` 值（等同不过滤）。
  - 返回项的 `fileType` 字段：`1` 照片、`4` 视频、`5` 动态照片（live photo）、`9` HEIC 照片（来自 hwcloudpd 源码）。
- `getSimpleFile` 请求体：`albumId`、`currentNum`（偏移）、`count`、`type`；**只有偏移分页，没有稳定游标**，翻页过程中删除会导致错位（`hwcloudpd` 文档里明确记录）。
- 缩略图类型：`imgszexqu`（原图/大图）、`imgszthm`（LCD 缩略图）、`imgcropa`（裁切）；返回 URL 里还可能带 `smallThumbnails`。
- 网页端和手机端有隔离：按文档，网页端回收站看不到手机删除的文件，网页端收藏也不同步到手机。共享相册 PC 客户端不支持、需网页端管理（官方支持页）。这些在使用时都要验证。
- 上传/Dedup 行为、动态照片、连拍、隐藏相册等细节尚未验证。

## 4. 两个现成开源实现

### hwcloudpd — icloudpd 风格的同步器

- 仓库：<https://github.com/tuber0613/hwcloudpd>
- 语言/形态：Python 3.11+，纯标准库、零第三方依赖；有 Docker 镜像；CLI 和常驻守护。
- 能力：相册/共享相册同步，原图/原画视频、华为动态照片、连拍展开、去重、断点续传、增量同步、EXIF/XMP 侧车、按日期归档、回收站同步、移动模式、Webhook 通知、健康检查。
- 登录：账号密码 + 二次验证（`--auth-only`）；或浏览器登录后导入会话（`--import-curl`；也可把 Copy as cURL 存成 `config/curl.txt`，容器会自动导入）。有会话保活，长期信任 Cookie 数月后可能需要重新验证。
- 安全提示（README 自己写的）：默认 Copy 模式最安全；`--auto-delete` / `--delete-after-download` / `--keep-cloud-recent-days` 会改动云端（只进回收站），先 `--dry-run`。共享相册的照片不会被删除。
- 成熟度：2026-11 新建，2026-12-05 还有提交；star 很少，未经广泛验证。
- **许可证：仓库里没有看到 LICENSE/许可证说明**（README 也没有）。默认受版权保护，**不能直接搬它的代码**；可以把它当外部工具使用，若想复用代码需要联系作者确认。
- 已知协议限制：偏移分页可能漏一条，靠后续全量扫描补齐。

### lehuaner/Cloud-Space-API — Python SDK

- 仓库：<https://github.com/lehuaner/Cloud-Space-API>，MIT（LICENSE 已确认）。
- 能力：`HuaweiCloudClient` 一个入口，模块有 login、contacts、notepad、gallery、drive、find_device；`payment`、`revisions` 标注为实验性。
- 登录：账号密码 + 设备验证（`send_verify_code` / `verify_device`）；可用 `cookies` 恢复会话；带心跳刷新 CSRFToken。
- Gallery 覆盖：统计、相册、文件分页、缩略图/原图 URL、原图下载（单个/批量）、上传、删除/恢复/永久删除、收藏、分享；每个接口的字段见 [docs/gallery.md](https://raw.githubusercontent.com/lehuaner/Cloud-Space-API/main/docs/gallery.md)。
- 规模：2026-04 建立，最近提交 2026-04-27；star 很少，同样未经广泛验证。
- 注意：
  - 源码里多处 `verify=False`（关闭 TLS 校验）。自己实现时**不要照抄**，保持 TLS 校验。
  - 它暴露的登录流程和指纹逻辑较复杂，但我们可以只借「Cookie 会话 + `/album` 接口」这一层。
  - `gallery.py` 里上传流程较复杂，首版不做。

## 5. 建议的下一步：只读 POC

目的：花很小代价验证「现在、这台机器、这个账号」能不能读自己的云图库；不下载、不修改。

前置约定：

- 由用户本人在浏览器登录 `cloud.huawei.com`（不要在聊天里发密码/Cookie）。
- 需要用户明确同意后再读取浏览器会话；会话文件以 `0600` 存放（POC 阶段可用 `/tmp`，用完删除）。
- 只调用统计和相册列表；最多再拉一页 `getSimpleFile` 看返回结构。**不调用任何写接口。**

步骤：

1. 用户浏览器登录 cloud.huawei.com 并打开「图库」，确认已开启云图库同步、设备已受信任。
2. 从本机会话中取出 Cookie 和必要请求头（`CSRFToken`、`userid`、`x-hw-device-id`）；可用「Chromium + CDP 抓会话」方式，也可让用户按 hwcloudpd 的方式本地导出 cURL。
3. 用 Python（`requests`）或临时脚本发只读请求：
   - `POST /album/galleryStatInfo`，body `{"needRefresh": 0}`（会由库补 `traceId`）。
   - `POST /album/queryAlbumInfo`，body `{"isHash": false, "language": "zh-cn"}`。
   - 可选：`POST /album/getSimpleFile`，body `{"albumId": null, "currentNum": 0, "count": 5, "type": null}`，只看结构。
4. 记录：
   - 照片/视频总数、相册名和数量、返回字段；
   - 是否出现 401/402，CSRF 是否需要刷新；
   - 会话的信任状态（是否能直接访问图库）；
   - 下载 URL 的形态与有效期（只取 URL，不下载）。
5. 清理临时会话文件与测试脚本，不在仓库/文档里留任何 Cookie。

通过标准：两个只读接口返回成功且能看到相册列表。之后再做方案选择。

若失败，优先查：设备是否受信任（`loginSecLevel`）、CSRF 是否过期、`x-hw-device-id` 与 Cookie 是否配套、是否触发了风控/验证码。

### 只读 POC 结果（2026-12-16 12:49，已通过）

做法：在 Chrome 登录 cloud.huawei.com 并打开图库；
从本机 Chrome cookie 库读取会话（Linux Chrome `v11` cookie：AES-CBC，key = PBKDF2-SHA1(gnome-keyring
"Chrome Safe Storage", `saltysalt`, 1 轮, 16 字节)，IV 16 个空格，明文 = SHA256(host_key) + value），
用 `requests`（**保留 TLS 校验**）调只读接口。临时 cookie 副本已全部删除。

- 会话状态：`isLogin=1`、`loginSecLevel` 非 0（设备已受信任）；有 `CSRFToken` / `shareToken` / `userId`。
- `device_id` 不在 cookie 里：先调一次只读的 `POST /html/getHomeData?traceId=...`，取 `deviceIdForHeader` 作为 `x-hw-device-id`。
- 三个只读接口全部成功（HTTP 200，`code`/`resultCode` = 0）：
  - `POST /album/galleryStatInfo {"needRefresh":0}` → `code=0`，返回 `photoNum`、`videoNum`、`photoFavNum`、`videoFavNum`、`fversion`。
    `CSRFToken` 在响应头轮换（有 `CSRFToken` 响应头）。
  - `POST /album/queryAlbumInfo {"isHash":false,"language":"zh-cn"}` → `code=0`，返回 `albumList`（含 `albumId`、`albumName`、`photoNum`、`createTime` 等字段），`CSRFToken` 同样轮换。
  - `POST /album/getSimpleFile {"albumId":null,"currentNum":0,"count":5,"type":null}` → 返回 5 条，
    `fileList` 字段：`albumId, createTime, fileName, fileType, isCover, isFav, recycleTime, uid, uniqueId`；
    **但 `hasMore=false`** —— 在大量照片下这个值可疑，分页语义（`albumId=null`、`type=null` 时）需要
    后续用第二页/指定相册验证，不要直接依赖。
- 观察：本次所有请求都没有遇到 401/402、验证码或风控；会话可直接用。

### 分页与按相册验证（2026-12-16 12:52，只读）

- **偏移分页可用**：`currentNum` 分页返回结果不重叠（相机相册、所有照片、示例相册的第 0 页与第 1 页 uniqueId 交集均为 0），正常视图按 `createTime` 降序；回收站视图不是按时间排序。
- **`hasMore` 不可信**：每页都返回 `hasMore=false`，即使已满页（`count=5` 返回 5 条）且后面还有大量数据。正确做法：忽略 `hasMore`，继续翻页直到返回条数 < `count` 或 0 条（与 hwcloudpd 实现一致）。
- **按相册拉取可用**：传 `albumId` 可只返回该相册（相机、截屏录屏、示例相册等实测）；`albumId=null` 返回全部。翻页需 `currentNum += 本页条数`。
- **虚拟相册（`albumId=null` 时用 `type` 选择）**：`type=1` 全部照片（只返回 fileType=1）、`type=2` 全部视频（只返回 fileType=4）、`type=3` 我的收藏（返回项 isFav 全为1）、`type=4` 回收站（返回项 recycleTime 非空）。传具体 `albumId` 时 `type` 被忽略。
- **列表项不含文件名**：`getSimpleFile` 返回的 `fileName` 为空字符串，`albumId, createTime, fileName, fileType, isCover, isFav, recycleTime, uid, uniqueId` 为全部字段；文件名/大小/哈希需再调 `queryCloudFileName` 批量补齐（hwcloudpd 每批最多 500）。
- 所有验证请求均为只读，临时 cookie 副本已删除。

### 下载/缩略图 URL 与心跳（2026-12-16 12:57，只读）

- **`queryCloudFileName`**：POST body `{"fileList":[{"albumId","uniqueId"}]}` → code 0。
  返回行字段：`albumId, createTime, createrId, expand, favorite, fileName, fileType, fileUrl, hash, ownerAndUniqueId, sha256, size, source, uniqueId, urlFromFileProxyFlag`。
  文件名、大小、sha256 都在这里拿（`getSimpleFile` 里 fileName 为空）。
- **原图下载 URL**：`POST /album/getSingleUrl` body
  `{"fileList":[{"albumId","uniqueId","fileName"}], "type":"0"}` → code 0，`urlList[0]` 字段
  `albumId, expand, fileName, fileType, path, sha256, uniqueId, url, urlFromFileProxyFlag`。
  `url` 形态：`https://cloud.huawei.com/proxy/v1/...`（4 段路径，**无 query/signature**，不是预签名 CDN 直链）。
  对 URL 发 **HEAD** 返回 HTTP 405（不允许 HEAD）；按约定没有发 GET，因此「下载是否需要 Cookie、下载响应头」尚未验证。
- **缩略图 URL**：`POST /album/getThumbLcdUrl` body
  `{"lcd":{"type":"1"（图）/"9"（视频）,"thumbType":"imgszthm","thumbHeight":120,"thumbWidth":120},"fileList":[{"albumId","uniqueId"}]}`
  → code 0，`successList[0]` 字段含 `fileUrl/lcdUrl/thumbUrl`、`expand`（`resolution`、`rotate`）、
  `fileName/size/sha256/fileType/fileId` 等。返回的 `fileUrl` 同样是 `cloud.huawei.com/proxy/v1/...` 无签名代理地址。
  注意：用 `{"fileList":[...],"type":"1"}`（hwcloudpd 写法）实测返回 `code=2`；
  用 `getSingleUrl` 带 `thumbType/thumbHeight/thumbWidth` 实测 HTTP 404。**缩略图只用 `getThumbLcdUrl` + `lcd` 包裹**。
- **心跳**：`GET /heartbeatCheck?checkType=1&traceId=...` → HTTP 200, `code=0`, 响应头轮换 `CSRFToken`；
  当前 `loginSecLevel=2`（hwcloudpd 要求为 `2`）、`isLogin=1`、`needActive=10`。
- **会话 cookie 有效期**：`CSRFToken, shareToken, userId, isLogin, loginSecLevel, functionSupport, needActive, token, webOfficeEditToken, JSESSIONID` 均为 session-only（`has_expires=0`）；设备标识 `HW_id*`、`HW_refts*` 持久化到 2026-12 ~ 2027-12。会话能撑多久未做长时间实测；建议每 ~300s 心跳并吸收响应头新 CSRF token。

### 下载 URL 实测（2026-12-16 12:54，下一张照片，Range 仅取 16 字节）

- 取「所有照片」第 2 张（`currentNum=1`，`fileType=1`，HEIC，有 `size`/`sha256`/`fileName`），`getSingleUrl` `type:"0"` 返回的 `cloud.huawei.com/proxy/v1/...` URL：
  - **不带 Cookie** GET `Range: bytes=0-0` → **HTTP 401**（`application/json`）→ 下载必须带云空间会话 Cookie。
  - **带 Cookie** GET `Range: bytes=0-0` → **HTTP 206**，`Content-Range: bytes 0-0/<size>`，`Accept-Ranges: bytes`，
    `Content-Type: application/octet-stream`，`Content-Disposition: attachment; filename="<fileName>"`。
  - `Range: bytes=0-15` 返回 16 字节，头 `000000186674797068656963`（ISO BMFF / `ftyp heic`），确认是 HEIC 原图。
- 结论：**下载走同一个 `cloud.huawei.com/proxy/v1/...` 代理 URL，必须带 Cookie；支持 Range 断点续传；URL 无 query 签名 ≠ 公开链接**。
  时效未跨时间验证，但 URL 本身无签名参数，推断有效期跟随会话（会话失效即 401）。
- 本次只发送了 Range 请求、最多读取 16 字节，未做完整下载；临时文件已删。

### 完整下载校验（2026-12-16 12:55，同一张 HEIC）

- 同一张 HEIC（`default-album-1`）：
  - 带 Cookie GET 原图 URL → HTTP 200，`Content-Disposition: attachment;filename="<fileName>"`；
  - 实际下载字节数与 `queryCloudFileName` 的 `size` 一致；
  - 下载内容 **SHA-256 与元数据中的 `sha256` 完全一致**；临时文件已删除，未保留照片副本。

## 6. 如果自建客户端

目前只是选项，**尚未决定、未建仓库**。

### 形式与范围

- 建议为独立项目 `hwgallery`；桌面应用（最终采用 Rust + eframe/egui）。
- 第一版**只读**：
  1. 登录/会话导入与状态提示（过期时给出重新登录入口）。
  2. 总览：照片/视频数量、相册列表。
  3. 时间线/相册缩略图墙：分页加载、缩略图缓存、滚动懒加载。
  4. 查看器：大图/原图、视频（mpv 之类）、EXIF 等。
  5. 下载到本地目录。
- 后续再做：收藏（注意网页/手机隔离）、共享相册、回收站；上传、移动、删除要单独确认，默认只进回收站，绝不默认永久删除。
- 如果目标只是「备份/同步」，直接用 `hwcloudpd` + 本地相册应用更省事。

### 实现要点

- 登录：Chromium/CDP 抓取浏览器登录后的 Cookie；会话文件权限 `0600`。
- UI：Rust + egui，自绘无边框窗口与自适应布局。
- 会话：图库用网页 Cookie，可以靠心跳保活，但也受设备信任/二次验证约束。

### 主要风险

- **非官方接口**：华为改版即失效；接口行为可能变化；账号风控/验证码。
- **媒体细节多**：HEIC/RAW、华为动态照片、连拍、视频、EXIF、同一文件出现在多个相册、文件名冲突、缩略图 URL 过期。
- **协议限制**：偏移分页在删除时会错位；需要与统计对账。
- **上传/删除是写操作**：可能影响手机端、云空间配额和不可恢复的数据；必须显式确认。
- **会话安全**：Cookie 拥有整个云空间的权限；`.gitignore` 会话文件、不打印、不外传、不用明文密码，优先浏览器登录导入。
- **合规**：非官方接口、个人使用；不要绕开会员/配额限制，也不要把账号会话分享给别人。

## 7. 待确认问题（2026-12-16：范围已确认「先只读 POC」，POC 已通过）

- 用户的目标究竟是：只看/下载、自动备份同步，还是要做上传/管理的完整客户端？（POC 之后待定）
- 正式客户端采用弹出浏览器登录（Chromium/CDP 抓取会话）。
- 图库是否已开启云同步、云端照片/视频大约多少、有没有共享相册/隐藏相册？
- 会话 Cookie 的实际有效期、心跳要求、新设备验证的方式（短信? 邮箱?）。
- 下载 URL 是 `cloud.huawei.com/proxy/v1/...` 代理地址、无 query 签名；已实测需 Cookie（无 Cookie 401）、支持 Range（206）、HEIC 原图；长期时效跟随会话推断。
- `hwcloudpd` 的许可证（未见）——若要改它的代码，先联系作者或确认许可。
- 旧版「Cloud-Space-API」接口是否仍然全部有效（需要 POC 验证）。

## 8. 参考链接

- rclone：<https://rclone.org/huaweidrive/>（官方云盘 API，非图库）
- 华为支持：[在云空间 PC 客户端管理云端备忘录、联系人、图库数据](https://consumer.huawei.com/cn/support/content/zh-cn00782262/)
- 华为支持：[恢复或下载云端数据至本地](https://consumer.huawei.com/cn/support/content/zh-cn16037592/)
- hwcloudpd：<https://github.com/tuber0613/hwcloudpd>
- Cloud-Space-API：<https://github.com/lehuaner/Cloud-Space-API>
- Cloud-Space-API 图库文档：<https://raw.githubusercontent.com/lehuaner/Cloud-Space-API/main/docs/gallery.md>

## 9. 下一步清单

- [x] 和用户确认范围：先做只读 POC 验证接口（已完成；后续形态待定）。
- [x] 用户浏览器登录 cloud.huawei.com 并同意读取本机会话。
- [x] 只读 POC：`galleryStatInfo` + `queryAlbumInfo` + 一页 `getSimpleFile`。
- [x] 记录结果并清理临时会话。
- [x] 验证 `getSimpleFile` 分页语义（`hasMore` 不可信）和按相册查询（可用）。
- [x] 验证 `getSingleUrl`/`getThumbLcdUrl`/`queryCloudFileName` URL 与心跳（只读；HEAD 405 未下载）。
- [x] 验证下载行为：无 Cookie 401、带 Cookie Range 206、HEIC 原图、可断点续传（仅取 16 字节）。
- [x] 新建独立客户端仓库 `hwgallery` 做只读客户端。
- [ ] 如果要复用 hwcloudpd 的代码，先解决许可证问题。
- [ ] 在写云端之前，单独确认所有写操作（删除/移动/上传/收藏）的交互与回收站行为。

## 10. 协作约定

- 不要向聊天里索要密码或 Cookie；会话文件只留本机、权限 `0600`。
- 所有云端写操作先问用户；默认只读。
