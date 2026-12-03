# backend-rust（Rust + axum）

Penpot 的 Rust 后端，用绞杀者模式逐步承接 `backend/`（Clojure/JVM）的职责。

## 当前状态

**M0 工作区基线、M1 `transit`（离线部分）、M2 `errors` + `config`、M3 `rpc` 骨架、
M4 `session`、M5 `storage`（离线部分）、M6 `worker`（Redis 队列已验、PG 待验）、
M7 `ws`、M9 `rpc` 鉴权接线、M10 `db`/`pg` 基础、M11 worker PG 仓储、
M12 storage PG 仓储、M13 storage GC 执行器、M14 worker 的 `tasks-gc`/`session-gc`
PG 服务、M15 worker 的 `run-webhook` 与 `httpclient`、M16 worker 的 `objects-gc`、
M17 `mailer`、M18 登录纵切、M19 仪表盘只读命令、M20 内置模板、M21
项目写操作、M22 文件元数据写操作、M23 团队回收站、M24 文件搜索、M25
设置页资料写操作、M26 访问令牌/MCP key、M27 团队 webhook 设置、M28
团队/成员/邀请管理与 M29 团队邀请创建/邀请邮件、M30 团队邀请接受
`verify-token`、M31 注册与邮箱验证闭环、M32 密码恢复闭环、M33 资料邮箱
变更闭环、M34 文件评论纵切、M35 文件打开只读纵切、M36 storage 文件
数据读取、M37 文件 ETag/304、M38 文件 feature 兼容检查完成
（2026-11-30），M39 只读查看器纵切、M40 老客户端 fdata realize、M41
主模块环境与 `logout` 探针、M42 分享链接写操作、M43 页面读取与分享
链接读路径、M44 文件库引用只读命令、M45 文件库关联写操作、M46
文件统计、M47 文件摘要、M48 文件共享开关、M49 团队共享文件完成
（2026-11-30），M50 库同步静默期、M51 文件快照列表、M52 快照元数据写、
M53 快照预览、M54 团队列表、M55 团队统计与 SSO 探针、M56 仪表盘
缩略图数据、M57 对象缩略图列表、M58 对象缩略图删除、M59 multipart
上传解析完成（2026-11-30）；M60–M376 见下方逐项条目（M376 复制文件
pointer 分片完成，2026-12-03）。**

- 工作区：`Cargo.toml`（resolver 3、成员 `crates/*`）、`Cargo.lock`、`rust-toolchain.toml`（stable）、
  `.gitignore`（`target/`、`fixtures/online/`）与本地 `Makefile` 已就位。
- M1 已有：`crates/transit` 的 reader/writer/cache/value、transit-js 金样本语料、畸形输入与
  proptest round-trip；金样本 103 条，缓存长度按 UTF-16 code unit 计数；URI 写
  `["~#uri", …]` 以对齐 Penpot 的 handler。
  `serde_json` 打开 `float_roundtrip`，保证写出的浮点数能逐字节读回。
- T1.6 已落成 `crates/transit/TODO-ONLINE.md`：10 项待真实应答确认的形态与 4 项离线定案。
  真实语料（C2）需要 devenv；采到后只回填金样本，不改当前代码路径。
- M2 已有：`crates/errors` 逐分支对齐 `backend/src/app/http/errors.clj`（401/403/405/400/409/413/
  429/404/500/503/504），`Cause` 同时覆盖受控错误、PostgreSQL、IO 与包装异常；`HttpError`
  实现 axum `IntoResponse`，map body 用 verbose transit 并标 `application/transit+json`。
  `crates/config` 解码 18 个 `PENPOT_*` 键、应用 `enable-`/`disable-` 与两条派生 flag；
  未识别键进 `Config::unknown`，再由 `pending` / `unrecognized` 区分「schema 已定义、尚未接」与
  真未知；schema 中尚未接的键进 `PENDING_KEYS`，两边增删都会让测试失败。
- M3 已有：`crates/rpc` 的三组路由（`/api/main/methods`、`/api/rpc/command`、`/api/management/methods`）
  与 4 条 308 重定向；`Registry` + `AuthPolicy`（默认要求登录）、薄参数 schema、query/transit body
  合并、compact/verbose transit 应答、`nil`→204、SSE 固定帧、`x-shared-key`/`x-client` 检查、
  CORS（allowlist + 预检 204）、`inet/parse-request` 的 IP 优先级。本地 `cargo run -p rpc`
  起 `127.0.0.1:6061` 的 DB-free 服务。29 条 `oneshot` 测试加 3 条 `rpc.clj` 源码契约测试。
  鉴权接见下方 M9；sqlx 事务、multipart 与长连接 SSE 分别留给数据库片与 M7；
  multipart 还缺本地缓存的 `multer` 依赖。
- M4 已有：`crates/session` 的 `TokenKey`（HKDF-HMAC-BLAKE2b-512，salt `"tokens"`，空 `info`，32B）、
  `TokenCodec`（RFC 7516 compact，A256KW + A256GCM，`{alg,enc,kid,ver}` 头，IV 12B、tag 16B）、
  `SessionClaims`/`Claims`（保留未知 claim，`exp` 严格早于才过期，`exp` 先于 `iss`）与
  `CookiePolicy`/`SessionCookie`（7/30 天与 6 小时默认、CORS→SameSite=None、Strict/Lax、Secure、
  `Comment="Renewal at: …"`、清除写 `Max-Age=0`）。50 条通过 + 1 条 ignored；RFC 3394 三条标准向量，
  另有 `fixtures/gen-jwe-vector.mjs` 用 Node/OpenSSL 生成第二实现向量，编码端逐字节匹配。
  `tests/buddy_vector.rs` 是 C1 钩子（`#[ignore]`，等真实 token）。
- M5 已有：`crates/storage` 的 11 bucket 闭包 metadata（verbose transit / plain JSON 双读双写，
  旧 `reference`/`upload-id`/`chunk-index` 归一化）、BLAKE2b-256 内容 hash、`pending → valid`
  写入状态机、dedup 命中/修复/未命中/跳过、软删除与过期读取、`ObjectStore` trait 的 FS 与 S3
  实现、GC 三态阈值与三条 `FOR UPDATE SKIP LOCKED` SQL 常量。FS 先写临时文件再原子替换；
  S3 走 `aws-config` 默认凭证链，读新旧两组 `PENPOT_*_S3_*` 环境变量，presigned GET 支持
  `max_age` 与 `content-disposition`。45 条通过 + 1 条 ignored（真实 S3 桶）。
  `sqlx` 仓储与 GC 执行器、真实桶/PG 验证留到有 devenv 时补。
- M6 已有：`crates/worker` 的 Quartz cron 解析（六段加可选 year，覆盖 `L`/`W`/`#`/名称/
  范围/步长）、六态 task 状态机、Transit JSONB props、5 分钟丢失重排、24 小时 orphan
  失败、`FOR UPDATE SKIP LOCKED` 认领、`tenant:queue` 分组与 Redis payload 编解码；
  runner 覆盖 scheduled 时间复核、重试指数增长、未知 handler 完成语义；注册 sendmail、
  objects-gc、tasks-gc、session-gc、run-webhook 五个 handler。`RedisTaskQueue` 使用独立
  RPUSH 连接与 BLPOP 连接池。68 条默认测试 + 5 条 Redis live；`sqlx` 与 Clojure↔Rust
  混合集群验证留到有 PG/devenv 时补。
- M7 已有：`crates/ws` 的 msgbus 前缀与本地订阅计数、`RedisBus`/`InMemoryBus`、
  `subscribe-file`/`subscribe-team`/`unsubscribe-file`/`pointer-update`/`broadcast`/
  `keepalive` 多态、presence 与心跳；`/ws/notifications?session-id=<uuid>` 的鉴权、
  RFC 6455 upgrade、Transit 文本帧与 8802 超时关闭。`RedisBusClient` 使用发布/订阅
  双连接，首订阅开通道、末退订关通道，断线重连后重订阅。33 条默认 crate 测试 +
  7 条 Redis live 用例；浏览器联调与混合集群对拍见 `crates/ws/tests/DESIGN.md`。
- M9 已有：`crates/rpc/src/auth.rs` 的 `TokenResolver`。`auth-token` cookie 优先于
  `Authorization`；`Bearer` 走会话令牌（`{:kid 1 :ver 1}` 头、`iss "authentication"`、
  按 `:sid` 查 `http_session_v2`、idle 7 天过期），`Token` 走访问令牌
  （`iss "access-token"`、按 `:tid` 查 `access_token` 的 perms/profile/expires_at）。
  解码失败降级为未认证，存储错误上抛 500。存储是 `SessionStore`/`AccessTokenStore`
  trait，`rpc` 不引入 sqlx；16 条 auth 单测 + 10 条 `oneshot` 集成。
  整个 workspace 366 条通过 + 14 ignored。
- M10 已有：`crates/db` 的池与命名基础——`DbOptions` 复刻 Hikari 默认（60 连接、30s 获取、
  2min idle、30min lifetime）与 300s 的 `statement_timeout`/`idle_in_transaction_session_timeout`，
  `connect_lazy_with` 不建连，`read_only` 用会话只读特性；`table_name`/`snake_case` 对齐
  `app.db.sql`；`DbError → Cause` 保留 SQLSTATE；`begin` 返回可回滚的 sqlx 事务。
  `crates/pg` 实现 `PgSessionStore` 与 `PgAccessTokenStore`，SQL 对齐
  `app.http.session` 与 `access-token`。鉴权 trait 因此改为 async；sqlx 固定 `=0.9.0`，
  只开 `runtime-tokio`/`postgres`/`uuid`。db 11 条单测 + pg 2 条 `#[ignore]` live；
  workspace 378 条通过 + 18 ignored。
- M11 已有：`crates/pg/src/task.rs` 的 `PgTaskRepository`。dispatcher 经
  `worker::DispatchBatch` 在同一事务里做丢失重排、orphan 清理、`FOR UPDATE SKIP LOCKED`
  认领与 `mark_scheduled`，空批次也会 commit，Redis 失败则回滚；`task.props`
  按 verbose Transit 解码，时间戳统一换毫秒，`get`/`mark_running`/`save` 对齐
  `app.worker.runner`，另有与 `sql:insert-new-task` 同列的 `insert`。pg 4 条单测 +
  1 条 `#[ignore]` live 往返；worker 2 条 batch commit 测试；workspace 384 条通过 +
  19 ignored。live PG 与 Clojure↔Rust 混合集群仍待 devenv。
- M12 已有：`crates/pg/src/storage.rs` 的 `PgStorageRepository`。`get_valid` 只返回
  `status='valid'` 且未软删的行；`find_dedup` 用 `UNION ALL` 同时匹配 legacy
  `~:hash`/`~:bucket` 与 plain `hash`/`bucket` metadata；`insert` 写 `deleted_at`、
  `touched_at`、`status` 与 `created_at`；`promote`/`set_touched`/`soft_delete` 对齐
  `app.storage` 的三条更新。metadata 默认写 verbose Transit，可切 plain JSON；读取
  按 `metadata::text` 解码，时间戳统一换毫秒。pg 4 条 storage 单测 + 1 条
  `#[ignore]` live 往返；workspace 388 条通过 + 20 ignored；live PG 仍待 devenv
  （GC 执行器见 M13）。
- M13 已有：`crates/storage/src/gc_runner.rs` 的 `StorageGc`，按 pending → touched →
  deleted 三阶段驱动批次；`GcTransaction` 把选择、更新、删除与提交放在同一事务，
  `GcReport` 记录回收、冻结、延后与放弃数。`crates/pg/src/storage_gc.rs` 的
  `PgStorageGcRepository` 落三组 `FOR UPDATE SKIP LOCKED`、六个 bucket 的引用查询、
  poison 延后一天与 blob 失败重试（第 7 次放弃）。storage 7 条 `gc_runner` 单测 +
  pg 1 条 `#[ignore]` live；workspace 395 条通过 + 21 ignored。worker 的
  live PG 仍待 devenv（`objects-gc` 见 M16）。
- M14 已有：`crates/pg/src/task_services.rs` 的 `PgTasksGc` 与 `PgSessionGc`。
  `tasks-gc` 在事务内删除超过最小年龄的 `task` 行，`rollback?` 为真时执行后回滚；
  `session-gc` 按 idle/absolute 两条阈值删除 `http_session_v2`，absolute 小于 idle
  时在连库前拒绝。pg 2 条单测 + 2 条 `#[ignore]` live；workspace 397 条通过 +
  23 ignored。`run-webhook` 与 live PG 仍待 devenv（`objects-gc` 见 M16）。
- M15 已有：`crates/httpclient` 移植 `app.util.ssrf` 与 `app.http.client`。
  `SsrfPolicy` 只放行 http/https，解析全部地址后逐一检查（私网、loopback、
  link-local、CGNAT、文档段、IPv6 ULA 与过渡网段），支持
  `PENPOT_SSRF_ALLOWED_HOSTS`/`PENPOT_SSRF_EXTRA_BLOCKED_CIDRS`，并把校验过的地址
  固定到 `reqwest` 连接。`ReqwestTransport` 禁止重定向、不用系统代理、4s 超时。
  `crates/pg/src/webhook.rs` 的 `PgWebhookRunner` 生成 JSON/transit/form body，
  200/204 算成功，其余记 `unexpected-status:<code>`；每次投递写
  `webhook_delivery`，失败累计三次后停用，成功清零。httpclient 12 条 + pg 7 条
  单测，2 条 `#[ignore]` live；workspace 416 条通过 + 25 ignored。真实外网投递
  与 live PG 当时仍待 devenv（`sendmail` 见 M17）。
- M16 已有：`crates/pg/src/objects_gc.rs` 的 `PgObjectsGc`。按 Clojure
  `deletion-proc-vars` 的 11 个 procedure 顺序分块清理软删域对象，每个 procedure
  独立事务并关掉 deletion protection；`skip-delay` 把软删时间戳推到 3650 天后，
  `chunk-size` 默认 100。profile 只级联 owned teams，team/project/file 按 Clojure
  `delete-object` 软删子行；上传会话先删 chunk 映射，所有引用到的 storage object
  用墙钟 touch。pg 6 条单测 + 1 条 `#[ignore]` live（需一次性数据库）；workspace
  422 条通过 + 26 ignored。
- M17 已有：`crates/mailer` 承接 `app.email/::sendmail` 的投递路径。8 个
  `PENPOT_SMTP_*` 键进入 `config`（默认发件人/回复地址、host、port、ssl、tls、
  username、password），`smtp` 关闭时不连网，`log-emails` 开启时只写有界摘要。
  Transit 邮件 props 先做严格校验：ASCII 地址、显示名、`to`/`cc`/`bcc`、
  自定义头、`X-Penpot-Data`、`text/plain`+`text/html`、文本附件；头部拒绝 CR/LF
  注入，Bcc 只进 SMTP envelope、不写消息头。MIME 用随机边界，正文与附件走
  base64，单封上限 25 MiB。SMTP 客户端支持隐式 TLS 与必须成功的 STARTTLS，
  证书走平台信任库，认证支持 AUTH PLAIN/LOGIN，命令做点填充，回复有单行/总长
  上限与 30s 超时。`SmtpTransport` 可替换，`SmtpMailer` 实现 `worker::Mailer`。
  mailer 37 条测试 + 1 条 live `#[ignore]`；workspace 459 条通过 + 27 ignored。
  live SMTP 与模板工厂仍待 devenv。M97 补了 `feedback` 模板与
  `send-user-feedback`：`user-feedback` flag 控制开关，
  `user-feedback-destination` 作收件人，`reply-to` 取报告人邮箱，
  `error-report.txt` 作附件。
- M18 已有：登录纵切。`crates/password` 校验 buddy 写的六段 `argon2id`
  （参数随行读取、常量时间比较，带内存/迭代/并行度/盐长上限）；
  `crates/rpc/src/commands/auth.rs` 按 active → blocked → no-password → 哈希的
  顺序处理 `login-with-password`，写 `http_session_v2` 并签发
  A256KW/A256GCM JWE cookie；`get-profile` 回 `photo-id`、`auth-backend`、
  `subscription` 等字段，匿名调用回零 UUID。`crates/pg/src/profile.rs` 提供
  profile 读取与 session 写入；`crates/rpc/src/commands/dashboard.rs` 与
  `crates/pg/src/dashboard.rs` 补上 `get-teams`/`get-projects`，让登录后的
  仪表盘能拿到团队与项目；`crates/server` 把 registry、TokenResolver 与真实
  PG 接起来，默认监听 `127.0.0.1:6061`。`config` 新增 `database-uri` 与
  `admins`。rpc 8 条测试（login 4 + dashboard 4）、password 6 条、config 23 条、
  pg 1 条 live 往返；workspace 473 passed + 28 ignored，fmt/clippy/build/doc
  全绿。本机已用真实 PG 与浏览器跑通 Next `:3450` → Rust `:6061` 的登录、
  `get-profile` 与 `/dashboard/recent`。注册、SSO、邀请接受、订阅查询与登录
  失败计数不在本切片。
- M19 已有：仪表盘内容读取。`get-team-recent-files` 照 `sql:team-recent-files`
  取每项目最近 10 个文件并带同版本缩略图；`get-font-variants` 接受
  team/project/file 三种范围（按此优先级），先查成员资格再读
  `team_font_variant`；`get-team-members` 回 `team_profile_rel` 的角色标志与
  profile 身份字段；`get-unread-comment-threads` 按 profile 的
  `notifications.dashboard-comments`（all/partial/off）过滤，回
  `DISTINCT ON` 线程、首条评论、未读/总回复数、transit `participants`、
  uuid 集合 `mentions` 与 `point` 标签的 `position`。非成员统一回
  `not-found/object-not-found`。跨团队 share-link 访问尚未承接。rpc 新增 6 条
  测试（dashboard 共 10 条）、pg 5 条单测 + 1 条 live；workspace 484 passed
  + 29 ignored；真实 PG 与浏览器已验 `/dashboard/recent`、`/dashboard/fonts`、
  `/dashboard/members` 无 404。`get-builtin-templates` 仍待模板配置切片。
- M20 已有：`get-builtin-templates`。编译期读同一个
  `backend/resources/app/onboarding.edn`，用一个严格的 EDN 子集
  reader 解析 vector-of-maps，只接受字符串值；命令只回 `id` 与 `name`，
  与 `app.rpc.commands.management` 的 `select-keys` 一致。解析失败会让
  `server` 启动失败，不静默降级。4 条解析单测 + 1 条路由测试；
  浏览器上模板列表正常显示，RPC 404 清零（模板缩略图静态文件另说）。
- M21 已有：项目写操作与项目文件列表。`create-project` 同事务写项目、
  owner 关系与 pin 行；`update-project-pin` 的 upsert 拒绝非本团队项目；
  `rename-project` 锁行后改名；`delete-project` 阻止删除默认项目，
  非默认项目写未来 `deleted_at` 并同事务入队 `delete-object`；
  `get-project-files` 按修改时间回文件列表。权限合并团队与项目关系，
  拒绝统一为 `not-found/object-not-found`。rpc 12 条测试 + pg 1 条 live；
  workspace 501 passed + 30 ignored，浏览器已验五个命令。
- M22 已有：文件元数据写操作。`rename-file` 只改 live 行；`delete-file`
  写未来 `deleted_at`、清 `file_library_rel` 并在同事务入队
  `delete-object`；`move-files` 只支持同团队移动，更新
  `file.project_id`、清失效库关系并刷新项目时间；`get-file-info` 公开
  且不暴露已删文件；`get-all-projects` 给文件菜单提供移动目标。权限按
  file/team/project 三表并集。跨团队移动暂回
  `restriction/cross-team-move-unsupported`；M92 已移除该限制，按
  源/目标团队 features 与文件 features 逐项兼容检查后放行。rpc 14 条测试 + pg 1 条
  live；workspace 515 passed + 31 ignored；浏览器已验重命名、移动与删除。
  M94 又补了 `duplicate-file`：复制数据与引用媒体、重链文件/媒体
  引用后单独落库，仪表盘复制菜单不再依赖 Java 后端。
  M95 补了 `duplicate-project`：逐个文件复制到新项目，保留原名与
  共享标记，项目与全部文件在同一事务落库。
- M23 已有：团队回收站。`get-team-deleted-files` 要团队读权限，按
  `sql:team-deleted-files` 回项目或文件软删行、缩略图与项目分区行号；
  `permanently-delete-team-files` 与 `restore-deleted-team-files` 要编辑
  权限，都在一个事务里改 `file`、五张子表与相关项目，并把进度与结束集
  作为 SSE 帧返回；永久删除同事务入队 `delete-object`。rpc 19 条测试 +
  pg 1 条 live；workspace 521 passed + 32 ignored；浏览器已验删除、恢复、
  再删除与永久删除。
- M24 已有：仪表盘文件搜索。`search-files` 走团队读权限，在团队/项目
  可编辑项目里按 `file.name ILIKE` 搜索 live 文件，回 id/revn/
  project-id/时间/name/is-shared/thumbnail-id，按创建时间升序；
  `search-term` 可选且最多 250 UTF-16 码元，缺词先查权限再 204。
  rpc dashboard 15 条 + pg dashboard live 1 条；workspace 525 passed +
  32 ignored；浏览器 `/dashboard/search` 已出结果。
- M25 已有：设置页资料写操作。`update-profile` 锁行后改
  `fullname`/`lang`/`theme`，只 trim `fullname`，缺省语言与主题保持
  原值；`update-profile-password` 校验旧密码、Passay 同口径的强度规则
  与「邮箱当密码」，改哈希后只保留当前 `http_session_v2` 会
  （access token 调用保留全部）；`update-profile-notifications` 整体
  替换 `props.notifications`；`update-profile-props` 走闭集 schema、
  合并已有 props、系统键不可写，按 verbose transit 的 UTF-8 字节
  计上限（默认 2 MiB，可由 `PENPOT_PROFILE_PROPS_MAX_SIZE` 覆盖）。
  rpc profile 9 条 + pg profile live 1 条；workspace 537 passed +
  33 ignored；Chrome 已验四个设置页（资料 200、选项 200、通知 204、
  改密 204 且旧密码错回 400）。M32 起改密会在同一事务里排队
  `password-changed` 邮件。已知偏差：命令未接 `:auth/global` 限流、
  `update-profile-photo`（multipart）未承接。
- M98 已有：profile 插件注册表。`add-profile-plugin` 校验 11 个
  权限、registry entry 字段上限与最多 50 条，已有 id 可覆盖；
  `remove-profile-plugin` 同时删 `ids` 与 `data`，不存在时不写库。
  PostgreSQL 在一个事务里锁 profile 并按完整 props 检查 2 MiB 上限。
  M99 在读 `get-profile` 与 PG props 时裁剪历史 registry：只留前
  50 个有 data 的 id，丢弃悬挂项，并按 UTF-16 截断有界字段且不拆
  surrogate pair。
- M100 已有：字体元数据写。`update-font` 按 `(font-id, team-id)` 改
  全部 variant 的 `font-family`（含软删行，与 Clojure `db/update!`
  一致），`delete-font` 锁 live variants 后逻辑删除，
  `delete-font-variant` 锁单行后逻辑删除；三条命令都要求团队
  owner/admin/can-edit，非成员或只读回 `object-not-found`，
  `deleted_at` 为 `now + deletion-delay`。`name` 按
  `[\p{L}\d _.-]`、非空白、UTF-16 ≤ 250 校验。
- M101 已有：`download-font`。按 id 取 live variant 并校验团队读权限，
  按 TTF/OTF/WOFF2/WOFF 取第一个已存文件，读存储对象的 content-type
  生成 `{id, uri, name}`；`uri` 指向 `{public-uri}/assets/by-id/{id}`，
  文件名由家族、字重、可选斜体与扩展名拼成。
- M102 已有：`download-font-family`。按 font-id 取全部 live variant，
  把每个变体按格式偏好读成 ZIP 条目（stored 方法，自写 CRC-32 与
  目录结构），写进 `tempfile` 桶保留 30 分钟，回
  `{id, uri, name}`；`name` 为 `家族.zip`。
- M103 已有：`delete-profile`。owned team 若还有其它成员，回
  `validation/owner-teams-with-people` 并在 `context.teams` 列出团队；
  成功时单事务软删 profile、入队 `delete-object` 并清全部 session，
  响应 204 且清 `auth-token` cookie。
- M104 已有：`create-file-snapshot`。编辑权限通过后读当前文件并
  realize，按文件与团队两份 live user 快照计数检查
  `quotes-snapshots-per-file/team`，超限回
  `restriction/max-quote-reached`；数据用 `fdata::encode` 编码后
  单事务写 `file_change` 与 `file_data`，返回 snapshot map。label
  缺省为 `snapshot-<毫秒时间>`。
- M105 已有：`restore-file-snapshot`。先写 system 备份快照，再在单事务
  锁文件、比对 revn、替换主数据、更新 file 行并标删两类缩略图；提交后
  向文件 topic 广播 `file-restored`。
- M106 已有：`get-error-reports`/`get-error-report`。两条命令只接受
  Access Token 且要求 `error-reports:read`；列表按
  `(created_at, id)` 游标分页，`source`、`profile-id`、`kind`、
  `tenant`、`version`、`hint` 与时间窗全部下推 SQL；详情读原始
  Transit content 后按 Clojure 的合并规则回 `kind`（缺省取
  `origin`）与 `version`。GET 的 `since`/`until` 支持 RFC 3339。
- M107 已有：`get-subscription-usage`。会话鉴权、无参数；按
  `sql:get-subscription-editors` 列出当前 profile 拥有的存活团队里
  所有 `can_edit` 成员，回 `{editors: [{id, name, email}]}`。
- M108 已有：`create-demo-profile`。公开命令，由 `demo-users` flag
  把关；`expires-in` 只接受 5 分钟到全局删除延迟之间的值，
  `skip-onboarding` 与 `renderer`（`svg`/`wasm`）写进 profile props。
  单事务插 profile、`Default` 团队、`Drafts` 项目、owner 关系与默认
  引用，并按延迟入队 `demo-purge`；回 `{email, password}`。
- M109 已有：`get-subscription-warning`。会话鉴权、无参数；
  `admin-console` 关闭时回 `null`，打开时经 `NitrateHttpClient` 读
  `api/subscription-warning/<profile-id>`（带 `x-shared-key` 与
  `x-profile-id`）。传输失败重试 3 次后回 `nitrate-unavailable`，
  5xx 立即回 `nitrate-unavailable`，4xx/204 与字段不符回 `null`；
  结果为 `null` 或 `{type, days-from-expiry, days-until-expiry,
  expiration-date}`。
- M110 已有：`get-nitrate-connectivity` 与
  `get-owned-organizations-summary`。控制器 flag 关闭时分别回
  `null` 与 `[]`；打开时读 `api/connectivity` 与
  `api/users/<profile-id>/owned-organizations-summary`。前者的
  `licenses` 必须是布尔值；后者要求 id/name/slug/两个计数，可选
  `avatar-bg-url` 与 `logo-id`，有 logo 时补
  `custom-photo = {public-uri}/assets/by-id/<logo-id>`，坏数据回 `[]`。
- M111 已有：`get-nitrate-activation-code-request` 与
  `redeem-nitrate-activation-code`。前者读 profile 邮箱与
  `api/identity`，把 `{nitrateId, publicKey, email, iat}` 编成标准
  base64 后以 `text/plain` 附件返回（文件名
  `penpot-activation-code-request.txt`）；flag 关闭或缺 identity 回
  `nitrate-identity-unavailable`。后者 POST
  `api/activation-codes/redeem`，把 410/409/其它 4xx 映射成
  `expired-/used-/invalid-activation-code`，成功回
  `{cancel-at: instant|null}`。`CommandResult::text` 负责原样文本体。
- M112 已有：`check-organization-members`。参数
  `organization-id` 与 `emails`（邮箱向量）；flag 关闭回 `{}`。
  打开时先 `assert-membership`，组织不存在与用户非成员分别回
  `organization-does-not-exist`/`user-doesnt-belong-organization`；
  随后按 `sql:get-profiles-by-emails` 查未删除 profile，对照
  `api/organizations/<org>/members-list`，逐邮箱回布尔值。成员列表
  不可用时全部 false，与 Clojure 一致。
- M113 已有：`all-organization-members-in-team`。参数
  `team-id`/`organization-id`；flag 关闭回 `false`。打开时先按
  `teams/get-permissions` 要求 owner/admin，再做组织成员校验，最后
  判断组织成员是否全部在 `team_profile_rel` 内；成员列表不可用时按
  空集处理，结果恒为 true。`NitrateTeamStore` 提供这两条团队读。
- M114 已有：`all-team-members-in-organizations`。参数
  `team-id` 与 `organization-ids`；flag 关闭回 `{}`。打开时同样要求
  owner/admin，先逐组织校验请求者成员资格（任一失败即报错），再逐个
  组织判断团队成员是否都在其中，回 `{org-id: bool}`。
- M115 已有：`check-team-external-invitations`。参数
  `team-id`/`organization-id`；flag 关闭回两个 `false`。打开时要求
  owner/admin 并校验组织成员，读组织权限判断
  `add-anybody-to-team`（缺省 `"anyone"`）；否则把未过期邀请邮箱与
  组织成员对照，回 `{has-external-invitations, allows-anybody}`。
- M116 已有：`get-leave-organization-summary`。参数 `id` 与
  `default-team-id`；读组织摘要与 `sql:get-member-teams-info` 校验
  默认团队，分出可删、可转、可退团队；按
  `sql:get-teams-files-counts` 把有文件团队改为脱离，并回转移候选
  成员与组织人数。新增 `organization_summary` 与三条团队读。
- M117 已有：`create-team-with-invitations`。参数 `name`、可选
  `features`、`emails` 与 `role`；清理去重邮箱并检查 25 条上限，确认
  邀请者未静音后建团队，再复用邀请流水线写行、签令牌并入队邮件；回
  团队对象。新增窄 trait `TeamCreationStore`。
- M118 已有：`remove-team-from-organization`。参数 `team-id`、
  `organization-id` 与 `organization-name`；要求团队 owner 且非默认
  团队，校验组织成员资格与 `move-teams`（缺省 `"always"`），再 POST
  `api/organizations/<org>/remove-team`，成功回 204。
- M119 已有：`leave-organization`。参数 `id`、`name`、
  `default-team-id`、`teams-to-delete` 与 `teams-to-leave`
  （`{id, reassign-to?}`）。flag 关闭回 `not-valid-teams`；打开时要求
  请求者不是组织 owner，删除集合与转移/退出集合必须与重算结果完全一致，
  转移目标须为团队成员且非请求者。随后删除无文件团队、离开共享团队、
  给有文件的默认团队加 `[组织名] ` 前缀并清 `is_default`，最后 POST
  `api/organizations/<org>/remove-user`，成功回 204。
- M120 已有：`check-nitrate-sso`。参数可选 `team-id` 或
  `organization-id`（至少一个）与必填 `url`。flag 关闭回
  `{authorized true, reason "sso-satisfied"}`；打开时团队不可读回
  `{authorized true, reason "no-team-access"}`，随后读 Nitrate 的
  `api/organizations/<org>/sso` 或 `api/teams/<team>/sso`。无配置或
  未启用回 satisfied；活跃且 `http_session_v2.props` 里的会话未过期也回
  satisfied。活跃但缺 `issuer` 回 `{authorized false, redirect-uri null}`；
  否则做 OIDC 发现，签 4 小时 state 并回 `authorization_endpoint` 的
  授权重定向，回调固定 `<public-uri>/api/auth/oidc/callback`。
- M121 已有：`add-team-to-organization`。参数 `team-id` 与
  `organization-id`；要求团队 owner 且非默认团队、请求者是目标组织成员。
  打开时读团队当前组织与双方权限：源组织按 `move-teams` 判断（`never`
  拒绝、`myOrganizations` 仅同 owner、缺省 `always`），目标组织按
  `create-teams` 判断；随后为组织外的团队成员建 `Personal Projects`
  默认团队并 `POST add-user`，再 `POST add-team`，最后按
  `new-team-members` 删除不属于组织的待处理邀请，成功回 204。
- M122 已有：管理端入口与前四条只读命令。server 现在把
  `admin-console` 共享键注入路由（显式 `PENPOT_ADMIN_CONSOLE_SHARED_KEY`
  优先，否则从 `PENPOT_SECRET_KEY` 按 HKDF-BLAKE2b-512 派生并 base64），
  且只在 `admin-console` flag 打开时注册 management 命令。
  `authenticate` 回 `{id, name, email, created-at, photo-url, theme,
  lang}`；`get-profile-by-id` 与 `get-profile-by-email` 回同一摘要（无
  theme/lang），未命中抛 `not-found/profile-not-found`；
  `get-air-gapped` 公开回 `{air-gapped bool}`。rpc 6 条 + session 1 条
  向量；workspace 1210 passed + 78 ignored。
- M123 已有：管理端第二批只读命令。`get-penpot-version` 公开回
  `{version {full,branch,base,main,major,minor,patch,modifier,commit,
  commit-hash}}`，取值顺序 `PENPOT_VERSION` → `version.txt` → `develop`；
  `get-teams-summary` 需会话，收单 id 或 id 列表，回团队摘要与文件合计；
  `get-managed-profiles` 需会话，回可管理团队成员；公开的
  `get-organization-member-team-counts` 回每人的非默认团队数。新增
  `ManagementStore` 四条读与 `PgProfileStore` 实现。rpc 12 条 + config
  5 条版本解析 + pg 1 条 `#[ignore]` live；workspace 1221 passed +
  79 ignored。
- M124 已有：管理端 `update-profile-theme`。需会话，`theme` 只收
  `light`/`dark`/`system`，非法值 400，成功 204；资料行缺失回
  `not-found/object-not-found`。同时修正 `authenticate` 的缺行错误码为
  `object-not-found`（与 `profile/get-profile` 一致）。rpc 15 条 + pg
  2 条 `#[ignore]` live；workspace 1224 passed + 80 ignored。
- M125 已有：管理端 `update-profile-props`。需会话，`props` 走闭集
  `schema:props-writeable`；合法补丁锁行合并，`nil` 删键，按序列化字节
  限 `profile-props-max-size`（默认 2 MiB），回过滤掉命名空间键的
  props；非法键/值 400。复用 `PgProfileSettingsStore`。rpc 18 条；
  workspace 1227 passed + 80 ignored。
- M126 已有：管理端 `notify-user-added-to-organization`。公开命令，
  参数 `profile-id`/`organization-id`/`role`（`role` 只校验非空）；
  复用 `NitrateOrganizationStore::create_default_team` 建
  `Personal Projects` 默认团队并回 `{id}`。rpc 21 条；
  workspace 1230 passed + 80 ignored。
- M127 已有：管理端 `get-remove-from-organization-summary`。需会话，
  参数 `profile-id`/`organization-id`/`default-team-id`，复用留队读路径
  算 `teams-to-delete`/`teams-to-transfer`/`teams-to-exit`/
  `teams-to-detach` 四个计数；默认团队不合规回 `not-valid-teams`。
  rpc nitrate 82 条；workspace 1234 passed + 80 ignored。
- M128 已有：管理端非成员邀请两条命令
  `exists-organization-team-invitations-for-non-members`（回
  `{exists}`）与 `delete-organization-team-invitations-for-non-members`
  （204）。需会话，`team-ids`/`member-ids` 必须是 uuid 向量；按成员
  邮箱判存活/删除邀请，`ManagementStore` 增三条 SQL。rpc management
  24 条；workspace 1237 passed + 80 ignored。
- M129 已有：管理端组织邀请三条命令，`get-organization-invitations`
  （每邮箱一条有效邀请，带 profile 与 `photo-url`）、
  `delete-organization-invitations`（先 `clean_email` 再按邮箱删）与
  公开的 `delete-all-organization-invitations`。团队范围取 Nitrate
  组织摘要，`NitrateInvitationStore` 由 `PgTeamStore` 实现。rpc
  nitrate 87 条；workspace 1242 passed + 80 ignored。
- M130 已有：`upload-organization-logo`。需会话，`content` 走文件
  上传那张 upload 映射且只收五种图片类型；可选 `previous-id` 先
  touch 旧对象，再按哈希、`organization` 桶与 `organization-id`
  元数据去重写入，回 `{id}`。`OrganizationLogoStore` 由 server 的
  storage 实现。rpc management 27 条；workspace 1245 passed +
  80 ignored。
- M131 已有：`get-teams-detail`。需会话，先取 Nitrate 组织摘要的
  团队 id，空回 `[]`；否则回未删非默认团队的名字、创建时间、最后
  活动、owner 与项目/文件/成员计数，有照片 id 才补 `photo-url` 与
  `owner-photo-url`。`NitrateTeamDetailStore` 由 `PgTeamStore`
  实现。rpc nitrate 90 条；workspace 1248 passed + 80 ignored。
- M132 已有：`notify-team-change`。公开命令，`organization` 必须带
  非空 `name`；把 `id`/`is-your-penpot`/`organization` 与
  `:team-organization-change` 发到团队主题，组织缺 `id` 时附
  `dashboard.team-no-longer-belong-organization` 通知，回 204。
  `NitrateCommands::with_notifier` 由 server 的 bus 实现。rpc
  nitrate 93 条；workspace 1251 passed + 80 ignored。
- M133 已有：`notify-organization-deletion`。公开命令，按 Nitrate
  组织摘要把导入的 Personal Projects 团队分两路：有文件的加
  `[组织名] ` 前缀并清默认标记，没文件的软删并入队 `delete-object`；
  随后向组织主题发 `:organization-deleted`（全部团队 id 与被删 id）。
  空摘要直接回 204。rpc nitrate 96 条；workspace 1254 passed +
  80 ignored。
- M134 已有：`notify-user-organizations-deletion`。需会话，用新增的
  `owned_organizations`（`api/users/<id>/owned-organizations`）取用户
  拥有的组织，逐个跑 M133 的删除计划；空列表直接 204。rpc nitrate
  99 条 + lib 1 条；workspace 1258 passed + 80 ignored。
- M135 已有：`invite-to-organization`。需会话，`organization.id` 只用来
  查 Nitrate 摘要，owner 不符或摘要缺失回 `object-not-found`；品牌
  （名称、logo、头像底色、SSO 提示）只用摘要，请求里的组织字段不参与
  渲染。按 `(org_id, email_to)` upsert 组织邀请行（角色 `editor`、
  100 年），5 分钟内重复只刷新，邮件任务与行同事务排队 `sendmail`。
  rpc nitrate 103 条 + mailer 5 条 + 单测 2 条 + pg live 1 条；
  workspace 1268 passed + 81 ignored。
- M136 已有：`remove-from-organization`。需会话，按 Nitrate 摘要团队算出
  待删/待移交/待退出；移交组用新增的 `reassign_target`（管理员优先，其次
  最早的非 owner 成员）选接手人，缺人回 `nobody-to-reassign-team`。
  `leave-organization` 的执行段抽成共用计划，本命令跳过成员侧校验，
  `deleted-by-role` 为 `organization-owner`、零 actor 走系统语义，最后向
  被移除用户发 `:user-organization-change`。rpc nitrate 106 条；
  workspace 1271 passed + 81 ignored。
- M137 已有：`send-renewal-email`。公开命令，金额按 `$%.2f` 格式化，
  `user-name` 为 null 时回退到 `profile.fullname`、显式字符串只 trim；
  渲染 `renewal-notice`（模板只用组织名）后写一条
  `sendmail` 任务。`mailer` 为此补了 `{% for %}` 单块展开与
  `|empty?`。rpc nitrate 109 条 + mailer 4 条；workspace 1278 passed
  + 81 ignored。
- M138 已有：`check-organization-sso`。公开命令，`organization-id`
  必填，其余 SSO 字段可选；issuer 先过 http(s)/host/IP literal 检查，
  再做 OIDC 发现并用假 auth code 探测 token endpoint。只有
  `invalid_grant` 回 `{valid true}`，其余失败回 false。rpc nitrate
  112 条 + lib 3 条；workspace 1284 passed + 81 ignored。
- M139 已有：`notify-organization-sso-change`。公开命令，
  `organization-id` 必填 uuid，`updated-props` 与 `announce-activation`
  必填布尔；前者为 true 时清该组织的 SSO 会话，随后总是向组织主题发布
  `:organization-change-sso`。后者为 true 时给成员与待处理邀请人发
  `organization-setup-sso` 邮件，邮箱按小写去重并跳过 muted、bounce 或
  complaint 超阈值的 profile。rpc nitrate 115 条 + mailer 60 条；
  workspace 1289 passed + 81 ignored。
- M140 已有：`bulk-create-profiles`。公开命令，`password` 非空且不超
  500 个 UTF-16 单位，`emails` 为地址向量。旗标
  `admin-console-bulk-create-profiles` 关闭时回
  `bulk-create-profiles-not-allowed`；开启后按顺序清洗地址，已存在或本批
  先前刚建的地址记入 `skipped`，其余建为已激活账号并共用一次派生的密码
  哈希，props 合并 `create-profile` 默认值。rpc nitrate 118 条；
  workspace 1292 passed + 81 ignored。
- M141 已有：`upload-tempfile`。管理端命令，需会话；`content` 的类型须在
  图片加 PDF/ZIP 的临时文件集合内，否则回 `media-type-not-allowed`。写入
  `tempfile` 桶，`touched-at` 为当前时间加 10 分钟，不参与去重，回
  `{id, uri}`。rpc management 30 条；workspace 1295 passed + 81
  ignored。
- M142 已有：`create-team-access-request`。需会话，`team-id` 或
  `file-id` 至少给一个；检查请求人 muted、owner 邮箱 bounce/complaint
  与 24 小时去重。按团队/文件与 Personal Projects 只读等条件选四个
  模板之一，请求与邮件任务同事务写入，请求有效 24 小时、自动加入
  有效 7 天。rpc invitations 27 条；workspace 1303 passed + 81
  ignored。
- M143 已有：`create-font-variant`。需团队编辑权限；`font-id` 有
  别队变体时回 not-found。`uploads` 为 `{mtype: session-id}`，逐段
  组装并限 `font/otf`、`font/ttf`、`font/woff`、`font/woff2`，默认
  30 MiB；文件写入 `team-font-variant` 桶后插行并回整行。缺格式
  转换与配额未接。rpc fonts 21 条；workspace 1306 passed + 81
  ignored。
- M144 已有：`crates/ldap`。明文、LDAPS 与 StartTLS 三条连接路径，
  自写 BER 覆盖 bind/search/extended，过滤支持 `&`、`|`、`!`、`=`、
  `=*` 子集并按 RFC 4515 转义。先服务账号 bind、再检索、最后以条目
  DN 与用户密码 bind。命令接线见 M145。
- M145 已有：`login-with-ldap`。11 个 `ldap-*` 键已解码；provider 只在
  flag 打开且 host 与 bind 凭证齐全时建立。先按输入邮箱做锁定门，
  目录拒绝记失败并回 `wrong-credentials`，应答缺属性回
  `wrong-ldap-response`；认证通过后按目录邮箱取或建资料（`auth-backend
  = ldap`、激活、密码占位 `!`、`create-profile` 默认 props），复用
  密码登录的 session/cookie 应答。`ldap_login` 6 条；workspace
  1316 passed + 81 ignored。
- M146 已有：`crates/binfile` 的 JSON 编码器。关键字键转 lowerCamelCase、
  字符串键原样，关键字/符号值去标记，UUID 与 instant 转字符串，集合与
  向量转数组，二进制转 base64，`PathData` 转段数组；非有限浮点、未知
  tag 与非标量键报错。9 条单测。
- M147 已有：`crates/binfile::layout`。按 v3 路径产出文件、页面（去
  `objects` 补 `index`）、图形（补 `page-id`）、组件、颜色、字体排版与
  tokens 条目，以及 `manifest.json`；detach 去掉指向别的文件的颜色、
  组件与文本引用并删 `:libraries`。布局 6 条 + 编码 9 条单测。
- M148 已有：`export-binfile`。校验登录与读权限后 realize 文件数据，
  按 v3 布局生成条目与 `manifest.json`，把 stored ZIP 写进 `tempfile`
  桶（`application/zip`、不去重、一小时有效），回 SSE `end` 帧给出
  `/assets/by-id/<id>`。当前只放行 `detach-libraries`，引用媒体的文件
  暂拒。新路由 4 条测试。
- M149 已有：binfile 导出的媒体与对象。按 `collect-used-media` 写
  `files/<id>/media/` 行，按对象 id 写 `files/<id>/thumbnails/` 文档，
  再把媒体与缩略图的 storage 对象写成 `objects/<id>.json` 和
  `objects/<id><ext>`（扩展名按 MIME 表映射）。缺对象回内部错误。
  新路由测试 5 条。
- M150 已有：`include-libraries` 与 `link-later`。前者递归展开库文件，
  多文件出条目并在 manifest 写直接库关系；后者只导出请求文件，manifest
  的 `externalLibraries` 带 id/name/slug 与 `usedBy`。`merge-libraries`
  仍回 `export-type-not-implemented`。路由测试 7 条。
- M151 已有：binfile ZIP 读取器。`crates/binfile::archive` 解析 EOCD、
  central directory 与 local header，支持 stored 与 deflate，校验
  CRC-32、解压后大小与名称一致性；拒绝 ZIP64、加密、未知压缩、重复名
  与路径穿越。限额默认 100MiB/单条二进制、20MiB/单条 JSON、
  200MiB/JSON 累计、500,000 条。单测 12 条。
- M152 已有：v3 归档索引。`crates/binfile::index` 单遍分类 objects、
  tokens、tokens-status、thumbnails、pages、shapes 与
  media/colors/components/typographies，未知路径忽略；file/page 键用
  `Uuid`，BTreeMap 保序。单测 5 条。
- M153 已有：manifest 解码。`crates/binfile::manifest` 解 version、type、
  referer、generatedBy、files、relations 与 externalLibraries，
  camelCase/kebab-case 都收；`validate_for_import` 只放行
  `penpot/export-files` 与 version 1。单测 7 条。
- M154 已有：导入预检。`crates/binfile::import` 生成 `ImportPlan`：
  校验每个 manifest 文件文档，带出页面与库对象路径；解析媒体与缩略图
  文档，媒体引用的存储对象去重后要求 metadata 与二进制齐全，且 size
  与内容长度一致。单测 7 条。
- M155 已有：文件文档解码。`crates/binfile::document::FileDoc` 解
  id/name/revn/createdAt/modifiedAt/vern/version/features/options/
  tokensSource，camelCase 与 kebab-case 都收；revn 缺省 1，时间缺省
  导入时间戳，instant 接受 RFC 3339 与整数毫秒。单测 5 条。
- M156 已有：页面文档解码。`crates/binfile::document::PageDoc` 解
  id/name/index，其余字段放 `fields`，剥离 objects/options；index
  缺省 0。单测 2 条。
- M157 已有：图形文档解码。`crates/binfile::shape::ShapeDoc` 解
  id/type/pageId，其余字段放 `fields`；`json::kebabize` 按读取器口径把
  嵌套键转 kebab-case，`svg-attrs` 保持 camelCase；bool content、阴影
  颜色引用、非法阴影 id 与旧 flex 方向按 `cleaner.clj` 清理。单测 7 条。
- M158 已有：文件数据组装。`crates/binfile::assemble` 把页面、图形、
  颜色、字体排版、组件、tokens 与 plugin-data 拼成 `ImportedFile`；
  页面按 index 排序并挂上 objects，id 与归档路径不一致的文档跳过。
  单测 4 条。
- M159 已有：导入对象校验与 id 映射。`StorageObjectPlan` 带声明 hash，
  `read_object` 按 `blake2b:<hex>` 核对内容；`object_remap` 把归档对象
  id 映射到上传后的 id，缺失时报错。单测 2 条。
- M160 已有：媒体与缩略图行计划。`crates/binfile::rows` 用映射后的存储
  id 产出 `MediaRowPlan`（name/width/height/mtype/created-at）与
  `ThumbnailRowPlan`（`file/page/frame/tag` 形式的 object-id）。单测 4 条。
- M161 已有：归档 JSON 回转 transit。`crates/binfile::typed` 把对象键
  转 kebab-case 关键字、`svg-attrs` 内保留 camelCase；枚举字符串、
  `*-at` instant、UUID 字符串与 `touched` 集合按读取器口径还原。
  单测 4 条。
- M162 已有：文件数据值组装。`crates/binfile::assemble::file_data` 拼
  `pages`/`pages-index`、uuid 键的分类与组件、可选 tokens 与
  plugin-data；页面图形带 id/type/page-id，空分类为 nil。单测 6 条
  （含真实归档 fixture）。
- M163 已有：导入落库计划。`crates/binfile::stored` 的 `StoredFile`/
  `stored_file` 产出文件名、版本、特性、导入时间戳、
  `ignore-sync-until` 与 generated-by/referer；`file.data` 去顶层 nil
  并注入新 id、options 与重映射 tokens-source。单测 3 条。
- M164 已有：导入写计划。`crates/binfile::write` 的 `plan_write` 把
  文件、媒体行、缩略图行、库关系与待上传对象收进一份计划；行与
  tokens-source 都使用目标 id。单测 4 条。
- M165 已有：导入事务。`pg::PgBinfileImportStore` 锁项目后写
  `file`/`file_data`/媒体/对象缩略图/库关系并 touch 项目，主数据用
  v4 fdata blob；重复文件 id 回 `object-not-found`。rpc 侧新增
  `BinfileImportStore` 与 `BinfileImportSessions` 两个接口。pg 单测 3 条
  + live 1 条 `#[ignore]`。
- M166 已有：`import-binfile` 命令。multipart 或 upload-id 读 archive，
  默认按 ZIP 魔数选 v3（v1 回 `unsupported-version`），依次做项目编辑
  权限、feature 检查、对象上传、写计划、team/文件 feature 并集与事务，
  成功后回 SSE progress/end；`config::SUPPORTED_FEATURES` 与 CLJC 对齐。
  rpc 8 条新增测试。已知偏差：外部库 resolution 为空、upload-id 会话
  未消费、`file_data` 固定 db 后端。
- M167 已有：`clone-template` 命令。先查项目编辑权限，再从
  `builtin-templates/<id>` 或 onboarding 的 `:file-uri` 取模板，复用
  M166 的导入流水线与 progress/end 事件；`audit-log` 打开时逐文件写
  `create-file`。rpc 4 条新增测试。已知偏差：v1 未移植、审计 context
  只带 request-id。
- M168 已有：`crates/changes` 的页面与集合族变更处理器
  （`process_changes` / `process_changes_at`）：comment-thread-position、
  guide/flow/default-grid、page 增删改移、plugin-data、color/media/
  typography；未移植类型回 `validation/invalid-change`。`add-page` 空页
  与 `create-file` 共用 `changes::make_empty_page`，config 补
  `NO_TEAM_INHERITABLE_FEATURES`。changes 13 条测试。已知偏差：shape 族
  尚未移植，未与 Clojure 做字节 diff。
- M169 已有：`:add-obj` 与 `:del-obj`。页面或组件容器路由、
  `ctst/add-shape` 的父子与 frame 回退 root、index 插入、重复 id 幂等、
  copy 父级清 `remote-synced`；删除走 `ctst/delete-shape` 递归去子孙并
  清理父级 `:shapes`。changes 18 条测试。已知偏差：`:mod-obj`、
  `:mov-objects`、`:reg-objects`、`:reorder-children`、`:fix-obj`
  仍未移植。
- M170 已有：`:mod-obj`。operations 覆盖 `set`/`assign`/`set-touched`/
  `set-remote-synced`；`set-shape-attr` 带完整同步组表、几何 1px 与
  数值 0.001 容差、copy 的 `:touched` 标记与 `remote-synced` 清理；
  文本 content 的 diff 分类与 applied-tokens 分组也已移植。changes 25
  条测试。已知偏差：`::touched` metadata 第二遍未移植、token 键用前后
  并集代替白名单。
- M171 已有：`:mov-objects`。自嵌套与组件嵌套环校验、copy 结构保护
  （`allow-altering-copies`/`syncing` 放行）、`after-shape`/`index`
  落位、旧父 `:shapes` 清理与 `:frame-id` 递归刷新。changes 29 条测试。
  已知偏差：`:reg-objects`、`:reorder-children`、`:fix-obj` 未移植。
- M172 已有：`:reorder-children` 与 `:fix-obj`。前者保留 `-1` 排序
  规则，未列出的子项排前面，组件 copy 默认拒绝结构变更；后者默认
  清理不存在的子 id，未知 `:fix` 回 `internal/fix-not-implemented`。
  changes 33 条测试。
- M173 已有：`pg::PgFileUpdateStore`。事务内 `FOR UPDATE` 锁文件行，
  复查 `revn`/`vern`；解码主 blob、应用 changes、浅层去 nil 后按
  v4 fdata 回写，同时写 `file_change`、项目时间、`file` 与
  `file_data`，并解码 lagged changes。pg 50 条单测。
- M174 已有：`update-file`。编辑权限、客户端与文件 feature 检查、
  `vern`/`revn` 冲突、`changes-with-metadata` 展平；应答只回提交前
  `{revn}`。提交后发 `:file-change`，共享文件含库相关变更时另发
  `:library-change` 到团队 topic。rpc 新增 8 条测试。已知偏差：文件
  迁移、完整校验、自动 snapshot、媒体引用修复、审计/webhook/climit
  未接，写路径固定 `db` 后端。
- M175 已有：组件变更族。`:add-component` 校验必填字段并盖
  `modified-at`；`:mod-component` 浅合并可空字段，只在实际变化时
  更新时间；`:del-component` 默认把主实例与子孙复制进组件并按
  `delta` 移动，`skip-undelete?` 直接移除；`:restore-component` 清
  `:objects`/`:deleted`、更新主实例页与变体引用；`:purge-component`
  永久移除。changes 37 条测试；workspace 1482 passed + 82 ignored。
  已知偏差：`:reg-objects` 与 token 变更族仍未移植。
- M176 已有：token 数据变更族。`:set-tokens-lib` 整库替换；
  `:set-token`/`:set-token-set`/`:set-token-theme` 在 attrs 缺失时
  删除，新增走构造器，更新按参考实现合并并把重命名后的条目保持
  原位置；`:set-tokens-status` 重建激活 id；`:set-base-font-size`
  写 `options`；`:set-tokens-source` 支持清除。文件没有外部令牌
  来源时会建空库、隐藏主题与空状态。changes 47 条测试；
  workspace 1492 passed + 82 ignored。已知偏差：集合组重命名、
  集合/组的移动与 `:reg-objects` 仍未移植。
- M177 已有：token 集合路径变更。`:rename-token-set-group` 重命名
  整组并同步主题里的集合名；`:move-token-set` 支持跨组移动、
  `before-path` 插入与同路径重排；`:move-token-set-group` 搬动整棵
  子树、按新前缀重命名后代集合并改写主题引用。changes 51 条测试；
  workspace 1496 passed + 82 ignored。已知偏差：`:reg-objects`、
  `update-file` 迁移/snapshot/媒体引用/审计与 storage 写后端未接。
- M178 已有：对象重组变更。`:reg-objects` 收集请求 shape 与父级链，
  只刷新 `:group`/`:bool`，子级先于父级；普通组复刻
  `update-group-selrect` 的逆变换、重建框与正变换，蒙版组复制首个子
  对象几何，空组不动；页面与组件容器都支持。changes 56 条测试；
  workspace 1501 passed + 82 ignored。41 类文件变更至此全部有分派。
  已知偏差：布尔组只重算包围盒，路径布尔引擎未移植，`:content` 不变；
  `update-file` 的迁移/校验/自动 snapshot/媒体引用/审计与 storage
  写后端仍未接。
- M179 已有：`update-file` 自动快照。`AutoSnapshotPolicy` 按
  `auto-file-snapshot` flag、`revn % every` 与 `modified_at` 超时
  判定；命中时在同一事务、主变更行之前写 `file_change`
  （`internal/snapshot/<旧 revn>`、`created_by = system`）与
  `file_data` 快照行，内容是变更前的数据。config 接
  `auto-file-snapshot-every`（5）与 `-timeout`（3h）。rpc 7 条 +
  pg 2 条新测；workspace 1510 passed + 82 ignored。已知偏差：删除
  延迟取全局 `deletion-delay`、快照固定 `db` 后端、`migrations`
  为空数组；迁移/校验/媒体引用/审计与 storage 写后端仍未接。
- M180 已有：更新时媒体引用修复。`changes::media_refs` 从
  `:add-obj` 收集 `fill-image`、`metadata`、`fills`、`strokes` 与文本
  content 里的媒体 id；`update-file` 应用变更后查
  `file_media_object` 中属于别的文件的行，按新 id 与当前文件复制，
  再用 postwalk 改写形状引用。changes 62 条测试；workspace
  1516 passed + 82 ignored。已知偏差：组件 add-obj 只复制行、
  不改写形状，与参考实现一致；迁移/校验/审计与 storage 写后端
  仍未接。
- M181 已有：`update-file` 的 storage 写后端。
  `FileDataWriter` 接 `file-data` 桶；`PgFileUpdateStore` 按
  `file-data-backend` 分流，`storage` 写 `storage-ref-id` 与
  `data = NULL`，`db` 仍写行内 blob。config 接该键（默认 `db`）；
  server 用 `StorageFileBlobs` 上传。pg `file_update` 6 条测试；
  workspace 1517 passed + 82 ignored。已知偏差：真实对象存储未跑、
  上传在事务外可能留下待 GC 对象、`legacy-db` 写仍按 `db` 行、
  快照仍写 `db`；迁移/校验/审计与 webhook/climit 仍未接。
- M182 已有：自动快照的团队订阅保留期。锁文件时按团队 owner 的
  `profile.props['~:subscription']` 取 `type`/`status`；
  `unlimited` 写 30 天，`enterprise`/`nitrate` 写 90 天，
  `canceled`/`unpaid` 或未知类型回全局 `deletion-delay`。
  pg `file_update` 8 条测试；workspace 1519 passed + 82
  ignored。已知偏差：相关子查询未跑真实 PG，缺 owner 时回全局值。
- M183 已有：新建文件的迁移登记。`AVAILABLE_MIGRATIONS` 抄录 v67
  的 86 个名字，`NewFile` 与 create-file 应答共用；PG 在插文件行后
  批量写 `file_migration`，冲突忽略。新增 CLJC 源码对齐测试；
  workspace 1520 passed + 82 ignored。已知偏差：迁移变换本身仍未
  移植，快照应答的 `migrations` 仍为空集，插入未跑真实 PG。
- M184 已有：文件迁移读取。`FileBundleRow` 从 `file_migration`
  聚合 `migrations`；`get-file` 应答补 `version` 与迁移集合，
  查看器信封也带迁移。`get-file` 用例断言 v67 与最后一项迁移；
  workspace 1520 passed + 82 ignored。已知偏差：摘要/统计不返回
  迁移、ETag 仍用固定标记、聚合未跑真实 PG。
- M185 已有：快照迁移。手动与自动快照都写创建时的迁移集合；
  快照预览返回 `migrations`；恢复在同一事务里替换
  `file_migration`，NULL 快照回退到 `legacy-*` 子集。pg 新增
  回退单测，rpc 快照相关 26 条通过；workspace 1521 passed + 82
  ignored。已知偏差：相关 SQL 未跑真实 PG，未回填旧快照数据。
- M186 已有：`update-file` 审计事件。命令持有可选 `AuditStore`，
  server 在 `audit-log` flag 打开时注入 `PgAuditStore`；成功后写
  `name = update-file`、props 为文件身份（含 project/team）的行，
  失败只记 warn。files 新增 1 条用例；workspace 1522 passed + 82
  ignored。已知偏差：中间件审计阶段仍为空操作，未跑真实 PG。
- M187 已有：ETag 迁移标记。`get-file` 的 ETag 源串改用
  `AVAILABLE_MIGRATIONS` 的 BLAKE2b-256 摘要（`OnceLock` 缓存），
  新迁移上线会改变所有文件 ETag。新增 1 条断言；workspace 1523
  passed + 82 ignored。已知偏差：摘要与 Clojure murmur3 不同。
- M188 已有：`update-file` webhook 事件。rpc 在 `webhooks` flag 下
  提交批量 `process-webhook-event`（label 去重、延迟 2 分钟）；
  worker 新增该 handler，pg 按 team/project/file 查活动 hook，
  写 `webhook` 触发审计并逐个入 `run-webhook`。rpc、worker、pg
  各新增 1 条用例；workspace 1526 passed + 82 ignored。已知偏差：
  未跑真实 PG/Redis，审计中间件仍未移植。
- M189 已有：RPC 并发限流。`rpc::climit` 解析 `climit.edn`，按
  `(limit-id, key)` 缓存信号量，`Global` 单桶、`Profile` 每 profile
  一桶；队列满回 `:concurrency-limit/:queue-full`，等待超时回
  `:timeout`。`Command::climits` 携带命令级桶，`scope` 先取
  `root/global`、`root/by-profile`；`update-file` 声明 global →
  by-profile。climit 8 条 + router 2 条 + files 1 条；workspace
  1537 passed + 82 ignored。已知偏差：指标与 bucket 回收未接。
- M190 已有：命令级限流元数据。`climit::COMMAND_LIMITS` 记录 21 条
  `::climit/id`（auth、profile、缩略图、媒体、快照、binfile、字体、
  插件、反馈、审计推送、update-file），注册处统一走
  `.climits(command_limits("x"))`；裸关键字是单全局桶，向量按
  `get-limits` 反转成 global → by-profile。新增顺序用例与 Clojure
  源对拍；workspace 1539 passed + 82 ignored。已知偏差：
  `::climit/key-fn` 与 Clojure 一样无效。
- M191 已有：文件迁移骨架。`rpc::file_migrations` 按
  `available-migrations` 顺序求待办差集，按数字版本合成
  `legacy-N`，`need_migration` 覆盖缺版本/版本不符/缺迁移三种
  情况；`migrate_file` 补 `:id`、删内嵌 `:version`、返回完整迁移
  集。首批 5 条变换：`legacy-2`、`legacy-5`、`0017`、`0029`、
  `0030`；其余待办回 `internal/migration-not-implemented`。
  `cargo test -p rpc file_migrations` 15 passed。已知偏差：执行未接
  `update-file`，`check-file-data`、`libs` 与迁移新增 feature 未移植。
- M192 已有：迁移执行接线。`build_data` 在快照与 changes 之前跑
  迁移，`persist` 用迁移后的版本写 `file_change`/`file` 并同事务
  写 `file_migration`，自动快照记录迁移后的集合。新增 7 条变换：
  `legacy-10`/`12`/`13`/`37`/`52`、
  `0014-clear-components-nil-objects`、`0024b`；workspace 1563
  passed + 82 ignored。已知偏差：其余迁移未移植，新增 feature 与
  `libs` 解析未接。
- M193 已有：第三批文件迁移。新增 11 条：`legacy-7`、
  `legacy-27`、`legacy-31`、`legacy-34`、`legacy-36`、
  `legacy-39`、`legacy-40`、`legacy-42`、
  `0002-normalize-bool-content-v2`、
  `0005-deprecate-image-type`、`0013-fix-component-path`；
  `file_migrations` 32 条测试通过。已知偏差：其余 63 条变换未
  移植，文本树/几何类变换与 feature 登记未接。
- M194 已有：文本树与几何迁移。新增 `legacy-38`（渐变类型转
  关键字，含文本 content 与 position-data）、`legacy-41`
  （selrect 回填几何，跳过 path/bool）、
  `0021-fix-shape-svg-attrs`（svg 属性转 React prop 名并登记
  `fdata/shape-data-type`）、`0028`（约束值钳制与变体属性按
  UTF-16 截断）。`MigrationOutcome` 带 `features`，PG 并入自动
  快照、`file_change` 与 `file.features`；`file_migrations` 38
  条测试通过。已实现 27/86 条迁移。已知偏差：svg 属性白名单
  过滤未做，其余 59 条变换未移植。
- M195 已有：文本、tokens 与形状迁移。新增 `legacy-26`
  （补单位矩阵）、`legacy-32`（svg 属性转换与 feature）、
  `0011`（补 `:content-group` touched 标记）、`0025`（修复四层
  文本树）、`0026`（svg-raw 子 id 转 UUID）、`0023`（去掉主题
  里不存在的 token set 名）。`file_migrations` 44 条测试通过。
  已实现 33/86 条迁移。已知偏差：主题缺少 `:sets` 时不补空集，
  svg 属性白名单仍未做，其余 53 条变换未移植。
- M196 已有：附件、touched 与旧文本填充迁移。新增 `legacy-53`
  （复用单位矩阵）、`legacy-59`（touched 字符串转关键字）、
  `legacy-65`（plugin-data 去 nil）、`legacy-66`（`rx` 复制到
  r1–r4）、`legacy-67`（shadow 反转）、`0006`（旧文本扁平 fill
  收进 `:fills`）。`file_migrations` 50 条测试通过。已实现
  39/86 条迁移。已知偏差：`0006` 在无填充时不补 nil `:fills`，
  其余 47 条变换未移植。
- M197 已有：描边填充清洗与阴影颜色。新增
  `0013-clear-invalid-strokes-and-fills`（白名单、嵌套 fill 展开、
  文本 content/position-data 同步清洗）、`0015-clean-shadow-color`
  （颜色键收敛与阴影过滤）、`legacy-54`（阴影颜色去 nil）、
  `0015-fix-text-attrs-blank-strings`（空白字体属性回默认）。
  `file_migrations` 54 条测试通过。已实现 43/86 条迁移。已知
  偏差：手写检查替代 malli json 解码，渐变 stops 上限未限，
  其余 43 条变换未移植。
- M198 已有：组 token、库颜色与组件对象。新增
  `0001-remove-tokens-from-groups`、`0008-fix-library-colors-v4`、
  `0009-clean-library-colors`、`0018`（按删除标记增删组件
  `:objects`）。`file_migrations` 58 条测试通过。已实现 47/86
  条迁移。已知偏差：库颜色 name/path 用非空字符串近似
  `::sm/text`，其余 39 条变换未移植。
- M199 已有：路径内容与位置数据。新增
  `0003-convert-path-content-v2`（旧 segment 向量打包为
  `PathData`，空 content 补空路径，登记 `fdata/path-data`）和
  `0012-fix-position-data`（按 schema JSON transformer 解码
  position-data 的数字、UUID、布尔值与渐变类型）。
  `file_migrations` 61 条测试通过。已实现 49/86 条迁移。已知
  偏差：非法路径 segment 会失败，位置数据仍按当前字段手写转换，
  其余 37 条变换未移植。
- M200 已有：交互与根图形迁移。`0002-clean-shape-interactions`
  逐项解码交互枚举、UUID、布尔值、point 与动画并过滤无效项；
  `0003-fix-root-shape` 重建零 id 根图形的 parent/frame、selrect、
  points、矩阵、最小属性与 proportions，并对顶层 data 去 nil。
  `file_migrations` 63 条测试通过；rpc 全量、fmt 与 clippy 通过。
  已实现 51/86 条迁移。已知偏差：交互字段按当前 schema 手写解码，
  path/bool 根图形的 selrect 仍用几何回退；其余 35 条变换未移植。
- M201 已有：旧路径与空组迁移。`legacy-3` 把 `:curve` 转 `:path`，
  从旧 `:segments` 顶点生成 content 并重建 selrect/points，修复 frame
  几何与空 points 图形；`legacy-6` 按未钳制边界识别零宽/零高 path。
  `legacy-8` 在页面与组件容器反复清理空 group 或缺 selrect 的 group；
  `legacy-9` 只清理页面里的空组与孤儿组。`file_migrations` 67 条
  测试通过；rpc 全量、fmt 与 clippy 通过。已实现 55/86 条迁移。
  已知偏差：旧 segments 只读顶点 x/y，不还原控制点语义；其余 31 条
  变换未移植。
- M202 已有：子引用与几何清洗。`legacy-11` 让 frame 丢掉不存在的
  子 id；`legacy-18` 删除 text 的 `position-data`；`legacy-25` 规整
  非根图形 selrect 并登记 `fdata/shape-data-type`；`legacy-33` 复用
  根图形重建处理零 id 图形。`file_migrations` 71 条测试通过；rpc
  全量、fmt 与 clippy 通过。已实现 59/86 条迁移。已知偏差：Rust
  地图值不需要 `create-shape` 记录转换；其余 27 条变换未移植。
- M203 已有：图片填充与文本位置清洗。`legacy-14` 删除默认灰图片
  填充和 frame thumbnail；`legacy-16` 把扁平 fills/strokes 收进列表；
  `legacy-17` 清掉重复的默认图片 fill；`legacy-19` 删除不与文本包围盒
  相交的 position-data。`file_migrations` 75 条测试通过；rpc 全量、
  fmt 与 clippy 通过。已实现 63/86 条迁移。已知偏差：颜色统一转
  大写，position-data 缺 points 时按不相交处理；其余 23 条变换未移植。
- M204 已有：父链与文本节点清洗。`legacy-28` 沿 parent-id 找最近
  frame 并重算 frame-id；`legacy-29` 清理文本节点里非 UUID 的引用 id；
  `legacy-43` 过滤文本 fills 并把数字字体属性转字符串；`legacy-44`
  把字符串阴影颜色转成 map 并过滤无效阴影。`file_migrations` 79 条
  测试通过；rpc 全量、fmt 与 clippy 通过。已实现 67/86 条迁移。
  已知偏差：paragraph-set 不处理，阴影校验复用已有近似实现；其余
  19 条变换未移植。
- M205 已有：默认引用与路径参数。`legacy-45` 补 frame/parent 默认值，
  `legacy-46` 删除 thumbnail，`legacy-49` 取消交互相关对象的隐藏，
  `legacy-50` 规整 path segment params 并补齐 curve 控制点。
  `file_migrations` 83 条测试通过；rpc 全量、fmt 与 clippy 通过。
  已实现 71/86 条迁移。已知偏差：params 的 points 记录只按
  key/value 序列近似转换；其余 15 条变换未移植。
- M206 已有：swap-slot 与页面选项迁移。`legacy-48` 只让 subcopy
  head 保留 swap-slot touched；`legacy-51` 过滤无效库颜色；
  `legacy-55` 把页面 options 的 grids/background/flows/guides/comment
  位置迁到页面级；`legacy-56` 过滤 shape 与文本节点 fills，并删除
  nil `shape-ref`。`file_migrations` 87 条测试通过；rpc 全量、fmt
  与 clippy 通过。已实现 75/86 条迁移，剩 11 条。
- M207 已有：页面位置与 token 状态迁移。`legacy-57` 清理 nil 页面
  并规范 comment 位置；`0016` 从 position-data 恢复文本叶节点 fills；
  `0027` 从 legacy tokens-lib 生成 tagged tokens-status。
  `file_migrations` 90 条测试通过；rpc 全量、fmt 与 clippy 通过。
  已实现 78/86 条迁移，剩 8 条。
- M208 已有：token 集 id 去重。`0014-fix-tokens-lib-duplicate-ids`
  递归扫描 `:sets`，保留首个 id，重复项换新 UUID，tagged token-set
  与 map/list 形态原样保留。`file_migrations` 93 条测试通过；rpc
  全量、fmt 与 clippy 通过。已实现 79/86 条迁移，剩 7 条。
- M209 已有：组件复制环迁移。`legacy-62` 找 `:id` 等于 `:shape-ref`
  的图形，定位所在实例头后按 `ctk/detach-shape` 摘除整段复制的组件
  链接，嵌套实例不被连带。`file_migrations` 95 条测试通过；rpc 全量、
  fmt 与 clippy 通过。已实现 80/86 条迁移，剩 6 条。
- M210 已有：同文件组件引用解析与 `legacy-47`。按 parent-id、组件页与
  main-instance 定位参照图形，删除与参照相同且父级为 main instance 的
  swap-slot；失效 `component-file` 的克隆文件按参考实现忽略该字段。
  `file_migrations` 96 条测试通过；rpc 全量、fmt 与 clippy 通过。
  已实现 81/86 条迁移，剩 5 条。
- M211 已有：组件引用修复迁移。新增 `update-all-shapes` 深度遍历；
  `0019` 给被换的 subcopy head 补 near-match swap-slot，`0020` 回写
  component-id/file 并迭代到稳定，`0022` 先归一 component-root false
  再重跑两者。`file_migrations` 99 条测试通过；rpc 全量、fmt 与
  clippy 通过。已实现 84/86 条迁移，剩 2 条（`0009`、`0010`）。
- M212–M213 已有：最后两条文件迁移。`0010-fix-swap-slots-pointing-
  non-existent-shapes` 沿实例头与同文件组件引用链解析 swap-slot，
  失败时删除；`0009-add-partial-text-touched-flags` 只处理带
  `shape-ref` 的文本复制件，按文本、属性和结构差异补 touched。
  `file_migrations` 102 条测试通过；rpc 全量、fmt 与 clippy 通过。
  已实现 86/86 条迁移。已知偏差：`0010` 的外部库引用仍按未解析处理。
- M214 已有：`update-file` 引用完整性校验。新增
  `rpc::file_validation`，按变更批次检查受影响页面与组件的几何、
  父子链、frame、swap-slot、文本 touched 和组件自引用；命令接
  `file-validation`/`soft-file-validation`、`skip-validate`，并补
  文件版本上限。`file_validation` 18 条、rpc 全量、pg 单测通过。
  已知偏差：实例上下文、组件引用解析、外部库与 schema 校验未接。
- M215 已有：组件上下文校验。按 `main-top`/`copy-nested` 等上下文
  检查根与嵌套规则，解析同文件活组件页与已删组件 objects 的
  `shape-ref`，补 ref 头部、component-id/file、缺失 swap-slot、
  变体容器/变体组件与 main-inside-main。`file_validation` 27 条、
  rpc 单测、pg 单测通过。已知偏差：外部库引用按不可判定跳过，
  `file-schema-validation` 与通用审计中间件未接。
- M216 已有：外部库组件解析。`file_validation` 新增 `Libraries`
  与 `validate_affected_with_libraries`，组件、参照图形与
  `shape-in-reference` 都按 `component-file` 在当前文件或库文件
  中解析；未加载的库仍按不可判定跳过。`pg` 的 `update-file` 在
  校验开启时按递归 CTE 读取直接与间接库并逐行解码。`file_validation`
  30 条、pg `file_update` 10 条、rpc 全量、fmt 与 clippy 通过。
  已知偏差：库无弱引用缓存、`update-file` 仍无 live PG 用例。
- M217 已有：迁移外部库引用。`migrate_file_with_libraries` 把已解码
  的 `Libraries` 交给迁移分派；`find_ref_shape_in` 按 `component-file`
  在当前文件或库文件中解析，`0010` 的 swap-slot 链整条带库递归。
  `pg` 的 `update-file` 同时把库交给迁移与校验。`file_migrations`
  104 条、pg 单测 59 条、rpc 全量 303 条、fmt 与 clippy 通过。
  已知偏差：`0009`/`0019`/`0020`/`0022`/`legacy-47` 仍只解析本文件。
- M218 已有：其余迁移的库解析。`0009` 的文本比对、`0019` 的
  近邻交换槽、`0020`/`0022` 的组件 id 同步都改走 `find_ref_shape_in`，
  可从库文件取参照图形；`legacy-47` 保持参考实现的克隆兼容写法。
  `file_migrations` 106 条、pg 单测 59 条、rpc 全量、fmt 与 clippy
  通过。已知偏差：`legacy-47` 只看本文件、库无弱引用缓存。
- M219 已有：`file-gc` 清理已删组件。`prune_deleted_components` 找出
  `:deleted true` 的组件，当前文件与「把本文件当库」的活文件都按
  `component-id`/`component-file` 判引用；未被引用的从 `components`
  删除并保留 map 变体，`db`/`legacy-db` 写回重编码的 blob。含
  pointer 页或消费方不可读时跳过。`file_gc` 15 条、pg 库 65 条、
  fmt 与 clippy 通过。已知偏差：`storage` 后端未回写、pointer 页
  尚未 realize。
- M220 已有：`file-gc` 指针页 realize。`SQL_FILE_FRAGMENT` 读本文件
  的活 fragment，`realize_file_pointers` 收集顶层与 `pages-index` 的
  pointer id 后逐个解码（`storage` 行走 blob reader），
  `apply_resolved_pointers` 原位替换并保留 map 变体与键顺序。展开
  后的数据随组件清理写回 `db`/`legacy-db`；媒体引用、frame 缩略图
  id 与组件引用判定因此能看到指针页里的图形。`file_gc` 17 条、pg
  库 67 条、fmt 与 clippy 通过。已知偏差：`storage` 后端的 realize
  结果不写回，只在本次 GC 的内存视图里生效。
- M221 已有：通用审计中间件。`AuditRecorder` 在成功命令后写一行
  `audit_log`：`type=action`、`source=backend`、管理端命令加
  `management-` 前缀，匿名请求用零 profile 与 `0.0.0.0`；`props`
  去掉 nil、限定键与密码/令牌等保留键，`context` 带 `request-id`。
  `Command::skip_audit` 对应 `::audit/skip`，`server` 在
  `audit-log` flag 下注入 `PgAuditStore`。router 33 条、rpc 全量
  309 条、fmt 与 clippy 通过。已知偏差：telemetry 过滤、webhook
  批量与更完整的 context 未接。
- M222 已有：`file-gc` 后置清洗。`clean_file_data` 对每个图形做
  阴影颜色收敛、旧 `layout-flex-dir` 改名（含 `reverse-column`）与
  `svg-attrs` React prop 转换，容器对象去 `nil` 键、顶层去 `nil`
  值；`file-gc` 在指针页 realize 后调用，变化时随其他结果写回
  `db`/`legacy-db`。`file_migrations` 108 条、pg 库 67 条、fmt 与
  clippy 通过。已知偏差：根图形几何重建仍只在迁移 `0003`；
  `storage` 后端不写回。
- M223 已有：文件 schema 校验。`rpc::file_schema::validate_file_data`
  检查 `pages`/`pages-index`/`components` 的容器形态、UUID 键与 `:id`
  一致、页面 `:objects`、图形 `:id`/`:parent-id`/`:frame-id` 与几何
  字段类型；`update-file` 按 `file-schema-validation` 与
  `soft-file-schema-validation` 启用，`skip-validate` 跳过严格模式；
  `file-gc` 在 `clean-file` 后硬校验，失败回滚该文件。`file_schema`
  5 条、rpc `files` 151 条、pg 库 67 条、fmt 与 clippy 通过。已知偏差：
  完整 malli `schema:data` 未移植，只覆盖核心结构不变量。
- M224 已有：`file-gc` 的 `storage` 写回。`PgFileGc` 增加
  `FileDataBlobStore` 写端，清理结果重新编码为 v4 blob 写入新对象，
  并把 `file_data.metadata.storage-ref-id` 指向它，旧对象交给
  touched-object GC；未配置写端时保持内存视图。`file_gc` 新增写回
  用例，pg 库 68 条、fmt 与 clippy 通过。已知偏差：无 live PG 用例。
- M225 已有：资产与 options 的 schema 校验。`validate_file_data`
  新增 `colors`（三种颜色属性恰有一个、`:opacity` 0–1）、
  `typographies`（十个必填字符串字段）、`options` 与 `tokens-source`；
  容器 `:type` 限定 `:page`/`:component`。`file_schema` 9 条、rpc
  全量 320 条、pg 库 68 条、fmt 与 clippy 通过。已知偏差：图形与
  token 库的完整 malli 结构未移植。
- M226 已有：审计 telemetry 分支。telemetry 开启时 `AuditRecorder`
  额外写 `telemetry:backend` 行（时间截到天、仅安全 props/context、
  ip 归零），基础 context 增加 `initiator`、`client-version`、
  `client-user-agent` 与 `external-session-id`；`server` 在
  `audit-log` 或 `telemetry` 任一开启时注册。`audit_middleware`
  6 条、rpc 全量 322 条、fmt 与 clippy 通过。已知偏差：审计 webhook
  入队未接。
- M227 已有：图形字段 schema。`check_shape` 校验 `:name`、必填
  keyword `:type`、组件引用 UUID、`:shapes`/`:fills`/`:strokes` 与
  `:selrect`/`:points` 几何字段。`file_schema` 11 条、rpc 全量
  324 条、pg 库 68 条、fmt 与 clippy 通过。已知偏差：各图形类型的
  专属字段未逐项移植。
- M228 已有：审计 webhook 分支。`Registry` 给参考清单里的 23 条命令
  打 `webhook` 标，路由成功后按 `rpc:<name>` 入队；
  `update-project-pin` 按 profile+project 延迟 5 秒去重，
  `update-file` 保留自身 2 分钟批量。router 36 条、rpc 全量 324 条、
  pg 库 68 条、fmt 与 clippy 通过。
- M229 已有：图形标量字段 schema。`check_shape_fields` 校验布尔、
  keyword、圆角/透明度/描边宽度数字与 `:blur` 结构。`file_schema`
  12 条、rpc 全量 325 条、pg 库 68 条、fmt 与 clippy 通过。已知偏差：
  文本内容树与路径段未移植。
- M230 已有：`export-binfile` 的 `merge-libraries`。`binfile::merge`
  把使用中的库组件、颜色与字体排版吸收进文件，组件主实例放到
  `Main components` 页并保持原 id，实例与资源引用改指本文件。
  binfile 97 条、rpc `binfile` 19 条、rpc 全量 325 条、fmt 与
  clippy 通过。已知偏差：组件网格用 frame 边界、boolean 内容不移动、
  DTCG tokens 未导出。
- M231 已有：`absorb-library`。`pg::library` 按创建顺序锁住共享库的
  每个存活消费方，解码并 realize 后吸收组件、颜色与字体排版，再按
  `file-data-backend` 写回，消费方 `revn + 1` 并清
  `has_media_trimmed`。关闭共享、软删共享文件与 `delete-object`
  都会先吸收；后者在 savepoint 内执行，失败只警告。pg 库 70 条、
  rpc `files` 151 条、fmt 与 clippy 通过。已知偏差：吸收前不跑迁移、
  指针页写回内联数据、无 live PG 实跑。
- M232 已有：文本与路径 schema。`check_text` 校验 root →
  paragraph-set → paragraph → 文本叶四层的类型、非空子级、文本与
  字体字段、typography UUID 引用与 `:fills`；`check_position_data`
  校验几何、`:fills`、`rtl` 与文本属性；`check_path` 要求 packed
  `path-data`。`file_schema` 14 条、rpc 全量 327 条、fmt 与
  clippy 通过。已知偏差：文本只校验结构，各图形专属字段未逐项移植。
- M233 已有：DTCG tokens 导出。`binfile::dtcg::export_dtcg` 把
  `penpot/tokens-lib` 展平为多集 DTCG：集合按树序、token 名按点号
  嵌套，typography/shadow 值改名成 DTCG 键，主题与 metadata 带
  selectedTokenSets、tokenSetOrder、activeThemes 与 activeSets。
  `export_entries` 用该文档写 `tokens.json`，空的 tagged 库不再丢失。
  binfile 103 条、fmt 与 clippy 通过。已知偏差：导入方向留 M234。
- M234 已有：DTCG tokens 导入。`binfile::dtcg::import_dtcg` 把多集
  DTCG 还原成 `penpot/tokens-lib/v1.4`：集合按 `tokenSetOrder` 建树、
  组 `$type` 向下继承、未知类型丢弃，typography/shadow/font-family
  转回内部键，主题与 activeSets/activeThemes 一并恢复。
  `assemble_file` 的 `import_tokens` 解析 `tokens.json`，`file.data`
  写 tagged 值；DTCG 键保持原大小写。binfile 108 条、rpc `binfile`
  19 条、fmt 与 clippy 通过。已知偏差：`tokens-status` 未转 id、
  `$extensions` 与引用解析未移植。
- M235 已有：填充/描边/阴影 schema。`check_fill`/`check_stroke`
  校验闭集键、颜色/渐变/图片三选一、透明度、hex、描边样式/对齐/
  端点与非负宽度；`check_gradient` 校验类型、几何与 stops；
  `check_image` 校验宽高、mtype、UUID 与 transform；`check_shadow`
  校验样式、偏移/模糊/扩散与纯色；库颜色复用同一组检查。
  `file_schema` 18 条、rpc 全量 331 条、fmt 与 clippy 通过。
  已知偏差：`grids`/`exports`/`interactions`、布局属性与
  `applied-tokens` 未校验。
- M236 已有：网格/导出/交互 schema。`check_grid` 校验三种网格、
  display、颜色参数与 size 下限；`check_export` 校验类型、正数倍率
  与后缀；`check_interaction` 校验 action/event 枚举、目标 UUID、
  overlay 位置与动画；`check_background_blur` 校验固定类型与非负值；
  `check_applied_tokens` 校验 keyword 键与 token 名称；组件/滚动布尔位、
  `grow-type` 与 `proportion` 补类型校验。`file_schema` 21 条、rpc 全量
  334 条、fmt 与 clippy 通过。已知偏差：`layout-*` 属性未校验，
  interaction 未按 action-type 做闭集检查。
- M237 已有：布局属性 schema。`check_layout_attrs` 校验 flex/grid
  布局、方向、换行、间距与内边距类型、justify/align 枚举与 grid
  方向；`check_layout_gap`/`check_layout_box` 校验非负 gap、必填
  p1–p4 与可选 m1–m4；`check_grid_tracks` 校验四种轨道类型与非负
  value；`check_grid_cells` 校验单元格 id、行列整数、对齐枚举与
  shapes UUID。`file_schema` 23 条、rpc 全量 336 条、fmt 与 clippy
  通过。已知偏差：图形专属字段未逐项移植，布局属性未做跨字段检查。
- M238 已有：图形专属属性 schema。group/frame/bool 必须有 `:shapes`，
  bool 的 `:bool-type` 与路径 `:content`、frame 的
  `hide-fill-on-export`/`show-content`/`use-for-thumbnail`、rect/circle 的
  `rx`/`ry`、image 的 `metadata`（整数宽高、UUID id、可选 mtype）、
  svg-raw 的 map/string `content` 均校验；`file_schema` 26 条、rpc 全量
  339 条、fmt 与 clippy 通过。已知偏差：基础字段仍按存在才校验。
- M239 已有：枚举取值与可空字段。shape `:type` 按九种 `shape-types`
  闭集校验；`blend-mode`、`constraints-h`/`constraints-v`、
  `layout-item-h-sizing`/`layout-item-v-sizing`、
  `layout-item-align-self` 与 bool `:bool-type` 校验取值集合；
  `rotation`、`flip-x`、`flip-y` 接受 nil。`file_schema` 28 条、rpc
  全量 341 条、fmt 与 clippy 通过。已知偏差：基础几何字段仍按存在
  才校验。
- M240 已有：svg 溯源与 viewer 标记。`hide-in-viewer` 按布尔校验；
  `svg-attrs`/`svg-defs`/`svg-transform`/`svg-viewbox` 存在时必须是
  map，旧文件的普通 map 形态照旧接受。`file_schema` 29 条、rpc 全量
  342 条、fmt 与 clippy 通过。已知偏差：`plugin-data` 未校验，图形
  基础字段仍按存在才校验。
- M241 已有：interaction 必填字段。interaction 必须有 `action-type`
  与 `event-type`，`open-url` 必须有字符串 `url`；animation 必须有
  `animation-type` 与 `easing`，slide 还要求 `way`/`direction`/
  `offset-effect`，push 要求 `direction`。`file_schema` 30 条、rpc
  全量 343 条、fmt 与 clippy 通过。已知偏差：`plugin-data` 未校验，
  `overlay-position` 未按 point record 校验。
- M242 已有：shape 基础字段必填。`name` 字符串；几何四键必填
  （bool/path 允许 nil）；`parent-id`/`frame-id` UUID；`selrect` 为
  rect；`points` 为点集合；`transform`/`transform-inverse` 为 a–f
  矩阵。`file_schema` 33 条、rpc 全量 346 条、fmt 与 clippy 通过。
  已知偏差：`plugin-data` 未校验，`overlay-position` 只校验 x/y。
- M243 已有：plugin-data 与 overlay 坐标。`plugin-data` 的顶层 key
  必须是 keyword，值必须是从字符串到字符串的 map；interaction 的
  `overlay-position` 要求 x/y 都必填。`file_schema` 34 条、rpc 全量
  347 条、fmt 与 clippy 通过。已知偏差：`tokens-lib`/`tokens-status`
  结构未校验。
- M244 已有：tokens-lib 与 tokens-status 外层结构。`tokens-lib` 接受
  `penpot/tokens-lib*` 标签的三段 `[sets themes active-themes]` 与
  普通 map，sets/themes 必须是 map，active-themes 必须是字符串集合；
  `tokens-status` 接受标签或普通 map，两个可选 ID 集合必须是 UUID
  集合。`file_schema` 35 条、rpc 全量 348 条、fmt 与 clippy 通过。
  已知偏差：token 叶子字段未逐层移植。
- M245 已有：token-set 与 token 叶子。sets 组树按键为字符串、节点为
  map 递归校验，深度上限 64；token set 要求 UUID `:id`、规范化
  `:name`、可选 `:description`/`:modified-at` 与字符串键 `:tokens`；
  token 要求 UUID `:id`、合法名、20 种类型之一与 `:value`。
  `file_schema` 36 条、rpc 全量 349 条、fmt 与 clippy 通过。已知偏差：
  token-theme 树仍停在 map 层。
- M246 已有：token-theme 树。主题组按 `字符串 -> 字符串 -> 主题` 两层
  校验；主题要求 UUID `:id` 与字符串 `:name`，可选 `:group`、
  `:description`、`:is-source`、`:external-id`、`:modified-at`、
  `:sets`。`file_schema` 37 条、rpc 全量 350 条、fmt 与 clippy 通过。
  已知偏差：完整 malli schema 未逐项移植。
- M247 已有：page 字段。`background`/`pixel-grid-color` 为 hex、
  `pixel-grid-opacity` 为数字、`background-token` 为 token 名；
  `flows`/`guides`/`comment-thread-positions` 按 UUID 键与必填字段
  校验，页面 `plugin-data` 复用文件级检查。`file_schema` 39 条、
  rpc 全量 352 条、fmt 与 clippy 通过。已知偏差：`default-grids`
  未校验。
- M248 已有：container 公共字段。page 与 component 共用 `path`
  （字符串或 nil）、`modified-at`（instant）与 `plugin-data` 检查。
  `file_schema` 40 条、rpc 全量 353 条、fmt 与 clippy 通过。已知偏差：
  组件容器额外元数据与 `default-grids` 未校验。
- M249 已有：default-grids。页面可带 `square`/`row`/`column` 默认网格，
  每项校验 color 与 opacity，square 的 size >= 0.01，row/column 的
  type 取对齐闭集且 size >= 1。`file_schema` 41 条、rpc 全量 354 条、
  fmt 与 clippy 通过。已知偏差：未做跨字段一致性检查。
- M250 已有：shape 引用与 touched。`page-id`、`component-id`、
  `component-file`、`shape-ref` 按 UUID 校验（前三个可 nil），
  `touched` 允许 nil 或 keyword 集合。`file_schema` 42 条、rpc 全量
  355 条、fmt 与 clippy 通过。已知偏差：touched 未做关键字闭集。
- M251 已有：tokens-status 名称解析。binfile 导入时按 tokens-lib 的
  主题路径与集合全名把 `activeThemes`/`activeSets` 换成 UUID 集合，
  未知名称丢弃、重复只留一次；输出 `penpot/tokens-status/v1` tagged
  值，schema 兼容带版本标签与单字段列表。binfile 110 条、rpc lib
  355 条与全量集成测试通过。已知偏差：`$extensions` 与 token 引用
  解析未移植。
- M252 已有：token 有序 map 与重复 id。tokens-lib 的 `:sets`、
  `:themes` 必须是 ordered map，sets 组树的组节点同样要 ordered；
  遍历时收集 token set 的 `:id`，重复即报错。rpc lib 356 条与全量
  集成测试通过。
- M253 已有：component 容器字段。组件必须有字符串 `path`、UUID
  `main-instance-id` 与 `main-instance-page`；`variant-id` 可选 UUID，
  `variant-properties` 每项 `name`/`value` 为不超过 60 的字符串。
  rpc lib 357 条通过。
- M254 已有：token 主题路径一致性。themes 树的组键与主题键必须分别
  等于主题的 `group` 与 `name`。rpc lib 358 条通过。
- M255 已有：token set 路径一致性。sets 树的键必须是 `S-*` 或 `G-*`，
  token set 的 `name` 必须等于树键拼出的全路径，且只能挂在 `S-*` 下；
  组节点只能挂在 `G-*` 下并保持 ordered map。rpc lib 359 条通过。
- M256 已有：page 数值范围。`index` 必须为整数；`pixel-grid-opacity`、
  guide `position`、default-grids 的 `size`/`margin`/`item-length`/
  `gutter` 与 grid-color `opacity` 必须是安全数值（有符号 32 位以内）。
  rpc lib 360 条通过。
- M257 已有：shape 数值范围与 blur。几何、rotation、proportion、
  opacity、渐变几何、stroke 与 shadow 数值按安全数值校验，r1–r4、
  stroke-width 与 blur 值额外要求非负；shape `blur` 必须是带 UUID
  `id`、`layer-blur` 类型、非负值和布尔 `hidden` 的 map。rpc lib 361
  条通过。
- M258 已有：文本 fills 与 position-data。文本节点的 `fills` 逐项按
  fill schema 校验（标签带下标），position-data 的几何字段按安全数值
  校验。rpc lib 362 条通过。
- M259 已有：库颜色附加字段。每个库颜色都校验 `modified-at` 为
  instant、`plugin-data` 为插件数据 map。
- M260 已有：几何原语数值范围。rect 的八个数值（含四个角点）、point
  的 x/y、matrix 的 a–f 与 rect/circle 的 rx/ry 都按安全数值校验。
- M261 已有：网格/导出/动画数值。shape grid 的 size 与可选间距、export
  的 scale（必须为正）、animation 的 duration（安全整数）都按 malli
  口径校验。
- M262 已有：shadow/export/blur 口径。三者不再拒绝多余键；shadow 要求
  style/offset-x/offset-y/blur/spread/hidden/color 齐全，background-blur
  要求 value 与 hidden。
- M263 已有：token-set tokens 有序 map。`check_token_set` 要求
  `:tokens` 是 ordered map，普通 map 直接报错；既有夹具改用 ordered
  map，并新增拒绝断言。
- M264 已有：token 集合字段。active-themes、theme sets 与
  tokens-status 的两个 id 集合只接受 set/ordered-set；vector 被拒，
  非字符串与非 uuid 条目仍逐项报错。
- M265 已有：shape plugin-data。顶层、页面/组件容器、库颜色与每个
  shape 都校验 plugin-data 的 keyword 键与 string→string 条目。
- M266 已有：shape touched 集合。`:touched` 只接受 set/ordered-set
  的关键字集合，vector 被拒；nil 仍表示未设置。
- M267 已有：typography 附加字段。每条排版的 `modified-at` 必须是
  instant，`plugin-data` 按 keyword 插件 id 与 string→string 条目
  校验。
- M268 已有：frame variant 字段。`variant-id` 必须是 uuid，
  `variant-name`/`variant-error` 必须是字符串，
  `is-variant-container` 必须是布尔。
- M269 已有：库颜色闭集。每个库颜色只允许 id/name/path/opacity/
  modified-at/plugin-data 与一种颜色来源，未知键报错。
- M270 已有：网格 nil 尺寸。shape grid 与 default-grids 的 size 及
  间距字段允许 nil，非 nil 时仍按安全数值与下限校验。
- M271 已有：布局数值范围。gap、padding 与 min/max 按非负安全数值
  校验，margin 允许安全范围内的负值，layout-item-z-index 只接受安全
  数值。rpc lib 368 条通过。
- M272 已有：网格轨道数值。`layout-grid-rows` 每项的 `:value` 按非负
  安全数值校验，nil 仍表示未设置。rpc lib 369 条通过。
- M273 已有：用量配额引擎。`rpc::quotes` 覆盖 15 个目标，按
  profile/team/project/file 取 `usage_quote` 最大值，缺行回退配置值，
  `soft-quotes` 只告警；`pg::PgQuoteStore` 复述四组限额语句与各目标
  计数 SQL。rpc lib 374 条通过。
- M274 已有：配额接线。`create-project`、`create-file` 与
  `create-access-token` 在 `quotes` flag 下分别检查
  `projects-per-team`、`files-per-project`、`access-tokens-per-profile`；
  超限回 400 `max-quote-reached`。projects 集成 21 条通过。
- M275 已有：邀请配额。`create-team-invitations` 检查
  `invitations-per-team` 与 `profiles-per-team`；
  `create-team-with-invitations` 在建团队前检查
  `teams-per-profile`。邀请集成 30 条通过。
- M276 已有：团队配额。`create-team` 在写库前检查
  `teams-per-profile`，超限回 400 `max-quote-reached`；
  `server` 把 `quote_checker()` 结果传给团队命令组。团队集成 36 条
  通过。
- M277 已有：字体配额。`create-font-variant` 在权限与归属检查后、
  读分片前检查 `font-variants-per-team`，超限回 400
  `max-quote-reached`。字体集成 23 条通过。
- M278 已有：评论配额。`create-comment-thread` 检查
  `comment-threads-per-file` 与 `comments-per-file`，`create-comment`
  检查 `comments-per-file`；`CommentStore::file_scope` 提供 team/project。
  评论集成 13 条通过。
- M279 已有：快照配额。`create-file-snapshot` 经配额引擎检查
  `snapshots-per-file` 与 `snapshots-per-team`；无 checker 时回退到
  `snapshot_counts` 与固定上限。文件集成 153 条通过。
- M280 已有：访问申请配额。`create-team-access-request` 检查
  `team-access-requests-per-team` 与
  `team-access-requests-per-requester`。邀请集成 32 条通过。
- M281 已有：上传会话配额。`create-upload-session` 优先经配额引擎检查
  `upload-sessions-per-profile`，无 checker 时回退固定上限。文件集成
  154 条通过。
- M282 已有：媒体存储配额。`upload-file-media-object` 检查
  `media-storage-bytes-per-team`（`incr` 为原始字节数）；
  `FileStore::file_team_id` 提供团队。文件集成 155 条通过。15 个配额
  目标全部接线。
- M283 已有：组织默认团队配额。`add-team-to-organization` 的
  `initialize_user_in_organization` 在建默认团队前检查
  `teams-per-profile`，拒绝时不建团队、不登记组织成员。nitrate 集成
  119 条通过。
- M284 已有：建团队邀请配额前置。`create-team-with-invitations` 先用
  候选团队 id 检查 `invitations-per-team` 与 `profiles-per-team`，再写
  团队，配额拒绝不再留下孤儿团队。邀请集成 33 条通过。已知偏差：检查
  与写入仍非同一事务。
- M285 已有：软配额管理员邮件。`rpc::quotes` 的 `QuoteNotifier` 在
  `soft-quotes` 超限时交给 `pg::PgQuoteNotifier`，向 `:admins` 写一条
  延迟 30 秒、label `quotes-notification` 的 `sendmail` task，并按
  `wrk/submit!` 规则去重。rpc quotes 7 条、pg quotes 3 条通过。已知
  偏差：正文保留上游 profile-id 行末尾的 `}`；未跑 live PG。
- M286 已有：非成员团队邀请清理。
  `exists-organization-team-invitations-for-non-members` 与
  `delete-organization-team-invitations-for-non-members` 接收
  `team-ids`/`member-ids` UUID 向量；先读未删除 profile 的邮箱，
  再用 `email_to <> ALL(...)` 判断或删除非成员邀请。delete 在单事务
  内重读邮箱。rpc nitrate 122 条通过；pg live 新增 1 条 `#[ignore]`。
  至此 S1 清单的 186 个唯一 RPC 命令名全部注册。
- M287 已有：非成员邀请命令归并。两条命令实际由
  `ManagementCommands` 注册；M286 在 `NitrateCommands` 加的重复路径
  会被全局 registry 覆盖，已删除。管理端参数收紧为 UUID 向量；
  `delete_non_member_invitations` 在单事务内重读邮箱并执行带
  `RETURNING email_to` 的删除。rpc management 30 条、nitrate 119 条
  通过；`management_live` 新增 1 条 `#[ignore]`。
- M288 已有：管理端默认团队配额。
  `notify-user-added-to-organization` 接可选 `QuoteChecker`，在建
  `Personal Projects` 前检查 `teams-per-profile`；server 复用同一个
  quote checker。rpc management 新增配额拒绝用例，31 条通过。已知
  偏差：未跑真实 PG/Redis 配额检查。
- M360 已有：分享链接 fragment 迁移。`read_file_data` 增加 `realize`
  开关，fragment 范围检查按 `bfc/get-file :read-only? true` 先迁移、
  不主动 realize、不写回。rpc files 新增 1 条、fragment 4 条与全量
  172 条通过；fmt 与 clippy 通过。
- M361 已有：评论线程页面名。新增 `CommentFileData`/`FilePageNames`，
  走 `file_bundle` + `read_file_data_for_analytics`，与 `get-file`
  共用迁移与指针解析。建线程、建评论、改评论都刷新线程的
  `page_name`，PG 的 INSERT 不再硬编码 `NULL`。rpc comments 14 条、
  rpc lib 355 条、pg lib 76 条通过；fmt 与 clippy 通过。已知偏差：
  查询与写入不在同一事务，未跑 live PG。
- M362 已有：命令级审计属性。`CommandResult` 带 `props`，审计与
  webhook 中间件先合并结果属性再清洗；`create-file` 回
  `{:team-id ...}`，与参考的 `::audit/props` 一致。rpc lib 357 条、
  audit 5 条、`create_file` 19 条通过；fmt 与 clippy 通过。已知
  偏差：其余带 `::audit/props` 的命令仍只写请求参数。
- M363 已有：评论审计属性。`create-comment-thread` 与
  `create-comment` 把整行结果挂到 `with_props`，审计与 webhook 合并
  后写入；rpc comments 14 条通过；fmt 与 clippy 通过。已知偏差：
  未单测审计行。
- M366 已有：项目与字体审计属性。`rename-project` 带
  `team-id`/`prev-name`，`delete-project` 带整行字段，`delete-font`
  带 id/team/字族/profile，`delete-font-variant` 带字族与字体 id。
  rpc projects 新增 2 条审计行用例、projects 24 条与 fonts 25 条
  通过；fmt 与 clippy 通过。已知偏差：字体两条未单测审计行。
- M367 已有：文件审计属性。`rename-file` 带 `project-id` 与时间，
  `set-file-shared` 带 `name`/`project-id`/`is-shared`，`delete-file`
  带 `project-id`/`name`/两个时间；PG 软删改 `RETURNING` 一次取回。
  rpc files 新增 3 条审计行用例、files 177 条、pg lib 76 条与 rpc lib
  357 条通过；fmt 与 clippy 通过。已知偏差：未跑 live PG。
- M368 已有：团队与邀请审计属性。`create-team` 带 `id`；
  `create-team-invitations` 与 `create-team-with-invitations` 带实际
  创建的 `invitations` 数量。rpc teams 38 条、invitations 36 条与
  rpc lib 357 条通过；fmt 与 clippy 通过。已知偏差：未跑 live PG。
- M369 已有：登录与资料审计属性。`CommandResult` 新增 `actor`，
  审计用 `::audit/profile-id` 覆盖匿名登录的身份；`profile_audit_props`
  取九个 profile 字段并合并自带 props，密码登录、LDAP 登录与
  `update-profile` 共用。rpc login 9 条、profile 17 条与 rpc lib 357
  条通过；fmt 与 clippy 通过。已知偏差：`verify-token` 等未接。
- M370 已有：邀请删除与访问申请审计属性。`delete-team-invitation`
  让 `TeamStore::delete_invitation` 返回被删行 id，PG 用
  `RETURNING id` 一次取回，审计 props 带 `invitation-id`；
  `create-team-access-request` 带 `request: 1`。rpc teams 39 条、
  invitations 37 条、rpc lib 357 条与 pg lib 76 条通过；fmt 与
  clippy 通过。已知偏差：未跑 live PG。
- M371 已有：`verify-token` 审计元数据。`CommandResult` 新增
  `audit_name`，审计与 webhook 事件先取它再回退命令名；verify-email
  带 profile props 与 actor，change-email 带 `{email}` 与 token 内的
  profile id。rpc verify_token 24 条、rpc lib 358 条与 audit 5 条
  通过；fmt 与 clippy 通过。已知偏差：webhook 的 profile-id 未用
  actor 覆盖，未跑 live PG。
- M376 已有：复制文件 pointer 分片。`FileCopy` 新增 fragment 集；
  `prepare_file_copy` 对 `fdata/pointer-map` 文件把每页与
  `components` 换成指针 stub，正文编码为 fragment blob；PG 为每个
  fragment 写 `file_data` 行，`storage` 先上传再写对象 id。rpc files
  178 条、rpc lib 360 条与 pg lib 76 条通过；fmt 与 clippy 通过。
  已知偏差：未跑 live PG；缩略图行不复制，与参考实现一致。
- M375 已有：webhook 事件身份与属性。`event_payload` 接收
  replace-props 与 actor，有 replace-props 时整体替换请求参数，
  否则结果属性覆盖参数，最后统一 `clean-props`；`profile-id` 先取
  结果 actor，再回退请求身份。rpc router 37 条与 rpc lib 360 条
  通过；fmt 与 clippy 通过。已知偏差：webhook 不带 `context`，与
  Clojure 的参数剔除规则一致；未跑 live PG。
- M374 已有：注册新建审计。三个新建分支复用 M373 的
  `replace-props` / context 通道：未激活为 `email-verification`，
  邀请激活为 `accept-invitation`，普通激活为 `login`；props 取
  `profile->props` 并补 `from-invitation`，actor 取新 profile id，
  审计名保持 `register-profile`。rpc registration 22 条与 rpc lib
  360 条通过；fmt 与 clippy 通过。已知偏差：未跑 live PG，webhook
  仍未用 actor 覆盖。
- M373 已有：注册重试审计。`CommandResult` 新增 `replace-props` 与
  `audit/context`，审计、telemetry 与 router 一并透传；有
  `replace-props` 时整体替换请求参数，context 先放命令值再由请求
  字段覆盖。`register-profile` 的 blocked 分支带 `from-invitation`
  与 `ignore-because-blocked`，普通重试按报告和阈值选
  `ignore-because-complaints`、`resend-email-verification` 或
  `ignore`。rpc registration 19 条、rpc lib 360 条与 audit 5 条
  通过；fmt 与 clippy 通过。已知偏差：`create` 分支未接，未跑
  live PG。
- M372 已有：`import-binfile` 审计属性。结果带
  `{file nil, generated-by, referer}`，`file` 置 nil 盖住上传描述
  参数；v3 取 manifest 字段，v1 为空。rpc binfile 32 条与 rpc lib
  358 条通过；fmt 与 clippy 通过。已知偏差：未跑 live PG。
- M365 已有：复制项目的库关系重映射。`FileCopy` 带 `libraries`，
  准备副本时按共享索引改 `library_file_id` 并保留 `synced_at`；PG
  按行插入关系与同步行。rpc files 新增 1 条两文件依赖用例、files
  174 条与 rpc lib 357 条通过；fmt 与 clippy 通过。
- M364 已有：复制项目共享索引。`prepare_file_copy` 接收一张
  `index`，`duplicate-project` 先为全部文件预分配 id；跨文件引用
  随索引改指副本。rpc files 新增 1 条、files 173 条与 rpc lib 357
  条通过；fmt 与 clippy 通过。已知偏差：库关系行仍原样复制。
- M359 已有：缩略图 props 持久化。`create-file-thumbnail` 接受可选
  `props`，缺省为空 map；PG 用 verbose transit 写
  `file_thumbnail.props`，不再固定 `{}`。rpc files 新增 1 条、缩略图
  3 条与全量 171 条通过；fmt 与 clippy 通过。
- M358 已有：审计跳过清单。`registry` 按 Clojure 的
  `::audit/skip` 把七个命令（两个环境探针、三个对象缩略图命令、
  一个文件缩略图命令、`push-audit-events`）标为不写 `audit_log`。
  registry 新增 1 条测试，rpc lib 354 条与 audit 5 条通过；fmt 与
  clippy 通过。
- M357 已有：页面读取只读迁移。`get-page` 改走 `read_file_data`，
  旧文件先迁移再取页但不写回，`check-file-features` 用迁移后的
  features。rpc files 新增 1 条、`get-page` 5 条与全量 170 条通过；
  fmt 与 clippy 通过。已知偏差：分享链接 fragment 范围检查未迁移，
  未跑 live PG。
- M356 已有：团队共享文件读时迁移。`cached_library_summary` 改走
  `read_file_data_for_analytics`，缓存未命中时旧文件先迁移并写回；
  只读的 `load_realized_file_data` 已删除。rpc files 新增 1 条、团队
  共享文件 5 条与全量 169 条通过；fmt 与 clippy 通过。已知偏差：
  未跑 live PG。
- M355 已有：文件摘要读时迁移。`get-file-summary` 改走
  `read_file_data_for_analytics`，与统计共用迁移、写回与指针解析；
  文件读关系仍在。rpc files 新增 2 条并全量 168 条通过；fmt 与
  clippy 通过。已知偏差：`redis-cache` 摘要缓存与
  `get-team-shared-files` 迁移未接，未跑 live PG。
- M354 已有：文件统计读时迁移。`get-file-stats` 改走
  `read_file_data_for_analytics`，旧文件先按链接库迁移并把结果写回
  `file`/`file_data`/`file_migration`，当前文件按 `pmap` 口径解析指针
  后再统计，不做 feature 校验。rpc files 新增 2 条并全量 166 条通过；
  fmt 与 clippy 通过。已知偏差：storage 上传后回滚会留下待 GC 的孤儿
  对象，未跑 live PG。
- M353 已有：fragment 回包字段。`get-file-fragment` 把解码内容放在
  `content`，与 Clojure `schema:file-fragment` 和前端类型一致；
  内联、storage 与分享链接 3 条测试通过。
- M352 已有：复制文件后端与元数据。`FileBundleRow`/`FileCopy` 带
  `metadata`，复制前去掉源 `storage-ref-id`；`insert_file_copy` 按
  配置写 storage 对象或内联 db 行，`PgProjectStore` 也接同一套
  writer 与后端。新增 1 条 `#[ignore]` live 用例覆盖 storage 副本；
  rpc `duplicate_*` 9 条、viewer 5 条、pg lib 76 条通过。已知偏差：
  live 未跑，storage 分片与缩略图复制未接。
- M351 已有：存储后端读时迁移。`persist_read_migration` 按配置的
  `file-data-backend` 选择写入口；`storage` 上传新 blob 后把对象 id
  写进 `file_data.metadata.storage-ref-id`，`db`/`legacy-db` 仍写内联
  行。新增 1 条 `#[ignore]` live 用例覆盖对象 id、空 `data`、版本与
  迁移行；pg lib 76 条通过。已知偏差：live 未跑，上传后回滚会留下待
  GC 的孤儿对象。
- M350 已有：复制文件迁移。`FileCopy` 带完整迁移集合；
  `prepare_file_copy` 对旧文件先加载链接库、跑
  `migrate_file_with_libraries`，回写版本、迁移与迁移 features 后再
  重链 id 并编码；PG `insert_file_copy` 在同一事务写
  `file_migration`。旧版本复制用例断言副本为当前版本、86 条迁移齐全；
  rpc files 164 条通过。已知偏差：缩略图重建、审计与 webhook 未接，
  未跑 live PG。
- M349 已有：建文件团队特性回写。`NewFile` 带 `team_id`；
  `update_file::team_feature_update` 公开复用，缺什么补什么并排除
  `no-team-inheritable-features`。PG `create_file` 在锁项目后锁团队
  行，重读 `features`，只在有新增时 UPDATE，再插文件、迁移行、主数据
  与 owner 关系。rpc lib 3 条纯函数用例、files `create_file` 18 条、
  全量 163 条通过。已知偏差：审计与 webhook 未接；未跑 live PG。
- M348 已有：读取时迁移写回。`FileStore` 新增
  `persist_read_migration`（默认 false）；PG 单事务锁活文件行、重查
  版本与迁移集合，已被并发迁移则跳过，否则更新 `file.version`/
  `features`、去重写入 `file_migration`、用 `fdata::encode` 覆盖主
  `file_data` 行（`db`/`legacy-db`），保留原 `modified_at`。rpc files
  163 条通过。已知偏差：`storage` 后端暂无写入口，不写回；未跑 live
  PG。
- M347 已有：读取时迁移。`FileStore` 新增 `file_library_ids`，PG 委托
  `LibraryStore::library_dependencies`；`get-file` 按
  `need_migration` 判断，旧文件先 `decode_realized_file`、补 `:id`，
  再带链接库跑 `file_migrations::migrate_file_with_libraries`，回写
  `data`/`version`/`migrations` 与迁移 features；当前版本仍走
  客户端 feature 决定的 realize。rpc files 162 条、pg lib 76 条通过。
  已知偏差：迁移只在内存返回，未写回 `file`/`file_data`/
  `file_migration`；未跑 live PG。
- M346 已有：迁移读取链接库。`rpc::file_update::libraries_required`
  在迁移待执行或任一验证 flag 打开时要求加载库；PG 适配器先算
  `need_migration`，需要时调用 `load_libraries`，迁移与引用完整性校验
  共用同一份 `Libraries`，对齐 Clojure 在 `fmg/migrate-file libs`
  前解析库的顺序。rpc lib 350 条、pg lib 76 条通过。已知偏差：导入
  路径在参考实现里也是空库集合（relations 最后才写），`get-file` 读
  路径仍不迁移，未跑 live PG。
- M345 已有：导入文件 schema 校验。`BinfileImportCommands` 与
  `CloneTemplateCommands` 新增 `with_file_schema_validation(strict,
  soft)`；v1/v3 管线在迁移之后跑 `save-file!` 的 schema 步骤：strict
  用 `fileschema::schema_invalid`（`assertion/data-validation`，HTTP
  500）中止导入，soft 只记错误后继续；`server` 按
  `file-schema-validation`/`soft-file-schema-validation` 接线。rpc
  binfile 31 条、rpc lib 347 条通过。已知偏差：v3 无条件的
  `ctf/check-file` 未移植，仍是自写 schema 子集，未跑 live PG。
- M344 已有：导入时文件迁移。`StoredFile` 新增 `migrations` 字段，
  `import-binfile` 与 `clone-template` 在写事务前对每个文件调用
  `file_migrations::migrate_file`（空历史按声明版本合成 legacy 集合），
  回写 `data`/`version`/迁移集合并合并迁移 features；v1 与 v3 共用。
  PG `write_import` 在 `file_data` 之后写 `file_migration` 行。
  rpc binfile 27 条、binfile 122 条、rpc lib 347 条、pg lib 76 条通过。
  已知偏差：迁移用空库集合，未跑 live PG，`file-schema-validation`
  未接。
- M343 已有：binfile v1 导入。`import-binfile` 与 `clone-template` 接受
  v1 格式：`crates/binfile/src/v1.rs` 解析 17 字节头后的 zstd 流与
  metadata/files/rels/sobjects 四段（mark 1/2/3/4/5 + Fressian），
  `plan_write` 为新文件与 media 行分配新 UUID，对象按缩略图
  media-id 选择 `file-object-thumbnail`/`file-media-object` 桶上传。
  `stored.rs` 抽出 `process_file_data` 供 v1/v3 共用；v2 仍回
  `unsupported-version`。binfile 122 条、rpc binfile 27 条、rpc lib
  347 条、pg lib 76 条通过。已知偏差：v1 不跑文件迁移，缺存储对象
  报 `invalid-binfile-v1`，未跑 live PG。
- M342 已有：binfile 外部库解析。v3 `import-binfile` 读取 manifest 的
  `externalLibraries`：`BinfileImportStore` 新增 `shared_files_by_slug`
  与 `file_can_edit`，PG 按团队 slug 查共享文件并校验编辑权限；唯一且
  可编辑的候选自动写入 `file-library-rel`，外部库旧 ID 并入文件映射，
  因此 `component-file` 指向目标库；`end` 事件回真实 `resolution`
  （每文件 `done`/`pending`）。`crates/binfile` 同时拆出共享
  `relink` 与 `resolution` 模块，`stored_file` 接收完整 ID 索引。
  rpc binfile 24 条、binfile 116 条、rpc lib 347 条、rpc files 161 条、
  pg lib 76 条通过。已知偏差：未跑 live PG，`link-later` 只回候选，
  `clone-template` 忽略 `resolution`。
- M341 已有：binfile 上传会话消费。`FileStore` 新增
  `consume_upload_session`，PG 用 `UPDATE upload_session SET
  deleted_at = now()` 原子消费；`import-binfile` 在分片读完并拼接
  成功后调用。会话消失或已被并发消费回 `object-not-found`。rpc
  binfile 20 条、rpc lib 347 条、rpc files 161 条、pg lib 76 条通过。
  已知偏差：未跑 live PG，分片与会话行的清理由 `objects-gc` 继续处理。
- M340 已有：组织团队照片。`add-team-to-organization` 接到
  `public-uri`，Nitrate 回包先经 `add_organization_photo`，在
  `organization` 下写 `custom-photo = <public-uri>/assets/by-id/<logo-id>`；
  缺团队、缺组织或缺 logo id 时保持原值。rpc nitrate 119 条、rpc lib
  347 条通过。已知偏差：未跑真实 Nitrate，只认 UUID 形状的 logo id。
- M339 已有：Nitrate 团队回传。`set_team_organization` 改为返回
  `Option<Value>`，客户端读取 `add-team` 的 JSON 回包并把 camelCase 键
  转成 kebab-case 关键字、UUID 字符串转 `Uuid`；加入组织通知因此能
  透传 Nitrate 返回的团队与组织信息。rpc nitrate 119 条、rpc lib 347
  条通过。已知偏差：未按 `logo-id` 合成 `custom-photo`。
- M338 已有：组织团队变更通知。`remove-team-from-organization` 与
  `add-team-to-organization` 在 Nitrate 写入成功后向团队主题发布
  `team-organization-change`；移出带组织名与 `team-no-longer-belong`
  通知，加入带团队 id 与 `team-belong` 通知。rpc nitrate 119 条、rpc lib
  347 条通过。已知偏差：加入通知只带 `team.id`，未跑真实 Nitrate/Redis。
- M337 已有：tokens-lib 普通 map 深校验。`set-tokens-lib` 的 map 形态
  改走 `check_tokens_lib_value`，要求 `:sets`/`:themes`/`:active-themes`
  三字段并检查集合树与主题树叶子。changes 84 条、rpc lib 347 条通过。
  已知偏差：参考实现是 TokensLib 记录谓词，DTCG JSON 解码未接。
- M336 已有：建团队与邀请同事务。`create-team-with-invitations` 先选好
  `team_id`，`TeamCreationStore::create_team_with_invitations` 在一个事务
  里插团队、owner 关系、`Drafts` 项目与全部邀请行；`upsert_invitations`
  让整批邀请（含 `sendmail` 任务）一次提交。invitations 34 条、rpc lib
  347 条、pg lib 76 条通过。已知偏差：配额检查仍在事务外。
- M335 已有：建团队邀请预检。`create-team-with-invitations` 在
  `create_team` 之前检查静音的邀请人与被邀请人、bounce 与 complaint；
  `pending_invitations` 的 `team_id` 改为可选，新团队跳过成员表查询，
  被拒时不再创建团队。invitations 34 条、rpc lib 347 条通过。已知偏差：
  团队与邀请行仍是两次事务，写库失败仍可能留下团队。
- M334 已有：库摘要 Redis 缓存。`SummaryCache` trait +
  `file_summary_cache_key`（`penpot.library-summary.<tenant>.<id>`，30 天），
  `get-team-shared-files` 命中缓存直接回摘要，未命中计算并写回，
  缓存错误 fail-open；server 的 `RedisSummaryCache` 只在 `redis-cache`
  flag 打开时接线。rpc lib 347 条、server 32 条、文件集成 161 条通过。
  已知偏差：无真实 Redis live 用例。
- M333 已有：tokens-lib 树与叶子。集合树要求有序 map 与字符串键，
  叶子走 `check_token_set_attrs`，跨树重复 id 报错；主题树要求
  组 → 名称两层有序 map，叶子走 `check_token_theme_attrs`。
  changes 83 条、pg 76 条、rpc lib 347 条、rpc 文件集成 159 条通过。
  已知偏差：普通 map 形态的库仍未深校验。
- M332 已有：`set-tokens-lib` 外层结构。只接受
  `penpot/tokens-lib/v1.4`，payload 必须是三项 list/array 或三键 map，
  `sets`/`themes` 必须有序 map，`active-themes` 必须是字符串集合；
  旧 tag 报「has unsupported tag」。changes 82 条、pg 76 条、rpc lib
  347 条、rpc 文件集成 159 条通过。已知偏差：普通 map 维持开放口径，
  v1.1–v1.3 读侧迁移未接。
- M331 已有：assign 操作键口径。`mod-obj` 的 assign `:value` 每个键都必须是
  关键字，字符串键报「has a non-keyword key」。changes 81 条、pg 76 条、
  rpc lib 347 条、rpc 文件集成 159 条通过。
- M330 已有：`set-token-set` 的 `:tokens` 只接受有序 map。普通 map 与
  标量都报「is not an ordered map」，与参考的 `[:fn d/ordered-map?]`
  一致。changes 81 条、pg 76 条、rpc lib 347 条、rpc 文件集成 159 条
  通过。
- M329 已有：token-theme 集合口径。`check_token_theme_attrs` 的 `:sets`
  只接受 transit 集合，向量报「is not a set of strings」；集合内非字符串
  仍报错。changes 81 条、pg 76 条、rpc lib 347 条通过。已知偏差：
  token-set 的 `:tokens` 仍接受普通 map。
- M328 已有：处理期形状校验补齐。`mod_obj` 操作后、`mov_objects` 移动后、
  `reg_objects` 重组后都调用 `ensure_valid_shape`，失败回
  `assertion/data-validation`。changes 81 条、pg 76 条、rpc lib 347 条、
  rpc 文件集成 159 条通过。已知偏差：assign/set 值仍按 `::sm/any`。
- M327 已有：`set-tokens-status` 集合口径。新增 `check_uuid_set`，
  theme-ids 与 set-ids 只接受集合，向量报错。changes 78 条、rpc lib 347 条、
  pg 76 条通过。已知偏差：`:shapes` 在参考里是 `::sm/any`。
- M326 已有：add-obj 处理期形状校验。`add_obj` 写入前调
  `ensure_valid_shape`，失败回 `assertion/data-validation` 并带 shape-id 与
  details。changes 78 条、pg 76 条、rpc 文件集成 159 条通过。已知偏差：
  mod-obj/reg-objects/mov-objects 的处理期校验未接。
- M325 已有：set-touched 只接受集合。`check_operation` 只接 transit set，
  向量不再放行，集合内非 keyword 单独报错。changes 77 条、rpc lib 347 条、
  pg 76 条通过。已知偏差：assign/set 值仍按 `::sm/any`。
- M324 已有：库颜色变更闭集。`fileschema::check_closed` 公开复用，
  `add-color`/`mod-color` 的 color、gradient、image、transform 四层都拒绝
  未知键。changes 77 条、fileschema 59 条、pg 76 条、rpc 文件集成 159 条
  通过。已知偏差：gradient stop 在参考里也不是闭集。
- M323 已有：`add-obj :obj` 完整形状 schema。`fileschema::validate_shape`
  提供容器无关入口，要求 selrect/points/transform/transform-inverse/
  parent-id/frame-id 与类型分支，`check_add_obj` 统一转调。changes 77 条、
  fileschema 59 条、pg 76 条、rpc 全量通过。已知偏差：`mod-obj` 的
  assign/set 值仍浅检查。
- M322 已有：共享 `fileschema` crate。`rpc::file_schema` 的全部检查搬到
  `crates/fileschema`，`rpc` 侧改为 `pub use` 转发，`pg` 的调用路径不变。
  fileschema 58 条、rpc lib 347 条、pg 76 条通过。已知偏差：纯搬家，
  `add-obj :obj` 仍是浅检查。
- M321 已有：update-file 默认 change schema 校验。`ValidationMode` 新增
  `skip_changes`，由 `skip-validate` 填充；pg 默认严格校验，soft 模式记
  日志，skip 模式跳过。changes 77 条、rpc lib 405 条、rpc 文件集成 159
  条、pg 76 条通过。已知偏差：仍为 Rust 子集校验，完整 malli 对齐继续。
- M320 已有：change schema 接入 `update-file`。`changes::check_changes`
  汇总逐条错误并返回 `change N:` hint；pg 在 schema strict/soft flag 下
  先校验再应用。token attrs 兼容 tagged 值。changes 77 条、rpc lib 405
  条、pg 75 条通过。已知偏差：参考实现总是校验，当前仍由 flag 控制。
- M319 已有：token change schema。`changes::validate_change` 覆盖
  set-tokens-lib、token/集合/主题的 set、tokens-status、两类集合路径移动、
  rename-token-set-group、base-font-size 与 tokens-source；检查 token 名、
  20 类 type、UUID 集合与路径向量。已补合法表与 23 个错误分支；changes
  75 条、rpc lib 405 条通过。已知偏差：tokens-lib 只查外形，尚未接
  RPC 入口。
- M318 已有：component 与 typography change schema。
  `changes::validate_change` 覆盖组件的 add/mod/del/restore/purge 与排版
  的 add/mod/del；检查主实例引用、60 字符 variant 属性、point delta 与
  十个字体字符串。已补合法表与 17 个错误分支；changes 73 条、rpc lib
  405 条通过。已知偏差：尚未接 RPC 入口。
- M317 已有：color 与 media change schema。`changes::validate_change`
  覆盖 add/mod/del-color 与 add/mod/del-media；库颜色要求 id/name 且
  color/gradient/image 恰有其一，媒体检查宽高、mtype、media-id 与可选
  时间字段。已补合法表与 18 个错误分支；changes 71 条、rpc lib 405 条
  通过。已知偏差：未做 closed-map 键白名单，尚未接 RPC 入口。
- M316 已有：object change schema。`changes::validate_change` 覆盖
  add-obj、mod-obj、del-obj、mov-objects、reorder-children、reg-objects
  与 fix-obj；检查 obj 身份字段、四种操作形状、parent-id 与 UUID shapes。
  已补合法表与 19 个错误分支；changes 69 条、rpc lib 405 条通过。已知
  偏差：深层 shape 仍由 rpc 的 file_schema 负责，尚未接 RPC 入口。
- M315 已有：comment 与 page change schema。`changes::validate_change`
  增加 set-comment-thread-position 与 add/mod/del/mov-page：评论位置
  检查 thread/page UUID、可空 frame-id 与 point 坐标；页面检查 id、
  name、背景、像素网格与移动序号。已补合法表、16 个错误分支与未知
  类型放行测试；changes 67 条、rpc lib 405 条通过。已知偏差：尚未接
  RPC 入口，对象与资源类变更留给后续。
- M314 已有：page-level change schema。`changes::validate_change`
  按 `:type` 检查 set-guide、set-flow、set-default-grid 与
  set-plugin-data 的 UUID、枚举、数值、颜色和值类型；未知类型仍交给
  dispatcher。已补 7 个合法、13 个错误分支与未知类型放行测试；changes
  65 条、rpc lib 405 条通过。已知偏差：尚未接 RPC 入口，其余页面
  变更 schema 留给下一片。
- M313 已有：file metadata schema。`validate_file_metadata` 检查
  `storage-ref-id` 为 UUID，`generated-by` 与 `referer` 为字符串，
  未知键允许。已知偏差：尚未接完整 `check-file` 入口。
- M312 已有：token value schema。`file_schema::check_token_value` 按
  token 类型检查 generic、numeric、percent、opacity、font-family、
  font-weight、typography 与 shadow；复合值补向量/引用/字段与范围
  校验。已知偏差：不是完整 malli 运行时移植，错误文案未接 i18n。
- M311 已有：前端异常 mattermost 通知。`MattermostExceptionReporter` 按
  `send-mattermost-notification!` 排版，`ExceptionFanout` 同时驱动 PG 与
  webhook；rlimit 与 audit 共用新的 `mattermost` 模块（转义 + 后台 POST）。
  已知偏差：webhook 未配置时不发，未跑真实端点。
- M310 已有：前端异常事件落库。`push-audit-events` 在 flag 判断前把
  `unhandled-exception`/`exception-page` 交给 `ExceptionReporter`，
  server 写 `server_error_report`（source 4），audit-log 行与之共用 id。
  已知偏差：context 是单行 EDN 近似 pprint；mattermost 未接。
- M309 已有：rlimit mattermost 排版对齐。hint 按 `d/escape-markdown`
  转义，正文补 `backend-version`、去掉 rlimit 报告没有的 href 行，
  info 放进 ``` 围栏并按 sorted-map 键序输出。已知偏差：一键一行
  近似 pprint，行内缺少 limit 的内部配置字段。
- M308 已有：rlimit 事件与落库报告对齐。`RateLimitEvent.method` 改用命令名
  （无模块前缀），与 Clojure `::method` 一致；`server_error_report` 的
  context 补 `:backend/host` 并按 sorted-map 顺序排列。已知偏差：仍是
  单行手写布局，未复刻 `pp/pprint-str` 的换行。
- M307 已有：rlimit mattermost 通知。配置 `PENPOT_ERROR_REPORT_WEBHOOK`
  后，拒绝事件异步 POST Markdown 摘要；未配置时不发。
- M306 已有：rlimit 拒绝事件落库。每次 429 生成 `RateLimitEvent`，server
  异步写 `server_error_report`（source 5）；mattermost 未接。
- M305 已有：rlimit 启动重试。配置文件存在但解析失败时以空表启动，
  watcher 继续按 5s 重试；修好文件无需重启，缺失路径保持关闭。
- M304 已有：rlimit 配置改动检测。`RateLimiter` 记住上次成功加载的
  mtime，watcher 只在文件改动时重新解析；坏文件保留旧表并在下一轮重试。
- M303 已有：rlimit 刷新间隔自适应。watcher 每轮 reload 后重新读
  `rlimit.edn` 的 `^{:refresh ...}`，下一轮按新间隔 sleep，改配置不必重启；
  低于 100ms 的值抬到 100ms，避免忙循环。server 20 条 + 2 条 live 通过。
- M302 已有：rlimit 桶补令牌时钟。`bucket.lua` 在每次放行时都刷新
  `timestamp`，即使没有攒够整令牌；`bucket_step` 改为在 `allowed` 分支
  更新 `last`，未放行时保留旧时间戳，补令牌不再提前。rlimit lib 20 条、
  rpc 全量 1091 条通过。
- M301 已有：rlimit 内存后端回收。每条计数带 `expires_at_ms`：fixed
  window 取窗口结束，bucket 取补满到 `capacity` 的时刻；按注入时钟每
  60 秒扫描，丢弃过期条目，未到期的计数保持原状。rlimit lib 19 条、
  rpc 全量 1090 条通过。
- M300 已有：climit 空闲回收。`ConcurrencyLimiter` 的缓存改成带
  `last_used` 的 `Registry`，按 `min(keepalive, 60s)` 扫描，只淘汰
  没有请求持有、且空闲超过 5 分钟的桶；正在执行或排队的状态不会被
  误删。climit 12 条、rpc 全量 1087 条通过。
- M299 已有：rlimit 默认规则合并。`LimitTable::parse` 读完 `:default` 后
  把它并进每个命令条目，按 limit 名去重，命令自身的同名规则优先；
  `limits_for` 返回合并后的切片，请求路径不额外分配。带专属条目的命令
  不再绕过全局窗口。rpc lib 16 条 rlimit、rpc 全量 1085 条通过。
- M298 已有：rlimit 配置热刷新。`LimitTable` 读取 `^{:refresh "30s"}`，
  缺省 5 秒；`RateLimiter` 把表放进 `RwLock<Arc<LimitTable>>`，新增
  `reload` 并在内容变化时换表；server 起 ticker 定时重读，解析失败保留
  旧表。rpc lib 14 条 rlimit、rpc 全量 1083 条通过，新增元数据解析与
  换表用例。
- M297 已有：rlimit 响应头。每个 limit 返回剩余量与 reset 的 epoch 秒，
  `x-rate-limit-remaining` 与 `x-rate-limit-reset` 按
  `<limit>=<值>&...` 拼接；允许的应答与 429 都带这两个头，soft 模式仍
  只计数不带头。rpc lib 12 条 rlimit、router 429 头断言通过。
- M296 已有：rlimit Redis 后端。`rpc::rlimit` 抽出 `RateLimitBackend` 与
  进程内实现，window/bucket 键与 Clojure 共用（租户、limit 名、模块、
  命令、主体），周窗口从周一起算；server 内嵌两份 Lua，Redis 出错按
  Clojure 口径 fail-open，连不上时退回单进程计数；`soft-rpc-rlimit`
  只计数不阻断。rpc 全量 1080 条、server 19 条 + 2 条 live 通过，fmt 与
  clippy 通过。已知偏差：`x-rate-limit-remaining`/`reset` 响应头未回写，
  配置 5 秒热刷新未移植。
- M295 已有：订阅保留期接入字体删除。`FontStore::team_subscription` 默认
  `None`，`PgFontStore` 委托 `PgTeamStore`；`delete-font` 与
  `delete-font-variant` 由 `FontCommands::with_subscriptions` 控制。fonts
  集成 25 条通过。至此 Clojure 中 `ldel/get-deletion-delay` 的调用点全部
  在 Rust 侧有对应实现。已知偏差：未跑 live PG。
- M294 已有：订阅保留期接入文件快照。`SnapshotCommands::with_subscriptions`
  让 `delete-file-snapshot` 与 `restore-file-snapshot` 的自动备份走
  `FileStore::team_subscription`；server 从文件命令的 flag 透传。files 集成
  159 条通过。已知偏差：字体删除仍用全局延迟；未跑 live PG。
- M293 已有：订阅保留期接入 delete-project。`ProjectStore::team_subscription`
  默认 `None`，`PgProjectStore` 按项目所属团队的 owner props 查询；
  `ProjectCommands::with_subscriptions` 由 server 按 flag 打开。projects
  集成 22 条通过。已知偏差：快照与字体删除仍用全局延迟；未跑 live PG。
- M292 已有：订阅保留期接入 delete-team。`TeamStore::team_subscription` 默认
  `None`，`PgTeamStore` 按团队 owner 的 props 查询；`TeamCommands::with_subscriptions`
  由 server 按 flag 打开，`delete-team` 用套餐延迟写 `deleted_at`。teams 集成
  37 条通过。已知偏差：项目、快照与字体删除仍用全局延迟；未跑 live PG。
- M291 已有：订阅保留期接入 delete-file。`rpc::logical_deletion` 集中
  `TeamSubscription` 与 `deletion_delay_ms`（unlimited 30 天，
  enterprise/nitrate 90 天，canceled/unpaid 回全局值），pg 的自动快照
  改为复用；`FileStore::team_subscription` 默认 `None`，`PgFileStore` 按
  团队 owner 的 props 查询，`FileCommands::with_subscriptions` 由 server
  按 flag 打开。rpc lib 2 条 + files 2 条 + pg 10 条通过。已知偏差：
  团队/项目/快照/字体删除仍用全局延迟；未跑 live PG。
- M290 已有：rlimit 计数与路由。`rpc::rlimit::RateLimiter` 在进程内按
  `<limit 名>:<主体>` 计数，window 满窗拒绝、bucket 按时间补令牌；主体
  用 profile id，未登录回落到 `client-ip`。超限产生 `rate-limit` /
  `request-blocked`，HTTP 429 带 `retry-after`。`AppState` 增加
  `with_rate_limiter`，server 在 `rlimit` flag 下读 `rpc-rlimit-config`。
  rpc lib 8 条 rlimit + router 1 条 429 用例；`cargo test -p rpc` 1067 条
  通过。已知偏差：计数只在单进程，Redis Lua 后端与 soft 采样日志未移植。
- M289 已有：rlimit 配置与查找。`crates/rpc/src/rlimit.rs` 解析
  `backend/resources/rlimit.edn` 的 `^{...}` 元数据、`;;` 注释、`#{}`
  命令集合与 `:default`，把 `[name strategy opts]` 转成 window/bucket
  规格；命令名去掉 `main/` 前缀，未命中的命令回 `:default`。rpc lib
  新增 4 条测试通过。已知偏差：计数与 429 折返留给 M290。
- M26 已有：访问令牌与 MCP key。`get-access-tokens` 按
  `expires_at, created_at` 返回当前 profile 的行，去掉 `perms`；普通
  令牌隐藏 `token`，`type = "mcp"` 的行保留明文供页面拼服务器 URL。
  `create-access-token` 校验 1–250 UTF-16 的 `name`，`expiration` 支持
  `720h` 等预设，签无头 JWE（`iss`/`uid`/`iat`/`tid`），MCP issuer 为
  `urn:penpot:mcp-token`，并在同一事务里替换旧的 MCP key；
  `delete-access-token` 按 `(id, profile_id)` 删除。`SessionClaims` 增
  `tid`，`TokenResolver` 的 `Token` 分支改用无 `kid`/`ver` 的解码，
  与 Clojure 令牌形态一致。rpc 7 条 + session 1 条 + rpc auth 1 条 +
  pg live 1 条；workspace 546 passed + 34 ignored；Chrome 已验
  `/settings/integrations` 的创建、列表、MCP 重生成与删除。已知偏差：
  令牌配额、MCP issuer 的正常 resolver 接受未接；弃用的
  `get-current-mcp-token` 由 M96 补齐。
- M27 已有：团队 webhook 设置。`get-webhooks` 成员可读并按 `uri`
  排序，行带 `is-active`/`error-code`/`error-count`/`profile-id`；
  `create-webhook` 先查编辑权限与每队 8 条配额，再发 HEAD 探针；
  `update-webhook` 仅在 URI 变化时探测，并清空错误计数；
  `delete-webhook` 按 hook 所属队伍校验权限后回 204。HEAD 的 200/204
  视为通过，其它状态与传输失败按 Clojure 的 hint 映射。rpc 16 条 +
  命令内 3 条 + pg live 1 条；workspace 565 passed + 35 ignored。
  已知偏差：读取权限未接组织 owner 回退、变更不发 broadcast。
- M28 已有：团队、成员与邀请列表管理。`get-team-info` 公开只回
  id/is-default/features；`get-team-users` 支持 team-id 或 file-id；
  `get-team-invitations` 回 email/role/expired。`create-team` 同事务写
  团队、owner 关系、`Drafts` 项目与项目 owner 关系；`update-team`
  要编辑权限；`delete-team` 只允许 owner、默认团队不可删，软删与
  `delete-object` 任务同事务。成员角色、移出、离开（唯一 owner 转移）、
  邀请改角色与删除都按 Clojure 的错误码实现。rpc 18 条 + pg live 1 条；
  workspace 583 passed + 36 ignored。已知偏差：邀请创建/token/邮件、
  组织/Nitrate 分支、配额与 broadcast 未接（M93 补齐了 `update-team-photo`，
  头像复用 `profile` 桶写入器）。
- M29 已有：团队邀请创建、邀请 token 与邀请邮件。
  `create-team-invitations` 兼容 `emails + role` 与
  `invitations: [{email, role}]` 两种参数（互斥），仅 owner/admin 可写，
  admin 不能邀请 owner，单请求上限 25；邮件格式先清洗去重再计数；
  跳过已是成员与重复地址，邀请者与被邀请者 `is_muted` 都拒。
  `team_invitation` 行与 `sendmail` 任务同事务写入，5 分钟内重复请求
  只刷新不重发；冲突时保留原 `created_by`。邀请令牌
  `iss=team-invitation`（7 天），`profile-id` 取邀请行创建者；
  邮件 `extra-data` 附 30 天 `profile-identity` 令牌，两者都无
  `kid`/`ver` 头。`invite-to-team` 模板编译期内嵌，最小 Selmer 子集
  渲染，`props.notifications.email-invites = :none` 时只建行不发信。
  `get-team-invitation-token` 要编辑权限。rpc 18 条 + 命令内 2 条 +
  mailer 5 条 + session 2 条 + pg 单测 3 条 + pg live 1 条；workspace
  613 passed + 37 ignored。已知偏差：组织/Nitrate、访问请求自动入队、
  配额、审计/broadcast、`create-team-with-invitations`、邮箱域黑名单与
  按 profile 统计的静音阈值未接；批量逐行提交；邮箱验证关闭时
  「已有 profile 直接入队」的捷径未接。
- M30 已有：团队邀请接受。公开 `verify-token` 用无头 JWE 解邀请
  claims，token 上限 5000；过期回 `invalid-token/token-expired`，
  非 `team-invitation` issuer 回 `invalid-token`，组织/Nitrate
  token 回 `invalid-invitation-token`。匿名者只有邀请行仍有效时得到
  `state=pending`，带 `member-id` 指向登录、否则指向注册；已登录者
  按 `member-id` 或清洗后的邮箱匹配，邮箱不符回
  `invalid-token/email-mismatch`，被封锁 profile 回
  `restriction/profile-blocked`。接受事务锁邀请行，按行内角色写
  `team_profile_rel`（冲突不改已有角色）、激活 profile、删除邀请与
  访问请求，回原始 claims 加 `state=created`，并以邀请行内创建者和
  当前 profile 回填 `profile-id`/`member-id`。`Token::decode_claims`
  支持任意 Transit claims map。rpc 13 条 + session 新增 3 条 + pg
  live 2 条；workspace 629 passed + 39 ignored。已知偏差：
  `verify-email`/`change-email`/`auth` issuer、组织/Nitrate 邀请、
  配额、审计、broadcast 与 admin-console 成员探针未接。
- M31 已有：注册与邮箱验证闭环。`prepare-register-profile` 校验
  `login-with-password`/`registration` flag、可选邀请、邮箱域黑/白
  名单、bounce/complaint 报告与密码强度，签 7 天
  `prepared-register` 无头 JWE（不写已有 profile 的 `profile-id`）；
  `register-profile` 在同一事务内锁有效邀请、插 profile、建默认
  `Default` 团队与 `Drafts` 项目、回填默认引用并排队 `sendmail`。
  邮箱验证开启时新 profile 保持 inactive 并发 72 小时验证邮件，
  关闭时直接激活并开 session；已有 profile 不可借匿名注册拿
  session，inactive 重复注册按 `email-verify-threshold`（默认
  15 分钟）重发。`verify-token` 新增 `verify-email` issuer：激活
  profile、写 session、回 claims 加 profile 并透传邀请 token；
  `login-with-password` 在邀请 `member-id` 匹配时回
  `{invitation-token}`。默认团队 features 从 flags 派生，域列表
  支持环境集合与两个可选文件。rpc 16 条注册 + `verify-token` 新增
  6 条 + config 表对齐 + mailer 2 条 + pg live 1 条；workspace
  658 passed + 40 ignored。已知偏差：`change-email`/`auth` issuer、
  `climit`、注册路径仍只查全局报告（profile 级阈值见 M32）、审计与
  broadcast 未接。
- M32 已有：密码恢复闭环。`request-profile-recovery` 对未注册、
  muted、全局 bounce/complaint、profile 级 bounce/complaint 超阈值
  或 `email-verify-threshold` 内的地址都静默回 204，避免泄露账号
  是否存在；命中时同事务刷新 `modified_at` 并排队 15 分钟
  `password-recovery` 邮件，`extra-data` 带 30 天
  `profile-identity` 令牌。`recover-profile` 先按 Clojure 顺序校验
  密码强度，再解令牌与 `iss`，同一事务写新哈希、置
  `is_active = true` 并排队 `password-changed` 邮件；未知 profile
  静默回 204。两个模板都编译期内嵌；`profile-complaint-*` 与
  `profile-bounce-*` 四个配置键已接。rpc 13 条 + mailer 2 条 +
  profile 测试补改密邮件 + pg live 1 条 + profile live 1 条；
  workspace 673 passed + 41 ignored。已知偏差：Redis 登录锁定与审计事件
  未接；重置密码不主动删除其它会话，与 Clojure 一致。
- M33 已有：资料邮箱变更闭环。`request-email-change` 无 SMTP 时先查
  占用（含待物理删除行）再行锁直改；有 SMTP 时按 Clojure 顺序查地址
  冲突、`is_muted`、profile 级 bounce/complaint 阈值与两地址的全局
  报告，通过后排队 15 分钟 `change-email` 确认信到当前地址，
  `extra-data` 带 30 天 `profile-identity`。公开 `verify-token` 匿名
  接受 `:change-email`，不建 session；PG 锁 profile 后拒绝任何占用
  （含自己）再写回。`change-email` 模板编译期内嵌；`server` 接
  `PgEmailChangeStore`。rpc 10 条 + `verify-token` 新增 4 条 + mailer
  2 条 + pg live 1 条；workspace 689 passed + 42 ignored。已知偏差：
  未知 profile 的链接回 `invalid-token`、审计未接、请求阶段事务边界
  更细；pg live 待本机 PG 起后补跑。
- M34 已有：文件评论纵切。前端 workspace 调用的 14 条评论命令接真实
  PG：线程列表/单线程/评论列表/评论用户，创建线程（锁 file 取 seqn、
  同事务插线程与首条评论）、创建与编辑评论、解决/移动/换 frame、
  删除与批量已读。权限沿用文件关系三表并集，`share-id` 可传但不授权；
  `participants` 解 Transit JSONB，`mentions` 为 `uuid[]`，position 为
  tagged point；改删只允许作者。rpc 路由 11 条 + 单元 3 条 + pg live
  1 条；workspace 703 passed + 43 ignored。已知偏差：评论邮件、配额、审计/
  webhook、share-link 与 `team-id` 变体未接；新线程 `page-name` 为
  NULL（需 Fressian）；pg live 待本机 PG 起后补跑。
- M35 完成：文件打开只读纵切。新增 `crates/fdata`，按六字节头解
  v1 Transit/LZ4 block、v3 Transit/zstd、v4 Fressian/zstd、v5
  Fressian/LZ4 frame；Fressian 子集覆盖 packed 整数、缓存、列表、
  字符串、bytes、UUID、instant、keyword/symbol、map/linked-map、
  set/vector/list/seq 与 `penpot/pointer-map/v1`、
  `penpot/objects-map/v2`，并带 128 层深度与集合上限；只读，不写。
  `get-file` 登录必需、文件关系可读后返回元数据、features、权限与
  解码后的 `data`；`db`/`legacy-db` 已接。`get-file-fragment`
  按 `(file_id, id, type='fragment')` 取行解码，`share-id` 可传不授权。
  fdata 17 条 + rpc 路由 5 条 + 单元 3 条 + pg live 1 条（`#[ignore]`，
  待跑）；backend-rust 728 passed + 44 ignored，fmt/clippy 全绿。
  已知偏差：文件迁移、feature 交集、老客户端 realize、
  ETag/304（由 M37 补齐）与 `get-view-only-bundle` 未接。
- M36 完成：storage 文件数据读取。`get-file` 与 `get-file-fragment`
  读 `file_data.metadata.storage-ref-id`，经 `FileBlobStore` 从对象存储
  取 blob 后交给 `crates/fdata` 解码；`server` 默认接 `FsStore`，配置
  S3 时加挂 `S3Store`。缺引用、读取失败与解码失败有独立错误码。
  rpc 文件路由 26 条、单元 4 条、pg live 1 条（`#[ignore]`，待跑）；
  已知偏差：对象存储读取没有 ETag/版本条件，写路径仍未接。
- M37 完成：文件 ETag/304。`get-file` 用轻量文件版本行生成弱
  `ETag`；权限、`revn`、`vern` 或修改时间变化都会换 key。匹配的
  `If-None-Match` 直接回空体 304，不查完整 blob；200 响应也带
  `ETag`。条件逻辑目前只接 `get-file`，文件迁移集合用固定标记，
  等迁移移植时同步更新。
- M38 完成：文件 feature 兼容检查。`get-file` 在解码 blob 前按
  `common/src/app/common/features.cljc` 取团队与全局 no-migration
  feature 的并集，先检查客户端声明，再检查文件是否缺少迁移或含
  未启用 feature；缺 `components/v2` 的文件回
  `file-in-components-v1`。客户端可省略 frontend-only 与
  backend-only feature。配置 crate 的 feature 分区表和团队并集也有
  CLJC 源码对齐测试。
- M39 完成：只读查看器纵切。公开 `get-view-only-bundle` 支持
  团队成员与匿名 share-link 两种读路径，先查文件成员关系再按
  `(share-id, file-id)` 查分享链接；回 `users`、`profiles`、
  `fonts`、`project`、`share-links`、`libraries`、`file`、`team`、
  `permissions` 九个键。分享链接路径只回当前链接，主文件页面按
  `pages` 过滤，成员邮箱脱敏，`permissions` 与 `team.permissions`
  带 `in-team`，链接库只保留实例引用到的组件。分享链接路径先
  realize `pages-index`/`components` 顶层指针，再按 main instance
  子树递归收集组件引用。rpc 路由 5 条 + pg live 1 条（`#[ignore]`，
  本机 5433 未监听，只做编译校验）；fmt/clippy 全绿。已知偏差：
  objects-map 老形态与 `get-file`/`get-file-fragment` 复用未接。
- M40 完成：老客户端 fdata realize。新增 `commands/realize.rs`：
  `PointerLoader` trait、`client_claims`、`needs_realize`、
  `realize_pointers` 与 `realize_objects`。`get-file` 解码 blob 后，
  文件带 `fdata/pointer-map` 且客户端没声明时解析指针，带
  `fdata/objects-map` 且客户端没声明时把每页 `ObjectsMap` 展平成
  普通 map；缺 fragment 回 `fragment-not-found`。M39 查看器的
  pointer realize 改为共用这套走查。realize 单测 7 条 + rpc 文件
  路由 4 条；fmt/clippy 全绿。已知偏差：Fressian legacy
  `penpot/objects-map/v1` 打包字节不展平，`get-file-fragment` 不
  做 realize。
- M41 完成：主模块环境与会话探针。新增公开 `get-environment-data` 与
  弃用的 `get-enabled-flags`，只回 `audit-log`、`telemetry` 与当前
  flags 的交集；`logout` 在 `profile-id` 与当前登录一致时删当前
  `http_session_v2` 行并写清空 cookie，不一致时原样回 `{}`（匿名无参
  仍走清 cookie 分支，与 Clojure 相同）；`get-project` 需登录与项目读
  权限，回完整 project 行；`get-team` 需登录，按 `id` 或 `file-id`
  取团队，回完整 team 行与折叠后的 `permissions`，`is-default` 按
  profile 的默认团队计算。rpc 环境/登出 6 条 + 项目 2 条 + 团队 2 条；
  pg live 扩展项目与团队各 1 条（`#[ignore]`）。fmt/clippy 全绿。
  已知偏差：SSO logout redirect、`get-penpot-version` 与 management
  的 profile 探针未接。
- M42 完成：分享链接写操作。`create-share-link` 需文件编辑权限，校验
  `who-comment`/`who-inspect` 的 250 字符上限，插入 `share_link` 行并回
  完整分享链接（含 `pages` 集合）；`delete-share-link` 需文件编辑权限，
  且只有链接 `owner-id` 或文件 admin/owner 可删，否则回 403
  `not-share-link-owner`；未知 id 回 `object-not-found`。rpc 路由 7 条 +
  pg live 1 条（`#[ignore]`）。fmt/clippy 全绿。已知偏差：`share_link`
  的废弃 `flags` 列与审计/webhook 未接。
- M43 完成：页面读取与分享链接读路径。`get-page` 取 `:pages` 首项或
  指定页，分享链接只能读授权页；页值若是 pointer 走 fragment 解码；
  回包去掉 shape 的 `thumbnail`，给 `object-id` 时按 `:shapes` 保留
  自身与后代。`get-file-fragment` 的 `share-id` 现在校验 fragment 是
  否被授权页引用。rpc 5 条 + `shares_live` 扩 3 条断言（`#[ignore]`）。
  fmt/clippy 全绿。已知偏差：不跑 migration，分享链接不读组织级成员。
- M44 完成：文件库引用只读命令。`get-file-libraries` 回递归库整行，
  `get-library-file-references` 回 `{id,name}` 向量，
  `get-library-usage` 回 `{:used-in n}`，`has-file-libraries` 回裸
  布尔；四条都要 live 文件与读权限。rpc 5 条 + `libraries_live` 1 条
  （`#[ignore]`）。fmt/clippy 全绿。已知偏差：usage 保留 map 形态，
  库摘要与同步写入未接。
- M45 完成：文件库关联写操作。`link-file-to-library` 校验双方编辑权限与
  同团队、拒自链与环依赖，插入关系并 upsert 同步行后回递归依赖集合；
  `unlink-file-from-library` 与 `update-file-library-sync-status` 各自回
  204。rpc 5 条 + `libraries_live` 扩展（`#[ignore]`）。fmt/clippy 全绿。
  已知偏差：审计/webhook、`set-file-shared` 与 ignore-sync 未接。
- M46 完成：文件统计。`get-file-stats` 需登录与文件读关系，读取
  `file_bundle` 后支持三种数据后端，先还原指针页面再统计页面、图形
  （跳过根对象）、组件、颜色、字体与双向库引用计数；纯函数在
  `commands/stats.rs`，库计数接真实 PG。stats 2 条 + rpc 2 条 +
  `files_live` 扩展（`#[ignore]`）。fmt/clippy 全绿。已知偏差：
  bundle 与库计数分两次读，文件迁移与审计/webhook 未接。
- M47 完成：文件摘要。`get-file-summary` 需登录与文件读关系，复用
  `get-file-stats` 的指针还原路径，回未删组件的计数与前 4 个样本
  （含从主实例页递归取出的对象树）、变体数、颜色与字体前 3 样本，
  以及 token/set/theme 计数；纯函数在 `commands/summary.rs`。summary
  2 条 + rpc 2 条。fmt/clippy 全绿。已知偏差：Redis 摘要缓存未接，
  每次现算；文件迁移与审计/webhook 未接。
- M48 完成：文件共享开关。`set-file-shared` 需登录与文件编辑权限，
  单事务锁行后幂等回行、false→true 改 `is_shared`、true→false 清
  `file_library_rel` 入边；有消费方时回
  `restriction/library-absorb-unsupported`，因为 `absorb-library` 的
  blob 重写未移植。rpc 5 条 + `libraries_live` 1 条（`#[ignore]`）。
  fmt/clippy 全绿。已知偏差：`absorb-library`、版本与 feature 检查、
  审计/webhook 未接。
- M49 完成：团队共享文件。`get-team-shared-files` 需登录与团队读关系，
  按 `sql:team-shared-files` 倒序回 `is_shared` 文件，每行带
  文件字段、`library-summary`（复用 M47）与 `library-file-ids`；
  `features` 去掉前后端独占项。rpc 2 条 + `libraries_live` 扩展
  （`#[ignore]`）。fmt/clippy 全绿。已知偏差：Redis 摘要缓存、缩略图
  id、逐文件 N+1 读取与审计/webhook 未接。
- M50 完成：库同步静默期。`ignore-file-library-sync-status` 需登录与
  文件编辑权限，`date` 走新增的 `ParamKind::Instant`；一条 UPDATE 写
  `ignore_sync_until` 与 `modified_at` 后回元数据行，去掉 legacy `data`。
  rpc 2 条 + `libraries_live` 扩展（`#[ignore]`）。fmt/clippy 全绿。
  已知偏差：`data` 列不回、审计/webhook 未接。
- M51 完成：文件快照列表。`get-file-snapshots` 需登录与文件读关系，
  复述 `sql:get-visible-snapshots`：系统快照按过期时间过滤、用户快照
  只要未删，两侧各 500 条，外层按 `created_at` 倒序。新增
  `commands/snapshots.rs` 与 `SnapshotStore`。rpc 2 条 + 新增
  `snapshots_live` 1 条（`#[ignore]`）。fmt/clippy 全绿。已知偏差：
  快照创建/预览/恢复（blob 写）、配额与 climit 未接。
- M52 完成：快照元数据写。`update-file-snapshot` 改标签并清
  `file_data` 删除标记；`delete-file-snapshot` 拒绝系统行与他人锁，
  软删 `file_change`/`file_data` 并入队 `delete-object`；
  `lock-file-snapshot`/`unlock-file-snapshot` 复用创建者与锁定检查。
  四条都查行内文件的编辑权限并回裸布尔。rpc 10 条 +
  `snapshots_live` 扩展（`#[ignore]`）。fmt/clippy 全绿。已知偏差：
  删除期限用配置值、`:snapshot` worker 处理器、配额/climit/审计未接。
- M53 完成：快照预览。`get-file-snapshot` 需登录与文件读关系，按创建者
  规则取可见快照，缺失回 `snapshot-not-found`；`file_data` 左连接三种
  后端，`storage` 走对象存储，解码后覆盖当前文件的
  `data`/`revn`/`version`/`features` 并回同形文件包。rpc 4 条 +
  `snapshots_live` 扩展（`#[ignore]`）。fmt/clippy 全绿。已知偏差：
  `vern` 用时钟值、预览无 ETag、`features` 参数未参与计算、创建/恢复未接。
- M54 完成：团队列表。`get-teams` 需登录，按成员关系时间升序取未删
  团队，回 `get-team` 同形行与折叠权限。rpc 2 条 + 新增
  `teams_live` 1 条（`#[ignore]`）。fmt/clippy 全绿。已知偏差：
  订阅摘要、`admin-console` 组织信息与过期许可过滤未接。
- M55 完成：团队统计与 SSO 探针。`get-team-stats` 需登录与团队读
  关系，复述 `sql:team-stats` 的项目/文件计数；公开
  `get-sso-provider` 取邮箱最后一段域名、trim 后转小写，只回
  `{id}`，未命中 204 且不检查 `is_enabled`。团队统计 rpc 2 条、
  SSO 路由 3 条、域名单测 2 条 + `sso_live` 1 条（`#[ignore]`）。
  fmt/clippy 全绿。已知偏差：团队统计沿用参考实现的软删计数口径。
- M56 完成：仪表盘缩略图数据。`get-file-data-for-thumbnail` 需登录与
  文件读关系，接受可选 `revn` 与 `strip-frames-with-thumbnails`；按
  `pages-index` 顺序找标记帧（`use-for-thumbnail`/旧字段），命中时写
  `thumbnail-frame-id` 并只留该帧子树，未命中时取 `pages` 首页；默认
  `true` 用 `file_tagged_object_thumbnail` 的存量缩略图替换 frame
  （写 `thumbnail-id`、清空 `shapes`、无命中删旧 `thumbnail`，按
  `show-content` 算 `children-bounds`），`false` 时原样保留帧内容。
  rpc 6 条 + `live` 1 条（`#[ignore]`）。fmt/clippy 全绿。已知偏差：
  只读未软删文件（参考实现 `include-deleted? true`），`revn` 只做参数
  兼容不参与计算。
- M57 完成：对象缩略图列表。`get-file-object-thumbnails` 需登录与文件
  读关系，参数 `file-id` 必填、`tag` 可选（≤50 字符，超长回
  `params-validation`）；把 `file_tagged_object_thumbnail` 读成
  object-id → media-id 映射并丢弃空 `media_id`。rpc 2 条 + `live` 扩展
  断言。fmt/clippy 全绿。已知偏差：`media-id` 按 UUID 值返回。
- M58 完成：对象缩略图删除。`delete-file-object-thumbnail` 需文件编辑
  关系，事务内 `FOR UPDATE` 取一行，先 touch 旧媒体对象再软删；
  `delete-file-object-thumbnails` 校验 ≤200 条、每条 ≤250 字符，按
  object-id 前段的文件 id 逐个查编辑权限，一条 `UPDATE ... RETURNING`
  软删并 touch，空列表直接回 nil。rpc 2 条 + `live` 断言扩展。
  fmt/clippy 全绿。已知偏差：无法解析的 object-id 跳过权限集合，单删取
  第一条 tag 行，climit/重试/审计未接。
- M59 完成：multipart 上传解析。RPC 路由接受 `multipart/form-data`，
  解析 boundary 与段头；文本字段沿用 schema 强转，文件字段转
  `{filename,size,mtype,path}`（`path` 为原始字节）；缺 boundary、段未
  闭合、段头缺冒号、文本非 UTF-8 回 `params-validation`。router 2 条。
  fmt/clippy 全绿。已知偏差：一次性解析、16 MiB 上限、无分块上传。
- M60–M68 完成：文件网格缩略图写入、对象缩略图写入、媒体行克隆、
  团队概览查询、媒体上传、URL 导入与分块上传前半段。
  `upload-file-media-object` 用
  `image` 解码取宽高并生成 100×100 JPEG 缩略图，用 `quick-xml` 净化
  SVG；主图与缩略图写入 `file-media-object` 桶，媒体行与文件
  `modified_at`/`has_media_trimmed` 同事务。
  `create-file-media-object-from-url` 用 SSRF 校验的二进制 GET 下载
  （最多 3 跳重定向逐跳复检），校验状态、大小与类型，按图片 EOF 标记
  截掉尾随字节，再走同一条落库路径。`create-upload-session` 与
  `upload-chunk` 建会话、按 `FOR UPDATE` 预留槽位、把分片写进
  `upload-session` 桶并绑定，写入失败会删掉占位。实现细节与已知偏差见
  `rewrite.md` §7.158–§7.165。M68 补了 `delete-object` 任务：
  profile/team/project/file/snapshot 五类软删级联与
  `objects-gc` 的衔接，记录见 §7.166。
- 执行计划：`PLAN.md`（里程碑 M0–M68、已核对的契约事实、风险、红线）
- 上下文快照（换机器续接）：`HANDOFF.md`

## 门禁口径（2026-10-16 起）

> **实现但不接入部署。**

可以做：写实现、写单测/属性测试、本地 `cargo run` 起来自测。

不做：接 nginx/反代、加命令级灰度开关、改 `docker/`、改根 `package.json` / `pnpm-workspace.yaml`、
改 `scripts/ci` 现有 target、承接任何线上流量。任何切换都另立决策。

`backend/`（Clojure）在本阶段仍是**只读参照**，不改一行；需要后端配合（例如给命令补
`::sm/result`）时先登记、单独批准。

## crate 划分（无 `pp-` 前缀）

一个 Cargo 工作区，`crates/<短名>`；`render-wasm` 保持独立、不并入：

```
backend-rust/
├── Cargo.toml            [workspace] + [workspace.dependencies] 锁版本
├── Makefile              本地 build/test/fmt/lint/check-offline/capture（不接 CI）
├── fixtures/             transit 金样本（transit-js 预言机生成）；online/ 不入库
└── crates/
    ├── transit/          ✅ Transit+JSON reader/writer + Penpot 标签 + 缓存语义（含 verbose）
    ├── errors/           ✅ ex-data(:type/:code/:hint) → HTTP status/body（axum IntoResponse）
    ├── config/           ✅ PENPOT_* env + flags（enable-/disable-）
    ├── session/          ✅ JWE a256kw+a256gcm + HKDF-BLAKE2b-512 + claims/verify + cookie
    ├── db/               ✅ sqlx 池、kebab→snake 命名、错误映射、事务助手（运行时查询）
    ├── storage/          ✅ metadata、bucket、去重、fs/s3、GC 决策与三阶段执行器（S3 真实桶待验）
    ├── worker/           ✅ Quartz cron、task 状态机、dispatcher、runner、Redis 队列
    ├── ws/               ✅ msgbus、消息多态、axum WebSocket、Redis 适配器
    ├── rpc/              ✅ axum 服务：路由 + 中间件管道 + Registry；鉴权接 session（存储走 trait）
    ├── password/         ✅ buddy argon2id 六段编码校验与派生（测试/夹具用）
    ├── server/           ✅ 可运行服务：registry + PG + TokenResolver；M69 起带 worker 运行时，M71 起挂 /ws/notifications
    ├── httpclient/       ✅ SSRF 校验（地址固定）与 4s POST 传输，可替换 Transport
    ├── mailer/           ✅ SMTP/MIME、TLS/STARTTLS、AUTH PLAIN/LOGIN，可替换 Transport
    ├── fdata/            ✅ 只读 blob 解码：v1/v3/v4/v5 + Fressian 子集 + pointer/objects map
    └── pg/               ✅ PostgreSQL 适配器：鉴权、task、storage_object、GC、objects-gc、任务服务与 audit_log
```

依赖方向：`rpc → {transit, errors, config, session, storage, worker, ws, fdata}`；
`pg → {db, errors, httpclient, rpc, storage, worker}`；
`mailer → {config, transit, worker}`；
`server → {config, db, httpclient, mailer, pg, rpc, session, storage, worker}`；
`rpc` 不依赖 sqlx。

顺序（`PLAN.md` §5）：`M0 workspace → M1 transit（关键路径）→ M2 errors+config ∥ M3 rpc(axum) → M4 session
→ M5 storage → M6 worker → M7 ws`。M0–M7 已落地；M10–M17 的 live 用例仍需
devenv；M18 的登录纵切已在本机 PostgreSQL 上验过。
`transit` 先做，因为 RPC 请求体、应答体、
`task.props`、session payload 全是 transit。

## 本地验证（不接 CI）

```bash
cd backend-rust
make build          # cargo build --workspace
make test           # cargo test --workspace
make lint           # cargo clippy --workspace --all-targets -- -D warnings
make check-offline  # cargo build/test --workspace --offline
```

Windows 没有 `make` 时直接跑括号里的 cargo 命令。M0 验收等价于
`cargo fmt --all --check`、上面的 `clippy`、`cargo test --workspace` 与
`cargo build --workspace --offline` 全部退出 0。

M5 起依赖 `aws-sdk-s3 1.123` / `aws-config 1.8`，二者声明 Rust 1.91，因此 workspace
`rust-version` 同步为 1.91。当前本机 rustc 1.98 已验证。

## worker 运行时

`backend-worker` 是默认 flag。开着它时 `server` 启动会连 `PENPOT_REDIS_URI`
（缺省 `redis://redis/0`），注册 `sendmail`、`delete-object`、`objects-gc`、
`tasks-gc`、`session-gc`、`run-webhook`、`storage-gc-deleted`、
`storage-gc-touched`、`storage-pending-gc` 九条处理器，并起 1 个 dispatcher、
`default`/`webhooks` 两条 runner 与 cron 排期。Redis 不可达时打印错误但保留 HTTP 服务；
`disable-backend-worker` 可显式关掉运行时。六条日任务写进 `scheduled_task`
后按 Quartz 触发，`storage-gc-*` 三类维护任务已有处理器；
`file-gc-scheduler`、`telemetry` 与 audit-log 任务仍缺处理器。

`/ws/notifications` 由 `ws` crate 的协议与传输加 `server` 的两处边界组成：
升级用与 RPC 相同的 `auth-token` cookie 鉴权，`subscribe-team` /
`subscribe-file` 分别查 `team_permissions` 与 `file_permissions`。Redis
可达时用 `RedisBusClient` 做跨节点广播，不可达时退回 `InMemoryBus`
（单机可连，但没有跨进程广播）。

## 不在范围内

- `render-native`（原规划 B1）：`render-wasm` 目前没有 headless-native API（`cfg(target_arch="wasm32")` +
  GL `gpu_state`），要先抽平台无关 core，且需要 file-data 解码 → 暂缓。
- **file data blob**：`file.data` / `file_data.data` 是 **Fressian v4/v5**
  （`app.common.fressian`，JVM 专有）。M35 起 `crates/fdata` 只读，
  M88 起可写 v4（zstd）；`update-file` 的写路径不再被这一项阻塞。
  `add-file-transient-changes` 与缩略图渲染生成仍未移植。binfile 导出
  已由 M148–M151 接上，导入仍在进行中。nitrate 的只读命令与激活码流程
  从 M109 起单独移植，缩略图的读取、上传存储、元数据写入与原始图片上传
  （M56–M64）不在排除范围内。

## 认证说明

Penpot **不用 JWT 明文令牌**：会话令牌是 JWE（`A256KW` + `A256GCM`），payload 为 transit 编码，密钥由
HKDF(HMAC-BLAKE2b-512, salt="tokens", 32B) 从 `PENPOT_SECRET_KEY` 派生；且「密码学有效」不等于「已认证」
——登出/吊销/`is_blocked` 都在 **`http_session_v2`** 表里（旧 `http_session` 已由迁移 `0155` 删除）。
任何 Rust 服务要么查同一张表，要么由统一网关代查一次并转发身份头。

## 契约事实与出处

线格式、端点、错误映射、中间件顺序、worker/storage 语义等**已核对事实**集中在
`PLAN.md` §2，每条都标了来源文件；换机器后的自检与采集清单在 `HANDOFF.md` §4。
