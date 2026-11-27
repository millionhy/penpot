# backend-rust（Rust + axum）

Penpot 的 Rust 后端，用绞杀者模式逐步承接 `backend/`（Clojure/JVM）的职责。

## 当前状态

**M0 工作区基线、M1 `transit`（离线部分）、M2 `errors` + `config`、M3 `rpc` 骨架、
M4 `session`、M5 `storage`（离线部分）、M6 `worker`（Redis 队列已验、PG 待验）、
M7 `ws`、M9 `rpc` 鉴权接线、M10 `db`/`pg` 基础、M11 worker PG 仓储、
M12 storage PG 仓储、M13 storage GC 执行器、M14 worker 的 `tasks-gc`/`session-gc`
PG 服务、M15 worker 的 `run-webhook` 与 `httpclient`、M16 worker 的 `objects-gc`、
M17 `mailer`、M18 登录纵切、M19 仪表盘只读命令、M20 内置模板、M21
项目写操作、M22 文件元数据写操作、M23 团队回收站、M24 文件搜索与 M25
设置页资料写操作完成（2026-11-27）。**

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
  live SMTP 与模板工厂仍待 devenv。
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
  `restriction/cross-team-move-unsupported`。rpc 14 条测试 + pg 1 条
  live；workspace 515 passed + 31 ignored；浏览器已验重命名、移动与删除。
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
  改密 204 且旧密码错回 400）。已知偏差：改密邮件未发（模板工厂未移植）、命令未接
  `:auth/global` 限流、`update-profile-photo`（multipart）未承接。
- 执行计划：`PLAN.md`（里程碑 M0–M8、已核对的契约事实、风险、红线）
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
    ├── server/           ✅ M18 可运行服务：registry + PG + TokenResolver，登录纵切
    ├── httpclient/       ✅ SSRF 校验（地址固定）与 4s POST 传输，可替换 Transport
    ├── mailer/           ✅ SMTP/MIME、TLS/STARTTLS、AUTH PLAIN/LOGIN，可替换 Transport
    └── pg/               ✅ PostgreSQL 适配器：鉴权、task、storage_object、GC、objects-gc 与任务服务
```

依赖方向：`rpc → {transit, errors, config, session, storage, worker, ws}`；
`pg → {db, errors, httpclient, rpc, storage, worker}`；
`mailer → {config, transit, worker}`；`server → {config, db, pg, rpc, session}`；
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

## 不在范围内

- `render-native`（原规划 B1）：`render-wasm` 目前没有 headless-native API（`cfg(target_arch="wasm32")` +
  GL `gpu_state`），要先抽平台无关 core，且需要 file-data 解码 → 暂缓。
- **file data blob**：`file.data` / `file_data.data` 是 **Fressian v4/v5**（`app.common.fressian`，JVM 专有，
  Rust 无实现）。本阶段不读不写，也不引入 `fressian`/`lz4`/`zstd` 依赖。
  因此 `add-file-transient-changes`、binfile 导入导出、files 写路径、thumbnails 生成、nitrate
  一律列为永久排除。

## 认证说明

Penpot **不用 JWT 明文令牌**：会话令牌是 JWE（`A256KW` + `A256GCM`），payload 为 transit 编码，密钥由
HKDF(HMAC-BLAKE2b-512, salt="tokens", 32B) 从 `PENPOT_SECRET_KEY` 派生；且「密码学有效」不等于「已认证」
——登出/吊销/`is_blocked` 都在 **`http_session_v2`** 表里（旧 `http_session` 已由迁移 `0155` 删除）。
任何 Rust 服务要么查同一张表，要么由统一网关代查一次并转发身份头。

## 契约事实与出处

线格式、端点、错误映射、中间件顺序、worker/storage 语义等**已核对事实**集中在
`PLAN.md` §2，每条都标了来源文件；换机器后的自检与采集清单在 `HANDOFF.md` §4。
