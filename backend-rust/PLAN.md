# backend-rust 开发计划（**已批准** · 实现但不接入部署）

本文件是阶段 B 的执行计划。2026-10-16 决策已定（见 §8）；M0–M7 代码主干、M9 鉴权接线、
M10 `db`/`pg` 基础、M11 worker PG 仓储、M12 storage PG 仓储与 M13 storage GC 执行器
已落地，M14 的 `tasks-gc`/`session-gc`、M15 的 `run-webhook`、M16 的
`objects-gc`、M17 的 `mailer`、M18 的登录纵切、M19 的仪表盘只读命令、
M20 的内置模板、M21 的项目写操作、M22 的文件元数据写操作、M23 的团队
回收站、M24 的文件搜索、M25 的设置页资料写操作、M26 的访问令牌与
MCP key、M27 的团队 webhook 设置、M28 的团队/成员/邀请管理与 M29 的
团队邀请创建和邀请邮件、M30 的邀请接受 `verify-token`、M31 的注册与
邮箱验证闭环、M32 的密码恢复、M33 的资料邮箱变更、M34 的文件评论、
M35 的文件打开只读纵切、M36 的 storage 文件数据读取、M37 的文件
ETag/304 与 M38 的文件 feature 兼容检查也已接上；M39–M63 的查看器、
文件库、快照、团队列表与 SSO 切片已接上
（2026-11-30），live SMTP 验证与 M8 仍
不交付。换机器后的上下文快照见
`backend-rust/HANDOFF.md`。

## 0. 约束（已确认）

| 约束 | 含义 |
| --- | --- |
| **实现但不接入部署**（门禁新口径） | `backend-rust` 可以写实现与测试；但不接 nginx/反代、不加灰度开关、不改 `docker/`、不改根 `package.json`/`pnpm-workspace.yaml`、不改 `scripts/ci` 现有 target。服务只能本地 `cargo run`；任何流量切换另立决策 |
| Web 框架 = **axum** | HTTP/WS 服务一律 axum + tokio；不引入 actix/rocket |
| crate 名**不加任何前缀** | 目录 `crates/<短名>`（无 `pp-`、无 `penpot-`） |
| 不改 `backend/` / `common/` | 只读参照。若需要后端补 `::sm/result` 之类，先登记、单独批准 |
| 提交 | 默认**不 commit**（等你明确要求）；要求时一个里程碑一个 commit（`backend-rust: <scope> …`）、只 commit 不 push、过 `scripts/check-commit` |

---

## 1. 环境与可行性（旧机器实测，非推测）

> ⚠️ 本节是**分机器**的事实。换新机器后先跑 §10 的「换机器自检」再开工；docker/JVM/PG 在新机器上可用，
> 因此下表标为受阻的四项采集（§10 C1–C4）应在新机器补齐。

| 项 | 实测结果 | 对计划的影响 |
| --- | --- | --- |
| rustc / cargo | 1.98.0（`~/.cargo/bin`） | 可用 |
| registry | `.cargo/config.toml` 把 crates-io 换到 `sparse+https://rsproxy.cn/index/`；crates.io 直连 TLS 被拦，`static.crates.io` 通 | 依赖必须优先选用**本地已缓存版本**，并锁进 `Cargo.lock` |
| 已缓存关键依赖 | axum 0.8.9、tokio 1.53.1、tower-http 0.6.11、sqlx 0.9.0/0.8.6、redis 0.27.6、tokio-tungstenite 0.28.0、uuid 1.26.1、chrono 0.4.45、indexmap 2.14.2、tracing 0.1.44、thiserror 2.0.21、proptest 1.11、aws-sdk-s3 1.123、reqwest 0.13.5、mime、url、hex、base64 0.23.1；密码学以 digest-0.10 一代为准：aes 0.8.4、aes-gcm 0.10.3、hkdf 0.12.4、blake2 0.10.6、hmac 0.12.1、httpdate 1.0.3、zeroize 1.8 | M0–M7 实际声明的依赖均可离线构建。`redis 0.27.6` 已联网拉取一次并锁进 `Cargo.lock`，M7 的 `RedisBusClient` 可离线编译。`aes-kw 0.3.1` 需要未缓存的 `aes 0.9`/`cipher 0.5`，故 AES-KW 自带实现 |
| docker | **不存在**（`docker: command not found`） | devenv 起不来 |
| PostgreSQL | `localhost:5433` 拒绝连接 | S3（DDL 快照）、任何 sqlx/`query!` 编译期校验受阻 |
| Clojure CLI / JVM | 未见可用 | S2（OpenAPI 快照）、JWE 测试向量生成受阻 |
| Transit 预言机 | `frontend-nextjs/node_modules/transit-js` **可用**，已实测产出真实线格式；`lib/transit.ts` + `lib/transit.test.ts` 是已对真实后端验证过的移植参考 | **不需要后端也能生成 transit 金样本**（关键发现） |

结论：本阶段只排「纯逻辑 + 离线可自证」的代码。凡需要活 PG/Redis/JVM 的验证，代码照写、测试标 `#[ignore]` 并写清解锁条件。

---

## 2. 已核对的契约事实（后续代码的依据）

### 2.1 Transit+JSON 线格式（本地 oracle 实测）

| 事实 | 实测样本 |
| --- | --- |
| map = 紧凑数组 + `^ ` 头，键走缓存 | `["^ ","~:a",1,"~:b",["^ ","~:c","x"]]` |
| 重复 referent 写成 `^N` 缓存引用 | `lib/transit.test.ts` 断言 `,"\^\d` 出现 |
| 顶层标量被 quote 包裹 | `nil` → `["~#'",null]`；`~m1700000000000` → `["~#'","~m1700000000000"]`（transit-js writer 复用所致，实现期需定案） |
| 关键字 / 歧义串 / 二进制 | `~:a/b`、`~$sym`、`~b<base64>` |
| Penpot 标量 tag | `~u<uuid>`、`~m<millis>`、`~n<bigint>` |
| **vector 与 array 不对称** | CLJS JS 数组写成 `[1,2,3]`，而后端把所有 **vector 应答**写成 `["~#list",[...]]`（F5.1 实测：缺 `list` reader 会让整个 dashboard 空白） |

后端注册的 handler（`common/src/app/common/transit.cljc`）逐条：

| tag | 类/来源 | 读 | 写 |
| --- | --- | --- | --- |
| `file`、`path` | JVM only | ✓ | ✓ |
| `n`、`u` | CLJS only（parseInt / parse-uuid） | ✓ | — |
| `duration` | JVM `Duration`，rep = millis | ✓ | ✓ |
| `m` | `Instant`/`OffsetDateTime`/`js/Date`，rep = `(str inst-ms)` | ✓ | ✓ |
| `ordered-map`、`ordered-set` | LinkedMap/LinkedSet，rep = vec | ✓ | ✓ |
| `penpot/pointer` | `Pointer`，rep = `[id meta]` | ✓ | — |
| `uri` | `app.common.uri`，rep = str | ✓ | ✓ |

数据侧另有（`lib/transit.ts` + `objects_map.cljc` + 测试）：`~#shape`、`~#point`、`~#matrix`、`~#rect`、`~#penpot/fills`、`~#penpot/path-data`（rep 为 `~b` 二进制，28 字节小端段）、`~#penpot/objects-map/v2`（值是**嵌套 transit 字符串**，必须用独立 reader 解码以免破坏外层缓存）、`~#with-meta`。

> 待确认（T1.6）：同一语义在 CLJ 写侧的形态可能不同（例如 UUID 是否写 `~u` 还是
> `["~#uuid",…]`）。仓库内无真实应答语料，需一次后端采样定案；不影响编译，影响兼容性断言。
> 完整清单见 `crates/transit/TODO-ONLINE.md`。

### 2.2 RPC / HTTP 语义（`backend/src/app/rpc.clj`、`http/errors.clj`）

- 路由三组：`/api/main/methods/:name`、别名 `/api/rpc/command/:name`、`/api/management/methods/:name`（`shared-key` 鉴权）；另有 `/api/main/doc[/openapi.json]`。
- **GET 只允许 `get-` 前缀**，否则 `restriction/method-not-allowed`（在 handler 之前判定）。
- 请求头：`accept: application/transit+json,text/event-stream,*/*`、`x-session-id`、`x-external-session-id`、`x-event-origin`，加 `client-header-check`。
- 身份优先级：`::session/profile-id` → `::actoken/profile-id` → `auth key-id`（有 key-id 而无身份时匿名 = `uuid/zero`）；`auth-type` ∈ `:session | :token`（token 带 `token-perms`）。
- 应答：`nil` → **204**；`::http/status`/`::http/headers` 挂在 meta；stream body 缺 content-type 时补 `application/octet-stream`；SSE（`text/event-stream`）是独立分支。
- 中间件顺序（逐层，必须同序复刻）：`authentication → params-validation → nitrate-sso → audit → rlimit → metrics → climit → retry → cond → db-transaction`。
- 错误 → 状态：401/403/405/400/409/413/**429（body `{:type :rate-limit ...}`）**/404/500（`:server-error/:assertion`）/503（`nitrate-unavailable`、`nitrate-not-configured`）；body 一律是 `ex-data`（`:type/:code/:hint/...`）。

### 2.3 会话令牌（`app/tokens.clj`、`app/setup/keys.clj`、`app/http/session.clj`）

- `claims = {:iss "authentication" :aud "penpot" :sid :iat :uid :sso-provider-id? :sso-session-id? :exp?}`，`header = {:kid 1 :ver 1}`。
- payload = **transit 编码**（`t/encode`，`:type :json`），再 `buddy.sign.jwe/encrypt`，`:alg :a256kw :enc :a256gcm`。
- 密钥 = `HKDF(alg :hkdf, digest :blake2b-512, key=secret-key, salt="tokens", size=32)`。
- `verify`：`exp` 已过 → `:validation/:invalid-token :reason :token-expired`；`iss` 不符 → `:invalid-issuer`。
- 会话状态在 **`http_session_v2`**（`0155-drop-http-session-table.sql` 已删旧表）→ `rewrite.md` 与本目录 README 的 `http_session` 措辞需订正。
- 已落地细节（M4）：HKDF 的 `info` 为空、BLAKE2b-512 的 BlockSize 为 128；`exp == now` 仍算有效
  （Clojure 用严格早于）；`exp` 检查先于 `iss`；cookie 默认 idle 7 天、absolute 30 天、renewal 6 小时，
  `SameSite` 由 `cors > strict > lax` 决定，`Expires = modified-at + idle`，`Comment = "Renewal at: …"`。
- 兼容性现状：HKDF 与 A256KW/A256GCM 往返已用 **Node/OpenSSL 第二实现**逐字节对拍
  （`crates/session/fixtures/gen-jwe-vector.mjs`）。**buddy 逐字节兼容仍待 C1**，仓库内没有真实向量。

### 2.4 后续里程碑相关（先登记，不在本轮实现）

- `task.props` 是 **jsonb + transit**（`db/tjson`），不是 Fressian → worker 只需 transit 解码。
- dispatcher：`FOR UPDATE SKIP LOCKED` 认领 + `tenant:queue` RPUSH + 丢失任务重排；runner：BLPOP + parallelism + `::retry` 语义；17 个任务、10 条 Quartz 6 段 cron。
- `storage_object`：统一闭包 metadata schema、11 个 canonical bucket、按 hash 去重、`status/deletion_attempts`、`:fs`/`:s3` + 遗留别名 `:assets-fs`/`:assets-s3`。
- file data blob = **Fressian v4/v5**（`app.common.fressian`，JVM 专有，无 Rust 实现）→ 本阶段明确不碰。

---

## 3. 工作区设计（无 `pp-` 前缀）

```
backend-rust/
├── Cargo.toml              # [workspace] members = ["crates/*"] + [workspace.dependencies] 锁版
├── Cargo.lock              # 提交，保证离线可构建
├── rust-toolchain.toml     # channel = "stable"（不钉小版本）
├── .gitignore              # target/
├── fixtures/               # transit 金样本（transit-js 生成）+ JWE 向量（待采集）
└── crates/
    ├── transit/            # Transit+JSON reader/writer、缓存、Penpot 标签
    ├── errors/             # ex-data 模型 → HTTP status/body（axum IntoResponse）
    ├── config/             # PENPOT_* env + flags（enable-/disable-）
    ├── session/            # JWE a256kw+a256gcm + HKDF-BLAKE2b512、claims、verify、cookie（纯算法，无 DB）
    ├── db/                 # sqlx 池、kebab→snake 命名、事务包装（运行时查询，不用 query! 宏）
    ├── storage/            # metadata schema、bucket、去重、GC 状态机、ObjectStore trait + fs/s3
    ├── worker/             # cron 解析、task 状态机、dispatcher SQL、runner 循环、retry/dedupe
    ├── ws/                 # msgbus、协议、axum WebSocket、RedisBusClient + InMemoryBus
    └── rpc/                # bin：axum 服务（路由 + 中间件管道 + Registry），仅本地监听 6061
```

依赖方向：`rpc → {transit, errors, config, session, db, storage, worker, ws}`；下层 crate 之间互不引用（除 `errors`/`config` 这类叶子）。

---

## 4. 里程碑与任务分解

### M0 — 工作区基线（1 人日，全离线）

- T0.1 workspace、`rust-toolchain.toml`、`[workspace.dependencies]` 按缓存版本锁定、`.gitignore`
- T0.2 `backend-rust/Makefile`：`build` / `test` / `fmt` / `lint`（`clippy -- -D warnings`）/ `check-offline`；**不接 `scripts/ci`**
- T0.3 更新 `backend-rust/README.md`：crate 命名表、「只写代码不承接流量」边界、`http_session` → `http_session_v2` 订正
- 落地（2026-11-24）：工作区、锁文件、stable 工具链、`.gitignore` 与 `Makefile` 已就位；`serde_json` 打开
  `float_roundtrip`；若干 malformed 用例按 JSON/transit 规范改正。

DoD：`make build && make test && make lint` 绿；`cargo build --offline` 绿；README 与本文一致。

### M1 — `transit`（5–8 人日，关键路径，✅ 代码完成，T1.6 待线上语料）

现状（2026-11-24）：reader/writer/value/cache、103 条 transit-js 金样本、畸形输入与 proptest
round-trip 已落地；`TODO-ONLINE.md` 已写清 10 项待确认形态。真实应答语料（C2）仍待 devenv，
它只影响字节兼容断言，不影响 M1 的代码与离线验收。

- T1.1 标签/handler 表定稿（`transit.cljc` + `transit.ts` + 本地 transit-js 源码）
- T1.2 Value 模型（**已定：自建 enum**，不用 `serde_json::Value` 打标）：`Keyword` / `Str` /
  `Uuid` / `Instant` / `Duration` / `BigInteger` / `Uri` / `Binary` / `List(vector)` / `Array` / `Set` /
  `OrderedMap` / `OrderedSet` / `Pointer` / `Tagged`；**vector 与 array 必须是不同变体**
  （后端 vector 应答写 `~#list`，裸 JSON 数组是 transit array，读者两者都要接）
  - `CacheRef` 不建独立变体：`^N` 在解码时立即解析，值模型只保留解析后的值。
    `Value::Quoted` 只用于写侧；`~#'` 读回是 identity。
- T1.3 reader：`^ ` map 头、`^N` 缓存、`~u/~m/~n/~:、~$、~b`、`~#list/set/ordered-*/with-meta/'`、嵌套 `penpot/objects-map/v2`（独立 reader，隔离缓存）、`penpot/path-data`
- T1.4 writer：关键字键、缓存注册策略、vector → `~#list`、与 CLJS/CLJ 写侧形态对齐
  - 缓存长度按 **UTF-16 code unit** 计数，与 JavaScript/Java 的 `String.length` 一致
    （非 ASCII referent 用字节数或 Rust 字符数都会错位）；单字符 tag 的判定同规则。
  - URI 写 `["~#uri", …]`，对齐 `transit.cljc` 的 `:id "uri"`；`~r` 仅在读取时接受并归一。
- T1.5 `fixtures/gen-transit-corpus.mjs`：用 transit-js 作预言机批量产样本（含 ≥60 条：标量、嵌套 map、vector、pointer、objects-map、path-data、with-meta）→ Rust 逐字节对拍 + `proptest` round-trip
- T1.6 兼容性缺口清单：把「需真实后端才能定案」的形态（`~u` vs `~#uuid` 等）写成 `crates/transit/TODO-ONLINE.md`，不靠猜实现
  - 已落地：10 项待确认 + 4 项离线定案的设计。

DoD：语料逐字节一致；round-trip 1000 例；畸形输入返回结构化错误、零 panic。三项均已在离线验收。
红线：不得为「测试跑通」而偏离 `transit.cljc` 的标签定义。

### M2 — `errors` + `config`（3–4 人日）✅（2026-11-24）

- T2.1 ✅ `crates/errors`：`ErrorType`/`ErrorCode` + `ex-data` → status/body，逐分支对照
  `app/http/errors.clj`（401/403/405/400/409/413/429/404/500/503/504 全覆盖）。
  `Cause` 区分受控错误、PG、IO、`Completion/ExecutionException` 包装与无 `ex-data` 的异常；
  `:rate-limit` 的 body 固定四键（缺值写 nil），`:concurrency-limit` 走 429 + headers 无 body。
  请求体统一用 `Value` 保留未知 `ex-data` 键，只删 `errors.clj` 明确删除的键。
- T2.2 ✅ axum `IntoResponse`：map body 用 `transit::encode_verbose`（对齐
  `t/encode-str body {:type :json-verbose}`），标 `application/transit+json`；无 body 分支只发状态与 headers。
  为此给 `transit` 补了 verbose writer（15 条单测 + transit-js 对拍）。
- T2.3 ✅ `crates/config`：`PENPOT_*` 键表 18 项（secret-key、auth-token-cookie-*、public-uri、
  host、tenant、is-saas、objects-storage-*、redis-uri、telemetry-enabled、worker-*-parallelism、
  flags）+ 类型化解码（bool/int/duration/uri/keyword/set）+ `enable-`/`disable-` 有序应用 +
  HTTP 非 localhost 关闭 secure cookie、telemetry 派生 flag；未识别键进 `Config::unknown`，
  并由 `Config::pending` / `Config::unrecognized` 区分「schema 已定义、Rust 未接」与真未知。
- T2.4 ✅ 表驱动 diff：flag 三集合与 `default` 向量对 `common/src/app/common/flags.cljc`；
  `KNOWN_KEYS` 的名字与 `ValueKind` 对 `schema:config`；schema 其余 143 个键进显式 `PENDING_KEYS`
  （两边增删都会失败）；PG hint 表与 `strip-internal-fields` 对 `errors.clj`。

DoD ✅：errors 33 条分支测试（每个 `defmethod` 至少一条）+ 2 条源码表对齐；config 18 条单测 +
5 条源码表对齐。未知 `PENPOT_*` 进 `unknown`，未接的 schema 键进 `PENDING_KEYS`，都不静默丢。

### M3 — `rpc`（axum 骨架）（5–7 人日）

- T3.1 三组路由 + GET/`get-` 前缀限制 + `/:name` 未知命令 → `:not-found`
- T3.2 上下文抽取：headers、`x-session-id`、client-header-check、IP、request-id
- T3.3 `Registry`：`name → {auth, mdata, Handler}`；`Handler` 为 trait-object/闭包，输入 `Transit` params，输出 `Result<Value, Error>`
- T3.4 中间件管道按 2.2 的顺序建骨架，先实装 `authentication`（依赖 session 解码，DB 校验走 trait）、`params-validation`（先做类型/必需/closed 的薄校验）、`metrics`（tracing span）、`db-transaction`（trait 占位）
- T3.5 GET query → transit 参数解码（复刻 `repo.cljs` 编码）
- T3.6 multipart（axum 内建）、204 空体、SSE 应答骨架
- T3.7 本地可跑：`cargo run -p rpc` 监听 `:6061`（避开后端 `:6060`），只挂 DB-free 的样本命令；**不接 nginx**

DoD：`tower::ServiceExt::oneshot` 测试 ≥20 条（路由、限制、编解码、错误映射、鉴权分支）；测试不依赖 PG/Redis。

落地（2026-11-24）：`crates/rpc` 有 `registry / params / response / router / context` 五个模块与
`tests/router.rs`（29 条 oneshot）、`tests/clj_contract.rs`（3 条源码契约）。门禁
`cargo test -p rpc --offline` 为 15 条单测 + 32 条集成测试。

- 已对齐：三组路由与 4 条 308 重定向；GET/HEAD 的 `get-` 前缀检查**早于**命令查找（未知名字也是 405）；
  默认 `AuthPolicy` 等同 `(::auth mdata true)`；`authentication-required` / `token-auth-required` /
  `missing-perms` 三支鉴权；query→keyword map、重复键→vector；transit body 与 query 合并、body 优先；
  薄参数 schema（str/UUID/int/bool/keyword/set/vector、required、closed）；`nil`→204；compact/verbose
  transit；`x-shared-key`、`x-client`；CORS（allowlist + `Vary: Origin`，预检 204）；
  `x-session-id`；`inet/parse-request` 的 IP 优先级
  （`x-real-ip` → `x-forwarded-for` 首跳 → socket peer），服务端用
  `into_make_service_with_connect_info` 提供 peer。
- 鉴权接线已在 M9 落地：`auth::TokenResolver` 把 cookie/Bearer 会话令牌与 `Token`
  访问令牌接进 `SessionResolver`，存储留在 trait 后。
- 仍未做：sqlx 事务与 PG 存储（数据库片）；multipart（axum 的 `multipart` feature 依赖
  `multer`，本地缓存没有该 crate，需单独批准拉依赖）；长连接 SSE（M7，当前只渲染固定帧）；
  `Accept: application/json`。

### M4 — `session`（✅ 2026-11-24，buddy 向量待 C1）

- T4.1 ✅ `TokenKey::derive`：HKDF-HMAC-BLAKE2b-512，salt `"tokens"`、空 `info`、32B；
  `SimpleHkdf`（BLAKE2b 不是 eager hash，`SimpleHmac` 走同一条 RFC 2104 构造）。
  输出与 OpenSSL 的 `hkdfSync("blake2b512", …)` 逐字节一致。
- T4.2 ✅ `crates/session` 的 `jwe`：RFC 7516 compact，A256KW（本地 RFC 3394 实现，`aes 0.8`）
  + A256GCM；protected header `{"alg":"A256KW","enc":"A256GCM","kid":1,"ver":1}`，payload = transit bytes。
  五段严格检查、无填充 base64url、AAD = protected 段 ASCII、IV 12B、tag 16B、CEK 32B。
- T4.3 ✅ `claims`：`SessionClaims` 按 Clojure 键序写、nil 省略、`iat` 缺省补当前时间；
  `Claims` 保留未知 claim。`Token::verify` 先判 `exp < now` 再判 `iss`，`exp == now` 仍有效。
  `cookie`：name/`Path=/`/`HttpOnly`/`Expires`/`Comment`/`SameSite`（cors→None、strict→Strict、否则 Lax）
  /`Secure`；清除只写 `Path=/` 与 `Max-Age=0`。RFC 1123 用 Java 的日不补零形态。
- T4.4 ✅ `tests/buddy_vector.rs`（`#[ignore]`）：`PENPOT_TOKEN` + `PENPOT_SECRET` 解码真 token；
  另有 `fixtures/gen-jwe-vector.mjs` 生成 Node/OpenSSL 向量，Rust 编码端逐字节匹配、解码端解出 claims。

DoD 已达成：round-trip、五段任一处篡改均拒绝、错误 alg/enc/kid/ver 拒绝、nonce/tag/密文长度自洽。
诚实标注：**「与 buddy 逐字节兼容」在 C1 向量到位前不视为完成**；已验证的是 RFC 语义与第二实现互通。

### M5 — `storage`（✅ 2026-11-24，真实 S3 桶待 devenv）

- T5.1 ✅ metadata 闭包 schema（11 bucket + `bucket-requirements` 存在性校验 + legacy `:reference/:upload-id/:chunk-index` 归一化 + verbose-transit 历史形态判定）
- T5.2 ✅ hash 去重语义 + `status/deletion_attempts` 状态机（纯逻辑 + 快照测试）
- T5.3 ✅ `ObjectStore` trait + Fs 实现（`object->relative-path` 规则一致；`x-accel-redirect` 只登记不接线）
- T5.4 ✅ S3 实现（`aws-sdk-s3`，键位对齐 `storage-assets-s3-*` / `objects-storage-*`）；集成测试 `#[ignore]`
- T5.5 ✅ GC 三态（deleted/touched/pending）纯逻辑

DoD：schema 与 CLJ 版逐条 diff 测试；fake store 单测全覆盖；真实 I/O 待 devenv。

落地（2026-11-24）：`crates/storage` 有 `content / error / fs / gc / metadata / object / path /
repository / s3 / service / store` 十一个模块。测试为 crate 内 45 条通过 + 1 条 ignored
（`tests/{metadata,path_and_hash,gc,service,fs_store,s3}.rs`），整个 workspace 237 条通过 + 2 ignored。

- metadata：11 bucket 与 `requirements` 表；必填 `bucket`/`content-type`，未知键拒绝；
  旧 `reference` 提升为 bucket，空 bucket 回退 reference，最后回退 `file-media-object`；
  `upload-id`/`chunk-index` 归一化时丢弃；verbose transit 与 plain JSON 双读双写，
  sniff 只看文档开头，避免值里的 `"~:` 误判。
- hash：`BLAKE2b-256` + `blake2b:` 前缀；`content`/空串向量与独立 digest 对齐。
- 生命周期：写入前先校验 bucket 必填键，再插 `pending`、写 blob、提升 `valid`；dedup 只查 valid 且 `deleted_at IS NULL`；
  `tempfile`/`upload-session` 不去重；命中但 blob 缺失时按同 id 修复；`expired_at == now` 不可读，
  重复软删返回 false。
- FS：UUID 路径为 `aa/bb/<剩余 28 hex>`；先写同目录临时文件再 rename，覆盖已有 blob；
  `file://` URL 与 `x-accel-redirect` 路径规则只登记，不接 HTTP。
- S3：`aws-config` 默认凭证链 + 显式 region；自定义 endpoint 强制 path-style；
  读旧 `PENPOT_STORAGE_ASSETS_S3_*` 再读 `PENPOT_OBJECTS_STORAGE_S3_*`；put/head/get/delete/
  bulk delete（1000 条一批，整批请求失败按全部失败上报）与 presigned GET（`max_age` +
  `content-disposition`）。
- GC：pending 24h/100 条、touched 默认 2h/10 条、deleted 25 条、删除失败 7 次放弃并延后 1 天；
  三条 SQL 常量保留 `FOR UPDATE SKIP LOCKED`；poison metadata 延后 1 天。
- 依赖：`aws-sdk-s3 1.123` 与 `aws-config 1.8` 声明 Rust 1.91，workspace MSRV 从 1.85 提到 1.91。
- 明确未做（`sqlx` 仓储与 GC 执行器已由 M12/M13 补上）：真实 S3 桶与真实 PG 的集成验证；
  `x-accel-redirect` 接线。S3 集成测试用 `PENPOT_TEST_S3_BUCKET` + AWS 凭证解锁。

### M6 — `worker`（2026-11-25，Redis live 已验证；真实 PG 待 devenv）

- T6.1 ✅ Quartz 6 段 cron 解析 + `#penpot/cron` 语义（与 `app.util.cron` 表对拍）
- T6.2 ✅ task 行模型（props = transit jsonb）+ 状态机（`new/retry/scheduled/running/completed/failed`、`retry_num/max_retries`、`label`、`tenant:queue`）
- T6.3 ✅ dispatcher SQL 复刻（`FOR UPDATE SKIP LOCKED`、丢失重排、in-flight 失败判定）；本轮落 SQL 常量 + 文本断言
- T6.4 ✅ runner 循环（BLPOP、parallelism、`::retry` 分类、超时）+ 注册 5 个不依赖 Fressian 的任务（sendmail / objects-gc / tasks-gc / session-gc / run-webhook）
- T6.5 ✅ 混合集群（Clojure↔Rust）双向兼容测试设计文档 `crates/worker/tests/DESIGN.md`，代码待 devenv
- T6.6 ✅ `RedisTaskQueue`：独立 `RPUSH` 连接 + 可复用 `BLPOP` 连接池，支持并行 runner

DoD：状态机与 cron 全表单测；Redis 队列 live 用例通过；PG 仓储与混合集群仍待 devenv。

落地（2026-11-24）：`crates/worker` 有 `cron / dispatcher / error / handler / queue / repository /
runner / task / tasks` 九个模块。默认测试为 crate 内 68 条通过 + 5 ignored；
整个 workspace 338 条通过 + 14 ignored。Redis live 5 条独立跑通。

- cron：六段加可选 year，支持 `*`、`?`、列表、范围、步长、月份/星期名称、`L`、`W`、`#`；
  `#penpot/cron` 当前 10 条表达式逐条通过源码契约测试。
- task：`task.props` 按 Transit JSONB 处理；提交默认 queue `default`、priority `100`、
  max_retries `3`、首延迟 1 秒；每次落库前按毫秒截断时间。
- dispatcher：先重排超过 5 分钟的 `scheduled` 行，再将超过 24 小时的 `running` 行标为
  `orphan with running status`，随后按 `priority DESC, scheduled_at` 认领 due 行；
  按 `tenant:queue` 分组 RPUSH，Redis key 为 `penpot.worker.queue:<tenant>:<queue>`。
- runner：payload 为 Transit `[uuid scheduled-at]`；先校验行存在与 scheduled 时间，再标记
  `running`；handler 缺失按 Clojure 行为完成任务；未捕获失败在达到 `max_retries` 前转
  `retry`，首次延迟取配置值，后续按新 `retry_num` 指数增长。
- handlers：五个 offline 任务均由 trait 边界注入，测试使用内存 fake，不依赖真实邮件、
  webhook、PG 或 Redis。
- queue：`RedisTaskQueue` 用 `RPUSH` 原子追加一批 Transit payload；`BLPOP` 使用独立连接池，
  不让阻塞 pop 串行化多个 runner，也不阻塞 dispatcher 的 publish 连接。
- Redis live：FIFO、单次批量追加、超时返回 `None`、阻塞 pop 不挡 push、并发 pop 共享同一
  列表，以及无效 URI 的 `WorkerError::Queue`，共 5 条 live + 1 条默认测试。
- 明确未做：`sqlx` 仓储、live PG、Clojure↔Rust 混合集群；SQL 常量已覆盖 dispatcher、
  GC 与 webhook 的三类写入路径。

### M7 — `ws`（✅ 2026-11-24，Redis live 已验证）

- T7.1 ✅ msgbus topic 约定 + `prefix-topic` 复刻（profile-id / file-id / team topics / `uuid/zero` 系统 topic）
- T7.2 ✅ 订阅计数状态机（首订阅真订阅、末退订真退订）+ 单测
- T7.3 ✅ 消息多态（`subscribe-team`/`subscribe-file`/`unsubscribe-file`/presence/心跳）
- T7.4 ✅ axum WebSocket upgrade + `RedisBus` trait + `InMemoryBus`（离线测试用）
- T7.5 ✅ `RedisBusClient`：发布/订阅双连接、首订阅开通道、末退订关通道、断线重连重订阅

DoD：InMemoryBus 下 ≥8 条协议测试（实测协议 10 条）；真实 Redis 的 7 条 `#[ignore]`
live 用例通过。

落地（2026-11-24）：`crates/ws` 有 `bus / error / heartbeat / protocol / redis / server`
六个模块。默认测试为 crate 内 33 条通过 + 7 ignored；整个 workspace 337 条通过 + 9 ignored。
Redis live 7 条独立跑通。

- bus：`prefix_topic` 按 `<tenant>.<topic>` 拼接；`InMemoryBus` 复刻本地订阅计数，
  首订阅打开、末退订关闭，退订幂等；发布补逻辑 `:topic`，慢订阅丢弃，关闭的发送端自动清理。
- protocol：解码 `subscribe-team`/`subscribe-file`/`unsubscribe-file`/`pointer-update`/
  `broadcast`/`keepalive`；id 必须是 Transit UUID；team 订阅经 `AccessControl` 解析组织并
  同时订阅组织 topic；open 订阅 profile 与 zero topic；join/leave/presence/disconnect 与
  pointer 的发送者字段按 `websocket.clj` 补齐；本 session 消息回环过滤。
- server：`/ws/notifications?session-id=<uuid>` 的查询参数校验、401 鉴权边界、
  RFC 6455 accept key、101 响应与 `hyper::upgrade` 接线；升级后由
  `tokio-tungstenite` 读写，文本帧走 Transit verbose；入站上限 1 MiB/消息、256 KiB/帧。
- heartbeat：8 字节大端序号；profile 16、scope 64、输出/输入 64、5 秒、最多 3 个未答
  ping；超时用 Clojure 的关闭码 8802。`clj_contract` 锁定路由、tenant 前缀、缓冲与消息类型。
- redis：`RedisBusClient` 用多路复用连接发布、独立 Pub/Sub 连接接收；本地计数决定首个
  `SUBSCRIBE` 与最后一个 `UNSUBSCRIBE`。监听任务在断线后按 100ms 到 5s 退避重连，
  重开仍有本地订阅的通道。坏 channel、非 Transit 或非 map payload 只告警并跳过。
- live 测试：发布往返、两个本地订阅共享一个 Redis 通道、外部连接直投前缀通道、租户隔离、
  退订后重订阅、坏 payload 后继续投递，共 7 条通过。
- 明确未做：浏览器到真实 Redis 的两标签页联调、Clojure/Rust 混合集群对拍、强制断线重连
  的自动化用例。设计边界见 `crates/ws/tests/DESIGN.md`。

### M8 — `rpc` 只读命令承接：**本阶段不交付**

前置条件（缺任一不启动）：S3 DDL 快照、S2 OpenAPI、目标命令补齐 `::sm/result`、可用 devenv、JWE 向量。
永久排除：`add-file-transient-changes`、binfile 导入导出、files 写路径、thumbnails 生成、nitrate。

### M9 — `rpc` 鉴权接线（✅ 2026-11-25，PG 存储待 devenv）

M8 被 live PG/devenv 卡住，先做不依赖数据库的下一片：把 M4 的 `session` 真正接进
RPC 鉴权。存储留在 trait 后面，PG 实现随 devenv 补。

- T9.1 ✅ `crates/rpc/src/auth.rs`：`TokenResolver` 实现 `SessionResolver`。凭据顺序照
  `mw/wrap-auth` 的 `some-fn`：`auth-token` cookie 先于 `Authorization`；空 cookie 视为
  没有；`Bearer` 会话令牌、`Token` 访问令牌、其他 scheme 忽略。
- T9.2 ✅ 会话令牌先读 `{:kid 1 :ver 1}` 头，再用 `:iss "authentication"` 校验，最后按
  `:sid` 查 `http_session_v2`。缺行或 idle 过期（`modified_at + 7 天 < now`）按匿名处理；
  `exp == now` 仍有效。
- T9.3 ✅ 访问令牌用 `:iss "access-token"` 校验，按 `:tid` 查 `access_token`，取
  `profile_id`/`perms`/`expires_at`；`expires_at <= now` 无效。
- T9.4 ✅ 解码失败降级为未认证（对应 `decode-token` 吞异常）；存储错误冒泡为 500。
- T9.5 ✅ `SessionStore`/`AccessTokenStore` 两个 trait；`rpc` 不引入 sqlx，测试用内存 store。
- T9.6 ✅ `session::decode_header` 补上 `app.tokens/decode-header` 的等价能力，带单测。

DoD ✅：16 条 `auth` 单测 + 10 条 `oneshot` 集成；workspace 366 passed + 14 ignored；
fmt/clippy/build/doc 全绿。sqlx 存储随后由 M10 补上；cookie 续期写回与
`::actoken/type` 审计字段仍未做。

### M10 — `db` 与 PG 认证存储（✅ 2026-11-25，live PG 待 devenv）

把 M9 的 trait 接到真实 PostgreSQL 上。`rpc` 仍不依赖 sqlx；SQL 只在 `pg` crate 里。

- T10.1 ✅ `crates/db`：`DbOptions` 复刻 `app.db/defaults`（60 连接、30s 获取、2min idle、
  30min lifetime）与 `initsql` 的 `statement_timeout`/`idle_in_transaction_session_timeout`
  各 300s；`connect_lazy_with` 不建连，行为同 Hikari 的 `initializationFailTimeout -1`。
- T10.2 ✅ `snake_case`/`kebab_case`/`table_name` 对齐 `app.db.sql` 的 `-` ↔ `_` 规则。
- T10.3 ✅ `DbError` → `errors::Cause`：服务器错误保留 SQLSTATE（57014/25P03 → 504，
  其余 500），IO 与连接池故障按 500 处理。
- T10.4 ✅ `Database::begin` 返回 sqlx 事务，未 commit 直接 drop 即回滚；`close` 等待
  连接归还。`read_only` 用 `SET SESSION CHARACTERISTICS AS TRANSACTION READ ONLY`。
- T10.5 ✅ `SessionResolver`/`SessionStore`/`AccessTokenStore` 改为 async trait
  （sqlx 查询必须 await），router 的鉴权阶段同步改为 await。
- T10.6 ✅ `crates/pg`：`PgSessionStore` 查询 `http_session_v2`（跳过 `profile_id IS NULL`，
  `modified_at` 转毫秒），`PgAccessTokenStore` 查询 `access_token`（过滤过期行，`perms`
  转集合）。

依赖：`sqlx` 固定 `=0.9.0`（0.9.1 需要未缓存的 `sqlx-mysql 0.9.1`），关闭默认 feature，
只开 `runtime-tokio`/`postgres`/`uuid`；TLS 关闭，连接本地 devenv。

DoD ✅：db 11 条单测 + doc test；pg 2 条 live 测试 `#[ignore]`；workspace 378 passed +
18 ignored；fmt/clippy/build/doc 全绿。明确未做：live PG 实跑、示例二进制接线、
sqlx 事务 hook 与 M5/M6 仓储。

### M11 — worker 的 PG 仓储（✅ 2026-11-25，live PG 待 devenv）

把 M6 的 `TaskRepository` 接到 `task` 表，同时补上 dispatcher 的事务边界。

- T11.1 ✅ `worker::DispatchBatch`：dispatcher 每次迭代先开一个 batch，恢复、认领与
  `mark_scheduled` 都在同一事务里；空批次也 commit，队列发布失败直接 drop 回滚。
  `TaskRepository::begin_batch` 有默认实现（顺序调用旧方法），内存 fake 无需改写。
- T11.2 ✅ `crates/pg/src/task.rs` 的 `PgTaskRepository`：认领 SQL 保留
  `ORDER BY t.priority DESC, t.scheduled_at` / `FOR UPDATE SKIP LOCKED`，队列条件用
  `queue ~~* $2` 加 `<tenant>:%`；`mark_scheduled` 用 `id = ANY($1::uuid[])`；
  丢失重排与 orphan 清理的阈值用 `PgInterval` 绑定，不再写死 5 分钟/24 小时。
- T11.3 ✅ 行映射：`props::text` 交给 verbose Transit reader（对齐 `app.db/tjson`），
  `created_at`/`modified_at`/`scheduled_at`/`completed_at` 统一转毫秒；`label` 空值读成
  空串，`priority` 空值回退 100。`get`、`mark_running`、`save` 与 Clojure runner 的
  三条 `db/update!` 对齐。
- T11.4 ✅ 附带 `insert`：列与 `sql:insert-new-task` 相同，`props` 用
  `$3::text::jsonb` 绑定 verbose Transit；供后续 submit 接线使用。

DoD ✅：pg 4 条单测（verbose props、非 map 拒绝、毫秒换算、interval 换算）+
1 条 `#[ignore]` live 往返（insert → begin_batch 认领 → mark_scheduled → mark_running →
save completed → delete）；worker 2 条 batch commit 测试；workspace 384 passed + 19 ignored；
fmt/clippy/build/doc 全绿。live PG 实跑、Clojure↔Rust 混合集群与 Redis 故障后的重排
仍待 devenv。

### M12 — storage 的 PG 仓储（✅ 2026-11-25，live PG 待 devenv）

把 M5 的 `StorageRepository` 接到 `storage_object` 表。GC 执行器不在本切片内；纯决策与
SQL 常量仍留在 `storage::gc`。

- T12.1 ✅ `crates/pg/src/storage.rs` 的 `PgStorageRepository`：
  `get_valid` 只认 `status='valid'` 且 `deleted_at IS NULL`；`find_dedup` 用
  `UNION ALL` 同时匹配 legacy `~:hash`/`~:bucket` 与 plain `hash`/`bucket`；
  `insert` 写 `deleted_at`（对应模型的 `expired_at`）、`touched_at`、`status` 与
  `created_at`；`promote`/`set_touched`/`soft_delete` 对应 `app.storage` 的三条更新。
- T12.2 ✅ 行映射：`deleted_at` → `StorageObject.expired_at`，`metadata::text` 交给
  `StorageMetadata::decode`（Transit/plain 双读），`deletion_attempts` 从 bigint 收窄到
  `u32`，未知 backend/status 报结构化错误。
- T12.3 ✅ 写编码：默认 verbose Transit（对齐 `:storage-metadata-as-json` 未设时的后端），
  `with_metadata_encoding` 可切 plain JSON；该配置键在 Rust config 里仍是 pending。

DoD ✅：pg 4 条 storage 单测（Transit metadata、缺失 metadata、毫秒换算、默认编码）+
1 条 `#[ignore]` live 往返（pending 不可见 → promote → dedup → touch → soft delete →
第二次删除 false → delete）；pg 共 8 条单测 + 4 条 live `#[ignore]`；workspace
388 passed + 20 ignored；fmt/clippy/build/doc 全绿。live PG、worker 的 `objects-gc`
接线与 Clojure↔Rust 混合集群仍待 devenv。

### M13 — storage GC 执行器（✅ 2026-11-25，live PG 待 devenv）

把 `storage::gc` 的决策与 SQL 常量接到仓储上，覆盖 pending、touched、deleted 三个阶段。
worker 的 `objects-gc` 任务接线仍不在本切片内。

- T13.1 ✅ `crates/storage/src/gc_runner.rs` 的 `StorageGc`：三个批次循环，默认 chunk
  100/10/25；`run_all` 按 pending → touched → deleted 顺序合并 `GcReport`。
- T13.2 ✅ `GcTransaction`/`GcRepository` 事务边界：选择、更新、删除与提交都在同一
  `sqlx` 事务内；`GcReport` 记录 reclaim/freeze/delete/defer/abandon 与 blob 失败数。
- T13.3 ✅ `crates/pg/src/storage_gc.rs` 的 `PgStorageGcRepository`：三组
  `FOR UPDATE SKIP LOCKED` 选择；touched 按 bucket 查
  `file_media_object`/`team_font_variant`/`profile`/`file_tagged_object_thumbnail`/
  `file_thumbnail`/`file_data` 引用；poison 行延后一天；删除行前先清
  `upload_session_chunk`。
- T13.4 ✅ 行为对齐 `app.storage`：pending 先提交行删除再 best-effort 删 blob；
  touched 先处理 poison 再评估健康行；deleted 在事务内锁行、按物理 backend 分组
  `delete_bulk`，失败 `deletion_attempts+1` 且延后一天，第 7 次放弃并删行。

DoD ✅：storage 7 条 `gc_runner` 单测（三阶段批量计数、poison 延后、兼容 bucket 报错、
blob 失败重试与放弃、`run_all`）+ pg 1 条 live `#[ignore]`（pending 行与 blob 一并
回收）；workspace 395 passed + 21 ignored；fmt/clippy/build/doc 全绿。live PG、
worker `objects-gc` 接线与混合集群仍待 devenv。

### M14 — worker 的 `tasks-gc` 与 `session-gc` PG 服务（✅ 2026-11-25，live PG 待 devenv）

`PenpotTaskServices` 的五个 trait 里，先接两个只依赖单表删除的服务；`objects-gc`、
`run-webhook` 与 `sendmail` 仍留给后续切片。

- T14.1 ✅ `crates/pg/src/task_services.rs` 的 `PgTasksGc`：实现 `worker::TasksGc`；
  默认最小年龄 7 天，`run(min_age, rollback)` 在事务内执行 `worker::SQL_TASKS_GC`，
  `rollback?` 为真时执行后回滚。`min_age` 用 `PgInterval` 绑定，不写死天数。
- T14.2 ✅ `PgSessionGc`：实现 `worker::SessionGc`；按 idle/absolute 两条阈值删除
  `http_session_v2`，absolute 小于 idle 时在连库前返回错误。时间戳仍用毫秒参数加
  `to_timestamp`，与其它适配器一致。

DoD ✅：pg 2 条单测（默认删除延迟、阈值校验）+ 2 条 live `#[ignore]`（`tasks-gc`
删除旧行且 `rollback?` 保留、`session-gc` 删除过期行）；workspace 397 passed +
23 ignored；fmt/clippy/build/doc 全绿。live PG、`objects-gc` 与 `run-webhook` 服务、
混合集群仍待 devenv。

### M15 — worker 的 `run-webhook` 服务（✅ 2026-11-26，live PG 待 devenv）

`PenpotTaskServices` 的第三个服务。webhook URI 来自用户，所以先把 Clojure 的
`app.util.ssrf` 与 `app.http.client` 移植成独立 crate，再接 PostgreSQL 的投递记录。

- T15.1 ✅ `crates/httpclient/src/ssrf.rs` 的 `SsrfPolicy`：只放行 http/https，
  解析全部地址后逐一检查，支持 `PENPOT_SSRF_ALLOWED_HOSTS` 白名单与
  `PENPOT_SSRF_EXTRA_BLOCKED_CIDRS` 追加网段；覆盖 loopback、私有、link-local、
  multicast、CGNAT、文档段、240/4、IPv6 ULA/链路本地、NAT64/6to4/Teredo 与
  IPv4-mapped。校验返回已解析地址，传输层用 `resolve_to_addrs` 固定，消除
  DNS rebinding 窗口。
- T15.2 ✅ `crates/httpclient/src/transport.rs` 的 `Transport` trait 与
  `ReqwestTransport`：POST、禁止重定向、不用系统代理、4s 超时；错误分到
  `invalid-uri`/`blocked-request:<hint>`/`timeout`/`connection-error`/
  `ssl-validation-error`/`unknown`。响应体截到 64 KiB 再落库。
- T15.3 ✅ `crates/pg/src/webhook.rs` 的 `PgWebhookRunner`：按 mtype 生成 body
  （JSON 用 camelCase 键加 2 空格缩进、transit 用紧凑编码、legacy form 用表单串），
  200/204 成功，其余 `unexpected-status:<code>`；每次投递写一条 `webhook_delivery`
  （verbose Transit JSONB），失败累加 `error_count` 并在第 3 次停用，成功清零。
- 行为注记：传输失败只记录、不返回错误，任务因此完成而不消耗重试，和 Clojure 一致；
  只有数据库失败才返回 `ServiceError`。未分类错误统一记 `unknown`，避免 Clojure 的
  `nil` 把计数器静默清零。

DoD ✅：httpclient 12 条单测（固定网段、白名单、scheme、localhost、真实 loopback
POST、错误码映射）+ pg 7 条 webhook 单测（三种 body、未知 mtype、缺 id、状态判定、
camelCase）+ 2 条 live `#[ignore]`（连续失败停用、成功后清零）；workspace 416 passed +
25 ignored；fmt/clippy/build/doc 全绿。live PG、真实外网投递与 `objects-gc`/`sendmail`
仍待 devenv。

### M16 — worker 的 `objects-gc` 服务（✅ 2026-11-26，live PG 待 devenv）

`PenpotTaskServices` 的第四个服务。按 `app.tasks.objects-gc` 的 11 个 procedure
顺序清理软删域对象，并复用 `app.tasks.delete-object` 的
profile → team → project → file 级联。

- T16.1 ✅ `crates/pg/src/objects_gc.rs` 的 `PgObjectsGc`：实现 `worker::ObjectsGc`。
  每个 procedure 独立事务，先 `SET LOCAL rules.deletion_protection TO off`，再按
  `LIMIT` 分块循环到 0，和 `execute-proc!` 一致。`chunk-size` 默认 100，
  `skip-delay` 把软删时间戳推到 3650 天之后。
- T16.2 ✅ 11 个 procedure 与 Clojure `deletion-proc-vars` 同序：upload sessions →
  profiles → file media → object thumbnails → file thumbnails → file data →
  file changes → files → projects → fonts → teams。上传会话先删
  `upload_session_chunk` 并 touch 存储对象，避免 profile 删除撞上 `NO ACTION` 外键。
- T16.3 ✅ 级联与 touch：profile 只级联未删的 owned teams；team 软删 project/font，
  project 软删 file，file 软删 change/data/media/thumbnail；所有删除按
  `deleted_at <= 运行时间戳` 选择。touch 用墙钟 `now()`（对齐
  `sto/touch-object!`），避免 `skip-delay` 把存储对象推到十年后才可回收。
  `file_data.metadata->>'storage-ref-id'` 不是 UUID 时报错，和 Clojure 的 metadata
  校验一致。
- 行为注记：`objects-gc` 的级联只走 profile → team → project → file，Clojure 在这条
  路径绑定 `*team-deletion*` 并跳过 library absorb，所以 Rust 不需要 Fressian。
  独立 `delete-object` 的 absorb 路径仍随 M8 排除。

DoD ✅：pg 6 条 objects-gc 单测（默认配置、props、非法配置连库前失败、skip-delay
时间戳、procedure 全序）+ 1 条 live `#[ignore]`（profile 级联、upload-session
chunk 删除与墙钟 touch，需一次性数据库）；workspace 422 passed + 26 ignored；
fmt/clippy/build/doc 全绿。live PG、`sendmail` 与混合集群仍待 devenv。

---

### M18 — 登录纵切（✅ 2026-11-26，真机 PG 与浏览器验证）

把 `login-with-password` 与 `get-profile` 接到 Rust，并让 Next 外壳用
`pnpm dev:rust` 走完整登录。这是第一个需要真实数据库的 RPC 命令切片。

- T18.1 ✅ `crates/password`：解析 buddy 的六段编码
  `argon2id$salt$memory$iterations$parallelism$hash`，按行内参数重算并做常量时间
  比较；盐、摘要、内存、迭代与并行度都有上限，只接受 `argon2id`。
- T18.2 ✅ `crates/rpc/src/commands/auth.rs`：`login-with-password` 按
  active → blocked → no-password → 哈希 的顺序校验，`clean-email` 对齐
  `app.rpc.commands.profile`；成功后写 `http_session_v2`、签 A256KW/A256GCM
  JWE cookie，并在应答里带 `is-admin`。`get-profile` 回 `photo-id`、
  `auth-backend`、`subscription` 等字段，匿名调用回零 UUID。
- T18.3 ✅ `crates/pg/src/profile.rs`：`PgProfileStore` 读 profile（带
  `deleted_at IS NULL`），`PgSessionCreator` 插 `http_session_v2`；时间戳按毫秒。
- T18.4 ✅ `crates/server`：读 `PENPOT_SECRET_KEY` 与 `PENPOT_DATABASE_URI`，
  接 registry、`TokenResolver` 与 PG，默认监听 `127.0.0.1:6061`；`config` 新增
  `database-uri` 与 `admins`。
- T18.5 ✅ 前端入口：`pnpm dev:rust` 的探活与报错提示改指 `cargo run -p server`，
  并说明需要的环境变量。
- T18.6 ✅ 仪表盘落地：`crates/rpc/src/commands/dashboard.rs` 与
  `crates/pg/src/dashboard.rs` 的 `get-teams`/`get-projects`。团队行把
  `is-owner`/`is-admin`/`can-edit` 合成 `permissions`，`is-default` 按 profile 的
  `default-team-id` 判定；项目行带 `is-pinned`、`count`、`total-count` 与时间戳，
  非成员按 Clojure 回 `not-found/object-not-found`。

DoD ✅：rpc 8 条测试（login 4 + dashboard 4）、password 6 条、config 23 条、
pg 1 条 live 往返；workspace 473 passed + 28 ignored；fmt/clippy/build/doc 全绿。本机实测
Next `:3450` → Rust `:6061` 登录 200、`set-cookie` 生效、`get-profile` 200，
浏览器提交后跳到 `/dashboard/recent` 并渲染侧栏、项目与草稿。

边界：注册、OIDC/SSO、`invitation-token` 的接受、订阅查询与
`login-lockout` 的失败计数都不在 M18；`get-profile` 的 `subscription` 固定 nil。

---

### M19 — 仪表盘只读命令（✅ 2026-11-26，真机 PG 与浏览器验证）

M18 之后仪表盘仍会为四个数据请求得到 404；本切片把它们接到 Rust。

- T19.1 ✅ `get-team-recent-files`：照搬 `sql:team-recent-files`，按
  `project_id` 分区取最近 10 个文件，缩略图按 `file.revn` 且未软删匹配。
  `revn` 是 `bigint`、`vern` 是 `integer`，各按其宽度读取。
- T19.2 ✅ `get-font-variants`：team → project → file 的优先级与 Clojure
  `cond` 一致；前两种先解析到团队再做成员校验，file 范围经
  `file → project → team` 解析。只读未软删的 `team_font_variant`，带
  `variant_name` 与四个字体文件 id。
- T19.3 ✅ `get-team-members`：`team_profile_rel` 的角色标志加 profile 的
  email/fullname/photo/is-active；`id` 取 profile id，与重复列名的
  Clojure 结果一致。
- T19.4 ✅ `get-unread-comment-threads`：读 profile 的 transit props 决定
  all/partial/off；SQL 复刻 `DISTINCT ON (ct.id)` + `first_value` 首条评论，
  统计总回复与未读回复。`position` 用 `point[0]/[1]` 取坐标并以 `point`
  标签写回，`participants` 解 transit，`mentions` 写 uuid 集合。
- T19.5 ✅ 授权：四条命令都要求会话；非成员回
  `not-found/object-not-found`，不泄露对象是否存在。跨团队 share-link
  读取仍未承接，`share-id` 只做参数接收。

DoD ✅：rpc 新增 6 条（最近文件、字体范围、缺范围 400、成员、未读线程、
非成员 404），dashboard 共 10 条；pg 5 条 props/participants 单测 + 1 条 live
（建 profile/team/project/file/font/thread/comment → 四类读取 → partial/off
偏好 → 事务内关删除保护清理）；workspace 484 passed + 29 ignored；
fmt/clippy/build/doc 全绿。真实 PG 上 live 用例通过；Chrome 真机登录后
`/dashboard/recent`、`/dashboard/fonts`、`/dashboard/members` 均无 404，
侧栏、项目、字体页与成员角色正常渲染。`get-builtin-templates` 仍属模板
配置切片。

---

### M20 — 内置模板列表（✅ 2026-11-26，浏览器验证）

仪表盘最后一处 RPC 404。`app.setup.templates` 从资源
`app/onboarding.edn` 读模板表，`get-builtin-templates` 只回 `id` 与
`name`。

- T20.1 ✅ `crates/rpc/src/commands/templates.rs`：`include_str!` 读同一个
  `backend/resources/app/onboarding.edn`，列表不会与 Clojure 版本漂移；
  编译期路径只读引用，不改 `backend/`。
- T20.2 ✅ 严格 EDN 子集 reader：只接受该文件使用的
  vector-of-maps、关键字键与字符串值；缺字段、非字符串值、尾随数据都报错。
  解析失败让 `server` 启动失败，不静默降级成空列表。
- T20.3 ✅ 命令注册为默认鉴权，应答是 `[{"~:id" … "~:name" …}]`，
  不暴露 `file-uri`。

DoD ✅：解析器 4 条单测（真实文件、id 唯一、缺字段、畸形输入）+ 1 条路由
测试（15 条模板、只回 id/name、未登录 401）；rpc 35 条通过；workspace 489
passed + 29 ignored；fmt/clippy/build/doc 全绿。浏览器登录后
仪表盘模板列表正常显示，RPC 请求无 404；剩余 404 只是
`/images/thumbnails/template-*.jpg` 静态缩略图。

---

### M21 — 项目写操作与项目文件列表（✅ 2026-11-26，浏览器验证）

仪表盘项目区的五个命令：

- T21.1 ✅ `create-project`：校验团队编辑权，名字按 UTF-16 长度限制
  `1..=250` 后 trim；一个事务插入 `project`、owner
  `project_profile_rel` 与 `is_pinned=false` 的
  `team_project_profile_rel`。参数 schema 关闭，客户端传 `id` 会被拒绝。
- T21.2 ✅ `update-project-pin`：upsert pin 行，并用
  `SELECT … FROM project WHERE team_id = …` 保护“团队必须拥有项目”。
- T21.3 ✅ `rename-project`：事务内 `SELECT … FOR UPDATE`，软删项目不可改名。
- T21.4 ✅ `delete-project`：默认项目回
  `validation/non-deletable-project` 并回滚；非默认项目写未来
  `deleted_at`，同事务插 `delete-object` 任务（queue
  `<tenant>:default`、verbose Transit props、priority 100、最多 3 次重试）。
- T21.5 ✅ `get-project-files`：回 id/project/team/name/revn/vern/shared/
  thumbnail/时间戳，按 `modified_at DESC` 排序。
- T21.6 ✅ 权限与配置：合并 `team_profile_rel` 与
  `project_profile_rel`，owner/admin/can-edit 任一可写；拒绝统一回
  `not-found/object-not-found`。`config` 新增 `deletion-delay`，服务默认
  7 天；`server` 注册 `ProjectCommands`。

DoD ✅：rpc 12 条 oneshot；pg 1 条 live 往返（建 profile/team/project/file →
权限 → 创建/pin/改名/删默认项目回滚/删非默认项目 → 任务 props →
清理）；workspace 501 passed + 30 ignored；fmt/clippy/build/doc 全绿。
Chrome 登录后 `/dashboard/recent` 完成新建、内联重命名、置顶、删除，
`/dashboard/files` 正常读取空项目；RPC 无 4xx/5xx。

---

### M22 — 文件元数据写操作（✅ 2026-11-26，浏览器验证）

只承接不读 `file.data` 的写命令：`create-file`、`duplicate-file`、
`get-file-summary` 与取消发布仍留在 Clojure。

- T22.1 ✅ `rename-file`：校验 `:string {:min 1 :max 250}`（按 UTF-16
  计长，不 trim），只改 `deleted_at IS NULL` 的行，回
  id/name/created-at/modified-at。
- T22.2 ✅ `delete-file`：写未来 `deleted_at`（`deletion-delay` 默认 7 天），
  删 `file_library_rel WHERE library_file_id = …`，同事务入队
  `delete-object`（`object=:file`、verbose Transit props）。
- T22.3 ✅ `move-files`：同项目回 `validation/cant-move-to-same-project`；
  校验目标与全部源项目的编辑权；更新 `file.project_id`、清跨团队失效库
  关系，目标项目 `modified_at` 最晚、源项目依次加 10ms。跨团队移动暂回
  `restriction/cross-team-move-unsupported`，因为团队/文件 feature
  兼容表未移植。
- T22.4 ✅ `get-file-info`：公开命令，只回 `{id, deleted-at}`；缺失或
  已逻辑删除的文件回 `not-found/object-not-found`。
- T22.5 ✅ `get-all-projects`：文件菜单的移动目标。按团队关系与项目关系
  的编辑权取并集，只回 live 项目，带 `team-name` 与 `is-default-team`，
  按团队名、项目名排序。
- T22.6 ✅ 权限与接线：文件权限按 `file_profile_rel`、`team_profile_rel`、
  `project_profile_rel` 三表 OR 折叠，owner/admin/can-edit 任一可写；
  拒绝统一回 `not-found/object-not-found`。`server` 共享一份
  `Arc<dyn ProjectStore>` 给项目命令和文件命令。

已知偏差：不发 `:file-deleted` msgbus（Rust 服务还没接这个总线）；
`move-files` 要求每个 id 都存在（Clojure 会静默移动找到的行）。

DoD ✅：rpc 14 条 oneshot；pg 1 条 live 往返（profile/team/两项目/
三个文件 → 三表权限 → 改名 → 同团队移动与项目时间 → 库关系保留 →
删除写未来时间、清库关系、任务 props → 删除后探针不可见 → 清理）；
workspace 515 passed + 31 ignored；fmt/clippy/build/doc 全绿。
Chrome 登录后 `/dashboard/files` 完成重命名、移动到同团队另一项目、
删除；`get-all-projects` 供移动菜单使用，RPC 只有缩略图
`get-file-data-for-thumbnail` 的预期 404。

---

### M23 — 团队回收站（✅ 2026-11-27，浏览器验证）

仪表盘 `/dashboard/deleted` 的三个命令：

- T23.1 ✅ `get-team-deleted-files`：要团队读权限。按
  `sql:team-deleted-files` 取本团队中项目或文件 `deleted_at > now` 的
  行，左连同 revn 的缩略图，按项目分区生成 `row_num`，整体按
  `modified_at` 倒序；回 `will-be-deleted-at`、`thumbnail-id` 与
  `team-id`。
- T23.2 ✅ `permanently-delete-team-files`：要团队编辑权限。只取本团队
  live 团队下的文件，逐个写 `deleted_at = request-at` 并在同一事务入队
  `delete-object`；SSE 每个处理行发 `progress`，最后 `end` 回文件 id
  set，`total` 用候选行数。
- T23.3 ✅ `restore-deleted-team-files`：要团队编辑权限。只恢复本团队
  可解析的文件，同一事务清 `file.deleted_at` 与 `has_media_trimmed`、
  五张子表（media object/change/data/thumbnail/tagged object
  thumbnail）的删除标记与相关项目的 `deleted_at`；进度总数按请求 id
  数，`end` 回实际恢复集。
- T23.4 ✅ 接线：`server` 的服务描述与启动路由清单补三条命令；回收站
  命令复用 `ProjectStore::team_permissions`。

已知偏差：权限与参数错误走普通 transit HTTP 错误，不走 SSE `error`
帧；SSE 帧在事务提交后一次组好，浏览器效果与 Clojure 相同，但服务端
不会边处理边推送。审计日志与 `:file-deleted` msgbus 仍留待总线接线。

DoD ✅：rpc 19 条 oneshot（新增 5 条）；pg 1 条 live 回收站往返
（列表 → 立即删 → 任务 → 恢复 → 子表与项目清理/还原）；workspace
521 passed + 32 ignored；fmt/clippy/build/doc 全绿。Chrome 登录后
`/dashboard/deleted` 完成删除、恢复、再删除与永久删除，两条 SSE 均
200；RPC 只有缩略图 `get-file-data-for-thumbnail` 的预期 404。

---

### M24 — Dashboard 文件搜索（✅ 2026-11-27，浏览器验证）

`/dashboard/search` 之前会静默吞掉 404，只显示空结果。本片接上它调用的
`search-files`，不读 `file.data`。

- T24.1 ✅ `search-files`（POST，Penpot 路由只把 `get-*` 当 GET）：
  要团队读权限；按 `sql:search-files` 在团队关系与项目关系里取
  owner/admin/can-edit 的项目，只在 live 文件的 `name` 上做
  `ILIKE '%term%'`，大小写不敏感，按创建时间升序。
- T24.2 ✅ 返回 `id`、`revn`、`project-id`、`created-at`、
  `modified-at`、`name`、`is-shared` 与 `thumbnail-id`；缩略图按
  `(file_id, revn)` 左连，保持 Clojure 不过滤缩略图删除标记。
- T24.3 ✅ 参数：`team-id` 必填；`search-term` 可选，按 UTF-16 计长
  `<=250`。缺词时仍先查团队读权限再回 204；越权团队回
  `not-found/object-not-found`。
- T24.4 ✅ 接线：`server` 启动清单列 `POST /api/main/methods/search-files`。

已知偏差：搜索走 `ILIKE` 全表匹配，没有新增 trigram 或专用索引，与
当前 Clojure SQL 一致；文件缩略图仍由未承接的
`get-file-data-for-thumbnail` 提供。

DoD ✅：rpc dashboard 15 条（新增 4 条：正常行、缺词 204、越权含缺词
404、超 250 回 400）；pg dashboard live 1 条，新增只读团队成员加单项目
编辑权夹具，验证同团队不可编辑项目不进入结果；workspace 525 passed +
32 ignored；fmt/clippy/build/doc 全绿。Chrome 登录后
`/dashboard/search?team-id=…&search-term=M24` 显示
`M24 Search Fixture`，`search-files` 200；RPC 只有缩略图
`get-file-data-for-thumbnail` 的预期 404。

---

### M25 — 设置页资料写操作（✅ 2026-11-27）

设置页的四个写命令之前没有 Rust 承接：`/settings/profile`、
`/settings/options`、`/settings/notifications` 与 `/settings/password`
都会 404。本片只接这四条，`update-profile-photo`（multipart）留待后续。

- T25.1 ✅ `update-profile`：事务内 `FOR UPDATE` 锁 live profile，改
  `fullname`/`lang`/`theme`。`fullname` 先过 `word-string`（非空白、
  UTF-16 长度 ≤250）再 trim；`lang`/`theme` 缺省时保留原值，空串照写。
  响应过 `strip-private-attrs` 与 `without-nils`，不带密码哈希。
- T25.2 ✅ `update-profile-password`：锁行后校验旧密码（`"!"` 哨兵账号
  跳过），再按 Passay 口径校验强度（ASCII 大小写、数字、标点符号，
  长度 ≥8）与「邮箱当密码」；用 buddy `argon2id` 重新派生。成功后
  删除该 profile 的其它 `http_session_v2` 行，保留当前会话；access
  token 调用没有 `auth_session_id`，不删任何会话。
- T25.3 ✅ `update-profile-notifications`：三键闭集
  `dashboard-comments`/`email-comments`（all/partial/none）与
  `email-invites`（all/none），整体替换 `props.notifications`，同样受
  体积上限约束。
- T25.4 ✅ `update-profile-props`：闭集 `schema:props-writeable`，
  归一化枚举与嵌套 map；合并进已有 props，`plugins`/`subscription`
  与命名空间键不可写，nil 删除同名键；按 verbose transit UTF-8 字节
  计体积，默认 2 MiB，`PENPOT_PROFILE_PROPS_MAX_SIZE` 可覆盖
  （`config` 的 `KNOWN_KEYS` 已登记，`PENDING_KEYS` 已移除）。
- T25.5 ✅ 接线：`server` 注册四条命令并列入启动清单。

已知偏差：`password-changed` 邮件未发（`mailer` 还没有模板工厂，
`PasswordChange` 保留 email/fullname 供后续接）；命令未接 Clojure 的
`:auth/global` 限流；`update-profile` 没有 `with-nitrate-licence` 的
订阅字段，响应里 `subscription` 始终为 nil 并被过滤；
`update-profile-props` 与 Clojure 一样返回过滤后的 props map，前端类型
仍叫 `Profile`。

DoD ✅：rpc profile 9 条（资料 trim 与缺省保留、四类 400、通知替换、
props 合并与闭集/体积、改密成功与三类失败、未登录 401）；pg profile
live 1 条（资料改字段、props 落库、改密后新旧哈希、当前会话保留/其它
会话删除、无会话身份不删）；workspace 537 passed + 33 ignored；
fmt/clippy/build/doc/diff-check 全绿。浏览器（Next `:3450` +
back-end-rust `:6061`，一次性账号）：`/settings/profile` 改名后侧栏同步、
`/settings/options` 保存 es/light 并切换 WebGL 写
`renderer: wasm`、`/settings/notifications` 204 + toast、
`/settings/password` 改密 204、旧密码错回
`validation/old-password-not-match` 400；仅既有静态资源 404。

---

### M26 — 访问令牌与 MCP key（✅ 2026-11-27）

集成页 `/settings/integrations` 的三条命令此前没有 Rust 承接：
`get-access-tokens`、`create-access-token`、`delete-access-token`。
本片接这三条，并补上 `Authorization: Token` 的运行时接线。

- T26.1 ✅ `get-access-tokens`：当前 profile 的行按
  `expires_at ASC, created_at ASC`；去掉 `perms`，普通令牌去掉
  `token`，MCP 行保留明文令牌。
- T26.2 ✅ `create-access-token`：`name` 1–250 个 UTF-16 单元；
  `expiration` 从前端字符串解析；`type` 可选。命令生成 UUID 与
  无头 JWE（claims `iss`/`uid`/`iat`/`tid`）；普通 issuer
  `access-token`，MCP issuer `urn:penpot:mcp-token`。PG 事务插入
  空 `perms`，MCP 再删同 profile 的其它 MCP 行。
- T26.3 ✅ `delete-access-token`：按 `(id, profile_id)` 删除，回 204。
- T26.4 ✅ 令牌编解码：`SessionClaims.tid`；`TokenCodec` 的无头模式
  不写也不要求 `kid`/`ver`；`TokenResolver` 的 `Token` 分支改用它，
  与 Clojure `tokens/generate` 的令牌形态一致。
- T26.5 ✅ 接线：`server` 注册三条命令；`access-tokens` flag 打开时
  接 `PgAccessTokenStore`。

已知偏差：`quotes-access-tokens-per-profile` 未接；弃用的
`get-current-mcp-token` 不承接；MCP issuer 不被普通 access-token
resolver 接受；遥测与 broadcast channel 不发送。

DoD ✅：rpc access token 7 条、session 无头令牌 1 条、rpc auth
无头解析 1 条、pg live 1 条；workspace 546 passed + 34 ignored；
fmt/clippy/build/doc/diff-check 全绿。浏览器（Next `:3451` + Rust
`:6061`，一次性账号）个人令牌创建/列表/删除与 MCP key 生成/重生成/
删除全部通过，API 无失败请求。

---

### M27 — 团队 webhook 设置（✅ 2026-11-27）

`/dashboard/webhooks` 页面已经存在，但四条命令此前没有 Rust 承接，
页面加载即 404：`get-webhooks`、`create-webhook`、`update-webhook`、
`delete-webhook`。本片接这四条。

- T27.1 ✅ `get-webhooks`：任一团队成员可读；行按 `uri` 排序，列为
  `id/uri/mtype/is-active/error-code/error-count/profile-id`；`uri`
  按 Transit URI 值返回，前端 `uri` handler 把它还原成字符串。
- T27.2 ✅ `create-webhook`：owner/admin/editor/`can-edit` 可写；每队
  上限 8 条，错误码 `restriction/webhooks-quote-reached`；配额在 HEAD
  之前检查；`mtype` 仅接受 `application/json` 与
  `application/transit+json`。`is-active` 不在 Clojure 的 schema
  里，但 `insert-webhook!` 会读取，故 Rust schema 保持开放并原样入库。
- T27.3 ✅ `update-webhook`：先按 id 读出 hook，再用 hook 所属队伍的
  权限校验；`uri` 未变时跳过 HEAD；更新清空 `error-code` 并把
  `error-count` 置 0，且不改 `updated_at`（表无触发器，Clojure 也不写）。
- T27.4 ✅ `delete-webhook`：同样按 hook 所属队伍校验权限，回 204。
- T27.5 ✅ HEAD 校验：3 秒超时、无 body；200/204 通过，其它状态
  `validation/webhook-validation` hint `unexpected-status:<status>`；
  非法 URI/超时/连接/TLS/SSRF 分别映射 `invalid-uri`/`timeout`/
  `connection-error`/`ssl-validation-error`/`blocked-request:<hint>`，
  未分类失败回 `internal/webhook-validation`。传输类错误额外带回
  `webhook-uri`，与 Clojure 的 ex-data 对齐。
- T27.6 ✅ 接线：`server` 注册四条命令并列入启动清单；真实通道用
  `ReqwestTransport` + `SsrfPolicy::from_config`；`PgWebhookSettingsStore`
  读写 `webhook` 表，权限查询复用 `ProjectStore::team_permissions`。

已知偏差：读取权限只走 `team_profile_rel`，未接 Clojure 的组织 owner
回退（与 M19–M24 一致）；webhook 变更不发 broadcast；`quotes` 与遥测
不接；HEAD 探针不设 User-Agent。

DoD ✅：rpc 路由 16 条、命令内校验 3 条、pg webhook live 1 条；
workspace 565 passed + 35 ignored；fmt/clippy/build/doc/diff-check
全绿。

---

### M29 — 团队邀请创建、邀请 token 与邀请邮件（✅ 2026-11-27）

`/dashboard/members` 的邀请弹窗调用 `create-team-invitations`，邀请列表的
「复制链接」调用 `get-team-invitation-token`；M28 未承接这两条，本片补齐
它们、无头邀请令牌与 `invite-to-team` 邮件。

- T29.1 ✅ `create-team-invitations`：兼容 `emails + role` 与
  `invitations: [{email, role}]` 两种参数，两者互斥、缺一即
  `params-validation`；仅 owner/admin 可写；admin 不能邀请 owner
  （`cant-promote-to-owner`）；单请求上限 25
  （`max-invitations-by-request`），邮件格式先按 `clean-email` 去重再计数。
- T29.2 ✅ 过滤与校验：跳过已是成员与重复地址；邀请者与被邀请者
  `is_muted` 都回 `validation/member-is-muted`；`global_complaint_report`
  命中 bounce/complaint 分别回 `email-has-permanent-bounces` /
  `email-has-complaints`，全部在写第一行之前判完。
- T29.3 ✅ 存储：`upsert-team-invitation` 冲突时保留原 `created_by`，刷新
  `role`/`valid_until`/`updated_at`；5 分钟内重复请求只刷新不重发邮件；
  邀请行与 `sendmail` 任务同事务提交。
- T29.4 ✅ 令牌：邀请令牌 `iss=team-invitation`、7 天有效，`profile-id`
  取邀请行创建者（`get-team-invitation-token` 同规则，要编辑权限）；邮件
  `extra-data` 另附 30 天的 `profile-identity` 令牌；两者都不带
  `kid`/`ver` 头，与 `app.tokens/generate` 一致。
- T29.5 ✅ 邮件：编译期内嵌 `invite-to-team/{en.subj,en.txt,en.html}` 与
  footer，最小 Selmer 子集（变量、`abbreviate:N`、`{% if %}`、include），
  HTML 转义、文本与主题不转义；`props.notifications.email-invites = :none`
  时只建行不发信。
- T29.6 ✅ 接线：`server` 注册两条命令并列入启动清单；`PgInvitationStore`
  读写 `team_invitation` 与 `global_complaint_report`，任务名 `sendmail`、
  优先级 200、最多重试 4 次、队列 `<tenant>:default`。

已知偏差：组织/Nitrate 分支、团队访问请求自动入队、`quotes` 配额、
审计/broadcast、`create-team-with-invitations`、邮箱域黑名单与
`allow-send-emails?` 的按 profile 统计阈值未接；邮箱验证关闭时
「已有 profile 直接入队」的捷径未接；批量不是单事务（逐行提交，失败会
留下前面的行）；`invitations` 向量里的重复地址折叠成一行，Clojure 会
写两次并回两个 token。

DoD ✅：rpc 路由 18 条、命令内 2 条、mailer 模板 5 条、session 2 条、
pg 单测 3 条、pg live 1 条；workspace 613 passed + 37 ignored；
fmt/clippy/build/doc/diff-check 全绿；live PG `invitations_live` 与回归
`teams_live` 各 1 条通过。

---

### M30 — 团队邀请接受 `verify-token`（✅ 2026-11-27）

邀请邮件与「复制链接」都会落到 `/auth/verify-token?token=...`；本片承接
公开的 `verify-token` 命令与团队邀请的读取、匹配和接受事务。

- T30.1 ✅ 任意 claims 解码：`Token::decode_claims` 解无头 JWE 后直接
  返回 Transit 值，不做 session claim 形状检查；邀请 token 的关键字
  `iss` 与团队字段因此可读，错误密钥或篡改仍在 JWE 层回
  `integrity-failed`。
- T30.2 ✅ 公开命令：`token` 必填且最多 5000 字符；`exp < now` 回
  `validation/invalid-token` 加 `reason=token-expired`。只支持
  `iss=team-invitation`；其它 issuer 回 `invalid-token`，带
  `organization-id` 的 token 回 `invalid-invitation-token`。
- T30.3 ✅ 匿名分支：要求同团队、同清洗后邮箱的邀请行仍有效，回
  `state=pending`、原始邀请 token 与 `iss=team-invitation`；有
  `member-id` 时 `redirect-to=auth-login`，否则
  `auth-register`。
- T30.4 ✅ 登录分支：按 token 的 `member-id` 或清洗后的
  `member-email` 匹配当前 profile；不符回
  `invalid-token/email-mismatch`，被封锁回
  `restriction/profile-blocked`。接受成功回原始 claims 加
  `state=created`，`profile-id` 取邀请行 `created_by`，
  `member-id` 取当前 profile。
- T30.5 ✅ PG 接受事务：`FOR UPDATE` 锁仍有效的邀请行并按行内角色
  计算权限；`team_profile_rel` 用 `ON CONFLICT DO NOTHING`，重复接受
  不改已有角色；inactive profile 置 active；删除邀请与同成员的同队
  访问请求；全部提交后才回成功。
- T30.6 ✅ 接线与测试：`server` 注册公开命令并列入启动清单；
  rpc 路由 13 条、session `decode_claims` 3 条、pg live 2 条
  （成功接受四表变化与二次消费、过期邀请）。

已知偏差：`verify-email`、`change-email` 与 `auth` issuer 属注册流程，
本片不接；组织/Nitrate 邀请明确拒绝；`quotes` 配额、审计事件、
broadcast 和 admin-console 成员探针不接；邀请行在读取后、接受事务内
再次校验并加锁。

DoD ✅：workspace 629 passed + 39 ignored；fmt/clippy/build/doc/
diff-check 全绿；live PG `verify_token_live` 2 条通过。

---

### M31 — 注册与邮箱验证闭环（✅ 2026-11-27）

注册页分两步：`prepare-register-profile` 校验并签 prepared token，
`register-profile` 换出 profile；邮件里的链接再走 `verify-token` 的
`:verify-email` issuer。M30 只承接了邀请 acceptance，本片补上这半条链路。

- T31.1 ✅ 准备阶段：`prepare-register-profile` 要求
  `login-with-password` flag；无邀请时要求 `registration`，带有效邀请
  时允许注册关闭。邀请 token 用无头 JWE 解码并校验
  `iss=team-invitation`、`team-id`、`member-email`；邮箱不一致回
  `restriction/email-does-not-match-invitation`。
- T31.2 ✅ 输入校验：邮箱域先查黑名单（含子域）再查白名单；邮箱不得
  等于密码；密码走 M25 的强度规则；`global_complaint_report` 的
  bounce/complaint 命中回对应 restriction。active profile 在准备阶段
  回 `validation/email-already-exists`。`utm_*`/`mtm_*` 参数转成
  `:penpot/utm-*`/`:penpot/mtm-*` props。
- T31.3 ✅ prepared token：`iss=prepared-register`、7 天有效，claims 带
  `email/fullname/password/props` 与可选 `invitation-token`；刻意不写
  已有 profile 的 `profile-id`，避免匿名调用借邀请 token 换取 session。
- T31.4 ✅ 创建事务：`register-profile` 先解并校验 prepared token、复查
  邀请行；PG 事务 `FOR UPDATE` 锁有效邀请，插 profile、默认 `Default`
  团队、团队 owner、`Drafts` 项目与项目 owner，回填
  `default_team_id`/`default_project_id`，同事务入队 `sendmail`。
  默认团队 features 从 flags 派生，映射表对
  `common/src/app/common/features.cljc` 做源码对齐。
- T31.5 ✅ 三种结果：新 profile + 验证开启 → inactive，发 72 小时
  `verify-email`（邀请 token 嵌在 claims）与 30 天 `profile-identity`
  `extra-data`，只回 `{id,email}`；验证关闭或 claims 已声明激活 → 直接
  激活、写 `http_session_v2`、回完整 profile 与 cookie；新 profile +
  匹配邀请且 active → 重签邀请 token 写入新 `member-id`，回
  `{id,email,invitation-token}`。已有 profile 走重复注册：blocked 只回
  `{id,email}`；验证关闭回 `email-already-exists`；验证开启且距
  `modified_at` 超过 `email-verify-threshold`（默认 15 分钟）时同事务
  刷新时间并入队重发。该分支从不建 session。
- T31.6 ✅ 验证链接：`verify-token` 新增 `:verify-email`。PG 锁 profile
  行；inactive 时邮箱不符回 `invalid-token`，否则置 active；已 active
  的旧链接仍可登录。命令随后建 session、写 cookie、回原始 claims 加
  `profile`，`invitation-token` 原样透传。
- T31.7 ✅ 登录补充：`login-with-password` 解析可选邀请 token；邀请
  `member-id` 匹配当前 profile 时只回 `{invitation-token}`（session 照
  常创建），前端据此转入邀请接受页。
- T31.8 ✅ 配置与接线：新增 `enabled_features`/`feature_for_flag`
  表；`email-verify-threshold`、`registration-domain-whitelist`、
  `email-domain-blacklist`、`email-domain-whitelist` 进入已实现键表，
  后两者按 flag 读取文件。`server` 注册两条公开命令，并把
  `PgSessionCreator` 传给 `verify-token`。

已知偏差：`change-email` 与 `auth` issuer 不接；`climit` 的
`:auth/global` 并发限制、profile 级 bounce/complaint 阈值与静音判断、
审计事件、broadcast 与 UTM 审计元数据不接；注册邀请行不消费，留给
`verify-token` 接受；重复邀请注册只重发普通验证邮件，不带邀请 token。

DoD ✅：rpc 注册 16 条、`verify-token` 新增 6 条、config features 与
配置键源码对齐、mailer 2 条、pg live 1 条；workspace 658 passed +
40 ignored；fmt/clippy/build/doc/diff-check 全绿；live PG
`registration_live` 1 条与 `verify_token_live` 2 条通过。

---

### M33 — 资料邮箱变更闭环（✅ 2026-11-30）

设置页改邮箱分两步：`request-email-change` 校验并发确认信，邮件链接走
公开 `verify-token` 的 `:change-email`。M31 只留了 issuer 占位，本片补完。

- T33.1 ✅ 无 SMTP 捷径：地址与当前不同时先查占用（`deleted_at` 为空或
  仍在保留期内的行都算），冲突回 `validation/email-already-exists`；
  `change_immediately` 在事务里 `FOR UPDATE` 锁 profile 后写回，回
  `{changed true}`。
- T33.2 ✅ SMTP 请求：按 Clojure 顺序检查地址冲突、`is_muted`、
  profile 级 bounce/complaint 窗口阈值（默认 10 / 2，窗口 7 天）、新地址
  与当前地址的全局 bounce/complaint 报告；错误码与 hint 逐条对齐。
- T33.3 ✅ 确认信：15 分钟 `change-email` 无头 JWE（`iss/exp/profile-id/
  email`）发到当前地址，`extra-data` 带 30 天 `profile-identity`；
  `change-email` 模板编译期内嵌，Selmer 子集渲染沿用 M29/M32。
- T33.4 ✅ 验证链接：`verify-token` 匿名处理 `:change-email`，不建
  session；PG 锁 profile，按 `get-profile-by-email` 口径拒绝任何占用
  （含同一 profile 的旧地址），成功写回后原样回 claims。
- T33.5 ✅ 接线：`server` 注册 `request-email-change` 并构造
  `PgEmailChangeStore`；选项从 `smtp` flag 与四个报告的配置键读取。

已知偏差：未知 profile 的确认链接回 `invalid-token`，Clojure 是无行
更新；审计事件未接；请求阶段的事务边界更细。live PG 用例已编译，
本机 PG 未起，待补跑。

DoD ✅：rpc email-change 10 条、`verify-token` 新增 4 条、mailer 2 条、
pg live 1 条（`#[ignore]`，待跑）；workspace 689 passed + 42 ignored；
fmt/clippy/build/doc 全绿。

---

### M34 — 文件评论纵切（✅ 2026-11-30）

前端 workspace 已经按 `get-comment-threads` 等名字调用评论命令，M34 把
这组命令接到真实 PG。评论只碰 `comment`/`comment_thread`/
`comment_thread_status` 与文件元数据，不需要 Fressian 或 multipart。

- T34.1 ✅ 权限：折叠 `file_profile_rel`/`team_profile_rel`/
  `project_profile_rel`，任一关系行可读且可评论；`share-id` 接受但不
  授权，匿名分享链接与页面级过滤留待 share-link 片。
- T34.2 ✅ 读命令：线程列表/单线程复用 `get-comment-threads-sql` 的
  joined 行（owner、file/page/team/project、首条评论、总数与未读数）；
  `participants` 解 Transit JSONB，`mentions` 为 `uuid[]`，position 转
  tagged point；评论列表按时间升序带 `file-id`；用户查询并入当前 profile。
- T34.3 ✅ 写命令：创建线程锁 file 取 `comment_thread_seqn + 1`，同事务
  插线程、首条评论、已读状态并回写 seqn；创建评论锁线程，合并
  participants/mentions、刷新时间并标读；改评论只允许作者；删除按
  `owner_id` 原子过滤，非作者回 `validation/not-allowed`。
- T34.4 ✅ 接线：`server` 注册 14 条命令并接 `PgCommentStore`。

已知偏差：评论邮件、配额、审计与 webhook 事件不接；线程的 `page-name` 缓存在
`file.data`，新线程写 `NULL`；`get-comment-threads` 的 `team-id` 变体与
share-link 过滤不接。

DoD ✅：rpc 路由 11 条 + 单元 3 条、pg live 1 条（`#[ignore]`，待跑）；
workspace 703 passed + 43 ignored；fmt/clippy/build/doc 全绿。

---

### M35 — 文件打开只读纵切（✅ 2026-11-30）

前端 workspace 打开文件时先调 `get-file`，再对 pointer map 调
`get-file-fragment`。M35 把这两条命令接到真实 PG，并新增只读的
`crates/fdata` 解码 `file.data` / `file_data.data` 的 blob。

- T35.1 ✅ `crates/fdata`：六字节头 + v1 Transit/LZ4 block、v3
  Transit/zstd、v4 Fressian/zstd、v5 Fressian/LZ4 frame；自写最小
  LZ4 block/frame 读取器（离线缓存没有 LZ4 crate），zstd 钉
  `0.13.3`；Fressian 子集含 packed 整数、缓存、列表、字符串、bytes、
  UUID、instant、keyword/symbol、map/linked-map、set/vector/list/seq、
  `penpot/pointer-map/v1`、`penpot/objects-map/v2`；128 层深度与集合
  上限。只读，不写。
- T35.2 ✅ 读命令：`get-file` 登录必需，文件关系三表任一可读；取
  `sql:files-with-data`，`db`/`legacy-db` 解码；返回文件元数据、
  features、权限与 `data`（`storage` 由 M36 补齐）。`get-file-fragment`
  登录必需，按
  `(file_id, id, type='fragment')` 取行解码；`share-id` 可传不授权。
- T35.3 ✅ 接线：`server` 复用 `FileCommands` 自动注册两条命令；
  `PgFileStore` 新增 `file_bundle` / `file_fragment`。

已知偏差：文件迁移、团队/客户端 feature 交集与老客户端 realize 未接
（Pointer/ObjectsMap 原样回传，前端已声明支持）；
`get-view-only-bundle` 未接；条件缓存由 M37 补齐。

DoD ✅：fdata 17 条、rpc 路由新增 5 条 + 单元 3 条、pg live 1 条
（`#[ignore]`，待跑）；backend-rust 728 passed + 44 ignored，fmt 与
clippy（all targets, `-D warnings`）通过。

---

### M36 — storage 文件数据读取（✅ 2026-11-30）

M35 已能解码 `db` 与 `legacy-db` 的文件 blob，但真实文件可能把主数据或
fragment 放在对象存储。M36 把 `file_data.metadata.storage-ref-id` 指向的
`storage_object` 接进 `get-file` 与 `get-file-fragment`。

- T36.1 ✅ 读取端口：`rpc::commands::files::FileBlobStore` 按对象 UUID
  读原始字节；`FileBundleRow` 与 `FileFragmentRow` 增加
  `storage_ref_id`，未配置 reader 时继续回
  `restriction/file-data-storage-unsupported`。
- T36.2 ✅ PG 映射：主文件与 fragment 查询都读
  `metadata->>'storage-ref-id'`；`backend='storage'` 时 `data` 保持
  NULL，由对象存储提供 blob。
- T36.3 ✅ 解码：`storage` 行校验 UUID 引用后异步读 blob，再走
  `crates/fdata`；缺引用、读取失败与解码失败分别回
  `file-data-storage-ref-missing`、`file-data-storage-read-failed` 与
  `file-data-corrupt`。
- T36.4 ✅ 接线：`server` 构造 `Storage<PgStorageRepository>`，默认用
  `FsStore`，配置 S3 时加挂 `S3Store`；两条读命令注入同一个
  `Arc<dyn FileBlobStore>`。

已知偏差：对象存储读取没有单独的 ETag/版本条件；文件写入、迁移与
share-link 仍在后续里程碑。PG live 用例已覆盖 `storage` 引用映射，
本机未设置 `PENPOT_TEST_DATABASE_URL`，待补跑。

DoD ✅：rpc 文件路由 26 条、单元 4 条（含缺引用、非法引用与读取
失败）、pg live 1 条（`#[ignore]`，待跑）；backend-rust 731 passed +
44 ignored；fmt 与 clippy（all targets, `-D warnings`）通过。

---

### M37 — 文件 ETag 与 304（✅ 2026-11-30）

Clojure 的 `get-file` 通过通用 COND 中间件，用最小文件行和权限生成
弱 `ETag`，请求带匹配的 `If-None-Match` 时直接回 304。M37 在 Rust
读路径补同样的行为，并保证 304 不读取或解码文件 blob。

- T37.1 ✅ 轻量版本行：`FileStore::file_etag` 只取 `modified_at`、
  `revn`、`vern`；不查 `file.data` 或 `file_data.data`。
- T37.2 ✅ `ETag` 生成：按登录 profile、版本字段、权限折叠、修改时间和
  迁移标记组成源串，用 BLAKE2b-256 摘要并写成弱 `ETag`
  `W/"<base64url>"`。权限变化、版本变化或修改时间变化都会换 key。
- T37.3 ✅ 304：`get-file` 先查权限和轻量版本行；`If-None-Match` 与
  当前 `ETag` 相同就回空体 304，并带同一个 `ETag`。未命中才取完整
  bundle、读对象存储并解码。
- T37.4 ✅ 响应头：普通 200 响应同样带 `ETag`。

已知偏差：Clojure key 中的 `(hash fmg/available-migrations)` 在这里
改用 `AVAILABLE_MIGRATIONS` 的 BLAKE2b-256 摘要（M187），摘要值不同
但语义一致；切换 Clojure/Rust 后端后的第一次请求可能各回一次 200。
条件逻辑只接 `get-file`，通用 RPC COND 中间件仍未移植。

DoD ✅：rpc 文件路由 27 条、单元 5 条、pg live 1 条（新增轻量
`ETag` 行断言，`#[ignore]`，待跑）；backend-rust 733 passed + 44
ignored；fmt 与 clippy（all targets, `-D warnings`）通过。

---

### M38 — 文件 feature 兼容检查（✅ 2026-11-30）

Clojure 的 `get-file` 在解码文件数据前，会用团队、客户端与文件三方的
feature 集检查兼容性。M38 把这条前置路径接到 Rust，避免老客户端或
未迁移团队读到不兼容的数据。

- T38.1 ✅ feature 表：`crates/config` 新增 frontend-only、
  backend-only 与 no-migration 三张分区表，并从全局 feature 集与
  团队行 features 计算 `get-team-enabled-features`；三张表与
  `common/src/app/common/features.cljc` 做源码对齐。
- T38.2 ✅ 读取团队 features：文件 bundle SQL 联表 `team`，把
  `t.features` 映射到 `FileBundleRow`；读取时过滤 `ephimeral/` 前缀。
- T38.3 ✅ 兼容检查：`get-file` 在完整 bundle 后、blob 解码前先检查
  客户端声明，再检查文件缺少迁移 feature、components v1 或含未启用
  feature。三类错误分别为 `feature-not-supported`、
  `file-feature-mismatch` 与 `file-in-components-v1`。
- T38.4 ✅ 接线：`server` 用当前 flags 派生全局 feature 集注入
  `FileCommands`；测试夹具可显式给出启用集。

已知偏差：旧 feature 名称迁移、老客户端的 pointer/objects-map
realize 与匿名 share-link 仍未接；`get-file-fragment` 不执行这组
团队/文件兼容检查。

DoD ✅：config 单测 22 条 + CLJC 表对齐 8 条；rpc 文件路由 32 条，
新增客户端缺 feature、允许省略 frontend/backend-only、文件缺迁移、
components v1 与文件含未启用 feature 五条；backend-rust 741 passed
+ 44 ignored；fmt 与 clippy（all targets, `-D warnings`）通过。

---

## 5. 顺序与总量

```
M0 ▓ → M1 ▓▓▓（关键路径）→ M2 ▓▓ ∥ M3 ▓▓▓ → M4 ▓▓ → M5 ▓▓ → M6 ▓▓ → M7 ▓▓
```

约 **50 人日**（1 人 ≈ 10 周；2 人 ≈ 5–6 周，M2/M3 与 M5/M6 可并行）。
把 `transit` 放第一：RPC 请求体、应答体、`task.props`、session payload 全是 transit，它不对，后面全错。

---

## 6. 本阶段红线（明确不做）

- 不接 nginx / 反代、不加灰度开关表、不改 `docker/`、不改根 `package.json` / `pnpm-workspace.yaml` / `scripts/ci` 现有 target
- M8 阶段不读写 `file.data` / `file_data.data` blob；M35 起由 `crates/fdata`
  只读 Fressian v4/v5 与 LZ4，写入与写路径仍不接
- 不改 `backend/` 与 `common/` 一行
- 不做生产集成测试（需活 PG/Redis 的一律 `#[ignore]` + 解锁说明）
- 不把真 token / `PENPOT_SECRET_KEY` / DB 凭据写进仓库（见 §10 采集安全规则）
- 不 `git push`；未获明确要求不 `git commit`

---

## 7. 风险

| 风险 | 概率 | 影响 | 处置 |
| --- | --- | --- | --- |
| transit 缓存（`^N`）语义实现不全 → 大应答解码错位 | 中 | 严重 | T1.5 语料含缓存用例（照搬 `transit.test.ts` 两条针对性断言） |
| CLJ 写侧与 CLJS 写侧形态不一致（`~u` vs `~#uuid`） | 高 | 中 | 不猜；登记 TODO-ONLINE，待一次后端采样定案 |
| JWE 与 buddy 不逐字节兼容 | 高 | 严重（未来承接时） | 结构自洽 + `#[ignore]` 向量测试；明确标注未完成 |
| rsproxy 镜像缺某版本 → 拉取失败 | 中 | 中 | 只用已验证缓存版本 + 提交 `Cargo.lock` |
| 无 PG → sqlx 相关代码写了编译不过 | 中 | 中 | 只用运行时 API（`sqlx::query`），不用 `query!` 宏；避免 `prepare` 依赖 |
| 只做代码、无流量验证 → 缺陷延后暴露 | 高 | 中 | 每个 crate 的 DoD 必须是可执行测试；兼容性测试设计文档随码交付 |
| 「只写代码」范围蔓延成实现 file-changes | 中 | 严重 | §6 红线 + M8 排除清单 |

---

## 8. 决策记录（2026-10-16 已拍板）

| # | 议题 | 决定 |
| --- | --- | --- |
| 1 | 门禁 | 改口径为「**实现但不接入部署**」；`backend/` 仍不改一行。已同步 `rewrite.md`（§0 表、§3.2 原则 1、§4 阶段 B、§5、§7.7、新增 7.26） |
| 2 | crate 命名 | **不加任何前缀**（无 `pp-`）：`transit / errors / config / session / db / storage / worker / ws / rpc` |
| 3 | `transit` 值模型 | **自建 enum**（能区分 `Keyword`↔`String`、`List(vector)`↔`Array`） |
| 4 | Web 框架 | axum 0.8 |
| 5 | JWE 兼容性向量 | 用户换机器后**开 devenv**采集（见 §10）。采集前 `session` 按「结构自洽、兼容性待验」交付并显式标注 |

未拍板、由我按保守默认执行（可随时否决）：

- DB 层用 `sqlx` **运行时查询**，不用 `query!` 宏（避免编译期依赖活库/`.sqlx`）。
- M3 的 `rpc` 骨架保持 DB-free，不在本阶段实现任何需要 PG 的命令。
- 一个里程碑一个 commit（`backend-rust: <scope> …`），**只 commit 不 push**，且每次都过 `scripts/check-commit`。

## 9. 下一步

M0–M7 代码主干已落地（2026-11-25）。M1：103 条语料、round-trip 1000 例、畸形输入与零 panic；
M2：`errors` 全部状态分支 + verbose transit 应答 + `config` 18 个键与两张源码表对齐；
M3：`rpc` 的 5 个模块、29 条 oneshot、3 条 `rpc.clj` 契约测试；
M4：`session` 的 HKDF 键、RFC 3394 AES-KW、A256KW/A256GCM JWE、claims/verify、cookie 策略，
50 条 crate 测试（含 OpenSSL 交叉向量），C1 只差真实 buddy token；
M5：`storage` 的 metadata 双编码、BLAKE2b 去重、pending→valid 状态机、FS/S3 后端与 GC 纯逻辑，
45 条 crate 测试 + 1 ignored（真实桶）；
M6：`worker` 的 Quartz cron、六态 task 状态机、dispatcher 认领/恢复、runner 重试、
五个 offline handler 与 Redis 队列适配器，68 条默认 crate 测试 + 5 条 Redis live；
M7：`ws` 的 msgbus 前缀/订阅计数、协议多态、presence、心跳、鉴权、axum WebSocket 路由
与真实 Redis 适配器，33 条默认 crate 测试 + 7 条 Redis live 用例，整个 workspace
337 条通过 + 9 ignored。
M9：`rpc` 鉴权接线——`TokenResolver` 接 cookie/Bearer 会话令牌与 `Token` 访问令牌，
存储留在 `SessionStore`/`AccessTokenStore` trait 后，16 条 auth 单测 + 10 条 oneshot；
整个 workspace 366 条通过 + 14 ignored。
M10：`db` 的池、命名、错误映射与事务助手，`pg` 的会话/访问令牌存储，鉴权 trait 改为
async；workspace 378 条通过 + 18 ignored。
M11：worker 的 `PgTaskRepository` 与 `DispatchBatch` 事务边界——认领/恢复/ack 同事务，
verbose Transit props、毫秒时间戳与 `task` 行映射；workspace 384 条通过 + 19 ignored。
M12：storage 的 `PgStorageRepository`——`storage_object` 的 valid/软删读取、legacy 与
plain metadata 的 `UNION ALL` 去重、pending→valid 写入与 touch/soft delete；默认 verbose
Transit 写入、毫秒时间戳；pg 4 条 storage 单测 + 1 条 `#[ignore]` live 往返。
M13：storage 的 GC 执行器——`StorageGc` 驱动 pending/touched/deleted 三阶段，
`GcTransaction` 提供事务边界，`PgStorageGcRepository` 落三组 `FOR UPDATE SKIP LOCKED`
选择、引用查询、poison 延后与失败重试；storage 7 条 `gc_runner` 单测 + 1 条 live
`#[ignore]`。
M14：worker 的 `tasks-gc` 与 `session-gc` PG 服务——事务内删除旧 task 行并支持
`rollback?`，按 idle/absolute 双阈值清理 `http_session_v2`；pg 2 条单测 + 2 条 live
`#[ignore]`。
M15：worker 的 `run-webhook` 服务——`httpclient` 移植 SSRF 校验与 4s POST 传输，
校验地址固定到连接；`PgWebhookRunner` 编码三种 body、写 `webhook_delivery`、累计
失败并在第 3 次停用。httpclient 12 条 + pg 7 条单测 + 2 条 live `#[ignore]`。
M16：worker 的 `objects-gc` 服务——11 个 procedure 同序清理软删域对象，
profile/team/project/file 级联、upload-session chunk 映射删除与存储对象 touch；
pg 6 条单测 + 1 条 live `#[ignore]`。
M17：`sendmail` 的 `mailer`——8 个 SMTP 配置键、Transit 邮件校验、MIME
（mixed/alternative、文本附件、随机边界、25 MiB 上限）、隐式 TLS 与必须成功的
STARTTLS、AUTH PLAIN/LOGIN、点填充与回复上限；mailer 37 条测试 + 1 条 live
`#[ignore]`，workspace 459 条通过 + 27 ignored。
M18：登录纵切——`password` 校验 buddy 六段 `argon2id`，`login-with-password`
写 `http_session_v2` 并签 JWE cookie，`get-profile` 回完整资料，`server` 接
真实 PG；`get-teams`/`get-projects` 让仪表盘落地。rpc 8 条 + password 6 条 +
pg 1 条 live，workspace 473 passed + 28 ignored，真机 PG 与浏览器登录已验。
M19：仪表盘只读命令——最近文件、字体变体、团队成员、未读评论线程四条命令接
真实 PG，偏好 all/partial/off、point 与 transit participants 都按线格式回写；
rpc 6 条新测 + pg 5 条单测 + 1 条 live，workspace 484 passed + 29 ignored，
真机 PG 与三个浏览器页面已验。M20：`get-builtin-templates` 在编译期读
`backend/resources/app/onboarding.edn`，严格 EDN 子集解析后只回 id/name；
解析 4 条单测 + 路由 1 条，浏览器模板列表已显示。下一步是撰写类命令，
再往文件打开、媒体上传等纵切推进。本机已跑过 live PG（`PENPOT_TEST_DATABASE_URL`，M18 的
`auth_live` 与 M19 的 `dashboard_live` 通过），M10–M16 的 live 用例仍可继续补验；SMTP 用
`PENPOT_TEST_SMTP_*` 指向一次性收件箱。C2 真实应答到位后，
按 `TODO-ONLINE.md` 回填金样本，再把 M1 的「线上形态」标为定案。M8 仍不交付。
M21–M31：项目与文件写操作、团队回收站、文件搜索、设置页资料写、
访问令牌与 MCP key、团队 webhook 设置、团队/成员/邀请管理、邀请创建
与邀请邮件、邀请接受依次接真实 PG；M26 另补了无头访问令牌的签解码与
`Authorization: Token` 运行时接线，M27 补了 webhook 的 HEAD 校验与
SSRF 通道，M28 补了团队创建的多表事务、默认团队保护与唯一 owner 转移，
M29 补了邀请行与 `sendmail` 任务同事务、两条邀请令牌与
`invite-to-team` 模板渲染，M30 补了公开 token 解码、邀请身份匹配与
行锁接受事务，M31 补了 prepared/verify-email 令牌、注册多表事务、
默认团队 features 与验证邮件闭环，M32 补了恢复令牌、静音/bounce/
complaint 判定、密码重置事务与两条改密邮件模板，并补上设置页改密的
`password-changed` 邮件，M33 补了邮箱变更请求、`change-email` 验证链、
占用/静音/报告检查与确认信模板，M34 补了评论线程/评论的读写、状态与
位置更新、删除和评论参与者查询，M35 补了只读 `crates/fdata` 与
`get-file`/`get-file-fragment` 的文件打开纵切，M36 补了对象存储读取，
M37 补了 ETag/304，M38 补了团队、客户端与文件的 feature 兼容检查，
M39 补了 `get-view-only-bundle`：成员与匿名 share-link 两条读路径、
九个键的信封、分享链接页面过滤与邮箱脱敏、顶层指针 realize 与
链接库组件裁剪，M40 补了 `get-file` 对老客户端的 pointer-map 解析
与 objects-map 展平（与查看器共用走查），M41 补了主模块的
`get-environment-data`/`get-enabled-flags`、`logout` 的会话删除与
cookie 清空、`get-project` 与 `get-team` 的完整行读取，M42 补了
分享链接的创建与删除（编辑权限、owner/admin 删除校验），M43 补了
`get-page`（首页/指定页、pointer 页解码、去缩略图、object 子树裁剪）
与 `get-file-fragment` 的分享链接作用域，M44 补了四条文件库只读命令
（库列表、引用、usage 与 `has-file-libraries`），M45 补了库关联写操作
（link/unlink 与同步状态，含同团队和环依赖校验），M46 补了
`get-file-stats`（pointer 页面还原、图形分类计数与双向库引用计数），
M47 补了 `get-file-summary`（组件样本与变体、颜色/字体样本、token 计数，
样本组件从主实例页递归取对象树）。
M48 补了 `set-file-shared`（共享开关；有消费方时拒走未移植的
`absorb-library`），M49 补了 `get-team-shared-files`（团队已发布文件 +
库摘要 + 引用库 id），M50 补了 `ignore-file-library-sync-status`
（静默期写回整行），M51 补了 `get-file-snapshots`
（`file_change` 可见快照列表），M52 补了快照改名、删除、加锁与解锁
（元数据写；删除同事务软删两行并入队），M53 补了快照预览
（历史 blob 覆盖当前元数据），M54 补了 `get-teams`（团队列表与折叠
权限），M55 补了 `get-team-stats` 与公开 `get-sso-provider`，M56 补了
`get-file-data-for-thumbnail`（缩略图页选择、frame 子树裁剪、存量缩略图
替换与 children-bounds），M57 补了 `get-file-object-thumbnails`
（对象缩略图映射与可选 tag），M58 补了两条对象缩略图软删（含媒体对象
touch），M59 补了路由的 multipart 解析（文本字段 + 文件字节），M60 补了
`create-file-thumbnail`（图片类型/大小校验、`file-thumbnail` 桶去重写入、
`(file-id, revn)` upsert 与旧媒体 touch），M61 补了
`create-file-object-thumbnail`（tag/object-id 校验、`file-object-thumbnail`
桶写入、整行 upsert 与旧媒体 touch），M62 补了
`clone-file-media-object`（源读权限、目标编辑权限、媒体行复制与软删
过滤），M63 补了 `get-member-teams` 与 `get-owned-teams`（成员团队
紧凑行、拥有团队的成员/编辑计数），M64 补了 `upload-file-media-object`
（图片类型/大小校验、光栅解码与 100×100 JPEG 缩略图、SVG 净化与
viewBox 取尺寸、`file-media-object` 桶写入、媒体行与文件元数据同事务），
M65 补了 `create-file-media-object-from-url`（SSRF 校验的二进制 GET、
最多 3 跳重定向逐跳复检、`content-length`/`content-type` 校验与图片
EOF 截断，之后复用同一条落库路径），M66 补了 `create-upload-session`
与 `upload-chunk`（会话行、`FOR UPDATE` 锁下的槽位预留、`upload-session`
桶写入与绑定、写入失败删占位），M67 补了 `assemble-file-media-object`
（分片归属与 valid 过滤、按序拼接、图片处理、会话消费与媒体行/文件
元数据同事务），M68 补了 `delete-object` 任务服务
（profile/team/project/file/snapshot 五类软删级联），让删除请求排队的
任务真正落到对象 GC 的输入。下一步接 worker 运行时，让
`delete-object`、`objects-gc` 与存储回收定时任务在 `backend-worker`
flag 下实际执行。M69 补了 `server` 内的 worker 运行时：`backend-worker`
开启时连接 Redis，装配六条处理器，起 dispatcher 加 `default`/`webhooks`
两组 runner pool，并把并行度、租户队列名和 cookie 会话年龄接到同一份
配置上；HTTP 与 worker 共用一个 `watch` 关闭信号。Redis 不可达时打印
错误并保留 HTTP 服务。M70 补了另半边：`worker::CronScheduler` 把六条
日任务写进 `scheduled_task`，按 Quartz 触发并在行锁下直接调用处理器；
`worker::StorageGcTasks` 注册 `storage-pending-gc`、`storage-gc-touched`
与 `storage-gc-deleted`，`pg::PgCronLock` 与 `pg::PgStorageGcTasks` 提供
适配，`server` 用与 HTTP 相同的 FS/S3 存储装配 GC 执行器。M71 把
`/ws/notifications` 挂进 `server`：`ws::WebSocketAuth` 改 async，
`SocketAuth` 复用 RPC 的 `TokenResolver`，`SocketAccess` 用
`TeamStore`/`FileStore` 判读权限；Redis 不可达时退回 `InMemoryBus`。
M72 补了实时通知的发布端：`rpc::notify` 的 `Notifier` 由
`server::ws_runtime::BusNotifier` 实现，团队角色/成员变更与文件删除
在写成功后发到同一条 msgbus。M73 补了通知通道的服务级端到端测试：
`notification_router` 可注入假身份与放行策略，测试真起 axum、真握手
并断言 `BusNotifier` 的消息到达客户端。M74 补了 Redis 重连 live 用例：
杀掉 pub/sub 客户端后监听会退避重连并重开主题；用例要
`PENPOT_TEST_REDIS_KILL=1` 且串行跑。M75 补了前端事件采集命令
`push-audit-events`：按 Clojure schema 校验后写 `audit_log`，
`audit-log` 与 `telemetry` 两种行分开生成。M76 补了审计维护链路：
`audit-log-archive` 在事务里按 128 行取未归档分块，交给 Nexus sink
发送，204 后才写 `archived_at`；目标拒绝时保留原行。
`audit-log-gc` 删除已归档行。两条 cron 只在 `nexus` 且 URI 与共享 key
都齐备时注册；`admin-console` 的 nitrate 分支尚未移植。M77 补了
`telemetry` 事件发送：先删 7 天前的 `telemetry:*` 行，再按 10,000 行
取批，POST JSON 成功后删批；`audit-log` flag 开启时只清理不发送。
发送端从 `server_prop` 读实例 id。M78 补了 nitrate 审计镜像：
`admin-console` 配置完整时，归档分块先发过滤后的 camelCase JSON 到
`/api/audit-log`，失败则不标行；随后再发 Nexus。只有 nitrate 时成功
即可标记。下一步补 Clojure 的 legacy 聚合报告，再考虑浏览器两标签页
联调（需要 PG 与前端 dev server）。M79 补了 legacy 聚合报告：
`telemetry` 先清理 7 天前事件，随机等待后发送团队/项目/文件/用户等
聚合计数、当日变化、均值/最大值、邮箱域、认证后端与当日事件计数；
关闭 telemetry 时只在非官方主机发送 newsletter 订阅邮箱。下一步补
`file-gc-scheduler` 链路，再做浏览器两标签页联调。M80 补了
`demo-purge`：读取 `profile-id` 后单事务软删 `profile` 并入队
`delete-object`，注册表扩到 13 条。下一步仍是 `file-gc` 与
`file-gc-scheduler` 的清理链，之后补 `offload-file-data`。M81 补了
上传会话配额：`create-upload-session` 先统计未删会话，超过
`quotes-upload-sessions-per-profile` 就拒绝；分块大小与会话上限三项
配置从待接入表提升为已知键。M82 补了登录锁定：`login-with-password`
在查密码前读 Redis 计数，锁定即回 429 `account-locked` 并带
`retry-after`；密码失败时用与 Clojure 相同的 Lua 脚本自增，成功后
清除计数；Redis 出错一律放行。下一步补 `file-gc` 清理链，再接
`offload-file-data`。M83 补了调度端：`file-gc-scheduler` 每天 02:00
按 `file-clean-delay`（默认 2 天）取闲置文件，逐行入队 `file-gc`
（优先级 10、延迟 10 秒、不重试）。M84 补了处理器：锁文件、校验
`revn`、汇总当前数据与快照的媒体引用，标删未用媒体、旧缩略图与
未引用帧缩略图，最后置 `has_media_trimmed`。下一步补
`offload-file-data` 与 `file_data` 分片清理。M85 补了
`offload-file-data`：取 `backend='db'` 的 `file_data` 行写进
`file-data` 桶，行改 `backend='storage'`、metadata 记
`storage-ref-id`、`data` 置空；写存储失败时回滚整个事务，已写 blob
留给存储 GC。`tiered-file-data-storage` 开启时，`file-gc` 清理成功后
在同一事务入队。下一步补 `file_data` 分片清理与文件清理的剩余步骤。
M86 补了分片清理：`file-gc` 事务内按指针集合标删 `type='fragment'`
的 `file_data` 行，指针集合口径与 Clojure `get-used-pointer-ids`
一致。下一步补存储后端文件的读取路径与列清理。
M87 补了读取路径：`file-gc` 通过 `FileDataBlobReader` 读
`storage` 后端的文件与快照块，`legacy-db`/`db` 仍用行内字节；
server 用同一个 `StorageFileDataBlobs` 装配读写。下一步补
binfile 清理与已删组件（两者都要重写 blob，待编码器）。
M88 补了编码器：`fressian::encode` 覆盖文件数据用到的类型，
`fdata::encode` 产出 v4（zstd）blob。下一步接 `create-file`
与数据写回。
M89 补了头像：`update-profile-photo` 校验 JPEG/PNG/WebP 与大小，
按短边缩放后中心裁成 256x256 JPEG 写进 `profile` 桶；
`delete-profile-photo` 清空 `profile.photo_id`。PG 侧先锁 profile，
touch 旧对象再写新值，交给 storage GC 回收。下一步补
`create-file`（编码器已就绪）与 `move-project`。
M90 补了 `create-file`：校验项目编辑权限，合并团队与客户端
features，生成含 `Page 1` 与 Root Frame 的默认数据，用
`fdata::encode` 写主 blob；PG 一个事务插入 `file`、`file_data`、
owner 关系并 touch 项目。下一步补 `move-project` 的团队兼容检查，
再考虑 `get-file-thumbnail`/工作区剩余命令。
M91 补了 `move-project`：校验源/目标团队编辑权限，按
`cfeat/check-teams-compatibility!` 比较两侧 features，逐文件检查
目标团队启用集，PG 事务改 `team_id` 并清理跨团队库引用。下一步补
`move-files` 的跨团队分支，再盘工作区剩余命令缺口。
M92 补了 `move-files` 的跨团队分支：目标与源项目编辑权限通过后，
取首个源项目团队比较两侧 features，再按目标团队启用集逐文件校验
features；任一不兼容直接拒绝，去掉原
`cross-team-move-unsupported`。下一步盘工作区剩余命令缺口。
M93 补了 `update-team-photo`：复用资料头像的 256x256 JPEG 生成器
与 `profile` 桶写入器；成员身份缺失回 `team-does-not-exist`，
非 owner/admin 回 `object-not-found`；PG 事务锁团队、touch 旧对象
再写 `photo_id`。下一步补 `duplicate-project` 与 `duplicate-file`。
M94 补了 `duplicate-file`：读取并 realize 源数据，复制引用到的媒体
行，按 `relink-refs`/`relink-media` 重链文件与媒体引用后重编码；
PG 一个事务写文件、主 data、owner、库关系副本与媒体行。
`collect_used_media` 提到 `rpc::commands::media_refs` 与 file-gc
共用。M95 补了 `duplicate-project`：只校验源团队编辑权限，逐文件
复用 `prepare_file_copy` 保留原名与 `is-shared`，PG 一个事务写新
项目、owner 与全部文件（单文件写入抽成 `insert_file_copy`）；不再
写 `team_project_profile_rel` 固定行，与 Clojure `create-project`
一致。M96 补了弃用的 `get-current-mcp-token`：复用令牌列表查询，
取第一条未过期的 MCP key，只回 `token` 与 `expires-at`。M97 补了
`send-user-feedback`：`user-feedback` flag 与目标地址控制开关，邮件
模板内嵌，错误报告作附件，`sendmail` 任务单事务入队。M98 补了
`add-profile-plugin`/`remove-profile-plugin`：11 个权限白名单、
字段上限、最多 50 条、覆盖已有 id、删除不存在不写，PG 单事务锁
profile 并检查完整 props 上限。M99 补了读时裁剪：按 ids 保留前
50 个有 data 的条目、丢弃悬挂 id 与未引用 data、按 UTF-16 截断
有界字段且不拆 surrogate pair；`get-profile` 与 PG props 解码
共用。M100 补了 `update-font`/`delete-font`/`delete-font-variant`：
三条命令都要求团队编辑权限，改名按 `(font-id, team-id)` 覆盖全部
variant（含软删行），两个删除写 `now + deletion-delay` 的逻辑删除
时间戳；`PgFontStore` 复用团队权限查询并在单事务里 `FOR UPDATE`。
M101 补了 `download-font`：按 TTF/OTF/WOFF2/WOFF 取第一个已存文件，
用存储对象的 content-type 生成文件名，回
`{id, uri, name}`，uri 指向 nginx 的
`/assets/by-id/<id>`。M102 补了 `download-font-family`：按 font-id
取全部 live variant，把每个变体按格式偏好读成条目，用自写的
stored ZIP 写入器打包，存 `tempfile` 桶 30 分钟并回
`{id, uri, name}`。M103 补了 `delete-profile`：先查 owned teams，
有其它成员回 `validation/owner-teams-with-people` 并带全部团队 id；
成功时单事务锁 profile、复查成员数、立即软删、入队 `delete-object`
并清全部 session，HTTP 回 204 且清 cookie。Nitrate/admin-console
清理未移植。M104 补了 `create-file-snapshot`：先验编辑权限，按
`quotes-snapshots-per-file/team` 查两份 live user 快照计数，超限回
`restriction/max-quote-reached`；读取并 realize 当前文件后用
`fdata::encode` 编码，单事务写 `file_change` 与 `file_data`，
缺省 label 为 `snapshot-<毫秒时间>`。下一步补快照恢复；
`clone-template` 仍依赖 binfile。M105 补了 `restore-file-snapshot`：
先写一份 system 备份快照，再在单事务里锁文件、比对 revn、替换主数据
并标删两类缩略图，提交后广播 `file-restored`。M106 补了
`get-error-reports`/`get-error-report`：只接受带
`error-reports:read` 的 Access Token，列表按 `(created_at, id)`
游标分页并把过滤条件下推 `server_error_report`，详情读原始 Transit
content 后按 Clojure 规则合成 `kind`/`version`。`ParamKind::Instant`
同时接受 RFC 3339 字符串，GET 游标可直接传 ISO 时间。M107 补了
`get-subscription-usage`：会话鉴权、无参数，按
`sql:get-subscription-editors` 列出当前 profile 拥有的存活团队里
所有 `can_edit` 成员，回 `{editors: [{id, name, email}]}`。M108 补了
`create-demo-profile`：`demo-users` flag 把关，`expires-in` 限在
5 分钟与全局删除延迟之间，`skip-onboarding`/`renderer` 写进 props；
单事务插 profile、`Default` 团队、`Drafts` 项目与默认引用，并入队
`demo-purge`。演示密码改用 argon2id。M109 补了
`get-subscription-warning`：`admin-console` 关闭时回 `null`，打开时
经 `NitrateHttpClient` 读 Nitrate 的到期提醒，传输失败重试 3 次，
5xx 回 `nitrate-unavailable`，4xx/204/schema 不符回 `null`。M110 补了
同一客户端的 `get-nitrate-connectivity` 与
`get-owned-organizations-summary`：前者回 `{licenses}` 或 `null`，
后者回组织列表并在有 `logo-id` 时拼 `custom-photo`，不可用时回
`[]`。M111 补了 `get-nitrate-activation-code-request`（读
`api/identity`，把身份与邮箱编码成 base64 文本附件）和
`redeem-nitrate-activation-code`（POST 兑换接口，410/409/其它 4xx
分别映射为过期/已用/无效）；`response` 新增原样文本体，
`PgNitrateProfiles` 提供邮箱读取。M112 补了
`check-organization-members`：flag 关闭回 `{}`，打开时先
`assert-membership`（不存在/非成员两种校验错误），再按
`sql:get-profiles-by-emails` 查未删除 profile，对照
`api/organizations/<org>/members-list` 逐邮箱回布尔值；成员列表
不可用时全 false，与 Clojure 的 `(into #{} nil)` 一致。M113 补了
`all-organization-members-in-team`：flag 关闭回 `false`；打开时先按
`teams/get-permissions` 要求 owner/admin，再做组织成员校验，最后比较
组织成员集合是否为 `team_profile_rel` 成员集合的子集；成员列表不可用时
按空集处理恒为 true。新增 `NitrateTeamStore` 两条读，由 `PgTeamStore`
实现。M114 补了 `all-team-members-in-organizations`：flag 关闭回 `{}`；
打开时同样要求 owner/admin，先校验请求者在每个组织内的成员资格，再逐个
组织比较团队成员是否都在其中，回 `{org-id: bool}`。M115 补了
`check-team-external-invitations`：读组织权限判断
`add-anybody-to-team`（缺省 `"anyone"`），否则从未过期邀请邮箱里去掉
组织成员，回 `{has-external-invitations, allows-anybody}`；新增
`organization_permissions` 与 `team_invitation_emails` 两条读。M116 补了
`get-leave-organization-summary`：读组织摘要与请求者团队，校验默认团队，
按 owner 与成员数分出可删、可转、可退团队；再用团队文件数把有文件的
候选与默认团队改为脱离，回转移候选成员（不含请求者）、入组时间与组织
人数；新增 `organization_summary` 与三条团队读。M117 补了
`create-team-with-invitations`：清理去重邮箱、检查 25 条上限与邀请者
静音状态，建团队后复用邀请流水线写行、签令牌并入队邮件，回团队对象；
新增 `TeamCreationStore` 窄接口。M118 补了
`remove-team-from-organization`：要求 owner 且非默认团队，校验组织成员
资格与 `move-teams` 策略，再调用 Nitrate 的 `remove-team`，成功回 204。
M119 补了 `leave-organization` 的完整离开流程：校验组织 owner、删除集合
与转移/退出集合的精确匹配及转移目标，随后删除无文件团队、离开共享团队、
按需给默认团队加组织名前缀并清 `is_default`，最后 POST
`api/organizations/<org>/remove-user`；删除团队同时镜像到 Nitrate。
M120 补了 `check-nitrate-sso`：按 `team-id`/`organization-id` 查 Nitrate
的组织 SSO 配置，先校验团队读权限，再用 `http_session_v2.props` 判断
会话是否已满足；活跃且无可用会话时走 OIDC 发现并签 4 小时 state，回
`authorization_endpoint` 的授权重定向，缺 issuer 回空 `redirect-uri`。
M121 补了 `add-team-to-organization`：要求团队 owner 且非默认团队、请求者
是目标组织成员，读双方组织权限后按源 `move-teams`（`never`/`myOrganizations`
/`always`）与目标 `create-teams` 放行或拒绝；随后为组织外的团队成员建
`Personal Projects` 默认团队并 `POST add-user`，再 `POST add-team`，最后
按 `new-team-members` 删除不属于组织的待处理邀请。下一步转向剩余管理端
命令；`update-file` 与 binfile 依赖仍暂缓，`clone-template` 也受 binfile
约束。
M122 补了管理端入口与四条只读命令：`authenticate`、`get-profile-by-id`、
`get-profile-by-email`、`get-air-gapped`。`/api/management/methods` 的
共享键门终于接上：显式 `admin-console-shared-key` 优先，否则由
`PENPOT_SECRET_KEY` 经 HKDF-BLAKE2b-512 派生；管理端命名空间只在
`admin-console` flag 打开时注册。下一步继续 `app.rpc.management.nitrate`
剩下的 23 条（团队摘要、邀请、通知与 SSO 校验）。
M123 补了 `get-penpot-version`、`get-teams-summary`、
`get-managed-profiles` 与 `get-organization-member-team-counts`：版本由
`config::Version::parse` 拆字段（`PENPOT_VERSION` → `version.txt` →
`develop`），团队摘要把文件的合计与团队行一起回，可管理资料和组织成员
团队数走 `ManagementStore` 四条读（`PgProfileStore` 实现）。下一步继续
邀请、通知与 SSO 校验那批管理端写命令。
M124 补了管理端 `update-profile-theme`：只收 `light`/`dark`/`system`，
成功回 204，行缺失回 `object-not-found`（与 `db/get-by-id` 一致），并
把 M122 的 `authenticate` 缺行错误码一并改正。下一步接
`update-profile-props`、邀请与通知。
M125 补了管理端 `update-profile-props`：复用主命名空间的闭集校验与
`PgProfileSettingsStore` 锁行合并，上限 `profile-props-max-size`，回
过滤后的 props。下一步接邀请与通知那批管理端写命令。
M126 补了管理端 `notify-user-added-to-organization`：公开回调建
`Personal Projects` 默认团队并回 `{id}`，复用 M121 的
`NitrateOrganizationStore` 与默认团队 features。下一步接组织邀请与
通知那批管理端写命令。
M127 补了管理端 `get-remove-from-organization-summary`：抽出
`leave_state` 与主命名空间共用，按目标 profile 算删除/转移/退出/脱离
四个计数，默认团队不合规回 `not-valid-teams`。下一步接组织邀请与
通知那批管理端写命令。
M128 补了管理端非成员邀请的成对命令：`exists-...`（回 `{exists}`）与
`delete-...`（204），按成员邮箱判定/删除团队邀请。下一步接组织邀请
与通知那批管理端写命令。
M129 补了管理端组织邀请三条命令：列表按 Nitrate 摘要团队取每个邮箱
最新一条有效邀请并补 profile 与照片 URL，单删先清洗邮箱，全删公开。
下一步接组织 logo 上传与管理端通知那批写命令。
M130 补了组织 logo 上传：`content` 只收五种图片类型，可选
`previous-id` 先 touch 旧对象，再按哈希与 `organization` 桶去重写
`storage_object`，回 `{id}`。下一步接管理端通知那批写命令。
M131 补了 `get-teams-detail`：按 Nitrate 摘要团队查未删非默认团队的
owner、最后活动与三个计数，照片 id 才拼 URL。下一步接管理端通知那批
写命令。
M132 补了 `notify-team-change`：把团队的 `id`/`is-your-penpot`/
`organization` 发到团队主题，组织不再有 `id` 时附带通知文案。下一步
接组织删除通知那批写命令。
M133 补了 `notify-organization-deletion`：抽共享的
`manage-deleted-organization-teams`，按文件数给导入团队加前缀或软删，
再发 `:organization-deleted`。下一步接按用户的通知删除。
M134 补了 `notify-user-organizations-deletion`：用新的
`owned_organizations` 读用户拥有的组织，按组织顺序复用同一份删除计划。
下一步接管理端组织邀请与续费邮件那批写命令。
M135 补了 `invite-to-organization`：先按 `organization.id` 取 Nitrate
摘要并比对 owner，品牌（名称、logo、头像底色、SSO 提示）只用摘要，
再写 `(org_id, email)` 组织邀请行并同事务排队 `invite-to-organization`
邮件；令牌 100 年有效，5 分钟内重复请求只刷新不重发。下一步接
`remove-from-organization` 与续费邮件那批写命令。
M136 补了 `remove-from-organization`：按摘要团队算出待删/待移交/待退出，
移交组用 `reassign_target` 选接手人，再把 `leave-organization` 的执行段
抽成共用计划复用；最后向被移除用户发 `:user-organization-change`。
下一步接续费邮件与组织 SSO 那批写命令。
M137 补了 `send-renewal-email`：格式化金额、按 null/显式姓名决定
抬头，渲染 `renewal-notice` 并写 `sendmail` 任务；模板引擎补了
`for` 单块展开与 `empty?` 过滤。下一步接组织 SSO 检查那批写命令。
M138 补了 `check-organization-sso`：公开命令先做 issuer 的
http(s)/host/IP literal 检查，再走 OIDC 发现与 token endpoint 假
auth code 探测；只有 `invalid_grant` 回有效，其余失败回 false。
下一步接组织 SSO 变更通知。
M139 补了 `notify-organization-sso-change`：`updated-props` 为 true
时清该组织的 SSO 会话，随后总是发布 `:organization-change-sso`；
`announce-activation` 为 true 时给成员与待处理邀请人发
`organization-setup-sso` 邮件，邮箱按小写去重并跳过 muted、bounce
或 complaint 超阈值的 profile。下一步接批量建号与导入导出那批命令。
M140 补了 `bulk-create-profiles`：地址按顺序清洗，已有或本批先前刚建的
地址记入 `skipped`，其余写为已激活账号并共用一次派生的密码哈希；
props 合并 `create-profile` 默认值。旗标
`admin-console-bulk-create-profiles` 关闭时回限制错误。下一步接
binfile 导入导出与 `update-file`。
M141 补了 `upload-tempfile`：管理端命令，`content` 限图片与 PDF/ZIP，
写入 `tempfile` 桶并给 10 分钟 `touched-at`，回 `{id, uri}`。下一步接
团队访问请求与字体变体创建。
M142 补了 `create-team-access-request`：`team-id` 或 `file-id` 至少给
一个，检查请求人 muted、owner 邮箱报告与 24 小时去重，按团队/文件
与 Personal Projects 只读条件选模板，请求与邮件同事务写入。下一步接
binfile 导入导出、`update-file` 与字体变体创建。
M143 补了 `create-font-variant`：逐个组装 `uploads` 里的上传会话，
限四种字体 mtype 与默认 30 MiB，写入 `team-font-variant` 桶后插行。
缺格式转换、配额与审计未接。下一步接 binfile 导入导出与 `update-file`。
M144 补了 `crates/ldap`：明文/LDAPS/StartTLS 连接、BER 编解码、
bind/search 与过滤子集，先服务账号 bind、检索、再按条目 DN 认证。
下一步把 `login-with-ldap` 接到 `AuthCommands`，再回 binfile。
M145 补了 `login-with-ldap`：11 个 `ldap-*` 配置键解码；provider 只在
flag 打开且 host 与 bind 凭证齐全时建立，否则回
`ldap-not-initialized`。流程按输入邮箱查资料做锁定门，目录拒绝记失败，
应答缺属性回 `wrong-ldap-response`。认证通过后按目录邮箱取资料，缺行
走注册事务建 `auth-backend = ldap` 的激活资料（默认团队与 `Drafts`
同事务），props 用 `create-profile` 默认值，最后复用密码登录的
session/cookie 应答。下一步转 `export-binfile`。
M146 补了 `crates/binfile` 的 JSON 编码器：关键字键转 lowerCamelCase、
字符串键不动，关键字/符号值去标记，UUID 与 instant 转字符串，集合转
数组，二进制转 base64，`PathData` 转段数组。非有限浮点、未知 tag 与
非标量键报错。下一步用它写 binfile 导出布局。
M147 补了 `crates/binfile` 的 `layout`：按 v3 路径产出文件、页面、图形、
组件、颜色、字体排版与 tokens 条目，`manifest.json` 带文件表、关系与外部
库；detach 去掉指向别的文件的颜色、组件与文本引用并删 `:libraries`。
下一步把它接进 RPC，并补媒体、缩略图与存储对象。
M148 把导出接到 RPC：`export-binfile` 先验登录与读权限，再 realize
文件数据，按 v3 布局生成条目与 `manifest.json`，把 stored ZIP 写进
`tempfile` 桶并回 SSE `end`。命令只放行 `detach-libraries`，引用媒体的
文件暂拒。下一步补媒体、缩略图与存储对象，再转向导入。
M149 补齐导出载荷：用 `collect-used-media` 取媒体行写
`files/<id>/media/`，按 `<file>/<page>/<frame>/<tag>` 写缩略图文档，
再把媒体与缩略图的 storage 对象逐个写成 `objects/<id>.json` 与
`objects/<id><ext>`。缺对象直接回 `binfile-storage-object`。下一步补
DTCG tokens 与 `tokens-status`，然后转向导入。
M150 补了 `include-libraries` 与 `link-later`：前者递归展开库文件、
多文件出条目并在 manifest 写直接库关系；后者只导出请求文件，manifest
的 `externalLibraries` 带 id/name/slug 与 `usedBy`。`merge-libraries`
仍回 `export-type-not-implemented`。下一步补 DTCG tokens 与
`tokens-status`，再转向导入。
M151 补了导入侧的 ZIP 读取器：stored/deflate、CRC、大小上限与路径
穿越校验。M152 按 `v3.clj/index-entries` 给归档路径分类，M153 解
manifest 并只放行 `penpot/export-files`，M154 在写库前生成
`ImportPlan`，M155/M156 解文件与页面文档。M157 解图形文档并补
`cleaner.clj` 的 bool content、阴影颜色引用、非法阴影 id 与旧 flex
方向；M158 把这些文档组装成 `ImportedFile`（页面排序、objects 挂载、
集合过滤、组件内对象清理）。M159 补对象 hash 校验与上传后的 id 映射。
M160 用映射后的 id 排媒体行与对象缩略图行。M161 把归档 JSON 转回
transit 值（键、枚举、UUID、instant、touched），供 `file.data` 组装。
M162 组装 `file.data`（pages/pages-index、分类、组件、tokens、
plugin-data）。M163 定稿文件行字段与存储版 `file.data`（去 nil、
新 id、options、tokens-source、导入时间戳）。M164 把文件、行计划、
库关系与待上传对象收成一份写计划。M165 落导入事务：
`pg::binfile_import` 锁项目后写 `file`/`file_data`/媒体/缩略图/
库关系并 touch 项目，`file_data` 用 v4 fdata blob，重复文件 id 回
`object-not-found`；导入不写 `file_profile_rel`，访问按项目团队算。
M166 接上 `import-binfile`：multipart/upload-id、v3 版本识别、
feature 检查、对象上传、SSE progress/end 与 server 接线；
`resolution` 仍是空 map。下一步补导入完成度（会话消费、外部库、
migrations）并转 `clone-template`。
M167 补了 `clone-template`：先查项目编辑权限，再从
`builtin-templates/<id>` 或 onboarding 的 `:file-uri` 取模板，复用
M166 的导入流水线写库并回同一 progress/end；`audit-log` 打开时逐文件
写 `create-file` 事件。下一步只剩 `update-file` 一条 RPC 命令。
M168 开始 `update-file` 的变更处理器：新 `crates/changes` 落页面与
集合族（comment-thread-position、guide/flow/default-grid、page 增删改移、
plugin-data、color/media/typography），未移植类型回
`validation/invalid-change`；`add-page` 的空页与 `create-file` 共用
`changes::make_empty_page`，config 补 `NO_TEAM_INHERITABLE_FEATURES`。
M169 补 shape 族前两条：`:add-obj` 复刻 `ctst/add-shape`（父/画板
回退 root、index 插入、重复 id 幂等、copy 父级清 `remote-synced`），
`:del-obj` 复刻 `ctst/delete-shape`（递归删子孙、清父级引用）。
M170 补 `:mod-obj`：`:set`/`:assign`/`:set-touched`/`:set-remote-synced`，
`ctn/set-shape-attr` 的同步组表、几何与数值容差、文本 content diff 与
applied-tokens 分组都已移植。下一步补 `:mov-objects`/`:reg-objects`/
`:reorder-children`，再落 PG 存储与命令注册。
M171 补 `:mov-objects`：子孙环与组件嵌套环校验、copy 结构保护、
`after-shape`/`:index` 落位、旧父清理与 `:frame-id` 递归刷新。
下一步补 `:reg-objects`/`:reorder-children`/`:fix-obj`，再落 PG 存储
与 `update-file` 注册。
M172 补了 `:reorder-children` 与 `:fix-obj`：前者保留 `-1` 排序
规则且未列出的子项排前面，copy 默认拒绝结构变更；后者清理不存在
的子 id，未知 `:fix` 回 `internal/fix-not-implemented`。
M173 落 `pg::PgFileUpdateStore`：事务内锁文件行并复查
`revn`/`vern`，解码主 blob、应用 changes、去 nil 后按 v4 fdata
回写，同时写 `file_change`、项目时间与 `file_data`。
M174 注册 `update-file`：权限、feature、版本冲突与
`changes-with-metadata` 展平；应答只回提交前 `revn`，并补
`:file-change` 与共享文件的 `:library-change` 广播。RPC 命令面
到此 186 条 Clojure 命令均有同名 Rust 注册。下一步补文件迁移、
完整校验、自动快照、媒体引用修复与审计/webhook/climit，再收
storage 写后端。
M175 补组件变更族：`:add-component`、`:mod-component`、
`:del-component`、`:restore-component` 与 `:purge-component`。
删除默认把主实例和子孙复制进组件并按 `delta` 移动，`skip-undelete?`
直接移除；恢复清 `:objects`/`:deleted` 并更新主实例页和变体引用。
changes 37 条测试。下一步补 token 变更族与 `:reg-objects`。
M176 补 token 数据变更族：`:set-tokens-lib`、`:set-token`、
`:set-token-set`、`:set-token-theme`、`:set-tokens-status`、
`:set-base-font-size` 与 `:set-tokens-source`。新模块按
`penpot/tokens-lib/v1.4` 的三字段结构读写，集合树用
`G-`/`S-` 前缀嵌套，主题按组与名称两级有序映射；缺库时按
`ensure-tokens-lib` 建空库、隐藏主题与空状态。changes 47 条测试。
下一步补集合组重命名、集合/组移动与 `:reg-objects`。
M177 补 token 集合路径变更：`:rename-token-set-group`、
`:move-token-set` 与 `:move-token-set-group`。组改名与组移动按
旧前缀重写后代集合名并同步主题引用，同路径移动走保序重排。
changes 51 条测试。下一步补 `:reg-objects`，再收 `update-file`
的迁移、自动 snapshot、媒体引用修复、审计/webhook/climit 与
storage 写后端。
M178 补 `:reg-objects`：收集 shape 与父级链，只保留 `:group`/`:bool`，
按深度子先父后刷新；普通组复刻 `update-group-selrect` 的逆变换、
重建框与正变换，蒙版组复制首个子对象几何，空组不动；页面与组件
容器均支持。changes 56 条测试。到此 41 类文件变更全部有分派；
下一步补 `update-file` 的自动 snapshot、迁移、校验、媒体引用修复、
审计/webhook/climit 与 storage 写后端。
M179 补 `update-file` 自动快照：`AutoSnapshotPolicy` 按 flag、
`revn % every` 与 `modified_at` 超时判定；命中时同一事务内、主变更
行之前写系统快照的 `file_change` 与 `file_data`，内容是变更前数据，
label 为 `internal/snapshot/<旧 revn>`。config 接
`auto-file-snapshot-every`（5）与 `-timeout`（3h）。rpc 7 条 + pg 2 条
新测。已知偏差：删除延迟取全局 `deletion-delay`、快照固定 `db`
后端、`migrations` 为空数组。下一步补文件迁移、完整校验、媒体引用
修复、审计/webhook/climit 与 storage 写后端。
M180 补更新时媒体引用修复：`changes::media_refs` 收集 `:add-obj`
里的 `fill-image`、`metadata`、`fills`、`strokes` 与文本 content
引用；pg 适配器查属于别的文件的 `file_media_object`，按新 id 与
当前 `file_id` 复制，再 postwalk 改写形状。changes 62 条测试。
下一步补文件迁移、完整校验、审计/webhook/climit 与 storage 写后端。
M181 补 storage 写后端：`FileDataWriter` 上传编码后的主 blob 到
`file-data` 桶，`PgFileUpdateStore` 按 `file-data-backend` 选
`Db`/`Storage`，storage 行写 `storage-ref-id`、`data = NULL`，db
行清旧引用。config 接该键（默认 `db`）；server 用
`StorageFileBlobs` 上传。workspace 1517 passed + 82 ignored。
已知偏差：真实对象存储未跑、上传在事务外可能留下待 GC 对象、
`legacy-db` 写仍按 `db` 行、快照仍写 `db`。下一步补文件迁移、
完整校验与审计/webhook/climit。
M182 补自动快照的团队订阅保留期：锁文件时查团队 owner 的
`profile.props['~:subscription']`，`unlimited` 写 30 天，
`enterprise`/`nitrate` 写 90 天，`canceled`/`unpaid` 或未知
类型回全局 `deletion-delay`。pg `file_update` 8 条测试；
workspace 1519 passed + 82 ignored。已知偏差：相关子查询未跑
真实 PG，缺 owner 时回全局值。下一步补文件迁移、完整校验与
审计/webhook/climit。
M183 补新建文件的迁移登记：`AVAILABLE_MIGRATIONS` 抄录 v67 的
86 个名字，`NewFile` 与应答共用；PG 批量写 `file_migration`
并忽略冲突。新增 CLJC 源码对齐测试；workspace 1520 passed +
82 ignored。已知偏差：迁移变换本身仍未移植、快照应答仍为空集、
插入未跑真实 PG。下一步补迁移变换、完整校验与
审计/webhook/climit。
M184 补文件迁移读取：`FileBundleRow` 从 `file_migration` 聚合
迁移名，`get-file` 返回 `version` 与 `migrations`，查看器信封
也带迁移集合。`get-file` 用例断言 v67 与最后一项迁移；
workspace 1520 passed + 82 ignored。已知偏差：摘要/统计不返回
迁移、ETag 仍用固定标记、聚合未跑真实 PG。下一步补快照迁移、
迁移变换、完整校验与审计/webhook/climit。
M185 补快照迁移：手动与自动快照都写创建时的迁移集合；
快照预览返回 `migrations`；恢复在同一事务里替换
`file_migration`，NULL 快照回退到 `legacy-*` 子集。pg 新增回退
单测，rpc 快照相关 26 条通过；workspace 1521 passed + 82
ignored。已知偏差：相关 SQL 未跑真实 PG，未回填旧快照数据。
下一步补迁移变换、完整校验与 webhook/climit。
M186 补 `update-file` 审计事件：命令持可选 `AuditStore`，server
在 `audit-log` flag 打开时注入 `PgAuditStore`；成功后写
`name = update-file`、props 为文件身份（`id`/`name`/`features`/
`project-id`/`team-id`）的行，失败只 warn。files 新增 1 条用例；
workspace 1522 passed + 82 ignored。已知偏差：中间件审计阶段
仍为空操作，未跑真实 PG。下一步补 webhook 事件与 climit。
M187 补 ETag 迁移标记：`get-file` 的 ETag 源串改用
`AVAILABLE_MIGRATIONS` 拼接串的 BLAKE2b-256 摘要，经 `OnceLock`
缓存；摘要随迁移集合变化，不再用固定占位。workspace 1523
passed + 82 ignored。已知偏差：摘要算法与 Clojure murmur3 不同。
下一步补 webhook 事件与 climit。
M188 补 `update-file` webhook：rpc 在 `webhooks` flag 下提交批量
`process-webhook-event`（label 去重、延迟 2 分钟、`max-retries 0`）；
worker 新增该 handler 与 `WebhookFanout`；pg 适配器按
team-id → project-id → file-id 查活动 hook，写一条 `webhook`/`trigger`
审计行，再逐个入 `run-webhook`（`max-retries 3`）。rpc/worker/pg
各新增 1 条用例；workspace 1526 passed + 82 ignored。已知偏差：
未跑真实 PG/Redis，审计中间件仍未移植。下一步补迁移变换、
完整校验与 climit。
M189 补 RPC 并发限流：`rpc::climit` 解析 `climit.edn`（最小 EDN
读取器），按 `(limit-id, key)` 缓存信号量，`Global` 单桶、
`Profile` 每 profile 一桶，队列满回 `:concurrency-limit/:queue-full`、
等待超时回 `:timeout`。`Command::climits` 携带命令级 id，
`scope` 固定先取 `root/global`、`root/by-profile`；`update-file`
按 `rseq` 后的顺序声明 global → by-profile。路由在 metrics span
内、db-transaction 外接入，server 只在 `rpc-climit` flag 下加载
`rpc-climit-config`，失败只 warn。climit 8 条 + router 2 条 +
files 1 条；workspace 1537 passed + 82 ignored。已知偏差：仅
`update-file` 有命令级桶，指标与缓存回收未接。下一步补迁移变换
与完整校验。
M190 补齐命令级限流元数据：`climit::COMMAND_LIMITS` 记录 21 条
`::climit/id`（auth、profile、缩略图、媒体、快照、binfile、字体、
插件、反馈、审计推送、update-file），注册处统一
`.climits(command_limits("x"))`；裸关键字是单全局桶，向量按
`get-limits` 反转成 global → by-profile。新增顺序用例与 Clojure 源
对拍（解析 `(sv/defmethod ::x` 与 `::climit/id`）；workspace
1539 passed + 82 ignored。已知偏差：`::climit/key-fn` 与 Clojure
一样无效，指标与 bucket 回收未接。下一步补迁移变换与完整校验。
M191 落文件迁移骨架：`rpc::file_migrations` 提供待办差集、按数字
版本合成 `legacy-N`、`need_migration` 判定与 `migrate_file` 主循环；
容器遍历保留 map 变体，`data` 补 `:id` 并删内嵌 `:version`。首批
移植 `legacy-2`、`legacy-5`、`0017`、`0029`、`0030` 五条变换，
其余待办回 `internal/migration-not-implemented`，不静默标记。
15 条单测通过；fmt 与 clippy（`-p rpc --all-targets`）通过。已知
偏差：执行尚未接 `update-file`、`check-file-data`/`libs`/新增
feature 未移植。下一步 M192：再落一批变换并把迁移接进
`update-file` 的写事务。
M192 补迁移执行与第二批变换：`build_data` 在解码后、快照前、应用
changes 前调用 `need_migration`/`migrate_file`；`persist` 用迁移后
的版本写 `file_change` 与 `file`，同事务 upsert `file_migration`，
自动快照记录迁移后的版本与集合。新增
`legacy-10`/`12`/`13`/`37`/`52`、`0014-clear-components-nil-objects`
与 `0024b` 七条变换。workspace 1563 passed + 82 ignored；fmt 与
clippy（all targets）通过。已知偏差：其余 74 条变换未移植，迁移新增
feature 与 `libs` 解析未接。下一步补剩余变换与完整校验。
M193 补第三批文件迁移：再落 11 条，覆盖交互清理、形状标志改名、
path/bool 几何、objects nil 键、空 content/shapes、bool-content
并入、image 转 rect 与组件 path 缺省。新增 `filter_sequence`、
`is_empty_sequence` 与 `update_container_maps` 助手；
`file_migrations` 32 条测试通过；fmt 与 clippy（`-p rpc
--all-targets`）通过。已知偏差：其余 63 条变换未移植，文本树/
几何类变换与 feature 登记仍未接。下一步 M194：文本树遍历与几何
钳制类变换（legacy-38/legacy-41/0028）。
M194 补文本树与几何迁移：`legacy-38` 把填充里的字符串渐变类型转
关键字（含文本 content 与 position-data），`legacy-41` 从 selrect
回填缺失几何（跳过 path/bool），`0021-fix-shape-svg-attrs` 把
svg-attrs 转 React prop 名、style 字符串转映射、svg-viewbox 转
rect 并登记 `fdata/shape-data-type`，`0028` 钳制圆角、布局、
描边、阴影、导出、网格与变体属性。`MigrationOutcome` 增
`features`，PG 把它并进自动快照、`file_change` 与
`file.features`。`file_migrations` 38 条测试通过；fmt 与 clippy
（`-p rpc -p pg --all-targets`）通过。已实现 27/86 条迁移。
已知偏差：svg 属性白名单过滤未做，其余 59 条变换未移植。
M195 补文本、tokens 与形状清洗：`legacy-26` 补单位矩阵，
`legacy-32` 复用 svg 属性转换并登记 feature，`0011` 补
`:content-group` touched 标记，`0025` 修复四层文本树，
`0026` 把 svg-raw 子 id 转 UUID，`0023` 去掉主题里不存在的
token set 名。`file_migrations` 44 条测试通过；fmt 与 clippy
（`-p rpc -p pg --all-targets`）通过。已实现 33/86 条迁移。
已知偏差：主题缺少 `:sets` 时不补空集，svg 属性白名单仍未做，
其余 53 条变换未移植。M196 补小型清洗：`legacy-53` 复用单位
矩阵、`legacy-59` 把 touched 字符串转关键字、`legacy-65` 清
plugin-data nil、`legacy-66` 把 `rx` 复制到四角、`legacy-67`
反转 shadow、`0006` 把旧文本扁平 fill 收进 `:fills`。
`file_migrations` 50 条测试通过；fmt 与 clippy
（`-p rpc -p pg --all-targets`）通过。已实现 39/86 条迁移。
已知偏差：`0006` 在无填充时不补 nil `:fills`，其余 47 条变换
未移植。M197 补描边/填充清洗与阴影颜色：
`0013-clear-invalid-strokes-and-fills` 按白名单清洗 stroke/fill
并展开嵌套 fill，`0015-clean-shadow-color` 收敛颜色键并过滤
无效阴影，`legacy-54` 先给阴影颜色去 nil 再过滤，
`0015-fix-text-attrs-blank-strings` 回填空白字体属性默认值。
`file_migrations` 54 条测试通过；fmt 与 clippy
（`-p rpc -p pg --all-targets`）通过。已实现 43/86 条迁移。
已知偏差：手写检查替代 malli json 解码，渐变 stops 数量上限未限，
其余 43 条变换未移植。M198 补组 token、库颜色与组件对象：
`0001` 去组上的 applied-tokens，`0008` 清洗库颜色键与 nil
opacity，`0009` 删无效库颜色，`0018` 按删除标记增删组件
`:objects`。`file_migrations` 58 条测试通过；fmt 与 clippy
（`-p rpc -p pg --all-targets`）通过。已实现 47/86 条迁移。
已知偏差：库颜色 name/path 用非空字符串近似 `::sm/text`，
其余 39 条变换未移植。M199 补路径内容与位置数据：
`0003-convert-path-content-v2` 把 path/bool shape 的旧 segment
向量按 28 字节格式打包为 `PathData`，nil/缺失 content 变为空
路径，已是 `PathData` 的值保持不变，并登记 `fdata/path-data`
feature；`0012-fix-position-data` 对文本 `position-data` 按 schema
JSON transformer 解码数字、UUID、布尔值和渐变类型。`file_migrations`
61 条测试通过；fmt 与 clippy（`-p rpc -p pg --all-targets`）通过。
已实现 49/86 条迁移。已知偏差：非法路径 segment 会失败，位置数据
仍按当前字段手写转换；其余 37 条变换未移植。M200 补交互与根图形：
`0002-clean-shape-interactions` 逐项解码并校验交互，删除无效项；
`0003-fix-root-shape` 重建零 id 根图形的 parent/frame、selrect、
points、矩阵、最小属性与 proportions，并对顶层 data 去 nil。
`file_migrations` 63 条测试通过；fmt 与 clippy
（`-p rpc -p pg --all-targets`）通过。已实现 51/86 条迁移。
已知偏差：交互字段按当前 schema 手写解码，path/bool 根图形的
selrect 仍用几何回退；其余 35 条变换未移植。M201 补旧路径与空组：
`legacy-3` 把 `:curve` 转 `:path`，从旧 `:segments` 顶点生成 content
并重建 selrect/points，修复 frame 几何与空 points 图形；`legacy-6`
按未钳制边界识别零宽/零高 path，并从 content 重算几何。`legacy-8`
在页面与组件容器里反复删除空 group 或缺 selrect 的 group，同步清理
父级 shapes；`legacy-9` 在页面里删除空组和孤儿组。`file_migrations`
67 条测试通过；rpc 全量、fmt 与 clippy 通过。已实现 55/86 条迁移。
已知偏差：旧 segments 只读顶点 x/y，不还原控制点语义；其余 31 条
变换未移植。M202 补子引用与几何清洗：`legacy-11` 让 frame 丢掉不
存在的子 id；`legacy-18` 删除 text 的 `position-data`；`legacy-25`
规整非根图形 selrect 并登记 `fdata/shape-data-type`；`legacy-33` 复用
根图形重建处理零 id 图形。`file_migrations` 71 条测试通过；rpc 全量、
fmt 与 clippy 通过。已实现 59/86 条迁移。已知偏差：Rust 地图值不需要
`create-shape` 记录转换；其余 27 条变换未移植。下一步 M203：
legacy-14/16/17/19（图片填充、颜色与文本位置数据校验）。M203 已补：
`legacy-14` 删除默认灰图片填充和 frame thumbnail；`legacy-16` 把
扁平 fills/strokes 收进列表；`legacy-17` 清掉重复的默认图片 fill；
`legacy-19` 删除不与文本包围盒相交的 position-data。`file_migrations`
75 条测试通过；rpc 全量、fmt 与 clippy 通过。已实现 63/86 条迁移。
已知偏差：颜色统一转大写，position-data 缺 points 时按不相交处理；
其余 23 条变换未移植。M204 补父链与文本节点清洗：`legacy-28` 沿
parent-id 找最近 frame 并重算 frame-id；`legacy-29` 清理文本节点里
非 UUID 的引用 id；`legacy-43` 过滤文本 fills 并把数字字体属性转
字符串；`legacy-44` 把字符串阴影颜色转成 map 并过滤无效阴影。
`file_migrations` 79 条测试通过；rpc 全量、fmt 与 clippy 通过。
已实现 67/86 条迁移。已知偏差：paragraph-set 不处理，阴影校验复用
已有近似实现；其余 19 条变换未移植。M205 补默认引用与路径参数：
`legacy-45` 补 frame/parent 默认值，`legacy-46` 删除 thumbnail，
`legacy-49` 取消交互相关对象的隐藏，`legacy-50` 规整 path segment
params 并补齐 curve 控制点。`file_migrations` 83 条测试通过；rpc
全量、fmt 与 clippy 通过。已实现 71/86 条迁移。已知偏差：params 的
points 记录只按 key/value 序列近似转换；其余 15 条变换未移植。
M206 补 swap-slot 与页面选项迁移：`legacy-48` 只让 subcopy head
保留 swap-slot touched；`legacy-51` 过滤无效库颜色；`legacy-55`
把页面 options 的 grids/background/flows/guides/comment 位置迁到
页面级；`legacy-56` 过滤 shape 与文本节点 fills，并删除 nil
`shape-ref`。`file_migrations` 87 条测试通过；rpc 全量、fmt 与
clippy 通过。已实现 75/86 条迁移，剩 11 条。M207 补页面位置与
token 状态迁移：`legacy-57` 清理 nil 页面并规范 comment 位置；
`0016` 从 position-data 恢复文本叶节点 fills；`0027` 从 legacy
tokens-lib 生成 tagged tokens-status。`file_migrations` 90 条测试
通过；rpc 全量、fmt 与 clippy 通过。已实现 78/86 条迁移，剩 8 条。
M208 补 token 集 id 去重：`0014-fix-tokens-lib-duplicate-ids` 递归
扫描 `:sets` 分组，保留首个 id，重复项换新 UUID，tagged 与 map 形态
都原样保留。`file_migrations` 93 条测试通过；rpc 全量、fmt 与
clippy 通过。已实现 79/86 条迁移，剩 7 条。M209 补组件复制环：
`legacy-62` 找 `:id` 等于 `:shape-ref` 的图形，定位所在实例头后摘除
整段复制的组件链接；组件对象 map 变体不变。`file_migrations` 95 条
测试通过；rpc 全量、fmt 与 clippy 通过。已实现 80/86 条迁移，
剩 6 条。M210 补同文件组件引用解析与 `legacy-47`：按实例头、组件
页与 main-instance 递归定位参照图形，删除与参照相同且父级为 main
instance 的 swap-slot。`file_migrations` 96 条测试通过；rpc 全量、
fmt 与 clippy 通过。已实现 81/86 条迁移，剩 5 条。M211 把引用解析
接到组件修复：新增 `update-all-shapes` 遍历，`0019` 给被换的
subcopy head 补 near-match swap-slot，`0020` 回写 component-id/file
并迭代到稳定，`0022` 先归一 component-root false 再重跑两者。
`file_migrations` 99 条测试通过；rpc 全量、fmt 与 clippy 通过。
已实现 84/86 条迁移，剩 2 条（`0009`、`0010`）。M212–M213 收口：
`0010-fix-swap-slots-pointing-non-existent-shapes` 沿实例头与组件
引用链解析 swap-slot，失败时删除；`0009-add-partial-text-touched-flags`
只处理带 `shape-ref` 的文本复制件，按文本、属性和结构差异补 touched。
`file_migrations` 102 条测试通过；rpc 全量、fmt 与 clippy 通过。
已实现 86/86 条迁移。已知偏差：`0010` 仍只解析本文件引用，外部库
引用按未解析处理。M214 开始补 `update-file` 校验：新增
`rpc::file_validation`，按变更批次取受影响页面/组件，检查几何、
父子链、frame、重复子级、swap-slot、文本 touched、组件 objects
与自引用；命令接 `file-validation`/`soft-file-validation` 与
`skip-validate`，并补文件版本上限检查。`file_validation` 18 条、
rpc 全量、pg 单测、fmt 与 clippy 通过。已知偏差：实例上下文、
组件引用解析、外部库与 schema 校验尚未接入。M215 补同文件组件
上下文：按 `main-top`/`copy-nested` 等上下文检查根与嵌套规则，
解析活组件页与已删组件 objects 的 `shape-ref`，补 ref 头部一致性、
component-id/file 一致性、缺失 swap-slot、变体容器/变体组件与
main-inside-main。`file_validation` 27 条、rpc 单测、pg 单测、
fmt 与 clippy 通过。已知偏差：外部库引用按不可判定跳过，
`file-schema-validation` 与通用审计中间件未接。M216 补外部库解析：
`file_validation` 新增 `Libraries` 与 `validate_affected_with_libraries`，
组件、参照图形与 `shape-in-reference` 按 `component-file` 在当前文件
或库文件中解析，未加载的库仍跳过。`pg` 的 `update-file` 在校验开启时
用递归 CTE 读取直接与间接库并逐行 `decode_file_blob`，库不做迁移。
`file_validation` 30 条、pg `file_update` 10 条、rpc 全量、fmt 与
clippy 通过。已知偏差：库无弱引用缓存、`update-file` 无 live PG 用例。
M217 补迁移侧外部库引用：`migrate_file_with_libraries` 把解码后的
`Libraries` 交给迁移分派，`find_ref_shape_in` 按 `component-file`
在当前文件或库文件中解析，`0010` 的 swap-slot 链整条带库递归；`pg`
的 `update-file` 同时把库交给迁移与校验。`file_migrations` 104 条、
pg 单测 59 条、rpc 全量 303 条、fmt 与 clippy 通过。已知偏差：
`0009`/`0019`/`0020`/`0022`/`legacy-47` 仍只解析本文件引用。
M218 把其余迁移接到库解析：`0009` 的文本比对、`0019` 的近邻交换槽、
`0020`/`0022` 的组件 id 同步都改走 `find_ref_shape_in`，`legacy-47`
保持参考实现的克隆兼容写法。`file_migrations` 106 条、pg 单测 59 条、
rpc 全量、fmt 与 clippy 通过。已知偏差：`legacy-47` 只看本文件。
M219 补 `file-gc` 的已删组件清理：`prune_deleted_components` 收集
`:deleted true` 组件，先查当前文件的页面与组件对象，再按
`sql:get-files-for-library` 解码把本文件当库的活文件，按
`component-id`/`component-file` 判定引用；未被引用的从 `components`
删除并保留 map 变体，`db`/`legacy-db` 后端写回重编码的 blob。含
pointer 页或消费方不可读时跳过，避免误删。`file_gc` 15 条、pg 库
65 条、fmt 与 clippy 通过。已知偏差：`storage` 后端未回写；
pointer 页的 realize 下一步补。
M220 补 `file-gc` 的指针页 realize：`SQL_FILE_FRAGMENT` 读本文件的
活 fragment，`realize_file_pointers` 收集顶层与 `pages-index` 的
pointer id 后逐个解码（`storage` 行走 blob reader），
`apply_resolved_pointers` 原位替换并保留 map 变体与键顺序；展开后的
`db`/`legacy-db` 数据随组件清理一起写回，媒体引用、frame 缩略图 id
与组件引用判定因此能看到指针页里的图形。`file_gc` 17 条、pg 库
67 条、fmt 与 clippy 通过。已知偏差：`storage` 后端的 realize 结果
不写回，只在本次 GC 的内存视图里生效。
M221 补通用审计中间件：新增 `rpc::audit_middleware::AuditRecorder`
与 `build_row`，成功命令写一行 `audit_log`（`type=action`、
`source=backend`、管理端加 `management-` 前缀、匿名用零 profile 与
`0.0.0.0`），`props` 去 nil、限定键与保留键，`context` 带
`request-id`；路由在成功后写库，失败只 warn。`Command::skip_audit`
对应 `::audit/skip`，已标 `push-audit-events` 与四条缩略图命令；
`server` 在 `audit-log` flag 下注入 `PgAuditStore`。router 33 条、
rpc 全量 309 条、fmt 与 clippy 通过。已知偏差：telemetry 过滤、
webhook 批量与更完整的 context 未接。
M222 补 `file-gc` 的后置清洗：`rpc::file_migrations::clean_file_data`
对 `pages-index` 与 `components` 的每个图形做阴影颜色收敛、旧
`layout-flex-dir` 改名（补齐 `reverse-column`）与 `svg-attrs` React
prop 转换，容器对象去 `nil` 键、顶层去 `nil` 值；`file-gc` 在指针页
realize 后调用，变化时与 realize/组件清理结果一起写回
`db`/`legacy-db`。`file_migrations` 108 条、pg 库 67 条、fmt 与
clippy 通过。已知偏差：根图形几何重建仍只在迁移 `0003`；`storage`
后端不写回。
M223 补文件 schema 校验：`rpc::file_schema::validate_file_data` 检查
`pages`/`pages-index`/`components` 的容器形态、UUID 键与 `:id` 一致、
页面 `:objects`、图形 `:id`/`:parent-id`/`:frame-id` 与几何字段类型；
`update-file` 按 `file-schema-validation` 与
`soft-file-schema-validation` 启用，`skip-validate` 跳过严格模式；
`file-gc` 在 `clean-file` 后硬校验，失败回滚该文件。`file_schema`
5 条、rpc `files` 151 条、pg 库 67 条、fmt 与 clippy 通过。已知偏差：
完整 malli `schema:data` 未移植，只覆盖核心结构不变量。
M224 补 `file-gc` 的 `storage` 写回：`PgFileGc` 增加
`FileDataBlobStore` 写端，组件清理对 `storage` 文件同样执行；
realize/clean/prune 有变化时重新编码为 v4 blob，写入新对象并把
`file_data.metadata.storage-ref-id` 指向它，旧对象交给 touched-object
GC。`server` 同时注入读端与写端，缺写端时维持内存视图。`file_gc`
新增写回用例，pg 库 68 条、fmt 与 clippy 通过。已知偏差：无 live PG
用例。
M225 补资产与 options 的 schema 校验：`validate_file_data` 新增
`colors`（键与 `:id`、`:name`、可选 `:path`/`:opacity`、三种颜色
属性恰有一个）、`typographies`（`:id` 与十个必填字符串字段）、
`options`（`:components-v2` 布尔、`:base-font-size` 字符串）与
`tokens-source` 的 UUID 检查；容器 `:type` 限定 `:page`/`:component`。
`file_schema` 9 条、rpc 全量 320 条、pg 库 68 条、fmt 与 clippy
通过。已知偏差：图形与 token 库的完整 malli 结构未移植。
M226 补审计 telemetry 分支：`AuditRecorder` 增加 `audit`/`telemetry`
开关，telemetry 开启时额外写一行 `telemetry:backend`，时间截到天、
props 只留 UUID/布尔/数字、context 只留安全键；基础 context 增加
`initiator`、`client-version`、`client-user-agent` 与
`external-session-id`。`server` 在任一 flag 开启时注册中间件。
`audit_middleware` 6 条、rpc 全量 322 条、fmt 与 clippy 通过。
已知偏差：审计 webhook 入队未接。
M227 补图形字段 schema：`check_shape` 新增 `:name` 字符串、必填
keyword `:type`、组件引用 UUID、`:shapes` 的 UUID 列表、
`:fills`/`:strokes` 的 map 列表，以及 `:selrect`/`:points` 的
数字几何字段。`file_schema` 11 条、rpc 全量 324 条、pg 库 68 条、
fmt 与 clippy 通过。已知偏差：各图形类型的专属字段未逐项移植。
M228 补审计 webhook 分支：`Command` 增加 `webhook` 元数据，
`Registry` 按参考清单给 23 条命令打标；路由成功后用 `event_payload`
生成事件，默认 `rpc:<name>` 单条入队，`update-project-pin` 按
`profile-id + project-id` 延迟 5 秒去重。`WebhookEvents::submit`
增加 `dedupe` 参数，`update-file` 保留 2 分钟批量。`server` 在
`webhooks` flag 下给 `AppState` 注入 `PgWebhookEvents`。router 36 条、
rpc 全量 324 条、pg 库 68 条、fmt 与 clippy 通过。
M229 补图形标量字段 schema：`check_shape_fields` 校验七个布尔字段、
六个 keyword 字段、`opacity`/圆角/描边宽度数字，以及 `:blur` 的
类型与数值。`file_schema` 12 条、rpc 全量 325 条、pg 库 68 条、
fmt 与 clippy 通过。已知偏差：文本内容树与路径段未移植。
M230 补 `export-binfile` 的 `merge-libraries`：`binfile::merge::absorb_assets`
把被使用的库组件、颜色与字体排版吸收进文件；组件主实例放到
`Main components` 页（无则新建），保持原 id、移动几何与 path 内容，
并把实例与颜色/字体引用改指本文件。`export-binfile` 在 merge 模式下
递归读取全部库后逐个吸收，单文件包且不写 relations。binfile 97 条、
rpc `binfile` 19 条、rpc 全量 325 条、fmt 与 clippy 通过。已知偏差：
组件网格用 frame 边界而非旋转 bounding box、boolean 内容不移动、
DTCG tokens 未导出。
M231 补 `absorb-library`：`pg::library::absorb_library` 按
`sql:get-referenced-files` 顺序锁住共享库的存活消费方，解码并
realize 指针页后调用 `binfile::merge::absorb_assets`，按
`file-data-backend` 写回，消费方 `revn + 1`、刷新 `modified_at`
并清 `has_media_trimmed`。`set-file-shared` 关闭共享时先吸收再删
关系，`delete-file` 对共享文件先吸收再软删，worker 的
`delete-object` 在 savepoint 内吸收且失败只警告。pg 库 70 条、
rpc `files` 151 条、fmt 与 clippy 通过。已知偏差：吸收前不跑
文件迁移、指针页写回内联数据、无 live PG 实跑。

M232 补文本与路径 schema：`check_text` 校验 root → paragraph-set →
paragraph → 文本叶四层的 `:type`、非空 `:children`、字符串 `:text`、
字体字段、typography UUID 引用与 `:fills`；`check_position_data`
校验每项的几何数字、`:fills`、`rtl` 与文本属性；`check_path` 要求
`:content` 为 packed path data。`file_schema` 14 条、rpc 全量
327 条、fmt 与 clippy 通过。已知偏差：文本只校验结构，各图形
专属字段未逐项移植。

M233 补 DTCG tokens 导出：`binfile::dtcg::export_dtcg` 按
`ctob/export-dtcg-json` 展平 `penpot/tokens-lib` 的
sets/themes/active-themes，token 转 `$value`/`$type`/`$description`，
typography 与 shadow 复合值改成 DTCG 键，主题输出 selectedTokenSets，
`$metadata` 带 tokenSetOrder/activeThemes/activeSets。`export_entries`
改写 `tokens.json`，空的 tagged 库不再被误判而丢失。binfile 103 条、
fmt 与 clippy 通过。已知偏差：导入方向留 M234。

M234 补 DTCG tokens 导入：`binfile::dtcg::import_dtcg` 把多集文档
还原成 `penpot/tokens-lib/v1.4` tagged 值——按 `tokenSetOrder` 建
集合树，继承组上的 `$type`，丢弃未知类型 token，typography/shadow/
font-family 转回内部键，主题与 `activeSets`/`activeThemes` 恢复到
sets/themes/active-themes 三元组。`assemble_file` 用
`import_tokens` 解析 `tokens.json`，`file.data` 直接写 tagged 值，
DTCG 键不再做 kebab-case 改写。binfile 108 条、rpc `binfile` 19 条、
fmt 与 clippy 通过。已知偏差：`tokens-status` 名称未转 id、
`$extensions` 与引用解析未移植。

M235 补填充/描边/阴影 schema：`check_fill`/`check_stroke` 校验闭集
键、颜色/渐变/图片三选一、透明度、hex 颜色、描边样式/对齐/端点与
非负宽度；`check_gradient` 校验 linear/radial、几何数字与 stops；
`check_image` 校验宽高整数、mtype、UUID 与 transform；`check_shadow`
校验样式、偏移/模糊/扩散与纯色；库颜色复用同一组检查。`file_schema`
18 条、rpc 全量 331 条、fmt 与 clippy 通过。已知偏差：
`grids`/`exports`/`interactions`、布局属性与 `applied-tokens` 未校验。

M236 补网格/导出/交互 schema：`check_grid` 校验三种网格、display、
颜色参数与 size 下限；`check_export` 校验类型、正数倍率与后缀；
`check_interaction` 校验 action/event 枚举、目标 UUID、overlay 位置与
动画；`check_background_blur` 校验固定类型与非负值；
`check_applied_tokens` 校验 keyword 键与 token 名称；组件/滚动布尔位、
`grow-type` 与 `proportion` 补类型校验。`file_schema` 21 条、rpc 全量
334 条、fmt 与 clippy 通过。已知偏差：`layout-*` 布局属性未校验，
interaction 未按 action-type 做闭集检查。

M237 补布局属性 schema：`check_layout_attrs` 校验 flex/grid 布局、
方向、换行、间距与内边距类型、justify/align 枚举与 grid 方向；
`check_layout_gap`/`check_layout_box` 校验非负 gap、必填 p1–p4 与
可选 m1–m4；`check_grid_tracks` 校验四种轨道类型与非负 value；
`check_grid_cells` 校验单元格 id、行列整数、对齐枚举与 shapes UUID。
`file_schema` 23 条、rpc 全量 336 条、fmt 与 clippy 通过。已知偏差：
图形专属字段未逐项移植，布局属性未做跨字段一致性检查。

M238 补图形专属属性 schema：group/frame/bool 必须带 `:shapes`，bool 的
`:bool-type` 与路径 `:content` 进入校验；frame 的三个开关、rect/circle 的
`rx`/`ry`、image 的 `metadata`（整数宽高、UUID id、可选 mtype）与 svg-raw
的 map/string `content` 各有类型检查。`file_schema` 26 条、rpc 全量 339 条、
fmt 与 clippy 通过。已知偏差：基础字段仍按「存在才校验」，shape `:type`
未做闭集检查。

M239 补枚举取值与可空字段：shape `:type` 按 `shape-types` 闭集校验；
`blend-mode`、`constraints-h`/`constraints-v`、`layout-item-h-sizing`/
`layout-item-v-sizing`、`layout-item-align-self` 与 bool `:bool-type` 改用
`check_one_of`；`rotation`、`flip-x`、`flip-y` 接受 nil。`file_schema`
28 条、rpc 全量 341 条、fmt 与 clippy 通过。已知偏差：基础几何与
`selrect`/`points`/`transform` 仍按存在才校验，interaction 的 action
闭集未收紧。

M240 补 svg 溯源与 viewer 标记：`hide-in-viewer` 进入通用布尔位；
`svg-attrs`、`svg-defs`、`svg-transform`、`svg-viewbox` 存在时必须是
map（旧文件的 transform/viewbox 是普通 map，检查停在 map 层）。
`file_schema` 29 条、rpc 全量 342 条、fmt 与 clippy 通过。已知偏差：
`plugin-data` 未校验，图形基础字段仍按存在才校验。

M241 补 interaction 必填字段：interaction 必须有 `action-type` 与
`event-type`，`open-url` 必须带字符串 `url`；animation 必须有
`animation-type` 与 `easing`，slide 还要求 `way`/`direction`/
`offset-effect`，push 要求 `direction`。`file_schema` 30 条、rpc 全量
343 条、fmt 与 clippy 通过。已知偏差：`plugin-data` 未校验，
`overlay-position` 未按 point record 校验。

M242 补 shape 基础字段必填：`:name` 字符串；几何四键必填（bool/path
允许 nil）；`parent-id`/`frame-id` UUID；`:selrect` 为 rect；`:points`
为点集合；`:transform`/`:transform-inverse` 为 a–f 数字矩阵。
`file_schema` 33 条、rpc 全量 346 条、fmt 与 clippy 通过。已知偏差：
`plugin-data` 未校验，`overlay-position` 只校验 x/y，没有真实老文件
语料做回归。

M243 补 plugin-data 与 overlay 坐标：`check_plugin_data` 校验 keyword
插件键与字符串到字符串的内层 map；`overlay-position` 复用
`check_point_at`，x/y 都必填。`file_schema` 34 条、rpc 全量 347 条、
fmt 与 clippy 通过。已知偏差：`tokens-lib`/`tokens-status` 结构未校验。

M244 补 tokens-lib 与 tokens-status 外层结构：`check_tokens_lib` 接受
`penpot/tokens-lib*` 标签的三段 `[sets themes active-themes]` 与旧文件
的普通 map，要求 sets/themes 为 map、active-themes 为字符串集合；
`check_tokens_status` 接受 `penpot/tokens-status` 标签或普通 map，
两个可选 ID 集合必须是 UUID 集合。`file_schema` 35 条、rpc 全量
348 条、fmt 与 clippy 通过。已知偏差：token-set/token-theme/token
叶子字段未逐层移植；无真实老文件语料。

M245 补 token-set 与 token 叶子：`check_token_set_map` 递归遍历 sets
组树（键为字符串、节点为 map、深度上限 64），带 keyword 属性的节点
按 token set 校验；要求 UUID `:id`、规范化 `:name`、可选
`:description`/`:modified-at`、`:tokens` 为字符串键 map。
`check_token` 要求 UUID `:id`、合法 token 名、20 种类型之一与
`:value`；`penpot/token-set`/`penpot/token` 标签先解包。`file_schema`
36 条、rpc 全量 349 条、fmt 与 clippy 通过。已知偏差：token-theme
树仍停在 map 层，有序 map 与重复 id 检查未移植。

M246 补 token-theme 树：`check_token_theme_map` 校验两层
`字符串 -> 字符串 -> 主题`，组节点必须是 map，主题节点先解包
`penpot/token-theme*` 标签；`check_token_theme` 要求 UUID `:id`、
字符串 `:name`，`:group`/`:description`/`:external-id` 可选字符串、
`:is-source` 可选布尔、`:modified-at` 可选 instant、`:sets` 可选字符串
集合。`file_schema` 37 条、rpc 全量 350 条、fmt 与 clippy 通过。
已知偏差：完整 malli `schema:data` 未逐项移植，有序 map、重复 id 与
主题路径一致性未检查。

M247 补 page 字段：`check_page_fields` 校验 `:background`/
`:pixel-grid-color` 为 hex 颜色、`:pixel-grid-opacity` 为数字、
`:background-token` 为 token 名，并复用 `check_plugin_data`；
`:flows` 要求 UUID 键与 `:id`/`:name`/`:starting-frame`；`:guides`
要求 UUID 键、`:id`、`:axis` 为 x/y、数字 `:position` 与可选 hex
`:color`；`:comment-thread-positions` 要求 UUID 键、`:frame-id` 与
点坐标。`file_schema` 39 条、rpc 全量 352 条、fmt 与 clippy 通过。
已知偏差：`:default-grids` 未校验，完整 malli schema 未逐项移植。

M248 补 container 公共字段：`check_container` 给 page 与 component
共用 `:path`（字符串或 nil）、`:modified-at`（instant）和
`:plugin-data` 校验，页面专用检查不再重复 plugin-data。`file_schema`
40 条、rpc 全量 353 条、fmt 与 clippy 通过。已知偏差：组件容器额外
元数据未逐项移植，`:default-grids` 未校验。

M249 补 default-grids：`check_default_grids` 接受可选
`:square`/`:row`/`:column`，每项必须是 map 且有 `:color`（hex 与
opacity）；square 的 `:size` 下限 0.01，row/column 的 `:type` 取对齐
闭集、`:size` 下限 1，`margin`/`item-length`/`gutter` 可选数字。
`file_schema` 41 条、rpc 全量 354 条、fmt 与 clippy 通过。已知偏差：
不校验跨字段一致性，完整 malli schema 未逐项移植。

M250 补 shape 引用与 touched：`check_shape_refs` 统一校验
`:component-id`/`:component-file`/`:shape-ref`（nil 或 UUID）与
`:page-id`（UUID）；`check_shape_touched` 允许 nil，否则必须是
keyword 集合。`file_schema` 42 条、rpc 全量 355 条、fmt 与 clippy
通过。已知偏差：`touched` 未校验允许的关键字闭集。

M251 补 tokens-status 名称解析：`assemble_file` 读 `tokens-status.json`
后按 tokens-lib 的主题路径与集合全名换成 id，未知名称丢弃、重复只留
一次，无库时两个集合为空。输出 `penpot/tokens-status/v1` tagged 值，
与 Clojure Fressian handler 一致；`check_tokens_status` 兼容带版本
标签与单字段列表，迁移 0027 的标签也改成 `/v1`。binfile 110 条、
rpc lib 355 条与全量集成测试通过，fmt 与 clippy 通过。已知偏差：
`$extensions` 与 token 引用解析未移植；无真实老 binfile 语料。

M252 补 token 有序 map 与重复 id：tokens-lib 的 `:sets`、`:themes`
必须是 ordered map，sets 组树的组节点同样要 ordered；遍历时收集
token set 的 `:id`，重复即报错。rpc lib 356 条与全量集成测试通过，
fmt 与 clippy 通过。已知偏差：完整 malli `schema:data` 仍未逐项
移植；普通 map 形态按 Clojure schema 拒绝。

M253 补 component 容器字段：组件必须有字符串 `:path`、UUID
`:main-instance-id` 与 `:main-instance-page`；`:variant-id` 可选 UUID，
`:variant-properties` 可选向量且每项 `:name`/`:value` 为不超过 60 的
字符串。rpc lib 357 条通过，fmt 与 clippy 通过。已知偏差：组件
`:objects` 仍按 schema 可选；无真实组件文件语料。

M254 补 token 主题路径一致性：themes 树逐项校验后，主题 `:group`
必须等于组键、`:name` 必须等于主题键，不一致分别报错。rpc lib 358
条通过，fmt 与 clippy 通过。已知偏差：token set 的树键与 `:name`
一致性未检查；完整 malli 仍未逐项移植。

M255 补 token set 路径一致性：`check_token_set_map` 带 `prefix` 递归，
节点键必须是 `S-*` 或 `G-*`，其余报 `unexpected set key`；token set
的 `:name` 必须等于树键拼出的全路径，且只能挂在 `S-*` 键下；组节点
只能挂在 `G-*` 键下并保持 ordered map。新增
`token_set_paths_must_match_their_names`，既有夹具改为
`G-core -> S-colors`。rpc lib 359 条通过，fmt 与 clippy 通过。
已知偏差：完整 malli `schema:data` 仍未逐项移植。

M256 补 page 数值范围：新增 `safe_number`（有限且在有符号 32 位
范围内）与 `check_safe_number`。page `:index` 必须是整数，
`:pixel-grid-opacity`、guide `:position`、default-grids 的
`:size`/`:margin`/`:item-length`/`:gutter` 与 grid-color `:opacity`
必须是安全数值，下限检查保留。新增
`page_numbers_keep_integer_and_safe_ranges`，rpc lib 360 条通过，
fmt 与 clippy 通过。已知偏差：shape 数值字段仍只校验类型。

M257 补 shape 数值范围与 blur：新增 `non_negative_safe_number` 与
`check_non_negative_safe`。几何、rotation、proportion、opacity、
渐变几何、stroke-opacity/dash/gap、shadow offset/spread 改为安全数值；
r1–r4、stroke-width 与四边、shadow/blur 的 blur 值改为非负安全数值。
`check_blur` 补齐 `schema:blur` 的 id/type/value/hidden 四项。新增
`shape_numbers_keep_safe_ranges`，rpc lib 361 条通过，fmt 与 clippy
通过。已知偏差：text 专属数值字段未做范围检查。

M258 补文本 fills 与 position-data：`check_maybe_paints` 逐项调用
`check_fill`，标签带 `:fills[index]`，不再只看条目是否为 map；
position-data 的 x/y/width/height 改用 `safe_number`。新增
`text_node_fills_are_validated`，rpc lib 362 条通过，fmt 与 clippy
通过。已知偏差：`schema:fills` 向量上限未设。

M259 补库颜色附加字段：`check_colors` 对每个库颜色调用
`check_optional_instant` 与 `check_plugin_data`，与 typography、
container 的口径一致。既有颜色用例增加非 instant `modified-at` 与
非 map `plugin-data` 断言；rpc lib 362 条通过，fmt 与 clippy 通过。
已知偏差：完整 malli `schema:data` 未逐项移植。

M260 补几何原语数值范围：`check_rect` 要求 x/y/width/height 与
x1/y1/x2/y2 都是安全数值，缺失同样报错；`check_point_at`、`check_matrix`
与 rect/circle 的 rx/ry 也改走 `safe_number`。夹具补齐角点字段，
既有断言改用新文案；rpc lib 362 条通过，fmt 与 clippy 通过。
已知偏差：完整 malli `schema:data` 未逐项移植。

M261 补网格/导出/动画数值：shape grid 的 `:size` 增加安全数值检查，
margin/gutter/item-length 允许 nil 但要求安全数值；export `:scale`
必须是正的安全数值；animation `:duration` 必须是安全整数。删除不再
使用的 `check_optional_number`。rpc lib 362 条通过，fmt 与 clippy
通过。已知偏差：完整 malli `schema:data` 未逐项移植。

M262 补 shadow/export/blur 口径：`check_shadow` 不再拒绝多余键，改为
要求 style/offset-x/offset-y/blur/spread/hidden/color 全部存在；
export 与 background-blur 同样取消多余键拒绝，后者补要求 value 与
hidden。删除 `SHADOW_KEYS`。rpc lib 362 条通过，fmt 与 clippy 通过。
已知偏差：完整 malli `schema:data` 未逐项移植。

M263 补 token-set tokens 有序 map：`check_token_set` 在检查 token
内容前先要求 `:tokens` 是 ordered map，普通 map 直接报错并停止下钻。
既有两处 token 夹具改用 ordered map，新增普通 map 被拒绝的断言。
rpc lib 362 条通过，fmt 与 clippy 通过。`schema:token` 的 `:value`
是 `::sm/any`，所以只要求键存在，与 malli 一致。

M264 补 token 集合字段：`check_string_set` 与 `check_uuid_set` 只接受
set/ordered-set。tokens-lib 的 active-themes、token-theme 的 sets、
tokens-status 的两个 id 集合改走这两个助手；夹具换成 set，并新增
vector 被拒的断言。过长测试拆成三条用例。rpc lib 364 条通过，fmt
与 clippy 通过。已知偏差：active-themes 不校验主题路径是否存在。

M265 补 shape plugin-data：`check_plugin_data` 改为接受标签，顶层、
页面/组件容器、库颜色与每个 shape 都走同一检查；shape 级错误带
shape id 前缀。新增 shape 非 map 与嵌套非字符串值两条断言。rpc lib
364 条通过，fmt 与 clippy 通过。

M266 补 shape touched 集合：`check_shape_touched` 只接受
set/ordered-set，nil 仍放行；vector 报 `is not a set`，非关键字条目
继续逐项报错。夹具改成 set 并新增 vector 被拒断言。rpc lib 364 条
通过，fmt 与 clippy 通过。

M267 补 typography 附加字段：`check_typographies` 校验每条排版的
`modified-at` 为 instant、`plugin-data` 为插件数据 map，错误标签带
typography id。新增一条用例覆盖两种错误。rpc lib 365 条通过，fmt
与 clippy 通过。

M268 补 frame variant 字段：frame 分支新增 `variant-id` 的 uuid、
`variant-name`/`variant-error` 的字符串与 `is-variant-container`
的布尔检查。新增一条用例覆盖四种错误。rpc lib 366 条通过，fmt 与
clippy 通过。

M269 补库颜色闭集：`check_colors` 对每个库颜色调用 `check_closed`，
只允许 id/name/path/opacity/modified-at/plugin-data 与三种颜色来源。
颜色用例增加未知键断言。rpc lib 366 条通过，fmt 与 clippy 通过。

M270 补网格 nil 尺寸：`check_grid` 与 `check_default_grids` 的 size
改用 `check_optional_safe_number`，default-grids 的间距字段同样允许
nil；`check_min` 继续跳过 nil。新增一条用例覆盖 shape grid 与页面
默认网格。rpc lib 367 条通过，fmt 与 clippy 通过。

M271 补布局数值范围：`check_layout_gap`、padding 与 min/max 改走
`check_non_negative_safe`；margin 增加 signed 分支，允许合法的负
安全数值；`layout-item-z-index` 改用 `check_safe_number`。新增用例
覆盖合法负 margin 与 gap/padding/margin/min/max/z-index 超范围。
rpc lib 368 条通过，fmt 与 clippy 通过。已知偏差：grid track 的
`:value` 仍待下一批改用安全数值检查。

M272 补网格轨道数值：`check_grid_tracks` 的 `:value` 改走
`check_non_negative_safe`，nil 仍表示未设置，负数与超出有符号 32 位
范围的值报错；旧的非负检查已无调用者，删除该函数。新增用例覆盖
正整数、正小数与 nil 通过，以及 `2_147_483_648` 与 `-1` 被拒。
rpc lib 369 条通过，fmt 与 clippy 通过。

M273 补用量配额引擎：新增 `rpc::quotes`，覆盖 `app.rpc.quotes` 的
15 个目标与 profile/team/project/file 四种 scope；限额取
`usage_quote` 匹配行的最大值，缺行回退配置值，`soft-quotes` 只告警，
超限回 `:restriction/:max-quote-reached`。`pg::PgQuoteStore` 复述
四组取限额语句与各目标计数 SQL。rpc 5 条、pg 2 条测试；rpc lib
374 条通过，fmt 与 clippy 通过。已知偏差：尚未接入命令，管理员的
超限邮件未发送。

M274 补配额接线：`QuoteChecker` 改持 `Arc<dyn QuoteStore>`；
`create-project`、`create-file` 与 `create-access-token` 在
`quotes` flag 下分别检查 `projects-per-team`、`files-per-project` 与
`access-tokens-per-profile`，回退值取自 `PENPOT_QUOTES_*`，
`soft-quotes` 只告警。projects 集成新增两条（超限 400 且不写库、
未超限正常创建），21 条通过；rpc lib 374 条；fmt 与 clippy 通过。
已知偏差：其余 12 个目标未接线；检查与写入不在同一事务。

M275 补邀请配额：`InvitationCommands` 接
`invitations-per-team` 与 `profiles-per-team`，常规邀请在权限检查后
按邮箱数检查；`create-team-with-invitations` 还在建团队前检查
`teams-per-profile`。邀请集成新增三条拒绝用例，30 条通过；rpc lib
374 条；fmt 与 clippy 通过。已知偏差：建团队后的邀请配额拒绝会留下
团队，剩余 10 个配额目标未接线。

M276 补团队配额：`TeamCommands` 接 `teams-per-profile`，普通
`create-team` 在参数校验后、写库前按 profile 检查，超限回 400
`max-quote-reached`；`server` 把 `quote_checker()` 结果传给团队命令组，
`quotes` flag 关闭时仍传 `None`。团队集成新增两条（超限不写库、未超限
正常创建），36 条通过；rpc lib 374 条；fmt 与 clippy 通过。已知偏差：
`create-default-organization-team` 未接，剩余 9 个配额目标未接线。

M277 补字体配额：`FontCommands` 接 `font-variants-per-team`，
`create-font-variant` 在权限与归属检查后、读分片前按团队检查，超限回
400 `max-quote-reached`；`register_file_commands` 把 `quote_checker()` 结果
传给字体命令组。字体集成新增两条（超限不写不读、未超限正常插入），
23 条通过；fmt 与 clippy 通过。已知偏差：组织初始化未接，剩余 8 个
配额目标未接线。

M278 补评论配额：`CommentStore` 新增 `file_scope`（team/project），
`CommentCommands` 接 `comment-threads-per-file` 与 `comments-per-file`；
建线程先查线程数再查评论数，建回复只查评论数。评论集成新增两条拒绝
用例（双配额、回复配额），13 条通过；fmt 与 clippy 通过。已知偏差：
`pg::file_scope` 未跑 live PG，组织初始化未接，剩余 6 个配额目标未接线。

M279 补快照配额：`SnapshotCommands` 接 `snapshots-per-file` 与
`snapshots-per-team`，`create-file-snapshot` 先 file 后 team 检查；
无 checker 时保留原来的 `snapshot_counts` 固定上限回退。文件集成新增
两条（file/team 目标拒绝），153 条通过；fmt 与 clippy 通过。已知偏差：
`quotes` flag 关闭时仍用固定配置，剩余 4 个配额目标未接线。

M280 补访问申请配额：`create-team-access-request` 在解析团队与 owner
后、静音与邮件信誉检查前检查 `team-access-requests-per-team` 与
`team-access-requests-per-requester`，检查抽成独立函数。邀请集成新增
两条拒绝用例，32 条通过；fmt 与 clippy 通过。已知偏差：组织初始化
未接，剩余 2 个配额目标未接线。

M281 补上传会话配额：`FileCommands` 接 `upload-sessions-per-profile`，
`create-upload-session` 优先走 checker，无 checker 时回退到
`count_upload_sessions` 与固定上限。文件集成新增一条拒绝用例，154 条
通过；fmt 与 clippy 通过。已知偏差：`quotes` flag 关闭时仍用固定配置，
仅剩 `media-storage-bytes-per-team` 未接线。

M282 补媒体存储配额：`FileStore` 新增 `file_team_id`，
`upload-file-media-object` 在类型与大小校验后按团队检查
`media-storage-bytes-per-team`，`incr` 为原始上传字节数。文件集成新增
一条拒绝用例，155 条通过；fmt 与 clippy 通过。15 个配额目标全部接线；
已知偏差：组织初始化路径未接，`pg::file_team_id` 未跑 live PG。

M283 补组织默认团队配额：`NitrateCommands` 接 `with_quotes`，
`initialize_user_in_organization` 在确认未入组织后、建默认团队前检查
`teams-per-profile`。nitrate 集成新增一条拒绝用例，119 条通过；
fmt 与 clippy 通过。

M284 补建团队邀请配额前置：`create-team-with-invitations` 先用候选团队
id 检查 `invitations-per-team` 与 `profiles-per-team`，再写团队，配额
拒绝不再留下孤儿团队。邀请集成新增一条拒绝用例，33 条通过；fmt 与
clippy 通过。已知偏差：检查与写入仍非同一事务。

M285 补软配额管理员邮件：`rpc::quotes` 新增 `QuoteReport` 与
`QuoteNotifier`，软限流时调用；`pg::PgQuoteNotifier` 向 `:admins` 写
延迟 30 秒、priority 200、max-retries 4、label `quotes-notification` 的
`sendmail` task，并按 `wrk/submit!` 去重。rpc quotes 7 条、pg quotes
3 条通过；fmt 与 clippy 通过。已知偏差：正文保留上游 profile-id 行
末尾的 `}`；task 行未跑 live PG。

M286 补最后两条 Nitrate 管理命令：
`exists-organization-team-invitations-for-non-members` 与
`delete-organization-team-invitations-for-non-members`。两条都收
`team-ids`/`member-ids` UUID 向量；先读未删除 profile 的邮箱，再用
`team_id = ANY(...) AND email_to <> ALL(...)` 判断或删除。delete
在单事务内重读邮箱并执行删除。rpc nitrate 122 条通过；pg live 新增
1 条 `#[ignore]`；fmt 与 clippy 通过。至此 S1 清单的 186 个唯一
RPC 命令名全部在 Rust 注册。

M287 归并非成员邀请命令：检查发现 `ManagementCommands` 已有同名
`exists-organization-team-invitations-for-non-members` 与
`delete-organization-team-invitations-for-non-members`，全局 registry
会覆盖 M286 在 `NitrateCommands` 里的重复注册。删除重复路径后，管理
端参数从 `Any` 收紧为 UUID 向量；delete 在单事务内重读邮箱并执行带
`RETURNING email_to` 的删除。rpc management 30 条、nitrate 119 条
通过；`management_live` 新增 1 条 `#[ignore]`；fmt 与 clippy 通过。

M288 补管理端默认团队配额：`ManagementCommands` 增加可选
`QuoteChecker`，`notify-user-added-to-organization` 在建默认团队前检查
`teams-per-profile`；server 共用同一个 quote checker。rpc management
新增一条拒绝用例，31 条通过；fmt 与 clippy（rpc/pg/server）通过。

M296 补 rlimit 的 Redis 后端：`rpc::rlimit` 拆出 `RateLimitBackend`
与进程内实现，window/bucket 键沿用 Clojure 的租户、limit 名、模块、
命令与主体段，周窗口按周一起算；server 内嵌两份 Lua 脚本，Redis 出错
fail-open，启动时连不上则退回单进程计数。`soft-rpc-rlimit` 只计数不
阻断。rpc 全量 1080 条、server 19 条 + 2 条 Redis live 通过。响应头
`x-rate-limit-remaining`/`reset` 与配置热刷新仍未移植。

M297 补 rlimit 响应头：每个 limit 返回剩余量与 reset 的 epoch 秒，
两个头按 `<limit>=<值>&...` 拼接，允许应答与 429 都回写；soft 模式
仍只计数不带头。rpc lib 新增 1 条头值测试，router 429 用例断言两个头。

M298 补 rlimit 配置热刷新：`LimitTable` 读取 `^{:refresh "30s"}`，
缺省 5 秒；`RateLimiter` 用 `RwLock<Arc<LimitTable>>` 保存当前表，
`reload` 只在内容变化时替换，解析失败保留旧表；server 起 ticker 定时
重读。rpc lib 14 条 rlimit、rpc 全量 1083 条通过。

M299 补 rlimit 默认规则合并：Clojure 的第二遍编译把命令条目与
`:default` 拼接后按 limit 名去重，命令自身的同名规则优先；Rust 之前
只取命令条目，导致专属命令绕过全局窗口。现在 `LimitTable::parse`
在读完默认表后逐条合并并缓存结果，`limits_for` 直接返回合并切片，
`len()` 仍只数专属条目。rpc lib 16 条 rlimit、rpc 全量 1085 条通过。

M300 补 climit 空闲回收：Clojure 的 limiter 缓存带 `:keepalive "5m"`，
Rust 之前把每个 `(limit, key)` 的状态永久留在表里，按 profile 建的桶
会随账号数增长。现在缓存带 `last_used`，按 `min(keepalive, 60s)` 扫描，
只淘汰没有请求持有（`Arc::strong_count == 1`）且空闲超时的桶；执行中
与排队中的状态不会被误删。climit 12 条、rpc 全量 1087 条通过。

M301 补 rlimit 内存后端回收：没有 Redis 时，`MemoryRateLimitBackend`
的计数也按用户数增长。每条状态现在带 `expires_at_ms`：fixed window
取窗口结束，bucket 取补满到 `capacity` 的时刻；按注入时钟每 60 秒
扫描一次，丢弃已过期条目，未到期的窗口与仍在补令牌的桶保持原状。
rlimit lib 19 条、rpc 全量 1090 条通过。

M302 补 rlimit 桶补令牌时钟：`bucket.lua` 在每次放行时写 `timestamp`，
即使这一轮没有攒够整令牌；Rust 只在整令牌入账时写，保留了分数余量，
补令牌会比 Clojure 早。现在 `bucket_step` 在 `allowed` 分支更新 `last`，
未放行时保持旧时间戳，让不足一个令牌的余量继续累积。rlimit lib 20 条、
rpc 全量 1091 条通过。

M303 补 rlimit 刷新间隔自适应：watcher 原先用启动时的 `:refresh` 建固定
ticker，改了文件里的间隔要重启才生效。现在每轮 sleep 前重读当前表的
`refresh`，reload 换表后下一轮自然按新值等待；低于 100ms 抬到 100ms。
server 20 条 + 2 条 live 通过。

M304 补 rlimit 配置改动检测：watcher 先比 `rlimit.edn` 的 mtime，相同就
跳过解析；不同才重新读取并换表，解析失败不记新 mtime、下一轮重试。

M305 补 rlimit 启动重试：配置文件存在但解析失败时以空表启动并继续轮询，
缺失路径才关闭整段；修好文件后由 mtime 分支重载。

M306 补 rlimit 拒绝事件落库：`RateLimiter` 在 Blocked 时调用
`RateLimitReporter`，server 异步写 `server_error_report`（source 5）。

M307 补 rlimit mattermost 通知：`error-report-webhook` 配置存在时，
`MattermostRateLimitReporter` 异步 POST 拒绝摘要；`FanoutReporter` 同时落库。

M308 对齐 rlimit 事件与落库报告：`RateLimitEvent.method` 改用命令名，
与 Clojure `::method` 一样不带模块前缀；`PgRateLimitReporter` 增加 host，
context 按 sorted-map 顺序补 `:backend/host`。rpc rlimit 22 条、server
24 条 + 2 条 ignored 通过；已知偏差：context/value 仍是单行手写布局。

M309 对齐 rlimit 的 mattermost 排版：hint 按 `d/escape-markdown` 转义，
正文给出 URL、host/tenant/origin 与 `backend-version`，去掉 rlimit 报告
没有的 href 行；info 进 ``` 围栏，结果行按 sorted-map 键序并带
`:rlimit/method`。server 25 条 + 2 条 ignored 通过；已知偏差：一行一键
近似 pprint，行内缺 limit 的内部配置字段。

M310 补前端异常事件落库：`push-audit-events` 在 flag 判断前筛出
`unhandled-exception`/`exception-page`，经 `ExceptionReporter` 交给 server
写 `server_error_report` source 4，audit-log 行复用同一 id；content 按
`audit-event->report` 组装，context 把前端键改到 `:frontend/` 并补 backend
字段。rpc audit 5 条、rpc 全量 403 条、server 28 条 + 2 条 ignored 通过；
已知偏差：context 是单行 EDN 近似 pprint，mattermost 分支未接。

M311 补前端异常的 mattermost 通知：server 新增共享 `mattermost` 模块
（`d/escape-markdown` + 后台 POST），`MattermostExceptionReporter` 按
`send-mattermost-notification!` 排版，`ExceptionFanout` 同时驱动 PG 与
webhook，rlimit 通知也改用该模块。server 32 条 + 2 条 ignored 通过；已知
偏差：webhook 未配置时不发，未跑真实端点。

M312 补 token value schema：`file_schema::check_token_value` 按 token
类型分派 generic、numeric、percent、opacity、font-family、font-weight、
typography 与 shadow。文本拒绝空白串；opacity 的 numeric 字符串要求
0..1；font-family 接受文本向量或 token 引用；typography map 要求
`:line-height` 伴随 `:font-size`；shadow 向量要求至少一项且
offset-x/offset-y/blur/spread/color 完整，blur 与 spread 非负。
rpc lib 404 条通过；fmt 与 clippy 通过。已知偏差：不是完整 malli
运行时移植，错误文案未接 i18n。

M313 补 file metadata schema：`file_schema::validate_file_metadata`
接受开放 map，`storage-ref-id` 为 UUID，`generated-by` 与 `referer`
为字符串，未知键允许；keyword 与字符串键都能读取。新增空 map、完整
map、错误类型与非 map 四条断言，rpc lib 405 条通过；fmt 与 clippy
通过。已知偏差：尚未接完整 `check-file` 入口，留给 M8。

M314 补 page-level change schema：`changes::validate_change` 检查
set-guide、set-flow、set-default-grid 与 set-plugin-data 的字段形状。
guide 检查 axis、position、frame-id 与颜色；flow 检查 name 与
starting-frame；grid 按 square/column/row 分派尺寸、轨道和颜色；plugin
data 检查对象类型、shape 的 page-id、namespace、key 与 value。未知
类型返回空错误，保留 dispatcher 的权威。新增 7 个合法、13 个错误分支
与未知类型放行测试；changes 65 条、rpc lib 405 条通过；fmt 与 clippy
通过。已知偏差：尚未接 RPC 入口，comment-thread-position 与页面增删
移动 schema 留给下一片。

M315 补 comment 与 page 变更 schema：`changes::validate_change` 增加
set-comment-thread-position、add-page、mod-page、del-page 与 mov-page。
评论位置检查 thread-id/page-id UUID、可空 frame-id、可空 position 与
point 坐标；页面增改删除检查 UUID、name、背景与像素网格字段；移动要求
整数 index。新增合法表、16 个错误分支与未知类型放行测试；changes 67
条、rpc lib 405 条通过；fmt 与 clippy 通过。已知偏差：尚未接 RPC 入口，
对象与资源类变更 schema 留给后续批次。

M316 补对象变更 schema：`changes::validate_change` 增加 add-obj、mod-obj、
del-obj、mov-objects、reorder-children、reg-objects 与 fix-obj。add-obj
检查 id/frame-id/obj，obj 必填 id、type 与 name；mod-obj 逐项检查四种
操作；移动、重排与注册检查 parent-id 和 UUID shapes。新增合法表与 19 个
错误分支；changes 69 条、rpc lib 405 条通过；fmt 与 clippy 通过。已知
偏差：obj 的深层 shape 仍由 rpc 的 file_schema 校验，尚未接 RPC 入口。

M317 补颜色与媒体变更 schema：`changes::validate_change` 增加 add/mod/
del-color 与 add/mod/del-media。库颜色要求 id/name，且 color/gradient/
image 恰有其一，并检查渐变 stop 与图片颜色字段；媒体要求 id/name/宽高/
mtype/media-id 与可选时间、布尔和 UUID 字段。新增合法表与 18 个错误
分支；changes 71 条、rpc lib 405 条通过；fmt 与 clippy 通过。已知偏差：
库颜色未做 closed-map 键白名单，尚未接 RPC 入口。

M318 补组件与排版变更 schema：`changes::validate_change` 增加 add/mod/
del/restore/purge-component 与 add/mod/del-typography。组件检查 id、名称、
路径、主实例引用与 60 字符的 variant 属性；删除允许 point delta 与
skip-undelete?；排版要求十个字体字符串与可空 path。新增合法表与 17 个
错误分支；changes 73 条、rpc lib 405 条通过；fmt 与 clippy 通过。已知
偏差：尚未接 RPC 入口。

M319 补 token 变更 schema：`changes::validate_change` 增加 set-tokens-lib、
set-token、set-token-set、set-token-theme、set-tokens-status、两个集合
路径移动、rename-token-set-group、set-base-font-size 与 set-tokens-source。
token attrs 检查 id、token 名、20 类 type 与 value；集合与主题检查 id/
name 及其 map/set 成员；来源检查 file-id 与可空 library-id。新增合法表与
23 个错误分支；changes 75 条、rpc lib 405 条通过；fmt 与 clippy 通过。
已知偏差：tokens-lib 只查外形，尚未接 RPC 入口。

M320 把 change schema 接进 update-file：新增 `changes::check_changes`，
逐条汇总 `validate_change` 的错误并以 `validation/invalid-change` 返回
`change N:` hint；pg 的 `build_data` 在 schema strict/soft flag 下先校验
再应用，strict 拒绝、soft 记日志继续。token/set/theme attrs 兼容普通 map
与 tagged 值，主题 id 兼容 uuid 字符串。changes 77 条、rpc lib 405 条、
pg 75 条通过；fmt 与 clippy 通过。已知偏差：参考实现总是校验，当前仍由
file-schema flag 控制。

M321 把 change schema 校验设为 update-file 默认路径：ValidationMode 新增
skip_changes，由 skip-validate 参数填充；pg 默认严格校验，soft 模式只记
日志，skip 模式跳过。新增默认拒绝、soft 放行与 skip 旁路测试；changes 77
条、rpc lib 405 条、rpc 文件集成 159 条、pg 76 条通过；fmt 与 clippy 通过。
已知偏差：变更校验仍是 Rust 自写子集，完整 malli 对齐继续。

M322 把 rpc 的 file_schema 全部检查搬到新 crate crates/fileschema；
rpc/src/file_schema.rs 改成 pub use 转发，pg 侧 rpc::file_schema::* 路径
不变。fileschema 58 条、rpc lib 347 条、pg 76 条通过；fmt 与 clippy 通过。
已知偏差：纯搬家，add-obj :obj 仍走浅检查。

M323 把 add-obj :obj 提升到完整形状 schema：fileschema::validate_shape 提供
容器无关入口，要求 selrect/points/transform/transform-inverse/parent-id/
frame-id 与类型分支；check_add_obj 统一转调并加 add-obj :obj: 前缀。
changes 77 条、fileschema 59 条、pg 76 条、rpc 全量（含文件集成 159 条）
通过；fmt 与 clippy 通过。已知偏差：mod-obj 的 assign/set 值仍浅检查。

M324 让库颜色变更对齐 :closed true：fileschema::check_closed 公开复用，
add-color/mod-color 的 color、gradient、image、transform 四层都检查未知键。
changes 77 条、fileschema 59 条、pg 76 条、rpc 文件集成 159 条通过；fmt 与
clippy 通过。已知偏差：gradient stop 在参考里也不是闭集，保持开放。

M325 让 set-touched 只接受集合：check_operation 只接 Value::Set 与
OrderedSet，非集合报 not a set，集合内非 keyword 单独报错；向量不再放行。
changes 77 条、rpc lib 347 条、pg 76 条通过；fmt 与 clippy 通过。已知偏差：
assign/set 操作值仍按 ::sm/any 口径。

M326 给 add-obj 补处理期形状校验：add_obj 写入前调用 ensure_valid_shape，
失败回 assertion/data-validation，hint 为 invalid shape found '<id>'，带
page-id、shape-id 与 details。changes 78 条、pg 76 条、rpc 文件集成 159 条
通过；fmt 与 clippy 通过。已知偏差：mod-obj/reg-objects/mov-objects 的
处理期校验未接。

M327 让 set-tokens-status 对齐集合口径：新增 check_uuid_set，theme-ids 与
set-ids 只接受集合，向量报 is not a set of uuids。changes 78 条、rpc lib
347 条、pg 76 条通过；fmt 与 clippy 通过。已知偏差：:shapes 在参考里是
::sm/any，保持现状。

M328 补齐其余三处处理期形状校验：mod_obj 在操作后、mov_objects 在移动
后、reg_objects 在重组后都调用 ensure_valid_shape，失败回
assertion/data-validation 并带 page-id、shape-id 与 details；
reg_objects 候选组子先父后逐个校验，遇错保留已写入结果并停止。
测试夹具补全必填字段（with_shape_defaults、geometry_shape 的 :name、
文本 paragraph-set 层、bool 的 :bool-type 与 PathData）。changes 81 条
（新增 3 条错误分支）、pg 76 条、rpc lib 347 条、rpc 文件集成 159 条
通过；fmt 与 clippy 通过。已知偏差：mod-obj 的 assign/set 值仍按
::sm/any 口径。

M329 让 token-theme 的 :sets 对齐集合口径：check_token_theme_attrs 只
接受 transit 集合，向量与普通 map 报 is not a set of strings，集合内
非字符串仍报 holds a non-string。changes 81 条（新增 1 条向量拒绝）、
pg 76 条、rpc lib 347 条通过；fmt 与 clippy 通过。已知偏差：token-set
的 :tokens 仍接受普通 map，参考要求有序 map。

M330 让 set-token-set 的 :tokens 对齐有序 map：check_token_set_attrs 只
接受 Value::OrderedMap，普通 map 与标量报 is not an ordered map 并停止
下钻；合法夹具改用 ordered map。changes 81 条（新增普通 map 拒绝）、
pg 76 条、rpc lib 347 条、rpc 文件集成 159 条通过；fmt 与 clippy 通过。

M331 让 assign 操作对齐键口径：schema:operation 的 :assign 声明
:value 为 [:map-of :keyword ::sm/any]。check_operation 现在逐个检查键都是
关键字，字符串键报 has a non-keyword key；值仍按 ::sm/any。changes 81
条（新增字符串键拒绝）、pg 76 条、rpc lib 347 条、rpc 文件集成 159 条
通过；fmt 与 clippy 通过。

M332 让 set-tokens-lib 对齐 schema:change 的 tokens-lib 口径：
check_set_tokens_lib 只接受 penpot/tokens-lib/v1.4，payload 必须是
[sets themes active-themes] 三项（list 或 array）或三键 map；sets 与
themes 必须是有序 map，active-themes 必须是字符串集合。旧 tag 报
unsupported tag。changes 82 条（新增 1 条外层结构表）、pg 76 条、
rpc lib 347 条、rpc 文件集成 159 条通过；fmt 与 clippy 通过。已知偏差：
普通 map 仍未深校验，v1.1–v1.3 读侧迁移未接。

M333 让 tokens-lib 内部对齐 schema:token-sets 与 schema:token-themes：
check_token_sets_tree 递归检查组（有序 map、字符串键）与叶子
（check_token_set_attrs），跨树重复 id 报错；check_token_themes_tree
要求组与名称两层都是有序 map，主题叶子复用 check_token_theme_attrs。
changes 83 条（新增 1 条树结构表）、pg 76 条、rpc lib 347 条、rpc 文件
集成 159 条通过；fmt 与 clippy 通过。已知偏差：普通 map 形态的库仍未
深校验。

M334 补 get-file-with-summary 的 redis-cache 分支：rpc 新增 SummaryCache
trait 与 file_summary_cache_key（penpot.library-summary.<tenant>.<id>，
30 天 TTL）；get-team-shared-files 命中缓存直接回 summary，未命中算完
写回，缓存错误 fail-open。server 新增 RedisSummaryCache（GET / SET EX），
只在 redis-cache flag 打开时接线，连接失败不阻塞启动。rpc 新增 2 条
（写入 TTL、命中优先）、server 32 条、rpc lib 347 条、文件集成 161 条
通过；fmt 与 clippy 通过。已知偏差：无真实 Redis live 用例，缓存只靠
30 天 TTL，与参考一致。

M335 修 create-team-with-invitations 的预检顺序：pending_invitations 的
team_id 改为 Option<Uuid>，新团队传 None 跳过成员表查询；静音、bounce
与 complaint 检查移到 create_team 之前，被拒时不再留下孤儿团队。邀请
34 条（新增 1 条：静音邀请人被拒时团队创建与邀请写入均为零）、rpc lib
347 条通过；fmt 与 clippy 通过。已知偏差：团队与邀请行仍是两次事务，
批量写库失败仍可能留下团队；审计与 broadcast 未接。

M336 把团队创建与邀请行合成一个事务：命令先选好 team_id，
TeamCreationStore 的 create_team 换成 create_team_with_invitations，PG
在同一事务里插 team、owner 关系、Drafts 项目、项目 owner 与全部邀请行；
InvitationStore 的 upsert_invitation 换成 upsert_invitations，整批一次
提交，create-team-invitations 也改为原子写。invitations 34 条、rpc lib
347 条、pg lib 76 条通过；fmt 与 clippy（rpc/pg/server）通过。已知偏差：
配额检查仍在事务外，并发请求仍可能同时通过；审计与 broadcast 未接。

M337 让 set-tokens-lib 的普通 map 形态也做深校验：check_set_tokens_lib
的 map 分支改走 check_tokens_lib_value，三字段齐全才通过，集合树与
主题树叶子按同一套规则检查。changes 84 条（新增 1 条普通 map 用例）、
rpc lib 347 条通过；fmt 与 clippy（changes/rpc）通过。已知偏差：普通
map 仍要求三字段，参考实现是 TokensLib 记录谓词；DTCG JSON 解码未接。

M338 给组织团队变更补写入后通知：remove-team-from-organization 与
add-team-to-organization 在 Nitrate 调用成功后向团队主题发布
team-organization-change。移出带组织名与 team-no-longer-belong 通知，
加入带团队 id 与 team-belong 通知。rpc nitrate 119 条、rpc lib 347 条
通过；fmt 与 clippy（rpc）通过。已知偏差：加入通知只带 team.id，
参考实现透传 Nitrate 返回的完整团队；未跑真实 Nitrate/Redis。

M339 把 Nitrate 的 add-team 回包带进通知：set_team_organization 改为
回 Option<Value>，真实客户端用 post_fetch 读 body，并把 camelCase 键
转成 kebab-case 关键字、UUID 字符串转 Uuid；命令缺 body 时仍回退
team.id。rpc nitrate 119 条、rpc lib 347 条通过；fmt 与 clippy 通过。
已知偏差：未按 logo-id 合成 custom-photo；未跑真实 Nitrate。

M340 把组织 logo 合成为通知照片：add-team-to-organization 接到
public-uri，Nitrate 回包先经 add_organization_photo，在 organization
下写 custom-photo = <public-uri>/assets/by-id/<logo-id>；缺团队、缺
组织或缺 logo id 时保持原值，缺回包时仍回退 team.id。rpc nitrate 119
条、rpc lib 347 条通过；fmt 与 clippy 通过。已知偏差：未跑真实
Nitrate，只认 UUID 形状的 logo id。

M341 让 import-binfile 消费上传会话：FileStore 新增
consume_upload_session，PG 用 UPDATE upload_session SET deleted_at
原子消费；BinfileImportSessions 新增 consume_session。命令在分片
读完并拼接成功后调用，会话消失或并发消费回 object-not-found。rpc
binfile 20 条、rpc lib 347 条、rpc files 161 条、pg lib 76 条通过；
fmt 与 clippy 通过。已知偏差：未跑 live PG，分片清理仍由
objects-gc 处理。

M342 让 import-binfile 解析外部库：binfile 拆出共享 relink 与
resolution 模块，stored_file 接收完整 ID 索引并重映射 pages-index、
components、media、colors、tokens-source；BinfileImportStore 新增
shared_files_by_slug 与 file_can_edit，PG 按团队 slug 查共享文件并
校验编辑权限。run_import 对唯一可编辑候选自动链接，把外部库旧 ID
并入 file_ids，追加 file-library-rel，end 事件输出真实 resolution。
rpc binfile 24 条、binfile 116 条、rpc lib 347 条、rpc files 161 条、
pg lib 76 条通过；fmt 与 clippy 通过。已知偏差：未跑 live PG，
link-later 只回 pending 候选，clone-template 忽略 resolution。

M343 让 import-binfile 与 clone-template 接受 v1 binfile：新增
crates/binfile/src/v1.rs，解析 17 字节头（mark/magic/version）后的
zstd 流与 metadata/files/rels/sobjects 四个 label 段，对象走
fdata::decode_fressian；plan_write 为新文件与 media 行分配新 UUID，
stored.rs 抽出 process_file_data 供 v1/v3 共用。命令新增
run_import_v1：按缩略图 media-id 选择桶上传对象，合并团队 features
后写事务；v2 仍回 unsupported-version。binfile 122 条、rpc binfile
27 条、rpc lib 347 条、pg lib 76 条通过；fmt 与 clippy 通过。已知
偏差：v1 不跑文件迁移，缺存储对象时报 invalid-binfile-v1，未跑
live PG。

M344 让导入执行文件迁移：StoredFile 新增 migrations 字段，命令在
写事务前对每个文件调用 file_migrations::migrate_file（空历史按声明
版本合成 legacy 集合），回写 data/version/迁移集合并合并迁移 features；
v1 与 v3 共用。PG write_import 在 file_data 之后按 unnest(text[])
写 file_migration 行。rpc binfile 27 条、binfile 122 条、rpc lib 347
条、pg lib 76 条通过；fmt 与 clippy 通过。已知偏差：迁移用空库集合，
未跑 live PG，file-schema-validation 未接。

M345 让导入跑文件 schema 校验：BinfileImportCommands 与
CloneTemplateCommands 新增 with_file_schema_validation(strict, soft)，
v1/v3 管线在迁移之后调用 validate_imported_files。strict 用
fileschema::schema_invalid（assertion/data-validation）中止导入，
soft 只记 tracing error 后继续；server 按 file-schema-validation 与
soft-file-schema-validation 两个 flag 接线。rpc binfile 31 条（新增
strict 中止、soft 放行、无 flag 放行、clone strict 中止 4 条）、
rpc lib 347 条通过；fmt 与 clippy 通过。已知偏差：v3 无条件的
ctf/check-file（整条 file 记录）未移植，校验仍是 Rust 自写的 schema
子集；未跑 live PG。

M346 让迁移读取链接库：rpc 新增 libraries_required(validation,
migration)，迁移待执行或任一验证 flag 打开时要求加载库；PG 适配器按
need_migration(version, migrations) 决定是否调用 load_libraries，迁移
与引用完整性校验共用同一份 Libraries，对齐 Clojure
update-file-data! 在 fmg/migrate-file libs 前解析库的顺序。rpc lib
350 条（新增 3 条判定用例）、pg lib 76 条通过；fmt 与 clippy 通过。
已知偏差：导入路径在参考实现里也是空库集合（relations 最后才写），
get-file 读路径仍不迁移，未跑 live PG。

M347 让读取时迁移：FileStore 新增 file_library_ids，PG 委托
LibraryStore::library_dependencies 做递归库遍历；get-file 用
need_migration 判断，旧文件先 decode_realized_file、补 :id，再按链接
库调用 migrate_file_with_libraries，回写 data/version/migrations 与
迁移带来的 features；当前版本文件仍按客户端 feature 决定 realize。
解码与迁移分支抽成 read_file_data。rpc files 162 条、pg lib 76 条
通过；fmt 与 clippy 通过。已知偏差：迁移只在内存返回，未写回
file/file_data/file_migration；未跑 live PG。

M348 让读取时迁移写回：FileStore 新增 persist_read_migration，默认
false；ReadFileData 带 migrated 标记，get-file 只在真正迁移时调用。
PG 单事务锁活文件行并重查 version/迁移集合，已被并发迁移则跳过；
否则更新 file.version/features、去重插入 file_migration、用
fdata::encode 覆盖主 file_data 行（db/legacy-db），保留原
modified_at。rpc files 163 条通过；fmt 与 clippy 通过。已知偏差：
storage 后端暂无写入口，不写回；未跑 live PG。

M349 让建文件回写团队特性：NewFile 带 team_id；
update_file 的 team_feature_update 公开复用（缺什么补什么、排除
no-team-inheritable-features、无事可做回 None）。PG create_file 在锁
项目后锁团队行，重读 features，只在有新增时 UPDATE，再插文件、迁移
行、主数据与 owner 关系。rpc lib 新增 3 条纯函数用例；rpc files
create_file 18 条、rpc files 全量 163 条通过；fmt 与 clippy 通过。
已知偏差：审计事件与 webhook 未接，未跑 live PG。

M350 让复制文件走迁移：`FileCopy` 新增完整迁移集合；
`prepare_file_copy` 在解码后按 `need_migration` 判断，旧文件加载
链接库并调用 `migrate_file_with_libraries`，回写版本、迁移与迁移
features，再重链 id 和编码；`duplicate-project` 复用同一准备函数。
PG `insert_file_copy` 在同一事务按 `unnest(text[])` 写
`file_migration`，与读时迁移共用去重插入语句。rpc files 新增 1 条
旧版本复制用例，`duplicate_file` 5 条与 files 全量 164 条通过；
fmt 与 clippy 通过。已知偏差：缩略图重建、审计与 webhook 未接，
`storage` 复制未补写入口，未跑 live PG。

M351 让 `storage` 后端也写回读时迁移：`persist_read_migration` 按
服务配置的 `file-data-backend` 选择写入口，storage 走
`FileDataWriter::put_file_data` 并把对象 id 写进
`file_data.metadata.storage-ref-id`，db/legacy-db 仍写内联 `data`。
文件行、迁移行与主数据保持同事务。新增 1 条 `#[ignore]` live 用例
检查对象 id、空 `data`、版本与迁移行；pg lib 76 条通过，fmt 与
clippy 通过。已知偏差：live 未跑，上传后回滚会留下待 GC 的孤儿对象。

M352 让复制文件遵守 data backend：`FileBundleRow` 与 `FileCopy` 带
`metadata`，准备副本时去掉源 `storage-ref-id`；`insert_file_copy`
接收配置的后端与 writer，storage 上传新对象并写
`file_data.metadata.storage-ref-id`，db/legacy-db 写内联 data 与
元数据。`PgProjectStore` 增加同一套配置并接收 server 传入的 writer
与后端。rpc `duplicate_*` 9 条、viewer 5 条、pg lib 76 条通过；
新增 1 条 `#[ignore]` live 用例检查 storage 副本、对象 id、
`generated-by` 与迁移行。fmt 与 clippy 通过。已知偏差：live 未跑，
storage 分片与缩略图复制未接。

M353 修正 `get-file-fragment` 回包：解码后的内容放进 `content`，
不再叫 `data`。这与 Clojure `schema:file-fragment` 和前端类型一致；
内联 blob、storage blob 与分享链接页范围 3 条测试通过，fmt 与
clippy 通过。fragment 仍不做 pointer/objects realize，与参考实现
一致。

M354 让 `get-file-stats` 对齐 `bfc/get-file`：抽出
`read_file_data_and_persist` 给读路径与统计共用，统计走
`read_file_data_for_analytics`，旧文件先迁移并写回
`file`/`file_data`/`file_migration`，当前文件按 `pmap` 口径解析指针
后再统计。rpc files 新增 2 条、全量 166 条通过；fmt 与 clippy 通过。
已知偏差：storage 上传后回滚会留下待 GC 的孤儿对象，未跑 live PG。

M355 让 `get-file-summary` 复用同一读路径：库摘要计算前旧文件先迁移
并写回，当前文件按 `pmap` 口径解析指针；文件读关系保持不变。rpc files
新增 2 条、全量 168 条通过；fmt 与 clippy 通过。已知偏差：
`redis-cache` 摘要缓存与 `get-team-shared-files` 迁移未接，未跑 live
PG。

M356 把同一读路径接到 `get-team-shared-files`：`cached_library_summary`
缓存未命中时先迁移再算摘要，缓存命中仍直接返回；旧
`load_realized_file_data` 删除。rpc files 新增 1 条、团队共享文件 5
条与全量 169 条通过；fmt 与 clippy 通过。已知偏差：未跑 live PG。

M357 让 `get-page` 对齐 `bfc/get-file :read-only? true`：旧文件迁移后
再取页，不写回；`check-file-features` 改用迁移后的 features。rpc files
新增 1 条、`get-page` 5 条与全量 170 条通过；fmt 与 clippy 通过。已知
偏差：分享链接 fragment 范围检查未迁移，未跑 live PG。

M358 补审计跳过清单：`registry` 按 `::audit/skip true` 把七个命令
（环境探针、缩略图写入与 `push-audit-events`）标为不写 `audit_log`。
registry 新增 1 条测试，rpc lib 354 条与 audit 5 条通过；fmt 与 clippy
通过。已知偏差：只按命令名跳过，未建模 module 级审计元数据。

M359 补缩略图 props：`create-file-thumbnail` 接受可选 `props`，缺省为
空 map；`FileStore::upsert_file_thumbnail` 带上 props，PG 用
`transit::encode_verbose` 写 `file_thumbnail.props`，不再固定
`'{}'::jsonb`。rpc files 新增 1 条、缩略图 3 条与全量 171 条通过；
fmt 与 clippy 通过。已知偏差：未跑 live PG。

M360 补分享链接 fragment 迁移：`read_file_data` 增加 `realize` 开关，
fragment 范围检查按 `bfc/get-file :read-only? true` 的口径先迁移、
不主动 realize、也不写回。rpc files 新增 1 条、fragment 4 条与全量
172 条通过；fmt 与 clippy 通过。已知偏差：复刻参考在迁移后丢失指针
id、导致旧文件检查回 404 的行为。

M361 补评论线程页面名：新增 `CommentFileData` 与 `FilePageNames`，
走 `file_bundle` + `read_file_data_for_analytics`，与 `get-file` 共用
迁移与指针解析口径。`NewThread`/`NewComment`/`CommentStore::update_comment`
带 `page_name`；建线程、建评论、改评论都刷新线程缓存，PG 的 INSERT
不再硬编码 `NULL`。rpc comments 14 条、rpc lib 355 条、pg lib 76 条
通过；fmt 与 clippy 通过。已知偏差：查询与写入不在同一事务，未跑
live PG。

M362 补 `create-file` 的审计属性：`CommandResult` 增加 `props`，
审计与 webhook 中间件先 `(merge params result-props)` 再
`clean-props`；`create-file` 返回 `{:team-id ...}`，与参考的
`::audit/props` 一致。rpc lib 357 条、audit 5 条、`create_file`
19 条通过；fmt 与 clippy 通过。已知偏差：其余带 `::audit/props`
的命令仍只写请求参数。

M363 补评论审计属性：`create-comment-thread` 与 `create-comment`
用 `with_props` 把整行结果挂到结果上，审计与 webhook 据此合并；
rpc comments 14 条通过；fmt 与 clippy 通过。已知偏差：未单测审计行。

M364 让 `duplicate-project` 共享一份复制索引：`prepare_file_copy`
接收 `index`，`duplicate-project` 先给项目内全部文件预分配新 id；
文件 A 指向文件 B 的引用随索引改指副本。rpc files 新增 1 条跨文件
引用用例，`duplicate_project` 5 条、files 173 条、rpc lib 357 条
通过；fmt 与 clippy 通过。已知偏差：库关系行仍原样复制，未跑
live PG。

M365 让复制项目重映射库关系：`FileCopy` 带 `libraries`，
`prepare_file_copy` 用同一张索引改 `library_file_id`；PG 改为按行插入
`file_library_rel` 与 `file_library_sync`，`PgFileStore` 实现带
`synced_at` 的关系查询。rpc files 新增 1 条两文件依赖用例，
`duplicate_project` 6 条、files 174 条、rpc lib 357 条、pg lib 76 条
通过；fmt 与 clippy 通过。已知偏差：未跑 live PG。

M366 补项目与字体的审计属性：`rename-project` 带 `team-id` 与
`prev-name`，`delete-project` 带行内四个字段，`delete-font` 带
id/team/字族/profile，`delete-font-variant` 先读变体行再带
`font-family` 与 `font-id`。rpc projects 新增 2 条审计行用例，
projects 24 条、fonts 25 条、rpc lib 357 条通过；fmt 与 clippy 通过。
已知偏差：字体两条未单测审计行，未跑 live PG。

M367 补文件的审计属性：`rename-file` 带 `project-id`/`created-at`/
`modified-at`，`set-file-shared` 带 `name`/`project-id`/`is-shared`，
`delete-file` 带 `project-id`/`name`/两个时间。`FileStore::delete_file`
改为返回 `Option<DeletedFileAudit>`，PG 用 `RETURNING` 在软删同一条
语句里取回字段。rpc files 新增 3 条审计行用例，files 177 条、pg lib
76 条、rpc lib 357 条通过；fmt 与 clippy 通过。已知偏差：未跑
live PG。

M368 补团队与邀请的审计属性：`create-team` 带 `id`，两条邀请命令
带实际创建的 `invitations` 数量。rpc teams 新增 1 条、invitations
新增 2 条审计行用例，teams 38 条、invitations 36 条、rpc lib 357 条
通过；fmt 与 clippy 通过。已知偏差：未跑 live PG。

M369 补登录与资料的审计属性：`CommandResult` 新增 `actor`，审计用
`::audit/profile-id` 覆盖匿名登录的身份；`profile_audit_props` 照
`profile->props` 取九个字段再合并自带 props，密码登录、LDAP 登录与
`update-profile` 共用。rpc login 新增 1 条、profile 新增 1 条审计行
用例，login 9 条、profile 17 条、rpc lib 357 条通过；fmt 与 clippy
通过。已知偏差：`verify-token` 等未接，未跑 live PG。

M370 补邀请删除与访问申请的审计属性：`TeamStore::delete_invitation`
改为返回被删行 id，PG 的 `DELETE` 加 `RETURNING id`，审计 props 带
`invitation-id`；`create-team-access-request` 带 `request: 1`。rpc
teams 新增 1 条、invitations 新增 1 条审计行用例，teams 39 条、
invitations 37 条、rpc lib 357 条、pg lib 76 条通过；fmt 与 clippy
通过。已知偏差：未跑 live PG。

M371 补 `verify-token` 的审计元数据：`CommandResult` 新增
`audit_name`，审计与 webhook 事件先取它再回退命令名；verify-email
带 `profile->props` 与 profile id，change-email 带 `{email}` 与 token
内的 profile id，审计名分别是 `verify-profile-email` 与
`update-profile-email`。rpc verify_token 新增 2 条审计行用例（24 条
通过）、rpc lib 358 条、audit 5 条通过；fmt 与 clippy 通过。已知
偏差：webhook 的 `profile-id` 未用 actor 覆盖，未跑 live PG。

M372 补 `import-binfile` 的审计属性：结果带
`{file nil, generated-by, referer}`，`file` 置 nil 盖住上传描述参数，
`clean-props` 再丢 nil；v3 取 manifest 的 `generatedBy`/`referer`，
v1 没有 manifest 所以两键为空。rpc binfile 新增 1 条审计行用例（32
条通过）、rpc lib 358 条通过；fmt 与 clippy 通过。已知偏差：未跑
live PG。

M373 补 `register-profile` 重试分支的审计元数据：
`CommandResult` 新增 `replace-props` 与 `audit/context`，审计、telemetry
与 router 透传；有 `replace-props` 时整体替换请求参数，否则沿用参数
合并，context 先放命令值再由请求字段覆盖同名键。blocked 分支带
`register-profile-retry`、`profile->props`、`from-invitation` 与
`ignore-because-blocked`；普通重试按报告与 15 分钟阈值选
`ignore-because-complaints`、`resend-email-verification` 或 `ignore`。
rpc registration 新增 3 条审计行用例（19 条通过）、rpc lib 360 条与
audit 5 条通过；fmt 与 clippy 通过。已知偏差：`create` 分支未接，
未跑 live PG。

M374 补 `register-profile` 新建分支的审计元数据：新建 profile 的
props 取 `profile->props` 并补 `from-invitation`；未激活分支 context
为 `email-verification`，邀请激活为 `accept-invitation`，普通激活为
`login`。三个分支 actor 都取新 profile id，审计名保持
`register-profile`。rpc registration 新增 3 条审计行用例（22 条
通过）、rpc lib 360 条通过；fmt 与 clippy 通过。已知偏差：未跑
live PG，webhook 仍未用 actor 覆盖。

M375 补 webhook 事件的身份与属性：`event_payload` 接收
replace-props 与 actor，有 replace-props 时整体替换请求参数，否则
结果属性覆盖参数，最后统一走 `clean-props`；`profile-id` 先取结果
actor，再回退请求身份。router 把审计阶段同一份元数据交给 webhook
阶段。rpc router 新增 1 条事件用例（37 条通过）、rpc lib 360 条
通过；fmt 与 clippy 通过。已知偏差：webhook 不带 `context`，与
Clojure 的参数剔除规则一致；未跑 live PG。

M376 补复制文件的 pointer-map 分片：`FileCopy` 新增 fragment 集，
`prepare_file_copy` 对含 `fdata/pointer-map` 的副本把每页与
`components` 换成指针 stub，正文编码为 fragment blob；指针 id 与
fragment id 一致。PG 为每个 fragment 写 `file_data` 行，`storage`
先上传 blob 再写对象 id。rpc files 新增 1 条分片用例（178 条通过）、
rpc lib 360 条与 pg lib 76 条通过；fmt 与 clippy 通过。已知偏差：
未跑 live PG；缩略图行不复制，与参考实现一致。

`export-binfile` 的切法（M144 预备，分析自 `v3.clj`）：输出一个 store
方法的 zip，含 `manifest.json`（camelCase，`type/version/generated-by/
referer/files[]`）、`files/<id>.json`、每页 `pages/<page>.json`、每个
图形 `pages/<page>/<shape>.json`、`media/`、`thumbnails/<tag>/<page>/
<frame>.json`、`components/`、`colors/`、`typographies/`、
`tokens(.json|-status.json)`，最后是 `objects/<id>.json` 与对象原始
字节。编码器是 malli 的 JSON transformer：keyword 键转 camelCase、
uuid/inst 转字符串、set 转数组。先写通用 transit→JSON 值转换器，再
补 `detach-libraries`（默认）、`include-libraries`、`merge-libraries`、
`link-later` 四种库处理。

## 10. 换机器 / devenv 起来之后的采集清单

本机（旧机器）没有 docker/JVM/PG，以下四项必须在新机器 devenv 起来后一次性采完，采完再回填 `fixtures/`：

| ID | 采什么 | 怎么采 | 用来解锁 |
| --- | --- | --- | --- |
| C1 | **JWE 兼容性向量** | 登录一次，取 cookie `auth-token`；同时记下该实例的 `PENPOT_SECRET_KEY` 与对应 `http_session_v2` 行 | M4 `session`：Rust 解出 claims 与后端一致，才算「兼容」 |
| C2 | **真实 transit 应答语料** | `curl -b auth-token` 抓 `get-profile`、`get-teams`、`get-project-files`、`get-file`、一条 204 应答、一条 multipart 请求 | M1 T1.6：定案 CLJ 写侧形态（`~u` vs `["~#uuid",…]`、`~m` vs `["~#inst",…]`） |
| C3 | **DDL 快照（S3）** | `scripts/db-schema` → `api/schema/schema.sql` + `tables.json` | M5/M6 的表与列真名、`sqlx` 类型、GC 语义 |
| C4 | **OpenAPI 快照（S2）** | 后端带 `enable-backend-openapi-doc`，抓 `GET /api/main/doc/openapi.json`（`/api/openapi` 只是重定向） | M8 命令承接的契约输入 |

采集安全规则（硬）：

- 真 token、`PENPOT_SECRET_KEY`、DB 凭据**一律不进 git**。`backend-rust/fixtures/` 只放**已脱敏**的结构样本（固定测试 secret 重新加密过的），或直接把 `fixtures/online/` 加进 `.gitignore` 并在 Makefile 提供 `make capture` 本地重生成。
- C1 的兼容验证走「本机向量比对」，不做在线调用留存。
- 采集期间不动既有账号资料（沿用历次做法：一次性账号，用完软删）。

换机器自检（开工前 30 秒）：

```bash
rustc --version && cargo --version                     # 期望 ≥1.9x
ls ~/.cargo/registry/cache/*/ | grep -E '^(axum|tokio|sqlx|aes-kw|aes-gcm|hkdf|blake2|redis)-'   # 离线可用性
node -e "require('/path/to/frontend-nextjs/node_modules/transit-js')"   # transit 预言机
psql -h localhost -p 5433 -U penpot -d penpot -c 'select 1'             # C1–C4 前置
```
