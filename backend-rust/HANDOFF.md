# backend-rust 上下文快照（换机器续接用）

> 目的：在另一台机器开 devenv 后，新会话**只读这一份 + `PLAN.md`** 就能接着干，不依赖上一个会话的记忆。

## 0. 一句话任务

用 **Rust + axum** 在 `backend-rust/` 里逐步承接 `backend/`（Clojure/JVM）的能力，**实现但不接入部署**：
可以写实现和测试，但不接 nginx、不加灰度开关、不改 `backend/` 一行、不改 `docker/` 与 `scripts/ci` 现有 target。

## 1. 仓库状态快照

| 项 | 值 |
| --- | --- |
| 最新记录 | §7.468 为 M373（注册重试审计）；§7.467 为 M372（import-binfile 审计属性）；§7.466 为 M371（verify-token 审计元数据） |
| HEAD（快照时） | 以 `git log -1` 为准；M0–M373 已提交 |
| 工作区 | 仅保留用户已有改动；`.g2-tmp/`、`common/target/classes` 的既有删除项与 `backend-rust/.ci-*` 临时日志不要入提交 |
| 阶段 F/G | F 已收口；G0–G5 已完成，见 `rewrite.md` §7.92–§7.96 |
| 阶段 B（M0–M7） | **M0 ✅**；**M1 `transit` 离线部分 ✅**：103 条金样本、round-trip 1000 例、畸形输入、`TODO-ONLINE.md`；**M2 ✅（2026-11-24）**：`errors` 全分支 + verbose 应答 + `config` 18 键与源码表对齐；**M3 ✅（2026-11-24）**：`rpc` 三组路由、默认鉴权、参数/应答管线，29 条 oneshot + 3 条 `rpc.clj` 契约测试；**M4 ✅（2026-11-24）**：`session` 的 HKDF、RFC 3394 AES-KW、A256KW/A256GCM JWE、claims/verify、cookie，50 条 crate 测试 + OpenSSL 交叉向量；**M5 ✅（2026-11-24）**：`storage` 的 metadata、去重状态机、FS/S3、GC 纯逻辑与执行器，45 条 + 1 ignored，PG 仓储与 GC 见 M12/M13；**M6 🔧（2026-11-25）**：`worker` 的 cron、状态机、dispatcher、runner、五个 handler 与 Redis 队列，68 条默认测试 + 5 条 Redis live；PG 仓储已落地、混合集群待 devenv；**M7 ✅（2026-11-24）**：`ws` 的 msgbus、协议多态、心跳、axum 路由与 Redis 适配器，33 条默认测试 + 7 条 Redis live |
| 阶段 B（M9–M24） | **M9 ✅（2026-11-25）**：`rpc` 的 `TokenResolver` 接 cookie/Bearer 会话令牌与 `Token` 访问令牌，16 条 auth 单测 + 10 条 oneshot，存储走 trait；**M10 ✅（2026-11-25）**：`db` 的池/命名/错误/事务助手与 `pg` 的会话、访问令牌存储，鉴权 trait 改 async；**M11 ✅（2026-11-25）**：worker 的 `PgTaskRepository` 与 `DispatchBatch` 事务边界，pg 4 条单测 + 1 条 live `#[ignore]`；**M12 ✅（2026-11-25）**：storage 的 `PgStorageRepository`，pg 4 条 storage 单测 + 1 条 live `#[ignore]`；**M13 ✅（2026-11-25）**：storage 的 `StorageGc` 三阶段执行器与 `PgStorageGcRepository`，storage 7 条单测 + 1 条 live `#[ignore]`；**M14 ✅（2026-11-25）**：`PgTasksGc` 与 `PgSessionGc`，pg 2 条单测 + 2 条 live `#[ignore]`；**M15 ✅（2026-11-26）**：`crates/httpclient` 的 SSRF 校验与 `ReqwestTransport`，`PgWebhookRunner` 写 `webhook_delivery` 并在三次失败后停用，httpclient 12 条 + pg 7 条单测 + 2 条 live `#[ignore]`；**M16 ✅（2026-11-26）**：`PgObjectsGc` 按 11 个 procedure 清理软删域对象并做 profile/team/project/file 级联与存储对象 touch，pg 6 条单测 + 1 条 live `#[ignore]`；**M17 ✅（2026-11-26）**：`crates/mailer` 的 SMTP/MIME 投递、8 个 SMTP 配置键、TLS/STARTTLS 与 AUTH，37 条测试 + 1 条 live `#[ignore]`；**M18 ✅（2026-11-26）**：`password` 的 buddy `argon2id` 校验、`login-with-password`/`get-profile`、`http_session_v2` 写入与 JWE cookie、`server` 可运行二进制，rpc 4 条 + password 6 条 + pg 1 条 live；**M19 ✅（2026-11-26）**：仪表盘最近文件/字体变体/团队成员/未读评论线程四条只读命令接真实 PG，rpc 6 条 + pg 5 条单测 + 1 条 live；**M20 ✅（2026-11-26）**：`get-builtin-templates` 编译期读 `backend/resources/app/onboarding.edn`，严格 EDN 子集解析，解析 4 条单测 + 路由 1 条；**M21 ✅（2026-11-26）**：`create-project`/`update-project-pin`/`rename-project`/`delete-project`/`get-project-files` 接真实 PG，rpc 12 条 + pg 1 条 live，删除与 `delete-object` 任务同事务，`deletion-delay` 默认 7 天；**M22 ✅（2026-11-26）**：`rename-file`/`delete-file`/`move-files`/`get-file-info`/`get-all-projects` 接真实 PG，rpc 14 条 + pg 1 条 live，文件权限三表并集，删除同事务清库关系并入队，跨团队移动暂拒；**M23 ✅（2026-11-27）**：`get-team-deleted-files`/`permanently-delete-team-files`/`restore-deleted-team-files` 接真实 PG，rpc 5 条新测 + pg 1 条 live，列表读权限、写命令编辑权限，删除同事务入队，恢复清 file/五张子表/项目，两条写命令回 SSE progress/end；**M24 ✅（2026-11-27）**：`search-files` 接真实 PG，团队读权限，可编辑项目过滤，`ILIKE` 名称搜索，返回缩略图与时间，缺词先验权限再 204，rpc 4 条新测 + pg dashboard live 扩展；M8 不交付；C1/C2 真实向量与应答语料待 devenv |
| `rewrite.md` | §7.96 为 G5 收口记录，§7.100 为 backend-rust M3，§7.101 为 M4，§7.102 为 M5，§7.103 为 M6，§7.104 为 M7，§7.105 为 M7 Redis 适配器，§7.106 为 M6 Redis 队列，§7.107 为 M9 鉴权接线，§7.108 为 M10 `db`/`pg`，§7.109 为 M11 worker PG 仓储，§7.110 为 M12 storage PG 仓储，§7.111 为 M13 storage GC 执行器，§7.112 为 M14 `tasks-gc`/`session-gc` 服务，§7.113 为 M15 `run-webhook`，§7.114 为 M16 `objects-gc` 服务，§7.115 为 M17 `sendmail`，§7.116 为 M18 登录纵切，§7.117 为 M19 仪表盘只读命令，§7.118 为 M20 内置模板，§7.119 为 M21 项目写操作，§7.120 为 M22 文件元数据写操作，§7.121 为 M23 团队回收站，§7.122 为 M24 文件搜索，§7.123 为 M25 设置页资料写操作，§7.124 为 M26 访问令牌与 MCP key，§7.125 为 M27 团队 webhook 设置，§7.126 为 M28 团队、成员与邀请管理，§7.127 为 M29 团队邀请创建与邀请邮件，§7.128 为 M30 团队邀请接受，§7.129 为 M31 注册与邮箱验证闭环，§7.130 为 M32 密码恢复闭环，§7.131 为 M33 资料邮箱变更闭环，§7.132 为 M34 文件评论纵切，§7.133 为 M35 文件打开只读纵切，§7.134 为 M36 storage 文件数据读取，§7.135 为 M37 文件 ETag 与 304，§7.136 为 M38 文件 feature 兼容检查，§7.137 为 M39 只读查看器纵切，§7.138 为 M40 老客户端 fdata realize，§7.139 为 M41 主模块环境与会话探针，§7.140 为 M42 分享链接写操作，§7.141 为 M43 页面读取与分享链接读路径，§7.142 为 M44 文件库引用只读命令，§7.143 为 M45 文件库关联写操作，§7.144 为 M46 文件统计，§7.145 为 M47 文件摘要，§7.146 为 M48 文件共享开关，§7.147 为 M49 团队共享文件，§7.148 为 M50 库同步静默期，§7.149 为 M51 文件快照列表，§7.150 为 M52 快照元数据写，§7.151 为 M53 快照预览，§7.152 为 M54 团队列表，§7.153 为 M55 团队统计与 SSO 探针，§7.154 为 M56 仪表盘缩略图数据，§7.155 为 M57 对象缩略图列表，§7.156 为 M58 对象缩略图删除，§7.157 为 M59 multipart 上传解析，§7.158 为 M60 文件缩略图写入，§7.159 为 M61 对象缩略图写入，§7.160 为 M62 媒体对象克隆，§7.161 为 M63 团队概览查询，§7.162 为 M64 媒体上传纵切；里程碑状态见本文与 `PLAN.md` |

| 阶段 B（M25） | **M25 ✅（2026-11-27）**：`update-profile`/`update-profile-password`/`update-profile-notifications`/`update-profile-props` 接真实 PG，锁行后改资料、验旧密码与 Passay 强度、整体替换通知、闭集 props 合并（默认 2 MiB，`PENPOT_PROFILE_PROPS_MAX_SIZE` 可覆盖）；改密只保留当前 `http_session_v2` 会话。rpc profile 9 条 + pg profile live 1 条；workspace 537 passed + 33 ignored；记录见 `rewrite.md` §7.123。已知偏差：无限流、photo 未接；改密邮件已在 M32 补上 |

| 阶段 B（M26） | **M26 ✅（2026-11-27）**：`get-access-tokens`/`create-access-token`/`delete-access-token` 接真实 PG；列表去掉 `perms` 且普通令牌隐藏 `token`，MCP 保留明文；创建签无头 JWE（claims `iss`/`uid`/`iat`/`tid`），MCP 同事务替换旧 key；删除按 `(id, profile_id)`。`SessionClaims` 增 `tid`，`TokenResolver` 的 `Token` 分支改用无 `kid`/`ver` 编解码；`access-tokens` flag 打开时接 `PgAccessTokenStore`。rpc 7 条 + session 1 条 + rpc auth 1 条 + pg live 1 条；workspace 546 passed + 34 ignored；记录见 `rewrite.md` §7.124。已知偏差：配额、弃用的 `get-current-mcp-token`、MCP issuer 的正常 resolver 接受未接 |

| 阶段 B（M27） | **M27 ✅（2026-11-27）**：`get-webhooks`/`create-webhook`/`update-webhook`/`delete-webhook` 接真实 PG。成员可读；写命令要求 owner/admin/editor/`can-edit`；创建先查每队 8 条配额再发 HEAD；更新仅在 URI 变化时探测并清空错误计数；删除按 hook 所属队伍校验权限。HEAD 的 200/204 通过，其它状态与传输失败按 Clojure 的 hint 映射。rpc 路由 16 条 + 命令内 3 条 + pg live 1 条；workspace 565 passed + 35 ignored；记录见 `rewrite.md` §7.125。已知偏差：读取未接组织 owner 回退、变更不发 broadcast |

| 阶段 B（M28） | **M28 ✅（2026-11-27）**：`get-team-info`/`get-team-users`/`get-team-invitations`/`create-team`/`update-team`/`delete-team`/`update-team-member-role`/`delete-team-member`/`leave-team`/`update-team-invitation-role`/`delete-team-invitation` 接真实 PG。`create-team` 同事务写团队、owner 关系、`Drafts` 项目与项目 owner 关系；`delete-team` 只允许 owner、默认团队不可删，软删与 `delete-object` 同事务；角色、移出、唯一 owner 转移和邀请写都按 Clojure 错误码。rpc 18 条 + pg live 1 条；workspace 583 passed + 36 ignored；记录见 `rewrite.md` §7.126。已知偏差：邀请创建/token/邮件、团队照片、组织/Nitrate 分支、配额与 broadcast 未接 |

| 阶段 B（M29） | **M29 ✅（2026-11-27）**：`create-team-invitations`/`get-team-invitation-token` 接真实 PG。`create-team-invitations` 兼容 `emails + role` 与 `invitations: [{email, role}]`（互斥），仅 owner/admin 可写，admin 不能邀请 owner，单请求上限 25（邮件格式先去重），跳过既有成员与重复地址，邀请者与被邀请者 `is_muted` 都拒；邀请行与 `sendmail` 任务同事务，5 分钟内重复请求只刷新不重发。邀请令牌 `iss=team-invitation`、7 天，`profile-id` 取行内创建者；邮件附 30 天 `profile-identity` 令牌，二者无 `kid`/`ver` 头。`invite-to-team` 模板编译期内嵌，最小 Selmer 子集渲染；`email-invites = :none` 时只建行不发信。rpc 18 条 + 命令内 2 条 + mailer 5 条 + session 2 条 + pg 单测 3 条 + pg live 1 条；workspace 613 passed + 37 ignored；记录见 `rewrite.md` §7.127。已知偏差：组织/Nitrate、访问请求自动入队、配额、审计/broadcast、`create-team-with-invitations`、邮箱域黑名单、按 profile 统计的静音阈值与邮箱验证关闭时的直入队捷径未接 |

| 阶段 B（M30） | **M30 ✅（2026-11-27）**：公开 `verify-token` 接团队邀请。`Token::decode_claims` 解任意 Transit claims，最大 token 5000；过期、错误 issuer、组织 token 各有 400；匿名回 `pending` 与 login/register 重定向；登录 profile 按 `member-id` 或清洗邮箱匹配，失败不消费，被封锁回 `profile-blocked`。PG 接受事务锁邀请行、按行内角色写 `team_profile_rel`（冲突不改角色）、激活 profile、删邀请与访问请求。rpc 13 条 + session 新增 3 条 + pg live 2 条；workspace 629 passed + 39 ignored；记录见 `rewrite.md` §7.128。已知偏差：`verify-email`/`change-email`/`auth` issuer、组织/Nitrate、配额、审计/broadcast 与 admin-console 成员探针未接 |

| 阶段 B（M31） | **M31 ✅（2026-11-27）**：注册与邮箱验证闭环。`prepare-register-profile` 校验 flag、邀请、域黑白名单、bounce/complaint 与密码强度，签 7 天 `prepared-register` 无头 JWE（不写已有 profile 的 `profile-id`）；`register-profile` 同事务锁邀请、插 profile、建 `Default` 团队与 `Drafts` 项目、回填默认引用并入队 `sendmail`。验证开启时新 profile 保持 inactive 并发 72 小时验证邮件（邀请 token 嵌在 claims），关闭时直接激活开 session；已有 profile 不可匿名接管，inactive 重发按 15 分钟阈值。`verify-token` 新增 `verify-email`，激活、写 session、回 claims+profile；登录匹配邀请时回 `{invitation-token}`。默认团队 features 从 flags 派生，域列表支持环境集合与文件。rpc 注册 16 条 + verify-email 6 条 + config 表对齐 + mailer 2 条 + pg live 1 条；workspace 658 passed + 40 ignored；记录见 `rewrite.md` §7.129。已知偏差：`change-email`/`auth` issuer、`climit`、profile 级静音阈值、审计与 broadcast 未接 |

| 阶段 B（M32） | **M32 ✅（2026-11-27）**：密码恢复闭环。`request-profile-recovery` 对未注册、muted、全局 bounce/complaint、profile 级 bounce/complaint 超阈值或重发窗口内的地址静默回 204；命中时同事务刷新 `modified_at` 并排队 15 分钟 `password-recovery` 邮件，`extra-data` 带 30 天 `profile-identity`。`recover-profile` 先校验强度，再解 `password-recovery` 令牌；同一事务写新哈希、置 active、排队 `password-changed` 邮件；未知 profile 静默 204。`password-recovery` 与 `password-changed` 模板编译期内嵌，设置页 `update-profile-password` 也补上同事务改密邮件；`profile-complaint-*`/`profile-bounce-*` 四个配置键已接。rpc recovery 13 条 + mailer 2 条 + profile 测试补邮件断言 + pg live 1 条 + profile live 1 条；记录见 `rewrite.md` §7.130。已知偏差：登录锁定与审计未接；重置不删其它会话，与 Clojure 一致 |
| 阶段 B（M33） | **M33 ✅（2026-11-30）**：资料邮箱变更闭环。`request-email-change` 无 SMTP 时查占用后行锁直改并回 `{changed true}`；有 SMTP 时按 Clojure 顺序查地址冲突、`is_muted`、profile 级 bounce/complaint 阈值、新地址与当前地址的全局报告，通过后排队 15 分钟 `change-email` 无头 JWE 到当前地址，`extra-data` 带 30 天 `profile-identity`。`verify-token` 匿名接受 `:change-email`，不建 session；PG 锁 profile 并按 `get-profile-by-email` 口径拒绝任何占用（含自己），成功写回后原样回 claims。`change-email` 模板编译期内嵌；`server` 接 `PgEmailChangeStore`。rpc email-change 10 条 + `verify-token` 新增 4 条 + mailer 2 条 + pg live 1 条；workspace 689 passed + 42 ignored；记录见 `rewrite.md` §7.131。已知偏差：未知 profile 的链接回 `invalid-token`（Clojure 是无行更新）、审计未接、请求阶段事务边界更细；pg live 待本机 PG 起后补跑 |
| 阶段 B（M34） | **M34 ✅（2026-11-30）**：文件评论纵切。`get-comment-threads`/`get-comment-thread`/`get-comments`/`get-profiles-for-file-comments` 与 `create-comment-thread`/`create-comment`/`update-comment`/`update-comment-thread`/`update-comment-thread-status`/`update-comment-thread-position`/`update-comment-thread-frame`/`delete-comment`/`delete-comment-thread`/`mark-all-threads-as-read` 接真实 PG。权限沿用文件关系三表并集，`share-id` 可传但不授权；线程列表复用 joined 行与未读计数，`participants` 解 Transit JSONB、`mentions` 为 `uuid[]`、position 转 tagged point；创建线程锁 file 取 seqn 并同事务插线程/首条评论/已读状态，创建评论锁线程合并参与者与 mentions，改删只允许作者（非作者回 `validation/not-allowed`）。rpc 路由 11 条 + 单元 3 条 + pg live 1 条；workspace 703 passed + 43 ignored；记录见 `rewrite.md` §7.132。已知偏差：评论邮件、配额、审计/webhook、share-link 与 `team-id` 变体未接；新线程 `page-name` 为 NULL（需 Fressian）；pg live 待本机 PG 起后补跑 |
| 阶段 B（M35） | **M35 ✅（2026-11-30）**：文件打开只读纵切。新增只读 `crates/fdata`：六字节头 + v1 Transit/LZ4 block、v3 Transit/zstd、v4 Fressian/zstd、v5 Fressian/LZ4 frame；自写最小 LZ4 block/frame 读取器，zstd 钉 `0.13.3`；Fressian 子集覆盖 packed 整数、缓存、列表、字符串、bytes、UUID、instant、keyword/symbol、map/linked-map、set/vector/list/seq、`penpot/pointer-map/v1`、`penpot/objects-map/v2`，带 128 层深度与集合上限，只读不写。`get-file` 登录必需，文件关系可读后返回元数据、features、权限与解码后的 `data`；`db`/`legacy-db` 已接。`get-file-fragment` 按 `(file_id, id, type='fragment')` 取行解码，`share-id` 可传不授权。fdata 17 条 + rpc 路由 5 条 + 单元 3 条 + pg live 1 条（`#[ignore]`，待跑）；backend-rust 728 passed + 44 ignored，fmt/clippy 全绿；记录见 `rewrite.md` §7.133。已知偏差：文件迁移、feature 交集、老客户端 realize、ETag/304（由 M37 补齐）与 `get-view-only-bundle` 未接；`storage` 后端由 M36 补齐 |
| 阶段 B（M36） | **M36 ✅（2026-11-30）**：storage 文件数据读取。`get-file` 与 `get-file-fragment` 读 `file_data.metadata.storage-ref-id`，经 `FileBlobStore` 按对象 UUID 从对象存储取 blob，再交给 `crates/fdata` 解码；`server` 用 `Storage<PgStorageRepository>` 默认接 `FsStore`，配置 S3 时加挂 `S3Store`。缺 reader、缺引用/非法引用、读取失败与解码失败分别有独立错误码。rpc 文件路由 26 条 + 单元 4 条 + pg live 1 条（覆盖主文件与 fragment 的 `storage` 引用映射，`#[ignore]`，待跑）；fmt/clippy 全绿；记录见 `rewrite.md` §7.134。已知偏差：对象存储读取没有 ETag/版本条件，写路径、迁移与 share-link 未接 |
| 阶段 B（M37） | **M37 ✅（2026-11-30）**：文件 ETag 与 304。`get-file` 先用轻量 `FileEtagRow`（`modified_at`、`revn`、`vern`）和权限生成弱 `ETag`，源串含 profile、版本、权限、修改时间与迁移标记，BLAKE2b-256 后写成 `W/"<base64url>"`。匹配的 `If-None-Match` 直接回空体 304，不查完整 blob；200 响应同样带 `ETag`。rpc 文件路由 27 条 + 单元 5 条 + pg live 1 条（新增轻量行断言，`#[ignore]`，待跑）；backend-rust 733 passed + 44 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.135。已知偏差：迁移集合使用固定标记，通用 RPC COND 中间件未移植 |
| 阶段 B（M38） | **M38 ✅（2026-11-30）**：文件 feature 兼容检查。`crates/config` 增加 frontend-only、backend-only、no-migration 三张分区表与 `get-team-enabled-features`，并与 `features.cljc` 做源码对齐。文件 bundle SQL 联表 `team` 读取 `t.features`；`get-file` 在解码 blob 前过滤 `ephimeral/`，先检查客户端声明，再检查文件缺迁移、components v1 与文件含未启用 feature，分别回 `feature-not-supported`、`file-feature-mismatch` 与 `file-in-components-v1`。config 单测 22 条 + CLJC 表对齐 8 条；rpc 文件路由 32 条；backend-rust 741 passed + 44 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.136。已知偏差：旧 feature 迁移、pointer/objects-map realize 与 share-link 未接 |

| 阶段 B（M39） | **M39 ✅（2026-11-30）**：只读查看器纵切。公开 `get-view-only-bundle` 支持成员与匿名 share-link 两条读路径：先查文件成员关系，再按 `(share-id, file-id)` 查分享链接，别的文件的 share id 回 `object-not-found`。信封含 `users`/`profiles`/`fonts`/`project`/`share-links`/`libraries`/`file`/`team`/`permissions` 九个键；分享链接路径只回当前链接、主文件页面按 `pages` 过滤、成员邮箱脱敏、`permissions` 与 `team.permissions` 带 `in-team`、链接库清空页面只保留实例引用到的组件。分享链接路径先 realize `pages-index`/`components` 顶层指针，再按 main instance 子树递归收集组件引用后裁剪。`PgFileStore` 同时实现 `ViewerStore`，SQL 覆盖项目、团队、成员、字体、分享链接、递归链接库与 fragment；`server` 复用同一 store 与 blob store。rpc 路由 5 条 + pg live 1 条（`#[ignore]`，本机 5433 未监听只编译）；fmt/clippy 全绿；记录见 `rewrite.md` §7.137。已知偏差：objects-map 老形态、`get-file`/`get-file-fragment` 复用未接 |

| 阶段 B（M40） | **M40 ✅（2026-11-30）**：老客户端 fdata realize。新增 `commands/realize.rs`：`PointerLoader` trait、`client_claims`、`needs_realize`、`realize_pointers`（顶层每个值 + `pages-index` 每页）与 `realize_objects`（每页 `ObjectsMap` 展平成普通 map）。`get-file` 解码 blob 后按 Clojure 条件补两步：文件带 `fdata/pointer-map` 且客户端没声明时解析指针，带 `fdata/objects-map` 且客户端没声明时展平 objects-map；缺 fragment 回 `fragment-not-found`。M39 查看器的 pointer realize 改为共用同一走查。realize 单测 7 条 + rpc 文件路由新增 4 条；fmt/clippy 全绿；记录见 `rewrite.md` §7.138。已知偏差：Fressian legacy `penpot/objects-map/v1` 打包字节不展平，`get-file-fragment` 不做 realize |

| 阶段 B（M41） | **M41 ✅（2026-11-30）**：主模块环境与会话探针。`get-environment-data`/`get-enabled-flags` 只回 `audit-log`、`telemetry` 与当前 flags 的交集；`logout` 在 `profile-id` 匹配时删当前 `http_session_v2` 行并写清空 cookie，不匹配原样回 `{}`；`get-project` 需登录与项目读权限并回完整 project 行；`get-team` 需登录，按 `id`/`file-id` 取团队，回完整 team 行与折叠后的 `permissions`。`PgProjectStore::project_detail`、`PgTeamStore::team_detail`、`PgSessionRevoker::delete_session` 接真实 PG。rpc 环境/登出 6 条 + 项目 2 条 + 团队 2 条；pg live 扩展 2 条（`#[ignore]`）；workspace 772 passed + 45 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.139。已知偏差：SSO logout redirect、`get-penpot-version`、management 的 profile 探针与组织 owner 回退未接 |

| 阶段 B（M42） | **M42 ✅（2026-11-30）**：分享链接写操作。`create-share-link` 要求文件编辑权限，校验 `who-comment`/`who-inspect` 的 250 字符上限，按 `(profile, file, who, pages)` 插 `share_link` 并回完整行；`delete-share-link` 先查链接再查文件编辑权限，只有 `owner-id` 是调用者或文件 admin/owner 才可删，否则 403 `not-share-link-owner`，未知 id 回 `object-not-found`。`PgFileStore` 新增 `ShareStore` 实现复用 `file_permissions`，`server` 注册 `ShareCommands`。rpc 路由 7 条 + pg live 1 条（`#[ignore]`）；workspace 779 passed + 46 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.140。已知偏差：废弃 `flags` 列、审计/webhook 与分享链接配额未接 |

| 阶段 B（M43） | **M43 ✅（2026-11-30）**：页面读取与分享链接读路径。`get-page` 取 `:pages` 首项或指定页，`object-id` 必须带 `page-id`；分享链接只能读授权页；页值若是 pointer 走 `FilePointers` 解码 fragment；回包去掉每个 shape 的 `thumbnail`，给 `object-id` 时按 `:shapes` 递归保留自身与后代。`get-file-fragment` 的 `share-id` 现在按 `get-used-pointer-ids` 口径校验 fragment 是否被授权页引用，不可达回 `object-not-found`。`FileStore::share_link_scope` 接真实 PG。rpc 5 条 + `shares_live` 扩 3 条断言（`#[ignore]`）；workspace 784 passed + 46 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.141。已知偏差：不跑 migration、fragment 回 `data` 键、分享链接不读组织级成员 |

| 阶段 B（M44） | **M44 ✅（2026-11-30）**：文件库引用只读命令。新增 `LibraryStore: FileStore` 与四条命令：`get-file-libraries` 回递归库整行（features 集合、`synced-at`、`is-indirect`），`get-library-file-references` 回 `{id,name}` 向量，`get-library-usage` 按实现回 `{:used-in n}`，`has-file-libraries` 回裸布尔；四条都先查 live 文件与读权限。`LibraryRow` 移到 `files` 由 `viewer` 重导出；`PgFileStore` 复用查看器递归查询并新增三条 SQL；`server` 注册 `LibraryCommands`。rpc 5 条 + `libraries_live` 1 条（`#[ignore]`）；workspace 789 passed + 47 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.142。已知偏差：usage 保留 map 形态、库摘要与同步写入未接 |

| 阶段 B（M45） | **M45 ✅（2026-11-30）**：文件库关联写操作。`link-file-to-library` 校验双方编辑权限与同团队、拒自链（`validation/invalid-library`）与环依赖（`validation/circular-library-reference`），插入 `file_library_rel` 并 upsert `file_library_sync` 同事务，成功后回递归依赖集合；`unlink-file-from-library` 与 `update-file-library-sync-status` 各回 204。`PgFileStore` 新增 `library_dependencies`（递归 SQL）、`file_team`、事务版 `link_file_to_library`、`unlink_file_from_library` 与 `upsert_file_library_sync`。rpc 5 条 + `libraries_live` 扩展（`#[ignore]`）；workspace 794 passed + 47 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.143。已知偏差：审计/webhook、`set-file-shared` 与 ignore-sync 未接 |
| 阶段 B（M46） | **M46 ✅（2026-11-30）**：文件统计。`get-file-stats` 需登录与文件读关系；读取 `file_bundle` 后支持 `db`/`legacy-db`/`storage`，先还原顶层与页面指针，再统计页面、图形（跳过根对象）、组件、删除组件、颜色、字体与双向库引用计数。纯函数在 `commands/stats.rs`；`PgFileStore::file_library_counts` 复用 Clojure 的双向计数 SQL。stats 2 条 + rpc 2 条 + `files_live` 扩展（`#[ignore]`）；workspace 798 passed + 47 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.144。已知偏差：bundle 与库计数分两次读，文件迁移与审计/webhook 未接 |
| 阶段 B（M47） | **M47 ✅（2026-11-30）**：文件摘要。`get-file-summary` 需登录与文件读关系；复用 `get-file-stats` 的 `load_realized_file_data` 支持 `db`/`legacy-db`/`storage` 并还原指针，回未删组件计数与前 4 个样本（样本缺 `objects` 时从主实例页递归取对象树）、变体数、颜色/字体前 3 样本与 token/set/theme 计数，另加 `name`。纯函数在 `commands/summary.rs`；summary 2 条 + rpc 2 条；workspace 802 passed + 47 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.145。已知偏差：Redis 摘要缓存未接、文件迁移与审计/webhook 未接 |
| 阶段 B（M48） | **M48 ✅（2026-11-30）**：文件共享开关。`set-file-shared` 需登录与文件编辑权限；`PgFileStore::set_file_shared` 单事务锁 `file` 行，幂等回原行、false→true 只改 `is_shared`/`modified_at`、true→false 先查消费方再删 `file_library_rel` 入边。有消费方时回 `restriction/library-absorb-unsupported` 并回滚，因 `absorb-library` 的 Fressian blob 重写未移植。rpc 5 条 + `libraries_live` 1 条（`#[ignore]`）；workspace 807 passed + 48 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.146。已知偏差：`absorb-library`、版本与 feature 检查、审计/webhook 未接 |
| 阶段 B（M49） | **M49 ✅（2026-11-30）**：团队共享文件。`get-team-shared-files` 需登录与团队读关系；`PgFileStore::team_shared_files` 复用 `sql:team-shared-files`，按 `modified_at` 倒序取 `is_shared` 活文件并聚合引用库 id。每行回文件字段、`library-summary`（复用 M47 纯函数与 M46 指针还原）与 `library-file-ids` 集合；`features` 去掉前后端独占项。rpc 2 条 + `libraries_live` 扩展（`#[ignore]`）；workspace 809 passed + 48 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.147。已知偏差：Redis 摘要缓存、缩略图 id、逐文件 N+1 与审计/webhook 未接 |
| 阶段 B（M50） | **M50 ✅（2026-11-30）**：库同步静默期。`ignore-file-library-sync-status` 需登录与文件编辑权限；`ParamKind` 新增 `Instant` 只接受 transit inst。`PgFileStore::ignore_file_library_sync` 一条 UPDATE 写 `ignore_sync_until`/`modified_at`，只命中活文件，再复用 `file_bundle` 回元数据行（去掉 legacy `data`），`features` 解成集合。rpc 2 条 + `libraries_live` 扩展（`#[ignore]`）；workspace 811 passed + 48 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.148。已知偏差：`data` 列不回、审计/webhook 未接 |
| 阶段 B（M51） | **M51 ✅（2026-11-30）**：文件快照列表。`get-file-snapshots` 需登录与文件读关系；新增 `commands/snapshots.rs` 与 `SnapshotStore`，`PgFileStore` 复述 `sql:get-visible-snapshots`：只取 `label` 非空行，系统快照按 `deleted_at` 过滤、用户快照只要未删，两侧各 500 条，外层按 `created_at` 倒序并补 id 定序。回 `id`/`label`/`revn`/`version`/时间/`created-by`/`locked-by`/`profile-id`/`deleted-at`。rpc 2 条 + `snapshots_live` 1 条（`#[ignore]`）；workspace 813 passed + 49 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.149。已知偏差：快照创建/预览/恢复（blob 写）、`update`/`delete`/`lock`/`unlock`、配额与 climit 未接 |
| 阶段 B（M52） | **M52 ✅（2026-11-30）**：快照元数据写。`update-file-snapshot` 改标签并清 `file_data` 删除标记；`delete-file-snapshot` 拒绝系统行与他人锁，软删 `file_change`/`file_data` 并入队带 `file-id` 的 `delete-object`；`lock-file-snapshot`/`unlock-file-snapshot` 复用创建者与锁定状态检查，四条都回裸布尔。最小行按 `get-minimal-snapshot` 口径过滤，权限按行内 `file-id` 查编辑关系。rpc 10 条 + `snapshots_live` 扩展（`#[ignore]`）；workspace 823 passed + 49 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.150。已知偏差：删除期限用配置值、`:snapshot` worker 处理器未移植、配额/climit/审计未接 |
| 阶段 B（M53） | **M53 ✅（2026-11-30）**：快照预览。`get-file-snapshot` 需登录与文件读关系，按创建者规则取可见快照，缺失回 `snapshot-not-found`；`file_data` 左连接三种后端，`storage` 走对象存储，解码后用快照的 `data`/`revn`/`version`/`features` 覆盖当前文件元数据并回同形文件包。rpc 4 条 + `snapshots_live` 扩展（`#[ignore]`）；workspace 827 passed + 49 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.151。已知偏差：`vern` 用时钟值、预览无 ETag、`features` 参数未参与计算、创建/恢复未接 |
| 阶段 B（M54） | **M54 ✅（2026-11-30）**：团队列表。`get-teams` 需登录，按 `team_profile_rel.created_at` 升序取未删团队，`is-default` 比对 `profile.default_team_id`，回 `get-team` 同形行与折叠权限。rpc 2 条 + 新增 `teams_live` 1 条（`#[ignore]`）；workspace 829 passed + 49 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.152。已知偏差：订阅摘要、`admin-console` 组织信息与过期许可过滤未接 |
| 阶段 B（M55） | **M55 ✅（2026-11-30）**：团队统计与 SSO 探针。`get-team-stats` 需登录与团队读关系，复述 `sql:team-stats` 的项目/文件计数且不额外过滤软删行；公开 `get-sso-provider` 取邮箱最后一个 `@` 后域名，trim 后转小写，按 `sso_provider.domain` 查一条并只回 `{id}`，未命中 204，不检查 `is_enabled`。rpc 团队 2 条 + SSO 3 条 + 域名单测 2 条 + 新增 `sso_live` 1 条（`#[ignore]`）；workspace 836 passed + 51 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.153。已知偏差：统计沿用参考实现的软删计数口径 |
| 阶段 B（M56） | **M56 ✅（2026-11-30）**：仪表盘缩略图数据。`get-file-data-for-thumbnail` 需登录与文件读关系，参数 `file-id` 必填、`revn` 与 `strip-frames-with-thumbnails` 可选；按 `pages-index` 顺序找 `use-for-thumbnail`（含旧字段）frame，命中写 `thumbnail-frame-id` 并只留该帧子树，未命中取 `pages` 首页；默认 true 查 `file_tagged_object_thumbnail` 换 `thumbnail-id` 并清空 `shapes`、无命中删旧 `thumbnail`、`show-content` 时算 `children-bounds`，false 时保留帧内容；pointer 页先 realize，objects-map 标签保持。rpc 6 条 + `live` 1 条（`#[ignore]`）；workspace 842 passed + 52 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.154。已知偏差：只读未软删文件（参考实现 `include-deleted? true`），`revn` 参数只做兼容 |
| 阶段 B（M57） | **M57 ✅（2026-11-30）**：对象缩略图列表。`get-file-object-thumbnails` 需登录与文件读关系，`file-id` 必填、`tag` 可选且 ≤50 字符；把 `file_tagged_object_thumbnail` 读成 object-id → media-id 映射并丢弃空 `media_id`，无 tag 时读全部。`FileStore` 增加 `file_object_thumbnails_by_tag`，PG 用 `($2::text IS NULL OR tag = $2::text)` 一条 SQL 覆盖两种口径。rpc 2 条 + `live` 断言扩展；workspace 844 passed + 52 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.155。已知偏差：`media-id` 按 UUID 值返回 |
| 阶段 B（M58） | **M58 ✅（2026-11-30）**：对象缩略图删除。`delete-file-object-thumbnail` 需文件编辑关系，事务内 `FOR UPDATE` 取一行，先 touch 旧媒体对象再软删；`delete-file-object-thumbnails` 校验 ≤200 条且每条 ≤250 字符，从 object-id 前段解析文件 id 逐个查编辑权限，一条 `UPDATE ... RETURNING media_id` 软删并 touch 命中媒体对象，空列表直接回 nil。`FileStore` 增加两个删除方法，注册拆出 `register_thumbnail_writes`/`register_trash`。rpc 2 条 + `live` 断言扩展；workspace 846 passed + 52 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.156。已知偏差：无法解析的 object-id 跳过权限集合，单删取第一条 tag 行，climit/重试/审计未接 |
| 阶段 B（M59） | **M59 ✅（2026-11-30）**：multipart 上传解析。路由接受 `multipart/form-data`，从 content-type 取 boundary，按段读头；文本字段进字符串（沿用 schema 强转），文件字段转 `{filename,size,mtype,path}` 且 `path` 存原始字节；缺 boundary、段未闭合、段头缺冒号、文本非 UTF-8 回 `params-validation`。router 2 条测试；workspace 848 passed + 52 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.157。已知偏差：一次性解析无流式上传，16 MiB body 上限，含 `;` 的引号文件名不支持，上传命令待 M60 |
| 阶段 B（M60） | **M60 ✅（2026-11-30）**：文件缩略图写入。`create-file-thumbnail` 接收 `file-id`/`revn`/`media`，校验五种图片 mtype 与默认 30 MiB 上限，要求文件编辑关系；内容写入 `file-thumbnail` 桶（BLAKE2b 哈希、去重、touched-at），PG 事务锁 `(file-id, revn)` 旧行、media id 变化时 touch 旧对象，再按文件 `deleted_at` upsert `file_thumbnail`，回 `{id, uri}`。新增 `FileMediaStore` trait 与 `FileStore::upsert_file_thumbnail`，`server` 用 `Storage<PgStorageRepository>` 实现。rpc 2 条 + `live` 1 条 `#[ignore]`；workspace 850 passed + 53 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.158。已知偏差：`:props` 未进参数表、climit/重试/审计未接、multipart 仍受 16 MiB body 上限 |

| 阶段 B（M61） | **M61 ✅（2026-11-30）**：对象缩略图写入。`create-file-object-thumbnail` 接收 `file-id`/`object-id`/`media`/可选 `tag`（缺省 frame，≤50；object-id ≤250），复用图片类型与大小校验；编辑关系后先确认文件行（含软删）再写 `file-object-thumbnail` 桶，事务内锁旧行并 upsert `(file-id, tag, object-id)`，提交后 touch 旧媒体，回整行（含 transit 时间）。新增 `put_object_thumbnail`、`file_exists` 与 `upsert_object_thumbnail`；M60 也改为存储前预检查文件存在。rpc 2 条 + `live` 1 条 `#[ignore]`；workspace 852 passed + 54 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.159。已知偏差：`:props`/climit/重试/审计未接、created-at 用数据库时钟、16 MiB body 上限 |

| 阶段 B（M62） | **M62 ✅（2026-11-30）**：媒体对象克隆。`clone-file-media-object` 先查目标文件编辑关系，再按 id 读未软删源媒体行，最后查源文件读关系；新 UUID 复制 `name`、共享 `media-id`/`thumbnail-id`、宽高与 mtype，`is-local` 取请求值，回完整媒体行且不复制 blob、不 touch 媒体。`FileStore` 增加 `file_media_object`/`clone_file_media_object`，PG SQL 按 `db/get-by-id` 口径过滤 `deleted_at`。rpc 2 条 + `live` 1 条 `#[ignore]`；workspace 854 passed + 55 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.160。已知偏差：整条 Clojure 事务未合并、climit/审计/webhook 未接 |

| 阶段 B（M63） | **M63 ✅（2026-11-30）**：团队概览查询。`get-member-teams` 登录后查当前 profile 的未删团队，回 `{id,name,is-default}`；`get-owned-teams` 只取非默认且 owner 关系，回 `{id,name,total-members,total-editors}`，编辑数按 `can_edit = true`。`TeamStore` 增加两条读法，PG 复述 Clojure SQL，命令注册进团队读集合。rpc 2 条 + `teams_live` 端到端扩展；workspace 856 passed + 55 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.161。已知偏差：组织/Nitrate、SSO 过滤与审计/webhook 未接 |

| 阶段 B（M64） | **M64 ✅（2026-11-30）**：媒体上传纵切。`upload-file-media-object` 先验文件编辑关系与 `file-id`/`is-local`/`name`/`content`，再做五种图片 mtype 与默认 30 MiB 校验，按 `get-minimal-file` 口径拒软删文件。新增 `crates/rpc/src/media.rs`：`image 0.25` 替代 ImageMagick 取宽高与 100×100 JPEG 缩略图（不放大、128MP 面积上限），`quick-xml 0.41` 流式净化 SVG（去 script/foreignObject/animate/on*/javascript:）并从 width/height 或 viewBox 取尺寸。主图与缩略图都写 `file-media-object` 桶；`insert_file_media_object` 单事务确认活文件、插 `file_media_object` 行、推 `modified_at` 并清 `has_media_trimmed`。rpc 4 条 + `media` 单测 5 条 + `live` 1 条 `#[ignore]`；workspace 865 passed + 56 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.162。已知偏差：EXIF 方向/ICC、ImageMagick 完整 resource policy、quotes 配额、climit/重试/审计/webhook 未接，multipart 仍是一次性解析且 16 MiB body 上限 |

| 阶段 B（M65） | **M65 ✅（2026-11-30）**：媒体 URL 导入。`create-file-media-object-from-url` 参数 `file-id`/`is-local`/`url`/可选 `name`（缺省 `unknown`，≤250）；先验编辑关系与未软删文件，再下载并复用 M64 的图片处理与落库。`httpclient` 新增 `BinaryTransport`/`FetchRequest`/`FetchResponse`：GET 跟随最多 3 跳，每跳重走 `SsrfPolicy` 并钉住地址，body 按上限流式截断。下载校验 2xx、`content-length`（缺回 `unknown-size`）、`content-type`（仅五种图片）与大小上限，实收字节少于声明回 `mismatch-write-size`，多出按声明丢弃；`truncate-after-eof` 覆盖 PNG/JPEG/GIF/WebP，缺标记回 `invalid-image`。M64 的写桶+插行提成 `persist_file_media_object` 供两条命令共用。`httpclient` 4 条 + rpc 3 条 + `media` 3 条；workspace 876 passed + 56 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.163。已知偏差：单跳 30 秒超时、climit/重试/审计/webhook 与 quotes 配额未接，`content-type` 精确匹配 |

| 阶段 B（M66） | **M66 ✅（2026-11-30）**：分块上传前半段。`create-upload-session` 收 `total-chunks`（≥1，超过 `quotes-upload-chunks-per-session` 回 `max-quote-reached`）并插入 `upload_session`；`upload-chunk` 收 `session-id`/`index`/multipart `content`，`reserve_upload_chunk` 单事务 `FOR UPDATE` 锁会话后判归属、消费状态、索引范围、`upload-max-chunk-size` 与槽位占用，插入 `object_id = NULL` 占位行；随后 `put_upload_chunk` 写 `upload-session` 桶（不去重、`touched_at` +1h），`link_upload_chunk` 绑定对象，写入失败或绑定抛错删占位，绑定 0 行回 `object-not-found`。`FileCommands::with_upload_limits` 注入 20 / 30 MiB 缺省值；无新迁移。rpc 5 条 + pg live 1 条 `#[ignore]`；workspace 881 passed + 57 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.164。已知偏差：`upload-sessions-per-profile` 配额、climit/审计/webhook 未接，`assemble-file-media-object` 待下一批 |

| 阶段 B（M67） | **M67 ✅（2026-11-30）**：分块媒体组装。`assemble-file-media-object` 先验目标文件编辑权限，再按归属读取 `upload_session_chunks` 与 valid/未删的存储对象，按 `chunk_index` 拼接；数量不符回 `missing-chunks`，未知/已消费回 404。拼接字节复用 M64 的图片类型/大小校验、宽高与缩略图、SVG 净化，主图与缩略图共用 `store_processed_image`。`insert_file_media_object_from_session` 单事务确认活文件、条件消费会话、插媒体行并刷新文件元数据；并发只有一次成功，处理失败不会提前烧掉会话。rpc 3 条 + pg live 2 条 `#[ignore]`；workspace 884 passed + 59 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.165。已知偏差：拼接整块进内存、会话配额/climit/审计/webhook 未接 |

| 阶段 B（M68） | **M68 ✅（2026-11-30）**：删除对象任务。新增 `worker::DeleteObject` 与 `PgDeleteObject`，按 Clojure `app.tasks.delete-object` 单事务处理 profile/team/project/file/snapshot 五类软删级联；profile 只下钻 owned teams，team 标记字体并下钻项目/文件，file 标记六张关联表，snapshot 同时标记 `file_change` 与 `file_data`。未知对象与 no-op 一致，共享文件跳过尚未移植的 library absorb 后继续删除。任务注册扩到 6 条；pg 3 条单测 + 1 条 live `#[ignore]`（项目/文件软删后由 `objects-gc` 清除）；workspace 888 passed + 60 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.166。已知偏差：worker 运行时尚未接到 `server`，软删任务仍需由外部 worker 消费 |

| 阶段 B（M69） | **M69 ✅（2026-11-30）**：worker 运行时。`server` 新增 `worker_runtime` 模块：`backend-worker` 开启时连 `redis-uri`，注册六条任务处理器，起 dispatcher 加 `default`/`webhooks` 两组 runner pool；并行度读 `worker-{default,webhook}-parallelism`，队列名用 `worker::task_queue` 拼 `<tenant>:<queue>`。服务装配 `PgTaskRepository`、`RedisTaskQueue`、`PgDeleteObject`、`PgObjectsGc`、`PgTasksGc`（`deletion-delay`）、`PgSessionGc`（cookie idle/absolute）与 `PgWebhookRunner`。HTTP 与 worker 共用一个 `watch` 关闭信号，Ctrl-C 后等所有句柄退出再关池；Redis 不可达时打印错误并继续服务 HTTP。server 2 条单测；workspace 890 passed + 60 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.167。已知偏差：Quartz 定时执行器与 `storage-gc-*` 三类处理器未接 |

| 阶段 B（M70） | **M70 ✅（2026-11-30）**：cron 排期与存储 GC 任务。新增 `worker::CronScheduler`：启动时把六条日任务 upsert 进 `scheduled_task`，按 Quartz 计算下一次触发，每个到期项在 `SELECT ... FOR UPDATE SKIP LOCKED` 行锁下直接调用处理器，跑完提交再推进；多副本只有一个节点能执行。新增 `worker::StorageGcTasks`（pending/touched/deleted 三方法）并注册 `storage-pending-gc`、`storage-gc-touched`（读 `skip-delay`）、`storage-gc-deleted`，registry 从 6 条扩到 9 条。适配层：`pg::PgCronLock`（行锁事务、关闭两种超时）与 `pg::PgStorageGcTasks`（复用 `storage::StorageGc`）；`server` 用与 HTTP 相同的 FS/S3 存储装配 GC 执行器，cron 循环共用关闭信号。worker 6 条 cron 单测 + handler 14 条 + pg 1 条 `#[ignore]` live（第二个节点拿不到同一行）；workspace 900 passed + 61 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.168。已知偏差：`file-gc-scheduler`、`telemetry`、audit-log 任务无处理器；Ctrl-C 不打断已在跑的 cron 那一次 |

| 阶段 B（M71） | **M71 ✅（2026-11-30）**：WebSocket 通知纵切。`ws::WebSocketAuth::profile` 改 async；`server` 新增 `ws_runtime`，`SocketAuth` 复用 RPC 的 `TokenResolver`（cookie/Bearer/session 行检查一致，`session-id` 只当标签页连接 id），`SocketAccess` 用 `TeamStore::team_permissions` 与 `FileStore::file_permissions` 判读权限。`build_notifications_router` 连 Redis 建 `RedisBusClient`，连不上打印警告并退回 `InMemoryBus`，再与 RPC 路由 merge。server 2 条路由单测（400/401，不触库）；workspace 902 passed + 61 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.169。已知偏差：`file_permissions` 不排除软删文件、组织 id 恒 nil、审计与连接指标未接 |

| 阶段 B（M72） | **M72 ✅（2026-12-01）**：实时通知发布端。`rpc::notify` 新增 `Notifier`/`NoopNotifier`/`message`；`TeamCommands`、`FileCommands` 提供 `with_notifier`，默认丢弃。团队写命令发布 `:team-role-change`（角色变更与 owner 转让）和 `:team-membership-change :change :removed`（先读团队名），文件删除发布 `:file-deleted`。发布放在写成功之后，回滚不广播。`server::ws_runtime` 新增 `BusNotifier`；`notifications_bus` 先建一条 bus，WebSocket router 与 RPC 命令共用，`build_notifications_router` 改同步并接收 bus。rpc teams 4 条 + files 1 条 + server 1 条；workspace 908 passed + 61 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.170。已知偏差：组织 owner 移除降级 viewer 的 Nitrate 分支、审计与前端 F8 客户端未接 |

| 阶段 B（M73） | **M73 ✅（2026-12-01）**：通知通道端到端测试。`SocketAuth` 改持 `Arc<dyn SessionResolver>`；新增 `notification_router(bus, auth, access)`，PG 版 `build_notifications_router` 转调它。`server` 测试在随机端口真起 `axum::serve`，用 `tokio-tungstenite` 握手连 `/ws/notifications`，经 `BusNotifier` 发 `:team-role-change` 并断言客户端收到同一条 transit 消息；不依赖 PG/Redis。dev-deps 加 `tokio-tungstenite`（`connect`）与 `futures-util`。server 6 条单测；workspace 909 passed + 61 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.171。已知偏差：浏览器两标签页、混合集群与强制重连未自动化；组织 id 与审计未接 |

| 阶段 B（M74） | **M74 ✅（2026-12-01）**：Redis 重连 live 用例。`CLIENT KILL TYPE pubsub` 掐掉监听连接后，轮询 `PUBSUB NUMSUB` 等退避重连与重订阅完成，再发布 `join-file` 并断言收到；由 `PENPOT_TEST_REDIS_KILL=1` 显式开启（会杀掉同库所有 pub/sub 客户端），本机 db15 实跑通过。记录见 `rewrite.md` §7.172。已知偏差：混合 Clojure/Rust 双进程与浏览器两标签页仍未自动化 |

| 阶段 B（M75） | **M75 ✅（2026-12-01）**：`push-audit-events` 写入口。新增 `rpc::commands::audit`：按 schema 校验 name/type/props/timestamp/context，异常时间戳改用请求时间并记 `:original-tracked-at`；从请求头组 context。`audit-log` 写 `source="frontend"`，`telemetry` 另写裁剪后的 `telemetry:frontend`（props 只留 uuid/bool/number、context 四个安全键、时间截天）。`pg::PgAuditStore` 用 verbose Transit JSON 写 `audit_log`，`server` 按 flags 注册；写入失败只记日志。rpc 4 条测试；workspace 913 passed + 62 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.173。已知偏差：无 `db/read-only?` 判定、行 id 用 v4、live PG 未验 |

| 阶段 B（M76） | **M76 ✅（2026-12-01）**：审计归档与清理。`worker::audit` 新增归档/GC 边界：按 128 行取块，sink 接受后才继续，批间停 100ms。`pg::PgAuditTasks` 在事务里 `FOR UPDATE SKIP LOCKED` 取未归档行，成功发送后写 `archived_at`，失败回滚；`audit-log-gc` 删除已归档行，旧行空字段有回退。`server::audit_archive::NexusAuditArchiveSink` 发 Transit JSON，204 才算成功；新增 `SsrfPolicy::unrestricted()` 供部署配置 URI 使用。cron 增加五分钟归档/GC 两条，只有 `nexus` + URI + 共享 key 才启用。worker/server/config/pg 共 9 条新测试（pg 1 条 `#[ignore]` live）；workspace 922 passed + 63 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.174。已知偏差：nitrate/admin-console 分支未移植、真实 Nexus 未验、`telemetry`/`file-gc-scheduler` 仍缺 |

| 阶段 B（M77） | **M77 ✅（2026-12-01）**：telemetry 事件发送。`worker::telemetry::TelemetryHandler` 先删 7 天前的 `telemetry:*` 行，再按 10,000 行取批，POST 成功后删批；`audit-log` flag 开启时只清理；`send?`/`enabled?` 支持任务覆盖。`pg::PgTelemetryTasks` 负责清理、取批、删批并从 `server_prop` 读实例 id。`server::telemetry::TelemetryHttpSink` 组 `telemetry-events` JSON，status ≤ 206 算成功，Transit 值转普通 JSON。`telemetry` cron 固定在 `0 30 */3,23 * * ?`。worker/server/pg 共 7 条新测试（pg 1 条 `#[ignore]` live）；workspace 929 passed + 64 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.175。已知偏差：legacy 聚合报告与订阅邮箱分支未移植、无随机启动延迟、version 用 crate 版本、真实端点未验 |

| 阶段 B（M78） | **M78 ✅（2026-12-01）**：nitrate 审计镜像。新增 `NitrateAuditArchiveSink`：按 Clojure 的 41 个事件名过滤，POST camelCase JSON 到 `<admin-console-uri>/api/audit-log`，带 `x-shared-key`，传输异常重试 3 次。新增 `CompositeAuditArchiveSink`：先 nitrate，失败即停止；再 Nexus，只有 Nexus 未启用时 nitrate 成功即可标记。`admin-console-uri`/`admin-console-shared-key` 进入配置；审计 cron 在 `nexus` 或 `admin-console` 任一完整时注册。server 4 条新测试；workspace 933 passed + 64 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.176。已知偏差：真实 Admin Console 未实跑、无 `x-profile-id`、组合失败不细分来源 |

| 阶段 B（M79） | **M79 ✅（2026-12-01）**：legacy 遥测报告。`LegacyStats`/`TelemetryLegacyTasks`/`TelemetryLegacySink` 落地；启用 telemetry 时先 GC、随机等 0–10 秒、发完整聚合报告，再按 `audit-log` 开关发事件批次。关闭 telemetry 但存在 newsletter 订阅且公开主机非官方时只发版本、实例 id 与邮箱。PG 用 CTE 汇总团队/项目/文件/用户/字体/评论、当日 file-change 与 touched-file、四组均值/最大值、邮箱域、认证后端与当日事件计数。`telemetry-with-taiga` 进入已知键，`Config::telemetry_excluded` 排除 `penpot.dev`/`penpot.app` 及子域。worker/config/server 共 5 条新测试，pg 1 条 `#[ignore]` live；workspace 938 passed + 65 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.177。已知偏差：无 JVM 堆内存与 OS 版本，`user-tz` 只读 `TZ`，真实端点未验 |

| 阶段 B（M80） | **M80 ✅（2026-12-01）**：demo 清理任务。`DemoPurgeTasks`/`DemoPurgeHandler` 从 `profile-id` 取 UUID，缺失即失败；`PgDemoPurge` 单事务写 `profile.deleted_at` 并复用 `enqueue_delete_object` 入队 `profile` 级联。注册表扩到 13 条，`PENPOT_TASK_NAMES` 与 Clojure registry 契约同步；`PgTaskRepository::insert` 抽出通用 `insert_task` 供事务使用；server 按 tenant 装配。worker 3 条测试 + pg 1 条 `#[ignore]` live；workspace 941 passed + 66 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.178。已知偏差：重复清理会重复入队，与 Clojure 一致，真实 PG live 待跑 |

| 阶段 B（M81） | **M81 ✅（2026-12-01）**：上传会话配额。`create-upload-session` 插入前统计 `upload_session` 中未删会话，达到 `quotes-upload-sessions-per-profile`（默认 5）就回 `max-quote-reached`，带 target/quote/count；`FileCommands` 新增 `with_upload_session_quota`。`quotes-upload-sessions-per-profile`、`quotes-upload-chunks-per-session`、`upload-max-chunk-size` 提升为已知配置键，默认 5/20/30 MiB；server 按配置装配。rpc 1 条新测试；workspace 942 passed + 66 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.179。已知偏差：检查与插入非原子，与 Clojure 一致 |

| 阶段 B（M82） | **M82 ✅（2026-12-01）**：登录失败锁定。`AuthCommands` 新增 `login-lockout` trait 注入口：`login-with-password` 在验证密码前读取 `penpot.login-lockout.<profile-id>`，命中阈值回 `rate-limit/account-locked`（HTTP 429，`retry-after` 取剩余秒）。密码失败时执行与 Clojure 相同的 Lua 脚本自增并写 `EX`；登录成功后 `DEL` 清除。`server::RedisLoginLockout` 复用连接，Redis 出错一律 fail-open 并记警告。`login-lockout-max-attempts`（默认 5）与 `login-lockout-window`（默认 15m，最低 60s）提为已知键，server 仅在 `account-lockout` flag 下装配。rpc 3 条新测试 + server 2 条状态解析测试；workspace 947 passed + 66 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.180。已知偏差：LDAP 登录未接锁定、真实 Redis 未跑 live 用例 |

| 阶段 B（M83） | **M83 ✅（2026-12-01）**：`file-gc-scheduler`。`worker::file_gc` 新增调度 trait 与处理器，读 `min-age` 属性或装配阈值；`PgFileGcScheduler` 按 Clojure 原查询 `FOR UPDATE OF f SKIP LOCKED` 取闲置文件，逐行入队 `file-gc`（优先级 10、0 次重试、延迟 10 秒）。cron 每天 02:00 注册，任务名表扩到 14 条；`file-clean-delay` 提为已知键（默认 `2d`）；`WorkerRuntime` 抽出 `task_services` 装配。worker 4 条新测试；workspace 951 passed + 66 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.181。已知偏差：`file-gc` 处理器待下一批，未跑 PG live |

| 阶段 B（M84） | **M84 ✅（2026-12-01）**：`file-gc` 处理器。`FileGcTasks`/`FileGcHandler` 转发 `file-id` 与 `revn`；`PgFileGc` 单事务锁文件，`revn` 不符或文件已删即跳过。按 Clojure 口径汇总当前数据与全部快照的媒体引用，再标删 `file_media_object` 未用行、`file_thumbnail` 旧版本、`file_tagged_object_thumbnail` 未引用帧，最后置 `has_media_trimmed` 并更新 `modified_at`。storage 后端或缺内联数据时整次跳过。worker 2 条 + pg 3 条新测试；workspace 956 passed + 66 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.182。已知偏差：binfile 清理、已删组件、`file_data` 分片未移植，未跑真实 PG live |

| 阶段 B（M85） | **M85 ✅（2026-12-01）**：`offload-file-data`。新增 `OffloadFileDataTasks`/`FileDataBlobStore` 与处理器；`PgFileDataOffload` 取 `backend='db'` 的 `file_data` 行，写 `file-data` 桶后把行改成 `storage` + `storage-ref-id` + 空数据。server 新增 `StorageFileDataWriter` 并装配；`tiered-file-data-storage` 开启时 `file-gc` 在同一事务入队该任务（优先级 10、延迟 1 秒、3 次重试）。worker 3 条新测试；workspace 959 passed + 66 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.183。已知偏差：未跑真实 PG + 对象存储 live，pending blob 对账依赖既有 storage GC |

| 阶段 B（M86） | **M86 ✅（2026-12-01）**：`file-gc` 分片清理。`PgFileGc` 在清理事务里追加 `sql:mark-deleted-data-fragments`：`type='fragment'` 且 id 不在指针集合内的行写 `deleted_at`。指针集合只看顶层 data map 与 `pages-index` 的值，取 `penpot/pointer-map/v1` 指针的 UUID，与 Clojure `get-used-pointer-ids` 一致；快照不参与。pg 2 条纯函数测试；记录见 `rewrite.md` §7.184。已知偏差：行清除仍由 `objects-gc` 负责，未跑 PG live |

| 阶段 B（M87） | **M87 ✅（2026-12-01）**：`file-gc` 读存储后端。新增 `worker::FileDataBlobReader`；`PgFileGc` 可注入 blob reader，文件与快照查询多取 `storage-ref-id`，`load_file_data` 统一解析 `legacy-db`/`db`/`storage` 三种后端。无 reader 时仍跳过，坏引用报错交给次日调度重试。server 的 `StorageFileDataBlobs` 同时实现读写，一份实例装配给 `file-gc` 与 `offload-file-data`。pg 4 条测试；workspace 965 passed + 66 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.185。已知偏差：未跑真实 PG + FS/S3 live |

| 阶段 B（M88） | **M88 ✅（2026-12-01）**：fdata 写入器。`fressian::encode` 覆盖 map/set/vector/keyword/symbol/uuid/instant/char/uri/binary 与 pointer-map、objects-map，不写可选缓存；list 类统一写 `clj/vector` 以免向量变 list。`fdata::encode` 用 zstd 级别 3 压成 v4 blob，超限拒绝。fdata 23 passed；fmt/clippy 全绿；记录见 `rewrite.md` §7.186。已知偏差：未做 JVM 字节级互读；decimal/cmap/quoted/with-meta/path-data 不编码 |

| 阶段 B（M89） | **M89 ✅（2026-12-01）**：头像上传与删除。新增 `ProfileMediaStore` 与 `ProfileSettingsStore::set_profile_photo`；`update-profile-photo` 只收 JPEG/PNG/WebP，按短边缩放后中心裁成 256x256 JPEG（质量 85）写 `profile` 桶，`delete-profile-photo` 置空 `photo_id`。PG 事务先锁 profile，touch 旧对象再写新 id。rpc 4 条 + media 2 条新测试；profile 13 passed；workspace 977 passed + 66 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.187。已知偏差：未移植 EXIF 方向/ICC，重编码会丢元数据，未与 ImageMagick 逐字节对比 |

| 阶段 B（M90） | **M90 ✅（2026-12-01）**：`create-file`。新增 `CreateFileCommands`/`FileCreateStore`/`NewFile`；校验项目编辑权限、合并团队与客户端 features，生成 `Page 1` + Root Frame 默认数据并用 `fdata::encode` 写 v4 blob。PG 事务锁项目后插 `file`（`version=67`）、主 `file_data`（`backend='db'`）、owner 关系并 touch 项目。rpc 2 条新测试；workspace 979 passed + 66 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.188。已知偏差：团队 features 回写、`files-per-project` 配额、迁移表、审计/webhook 未接，未跑 PG live |

| 阶段 B（M91） | **M91 ✅（2026-12-01）**：`move-project`。`ProjectCommands` 新增 `with_enabled_features` 与 `move-project`；校验源/目标团队编辑权限，同团队回 `cant-move-to-same-team`，按 `check-teams-compatibility!` 双向比较 features（migration 标记回 `migration-in-progress`），再逐文件 `check_file_features`。PG 事务锁项目、取源团队全部项目 id、改 `team_id` 并清跨团队库引用。rpc 4 条新测试；workspace 983 passed + 66 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.189。已知偏差：审计/webhook 未接，未跑 PG live |

| 阶段 B（M92） | **M92 ✅（2026-12-01）**：`move-files` 跨团队。目标与所有源项目编辑权限通过后，取首个源项目团队比较两侧 features（复用 `check_teams_compatibility`），再按目标团队启用集逐文件 `check_file_features`；去掉 `cross-team-move-unsupported`。`FileStore` 新增 `file_features`，按 `sql:get-files` 口径读 `file.features`。rpc 新增 2 条、改写 1 条测试；move_files 7 条通过；workspace 985 passed + 66 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.190。已知偏差：审计/webhook 未接，未跑 PG live |

| 阶段 B（M93） | **M93 ✅（2026-12-01）**：`update-team-photo`。`TeamCommands` 新增 `with_media`；命令校验 JPEG/PNG/WebP 与大小，要求成员身份（`team-does-not-exist`）与 owner/admin（`object-not-found`），复用资料头像的 256x256 JPEG 生成器写 `profile` 桶，成功回完整团队 map。PG 锁团队、touch 旧对象再写 `photo_id`。rpc 4 条新测试；workspace 989 passed + 66 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.191。已知偏差：先验权限再写桶，审计/webhook 未接，未跑 PG live |

| 阶段 B（M94） | **M94 ✅（2026-12-01）**：`duplicate-file`。读取源 `file_bundle`，要求项目编辑权限；按 features realize pointer/objects map，`collect_used_media` 取媒体行并换新 id，按 `relink-refs`/`relink-media` 重链形状、颜色与媒体引用，设置新 `:id` 并写 v4 blob。PG 一个事务插 `file`、主 `file_data`、owner、库关系副本/同步行与媒体行。`collect_used_media` 移到 `rpc::commands::media_refs` 与 file-gc 共用。rpc 4 条新测试；workspace 995 passed + 66 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.192。已知偏差：未接 feature 迁移、缩略图重建、审计/webhook，未跑 PG live |

| 阶段 B（M95） | **M95 ✅（2026-12-01）**：`duplicate-project`。`ProjectCommands` 可装配 `FileStore`/`FileBlobStore`；命令校验源团队编辑权限，逐个 live 文件复用 `prepare_file_copy`（保留原名与 `is-shared`），PG 一个事务写新项目、owner 与全部文件，单文件写入抽成 `pg::files::insert_file_copy` 与 `duplicate-file` 共用。rpc 4 条新测试；workspace 999 passed + 66 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.193。已知偏差：不写固定行、未接 feature 迁移/缩略图/审计/webhook，未跑 PG live |

| 阶段 B（M96） | **M96 ✅（2026-12-01）**：`get-current-mcp-token`。复用 `list_tokens` 的 `(expires_at, created_at)` 顺序，只留未过期的 `type = "mcp"` 第一行，命中回 `token` 与 `expires-at`，无 key 回 nil。启动横幅补 M95/M96 两条端点。rpc 3 条新测试 + 鉴权清单；workspace 1002 passed + 66 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.194。已知偏差：过期判断用命令时钟代替 request-at，限流未接，未跑 PG live |

| 阶段 B（M97） | **M97 ✅（2026-12-01）**：`send-user-feedback`。mailer 内嵌 `feedback` 模板并支持 `profile.*` 扁平键与 `{% endif -%}`；`FeedbackCommands` 按 `user-feedback` flag、`user-feedback-destination` 与 schema 上限校验后渲染邮件，`reply-to` 为报告人，`error-report.txt` 作附件；`PgFeedbackMailQueue` 单事务插 `sendmail` 任务。mailer 2 条 + rpc 6 条新测试；workspace 1010 passed + 66 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.195。已知偏差：legacy `feedback-destination`、`linebreaks-br`、限流未接，未跑 SMTP/PG live |

| 阶段 B（M98） | **M98 ✅（2026-12-01）**：`add-profile-plugin`/`remove-profile-plugin`。新增 `PluginCommands`/`PluginRegistryStore` 与 registry 纯函数；校验 11 个权限、字段长度与最多 50 条，已有 id 可覆盖，remove 同时删 ids/data，不存在不写；`PgPluginRegistryStore` 单事务锁 profile 并检查完整 props 上限。rpc 路由 7 条 + 单元 2 条；workspace 1019 passed + 66 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.196。已知偏差：特征开关、审计、限流与读取裁剪未接，未跑 PG live |

| 阶段 B（M99） | **M99 ✅（2026-12-01）**：插件注册表读时裁剪。`clamp_profile_plugins` 按 ids 保留前 50 个有 data 的条目，去重、丢弃悬挂 id 与未引用 data，并按 UTF-16 截断五个有界字段且不拆 surrogate pair；`profile_map` 与 PG `decode_props` 同时接入，写命令从裁剪后 props 起步。registry 单元 1 条 + login 路由 1 条 + pg 单测 1 条；workspace 1022 passed + 66 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.197。已知偏差：非 map registry 原样保留，未跑 PG live |

| 阶段 B（M100） | **M100 ✅（2026-12-01）**：`update-font`/`delete-font`/`delete-font-variant`。新增 `FontCommands`/`FontStore`；三条命令都要求团队编辑权限，非成员或只读回 `object-not-found`；`name` 按 `types.font/schema:font-family` 校验（非空白、UTF-16 ≤ 250、`[\p{L}\d _.-]`）。改名按 `(font-id, team-id)` 覆盖全部 variant（含软删行），两个删除写 `now + deletion-delay` 并在单事务里 `FOR UPDATE`；`PgFontStore` 复用团队权限查询。rpc 路由 8 条 + 单元 3 条；workspace 1033 passed + 66 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.198。已知偏差：订阅档位延迟、审计/webhook、配额与 `get-font-variants` 未接，未跑 PG live |

| 阶段 B（M101） | **M101 ✅（2026-12-01）**：`download-font`。按 id 取 live variant，要求团队读权限；按 TTF/OTF/WOFF2/WOFF 取第一个已存文件，用 `FontAssetStore` 读存储对象的 content-type（`StorageFileBlobs` 实现），生成 `{id, uri, name}`，uri 为 `{public-uri}/assets/by-id/{id}`，文件名含家族、字重、可选斜体与 `mtype->extension` 后缀。缺失对象或文件回 404，未装配存储回 `media-storage-unsupported`。rpc 路由 6 条 + 单元 1 条；workspace 1040 passed + 66 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.199。已知偏差：`download-font-family` ZIP 打包与组织 owner 读兜底未接，未跑对象存储 live |

| 阶段 B（M102） | **M102 ✅（2026-12-01）**：`download-font-family`。按 font-id 取全部 live variant（跨团队，与 Clojure 一致），用第一条的 team 做读权限检查；每个变体按 TTF/OTF/WOFF2/WOFF 取文件，读字节后用自写的 stored-method ZIP 写入器（local header + central directory + EOCD，CRC-32 自实现，文件名 UTF-8 标志）打包，存 `tempfile` 桶 30 分钟并回 `{id, uri, name}`。rpc 路由 4 条 + zipfile 单元 2 条；workspace 1046 passed + 66 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.200。已知偏差：不支持 ZIP64、条目不写修改时间、组织 owner 读兜底未接，未跑对象存储 live |

| 阶段 B（M103） | **M103 ✅（2026-12-01）**：`delete-profile`。`owned_teams` 按 `sql:owned-teams` 计数；有其它成员回 `validation/owner-teams-with-people`，`context.teams` 带全部 owned team id。成功路径单事务锁 profile、复查成员、立即写 `deleted_at`、同事务入队 `delete-object` 并删除全部 `http_session_v2`；响应 204 并清 cookie。rpc 3 条新测试 + pg 1 条 `#[ignore]` live；workspace 1048 passed + 67 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.201。已知偏差：Nitrate/admin-console 清理未移植；live 用例因未设 `PENPOT_TEST_DATABASE_URL` 未跑 |

| 阶段 B（M104） | **M104 ✅（2026-12-01）**：`create-file-snapshot`。编辑权限 → `file_bundle` → 两份 live user 快照配额（`max-quote-reached` 带 target/quote/count）→ 解码并 realize → `fdata::encode` → 单事务写 `file_change` 与 `file_data`（`type = snapshot`、`backend = db`）。缺省 label 为 `snapshot-<毫秒时间>`；server 装配两条配额键。rpc 6 条路由 + 2 条标签单测 + pg 1 条 `#[ignore]` live；workspace 1056 passed + 68 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.202。已知偏差：`usage_quote` 档位覆盖、`file.migrations` 来源与 `session_id` 未接；配额计数同时看两列，Clojure 只数 `file_change.data`；live 未跑 |

| 阶段 B（M105） | **M105 ✅（2026-12-01）**：`restore-file-snapshot`。先写 system 备份快照（`deleted_at = now + deletion-delay`），再在单事务 `FOR UPDATE` 锁文件并比对 revn（`conflict/file-modified`，缺行 `file-locked`）、复查快照可见、upsert 主 `file_data`、更新 file 行（revn+1、vern、version、features、`has_media_trimmed = false`）、标删两类缩略图，提交后广播 `file-restored`。rpc 4 条路由 + pg 1 条 `#[ignore]` live；workspace 1060 passed + 69 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.203。已知偏差：消息无 `session-id`、缩略图未 touch 存储、团队档位删除延迟未接、备份/主数据固定 `backend = db`、备份存 realize 后数据、`climit` 未接；live 未跑 |

| 阶段 B（M106） | **M106 ✅（2026-12-01）**：`get-error-reports`/`get-error-report`。两条命令只接受 Access Token，要求 `error-reports:read`；列表按 `(created_at, id)` 游标分页，`source`/`profile-id`/`kind`/`tenant`/`version`/`hint` 与 since/until 全部下推 `server_error_report`，多取一行判定 `next-since`/`next-id`；详情读原始 Transit content，按 `merge → source->name → kind=or(kind,origin) → version` 合成，缺行回 `not-found/report-not-found`。`ParamKind::Instant` 兼容 RFC 3339 字符串。rpc 8 条路由 + 2 条命令内单测 + pg 1 条 `#[ignore]` live；workspace 1071 passed + 70 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.204。已知偏差：`climit` 未接；非法 Transit content 回 `internal/invalid-error-report-content`；live 未跑 |

| 阶段 B（M107） | **M107 ✅（2026-12-01）**：`get-subscription-usage`。会话鉴权、无参数；`ProfileSettingsStore::subscription_editors` 复述 `sql:get-subscription-editors`，列出当前 profile 拥有的存活团队里所有 `can_edit` 成员，回 `{editors: [{id, name, email}]}`。rpc 1 条路由（含未登录 401）+ pg 1 条 `#[ignore]` live；workspace 1072 passed + 71 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.205。已知偏差：`climit` 与组织/Nitrate 分支未接；live 未跑 |

| 阶段 B（M108） | **M108 ✅（2026-12-01）**：`create-demo-profile`。公开命令，`demo-users` flag 把关；`expires-in` 限在 5 分钟与全局删除延迟之间，`skip-onboarding`/`renderer` 写进 props。`PgDemoProfiles` 单事务插 profile（`is_demo`）、`Default` 团队、`Drafts` 项目、两组 owner 关系与默认引用，并入队 `demo-purge`（优先级 100、重试 3、`now + 延迟`）；回 `{email, password}`。rpc 5 条路由 + pg 1 条 `#[ignore]` live；workspace 1079 passed + 72 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.206。已知偏差：演示密码改用 argon2id（Clojure 用弱 PBKDF2）；live 未跑 |

| 阶段 B（M109） | **M109 ✅（2026-12-01）**：`get-subscription-warning`。会话鉴权、无参数；`admin-console` 关闭回 `null`，打开但缺 URI/共享密钥回 `nitrate-not-configured`。`NitrateHttpClient` 发 `GET <admin-console-uri>/api/subscription-warning/<profile-id>`，带 `x-shared-key`/`x-profile-id`；传输失败共 3 次后回 `nitrate-unavailable`，5xx 立即回 `nitrate-unavailable`（带 `status`），4xx/204/schema 不符回 `null`。结果 `{type?, days-from-expiry?, days-until-expiry?, expiration-date?}`，到期时间接受 ISO 与毫秒整数。rpc 6 条路由 + 命令内 7 条单测；workspace 1092 passed + 72 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.207。已知偏差：非法 JSON 回 `null`、显式 null 字段按缺省、缺共享密钥按未配置、SSRF 检查关闭；未跑真实 Nitrate |

| 阶段 B（M110） | **M110 ✅（2026-12-01）**：`get-nitrate-connectivity` 与 `get-owned-organizations-summary`。flag 关闭分别回 `null`/`[]`；打开时复用 `NitrateHttpClient` 的 `fetch`（3 次传输重试、4xx/204 空、5xx `nitrate-unavailable`）。连通性要求 `licenses` 布尔；组织列表要求 id/name/slug/team-count/member-count，可选 avatar-bg-url 与 logo-id，有 logo 时补 `custom-photo = <public-uri>/assets/by-id/<logo-id>`，坏数据回 `[]`。rpc 路由共 11 条 + 命令内 13 条单测；workspace 1103 passed + 72 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.208。已知偏差：可选字段显式 null 按缺省、非法 JSON 回空、组织列表无分页；未跑真实 Nitrate |

| 阶段 B（M111） | **M111 ✅（2026-12-01）**：`get-nitrate-activation-code-request` 与 `redeem-nitrate-activation-code`。前者读 profile 邮箱与 `api/identity`，把 `{nitrateId, publicKey, email, iat}` 编成标准 base64，以 `text/plain` 附件返回；flag 关闭或缺 identity 回 `nitrate-identity-unavailable`。后者 POST `api/activation-codes/redeem`，410/409/其它 4xx 映射成 `expired-/used-/invalid-activation-code`，成功回 `{cancel-at: instant|null}`。`response` 新增 `CommandBody::Text`/`CommandResult::text`，pg 新增 `PgNitrateProfiles`。rpc 路由 17 条 + 命令内 14 条单测 + response 1 条；workspace 1111 passed + 72 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.209。已知偏差：映射错误不带 `:cause`、缺行 profile 发 `email: null`、JSON 键序不保证；未跑真实 Nitrate |
| 阶段 B（M112） | **M112 ✅（2026-12-01）**：`check-organization-members`。参数 `organization-id` 与 `emails`；flag 关闭回 `{}`。打开时先 `assert-membership`（`api/organizations/<org>/members/<profile>`，缺 `isMember`/`organizationId` 回 `organization-does-not-exist`，非成员回 `user-doesnt-belong-organization`），再按 `sql:get-profiles-by-emails` 查未删除 profile，读 `api/organizations/<org>/members-list`，逐邮箱回布尔值；成员列表不可用时全 false。`NitrateClient` 增两条读，`NitrateProfileStore` 增 `profile_ids_by_emails`。同时清掉 Rust 1.98 的旧 pedantic lint。rpc 路由 6 条 + 命令内 3 条单测 + pg 1 条 `#[ignore]` live；workspace 1120 passed + 73 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.210。已知偏差：`::db/transaction` 未移植、未跑真实 Nitrate 与 live PG |
| 阶段 B（M113） | **M113 ✅（2026-12-01）**：`all-organization-members-in-team`。参数 `team-id`/`organization-id`；flag 关闭回 `false`。打开时先按 `teams/get-permissions` 要求 owner/admin（非成员或只读回 `insufficient-permissions`），再做组织成员校验，最后比较组织成员集合是否为 `team_profile_rel` 成员集合的子集；成员列表不可用时按空集恒为 true。新增 `NitrateTeamStore`（`team_permissions`/`team_member_ids`），`PgTeamStore` 实现，server 复用同一个团队仓储。rpc 路由 6 条 + pg 1 条 `#[ignore]` live；workspace 1126 passed + 74 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.211。已知偏差：组织 owner 读权限回退未接、未跑真实 Nitrate 与 live PG |
| 阶段 B（M114） | **M114 ✅（2026-12-01）**：`all-team-members-in-organizations`。参数 `team-id`/`organization-ids`；flag 关闭回 `{}`。打开时先要求 owner/admin，取团队成员后逐组织 `assert-membership`（任一失败整体报错），再逐个组织比较团队成员是否都在其中，回 `{org-id: bool}`；成员列表不可用时团队非空即 false。复用 `NitrateTeamStore`，无新增存储方法。rpc 路由 5 条；workspace 1131 passed + 74 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.212。已知偏差：组织成员顺序查询、未跑真实 Nitrate 与 live PG |
| 阶段 B（M115） | **M115 ✅（2026-12-01）**：`check-team-external-invitations`。参数 `team-id`/`organization-id`；flag 关闭回 `{has-external-invitations false, allows-anybody false}`。打开时先要求 owner/admin 再验组织成员，读 `api/organizations/<org>/permissions` 判断 `add-anybody-to-team`（缺省 `"anyone"`，直接回 `allows-anybody true`）；否则取未过期且去重的邀请邮箱，用 `get-profiles-by-emails` 与 `members-list` 过滤出非组织成员，回 `has-external-invitations`。新增 `organization_permissions` 与 `team_invitation_emails`。rpc 路由 6 条 + 命令内 3 条单测 + pg 1 条 `#[ignore]` live；workspace 1140 passed + 75 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.213。已知偏差：`::db/transaction` 未移植、未跑真实 Nitrate 与 live PG |
| 阶段 B（M116） | **M116 ✅（2026-12-01）**：`get-leave-organization-summary`。参数 `id`/`default-team-id`；flag 关闭回 `not-valid-teams`。打开时读组织摘要与 `sql:get-member-teams-info`，要求默认团队在请求者团队内；自有单人团队进删除候选，自有多人团队进转移，非自有多人团队进退出。再读组织成员关系与成员列表，按 `sql:get-teams-files-counts` 把有文件候选与默认团队改为脱离；转移列表批量取成员并排除请求者。新增 `organization_summary`、`created_at` 与三条团队读。rpc 路由 5 条 + 命令内 4 条单测 + pg 1 条 `#[ignore]` live；workspace 1149 passed + 76 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.214。已知偏差：`::db/transaction` 未移植、flag 关闭与 Clojure 的报错路径不完全一致、未跑真实 Nitrate 与 live PG |
| 阶段 B（M117） | **M117 ✅（2026-12-01）**：`create-team-with-invitations`。参数 `name`/可选 `features`/`emails`/`role`，封闭 schema 拒绝 `id`。清理并去重邮箱，超过 25 回 `max-invitations-by-request`；确认邀请者未静音后建团队，再复用邀请流水线写行、签令牌并入队邮件；回团队对象。新增 `TeamCreationStore` 窄接口并由 `PgTeamStore` 实现，服务器注入邀请命令。邀请路由 22 条；workspace 1153 passed + 76 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.215。已知偏差：quotes/audit/broadcast/feature 白名单未接、团队与邀请行不在同一事务、未跑真实 Nitrate 与邮件投递 |
| 阶段 B（M118） | **M118 ✅（2026-12-01）**：`remove-team-from-organization`。参数 `team-id`/`organization-id`/`organization-name`；要求团队 owner 且非默认团队，flag 关闭回 `organization-does-not-exist`；打开时校验组织成员与 `move-teams` 策略（缺省 `"always"`，否则仅 `"always"` 放行），再 POST `api/organizations/<org>/remove-team`，成功回 204。新增 `remove_team_from_organization`、POST 助手、`team_is_default` 与 `allows_move_team`。rpc 路由 7 条 + 命令内 1 条单测；workspace 1161 passed + 76 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.216。已知偏差：未发团队变更 broadcast、未跑真实 Nitrate |
| 阶段 B（M119） | **M119 ✅（2026-12-01）**：`leave-organization`。参数 `id`/`name`/`default-team-id`/`teams-to-delete`/`teams-to-leave`；flag 关闭回 `not-valid-teams`。打开时复算可删/可转/可退集合，owner 回 `organization-owner-cannot-leave`，集合不精确或转移目标不合规回 `not-valid-teams`；再 `assert-membership`，删除无文件团队（默认团队有文件则加 `[组织名] ` 前缀并清 `is_default`）、离开共享团队、脱离有文件的自有团队，最后 POST `remove-user` 回 204。新增 `remove_profile_from_organization`、`delete_team`、`leave_team`、`prefix_team_name_and_unset_default` 与 `soft_delete_team`。rpc 路由 7 条 + 命令内 4 条单测；workspace 1172 passed + 76 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.217。已知偏差：整条命令非单事务、broadcast 未接、未跑真实 Nitrate 与 live PG |
| 阶段 B（M120） | **M120 ✅（2026-12-01）**：`check-nitrate-sso`。参数可选 `team-id`/`organization-id`（至少一个）与必填 `url`；flag 关闭回 satisfied，团队不可读回 `{authorized true, reason no-team-access}`。打开时读 `api/organizations/<org>/sso` 或 `api/teams/<team>/sso`：无配置或未启用回 satisfied，活跃且 `http_session_v2.props[:sso]` 未过期也回 satisfied；缺 issuer 回 `{authorized false, redirect-uri null}`，否则 OIDC 发现 + 4 小时 state 签名 + 授权重定向。新增 `OrganizationSso`、`organization_sso`/`organization_sso_by_team`、`SsoSessionStore`（`PgSessionStore` 解 Transit JSONB）、`OidcDiscovery`/`HttpOidcDiscovery` 与 `NitrateCommands::with_sso`。rpc 路由 9 条 + 命令内 7 条单测 + pg 1 条 `#[ignore]` live；workspace 1188 passed + 77 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.218。已知偏差：未发 SSO 审计事件、发现请求无重试、`public-uri` 的 query/fragment 被丢弃、未跑真实 Nitrate/OIDC 与 live PG |
| 阶段 B（M121） | **M121 ✅（2026-12-01）**：`add-team-to-organization`。参数 `team-id`/`organization-id`；要求团队 owner 且非默认团队、请求者是目标组织成员，flag 关闭回 `organization-does-not-exist`。打开时读团队当前组织与双方权限：目标 `create-teams` 与源 `move-teams`（`never`/`myOrganizations`/`always`）决定放行；随后为组织外的团队成员建 `Personal Projects` 默认团队并 `POST add-user`，再 `POST add-team`，最后按 `new-team-members` 删除不属于组织的待处理邀请，回 204。新增 `team_organization`/`set_team_organization`/`add_profile_to_organization`、`NitrateOrganizationStore` 与 `allows_create_team`/`allows_move_team_to`。rpc 路由 10 条 + 命令内 5 条单测 + pg 1 条 `#[ignore]` live；workspace 1203 passed + 78 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.219。已知偏差：未发团队变更 broadcast 与组织 SSO 通知邮件、成员初始化按人独立事务、未跑真实 Nitrate 与 live PG |
| 阶段 B（M122） | **M122 ✅（2026-12-01）**：管理端入口 + 四条只读命令。`/api/management/methods` 的共享键门接上：显式 `admin-console-shared-key` 优先，否则由 `PENPOT_SECRET_KEY` 经 HKDF-BLAKE2b-512 派生并 base64；`admin-console` flag 关闭时不注册管理命令。命令为 `authenticate`（摘要 + theme/lang）、`get-profile-by-id`、`get-profile-by-email`（摘要，未命中 `not-found/profile-not-found`）、`get-air-gapped`（公开，`{air-gapped bool}`）。新增 `session::derive_bytes` 与 `ManagementCommands`。rpc 6 条 + session 1 条 HKDF 向量；workspace 1210 passed + 78 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.220。已知偏差：management 命名空间还剩 23 条、其余三条共享键未接、未跑 live Nitrate 与 live PG |
| 阶段 B（M123） | **M123 ✅（2026-12-01）**：管理端第二批只读命令。`get-penpot-version`（公开，版本字段由 `config::Version::parse` 拆出，取 `PENPOT_VERSION` → `version.txt` → `develop`）；`get-teams-summary`（需会话，单 id 或列表，回团队摘要与文件合计，空列表跳库）；`get-managed-profiles`（需会话）；`get-organization-member-team-counts`（公开）。新增 `ManagementStore` 四条读，由 `PgProfileStore` 实现。rpc 12 条 + config 5 条版本解析 + pg 1 条 `#[ignore]` live；workspace 1221 passed + 79 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.221。已知偏差：团队顺序不排序、`version.txt` 路径与 classpath 不同、未跑 live PG |
| 阶段 B（M124） | **M124 ✅（2026-12-01）**：管理端 `update-profile-theme`。需会话，`theme` 只收 `light`/`dark`/`system`，非法值 400，成功 204；行缺失回 `not-found/object-not-found`。同时把 `authenticate` 的缺行错误码从 `profile-not-found` 改为 `object-not-found`，与 `profile/get-profile` → `db/get-by-id` 对齐；两条 profile 查询保持各自的 `profile-not-found`。`ManagementStore` 增 `update_theme`。rpc 15 条 + pg 2 条 `#[ignore]` live；workspace 1224 passed + 80 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.222。已知偏差：`update-profile-props` 未接、单条 UPDATE 代替 `FOR UPDATE` 读后写、未跑 live PG |
| 阶段 B（M125） | **M125 ✅（2026-12-01）**：管理端 `update-profile-props`。需会话；`props` 过闭集 `schema:props-writeable` 后走主命名空间同一套锁行合并（跳过系统键与命名空间键，`nil` 删键，按序列化字节限 `profile-props-max-size`，默认 2 MiB），回过滤掉命名空间键的 props；非法键/值 400。`ManagementCommands::with_profile_settings` 注入 `PgProfileSettingsStore`。rpc 18 条；workspace 1227 passed + 80 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.223。已知偏差：未跑 live PG、400 不细分字段名 |
| 阶段 B（M126） | **M126 ✅（2026-12-01）**：管理端 `notify-user-added-to-organization`。公开命令，封闭参数 `profile-id`/`organization-id`/`role`（`role` 只校验非空、命令不用）；复用 `NitrateOrganizationStore::create_default_team` 建 `Personal Projects` 默认团队（owner 关系 + `Drafts` 项目），回 `{id}`（200，Clojure `tx-run!` 返回 `select-keys`）。`ManagementCommands::with_organization` 注入 `PgTeamStore` 与默认团队 features。rpc 21 条；workspace 1230 passed + 80 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.224。已知偏差：`quotes/check!` 配额未接、未在真实 Nitrate 回放、未跑 live PG |
| 阶段 B（M127） | **M127 ✅（2026-12-01）**：管理端 `get-remove-from-organization-summary`。需会话，封闭参数 `profile-id`/`organization-id`/`default-team-id`；抽出 `leave_state` 与主 `get-leave-organization-summary` 共用（组织摘要 → 团队成员行 → `calculate-valid-teams` → 文件感知的留队计划），回 `teams-to-delete`/`teams-to-transfer`/`teams-to-exit`/`teams-to-detach` 四个计数；默认团队不合规回 `not-valid-teams`。命令在 `NitrateCommands` 里只在 `admin-console` 打开时注册。rpc nitrate 82 条；workspace 1234 passed + 80 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.225。已知偏差：命令表按名字全局、打开 flag 时主路由也能调到；未跑真实 Nitrate 与 live PG |
| 阶段 B（M128） | **M128 ✅（2026-12-01）**：管理端非成员邀请两条命令。`exists-organization-team-invitations-for-non-members` 需会话，`team-ids`/`member-ids` 必须是 uuid 向量，按成员邮箱判定 `email_to <> ALL(邮箱)` 是否存在，回 `{exists bool}`；`delete-organization-team-invitations-for-non-members` 用同口径删除并回 204。`ManagementStore` 增 `profile_emails`/`non_member_invitation_exists`/`delete_non_member_invitations`，`PgProfileStore` 用三条 SQL 实现。rpc management 24 条；workspace 1237 passed + 80 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.226。已知偏差：未跑 live PG |
| 阶段 B（M129） | **M129 ✅（2026-12-01）**：管理端组织邀请三条命令。`get-organization-invitations` 需会话，`organization-id` 必须是 uuid；先按 Nitrate 组织摘要取团队 id，再按 `valid_until`/`created_at` 对每个邮箱取一条有效邀请，左连 `profile` 补 `name`/`profile-id`，有 `photo_id` 才回 `photo-url`。`delete-organization-invitations` 需会话，`email` 过 `clean_email` 后删组织行与摘要团队；`delete-all-organization-invitations` 公开。两条删除回 204。`NitrateInvitationStore` 由 `PgTeamStore` 用三条 SQL 实现，`created_at` 在 SQL 里转 epoch 毫秒。rpc nitrate 87 条；workspace 1242 passed + 80 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.227。已知偏差：未跑 live PG |
| 阶段 B（M130） | **M130 ✅（2026-12-01）**：`upload-organization-logo`。需会话，`content` 复用文件上传的 upload 映射且 `mtype` 只收五种图片类型，否则 400 `media-type-not-allowed`；可选 `previous-id` 先 `touch-object!`，再按内容哈希、`organization` 桶与 `organization-id` 元数据去重写入（不设 touched-at），回 `{id}`。新增 `OrganizationLogoStore`，server 用同一 storage 实现。rpc management 27 条；workspace 1245 passed + 80 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.228。已知偏差：不做解码/缩略图、SVG 原样入库、未跑 live PG |
| 阶段 B（M131） | **M131 ✅（2026-12-01）**：`get-teams-detail`。需会话，`organization-id` 必须 uuid；先取 Nitrate 组织摘要团队 id，空回 `[]`；否则查未删非默认团队的名字、创建时间、最后活动（项目/文件/非 owner 成员/邀请四路最大值）、owner 与项目/文件/成员计数，照片 id 才补 `photo-url` 与 `owner-photo-url`。`TeamDetailRow`/`NitrateTeamDetailStore` 由 `PgTeamStore` 实现，时间在 SQL 里转 epoch 毫秒。rpc nitrate 90 条；workspace 1248 passed + 80 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.229。已知偏差：未跑 live PG |
| 阶段 B（M132） | **M132 ✅（2026-12-01）**：`notify-team-change`。公开命令，`organization` 必须带非空 `name`，`organization.id` 可选且须 uuid，`is-your-penpot` 可选布尔；把 `select-keys` 后的团队与 `:type :team-organization-change` 发到团队主题，组织缺 `id` 时 `notification` 为 `dashboard.team-no-longer-belong-organization`，回 204。`NitrateCommands::with_notifier`，server 用 `ws_runtime::BusNotifier` 接同一条 bus。rpc nitrate 93 条；workspace 1251 passed + 80 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.230。已知偏差：`is-your-penpot` 缺省不补 false、未跑真实 Redis 端到端 |
| 阶段 B（M133） | **M133 ✅（2026-12-01）**：`notify-organization-deletion`。公开命令，按 Nitrate 组织摘要处理导入的 Personal Projects 团队：有活跃文件的加 `[组织名] ` 前缀并清 `is_default`，没文件的按 `deletion-delay` 软删并入队 `delete-object`（允许默认团队）；随后向组织主题发 `:organization-deleted`，带全部团队 id 与被删 id。空摘要/未配置 Nitrate 直接 204。抽出 `manage_deleted_organization_teams` 供 M134 复用。rpc nitrate 96 条；workspace 1254 passed + 80 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.231。已知偏差：逐团队写而非单事务、未跑 live PG/Redis |
| 阶段 B（M134） | **M134 ✅（2026-12-01）**：`notify-user-organizations-deletion`。需会话，`profile-id` 必须 uuid；新增 `NitrateClient::owned_organizations`（`api/users/<id>/owned-organizations`，`[:vector schema:organization-summary]`）取用户拥有的组织，逐个跑 M133 的删除计划并各自发 `:organization-deleted`；空列表/未配置 Nitrate 回 204。单条摘要解析抽成 `parse_organization_summary_value` 与数组入口共用。rpc nitrate 99 条 + lib 1 条；workspace 1258 passed + 80 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.232。已知偏差：顺序执行、未跑真实 Nitrate/PG/Redis |
| 阶段 B（M135） | **M135 ✅（2026-12-01）**：`invite-to-organization`。需会话；`organization.id` 只用于查 Nitrate 摘要，owner 不符/摘要缺失/未配置都回 `object-not-found`；品牌（名称、logo、头像底色、SSO 提示）只用摘要，请求里的组织字段不参与渲染。新增 `NitrateOrganizationInviteStore` 与 PG 实现：按 `(org_id, email_to, team_id IS NULL)` upsert 组织邀请行（角色 `editor`、100 年），5 分钟内重复只刷新，邮件任务与行同事务排队 `sendmail`。邀请令牌 `iss=team-invitation` 带组织 id/名称，附 30 天身份令牌。`mailer` 新增 `invite-to-organization` 渲染并补 `{% else %}`。rpc nitrate 103 条 + mailer 5 条 + 单测 2 条 + pg live 1 条；workspace 1268 passed + 81 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.233。已知偏差：邮箱验证关闭的直入组织捷径、审计事件未接、未跑真实 Nitrate/PG/Redis |
| 阶段 B（M136） | **M136 ✅（2026-12-01）**：`remove-from-organization`。需会话；按 Nitrate 摘要团队与 `calculate_valid_teams` 得到待删/待移交/待退出，移交组用新增 `NitrateReassignStore::reassign_target`（管理员优先、其次最早非 owner 成员）选接手人，缺人回 `nobody-to-reassign-team`。`leave-organization` 的执行段抽成 `run_leave_plan` 共用：删团队、退出、默认团队前缀或删除、detach 与 Nitrate 移除；本命令跳过成员侧校验，`deleted-by-role = organization-owner`，零 actor 视为系统传 null，最后发 `:user-organization-change`。rpc nitrate 106 条；workspace 1271 passed + 81 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.234。已知偏差：PG `sql:get-reassign-to` 未跑 live PG、审计事件未接 |
| 阶段 B（M137） | **M137 ✅（2026-12-01）**：`send-renewal-email`。公开命令；金额按 `$%.2f` 格式化，`user-name` 为 null 时读 `profile.fullname`、显式字符串只 trim，组织列表只取 `name`。`mailer` 新增 `renewal-notice` 渲染，模板引擎补 `{% for %}` 单块展开、`|empty?` 过滤，`{% if %}` 改走完整表达式求值。新增 `NitrateRenewalStore` 与 PG 实现（姓名读、`sendmail` 事务写入），server 接 `PgTeamStore`。rpc nitrate 109 条 + mailer 4 条；workspace 1278 passed + 81 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.235。已知偏差：组织头像未参与渲染、审计未接、未跑真实 SMTP/PG |
| 阶段 B（M138） | **M138 ✅（2026-12-01）**：`check-organization-sso`。公开命令；`organization-id` 必填，`active`/`provider`/`client-id`/`client-secret`/`issuer` 可选。issuer 先过 http(s)/host/IP literal 检查；`OidcDiscovery::validate_organization_sso` 做发现、构造回调 URI，并以固定假 auth code POST token endpoint，只有 JSON `invalid_grant` 回 `{valid true}`，其余失败回 false。`HttpOidcDiscovery::discover` 同时读取 authorization/token endpoint，`UnavailableOidc` 固定 false。rpc nitrate 112 条 + lib 3 条；workspace 1284 passed + 81 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.236。已知偏差：域名解析后的完整 SSRF 检查交给 HTTP transport；未跑真实 OIDC provider |
| 阶段 B（M139） | **M139 ✅（2026-12-01）**：`notify-organization-sso-change`。公开命令；`organization-id` 必填 uuid，`updated-props` 与 `announce-activation` 必填布尔。`updated-props` 为 true 时清该组织的 SSO 会话（`~:sso`/`~u<uuid>`），随后总是向组织主题发布 `:organization-change-sso` 并回 204。`announce-activation` 为 true 时读 Nitrate 摘要与成员 id，收集成员及组织/团队待处理邀请邮箱，按小写去重保留首个写法，跳过 muted、bounce 或 complaint 超阈值的 profile，逐个排队 `organization-setup-sso` 邮件。新增 `NitrateSsoChangeStore`（`PgTeamStore` 实现）与 `SsoSessionStore::clear_organization_sso_sessions`；`mailer` 新增同模板渲染。rpc nitrate 115 条 + mailer 60 条；workspace 1289 passed + 81 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.237。已知偏差：未跑真实 Redis/PG/SMTP；逐封邮件独立事务，Clojure 整个收件人流水线共用一个事务 |
| 阶段 B（M140） | **M140 ✅（2026-12-01）**：`bulk-create-profiles`。公开命令；`password` 非空且不超 500 个 UTF-16 单位，`emails` 为地址向量。旗标 `admin-console-bulk-create-profiles` 关闭时回 400 `bulk-create-profiles-not-allowed`；开启后按顺序 `clean_email`，已有或本批先前刚建的地址记入 `skipped`，其余写为 active 账号并记入 `created`。密码只派生一次并共用；`fullname` 取 `@` 前本地部分；props 为 `{:onboarding-viewed true}` 合并 `create-profile` 默认值；不发验证邮件。新增 `NitrateBulkCreateStore`，由 `PgRegistrationStore` 复用注册事务实现，server 按旗标接线。rpc nitrate 118 条；workspace 1292 passed + 81 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.238。已知偏差：逐账号独立事务（Clojure 整个循环共用一个事务）；未跑真实 PG；`release-notes-viewed` 沿用 `0.0` |
| 阶段 B（M141） | **M141 ✅（2026-12-01）**：`upload-tempfile`。管理端命令，需会话；`content` 类型须在五种图片加 PDF/ZIP 的集合内，否则回 `media-type-not-allowed`。新增 `TempfileStore`，server 用 `StorageFileBlobs` 写入 `tempfile` 桶：`touched-at` 为当前时间加 10 分钟、`deduplicate? false`、元数据带上传者；回 `{id, uri}`，`uri` 为 `public-uri` 拼 `/assets/by-id/<id>`。rpc management 30 条；workspace 1295 passed + 81 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.239。已知偏差：webhook 与审计未接；未跑真实 PG/S3 |
| 阶段 B（M142） | **M142 ✅（2026-12-01）**：`create-team-access-request`。需会话，`team-id` 或 `file-id` 至少给一个；请求人 muted 回 `member-is-muted`，owner 邮箱 bounce/complaint 回 `restriction`，24 小时内有效请求回 `request-already-sent`。按 file/default/viewer 选四个模板之一（新增 `urlescape` 过滤器），请求与邮件任务同事务写入，请求有效 24 小时、自动加入有效 7 天。`PgInvitationStore` 实现 `TeamAccessStore`。rpc invitations 27 条 + mailer 63 条；workspace 1303 passed + 81 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.240。已知偏差：webhook 与审计未接；未跑真实 PG |
| 阶段 B（M143） | **M143 ✅（2026-12-01）**：`create-font-variant`。需团队编辑权限，`font-id` 已有别队变体时回 not-found；校验字族、字重（十档）与字形，`uploads` 为 `{mtype: session-id}`。逐段复用 chunked-upload 的会话列表与对象读取，mtype 限四种字体格式、默认 30 MiB；资产写入 `team-font-variant` 桶后插 `team_font_variant` 行并回整行。rpc fonts 21 条；workspace 1306 passed + 81 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.241。已知偏差：媒体服务的缺格式转换、配额、审计/webhook 未接；`font-max-file-size` 走默认值 |
| 阶段 B（M144） | **M144 ✅（2026-12-01）**：`crates/ldap`。明文、LDAPS 与 StartTLS 三种连接，证书走系统 trust store；自写最小 BER 编解码覆盖 bind/search/extended，过滤支持 RFC 4515 的 `&`、`|`、`!`、`=`、`=*` 子集并转义值。先服务账号 bind，再按邮箱检索（sizeLimit 1），最后以条目 DN 与用户密码 bind。4 条测试；workspace 1310 passed + 81 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.242。已知偏差：`login-with-ldap` 命令与自动建号未接；属性 option、分页、referral、SASL 未做 |
| 阶段 B（M145） | **M145 ✅（2026-12-01）**：`login-with-ldap`。11 个 `ldap-*` 键解码；provider 只在 flag 打开且 host 与 bind 凭证齐全时建立，否则 `ldap-not-initialized`。先按输入邮箱做锁定门，目录拒绝记失败并可按阈值回 `account-locked`，应答缺属性回 `wrong-ldap-response`；认证通过后按目录邮箱取或走注册事务建 `auth-backend = ldap` 的激活资料（默认团队与 `Drafts` 同事务、`create-profile` 默认 props），再复用密码登录的会话应答。rpc `ldap_login` 6 条；workspace 1316 passed + 81 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.243。已知偏差：属性 option/分页/referral/SASL 未做；`wrong-ldap-response` 不带 explain；邀请 token 不重签 |
| 阶段 B（M146） | **M146 ✅（2026-12-01）**：`crates/binfile` 的 JSON 编码器。关键字键转 lowerCamelCase、字符串键原样；关键字/符号值去标记；UUID 与 instant 转字符串；集合与向量转数组；二进制转 base64；`PathData` 转段数组。非有限浮点、未知 tag 与非标量键报错。9 条单测；记录见 `rewrite.md` §7.244。已知偏差：BigDecimal 走 JSON 数字可能丢尾随零；未与真实产物逐字节比对 |
| 阶段 B（M147） | **M147 ✅（2026-12-01）**：`crates/binfile::layout`。按 v3 路径产出 `files/<id>.json`、页面（去 `objects` 补 `index`）、图形（补 `page-id`）、组件、颜色（去 `file-id`、空 `path` 删除）、字体排版与 tokens，以及 `manifest.json`（文件表、relations、externalLibraries）；detach 去掉指向别的文件的颜色/组件/文本引用并删 `:libraries`。布局 6 条 + 编码 9 条；`cargo test -p binfile` 15 passed；clippy 干净；记录见 `rewrite.md` §7.245。已知偏差：媒体二进制/对象存储/缩略图/`tokens-status` 未接；tokens-lib 暂按原样写 |
| 阶段 B（M148） | **M148 ✅（2026-12-01）**：`export-binfile` 接进 RPC。参数 `file-id`、可选 `type`/`include-libraries`/`embed-assets`；先验登录与读权限，realize 数据后按 v3 布局生成条目与 `manifest.json`，stored ZIP 写 `tempfile` 桶（`application/zip`、不去重、一小时），回 SSE `end` 给 `/assets/by-id/<id>`。只放行 `detach-libraries`，媒体引用暂拒。rpc `binfile` 4 条；workspace 1335 passed + 81 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.246。已知偏差：媒体/缩略图/`objects/`/`tokens-status`/DTCG tokens 与三种库模式未做 |
| 阶段 B（M149） | **M149 ✅（2026-12-01）**：binfile 媒体与对象。`collect-used-media` 的 id 取媒体行写 `files/<id>/media/`；有效缩略图按 `<file>/<page>/<frame>/<tag>` 写文档；媒体与缩略图的 storage 对象写 `objects/<id>.json` 与 `objects/<id><ext>`，扩展名按 MIME 表映射，缺对象回 `internal/binfile-storage-object`。binfile 20 条单测；rpc `binfile` 5 条；fmt/clippy 全绿；记录见 `rewrite.md` §7.247。已知偏差：DTCG tokens/`tokens-status` 与三种库模式未做；缩略图 id 的 file 段未校验 |
| 阶段 B（M150） | **M150 ✅（2026-12-01）**：库导出模式。`include-libraries` 递归展开库文件、多文件出条目并在 manifest 写直接库关系；`link-later` 只导出请求文件，`externalLibraries` 带 id/name/slug 与 `usedBy`，slug 按 `bfc/slugify-name` 规则。`merge-libraries` 与 `embed-assets` 仍回 `export-type-not-implemented`。binfile 21 条；rpc `binfile` 7 条；fmt/clippy 全绿；记录见 `rewrite.md` §7.248。已知偏差：DTCG tokens/`tokens-status` 未接；只写直接库边 |
| 阶段 B（M151） | **M151 ✅（2026-12-01）**：binfile ZIP 读取器。`crates/binfile::archive` 解析 EOCD、central directory 与 local header，支持 stored 与 deflate，校验 CRC-32、解压后大小与名称一致性；拒绝 ZIP64、加密、未知压缩、重复名与路径穿越（绝对路径、盘符、反斜杠、`.`/`..`）。限额默认 100MiB/单条二进制、20MiB/单条 JSON、200MiB/JSON 累计、500,000 条。binfile 33 条单测；fmt/clippy 全绿；记录见 `rewrite.md` §7.249。已知偏差：ZIP64 未做；目录条目被拒；整包读入内存；索引与导入器未接 |
| 阶段 B（M152） | **M152 ✅（2026-12-01）**：v3 归档索引。`crates/binfile::index` 按 `v3.clj/index-entry-name` 单遍分类 objects、tokens、tokens-status、thumbnails、pages、shapes 与 media/colors/components/typographies；`.json` 后缀字面匹配，未知路径忽略。`ArchiveIndex` 用 `Uuid` 作 file/page 键，BTreeMap 保序，重复 tokens 文档保留向量。binfile 38 条单测；fmt/clippy 全绿；记录见 `rewrite.md` §7.250。已知偏差：大小写不归一；索引只存路径；导入器未接 |
| 阶段 B（M153） | **M153 ✅（2026-12-01）**：manifest 解码。`crates/binfile::manifest` 解 `version`/`type`/`referer`/`generatedBy`/`files`/`relations`/`externalLibraries`，camelCase 与 kebab-case 都收，未知键忽略；`validate_for_import` 只放行 `penpot/export-files` 与 version 1。binfile 45 条单测；fmt/clippy 全绿；记录见 `rewrite.md` §7.251。已知偏差：features 未对表；重复 file id 不报错 |
| 阶段 B（M154） | **M154 ✅（2026-12-01）**：导入预检。`crates/binfile::import` 从归档生成 `ImportPlan`：校验 manifest 与每个 `files/<id>.json`，带出页面、颜色、组件、字体排版、tokens、tokens-status、plugin-data；解析媒体与缩略图文档，路径不一致时跳过；媒体引用去重后要求 `objects/<id>.json` 与按 contentType 拼出的二进制，metadata 的 id 与 size 必须匹配。binfile 52 条单测；fmt/clippy 全绿；记录见 `rewrite.md` §7.252。已知偏差：features 未对表；对象 hash 未验；完整 schema 解码未做 |
| 阶段 B（M155） | **M155 ✅（2026-12-01）**：文件文档解码。`crates/binfile::document::FileDoc` 解 id/name/revn/createdAt/modifiedAt/vern/version/features/options/tokensSource，camelCase 与 kebab-case 都收；revn 缺省 1，时间缺省导入时间戳，null 视为缺省；instant 接受 RFC 3339 与整数毫秒。binfile 57 条单测；fmt/clippy 全绿；记录见 `rewrite.md` §7.253。已知偏差：options 保留 JSON；vern 钳 i32；页面/图形文档未解 |
| 阶段 B（M156） | **M156 ✅（2026-12-01）**：页面文档解码。`crates/binfile::document::PageDoc` 解 id/name/index，其余字段放 `fields`，按 Clojure 口径剥离 id/name/index/objects/options；index 缺省 0。binfile 59 条单测；fmt/clippy 全绿；记录见 `rewrite.md` §7.254。已知偏差：fields 仍是 camelCase JSON；图形文档未解 |
| 阶段 B（M157） | **M157 ✅（2026-12-01）**：图形文档解码。`crates/binfile::shape::ShapeDoc` 解 id/type/pageId，其余字段放 `fields`；`json::kebabize` 按 `read-kebab-key` 把嵌套键转 kebab-case，`svg-attrs` 内部保持 camelCase；按 `cleaner.clj` 做 bool content 覆盖、阴影颜色 `id`/`file-id` → `ref-id`/`ref-file`、非法阴影 id 删除与旧 flex 方向映射。binfile 68 条单测；workspace 1391 passed + 81 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.255。已知偏差：`fix-root-shape` 的 setup-shape 未做；svg-attrs 未做 attrs->props 过滤；schema 校验未做 |
| 阶段 B（M158） | **M158 ✅（2026-12-01）**：文件数据组装。`crates/binfile::assemble` 提供 `ImportedFile`/`ImportedPage` 与 `assemble_file`/`assemble_import`：页面按 index 排序并剥离 index，形状按页归入 objects，id 与路径不一致的页面/图形/集合文档跳过；组件内嵌 objects 跑图形清理；tokens、tokens-status 与 plugin-data 保留为可选 JSON，键统一 kebab-case。binfile 72 条单测；workspace 1395 passed + 81 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.256。已知偏差：tokens-status 的 names->ids 未做；setup-shape 未做；无 schema 校验 |
| 阶段 B（M159） | **M159 ✅（2026-12-01）**：导入对象校验与 id 映射。`StorageObjectPlan` 带 metadata 声明的 `hash`，`read_object` 按 `blake2b:<hex>` 核对二进制，不一致回 `ObjectHashMismatch`；`object_remap` 把归档对象 id 映射到上传后的 id，缺项回 `MissingStoredObject`。binfile 74 条单测；workspace 1397 passed + 81 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.257。已知偏差：上传与去重由 storage 层执行；元数据无 hash 时跳过比对 |
| 阶段 B（M160） | **M160 ✅（2026-12-01）**：媒体与缩略图行计划。`crates/binfile::rows` 的 `media_rows` 用映射后的 id 产出 file_media_object 行（name/width/height/mtype，created-at 缺省导入时间戳）；`thumbnail_rows` 产出 `<file>/<page>/<frame>/<tag>` 形式的 object-id 并映射 media-id。binfile 78 条单测；workspace 1401 passed + 81 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.258。已知偏差：只出计划不写库；is-local 由插入层补；缩略图冲突策略未接 |

| 阶段 B（M161） | **M161 ✅（2026-12-01）**：归档 JSON 回转 transit。`crates/binfile::typed` 的 `value_from_json`/`svg_attrs_from_json` 把对象键转 kebab-case 关键字、`svg-attrs` 内保持 camelCase；`KEYWORD_VALUE_KEYS` 枚举字符串转关键字，`*-at` 的 RFC 3339 转 instant，UUID 字符串转 uuid，`touched` 转关键字集合。binfile 82 条单测；workspace 1405 passed + 81 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.259。已知偏差：未接 malli 校验；UUID 形状的普通字符串会被误判；集合只还原 `touched` |

| 阶段 B（M162） | **M162 ✅（2026-12-01）**：文件数据值组装。`crates/binfile::assemble::file_data` 产出 `pages`/`pages-index`、uuid 键的 colors/typographies/components（空为 nil）、可选 tokens-lib/tokens-status/plugin-data；页面带 id/name/字段/objects，图形带 id/type/page-id。`typed` 补 plugin-data 内层字符串键与 UUID 映射键。binfile 88 条单测（含真实归档 fixture）；workspace 1411 passed + 81 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.260。已知偏差：tokens-lib 暂存 DTCG JSON 而非 `penpot/tokens-lib/v1.4`；tokens-status 名字→id 未解；无 schema 校验 |

| 阶段 B（M163） | **M163 ✅（2026-12-01）**：导入文件落库计划。`crates/binfile::stored` 的 `StoredFile`/`stored_file` 产出 manifest 文件名、revn/vern/version/features/is-shared/has-media-trimmed、导入时间戳、非 overwrite 时 `ignore-sync-until`（+5s）与 generated-by/referer；`file.data` 去顶层 nil 并注入新 id、解码 options 与重映射 tokens-source。`FileDoc` 增三个字段解析。binfile 91 条单测；workspace 1414 passed + 81 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.261。已知偏差：migrations 未入计划；运行时 feature 并集留给命令层；objects-map/pointer-map 与 fdata 编码未接 |

| 阶段 B（M164） | **M164 ✅（2026-12-01）**：导入写计划。`crates/binfile::write` 的 `plan_write` 按 archive 顺序组装文件，用 `file_ids` 映射目标文件 id 并重映射 tokens-source；media/thumbnail 行改用目标文件 id（`rows` 两函数增 `file_id` 参数）；relations 两端都可映射才保留；存储对象原样带出待上传。binfile 95 条单测；workspace 1418 passed + 81 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.262。已知偏差：上传顺序与事务边界由适配层执行；fdata 编码、objects-map/pointer-map 与迁移未做 |

| 阶段 B（M165） | **M165 ✅（2026-12-01）**：导入事务。`crates/pg::binfile_import` 锁活项目后按 archive 顺序写 `file`、`file_data`、媒体行、对象缩略图与库关系并 touch 项目；`file_data` 用 `fdata::encode` 产 v4 blob，metadata 只留 generated-by/referer，后端固定 db；重复文件 id 回 `object-not-found`；不写 `file_profile_rel`。rpc 新增 `BinfileImportStore` 与 `BinfileImportSessions` 接口。pg 单测 3 条 + live 1 条 `#[ignore]`；`cargo check -p pg --offline --locked` 通过；记录见 `rewrite.md` §7.263。已知偏差：file_data 后端固定 db、migrations 与 overwrite 未接 |

| 阶段 B（M166） | **M166 ✅（2026-12-01）**：`import-binfile`。`commands/binfile_import` 支持 multipart 与 upload-id；先查项目编辑权限再读 archive，ZIP 魔数判 v3、v1 回 `unsupported-version`；`read_archive`→`plan_import`→`SUPPORTED_FEATURES`→对象上传→`plan_write`→feature 并集→`write_import`，成功回 SSE progress/end。`StorageFileBlobs` 实现 `BinfileImportStorage`；导入限制读四个 `binfile-import-*` 键。rpc binfile 15 条（新增 8 条）、config 表对齐 9 条、workspace 1430 passed + 82 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.264。已知偏差：外部库 resolution 为空、upload-id 会话未消费、file_data 固定 db 后端、progress 为一次回放 |

| 阶段 B（M167） | **M167 ✅（2026-12-01）**：`clone-template`。新增 `commands/clone_template` 与 `TemplateSource`；先查项目编辑权限，未知项目回 `object-not-found`，未知模板回 `template-not-found`，v1 回 `unsupported-version`。M166 的归档流水线抽成 `binfile_import::run_import` 供两条命令共用。server 的 `BuiltinTemplateSource` 先读 `builtin-templates/<id>`，缺文件再按 onboarding 的 `:file-uri` 下载；整包上限取 `binfile-import-max-binary-entry-size`。`audit-log` 打开时逐文件写 `create-file`。rpc binfile 19 条（新增 4 条）、workspace 1434 passed + 82 ignored；fmt/clippy 全绿；记录见 `rewrite.md` §7.265。已知偏差：v1 未移植、审计 context 只带 request-id、无 telemetry 镜像行 |

| 阶段 B（M168） | **M168 ✅（2026-12-02）**：页面变更处理器。新增 `crates/changes`（`process_changes` / `process_changes_at`），覆盖 comment-thread-position、guide/flow/default-grid、page 增删改移、plugin-data 与 color/media/typography 集合；未移植类型回 `validation/invalid-change`。`add-page` 空页与 `create-file` 共用 `changes::make_empty_page`；`mov-page` 复刻 `d/insert-at-index` 的 split-at 语义；`set-plugin-data` 保留空 namespace；颜色/字体写 `:modified-at`。config 补 `NO_TEAM_INHERITABLE_FEATURES`。changes 13 条新测试；记录见 `rewrite.md` §7.266。已知偏差：shape 族仍回 `invalid-change`，未与 Clojure 做字节 diff |

| 阶段 B（M169） | **M169 ✅（2026-12-02）**：`:add-obj` 与 `:del-obj`。容器按 page-id / component-id 路由；`ctst/add-shape` 的 parent/frame 回退 root、index 插入、重复 id 幂等、copy 父级清 `remote-synced`；`ctst/delete-shape` 递归删子孙并清理父级 `:shapes`，未知 id 静默。changes 18 条（新增 5 条）；记录见 `rewrite.md` §7.267。已知偏差：`:mod-obj` 等其余 shape 变更未移植 |

| 阶段 B（M170） | **M170 ✅（2026-12-02）**：`:mod-obj`。operations 覆盖 `set`/`assign`/`set-touched`/`set-remote-synced`，未知操作回 `operation-not-implemented`。`ctn/set-shape-attr` 的同步组表、几何 1px 与数值 0.001 容差、copy 的 `:touched`/`remote-synced` 规则、文本 content diff 与 applied-tokens 分组均已移植。changes 25 条（新增 7 条）；记录见 `rewrite.md` §7.268。已知偏差：`::touched` metadata 第二遍未移植、token 键用前后并集代替白名单 |

| 阶段 B（M171） | **M171 ✅（2026-12-02）**：`:mov-objects`。先算子孙集拒绝自嵌套、按 `:component-id` 交集拒绝组件嵌套环、copy 父级在非 `allow-altering-copies`/`syncing` 时拒绝；`after-shape` 优先于 `:index`，落位走 split-at 语义；改 `:parent-id`、清旧父 `:shapes`、递归刷新 `:frame-id`（被移 frame 的子孙不动）。changes 29 条（新增 4 条）；记录见 `rewrite.md` §7.269。已知偏差：`:reg-objects`/`:reorder-children`/`:fix-obj` 未移植 |

| 阶段 B（M172） | **M172 ✅（2026-12-02）**：`:reorder-children` 与 `:fix-obj`。前者保留 `-1` 排序规则，未列出的子项排前面，组件 copy 默认拒绝结构变更；后者清理不存在的子 id，未知 `:fix` 回 `internal/fix-not-implemented`。changes 33 条；记录见 `rewrite.md` §7.270。已知偏差：`:reg-objects` 未移植 |

| 阶段 B（M173） | **M173 ✅（2026-12-02）**：`pg::PgFileUpdateStore`。事务内 `FOR UPDATE` 锁文件行并复查 `revn`/`vern`；解码主 blob、应用 changes、浅层去 nil、v4 fdata 回写，写 `file_change`、项目时间、`file` 与 `file_data`，并解码 lagged changes。pg 50 条单测；记录见 `rewrite.md` §7.270。已知偏差：写路径固定 `db` 后端 |

| 阶段 B（M174） | **M174 ✅（2026-12-02）**：`update-file` 接线。编辑权限、feature 检查、`vern`/`revn` 冲突与 `changes-with-metadata` 展平；应答只回提交前 `{revn}`。提交后发 `:file-change`，共享文件含库变更时另发 `:library-change` 到团队 topic。rpc 8 条新测；workspace 1478 passed + 82 ignored；记录见 `rewrite.md` §7.270。已知偏差：文件迁移、完整校验、自动 snapshot、媒体引用修复、审计/webhook/climit 未接 |

| 阶段 B（M175） | **M175 ✅（2026-12-02）**：组件变更族。`add/mod/del/restore/purge-component` 全部接入；删除默认复制主实例与子孙并按 `delta` 移动，`skip-undelete?` 直接移除，恢复清 `:objects`/`:deleted` 并更新主实例页与变体引用。changes 37 条测试；workspace 1482 passed + 82 ignored；记录见 `rewrite.md` §7.271。已知偏差：`:reg-objects` 与 token 变更族未移植 |

| 阶段 B（M176） | **M176 ✅（2026-12-02）**：token 数据变更族。`:set-tokens-lib` 整库替换；`:set-token`/`:set-token-set`/`:set-token-theme` 在 attrs 缺失时删除，新增走构造器，更新按参考合并并保持重命名位置；`:set-tokens-status`、`:set-base-font-size`、`:set-tokens-source` 接入；缺库时建空库。changes 47 条测试；workspace 1492 passed + 82 ignored；记录见 `rewrite.md` §7.272。已知偏差：集合路径变更与 `:reg-objects` 未移植 |

| 阶段 B（M177） | **M177 ✅（2026-12-02）**：token 集合路径变更。组改名、单集合移动与整组移动接入，按旧前缀重写后代集合名并同步主题引用，同路径移动走保序重排。changes 51 条测试；workspace 1496 passed + 82 ignored；记录见 `rewrite.md` §7.273。已知偏差：`:reg-objects` 与 `update-file` 迁移/snapshot/媒体引用/审计与 storage 写后端未接 |

| 阶段 B（M178） | **M178 ✅（2026-12-02）**：对象重组。`:reg-objects` 收集 shape 与父级链，只刷新 `:group`/`:bool`，子级先于父级；普通组复刻 `update-group-selrect`，蒙版组复制首个子对象几何，空组不动；页面与组件容器均支持。changes 56 条测试；workspace 1501 passed + 82 ignored；记录见 `rewrite.md` §7.274。已知偏差：布尔组只重算包围盒，`:content` 不重算 |

| 阶段 B（M179） | **M179 ✅（2026-12-02）**：`update-file` 自动快照。`AutoSnapshotPolicy` 按 `auto-file-snapshot` flag、`revn % every` 与 `modified_at` 超时判定；命中时同一事务内、主变更行之前写 `file_change`（`internal/snapshot/<旧 revn>`、`created_by = system`）与 `file_data` 快照行，内容是变更前数据。config 接 `auto-file-snapshot-every`（5）与 `-timeout`（3h）。rpc 7 条 + pg 2 条新测；workspace 1510 passed + 82 ignored；记录见 `rewrite.md` §7.275。已知偏差：删除延迟取全局 `deletion-delay`、快照固定 `db` 后端、`migrations` 为空数组 |

| 阶段 B（M180） | **M180 ✅（2026-12-02）**：更新时媒体引用修复。`changes::media_refs` 从 `:add-obj` 收集五类媒体槽位与文本 content 引用；`PgFileUpdateStore` 在变更应用后查属于别的文件的 `file_media_object`，按新 id 与当前 `file_id` 复制，再 postwalk 改写形状。changes 62 条测试；workspace 1516 passed + 82 ignored；记录见 `rewrite.md` §7.276。已知偏差：组件 add-obj 只复制行、不改写形状，与参考实现一致 |

| 阶段 B（M181） | **M181 ✅（2026-12-02）**：`update-file` 的 storage 写后端。`rpc::file_update::FileDataWriter` 上传编码后的主 blob；`PgFileUpdateStore` 按 `file-data-backend` 选 `Db`/`Storage`，storage 行写 `backend = 'storage'`、`data = NULL` 与 `storage-ref-id`，db 行清旧引用。config 接该键（默认 `db`），server 用 `StorageFileBlobs` 写 `file-data` 桶。pg `file_update` 6 条测试；workspace 1517 passed + 82 ignored；记录见 `rewrite.md` §7.277。已知偏差：真实对象存储未跑、上传在事务外可能留下待 GC 对象、`legacy-db` 写仍按 `db` 行、快照仍写 `db` |

| 阶段 B（M182） | **M182 ✅（2026-12-02）**：自动快照的团队订阅保留期。锁文件时按团队 owner 的 `profile.props['~:subscription']` 取 `type`/`status`；`unlimited` 写 30 天，`enterprise`/`nitrate` 写 90 天，`canceled`/`unpaid` 或未知类型回全局 `deletion-delay`。pg `file_update` 8 条测试；workspace 1519 passed + 82 ignored；记录见 `rewrite.md` §7.278。已知偏差：相关子查询未跑真实 PG，缺 owner 时回全局值 |

| 阶段 B（M183） | **M183 ✅（2026-12-02）**：新建文件的迁移登记。`AVAILABLE_MIGRATIONS` 抄录 v67 的 86 个名字，`NewFile` 与 create-file 应答共用；PG 在插文件行后批量写 `file_migration` 并忽略冲突。新增 CLJC 源码对齐测试；workspace 1520 passed + 82 ignored；记录见 `rewrite.md` §7.279。已知偏差：迁移变换本身仍未移植、快照应答的 `migrations` 仍为空集、插入未跑真实 PG |

| 阶段 B（M184） | **M184 ✅（2026-12-02）**：文件迁移读取。`FileBundleRow` 从 `file_migration` 聚合迁移名；`get-file` 返回 `version` 与 `migrations`，查看器信封也带迁移集合。`get-file` 用例断言 v67 与最后一项迁移；workspace 1520 passed + 82 ignored；记录见 `rewrite.md` §7.280。已知偏差：摘要/统计不返回迁移、ETag 仍用固定标记、聚合未跑真实 PG |

| 阶段 B（M185） | **M185 ✅（2026-12-02）**：快照迁移。手动与自动快照写创建时的迁移集合；快照预览返回 `migrations`；恢复在同一事务里替换 `file_migration`，NULL 快照回退到 `legacy-*` 子集。pg 新增回退单测，rpc 快照相关 26 条通过；workspace 1521 passed + 82 ignored；记录见 `rewrite.md` §7.281。已知偏差：相关 SQL 未跑真实 PG，未回填旧快照数据 |

| 阶段 B（M194） | **M194 ✅（2026-12-02）**：文本树与几何迁移。`legacy-38` 把字符串渐变类型转关键字（含文本 content 与 position-data），`legacy-41` 从 selrect 回填缺失几何并跳过 path/bool，`0021-fix-shape-svg-attrs` 转 React prop 名并登记 `fdata/shape-data-type`，`0028` 钳制约束值并按 UTF-16 截断变体属性。`MigrationOutcome` 带 `features`，PG 并入自动快照、`file_change` 与 `file.features`。`file_migrations` 38 条 + pg `file_update` 10 条通过；记录见 `rewrite.md` §7.290。已实现 27/86 条迁移，已知偏差：svg 属性白名单过滤未做 |

| 阶段 B（M195） | **M195 ✅（2026-12-02）**：文本、tokens 与形状迁移。新增 `legacy-26`（补单位矩阵）、`legacy-32`（svg 属性转换与 feature）、`0011`（补 `:content-group` touched 标记）、`0025`（修复四层文本树）、`0026`（svg-raw 子 id 转 UUID）、`0023`（去掉主题里不存在的 token set 名）。`file_migrations` 44 条通过；记录见 `rewrite.md` §7.291。已实现 33/86 条迁移，已知偏差：主题缺少 `:sets` 时不补空集 |

| 阶段 B（M196） | **M196 ✅（2026-12-02）**：附件、touched 与旧文本填充迁移。新增 `legacy-53`（复用单位矩阵）、`legacy-59`（touched 字符串转关键字）、`legacy-65`（plugin-data 去 nil）、`legacy-66`（`rx` 复制到 r1–r4）、`legacy-67`（shadow 反转）、`0006`（旧文本扁平 fill 收进 `:fills`）。`file_migrations` 50 条通过；记录见 `rewrite.md` §7.292。已实现 39/86 条迁移，已知偏差：`0006` 在无填充时不补 nil `:fills` |

| 阶段 B（M197） | **M197 ✅（2026-12-02）**：描边填充清洗与阴影颜色。新增 `0013-clear-invalid-strokes-and-fills`（白名单、嵌套 fill 展开、文本 content/position-data 同步清洗）、`0015-clean-shadow-color`（颜色键收敛、`:id`/`:file-id` 转引用并过滤无效阴影）、`legacy-54`（阴影颜色去 nil）、`0015-fix-text-attrs-blank-strings`（空白字体属性回默认）。`file_migrations` 54 条通过；记录见 `rewrite.md` §7.293。已实现 43/86 条迁移，已知偏差：手写检查替代 malli json 解码 |

| 阶段 B（M198） | **M198 ✅（2026-12-02）**：组 token、库颜色与组件对象。新增 `0001`（组去 applied-tokens）、`0008`（库颜色白名单与 nil opacity）、`0009`（删无效库颜色）、`0018`（按删除标记增删组件 `:objects`）。`file_migrations` 58 条通过；记录见 `rewrite.md` §7.294。已实现 47/86 条迁移，已知偏差：库颜色 name/path 用非空字符串近似 `::sm/text` |

| 阶段 B（M199） | **M199 ✅（2026-12-02）**：路径内容与位置数据。新增 `0003-convert-path-content-v2`（旧 segment 向量按 28 字节格式打包为 `PathData`，空 content 补空路径，已有 `PathData` 保持不变，并登记 `fdata/path-data`）与 `0012-fix-position-data`（按 schema JSON transformer 解码文本 position-data 的数字、UUID、布尔值和渐变类型，覆盖 fill、stop、image 与 transform）。`file_migrations` 61 条通过，rpc 全量、fmt 与 clippy 通过；记录见 `rewrite.md` §7.295。已实现 49/86 条迁移，已知偏差：非法路径 segment 会失败，位置数据仍按当前字段手写转换 |

| 阶段 B（M200） | **M200 ✅（2026-12-02）**：交互与根图形迁移。`0002-clean-shape-interactions` 解码 action/event/overlay 枚举、UUID、布尔值、point 与动画，过滤无效项；`0003-fix-root-shape` 重建零 id 根图形的 parent/frame、selrect、points、矩阵、最小属性与 proportions，并对顶层 data 去 nil。`file_migrations` 63 条通过，rpc 全量、fmt 与 clippy 通过；记录见 `rewrite.md` §7.296。已实现 51/86 条迁移，已知偏差：交互字段按当前 schema 手写解码，path/bool 根图形的 selrect 仍用几何回退 |
| 阶段 B（M201） | **M201 ✅（2026-12-02）**：旧路径与空组迁移。`legacy-3` 把 `:curve` 转 `:path`，从旧 `:segments` 顶点生成 content 并重建 selrect/points，修复 frame 几何与空 points 图形；`legacy-6` 按未钳制边界识别零宽/零高 path；`legacy-8` 在页面与组件容器反复清理空 group 或缺 selrect 的 group，并清理父级 shapes；`legacy-9` 只清理页面里的空组与孤儿组。`file_migrations` 67 条通过，rpc 全量、fmt 与 clippy 通过；记录见 `rewrite.md` §7.297。已实现 55/86 条迁移，已知偏差：旧 segments 只读顶点 x/y，不还原控制点语义 |
| 阶段 B（M202） | **M202 ✅（2026-12-02）**：子引用与几何清洗。`legacy-11` 让 frame 丢掉不存在的子 id；`legacy-18` 删除 text 的 `position-data`；`legacy-25` 规整非根图形 selrect 并登记 `fdata/shape-data-type`；`legacy-33` 复用根图形重建处理零 id 图形。`file_migrations` 71 条通过，rpc 全量、fmt 与 clippy 通过；记录见 `rewrite.md` §7.298。已实现 59/86 条迁移，已知偏差：Rust 地图值不需要 `create-shape` 记录转换 |
| 阶段 B（M203） | **M203 ✅（2026-12-02）**：图片填充与文本位置清洗。`legacy-14` 删除默认灰图片填充和 frame thumbnail；`legacy-16` 把扁平 fills/strokes 收进列表；`legacy-17` 清掉重复的默认图片 fill；`legacy-19` 删除不与文本包围盒相交的 position-data。`file_migrations` 75 条通过，rpc 全量、fmt 与 clippy 通过；记录见 `rewrite.md` §7.299。已实现 63/86 条迁移，已知偏差：颜色统一转大写，position-data 缺 points 时按不相交处理 |
| 阶段 B（M204） | **M204 ✅（2026-12-02）**：父链与文本节点清洗。`legacy-28` 沿 parent-id 找最近 frame 并重算 frame-id；`legacy-29` 清理文本节点里非 UUID 的引用 id；`legacy-43` 过滤文本 fills 并把数字字体属性转字符串；`legacy-44` 把字符串阴影颜色转成 map 并过滤无效阴影。`file_migrations` 79 条通过，rpc 全量、fmt 与 clippy 通过；记录见 `rewrite.md` §7.300。已实现 67/86 条迁移，已知偏差：paragraph-set 不处理，阴影校验复用已有近似实现 |
| 阶段 B（M205） | **M205 ✅（2026-12-02）**：默认引用与路径参数。`legacy-45` 补 frame/parent 默认值；`legacy-46` 删除 thumbnail；`legacy-49` 取消交互相关对象的隐藏；`legacy-50` 规整 path segment params 并补齐 curve 控制点；顺带修正路径边界 command 读取。`file_migrations` 83 条通过，rpc 全量、fmt 与 clippy 通过；记录见 `rewrite.md` §7.301。已实现 71/86 条迁移，已知偏差：params 的 points 记录只按 key/value 序列近似转换 |
| 阶段 B（M206） | **M206 ✅（2026-12-02）**：swap-slot 与页面选项迁移。`legacy-48` 只让 subcopy head 保留 swap-slot touched；`legacy-51` 过滤无效库颜色；`legacy-55` 把页面 options 的 grids/background/flows/guides/comment 位置迁到页面级；`legacy-56` 过滤 shape 与文本节点 fills，并删除 nil `shape-ref`。`file_migrations` 87 条通过，rpc 全量、fmt 与 clippy 通过；记录见 `rewrite.md` §7.302。已实现 75/86 条迁移，剩 11 条 |
| 阶段 B（M207） | **M207 ✅（2026-12-02）**：页面位置与 token 状态迁移。`legacy-57` 清理 nil 页面并规范 comment 位置；`0016` 从 position-data 恢复文本叶节点 fills；`0027` 从 legacy tokens-lib 生成 tagged tokens-status。`file_migrations` 90 条通过，rpc 全量、fmt 与 clippy 通过；记录见 `rewrite.md` §7.303。已实现 78/86 条迁移，剩 8 条 |
| 阶段 B（M208） | **M208 ✅（2026-12-02）**：token 集 id 去重迁移。`0014-fix-tokens-lib-duplicate-ids` 递归扫描 `:sets` 分组，保留首个 id，重复项换新 UUID；tagged token-set 与 map/list 形态原样保留。`file_migrations` 93 条通过，rpc 全量、fmt 与 clippy 通过；记录见 `rewrite.md` §7.304。已实现 79/86 条迁移，剩 7 条 |
| 阶段 B（M209） | **M209 ✅（2026-12-02）**：组件复制环迁移。`legacy-62` 找 `:id` 等于 `:shape-ref` 的图形，沿 parent-id 定位实例头后按 `ctk/detach-shape` 摘除整段复制，嵌套实例停止。`file_migrations` 95 条通过，rpc 全量、fmt 与 clippy 通过；记录见 `rewrite.md` §7.305。已实现 80/86 条迁移，剩 6 条 |
| 阶段 B（M210） | **M210 ✅（2026-12-02）**：swap-slot 参照迁移。新增同文件 `find-ref-shape`（实例头 + 组件页 + main-instance 递归），`legacy-47` 删除与参照相同且父级为 main instance 的 swap-slot；克隆文件的失效 `component-file` 按参考实现忽略。`file_migrations` 96 条通过，rpc 全量、fmt 与 clippy 通过；记录见 `rewrite.md` §7.306。已实现 81/86 条迁移，剩 5 条 |
| 阶段 B（M211） | **M211 ✅（2026-12-02）**：组件引用修复迁移。新增 `update-all-shapes` 深度遍历；`0019` 补 near-match swap-slot，`0020` 回写 component-id/file 并迭代到稳定，`0022` 先归一 component-root false 再重跑两者。`file_migrations` 99 条通过，rpc 全量、fmt 与 clippy 通过；记录见 `rewrite.md` §7.307。已实现 84/86 条迁移，剩 2 条 |
| 阶段 B（M212–M213） | **M212–M213 ✅（2026-12-02）**：文件迁移收口。`0010` 沿实例头与同文件组件引用链解析 swap-slot，失败时删除；`0009` 只处理带 `shape-ref` 的文本复制件，按文本、属性和结构差异补 touched。`file_migrations` 102 条通过，rpc 全量、fmt 与 clippy 通过；记录见 `rewrite.md` §7.308。已实现 86/86 条迁移；已知偏差：`0010` 的外部库引用仍按未解析处理 |
| 阶段 B（M214） | **M214 ✅（2026-12-02）**：`update-file` 引用完整性校验。新增 `rpc::file_validation`，按变更批次检查受影响页面与组件的几何、父子链、frame、swap-slot、文本 touched、组件 objects 与自引用；命令接 `file-validation`/`soft-file-validation` 与 `skip-validate`，并补文件版本上限检查。`file_validation` 18 条、rpc 全量、pg 单测、fmt 与 clippy 通过；记录见 `rewrite.md` §7.309。已知偏差：实例上下文、组件引用解析、外部库与 schema 校验未接 |
| 阶段 B（M215） | **M215 ✅（2026-12-02）**：组件上下文校验。按 `main-top`/`copy-nested` 等上下文检查根与嵌套规则，解析同文件活组件页与已删组件 objects 的 `shape-ref`，补 ref 头部、component-id/file、缺失 swap-slot、变体容器/变体组件与 main-inside-main。`file_validation` 27 条、rpc 单测、pg 单测、fmt 与 clippy 通过；记录见 `rewrite.md` §7.310。已知偏差：外部库引用按不可判定跳过，`file-schema-validation` 与通用审计中间件未接 |

| 阶段 B（M216） | **M216 ✅（2026-12-02）**：外部库组件解析。`file_validation` 新增 `Libraries` 与 `validate_affected_with_libraries`，组件、参照图形与 `shape-in-reference` 按 `component-file` 在当前文件或库文件中解析；`pg` 的 `update-file` 用递归 CTE 读直接与间接库并逐行解码。`file_validation` 30 条、pg `file_update` 10 条、fmt 与 clippy 通过；记录见 `rewrite.md` §7.311。已知偏差：库无弱引用缓存、`update-file` 无 live PG 用例 |

| 阶段 B（M217） | **M217 ✅（2026-12-02）**：迁移外部库引用。`migrate_file_with_libraries` 把解码后的 `Libraries` 交给迁移分派，`find_ref_shape_in` 按 `component-file` 解析当前文件或库中的参照图形，`0010` 的 swap-slot 链整条带库递归；`pg` 的 `update-file` 同时把库交给迁移与校验。`file_migrations` 104 条、pg 单测 59 条、rpc 303 条、fmt 与 clippy 通过；记录见 `rewrite.md` §7.312。已知偏差：`0009`/`0019`/`0020`/`0022`/`legacy-47` 仍只看本文件 |

| 阶段 B（M218） | **M218 ✅（2026-12-02）**：其余迁移外部库引用。`0009` 的文本比对、`0019` 的近邻交换槽、`0020`/`0022` 的组件 id 同步都改走 `find_ref_shape_in`，`legacy-47` 保持参考实现的克隆兼容写法。`file_migrations` 106 条、pg 单测 59 条、rpc 全量、fmt 与 clippy 通过；记录见 `rewrite.md` §7.313。已知偏差：`legacy-47` 只看本文件、库无弱引用缓存 |

| 阶段 B（M219） | **M219 ✅（2026-12-02）**：`file-gc` 清理已删组件。`prune_deleted_components` 找出 `:deleted true` 的组件，当前文件与把本文件当库的活文件都按 `component-id`/`component-file` 判引用；未被引用的从 `components` 删除并保留 map 变体，`db`/`legacy-db` 写回重编码的 blob。含 pointer 页或消费方不可读时跳过。`file_gc` 15 条、pg 库 65 条、fmt 与 clippy 通过；记录见 `rewrite.md` §7.314。已知偏差：`storage` 后端未回写、pointer 页尚未 realize |

| 阶段 B（M220） | **M220 ✅（2026-12-02）**：`file-gc` 指针页 realize。`SQL_FILE_FRAGMENT` 读本文件活 fragment，`realize_file_pointers` 收集顶层与 `pages-index` 的 pointer id 后逐个解码（`storage` 行走 blob reader），`apply_resolved_pointers` 原位替换并保留 map 变体与键顺序；展开后的数据随组件清理写回 `db`/`legacy-db`。`file_gc` 17 条、pg 库 67 条、fmt 与 clippy 通过；记录见 `rewrite.md` §7.315。已知偏差：`storage` 后端的 realize 结果不写回 |

| 阶段 B（M221） | **M221 ✅（2026-12-02）**：通用审计中间件。`rpc::audit_middleware::AuditRecorder` 与 `build_row` 在成功命令后写一行 `audit_log`（`type=action`、`source=backend`、管理端加前缀、匿名零 profile 与 `0.0.0.0`），`props` 去 nil、限定键与保留键，`context` 带 `request-id`；`Command::skip_audit` 对应 `::audit/skip`，`server` 在 `audit-log` flag 下注入 `PgAuditStore`。router 33 条、rpc 全量 309 条、fmt 与 clippy 通过；记录见 `rewrite.md` §7.316。已知偏差：telemetry 过滤、webhook 批量与更完整的 context 未接 |

| 阶段 B（M222） | **M222 ✅（2026-12-02）**：`file-gc` 后置清洗。`clean_file_data` 对每个图形做阴影颜色收敛、旧 `layout-flex-dir` 改名（含 `reverse-column`）与 `svg-attrs` React prop 转换，容器对象去 `nil` 键、顶层去 `nil` 值；`file-gc` 在指针页 realize 后调用，变化时随其他结果写回 `db`/`legacy-db`。`file_migrations` 108 条、pg 库 67 条、fmt 与 clippy 通过；记录见 `rewrite.md` §7.317。已知偏差：根图形几何重建仍只在迁移 `0003`、`storage` 后端不写回 |
| 阶段 B（M223） | **M223 ✅（2026-12-02）**：文件 schema 校验。`validate_file_data` 检查容器键与 `:id`、页面 `:objects`、图形 id/parent/frame 与几何类型；`update-file` 按两组 schema flag 启用，`skip-validate` 跳过严格模式；`file-gc` 在 `clean-file` 后硬校验并回滚失败文件。`file_schema` 5 条、rpc `files` 151 条、pg 库 67 条、fmt 与 clippy 通过；记录见 `rewrite.md` §7.318。已知偏差：完整 malli `schema:data` 未移植 |
| 阶段 B（M224） | **M224 ✅（2026-12-02）**：`file-gc` 的 `storage` 写回。`PgFileGc` 增加 `FileDataBlobStore` 写端，清理结果重编码后写入新对象并更新 `storage-ref-id`，旧对象交给 touched-object GC；`server` 注入读端与写端。`file_gc` 新增写回用例，pg 库 68 条、fmt 与 clippy 通过；记录见 `rewrite.md` §7.319。已知偏差：无 live PG 用例 |
| 阶段 B（M225） | **M225 ✅（2026-12-02）**：资产与 options schema。`validate_file_data` 新增 `colors`（键与 `:id`、`:name`、`:opacity`、三种颜色属性恰有一个）、`typographies`（`:id` 与十个必填字符串）、`options` 与 `tokens-source`，容器 `:type` 限定 `:page`/`:component`。`file_schema` 9 条、rpc 全量 320 条、pg 库 68 条、fmt 与 clippy 通过；记录见 `rewrite.md` §7.320。已知偏差：图形与 token 库的完整 malli 结构未移植 |
| 阶段 B（M226） | **M226 ✅（2026-12-02）**：审计 telemetry 分支。`AuditRecorder` 增加双开关，telemetry 开启时额外写 `telemetry:backend` 行（时间截天、仅安全 props/context、ip 归零），基础 context 增加 `initiator`/`client-version`/`client-user-agent`/`external-session-id`；`server` 在任一 flag 开启时注册。`audit_middleware` 6 条、rpc 全量 322 条、fmt 与 clippy 通过；记录见 `rewrite.md` §7.321。已知偏差：审计 webhook 入队未接 |
| 阶段 B（M227） | **M227 ✅（2026-12-02）**：图形字段 schema。`check_shape` 校验 `:name`、必填 keyword `:type`、组件引用 UUID、`:shapes` 的 UUID 列表、`:fills`/`:strokes` 的 map 列表与 `:selrect`/`:points` 数字字段。`file_schema` 11 条、rpc 全量 324 条、pg 库 68 条、fmt 与 clippy 通过；记录见 `rewrite.md` §7.322。已知偏差：各图形类型的专属字段未逐项移植 |
| 阶段 B（M228） | **M228 ✅（2026-12-02）**：审计 webhook 分支。`Command` 增加 `webhook` 元数据，`Registry` 给 23 条参考命令打标；路由成功后按 `rpc:<name>` 入队，`update-project-pin` 按 profile+project 延迟 5 秒去重，`update-file` 保留 2 分钟批量。`server` 在 `webhooks` flag 下注入 `PgWebhookEvents`。router 36 条、rpc 全量 324 条、pg 库 68 条、fmt 与 clippy 通过；记录见 `rewrite.md` §7.323 |
| 阶段 B（M229） | **M229 ✅（2026-12-02）**：图形标量字段 schema。`check_shape_fields` 校验七个布尔、六个 keyword、透明度/圆角/描边宽度数字与 `:blur` 的类型和值。`file_schema` 12 条、rpc 全量 325 条、pg 库 68 条、fmt 与 clippy 通过；记录见 `rewrite.md` §7.324。已知偏差：文本内容树与路径段未移植 |
| 阶段 B（M230） | **M230 ✅（2026-12-02）**：`export-binfile` 的 `merge-libraries`。`binfile::merge::absorb_assets` 吸收使用中的库组件、颜色与字体排版，组件主实例放到 `Main components` 页且保持原 id，实例与资源引用改指本文件；命令递归读取全部库，单文件包不写 relations。binfile 97 条、rpc `binfile` 19 条、rpc 全量 325 条、fmt 与 clippy 通过；记录见 `rewrite.md` §7.325。已知偏差：组件网格用 frame 边界、boolean 内容不移动、DTCG tokens 未导出 |
| 阶段 B（M231） | **M231 ✅（2026-12-02）**：`absorb-library`。`pg::library::absorb_library` 按创建顺序锁住共享库的存活消费方，解码并 realize 指针页后吸收组件、颜色与字体排版，按 `file-data-backend` 写回；消费方 `revn + 1`、刷新 `modified_at` 并清 `has_media_trimmed`。关闭共享、软删共享文件与 `delete-object` 都会先吸收，后者在 savepoint 内执行且失败只警告。pg 库 70 条、rpc `files` 151 条、fmt 与 clippy 通过；记录见 `rewrite.md` §7.326。已知偏差：吸收前不跑文件迁移、指针页写回内联数据、无 live PG 实跑 |
| 阶段 B（M232） | **M232 ✅（2026-12-02）**：文本与路径 schema。`check_text` 校验 root → paragraph-set → paragraph → 文本叶四层，`check_position_data` 校验几何、fills、rtl 与文本属性，`check_path` 要求 packed path data。`file_schema` 14 条、rpc 全量 327 条、fmt 与 clippy 通过；记录见 `rewrite.md` §7.327。已知偏差：各图形专属字段未逐项移植 |
| 阶段 B（M233） | **M233 ✅（2026-12-02）**：DTCG tokens 导出。`binfile::dtcg::export_dtcg` 把 `penpot/tokens-lib` 展平成多集 DTCG，token 转 `$value`/`$type`/`$description`，typography/shadow 改名，主题与 metadata 带 selectedTokenSets、tokenSetOrder、activeThemes 与 activeSets；`export_entries` 改写 `tokens.json`，空 tagged 库不再丢失。binfile 103 条、fmt 与 clippy 通过；记录见 `rewrite.md` §7.328。已知偏差：导入方向留 M234 |
| 阶段 B（M234） | **M234 ✅（2026-12-02）**：DTCG tokens 导入。`binfile::dtcg::import_dtcg` 按 `tokenSetOrder` 建集合树，继承组 `$type`、丢弃未知类型，typography/shadow/font-family 转回内部键，主题与 activeSets/activeThemes 恢复为 `penpot/tokens-lib/v1.4`。`assemble_file` 的 `import_tokens` 解析 `tokens.json` 并写 tagged 值，DTCG 键保持大小写。binfile 108 条、rpc `binfile` 19 条、fmt 与 clippy 通过；记录见 `rewrite.md` §7.329。已知偏差：`tokens-status` 未转 id、`$extensions` 与引用解析未移植 |
| 阶段 B（M235） | **M235 ✅（2026-12-02）**：填充/描边/阴影 schema。`check_fill`/`check_stroke` 校验闭集键、颜色/渐变/图片三选一、透明度、hex、描边样式/对齐/端点与非负宽度；`check_gradient` 校验类型、几何与 stops；`check_image` 校验宽高、mtype、UUID 与 transform；`check_shadow` 校验样式、偏移/模糊/扩散与纯色；库颜色复用同一组检查。`file_schema` 18 条、rpc 全量 331 条、fmt 与 clippy 通过；记录见 `rewrite.md` §7.330。已知偏差：`grids`/`exports`/`interactions`、布局属性与 `applied-tokens` 未校验 |
| 阶段 B（M236） | **M236 ✅（2026-12-02）**：网格/导出/交互 schema。`check_grid` 校验三种网格、display、颜色参数与 size 下限；`check_export` 校验类型、正数倍率与后缀；`check_interaction` 校验 action/event 枚举、目标 UUID、overlay 位置与动画；`check_background_blur` 校验固定类型与非负值；`check_applied_tokens` 校验 keyword 键与 token 名称；组件/滚动布尔位、`grow-type` 与 `proportion` 补类型校验。`file_schema` 21 条、rpc 全量 334 条、fmt 与 clippy 通过；记录见 `rewrite.md` §7.331。已知偏差：`layout-*` 属性未校验，interaction 未按 action-type 做闭集检查 |
| 阶段 B（M237） | **M237 ✅（2026-12-02）**：布局属性 schema。`check_layout_attrs` 校验 flex/grid 布局、方向、换行、间距与内边距类型、justify/align 枚举与 grid 方向；`check_layout_gap`/`check_layout_box` 校验非负 gap、必填 p1–p4 与可选 m1–m4；`check_grid_tracks` 校验四种轨道类型与非负 value；`check_grid_cells` 校验单元格 id、行列整数、对齐枚举与 shapes UUID。`file_schema` 23 条、rpc 全量 336 条、fmt 与 clippy 通过；记录见 `rewrite.md` §7.332。已知偏差：图形专属字段未逐项移植，布局属性未做跨字段检查 |
| 阶段 B（M238） | **M238 ✅（2026-12-02）**：图形专属属性 schema。group/frame/bool 必须带 `:shapes`；bool 的 `:bool-type` 与路径 `:content`、frame 的三个开关、rect/circle 的 `rx`/`ry`、image 的 `metadata`（整数宽高、UUID id、可选 mtype）与 svg-raw 的 map/string `content` 均校验。`file_schema` 26 条、rpc 全量 339 条、fmt 与 clippy 通过；记录见 `rewrite.md` §7.333。已知偏差：基础字段仍按存在才校验，shape `:type` 未做闭集 |
| 阶段 B（M239） | **M239 ✅（2026-12-02）**：枚举取值与可空字段。shape `:type` 按九种 `shape-types` 闭集校验；`blend-mode`、`constraints-h`/`constraints-v`、`layout-item-h-sizing`/`layout-item-v-sizing`、`layout-item-align-self` 与 bool `:bool-type` 校验取值集合；`rotation`/`flip-x`/`flip-y` 接受 nil。`file_schema` 28 条、rpc 全量 341 条、fmt 与 clippy 通过；记录见 `rewrite.md` §7.334。已知偏差：基础几何字段仍按存在才校验，interaction 的 action 闭集未收紧 |
| 阶段 B（M240） | **M240 ✅（2026-12-02）**：svg 溯源与 viewer 标记。`hide-in-viewer` 按布尔校验；`svg-attrs`/`svg-defs`/`svg-transform`/`svg-viewbox` 存在时必须是 map，旧文件的普通 map 形态照旧接受。`file_schema` 29 条、rpc 全量 342 条、fmt 与 clippy 通过；记录见 `rewrite.md` §7.335。已知偏差：`plugin-data` 未校验，图形基础字段仍按存在才校验 |
| 阶段 B（M241） | **M241 ✅（2026-12-02）**：interaction 必填字段。interaction 必须有 `action-type` 与 `event-type`，`open-url` 必须有字符串 `url`；animation 必须有 `animation-type` 与 `easing`，slide 还要求 `way`/`direction`/`offset-effect`，push 要求 `direction`。`file_schema` 30 条、rpc 全量 343 条、fmt 与 clippy 通过；记录见 `rewrite.md` §7.336。已知偏差：`plugin-data` 未校验，`overlay-position` 未按 point record 校验 |
| 阶段 B（M242） | **M242 ✅（2026-12-02）**：shape 基础字段必填。`name` 字符串；几何四键必填（bool/path 允许 nil）；`parent-id`/`frame-id` UUID；`selrect` 为 rect；`points` 为点集合；`transform`/`transform-inverse` 为 a–f 数字矩阵。`file_schema` 33 条、rpc 全量 346 条、fmt 与 clippy 通过；记录见 `rewrite.md` §7.337。已知偏差：`plugin-data` 未校验，`overlay-position` 只校验 x/y |
| 阶段 B（M243） | **M243 ✅（2026-12-02）**：plugin-data 与 overlay 坐标。`plugin-data` 顶层 key 必须是 keyword，值必须是从字符串到字符串的 map；`overlay-position` 复用 `check_point_at`，x/y 都必填。`file_schema` 34 条、rpc 全量 347 条、fmt 与 clippy 通过；记录见 `rewrite.md` §7.338。已知偏差：`tokens-lib`/`tokens-status` 结构未校验 |
| 阶段 B（M244） | **M244 ✅（2026-12-02）**：tokens-lib 与 tokens-status 外层结构。`tokens-lib` 接受 `penpot/tokens-lib*` 标签的三段 `[sets themes active-themes]` 与普通 map，sets/themes 必须是 map、active-themes 必须是字符串集合；`tokens-status` 接受标签或普通 map，两个可选 ID 集合必须是 UUID 集合。`file_schema` 35 条、rpc 全量 348 条、fmt 与 clippy 通过；记录见 `rewrite.md` §7.339。已知偏差：token-set/token-theme/token 叶子字段未逐层移植 |
| 阶段 B（M245） | **M245 ✅（2026-12-02）**：token-set 与 token 叶子。sets 组树递归校验（字符串键、map 节点、深度 64），token set 要求 UUID `:id`、规范化 `:name`、可选 `:description`/`:modified-at` 与字符串键 `:tokens`；token 要求 UUID `:id`、合法名、20 种类型之一与 `:value`。`file_schema` 36 条、rpc 全量 349 条、fmt 与 clippy 通过；记录见 `rewrite.md` §7.340。已知偏差：token-theme 树仍停在 map 层 |
| 阶段 B（M246） | **M246 ✅（2026-12-02）**：token-theme 树。主题组按 `字符串 -> 字符串 -> 主题` 两层校验；主题要求 UUID `:id` 与字符串 `:name`，`:group`/`:description`/`:external-id` 可选字符串、`:is-source` 可选布尔、`:modified-at` 可选 instant、`:sets` 可选字符串集合。`file_schema` 37 条、rpc 全量 350 条、fmt 与 clippy 通过；记录见 `rewrite.md` §7.341。已知偏差：完整 malli schema 未逐项移植 |
| 阶段 B（M247） | **M247 ✅（2026-12-02）**：page 字段。`background`/`pixel-grid-color` 为 hex、`pixel-grid-opacity` 为数字、`background-token` 为 token 名；`flows`/`guides`/`comment-thread-positions` 按 UUID 键与必填字段校验，页面 `plugin-data` 复用文件级检查。`file_schema` 39 条、rpc 全量 352 条、fmt 与 clippy 通过；记录见 `rewrite.md` §7.342。已知偏差：`default-grids` 未校验 |
| 阶段 B（M248） | **M248 ✅（2026-12-02）**：container 公共字段。page 与 component 共用 `path`（字符串或 nil）、`modified-at`（instant）与 `plugin-data` 检查，页面专用检查不再重复 plugin-data。`file_schema` 40 条、rpc 全量 353 条、fmt 与 clippy 通过；记录见 `rewrite.md` §7.343。已知偏差：组件容器额外元数据与 `default-grids` 未校验 |
| 阶段 B（M249） | **M249 ✅（2026-12-02）**：default-grids。页面可带 `square`/`row`/`column` 默认网格，每项校验 color 与 opacity，square 的 size >= 0.01，row/column 的 type 取对齐闭集且 size >= 1。`file_schema` 41 条、rpc 全量 354 条、fmt 与 clippy 通过；记录见 `rewrite.md` §7.344。已知偏差：未做跨字段一致性检查 |
| 阶段 B（M250） | **M250 ✅（2026-12-02）**：shape 引用与 touched。`page-id`、`component-id`、`component-file`、`shape-ref` 按 UUID 校验（前三个可 nil），`touched` 允许 nil 或 keyword 集合。`file_schema` 42 条、rpc 全量 355 条、fmt 与 clippy 通过；记录见 `rewrite.md` §7.345。已知偏差：touched 未做关键字闭集 |
| 阶段 B（M251） | **M251 ✅（2026-12-02）**：tokens-status 名称解析。binfile 导入按 tokens-lib 的主题路径与集合全名把 `activeThemes`/`activeSets` 换成 UUID 集合，未知名称丢弃、重复只留一次，无库时两个集合为空。输出 `penpot/tokens-status/v1` tagged 值；`check_tokens_status` 兼容带版本标签与单字段列表，迁移 0027 的标签同步改为 `/v1`。binfile 110 条、rpc lib 355 条与全量集成测试通过；记录见 `rewrite.md` §7.346。已知偏差：`$extensions` 与 token 引用解析未移植 |
| 阶段 B（M252） | **M252 ✅（2026-12-02）**：token 有序 map 与重复 id。tokens-lib 的 `:sets`、`:themes` 必须是 ordered map，sets 组树的组节点同样要 ordered；遍历时收集 token set 的 `:id`，重复即报错。rpc lib 356 条与全量集成测试通过；记录见 `rewrite.md` §7.347。已知偏差：完整 malli `schema:data` 仍未逐项移植 |
| 阶段 B（M253） | **M253 ✅（2026-12-02）**：component 容器字段。组件必须有字符串 `:path`、UUID `:main-instance-id` 与 `:main-instance-page`；`:variant-id` 可选 UUID，`:variant-properties` 每项 `:name`/`:value` 为不超过 60 的字符串。rpc lib 357 条通过；记录见 `rewrite.md` §7.348。已知偏差：组件 `:objects` 仍按 schema 可选 |
| 阶段 B（M254） | **M254 ✅（2026-12-02）**：token 主题路径一致性。themes 树的组键与主题键必须分别等于主题的 `:group` 与 `:name`，不一致即报错。rpc lib 358 条通过；记录见 `rewrite.md` §7.349。已知偏差：token set 的树键与 `:name` 一致性未检查 |
| 阶段 B（M255） | **M255 ✅（2026-12-02）**：token set 路径一致性。sets 树的键必须是 `S-*` 或 `G-*`，token set 的 `:name` 必须等于树键拼出的全路径，且只能挂在 `S-*` 键下；组节点只能挂在 `G-*` 键下并保持 ordered map。rpc lib 359 条通过；记录见 `rewrite.md` §7.350。已知偏差：完整 malli `schema:data` 仍未逐项移植 |
| 阶段 B（M256） | **M256 ✅（2026-12-02）**：page 数值范围。`index` 必须为整数；`pixel-grid-opacity`、guide `position`、default-grids 的 `size`/`margin`/`item-length`/`gutter` 与 grid-color `opacity` 必须是安全数值（有符号 32 位以内），原有下限检查保留。rpc lib 360 条通过；记录见 `rewrite.md` §7.351。已知偏差：shape 数值字段仍只校验类型 |
| 阶段 B（M257） | **M257 ✅（2026-12-02）**：shape 数值范围与 blur。几何、rotation、proportion、opacity、渐变几何、stroke 与 shadow 数值按安全数值校验，r1–r4、stroke-width 与 blur 值额外要求非负；shape `blur` 补齐 `schema:blur` 的 id/type/value/hidden。rpc lib 361 条通过；记录见 `rewrite.md` §7.352。已知偏差：text 专属数值字段未做范围检查 |
| 阶段 B（M258） | **M258 ✅（2026-12-02）**：文本 fills 与 position-data。文本节点的 `:fills` 逐项按 fill schema 校验（标签带下标），position-data 的 x/y/width/height 改为安全数值。rpc lib 362 条通过；记录见 `rewrite.md` §7.353。已知偏差：`schema:fills` 向量上限未设 |
| 阶段 B（M259） | **M259 ✅（2026-12-02）**：库颜色附加字段。每个库颜色都校验 `modified-at` 为 instant、`plugin-data` 为插件数据 map，与 typography、container 口径一致。rpc lib 362 条通过；记录见 `rewrite.md` §7.354。已知偏差：完整 malli `schema:data` 未逐项移植 |
| 阶段 B（M260） | **M260 ✅（2026-12-02）**：几何原语数值范围。rect 的 x/y/width/height 与 x1/y1/x2/y2、point 的 x/y、matrix 的 a–f、rect/circle 的 rx/ry 都按安全数值校验，rect 缺角点也报错。rpc lib 362 条通过；记录见 `rewrite.md` §7.355。已知偏差：完整 malli `schema:data` 未逐项移植 |
| 阶段 B（M261） | **M261 ✅（2026-12-02）**：网格/导出/动画数值。shape grid 的 size 与可选间距、export 的 scale（必须为正）、animation 的 duration（安全整数）都按 malli 口径校验。rpc lib 362 条通过；记录见 `rewrite.md` §7.356。已知偏差：完整 malli `schema:data` 未逐项移植 |
| 阶段 B（M262） | **M262 ✅（2026-12-02）**：shadow/export/blur 口径。三者不再拒绝多余键；shadow 要求 style/offset-x/offset-y/blur/spread/hidden/color 齐全，background-blur 要求 value 与 hidden。rpc lib 362 条通过；记录见 `rewrite.md` §7.357。已知偏差：完整 malli `schema:data` 未逐项移植 |
| 阶段 B（M263） | **M263 ✅（2026-12-02）**：token-set tokens 有序 map。`check_token_set` 要求 `:tokens` 是 ordered map，普通 map 直接报错；两处夹具改用 ordered map 并新增拒绝断言。rpc lib 362 条通过；记录见 `rewrite.md` §7.358。`:value` 是 `::sm/any`，只要求键存在 |
| 阶段 B（M264） | **M264 ✅（2026-12-02）**：token 集合字段收紧。active-themes、theme sets 与 tokens-status 的两个 id 集合只接受 set/ordered-set；vector 被拒，非字符串与非 uuid 条目仍逐项报错。rpc lib 364 条通过；记录见 `rewrite.md` §7.359。已知偏差：active-themes 不校验主题路径是否存在 |
| 阶段 B（M265） | **M265 ✅（2026-12-02）**：shape plugin-data。`check_plugin_data` 接受标签；顶层、页面/组件容器、库颜色与每个 shape 都校验 plugin-data 的形状与 string→string 条目。rpc lib 364 条通过；记录见 `rewrite.md` §7.360 |
| 阶段 B（M266） | **M266 ✅（2026-12-02）**：shape touched 集合。`:touched` 只接受 set/ordered-set 的关键字集合，vector 被拒；nil 仍表示未设置。rpc lib 364 条通过；记录见 `rewrite.md` §7.361 |
| 阶段 B（M267） | **M267 ✅（2026-12-02）**：typography 附加字段。每条排版的 `modified-at` 必须是 instant，`plugin-data` 按插件数据 map 校验，错误带 typography id。rpc lib 365 条通过；记录见 `rewrite.md` §7.362 |
| 阶段 B（M268） | **M268 ✅（2026-12-02）**：frame variant 字段。`variant-id` 必须是 uuid，`variant-name`/`variant-error` 必须是字符串，`is-variant-container` 必须是布尔。rpc lib 366 条通过；记录见 `rewrite.md` §7.363 |
| 阶段 B（M269） | **M269 ✅（2026-12-02）**：库颜色闭集。每个库颜色只允许 id/name/path/opacity/modified-at/plugin-data 与一种颜色来源，未知键报错。rpc lib 366 条通过；记录见 `rewrite.md` §7.364 |
| 阶段 B（M270） | **M270 ✅（2026-12-02）**：网格 nil 尺寸。shape grid 与 default-grids 的 size 及间距字段允许 nil，非 nil 时仍按安全数值与下限校验。rpc lib 367 条通过；记录见 `rewrite.md` §7.365 |
| 阶段 B（M271） | **M271 ✅（2026-12-02）**：布局数值范围。gap、padding 与 min/max 改走非负安全数值，margin 允许安全范围内的负值，`layout-item-z-index` 只接受安全数值。rpc lib 368 条通过；记录见 `rewrite.md` §7.366。已知偏差：grid track 的 `:value` 留待 M272 |
| 阶段 B（M272） | **M272 ✅（2026-12-02）**：网格轨道数值。`layout-grid-rows` 每项 `:value` 按非负安全数值校验，nil 仍表示未设置；旧的非负检查已删除。rpc lib 369 条通过；记录见 `rewrite.md` §7.367 |
| 阶段 B（M273） | **M273 ✅（2026-12-02）**：用量配额引擎。`rpc::quotes` 覆盖 15 个目标与四种 scope，限额取 `usage_quote` 最大值、缺行回退配置值、`soft-quotes` 只告警；`pg::PgQuoteStore` 复述限额与计数 SQL。rpc lib 374 条通过；记录见 `rewrite.md` §7.368。已知偏差：尚未接入命令 |
| 阶段 B（M274） | **M274 ✅（2026-12-02）**：配额接线。`create-project`、`create-file` 与 `create-access-token` 在 `quotes` flag 下检查对应配额，超限回 400 `max-quote-reached`；projects 集成 21 条通过；记录见 `rewrite.md` §7.369。已知偏差：其余 12 个目标未接线，检查与写入不同事务 |
| 阶段 B（M275） | **M275 ✅（2026-12-02）**：邀请配额。`create-team-invitations` 检查 `invitations-per-team` 与 `profiles-per-team`；`create-team-with-invitations` 建团队前检查 `teams-per-profile`。邀请集成 30 条通过；记录见 `rewrite.md` §7.370。已知偏差：建团队后的邀请配额拒绝会留下团队，剩余 10 个目标未接线 |
| 阶段 B（M276） | **M276 ✅（2026-12-02）**：团队配额。`TeamCommands` 接 `teams-per-profile`，`create-team` 在写库前检查，超限回 400 `max-quote-reached`；团队集成 36 条通过；记录见 `rewrite.md` §7.371。已知偏差：组织初始化建团队仍未接，剩余 9 个配额目标未接线 |
| 阶段 B（M277） | **M277 ✅（2026-12-02）**：字体配额。`FontCommands` 接 `font-variants-per-team`，`create-font-variant` 在权限与归属检查后、读分片前检查，超限回 400 `max-quote-reached`；字体集成 23 条通过；记录见 `rewrite.md` §7.372。已知偏差：组织初始化未接，剩余 8 个配额目标未接线 |
| 阶段 B（M278） | **M278 ✅（2026-12-02）**：评论配额。`CommentStore` 新增 `file_scope`，`create-comment-thread` 检查 `comment-threads-per-file` 与 `comments-per-file`，`create-comment` 检查 `comments-per-file`；评论集成 13 条通过；记录见 `rewrite.md` §7.373。已知偏差：`pg::file_scope` 未跑 live PG，剩余 6 个配额目标未接线 |
| 阶段 B（M279） | **M279 ✅（2026-12-02）**：快照配额。`SnapshotCommands` 接 `snapshots-per-file` 与 `snapshots-per-team`，无 checker 时回退固定上限；文件集成 153 条通过；记录见 `rewrite.md` §7.374。已知偏差：`quotes` flag 关闭时仍用固定配置，剩余 4 个配额目标未接线 |
| 阶段 B（M280） | **M280 ✅（2026-12-02）**：访问申请配额。`create-team-access-request` 检查 `team-access-requests-per-team` 与 `team-access-requests-per-requester`；邀请集成 32 条通过；记录见 `rewrite.md` §7.375。已知偏差：组织初始化未接，剩余 2 个配额目标未接线 |
| 阶段 B（M281） | **M281 ✅（2026-12-02）**：上传会话配额。`create-upload-session` 优先走配额引擎检查 `upload-sessions-per-profile`，无 checker 时回退固定上限；文件集成 154 条通过；记录见 `rewrite.md` §7.376。已知偏差：`quotes` flag 关闭时仍用固定配置，仅剩 `media-storage-bytes-per-team` 未接线 |
| 阶段 B（M282） | **M282 ✅（2026-12-02）**：媒体存储配额。`upload-file-media-object` 检查 `media-storage-bytes-per-team`（`incr` 为原始字节数），`FileStore::file_team_id` 提供团队；文件集成 155 条通过；记录见 `rewrite.md` §7.377。15 个配额目标全部接线；已知偏差：组织初始化路径未接 |
| 阶段 B（M283–M349） | **M283–M353 ✅（2026-12-02/03）**：组织默认团队配额、rlimit/climit、审计与 telemetry 补片、file-gc 三个补片、file schema 逐项移植、文件迁移 86/86、tokens DTCG 导入导出、库摘要 Redis 缓存、建团队邀请预检、建团队与邀请同事务、tokens-lib 普通 map 深校验、组织团队变更通知、Nitrate 团队回传、组织团队照片、binfile 上传会话消费、binfile 外部库解析、binfile v1 导入、导入时文件迁移、导入文件 schema 校验、迁移读取链接库、读取时迁移、读取时迁移写回、建文件团队特性回写等；逐条记录见 `rewrite.md` §7.378–§7.444 |
| 阶段 B（M350–M373） | **M350–M373 ✅（2026-12-03）**：复制文件迁移与 data backend、storage 读时迁移、fragment 回包字段、统计/摘要/团队共享文件/页面读取的读时迁移、分享链接 fragment 迁移、缩略图 props、审计跳过清单、评论线程 `page-name`、命令级审计属性、评论审计属性、复制项目的共享 ID 索引与库关系重映射、项目与字体审计属性、文件审计属性、团队与邀请审计属性、登录与资料审计属性、邀请删除与访问申请审计属性、`verify-token` 审计元数据、`import-binfile` 审计属性、注册重试审计；逐条记录见 `rewrite.md` §7.445–§7.468。下一个缺口：`register-profile` 新建分支的审计属性、webhook 事件的 actor/props/context 对齐，以及 `duplicate-file` 的 storage 分片与缩略图重建 |

## 2. 已拍板决策（不要重议，除非用户改口）

| # | 决策 |
| --- | --- |
| 1 | 门禁改为「**实现但不接入部署**」 |
| 2 | Web 框架 **axum**（本地缓存版本 0.8.9） |
| 3 | crate 命名**不加任何前缀**：`transit / errors / config / session / db / storage / worker / ws / rpc` |
| 4 | `transit` 值模型 = **自建 enum**（不用 `serde_json::Value` 打标；必须能区分 `Keyword`↔`String`、vector↔array） |
| 5 | JWE 兼容性向量：由用户开 devenv 后采集（§4 清单 C1）；采到前 `session` 标「结构自洽、兼容性待验」 |

保守默认（可被否决）：DB 层用 `sqlx` 运行时查询而非 `query!` 宏；M3 `rpc` 骨架保持 DB-free；
一个里程碑一个 commit、只 commit 不 push、须过 `scripts/check-commit`；**未获明确要求不 commit**。

## 3. 执行顺序与总量（详见 `PLAN.md` §4–§5）

```
M0 workspace → M1 transit（关键路径）→ M2 errors+config ∥ M3 rpc(axum)
                                        → M4 session → M5 storage → M6 worker → M7 ws
M8 rpc 只读命令承接 = 本阶段不交付（前置：C3 DDL + C4 OpenAPI + 补齐 ::sm/result + devenv）
```

约 50 人日。`transit` 排第一的理由：RPC 请求体、应答体、`task.props`、session payload **全是 transit**。

## 4. 新机器开工清单

**A. 先自检（30 秒）**

```bash
rustc --version && cargo --version
ls ~/.cargo/registry/cache/*/ | grep -E '^(axum|tokio|sqlx|aes-kw|aes-gcm|hmac|hkdf|blake2|redis|proptest|indexmap)-' | sort
node -e "require('<repo>/frontend-nextjs/node_modules/transit-js')"   # transit 预言机（跑过 pnpm install 即可用）
psql -h localhost -p 5432 -U penpot -d penpot -c 'select 1'           # C1–C4 前置（本机 WSL relay）
psql -h localhost -p 5433 -U penpot -d penpot -c 'select 1'           # 旧机器 compose 端口
```

连接额度：`DbOptions::default()` 复刻 Hikari（min = max = 60）。`server` 起来后
`127.0.0.1:5432` 会占掉 60 条连接，PostgreSQL 默认 `max_connections=100`；此时再跑
live 测试会得到 `PoolTimedOut`。M18 的 `auth_live` 是先停 `server` 再跑的。

旧机器实测：rustc/cargo 1.98.0；registry 走 `sparse+https://rsproxy.cn/index/`（crates.io 直连被 TLS 拦、
`static.crates.io` 通）；`axum 0.8.9 / tokio 1.53.1 / sqlx 0.9.0 / redis 0.27.6 / tokio-tungstenite 0.28.0 /
aes-kw 0.3.1 / aes-gcm 0.11.1 / hkdf 0.13 / hmac 0.13 / blake2 0.11 / uuid 1.26.1 / chrono 0.4.45 /
indexmap 2.14.2 / tracing 0.1.44 / thiserror 2.0.21 / proptest 1.11 / aws-sdk-s3 1.123 / reqwest 0.13.5 /
base64 0.23.1 / mime / url / hex` 为旧机清单。当前机器实测 M0–M7 实际声明的依赖均可离线构建。
`redis 0.27.6` 已联网拉取一次并锁进 `Cargo.lock`。依赖只选已验证版本并**提交 `Cargo.lock`**。

**B. 已完成切片 = M0 + M1 的 T1.1–T1.6（离线部分）+ M2 + M3 + M4 + M5 + M6 + M7 + M9 + M10 + M11 + M12 + M13 + M14 + M15 + M16 + M17 + M18 + M19 + M20 + M21 + M22 + M23 + M24 + M25 + M26 + M27 + M28 + M29 + M30 + M31**

- M18：`crates/password`（buddy 六段 `argon2id`）、`crates/rpc/src/commands/auth.rs`
  （`login-with-password`/`get-profile`）、`crates/pg/src/profile.rs`
  （profile 读取 + `http_session_v2` 写入）、`commands/dashboard.rs` +
  `pg/src/dashboard.rs`（`get-teams`/`get-projects`）、`crates/server`（可运行
  二进制）。起服务要 `PENPOT_SECRET_KEY` 与 `PENPOT_DATABASE_URI`；
  `cargo run -p rpc` 仍是 DB-free 示例。本机已验证 Next `:3450` → Rust `:6061`
  的登录、cookie、`get-profile` 与 `/dashboard/recent` 首次渲染。

- M19：`crates/rpc/src/commands/dashboard.rs` 与 `crates/pg/src/dashboard.rs`
  补 `get-team-recent-files`、`get-font-variants`、`get-team-members`、
  `get-unread-comment-threads`。最近文件按项目取前 10；字体范围按
  team → project → file 解析后校验成员；未读线程按 profile 的
  `notifications.dashboard-comments` 过滤，`point` 与 transit
  `participants` 按线格式回写。非成员统一 `not-found/object-not-found`；
  跨团队 share-link 仍未承接。真实 PG live 用例与 `/dashboard/recent`、
  `/dashboard/fonts`、`/dashboard/members` 浏览器验证已做。

- M20：`crates/rpc/src/commands/templates.rs` 用 `include_str!` 读
  `backend/resources/app/onboarding.edn`（只读引用），严格 EDN 子集解析
  vector-of-maps，只接受字符串值；`get-builtin-templates` 只回 `id`/`name`。
  解析失败让 `server` 启动失败。浏览器上模板列表已显示，RPC 404 清零。

- M21：`crates/rpc/src/commands/projects.rs` 与 `crates/pg/src/project.rs`
  承接 `create-project`、`update-project-pin`、`rename-project`、
  `delete-project`、`get-project-files`。权限合并团队关系与项目关系，
  owner/admin/can-edit 任一可写；拒绝统一回 `not-found/object-not-found`。
  创建项目同事务写 owner 与 pin 行；删除默认项目回
  `validation/non-deletable-project` 且回滚，非默认项目写未来
  `deleted_at` 并同事务插 `delete-object` 任务。`config` 新增
  `deletion-delay`（默认 7 天）。rpc 12 条测试、pg 1 条 live 往返；
  workspace 501 passed + 30 ignored；fmt/clippy/build/doc 全绿。
  浏览器已验新建、内联重命名、置顶、删除与 `/dashboard/files`。

- M22：`crates/rpc/src/commands/files.rs` 与 `crates/pg/src/files.rs`
  承接 `rename-file`、`delete-file`、`move-files`、`get-file-info`；
  `projects.rs` 补 `get-all-projects`（文件菜单的移动目标）。文件权限按
  `file_profile_rel`、`team_profile_rel`、`project_profile_rel` 三表并集，
  owner/admin/can-edit 任一可写；拒绝统一回 `not-found/object-not-found`。
  改名只碰 live 行；删除写未来 `deleted_at`、清 `file_library_rel` 并在
  同事务入队 `delete-object`；同团队移动重指 `file.project_id`、清失效库
  关系并更新源/目标项目的 `modified_at`。跨团队移动暂回
  `restriction/cross-team-move-unsupported`，等团队与文件 feature
  兼容表移植。改名/删除不发 `:file-deleted` msgbus。rpc 14 条测试、
  pg 1 条 live 往返；workspace 515 passed + 31 ignored；
  fmt/clippy/build/doc 全绿。浏览器已验重命名、同团队移动与删除。

- M23：`crates/rpc/src/commands/files.rs` 与 `crates/pg/src/files.rs` 补
  `get-team-deleted-files`、`permanently-delete-team-files`、
  `restore-deleted-team-files`。列表要团队读权限；两条写命令要编辑权限。
  列表按 `sql:team-deleted-files` 带缩略图与项目分区行号；立即删除只取
  本团队 live 文件，写 `deleted_at = request-at` 并在同事务入队
  `delete-object`；恢复清 `file`、五张子表与相关项目的删除标记。两条写
  命令都回 `progress` 帧加 `end` id set。rpc 19 条测试、pg 1 条 live
  往返；workspace 521 passed + 32 ignored；fmt/clippy/build/doc 全绿。
  Chrome 已验 `/dashboard/deleted` 的删除、恢复、再删除与永久删除。

- M24：`crates/rpc/src/commands/dashboard.rs` 与
  `crates/pg/src/dashboard.rs` 补 `search-files`。团队读权限；SQL 在
  团队关系与项目关系里取 owner/admin/can-edit 的项目，只在 live 文件名上
  做 `ILIKE`，按创建时间升序，返回 revn、项目、时间、共享标记与
  `thumbnail-id`。`search-term` 可选且按 UTF-16 计长不超过 250；缺词
  仍先查团队权限再回 204，越权团队回 `not-found/object-not-found`。
  rpc dashboard 15 条、pg dashboard live 1 条；workspace 525 passed +
  32 ignored；fmt/clippy/build/doc 全绿。Chrome 已验
  `/dashboard/search` 出结果。

- M25：`crates/rpc/src/commands/profile.rs` 与 `crates/pg/src/profile.rs`
  补 `update-profile`、`update-profile-password`、
  `update-profile-notifications`、`update-profile-props`。PG 在事务里锁
  profile；改密验旧密码、Passay 强度与邮箱当密码，成功后只保留当前
  `http_session_v2` 会话；通知整体替换；props 按闭集合并并按 verbose
  transit 字节计 2 MiB 上限。rpc profile 9 条、pg profile live 1 条；
  workspace 537 passed + 33 ignored；Chrome 已验四个设置页。

- M26：`crates/rpc/src/commands/access_token.rs` 与
  `crates/pg/src/access_token.rs` 补 `get-access-tokens`、
  `create-access-token`、`delete-access-token`。列表按
  `expires_at, created_at`，去 `perms`，普通令牌隐藏 `token`，MCP 保留；
  创建签无头 JWE（`iss`/`uid`/`iat`/`tid`），MCP 同事务替换旧 key；
  删除按 `(id, profile_id)`。`SessionClaims` 增 `tid`，
  `TokenCodec`/`TokenResolver` 支持无 `kid`/`ver` 的访问令牌；
  `server` 注册三条命令，`access-tokens` flag 打开时接
  `PgAccessTokenStore`。rpc 7 条 + session 1 条 + rpc auth 1 条 +
  pg live 1 条；workspace 546 passed + 34 ignored；Chrome 已验
  `/settings/integrations` 创建/列表/重生成/删除。

- M27：`crates/rpc/src/commands/webhooks.rs` 与
  `crates/pg/src/webhook_store.rs` 补 `get-webhooks`、
  `create-webhook`、`update-webhook`、`delete-webhook`。列表按 `uri`
  排序并回 Transit URI；创建查 8 条配额后发 3 秒 HEAD；更新只在 URI
  变化时探测并清空错误计数；删除按 hook 所属队伍校验权限。
  `ParamKind::Uri` 新增；`server` 用 `ReqwestTransport` +
  `SsrfPolicy::from_config` 接真实探针；权限复用
  `ProjectStore::team_permissions`。rpc 路由 16 条 + 命令内 3 条 +
  pg live 1 条；workspace 565 passed + 35 ignored。

- M28：`crates/rpc/src/commands/teams.rs` 与 `crates/pg/src/team.rs`
  补团队信息、成员、邀请列表与全部团队写命令。`create-team` 同事务
  写团队、owner、`Drafts` 项目与项目 owner；`delete-team` 只允许
  owner；角色、移出、离开、邀请改角色与删除均按 Clojure 错误码。
  rpc 18 条 + pg live 1 条；workspace 583 passed + 36 ignored。

- M29：`crates/rpc/src/commands/invitations.rs`、
  `crates/pg/src/invitation.rs` 与 `crates/mailer/src/template.rs`
  补邀请创建、复制链接 token 与邀请邮件。邀请行和 `sendmail` 任务同
  事务，5 分钟内重复请求只刷新；邮箱验证关闭时的直入队捷径、组织
  Nitrate、配额与审计仍不接。rpc 18 条 + 命令内 2 条 + mailer 5 条 +
  session 2 条 + pg 单测 3 条 + pg live 1 条；workspace 613 passed +
  37 ignored。

- M30：`crates/rpc/src/commands/verify_token.rs` 与
  `crates/pg/src/verify_token.rs` 补公开邀请接受。匿名回登录/注册
  重定向；登录 profile 按成员 id 或清洗邮箱匹配；PG 在事务内锁邀请
  行、写成员关系、激活 profile、删邀请与访问请求。`Token::decode_claims`
  支持任意 Transit claims。rpc 13 条 + session 新增 3 条 + pg live 2 条；
  workspace 629 passed + 39 ignored。注册邮箱验证与组织邀请仍不接。

- M31：`crates/rpc/src/commands/registration.rs`、`crates/pg/src/registration.rs`
  与 `crates/pg/src/verify_token.rs` 补注册、默认团队、验证邮件与
  `verify-email`。`crates/mailer/src/template.rs` 内嵌注册模板；
  `config` 新增 `enabled_features`/`feature_for_flag` 与四个邮箱配置键；
  `server` 注册两条公开命令并把 `PgSessionCreator` 传给 `verify-token`。
  rpc 注册 16 条 + verify-email 6 条 + config 表对齐 + mailer 2 条 +
  pg live 1 条；workspace 658 passed + 40 ignored。`change-email`/`auth`
  issuer、`climit` 与 profile 级静音阈值仍不接。

- M33：`crates/rpc/src/commands/email_change.rs`、
  `crates/pg/src/email_change.rs` 与 `verify_token` 的 `:change-email`
  补邮箱变更。无 SMTP 时行锁直改；有 SMTP 时按 Clojure 顺序查地址
  冲突、静音/profile 阈值与两地址的全局报告，再排 15 分钟确认信
  （`extra-data` 带 30 天 identity）。公开验证链接不建 session，PG 锁
  profile 后拒绝任何占用。`change-email` 模板内嵌；`server` 接线。
  rpc 10 条 + `verify-token` 新增 4 条 + mailer 2 条 + pg live 1 条；
  workspace 689 passed + 42 ignored；pg live 待本机 PG 起后补跑。

- M34：`crates/rpc/src/commands/comments.rs` 与
  `crates/pg/src/comment.rs` 补评论命令组。`server` 注册 14 条命令；
  权限复用文件关系三表并集，线程读复用 joined 行（首条评论、计数、
  参与者、mentions、position），创建线程锁 file 取 seqn，创建评论锁
  线程合并参与者，改删按作者过滤。rpc 11 条 + 单元 3 条 + pg live 1 条；
  workspace 703 passed + 43 ignored；评论邮件与 share-link 仍不接。

- M0：workspace（`members = ["crates/*"]`、`[workspace.dependencies]` 锁版）、`rust-toolchain.toml`（用 `stable`，
  别把 channel 钉死到具体小版本）、`.gitignore`（`target/`、`fixtures/online/`）、`backend-rust/Makefile`
  （`build/test/fmt/lint/check-offline/capture`，**不接 `scripts/ci`**）
- M1：`crates/transit` reader/writer + `fixtures/gen-transit-corpus.mjs`（用 transit-js 当预言机产样本）
  + 逐字节对拍 + `proptest` round-trip；缓存长度按 UTF-16 code unit 计数；URI 写
  `["~#uri", …]`；待确认项集中在 `crates/transit/TODO-ONLINE.md`
- M2：`crates/errors` 的 `ErrorType`/`ErrorCode`/`Cause`/`HttpError`，分支逐条对齐
  `backend/src/app/http/errors.clj`；`IntoResponse` 用 verbose transit；`crates/config` 的
  `PENPOT_*` 键表/类型解码/flag 派生/`unknown` → `pending` / `unrecognized`；flag、
  `schema:config`、PG hint 三张源码表各有 diff 测试。
- M3：`crates/rpc` 的 `context / registry / params / response / router` 与本地 `main`。三组路由、
  4 条 308 重定向、GET/HEAD 的 `get-` 检查早于命令查找、默认 `AuthPolicy` 要求登录、三条鉴权错误、
  query/transit body 合并、薄参数 schema、`nil`→204、compact/verbose transit、SSE 固定帧、
  `x-shared-key`/`x-client`、CORS（allowlist + 预检 204）、IP 优先级（含 socket peer）。
  29 条 `oneshot` + 3 条 `tests/clj_contract.rs`；完整 workspace 门禁 142 例通过。multipart 因缺 `multer` 未接，
  真实会话/事务/长连接 SSE 分别留 M4/M5/M7。
- M4：`crates/session` 的 `key / aes_kw / jwe / claims / cookie / error`。
  HKDF 用 `SimpleHkdf<Blake2b512>`（BLAKE2b 非 eager hash），输出与 OpenSSL
  `hkdfSync("blake2b512", …)` 一致；RFC 3394 三条标准向量通过；JWE 五段严格校验、AAD 为
  protected 段、IV 12B、tag 16B；`Token::verify` 先 `exp` 后 `iss` 且 `exp == now` 有效；
  cookie 走 Java 的 RFC 1123（日不补零）。`fixtures/gen-jwe-vector.mjs` 产 Node/OpenSSL 向量，
  Rust 编码端逐字节匹配、解码端解出 claims；`tests/buddy_vector.rs` 是 C1 钩子（`#[ignore]`）。
  50 条 crate 测试；workspace 全量 192 条通过 + 1 ignored。真实 buddy 向量仍待 C1。
- M5：`crates/storage` 的 `content / error / fs / gc / metadata / object / path / repository /
  s3 / service / store`。11 bucket 闭包 metadata 与双编码、BLAKE2b-256、先 `pending` 后 `valid`
  的写入顺序、dedup hit/repair/miss/skip、软删除与过期读取、FS 原子替换、S3 环境变量与 presign、
  GC 三态阈值与 SQL 常量。crate 45 条通过 + 1 ignored；workspace 237 条通过 + 2 ignored。
  真实 S3 桶用 `PENPOT_TEST_S3_BUCKET` + AWS 凭证解锁；`sqlx` 仓储与 GC 执行器见 M12/M13，
  live PG 仍未验。
- M6：`crates/worker` 的 `cron / dispatcher / error / handler / queue / repository / runner /
  task / tasks`。Quartz 六段加可选 year、六态 task 状态机、Transit JSONB props、5 分钟丢失重排、
  24 小时 orphan 失败、按优先级认领、`tenant:queue` 分组与 Transit payload；runner 复核
  scheduled 时间、按 `retry_num` 指数退避，未知 handler 按 Clojure 行为完成。五个 offline
  handler 全部经 trait 注入。`RedisTaskQueue` 用 RPUSH 发布连接与 BLPOP 连接池支持并行
  runner。crate 68 条默认测试 + 5 条 Redis live；workspace 338 条通过 + 14 ignored。
  `sqlx` 与混合集群验证仍留到 live PG/devenv。
- M7：`crates/ws` 的 `bus / error / heartbeat / protocol / redis / server`。`prefix_topic` 为
  `<tenant>.<topic>`；`InMemoryBus` 复刻首订阅/末退订与幂等清理；协议覆盖
  subscribe-file/subscribe-team/unsubscribe-file/pointer-update/broadcast/keepalive，
  team 组织 topic、presence、发送者字段与回环过滤；服务端校验 session-id、鉴权、
  RFC 6455 accept、Transit 文本帧与 5 秒心跳（3 个未答 ping 后 8802 关闭）。
  `RedisBusClient` 用发布/订阅双连接，首订阅开通道、末退订关通道，断线按退避重连并
  重订阅。crate 33 条默认测试 + 7 条 Redis live；workspace 337 条通过 + 9 ignored。
  浏览器联调、混合集群对拍与强制断线自动化仍待补，设计见 `crates/ws/tests/DESIGN.md`。
- M9：`crates/rpc/src/auth.rs` 的 `TokenResolver`。凭据顺序照 `wrap-auth`：cookie 先于
  `Authorization`，空 cookie 视为没有；`Bearer` 解析会话令牌（kid/ver=1、iss
  `authentication`、按 `:sid` 查 `http_session_v2`、idle 7 天），`Token` 解析访问令牌
  （iss `access-token`、按 `:tid` 查 `access_token`）。解码失败降级为未认证，存储错误
  上抛 500。`SessionStore`/`AccessTokenStore` 是 trait，`rpc` 不依赖 sqlx。
  `session::decode_header` 补上 `decode-header` 语义。16 条 auth 单测 + 10 条 oneshot；
  workspace 366 条通过 + 14 ignored。PG 存储、cookie 续期写回与 `::actoken/type` 未做。
- M10：`crates/db` 的 `DbOptions`（Hikari 默认 + 300s 两条会话超时）、懒连接池、
  `read_only` 会话、`table_name`/`snake_case` 与 `DbError → Cause`；`crates/pg` 的
  `PgSessionStore`（`http_session_v2`，跳过空 profile）与 `PgAccessTokenStore`
  （`access_token`，过滤过期行）。鉴权 trait 全部改 async。`sqlx` 固定 `=0.9.0`，
  只开 `runtime-tokio`/`postgres`/`uuid`。db 11 条单测 + doc test；pg 2 条 live
  `#[ignore]`；workspace 378 条通过 + 18 ignored。live PG 实跑与示例二进制接线未做。
- M11：`crates/pg/src/task.rs` 的 `PgTaskRepository`。`worker::DispatchBatch`
  让 dispatcher 的丢失重排、orphan 清理、`FOR UPDATE SKIP LOCKED` 认领与
  `mark_scheduled` 共用一个事务；空批次 commit，Redis 失败回滚。行映射把 `props::text`
  交给 verbose Transit，时间戳统一毫秒；`get`/`mark_running`/`save` 对齐
  `app.worker.runner`，`insert` 对齐 `sql:insert-new-task`（`$3::text::jsonb`）。
  pg 4 条单测 + 1 条 live `#[ignore]` 往返；worker 2 条 batch commit 测试；
  workspace 384 条通过 + 19 ignored。live PG 与混合集群未验。
- M12：`crates/pg/src/storage.rs` 的 `PgStorageRepository`。`get_valid` 只认
  `status='valid'` 且 `deleted_at IS NULL`；`find_dedup` 用 `UNION ALL` 同时匹配
  legacy `~:hash`/`~:bucket` 与 plain `hash`/`bucket`；`insert` 写 `deleted_at`
  （对应模型的 `expired_at`）、`touched_at`、`status`、`created_at`；
  `promote`/`set_touched`/`soft_delete` 对齐 `app.storage` 的三条更新。metadata 默认
  verbose Transit，可切 plain JSON；读取走 `metadata::text` 解码，时间戳统一毫秒。
  pg 4 条 storage 单测 + 1 条 live `#[ignore]` 往返。
- M13：`crates/storage/src/gc_runner.rs` 的 `StorageGc`。pending、touched、deleted
  三个循环默认 100/10/25 行；`GcTransaction` 把选择、更新、删除与提交放在同一事务，
  `GcReport` 记录 reclaim/freeze/delete/defer/abandon 与 blob 失败。touched 按 bucket
  查六个引用表，poison 行延后一天；deleted 在事务内批量删 blob，失败
  `deletion_attempts+1` 并延后一天，第 7 次放弃。`crates/pg/src/storage_gc.rs` 的
  `PgStorageGcRepository` 提供三组 `FOR UPDATE SKIP LOCKED` 与所有更新语句。
  storage 7 条 `gc_runner` 单测 + pg 1 条 live `#[ignore]`（pending 行与 blob 回收）。
- M14：`crates/pg/src/task_services.rs` 的 `PgTasksGc` 与 `PgSessionGc`。
  `tasks-gc` 在事务内执行 `worker::SQL_TASKS_GC`，`rollback?` 为真时执行后回滚；
  默认最小年龄 7 天。`session-gc` 用 idle/absolute 两条阈值删除 `http_session_v2`，
  absolute 小于 idle 时在连库前拒绝。pg 2 条单测 + 2 条 live `#[ignore]`。
- M15：`crates/httpclient` 的 `SsrfPolicy`（http/https、全部地址逐一检查、白名单与追加
  CIDR）与 `ReqwestTransport`（禁重定向、无系统代理、4s 超时、校验地址固定）。
  `crates/pg/src/webhook.rs` 的 `PgWebhookRunner` 生成 JSON/transit/form body，200/204
  成功，其余 `unexpected-status:<code>`，每次投递写 `webhook_delivery`，三次失败停用。
  httpclient 12 条 + pg 7 条单测，2 条 live `#[ignore]`。
- M16：`crates/pg/src/objects_gc.rs` 的 `PgObjectsGc`。按 `deletion-proc-vars`
  的 11 个 procedure 顺序逐段提交事务，每段先关 deletion protection，再分块循环到
  0；`chunk-size` 默认 100，`skip-delay` 把软删时间戳推到 3650 天后。上传会话先删
  chunk 映射并 touch 存储对象；profile 只级联 owned teams，team/project/file 按
  Clojure `delete-object` 软删子行。touch 用墙钟 `now()`，软删用运行时间戳；
  `file_data.metadata->>'storage-ref-id'` 非法时报错。pg 6 条单测 + 1 条 live
  `#[ignore]`（会清空库内所有待清软删行，需一次性数据库）。
- M17：`crates/mailer` 的 `SmtpMailer`、`SmtpClient`、`Email`/`SmtpConfig`。
  `smtp` 关闭时不连网，`log-emails` 只写有界摘要；8 个 SMTP 键进入 `config`。
  Transit 邮件先校验 ASCII 地址与头部（拒绝 CR/LF 注入），Bcc 只做 envelope
  收件人；MIME 支持 mixed/alternative、文本附件、随机边界与 25 MiB 上限。
  SMTP 支持隐式 TLS 和必须成功的 STARTTLS、AUTH PLAIN/LOGIN、点填充、
  4 KiB 单行/64 KiB 总回复上限与 30s 超时。mailer 37 条测试 + 1 条 live
  `#[ignore]`（`PENPOT_TEST_SMTP_*` 指向一次性收件箱）。

**C. devenv 起来后采集（一次采完，回填 `fixtures/`）**

| ID | 采什么 | 用途 |
| --- | --- | --- |
| C1 | 登录取 cookie `auth-token` + 该实例 `PENPOT_SECRET_KEY` + 对应 `http_session_v2` 行 | M4 JWE 兼容性定案 |
| C2 | 真实应答语料：`get-profile`、`get-teams`、`get-project-files`、`get-file`、一条 204、一条 multipart | M1 T1.6 定案 CLJ 写侧形态（`~u` vs `["~#uuid",…]`、`~m` vs `["~#inst",…]`） |
| C3 | `scripts/db-schema` → `api/schema/schema.sql` + `tables.json` | M5/M6 表列真名与类型（S3） |
| C4 | 带 `enable-backend-openapi-doc` 抓 `GET /api/main/doc/openapi.json` | M8 契约输入（S2） |

**硬规则**：真 token / secret / DB 凭据**不进 git**；`fixtures/online/` 走 `.gitignore` + `make capture` 本机重生成；
采集用一次性账号，用完软删，不动既有资料；不 `drop-devenv`、不 `docker compose down -v`、不删共享 volume。

## 5. 契约事实速查（完整版 + 出处见 `PLAN.md` §2）

**Transit+JSON**（本地 transit-js 实测）

- map = 紧凑数组带 `^ ` 头，重复 referent 走 `^N` 缓存：`["^ ","~:a",1,"~:b",["^ ","~:c","x"]]`
- 标量 tag：`~:kw`、`~u<uuid>`、`~m<millis>`、`~n<bigint>`、`~$`（歧义串）、`~b<base64>`
- **vector 与 array 不对称**：后端所有 vector 应答写 `["~#list",[...]]`；裸 JSON 数组是 array。读者两者都要接，写者按 CLJ 语义
- 后端 handler 表在 `common/src/app/common/transit.cljc`：`ordered-map`/`ordered-set`/`m`/`uri`（读写）、
  `duration`/`file`/`path`（JVM）、`n`/`u`（CLJS 只读）、`penpot/pointer`（rep `[id meta]`）
- 数据侧另有：`~#shape`/`~#point`/`~#matrix`/`~#rect`/`~#penpot/fills`/`~#penpot/path-data`（`~b`，28 字节小端段）/
  `~#penpot/objects-map/v2`（值是**嵌套 transit 字符串**，必须独立 reader 以免破坏外层缓存）/`~#with-meta`
- 参考实现：`frontend-nextjs/lib/transit.ts` + `lib/transit.test.ts`（含两条专门打缓存语义的用例）

**HTTP/RPC**（`backend/src/app/rpc.clj`、`http/errors.clj`）

- 路由三组：`/api/main/methods/:name`、别名 `/api/rpc/command/:name`、`/api/management/methods/:name`（shared-key）
- **GET 只允许 `get-` 前缀**，否则 `restriction/method-not-allowed`；该检查早于命令查找，
  所以 `GET` 未知的非 `get-` 名字也是 405。未知的 `get-` 命令 → `:not-found`
- 身份优先级：`::session/profile-id` → `::actoken/profile-id` → `auth key-id`（有 key-id 无身份 = 匿名 `uuid/zero`）
- `Identity.auth_session_id` 存 `http_session_v2.id`（只有会话令牌才有）；它和
  `CommandContext.session_id`（客户端 `x-session-id` 标签页 id）不是一回事，
  `update-profile-password` 靠它保留当前会话、删除其余会话
- `nil` → **204**；`::http/status`/`::http/headers` 挂在 meta；stream 缺 content-type 补 `application/octet-stream`；SSE 独立分支
- 中间件**必须同序**：`authentication → params-validation → nitrate-sso → audit → rlimit → metrics → climit → retry → cond → db-transaction`
- 错误 body = `ex-data`（`:type/:code/:hint/…`）；状态映射 401/403/405/400/409/413/**429 `:rate-limit`**/404/500/503（两条 nitrate）

**会话令牌**（`app/tokens.clj`、`app/setup/keys.clj`、`app/http/session.clj`）

- claims `{:iss "authentication" :aud "penpot" :sid :iat :uid :sso-provider-id? :sso-session-id? :exp?}`，header `{:kid 1 :ver 1}`
- payload = transit 编码 → `jwe/encrypt` `:alg :a256kw :enc :a256gcm`
- key = `HKDF(alg :hkdf, digest :blake2b-512, key=secret-key, salt="tokens", size=32)`
- HKDF 的 `info` 为空；BLAKE2b-512 的 BlockSize 是 128、Output 是 64。Rust 侧用 `SimpleHkdf`
  （`SimpleHmac`），输出已与 OpenSSL `hkdfSync("blake2b512", …)` 对齐
- verify：`exp` 已过 → `:validation/:invalid-token :reason :token-expired`；`iss` 不符 → `:invalid-issuer`
- `exp == now` 仍有效（Clojure 用严格 `is-before?`）；`exp` 检查先于 `iss`；缺 `exp` 不判过期
- cookie：idle 7 天、absolute 30 天、renewal 6 小时；`Expires = modified-at + idle`；
  `Comment = "Renewal at: <RFC1123>"`；`SameSite` 是 `cors → None`、否则 `strict → Strict`、否则 `Lax`；
  清除只写 `Path=/` + `Max-Age=0`。RFC1123 的日号 CLJ 不补零（`Sun, 5 Nov …`），CLJS 补零
- 会话表是 **`http_session_v2`**（`0155-drop-http-session-table.sql` 已删旧表）——旧文档写 `http_session` 是过期措辞

**worker / storage**

- `task.props` 是 **jsonb + transit**（`db/tjson`），**不是 Fressian** → worker 只需 transit
- dispatcher `FOR UPDATE SKIP LOCKED` + `tenant:queue` RPUSH + 丢失重排；runner BLPOP + parallelism + `::retry`；17 任务 / 10 条 Quartz 6 段 cron
- `storage_object`：统一闭包 metadata schema、11 canonical bucket、hash 去重、`status/deletion_attempts`、`:fs`/`:s3` + 遗留别名 `:assets-fs`/`:assets-s3`；Rust 侧已落 `crates/storage` 的仓储、三阶段 GC 执行器、`crates/pg` 的适配器与 `objects-gc` 服务（真实桶/live PG 待验；运行接线仍未做）
- **file data blob = Fressian v4/v5（`app.common.fressian`）**：M35 起 `crates/fdata` 只读解码
  v1/v3/v4/v5（含 pointer-map 与 objects-map）；写入、`add-file-transient-changes`、binfile、
  files 写路径、thumbnails、nitrate 仍列入 M8 排除

**ws / msgbus**

- 路由 `/ws/notifications`，query 必须带合法 `session-id`；无 profile → 401，非 upgrade → 400。
- 客户端类型 `subscribe-file`/`subscribe-team`/`unsubscribe-file`/`pointer-update`/`broadcast`/
  `keepalive`；服务端事件 `join-file`/`leave-file`/`presence`/`disconnect`/`error`。
- 订阅 `profile-id` 与 `uuid/zero`（profile 通道），team 加组织 topic，file 单独 topic；
  本 session 的消息不回流。缓冲 profile 16、scope 64、输出/输入 64；入站上限
  1 MiB/消息、256 KiB/帧。
- 心跳 5 秒，payload 是 8 字节大端序号；最多 3 个未答 ping，关闭码 8802。

**体量参考**：`backend/src` 171 文件 / 46,151 行；`common/src` 156 CLJC / 55,433 行；RPC 189 命令
（160 需鉴权 / 29 公开；183 有 params schema，**仅 50 有 result schema**）；168 个 SQL 迁移文件。

## 6. 关键路径索引

| 内容 | 路径 |
| --- | --- |
| 执行计划（里程碑 M0–M8、契约、风险、红线） | `backend-rust/PLAN.md` |
| 服务规划与门禁说明 | `backend-rust/README.md` |
| 总计划（阶段 F/B、里程碑、执行记录） | `rewrite.md`（本轮记录 §7.159） |
| Transit 后端事实来源 | `common/src/app/common/transit.cljc` |
| Transit 参考移植 + 用例 | `frontend-nextjs/lib/transit.ts`、`frontend-nextjs/lib/transit.test.ts` |
| RPC 分发/错误/中间件 | `backend/src/app/rpc.clj`、`backend/src/app/http/errors.clj` |
| 会话/JWE | `backend/src/app/http/session.clj`、`backend/src/app/tokens.clj`、`backend/src/app/setup/keys.clj` |
| worker | `backend/src/app/worker.clj`、`backend/src/app/worker/{dispatcher,runner,cron,executor}.clj`、`backend/src/app/main.clj`（registry + cron 表） |
| storage | `backend/src/app/storage.clj`、`backend/src/app/storage/*.clj`（含 `schema.clj` 的 bucket/metadata 闭包） |
| WS/msgbus | `backend/src/app/http/websocket.clj`、`backend/src/app/msgbus.clj` |
| 命令清单（S1） | `frontend-nextjs/packages/api-types/rpc-inventory.json` |

## 7. 未决 / 需要用户点头的事

1. C1/C2 采集是否允许用一次性新账号登录（历轮做法如此），以及是否允许
   `enable-backend-openapi-doc` 起后端。
2. M3 的 multipart 需要 axum 的 `multipart` feature 与 `multer` crate；本地缓存没有，
   需要一次联网拉依赖的批准，或推迟到 C2 采集同批处理。
3. M7 的 Redis live 用例已落地；浏览器两标签页、Clojure/Rust 混合集群与强制断线重连
   的自动化仍未验。设计见 `crates/ws/tests/DESIGN.md`。
4. M6 的 Redis `TaskQueue` 已落地并验过 FIFO、超时、并行 pop 与 push 不阻塞；PG 仓储和
   Clojure/Rust 混合集群仍缺 live PostgreSQL。

已定（M0）：`Cargo.lock` 入库；`rust-toolchain.toml` 用 `stable`；`rewrite.md` 保留 B/M 双编号。

M5 起 workspace `rust-version = "1.91"`：`aws-sdk-s3 1.123` 与 `aws-config 1.8` 的声明下限。
