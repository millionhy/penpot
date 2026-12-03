# Penpot 技术改造计划（渐进式路线）

> 本次修订（2026-10-02）依据 `archify` 生成的架构图与当前仓库真实结构（Penpot v2.17.0）重排：
> 新前端落到 `frontend-nextjs/`，新后端落到 `backend-rust/`；**前端优先**。2026-10-16 阶段 B
> 改口径为「**实现但不接入部署**」（可写 `backend-rust` 实现与测试，仍不改 `backend/`、不接 nginx）。

| 项目 | 值 |
| --- | --- |
| 文档状态 | 规划已对齐当前仓库；阶段 F 已收口（F0–F4 完成；F5 dashboard：F5.1–F5.7 全部完成（F5.7 的 organization/team switch、subscription/nitrate、插件注册实为 F7 交付、dashboard `subscribe-team` 实时刷新见 7.53、comments 见 7.54、画布点选落位与 pin 拖动见 7.55、comments 延后项（@提及补全/组浮卡/头像/timeago/zoom 到线程）见 7.56、回复编辑与 dashboard 未读通知卡片见 7.57、pin 拖动进 undo 见 7.58）；F6 viewer：F6.1 数据层、F6.2 外壳、F6.3 导航与缩放交互、F6.4 WASM 渲染、F6.5 interactions、F6.6 收尾完成；F7 plugins：F7.1–F7.4 完成；F9 workspace：F9.1–F9.12、F9.3 伴随变更与文本/图片/路径工具完成，浏览器冒烟 43/43（见 7.49）；F9.13 布尔与路径节点编辑（见 7.51）、F9.14 缩略图 Web Worker（见 7.52）、F9.15 命中检测索引 Worker 化（见 7.59）完成，阶段 F 登记余项清零，剩余功能缺口转入阶段 G；F8 协作四片完成，见 7.46–7.48） |
| 基线版本 | Penpot v2.17.0（archify revision `84c794c5b8`） |
| 架构依据 | `.archify/architecture-penpot-20261002-123416/penpot-architecture.html`（validate/deliver/check/browser-check 四门禁全过） |
| 当前阶段 | 阶段 F 已收口（登记余项转入 G1）；阶段 G（去 CLJS 化）G0–G5 完成（收口见 7.96）；阶段 B（backend-rust）M0–M7、M9–M376 完成（组件变更族见 7.271，token 数据变更族见 7.272，集合路径变更见 7.273，对象重组见 7.274，自动快照见 7.275，媒体引用修复见 7.276，storage 写后端见 7.277，订阅保留期见 7.278，迁移登记见 7.279，文件迁移读取见 7.280，快照迁移见 7.281，update-file 审计见 7.282，ETag 迁移标记见 7.283，webhook 事件见 7.284，并发限流见 7.285，命令级限流元数据见 7.286，文件迁移骨架见 7.287，迁移执行接线见 7.288，第三批迁移变换见 7.289，后续迁移批次见 7.290–7.308，文件迁移 86/86，update-file 引用完整性校验见 7.309–7.310，外部库组件解析见 7.311，迁移外部库引用见 7.312–7.313，file-gc 已删组件清理见 7.314，file-gc 指针页 realize 见 7.315，通用审计中间件见 7.316，file-gc clean-file 见 7.317，文件 schema 校验见 7.318，file-gc storage 写回见 7.319，资产与 options schema 见 7.320，审计 telemetry 分支见 7.321，图形字段 schema 见 7.322，审计 webhook 分支见 7.323，图形标量字段见 7.324，合并库导出见 7.325，库吸收见 7.326，文本与路径 schema 见 7.327，DTCG tokens 导出见 7.328，DTCG tokens 导入见 7.329，填充/描边/阴影 schema 见 7.330，网格/导出/交互 schema 见 7.331，布局属性 schema 见 7.332，图形专属属性 schema 见 7.333，图形枚举与可空字段见 7.334，svg 溯源与 viewer 标记见 7.335，interaction 必填字段见 7.336，shape 基础字段必填见 7.337，plugin-data 与 overlay 坐标见 7.338，tokens-lib/tokens-status 外层结构见 7.339，token-set 与 token 叶子见 7.340，token-theme 树见 7.341，page 字段见 7.342，container 公共字段见 7.343，default-grids 见 7.344，shape 引用与 touched 见 7.345，tokens-status 名称解析见 7.346，token 有序 map 与重复 id 见 7.347，component 容器字段见 7.348，token 主题路径一致性见 7.349，token set 路径一致性见 7.350，page 数值范围见 7.351，shape 数值范围与 blur 见 7.352，文本 fills 与 position-data 见 7.353，库颜色附加字段见 7.354，几何原语数值见 7.355，网格/导出/动画数值见 7.356，shadow/export/blur 口径见 7.357，token-set tokens 有序 map 见 7.358，token 集合字段见 7.359，shape plugin-data 见 7.360，shape touched 集合见 7.361，typography 附加字段见 7.362，frame variant 字段见 7.363，库颜色闭集见 7.364，网格 nil 尺寸见 7.365，布局数值范围见 7.366，网格轨道数值见 7.367，用量配额引擎见 7.368，配额接线见 7.369，邀请配额见 7.370，团队配额见 7.371，字体配额见 7.372，评论配额见 7.373，快照配额见 7.374，访问申请配额见 7.375，上传会话配额见 7.376，媒体存储配额见 7.377，组织默认团队配额见 7.378，建团队邀请配额前置见 7.379，软配额管理员邮件见 7.380，非成员团队邀请管理路径见 7.381–7.382，管理端默认团队配额见 7.383，rlimit 配置与查找见 7.384，rlimit 计数与路由见 7.385，订阅保留期接入 delete-file 见 7.386，rlimit Redis 后端见 7.391，rlimit 响应头见 7.392，rlimit 配置热刷新见 7.393，rlimit 默认规则合并见 7.394，climit 空闲回收见 7.395，rlimit 内存后端回收见 7.396，rlimit 桶补令牌时钟见 7.397，rlimit 刷新间隔自适应见 7.398，rlimit 配置改动检测见 7.399，rlimit 启动重试见 7.400，rlimit 拒绝事件落库见 7.401，rlimit mattermost 通知见 7.402，rlimit 事件与落库报告对齐见 7.403，rlimit mattermost 排版对齐见 7.404，前端异常事件报告见 7.405，前端异常 mattermost 通知见 7.406，token value schema 见 7.407，file metadata schema 见 7.408，page-level change schema 见 7.409，comment/page change schema 见 7.410，object change schema 见 7.411，color/media change schema 见 7.412，component/typography change schema 见 7.413，token change schema 见 7.414，change schema 接入 update-file 见 7.415，默认校验见 7.416，tokens-lib 外层结构见 7.427，tokens-lib 树与叶子见 7.428，库摘要缓存见 7.429，建团队邀请预检见 7.430，建团队与邀请同事务见 7.431，tokens-lib 普通 map 深校验见 7.432，组织团队变更通知见 7.433，Nitrate 团队回传见 7.434，组织团队照片见 7.435，binfile 上传会话消费见 7.436，binfile 外部库解析见 7.437，binfile v1 导入见 7.438，导入时文件迁移见 7.439，导入文件 schema 校验见 7.440，迁移读取链接库见 7.441，读取时迁移见 7.442，读取时迁移写回见 7.443，建文件团队特性回写见 7.444，复制文件迁移见 7.445，存储后端读时迁移见 7.446，复制文件后端与元数据见 7.447，fragment 回包字段见 7.448，文件统计读时迁移见 7.449，文件摘要读时迁移见 7.450，团队共享文件读时迁移见 7.451，页面读取只读迁移见 7.452，审计跳过清单见 7.453，缩略图 props 见 7.454，分享链接 fragment 迁移见 7.455，复制项目共享索引见 7.459，复制项目库关系重映射见 7.460，项目与字体审计属性见 7.461，文件审计属性见 7.462，团队与邀请审计属性见 7.463，登录与资料审计属性见 7.464，邀请删除与访问申请审计属性见 7.465，verify-token 审计元数据见 7.466，import-binfile 审计属性见 7.467，复制文件 pointer 分片见 7.471），M8 仍不交付；189 条 RPC 命令名已全部注册，41 类文件变更均已分派，主要余项是完整 malli schema 对齐与 live 验证，按「实现但不接入部署」推进 |
| 策略 | 绞杀者模式（Strangler Fig），新旧并行、逐模块替换 |
| 硬性门禁 | 不改 `backend/` 一行；`backend-rust` **可写代码但不接入部署**（不接 nginx/反代、不加灰度开关、不改 `docker/` 与 `scripts/ci` 现有 target）；执行计划见 `backend-rust/PLAN.md`，上下文快照见 `backend-rust/HANDOFF.md` |
| 最后更新 | 2026-12-03 |
| 最新推进 | M376 复制文件 pointer 分片完成（见 7.471） |

> **状态更正**：本文件早期修订声称阶段一已产出 `tools/`、`api/`、`apps/`、`packages/`、根
> `Cargo.toml` 等交付物。核对当前 checkout（`git status` 干净，仅 `.archify/` 未跟踪）后确认这些
> 产物**均不在本仓库**，且基线应为 v2.17.0 而非 v1.20.0。本版据此把相关状态重置为「未落地」，
> 改用 `frontend-nextjs/` + `backend-rust/` 目录方案，并以架构图为事实来源。

---

## 0. 任务追踪总表

图例：✅ 完成　🔧 进行中　⬜ 未开始　⛔ 阻塞（附解锁条件）

### 阶段 F：frontend-nextjs（前端优先）

| 编号 | 任务 | 状态 | 交付物 / 说明 |
| --- | --- | --- | --- |
| F0 | Next.js 脚手架 + RPC 传输层 | ✅ | `frontend-nextjs/`：App Router 路由树、`lib/rpc.ts`（移植 `repo.cljs` 的 `send!/cmd!`）、`lib/{transit,errors,config,routes,types}.ts`、登录页 P0 样板、`next.config.mjs` 后端反代 |
| F0.1 | 安装依赖并跑通构建 | ✅ | `pnpm install` / `pnpm typecheck` / `pnpm build` 全部通过；登录页经 3450 代理对 docker 后端端到端验证 |
| F1.1 | 移植 Transit 自定义 handler | ✅ | `lib/transit.ts`：u/m/:/n/duration/uri/ordered-map/ordered-set/set/penpot/pointer 读取 handler + mapBuilder 规范化为普通 JS，12 项编解码单测通过；file-data 写入 handler（point/matrix 等）随 F6/F9 移植 |
| F1.2 | `packages/api-types` 生成器 | ✅ | `scripts/generate-types.mjs`：解析 backend/src + common/src 的 malli schema（含 ns 别名/:as-alias/:refer/限定符号/基础类型表）→ `src/index.ts`（RpcCommandName/RpcParams/RpcResults）；186 命令，params 184、results 51；file-data 域动态 schema 降级 unknown（F6/F9 收口）；已接线 app（workspace 依赖 + transpilePackages + lib/types.ts） |
| F1.3 | URL 兼容层 | ✅ | `lib/legacy-routes.ts` + `components/url-compat.tsx`：`?screen=<name>` 与 legacy `#/<path>`（含 `:file-id` 路径参数）客户端 replace 到 App Router 路径，14 项解析器单测通过 |
| F1.4 | 会话与引导 | ✅ | `lib/session.tsx`（SessionProvider：get-profile 引导，zero-uuid=匿名）+ `components/auth-guard.tsx`；dashboard/settings 布局与 workspace/view 页加守卫；根路径复刻空 token 分支；登录页接入 `session.refresh` |
| F2 | 设计系统基线 | 🔧 | 令牌移植完成：`styles/tokens.css`（调色板/双主题语义色 light+default/spacing/sizes/borders/z-index/elevations/typography 变量）+ `app/globals.css`（@font-face worksans/vazirmatn/robotomono、`.pp-typ-*` 排版工具类、token 化基础样式）+ 字体资产 `public/fonts/`。F4 的 modal 需求由外壳自带的 `components/modal.tsx`（ModalProvider/ConfirmDialog）满足，profile 驱动的主题切换也已接上令牌；`@penpot/ui`（React + react-aria-components + SCSS modules，exports 指向未构建的 dist）接线推到 F5 dashboard（首个需要 menu/dropdown 的路由组） |
| F3 | auth 路由组（`/auth/*`） | ✅ | login/register/register-validate/register-success/recovery-request/recovery/verify-token 七页 + `app/auth/layout.tsx`（对应 `app.main.ui.auth/auth*`）；命令链 `login-with-password`、`prepare-register-profile`→`register-profile`、`request-profile-recovery`、`recover-profile`、`verify-token`、`create-demo-profile`；随附公共件：词条生成器 + `lib/forms` + 通知 + `lib/storage` + flags 解析；vitest 91 例；SSO/LDAP 未做（需 OIDC 配置，另立任务） |
| F4 | settings 路由组（`/settings/*`） | ✅ | `app/settings/{layout,profile,password,notifications,options,feedback,shortcuts}`（shortcuts 占位后随 F5.6 补齐）；命令 `update-profile`、`update-profile-password`、`update-profile-notifications`、`update-profile-props`、`update-profile-photo`、`delete-profile-photo`、`request-email-change`、`delete-profile`、`send-user-feedback`；随附公共件 `cmdUpload`（multipart）、ModalProvider/ConfirmDialog、ThemeManager（profile → `<html>` class）、canvas 头像、forms 的 select/radio/textarea + `oneOf`；修两处缺陷：词条抽取漏扫 `labelKey` 数据字段（169→174 条）、dev 下 `/assets` 反代拿不到 `x-accel-redirect` 的文件（拆出 `PENPOT_ASSETS_ORIGIN`）；vitest 137 例 + headless Chrome/CDP 33 项端到端断言；subscription/integrations/release-notes 未做（见 7.6） |
| F5 | dashboard 路由组（`/dashboard/*`） | ✅ | 11 个路由、约 7000 行 CLJS UI + 1600 行 data 层，切成 F5.1–F5.7 七片全部完成（F5.7 的 organization/team switch、subscription/nitrate、`subscribe-team` 实时刷新见 7.53，comments 数据层/控制层/侧栏面板/画布 pin 气泡见 7.54，点选落位与 pin 拖动见 7.55，@提及补全/组浮卡/头像/timeago/zoom 到线程见 7.56，回复编辑与 dashboard 未读通知卡片见 7.57，pin 拖动进 undo 见 7.58），见下与第 4 节 |
| F6 | viewer（`/view`） | ✅ | 六片全部完成（F6.1–F6.6：数据层、外壳、导航与缩放、WASM 渲染、interactions、收尾），见下与第 4 节；集成 `render-wasm`（route B 复用编译产物） |
| F7 | 插件运行时 | ✅ | 复用 SES 沙箱与 Plugin API（`frontend/src/app/plugins*`、`plugins/`）；四片全部完成（F7.1 数据层、F7.2 安装与管理 UI、F7.3 运行时接入、F7.4 完整 API 上下文：workspace 代理 + 事件派发 + 画布桥接，见 7.44）；结构写/文本/媒体/代码生成等延后项以命名错误登记 |
| F8 | WebSocket 协作客户端 | ✅ | 四片全部完成（F8.1 传输层 / F8.2 订阅与远端变更 / F8.3 在场与指针 / F8.4 route/shell 接线），直连 `backendOrigin` 的 `/ws/notifications`；两标签页冒烟 12/12（远端形状、游标与 5s TTL、断网重连重订阅、只读无写），见 7.46–7.48 |
| F9 | workspace 编辑器 | ✅ | 最高风险，按切片推进：F9.1 数据基础与只读画布（f94a–f94j，见 7.23）、F9.2 画布交互与选择（悬停/点选/框选/平移，SVG 覆盖层，零写入，见 7.24）、F9.3 拖动移动与保存（首个写路径，见 7.25）、F9.4 外壳与菜单（三栏、左头/主菜单/缩放/图层/工具栏/帧标题，见 7.27）、F9.5 绘制工具与样式面板（frame/rect/ellipse 绘制 + 右栏基础样式段，见 7.29）、F9.6 resize/rotate 手柄（八手柄 + 四旋转区、修饰键、一次提交，见 7.30）、F9.7 撤销/重做（客户端栈、自动反向、Ctrl/Cmd+Z 与菜单，见 7.31）与 F9.8 z-order 插入（四条命令、index 全链路、撤销保真，见 7.32）完成；F9.3 伴随变更（hide-in-viewer、layout-item 清理、组件元数据同步、flex sizing，见 7.33）与 drop-index（flex 插入/重排、绘制插入、mov index，见 7.34）完成；F9.9 样式面板扩展（尺寸/位置/旋转、阴影/模糊、布局/布局项/约束、多选批量，见 7.36–7.37）与 F9.10 子级传播与约束（resize 按约束重排子级、rotate 刚性带动子树，见 7.38）完成；F9.11 布局 reflow（约束与重排统一走 wasm 的 propagate，见 7.39）与 F9.12 grid cells 入口（面板 Grid cell 段、cell map 分区维护、uuid/keyword 编码，见 7.40）完成；F9.5 的文本/图片/自由手绘路径补齐（行内文本编辑、媒体上传与 wasm 图像注册、curve 手势，见 7.45）；浏览器冒烟 43/43（含文本提交 500 与 del-obj 反演两个缺陷，见 7.49）；F7.4 已完成（见 7.44）；F9.5 的线条/箭头与工具栏 flyout（见 7.50）、F9.13 布尔命令与路径节点编辑（见 7.51）与 F9.14 dashboard 缩略图 Web Worker（超时兜底产出降级图，见 7.52）完成；协作光标与远端变更已随 F8.3/F8.4 落地；导入分析、缩略图与命中检测索引均已入 Web Worker（索引 Worker 化见 7.59），阶段 F 登记余项清零 |

### 阶段 B：backend-rust（Rust + axum，计划已批准）

门禁口径：实现但不接入部署。执行计划（里程碑 M0–M8、已核对契约事实、风险、红线）在
`backend-rust/PLAN.md`。

| 编号 | M | 任务 | 状态 | 说明 |
| --- | --- | --- | --- | --- |
| B0 | — | `backend-rust/` 目录 + 规划 README | ✅ | 占位、crate 规划、门禁说明 |
| B0.1 | — | 阶段 B 执行计划 | ✅ | `PLAN.md` + `HANDOFF.md`；决策：axum、crate 名无前缀、`transit` 自建 enum、实现但不接入部署 |
| B0.2 | M0 | Cargo workspace + Makefile | ✅ | 2026-11-24：workspace、`Cargo.lock`、stable 工具链、`.gitignore` 与本地 Makefile 就位；cargo 等价命令全绿，不接 `scripts/ci` |
| B1 | M1 | `transit` crate | 🔧 | reader/writer/value/cache + 金样本 + malformed/proptest 已落地；T1.6 真实应答语料待 devenv |
| B2 | M2 | `errors` + `config` crate | ✅ | `ex-data` → HTTP status/body；`PENPOT_*` env + flags；2026-11-24 完成 |
| B3 | M3 | `rpc` crate（axum 骨架） | ✅ | 三组路由 + 中间件同序 + Registry；本地 `cargo run`，不接 nginx；2026-11-24 完成 |
| B4 | M4 | `session` crate | ✅ | JWE `a256kw`+`a256gcm` + HKDF-BLAKE2b-512；会话查 **`http_session_v2`**（旧表已由 `0155` 删除）；buddy 兼容性待 C1 向量 |
| B5 | M5 | `storage` crate | 🔧 | `storage_object`/bucket/去重/GC；`:fs`/`:s3`；PG 仓储与三阶段 GC 执行器已落地（见 7.110–7.111），`objects-gc` 服务见 7.114；真实 S3 桶、live PG 与运行接线待 devenv |
| B6 | M6 | `worker` crate | 🔧 | Quartz 6 段 cron、task 状态机、dispatcher/runner、Redis `TaskQueue`、PG 仓储（见 7.109）、`tasks-gc`/`session-gc`（见 7.112）、`run-webhook`（见 7.113）与 `objects-gc`（见 7.114）服务；`task.props` = **jsonb transit**；Redis live 已验，live PG 与混合集群待 devenv |
| B7 | M7 | `ws` crate | ✅ | axum WebSocket + msgbus；RedisBusClient + InMemoryBus；协议/心跳/路由 33 条默认测试 + 7 条 Redis live |
| B8 | M8 | `rpc` 只读命令承接 | ⛔ | 前置：C3 DDL + C4 OpenAPI + 补齐 `::sm/result` + 可用 devenv。永久排除：`add-file-transient-changes`/binfile/files 写路径/thumbnails/nitrate（`file.data` blob = Fressian v4/v5，JVM 专有） |
| — | — | `render-native` | ⬜ 暂缓 | `render-wasm` 无 headless-native API（24 处 `cfg(target_arch="wasm32")` + GL `gpu_state`），需先抽 core 且要 file-data 解码 |

### 阶段 G：去 CLJS 化（TypeScript 重写，已登记）

口径：仓库内所有 ClojureScript（`*.cljs`，以及 `*.cljc` 的前端分支）最终都由 TypeScript 重写，不保留 CLJS 作为最终实现。仓库当前无 `*.cjs` 文件，此处 cjs 指 CLJS。`backend/` 的 `*.clj` 与 Clojure 构建脚本不是 CLJS，不在本阶段；`common/` 的 `*.cljc` 在后端仍为 Clojure 时保留其 Clojure 分支。

规模基线（2026-11-18 静态统计，已排除 `node_modules`/`target`/`.cpcache`/`vendor`）：

| 资产 | 语言 | 规模 |
| --- | --- | ---: |
| `frontend/src` | `.cljs` | 682 文件 / 154,262 行 |
| `frontend/test` | `.cljs` | 140 / 28,379 |
| `exporter/src` | `.cljs` | 34 / 3,850 |
| `library/src/lib` | `.cljs` | 2 / 505 |
| `common/src` | `.cljc` | 156 / 47,379 |
| `common/test` | `.cljc` | 99 / 30,598 |
| `frontend-nextjs`（已完成 TS 面） | `.ts`/`.tsx` | app 7,477 + components 29,182 + lib 64,856 |

| 编号 | 任务 | 状态 | 交付物 / 说明 |
| --- | --- | --- | --- |
| G0 | 口径与盘点 | ✅ | 2026-11-18：确认无 `.cjs`；统计 CLJS 资产；划定 backend `.clj` 与 common 后端分支边界 |
| G1 | 补齐新端入口（P0） | ✅ | 2026-11-18：`/settings/integrations`（7.61）、`/subscribe-nitrate`（7.62）、应用内 release notes（7.63）、workspace shape 导出入口（7.64）已补；`/render-sprite/:file-id` 确认为死路由（旧端无组件、exporter 走 `render.html`），G4 删旧路由时清理，不计入余项 |
| G2 | exporter TS 重写（P1） | ✅ | 2026-11-19：`exporter/src-ts/` 全量取代 CLJS，CLJS 树与 shadow-cljs 已删（G2.1–G2.10，7.65–7.78）；本机联调对拍 svg/png/pdf |
| G3 | library TS 重写（P2） | ✅ | 2026-11-19：G3.1 基础层、G3.2 导出、G3.3a tokens、G3.3b bool、G3.4 构建切换全部完成（7.79–7.83）。`library/src-ts/` 21 文件全量取代 CLJS，esbuild 产出 `target/library/penpot.js`（版本由 `package.json` 注入），72 例通过；`out`/`out2` 与 tokens 金样本逐文档一致，四种布尔与 1.2.0-RC1 对拍（difference 只差两段零长曲线）；CLJS 源码、shadow-cljs 与 cljfmt 管线已删 |
| G4 | frontend 旧端收尾（P3） | ✅ | 2026-11-23：G4.1 引擎核心（7.84）、G4.2 画布与视口（7.85）、G4.3 上传与 modifiers（7.86）、G4.4 文本/图片/svg-derived（7.87）、G4.5 viewer 切线（7.88/7.89）、G4.6a 缩略图 worker 切线（7.90）、G4.6b workspace 画布切线（7.91）、G4.7 删 CLJS 树与前端产物目标（7.92）完成。新端三个画布运行时（workspace/viewer/缩略图）都走 TS 引擎；旧 `frontend/src`/`test`、Shadow、Storybook、Playwright 与静态资源已删 |
| G5 | common 前端分支镜像（P4） | ✅ | 仅前端/Node 侧 TS 等价实现；后端 Clojure 分支保留至 backend-rust 接管。G5.1 `types.color` 镜像（7.93）、G5.2 几何/路径镜像与调用点收拢（7.94）、G5.3 schema 基础谓词与页面变更适配（7.95）完成；收口盘点确认前端无 `common/` 源码 import（7.96）。完整 change 族与读写接口随消费者后补 |

### 支撑任务（阶段 B 契约前置，只读后端，可与阶段 F 并行）

| 编号 | 任务 | 状态 | 说明 |
| --- | --- | --- | --- |
| S1 | RPC 命令清单提取 | ✅ | `packages/api-types/scripts/scan-rpc-inventory.mjs` 静态扫描 `backend/src`（只读）→ `rpc-inventory.json`：189 条命令（29 公开、183 有 params schema、50 有 result schema），含 ns/文件/行号/auth/added |
| S2 | OpenAPI 快照 | ⛔ | 需 JVM + Clojure 依赖或运行中的后端；解锁见 §8 |
| S3 | DB Schema 快照 | ⬜ | 从迁移重放 DDL（`scripts/db-schema`）；B5/B6 的 sqlx 类型输入。需活 PG |
| S4 | Transit 金样本语料 | ⬜ | 用 `frontend-nextjs/node_modules/transit-js` 作预言机离线生成（**不需后端**）；解锁 B1 |
| S5 | JWE 兼容性向量 | ⛔ | 仓库内无样本（grep `eyJ` 无命中）；需 devenv 登录后取 cookie `auth-token` + `PENPOT_SECRET_KEY`；解锁 B4 |

---

## 1. 背景与现状

### 1.1 模块盘点

来自 `.serena/memories/critical-info.md` 与仓库实际目录（v2.17.0）：

| 模块 | 技术 | 位置 | 迁移取向 |
| --- | --- | --- | --- |
| 前端 | ClojureScript + Potok + Rumext/React 19 | `frontend/` | 由 `frontend-nextjs/` 逐路由绞杀；剩余 CLJS 归 G4，最终删除 |
| 后端 | Clojure（JVM）+ Integrant | `backend/` | 保留；阶段 B 起由 `backend-rust/` 增量承接 |
| 共享层 | CLJC（类型/几何/schema/file-change） | `common/` | Clojure 分支保留；前端/Node 侧 TS 镜像（F1.2、G5） |
| 渲染引擎 | Rust → WASM（Skia + WebGL） | `render-wasm/` | **保留并复用**（Next.js 直接加载 wasm） |
| 导出服务 | ClojureScript + Node + Playwright | `exporter/` | 运行保留；G2 全量 TS 重写 |
| 媒体处理 | TypeScript/Node（sharp + FontForge） | `media-processor/` | 保留 |
| MCP | TypeScript（WS :4402） | `mcp/` | 保留 |
| 插件 | TypeScript 运行时 + Plugin API | `plugins/` | 保留；前端侧复用 SES 运行时 |
| 设计库 | `@penpot/library`（TS） | `library/` | G3 完成：`src-ts/` 取代 CLJS，esbuild 产出 `target/library/penpot.js`，API 与产物格式不变 |

依赖图：`frontend → common`、`backend → common`、`exporter → common`、`frontend → render-wasm`。

### 1.2 架构图谱（archify）

架构图（已通过 4 项 finalize 门禁）给出的组件与关键连线，是本次改造的事实来源：

- **客户端**：`designer`（浏览器）→ `frontend`（CLJS · Potok）；前端动态载入 `wasm`
  （render-wasm，Rust→WASM·Skia）与 `plugins`（SES 沙箱），缩略图/索引/导入跑在独立 Web Worker。
- **前后端主链路**：`frontend → backend` 走 **Transit RPC `/api/main/methods`**（强调边）；
  `backend → frontend` 走 **WS 广播文件变更**。
- **后端下游**：`backend → { postgres（SQL，强调边）, redis（Pub/Sub·缓存）, objstore（媒体对象）,
  mediaproc（图片/字体）, oidc（OAuth2）, ldap（可选登录） }`。
- **导出流水线**：`frontend → exporter`；`exporter → backend`（共享密钥 RPC · upload-tempfile）、
  `exporter → redis`（发布进度）。
- **异步任务**：`dispatcher → postgres`（FOR UPDATE SKIP LOCKED 认领）+ `→ redis`（RPUSH 任务 ID）；
  `runner → redis`（BLPOP）+ `→ postgres`（回写状态）+ `→ smtp`（sendmail）。Postgres `task` 表是
  唯一跨实例协调点，Redis 只做进程内交接。
- **扩展**：`plugins → mcp`（WS :4402）。
- **部署**：nginx 反代到 `backend:6060`（路由表 `/api/main`、`/api/management`、`/ws/notifications`、`/assets`）。

> 对前端的含义：`frontend-nextjs` 要替换的是 `frontend` 节点，**保留**它对 `backend`（RPC+WS）、
> `wasm`、`plugins` 的既有连线。render-wasm 已是 Rust→WASM，可被 Next.js 原样复用，是最低风险的
> 性能资产；真正的 Rust 后端切入点在阶段 B（render-native/storage/worker/ws-gateway）。

### 1.3 关键发现

- 前端已用 React 19.3.0，并有本地设计系统包 `@penpot/ui`（`frontend/packages/ui`，当前含 menu/modal）。
  Next.js 外壳应复用它，无需另起 shadcn/Tailwind（早期修订的选型据此更正）。
- 认证不是 JWT：会话令牌是 JWE（`A256KW`+`A256GCM`），载荷 transit+json，密钥由 HKDF-BLAKE2b-512
  派生；且「密码学有效」≠「已认证」——登出/吊销/`is_blocked` 在 `http_session` 表。前端只经 cookie
  `auth-token` 复用既有会话，无需新令牌机制。
- 当前 URL 形态是查询串路由（`?screen=<name>`）+ legacy `#/…`（见 `app.main.ui.routes`）；Next.js
  改用路径段，需要 F1.3 兼容层。
- 已核对的真实 RPC 命令（用于 P0/P1 页面）：`login-with-password`、`get-profile`、`create-profile`、
  `request-profile-recovery`、`update-profile-password`、`get-teams`、`get-projects`、
  `get-project-files`、`get-team-members`。
---

## 2. 全量重写不可行（结论保留）

近千个源文件、深层嵌套的不可变数据结构、`common/` 跨端共享、实时协作一致性、上百个迁移的兼容——
全量 Clojure→Rust+Next.js 投入产出比过低（早期修订估约 4.5 年、峰值 16 人、200+ 人年），且业务
连续性风险极高。**不推荐全量重写**，改为绞杀者模式渐进替换。

> 注：上述量化数字来自早期修订在另一 checkout 的静态统计，本仓库尚未重新提取；待 S1/S3 重新生成后回填。

---

## 3. 渐进式策略

### 3.1 目标架构（与 archify 对齐）

```
                         Nginx / CDN
                              |
        +---------------------+---------------------+
        |                                           |
  frontend-nextjs                          frontend (CLJS)
  (Next.js · React 19 · SSR)               (迁移期保留, 逐路由绞杀, G4 后删除)
        |                                           |
        +---------------------+---------------------+
                              |  Transit RPC /api/main/methods · WS /ws/notifications
                              v
                  backend (Clojure, 保留)   <-- 阶段 B 起增量并存 -->  backend-rust (axum)
                              |                                        render-native / storage /
                    PostgreSQL / Redis / S3                            worker / ws-gateway / rpc

  客户端复用： render-wasm (Rust→WASM, 前后端共用) · plugins (SES) · @penpot/ui
  契约(只读后端)： RPC 清单(S1) · OpenAPI(S2) · DB Schema(S3) → packages/api-types(F1.2)
```

### 3.2 核心原则

1. **前端优先，后端「实现但不接入部署」**：`frontend-nextjs` 的路由组继续逐个迁移到功能对等；
   `backend-rust` 可写实现与测试，但不接 nginx/反代、不加灰度开关、不改 `backend/` 与 `docker/`。
2. **复用而非重写**：render-wasm、plugins(SES)、`@penpot/ui`、既有会话与 RPC 协议全部复用。
3. **Next.js 做外壳**：替换路由/SSR/首屏与外层页面（auth/settings/dashboard/view），改善 SEO 与首屏。
4. **契约先行**：任何跨栈调用都落在可校验产物（S1/S2/S3 → api-types）上，不靠读源码手抄。
5. **每阶段可上线**：每个路由组迁移后即可与旧前端并行发布，避免长期无产出。
6. **Rust 强化性能关键路径**：渲染/导出/存储/Worker 优先，核心业务 RPC 最后。

### 3.3 目标目录结构

```
penpot/
├── frontend/          (G4.7 已删 CLJS；仅剩 JS 包工作区)
├── frontend-nextjs/   (新 Next.js 前端) —— 本轮已建脚手架 ✅
│   ├── app/           App Router 路由树(auth/settings/dashboard/view/workspace)
│   ├── lib/           rpc/transit/errors/config/routes/types
│   ├── components/    外壳共享组件
│   ├── packages/api-types/  生成的 RPC 类型(占位)
│   └── next.config.mjs      /api、/assets 反代到 backend:6060
├── backend/           (Clojure, 保留；阶段 B 全程只读参照，不改一行)
├── backend-rust/      (新 Rust+axum 后端) —— 计划已批准（PLAN.md/HANDOFF.md），实现但不接入部署
│   └── crates/        transit / errors / config / session / db / storage / worker / ws / rpc
├── common/            (CLJC 共享, 保留)
├── render-wasm/       (Rust→WASM, 保留, 前后端共用)
├── exporter/          (TS, G2 完成：src-ts/ → target/exporter.js)
├── library/           (TS, G3 完成：src-ts/ → target/library/penpot.js)
├── media-processor/  mcp/  plugins/  docs/   (保留)
└── api/               (契约产物, S1/S2/S3 生成后落地) —— 未建 ⬜
```

与早期修订的差异：不再引入顶层 `apps/`、`packages/`、`tools/` 与根 `Cargo.toml`。新前端自成一个
pnpm 工作区（`frontend-nextjs/`，`storeDir: ../.pnpm-store`），新后端自成一个 Cargo 工作区
（`backend-rust/`），两者都与既有模块隔离，避免改动整仓 CI 行为。
---

## 4. 阶段计划

### 阶段 F：frontend-nextjs（前端优先，已收口）

目标：用 Next.js 外壳逐路由替换 CLJS 前端，后端 API 保持不变。

技术选型（依据真实结构更正）：

| 类别 | 选型 | 理由 |
| --- | --- | --- |
| 框架 | Next.js 15（App Router）+ React 19 | 仓库前端已用 React 19.3.0；SSR/首屏/SEO |
| UI | 复用 `@penpot/ui` + 移植 `ds/*.scss` 令牌 | 已有本地 React DS，避免引入 shadcn/Tailwind 造成体验割裂 |
| 数据 | `lib/rpc.ts`（Transit）+ TanStack Query（可选） | 复用既有 RPC 协议；服务端缓存按需引入 |
| 状态 | Zustand（按需） | 替代 Potok 事件流的轻量方案 |
| 国际化 | next-intl + 复用 `frontend/translations` | 已有 PO 翻译资产 |
| 表单 | react-hook-form + zod | 对应 Malli schema |
| 测试 | Vitest + Playwright | 复用仓库既有 Playwright |

开发任务分解（每个路由组 = 一个可上线增量）：

- **F0 脚手架（本轮已完成）**：目录、`lib/rpc.ts` 传输层、路由注册表、登录页 P0 样板、反代配置。
- **F1 契约与会话基础**：
  - F1.1 移植 Transit handler（uuid/instant/关键字命名空间），保证 file/change 等复杂值往返一致；
  - F1.2 `api-types` 生成器：以 S1 的 RPC 清单为输入生成 `RpcParamsMap`/`RpcResultMap`，替换
    `lib/types.ts` 手写切片；
  - F1.3 URL 兼容层：`?screen=<name>` 与 `#/<path>` → App Router 路径；
  - F1.4 会话引导：cookie `auth-token` + `get-profile`，未登录跳 `/auth/login`，已登录进 `/dashboard/recent`。
- **F2 设计系统基线**：把 `frontend/src/app/main/ui/ds` 的 colors/spacing/typography/elevations/
  z-index/borders/sizes 令牌移植为 CSS 变量；接入 `@penpot/ui` 的 menu/modal。
- **F3 auth**：login（样板已通）→ register/register-validate/register-success → recovery-request/
  recovery → verify-token。命令：`login-with-password`、`create-profile`、`request-profile-recovery`、
  `update-profile-password` 等。
- **F4 settings（本轮已完成）**：profile/password/notifications/options/feedback 已移植（shortcuts 占位后随 F5.6 补齐），
  subscription/integrations 未建路由（`settingsNav` 已按 flag 门控留位）。命令：`update-profile`、
  `update-profile-password`、`update-profile-notifications`、`update-profile-props`、`update-profile-photo`、
  `delete-profile-photo`、`request-email-change`、`delete-profile`、`send-user-feedback`。详见 7.6。
- **F5 dashboard（切片进行中）**：11 个路由、约 7000 行 CLJS UI（`ui/dashboard*`）加 843 行
  `data/dashboard.cljs`、753 行 `data/team.cljs`，一次做完不现实，切成七片：
  - **F5.1 外壳与数据基座**：team 解析（`?team-id=` → last-team-id → default-team-id）、
    `get-teams`/`get-team`/`get-projects`/`get-team-recent-files`、dashboard context、
    `app/dashboard/layout.tsx`（AuthGuard + 侧边栏 + 内容槽）、侧边栏（搜索、projects/drafts、
    sources、pinned 与全部项目、新建项目）、`profile-section`（F4 遗留项）、
    `/dashboard/recent` 的项目分区与文件卡片。
  - **F5.2 完整网格（完成）**：`grid.cljs` 移植——多选、右键菜单、重命名/复制/移动/删除、
    `layout-toggle`、`inline-edition`、`check-updates`、`/dashboard/files`。两处修正：
    CLJS 并无「设为封面」功能（原规划笔误，已删）；缩略图本轮只经 `resolve-media` 展示
    既有 media，media-worker 客户端生成随 workspace 移到 F9 规模。
  - **F5.3 libraries / deleted / search（完成）**：`/dashboard/libraries`（摘要卡）、
    `/dashboard/deleted`（SSE 批量恢复/彻底删除 + 进度组件 + 项目级菜单 + 页签）、
    `/dashboard/search`（三态占位 + 只读结果网格）；随附 SSE 传输层
    （`parseSseBlocks`/`drainSse`/`cmdSse`）与 `lib/progress.ts` 进度状态机。
  - **F5.4 fonts（完成）**：`/dashboard/fonts`（上传队列 + 已安装字体表：TTF/OTF/WOFF 元数据解析与高度告警、10 MiB 分块上传、字体族/字重合组、重命名/删除/下载、搜索）、`/dashboard/fonts/providers`（页头占位，同 CLJS）；随附分块上传层（`lib/uploads.ts`）与自定义字体 @font-face 注册表；补回 F5.3 推迟的 typography 样本字体加载。
  - **F5.5 团队管理（完成）**：`/dashboard/members`（成员表：角色变更、移出、三种离开流程）、
    `/dashboard/invitations`（邀请表：排序、勾选工具栏、角色、复制链接、重发/删除）、
    `/dashboard/webhooks`（列表与空态 hero、新建/编辑弹窗、无权限占位）、`/dashboard/settings`
    （团队照片、资料块、owner 行、成员/项目计数）；随附 team-hero（recent 页横幅）、
    team-form（新建/改名）、change-owner 与 no-permission 弹窗。
  - **F5.6 templates / binfile / 快捷键（完成）**：templates 抽屉（recent/files 页内建模板与
    库链接）、binfile 导出/导入（files 页导出弹窗、项目菜单/OS 拖入/空项目卡导入流）、
    dashboard 快捷键注册表（补齐 settings/shortcuts：三页签 + 录制编辑 + 导入/导出 +
    路由级运行时）。
  - **F5.7（完成）** organization/team switch（已完成：nitrate/org-switch 无头逻辑、
    leave-organization 全流程与转让弹窗、org/team 两级切换器与侧边栏接线）、
    subscription/nitrate（已完成：订阅无头逻辑、nitrate 激活弹窗、侧边栏/members/团队设置
    的订阅横幅、`/settings/subscriptions` 订阅页与五个对话框、trash 的 90 天保留分支）、
    插件注册（已完成，实为 F7 的 `add-profile-plugin`/`remove-profile-plugin` 乐观更新，见
    7.44）、WebSocket dashboard `subscribe-team` 实时刷新（已完成：`lib/dashboard-notifications.ts`
    复用 F8.1 传输，团队/组织 topic 消息路由到 listings 与成员重拉，见 7.53）、comments
    （已完成：`lib/workspace-comments.ts` 数据层 + `lib/workspace-comments-actions.ts` 控制层 +
    `components/workspace-comments-panel.tsx` 侧栏线程面板 + `components/workspace-comment-bubbles.tsx`
    画布 pin 气泡；后端不广播 comment 事件，采用 RPC 加载 + 乐观更新，见 7.54；
    后续独立切片完成画布点选落位与 pin 拖动，见 7.55；
    再一切片补齐 @提及自动补全、组 pin 浮卡、owner 头像、timeago 时间戳与
    点击 pin zoom 到线程，见 7.56；
    最后切片落地回复内联编辑与 dashboard 未读通知卡片（含 `?thread-id=`
    深链），见 7.57；pin 拖动进 undo 见 7.58，F5.7 comments 至此全部交付。
- **F6 viewer**：`/view` + `frame-preview` + `render-sprite`；集成 render-wasm 渲染画布（复用
  `app.render_wasm.api` 的加载方式）。切成 F6.1–F6.6 六片：
  - **F6.1 数据层（完成）**：`lib/viewer.ts`（feature 门控、bundle 拉取与 pointer
    两趟解析、`fdata` objects-map 解码、帧读取与 z-index 排序、分页构建、URL 查询
    解析、帧选择钳制、zoom 数学、`viewerHref`）；随附两个传输层缺陷修复（rpc 集合
    查询参数、transit objects-map 缓存隔离）。
  - **F6.2 外壳（完成）**：`app/view/page.tsx`（bundle 加载状态机、帧导航与 URL
    双向镜像、fit/fill zoom、全屏、thumbnails 开关、`window.name` 会话命名）、
    `viewer-header.tsx`、`viewer-pagination.tsx`、`viewer-icons.tsx`、
    `styles/viewer.css`。
  - **F6.3 导航与缩放交互（完成）**：thumbnails 面板（展开/收起、左右步进、
    缩略图导航）、viewer 快捷键注册表（13 条）、滚轮 zoom（mod+wheel）。
  - **F6.4 WASM 渲染（完成）**：render-wasm 加载桥（bridge/packages/interop）、
    原始 transit 交给编译解码器（cmdRaw + values）、快照渲染 viewport
    （viewer-wasm-viewport）、带 padding 的 bounds（calculate-size over
    gsb/object-bounds）、path-data reader、position pass、thumbnails 位图
    （frame-render 重建 render-to-canvas）。
  - **F6.5 interactions（完成）**：hotspots 命中层（SVG rect 命中、pointer 事件与
    after-delay）、flows/interactions 菜单（含 show-interactions 的 500 ms flash）、
    overlay 开合与 go-to-frame/overlay 的 WAAPI 动画（六片，`a00e36adae`–
    `dd072bd0bb`）。
  - **F6.6 收尾（完成）**：`frame-preview` 路由（跨窗口 `window.load` 协议、
    尺寸与 zoom 滑块）、not-found 异常页（error-container、request-access
    流程）；`render-sprite` 不做（CLJS 注册了但无渲染消费者）。
- **F7 插件**：复用 SES 运行时与 Plugin API（`app.plugins`），保持 `plugins → mcp`（WS :4402）连线。
  完整 Plugin API 上下文强依赖 workspace 状态（`app.plugins.api/create-context` 全部从
  `@st/state` 读取），故切成 F7.1–F7.4 四片：
  - **F7.1 数据层（完成）**：`lib/plugins.ts`（manifest 解析与校验、注册表与订阅、
    in-flight 追踪、install/remove 乐观更新与回滚、fetch-manifest、权限 peek）与
    `lib/plugin-flags.ts`。
  - **F7.2 安装与管理 UI（完成）**：`lib/config.ts` 增 `pluginsListUri`/`pluginsWhitelist`；
    `components/plugins.tsx`（权限弹窗 + try-out 弹窗）、`components/plugin-management.tsx`
    （URL 安装 + Remove 确认的插件管理列表）、`components/plugin-install-flow.tsx`
    （dashboard `?plugin=` 安装流，挂 `app/dashboard/layout.tsx`）。CLJS 入口在
    workspace 主菜单（`main_menu.cljs` plugins-menu*）与 top_toolbar；shell 无
    workspace，暂挂 dashboard profile 菜单（F9 后迁回），列表行 Open 按钮同缺
    （等 F7.3 运行时）。
  - **F7.3 运行时接入（完成）**：SES boot（`initPluginsRuntime`）与 `ɵloadPlugin`/`ɵunloadPlugin`
    桥、最小 Context（theme/flags/事件；workspace 相关 API 暂缺）。
  - **F7.4 完整 API 上下文（完成）**：`lib/plugin-shape.ts`、`lib/plugin-workspace.ts`
    的 shape/file/page/viewport/history 代理与 selection 读写；写路径经
    `lib/workspace-bridge.ts` 落到画布命令（创建/对齐/分布/撤销块/视口），页面
    切换经 `lib/workspace-navigation.ts`；`plugin-context` 派发 finish/filechange/
    pagechange/selectionchange/shapechange/contentsave（见 7.44）。
    shape 删除/克隆/结构、文本/SVG/路径、媒体、代码生成、字体/库/用户、评论/
    令牌/版本/导出、flow 与 ruler guide 写入仍以命名错误失败，等对应切片。
- **F8 WebSocket 协作客户端（完成，见 7.46–7.48）**：连 `/ws/notifications`（直连
  `config.backendOrigin`，Next rewrites 不转发 HTTP upgrade），心跳由服务端协议层 ping 承担、
  `opened` 时重发订阅。F8.1 传输层（`lib/workspace-socket.ts`）、F8.2 订阅与远端变更
  （`lib/workspace-collab.ts` + 画布 `applyRemoteFileChange`）、F8.3 在场与指针
  （`lib/workspace-presence.ts` + 覆盖层游标）、F8.4 接线与验证（route/shell + 两标签页冒烟）
  全部完成。前置修正：session-id 与 `update-file` body 对齐、远端变更不写 `file.revn`、远端图片 fill 补水。
- **F9 workspace**：最后迁移、最高风险。切成 F9.1–F9.x 多片：F9.1 数据基础与只读画布
  已启动（原为解 F7.4 阻塞而提前，不依赖 F8；数据层 + 视口数学 + WASM 直绘 + /workspace
  路由，见 7.23）；F9.2 画布交互与选择完成（悬停/点选/框选/平移 + SVG 覆盖层，零
  写入，见 7.24）；F9.3 拖动移动与保存完成（首个写路径：预览、update-file、重父级，
  见 7.25）；F9.4 外壳与菜单完成（三栏、左头重命名、主菜单、缩放、Layers、工具栏、
  帧标题，见 7.27）；F9.5 绘制工具与样式面板完成（frame/rect/ellipse 绘制、右栏基础
  样式段，见 7.29；文本与图片、自由手绘路径随后补齐，见 7.45）；F9.6 resize/rotate
  手柄完成（八手柄 + 四旋转区、修饰键、一次
  提交，见 7.30）；F9.7 撤销/重做完成（客户端栈、自动反向、Ctrl/Cmd+Z 与菜单，
  见 7.31）；F9.8 z-order 插入完成（四条命令、index 全链路、撤销保真，见 7.32）；
  F9.3 伴随变更完成（hide-in-viewer、layout-item 清理、组件元数据同步、flex sizing，
  见 7.33）；drop-index 完成（flex 插入/重排、绘制插入、mov index，见 7.34）；
  F9.9 样式面板扩展完成（尺寸/位置/旋转、阴影/模糊、布局/布局项/约束、多选批量，
  见 7.36–7.37）；F9.10 子级传播与约束完成（resize 按 constraints-h/v 重排直接
  子级、rotate 刚性带动子树、面板改动同样传播，见 7.38）；F9.11 布局 reflow 完成
  （约束与重排统一走 wasm 的 propagate，布局属性编辑后自动重排子级，见 7.39）；
  F9.12 grid cells 编辑入口完成（面板的 Grid cell 段、cell map 的分区维护、
  transit 的 uuid/keyword 编码，见 7.40）；
  F9.5 线条/箭头完成（工具栏分组 flyout + 拖拽绘制、Shift 15° 吸附、10px 阈值、
  arrow 三角端帽，见 7.50）；
  浏览器冒烟完成（52/52：绘制、移动与撤销、resize/rotate、样式、文本、curve、
  line/arrow 与 flyout、frame 子级与 reflow、图片、z-order、zoom、Escape、Shift 多选、
  空文本删除与恢复、拖入重父、reload，见 7.49/7.50）；F7.4 已完成（见 7.44）；
  Web Worker
  （缩略图/索引/导入）+ 其余绘制（笔工具）/布尔/编辑/token
  子流程仍在后续推进。

每个路由组的完成标准（DoD）：

1. 页面在 `frontend-nextjs` 下可渲染并通过 `pnpm typecheck` / `pnpm build`；
2. 经 `lib/rpc.ts` 打通该页所需命令（参数/响应类型来自 api-types，或明确标注为手写切片）；
3. 与旧 CLJS 页面功能对等（关键交互清单逐项核对）；
4. Playwright 覆盖新路径；
5. 不改动 `backend/`（如需新服务端行为，登记到阶段 B，不在 F 内做）。

### 阶段 B：backend-rust（Rust + axum，计划已批准，不接入部署）

**门禁（2026-10-16 改口径）**：可以写实现与测试、可以本地 `cargo run`；**不**接 nginx/反代、**不**加命令级
灰度开关、**不**改 `docker/`、**不**改 `scripts/ci` 现有 target。`backend/` 保持只读参照。执行计划
（M0–M8、已核对契约事实、风险、红线）在 `backend-rust/PLAN.md`，换机器上下文快照在
`backend-rust/HANDOFF.md`。

顺序：`M0 workspace → M1 transit（关键路径）→ M2 errors+config ∥ M3 rpc(axum) → M4 session →
M5 storage → M6 worker → M7 ws`。`transit` 先做的理由：RPC 请求体、应答体、`task.props`、session payload
**全是 transit**，它不对后面全错。

- M1 `transit`：自建 enum 值模型；`^ ` map 头与 `^N` 缓存；`~u/~m/~n/~:`/`~b`；`~#list` 与裸数组不对称；
  `~#penpot/objects-map/v2` 嵌套 reader 隔离缓存；`~#penpot/path-data` 二进制。
- M3 `rpc`：三组路由（`/api/main/methods/:name`、别名 `/api/rpc/command/:name`、
  `/api/management/methods/:name` + shared-key）；GET 只允许 `get-` 前缀；`nil` → 204；
  10 层中间件同序复刻。
- M4 `session`：JWE `a256kw`+`a256gcm`，payload = transit，key =
  `HKDF(HMAC-BLAKE2b-512, salt="tokens", 32B)`；会话状态在 **`http_session_v2`**（旧 `http_session` 已由
  迁移 `0155` 删除）。兼容性验证需真 token 向量（`PLAN.md` §10 C1）。
- M5 `storage`：对齐 `backend/src/app/storage`（`storage_object` 闭包 metadata、11 canonical bucket、
  hash 去重、`status/deletion_attempts`、`:fs`/`:s3` + 遗留别名）。离线部分已完成：双编码
  metadata、BLAKE2b-256、`pending → valid`、FS/S3、GC 三态；真实桶与 PG 仓储待 devenv。
- M6 `worker`：`task.props` = jsonb transit；`FOR UPDATE SKIP LOCKED` + `tenant:queue` + Quartz 6 段 cron；
  17 任务 / 10 条 cron。
- M7 `ws`：axum WebSocket + msgbus（`profile-id`/`file-id`/team topics/`uuid/zero` 系统 topic）。

永久排除（`file.data` blob = Fressian v4/v5，JVM 专有，Rust 无实现）：`add-file-transient-changes`、
binfile 导入导出、files 写路径、thumbnails 生成、nitrate（`mgmt:nitrate` 31 + `nitrate` 13 命令）。
这些永久留在 Clojure 侧。

### 阶段 G：去 CLJS 化（TypeScript 重写，已登记）

目标：把仓库内所有 CLJS 实现改成 TypeScript，最终删除 CLJS 工具链与旧 `frontend/`。不重写后端；`backend/` 的 Clojure 与 `common/` 的后端分支保留。

**执行顺序（对应总表 G1–G5）**

1. **G1 / P0 补齐新端入口**：先补没有页面或没有入口的洞——`/settings/integrations`（2026-11-18 已补，见 7.61）、`/subscribe-nitrate`（2026-11-18 已补，见 7.62）、应用内 release notes（2026-11-18 已补，见 7.63）、workspace shape 导出入口（2026-11-18 已补，见 7.64）、`/render-sprite/:file-id`（死路由：旧端无页面组件，exporter 走 `render.html`，G4 删除）。这些是新旧功能不对等的最大缺口；补齐后，旧端对应路由才可删除。
2. **G2 / P1 exporter 全量 TS**：`exporter/src` 34 文件 / 3,850 行，独立 Node 进程，边界清晰，可单测。保留 RPC 共享密钥、Redis 进度、Playwright 渲染、wasm pool 与 bitmap/pdf/svg 三类 renderer 的外部行为；用同一 `.penpot` 金样本对拍。
   - 分片：G2.1 基础层（config/logging/errors/flags/version/uuid/data/uri/transit/mime/shell/router/exchange，✅ 见 7.65）→ G2.2 http 适配 + `on-error` + auth（✅ 见 7.66）→ G2.3 redis + jobs（store/scheduler/utils）+ legacy export 入口与 `/jobs` 处理器接线（✅ 见 7.67）→ G2.4 browser + renderer + resources（✅ 见 7.68）→ G2.5 wasm headless（G2.5a 驱动/池/作用域 ✅ 见 7.69；G2.5b 序列化镜像与场景渲染、G2.5c 启动接线）→ G2.6 export_shapes/export_frames + `.penpot` 金样本对拍 → G2.7 构建与部署切换（`package.json`、esbuild、`target/app.js`，✅ 见 7.75）→ G2.8 测试入口切 vitest（✅ 见 7.76）→ G2.9 删 CLJS 树与文档切换（✅ 见 7.77）→ G2.10 联调金样本对拍与 stroke 修复（✅ 见 7.78）。
3. **G3 / P2 library TS**：`library/src/lib` 2 文件 / 505 行，`.penpot` 导出实现，依赖 `common` 的类型、schema 与文件构建器。先锁 API 与产物格式，再用金样本回归；不改变插件/库的对外契约。
4. **G4 / P3 frontend 旧端收尾**：按命名空间切片，不按目录一次性重写。每片迁移后删除旧 `.cljs` 与对应测试，禁止新增 CLJS；已由新端覆盖的 `auth`/`dashboard`/`settings`/`viewer`/`inspect`/`workspace` 主体逐项核对后删除。最后停 `shadow-cljs`、移除旧 `frontend/src` 与 CLJS lint/test 入口。
   - 前置结论（2026-11-19）：新端 viewer/workspace/缩略图 worker 经 `lib/render-wasm/bridge.ts` 加载未入库的 `public/js/main.js` 与 `shared.js`，并通过 `$APP` 调用 `app.render_wasm.api/*`；直接删 `frontend/src` 会失去可重建的运行时。因此先移植渲染引擎到 `frontend-nextjs/lib/render-wasm/engine/`，再删 CLJS。
   - 分片：G4.1 引擎核心（模块生命周期/内存/调用/枚举，✅ 见 7.84）→ G4.2 画布与视口（`init-canvas-context`、`initialize-viewport`、`resize-canvas`、`clear-canvas`、`set-view-box`、渲染循环与 rulers，✅ 见 7.85）→ G4.3 形状上传与 modifiers（`set-objects` 批量上传、结构/几何 modifier，✅ 见 7.86）→ G4.4 字体/文本/图片与 svg-derived（✅ 见 7.87）→ G4.5 viewer 整片切换（✅ 见 7.88/7.89）→ G4.6a 缩略图 worker（✅ 见 7.90）→ G4.6b workspace 画布切线（✅ 见 7.91）→ G4.7 删 CLJS 树与前端产物目标（✅ 见 7.92）。
5. **G5 / P4 common 前端分支镜像**：只对前端/Node 用到的 `common` 逻辑做 TS 等价实现（类型、几何、schema、file-change 已部分由 F1.2 完成）；不改 `.cljc` 的 Clojure 分支。等 backend-rust 接管后再整体去掉 Clojure 依赖。分片：G5.1 颜色工具与 `inspect-css` 接线（✅ 见 7.93）→ G5.2 几何/路径与调用点收拢（✅ 见 7.94）→ G5.3 schema 与页面变更适配（✅ 见 7.95）→ G5 收口盘点（✅ 见 7.96）。

**范围边界**

- 纳入：`frontend/src`、`frontend/test`、`exporter/src`、`library/src/lib` 的 `.cljs`；`frontend` 与 `common` 中供前端使用的 `.cljc` 分支。
- 不纳入：`backend/` 的 `.clj`/`.cljc` 后端实现、Clojure 构建脚本（`build.clj`、`deps.edn` 驱动的工具）；`render-wasm/`（Rust）；`mcp/`、`plugins/`、`media-processor/`（已 TS）；`frontend/text-editor/`（JS，不是 CLJS）。
- `common/` 是双端共享层：后端仍为 Clojure 时，TS 版只能是前端/Node 侧的等价实现，不能删除 `.cljc`。这是本阶段唯一的硬边界。

**每片 DoD**

1. 对应 CLJS 行为有逐项清单，关键路径有 vitest/Playwright 覆盖；
2. `pnpm typecheck`、`pnpm lint`、`pnpm test` 全绿（exporter/library 用各自脚本）；
3. 旧 `.cljs` 文件与不再引用的 CLJS 测试已删除，CI 不再跑该目录的 CLJS target；
4. 不新增 `.cljs`；文档（`rewrite.md`、`frontend-nextjs/README.md`）路由表与状态同步；
5. 涉及导出/插件 API 的切片必须过金样本或 API 回归。

**风险**

- 新旧双份实现漂移：每片完成即删旧文件，代码评审拒绝新增 CLJS。
- `common` 双端耦合：G5 只做 TS 镜像，不改 `.cljc`；后端接管前不删 Clojure 分支。
- 导出/插件契约破坏：G2/G3 先冻结金样本与 API 快照，再改实现。
- 工作量：15 万行旧端不等于从零重写；新端已有约 10 万行 TS 对应，按命名空间核对后大部分是删除与补齐。

---

## 5. 里程碑（前端优先）

```
阶段 F  █████████████████████████████░░░░░░░░░░░░░░░░  (F0–F4 已完成；F5.7 大半、F6 全部完成：F6.1–F6.6；F7.1–F7.4 完成；F9.1–F9.12、F9.3 伴随变更、drop-index、F9.10 子级传播、F9.11 布局 reflow、F9.12 grid cells 入口与线条/箭头工具完成、浏览器冒烟 52/52：只读画布、交互选择、拖动保存、外壳与菜单、绘制与样式面板、缩放手柄、撤销/重做、z-order、伴随变更、布局内插入与重排、布局/约束段与多选批量、resize 约束传播、布局重排走 wasm 传播、分组 flyout 与线条/箭头)
        F0 脚手架 | F1 契约/会话 | F2 设计系统 | F3 auth | F4 settings | F5 dashboard
        | F6 viewer | F7 plugins | F8 ws | F9 workspace
阶段 B  ██▒░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░░  M0 ✅（工作区基线）；M1 🔧（transit，不接入部署）
        M0 workspace | M1 transit | M2 errors+config | M3 rpc(axum) | M4 session | M5 storage | M6 worker | M7 ws
阶段 G  █████████████████████████████████████████  G0 完成（口径/盘点）；G1 收口（integrations、subscribe-nitrate、release notes、导出入口）；G2 exporter 全量 TypeScript（7.65–7.78）；G3 library 全量 TS（7.79–7.83）；G4 渲染引擎移植与旧前端删除（7.84–7.92）；G5 common 镜像与收口盘点（7.93–7.96）
        G1 入口 4/4（render-sprite 死路由剔除） | G2 exporter | G3 library | G4 frontend ✅ | G5 common ✅
支撑    ▒▒▒▒▒▒▒▒  S1 RPC 清单 → F1.2 ; S2 OpenAPI ⛔ ; S3 DB schema → B5/B6 ; S4 transit 金样本 → B1 ; S5 JWE 向量 ⛔
图例： █ 进行中/完成　▒ 可并行　░ 未开始
```

---

## 6. 风险矩阵（精简）

| 风险 | 概率 | 影响 | 缓解 |
| --- | --- | --- | --- |
| 两套前端体验割裂 | 中 | 中 | 复用 `@penpot/ui` + 移植 ds 令牌，统一设计系统（F2） |
| 新旧前端双份实现漂移 | 高 | 中 | 每片完成即删旧 `.cljs`；CI 禁止新增；README/路由表同步（G4） |
| `common` 的 `.cljc` 双端耦合 | 高 | 中 | G5 只做前端/Node 侧 TS 镜像，不改 Clojure 分支；backend-rust 接管后再去 CLJ |
| exporter/library 重写破坏产物契约 | 中 | 严重 | 先冻结 `.penpot` 金样本与插件 API 快照，再改实现（G2/G3） |
| Transit 复杂值往返不一致 | 中 | 严重 | F1.1 完整移植 handler；对 file/change 做往返测试 |
| 响应类型覆盖不足 | 高 | 中 | S1/F1.2 生成 api-types；缺 `::sm/result` 的命令先标手写类型 |
| 会话吊销在两栈不一致 | 中 | 严重 | 前端只复用 cookie 会话；后端侧统一由网关代查 `http_session_v2`（B4） |
| workspace 迁移复杂度 | 高 | 严重 | 已由 F9 完成主体；余项按 G4 切片收尾，不保留 CLJS workspace |
| Rust 与 WASM 渲染差异 | 中 | 中 | render-native 已暂缓；将来开工时像素级对比 + CI 金丝雀 |
| 契约工具需 JVM/GitHub | 中 | 中 | S2/S3/S5 解锁条件见 §8；S1/S4 走静态扫描/离线预言机不依赖运行时 |
| file data blob = **Fressian v4/v5**（JVM 专有，无 Rust 实现） | 高 | 严重 | 阶段 B 不读写 `file.data`/`file_data.data`；写路径与领域核心永久留在 Clojure（见 B8 排除清单） |
| Transit 缓存（`^N`）语义移植不全 → 大应答解码错位 | 中 | 严重 | B1 金样本必含缓存用例（照搬 `lib/transit.test.ts` 两条针对性断言） |
| 只写代码、无流量验证 → 缺陷延后暴露 | 高 | 中 | 每里程碑 DoD 必须是可执行测试；需活依赖的测试标 `#[ignore]` + 写清解锁条件 |

---

## 7. 执行记录

### 7.1 本轮（2026-10-02）

- 依据 archify 架构图与真实仓库结构（v2.17.0）重排计划，改用 `frontend-nextjs/` + `backend-rust/`
  目录方案。
- 落地 `frontend-nextjs/` 脚手架（F0）：App Router 路由树、`lib/rpc.ts`（移植 `repo.cljs` 的
  `send!/cmd!`：端点/方法选择/头部/cookie 凭据/GET 重试/类型化错误）、
  `lib/{transit,errors,config,routes,types}.ts`、登录页 P0 端到端样板、`next.config.mjs` 反代、
  独立 pnpm 工作区、`packages/api-types` 占位、README。
- 落地 `backend-rust/README.md`（B0）：仅规划与门禁说明，无实现代码。
- 未改动 `frontend/`、`backend/`、`common/`、根 `package.json`、根 `pnpm-workspace.yaml`
  （绞杀者模式 + 不改整仓 CI）。
- F0.1 已完成：typecheck/build 通过；登录页经 Next 代理（3450）对 docker 后端端到端验证通过。

### 7.2 本轮（2026-10-02，第二批：F1 契约/会话）

- 修复登录不可用（`0e762c96e0`）：transit-js 的 `transit.map()` 忽略变参导致请求体为空 map；
  默认 reader 返回 Transit.Map 导致 `profile.id`、错误码等字段 undefined。改为 `.set()` 构建 +
  mapBuilder/handler 规范化，并用真实账号经 3450 代理端到端验证（登录、带 cookie 的
  get-profile、错误密码返回 `validation/wrong-credentials`）。
- F1.1 完成：`lib/transit.ts` 移植 `common/src/app/common/transit.cljc` 的读取 handler
  （u/m/:/n/duration/uri/ordered-map/ordered-set/set/penpot/pointer），12 项编解码单测通过。
- F1.3 完成：`lib/legacy-routes.ts` + `components/url-compat.tsx`，对照 `ui/routes.cljs` 移植
  legacy `#/` 路由表（含 `:file-id` 路径参数）与 `?screen=` 解析，14 项单测通过。
- F1.4 完成：`lib/session.tsx` + `components/auth-guard.tsx`；根路径引导复刻 on-query-navigate
  空 token 分支（zero-uuid → `/auth/login`，已登录 → `/dashboard/recent`）；dashboard/settings
  布局与 workspace/view 页加守卫；登录页改用 `session.refresh`。
- S1 完成：`packages/api-types/scripts/scan-rpc-inventory.mjs` 静态扫描 backend/src 的
  `sv/defmethod`（只读，不改后端），产出 `rpc-inventory.json`：189 条命令，含
  ns/文件/行号/auth/docstring/added 与 params/result schema 引用。
- 验证：`pnpm typecheck` + `pnpm build` 通过（路由全部预渲染）；实测匿名 get-profile 返回
  zero-uuid（守卫判定依据）。
- 未改动 `frontend/`、`backend/`、`common/`、docker-compose 栈。
- 下一步：F1.2（malli schema → TS 类型生成器，输入已就绪）、F3 auth 路由组
  （register/recovery/verify-token）。

### 7.3 本轮（2026-10-02，第三批：F1.2 契约类型生成）

- F1.2 完成：`packages/api-types/scripts/generate-types.mjs` 以 S1 清单为输入，静态解析
  `backend/src` + `common/src` 的 malli schema（Clojure 形式读取器 + ns 别名/`:as-alias`/
  `:refer`（含逗号）/别名限定符号解析、`register!` 与 `(-> (reduce mu/union …))` 展开、
  `:=` 等值类型、参数化 `::sm/set`/`::sm/one-of`、几何/颜色等 register! 类型精确映射），
  生成 `src/index.ts`：186 条命令（按名去重，公共 API 优先），params 184 条、results 51 条。
- 残余 8 类未解析引用全部为 file-data 域动态 schema（path content、changes set-*-change、
  tokens-lib、profile props-writeable），按门禁留给 F5/F6/F9；生成器会持续报告。
- 接线：`frontend-nextjs` 增加 `@penpot/api-types` workspace 依赖 + `transpilePackages`；
  `lib/types.ts` 的 `Profile`/`LoginWithPasswordParams` 切换为生成类型
  （`RpcResults["get-profile"]`/`RpcParams["login-with-password"]`）。
- 修复 `pnpm-workspace.yaml` 中 pnpm 自动写入的 `allowBuilds` 占位文本（unrs-resolver: true），
  否则 `pnpm install` 直接失败。
- 验证：`pnpm install` / `pnpm typecheck` / `pnpm build` 全部通过。
- 下一步：F2 设计系统基线（ds 令牌 → CSS 变量）、F3 auth 路由组（register/recovery/verify-token）。

### 7.4 本轮（2026-10-02，第四批：F2 设计令牌基线）

- F2（令牌部分）完成：`frontend/src/app/main/ui/ds/*.scss` 全量移植为
  `frontend-nextjs/styles/tokens.css`——原始调色板（--pp-*）、light/default 双主题语义色
  （--color-*，与 :global(.light)/:global(.default) 块一一对应，px2rem 与 color.change
  已预解析）、spacing/borders/sizes/z-index/elevations/typography 变量。
- `app/globals.css`：@font-face 对齐 `dependencies/fonts.scss`（worksans/vazirmatn 可变字体 +
  robotomono，含 unicode-range）；`use-typography` 的 11 个 mixin 移植为 `.pp-typ-*` 工具类；
  基础元素样式全部 token 化。字体资产（3 个 ttf，约 692KB）复制到 `public/fonts/`。
- `app/layout.tsx` 的 `<html>` 挂 `light` 主题类；profile.theme 驱动切换随 F4 settings 落地。
- `@penpot/ui`（menu/modal）接线推迟：该包是 React + react-aria-components + SCSS modules，
  exports 指向未构建的 `dist/`，且 shell 尚无页面消费 menu/modal；随 F4/F5 首个消费页
  一并落地（link: 依赖 + alias 到 src 或构建 dist，二选一）。
- 验证：`pnpm typecheck` + `pnpm build` 通过；产物 CSS 确认包含令牌。

### 7.5 本轮（2026-10-02，第五批：F3 auth 路由组）

- F3 完成：`app/auth/*` 七个路由全部从 CLJS 移植——login、register、
  register/validate、register/success、recovery/request、recovery、verify-token，
  外加 `app/auth/layout.tsx`（对应 `app.main.ui.auth/auth*`：logo、注册插图、
  `?error=` 的 OIDC 重定向横幅、注册页专属条款页脚、html title）。
- 命令链路（后端未改动）：`login-with-password`、`prepare-register-profile` →
  `register-profile`、`request-profile-recovery`、`recover-profile`、`verify-token`、
  `create-demo-profile`、`get-profile`。`lib/auth.ts` 封装命令并把 CLJS 的错误分支
  逐条映射到字段错误或 toast；`verify-token` 的 `handle-token` 多方法与错误分支抽成
  纯函数 `classifyVerifyToken` / `classifyVerifyTokenError`，登录后的跳转（邀请 token
  → login-redirect → dashboard）抽成 `postLoginTarget`，团队 id 解析留给 F5。
- 公共件（后续每个路由组都要用，随 auth 一起落地）：
  - 词条：`scripts/extract-translations.mjs` 扫描 `tr("k")` 与 `<Tr k="k">` 调用点，
    从 `frontend/translations/en.po` 生成 `lib/translations/en.ts`（本轮 77 条），
    缺 key 直接失败；后端在 `:details` 里回传的动态 key 登记在 `runtimeKeys`。
    `[label](url)` 由 `components/tr.tsx` 解析成真链接，不用 dangerouslySetInnerHTML。
  - 表单：`lib/forms.ts`（无头）+ `components/form.tsx`（视图），校验规则与文案对齐
    CLJS 表单声明的 malli schema 与 `common/src/app/common/schema/messages.cljc`；
    与 `fm/submit-button*` 一致，表单不合法时提交按钮禁用。
  - 通知：`components/notifications.tsx` 复刻 `app.main.data.notifications`
    （单条通知槽、success/info/warning 7s 自动消失、error 常驻、路由切换即隐藏）。
  - 存储：`lib/storage.ts` 复刻 `app.util.storage` 的键布局（`<prefix>:<ns>/<name>`）
    与 transit 值编码，承载 login-redirect 与注册邮箱回传。
  - 配置：`lib/config.ts` 补 `parseFlags`（`enable-x`/`disable-x` 叠加在
    `common/src/app/common/flags.cljc` 默认集之上）与条款/隐私链接，修掉
    「flags 为空导致 auth 页面什么都不渲染」的隐患。
- 样式：`styles/auth.css`（auth.scss + auth/common.scss + register.scss 的移植，
  SCSS module 类名 1:1 改成普通类）与 `styles/forms.css`（ds input/button 的临时替身，
  `@penpot/ui` 接线后退场）。字体与图片资产复制到 `public/fonts`、`public/images`。
- 测试：引入 vitest（`pnpm test`，91 例），覆盖 i18n 格式化与链接解析、表单校验、
  auth 错误映射、verify-token 派发、flags 解析、legacy URL 解析器（F1.3 此前只有
  临时验证，这次入库）。为让无头逻辑跑在 node 环境，`lib/i18n.tsx`/`lib/forms.tsx`
  拆成 `lib/*.ts`（逻辑）+ `components/*.tsx`（视图）。
- 端到端验证（docker 后端 2.18 + Next dev 反代 :3451）：匿名 `get-profile` 返回
  zero-uuid；`login-with-password` 200 且随后 `get-profile` 已认证；`verify-token`
  传坏 token 返回 `400 {type: validation, cause: signature}` → 落到 invalid-token
  卡片；`request-profile-recovery` 对存在与不存在的地址都返回 204（不泄露账号）；
  `prepare-register-profile` → `register-profile` 返回 `is-active: true` 且会话已建立；
  `recover-profile` 坏 token 同样 400。七个页面 HTTP 200，HTML 含正确词条与令牌类名。
- 有意未做：SSO 按钮（`sso-buttons*` + `login-with-oidc` + `get-sso-provider`）与
  `login-with-ldap`，两者都需要 OIDC/LDAP 配置项，另立任务；因此登录页的密码字段在
  本外壳里是必填（CLJS 里为了 SSO 优先流程才标 optional）。
- 验证：`pnpm typecheck`、`pnpm lint`、`pnpm build`、`pnpm test` 全部通过。
- 下一步：F4 settings 路由组（profile/password/feedback/options/notifications/
  shortcuts），并在那里接入 `@penpot/ui` 的 menu/modal 与 profile 驱动的主题切换。

### 7.6 本轮（2026-10-02，第六批：F4 settings 路由组）

- F4 完成：`app/settings/*` 六个路由从 CLJS 移植——profile、password、notifications、
  options、feedback、shortcuts（占位），外加 `app/settings/layout.tsx`（AuthGuard +
  侧边栏 + 「你的账户」页头，对应 `app.main.ui.settings/settings*`）。
- 命令链路（后端未改动）：`update-profile`、`update-profile-password`、
  `update-profile-notifications`、`update-profile-props`、`update-profile-photo`、
  `delete-profile-photo`、`request-email-change`、`delete-profile`、`send-user-feedback`、
  `get-profile`。`lib/settings.ts` 承载无头逻辑：主题解析、语言清单、参数映射
  （`profileUpdateParams`/`passwordParams`）、错误分类（`passwordError`/`feedbackError`）、
  按 flag 门控的侧边栏清单（`settingsNav`）与命令封装；`app/settings/*` 只是视图。
- 新增公共件（后续路由组共用）：
  - `cmdUpload`（`lib/rpc.ts`）：repo.cljs `multipart-upload` 的移植。Blob 字段转成
    FormData 分片，请求**不设** `content-type`（boundary 交给浏览器生成），响应仍按
    Transit 解码。首个用例是头像上传。
  - 弹窗：`components/modal.tsx` 的 `ModalProvider`/`useModal`/`ModalShell`/`ConfirmDialog`
    对应 `app.main.data.modal` 的单槽 modal；Provider 挂在根布局，所以任何页面打开的弹窗
    都渲染在同一处。改邮箱与删号弹窗分别是 `components/change-email-modal.tsx`、
    `components/delete-account-modal.tsx`。
  - 主题：`components/theme.tsx` 复刻 `app.util.theme/activate-theme`，把
    `resolveTheme(profile.theme, 系统偏好)` 写成 `<html>` 的 class（暗色 = `default`，
    正是 `styles/tokens.css` 里语义色令牌的作用域）。F2 的令牌到这里才真正被切换。
  - 头像：`lib/avatars.ts` 用 canvas 生成首字母头像（仅客户端），对应
    `resolve-profile-photo-url` 在没有存储照片时的回退。
  - 表单：`lib/forms.ts` 补 `select`/`radio`/`textarea` 与 `oneOf` 成员校验
    （`::sm/one-of`），`components/form.tsx` 补 `Select`/`RadioGroup`/`Textarea`。
    `cleanValues` 对 select/radio 保留空串——「Auto (browser)」语言项的值就是 `""`，
    丢掉它等于丢掉一个合法选择。成员校验先于长度校验，与 malli 的报错优先级一致。
- 修掉一个会让标签渲染成裸 key 的缺陷：`settingsNav` 把词条 key 放在 `labelKey` 数据字段
  里、视图再 `tr(item.labelKey)`，而抽取脚本只扫 `tr("...")` 字面量，于是
  `labels.password`、`labels.notifications`、`label.shortcuts` 没进目录，侧边栏直接显示
  key 本身。`scripts/extract-translations.mjs` 增加 `trFieldRe` 扫 `labelKey:`，词条从
  169 条增至 174 条，并加一例「每个 labelKey 都能解析」的回归测试守住它。
- 修掉一个 dev 下头像必坏图的问题：存储后端为 `fs` 时，后端对 `/assets/*` 返回空 204 +
  `x-accel-redirect`（`serve-object-from-fs`），只有 nginx 那个 `internal` 的
  `/internal/assets` location 会把它换成文件，Next rewrite 不认识这个头。
  `next.config.mjs` 把 `/assets` 的反代目标拆成 `PENPOT_ASSETS_ORIGIN`（默认仍等于后端
  源，行为不变），dev 指向 compose 里的 frontend nginx（`http://localhost:9001`）即可拿到
  真字节；生产由既有 nginx 前置，无需设置。
- 测试：vitest 137 例（新增 `lib/settings.test.ts` 覆盖主题解析、语言清单、通知默认值与
  profile 回读、参数映射、password/feedback 错误分类、侧边栏 flag 门控；`lib/forms.test.ts`
  补 select/radio/textarea 校验与 cleanValues 分支）。
- 端到端验证（docker 后端 2.18 + Next dev `:3451`，全程用一次性账号，不动既有资料）：
  - headless Chrome 逐页 dump DOM：六个 settings 路由都渲染出正确的 html title、表单控件、
    侧边栏与身份块；匿名访问 `/` 与 `/settings/profile` 都跳登录页。
  - CDP 驱动 20 项断言：options 的 lang/theme select 回显 profile 存储值；`<html>` 的 class
    随 theme 在 `light`/`default` 间切换；在 UI 里改主题并提交后 `<html>` 与后端同时更新、
    未改动时提交按钮禁用；notifications 三组单选往返一致；profile 的 fullname/email 回显、
    侧边栏标签已翻译；password 三个字段初始为空且提交禁用；feedback 的 type 预选 idea。
  - 头像 13 项断言：无照片时是生成的 data URL 且删除按钮隐藏；经真实 file input 上传
    64×64 PNG 后后端存下 `photo-id`，页面与侧边栏都换成 `assets/by-id/<id>`，`<img>`
    实际解码出 256×256（后端缩略图尺寸），资源 HTTP 200 `image/jpeg`；点删除弹出
    ConfirmDialog，确认后后端清空、界面回退到生成头像、弹窗关闭。
- 有意未做（README 与代码注释均已登记）：
  - shortcuts 仍是 `RouteStub`：它要读 workspace/viewer/dashboard/path 四套快捷键注册表，
    那些随 F5（dashboard）与 F9（workspace）才到位；导航项因 `:custom-shortcuts` 默认开而可见。
  - subscription、integrations 两个路由未建：分别要支付与 access-token/MCP 基础设施，
    `settingsNav` 已按 `:subscriptions`/`:admin-console`/`:access-tokens`/`:mcp` 门控留位。
  - 侧边栏的 release-notes 项与 `profile-section*`（团队切换、评论、版本号、退出菜单）属于
    dashboard store，随 F5 落地；当前只渲染身份块加一个直接退出。
  - 改邮箱与删号弹窗的「多组织」分支（`:admin-console`）未做，本机该 flag 关着。
  - `@penpot/ui` 仍未接线，settings 视图用 `styles/settings.css` 的临时样式。
- 一处与 CLJS 的有意偏差：feedback 的 type 预选 `idea`，CLJS 起始为空——原生 `<select>`
  不额外加一个空 option 就没法显示空白行。
- 验证：`pnpm typecheck`、`pnpm lint`、`pnpm build`（20 个路由全部预渲染）、`pnpm test`
  全部通过。
- 下一步：F5 dashboard 路由组（recent/files/libraries/fonts/members/invitations/webhooks/
  search/deleted），一并接入 `@penpot/ui` 的 menu/modal，补齐 settings 侧边栏缺的团队切换
  与 profile-section，并把 shortcuts 的 dashboard 那一套注册表接上。

### 7.7 阶段 B

计划已批准（见 §7.26），实现尚未开始。执行计划：`backend-rust/PLAN.md`；上下文快照：
`backend-rust/HANDOFF.md`。门禁口径从「不实现」改为「**实现但不接入部署**」。

### 7.8 本轮（2026-10-03，第七批：F5.1 dashboard 外壳与数据基座）

- F5.1 完成：dashboard 外壳与数据基座落地，`/dashboard/*` 十一个路由全部挂在
  `app/dashboard/layout.tsx`（AuthGuard + DashboardProvider + 侧边栏 + 内容槽，对应
  `app.main.ui.cljs/team-container*` 与 `dashboard*`）下。`/dashboard/recent` 从 CLJS
  移植（`projects-section*`/`project-item*`/`header*`）；其余十个路由先建 `RouteStub`
  占位页，按 F5.2–F5.5 逐片替换。
- 数据基座（后端未改动）：`lib/dashboard.ts` 承载无头逻辑——team 解析
  （`?team-id=` → last-team-id → default-team-id → 首个 team）、项目/文件的派生选择
  （`visibleProjects`/`pinnedProjects`/`recentFilesOf`/`defaultProject`/`canEdit`）、
  section↔pathname 映射、`dashboardHref`/`workspaceHref` 构造、`timeAgo`
  （date-fns v4 `formatDistanceToNowStrict` 的 en-US 逐字移植，含 DST 归一化与
  「12 个月折成 1 年」规则）、唯一名生成（`generateUniqueName`/`usedNames`）、
  `fileFeatures`（剥离 `frontend-only-features`）与命令封装；`lib/dashboard-context.tsx`
  的 `DashboardProvider` 复刻 `initialize-team`→`dd/initialize` 链（get-teams → 解析
  teamId → `router.replace` 补全 `?team-id=` → 写 last-team-id → get-projects +
  get-team-recent-files），对外暴露 `useDashboard()`。
- 视图：`components/dashboard-sidebar.tsx`（搜索 500ms 防抖、projects/drafts、sources、
  pinned 项目带取消置顶）与 `components/dashboard-profile-menu.tsx`（`profile-section*`
  移植：账户、help/community 子菜单、about+版本号、退出；F4 遗留项到此补齐）。
- 命令链路（后端未改动）：`get-teams`、`get-team`、`get-projects`、
  `get-team-recent-files`、`get-project-files`、`create-project`、`rename-project`、
  `update-project-pin`、`delete-project`、`create-file`、`search-files`。
- 修掉一个会让整个 dashboard 空白的缺陷：后端把**所有 vector 应答**包成 Transit
  `~#list` 标签，而 `lib/transit.ts` 只登记了 set/ordered-* 处理器、没有 `list`，于是
  `get-teams`/`get-projects` 解出来不是 JS 数组（`Array.isArray` 为假 → teams=[] →
  provider 判定无团队）。补上 `list` 处理器（→ 数组），与其它集合归一化一致。这是 F5
  第一条 list 型命令才暴露的根因。
- `update-project-pin` 实测应答 204 空体（不是项目行），命令封装相应改成
  `Promise<void>`，调用方一律 re-fetch 项目列表。
- `create-file` 的 `features` 必须是团队启用集减去 `frontend-only-features`：后端
  `check-client-features!` 会拒绝声明不足的客户端（实测少声明报
  `feature-not-supported`）。`fileFeatures(team)` 供这个集合，实测带它 create-file 200
  且返回体含 `data.pages`（`firstPageId` 据此导航到 workspace 首页）。
- 样式：`styles/dashboard.css`（`dashboard.scss`/`sidebar.scss`/`projects.scss` 与 grid
  度量的移植），全部作用域在 `.pp-dashboard-main`/`.pp-dashboard-sidebar` 下，避免与
  settings 的 `.pp-dashboard` 外壳冲突；`app/globals.css` 增加 `@import`。
- settings 侧边栏「返回 dashboard」链接补上 `?team-id=`（F4 遗留项）：挂载后从
  last-team-id（或 profile 默认团队）读取，因为 localStorage 在 SSR 阶段不可读。
- 测试：vitest 164 例（新增 `lib/dashboard.test.ts` 27 例，覆盖 team 解析优先级、项目
  选择、权限/section 派生、href 构造、`projectsTitleName`、`timeAgo` 各时间桶与未来/
  ISO/无效值、唯一名生成、`fileFeatures` 剥离）。
- 端到端验证（docker 后端 + Next dev `:3451`，全程一次性账号 `f4-shell-check@…`，不动既有
  资料；验证后软删本轮造的项目）：headless Chrome/CDP 驱动 18 项断言——外壳解析出团队并把
  `?team-id=` 写回 URL、侧边栏团队名与分区标签、recent 的 h1（默认团队 = Personal
  Projects）与 document title、项目行含 Drafts、文件卡带 `Last modified … ago` 标题；
  新建项目按钮追加一行「New Project N」；置顶/取消置顶切换侧边栏 pinned 列表；新建文件
  导航到 `/workspace?file-id&page-id`；侧边栏搜索防抖跳 `/dashboard/search` 且保留
  team-id；`/dashboard/files` 占位页在外壳内渲染且 drafts 链接高亮；profile 下拉列出五个
  移植项、「你的账户」跳 `/settings/profile` 且返回链接带 team-id。
- 有意留到后续切片（代码注释与 README 均登记）：完整 `grid.cljs`（media-worker 缩略图、
  多选、右键菜单、拖拽、layout 切换、inline 重命名）→ F5.2，所以文件卡暂是点击即导航的
  普通链接；team hero（邀请成员）→ F5.5；templates 分区 → F5.6；dashboard 快捷键注册表 →
  F5.6；organization/team 切换、subscription/nitrate、comments、插件注册、`subscribe-team`
  实时刷新 → F5.7。`@penpot/ui` 仍未接线，menu/dropdown 用外壳临时样式。
- 与 CLJS 的有意偏差：`create-project` 不进入 inline 重命名（F5.2 才有），保留生成的唯一名；
  `create-file` 的唯一名只在团队 recent files 内计算（后端不强制文件名唯一）；项目行在
  `count>0` 但文件尚未取回时显示 `labels.loading`（CLJS 用专门的 loading 占位）。
- 验证：`pnpm translations`（209 词条）、`pnpm typecheck`、`pnpm lint`（无警告）、
  `pnpm build`（30 个路由全部预渲染，含 11 个 dashboard）、`pnpm test` 全部通过。
- 下一步：F5.2 完整网格（`grid.cljs`：缩略图、多选、右键菜单、重命名/复制/移动/删除、
  layout 切换、inline 编辑）与 `/dashboard/files`。

### 7.9 本轮（2026-10-03，第八批：F5.2 完整网格与 /dashboard/files）

- F5.2 完成：`grid.cljs` 与周边逐件移植。`/dashboard/files` 从占位升级为完整
  `files-section*`（逐项目取 `get-project-files`、按 modified-at 倒序、标题双击 inline
  重命名、新建文件、置顶、项目菜单）；`/dashboard/recent` 升级为完整 `project-item*`
  （layout 切换、项目标题 inline 重命名、`create-project` 进入重命名态、show-all-files、
  LineGrid 跨项目行拖拽移动文件）。
- 组件：`dashboard-grid.tsx`（GridItem 卡片/列表两形态、选中描边、右键与「…」菜单锚点、
  dragstart `penpot/files`、LineGrid 行内 drop、加载/空占位）、`dashboard-menu.tsx`
  （portal 弹出菜单：点/矩形锚点、drilldown 子菜单、视口夹取、外点/Esc/滚动关闭）、
  `file-menu.tsx`（`useFileActions`：重命名、复制（"(copy)" 后缀唯一名）、删除（共享库
  二次确认）、移动（drilldown 列 `get-all-projects`，跨团队共享库先警告）、发布/取消发布
  共享库）、`project-menu.tsx`（复制/移动/删除/置顶/重命名）、`inline-edition.tsx`、
  `layout-toggle.tsx`、`delete-shared-dialog.tsx`、`check-updates.tsx`（最新/有新版/无法
  检查三弹窗）、`modal.tsx` 的 ConfirmDialog 增加 `hideCancel`。
- 无头逻辑：`lib/dashboard.ts` 增加选择集（`toggleFileSelect`，跨项目不合并）、
  `computeGridLayout`（`use-dynamic-grid-item-width` 的度量数学）、`resolveMediaUri`、
  layout 持久化（`penpot-user:app.main.ui.dashboard.layout-toggle/dashboard-layout`，
  写 transit keyword 与 CLJS 互通）、`groupProjectsByTeam`、`copySuffixFn`，及命令封装
  `rename-file`/`delete-file`/`duplicate-file`/`set-file-shared`/`move-files`（数组转
  transit set）/`get-all-projects`/`duplicate-project`/`move-project`/`get-file-summary`/
  `get-library-file-references`；`lib/check-updates.ts`（`check_updates.cljs` 的无头移植，
  fetcher 可注入）；`lib/transit.ts` 增加 `set()` 写入器；`lib/dashboard-context.tsx`
  增加选择与 `editingFileId`；`app/dashboard/layout.tsx` 增加全局 Enter（打开唯一选中
  文件）与内容区点击清空选择；`lib/dom.ts` 的 useDocumentTitle 跳过空串。
- 修掉三个缺陷（均由本轮 CDP 端到端断言暴露）：① 三处菜单锚点在 `setState` 函数式
  更新器里读 `event.currentTarget`——React 在更新器执行前已将其置空，「…」按钮点击抛
  TypeError、菜单永远打不开（改为同步先读元素）；② `LineGrid` 的加载/空分支缺
  `line-grid-<id>` testid，drop 目标不可定位（补齐，与其它分支一致）；③ `lib/config.ts`
  用动态 `process.env[name]` 读环境变量——Next 只内联**静态书写**的
  `process.env.NEXT_PUBLIC_*`，浏览器包里所有 NEXT_PUBLIC 值一直静默落到默认（版本行与
  check-for-updates 入口因此不显示）；补静态引用表 `publicEnv`，服务端仍回退动态读取。
- 与 CLJS 的有意偏差（代码注释均登记）：缩略图只经 `resolve-media` 展示既有 media
  （`thumbnail-id`），media-worker 客户端生成随 workspace 移到 F9 规模；binfile 导出/
  导入（下载、多选导出、导入卡、OS 文件拖入）→ F5.6，当前吞掉 OS drop 防止导航；
  `can-restore`（deleted 视图）与 `grid-item-library*` 摘要卡 → F5.3；拖拽计数元素省略
  （用浏览器默认拖影）；`use-visible` 的 IntersectionObserver 用原生 `loading="lazy"`
  替代；drafts 行无菜单（CLJS 该菜单只剩被推迟的导入项）；遥测与 set-file-shared 后的
  第二次 get-file-summary 刷新省略。核实 `dashboard.copy-suffix` 官方英文即 "(copy)"
  （en.po），复制命名与 CLJS 一致；原规划 F5.2 行的「设为封面」无对应 CLJS 功能，已从
  第 4 节删除。
- 测试：vitest 186 例（新增 22 例：选择集、`computeGridLayout`（1400px → 242px 缩略
  宽）、`copySuffixFn`、`groupProjectsByTeam`、`resolveMediaUri`、`parseDashboardLayout`；
  `lib/check-updates.test.ts` 12 例：版本比较、CHANGES.md 解析、highlights 截断、inline
  markdown 降级）。其中非 http 链接降级断言按 CLJS 实况修正：前缀与原始匹配拆成两个
  `:text` 片段，不合并成一段。
- 端到端验证（docker 后端 + Next dev `:3451`，一次性账号 `f4-shell-check@…`，验证后
  软删本轮数据）：headless Chrome/CDP 35 项断言全过——files 页渲染取回的文件、列表/
  网格切换写入 localStorage 并跨刷新生效、点选/shift 多选/点空白清空、「…」菜单六项
  齐全、inline 重命名（文件与项目标题）落库、复制得 "(copy)"、发布共享库（badge +
  is-shared）与取消发布、移动 drilldown 迁移后跳转目标项目、删除确认弹窗、recent 跨
  项目行拖拽出成功 toast 且落库、profile 菜单版本行与 check-for-updates（拉真实
  CHANGES.md，弹「有新版本」弹窗）。
- 环境备注：`NEXT_PUBLIC_PENPOT_VERSION` 在 dev/build 进程启动时设置才生效（Next 编译
  期内联）；本轮验证以 `2.11.0` 运行。
- 验证：`pnpm translations`（272 词条）、`pnpm typecheck`、`pnpm lint`（无警告）、
  `pnpm build`（30 路由全部预渲染）、`pnpm test`（186 例）全部通过。
- 下一步：F5.3——`/dashboard/libraries`、`/dashboard/deleted`（含 SSE 批量恢复/删除
  进度）与 `/dashboard/search`。

### 7.10 本轮（2026-10-03，第九批：F5.3 libraries / deleted / search）

- F5.3 完成：三个路由从 `RouteStub` 升级为完整页面。`/dashboard/search`
  （`search-page*`：type-something / searching-for / no-matches 三态占位 + 结果网格，
  不传 `can-edit`，菜单只剩「在新标签打开」，卡片不可拖）；`/dashboard/libraries`
  （`libraries-page*`：`get-team-shared-files` 按 team 过滤 + modified-at 倒序，卡片换成
  `grid-item-library*` 摘要卡，无 layout 切换）；`/dashboard/deleted`（`deleted-section*`：
  Recent/Deleted 页签、保留期提示、Restore All / Clear trash、逐项目行、项目级
  恢复/彻底删除菜单；无编辑权限时重定向到 recent，对齐 `dashboard-content*` 的
  `show-deleted?`）。`/dashboard/recent` 补上同一套页签。
- SSE 传输层（`lib/rpc.ts`）：`parseSseBlocks`（纯函数，按 WHATWG EventStream 规则切块，
  多 `data:` 行拼接、注释行丢弃、keep-alive 跳过）+ `drainSse` + `cmdSse`（POST transit、
  消费 `text/event-stream`：`progress` 走回调、`end` 解出返回值、`error` 抛 `RpcError`；
  非 SSE 响应回落到 transit 解码）。对应 repo.cljs 的 `::sse/*` 分支；CLJS 依赖
  `eventsource-parser`，外壳不引第三方包。
- 进度组件：`lib/progress.ts`（`initialize-progress`/`update-progress`/
  `toggle-progress-visibility`/`clear-progress` 与 280px 进度条数学的无头移植）+
  `components/progress-notification.tsx`（context + svg 进度条，healthy 用
  `--color-accent-primary`、slow 用 `--color-accent-warning`），挂在
  `app/dashboard/layout.tsx` 的内容区（`position: relative` 与 CLJS 的绝对定位一致）。
- 网格与菜单扩展：`dashboard-grid.tsx` 增加 `LibraryCard`（三段资产摘要、`(...)` 溢出项、
  颜色样本圆点、typography 样本）、`canRestore`（缩略图 `is-deleted`、卡片不导航、日期换成
  `will-be-deleted-at`）、`origin`（libraries/search 各自裁剪菜单）与库视图的
  `pp-library-item`；`file-menu.tsx` 增加 `bulk` 流（restore / delete-forever 两个确认
  弹窗）与 `canRestore` 短路分支（回收站里只有这两项）；新增 `components/deleted-tabs.tsx`。
- 无头逻辑（`lib/dashboard.ts`）：`get-team-deleted-files`/`get-team-shared-files` 封装、
  `visibleDeletedFiles`（丢弃 deadline 已过的行，对齐 `deleted-files-fetched`）、
  `deletedFilesOf`/`deletedProjectsFor`、`subscriptionType`/`deletionDays`、
  `colorSampleValue`、`restoreDeletedTeamFiles`/`permanentlyDeleteTeamFiles`（ids 转
  transit set、progress 回调），`computeGridLayout` 支持自定义最小宽（libraries 用 350）。
- 与 CLJS 的有意偏差（代码注释均登记）：组件样本的 `component-svg` 降级为占位方块
  （要 F9 的渲染栈）；typography 样本只套 font-family/weight/style，团队自定义字体加载
  推到 F5.4；nitrate 的 90 天分支推到 F5.7（订阅切片）；遥测事件省略；`dd/restore-files`
  结尾的两次 `fetch-projects` 去重为一次；进度组件的 `:error` 分支（含重试按钮）属资产
  导出流，推到 F5.6；进度条颜色用主题令牌而非 `clr/new-primary`（浅色主题下 CLJS 的
  `#fe4811` 与令牌 `#fe9c07` 有别）；页签用 `<button>` 而非 `div`（快捷键注册表 F5.6 才到，
  先保证键盘可达）。
- 后端上游竞态（本轮端到端暴露，非外壳缺陷）：`delete-file`/`delete-project` 除写库外还投递
  `:delete-object` 任务，任务几秒后按当时算好的删除时刻**重写** `file.deleted_at`
  （`backend/src/app/tasks/delete_object.clj`），期间发生的恢复会被覆盖，文件重新出现在
  回收站（`is-shared` 也被一并置回 false）。CLJS 同样存在此洞；按门禁本轮不改后端，只在
  `lib/dashboard.ts` 注释登记，端到端脚本在软删后等任务队列排空再操作 UI。
- 测试：vitest 219 例（新增 33 例：`parseSseBlocks` 的分块/多 data 行/注释/keep-alive、
  进度状态机与 280px 数学、`visibleDeletedFiles`/`deletedFilesOf`/`deletedProjectsFor`/
  `subscriptionType`/`deletionDays`/`colorSampleValue`/`computeGridLayout(350)`）。
- 端到端验证（docker 后端 + Next dev `:3450`，一次性账号 `f4-shell-check@…`，脚本开头清空
  回收站脏数据、结尾清理本轮数据）：headless Chrome/CDP **56 项断言全过**——search 三态
  占位、输入即路由到结果网格、结果菜单只有「在新标签打开」、清空回到占位；libraries 只列
  已发布文件、摘要卡三段 `(0)`、库视图不显示共享 badge、无 layout 切换、菜单保留
  rename/duplicate/unpublish 而去掉 move/delete；deleted 页签选中态、7 天保留期文案、
  Restore All / Clear trash、单文件恢复（进度组件 + toast + RPC 复核）、项目级恢复
  （`project.deleted_at` 清空、文件回队）与项目级彻底删除（文件离开可见回收站、渲染空态）、
  Recent↔Deleted 页签互跳并保住 `team-id`。
- 验证：`pnpm translations`（323 词条，+51）、`pnpm typecheck`、`pnpm lint`（无警告）、
  `pnpm build`（30 路由全部预渲染；`/dashboard/deleted` 3.63kB、`/dashboard/libraries`
  825B、`/dashboard/search` 1.01kB）、`pnpm test`（219 例）全部通过。
- 下一步：F5.4——`/dashboard/fonts` 与 `/dashboard/fonts/providers`（自定义字体上传、
  字体族与变体、`team-font-variant` 资产），顺带补回 F5.3 推迟的 typography 样本字体加载。

### 7.11 本轮（2026-10-09，第十批：F5.4 自定义字体）

- F5.4 完成：`/dashboard/fonts` 从 `RouteStub` 升级为完整 `fonts-page*`（上传队列 +
  已安装字体表）；`/dashboard/fonts/providers` 与 CLJS 的 `font-providers-page*` 一致，
  只有页头加占位说明。
- 无头逻辑（`lib/fonts.ts`，652 行，`app.main.data.fonts` 的移植）：mtype 由前 4 字节
  签名判定（OTTO/0x00010000/wOFF/wOF2 → font/otf|ttf|woff|woff2）；TTF/OTF/WOFF 经
  `opentype.js` 读 preferredFamily/preferredSubfamily 与 hhea/os2 垂直度量（两表不一致
  即 `height-warning`），WOFF2 不可解析回退文件名去 token（`familyFromFilename` +
  `parseFontWeight`/`parseFontStyle`）；`validFontFamily` 拦非法族名。上传队列：
  `processUpload`（单趟读取 + 逐文件错误收集）→ `joinUploadedFonts`（同
  family/weight/style 合并 mtype）→ `mergeAndGroupFonts`（与已安装字体同族时复用其
  font-id）→ `uploadFontVariant`（10 MiB 分块、2 并发、`create-font-variant`）。
  @font-face 注册表：`registerCustomFonts`/`customFontCss`/`ensureLoaded`
  （`custom-<font-id>` 键、`font-display: block`、媒体 URI 经 `resolveMediaUri`，
  注入单个 `<style id>` 并按 loadedFontIds 缓存）；命令封装 `get-font-variants`、
  `update-font`、`delete-font`、`delete-font-variant`、`download-font`、
  `download-font-family`。
- 分块上传层（`lib/uploads.ts`，`app.main.data.uploads` 的移植）：`chunkRanges` 切片表 +
  `uploadBlobChunked`（`create-upload-session` → 双并发 `upload-chunk` → 返回 session
  id，第三步留给调用方）；`cmdUpload` 增加 `[Blob, filename]` 元组支持（对应 CLJS 的
  `(list chunk "chunk-N")`），分片以命名文件部件发送。
- 视图：`components/fonts-page.tsx`（794 行）——上传队列（文件选择、family 输入
  校验、逐行上传与 upload-all 串行、dismiss、最短 2000ms 的 “Uploading…”、bad-font
  toast 单/复数分支）与已安装字体表（按 family 分组、不区分大小写的搜索、inline
  重命名、删除字体/变体的 ConfirmDialog、下载单变体/整族）；`lib/dashboard-context.tsx`
  增加 fonts 切片（`fonts`/`refreshFonts`；`loadFonts` = `get-font-variants` +
  `registerCustomFonts`，切换团队时重置）；`components/dashboard-grid.tsx` 的 LibraryCard
  补 typography 样本字体加载（F5.3 推迟项；deps `[file, fonts]`，字体到达后重跑）；
  `lib/dom.ts` 增加 `triggerDownload`；`components/tr.tsx` + `lib/i18n.ts` 支持
  `**bold**` 段（hero/warning 文案用）；新增依赖 `opentype.js@^2.0.0` 与
  `types/opentype.js.d.ts` 垫片。
- 样式：`styles/dashboard.css` 追加 fonts 块（+340 行，fonts.scss 的移植，全部作用域在
  `.pp-dashboard-fonts` 下）。
- 修掉三个上传错误路径缺陷（CLJS 原样存在，代码注释均登记）：① 单行上传失败不清理
  `:uploading`，按钮永久卡在 “Uploading…”——外壳失败后清 uploading 且保留行可重试；
  ② `on-upload-all` 失败的 `[id nil]` 分支 dissoc 掉行，用户无法重试——外壳保留行；
  ③ `disable-upload-all?` 的 `(some bad-font-family-tmp? fonts)` 遍历 MapEntry，
  `contains? :font-family-tmp` 恒 false，按钮从不禁用——外壳改为检查 values。
- 与 CLJS 的有意偏差（代码注释均登记）：`update-font`/`delete-font`/
  `delete-font-variant` 成功后 refetch，不用乐观更新；上传成功后也 refetch
  （CLJS `add-font` 只 patch store，不重注册 @font-face 注册表）；bad-font toast 在整批
  解析完成后发（CLJS 从第二个订阅里边读边发）；文件选择器是隐藏 `<input type="file">`
  （同 CLJS file-uploader 的等价物），搜索框受控。
- 测试：vitest 262 例（+43）：`lib/fonts.test.ts` 33 例（mtype 四签名、weight/style/
  family 解析与文件名回退、同族合并/分组/重命名、processUpload 错误与高度告警、
  @font-face 模板、ensureLoaded no-op）、`lib/uploads.test.ts` 6 例（切片数学、fetch stub
  的会话链、命名分片与截尾、空 blob 跳过）、`lib/rpc.test.ts` +2（cmdUpload 元组/裸
  Blob/丢弃 undefined）、`lib/i18n.test.ts` +2（`**bold**` 段）。
- 验证：`pnpm translations`（353 词条，+30）、`pnpm typecheck`、`pnpm lint`（无警告）、
  `pnpm test`（262 例）、`pnpm build`（30 路由全部预渲染；`/dashboard/fonts` 与
  `/dashboard/fonts/providers` 各 182 B、First Load 216 kB）全部通过。
- 浏览器端到端断言本轮未跑（本机没有 docker，后端栈起不来）：字体上传/重命名/删除/
  下载与 @font-face 注入的交互走查留待在可用环境补做。
- 下一步：F5.5 团队管理——`/dashboard/settings`、`/dashboard/members`、
  `/dashboard/invitations`、`/dashboard/webhooks`（含 change-owner 与 team-form）。

### 7.12 本轮（2026-10-09，第十一批：F5.5 团队管理）

- F5.5 完成：四个路由从 `RouteStub` 升级为完整页面。`/dashboard/members`
  （`team-members-page*`：成员表按 owner→admin→editor→viewer 排序，角色下拉与移出
  成员，三种离开流程（普通离开、转移后离开、离开即关闭）与确认弹窗）；
  `/dashboard/invitations`（`invitation-section*`：按角色/状态排序的表、行勾选与选中
  工具栏、角色变更、复制邀请链接、重发（`resend: true` 的单次 create）与删除确认）；
  `/dashboard/webhooks`（`webhooks-page*`：空态 hero、列表（末次投递与错误摘要）、
  新建/编辑弹窗、删除确认、无权限行的操作区占位）；`/dashboard/settings`
  （`team-settings-page*`：团队照片上传（owner/admin）、资料块、owner 行、成员/项目
  计数）。
- 无头逻辑（`lib/team.ts`，691 行，`app.main.data.team` 与 `ui/dashboard/team.cljs`
  派生逻辑的移植）：成员/邀请/webhook/统计的行形状；角色判定（`memberRole` 与
  `can-change-member-role`/`can-leave-from-menu`/`can-remove-from-menu`/
  `can-edit-webhook` 谓词）；`canSendInvitations`（admin-console 组织分支与
  `profileId` 契约留给 F5.7，flag 关时走团队 flags 回退）；`orderedMembers`；
  邀请排序状态机（`nextSortState`/`sortedInvitations`/`selectedInvitations`/
  `invitationStatus`/`invitationUrl`）；webhook 错误摘要（`extractStatus`/
  `translateErrorHint`/`webhookLastDeliveryText`）；team-hero 存储
  （`read/writeTeamHeroVisible`，键 `show-team-hero` 与 CLJS 互通）；
  `globalEnabledFeatures`（create-team 的 features 集）；`refreshTeamPermissions`
  （`with-refreshed-team` 的移植）；`teamFormErrorMessage`。命令封装：
  `get-team-members`、`update-team-member-role`、`delete-team-member`、`leave-team`、
  `delete-team`、`create-team`、`update-team`、`update-team-photo`、
  `get-team-invitations`、`create-team-invitations`、`update-team-invitation-role`、
  `delete-team-invitation`、`get-team-invitation-token`、`get-webhooks`、
  `create-webhook`、`update-webhook`、`delete-webhook`、`get-team-stats`。
- 组件：`team-header.tsx`（页头 + 四个页签，按 flag 与权限裁剪）、`team-invite.tsx`
  （invite-members 弹窗：邮箱 chips 输入（成员已在队的警示）、`:repeated-invitation`
  横幅、五种 no-permission 弹窗；`useInviteMembers` 供页头/hero/空表复用）、
  `team-form-modal.tsx`（新建/改名，F5.7 团队切换器复用）、
  `leave-and-reassign-modal.tsx`（change-owner：挑选提升者）、
  `webhook-modal.tsx`（新建/编辑）、`team-hero.tsx`（recent 页横幅）、
  `member-avatar.tsx`（照片或生成头像）。
- recent 页补口：挂 `TeamHero`，可见性 = 存储标志（mount 时读，SSR 安全）∧
  可邀请 ∧ 非默认团队；关闭写存储；容器加 `pp-with-team-hero`。
  `lib/dashboard-context.tsx` 增加团队切片（members/invitations/webhooks/stats
  与 `refresh*`，切换团队时重置；`fetch-members` 的 `:not-found` 视为空列表）。
- 样式：`styles/dashboard.css` 追加 team 块（+617 行，`team.scss`/`team_form.scss`/
  `change_owner.scss` 与 `projects.scss` 的 team-hero 段移植）；容器覆盖统一用
  双类（`.pp-dashboard-container.pp-dashboard-team-*`）压过 `settings.css` 的
  同名单类，不依赖加载顺序；类名经差集审计清零（模板字符串拼出的假前缀除外）。
- 与 CLJS 的有意偏差（代码注释均登记）：admin-console 组织分支
  （`check-organization-members`、`all-organization-members-in-team`、组织名提示）、
  members-cta 订阅横幅、settings 的组织块/订阅块 → F5.7；角色/操作下拉用
  `DashboardMenu` 而非 ds dropdown（全站约定）；邀请成功的 attach 弹窗省略
  （只留 tick 与 toast）；删邀请逐条 await 后统一刷新（CLJS 逐条刷新）；members
  页的「转移后离开」把成员快照传给弹窗（modal host 在 dashboard provider 之外）；
  team-hero 的 `dont-show-team-up-hero` 遥测省略；离开/删除失败走
  `errors.generic`。
- 测试：vitest 305 例（+43）：`lib/team.test.ts`——canSendInvitations、角色与菜单
  谓词矩阵、`orderedMembers`、邀请排序与勾选、webhook 状态/末次投递/URL、hero
  存储往返、命令封装参数、team-form 文案、`globalEnabledFeatures`、
  `refreshTeamPermissions`。顺带清掉两处 lint 警告（`team-invite.tsx` 未用 import；
  `canSendInvitations` 的 `profileId` 形参加注释说明契约）。
- 验证：`pnpm translations`（470 词条，+117）、`pnpm typecheck`、`pnpm lint`
  （无警告）、`pnpm test`（305 例）、`pnpm build`（30 路由全部预渲染；
  `/dashboard/members` 4.19kB、`/dashboard/invitations` 3.77kB、
  `/dashboard/webhooks` 3.57kB、`/dashboard/settings` 1.93kB、
  `/dashboard/recent` 5.73kB）全部通过。
- 浏览器端到端断言本轮未跑（本机没有 docker，后端栈起不来，同 7.11）：成员/
  邀请/webhook/团队设置与 team-hero 的交互走查留待在可用环境补做。
- 下一步：F5.6——templates 分区、binfile 导入/导出与 dashboard 快捷键注册表
  （补齐 settings/shortcuts 占位）。
- F5.5 收尾（同日补记）：CLJS 的团队管理入口是 organization-team-switch 关闭
  控件右侧的「…」按钮（`aria-label` 即 "team management"），shell 把整个切换
  控件推到 F5.7 时连入口一并搁置，四个团队页在页面上无路进入（用户报「团队管理
  的入口在哪里」）。补口：新 `components/team-options-menu.tsx`
  （`TeamOptionsButton`：侧边栏团队名旁「…」按钮 + `options-dropdown*` 的非
  组织项——成员/邀请/webhook（flag）/设置/重命名/离开/删除；默认团队不显示，
  同 CLJS `show-team-options-button?`）；新 `components/team-leave-flows.tsx`
  （`useTeamLeaveFlows`：members 页的三种离开流程抽为共享 hook 两边复用；新增
  `onDeleteTeam` 为 `check-and-delete-team` 移植——fetch 最新团队行判定
  `permissions.is-owner`，通过弹删除确认、否则 no-permission 弹窗，组织分支留
  F5.7）；members 页改引 hook（-128 行）；侧边栏头部改横向布局 + 新增
  `.pp-sidebar-team-info`（+9 行 CSS）；补 4 个词条（`labels.team-management`、
  `modals.delete-team-confirm.*`）。验证：lint/tsc 无警告、vitest 305 例、build
  30 路由全过（构建前先停 dev、清 `.next`，后重启 dev 并审计资源 9/9 200）。
  F5.7 剩：组织列、切换器控件本体与 leave-organization。

### 7.13 本轮（2026-10-10，第十二批：F5.6 templates / binfile / 快捷键注册表）

- F5.6 完成：三块收口（file flows 随 `4c56076fd2` 落地、快捷键注册表随后六个提交）。
  导出：`/dashboard/files` 文件菜单进入导出弹窗——无共享库的选中项开弹窗即导出，有
  则先选四种类型（include/merge/detach libraries、link-later 受 `export-link-later`
  flag 门控）；SSE `export-binfile` 的 end 载荷即下载 URI（一小时有效）。导入：项目
  菜单、网格 OS 拖入与空项目卡三入口 → 弹窗按 analyze → 勾选 → 导入 → 库链接解析
  状态机推进（v3 zip 按 manifest.files 展开、v1 单条目；模板克隆走同一弹窗）。
  templates 分区：recent/files 页底部可折叠抽屉（内建模板卡 + 库与模板链接卡），
  折叠标志存 `penpot-global` 与 CLJS 互通。
- 无头逻辑（file flows）：`lib/binfile.ts`（547 行：导出类型集与 SSE 封装、ZIP
  v1/v3 嗅探与条目分析、逐文件导入管线、`clone-template`/`get-builtin-templates`、
  `link-file-to-library`、导入错误消息解析）；`lib/templates.ts`（折叠标志读写、
  缩略图 URL、可见模板集）；`lib/dom.ts` 增 `triggerDownloadUri`/`normalizeWheel`/
  `pickFiles`。
- 快捷键注册表：`lib/shortcuts.ts`（622 行：cMod/aMod/metaLabel 显示助手、Mousetrap
  keydown 归一化与序列匹配（只发最长匹配、未匹配 keydown 重置 pending、未完成序列
  1 秒超时）、自定义覆盖变换与冲突查找、`customShortcutsWire`（profile props 双级
  transit 关键字键；`lib/transit.ts` 增 `keywordMap`））；`lib/dashboard-shortcuts.ts`
  （171 行：五个定义 toggle-theme/go-to-drafts/go-to-libs/go-to-search/
  create-new-project 与页面 set 组合、base 集仅 toggle-theme）；
  `lib/dashboard-shortcuts-runtime.ts`（109 行：`dashboardSetForPath`——/dashboard/
  recent→projects、files/libraries→drafts-libraries、其余 dashboard→shell、/settings→
  base；绑定与 dispatch）；`lib/shortcuts-page.ts`（569 行：树构建与翻译排序、剪枝
  过滤、三页签行过滤、导入校验与 diff/merge、恢复部件抽取、导出文件名）。
- 组件与页面：`shortcut-keys.tsx`（键帽）、`shortcut-row.tsx`（只读/可编辑行 + 录制
  流）、`restore-shortcuts-modal.tsx`、`import-shortcuts-diff-modal.tsx`、
  `dashboard-shortcuts-context.tsx`（Provider 以 ref 保最新 customs，profile 往返
  期间两次连续编辑不丢第一个）；settings/shortcuts 页面（三页签、搜索 + 恢复全部、
  可折叠 dashboard 树、导入/导出 footer）；dashboard 与 settings 布局挂 Provider
  （`dashboardSetForPath` 解析 `/settings`→base）、recent 页注册 create-project
  handler（"+" 快捷键，canEdit 门控）。样式：`styles/settings.css` 追加快捷键块
  （+435 行，pp-shortcuts-* 全套）、`styles/dashboard.css` 追加 templates 与
  导入/导出块。
- 与 CLJS 的有意偏差（代码注释均登记）：file flows 侧——`export-binfile` 不带
  `:version 3`（2.12 起 schema 已删）、worker 的 200ms 节流与对象 URI 生命周期
  省略（直接读 File）、worker 池换成逐文件顺序 analyze、legacy-zip 的改名路径与
  `:libraries` 渲染未移植（该格式已不存在）、zip 无 manifest 用一条 plain Error
  文案、模板卡 Enter 绑在可聚焦容器（CLJS 绑在不可聚焦的内层 `<a>`）、模板 fetch
  每挂载一次（ref 防 StrictMode 双效应）、导入/导出失败在弹窗行内呈现（共享进度
  组件的 `:error` 分支未动）。快捷键侧——tab strip 为页面本地控件、导入/导出是
  两个按钮（CLJS 为 dropdown）、expand-all 效果不再把手动收起弹回、footer 在树后
  （CLJS fixed 到视口）、折叠体条件渲染（CLJS 用 hidden）、默认展开 dashboard
  （CLJS 默认 workspace，shell 树中不存在）、录制监听用目标节点原生 keydown、
  录制命令以 null 判定（"" 走禁用流）、行内通知自绘、tooltip 用 title 属性、
  "+" 亦接受 Shift+=（US 主排）、导入校验对 workspace/viewer 上下文只查形状
  （注册表未迁移）、导出序列化用 plain JSON.stringify（keywordMap 不可 JSON
  序列化）。
- 测试：vitest 485 例（较 F5.5 的 305 增 180）：`lib/binfile.test.ts`、
  `lib/templates.test.ts`、`lib/shortcuts.test.ts`（序列匹配/覆盖/冲突）、
  `lib/dashboard-shortcuts.test.ts`、`lib/dashboard-shortcuts-runtime.test.ts`、
  `lib/shortcuts-page.test.ts`。
- 验证：`pnpm translations`（579/579 全解析）、`pnpm typecheck`、`pnpm lint`
  （无警告）、`pnpm test`（485 例）、`pnpm build`（30 路由全部预渲染；
  `/settings/shortcuts` 7.73kB/229kB、`/dashboard/recent` 3.18kB/250kB）全部通过；
  dev 重启后 `/`、`/settings/shortcuts`、`/dashboard/recent`、`/dashboard/files`
  审计 200。
- 浏览器端到端断言本轮未跑（本机没有 docker，后端栈起不来，同 7.11/7.12）：导出/
  导入/模板克隆与快捷键录制/导入/恢复的交互走查留待在可用环境补做。
- 下一步：F5.7——organization/team switch、subscription/nitrate、comments、插件
  注册、WebSocket `subscribe-team` 实时刷新（依赖 F8）。

### 7.14 本轮（2026-10-10，第十三批：F5.7 organization/team switch 与 subscription/nitrate）

- F5.7 两片完成（13 个提交，`38902899c6`–`7dabf4884c`）。F5.7 剩 comments、插件注册与
  `subscribe-team` 实时刷新。
- organization/team switch：无头模块 `lib/org-switch.ts`（381 行：组织列表与切换状态机）
  与 `lib/nitrate.ts`（nitrate 域命令与许可判定）；`components/org-team-switch.tsx`
  （961 行：两级组织/团队下拉、门控的组织行）替换侧边栏占位并重构
  `team-options-menu.tsx`；leave flows 补全——`org-leave-flows.tsx`、
  `leave-and-reassign-org-modal.tsx`（离开/转让两条路径）与 `team-leave-flows.tsx`
  扩展；侧边栏接线与 `styles/dashboard.css`（+447 行）。翻译随 `2ea0a8f187`。
- subscription/nitrate：无头模块 `lib/subscription.ts`（plan-type、侧边栏/members 两种
  横幅谓词、坐席数学、nitrate 许可读取、deletion-days 条件、账号龄与日期格式）；
  `lib/nitrate.ts` 扩展（checkout 链接、connectivity、激活码、billing 上下文）；弹窗
  五件套 `components/subscription-dialogs.tsx`（管理/成功/nitrate 订阅/联系销售/取消联系
  销售 + popup hook）与 `components/nitrate-modals.tsx`（欢迎/激活码/成功）；
  `components/subscription.tsx`（519 行：侧边栏订阅横幅 + 额外坐席横幅 + 团队 plan 块）；
  `components/subscription-plan-card.tsx` 与 `/settings/subscriptions`
  （`app/settings/subscriptions/page.tsx`，四张计划卡与全部对话框接线）；`lib/config.ts`
  增 `isSaas`（`NEXT_PUBLIC_PENPOT_IS_SAAS`，对应全局 `penpotIsSaas`）；trash 90 天分支
  接线（`deleted/page.tsx` 改用 `deletionDaysFor`，`lib/dashboard.ts` 的旧三分支函数
  删除）。样式：`styles/settings.css` +646 行、`styles/dashboard.css` 追加订阅横幅块。
  翻译随 `7dabf4884c`（742/742 全解析）。
- 与 CLJS 的有意偏差（代码注释均登记）：SPA 外导航一律绝对路径（billing/admin
  console/payments 链接）；订阅页对未知 plan 渲染 null（CLJS case 无 default）；遥测
  省略；`saas?` 由全局注入改为 `NEXT_PUBLIC_PENPOT_IS_SAAS`；弹窗宽度用
  `.pp-modal:has(...)` 选择器（ModalShell 无 className）；`lib/forms` 补 number 字段
  类型（坐席输入）；弹窗按钮统一进 ModalShell footer（CLJS 在内容区）。
- 测试：vitest 585 例（较 F5.6 的 485 增 100），新增 `lib/org-switch.test.ts`（408 行）、
  `lib/subscription.test.ts`、`lib/nitrate.test.ts` 扩展等。
- 验证：`pnpm translations`（742/742 全解析）、`pnpm typecheck`、`pnpm lint`（无警告）、
  `pnpm test`（585 例）全部通过；`pnpm build` 未在本轮重跑（构建需先停 dev、清 `.next`），
  新增 `/settings/subscriptions` 路由留待下次构建确认。
- 浏览器端到端断言本轮未跑（本机没有 docker，后端栈起不来）：组织切换/离开流程、订阅页
  四卡与五个对话框的交互走查留待在可用环境补做。
- 下一步：F5.7 收尾——comments、插件注册、WebSocket `subscribe-team` 实时刷新（依赖 F8）。

### 7.15 本轮（2026-10-10，第十四批：F6.1 viewer 数据层与 F6.2 外壳）

- F6 开局：viewer 切成 F6.1–F6.6 六片（数据层 / 外壳 / 导航与缩放交互 / WASM 渲染 /
  interactions / 收尾），前两片完成并入库（5 个提交，`a328743615`–`bb4264bd7a`）。
- F6.1 数据层（`a328743615`）：`lib/viewer.ts`（522 行：feature 门控、bundle 拉取与
  pointer 两趟解析、帧读取与 z-index 排序、分页构建、URL 查询解析、帧选择钳制、
  zoom 数学、`viewerHref` 链接构建）；单测 `lib/viewer.test.ts`（323 行）。随附两个
  传输层缺陷修复：
  - `5492b09cf3`：RPC 的 GET 集合参数改为重复键编码（`?a=1&a=2`），匹配后端读取
    方式；`lib/rpc.ts` 随回归测试 75 行。
  - `64580fbda3`：view-only bundle 的 `fdata` objects-map 需专用 reader 并隔离
    缓存（共享缓存会串数据）；`lib/transit.ts` +35，回归测试 53 行。
  - `996487c87b`：`.gitignore` 忽略 render-wasm 构建产物（F6.4 预置）。
- F6.2 外壳（`bb4264bd7a`）：`app/view/page.tsx`（520 行：bundle 加载状态机、帧
  导航与 URL 双向镜像、fit/fill zoom、全屏、thumbnails 开关、`window.name` 会话
  命名）；`components/viewer-header.tsx`（403 行：Dropdown/ZoomWidget/SitemapZone）、
  `components/viewer-pagination.tsx`、`components/viewer-icons.tsx`（占位图标集）、
  `styles/viewer.css`（894 行，由 CLJS 样式移植）；`app/globals.css` 挂样式；翻译 +11 条。
- 与 CLJS 的有意偏差（代码注释均登记）：viewer 快捷键与滚轮 zoom 未接（F6.3）；
  thumbnails 面板只有开关（F6.3）；viewport 为占位块、bounds 取 selrect（F6.4）；
  not-found 异常页未移植（F6.6）；bundle 按文件缓存一次（CLJS 随 page-id 重拉）；
  viewer 为公开路由不套 AuthGuard（分享链接访问是常态）。
- 测试：vitest 626 例 / 24 文件（较 F5.7 的 585 增 41）；`pnpm typecheck`、`pnpm build`
  通过。
- 下一步：F6.3——thumbnails 面板、viewer 快捷键注册表（13 条）、滚轮 zoom
  （mod+wheel）。

### 7.16 本轮（2026-10-12，第十五批：F6.3 导航与缩放交互、F6.4 WASM 渲染）

- F6.3 导航与缩放交互（`76d13ebf86`）：thumbnails 面板（摘要行与帧计数、展开/
  收起、箭头步进与滚轮、展开网格；点击条目导航并在展开态收起）；viewer 快捷键
  注册表（13 条，经共享 matcher 绑定；select-all/open-inspect/open-comments
  三条不绑，保留原生行为）、mod+wheel zoom 接入交互视口；`viewer.css` +257、
  翻译 +13。
- F6.4 WASM 渲染（route B：复用 `public/js/shared.js` 编译产物，不在 TS 重写
  序列化器）：
  - `lib/render-wasm/`（新目录）：`bridge`（boot globals、shared.js/main.js
    加载、宿主容器补齐、SES 隔离）、`packages`（动态 import 桥）、`interop`
    （`$APP` 键映射与调用 helpers）、`values`（view-only bundle 以原始 transit
    文本交给编译解码器；`lib/rpc.ts` 为此抽出 `cmdRaw`，与 `cmd` 共享 HTTP
    交换）、`sizes`（gsb/get-object-bounds + zoom，含 stroke/阴影/模糊
    padding）、`position-data`（update-page-position-data 等价）、`frame-render`
    （render-to-canvas 等价，见偏差）。
  - `components/viewer-wasm-viewport.tsx`：WASM 帧视口（wasm 就绪探测、渲染
    事件协调、缩略图 offscreen 拆除后按 `wasm/live?` 重初始化、on-render 时跑
    position pass、软 clear-canvas 卸载）；`viewer-thumbnails.tsx` 帧占位块换成
    真实位图（`screenshot-<id>`）；`styles/viewer.css` +30。
  - `app/dev/render-wasm/page.tsx`：诊断页（非产品页），逐字对照编译调用链；
    查询参数同 viewer 路由（file-id/page-id/frame-id/share-id/scale）。
  - `lib/transit.ts`：新增 `penpot/path-data` reader；依赖接线：render-wasm 用到
    的 `@penpot/*` 包以 `link:` 挂 `frontend/` 源码树，`next.config.mjs` 加
    webpack alias 重定向 linked 树内裸导入（draft-js/immutable/tokenscript
    interpreter）。
- 关键偏差与发现（代码注释均登记）：`app.main.render-viewer-wasm` 命名空间被
  Closure ADVANCED 内联为模块私有（运行时实测 `$APP` 上 0 键），
  `render-to-canvas` 无法直接调用；`frame-render.ts` 用公共 api 原语
  （init-canvas-context、initialize-viewport、render-sync-shape 走
  `internal._render_sync_shape`、位图 blit、clear-canvas）重建等价流程，并自
  实现渲染串行队列。其余偏差：`disable-request-render?` 为模块私有不可达
  （接受）；position pass 借 viewport 已载模型（本 bundle 缺 CLJS 用的 per-shape
  serializer 导出）；viewer-snapshot 无需重置。
- 测试：vitest 676 例 / 28 文件（较 7.15 的 626 增 50）；`pnpm typecheck`、lint
  干净；headless Chrome/CDP 端到端 11/11（board 位图 168×264、offscreen 拆除后
  viewport 重初始化并收敛、console 零错误）。
- 下一步：F6.5 interactions（hotspots 命中、flows 菜单、overlay 动画）。

### 7.17 本轮（2026-10-12，第十六批：F6.5 viewer interactions）

- F6.5 六片完成并入库（6 个提交，`a00e36adae`–`dd072bd0bb`）：hotspots 命中、overlay
  开合、flows/interactions 菜单、WAAPI 动画与 show-interactions 高亮全部落地。
- 交互数学（`a00e36adae`）：`lib/viewer-interactions.ts`（649 行：click/mouse-press/
  mouse-enter 与 overlay 的 activate / deactivate、`calculateDelta`/snap-to 对齐、
  overlay 的位置与尺寸语义、prev-screen 的同源 referrer 守卫）与 652 行单测；
  `lib/viewer.ts` 补 flows/auto-frame 助手（+36）。
- hotspot 层（`14cd87bf68`）：`lib/render-wasm/viewer-shapes.ts`（per-shape path-data
  reader 与对象准备，+262）与 `viewer-wasm-viewport.tsx` 的 SVG 命中层——hotspot rect
  是唯一命中目标（pointer-events 恒 all）、pointer 事件经 stop-propagation 后执行
  activate/deactivate，after-delay 交互按定时器触发；page.tsx 接线动作分发（+49）。
- overlay 片（`a811cf8f33`）：blit 管线重构（`viewer-render.ts` 211 行、
  `pass-common.ts` 167 行、`frame-render.ts` 瘦身）；`components/viewer-overlay.tsx`
  （161 行：close-click-outside / background-overlay 遮罩、fixed-source 固定定位）与
  `lib/viewer-overlays.ts`（开合列表 + 56 行单测）。
- 动画（`5a7ea57170`）：`lib/viewer-animations.ts`（379 行：go-to-frame 三关键帧、
  overlay 开合与反向动画、origin viewport 保持至 rewind）与 346 行单测；page.tsx
  接线（+272）。
- 菜单（`52384ee0dd`）：flows 菜单（`pageFlows`/`getFrameFlow`，pick 走 go-to-frame 的
  index 导航）与 interactions 菜单（`interactions-mode` URL 参数，默认 show-on-click）；
  菜单挂载门控（normalizedFileId，对应 CLJS 的 `(when index ...)`）与 pick 的
  stop-propagation；`viewer.css` +75、en.ts +4。
- 高亮与 flash（`dd072bd0bb`）：show-interactions 切片——菜单 pick 经
  `showInteractionsFor` 映射（:show 保持）、show-on-click 模式的 window click 触发
  500 ms flash（新点击重启、仅新 flash 取消挂起的定时，忠实 take-until）、flag 传给
  orig/current/overlay 三个 viewport（ViewerOverlay 新增透传 prop）。
- 与 CLJS 的有意偏差（代码注释均登记）：动画自 bounds 报告启动（CLJS 从解码页同步
  开始）；overlay 尺寸取 onBounds 报告且 frame 从当前页解析（CLJS 预算尺寸、查全局
  all-frames）；go-to-page 清空 overlay 列表（CLJS 留下不再解析的条目）。
- 测试：vitest 743 例 / 31 文件（较 F6.4 的 676 增 67）；`pnpm typecheck`、lint 干净。
- headless Chrome/CDP 端到端三轮冒烟全绿：三路动画（navigate/overlay/close）、
  flows/interactions 菜单（tick 迁移、URL 持久、归一化回退）、show-interactions 高亮
  （flash 500 ms 与重启、show 常亮、hide/on-click 关闭），console 零错误。
- 下一步：F6.6 收尾——`frame-preview` + `render-sprite` 路由、not-found 异常页。

### 7.18 本轮（2026-10-13，第十七批：F6.6 viewer 收尾）

- F6.6 收尾完成并入库（1 个提交，`5a337179a0`）：`frame-preview` 路由与
  not-found 异常页落地。
- frame-preview：`lib/frame-preview.ts`（跨窗口 `window.load(data, width,
  height)` 协议的写入助手：iframe 尺寸比内容多 64px、zoom 百分比换算）与
  `app/frame-preview/page.tsx`（挂载时暴露 `window.load`、iframe 与 zoom
  滑块）。
- not-found 异常页：`lib/exception-page.ts`（access-info 加载、exception 与
  request-access 状态机、`request-access-params` 与
  `create-team-access-request` 命令）；`components/exception-page.tsx`
  （error-container 布局、deco 条带与版权尾注、NotFoundContent、
  RequestDialog 与 RequestAccess 六分支）；`styles/error.css`；
  `app/view/page.tsx` 两处入口——page-id 不解析（viewer-content* 的
  `:not-found`）与 bundle 拉取失败的 `:not-found` / `:authentication` cause。
- 与 CLJS 的有意偏差（代码注释均登记）：匿名访客显示 not-found 内容加 Login
  按钮（CLJS 弹 login-modal）；刚登录的 loader 分支丢弃；load-info 失败回落空
  info；request-access 对话框固定 overlay。`render-sprite` 路由不做——CLJS
  注册了但无渲染消费者。
- 测试：vitest 769 例 / 33 文件（较 F6.5 的 743 增 26）；`pnpm typecheck`、
  lint 干净；headless Chrome/CDP 冒烟 4/4（window.load 写入与 zoom、坏
  page-id 与坏 file-id 两条异常页入口），console 零错误。
- 下一步：F7 插件运行时；F5.7 遗留的 comments 与 WebSocket 实时刷新（依赖
  F8）仍挂起。

### 7.19 本轮（2026-10-13，第十八批：F7.1 插件数据层）

- F7 按依赖切成四片（见第 4 节）：完整 Plugin API 上下文强依赖 F9 workspace
  状态，故 F7.1 先落数据层（纯逻辑、可完整测试），F7.2 安装流与管理 UI，
  F7.3 运行时接入（SES boot + 最小 context），F7.4 完整 API 上下文（阻塞于 F9）。
- 数据层落地：`lib/plugins.ts`（572 行）——manifest 解析与校验（权限写蕴含读、
  v1 裸 origin / v2 目录、name+host 复用 plugin-id、失败 console.error 返回
  null）、注册表模块状态与订阅（快照引用稳定，供 useSyncExternalStore）、
  in-flight 追踪（订阅即回调）、install/remove 乐观更新与失败回滚（validation
  错误只回滚本地，其他错误补发一次反向 RPC）、fetchManifest（无自定义头、
  15 s 超时）、normalizePluginUrl/iconUrl、权限 peek（1 天过期）、
  checkPluginPermission（zero-uuid 与 MCP 插件豁免）；`lib/plugin-flags.ts`
  （38 行，flags.cljs 移植：natural-child-ordering 恒 false、
  throw-validation-errors 自 version 2 起 true）。
- 与 CLJS 的有意偏差（代码注释均登记）：不能解析的 manifest URL 返回 null
  （CLJS 的 u/uri 产生空 host 的部分 URI）；getPluginsList 过滤缺少条目的 id
  （CLJS mapv 保留 nil）；v1 host 保留 query/fragment，但默认端口由 URL.origin
  归一化；订阅函数返回 unsubscribe（CLJS 以 f 为句柄）。
- 测试：vitest 817 例 / 35 文件（较 F6.6 的 769 增 48：plugins 42 +
  plugin-flags 6）；`pnpm typecheck`、lint 干净。
- 下一步：F7.2 dashboard `?plugin=` 安装流（参数 → fetch-manifest → 权限弹窗
  → install → try-out 提示）与插件管理列表（profile 菜单入口）。

### 7.20 本轮（2026-10-13，第十九批：F7.2 安装与管理 UI）

- 范围：`use-plugin-register`（dashboard.cljs 的 `?plugin=` 安装流）、
  `plugin-management-dialog`、`plugins-permission-list*`、
  `plugins-permissions-dialog`、`plugins-try-out-dialog`（workspace/plugins.cljs）。
- 落地：`components/plugin-install-flow.tsx`（126 行；`?plugin=` query 或 tab
  session `:plugin-url` 回退 → 等 default project 解析后 fetch-manifest →
  权限弹窗；accept → install + try-out 弹窗 + 回 recent，cancel → 回 recent；
  parse-error 与 bad-url 通知分支与 CLJS 一致）；`components/plugins.tsx`
  （142 行；权限弹窗按 plugins-permission-list* 固定顺序渲染、whitelist 命中
  跳过 disclaimer；try-out 弹窗）；`components/plugin-management.tsx`（249 行；
  URL 输入 → normalize → fetch → 权限弹窗 → install；列表行 icon/name/summary/
  Remove，确认对话框 cancel/accept 都重开管理对话框；空态与 discover 链接；
  in-flight 禁用 Remove）；`lib/config.ts` +16（pluginsListUri 默认 penpot.app
  hub、pluginsWhitelist 逗号分隔）；`lib/plugins.ts` +62（634 行；permissionRows、
  storedPluginUrl/clearStoredPluginUrl，键位 "penpot:/plugin-url"）；
  `components/dashboard-profile-menu.tsx` +30（Plugins manager 入口，
  plugins/runtime 门控）；`styles/dashboard.css` +126（pp-plugin-* 样式）。
- 与 CLJS 的有意偏差（代码注释均登记）：入口暂挂 dashboard profile 菜单（CLJS
  在 workspace 主菜单/top_toolbar，F9 前无 workspace）；列表行 Open 按钮不渲染
  （需 F7.3 运行时）；CLJS 权限弹窗的 document keydown 监听会在任意按键时执行
  accept（缺陷），shell 不复制，取消导航只由 Cancel 按钮承担；try-out accept
  创建文件后跳 dashboard-recent（CLJS 跳 workspace 并 delay-open-plugin，依赖
  F9）；安装流按 URL 只跑一次（handled ref），projects 刷新不重跑；遥测
  （ev/event）丢弃。
- 测试：vitest 829 例 / 35 文件（较 F7.1 的 817 增 12：permissionRows 6 +
  stored plugin url 4 + config.plugins 2）；翻译 822/822 键（较 F7.1 新增
  34 键）；`pnpm typecheck`、lint 干净。
- 下一步：F7.3 运行时接入（SES boot + 最小 Context：`initPluginsRuntime`、
  `ɵloadPlugin`/`ɵunloadPlugin` 桥、theme/flags/事件面）；随后 F7.4（阻塞于
  F9）。

### 7.21 本轮（2026-10-13，第二十批：F7.3 运行时接入）

- 范围：`app.plugins/initialize` + `init-plugins-runtime`（app/plugins.cljs）、
  `app.main.data.plugins` 的 load/open/close 半边、workspace/plugins.cljs 的
  `plugin-entry*` Open 按钮与 `permissions-updated-dialog`。
- 落地：`lib/plugin-context.ts`（320 行；最小 Context：$plugin/version/theme/
  flags/localStorage/addListener；workspace 读写面留 F9 占位——读返回 null/[]、
  写方法抛具名错误）；`lib/plugin-runtime.ts`（258 行；startPluginRuntime 动态
  import + initPluginsRuntime，loadPluginEntry/closePluginEntry/
  closeCurrentPlugins/openPluginEntry 三分支与模块级 notifier 桥）；
  `components/plugin-runtime.tsx`（40 行；layout 挂载，feature 门控 + notifier
  注册）；`components/plugins.tsx` +75（抽 PermissionList、
  PluginPermissionsUpdateDialog）；`components/plugin-management.tsx` +63/-15
  （Open 按钮、peek 权限门控、manifest 变更二次确认）；app/layout.tsx 挂载；
  `components/theme.tsx` applyTheme 通知 themechange。
- SES×transit-js 冲突（冒烟发现的真实缺陷）：SES `repairIntrinsics` 在
  `@penpot/plugins-runtime` 模块顶层执行，会删除 intrinsics 上一切未许可
  属性，删不掉就 throw、中断模块求值；transit-js 构建 writer 时给
  Date/Uint8Array 挂 `transit$guid$<uuid>` 缓存（defineProperty 漏了
  `configurable:true`），而 RPC 层每页都先于插件 boot 加载，故 SES 修复必崩
  （"Cannot delete property ..."）。修复（`lib/transit.ts` +57）：writer 构建
  在守卫下把该属性补成 `configurable:true`（属性名由 transit-js 内部随机
  生成、不导出，只能在 defineProperty 处拦截）；`resetTransitGuids()` 在
  boot 的 import 后重建缓存与 writer（旧 writer 的 handler 表以被删的缓存
  id 为键，且首个惰性重建若晚于 hardenIntrinsics 冻结则会 throw）。冒烟
  复验：两条 `[PLUGINS]` 日志齐、无 error、无 hydration 问题；SES 会打印 3 条
  "Removing unpermitted intrinsics" warn（Uint8Array 的 guid 与
  Date.prototype 上 transit 的两个补丁），预期噪音。
- 与 CLJS 的有意偏差（代码注释均登记）：只派发 themechange；theme 读 html
  class（ThemeManager 为权威）；manifest 校验失败归 unreachable；
  openPlugins 集合与 peek 门控在模块状态；userCanEdit 沿 prop 链下传
  （ModalProvider 在 NotificationsProvider 外，modal 内容取不到通知 API）；
  start-plugin!（MCP）与 delay-open-plugin 等待 F9；遥测丢弃。
- 测试：vitest 871 例 / 37 文件（较 F7.2 的 829 增 42：plugin-context 24 +
  plugin-runtime 16 + transit +2）；翻译 827/827 键（较 F7.2 增 5：
  button-open、error.need-editor、error.unreachable、
  permissions-update.title/.warning）；`pnpm typecheck`、lint 干净；boot 冒烟
  （:3450 dev server + 真实浏览器）通过。
- 下一步：F7.4 完整 API 上下文（阻塞于 F9 workspace）；F7 至此全部可动
  部分完成。

### 7.22 本轮（2026-10-13，第二十一批：中文词条与界面语言选择）

- 动机：外壳词条此前只有 en；`frontend/translations/zh_CN.po`、`zh_Hant.po` 上游已
  有，设置页在 F4 已能保存 profile 的 lang，但运行时没有语言选择——保存后界面仍旧
  英文。本批把中文资源文件与选择链路一起补齐。
- 生成器（`scripts/extract-translations.mjs`，246 行）：改由 `locales` 表驱动（en
  是事实源、缺 key 即失败；zh_cn/zh_hant 按上游进度生成并报告覆盖数）。单复数形态
  对齐构建侧语义：两个 msgstr → `[单数, 复数]` 元组，单 form（zh_Hant
  nplurals=1）→ 平字符串（自带 %s，任意数量都走它）；非 en 目录过滤空条目。
- 产物：`lib/translations/zh_cn.ts`（699/827 键，714 行）、`zh_hant.ts`
  （812/827 键，827 行）；`en.ts` 827 键不变（仅头部重排）。生成文件头部注明
  缺词回退英文的语义。
- 运行时（`lib/i18n.ts`，143 行，+65）：catalogs 注册 zh_cn/zh_hant；`matchLocale`
  （profile lang 优先；空值 = Auto，用浏览器语言；`zh-CN`→`zh_cn`；认不出的值回退
  en，对齐 app.util.i18n 的 parse-locale + autodetect）；`setActiveLocale`/
  `getActiveLocale`；`lookup` 默认 locale 改为活动 locale（逐键回退 en）；`htmlLang`
  （`zh_cn`→`zh-CN`，供 `<html lang>`）。
- 选择链路：`components/locale-gate.tsx`（40 行，挂根布局、包住页面子树）：渲染期
  写活动 locale + `Fragment key={locale}` 重挂载子树——tr 是普通函数不是 hook，靠
  context 无法让非消费者重渲染；navigator.language 在 effect 里读，首屏 SSR 恒为
  en、客户端挂载后切换（效果同 CLJS 的异步词条加载），无水合 mismatch；
  `<html lang>` 随 locale 更新。
- 与 CLJS 的有意偏差（代码注释均登记）：不做 storage `::locale`（CLJS 的本地存储位）；
  locale 变化重挂载子树会重置页面瞬态状态（CLJS 响应式重渲染不重置）；`zh-TW` 等
  浏览器标签不映射 `zh_hant`（CLJS 同样不映射）；fr 等无目录语言回退 en（CLJS 有
  全量 po）。
- 测试：vitest 881 例 / 37 文件（较 F7.3 的 871 增 10：matchLocale 4、htmlLang 1、
  目录结构 2、回退 1、active locale 2）；`pnpm typecheck`、lint 干净。
- 浏览器冒烟（:3450 + 真实浏览器，一次性账号）：Auto + zh-CN 浏览器 → 登录页即
  中文；设置页选「简体中文」保存 → `document.documentElement.lang="zh-CN"`、界面
  全中文、刷新保持、下拉回显 zh_cn；对照实验：选 English 保存后界面整体切英文
  （浏览器仍 zh-CN）→ 证明 profile 驱动；无 hydration mismatch；SES 3 条预期
  warn 不变。
- 观察/遗留：环境里既有的 error 级 React 警告（空串传给 img 的 src，每页 1 条，
  与本批无关，未处理）；通知文案在创建时定语言，切换不重译（与 CLJS 一致）。
- 下一步：F7.4 完整 API 上下文（阻塞于 F9）；i18n 如需更多语言，po 已具备，加
  `locales` 表项后重跑生成器即可。

### 7.23 本轮（2026-10-13，第二十二批：F9.1 数据基础与只读画布）

- 动机：F7.4（完整 Plugin API 上下文）阻塞于 F9 workspace。F9 最高风险，按切片
  推进：F9.1 = 只读画布切片（数据层 + 视口数学 + WASM 直绘 + /workspace 路由），
  不依赖 F8，不含 Web Worker / 协作光标 / 编辑交互；f94a–f94j 全部完成。
- 交付（均含代码注释登记偏差）：
  - `lib/file-data.ts`（85 行）：自 viewer 抽出共享件（supportedFeatures、ZERO_UUID、
    FragmentFetcher、resolvePointerMap、parseUuid、resolveFileData）；`lib/viewer.ts`
    改 re-export。
  - `lib/workspace.ts`（154 行）：`cmd("get-file")`（::rpc/auth）+ get-file-fragment
    解析 + `d/removem` 顶层 pointer 清理 + `?file-id/page-id/team-id` 解析；未知
    page-id 回退首页（CLJS 该场景重定向裸 URL，登记为偏差）。
  - `lib/workspace-viewport.ts`（412 行）：纯数学（视口三支适配 initialViewport、
    zoomBy/scrollBy/resizeViewport、wheelZoomFactor/wheelScrollDeltas/normalizeWheel
    ——移植 data/workspace 的视口与缩放、actions.cljs 滚轮语义、Facebook 归一化）。
  - `lib/workspace-store.ts`（95 行）：模块级 store（fileId/file/pageId/status +
    视口切片 zoom/vbox/vport），React 侧 useSyncExternalStore 绑定；F7.4 的
    workspace 代理将直接读它。
  - `lib/render-wasm/workspace-data.ts`（114 行）：wasm 侧加载链
    （`cmdRaw("get-file")` → `decode-str` → resolveBundlePointers → 顶层 pointer
    重建式移除），WeakMap 缓存与失败驱逐。
  - `lib/render-wasm/workspace-render.ts`（117 行）：$APP 直调封装
    （init-canvas-context、resize-canvas! arity 2、initialize-viewport、
    set-view-box、clear-canvas hard teardown）。
  - 配套小改：interop 的 KEY 增 setViewBox（$app$ 成员，探测核对）；values 的
    supportedFeatures 引用改到 file-data（随抽出）。
  - `components/workspace-wasm-canvas.tsx`（393 行）：加载链（try-init 一加三重试
    200ms）、滚轮累积器（schedule-zoom!/schedule-scroll! 语义，单 rAF flush）、
    ResizeObserver（= [vport] effect）、延迟一任务的卸载 teardown（StrictMode
    安全）、data-rendered/data-shapes 完成标记。
  - `components/penpot-loader.tsx`（30 行，自 view 页抽出共享）+ `app/workspace/
    page.tsx`（155 行）：`/workspace` 接管路由（替换 RouteStub）——AuthGuard >
    QueryParams > WorkspaceRoute：useSyncExternalStore 绑 store、同 fileId 只
    重解析、卸载 reset、`title.workspace` 标题；加载/未就绪/异常三分支
    （PenpotLoader / ExceptionPage）；`styles/workspace.css` 经 globals.css 接入；
    store 的 `error` 用 `unknown`（可能承载非 RpcError 异常，页内再收窄）；view
    页改用共享 loader（+3/-29）；词条新增 `title.workspace`（en/zh_cn/zh_hant
    各 +1 条）。
- 关键探测（`public/js/shared.js` 静态分析，探测脚本已清理）：`set_view_box` 是
  $APP 成员且自带完整交互链（view-interaction-start!、from-cache 预览、debounced
  finalize 100ms、渐进续帧）→ shell 直接调用不复刻；`render_finish`/
  `resize_viewbox` module-private，`view_interaction_end!` /
  `stop_progressive_render!` / `set_canvas_background` 被内联消除；
  `internal_frame_type` 为模块闭包变量不可写回。编译版 `cljs.core/get` 对 plain JS
  对象返回 null → vbox 一律以 CLJS PersistentArrayMap 传递（viewer F6.5 传 JS
  `{x,y}` 的潜在隐患已登记，F9.1 冒烟核对通过——见下）。
- 与 CLJS 的有意偏差（代码注释均登记）：不做 page-transition 模糊过渡 / focus
  mode / dpr watcher / position-data pass / web-unavailable modal；滚轮监听绑
  canvas 故 inside-viewport? 恒真、无条件 prevent-default；JS 链与 wasm 链为两
  次 get-file 读同一 rev；卸载 clear-canvas（hard）延迟一任务以便 StrictMode
  重放可取消（clear-canvas 注释：上下文丢失后立即重建在部分浏览器会失败）。
- 验证：vitest 40 文件 935 例全过（较上批 881 增 54：workspace-viewport 35、
  workspace 11、workspace-store 8）；`pnpm typecheck`、`pnpm lint` 干净。
- 浏览器冒烟（:3450 + 真实浏览器，一次性账号）：注册新账号 → dashboard 模板
  「UI mockup example」导入为文件「Plants-app」→ 打开 `/workspace?team-id=…&`
  `file-id=…`：canvas 就位并到达完成态（data-shapes / data-rendered 均 true，
  渐进渲染完成事件送达）；ctrl+滚轮放大：rendered 复位后回 true、144 单元
  像素指纹 90 个变化（亮度差 34.7）；普通滚轮平移：46 个变化（差 13.1）。
  vbox 以 PersistentArrayMap 传递的编组核对通过——F6.5 登记的「plain JS
  `{x,y}` 使编译版 `cljs.core/get` 返回 null」隐患在本切片不复现。
- 标题排查（冒烟首轮曾观察到 `document.title="Penpot"` 疑为偏差）：探针实验
  （主标签硬刷新 + iframe 补偿、手动改标题后再交互）证明加载时间线恒为 SSR
  的 "Penpot" → 1–2s 内切到 "Plants-app - Penpot" 且不回退、重渲染不覆盖；
  首轮观察是后台标签 rAF 冻结会话的遗留态，实现无缺陷。
- 字体 404 修复：冒烟 console 的两条错来自 `/internal/gfonts/font/…` 404——dev
  下 Next 未反代 `/internal/*`（生产由 nginx-external-locations.conf 转发
  fonts.gstatic.com）。`next.config.mjs` 增 `/internal/:path*` →
  `PENPOT_ASSETS_ORIGIN` 的 rewrite；临时 :3451 实例实测 200（191016 字节）
  后清理，用户 :3450 实例未动、重启后生效。
- 下一步：评估 F7.4（workspace 代理 + 完整 API 上下文）解锁；画布编辑交互、
  Web Worker、协作光标留 F8 后切片。

### 7.24 本轮（2026-10-14，第二十三批：F9.2 画布交互与选择）

- 动机：F9.1 只读画布之后补齐「选择与导航」层（悬停/点选/框选/平移），仍不产生
  写入；T1–T6 完成（$APP 复用面探测、命中检测库、选择语义与 store、指针/键盘
  交互、Overlay 渲染、集成验收）。
- 交付（均含代码注释登记偏差）：
  - `lib/workspace-index.ts`（1241 行）：worker 命中检测的同步移植——quadtree
    （app.util.quadtree）+ query-selection（include-frames/full-frame/ignore-groups/
    clip-children/using-selrect 全选项）+ overlaps（rect/circle/path/bool + stroke
    ring 环判定）+ clip 索引 + shapes->rect。
  - `lib/workspace-selection.ts`（546 行）：hover 栈（remove-hover?、mod no-fill
    帧过滤）、hoverShapeId、点击选择（select-shape/toggle）、框选语义
    （handle-area-selection：append=shift、remove=shift+mod、宽或高 >10/zoom 最小
    尺寸、全包）与 $APP 适配器（sort-ids/intersect-position/top-nested-frame）。
  - `lib/workspace-viewport.ts`（417 行）：+clientToWorld 别名（=pointToViewport，
    登记偏差）。
  - `lib/workspace-store.ts`（158 行）：选择/hover 切片（selection、hover、
    hoverTopFrameId、hoverShapeId、areaSelect 与动作）。
  - `components/workspace-wasm-canvas.tsx`（977 行）：指针/键盘交互层——pointerdown/
    move/up/cancel/leave、space/shift/mod/Esc/blur 全局键、rAF 合并 hover 查询、
    50ms 顶帧 debounce、5px 点击阈值、中键/空格平移累积器、指针捕获、光标
    default/pointer/grab/grabbing。
  - `components/workspace-viewport-overlay.tsx`（249 行，新）：SVG 覆盖层
    （viewBox=vbox，世界坐标直画，pointer-events none）——选择外形（rect/polygon）、
    总框 + 8 个静态方块手柄、hover 细线外框、框选虚线矩形；`styles/workspace.css`
    （54 行）色板对齐 selection.cljs。
- 关键语义（对齐 CLJS 原文）：框选起手非 append/remove 即 deselect-all；shift+mod=
  remove；mod 起手强制框选；mod 变化重查 hover（mod-str）；Esc=cancelGesture+
  clear-selection；hover 外框只画单形状（:id @hover）——store 增 hoverShapeId 由
  canvas 计算写入。
- 与 CLJS 的有意偏差（代码注释均登记）：pointerup 5px 阈值替代 DOM click
  （drag/move-selected 归 F9.3）；mod+space 平移替代 start-zooming；hover 同步 rAF
  合并替代 worker ask-buffered 流；overlay 选择与 hover 同用 accent-tertiary（组件
  高亮色未移植）、外形为 selrect/polygon 几何近似（circle→ellipse、path d 留后）、
  手柄 8/zoom 方块只渲染（CLJS 圆 + 交互）、框选虚线（CLJS 实线）且以
  --color-accent-select 代替 tertiary-muted；无双击穿透/进帧、帧标题、焦点模式。
- 验证：vitest 42 文件 998 例全过（较 F9.1 935 增 63：workspace-viewport 38、
  workspace-selection 31、workspace-index 22、workspace-store 15）；`pnpm typecheck`、
  `pnpm lint` 干净；`pnpm build` 通过（/workspace 12 kB）。
- 浏览器冒烟（:3450 + 真实后端 + 既有账号 + Plants-app 文件）：清单 1–5 全过——
  悬停出现/移出消失、点选 1 外形 + 8 手柄、shift 加选 2/反选 1、点空清空、框选
  虚线矩形 + 松开选择 3、空格与中键拖拽 viewBox 变化、Esc 清空；资源时序 +
  fetch/XHR 钩子核对全程零写请求（仅 get-profile/get-teams/get-file 等只读）。
  环境备注：窗口被遮挡致合成器停帧（rAF 停摆、截图超时），子代理以 rAF 垫片 +
  合成 Pointer 事件（setPointerCapture 打补丁）驱动，断言以 DOM/SVG 属性为准。
- 下一步：F9.3 移动/拖拽与保存（resize/rotate 手柄归 F9.5+）；Web Worker、协作光标留 F8 后。

### 7.25 本轮（2026-10-16，第二十四批：F9.3 拖动移动与保存）

- 动机：F9.1 装载链、F9.2 只读交互之后，F9.3 打开**首个写路径**——拖动形状
  实时预览、释放后持久化到后端、拖入帧自动重父级；T1–T6 完成（ABI 探测与
  封装、拖动预览、提交构建与编码、重父级、提交后同步与失败处理、冒烟与
  登记）。
- 交付（均含代码注释登记偏差）：
  - `lib/render-wasm/modifiers.ts`（244 行，新）：internal-module modifiers
    协议封装——`configureModifiers`（40B/条：4×u32 uuid + 6×f32 矩阵；alloc
    后重取 HEAPU32/HEAPF32）、`startModifiers/endModifiers/cleanModifiers`、
    `pushShapeGeometry`（_use_shape + _set_shape_selrect + path 分块
    _start/_set_shape_path_chunk_buffer/_set_shape_path_buffer）、`hasInternal`
    守卫（缺函数禁拖 + console.warn）。
  - `lib/workspace-move.ts`（744 行，新）：纯函数族——`resolveMoveSet`（子树
    展开）、`translateShape`（path/bool content 28B/段字节级平移、text
    position-data、通用 x/y/selrect/points）、`buildMoveChanges`（只发变化
    属性）、`topNestedFrameAt`（JS 模型目标帧判定，排除移动集）、
    `buildReparentChange`（mov-objects 反序 + clean-loops + 已属目标裁剪）。
  - `lib/transit.ts`（517 行）：path-data 写侧标签（读侧 "~#penpot/
    path-data" ↔ 写侧 "~b" base64）+ `encodeUpdateFile`；uuid 键修复——
    position-data 内 *-ref-id/*-ref-file/fill-image id 以键模式 + uuid 形态
    双保险重打标签（后端 malli ::sm/uuid 校验；拖动 E2E 暴露的 500 根因）。
  - `lib/rpc.ts`（468 行）：`cmdEncoded`（预编码 transit body 变体）。
  - `lib/workspace-store.ts`（189 行）：`objects`（提交后整引用替换）+
    `dragDelta`（拖动中轮廓偏移）。
  - `components/workspace-wasm-canvas.tsx`（1367 行）：拖动激活（10/zoom 世界
    阈值）、选择语义（单选/toggle/整组）、rAF 预览、pointerup 提交分派、
    Escape/pointercancel 取消、in-flight 提交门、can-edit 只读门、提交后
    wasm 几何灌入（同任务内清预览→灌入→request-render，无中间帧）。
  - `components/workspace-viewport-overlay.tsx`（277 行）：选择外形/bounds/
    手柄统一叠加 dragDelta（hover 外框不偏移）。
  - 测试：`workspace-move.test.ts`（806 行）、`render-wasm/modifiers.test.ts`
    （381 行）、`transit.test.ts`/`rpc.test.ts`/`workspace-store.test.ts`
    追加（+235/+55/+27）。
- 关键语义（对齐 CLJS 原文）：down 命中 ∈ 选择集 → 整组拖动、∉ → 单选后
  拖动、shift → toggle 后拖动；提交 = 单次 update-file（mod-obj×N +
  mov-objects? 同请求，revn=max(本地,响应)）；mov-objects 只改归属不重算
  坐标（Penpot 绝对坐标）；拖帧入自身被拒（excluded 断链回退父帧 + 已属
  目标裁剪 = no-op）。
- 与 CLJS 的有意偏差（代码注释均登记）：1）撤销（Ctrl+Z）缺失——无 undo
  栈的第一步，留后续切片；2）点击阈值 5px→10px（对齐 CLJS 10/zoom；跨阈值
  从"取消点击"变"进入拖动"）；3）DOM 分层近似——CLJS 选择框 DOM=整组、
  形状本体=单选，外壳以选择集包含关系等价复刻；4）mov-objects 省略
  `index`（尾插；按 z 序插入留后续）；5）伴随变更裁剪——hide-in-viewer/
  layout-item/组件同步未发（只发 mov-objects + mod-obj）；6）optimistic→
  pessimistic——先持久化成功后才应用（JS 模型替换 + wasm 灌入；失败天然
  还原）；7）无 websocket revn 通知——last-write-wins，无冲突合并；8）目标
  帧高亮缺失——拖动中无 ghost outline；9）drop 判定近似——release 点判定
  （CLJS 用拖动盒/形状位置），多选混合归属按简化规则。另登记：组件实例按
  普通形状处理（无 ignore-geometry）；text/组/bool 不可单独悬停点击（F9.2
  hover 层限制延伸，拖动需先命中）；跨帧重父后形状在目标帧界外时不可见
  （CLJS 同语义）。
- 验证：vitest 45 文件 1078 例全过（较 F9.2 998 增 80）；`pnpm typecheck`、
  `pnpm lint`、`pnpm translations`（en 828/828）干净；`pnpm build` 通过
  （/workspace 15.5 kB，First Load 207 kB）。
- 浏览器冒烟（:3450 + 真实后端 + Plants-app 文件）：E2E 主验证 A'/B/R1/F/R2
  + get-file 解码断言（revn 26）全过；单/多选拖动→刷新位置保持；shift
  toggle 拖动、Escape 中途取消（无提交、选择清空、revn 不动）；path 拖动
  提交→刷新 position-data 持久；拖入帧/拖出帧/拖帧入自身被拒；多选跨帧
  混合重父（非帧成员改归属 + 帧成员裁剪，文档化）；断网注入→回位 + 错误
  可见 + revn 不动，恢复后重拖成功；只读文件（DB can_edit=false）拖动被拒
  （无提交/选择空/revn 不动），恢复权限后正常拖动；F9.2 回归集复跑。多轮
  拖动-恢复轨迹 DB revn 30→40、changes 11→21，全程 revn 单调。
- 修正 §7.24 措辞：原"下一步：F9.3 移动/拖拽与手柄交互"把 resize/rotate
  手柄误归 F9.3（F9.2 计划路线图归 F9.5+，本切片不含手柄），上一句已修正。
- 下一步：手柄 resize/rotate、撤销栈、按 z 序插入、伴随变更补齐；Web
  Worker、协作光标留 F8 后。

### 7.26 本轮（2026-10-16，第二十五批：阶段 B 计划批准，无代码）

- 本轮**只出计划，零实现代码**：`backend-rust/PLAN.md`（执行计划）、`backend-rust/HANDOFF.md`
  （换机器上下文快照）、`backend-rust/README.md`（crate 划分与门禁口径重写）。
- 门禁改口径：从「`frontend-nextjs` 对应功能完成前不实现 `backend-rust`」改为
  「**实现但不接入部署**」：可写实现与测试、可本地 `cargo run`；不接 nginx/反代、不加灰度
  开关、不改 `docker/`、不改根 `package.json`/`pnpm-workspace.yaml`、不改 `scripts/ci` 现有
  target；`backend/` 仍不改一行。已同步 §0 表、§3.2 原则 1、§4 阶段 B、§5 里程碑、§7.7。
- 四项决策：web 框架 = **axum**；crate 名**不加任何前缀**（`transit/errors/config/session/db/
  storage/worker/ws/rpc`）；`transit` 值模型 = **自建 enum**；JWE 向量由用户在新机器开 devenv
  后采集（未采前 `session` 按「结构自洽、兼容性待验」交付）。
- 开工顺序定为一个关键路径：`M0 workspace → M1 transit → M2 errors+config ∥ M3 rpc(axum) →
  M4 session → M5 storage → M6 worker → M7 ws`；M8（rpc 只读命令承接）本阶段不交付。
  `transit` 排第一的理由：RPC 请求体、应答体、`task.props`、session payload 全是 transit。
- 代码实测核对出的新事实（已写入 `PLAN.md` §2）：
  - Transit+JSON 的 map 是**紧凑数组带 `^ ` 头 + `^N` 缓存**：`["^ ","~:a",1]`；vector 应答带
    `~#list`，与裸 JSON array 不同，读者两者都要接（旧机器用 `transit-js` 本地实测得到）。
  - `task.props` 是 **jsonb + transit**（`db/tjson`）而**不是 Fressian** → worker 不需要 blob 解码。
  - `file.data`/`file_data.data` blob 是 **Fressian v4/v5**（`app.common.fressian`，JVM 专有）→ 列为
    红线；连带把 `add-file-transient-changes`、binfile、files 写路径、thumbnails、nitrate 定为永久排除。
  - 会话表已是 **`http_session_v2`**（迁移 `0155-drop-http-session-table.sql` 已删旧表），而本文
    与旧 README 写的是 `http_session` → 已订正。密钥 = `HKDF(HMAC-BLAKE2b-512, salt="tokens", 32B)`。
  - RPC 实际有**三组路由**（`/api/main/methods/:name`、别名 `/api/rpc/command/:name`、
    `/api/management/methods/:name` + shared-key），本文旧版只提第一组；OpenAPI 真实路径是
    `/api/main/doc/openapi.json`（`/api/openapi` 仅重定向）。
  - `render-wasm` **没有 headless-native API**（24 处 `cfg(target_arch="wasm32")` + GL `gpu_state`），
    所以 `render-native`（原规划 B1）推迟；先抽 core 才谈得上复用。
  - 体量：`backend/src` 171 文件 / 46,151 行；`common/src` 156 CLJC / 55,433 行；RPC 189 命令
    （160 鉴权 / 29 公开；183 有 params schema，**仅 50 有 result schema**）；168 个 SQL 迁移。
- 新增支撑任务：S4（transit 金样本，用 `transit-js` **离线**生成，不需后端）、S5（JWE 兼容性
  向量，需 devenv）。仓库内无现成 JWE 样本（grep `eyJ` 无命中）。
- 旧机器环境实测（已标为分机器事实）：rustc/cargo 1.98.0；registry 走 `rsproxy.cn` 镜像（crates.io
  直连被 TLS 拦）；axum 0.8.9、tokio 1.53.1、sqlx 0.9.0、aes-kw、aes-gcm、hkdf、blake2、redis、
  proptest 等均已在本地缓存，M0–M7 可离线构建；docker/JVM/PG 不可用，所以 C1–C4 采集改到新机器做。
- 下一步：新机器跑 `HANDOFF.md` §4 自检，执行 M0 + M1（T1.1–T1.5）；devenv 起来后一次性采集
  C1–C4。本轮未动 `backend/`、`common/`、`frontend/`、`frontend-nextjs/`、`docker/`。

### 7.27 本轮（2026-10-20，第二十六批：F9.4 workspace 外壳与菜单）

- 动机：F9.3 打开首个写路径后，F9.4 把 /workspace 从「画布铺满页面」推进到可用的
  编辑器外壳——三栏布局、左头重命名、主菜单、缩放控件、Layers 面板、顶部工具栏与
  帧标题。所有外壳动作经既有 store 与画布 handle，不复制视口数学；UI 状态留在组件
  本地（review 对 AD5 的修正），store 仍只保存文件、页面对象、选择、视口与 dragDelta。
- 交付（均含代码注释登记偏差）：
  - `lib/workspace.ts`（+24 行）：`canEditFile`（从 canvas 提升，供左头与菜单共用）、
    `renameWorkspaceFile`（rename-file RPC）；测试追加 3 例。
  - `lib/workspace-layers.ts`（114 行，新）：`buildLayerTree`（按 root.shapes 原序，
    AD9）、`filterLayerTree`（名字大小写不敏感）、`visibleLayerRows`（展开/过滤后的
    行序）；12 例测试。
  - `lib/workspace-frame-titles.ts`（186 行，新）：`titleTransformUseWidth`、
    `titleTransform`（left/top/right 顶点、rotate + scale(1/zoom) + translate；零缩放或
    缺点返回 null）、`topLevelFrames`（只取根层 frame）；9 例测试。
  - `lib/workspace-viewport.ts`（+53 行）：`fitViewport(vport, srect, padding)` =
    adjustToViewport + clampZoom，零尺寸返回 null；测试追加 4 例。
  - `components/workspace-shell.tsx`（196 行，新）：318px / 1fr / 318px 三栏 grid、
    52px 头、hidden-ui 单列、单一菜单判别联合、restore 按钮与焦点迁移。
  - `components/workspace-left-header.tsx`（187 行，新）：logo、文件名双击/Enter/F2
    重命名（左头持有编辑状态，`startRename()` 暴露给主菜单）、保存勾、菜单触发按钮。
  - `components/workspace-main-menu.tsx`（265 行，新）：File/Edit/View/Help 四组
    drilldown；Rename、回 dashboard、Select all（根子节点）、Deselect all、五条缩放
    命令、Hide UI、帧标题开关、帮助链接可用；Export、版本历史、Undo/Redo、快捷键、
    About 禁用；快捷键仅展示。
  - `components/workspace-zoom-widget.tsx`（153 行，新）：百分比 + −/+；百分比菜单与
    主菜单共享 shell 的 anchor，保证同时只开一个。
  - `components/workspace-layers-panel.tsx`（238 行，新）：Layers/Assets/Tokens 三 tab、
    搜索、树行（aria treeitem/level/selected/expanded）、Shift 多选、Enter/Space、空白
    清除、no-match/empty。
  - `components/workspace-top-toolbar.tsx`（93 行，新）：move 激活；frame/rect/ellipse/
    line/arrow/text/image/path/curve 全部 disabled；只读文件整体返回 null。
  - `components/workspace-frame-titles.tsx`（101 行，新）+ overlay 接线：每个可见顶层
    frame 一个 `<g>`，foreignObject y=-11/height 20，选中 accent tertiary、未选
    #8f9da3，visibility 由 showFrameTitles 控制；标签 pointer-events none。
  - `components/workspace-right-sidebar.tsx`（25 行，新）：右栏空骨架；
    `components/workspace-icons.tsx`（175 行，新）：菜单/缩放/图层等图标。
  - `components/workspace-wasm-canvas.tsx`：`WorkspaceCanvasHandle`（zoomIn/zoomOut/
    resetZoom/zoomToFitAll/zoomToSelection，全部走 applyViewport）、
    `showFrameTitles` prop 与 memo 比较器；F9.2/F9.3 指针与提交路径未改。
  - `components/workspace-viewport-overlay.tsx`：接收 showFrameTitles 并渲染帧标题层；
    `components/dashboard-menu.tsx` + `styles/dashboard.css`：`MenuEntryItem.shortcut`
    的只读展示。
  - `styles/workspace.css`（+494 行）：三栏 grid、左头、菜单触发、Layers、工具栏、
    缩放控件、帧标题、restore 按钮。
  - 词条：`pnpm translations` 从 en.po 补齐生成文件——en +32、zh_cn +28、zh_hant +31
    条（F9.4 首次使用的既有键，无新键）。
- 关键语义：
  - 缩放命令统一走画布 handle → `applyViewport`（stateRef + set-view-box + store），
    滚轮/拖动路径不变；fit-all padding 160、fit-selected padding 40、reset 绕当前
    中心落到 zoom 1。
  - rename 由左头提交：Enter 保存、Esc/失焦取消（CLJS 失焦提交，此处按计划改为
    取消，避免误改）；失败恢复旧名并显示 errors.generic。
  - 只读：canEditFile=false 时工具栏隐藏、Rename/写类菜单禁用，选择、缩放、Layers、
    hide UI 仍可用。
  - 帧标题保持屏幕恒定字号；隐藏 frame 不渲染；无网格偏移/图标/内联编辑。
- 与 CLJS 的有意偏差（AD10 + review 修正）：
  1. 右栏是空骨架，无 options toolbox；
  2. 工具栏平铺，无 flyout、MCP/plugins、调试工具；
  3. 主菜单用 drilldown，快捷键仅展示、不安装全局处理；
  4. Select all 只选根子节点；
  5. Layers 无 hover 高亮/隐藏/锁定/重命名/排序；
  6. 帧标题无文本编辑、类型图标与网格偏移；
  7. 无侧栏 resizer 与响应式折叠；
  8. rename 失焦取消（见上）；
  9. UI 状态不入 store——review 修正 AD5，hideUI/showFrameTitles/menu 归 shell，
     layers* 归面板，viewport 归 canvas。
- 验证：`pnpm typecheck`、`pnpm lint` 干净；`pnpm test` 46 文件 1104 例全过（新增
  layers 12、frame titles 9，workspace/workspace-viewport 追加 7）；`pnpm translations`
  成功（en 860/860、zh_cn 728/860、zh_hant 844/860）；`pnpm build` 通过
  （/workspace 22.5 kB，First Load JS 215 kB）。
- 浏览器冒烟：本轮**未执行**（浏览器子代理被取消，且需要登录会话与可写/只读文件）。
  三栏、rename、菜单、缩放、Layers、帧标题、hide UI、F9.2/F9.3 回归与只读拦截均待
  补做；未测 DB revn，不据此宣称通过。
- 下一步：F9.5 绘制工具与样式面板；补浏览器冒烟（含只读文件）。

### 7.28 本轮（2026-10-22，第二十七批：F9.5 计划，无代码）

- 本轮**只出计划，零实现代码**：`.agents/plans/2026-10-22-f9-5-drawing-tools-and-style-panel.md`
  （953 行，`Status: draft`，`Review Log` 为空）。`frontend-nextjs/` 无改动，工作区只剩
  `backend-rust/` 的未跟踪文件。
- 范围（用户拍板）：绘制只做 frame/rect/ellipse 三种框类工具；右栏只做基础样式段——
  隐藏/锁定、不透明度、纯色填充（颜色/不透明度/增删）、纯色描边（颜色/宽度/不透明度/
  增删）与矩形/画板四角圆角。单选可编辑，多选显示 `inspect.multiple-selected`。
  line/arrow/text/image/path/curve 继续禁用，登记为偏差。
- 计划结构：10 个任务 + 3 个检查点——修 `PersistentArrayMap` 计数 → 绘制数学纯模型 →
  `add-obj` transit 编码 → wasm 形状上传桥 → 绘制手势端到端 → 工具栏与外壳工具状态 →
  样式模型 → `updateShapeAttrs` → 样式面板 + CSS + 词条 → 文档与全量验证。
- 只读核对得到的关键结论：
  - `add-obj` 的 `:obj` 必须通过 `schema:shape`：`selrect`/`points`/`transform`/
    `transform-inverse` 与 uuid 字段都要带 transit tag（`#rect`/`#point`/`#matrix`/
    `#shape`），frame 的 `shapes` 是 uuid vector；否则后端只报 "invalid shape found"。
  - wasm 上传不手搭 PAM：复用 transit 编码 + 既有 `decode_str`，得到 keyword 键、UUID 与
    Shape record；新增形状走 `set_object → use_shape(new) → fills/strokes →
    use_shape(parent) → set_shape_children → request_render`，不重建视口。
  - `interop.ts` 的 `PersistentArrayMap` 把条目数传成数组长度（两倍），`values.test.ts`
    与 `sizes.test.ts` 的 mock 固化了同一误解，列为任务 1。
- 有意不做：另外六种绘制工具、frame 吸收既有形状、吸附/像素网格、撤销、插入索引、
  渐变与图片填充编辑、多选批量编辑、绘制快捷键。
- 下一步：`/review-plan` 审计划后 `/implement-plan` 实施；实现完成后再补 7.29 与 F9 状态行
  的完成标记。浏览器冒烟仍未执行，F9.4 的冒烟也待补。

### 7.29 本轮（2026-10-22，第二十八批：F9.5 绘制工具与样式面板）

- 动机：F9.4 的外壳只能浏览与拖动；F9.5 打开创建与改样式的路径——在 /workspace 选
  frame/rect/ellipse 拖拽（或单击）即得真实写入文件的新形状，选中单个形状时右栏给出
  隐藏/锁定、不透明度、纯色填充、纯色描边与圆角编辑，全部经同一条 update-file 写路径
  持久化并由 wasm 立即重绘。
- 交付（均含代码注释登记偏差）：
  - `lib/render-wasm/interop.ts`（+25/-6）：`PersistentArrayMap` 的 `cnt` 改为条目数
    （数组长度 / 2），`_count`、小 map 的 assoc 分支、迭代器与 `equiv` 随之正确；
    `values.test.ts`/`sizes.test.ts` 的 `MockPAM` 同步修正；新增 `interop.test.ts`（3 例）。
  - `lib/workspace.ts`（+30）：`WorkspaceTool`、`WorkspaceDrawTool`、`isDrawTool`、
    `IDENTITY_TRANSFORM`；测试 +3 例。
  - `lib/workspace-draw.ts`（246 行，新）：`rectFromPoints`（10 屏幕像素阈值、Shift
    adjust-ratio、Alt 以起点镜像、反向拖拽归一化）、`clickRect`（100×100 居中）、
    `createDrawShape`（frame/rect/ellipse 的 schema:shape 工厂：selrect/points/transform/
    transform-inverse/parent-id/frame-id/fills，frame 另有 shapes 与 hide-in-viewer）；
    20 例测试。
  - `lib/transit.ts`（+100/-17）：`add-obj` 写路径与 tag 收口——`#shape`、`#rect`、`#point`、
    `#matrix`、uuid 字段、keyword 枚举（type、stroke-style/alignment、stroke-cap-*、
    gradient type）；`encodeShapeValue` 供 wasm 上传复用；测试 +7 例（共 20）。
  - `lib/render-wasm/shape-upload.ts`（98 行，新）：`uploadNewShape`（set_object →
    use_shape(new) → set_shape_children → request_render）与 `applyShapeStyle`
    （hidden/opacity/fills/strokes/r1..r4 入 wasm，blocked 只留编辑器）；8 例测试。
  - `components/workspace-wasm-canvas.tsx`（+347/-32）：`tool`/`onToolChange` props、
    `sendUpdateFile`（从 commitMove 抽出，revn 守卫 + 单飞）、`commitDraw`、draw 指针
    分支（阈值/Shift/Alt/单击）、`updateShapeAttrs`、绘制光标与 memo 收口。
  - `lib/workspace-store.ts`（+23/-1）：`DrawPreview` 与 `drawPreview` slice；
    `components/workspace-viewport-overlay.tsx`：虚线预览框；`styles/workspace.css`：
    预览与样式面板样式（合计 +172 行）。
  - `components/workspace-top-toolbar.tsx`（+46/-23）：move/frame/rect/ellipse 可用，
    其余六个仍 disabled；`components/workspace-shell.tsx`（+34/-12）：`activeTool` 与
    `onToolChange`，只读时回落 move；`components/workspace-right-sidebar.tsx`（+10/-6）：
    `children` 槽替换空占位。
  - `lib/workspace-style.ts`（245 行，新）：填充/描边的不可变增删改、默认值
    （#B1B2B5 / 黑 1px inner solid）、solid 判定、opacity/width/radius clamp、
    `buildStyleChange`（一次 mod-obj，每个属性一个 set）；19 例测试。
  - `components/workspace-style-panel.tsx`（650 行，新）：右栏样式面板——层开关、
    不透明度、填充、描边、圆角五段；单选可编辑，多选 `inspect.multiple-selected`，
    只读全禁用；draft + blur/Enter 提交 + Escape 恢复 + 失败回退；样式见上。
  - 词条：`pnpm translations` 补 17 个既有键（en 877/877、zh_cn 745/877、
    zh_hant 861/877；无新 en.po 键）。
- 关键语义：
  - 绘制：屏幕距离 × zoom > 10 才算拖拽，否则按单击处理；Shift 出正方形/等比，Alt
    以按下点为镜像中心；父级用 `topNestedFrameAt` + `firstValidParent`，新 frame 的
    `hide-in-viewer` 取 `parent-id !== ZERO_UUID`；add-obj 由后端追加到 parent，本地
    `applyAddShape` 完全镜像。绘制结束后工具回落 move（CLJS clear-drawing）。
  - 写路径：样式与绘制共用 `sendUpdateFile` 的 revn 守卫与 `commitPending` 单飞；失败
    `setWorkspaceState({ error })` 且不改模型；wasm 推送在成功之后，wasm 失败只 warn。
  - 样式：fill/stroke 新增一律前插；按 index 删除；非 solid 行只读但可删；圆角四值
    一次性提交；opacity 0..1、width/radius >= 0；circle 不发 radius。
- 与 CLJS 的有意偏差（AD12）：三种框类工具；frame 不吸收既有形状；无吸附/像素网格/
  grow-type；无撤销事务；新形状追加到尾部（无插入索引）；不自动编号（Rectangle/
  Ellipse/Board 重复）；样式面板只做基础段，渐变/图片只读可删；圆角无单角切换；绘制后
  工具回 move、无快捷键；无尺寸/位置、布局、约束、阴影、模糊、导出；多选不批量编辑。
- 验证：`pnpm test` 50 文件 1165 例全过（新增 4 个测试文件 50 例，既有文件 +11 例）；
  `pnpm typecheck`、`pnpm lint` 干净；`pnpm translations` 成功（en 877/877）；`pnpm build`
  通过（/workspace 26.5 kB，First Load JS 221 kB）。
- 浏览器冒烟：本轮**未执行**（无可用登录会话）。待补清单：三种工具拖拽/单击/Shift/
  Alt/取消；绘制后工具回落；重载后形状仍在；填充/描边增删改与圆角重载后一致；隐藏/
  锁定生效；只读文件全禁用；F9.2/F9.3 回归。
- 下一步：先补浏览器冒烟；再做 resize/rotate 手柄、撤销栈与 z-order 插入（7.25 路线），
  然后是 F7.4 workspace 插件代理。F9 已无排期中的下一片。

### 7.30 本轮（2026-10-23，第二十九批：F9.6 resize/rotate 手柄）

- 动机：F9.5 只能创建形状与改样式，选中后无法改变尺寸或角度。F9.6 让覆盖层的八个
  缩放手柄与四个旋转区变成真实手势：拖动边/角时沿反方向固定点缩放，拖动角外旋转区
  时绕选择中心旋转；Shift 锁比例、Alt 以中心缩放、mod 吸附 45°、Shift 吸附 15°。
  释放经同一条 update-file 写路径落盘，wasm 立即重绘。
- 交付（均含代码注释登记偏差）：
  - `lib/workspace-transform.ts`（917 行，新）：矩阵工具（multiply/translate/scale/
    rotate/inverse、点变换、矩阵 record、SVG 字符串）、`selectionGeometry`（单选
    selrect + center-wrapped transform；多选旋转点并集 + identity）、`frameCorners`、
    `resizeHandlePoints`、`rotationZonePoints`、`resizeGesture`（handler 乘数/固定点、
    局部化、noZeros、Shift/比例锁、Alt 中心）、`rotateGesture`（0..360 归一、45/15
    吸附）、`applyTransformToShape`（apply-transform-generic：flip 点积、hypot
    selrect、calculate-transform、rotation 增量、path/bool 走 content）、
    `transformPathBytes`、`buildTransformChanges`、`applyTransformSet`。
  - `lib/workspace-transform.test.ts`（655 行，新）：矩阵、选择框、手柄布局、缩放、
    旋转、apply-transform、路径字节、变更与模型替换，40 例。
  - `lib/workspace-store.ts`（+30/-1）：`TransformPreview` 与 `transformPreview` slice；
    测试 +4 例（初值、写入、复位、通知），既有 reset 用例监听次数 6→7。
  - `components/workspace-viewport-overlay.tsx`（269 行改动）：`selectionGeometry` 驱动
    的选择框；8 个 `pp-overlay-handle-<handler>` 手柄（8/zoom）与 4 个 `pp-overlay-rotate`
    旋转区（20/zoom）；`onResizeStart`/`onRotateStart` props；轮廓与选择框按 preview
    矩阵绘制；只读、无几何或手势进行中时不渲染手柄。
  - `components/workspace-wasm-canvas.tsx`（+374）：`resize`/`rotate` 交互模式、
    `gestureRef` 桥（overlay 的 pointerdown → canvas）、pointer capture、rAF 合并的
    `configureModifiers` + store 预览、修饰键跟随（pointermove + keydown/keyup）、
    释放一次提交、Escape/pointercancel 复位、只读与 ABI 门控、提交成功后的模型替换
    与索引重建。
  - `styles/workspace.css`（39 行改动）：手柄 `pointer-events: all`、
    `touch-action: none` 与八向 cursor；旋转区透明命中面 + crosshair。
  - `lib/render-wasm/shape-upload.ts`（+24/-1）：`uploadShapeGeometry`（每个形状一次
    `set_object`，循环后一次 `request_render`）；测试 +3 例（共 11）。
  - `lib/workspace-move.ts`（5 行改动）：导出 `sameValue`，供变换 diff 复用。
- 关键语义：
  - 预览：按下即写入 identity 预览（手柄立即隐藏），之后每帧用同一世界矩阵驱动 wasm
    modifier 与覆盖层；缩放矩阵是 `tf·T(o)·S·T(-o)·tf⁻¹`（Alt 时 o 取选择框中心），
    旋转矩阵是 `T(c)·R(θ)·T(-c)`。
  - 提交：释放点重算最后一帧；identity 矩阵、空修改集与单飞冲突都不发请求；每个形状
    一条 mod-obj（只带变化的属性）；成功后 `applyTransformSet` 替换模型、重建索引，
    并以 `end_modifiers + clean_modifiers + set_object` 在同一任务交接给 wasm；失败
    只报错并复位预览。
  - 取消：Escape 与 pointercancel 都复位 modifier 与预览且不动 revn；Escape 仍清空
    选择（CLJS interrupt + deselect-all）。
- 与 CLJS 的有意偏差（AD6）：同一世界矩阵作用于选择集及其子树，不做 frame 内约束/
  布局传播；text 不参与；无吸附参考线/像素网格/grow-type/图片填充边界/文本缩放/双轴
  翻转 UI；侧边手柄画小方块而非长条；手柄 cursor 不随 flip 旋转；手势期间手柄隐藏。
- 验证：`pnpm test` 51 文件 1209 例全过（含新增 `workspace-transform.test.ts` 40 例与
  store/shape-upload 的新用例）；`pnpm typecheck`、`pnpm lint` 干净；
  `pnpm translations` 成功（en 877/877）；`pnpm build` 通过（/workspace 29.9 kB，
  First Load JS 224 kB）。
- 浏览器冒烟：本轮**未执行**（无可用登录会话）。待补清单：八个手柄的边/角缩放与
  反向固定点；Shift 锁比例、Alt 中心；四角旋转与 mod/Shift 吸附；多选整体缩放/旋转；
  只读文件无手柄；重载后几何一致；Escape/pointercancel 不落盘；F9.2–F9.5 回归。
- 下一步：撤销栈；z-order 插入；伴随变更（hide-in-viewer/layout-item/组件同步）；
  浏览器冒烟；最后是 F7.4 workspace 插件代理。

### 7.31 本轮（2026-10-23，第三十批：F9.7 撤销/重做）

- 动机：F9.3–F9.6 的写路径都已落盘，却无法回退（§7.25 已登记「撤销缺失」）。F9.7
  补客户端撤销栈：每次提交自动记录一条可反转的 update-file；Ctrl/Cmd+Z 撤销，
  Ctrl/Cmd+Shift+Z（Windows 另加 Ctrl+Y）重做；主菜单 Undo/Redo 同步可用状态。
- 交付（均含代码注释登记偏差）：
  - `lib/workspace-undo.ts`（256 行，新）：`UNDO_LIMIT = 50`；`UndoState { entries, index }`
    （-1 为空）；`pushUndo`（截断 redo 分支、超限丢最旧）；`undoStep`/`redoStep`；
    `invertChanges`（从提交前模型派生反向：mod-obj 倒序写回旧值、add-obj → del-obj、
    mov-objects 按旧父分组、整体倒序遍历）；`applyUpdateChanges`（mod/add/del/mov 本地
    重放，mov 复用 `applyReparent`，del 递归删子树并脱离父 children）。
  - `lib/workspace-undo.test.ts`（313 行，新，15 例）：游标与截断、50 上限、mod 旧值
    倒序、add→del、mov 分组、del 无逆、本地重放（mod/add/del/根级删除/mov）与 move
    round-trip。
  - `lib/transit.ts`（+18/-1）：`UpdateFileDelObjChange`（type/page-id/id）、union 成员与
    `del-obj` 编码；`transit.test.ts` +1 例。
  - `lib/render-wasm/shape-upload.ts`（+67）：`uploadChangedShapes`——先对受影响父级
    `use_shape` + `set_shape_children`，再对仍存在的 shape `set_object`，最后一次
    `request_render`；测试 +5 例（mod/add/del/mov/缺失形状）。
  - `lib/workspace-store.ts`（+17/-2）：`canUndo`/`canRedo` 与 `setUndoAvailability`
    （值不变时不发通知）；`workspace-store.test.ts` +2 例，reset 用例补两字段并把
    通知数 7→8。
  - `components/workspace-wasm-canvas.tsx`（+129/-1）：`undoRef` 栈与 `historyRef` 命令；
    `sendUpdateFile(changes, recordUndo = true)` 在**请求前**从旧模型反转换（无法反转的
    提交不落盘），成功后 push；`WorkspaceCanvasHandle` 增 `undo`/`redo`；加载 effect
    起点重置栈；`performHistory` 发送 → 本地重放 → wasm 同步 → 移动游标 → 恢复选择/
    清悬停；快捷键与 cleanup（清栈并把菜单置灰）。
  - `components/workspace-main-menu.tsx`（+13/-8）：Undo/Redo 接 canvas handle，按 store
    的 `canUndo`/`canRedo` 禁用，快捷键标签 Cmd/Ctrl+Z 与 Shift+Z。
- 关键语义：
  - 一次提交一条目：移动+重父级、一次绘制、一次样式修改、一次变换各一条；零变更、
    请求失败与单飞冲突不记录；新提交截断 redo 分支；最多 50 条。
  - undo/redo 各发一次 update-file（`recordUndo = false`），成功后本地重放同一 changes，
    再 `uploadChangedShapes` 交给 wasm；失败只报 store error，栈、模型与选择不动。
  - 选择：撤销回到提交前选择，重做回到撤销前的选择（undo 成功时写入 `selectionAfter`）；
    已删除的 id 被过滤；悬停状态清空。
  - 删除的 wasm 同步：render-wasm 没有删除 API，`del-obj` 靠父 `children` 移除后
    `request_render` 停止绘制；根级形状同样从 ZERO_UUID 根的 children 脱离。
- 与 CLJS 的有意偏差（代码注释均登记）：1）栈按页面加载持有，切换页面/重载即清空，
  不是文件级全局栈；2）无 undo transaction/group（F9 写路径都是离散提交）；3）
  `selection-after` 在撤销时记录，而非提交时。
- 验证：`pnpm test` 52 文件 1232 例全过（新增 `workspace-undo.test.ts` 15 例，既有文件
  +8 例）；`pnpm typecheck`、`pnpm lint` 干净；`pnpm build` 通过（/workspace 31.3 kB，
  First Load JS 225 kB）。
- 浏览器冒烟：本轮**未执行**（无可用登录会话）。待补清单：移动/绘制/样式/变换各自
  撤销与重做；多步撤销后新编辑截断 redo；51 步后最旧条目丢弃；撤销删除后形状从画布
  消失、重做恢复；选择恢复；只读文件不产生条目；F9.2–F9.6 回归。
- 下一步：z-order 插入；伴随变更（hide-in-viewer/layout-item/组件同步）；浏览器冒烟；
  最后是 F7.4 workspace 插件代理。

---

### 7.32 本轮（2026-10-23，第三十一批：F9.8 z-order 插入）

- 动机：§7.25 AD8 与 §7.29 AD12.5 都登记了「插入位置省略 index、追加尾部」，
  CLJS 的 bring-forward/front/backward/back 四条命令因此缺失；F9.7 的 mov 反转还
  按旧父批量尾插，撤销会丢失层叠位置。F9.8 补齐 index 全链路与四条命令。
- 交付（均含代码注释登记偏差）：
  - `lib/workspace-order.ts`（96 行，新）：`insertChildren` 逐步镜像
    `app.common.data/insert-at-index`：split-at 钳制 index → 前后两半移除 incoming
    → before + incoming + after（index 0 为底层、尾部为顶层）；
    `buildVerticalOrderChanges` 镜像 `vertical-order-selected` 的快照索引：`:top`
    = count、`:up` = current+2、`:down` = max(0, current-1)、`:bottom` = selection
    内序号；每个 shape 一条 mov-objects，带 index。`workspace-order.test.ts`
    （110 行，新，9 例）。
  - `lib/transit.ts`（+16/-8）：add-obj 与 mov-objects 各加可选 `index`；编码走
    `keywordMap`（undefined 自动丢弃），append 仍不带键；`transit.test.ts` +2 例。
  - `lib/workspace-draw.ts`（+14/-4）：`applyAddShape` 增可选 index（id 已存在则
    不动）；`workspace-draw.test.ts` +1 例。
  - `lib/workspace-move.ts`（+15/-7）：`applyReparent` 增可选 index；同父重排由
    insertChildren 先移除再插入，与 process-change 一致；`workspace-move.test.ts`
    +2 例（跨父插入、同父重排）。
  - `lib/workspace-undo.ts`（+46/-17）：`applyUpdateChanges` 的 add-obj/mov-objects
    传 index；`invertChanges` 的 mov 改为每个 shape 一条，带旧父与旧 index，按旧
    父/索引升序输出（批量尾插会丢层叠）；`workspace-undo.test.ts` +3 例（含同父
    z-order round-trip 与多 shape 堆叠恢复）。
  - `components/workspace-wasm-canvas.tsx`（+67）：`orderRef` 与
    `WorkspaceCanvasHandle.orderSelection`；`performOrder` = 构建 changes →
    `sendUpdateFile`（一条撤销）→ 本地重放 → `uploadChangedShapes`；Ctrl/Cmd+↑/↓
    与 Shift 变体（idle、非表单、只读不响应）；cleanup 清命令引用。
  - `components/workspace-main-menu.tsx`（+38/-5）：Edit 组在 Undo/Redo 后加分隔线
    与四项（Bring forward / Bring to front / Send backward / Send to back），标签
    用 `workspace.shape.menu.*`，快捷键用
    `commandToTooltip("command[+shift]+up/down")`，`!canEdit || !hasSelection` 禁用。
  - `lib/translations/*.ts`（各 +4）：`pnpm translations` 重新生成（en 877→881）。
- 关键语义：
  - index 0 = 父 children 最底层，append = 顶层；`insert-at-index` 先 split 再移除
    待插 id，所以同父重排的 index 按移动前的列表解释（CLJS 的 `:up` 用 current+2
    正是如此）。
  - 四条命令与 CLJS 一致：Top/Bottom 一次跨越全部兄弟，Forward/Backward 只交换一
    格；多选 Bottom 按选择顺序自底向上保留相对次序；已到极限时仍发一条 no-op
    change（CLJS 也不比较位置）。
  - 撤销：mov 反向按每个 shape 的旧 index 恢复，[A,B,C,D] 移走 B、D 后撤销回到
    [A,B,C,D]；同父 z-order 重排也可逆。
  - 绘制仍尾插：CLJS 普通帧的 drop-index 为空（只有 flex/grid 计算），因此这与
    CLJS 一致；add-obj 的 index 通道留给后续布局切片。
- 与 CLJS 的有意偏差（代码注释均登记）：1）父级缺失的 shape 直接跳过（CLJS 会发
  nil parent 的 change 由后端丢弃）；2）z-order 命令不进 undo transaction（F9.7 的
  一请求一条目已覆盖）；3）settings/shortcuts 页面尚未登记 workspace 命令，主菜单
  内联标签为准。
- 验证：`pnpm test` 53 文件 1249 例全过（新增 17 例）；`pnpm typecheck`、`pnpm lint`
  干净；`pnpm build` 通过（/workspace 31.8 kB，First Load JS 226 kB）。
- 浏览器冒烟：本轮**未执行**（无可用登录会话）。待补清单：四条命令的层叠变化与
  wasm 重绘；同父/跨帧撤销与重做；多选 Bottom；只读文件不响应；F9.2–F9.7 回归。
- 下一步：伴随变更（hide-in-viewer/layout-item/组件同步）；浏览器冒烟；最后是 F7.4
  workspace 插件代理。

---

### 7.33 本轮（2026-10-23，第三十二批：F9.3 伴随变更）

- 动机：§7.25 AD5 登记了 generate-relocate 的伴随变更缺失——移动只发 mov-objects 与几何
  mod-obj，帧入帧不隐藏、离开 flex/grid 不清理 layout-item、组件实例进出的
  component-root 不维护。本轮补齐四类伴随变更（关闭 AD5），并让撤销与 transit 支持它们。
- 交付（均含代码注释登记偏差）：
  - `lib/workspace-component.ts`（151 行，新）：`isRootShape`/`isInComponentCopy`/
    `isInstanceRoot`/`isSubinstanceHead`/`getInstanceRoot`/`getChildHeads`/
    `getChildrenIdsWithSelf`/`componentsNestingLoop`；`isInstanceHead` 复用
    `workspace-selection`；walks 带 visited 集防环。
  - `lib/workspace-layout.ts`（190 行，新）：flex/grid/行列/auto/fill/absolute 谓词、
    `changeHSizing`/`changeVSizing`、`layoutItemAttrsToRemove`（9 属性 + 条件 h/v
    sizing）、`LAYOUT_ITEM_TOKEN_KEYS` 与 `unapplyLayoutItemTokens`。
  - `lib/workspace-relocate.ts`（206 行，新）：`OperationList` 按 shape 汇总 set 操作；
    `childrenAfterMove` 复刻 mov 后的子列表；`buildRelocateChanges` 按 generate-relocate
    顺序生成 layout-item/token → hide-in-viewer → component-root → sizing → mov-objects。
  - `lib/workspace-move.ts`：`reparentRoots` 补 copy 父、absolute 同父、layout 帧三条
    清理分支；新增 `isValidMove`（形状存在、目标不在子树、组件嵌套环、双侧非 copy）；
    `applyReparent` 改为全有或全无；删除 `buildReparentChange`（drop 统一走 relocate）。
  - `lib/workspace-undo.ts`：`invertChanges` 对旧模型缺失属性输出 `val: null`；
    `applyUpdateChanges` 把 null 当删除（后端 set-shape-attr 的 dissoc），缺失属性
    no-op。撤销 relocate 提交时 hide-in-viewer/component-root 会真正删除。
  - `lib/transit.ts`：`KEYWORD_VALUE_KEY` 增 `layout-item-h-sizing`/
    `layout-item-v-sizing`，枚举按关键字发送（后端 ::sm/one-of）。
  - `components/workspace-wasm-canvas.tsx`：`commitMove` 生成 relocate 并随同一请求发送；
    本地模型用 `applyUpdateChanges` 应用；relocate 非空时 wasm 走 endModifiers +
    cleanModifiers + uploadChangedShapes（先父 children 再 set_object），空时仍走几何增量。
  - 测试：`workspace-component.test.ts`（155 行，9 例）、`workspace-relocate.test.ts`
    （388 行，15 例）；`workspace-move.test.ts` 净增 6 例（清理分支、isValidMove、全有或
    全无）；`workspace-undo.test.ts` +3（nil 反向、nil 删除、relocate round-trip）；
    `transit.test.ts` +1（枚举与 nil round-trip）。
- 关键语义：
  - hide-in-viewer 只给「帧根、目标非 ZERO、目标本身是帧」的移动置 true；已为 true 不
    重发。
  - layout-item 仅在目标不是 flex/grid 时清理：删除存在的 9 个属性；applied-tokens 只删
    `layout-item-min/max-w/h` 与 `m1..m4`，其余保留；shape 自身是布局且该轴非 fill 时
    保留 h/v sizing（嵌套布局仍受父级约束）。
  - sizing：父级集合 = 目标 + 每个 root 的旧父（去重）；children 用移动后的列表，子属性
    读原始模型。`changeHSizing` 过滤绝对/隐藏子（列 every?、行 some）；`changeVSizing`
    不过滤（列 some、行 every?）；空列表的 every? 为 true——均为 CLJS 原样。
  - 组件：目标在实例内（`getInstanceRoot` 非空）→ 移动子树逐 shape 删 component-root；
    目标在实例外 → `getChildHeads` 补 true（含自身，遇 head 停止）。两分支互斥。
  - `isValidMove` 对齐后端：目标在子树内、components-nesting-loop、旧父或目标为 copy 时
    整体拒绝；roots 先过滤再生成伴随变更，避免后端丢 mov 后留下脏伴随。
  - mov-objects 始终最后，roots 反序，不带 index（尾插）。
- 与 CLJS 的有意偏差（代码注释均登记）：1）swap-slot 未做（touched group 尚未编码）；
  2）空组清理/mask/detach/deroot/reroot 未发——detach 在 CLJS 不可达，deroot/reroot
  与两条 component-root 规则等价；3）constraints、grid cell、blocked、variant、
  resize-parents 仍留给后续切片；4）每个 shape 一条 mod-obj 代替 update-shapes 聚合
  （操作互不重叠）；5）isValidMove 预过滤与 applyReparent 全有或全无是有意收紧。
- 已知限制：drop 仍无 index，布局内的直接子级拖放按尾插解释（CLJS 会传 drop-index）；
  布局重排因此可能改变层叠，待 drop-index 切片。
- 验证：`pnpm test` 55 文件 1283 例全过（本轮 +34）；`pnpm typecheck`、`pnpm lint`
  干净；`pnpm build` 通过（/workspace 33.1 kB，First Load JS 228 kB）。
- 浏览器冒烟：本轮**未执行**（无可用登录会话）。待补清单：帧拖入帧后 viewer 隐藏；
  拖出 flex 后 layout-item 属性与 token 消失；flex 父/子 sizing 翻 fix；组件实例内外
  拖动后的 component-root 与图层结构；撤销/重做上述四类；只读文件不响应；F9.2–F9.8 回归。
- 下一步：drop-index（布局内插入与重排）；浏览器冒烟；最后是 F7.4 workspace 插件代理。

### 7.34 本轮（2026-10-23，第三十三批：drop-index）

- 动机：§7.33 留下一条已知限制：drop 仍无 index，布局内的直接子级拖放按尾插解
  释，重排会改变层叠结构。本轮接入 CLJS 的 drop-index（flex 布局的插入槽），让拖入
  与绘制都按指针位置插入，并让同父重排走 mov-objects 的 index 分支。
- 交付（均含代码注释登记偏差）：
  - `lib/workspace-drop.ts`（119 行，新）：`dropIndexForFrame(objects, frameId,
    point)`，仅 flex；按子形状主轴中心切分单行流，正常方向映射 `listIndex + 1`、
    末端映射 0，反向（`row-reverse`/`column-reverse`）映射 `listIndex`、末端映射
    children 数；隐藏与 absolute 子形状不参与流，但仍占列表槽位。
  - `lib/workspace-relocate.ts`：`buildRelocateChanges` 增第 5 参 `dropIndex`
    （默认 null）；`childrenAfterMove` 对同父用 `insertChildren` 得到重排后的子列表
    （sizing 计算因此看到真实顺序）；mov-objects 在 index 非空时带 `index`。
  - `lib/workspace-move.ts`：`applyReparent` 的无 index 分支改按 helpers.cljc 的
    `append-at-the-end`（已存在则保持原位），修掉同父无 index 时父列表重复 id 的
    旧隐患，与后端一致。
  - `components/workspace-wasm-canvas.tsx`：`commitMove` 以释放点调用
    `dropIndexForFrame` 并随 relocate 发送；`commitDraw` 增按下点参数，flex 父时把
    同一 index 写进 add-obj 与本地 `applyAddShape`（对应 CLJS box/curve/line 的
    initial 点取 index）。
  - 测试：`workspace-drop.test.ts`（172 行，7 例：正常/反向/行列、中心边界、
    hidden/absolute、selrect 回退、缺失与无几何）；`workspace-relocate.test.ts` +1
    （mov 带 index）；`workspace-move.test.ts` +1（同父无 index 保持原位）。
- 关键语义：
  - 主轴：`row`/`row-reverse` 用 x，`column`/`column-reverse` 用 y；中心优先取
    selrect，缺失时用 x/y + width/height。
  - 槽位：按中心升序取第一个 `center >= pointer` 的流子形状；正好落在中心归前半
    （与 CLJS seek 先命中 start-half 一致）。无命中时正常方向回 0（列表头），反向回
    children 数（列表尾）。
  - 空流（无子、全隐藏/absolute、全无几何）与非 flex 返回 null，调用方保留尾插。
  - index 按 `parent.shapes` 完整列表计数，因为 insert-at-index 操作该列表；CLJS
    的 enumerate 基于去 hidden 后的列表。
- 与 CLJS 的有意偏差（代码注释均登记）：1）只做单行主轴，wrap 多行、gap 半区、
  帧旋转/翻转（CLJS 用 transform-inverse 转点）与 grid 的 drop-cell 未做；2）绘制
  与拖动的 index 都取世界轴，旋转帧按轴对齐近似；3）多选 roots 仍按选择顺序，
  CLJS 的 order-by-indexed-shapes 未引入。
- 已知限制：grid 同父重排仍无 cell/index，退化为保持原位（不再重复 id）；旋转帧内
  的插入槽可能偏移；浏览器插入指示线尚未绘制（CLJS 有 drop overlay）。
- 验证：`pnpm test` 56 文件 1292 例全过（本轮 +9）；`pnpm typecheck`、`pnpm lint`
  干净；`pnpm build` 通过（/workspace 33.4 kB，First Load JS 228 kB）。
- 浏览器冒烟：本轮**未执行**（无可用登录会话）。待补清单：flex row/column 与反向
  方向拖入子形状到不同槽位；同父直接子级拖放重排（层叠与视觉一致）；绘制 rect/
  ellipse/frame 到 flex 不同槽位；非 flex/空布局仍尾插；撤销/重做插入与重排；
  只读文件不响应；F9.2–F9.8 与 §7.33 伴随变更回归。
- 下一步：浏览器冒烟；grid drop-cell 与插入指示线（如需）；最后是 F7.4 workspace
  插件代理。

---

### 7.35 本轮（2026-10-26，第三十四批：属性面板样式不生效）

- 问题：样式面板改不透明度或点隐藏后，面板与 store 立即变化，画布像素不动。
- 定位（运行时取证，非推断）：Playwright 打开文件、画矩形、改不透明度 40、点隐藏，
  同时记录控制台与画布截图 sha1。面板值 40、按钮文案变「显示」，画布 hash 完全
  不变，无 `role="alert"`。控制台给出真因：
  `render-wasm: $APP["$app$render_wasm$api$set_shape_opacity$$"] is not a function`
  （hidden 与 children 的两条同理）。
- 根因：`$APP` 是 shadow-cljs 的选择性导出对象。本构建里
  `set_shape_children`、`set_shape_fills`、`set_shape_strokes`、
  `set_shape_opacity`、`set_shape_hidden`、`set_shape_corners` 只有顶层 var
  （`public/js/shared.js` 里是 `var $app$render_wasm$api$xxx$$=function(...)`），
  没有 `$APP.<key>=` 导出赋值；`set_object`、`use_shape`、`request_render`、
  `decode_str`、`uuid_parse` 有。`interop.call` 因此抛错，调用方 catch 成
  `console.warn`，文件与本地模型都已接受改动，只有 wasm 侧没收到。
- 修复（`lib/render-wasm/shape-upload.ts` 三条路径统一走 `set_object`）：
  - `applyShapeStyle(app, shape, attrs)`：整条已合并的 shape 重传。`set_object`
    的 base props 含 opacity/hidden/r1..r4，host attrs 含 fills/strokes，一次 FFI
    覆盖全部样式字段；不再需要逐项 setter。
  - `uploadNewShape(app, shape, parentShape)`：新 shape 一条，父记录一条（父的
    children 列表随记录写入），再用 request_render 收尾。根父在模型里没有记录时
    跳过第二条。
  - `uploadChangedShapes`：父节点改为整条 `set_object(after[parentId])`，并把
    已在父集合里的 id 从 shapes 集合移除，避免重复写。
  - `interop.ts` 删除六个未导出的 KEY，注释改为记录实测结论；`useShape` 也一并
    删除（改后无消费者）。`cljsValue` 与其测试随细粒度 setter 一起移除。
  - `workspace-wasm-canvas.tsx`：`updateShapeAttrs` 把 `nextShape` 传给
    `applyShapeStyle`；`commitDraw` 传 `next[parentId]` 而非 children 数组。
  - 测试：`shape-upload.test.ts` 改为只 stub `set_object`/`request_render`，断言
    调用序列与 payload（新 shape、父 children、样式整条重传、blocked-only 不写）。
- 验证：`pnpm test` 56 文件 1293 例全过；`pnpm typecheck`、`pnpm lint` 干净；
  `pnpm build` 通过（/workspace 33.3 kB）。浏览器复测：改不透明度 40 后 +120ms
  画布 hash 已变（`6165bb3c5238 → 7741f6d1444d`），点隐藏再变
  （`→ e03623124235`），无 alert、无 wasm 报错；新画的矩形也可见。
- 已知限制（既有，未随本轮扩大）：画布没有 Delete 快捷键；撤销「在根下新增」时
  父为页面根，不在 objects 模型里，`uploadChangedShapes` 无法写根 children，被删
  形状可能残留在画布上。两件都属 F9.5/F9.7 的后续补齐项。
- 与 CLJS 的有意偏差：CLJS 的增量路径 `set-wasm-attr!` 逐 key 调细粒度 setter，
  本实现改为整条记录重传。代价是每次样式提交多序列化一个 shape；当前面板在
  blur/Enter 提交，不是连续拖动，开销可接受。好处是不依赖未导出的 FFI。

### 7.36 本轮（2026-10-26，第三十五批：F9.9 尺寸/位置与阴影模糊）

- 目标：右栏样式面板从「不透明度/填充/描边/圆角」扩到「尺寸/位置/旋转 + 阴影 +
  模糊」。F9.9 分三批，本批为第一批（单形状）；布局/约束第二批，多选批量第三批。
- 新增 `lib/workspace-geometry.ts`（17 例）：`geometryOf` 给出面板读数
  （x/y 取 points 包围盒左上，宽高取 selrect，rotation 取存储值），
  `geometryEditable` 用 `isTransformableShape` 与 selrect 双重门禁，
  `buildGeometryChange` 按「绕 selrect 中心旋转 → 以 points[0] 为定点做世界轴缩放 →
  平移落到目标 x/y」合成一个世界矩阵，再走 `transformShapePatch` 与
  `buildStyleChange`，目标与现状相同则返回 null。
- `lib/workspace-style.ts` 增阴影/模糊纯函数（该文件测试 32 例）：
  `shadowsOf`/`addShadow`（前插，默认 drop-shadow、黑 0.2、4/4、blur 4、spread 0）、
  `removeShadow`、`withShadowNumber/Style/Hidden/Color/Opacity`、
  `shadowsPatch`（空列表 → null）、`blurOf`/`addBlur`/`withBlurValue`/`withBlurHidden`。
  值都夹在 `schema:shadow` 与 `schema:blur` 范围内，颜色只改嵌套 `color`/`opacity`
  并保留 refs。
- 写路径语义：`set` 的 val 为 null 等于删除属性（后端
  `ctn/set-shape-attr` 的 dissoc）。删最后一个阴影、删模糊都发 null；
  `workspace-wasm-canvas.tsx` 的 `updateShapeAttrs` 本地合并同步改成「null/undefined
  即 delete」，否则模型里会留 null 键。
- `applyShapeStyle` 的白名单补 `shadow`/`blur`（含 null）：不补的话阴影与模糊只进
  模型不进画布。新增 2 例断言 `drop-shadow` 以关键字出线、nil 删除仍重传整条记录
  （`shape-upload.test.ts` 19 例）。
- `lib/transit.ts` 的 `KEYWORD_VALUE_KEY` 加 `style`：阴影的 `:style` 是枚举，
  留字符串会被后端 `::sm/one-of` 拒。
- 画布句柄增 `updateShapeGeometry(id, target)`：门禁 → 构 change（null 直接成功）
  → `sendUpdateFile` → 重读模型后 `applyUpdateChanges` → 更新 objects/index/store →
  `uploadShapeGeometry`（整条 set_object）。
- 面板：`run` 泛化为接受 action，新增 `commitMeasureDraft` 走几何句柄；新增
  尺寸块（W/H/X/Y/Rotation 两列网格，rotation −359..359，单位 °）、阴影段
  （标题 + 加号；每行 style 下拉、隐藏勾选、删除，其下颜色/不透明度/偏移/模糊/
  扩展 6 格）与模糊段（无值时给加号；有值时值 + 隐藏 + 删除）。
- 配套：`styles/workspace.css` 增 `.pp-workspace-style-grid`、`--shadow`、
  `-shadow-head`、`-select`、`-check`、`row--blur` 与 disabled 态；
  `pnpm translations` 重新抽取（901 键，en/zh_cn/zh_hant 同步）。
- 与 CLJS 的有意偏差：measures 无比例锁、帧预设与布局禁用；阴影一行一条并带
  样式下拉（CLJS 是折叠行）；模糊只有 layer blur（background-blur 属新渲染开关）；
  多选仍只显示提示文案。尺寸块对 text/svg-raw/blocked 类型隐藏，因为本切片不重算
  position-data。存储 rotation 归一在 [0,360)，输入框仍取 −359..359。
- 验证：`pnpm test` 57 文件 1325 例全过；`pnpm typecheck` 退出 0；`pnpm lint`
  无告警；`pnpm build` 通过（/workspace 35.5 kB，First Load JS 230 kB）。
  本轮未做浏览器复测。
- 已知限制：布局/约束/网格/导出段仍未实现；阴影逐条编辑，无「全部移除」按钮；
  文本与 svg-raw 的几何只读；多选批量编辑在第三批。
- 下一步：第二批做布局与约束段（含 flex 子项的定位/尺寸禁用规则），第三批做
  多选批量编辑。

### 7.37 本轮（2026-10-26，第三十六批：F9.9 布局/约束段与多选批量编辑）

- 目标：F9.9 的第二、三批。样式面板补「布局」「布局项」「约束」三段，并把多选的
  「N selected」提示换成批量编辑面板。
- 新增 `lib/workspace-layout-attrs.ts`（27 例）：枚举表与属性清单照
  `common/.../types/shape/layout.cljc` 的 `layout-attrs` / `layout-child-attrs` 抄；
  `layoutValues` 按 `initial-flex-layout` / `initial-grid-layout` 补默认值，缺键的
  记录也读出编辑器会创建的值。`layoutPatch` 建 flex/grid 初始值，
  `removeLayoutPatch` 把全部键发 null。`gapPatch` / `paddingPatch` / `marginPatch`
  每次发完整 map，`trackPatch` / `tracksPatch` 管 grid 轨道。约束面：
  `constraintsOf` 按 `default-constraints-h/v` 取值（父为 frame → left/top，否则
  scale），`inFrameForConstraints` 用 parent-id ≠ ZERO_UUID 判断，
  `fixedScrollVisible` 只给 first-level 子级返回真。`measureLocks` 复刻
  `menus/measures.cljs` 的三条禁用规则。
- 新增 `lib/workspace-multi.ts`（13 例）：`sharedValue` / `sharedFlag` 给 mixed
  判定；`flagUpdates`、`opacityUpdates`、`radiusUpdates`（只对 rect/frame）、
  `shadowAddUpdates` / `shadowClearUpdates`、`blurAddUpdates` / `blurClearUpdates`、
  `constraintUpdates`、`sizingUpdates` 各返一个 `{id, attrs}` 列表。每个形状拿自己
  的补丁与自己的新 uuid，阴影/模糊的 id 不会在形状之间串。
- 新增 `components/workspace-style-field.tsx`：把面板原有的 `DraftField`、数值与
  颜色读取函数、草稿钩子抽出，另加 `SelectField`。`useDraftFields` 保留「同一文本
  只发一次」（Enter 失焦会再触发一次 blur）与 send 落定后丢草稿的行为；新段与多选
  面板共用同一套提交语义。
- 新增 `components/workspace-layout-options.tsx`（800 行，三段）：
  - 布局（只对 frame）：无 layout 时两个按钮建 flex/grid；有 layout 时给类型下拉
    （切换即按初始值重建）、方向、align items、wrap（flex）或 justify items
    （grid）、align content、justify content、gap 类型与值、padding 类型与值；
    grid 再给行/列轨道列表（类型下拉 + 数值或 Auto + 增删）。
  - 布局项（父级有布局时）：h/v sizing、align-self、absolute、margin 与 min/max
    宽高；min/max 清空即发 null 删除（schema 里可选）。
  - 约束（parent 不是根板时）：h/v 两个下拉用 `workspace.options.constraints.*`
    目录标签；first-level 子级多一个 fixed-scroll 勾选。
- 新增 `components/workspace-multi-options.tsx`（377 行）：N selected 标题、
  隐藏/锁定、不透明度、圆角、阴影加/清、模糊加/清、约束、布局项 sizing。混合值用
  两套表达：输入框留空并以 `settings.multiple` 作 placeholder，下拉插一个禁用的
  mixed 选项。
- 画布句柄增 `updateShapesAttrs(updates)`：一次 `sendUpdateFile` 带 N 个 mod-obj，
  本地用 `applyUpdateChanges` 镜像（null 即删键），重建索引与 store，再对属性会被
  渲染器读取的子集调一次 `uploadChangedShapes`。`updateShapeAttrs` 语义不变。
- `lib/render-wasm/shape-upload.ts`：样式白名单提为导出函数 `attrsWriteStyle`，
  前缀表加 `layout`（覆盖 `layout-item-*`）与 `constraints-`，`fixed-scroll` 单列。
  不补的话布局与约束只进模型不进画布。测试 21 例（+2）。
- 面板：单形状时按条件插入三段（布局 = frame；布局项 = 父级有布局；约束 = 父级
  不是根板），measures 的 x/y 与 W/H 改用 `measureLocks` 禁用。
- 与 CLJS 的有意偏差：
  - wire 的 `set` 整体替换值，CLJS 的 `update-layout` 用 `d/patch-object` 深合并。
    所以这里每个 map 都发完整键（padding 必带 p1..p4，gap 必带两值），否则
    `schema:layout-padding` 的必填键会拒。
  - `remove-layout` 连 grid 键一起清。CLJS 的 `layout-keys` 只列 flex 键（上游
    遗漏），删掉 grid 布局会留下 `layout-grid-*`。
  - 枚举标题硬编码英文，与 `layout_container.cljs` 的做法一致（上游多数用图标
    title，po 里没有这些键）。
  - 不移植 reflow，也没有 grid cells 编辑与「edit grid」模式。
  - 多选批量只覆盖单形状面板已有的属性；fills、strokes 与逐条阴影/模糊仍走单选。
- 已知限制（本轮明确记录）：
  - 布局属性会落库并随 `set_object` 进 wasm，但客户端不重算子级位置。视觉重排要
    等父级下一次 modifier（拖动子级、缩放父级），因为 `reflow_flex_layout` /
    `reflow_grid_layout` 只在 modifier 管线里跑，`set_object` 不重排。
  - 约束同理：属性存进去，resize 不套用（`lib/workspace-transform.ts` 明确只变换
    选区，不传播约束与布局）。
  - 网格布局的 `layout-grid-cells` 没有编辑入口，轨道只改 `layout-grid-rows` /
    `layout-grid-columns`。
- 验证：`pnpm test` 59 文件 1367 例全过；`pnpm typecheck` 退出 0；`pnpm lint`
  无告警；`pnpm build` 通过（/workspace 40.5 kB，First Load JS 236 kB）；
  `pnpm translations` 重新抽取（928 键，en 全量，zh_cn 796、zh_hant 912，其余
  回落英文）。本轮未做浏览器复测。
- 下一步：F9.9 余下的是 grid cells 与布局 reflow 的移植（要做可视化重排才需要），
  以及 resize 的约束传播。

### 7.38 本轮（2026-10-26，第三十七批：F9.10 resize/rotate 的子级传播与约束）

- 目标：补 7.37 登记的第一条已知限制。此前的 resize/rotate 只给「选区 + 整棵子树」
  同一个世界矩阵，`constraints-h/v` 存了但永远不生效。
- 新增 `lib/workspace-constraints.ts`（27 例，含 1 例 cycle 防御）：
  - `constraintAxisMap` 是 `constraint-modifier` 的单轴版，用父级 selrect 的前后差
    把约束折成 `x' = scale*x + offset`：left/top 保起始偏移，right/bottom 保结束
    偏移，leftright/topbottom 两侧都保（子级跟着父级一起长），center 保中心偏移，
    scale 直接跟随父级自身的映射（`offset = afterStart - scale*beforeStart`，父级
    起点移动时也对齐）。
  - `constraintChildMatrix` 合并两轴；未知约束值返回 null，调用方退回手势矩阵。
    「约束不改变子级」返回单位矩阵，子级真的不动，不会退化成跟随手势矩阵。
  - `gestureEntries(objects, roots, matrix, rotationDelta, accepts?)` 产出一次手势
    的全部 `{id, matrix, rotation}`：选区按手势矩阵，容器的直接子级按约束矩阵，更
    深的层级沿用最近祖先的矩阵；有 rotationDelta 时整棵子树刚性旋转并带上角度增量。
    `accepts` 与手势的变换集合过滤同一批形状（text 子级仍保持几何，见 7.30 AD6）。
- 默认值照 `default-constraints-h/v`：父级是 frame 的第一层子级 left/top，其余
  scale。布局 frame 的流式子级按 `calc-child-modifiers` 强制 left/top（不移植
  reflow，所以只能保住偏移）；`layout-item-absolute` 与 hidden 的子级按自己的约束。
- `lib/workspace-transform.ts`：新增 `TransformEntry`、`transformEntries`、
  `buildTransformEntryChanges`、`applyTransformEntries`，按 id 去重且首个条目生效；
  删掉只能传单一矩阵的 `buildTransformChanges` / `applyTransformSet`。
- `lib/workspace-geometry.ts`：把面板 x/y/W/H/旋转的矩阵计算抽成
  `geometryTransform`，`buildGeometryChange` 改为在它上面取补丁，语义不变。
- 画布：手势状态里 `ids`（扩张后的集合）改为 `roots`（按下时的选区）。预览与提交
  都走 `gestureEntries`，所以拖动中看到的子级位置就是落下后的位置；
  `updateShapeGeometry` 复用同一入口，面板改帧尺寸/角度也会带动子级。一次
  `sendUpdateFile` 带全部 mod-obj，撤销自动覆盖子级。
- 与 CLJS 的有意偏差：
  - 只有轴对齐容器（rotation 0、无 flip）按约束铺开，旋转或翻转的形状把手势矩阵
    交给子级。CLJS 在父级坐标系里对子级四边形运算，而 shell 只存六元变换，表达
    不了「旋转子级做非等比缩放」的错切。
  - 约束逐层生效：旋转根的孙子级仍按自己那个轴对齐父级的约束算。
  - 约束作用在子级 selrect 上，因此子级自身带旋转时沿世界轴缩放（与 7.36 面板
    尺寸字段同一种取舍）。
- 已知限制（本轮明确记录）：
  - 布局 frame 仍不 reflow（见 7.37），所以布局子级只保偏移，不会被布局重新排版。
    更正（7.39）：这条只对 shell 自算路径成立；wasm 的 `propagate_modifiers`
    一直会 reflow，本轮已改走那条路径。
  - 没有 modifier 链与 `ignore-constraints`：shell 从不单独变换容器本身。
- 验证：`pnpm vitest run` 60 文件 1395 例全过；`pnpm typecheck` 退出 0；
  `pnpm lint` 无告警；`pnpm build` 通过（/workspace 41.2 kB，First Load JS 237 kB）。
  本轮未做浏览器复测。
- 下一步：布局 reflow 与 grid cells 的移植（视觉重排需要）；之后补浏览器冒烟
  （7.25 路线），最后是 F7.4 workspace 插件代理。

### 7.39 本轮（2026-10-26，第三十八批：F9.11 布局 reflow，约束与重排统一走 wasm）

- 调研结论（先查后写）：布局重排与约束的唯一算法在渲染器。
  `render-wasm/src/shapes/modifiers.rs` 的 `propagate_modifiers` 把 identity 矩阵当作
  reflow 标记；`propagate_children` 按形状类型选约束（布局 frame 的流式子级强制
  left/top、绝对定位子级用自己的、普通 frame 用 left/top、group 用 scale），
  `constraints.rs` 算缩放与位移，`reflow_flex_layout` / `reflow_grid_layout` 负责
  重排，layout reflow 按深度降序执行。CLJS 的 `update-layout-positions` 只是发
  `(ctm/reflow-modifiers)` 再把返回矩阵写回。F9.10 的
  `lib/workspace-constraints.ts` 因此是与 wasm 重复的实现，本轮降级为「wasm 缺
  `_propagate_modifiers` 时的兜底」。
- 新增 `lib/render-wasm/propagate.ts`（13 例）：`_propagate_modifiers` 的 ABI 封装。
  输入每条 44 字节（uuid 4×u32 + 矩阵 6×f32 + kind u32），kind 1 = 继续下传，
  0 = 已由渲染器铺开的结果；输出 u32 条数 + 每条 10×u32（uuid + 矩阵）。单个
  BUFFERU8 槽位由调用消费，读完 `_free_bytes()`；`u32ToUuid` 与 `uuidToU32` 互补。
- 新增 `lib/workspace-reflow.ts`（14 例）：`attrsAskReflow` 只认 `layout` 与
  `layout-*`（约束属性不触发，它在 resize 路径上）；`reflowTargetIds` 过滤根板、
  已删除形状并按首次出现去重；`reflowEntries` 发单位矩阵；`reflowChanges` /
  `applyReflow` 把返回矩阵折成 mod-obj 与本地 apply（未移动的形状不产生变更）。
- `lib/workspace-undo.ts`：新增 `mergeUndo`（6 例）。reflow 是属性编辑之后的第二个
  update-file，一次编辑必须一步撤销：redo 追加、undo 前置，selection 沿用第一条。
- `lib/workspace-constraints.ts`：新增 `acceptedSubtreeEntries`（5 例），把渲染器
  返回的条目过滤成本 shell 能变换的形状（text 与 blocked 按 AD6 剔除），被剔除的
  容器连带剔除子树；渲染器按哈希序返回，所以从被剔除的 id 向下走。
- 画布接线：
  - `sendUpdateFile(changes, recordUndo | "merge", undoBase?)`：merge 折叠进上一条；
    undoBase 让 reflow 的逆补丁基于「编辑前」的模型，撤销后子级位置与旧布局一致。
  - `gestureSubtreeEntries`：resize（含面板尺寸字段）发 `propagateModifiers` 并
    预览它返回的矩阵；rotate 仍走本地刚性传播（CLJS 旋转算法本就不用子级约束）；
    wasm 缺入口时整体退回 F9.10 路径。
  - `commitReflow`：属性编辑成功后用 identity 请求重排，把返回矩阵作为第二次
    update-file（合并撤销）落地，再 apply 到模型并用 `uploadShapeGeometry` 推回
    wasm。`updateShapeAttrs` / `updateShapesAttrs` 两个写路径都接上。
- 与 CLJS 的有意偏差：
  - 没有 `snap-pixel-grid` 开关，`pixel_precision` 固定 0（不吸附）。
  - 布局内新增/删除/重排形状不额外触发 reflow：drop-index 已把形状放在布局要的位置。
  - reflow 失败只告警：属性已经进文件，不改回，也不把失败算到那次编辑上。
- 验证：`pnpm vitest run` 62 文件 1433 例全过；`pnpm typecheck` 退出 0；
  `pnpm lint` 无告警；`pnpm build` 通过（/workspace 42.2 kB，First Load JS 238 kB）。
  未做浏览器复测（需要登录会话）。
- 下一步：grid cells 的编辑入口（面板尚未暴露 cells）；之后补浏览器冒烟
  （7.25 路线），最后是 F7.4 workspace 插件代理。

### 7.40 本轮（2026-10-27，第三十九批：F9.12 grid cells 编辑入口）

- 调研结论（先查后写）：cell map 只能由前端维护。
  - `render-wasm/src/shapes/modifiers/grid_layout.rs` 的 `create_cell_data` 只摆放
    出现在 `grid_data.cells` 里的孩子，其余 `continue`；cell 的 `column_end` /
    `row_end` 越出 tracks 时整格被跳过。所以没有 cells 的 grid 什么都不摆。
  - backend 的 mod-obj 直接落盘（`common/src/app/common/files/changes.cljc`
    `process-operations` 只做 `validate-shape`），不会补跑 `assign-cells`；
    `assign-cells` 只在 libs 同步的 `patch-layout-props` 里跑。
  - `schema:grid-cell` 要求 uuid 键、uuid `:id`/`:shapes`、keyword
    `:position`/`:align-self`/`:justify-self`（`common/src/app/common/types/shape/layout.cljc`）。
  - CLJS 菜单在 `frontend/src/app/main/ui/workspace/sidebar/options/menus/grid_cell.cljs`：
    auto/manual/area 单选、坐标、两个 self 对齐；编辑写父 frame 的
    `layout-grid-cells`（`dwsl/update-grid-cells`）。wire 键名见
    `frontend/src/app/render_wasm/api.cljs` 的 `set-grid-layout-cells`。
- 新增 `frontend-nextjs/lib/workspace-grid-cells.ts`（42 例）：
  - 读：`gridCellsOf`（cells-seq，按行序，坏记录回落到 1×1 auto）、
    `gridCellValues`（面板值；span>1 或 area 读作 manual）。
  - 写：`cellWire` / `cellsMap`（kebab-case 记录键）、`normalizeCells`
    （分区不变式：越界的格子丢掉、越界的 span 裁剪、缺的格子补齐）、
    `removeTrackAt`（删线：该线上的格子消失，其后的前移，跨线 span 减一）。
  - 放置：`placeShape`（矩形替换覆盖区，复用起点格子的 id 与 self 对齐）、
    `autoShape`（格子回到 auto 并释放 span）、`assignCells`（清掉离开布局/
    绝对定位/重复的孩子，把孤儿按阅读序放进空闲 auto 格子，不够就按
    `layout-grid-dir` 加一条 track）、`assignGrid` / `flowChildIds`。
  - 面板入口：`gridTrackEdit`、`gridPlacementEdit`、`gridSelfEdit`、
    `gridStatePatch`（track 长度变化或显式要求时才发 track 列表）。
  - 与 CLJS 的有意偏差：不重排已在 auto 格子的孩子（只补孤儿，挪一个不会
    打乱其余）；用矩形替换 `resize-cell-area`（不移植
    `common/geom/shapes/grid_areas.cljc`）；只支持末尾追加 track；不移植
    area 模式与画布内的格子编辑（`grid_layout_editor.cljs`）。
- `lib/transit.ts`：`layout-grid-cells` 不走通用递归。新增
  `encodeGridCellsValue` / `encodeGridCellEntry`，把 map 键、`id`、`shapes`
  写成 `~u`，把两个 self 对齐与 position 写成 keyword。通用递归会发
  「字符串键 + 字符串 uuid + 字符串枚举」，backend 的 `validate-shape` 会
  拒掉整次提交。追加 3 例验证 uuid 键/链接、keyword 枚举、area-name 直传与
  回读。
- 面板接线：
  - `components/workspace-layout-options.tsx`：`LayoutSectionProps` 增
    `objects`；切到 grid（`startLayout`）时立刻 `assignGrid` 并随 patch 发
    tracks；加/删 track 改走 `gridTrackEdit` + `commitGrid(..., true)`，让
    cells 始终是 tracks 的合法分区。
  - 新增 `GridCellOptions`（Grid cell 段）：Mode（auto/manual）、四个坐标
    （DraftField，提交时置 manual）、Align self / Justify self，底部显示
    `Cell r, c (rs x cs)` 或 `Not in a cell`。
  - `components/workspace-style-panel.tsx`：新增 `sendParent`（cell 写在父
    frame 上）与 `showGridCell = isGridCellParent(parent) && !绝对定位`；
    `WorkspaceStylePanel` 先收窄 `state.objects` 再下传。
  - 触发链复用 F9.11：`updateShapeAttrs`→`set_object`（前缀 `layout` 命中
    `WASM_ATTR_PREFIXES`）→`commitReflow` 以 `"merge"` 合并撤销，一次撤销
    回退属性与子级位置。
- 测试发现并修掉的缺陷：`assignWith` 原先从 `context.current` 取 tracks，
  删 track 时 `gridTrackEdit` 返回的仍是旧 rows（面板会发出长度不变的
  patch，删线不生效）。改为接收调用方传入的 track 列表，按 `assigned` 的
  长度补齐；`gridPlacementEdit` 的 manual 分支同步改用 `growTracks`。
- 验证：`npx vitest run` 63 文件 1478 例全过；`npx tsc --noEmit` 退出 0；
  `npx next lint` 无告警；`npx next build` 通过（/workspace 44.9 kB，
  First Load JS 241 kB）。未做浏览器复测（需要登录会话）。
- 下一步：按 7.25 路线补浏览器冒烟（含 grid 面板：切 grid、加删 track、
  改坐标与 self 对齐，确认 wasm 重排与一次撤销）；最后是 F7.4 workspace
  插件代理。

---

### 7.41 本轮（2026-10-27，第四十批：F9.12 浏览器冒烟）

- 做法：沿用 7.25/7.34 的 headless Chrome + CDP 路线（不引 playwright）。
  临时脚本 `.git/f912-smoke.mjs`（不入库），链 Next dev :3450 → nginx :9001
  的静态资源 → backend :6060，用测试账号登录后一次性新建文件跑完整条链路，
  28 条断言，截图 `.git/f912-smoke.png`。
- 冒烟清单（28/28 通过）：
  1. 登录。受控输入只能用「真实点击聚焦 + `Input.insertText`」：直接写
     `el.value` 会被 React 回写清空，原型 setter + `input` 事件也到不了
     `onChange`；`setSelectionRange` 在 `type=email` / `type=number` 上抛
     `InvalidStateError`，改选区失败时置空即可。
  2. `/dashboard/files` 缺 `project-id` 时整页返回 null，从 sidebar 的
     `drafts-link` 进。
  3. 画 Board + 两个 Rectangle。frame 行默认折叠，要点开 chevron 才见子级；
     画完子级后列表又回到折叠，需再展开。
  4. 切 grid：1 行 2 列；加一列 → 3 列；删末列 → 回 2 列（cells 随 tracks
     重建，两个孩子仍在各自格子里）。
  5. 子级面板出现 Grid cell：`Cell 1, 1 (1x1)`，Mode / Align self /
     Justify self 三个 select 就位。
  6. Mode=manual 保持 1,1；Row=2 后文案变 `Cell 2, 1 (1x1)`，
     `selection-outline` 的 points 从 `300,140 …` 变 `300,380 …`，wasm 重排
     确实落地。
  7. 一次 Ctrl+Z：文案回 `Cell 1, 1`，points 逐字回到撤销前的值（`merge`
     撤销把属性和子级位置一起回退）。
  8. 再改 Row=2、Justify self=end；刷新同一 URL 后 Layout=grid、
     `Cell 2, 1 (1x1)`、Justify self=end：backend 真的收下了 cells 与
     keyword 枚举。
  9. 控制台无 render-wasm / transit / RPC / validate 错误。
- 冒烟挖出的缺陷（F9.9 起一直存在）：布局与约束的枚举值以字符串发送。
  `lib/transit.ts` 的 `KEYWORD_VALUE_KEY` 只覆盖 `layout-item-*-sizing`，
  `layout`、`layout-grid-dir`、`layout-gap-type`、`layout-padding-type`、
  `layout-align-items/content`、`layout-justify-items/content`、
  `layout-item-margin-type`、`layout-item-align-self`、`constraints-h/v`
  全是裸字符串。backend 的 `validate-shape`（`schema:layout-attrs` /
  `schema:layout-child-attrs` 是 `::sm/one-of` key 集合）整批拒掉，
  `update-file` 返 500，面板只显示「出现了问题」。此前只有 vitest（mock
  RPC）覆盖，所以没暴露。修法：把这些键并入 `KEYWORD_VALUE_KEY`（grid
  track 的枚举在 `type` 键上，已被覆盖）；`lib/transit.test.ts` 追加
  「布局 / layout-item / 约束枚举写成 keyword」一例，含回读比对。
- 验证：`npx vitest run` 63 文件 1479 例全过；`npx tsc --noEmit` 退出 0；
  `npx next lint` 无告警；冒烟 28/28 通过，脚本退出 0。
- 一次性文件：每次冒烟在 Drafts 里新建 `New File N`（本次
  `ad9d5693-49bf-81be-8008-da095335ffa6`），未删，方便人工复核。
- 下一步：F7.4 workspace 插件代理。

---

### 7.42 本轮（2026-10-27，第四十一批：F9.13 页面管理、侧栏国际化与折叠）

- 两条诉求：workspace 左侧增加 page 管理并把 Layers/Assets/Tokens 页签国际化；
  左侧功能区支持点击折叠。
- 页签一直英文的根因：`workspace-layers-panel.tsx` 的 `TABS` 是模块作用域常量，
  `tr()` 在模块导入时求值一次，locale 切换后不会重算；Tokens 更是上游 CLJS
  本就不翻译的字面量。做法：tabs 移到组件内每次渲染求值，新的
  `workspace.sidebar.tokens` 补进 en/zh_CN/zh_Hant 三个 po（`Tokens` / `令牌` /
  `權杖`），再跑 `node scripts/extract-translations.mjs` 重新生成目录
  （en 935 键全覆盖；zh_cn 803、zh_hant 919，缺键按既有规则回退英文）。
- 页面 CRUD 没有独立 RPC：全部走 `update-file` 的 `:add-page` / `:mod-page` /
  `:del-page`（backend `process-change`，新增页由 `ctp/make-empty-page` 造
  「Root Frame」）。为此：
  - `lib/transit.ts` 增三种变更类型与编码（uuid id、name 明文）；
    `lib/transit.test.ts` 补两例（note：writer 会缓存重复键值，断言只对首个
    变更检查 `"~:type","~:add-page"`，后两个只查值）。
  - 新建 `lib/workspace-pages.ts`：`pageInfos` / `uniquePageName`（"Page N"
    首个空位）/ `normalizePageName` / `validPageName` / `emptyPage`（克隆当前页
    root 并清空 children）/ `withPageAdded|Renamed|Deleted` 与三个 change
    builder；配套 11 例测试。
  - `components/workspace-wasm-canvas.tsx` 的 handle 增 `createPage` /
    `renamePage` / `deletePage`：复用 `sendUpdateFile` 的 in-flight 闸门与 revn
    守卫，`recordUndo = false`。写入成功后 `invalidateDecodedWorkspaceFile`
    丢掉 `lib/render-wasm/workspace-data` 的 decoded 缓存，否则切页/重挂载会
    拿到提交前的旧 shapes。
  - 删除当前页时，store 在同一次写入里把 pageId 落到剩余第一页，避免出现
    「pageId 指向已删页」的中间渲染（`workspace-undo` 对页面变更显式抛错，
    页面操作不进撤销栈）。
- 新建 `components/workspace-pages-panel.tsx`：标题栏折叠（`aria-expanded`）、
  `workspace.sidebar.sitemap` 标题、加号（`workspace.sidebar.sitemap.add-page`，
  仅 canEdit）、页面行（当前页 `aria-current="page"`）、双击行内改名（Enter
  提交、Esc 取消、blur 提交、空白/同名静默丢弃）、垃圾桶 + 行内确认
  （`modals.delete-page.title/body`、`labels.delete/cancel`），仅剩一页时隐藏
  删除。行上带 `data-page-id`，冒烟与调试用。
- 折叠分两层，都按 CLJS 语义：
  - 整栏折叠（`dw/toggle-layout-flag :collapse-left-sidebar`）：`workspace-shell`
    的 `leftCollapsed` 卸掉左列，shell 改 `grid-template-areas:
    "viewport right-sidebar"`，浮出 `.pp-workspace-collapsed-button`（top 48px，
    右向 chevron），点击复原；折叠按钮放在 tabs 行首（`ChevronIcon` 旋转
    180°），对应 CLJS 的 `collapse-button*`。
  - Pages 区标题折叠：面板内 `collapsed`，收起后只留标题行。
- 切页走 `?page-id=`：`selectPage` 用 `URLSearchParams(window.location.search)`
  改参数后 `router.replace(..., { scroll: false })`；`app/workspace/page.tsx`
  的既有 effect 在文件已加载时只重设 `pageId`，不重新下载。
- 加载 effect 的依赖从整个 `file` 收紧为「当前页 objects + background +
  canEdit/revn/vern」：改名或改别的页不再触发整页重载，viewport、选择与撤销栈
  得以保留；切页仍然因 `pageId` 变化而重载。
- 图标 `TrashIcon` 取自 `frontend/resources/images/icons/delete.svg`；
  `styles/workspace.css` 增折叠网格、浮动按钮、tabs 折叠按钮与 Pages 区样式
  （列表最高 160px 内滚，删除按钮 hover 显形）。
- 偏离（已登记在代码注释）：不做拖动排序、分隔页、右键菜单与键盘翻页；删除
  确认是行内而非 modal；折叠状态不持久化（CLJS 用 persisted-state）；新建后不
  自动进入改名（CLJS 会）；页面变更不进撤销栈；生成名固定英文 "Page N"。
- 浏览器冒烟（`.git/f913-smoke.mjs`，不入库，25/25 通过）：登录 → 新建文件 →
  页签文案（账号语言 zh-CN，实测「图层/素材/令牌」，证明已跟随语言）→ 新建页
  并自动打开（URL 跟随）→ 双击改名 Home 并确认 `mod-page` 请求 200 → 刷新后
  两页与 Home 选中态保留 → 切回 Page 1 → Pages 标题折叠/展开 → 整栏折叠（左栏
  消失、浮动按钮出现、canvas 宽度 788→1106 即 +318）→ 展开回 318px → 打开 Home
  后删除（确认文案与词条一致，pageId 落到 Page 1、URL 跟随）→ 刷新后只剩一页；
  无 update-file 失败、无 render-wasm/transit/RPC 控制台错误。截图
  `.git/f913-collapsed.png`、`.git/f913-smoke.png`。
- 验证：`npx vitest run` 64 文件 1493 例全过；`npx tsc --noEmit` 退出 0；
  `npx next lint` 无告警；冒烟脚本退出 0。
- 一次性文件：本次 `ad9d5693-49bf-81be-8008-da0df15c683a`，未删。
- 下一步：F7.4 workspace 插件代理。

### 7.43 本轮（2026-10-27，第四十二批：workspace 与参考端 1:1 还原对齐）

- 诉求：以参考端 CLJS Penpot（:9001）实测几何为基准，把 frontend-nextjs
  （:3450）workspace 界面逐块对齐到像素级一致（左栏、工具条、画布、右栏）。
- 方法：自建 CDP 探针（headless Chrome + WebSocket，`.git/*-probe.mjs`，不入
  库）对两端同文件同页测量 DOM 几何与截图，逐块对照修正。
- 左栏（a3–a5）：页签胶囊 294x36（padding 2、gap 2、三等分 95.3x32，选中
  quaternary 底 + accent 字色）；页面区/图层标题/搜索对齐；图层树行高 36px、
  缩进与图标对齐。
- 左栏头部（b2）：DRAFTS 行补齐（项目名 + 文件行 + 用户头像行）。
- 工具条（b3）：7 组按钮 + 分隔线 + plugins + 手柄，全部对齐参考几何。
- 画布（b4）：亮色标尺（白字）、画布底色 #E8E9EA、去掉黑边。
- 右栏（b5）：presence 双头像（重叠 4px）、缩放胶囊 48x28、comments/history/
  share/play 按钮组 28x28；设计/原型/检查 tabs（294x36）；设计面板复刻
  page.cljs options：画布背景与像素网格两段（swatch 16x16 + 透明度棋盘格 +
  color input 无 # 前缀），滚动条 thin + 10px gutter 保证内容宽 284。
- i18n：extract-translations.mjs 支持 labelKey 字段扫描；workspace.sidebar.
  tokens 作为 runtimeKey 保留在目录（组件按 CLJS 惯例硬编码 "Tokens" 字面量）。
- 验证：右栏探针三轮迭代后 14 项几何全部命中参考值（elementSet 284x64、
  colorInput 250 宽、opacityInput 1361.3/39.7、avatar2 x=1140、zoomText 76%、
  tab 95.3x32）；两端全屏截图像素采样 14/14 颜色一致（画布底 #E8E9EA、工具条
  选中蓝 #194DE6、右栏 tertiary #F3F4F6）；`npx vitest run` 64 文件 1493 例全
  过；`npx tsc --noEmit` 干净；`npx next lint` 无告警；console 冒烟无错误。
- 截图：`.git/a5-ref.png`（参考端）与 `.git/b5-cur.png`（重写端），不入库。
- 下一步：F7.4 workspace 插件代理（见 7.44）。

### 7.44 本轮（2026-10-28，第四十三批：F7.4 workspace 插件代理）

- 诉求：解除 F7.4 对 F9 的阻塞，把 `app.plugins.api` 的 workspace 表面接到
  重写端的模块 store 与画布写路径（此前插件只能读 theme/flags）。
- 新增 `lib/plugin-validation.ts`：`notValid`/`validNumber` 从 context 下沉，
  让代理模块在不成环的前提下校验（version 1 记控制台、version 2 抛错）。
- 新增 `lib/workspace-bridge.ts`：画布命令注册表（创建/attrs/几何/对齐/分布/
  撤销块/视口/页面），读取回退 bridge → store → `pages-index`。
- 新增 `lib/workspace-navigation.ts`：`openPage` 的页面切换 seam；shell 注册
  `?page-id=` 的 `router.replace`，未挂载时回退为写 store。
- 新增 `lib/plugin-shape.ts`：shape 代理按 CLJS 语义每次现查活动页模型
  （`$id`/`$page`/`$file`、type 映射 board/rectangle/ellipse、points 包围盒、
  parent/board 相对坐标、fills/strokes 活元素、resize/rotate），写入经
  `updateShapeAttrs`/`updateShapeGeometry`，权限与活动页双重门禁。
- 新增 `lib/plugin-workspace.ts`：file/page/viewport/history 代理与 selection
  成员；`createPage` 先铸 id 再异步提交（立即返回代理），
  `undoBlockBegin/Finish` 配对成一次撤销事务。
- 重写 `lib/plugin-context.ts`：workspace 成员全部接代理；新增 `createBoard/
  Rectangle/Ellipse`、`createPage`、`openPage`、`alignHorizontal/Vertical`、
  `distributeHorizontal/Vertical`；`finish/filechange/pagechange/
  selectionchange/shapechange/contentsave/themechange` 由一次 store 订阅按
  CLJS 变更判定 + 10 ms debounce 派发，`contentsave` 由画布提交成功后触发。
- 画布（`components/workspace-wasm-canvas.tsx`）：新增 `createShape`、
  `alignObjects`、`distributeObjects`、`beginUndoBlock/endUndoBlock`（首条 push、
  其后 merge，10 s 安全超时）、`viewport/setZoom/setCenter/zoomReset/
  zoomIntoView`、`createPage(id?)`；提交成功后 `notifyPluginContentSaved()`；
  handle 改为 `useMemo` 并注册到桥接（卸载置 null）。
- 登记偏差：shape 删除/克隆/结构方法、文本/SVG/路径、媒体上传、
  generateMarkup/Style、字体/库/当前用户、评论/令牌/版本/导出、flow 与 ruler
  guide 写入、布局与组件方法仍以命名错误失败，等对应切片。
- 验证：新增 `lib/plugin-shape.test.ts`（22 例）与
  `lib/plugin-workspace.test.ts`（28 例），扩展 `lib/plugin-context.test.ts`；
  `npx vitest run` 70 文件 1632 例全过；`npx tsc --noEmit --incremental false`
  干净；`npx next lint` 无告警。
- 提交：`b8476498cb :sparkles: Add the plugin workspace API proxies`。
- 下一步：F8 WebSocket 协作客户端（`/ws/notifications`）。

### 7.45 本轮（2026-10-28，第四十四批：文本/图片/路径工具）

- 诉求：让顶栏此前禁用的 text / image / path 三个槽位真正可用（第 2 项）。
- 路径（自由手绘）：新增 `lib/workspace-path.ts`（RDP 简化 tolerance 0.3、
  points→content、calc-selrect、setup-path 建型）与 `PathData.fromSegments`
  （28 字节/段、小端）；画布新增 `curve` 手势（按下取样、移动去噪、抬起
  一次 add-obj，保持工具且不选中新形状），覆盖层画折线预览，store 增
  `curvePreview`；free-draw 组默认工具改为 `curve`（补
  `workspace.toolbar.curve` 三语言词条）；笔工具 `path` 仍禁用。
- 文本：新增 `lib/workspace-text.ts`（default-text-attrs/fills、change-text
  内容树、纯文本读取、盒子测量）；`isDrawTool` 纳入 text，`createDrawShape`
  按 grow-type 建型（click 4×17 auto-width、拖拽 fixed）；画布在创建后
  打开 textarea 行内编辑器，失焦/Esc 提交内容与测量盒，空文本 del-obj；
  move 工具下双击已有文本会带着原内容重开编辑器（对应参考端
  `on-double-click` -> `start-edition-mode`）。
- 图片：新增 `lib/workspace-image.ts`（chunked/一次上传、image fill、
  居中 rect、proportion 锁定、data-uri 解码）与
  `lib/render-wasm/image-store.ts`（`_alloc_bytes` + 36 字节头 + `_store_image`）；
  顶栏 image 槽改为隐藏 file input（多选、accept 图片类型），经 shell 调
  画布 `insertImageFiles`；打开文件时为既有 image fill 拉取媒体并注册像素。
- 登记偏差：手绘只发直线 line-to（平滑留给笔工具）；文本测量用 0.55em
  字符推进近似（未调 wasm calc-text-bounds），编辑器只编辑纯文本，改稿
  后按测量盒重算尺寸（fixed 文本不保留原框宽）；SVG 作为图片被拒绝
  （svg-upload 留待后续切片）；stroke-image 不在加载时补水；线条/箭头、
  笔工具、布尔仍禁用。
- 验证：新增 `lib/workspace-path.test.ts`、`lib/workspace-text.test.ts`、
  `lib/workspace-image.test.ts`，扩展 `lib/workspace.test.ts`；
  `npx vitest run` 73 文件 1685 例全过；`npx tsc --noEmit --incremental false`
  干净；`npx next lint` 无告警。
- 下一步：F8 WebSocket 协作客户端（`/ws/notifications`）。

### 7.46 本轮（2026-10-29，第四十五批：F8 切片计划，勘察）

- 诉求：按 7.45 的下一步，先勘察参考端协作通道的握手、心跳与重连语义，再定落到
  `frontend-nextjs/lib` 与 workspace shell 的切片；本轮只读，不改代码。
- 参考端（CLJS）语义：
  - 建连：`get-profile` 成功且已登录后才 `ws/initialize`；URI 由 `cf/public-uri` join
    `ws/notifications` 再加 `?session-id=<uuid>`，`http→ws`、`https→wss`（不挂在 `/api/` 下，
    直连后端源）；服务端同一路径挂 `session/authz`（cookie 或 bearer，浏览器只能靠 cookie），
    未登录或非 upgrade 在握手阶段就失败，**无应用层 ack**。
  - 心跳：纯服务端行为——每 5s 发协议层 ping（8 字节自增载荷），连丢 3 次以 8802 关闭，
    另有 60s idle-timeout；浏览器自动回 pong，JS 看不到 pong 帧；参考端的 `:keepalive` 分支是空
    实现且从不发送。故重写端**不设应用层心跳**，失活只靠 close/error + 重连覆盖。
  - 重连：`goog.net.WebSocket` 开 `autoReconnect` 自行重连；新连接不带旧订阅，所以
    `::dws/opened` 时重发 `subscribe-file` 与 `subscribe-team`。断线期间 `ws/send!` 在非 open 状态
    **静默丢弃**（不排队、无重试）。
  - 订阅：进入 workspace 发 `subscribe-file`（带 penpotVersion）与 `subscribe-team`；离开只发
    `unsubscribe-file`。服务端在 `subscribe-team` 时自行补订阅 organization topic，并在频道管道上
    按 session-id 过滤自身消息。
  - 消息：客户端只收 topic ∈ {zero, profile-id, team-id, file-id, organization-id} 的消息，再按
    type 分派 14 种；本切片只关心 `file-change`/`file-deleted`/`file-restored`、presence 族与
    `pointer-update`。
  - 远端落地：`file-change` 走 `dch/commit`（`:source :remote`、`save-undo? false`、`file-revn`/
    `file-vern` 取自消息），只本地应用不回声；消息里的 `revn` 是**提交后**的值（`update-file` 的
    HTTP 响应给的是提交前）。
  - 在场：presence 记 session-id/profile-id/color/updated-at，`pointer-update` 只补
    point/page-id/zoom/vbox/vport/position；渲染按 `page-id` 相等且 `updated-at` 在 5s 内过滤，
    1s tick 让过期游标消失；颜色取 9 色集合里首个未占用（兜底 `#dee563`）；指针广播 50ms 节流，
    仅 viewport 源。
- 切片（F8.1–F8.4，每片可独立验证）：
  - **F8.1 传输层（`lib/workspace-socket.ts`）**：`workspaceSocketUri(base, sessionId)`
    （http→ws/https→wss，直连 `config.backendOrigin`，空则回退 `location.origin`）；
    `createWorkspaceSocket` 注入 WebSocketImpl 与 setTimeout/clearTimeout，把 open/message/close/error
    归一为回调；指数退避 1s→×2→上限 30s、±20% 抖动；`send` 仅在 OPEN 时发送并返回 boolean；
    `close` 幂等并停止重连；入站消息经 `decodeTransit` 解码。测试用假 socket + 假定时器驱动状态机。
  - **F8.2 订阅与远端变更（`lib/workspace-collab.ts` + 画布 handle）**：`opened` 重发订阅，
    `stop` 先 `unsubscribe-file` 再关闭；`classifyMessage` 按 topic/type 归一为订阅事件与“忽略”；
    `planRemoteChanges` 先按 page-id 过滤再交 `applyUpdateChanges`；画布 `applyRemoteFileChange`
    按序：更新 objectsRef/index/store → `uploadChangedShapes` → 失效解码缓存 → 远端 image fill 补水 →
    revn/vern 取 max（只推 `revnRef`）→ 剔除已删 id 的选择 → **不进撤销栈**；`file-deleted` 回
    recent，`file-restored` 在 vern 不一致时重拉文件。
  - **F8.3 在场与指针（`lib/workspace-presence.ts` + 覆盖层）**：store 增 presence 切片与
    apply/prune；画布 pointermove 按 50ms 节流经注册表发出（与 `lib/workspace-navigation.ts`
    同模式）；`components/workspace-presence-cursors.tsx` 在现有 SVG 覆盖层里画箭头 + 名字气泡
    （profile 缺失时留空）；名字取 `get-team-members`。
  - **F8.4 接线与验证（route/shell）**：`app/workspace/page.tsx` 把 `teamId` 传给 shell；shell
    在挂载期建 client（StrictMode 双挂载保持幂等）、file 事件转 canvas handle、presence 直接写
    store；跑 vitest/tsc/lint，并做两标签页冒烟：A 画形→B 见；B 动指针→A 见游标且 5s 后消失；
    断网 30s 恢复后订阅与游标回来；只读链接不产生写请求。
- 三处必修的既有缺陷（F8.1 前先修）：
  - session-id 不一致：画布 `update-file` body 用每次挂载新铸的 `crypto.randomUUID()`，而 RPC 头
    用 `config.sessionId`；服务端按 body 的 session-id 打标、按 WS 连接的 session-id 过滤，不一致会
    把自己的 `file-change`、join/leave、pointer 全部回灌（自绘自身游标、重复应用、revn 抖动）。
    统一取 `config.sessionId`。
  - 远端变更不能写 `file.revn` / `file.data`：画布 load effect 依赖 `canvasRevn`/`canvasObjects`，
    一改就整块重载（丢视口、选择、撤销栈）；远端只写 objectsRef/index/store，revn 只推进 `revnRef`。
  - 远端图片补水：加载期的 `hydrateImages` 是闭包，需抽成
    `lib/render-wasm/image-hydrate.ts` 的 `hydrateImageReferences(app, refs)`，加载与远端新增共用。
- 取舍（默认值，实施前可改）：`file-restored` 采用重拉（对齐 `reload-current-file`，接受清空撤销栈
  与视口）；远端变更与本地手势并发时直接应用（与 CLJS 一致），不排队。
- 不做：`library-change`、`notification` 与 team/organization 事件（按 type 忽略并注明归属）、
  评论用 `broadcast`、dashboard 的 ws 订阅、presence 头像栈（参考端在右头，shell 尚无右头）、
  多人撤销合并。
- 下一步：按 F8.1 → F8.4 顺序实现，逐片跑 vitest/tsc/lint 并在 7.47 记录。

### 7.47 本轮（2026-10-29，第四十六批：F8.1–F8.3 协作通道）

- 诉求：按 7.46 的 F8 切片依次实现传输层、订阅与远端变更、在场与指针；F8.4
  （route/shell 接线与两标签页冒烟）留到下一批。
- F8.1 传输层：新增 `lib/workspace-socket.ts`（http→ws/https→wss 直连
  `config.backendOrigin`，空则回退 `location.origin`；`createWorkspaceSocket`
  注入 WebSocket 实现、定时器与抖动源，把 open/message/close/error 归一为
  回调；退避 1s→×2→上限 30s、±20% 抖动；`send` 仅在 OPEN 发送并返回 boolean；
  `close` 幂等且停重连；入站经 `decodeTransit`）。20 例单测用假 socket + 假
  定时器驱动状态机。同期修三处既有缺陷：`update-file` 的 session-id 统一取
  `config.sessionId`（否则服务端不认为这些提交来自本连接，自己的广播会回灌）；
  pointer 的 `vbox`/`vport`/`position` 由数组改为 transit record（参考端是
  rect/point 记录，数组跨端读不到 `:x`），`encodeRecordValue` 因此导出。
- F8.2 订阅与远端变更：新增 `lib/workspace-collab.ts`：`classifyMessage` 先按
  topic（zero/file/team）再按 type 归一到 file-change/file-deleted/
  file-restored/presence/pointer-update/ignored/malformed；`opened` 重发
  `subscribe-file`+`subscribe-team`，`stop` 先 `unsubscribe-file` 再 close；
  `planRemoteChanges` 按 page-id 过滤（add-obj 没有 id 可校验，必须过滤）。新增
  `lib/render-wasm/image-hydrate.ts`（加载期与远端共用补水，注入 fetch/store/
  isAlive）与 `newImageFillReferences(before, after)`；画布新增
  `applyRemoteFileChange`：objectsRef/index/store → `uploadChangedShapes` → 失效
  解码缓存 → 新 image fill 补水 → revn/vern 取 max → 剔除已删 id 的选择，且
  **不进撤销栈、不写 `file.revn`/`file.data`**（画布 load effect 会整块重载，丢
  视口、选择与撤销栈）。页面级变更（add/mod/del-page）只归类不落地，留给页面
  同步切片。25 + 7 + 3 例。
- F8.3 在场与指针：新增 `lib/workspace-presence.ts`（9 色 palette 与兜底
  `#dee563`、`applyPresence` 处理 join/presence/leave/disconnect、
  `applyPointerUpdate` 只写指针字段、`visibleCursors` 按 page-id 与 5s TTL 过滤、
  `pointerUpdate` 组 wire 消息、sender 注册表与 50ms 前沿节流）；store 增
  `presence` 切片与 `setWorkspacePresence`；画布在 pointermove 顶部经节流发出
  世界坐标；新增 `components/workspace-presence-cursors.tsx` 挂在既有 SVG 覆盖层
  末端（箭头 path + foreignObject 名字气泡，名字取 `get-team-members`，缺失
  留空，1s tick 让过期游标消失；停表条件是 `hasFreshCursors`——全部游标过期
  就撤掉定时器，而不是「切片里还有指针就永跑」）。22 例。
- 登记偏差：本地 session 不入 presence 切片（服务端过滤自身广播、右头头像栈
  未做，入切片只会白占一个颜色）；palette 用声明顺序而非 CLJS 的集合哈希序；
  气泡文本固定白色（CLJS 存了 `:text-color` 却用 `--app-white`）；节流是前沿式，
  快速移动可落后一个窗口（与 `rxs/throttle` 同）。为 F8.4 备好接口：画布新增
  可选 `teamId` prop（未传则气泡留空），sender 未注册时画布推指针为空操作。
- 验证：`npx vitest run` 77 文件 1762 例全过；`npx tsc --noEmit
  --incremental false` 干净；`npx next lint` 无告警。
- 提交：`61c6a1950d :sparkles: Add the workspace websocket transport`（F8.1）、
  `1fc0854d14 :sparkles: Add the remote changes and presence to the workspace`
  （F8.2 与 F8.3 并入一笔：画布与本文由两片共用，拆开会让中间提交不可用）。
- 下一步：F8.4 接线（route 把 teamId 传给 shell、shell 建 client 并注册 sender、
  file 事件转画布 handle、presence 直接写 store），再跑两标签页冒烟。

### 7.48 本轮（2026-10-29，第四十七批：F8.4 接线与两标签页冒烟）

- 诉求：按 7.46 的 F8.4 把协作客户端接到 route/shell，并做两标签页冒烟。
- 接线：`app/workspace/page.tsx` 把 `teamId` 传给 shell；shell 在 effect 里按
  `fileId`/`teamId` 建 `createWorkspaceCollab`（StrictMode 双挂载即关旧建新，`stop()` 先退订再
  关闭，服务端只看到一次 join/leave）；`file-change` 转
  `canvasRef.current.applyRemoteFileChange` 并推进本地 known vern；`file-deleted` 回
  `/dashboard/recent?team-id=`；`file-restored` 与 known vern 比较后重拉文件写 store
  （画布 load effect 重建模型，丢撤销栈与视口，与 7.46 取舍一致）；presence/pointer 走
  `applyPresence`/`applyPointerUpdate` 写 store 切片；sender 从 store 读 `pageId` 与
  `getWorkspaceViewport()` 组消息，50ms 节流仍在画布。
- 修三处缺陷（冒烟挖出）：shell 没把 `teamId` 传给画布（游标气泡全空）；`namesOf` 用
  `fullname ?? name`，后端 fullname 为空串时不回退（改为空串回退 name）；
  `member-avatar`/`dashboard-profile-menu`/`settings-sidebar`/`org-team-switch` 的
  `<img src={photo ?? avatar ?? ""}>` 首帧空 src 触发 React 警告（改 `?? undefined`）。
- 偏差：本地 session 仍不入 presence 切片（无右头头像栈，同 7.47）；pointer 不按
  `canEdit` 过滤（参考端同；只读链接只订阅与广播，不产生 RPC 写）。
- 验证：`npx tsc --noEmit --incremental false` 退出 0；`npx vitest run` 77 文件 1762 例全过；
  `npx next lint` 无告警；`node .git/f84-smoke.mjs`（不入库）12/12 通过：A 建空文件 →
  B 打开同文件（0 层）→ A 画矩形 → B 层行 1 → B 动指针 → A 见游标（名字
  "MichaelHu"）→ 7s 后游标消失（5s TTL）→ B 断网 30s 恢复后 A 的游标回到 B →
  `/view` 链接 9s 内 0 条 `update-file` → 三个 tab 无 console 错误。
- 一次性文件：`ad9d5693-49bf-81be-8008-dd03e1d41488`（未删；前两轮各一个）。
- 提交：`387c7ebdcd :sparkles: Wire the collaboration client into the workspace`。
- 下一步：F9 的浏览器冒烟清单（7.25 路线）；F8 不做项维持 7.46（library-change、
  notification、评论广播、dashboard 订阅、头像栈、多人撤销合并）。

### 7.49 本轮（2026-10-29，第四十八批：F9 浏览器冒烟清单）

- 诉求：按 7.25 路线把 F9 的浏览器冒烟补齐，跑出并修掉真实缺陷。
- 做法：沿用 7.25/7.41 的 headless Chrome + CDP 路线（不引 playwright）。临时脚本
  `.git/f9-smoke.mjs`（不入库）：登录测试账号 → 一次性新建文件 → 一趟跑完整条
  链路，43 条断言，退出 0；截图 `.git/f9-a.png`。
- 清单（43/43 通过）：
  1. 绘制：rect 工具画 170×110，8 个 resize 手柄 + 4 个旋转区，一次 update-file。
  2. 移动 / 撤销 / 重做：拖动 dx=90 dy=50，Ctrl+Z 回原位，Ctrl+Shift+Z 再前进。
  3. resize / rotate：右柄 +80，Ctrl+Z 回宽；右上旋转区转 30.14°，Ctrl+Z 归零。
  4. 样式：不透明度 50 落地，Ctrl+Z 回 100。
  5. 文本：文本工具开行内编辑器、提交加一行、重开读到 `Hello F9`。
  6. 自由手绘：curve 工具一条 Path，一次写。
  7. frame：Board 内画矩形自动成为子级；子级约束改 `scale` 后放大父级，子级宽
     90 → 128.57（reflow 生效）。
  8. 图片：文件选择器走 media 上传，层名 `cayla1`；宽度改 240。
  9. z-order：Ctrl+ArrowDown 改层序，一次写。
  10. zoom：缩放菜单 100% → 130%。
  11. Escape 取消拖动：X/Y 轴不变，零写入。
  12. Shift 多选：点两行，标题显示「已选择 2 项」。
  13. 空文本提交删除（6 行 → 5 行，一次写），Ctrl+Z 恢复（→ 6 行）。
  14. 拖入 Board 重父：二级行 1 → 2，一次写。
  15. reload：6 行全回、零写入、宽度 240 仍在；无 console 错误、无失败 RPC。
- 冒烟挖出的两个真实缺陷：
  1. 文本提交整批 500。`lib/transit.ts` 的 `KEYWORD_VALUE_KEY` 含 `type`，把文本
     content 的节点类型 `root/paragraph-set/paragraph` 重打成 `~:root`；backend 的
     `app.common.types.shape.text/schema:content` 要 `[:= "root"]` 这类字符串，校验
     只卡类型，于是 update-file 直接 500。修法：加 `TEXT_NODE_TYPE` 白名单，只这
     三个值保持字符串；`lib/transit.test.ts` 追加一例，断言文中没有 `~:root` /
     `~:paragraph` 且回读相等。
  2. 空文本删除不可撤销。`lib/workspace-undo.ts` 的 `invertChanges` 对 `del-obj`
     抛错，撤销记录在请求前就失败，删除后 Ctrl+Z 什么都不做。修法：
     `restoreAdds` 按父先子后重新出 `add-obj`（index 取父 shapes 里的位置，缺失
     落末尾；parent-id/frame-id 缺失用 zero uuid 兜底；父的 obj 快照已含 shapes，
     backend add-shape 不会再插一次）。三条单测覆盖反演、回落与子树顺序。
- 冒烟自身的坑（不是产品缺陷）：脚本原先只给 `z` 发 keydown/keyup，不带 Control
  键本身，画布的 `keys.mod` 一直为真（参考端 `app.main.streams/keyboard-mod` 同样
  只看 Control 键的按下/松开），于是下一个落点变成框选——「Escape 取消拖动」那条
  一直是假通过。修法：`pressKey` 先按下修饰键、最后松开，跟真用户同路。
- 其它事实：frame 一级子级默认 constraints `left/top`，不先改 `scale` 就不会随父级
  缩放；reload 后 Board 行回到折叠，行数要用 toggle 展开后再数。
- 验证：冒烟 43/43；`npx tsc --noEmit --incremental false` 退出 0；`npx vitest run`
  77 文件 1765 例全过；`npx next lint` 无告警。
- 一次性文件：`ad9d5693-49bf-81be-8008-dd14f16961af`（未删，方便复核）。
- 下一步：F 阶段余项：Web Worker（缩略图/索引/导入）、线条/箭头/笔工具、布尔
  与路径编辑；阶段 B 的 M0/M1 待开工。

### 7.50 本轮（2026-10-30，第四十九批：F9 线条/箭头与工具栏 flyout）

- 诉求：继续还 F9.5 的绘制缺口。参考端的 shapes 组有四个成员
  （rect/ellipse/line/arrow），本仓只剩 rect/ellipse，且工具栏没有 flyout，
  line/arrow 在 UI 上无法选中。
- 参考端语义（`data/workspace/drawing/line.cljs`）：按下开始拖拽；
  `handle-drawing` 用 `(> (* distance zoom) 10)` 丢掉 10 屏幕像素以内的帧；
  Shift 走 `snap-to-angle`，把终点吸到相对按下点的 15° 整数倍（半径不变）；
  `update-endpoint` 用 `points->content` 重建两节点 path；箭头版在
  `arrow-strokes` 里给末节点加 `:stroke-cap-end :triangle-arrow`；
  `handle-finish-drawing` 对 line/arrow 走 `clear-drawing`（不回退到上一次
  工具，而是回 move），形状被选中。单击不产生形状：PathData 的 count 是段数，
  两节点只有 1 段，`finalize` 判 uninitialized。
- 实现：
  - `lib/workspace-line.ts`：`snapToAngle`、`lineEndPoint`（阈值 + Shift 吸附）、
    `createLineShape`（无填充、1px 居中黑描边、`stroke-cap-end` 仅箭头）。
  - `lib/workspace-path.ts` 导出 `rectPoints`（两工具共用 selrect 四角）。
  - `lib/workspace.ts`：`WorkspaceLineTool`、`isLineTool`，`isDrawingTool` 纳入
    line/arrow（十字光标、关掉悬停高亮）。
  - `lib/workspace-store.ts` + `components/workspace-viewport-overlay.tsx`：
    `linePreview` 切片与覆盖层 `<line data-testid="line-preview">`（1/zoom 描边，
    缩放不变粗）。
  - `components/workspace-wasm-canvas.tsx`：`PointerInteraction.mode` 增 `line`，
    按下定父级与起点、移动出预览、释放走 `commitLine`（一次 add-obj + 本地
    镜像 + 增量 wasm 同步 + 选中），Escape/pointercancel 清预览并回 move。
  - `components/workspace-top-toolbar.tsx`：拆成 `ToolGroupButton`，shapes 组
    四个成员，悬停 350ms 开 flyout（沿用 `group-tool*` 的 on-display-menu /
    on-hide-menu）、Enter/Space/ArrowDown 开、Escape 关；主按钮 `data-tool`
    跟 `active-group-tool`，成员按钮 `role=menuitemradio` + `aria-checked`，
    旧冒烟的 `[data-tool="rect"]` 选择器仍命中主按钮。顺手去掉旧的
    `disabled={!isDrawingTool(...)}`：那行把 move/frame/text 一并禁用，选完
    line/arrow 后工具栏就回不到 move/rect（参考端不禁用）；只有图片按钮在
    未接文件选择器时仍禁用。
  - `styles/workspace.css`：`.pp-workspace-tool-group` 定位上下文与 flyout
    （opacity/visibility 过渡，关闭时 `pointer-events: none`）。
- 偏差（已注释）：形状在释放时一次构建，拖拽过程只用覆盖层虚线预览（参考端
  每帧重建预览形状）；无像素网格与吸附点；flyout 的 Tab 走原生焦点顺序，不
  做 CLJS 的 roving focus；笔工具仍未移植，free-draw 组保持单成员、不渲染
  flyout。
- 翻译：`node scripts/extract-translations.mjs` 重生成，新增
  `workspace.toolbar.{line,arrow,ellipse}`；zh_cn 上游无 line/arrow 词条，运行时
  回落英文。
- 验证：`npx tsc --noEmit --incremental false` 退出 0；`npx vitest run`
  78 文件 1784 例全过（新增 `lib/workspace-line.test.ts` 16 例、store 预览切片、
  `isLineTool`）；`npx next lint` 无告警；浏览器冒烟 52/52（原 43 条 + 9 条：
  flyout 悬停展开、line 拖拽出预览、line/arrow 各加一行 Path 且各一次写、
  单击不落形状、提交后工具回 move、主按钮回落 rect）。
- 冒烟新坐标放在画布左侧空白区，避免与 rect/text/curve/frame/image 的既有
  断言（行名 `Rectangle`/`Path`、Board 轮廓中心）撞车。
- 下一步：见 7.51（笔工具、布尔、路径节点编辑与导入 worker）。

### 7.51 本轮（2026-10-30，第五十批：笔工具、布尔、路径节点编辑与导入 worker）

- 诉求：F 阶段余项四件——Web Worker（缩略图/索引/导入）、笔工具、布尔、
  路径编辑。三项编辑器能力落地，Web Worker 落地导入分析，缩略图与索引给出
  切片边界。
- 笔工具（续 7.45）：
  - `lib/workspace-path.ts` 的 `contentRect` 改为只收端点、再解析三次贝塞尔的
    极值。原先把控制点当 bbox 边界，斜曲线会把 x/y/width/height 撑大；参考端
    `content->selrect` 用的是曲线极值，不是控制点包围盒。
  - `lib/workspace-pen.test.ts` 的曲线 bbox 断言改为 `-80/9` / `80/9`（该曲线
    x(t) 的极值），6 个文件 61 例通过。
- 布尔（`bool.cljs` create-bool 的移植）：
  - `lib/render-wasm/bool.ts`：wasm ABI 桥。`_start_temp_objects` → 操作数
    subtree 逐个 `set_object` → `_init_shapes_pool` → `_alloc_bytes(16*n)` 逆序
    写 uuid 的四个 u32 → `_calculate_bool(rawType)` → 头 u32 是段数、其后每段
    7 个 u32 拷成 `PathData` → `_free_bytes`，finally `_end_temp_objects`。
    RawBoolType 为 union 0 / difference 1 / intersection 2 / exclude 3。内存
    增长会 detach `HEAPU32`，alloc 与 calculate 之后各重读一次视图。
  - `lib/workspace-bool.ts`：操作数排序（`orderByIndexedShapes` 逆序 DFS，
    top-first）、过滤 frame/variant/组件副本、children 反转为 bottom-first、
    head = difference 取 children[0]、其余取最后一个、样式从 head 继承、
    change 列表为 add-obj（index = headIndex + 1）+ 各 operand 清 layout-item
    的 mod-obj + mov-objects。
  - `components/workspace-wasm-canvas.tsx`：`performBool` 一次写（写前算内容，
    失败只在 store 报错、不碰文件）；快捷键 Ctrl/Cmd+Alt+U/D/I/E，只在 idle
    且可编辑时生效。渲染器未 ready 或算不出内容时不做纯 JS 回退（已注释）。
  - `lib/workspace-bool.test.ts` 15 例（排序、过滤、head、样式、change 形态）。
  - 未做：`change-bool-type`、`bool-to-group`——两者要先有图层/右键菜单切片。
- 路径节点编辑：
  - `lib/workspace-node-edit.ts`：`pathEditNodes`（显式闭合段折进首锚点，曲线
    闭合时 out←c1、首锚点 in←c2）、`nodesToSegments` / `contentFromNodes` /
    `nodesToSvgPath`、`moveNode`、`moveHandle`（mirror 关掉 Alt 就断开对称）、
    `deleteNode`（子路径少于 2 节点整组丢弃）、`isEditablePath`、`hitNode` /
    `hitHandle`（6 屏幕像素半径）、`buildNodeEditChange`（一次 mod-obj：
    content/x/y/width/height/selrect/points）。
  - store：`nodeEdit: { shapeId, nodes, selected } | null` 切片与 `setNodeEdit`。
  - overlay：编辑中隐藏 selection 轮廓、bounds 与 resize/rotate 手柄；画预览
    path、每锚点方框（选中态高亮）、每手柄的连线与圆点。尺寸都除 zoom，缩放
    不变粗。
  - canvas：move 工具下双击路径进入；拖锚点或手柄实时改节点，释放时一次
    提交（`sendUpdateFile` → 本地镜像 → 索引重建 → wasm 增量上传 → 节点回写）；
    pointercancel 与 Escape 回滚到按下快照；Delete/Backspace 删点，最后一个
    子路径删空时改走一次 del-obj 删形状；Enter 退出；切工具、切页、卸载都关闭
    编辑。
  - `lib/workspace-node-edit.test.ts` 18 例。
  - 偏差（已注释）：不做节点插入（点中某段加点）与分段（split）、不处理 shape
    transform（与既有 overlay 一样按世界坐标近似）、无对齐与吸附。
- 导入分析的 Web Worker：
  - `lib/import-analyze.worker.ts`：module worker，直接收 `File`、
    `arrayBuffer()` → `analyzeImportBytes`，异常回 error message。
  - `lib/import-analyze-worker-client.ts`：懒创建单例、pending Map 按 id 结算、
    worker error 时全部 settle(null) 并终止、`disposeImportAnalyzer`。
  - `lib/binfile.ts`：抽出 `analyzeImportBytes(bytes)`；`analyzeImportFile` 先走
    worker，返回 null（node、无 Worker、构造失败）再同步回退。新增
    `ImportAnalysis` 联合类型。
  - `components/import-dialog.tsx` 卸载时 dispose，避免对话框每次开合堆 worker。
  - 缩略图与索引仍留后，边界是独立的：缩略图要在 worker 里构建 wasm 渲染器
    与 OffscreenCanvas（`render-wasm/bridge.ts` 依赖 `document`）；索引的
    `lib/workspace-index.ts` 是同步 quadtree，每次写都重建，转 worker 需要
    常驻 page 状态与异步总线。本轮只落地导入分析。
- 验证：`npx tsc --noEmit --incremental false` 退出 0；`npx vitest run` 82 文件
  1841 例全过；`npx next lint` 无告警（顺带修了 `render-wasm/bool.ts` 局部变量
  名 `module` 触发 no-assign-module-variable、`workspace-pen.ts` 未用的
  `pointsRect`）。
- 下一步：Web Worker 余项（缩略图、索引）、F5.7 的 comments/插件注册/
  `subscribe-team`；阶段 B 的 M0/M1 待开工。

### 7.52 本轮（2026-11-02，第五十一批：F9.14 dashboard 缩略图 Web Worker）

- 诉求：把 `render-thumbnail-with-wasm` 从 CLJS worker 构建移植到 Next.js 的
  DedicatedWorker；dashboard 卡片首帧无 thumbnail-id 时离屏生成，经
  create-file-thumbnail 持久化。承接 7.51 的 Web Worker 余项（缩略图）。
- 数据基础（`lib/thumbnail.ts`）：THUMBNAIL_WIDTH=300、纵横比与目标尺寸；
  `components/dashboard-grid.tsx` 用 `use-visible`（IntersectionObserver）门控，
  仅可见卡片入队，已有 thumbnail-id 直接走 assets/by-id 出图。
- worker 端渲染（`lib/thumbnail-render.ts`）：initialize-viewport 传
  :force-sync true + :on-render；无 image fill 走 process-pending 同步路径即时出图。
- 超时兜底（关键设计）：process-pending 的 beicon rx 图片管线在 worker 作用域内
  不调度 complete（CDP 探针全程无 fetch 痕迹），on-render 永不触发。
  initialize-viewport 返回后 8s 内未触发则强制 renderSync——形状已上传，产出无图
  填充的降级缩略图；生产环境资源服务可达时 fetch 正常完成，超时不触发。
- worker 入口（`lib/thumbnail.worker.ts`）：boot shared.js + wasm module；
  installGlobals 恒置 penpotPublicURI=location.origin（cf/resolve-file-media 需绝对
  URL）；请求串行处理。主线程客户端（`lib/thumbnail-worker-client.ts`）懒创建单例、
  pending Map 按 id 结算、dispose。持久化（`lib/thumbnail-persist.ts`）canvas blob →
  create-file-thumbnail。
- 基础设施：从 `bridge.ts` 抽出 `render-wasm/module.ts`（ensureWasmModule，worker 不
  依赖 document）；`interop.ts` 加 KEY.addHandlers（worker 侧注册 penpot/objects-map/v2，
  该 handler 属 app.main，main.js 需 document 无法进 worker）。
- next.config.mjs：worker chunk 末尾的 `_N_E = __webpack_exports__` 赋值在无声明的
  独立脚本里抛 ReferenceError，processAssets 阶段按 `_worker_ts` 文件名剥离。
- 验证：`tsc --noEmit`、`next lint`、`vitest` 全过；CDP 探针确认 create-file-thumbnail
  命中且网格缩略图数增长（imgs 4→5）。调试痕迹（traceWasmCalls/traceThumbnail/fetch
  wrapper）已清理。
- 下一步：Web Worker 余项（索引，`lib/workspace-index.ts` 同步 quadtree 转常驻）、
  F5.7 的 comments/插件注册/`subscribe-team`；阶段 B 的 M0/M1 待开工。

### 7.53 本轮（2026-11-02，第五十二批：F5.7 dashboard `subscribe-team` 实时刷新）

- 诉求：dashboard-context.tsx 一直承诺却从未挂载的团队 WebSocket 订阅——CLJS
  `dd/initialize` 发 `subscribe-team`，`process-message` 在远端变更落地时刷新团队切片。
  F8.2 的 workspace 客户端（`lib/workspace-collab.ts`）刻意把 dashboard 订阅留白
  （见 7.46），本切片是它在 dashboard 侧的补齐。
- 传输复用：直接用 `lib/workspace-socket.ts` 的 `createWorkspaceSocket`/
  `workspaceSocketUri`/`encodeClientMessage`——连 `config.backendOrigin` 的
  `/ws/notifications?session-id=<uuid>`，onOpen 与每次重连发 `subscribe-team`，stop 关闭。
  后端 `subscribe-team` 会附带 organization topic，故团队与组织两级消息都到达。
- 纯逻辑（`lib/dashboard-notifications.ts`）：`classifyDashboardNotice` 按
  `workspace/notifications.cljs` 的 dashboard 分支建 `DashboardNotice` 联合——
  file-change/file-deleted/file-restored/library-change → `refetch-files`；
  team-membership-change（需 team-id + change∈added/removed）→ `membership-change`；
  team-role-change / team-organization-change → 对应重拉；notification → `system`{code,message}；
  foreign topic 或未知 type → `ignored`；已知 type 缺字段 → `malformed`（走 onError，不断连）。
  topic 过滤对齐 workspace：只保留 zero-uuid/team/profile/organization。
- provider 接入（`lib/dashboard-context.tsx`）：`organizationId` 从当前 team 行 memo 出，
  订阅 effect 依赖 [teamId, profileId, organizationId, notifyInfo, load*]——只有团队/
  资料/组织真变化才重建连接（重拉 teams 不改 organizationId 时不拆连接）；`onNotice` 路由：
  refetch-files → loadProjects+loadRecentFiles，membership/role/organization-change →
  loadTeams+loadMembers，system → 有 message 才 `notifyInfo` toast（升级/维护重载对话框是
  已记录缺口）。用稳定的 `info`（useCallback）而非整个 context 值，避免每次 toast 拆连接。
- 测试（`lib/dashboard-notifications.test.ts`，15 例）：FakeSocket harness 镜像 F8.2——分类各型、
  topic 过滤、malformed、onOpen 订阅、重连重发、onNotice 转发、ignored 静默、malformed→onError 不断连、
  stop 关闭。
- 验证：`tsc --noEmit`、`next lint`、`vitest`（86 文件 1889 例）全过。传输层已由 F8.2/F8.3
  浏览器冒烟验证，本切片复用同一套，未再跑双标签端到端（需 devenv + 触发远端团队变更）。
- 更正：F5.7 明细里的「插件注册」实为 F7 已交付（`add-profile-plugin`/`remove-profile-plugin`
  乐观更新，见 7.44），此前误列为待办；本切片后 F5.7 仅剩 comments。
- 下一步：F5.7 余下 comments（数据层 + workspace 侧栏线程 + 画布 pin 气泡，全新 greenfield）；
  Web Worker 余项（索引）；阶段 B 的 M0/M1 待开工。

### 7.54 本轮（2026-11-02，第五十三批：F5.7 comments 数据层、控制层、侧栏面板与画布 pin 气泡）

- 诉求：F5.7 收尾的 comments（全新 greenfield）。研究后的关键更正：后端
  `rpc/commands/comments.clj` 不发布任何 msgbus 事件（只发通知邮件），前端
  `workspace/notifications.cljs` 也没有 comment 路由——参考应用本身就是「打开面板时
  RPC 拉取 + 变更后刷新」，所以下述实现不设 comment WS 事件，与 CLJS 行为一致。
- 数据层（`lib/workspace-comments.ts`，无头可测）：`CommentThread`/`Comment` 行形状
  （kebab-case 键，与 transit 解码边界一致）；mention 令牌 `@\[name\]\(id\)` 的
  抽取/解析/格式化；`validCommentContent`（零宽空格不算内容）；`visibleThreads`/
  `threadsMentioning`/`sortThreads`（最旧在前、同刻按 id）；`frameIdForPosition`（最深
  包含点的 frame，否则 root）；`groupBubbles`（屏幕距 <32px 归并，即 CLJS
  `overlap-bubbles?`）；14 个 RPC 包装对齐 api-types 的 kebab-case 参数，position 走
  `encodeRecordValue("point")` 打 `#point` 标签（沿用 collab pointer-update 范式）；
  建线程复刻 CLJS 两步流（create 后 get-comment-thread 取完整行）。
- 控制层：`lib/workspace-store.ts` 新增 comments 切片（status/threads/replies/
  loadingReplies/openThreadId/panelOpen/filter/showResolved + `setWorkspaceComments`）；
  `lib/workspace-comments-actions.ts` 驱动 RPC 并乐观写切片（load、open 拉 replies +
  清未读 + mark-read、submitReply、createThreadAtCenter、resolve/reopen、删线程/删回复、
  mark-all-read）。简化：新建线程落在当前视口中心并锚定其下 frame，不是画布点选。
- UI：`components/workspace-comments-panel.tsx` 替换右侧栏 options 区的样式面板
  （三档过滤 radio + hide-resolved 复选 + mark-all-as-read + 线程卡片带未读描边 +
  展开线程的无文字 resolve 复选框（对齐 CLJS）+ 回复编辑器 + 删线程走
  `modals.delete-comment-thread` 确认弹窗）；`components/workspace-comment-bubbles.tsx` 在
  viewport overlay 的世界坐标层画编号气泡（`scale(1/zoom)` 保持屏幕尺寸，圆走
  `pp-overlay-handle` 的 pointer-events 分层，点击打开线程）；shell 接线：按 file 加载
  线程、右侧栏 comments 按钮接入 onClick/aria-pressed/计数 title；`workspace.css` +275；
  词条全部复用 en.po 既有键（生成器 1019/1019）。
- 延后项（如实登记）：画布点选落位、pin 拖动（update-comment-thread-position +
  undo）、@提及自动补全、气泡组浮卡、owner 头像、timeago 时间戳、图片附件、
  点击气泡 zoom 到线程、dashboard 未读卡片。
- 测试：`lib/workspace-comments.test.ts` 32 例（纯函数 + 9 个命令的 stubFetch 线形断言）；
  `lib/workspace-comments-actions.test.ts` 12 例（store 断言；一处纠正：GET 命令的网络错误
  会走 1s/2s/4s 退避重试，error 分支测试改用不可重试的 500）。验证：`tsc --noEmit`、
  `next lint`、全量 `vitest`（88 文件 1933 例）全过；浏览器冒烟未跑（本机无 docker 后端）。
- 至此 F5.7 与整个 F5 完成。
- 下一步：阶段 B 的 M0/M1（Cargo workspace + transit crate）；Web Worker 余项（索引）；
  comments 延后项按需独立切片。

### 7.55 本轮（2026-11-02，第五十四批：comments 画布点选落位与 pin 拖动）

- 诉求：7.54 延后项的第一独立切片——补齐 F5.7 的核心 UX：在画布上点选位置建线程
  （CLJS `:comments` 绘制工具的角色）与拖动 pin 改位置（CLJS
  `update-comment-thread-position`）。
- 数据层（`lib/workspace-comments.ts`）：新增坐标纯函数 `clientPointToWorld`（svg
  元素 client rect → 世界 vbox 的 viewBox 逆映射，退化尺寸回退 vbox 原点）与
  `screenDeltaToWorld`（屏幕像素位移除以 zoom，pin 在 `scale(1/zoom)` 组内精确跟随
  光标）；新增 RPC 包装 `updateThreadPosition`（id + `#point` position + frame-id，
  对齐 api-types）。
- 控制层：store comments 切片新增 `placing`/`placementPoint`；actions 新增
  `startCommentPlacement`（进入落位并打开面板）、`setPlacementPoint`、
  `cancelCommentPlacement`、`createThreadAtPlacement`（未点击时回退视口中心）、
  `setThreadDragPosition`（拖动预览：只乐观写位置、不发 RPC）与
  `moveThreadToPosition`（落点提交：按新点重新锚定 frame + 乐观写 +
  `update-comment-thread-position`；进 undo 栈仍延后，shell undo 只记对象变更）。
- UI：`components/workspace-comment-placement.tsx`（落位捕获层，挂在 viewport
  overlay 气泡之后：全视口 catcher rect 复用 `pp-overlay-handle` 分层，pointer
  按下经 `clientPointToWorld` 取点/移点，选中点后画 dot + `foreignObject`
  浮动 composer（300×170 屏幕像素，Escape/取消退出、提交
  `createThreadAtPlacement`））；`workspace-comment-bubbles.tsx` 的 pin 改为
  pointer 驱动：>4px 位移进入拖动（单线程 pin 才可拖，组 pin 保持点击打开
  首线程），拖动中 `setThreadDragPosition` 实时预览，松手
  `moveThreadToPosition` 提交，pointercancel 还原；panel 列表页脚由「textarea +
  提交」改为单个「Add comment」按钮进入落位（文字收集移到画布浮动
  composer，对齐 CLJS create-draft 手势）；`workspace.css` +35（catcher 十字光标、
  dot、浮动卡片、按钮行；其余复用 panel 的扁平类）。词条零新增（1019/1019）。
- 测试：`workspace-comments.test.ts` 36 例（+4：clientPointToWorld 正/退化、
  screenDeltaToWorld 含 zoom<=0）；`workspace-comments-actions.test.ts` 18 例（+6：
  placement 全流程、createThreadAtPlacement 回退、moveThreadToPosition 锚定+提交、
  setThreadDragPosition 零 fetch）。验证：`extract-translations` 0、`tsc --noEmit` 0、
  定向与全量 `vitest`（88 文件 1943 例）0、`next lint` 0；浏览器冒烟未跑（本机无
  docker 后端，同上批口径）。
- 剩余延后项：@提及自动补全、气泡组浮卡、owner 头像、timeago、图片附件、
  点击气泡 zoom 到线程、pin 拖动进 undo、dashboard 未读卡片。
- 下一步：阶段 B 的 M0/M1；Web Worker 余项（索引）；comments 余下延后项按需切片。

### 7.56 本轮（2026-11-02，第五十五批：comments @提及补全、组浮卡、头像、timeago 与 zoom 到线程）

- 诉求：7.55 余下延后项的第二独立切片——@提及自动补全、组 pin 浮卡、owner
  头像、timeago 时间戳与点击 pin zoom 到线程（CLJS
  `comments-mentions-choice`、`comment-avatar*`、`app.common.time/timeago`、
  `center-to-comment-thread` 的角色）。
- 数据层：新 `lib/timeago.ts`（`Intl.RelativeTimeFormat` 替代 date-fns 的
  distanceToNow+addSuffix，同语言短语零依赖，nowMs 可注入）；
  `lib/workspace-comments.ts` 加 mention 三件套（`currentMentionQuery` 正则定位
  非词内 `@` 片段、`filterMentionCandidates` 大小写不敏感匹配 fullname/email 并
  截四、`insertMentionToken` 写 `@[fullname](id) ` 并回报新光标）与 zoom 三件套
  （`calculateZoomToUngroup` 1.75 步长 + 12 步上限防重合点发散、`centeredVbox`
  与 `threadFocusCenter` 的 160px center-to-comment-thread 偏移）；
  `profilePhotoUrl`（lib/settings.ts）入参放宽为 `{ "photo-id" }`，comment 行
  可直接复用。
- 控制层：store comments 切片加 `members`；`loadCommentMembers`（get-team-members，
  失败保留旧列表）；`registerCommentViewportFocus` 注册点（canvas 拥有视口，
  命令跨 handle 边界，同插件桥接口径）与 `focusCommentThread`（按
  `calculateZoomToUngroup` 缩放居中后打开；未注册时退化为仅打开）。
- UI：新 `components/comment-avatar.tsx`（照片走 assets/by-id，缺图客户端
  canvas 生成 initials，仿 TeamPicture 不在 SSR 生成）；新
  `components/comment-mention.tsx`（`useMentionAutocomplete` hook +
  `MentionSuggestions` 弹窗：ArrowUp/Down 移动、Enter/Tab 插入、pointerdown
  抢在 blur 前拾取、无候选显示 `comments.mentions.not-found`）；panel 列表卡片
  与回复行加头像 + timeago、详情/落位两处 composer 接补全弹窗；bubbles 单线程
  pin 点击改 `focusCommentThread`，组 pin 改为切换浮卡（每行
  头像/#seqn/preview，点击行 focus 对应线程）；shell 接线
  `loadCommentMembers`（teamId 存在时）与 focus 注册（canvas handle 的
  setZoom/setCenter + `threadFocusCenter`）；`workspace.css` +140（头像圆片
  32/24、时间戳、弹窗、组浮卡、placement shell 贴底、thread-card 网格改
  avatar 跨两行的三列）。落位浮动 composer 加高 170→250 为弹窗留位
  （foreignObject 裁剪溢出）。
- 偏差与剩余延后项（如实登记）：组浮卡不做点击外部关闭（二次点 pin 或
  组解散时关闭）；pin 本体保持编号圆片非头像；图片附件、dashboard 未读卡片、
  pin 拖动进 undo、回复编辑仍延后。
- 测试：`lib/timeago.test.ts` 4 例；数据层 49 例（+13：mention 三件套、
  `calculateZoomToUngroup`、`centeredVbox`、`threadFocusCenter`）；actions 22 例
  （+4：`loadCommentMembers` 成功/失败保留——error 分支仍用不可重试 500，沿用
  7.54 纠正——与 `focusCommentThread` 居中/退化两路）。验证：`extract-translations`
  1020/1020（首次收进 `comments.mentions.not-found`）0、`tsc --noEmit` 0、全量
  `vitest` 89 文件 1964 例（+21）0、`next lint` 14 文件 0；浏览器冒烟未跑（本机无
  docker 后端，同上批口径）。
- 下一步：阶段 B 的 M0/M1（backend-rust，排除目录需先授权）；Web Worker
  余项（索引）；comments 余下（图片附件、dashboard 未读卡片、进 undo、回复编辑）。

### 7.57 本轮（2026-11-02，第五十六批：comments 回复编辑与 dashboard 未读通知卡片）

- 诉求：消化 7.56 登记的 comments 余下延后项。调研结论两项修正：
  **图片附件在本版本不存在**（后端 `comments.clj` 无 attachment 命令、CLJS
  `ui/comments.cljs` 亦无上传 UI，头像的 image 与此无关），改登记为范围外；
  **pin 拖动进 undo** 需要贯通 canvas 提交管线（见下批），本批不动。
- 回复编辑：actions `editCommentInThread`（update-comment RPC 回新行替
  replies 行，首评另同步 thread.content 投影供列表与 pin 读）；panel 新增
  `ReplyEditor` 内联表单（自己的行编辑按钮 ✎，保存 labels.save/取消
  labels.cancel，validCommentContent 门控）；首评行编辑依赖 replies[0] 加载
  完成；编辑框为纯文本，mention 弹窗仍只在 composer（偏差登记）。
- dashboard 未读卡片：数据层 `fetchUnreadCommentThreads`（get-unread-
  comment-threads，后端已按 profile 的 :dashboard-comments 偏好过滤）+
  `sortByModifiedDesc` + `groupThreadsByFileAndPage`（仅连续同 file+page 合
  组，CLJS reduce+cons 同义）；`components/dashboard-comments.tsx`（bell +
  未读红点 + 下拉 feed + mark all read 复用 `markAllThreadsRead` + 行点击深
  链导航）；sidebar 挂载并**修正历史误登记**（旧注释称 comments 面板为
  SaaS 特性，实为 CLJS 仅 gate team+profile，无订阅限制）。
- `?thread-id=` 深链（navigate-to-comment-from-dashboard 的对应）：
  `workspaceHref` 可选 threadId、`parseWorkspaceQuery` 解析 thread-id、shell
  在 comments status ready 后一次性 `focusCommentThread`（zoom+center+open
  全链路复用 7.56 的 viewport focus 注册）。
- pin 拖动进 undo（调研完成，待独立批次）：后端 `changes.cljc` 已实现
  `:set-comment-thread-position` 的 process-change 与 changes_builder（与
  CLJS move-comment 同路）；重写端 undo 栈（`lib/workspace-undo.ts`）条目就
  是 UpdateFileChange，接入点：change 联合类型加分支、invertChanges 需旧
  position（从 comments slice 取）、applyUpdateChanges 跳过该类型另走
  threads patch、canvas 提交管线与 bubbles 拖动收尾接线。
- 偏差（如实登记）：feed 行仅显 file-name（后端 SQL 未 join page 名，CLJS
  的 :page-name 无来源）；mark-all-read 无成功 toast（壳无 toast 面，重拉
  feed 即反馈）；下拉不做点击外部关闭（需共享 dropdown 原语）。
- 测试：+6（actions 编辑 2 例：普通 reply 替换不动投影、首评同步 thread.content；
  数据层 `sortByModifiedDesc` 1 + `groupThreadsByFileAndPage` 2 + GET wrapper
  1；`parseWorkspaceQuery`/`workspaceHref` 各改断言）。验证：extract 1022
  （首次收进 `dashboard.notifications[.view]`，其余键均已存在）0、`tsc` 0、
  全量 `vitest` 89 文件 1970 例 0、`next lint` 9 文件 0；修一处实现缺陷
  （分组 unshift 方向反转组序，改保序 push，测试抓出）。浏览器冒烟未跑
  （本机无 docker 后端，同上批口径）。
- 下一步：pin 拖动进 undo（按上节调研落地）；阶段 B 的 M0/M1（backend-rust，
  排除目录需先授权）；Web Worker 余项（索引）。

### 7.58 本轮（2026-11-03，第五十七批：comments pin 拖动接入 undo 栈）

- 诉求：7.56/7.57 登记的最后一项 comments 余项——pin 拖动进 undo，按 7.57 节
  调研的接入点落地（对齐 CLJS `move-comment`：拖动经 `commit-changes!` 入 undo，
  undo/redo 时 watch 再同步 comment-thread 表）。本批后 F5.7 comments 全部交付。
- wire 层（`lib/transit.ts`）：`UpdateFileChange` 联合新增
  `set-comment-thread-position` 分支（page-id/comment-thread-id/frame-id?/position?，
  与后端 `schema:change` 对齐）；position 走 `"point"` record tag（后端
  `point?` instance 检查，与 selrect/points 同族）；frame-id/position 可为 nil。
  逆对 `undoPosition`/`undoFrameId` 为 client-only 伴随字段，`encodeUpdateChange`
  不上 wire（测试钉住）。
- undo 层（`lib/workspace-undo.ts`）：`invertChanges` 新增分支从伴随字段构造逆
  change（镜像 CLJS changes_builder 的 redo/undo 成对产出）；
  `applyUpdateChanges` 显式跳过该类型（pin 位置不在 shape 模型内）。
- 提交管线（`lib/workspace-comments-actions.ts` + canvas）：actions 新增
  `registerCommentMoveCommit` 注册表（同 7.56 `registerCommentViewportFocus`
  模式）；`moveThreadToPosition` 改造——乐观写 → 经 canvas `sendUpdateFile` 提交
  （入 undo 栈与文件投影）→ RPC `update-comment-thread-position` 降级为表同步
  best-effort（CLJS ::aux 语义，失败仅记日志）；提交被拒/失败回滚乐观写
  （CLJS `:on-error` rollback-position）；无 canvas 时回退纯 RPC（旧行为）。
  canvas 注册 effect 包住 `sendUpdateFile`；`performHistory`（undo/redo）应用后
  逐条 `applyCommentThreadPositionChange`——patch comments slice 并重发表 RPC
  （CLJS undo-origins 的 sync-comment-thread-position）。bubbles 未改（drop 仍调
  `moveThreadToPosition`，管线在 action 内部切换）。
- 偏差：undo 后 position 为 nil 的 change 只改帧锚点、保留 slice 中位置
  （`CommentThread.position` 类型必填；CLJS 该场景删投影条目）。
- 测试：+7（invert 伴随字段互换、apply 忽略模型不变、encode point tag 与
  伴随字段不上 wire、nil 对 round-trip、commit 路由含 undo 对与表同步、
  提交被拒回滚不发 RPC、undo 应用镜像+重同步）；`tsc` 0、全量 `vitest`
  89 文件 1977 例 0、`next lint` 0。浏览器冒烟未跑（本机无 docker 后端，同
  上批口径）。
- 下一步：F5.7 comments 无余项；阶段 B 的 M0/M1（backend-rust，排除目录需先
  授权）；Web Worker 余项（索引）。

### 7.59 本轮（2026-11-03，第五十八批：F9.15 命中检测索引 Worker 化）

- 诉求：阶段 F 最后一个登记余项——Web Worker 余项（索引），对齐 CLJS
  `frontend/src/app/worker/selection.cljs`：quadtree 构建移入 DedicatedWorker。
  此前 canvas 内 16 个增量重建点（除页面装载外）全在主线程重建索引。
- worker 层（`lib/workspace-index.worker.ts`）：只搬重的一半——build——并跨页
  常驻；索引本体是纯数据（quadtree 节点、parents/clip 条目、shape 快照），
  structured clone 原样送回，指针热路径继续同步查询。查询裁决留在主线程
  （与 CLJS selection worker 的偏差，代码注释已登记）：hover/area 裁决走
  wasm `$APP` 适配器（sort-ids/intersect-position），绑定 canvas GL 上下文
  不可序列化；build 是每 shape 一次 quadtree 插入的贵半，查询是对数级走树。
  `buildIndexReply` 纯函数（seq 回声 + error 字符串兜底），`typeof self` 守卫
  使 vitest 可导入（同 `lib/thumbnail.worker.ts` 装置）。
- client（`lib/workspace-index-client.ts`）：`createIndexBuilder`——常驻 worker +
  序号协议：每次 schedule 盖新 seq，旧回复丢弃（被取代模型的慢 build 永不
  覆盖当前索引）；同步构建三级兜底（环境无 Worker、spawn 失败、pass 抛出或
  channel 错误），失败后置 broken 旗永久回主线程；`dispose` terminate 后下次
  schedule 重生。契约上注入的 spawn 负责接线 message/error 监听（与
  `defaultSpawn`、`thumbnail-worker-client` 同构）。
- canvas 接线：`scheduleIndex` helper（`indexBuilderRef`），16 个增量模型变更点
  全部改走 schedule——`indexRef` 以旧索引继续同步服务指针查询直至回复落地；
  页面装载点保留同步构建（页面首次 hover 永不见空索引）；卸载时 dispose。
- 测试：+8（buildIndexReply 2：与同步构建等值、毒 getter 迫使 build 抛产出
  error 回复；createIndexBuilder 6：最新 seq 送达、superseded 丢弃、pass 失败
  兜底结算、channel 错误结算、无 worker 同步构建、dispose 终止与重生）；
  其中 4 例本轮修复：测试 `spawnFake` 未履行 spawn 契约的监听接线，导致
  client 的 reply 处理从未被调用。`tsc` 0、全量 `vitest` 90 文件 1985 例全过、
  `next lint` 0。浏览器冒烟未跑（本机无 docker 后端，同上批口径）。
- 下一步：阶段 F 登记余项清零（唯 F2 行的 `@penpot/ui` 接线为历史口径，
  实质已由自研组件满足）；阶段 B 的 M0/M1（backend-rust，排除目录需先授权）。

### 7.60 本轮（2026-11-18，第五十九批：登记阶段 G「去 CLJS 化」）

- 口径：用户要求仓库内所有 CLJS 最终都用 TypeScript 重写。核对后确认仓库无 `*.cjs` 文件，cjs 指 ClojureScript；`backend/` 的 `.clj` 不是 CLJS，按“抛开后端”不纳入。
- 静态盘点（排除 `node_modules`/`target`/`.cpcache`/`vendor`）：`frontend/src` 682 `.cljs` / 154,262 行（`ui` 442/90,005、`data` 111/35,821、`plugins` 32/9,852、`render_wasm` 11/4,672、`util` 53/6,059、`worker` 7/1,062）；`frontend/test` 140/28,379；`exporter/src` 34/3,850；`library/src/lib` 2/505；`common/src` 156 `.cljc`/47,379；`common/test` 99 `.cljc`/30,598。新端 TS 面：app 7,477 + components 29,182 + lib 64,856。
- 边界：`backend/` 与 Clojure 构建脚本不在范围；`common/` 的 Clojure 分支保留，只做前端/Node 侧 TS 镜像；`frontend/text-editor/` 是 JS，不是 CLJS；`render-wasm` 是 Rust；`mcp`/`plugins`/`media-processor` 已是 TS。
- 顺序（已写入 §4 阶段 G）：G1 补齐新端入口 → G2 exporter TS → G3 library TS → G4 frontend 旧端收尾并停 shadow-cljs → G5 common 前端镜像收尾。理由：入口缺口影响功能对等；exporter/library 边界独立、可单测；frontend 量最大放后面；common 受后端约束最后收口。
- 未改代码；仅更新 `rewrite.md`。

### 7.61 本轮（2026-11-18，第六十批：G1 首片 `/settings/integrations`）

- 口径：G1 第一片。侧栏在 `mcp`/`access-tokens` flag 下已列出该路由，但 `app/settings` 没有对应 page，点击得到 404；按 `frontend/src/app/main/ui/settings/integrations.cljs`（666 行）与 `integrations.scss`（241 行）移植。
- 新增：`lib/integrations.ts`（命令封装、mcp/个人令牌过滤、有效期判断、`mcpServerUrl`、`formatTokenDate`、`tokenSubtitle` 与 20 例单测）；`components/integrations-dialogs.tsx`（CopyField / Toggle / 创建弹窗 / 已创建弹窗 / TokenFlow）；`components/integrations-token-item.tsx`（令牌行与菜单）；`app/settings/integrations/page.tsx`；`styles/integrations.css`。
- 修正：`updateProfileProps` 之前把 props 当普通对象交给 transit，键到后端是字符串，而 `schema:update-profile-props` 是闭集 keyword 键，回 400；现与 `customShortcutsWire` 一致用 `keywordMap` 包装。MCP 开关此前因此只弹 toast、状态不落库。
- 翻译：抽取脚本只认静态调用点；本轮把弹窗标题、开关文案与成功通知从数据表/三元参数改成字面量调用，en 目录 1,299/1,299。
- 验证：`tsc` 0；`next lint` 0（仅既有 warning）；全量 `vitest` 102 文件 2,190 例全过。docker 后端 + `:3450` 外壳冒烟（Edge）：注册 → 两区块渲染 → 生成 MCP key（354 字符）→ 开关转 `aria-checked="true"`、URL 为 `mcp/stream?userToken=` → 创建个人令牌（720h）→ 过期文案 → 菜单删除 → 空态恢复；无 400（仅 favicon 404）。
- 下一步：G1 余项 `/render-sprite/:file-id`、`/subscribe-nitrate`、应用内 release notes、导出入口。

### 7.62 本轮（2026-11-18，第六十一批：G1 第二片 `/subscribe-nitrate`）

- 口径：G1 第二片。旧端把该路由登记在 `:admin-console` flag 下，页面本身不渲染内容：先把共享 storage 的 `::nitrate-entry-pending-popup` 置 true，登录用户转 `/dashboard-recent?team-id=`，否则转注册页（`frontend/src/app/main/ui/nitrate/entry.cljs`）。
- 新增：`app/subscribe-nitrate/page.tsx`（等 `get-profile` 落定后置位并 `router.replace`；与 `rt/nav` 的差别是 replace，后退不会重放）；`lib/storage.ts` 增加共享 `penpot` storage（键 `penpot:<ns>/<name>`，与 CLJS `encode-key` 同形，值为 `with-meta` transit）；`lib/nitrate.ts` 增加置位/查询/消费与 `nitrateEntryProps`（移植 `use-nitrate-entry-popup` 的 `cond->`）。
- 接线：`app/dashboard/layout.tsx` 挂 `useNitrateEntryPopup`——flag 存在时消费，写 `onboarding-viewed`/`release-notes-viewed`（`NEXT_PUBLIC_PENPOT_VERSION`）并按需写 `nitrate-onboarding-viewed false`，随后打开 `NitrateFormModal`（复用 F5.7）。
- 单测：`lib/nitrate.test.ts` 新增 5 例（CLJS 键名与 `["~#'",true]` 编码、非 true 值、三段 props 分支），该文件 36 例。
- 验证：`tsc` 0；`next lint` 0；全量 `vitest` 102 文件 2,195 例。docker + `:3450` 冒烟（Edge，`air-gapped-conf` 下走离线 connectivity）：匿名访问转注册页且 flag 为 `["~#'",true]`；注册后落 `/dashboard/recent`，企业表单打开、flag 清空、刷新不再弹；DB 中 `profile.props` 为 `onboarding-viewed true`、`release-notes-viewed "2.18"`、`nitrate-onboarding-viewed false`。错误仅 dashboard 模板缩略图 404（既有）。
- 下一步：G1 余项 `/render-sprite/:file-id`、应用内 release notes、导出入口。

### 7.63 本轮（2026-11-18，第六十二批：G1 第三片应用内 release notes）

- 口径：G1 第三片。旧端两处入口：关于菜单的 `labels.version-notes`（`modal/show {:type :release-notes :version (:main version)}`，见 `dashboard/sidebar.cljs` 的 `about-penpot-menu*`）与 `ui.cljs` 的 `show-release-modal?` 自动弹出（`onboarding` flag、无 `hide-release-modal`、无待消费的 nitrate 入口、`onboarding-viewed` 已置、`release-notes-viewed` 不等于当前 `:main` 版本、版本非 `0.0`）。外壳此前只有外链（`RELEASE_NOTES_URL`），菜单缺条目，dashboard 也没有自动弹出。
- 新增：`lib/release-notes.ts`（`mainVersion` 复刻 `v/parse` 的 `:main`；`releaseNotesContentVersion` 把 `0.0`/develop 别名到 2.18、未登记版本返回 null；`shouldShowReleaseNotes` 移植 `show-release-modal?`；2.18 的 start + 6 页内容表，文案与 `releases/v2_18.cljs` 逐字一致）；`components/release-notes.tsx`（`release-notes*` 的 slide/淡入状态机、圆点导航与 Continue/Let's go，挂载即写 `onboarding-viewed` 与 `release-notes-viewed`）；`styles/release-notes.css`（移植 `base.scss`/`common.scss`：888×500 两列、324 图、40 padding、version-tag、dots、fade；容器在 `ModalProvider` 内用 `:has(.pp-relnotes)` 解除 480 宽上限）；`public/images/features/2.18-*.{jpg,gif}` 7 张（约 1.78MB）。
- 接线：`components/dashboard-profile-menu.tsx` 关于子菜单首项 `labels.version-notes`，有内建内容则开弹窗，否则回落外链（CLJS 会打开空弹窗，属有意偏差）；`app/dashboard/layout.tsx` 新增 `useReleaseNotesPopup`，读渲染期的 `nitrate-entry-popup-pending?` 保证 nitrate 入口优先。同时修正 `/subscribe-nitrate` 的 `release-notes-viewed` 写入值：此前用完整版本号，现改为主版本 `2.18`，与 CLJS `(:main cf/version)` 及门控比较一致，否则每次进 dashboard 都会重弹。
- 单测：`lib/release-notes.test.ts` 14 例（`mainVersion`、内容版本登记与 `0.0` 别名、门控七个分支、内容表完整性）；全量 103 文件 2,209 例。
- 验证：`tsc` 0；`next lint` 0（仅既有 warning）；翻译抽取 en 1,300/1,300（新增 `labels.version-notes`）。docker + `:3450` 冒烟（Edge，`NEXT_PUBLIC_PENPOT_VERSION=2.18.0`）：新注册用户不自动弹 → 关于菜单条目 "Version 2.18.0 notes" → 弹窗 888×500、intro 与版本标签、6 圆点、末页 "Let's go" → 关闭；DB 写入 `release-notes-viewed "2.18"` 与 `onboarding-viewed true`；刷新不再弹；清掉 DB 戳记后刷新自动弹出。错误仅既有模板缩略图 404。
- 死路由登记：`/render-sprite/:file-id` 从 G1 余项剔除。旧端 `routes.cljs` 有登记，但 `ui.cljs` 没有 `:render-sprite` section 组件；exporter 走 `render.html?route=objects`（`frontend/scripts/_helpers.js` 生成，renderer 三处引用），全仓库无其它消费者；F6.6 已登记不做，G4 删旧路由时一并清理。
- 下一步：G1 余项导出入口（`api/export` 与 export jobs 未接，workspace 导出按钮禁用），随后 G1 收口进入 G2。

### 7.64 本轮（2026-11-18，第六十三批：G1 第四片 workspace 导出入口，G1 收口）

- 口径：G1 第四片。旧端导出有两条路：浏览器 render-wasm（`data/exports/wasm.cljs` → `render_wasm/api` 的 `render-shape-pixels/pdf/svg`）与服务端 exporter（`data/exports/assets.cljs` 的 `request-simple-export`：`POST ${public-uri}/api/export`，`:wait true` 返回 `{filename,mtype,uri}`，再由 `dom/trigger-download-uri` 下载）。外壳编译产物 `public/js/shared.js` 未把 wasm 导出函数暴露到 `$APP`（37 个 `$app$render_wasm$api$*` key 中无 `render_shape_pixels/pdf/svg`），故只能走服务端。
- 新增：`lib/workspace-export.ts`——`buildExportEntries`（每个 spec 一条、空 specs 跳过、空名字回退 object id）、`exportResourceName`、`exportParams`、`exportWireBody`（导出条目用 `keywordMap` 包 keyword 键，否则 exporter 的 `clojure.spec` 拒绝字符串键）、`exportShapes`（POST 后 `triggerDownloadUri`）；`lib/rpc.ts` 增加 `postTransit`；`lib/dom.ts` 的 mtype→扩展名补齐 png/jpeg/webp/svg/pdf/zip。
- 接线：`components/workspace-exports.tsx` 下载按钮改为真实导出（本地 `exporting` 态、`Exporting…` 文案、失败 toast `workspace.options.exporting-object-error`）；`components/workspace-main-menu.tsx` 文件→导出在选中形状含 specs 时启用，直接导出选中形状（多选/多 spec 由 exporter 打 zip）。
- 偏差（已登记）：无 export-state 进度 widget（`:wait true` 等到成品）；suffix 只在 `:suffix` 传一次（CLJS 侧栏把 suffix 预拼进 `:name`，exporter 再拼一次 → 双后缀）；`:is-wasm` 恒 true；文件→导出不移植 export-shapes 对话框的逐行 include 开关。
- 路由：dev 在 `next.config.mjs` 增加 `/api/export/:path*` → `PENPOT_EXPORTER_ORIGIN ?? PENPOT_ASSETS_ORIGIN`，排在 `/api/:path*` 之前；生产由 nginx 的 `location /api/export` 先路由到 exporter，Next 收不到。
- 联调修正：exporter 的 `::params` 要求 `:profile-id`，而 legacy `POST /api/export` 处理器先 conform、再挂会话 profile（`exporter/src/app/handlers.cljs`）；首版漏传时 400 `spec-validation`（`should contain key: :profile-id`）。现由 `useSession()` 取 `profile.id` 传入。
- 单测：`lib/workspace-export.test.ts` 11 例（entries 顺序/跳过空 specs/名称回退、resource 名、suffix 只一次、`~:profile-id` 与嵌套 keyword 键、POST 与下载、空 specs 不发请求）。
- 验证：`tsc` 0；`next lint` 0（仅既有 warning）；全量 `vitest` 104 文件 2,220 例；翻译抽取 en 1,302/1,302。联通验证（真实 docker 栈 + `:3450` 外壳）：登录测试账号 → `clone-template welcome` 建含形状文件 → `POST http://localhost:3450/api/export`（transit body 含 `:profile-id`/`:is-wasm`/`:suffix`）→ 200 `{filename:"shape.png",mtype:"image/png",uri}` → 素材 URL 200 `image/png` 1,913 字节，证明 Next rewrite → nginx → exporter → 后端临时文件全链路可用。未做逐像素 UI 点击冒烟（按钮走同一函数，失败路径为 toast）。
- 下一步：G1 收口，进入 G2（exporter 全量 TS 重写）。

### 7.65 本轮（2026-11-18，第六十四批：G2.1 exporter TS 基础层）

- 口径：G2 第一片。exporter 共 34 文件 / 3,850 行 CLJS，另有 `common/src/app/common/render_wasm/`（约 1.6k 行）被 `app.wasm` 直接引用。运行契约不变：`node target/app.js`、cwd=`exporter`、`resources/wasm/render-wasm.{js,wasm}` 复制进 `target/`、构建期替换 `%version%`。因此新 TS 树落在 `exporter/src-ts/`，旧 `exporter/src` 继续跑，G2.7 一次性切换入口。
- 工程：`exporter/tsconfig.json`（ES2022 / ESNext / bundler / strict / noEmit）、`exporter/vitest.config.ts`（`src-ts/**/*.test.ts`）、`types/transit-js.d.ts`；沿用 `media-processor` 的 `.js` 后缀 import + `moduleResolution: bundler`，`tsc` 与 `esbuild` 消费同一份源码。
- 新增（`exporter/src-ts/app/`）：`logging`（父级阈值回退、`key=value` 记录、与 CLJS 同名 logger，默认阈值 100）、`errors`（`AppError` 携带 `type/code/hint`）、`flags`（`enable-`/`disable-` 左到右）、`version`（复刻正则与 `develop` 分支）、`uuid`（v4、`getU32` 大端四字）、`data`、`uri`（`ensurePathSlash`/`join`/查询串，数组重复 key）、`transit`（reader 把 map 归一成普通对象、uuid 转字符串、instant 转 `Date`、`penpot/pointer`；compact 写 Redis 与 job 记录，json-verbose 写 HTTP 响应体）、`config`（惰性 `getConfig`、默认值、严格整数解码、`managementKey` = 显式 key 或 HKDF-blake2b512/base64url）、`exchange`（`Exchange`/`Handler`）、`router`（`/api/export` 前缀剥离、`/`、`/jobs`、`/jobs/:id`，未知路由 `route-not-found`）、`util/mime`、`util/shell`（`tempfile` + 1h 定时删除 + `runCmd`）。
- 决策：`createRouter(legacy, jobs)` 把 job 处理器作为参数传入，避免 TS 侧模块环；`getConfig()` 惰性化（CLJS 在加载时读 env 并 `exit`），单测可注入 env；`uuid.parse` 保持抛错（CLJS 也抛，`parse*` 才返回 nil）；`config.flags` 只来自 `PENPOT_FLAGS`，与 CLJS `app.config/flags`（不含 defaults）一致；整数解码拒绝 `12abc` 与负数，对齐 malli 的 string-transformer。
- 单测：11 文件 71 例——路由前缀与未知路由、transit 双 writer 及嵌套 keyword/uuid/instant 往返、config env 映射/默认值/整数与 uri 校验/HKDF key、uri 查询串、uuid quartet、version 正则、flags 顺序、shell 临时文件/定时删除/`runCmd`。
- 验证：`tsc -p exporter/tsconfig.json` 0；`vitest run` 11 文件 71 例全过。本机 exporter 无 `node_modules`，暂用 `frontend-nextjs` 的 `typescript`/`vitest`（临时链接，不入库）；真实依赖与 `build`/`test` 脚本在 G2.7 落。
- 下一步：G2.2——HTTP 适配（`raw-body` 60mb + `inflation`、content-type 精确匹配 `application/transit+json`、query/params 合并、json-verbose 响应 + content-length、空 body + 200 → 204、`auth-token` cookie、`/readyz`）、`on-error` 状态码映射、`app.auth` 会话校验与 handlers 骨架。

### 7.66 本轮（2026-11-18，第六十五批：G2.2 exporter HTTP 适配与错误映射）

- 口径：G2 第二片。旧链是 `with-error(on-error) → with-body-params → with-query-params → with-params → with-response-format → with-auth("auth-token") → with-health(/readyz) → router`，每层拿上一层留下的 exchange；只有 POST 读 body，`content-type` 精确等于 `application/transit+json` 才 decode，map body 用 json-verbose + `content-length`，显式 200 且空 body 落 204。
- 新增：`app/http.ts`（`parseCookies`、`readBody`、七个 middleware、`compose`、`createHandler`、`createAdapter`、`createHttpServer`、`init`/`stop`）；`app/handlers.ts`（`prettyExplain` 与 `on-error` 的 429/401/400/404/503/500 映射）；`app/auth.ts`（`rpcUri`、`fetchProfileId`、`resolveProfileId`、`requireProfileId`、`checkOwner`、60s 缓存）。`app/exchange.ts` 增加 `http?: {req,res}`，供 body 中间件直接读 socket。
- 决策与偏差：① body 读取用 `node:zlib` 手写（gzip/x-gzip/deflate/x-deflate/br、60mb、utf8），cookie 手写解析（分号切分 + `decodeURIComponent` 失败回退原文），不引入 `raw-body`/`inflation`/`cookies`，wire 行为不变，包体少三个运行时依赖；不支持的 `content-encoding` 落 500 `internal`（`inflation` 原本 415，但 exporter 不映射 415，最终同为 500）。② `undici` 换全局 `fetch`（Node 24 同源实现），auth 暴露 `Fetcher` 类型以便单测注入。③ `explain` 只渲染 `path + pred` 前十条，没有 `expound` 消费方。④ `init`/`stop` 已具备，但 legacy `POST /api/export` 与 `/jobs` 的真实处理器留到 G2.3 接线。
- 错误映射：`queue-full` → 429（原样回 error data）；`authentication` → 401；`validation`/`assertion` → 400（assertion 归一成 `validation`，validation 带 `explain`，去掉 `problems`）；`not-found` → 404（body 就是 error data）；`internal` + `browser-not-ready` → 503（`{type:"server-error",code:"internal",hint,data}`）；其余 500（`{type:"server-error",code?,hint,data?}`，非 AppError 不带 `data`）。响应头替换为仅 `content-type`，body 全走 verbose transit。
- 单测：`handlers.test.ts` 8 例覆盖六个状态码分支与 assertion 归一；`auth.test.ts` 10 例覆盖 RPC 地址与请求头、cookie 带 token、60s 缓存（含匿名）、`uuid/zero` → 匿名、非 200 与传输失败、`requireProfileId` 拒绝/通过、`checkOwner` 三例；`http.test.ts` 12 例走真 socket：`/readyz`、空 200 → 204 + `content-length: 0`、query 合并、transit body 覆盖 query、gzip 解压、非 transit 原文、json-verbose + 长度、字符串 body 不动、cookie 解码、jobs 201/202、深路径 404、raised 401 映射。
- 验证：`tsc -p exporter/tsconfig.json` 0；`vitest run` 14 文件 105 例全过（G2.1 的 71 + 本轮 34）。依赖仍借用 `frontend-nextjs` 的 `typescript`/`vitest`（临时链接，不入库）。
- 下一步：G2.3——Redis 连接与 job store、scheduler、utils，legacy `POST /api/export` 与 `/jobs` 处理器接线。

### 7.67 本轮（2026-11-18，第六十六批：G2.3 exporter Redis 与 job 生命周期）

- 口径：G2 第三片。旧链是 `app.redis`（carmine 连接 + `tenant-key`/`redis-key` + pub/sub）→ `app.jobs`（内存注册表、`pubsub` 进度、取消信号、state 迁移）→ `jobs/store`（Redis hash 单字段 blob + TTL）→ `jobs/scheduler`（并发/单 profile/队列上限与 headless worker 容量）→ `jobs/utils`（managed 临时文件清理）→ `handlers/export`（`create` / `export-now`）→ `handlers/jobs`（`create`/`fetch`/`cancel`）→ legacy `POST /api/export`。行为不变：进度写入 `export-update`、取消走 `job-cancel` 主题、终态首个赢、TTL 由 `exporter-job-ttl` 控制。
- 新增：`app/redis.ts`（`parseUri`、`encodeCommand`、`parseReply`、`Connection`、`init`/`stop`/`tenantKey`/`redisKey`/`publish`/`subscribe`/`hset`/`hgetall`/`expire`/`del`/`scan`）；`app/jobs.ts`（记录结构、内存注册表、创建/查询/迁移/进度节流/取消信号/清理、`init` 订阅取消主题）；`app/jobs/store.ts`、`app/jobs/scheduler.ts`、`app/jobs/utils.ts`；`app/handlers/export.ts`（`conformParams`、`createExportService`，`createJob` 交给 scheduler、`exportNow` 立即跑）；`app/handlers/jobs.ts`（`create`/`fetch`/`cancel`）；`app/handlers.ts` 增 `createLegacyHandler`。
- 决策与偏差：① 不引入 `ioredis`（本机无此包，与「少依赖」一致），手写 RESP2 客户端（`node:net`）：支持 `HSET`/`HGETALL`/`EXPIRE`/`DEL`/`SCAN`/`PUBLISH`/`SUBSCRIBE`/`QUIT`、FIFO 命令队列、1s 重连并在连接后重订阅、5s 连接超时；无连接时读操作吞错（`hgetall`/`scan` 返回空）、写操作只 warn，不阻断导出。② 取消主题改为函数惰性求值：模块加载期读 config 会让任何 import 它的单测在设 env 之前崩掉。③ `createScheduler({ capacity })` 把 headless worker 容量注入，G2.5 wasm pool 接管；并发/单 profile/队列上限每次从 config 读，测试可改 env。④ 队列满同步 `raise`，与 CLJS 的即时拒绝一致；异步返回 rejected promise 会漏成 unhandled。⑤ `ResourceHandle`（prepare 时已知的名字/文件名/mtype/path）与 `Resource`（渲染产物）分开，对应 CLJS 的 `rsc/create` 与上传结果。⑥ 命令表注入，G2.6 再填 `export-shapes`/`export-frames`。⑦ legacy 入口立即返回 handle（去掉 `path`），`wait=true` 才等 pending；会话存在时用会话覆盖 body 的 `profile-id`。
- 单测：20 文件 168 例（G2.2 的 105 + 本轮 63）——`redis` 15（uri 解析、RESP 编解码含半截 bulk 与 nil、端到端 hset/hgetall/scan/del/pubsub/stop）、`jobs` 15（生命周期、进度节流、取消、release、`checkCancelled`、`init` 订阅）、`store` 7（blob 写入、nil 字段、往返、坏 blob、`fetchAll`、取消主题）、`scheduler` 4（并发与排队、队列满、headless 容量、取消排队）、`handlers/export` 9（conform 4、createJob 3、exportNow 2）、`handlers/jobs` 8（create 3、fetch 3、cancel 2）、legacy handler 5。新增 `test/redis-server.ts` mock RESP 服务端，单测不依赖外部 Redis。
- 验证：`tsc -p exporter/tsconfig.json` 0；`vitest run` 20 文件 168 例全过。依赖仍借用 `frontend-nextjs` 的 `typescript`/`vitest`（临时链接，不入库）。
- 下一步：G2.4——`app.browser`（Playwright 池）、`app.renderer`、`app.resources` 与临时资源上传。

### 7.68 本轮（2026-11-18，第六十七批：G2.4 exporter browser、renderer 与临时资源）

- 口径：G2 第四片。旧链是 `app.browser`（Playwright 懒加载、cookie、navigate/sleep/waitForFonts/waitFor/screenshot/emulateMedia/pdf/evaluate/select/selectAll）→ `app.renderer`（`::render-params` 校验、按 type 分派、headless 走 wasm 后端）→ `renderer/{bitmap,pdf,svg,svg_gradient}` → `handlers/resources`（create / zip / upload）。产物与调用顺序不变：bitmap 截图、pdf 每对象一页、svg 走 potrace 重着色。
- 新增：`app/deps.ts`（`createRequire` + 运行时 `load<T>`）；`app/util/object.ts`；`app/browser.ts`（`TimeoutError`、`createCookies`、页面包装函数、`BrowserPool`、`translateBrowserError`、`createPool`、`playwrightLauncher`、`init`/`stop`/`exec`/`currentPool`、`Executor`/`setExecutor`）；`app/renderer.ts`（`checkParams`、`headless`、`HeadlessRenderer`/`setHeadlessRenderer`、`browserRender`、`render`、`withScope`）；`app/renderer/{bitmap,pdf,svg,svg-gradient}.ts`；`app/handlers/resources.ts`（`create`、`createZip`/`addToZip`/`closeZip`、`uploadResource`、`setArchiverModule`）；`test/fake-browser.ts`。
- 决策与偏差：① 不引入 `generic-pool`，自研 `BrowserPool`：max/min、borrow 前校验连接、10s acquire 超时（自有 `TimeoutError`）、10s 闲置回收、每 5s 驱逐（`numTestsPerEvictionRun` 5、尊重 min）、`drain()` 等待借出归还、`clear()` 关闭空闲；池超时转 `internal/timeout`。② `playwright`/`archiver`/`xml-js`/`undici`/`@penpot/svgo` 全部懒加载（编译期不解析），缺包抛 `internal/missing-dependency`；同时保留 `setExecutor`/`setXmlCodec`/`setArchiverModule`/`setHeadlessRenderer` 注入点，单测不装真实依赖。③ 池未初始化时 `exec` 抛 `internal/browser-not-ready`（CLJS 返回 nil），由 7.66 的 503 映射兜住。④ 页面侧逻辑保持 JS 字符串（`WAIT_FOR_FONTS`、`TRANSPARENT_BACKGROUND`、`EXTRACT_ELEMENT_ATTRS`、`EXTRACT_OUTER_HTML`、`SYNC_PAGE_SIZE`），不在 playwright 里传 TS 闭包，避免 DOM 类型与 CLJS runtime。⑤ svg 保留 ImageMagick + potrace 管线（`convert` → `ppmcolormask` → `potrace --flat -b svg`），颜色校验用 `^#(?:[0-9a-fA-F]{3}){1,2}$`，非法抛 `validation/invalid-color`；`&nbsp;` 统一换 `&#160;`；svgo 只在 `exporter-svgo` flag 下启用。⑥ pdf 每个对象重新导航、先全页截图、再 `pdf({printBackground:true, preferCSSPageSize:true, scale})`；`SYNC_PAGE_SIZE` 把节点尺寸写进 `@page`。⑦ zip 直接 `createWriteStream(resource.path)`，`entry` 事件递增 done；上传用全局 `FormData`/`Blob`/`fetch`，`X-Shared-Key: exporter <management-key>` + `Authorization: Bearer <token>`，非 200 → `internal/unable-to-upload-resource` 并带 `response-status`；https 时才懒加载 undici Agent（自签证书）。⑧ `ResourceHandle` 继续独立于 `Resource`（prepare 时没有 uri/size）。
- 单测：27 文件 238 例（G2.3 的 168 + 本轮 70）——`browser` 21（cookie 域名/路径、包装函数调用参数、pool 借还/校验/超时/清空/预热/驱逐、模块 exec 未初始化）、`renderer` 13（checkParams 6、分派 4、withScope 3）、`bitmap` 6（uri 2、render 4）、`pdf` 4、`svg` 17（predicates 2、flatten 2、viewBox 1、internal-uri 2、setPathColor 3、gradients 1、join 2、replaceTextNodes 2、renderUri 1、render 1）、`svg-gradient` 2、`resources` 7（create 3、zip 2、upload 2）。新增 `test/fake-browser.ts`，记录型 page/locator 与 fake executor。
- 验证：`tsc -p exporter/tsconfig.json` 0；`vitest run` 27 文件 238 例全过。依赖仍借用 `frontend-nextjs` 的 `typescript`/`vitest`（临时链接，不入库）。
- 下一步：G2.5——wasm headless（`wasm/pool`、`wasm/render`、`wasm/serialize`、`wasm/text`、`wasm/worker`、`wasm/enums` 与 `renderer/wasm`，含 `common/render_wasm` 的 TS 镜像），接入 `setHeadlessRenderer` 与 scheduler 容量。

### 7.69 本轮（2026-11-18，第六十八批：G2.5a exporter wasm 驱动、worker 池与 job 作用域）

- 口径：G2 第五片 A 段。旧链是 `app.wasm`（artifact 加载 + `_init_headless` + 字体/图片/渲染 FFI）→ `app.wasm.pool`（worker_threads 池，ready 握手、闲置看门狗、驱逐）→ `app.renderer.wasm`（每 job 一个 worker、串行 thunk、取消即 terminate），另有 `app.wasm.enums`（`shared.js` 的枚举表）。序列化镜像、场景渲染与 worker 入口留 G2.5b；`setHeadlessRenderer` 与 scheduler `capacity` 接线留 G2.5c。
- 新增：`app/wasm/call.ts`（`call` 与 0x01/0x02 错误码映射）、`app/wasm/memory.ts`（`offset32`、`dataView`、`alloc`/`free`、`writeBuffer`）、`app/wasm/enums.ts`（35 项 `SERIALIZER_EXPORTS`、`initSerializers`/`serializers`/`fromShared`）、`app/wasm.ts`（`artifactDir`/`imageCacheSize`、`init`/`setModule`/`module`/`reset`、`fontsForShape(s)`/`storeFont`/`storeFontUrl`/`clearFonts`/`updateTextLayout`/`provisionFonts`、`imageCached`/`storeImage`/`storeImageUrl`/`evictImages`、`renderShapeRaster/Pdf/Svg`）、`app/wasm/pool.ts`（`WorkerPool`、`createWorker`、`runOnWorker`、`renderOn`、`withWorker`、`capacity`/`init`/`stop`/`terminate`、注入点 `setWorkerFactory`/`setPool`）、`app/renderer/wasm.ts`（`serializer`、`withScope`、`render`）；`test/fake-worker.ts`。
- 决策与偏差：① 不引入 `generic-pool`，自研 `WorkerPool`，参数与 `app.browser` 同形：max/min、borrow 前校验 `__alive`、30s 驱逐每次 2 个、300s 闲置、`drain()` 等待借出归还；worker 创建带 60s ready 握手，超时报 `internal/worker-not-ready`。② 获取不设超时：准入由 scheduler 背压，卡死的 worker 由每次渲染的闲置看门狗（默认 300s，按消息重置）终止并报 `internal/render-timeout`；线程退出（取消的终止、崩溃）报 `internal/worker-exited`。③ artifact 用 `pathToFileURL` 动态 import + 本地 bytes 的 `instantiateWasm`，绕开 fetch 加载器；`locateFile` 仍指向 artifact 目录。④ 内存约定按 Rust 侧：raster 头 12 字节、pdf/svg 4 字节、字体表项 24 字节、图片缓冲 36 字节；`_store_font`/`_store_font_url`/`_store_image`/`_store_image_url` 由 Rust 取走全局缓冲，驱动不再 `_free_bytes`；渲染结果与字体表在拷贝后释放。⑤ `renderShapeRaster` 收数字 format；`serializers()["raster-format"]` 的翻译放 G2.5b，驱动层不复制枚举表。⑥ 字体/图片 URL 为空白时跳过（CLJS `str/blank?`）。⑦ 模块未 boot 时任何驱动调用抛 `internal/wasm-not-ready`；枚举未注册抛 `internal/wasm-enums-not-ready`，`shared.js` 缺键抛 `internal/stale-wasm-enums` 并带 `missing`。⑧ `withScope` 用 `jobs.cancelSignal` 的 `SharedArrayBuffer` 作取消标志，`jobs.onCancel` 终止当前 worker，作用域结束清空引用，避免取消后来者。⑨ worker 脚本取 `process.argv[1]`，与「worker 跑同一 bundle」一致。
- 单测：33 文件 295 例（G2.4 的 238 + 本轮 57）——`call` 7（返回、缺函数、四类错误码、无 reader）、`memory` 7（offset、DataView、写缓冲、alloc/free 失败包装）、`enums` 5（35 项键、映射、缺键、未注册）、`wasm` 16（模块未就绪、字体表/dedup、字体与 URL 上传、图片头与缓存、驱逐、raster/pdf/svg 头与释放、relayout、provision 跳过）、`pool` 17（借还/上限/等待者、借出校验、withWorker 释放与销毁、render 协议、错误码、退出、处理器抛错、看门狗、取消、容量、init/stop）、`renderer/wasm` 5（串行、失败隔离、同 worker 顺序、作用域失败销毁、job-id 透传）。`test/fake-worker.ts` 记录 postMessage 并手动触发事件；看门狗用假时钟推进 300s。
- 验证：`tsc -p exporter/tsconfig.json` 0；`vitest run` 33 文件 295 例全过。依赖仍借用 `frontend-nextjs` 的 `typescript`/`vitest`（临时链接，不入库）。
- 下一步：G2.5b——`serialize`/`text`/`serializers` 镜像、`wasm/render` 场景管线（get-page RPC、字体与图片供给、relayout、逐对象渲染）、`wasm/worker` 入口；G2.5c 接 `setHeadlessRenderer` 与 scheduler `capacity`。

### 7.70 本轮（2026-11-18，第六十九批：G2.5b exporter wasm 序列化镜像）

- 口径：G2 第五片 B 段，只做「设计状态序列化」的 TS 镜像：枚举翻译、fills 字节、字体 id→uuid、文本内容、path 分块、fills/strokes/svg-attrs setter、104 字节批量上传与 `serialize` 调用序列。场景渲染管线（get-page RPC、字体/图片供给、relayout、逐对象渲染）与 worker 入口留 G2.5c；`apply-svg-derived`（需要 geometry/color/SVG 解析）留 G2.5d。字节布局逐字段对照 CLJS，单测直接断言偏移与枚举。
- 新增：`app/wasm/serializers.ts`（shape/blend/constraint/bool/blur/grow/shadow/stroke/cap/linecap/linejoin/fill-rule/layout/text 全量翻译、`hexToU32Argb`、`translateFontStyle`（regular→normal）、无默认的 `translateRasterFormat`、`untranslate` 反向表）；`app/wasm/fills.ts`（MAX_FILLS 8、FILL_U8_SIZE 160、solid/gradient/image 写入、count 头、`coerce`、`getImageIds`）；`app/fonts.ts`（gfonts 目录惰性加载、slug、variant 解析、每 family 一个进程内 uuid、`gfontIdToUuid`/`fontIdToUuid`/`fontIdBackend`）；`app/wasm/text-content.ts`（12 字节段落、64 字节 span、8×160 fills、UTF-8 文本、`_set_shape_text_content`）；`app/wasm/text.ts`（clear → vertical-align → 逐段落 → `_update_shape_text_layout`）；`app/wasm/path.ts`（256KiB 分块、4 字节填充、start/chunk/set）；`app/wasm/props.ts`（fills、strokes、svg-attrs、path 委托）；`app/wasm/upload.ts`（104 字节 base、SECTION 位、children/blur/shadows/group/bool/grow/flex/layout-item/fills/strokes、记录长度前缀、`_set_shapes_batch`）；`app/wasm/serialize.ts`（`needsShapeTail`、`serializeShape`、`setShape`、`serializeScene`、`_init_shapes_pool`）。
- 决策与偏差：① 枚举缺省照抄 CLJS `d/nilv`：翻译函数对缺失值返回 default，因此 `??` 与 Clojure `or` 对 0 的真值语义一致；span 缺 decoration/transform/direction 时取默认而不继承段落，这是 CLJS 的既有行为，单测固定住。② `raster-format` 无默认，未知格式抛 `internal/unsupported-raster-format`。③ 字体 uuid：CLJS 在编译期 `uuid/random`，TS 改为运行时惰性读 `common/resources/fonts/gfonts.2025.11.28.json`，每个 family 生成一次随机 uuid；`custom-<uuid>` 透传、其余（内置字体、未命中目录）→ `uuid/zero`；文件缺失只 warn 一次并降级，部署期由 G2.7 把 JSON 放到 `resources/wasm` 旁。④ `RawTextSpan.font_family` 是 `[u8;4]`，Rust 的 `From` 实现只用 uuid/weight/style，TS 写 0（CLJS 写 `(hash family)`）。⑤ span 的 variant 用 `isUuid` 判断（transit 解出来是普通字符串），非 uuid → zero。⑥ 取色顺序按各自 CLJS：fill 先 color/gradient/image，stroke 先 gradient/image/color，无 paint 的 stroke 仍写一条全透明黑色 solid。⑦ path 每块单独 alloc，堆视图在 alloc 后重取；CLJS 在循环外缓存 `HEAPU32`，堆增长后会失效。⑧ 记录的尺寸估算与写入不一致抛 `internal/upload-record-size-mismatch`（替代 CLJS 的 `assert`）；`_set_shapes_batch` 取走缓冲，不 free。⑨ `serializeShape` 的 svg-derived 通过 `applySvgDerived` 注入，默认恒等；path 内容不是字节时抛 `internal/path-content-not-bytes`（transit 的 `penpot/path-data` handler 留 G2.6）。⑩ `writeShapeStrokes` 返回 image id，供 G2.5c 供给图片字节；group 在 `setShape` 层跳过 strokes（与 CLJS 一致）。
- 单测：41 文件 348 例（G2.5a 的 295 + 本轮 53）——`serializers` 6、`fills` 9、`fonts` 4（slug/uuid/variant/custom）、`text` 8（调用顺序、段落头、span 偏移、fills 补零、文本落点、权重表、空 span）、`path` 4（单词、末字填充、跨块、ArrayBuffer）、`props` 7（清空、8 条上限、隐藏 stroke、36 字节头、逐边宽度、渐变优先、svg-attrs）、`upload` 7（base 记录、帧裁剪、section/children/blur/shadows/group、bool/grow/flex/item、内联 fills/strokes、长度前缀、批 framing）、`serialize` 8（tail 判定、派生注入、svg-attrs/path tail、非字节拒绝、fills/strokes/text 顺序、group 不写 strokes、场景 pool）。新增 `test/fake-wasm.ts`（1MiB 零堆、4 字节对齐 bump alloc、调用/分配/free 记录）与 `test/enums.ts`（单测枚举表）。
- 验证：`tsc -p exporter/tsconfig.json` 0；`vitest run` 41 文件 348 例全过。依赖仍借用 `frontend-nextjs` 的 `typescript`/`vitest`（临时链接，不入库）。
- 下一步：G2.5c——`wasm/render` 场景管线与 `wasm/worker` 入口，接 `setHeadlessRenderer` 与 scheduler `capacity`；G2.5d——`svg-derived`；G2.6——transit 的 `penpot/path-data`/图片处理与命令表。

### 7.71 本轮（2026-11-19，第七十批：G2.5c exporter wasm 场景管线与 worker 入口）

- 口径：G2 第五片 C 段。旧链是 `app.wasm.render`（get-page RPC → `serializeScene` → `clearFonts` → 并行取字体变体/图片/fallback 字体 → `provisionFonts` → 文本 relayout → 逐对象渲染 → 写临时文件 → `onObject` → 驱逐图片）与 `app.wasm.worker`（`ready`/`render`/`object`/`done`/`error` 消息循环），外加 `app.renderer.wasm` 注册到 `app.renderer` 与 scheduler 的 headless 容量。进程入口（主线程/worker 分支、`pool.init`）仍留 G2.7，本片只到可注入的管线与入口函数。
- 新增：`app/wasm/render.ts`（`RenderDeps` 注入、`setDeps`；`ModuleLoader`/`setModuleLoader`/`ensureModule`；`internalUri`/`publicUri`、`rpcHeaders`/`assetHeaders`；`fetchObjects`、`fetchFontVariants`、`fetchTtfBytes`/`cachedTtfBytes`/`clearFontCache`、`fetchAssetBytes`/`fetchGfontBytes`/`fetchBuiltinFontBytes`、`findVariant`/`makeResolveFont`/`makeFontUrl`；`sceneFallbackFonts`、`fetchFallbackFontBytes`/`provisionFallbackFonts`；`fetchFileMediaBytes`/`provisionImages`；`relayoutText`、`checkCancelled`、`renderObjectBytes`、`renderScene`、`render`）；`app/wasm/worker.ts`（`WorkerPortLike`、`Renderer`、`setParentPort`/`setRenderer`/`reset`、`cancelledFn`、`handleRender`、`onMessage`、`install`、`main`）；`app/images.ts`（`shapeImageIds`、`sceneImageIds`，覆盖 fills、stroke-image 与文本 span fills，fills 上限 8）。
- 扩展：`app/fonts.ts` 增反向目录 `gfontByUuid`、`gstaticToProxyUrl`、`closestVariant`/`resolveTtfUrl`、内置 `localFonts`（sourcesanspro 12 变体）与 `resolveTtfFile`、`FallbackFont`、emoji/unicode-range 探测（`containsEmoji`、`collectUsedLanguages`）、`notoFonts` 48 项与 `addEmojiFont`/`addNotoFonts`；`app/uuid.ts` 增 `fromUnsignedParts`；`app/transit.ts` 增 `set`；`app/renderer/wasm.ts` 增 `register()` 并在模块加载时调用，类型改为从 `app/renderer` 取 `RenderFn`/`RenderParams`；`app/jobs/scheduler.ts` 的容量改为 `options.capacity ?? pool.capacity`，每次决策读一次。
- 决策与偏差：① get-page 的 body 必须是 keyword keys（`transit.keywordMap`）+ `transit.uuid`，`object-id` 是 transit set（`~#set`），`share-id` 只在存在时带上；`get-font-variants` 同样用 keyword keys。② `/assets/*` 下载带 Cookie `auth-token=<token>` 而不是 Bearer：该端点重定向到预签名的 S3/minio URL，Bearer 会让存储端回 400；RPC 仍用 `Authorization: Bearer` + `X-Shared-Key: exporter <management-key>`。③ 自定义字体按 uuid+weight+style → uuid+weight → uuid 逐级降级；`uuid/zero` 走内置 `resolveTtfFile` + `fonts/<file>`，其余走 `resolveTtfUrl` + `internal/gfonts/font` 代理（替换 `https://fonts.gstatic.com/s`）；TTF 按变体键进程内缓存，fallback 也按 `font-id|weight|style` 缓存，避免只按 font-id 命中错误字重。④ SVG 的 `@font-face` 与 `<image href>` 由导出文件的读者解析，所以 URL 一律用 `public-uri`，不能是内部地址。⑤ 图片字节按 file-media id 供给：已缓存则跳过下载，但每次都注册 public URL，保证 SVG 能链接；请求结束才按 `wasm-worker-image-cache-size`（默认 `wasm.imageCacheSize`）驱逐，避免渲染中途丢图。⑥ fallback 字体（emoji + 按脚本的 noto）不会被 `fontsForShapes` 报告，必须每请求从场景文本重新推导；`clearFonts` 会清空字体 store，所以不能只做一次。去重键包含 emoji 与 fallback 标志。⑦ 取消只在对象之间检查：`cancelled?` 读 `SharedArrayBuffer` 的 int32，命中抛 `internal/job-cancelled`；已进入 Skia 的渲染只能靠 terminate。⑧ 任一失败都清 `modulePromise` 并 `wasm.reset()`：panic 可能留下已中止的实例或未释放的 mem 缓冲，下一次请求重建。⑨ worker 的监听只装一次（对应 CLJS `defonce listening`），`main` 发 `ready`；`render` 消息不 await，避免第二条消息在第一条渲染中途进入同一线程；错误回 `{type:"error", message, code}`。⑩ `renderer/wasm.ts` 在模块加载时注册 headless 后端，对应 CLJS `app.renderer` require `app.renderer.wasm` 的副作用；scheduler 的容量按决策时读取，因为首个任务到达时池可能尚未启动。⑪ 可测性：fetch/tempfile/writeFile 与模块加载器全部可注入，worker 的 port 与 renderer 也可替换，单测不碰网络、磁盘或真实 wasm。
- 单测：44 文件 396 例（G2.5b 的 348 + 本轮 48）——`wasm/render` 18（RPC 头/体 2、share-id 1、get-page 失败 1、管线顺序 1、写出与回调 1、png/pdf/svg 分派 3、内置字体 1、自定义变体 Cookie 1、变体失败降级 1、fallback 推导 2、图片下载/缓存/失败 3、取消 1、模块重建 1）、`wasm/worker` 8（取消标志 2、main 1、render 全流程 1、参数与取消谓词 1、失败回包 1、未知/空消息 2）、`images` 8（fills、stroke、span、非文本忽略、去重、8 条上限、缺字段、场景合并）、`fonts` 13（反向目录 1、代理 2、最近变体 4、catalog/内置解析 2、emoji/脚本/noto/emoji 追加 4）、`jobs/scheduler` 1（默认容量取池）。
- 验证：`tsc -p exporter/tsconfig.json` 0；`vitest run` 44 文件 396 例全过。依赖仍借用 `frontend-nextjs` 的 `typescript`/`vitest`（临时链接，不入库）。
- 下一步：G2.5d——`svg-derived`（geometry/color/SVG 解析与 `apply-svg-derived`）；G2.6——transit 的 `penpot/path-data`/图片处理与命令表；G2.7——进程入口、`pool.init` 与资源打包，补 `setHeadlessRenderer` 之外的启动接线。

### 7.72 本轮（2026-11-19，第七十一批：G2.5d exporter svg-derived）

- 口径：G2 第五片 D 段。旧链在序列化每个形状前调用 `app.common.render-wasm.svg-derived/apply-svg-derived`，把 SVG 属性与 defs 转成原生 fills/图层模糊/投影，避免导出结果与编辑器不一致。CLJS 版本依赖 geometry、SVG 字符串解析与颜色表，本片把这些支撑件按需移植到 Node 侧，并让 `serializeShape` 默认使用派生（G2.5b 时默认恒等）。只做导出需要的子集；浏览器专用部分（React props、path 构建、HSV/HSL）不搬。
- 新增：`app/geom.ts`（`Point`/`Matrix`/`Rect`、`point`/`transform`/`distance`、`matrix`/`multiply`/`translateMatrix`/`scaleMatrix`/`rotateMatrix`/`skewMatrix`、`makeRect`）；`app/svg.ts`（`parseNumbers`、`parseStyle`、`parseTransform`、`extractIds`）；`app/color.ts`（CSS 146 色名表、`validHexColor`/`parseRgb`/`colorString`/`parse`/`rgbToHex`）；`app/wasm/svg-derived.ts`（`svgFillToFills`、`resolveShapeFills`、`applySvgFilters`、`applySvgDerived`，含 href 链、linear/radial、stop、feOffset/feGaussianBlur/feColorMatrix/feFlood/feDropShadow 的推导）。
- 扩展：`app/wasm/upload.ts` 的 `Shape` 增 `x`/`y`/`width`/`height` 与 selrect 的 `x`/`y`/`width`/`height`，增 `svg-defs`/`svg-viewbox`/`svg-transform`，`Blur` 增 id/type、`Shadow` 增 id，并导出 `SvgNode`/`SvgViewBox`；`app/wasm/props.ts` 的 `ShapeSvgAttrs` 增 `filter`/`fillOpacity`（style 与顶层）；`app/wasm/serialize.ts` 默认 `applySvgDerived`，`SerializeOptions.applySvgDerived` 变为测试覆盖点。
- 决策与偏差：① 属性键先小写再比较（`gradientUnits`/`gradientunits`、`stdDeviation`/`stddeviation` 都能命中），因为 transit 与手写数据的写法不一致；② `xlink:href` 链按祖先到子节点合并属性，子节点覆盖、内容仅在没有自己的 stops 时继承；③ `userSpaceOnUse` 先叠加 `svg-transform`，再过 `svg-viewbox` 映射到 selrect，最后归一化；`objectBoundingBox` 不做变换；④ 径向渐变以 Y 半径为基准，`width` 表示 X/Y 比；Y 为 0 时退回 X，除零用 `1e-6` 兜底；⑤ 投影颜色只看 `feOffset` 之后最后一个 `feColorMatrix`/`feFlood`，之前的矩阵只塑形；矩阵为 20 个数，RGB 取 4/9/14，透明度取 18+19；⑥ `feOffset` 或 `feDropShadow` 存在时，`feGaussianBlur` 归属投影，不再生成图层模糊；`feDropShadow` 的 dx/dy/stdDeviation 缺省都是 2，投影 blur 是 stdDeviation 的两倍；⑦ 空 fills 且带 svg-attrs 的 `svg-raw`/`group` 回退到 SVG 默认黑色，其它类型回退 `[]`；⑧ `parseStyle` 只 trim 整个声明、不 trim 值，与 CLJS 一致（单测固定）；`clr/parse` 对无 `#` 的 hex 只小写不加前缀，也照抄；⑨ `applySvgDerived` 总是返回新对象并显式给出 `fills`、`blur`、`shadow`（无则为 null），调用方不必再判空；⑩ 派生是纯函数，不碰 wasm、网络或磁盘，单测直接喂数据；⑪ 默认派生替换了原来的恒等注入，`serialize` 的「返回同一对象」断言改为「返回派生对象」。
- 单测：48 文件 442 例（G2.5c 的 396 + 本轮 46）——`wasm/svg-derived` 20（径向 userSpaceOnUse、椭圆变换、href 继承、纯色/none/currentColor、resolve 四分支、投影链、纯模糊、矩阵色、offset 前矩阵、flood、feDropShadow 与缺省、保留已有滤镜、无定义原样返回、派生结构、组合、transform+viewBox）、`geom` 9、`svg` 9、`color` 8。
- 验证：`tsc -p exporter/tsconfig.json` 0；`vitest run` 48 文件 442 例全过。依赖仍借用 `frontend-nextjs` 的 `typescript`/`vitest`（临时链接，不入库）。
- 下一步：G2.6——transit 的 `penpot/path-data`/图片处理与命令表；G2.7——进程入口、`pool.init` 与资源打包，补 `setHeadlessRenderer` 之外的启动接线。

### 7.73 本轮（2026-11-19，第七十二批：G2.6 exporter 导出命令与 path-data）

- 口径：G2 第六片。旧链的 `POST /api/export` 按 `cmd` 多路复用：`export-shapes` 出单文件或 zip，`export-frames` 逐帧出 PDF 再用 `pdfunite` 合并。本片移植这两个命令与命令表，并补上 `penpot/path-data` 的 transit 解码——wasm 的 `setShapePathContent` 要字节，而 transit reader 此前不认这个标签。图片下载/缓存已在 G2.5b 的 `wasm/render.ts` 完成（按 file-media id 拉取、`_store_image`、公开 URL 供 SVG 引用），本轮不重复实现。
- 新增：`app/handlers/export-shapes.ts`（`conformShapesParams`、`prepareExports`、`countObjects`、`headlessExports`、`prepare`，含单文件 rename 与多文件 zip 两条 run 路径）；`app/handlers/export-frames.ts`（`conformFramesParams`、`prepare`、`pdfunite` 合并、`stat` 合并）；`app/handlers/commands.ts`（`createExportCommands`：`export-shapes`/`export-frames`）。
- 扩展：`app/transit.ts` 增 `penpot/path-data` 读取处理器与 `pathDataBytes`（Buffer/Uint8Array/ArrayBuffer/DataView/binary string 统一成 `Uint8Array` 拷贝，非法值抛错）；`app/renderer.ts` 的 `headless` 参数接受可选的 `type`，保持与 `rd/headless?` 相同的调用形状（判定仍只看 `is-wasm`）。
- 决策与偏差：① 命令表由 `createExportCommands` 显式登记，服务在进程入口组装（G2.7），等价于 CLJS 的 `defmulti command-spec`/`case`；② `conform` 失败仍走 `type: validation` + `code: spec-validation` + `problems:[{path,pred}]`，不复制 expound 文本，`handlers.prettyExplain` 已按 path 渲染；③ 单文件条件是「未设 `force-multiple`、只有一组、该组只有一个对象」，其余一律 zip；④ 文件名按 `name + suffix + (-n) + 扩展名` 去重，`used` 集合的作用域是一次 `prepareExports`（与 CLJS 的 transducer 一致）；⑤ 导出按 `(scale, type)` 分组，浏览器路径每 50 个对象一个 render，headless 整组一个；`process-group` 判定只看 `is-wasm`，所以 `headless` 的 `type` 参数不改变结果；⑥ 单文件的 rename 在 `on-object` 里发起，promise 收集后统一 await（CLJS 是 fire-and-forget），失败不会被吞；zip 的 `addToZip` 同步，写入名先按 `[\\/:*?"<>|]` 替换为 `_`；⑦ frames 给每项补 `type: pdf`、`scale: 1`、`suffix: ""`，`pdfunite` 参数是「所有页路径 + 输出路径」，临时文件前缀 `penpot.pdfunite.<file-id>.`，上传后把 `stat` 的 `size`/`created-at` 合并进资源；⑧ transit 的 `~b` 在 Node 里解成 Buffer、浏览器里解成 Uint8Array，统一拷贝避免 Buffer 池共享；旧 reader 的 binary string 按每字符一字节还原；⑨ 未做在线 `.penpot` 金样本对拍：需要后端、wasm 与真实文件，留到 G2.7 部署切换时跑；本轮以 CLJS 逐行对照 + 注入式单测固定行为。
- 单测：51 文件 476 例（G2.5d 的 48/442 + 本轮 3 文件 34 例）——`handlers/export-shapes` 18（conform 5、prepareExports 4、prepare 4、run 4、count 1）、`handlers/export-frames` 9（conform 3、prepare 2、run 4）、`handlers/commands` 4、`transit` +3（path-data 字节、binary string、非法值）。
- 验证：`tsc -p exporter/tsconfig.json` 0；`vitest run` 51 文件 476 例全过。依赖仍借用 `frontend-nextjs` 的 `typescript`/`vitest`（临时链接，不入库）。
- 下一步：G2.7——进程入口、`pool.init` 与资源打包，把 `createExportCommands`、`createLegacyHandler`、`setHeadlessRenderer` 接到同一处；部署切换时用 `.penpot` 金样本对拍 bitmap/pdf/svg 三类产物。

### 7.74 本轮（2026-11-19，第七十三批：G2.7 exporter 进程入口与打包）

- 口径：G2 第七片。旧链 `app.core/start` 按线程分流：主线程依次初始化 browser、redis、jobs、job-utils、wasm pool，最后起 http；worker 线程只跑 `wasm.worker/main`。`app.core/stop` 按同样顺序收尾，每步限 3 秒。本片把 TS 树的入口与这组接线落地，并把 `createExportCommands`、`createLegacyHandler`、`setHeadlessRenderer` 接到一处。部署切换（`exporter/scripts/build`、`scripts/run`、Dockerfile 指向新 bundle）留到 7.75，旧 CLJS 树仍可构建。
- 新增：`app/core.ts`（`CoreDeps`、`start`/`main`、`stop`、`installProcessHandlers`）、`app/app.ts`（bundle 入口，先装进程处理器再启动）；`esbuild.config.mjs`（bundle 到 `target-ts/app.js`，复制 `resources/wasm`、字体目录与 package 文件，生成 `setup`）。
- 扩展：`package.json` 增 `build:ts` 脚本与 `esbuild` 开发依赖。
- 决策与偏差：① 同一份 bundle 服务主线程与 worker，靠 `worker_threads.isMainThread` 分流，与 CLJS 一致；`pool.workerScript` 取 `process.argv[1]`，所以 worker 重新执行同一文件；② service 在 `start` 只建一次，scheduler 随之只建一次——队列归 scheduler 所有，建两次会重复准入；③ 日志字段照抄 `initializing` 与 `headless wasm export available`，`wasm-dir` 取 `wasm.artifact-dir`；④ shutdown 顺序是 browser→pool→redis→http，每步用 `Promise.race` 限 3 秒，超时或失败只 warn 并继续（对应 CLJS 的 `shutdown-step`），`done` 最后调用；worker 线程不走任何一步，直接 `done`；⑤ `installProcessHandlers` 由入口显式调用，不在模块顶层注册，避免单测导入时占用信号监听；⑥ `renderer/wasm.js` 只在 `core.ts` import 一次，靠副作用完成 `setHeadlessRenderer`，等价于 CLJS `app.renderer` require wasm 兄弟模块；⑦ 构建输出 `target-ts/` 而非 `target/`，两棵树可并存；wasm 产物缺失按硬错误处理并提示先 `build:wasm`，字体 JSON 缺失只 warn；⑧ 依赖注入覆盖全部 I/O（browser/redis/jobs/pool/http/worker/log/config/service），shutdown 超时可注入，单测不碰网络、磁盘或子进程；⑨ `exporter/pnpm-lock.yaml` 尚未写入 esbuild：本机 `exporter/node_modules` 是指向 `frontend-nextjs/node_modules` 的临时 junction，在 exporter 跑 `pnpm install` 会破坏前端依赖，所以本地没有安装 esbuild，`build:ts` 未实跑，lock 待首次真实安装补齐。
- 单测：52 文件 485 例（G2.6 的 51/476 + 本轮 9 例）——`core` 9（worker 只跑 worker、启动顺序、两条日志、handler 装配、service 只建一次、stop 顺序与 `done`、worker stop、失败步骤继续、超时放弃）。
- 验证：`tsc -p exporter/tsconfig.json` 0；`vitest run` 52 文件 485 例全过；用 rolldown 把 `app.ts` 打成临时 bundle 后 `node` 启动，输出两条启动日志并停在本地缺失的 redis 连接（browser 池已初始化），确认入口、装配与顺序可用；esbuild 版本未本地执行。
- 下一步：G2.7b——把 `exporter/scripts/build`、`scripts/run`、Dockerfile 与 devenv 指向 `target-ts`，`pnpm install` 补齐 lock，并用 `.penpot` 金样本对拍 bitmap/pdf/svg 三类产物。

### 7.75 本轮（2026-11-19，第七十四批：G2.7b exporter 构建与部署切换）

- 口径：G2 第七片 B 段。上一片把入口与接线落地，但构建仍走 shadow-cljs，产物仍是 `target/app.js` 的 CLJS 包。本片把默认构建/监听切到 esbuild，输出路径保持 `target`，因此 `scripts/run`、`scripts/wait-and-start.sh`、Dockerfile 的 `CMD ["node","app.js"]`、`manage.sh` 的 `mv ./exporter/target`、devenv 的 `rm -f target/app.js*` 都不用改。旧 CLJS 构建保留为 `build:cljs`/`watch:cljs`。
- 改动：`esbuild.config.mjs` 默认输出 `target`，支持 `--watch`（watch 不做版本替换，占位符解析为 develop）与位置参数/`PENPOT_VERSION` 两条版本来源，并独占产物装配——清空输出目录、复制 wasm 两份、字体 JSON、`package.json`/`pnpm-lock.yaml`/`pnpm-workspace.yaml`、写出 `setup` 并置 0755；`package.json` 的 `build`/`watch:app`/`build:app` 切到 esbuild，新增 `clean`、`build:cljs`、`watch:cljs`，移除上片的 `build:ts`；`pnpm-lock.yaml` 补 esbuild 0.28.2；`exporter/scripts/build` 只留 `pnpm install`、`build:wasm`、产物校验与 `node esbuild.config.mjs "$CURRENT_VERSION"`，删掉重复的复制段、setup heredoc 与末尾 sed。
- 决策与偏差：① esbuild 版本与 media-processor 一致（`^0.28.2`），lock 用 `pnpm install --lockfile-only` 在线补齐（离线缺 xregexp 元数据）；② 默认输出回到 `target` 而不是 `target-ts`，部署脚本零改动，`PENPOT_EXPORTER_OUTDIR` 仍可覆盖；③ 版本只由构建脚本注入，watch 保留 `%version%`；④ 产物装配单一来源：复制与 setup 只写在 esbuild 配置里，`scripts/build` 不再重复，避免两处漂移；⑤ setup 的 shebang 由 `#/usr/bin/env bash` 修成 `#!/usr/bin/env bash`——旧 heredoc 的拼写让 Dockerfile 的 `RUN ./setup` 只能靠 `/bin/sh` 的 ENOEXEC 回退执行；⑥ `test` 仍跑 CLJS 测试树，切到 vitest 留到 G2.8；⑦ 本机 `exporter/node_modules` 是指向 `frontend-nextjs/node_modules` 的 junction，`pnpm run build` 会触发 pnpm 的依赖自检并尝试重装而失败；生产 `scripts/build` 先 `pnpm install`，不会走到这条路，验证时用 `node esbuild.config.mjs` 直接调用。
- 验证：`bash -n exporter/scripts/build` 0（改动时工作区一度是 CRLF，`bash -n` 报 if 未闭合，转回 LF 后通过）；`tsc` 0；`vitest run` 52 文件 485 例；`node esbuild.config.mjs 9.9.9`（以及 `PENPOT_VERSION=1.2.3`）生成 `target/app.js`（377 KB，含 transit-js）、sourcemap、package/lock/workspace、`setup`、字体 JSON 与 wasm 资源；`target/app.js` 启动后输出 `version="9.9.9"`，browser 池初始化，随后停在本地缺失的 redis；`--watch` 分支未在沙箱内跑通（Start-Process 无输出），留到 devenv 首次启动验证；`.penpot` 金样本对拍需要后端、真实 wasm 与文件，本轮未做。
- 下一步：G2.8——把 `test`/`test:quiet` 切到 vitest，删除或归档旧 CLJS 树，再在联调环境跑 bitmap/pdf/svg 金样本对拍。

### 7.76 本轮（2026-11-19，第七十五批：G2.8 exporter 测试入口切到 vitest）

- 口径：G2 第八片。G2.7b 之后默认构建已是 esbuild，但 `test`/`test:quiet` 仍编译 shadow-cljs 的 `:test` 构建并跑 `target/tests/test.js`，CI 的 `pnpm run test:quiet` 也走这条路。本片把测试入口切到 vitest 并删掉旧 CLJS 测试树；CLJS 源码与 `build:cljs` 暂留作回退。
- 改动：`package.json` 的 `test` 改为 `vitest run`、`test:quiet` 改为 `vitest run --silent=passed-only`，新增 `test:watch`，删 `build:test`；lint/fmt 目标从 `src/ test/` 收为 `src/`；devDependencies 补 `vitest ^5.0.3` 与 `transit-js ^0.8.874`（`transit.ts` 静态 import，此前靠 junction 里的副本解析），删掉未使用的 `ws`；`pnpm-lock.yaml` 随之更新（新增 vite 8/rolldown/lightningcss 等 685 行，去掉 ws）；删 `exporter/test/`（7 个 cljs 测试与 runner）与 `exporter/scripts/test-quiet.js`；`shadow-cljs.edn` 去掉 `:test` 构建，`deps.edn` 的 `:paths` 去掉 `test`；`scripts/ci` 的 exporter paren-repair 从 `find src test` 改为 `find src`。
- 决策与偏差：① 测试与源码同目录（`src-ts/app/**/*.test.ts`），不引入 vitest 配置，默认 include 已覆盖；② `test:quiet` 用 `--silent=passed-only` 保留失败日志、隐藏逐文件行，对应旧 test-quiet 的意图；③ `transit-js` 被 esbuild 打进 bundle，`vitest` 只用于测试，两者都进 devDependencies；④ 本机 `exporter/node_modules` 是 junction，`pnpm run test:quiet` 会在依赖自检时因 hoist 目录不是真实目录而失败，验证用 `node node_modules/vitest/vitest.mjs run`；CI/生产是真实目录，不受影响；⑤ `exporter/src/` 与 `build:cljs` 暂留，删除 CLJS 树与 `docs/technical-guide/developer/architecture/exporter.md` 的路径图留给下一片；⑥ 本机 vitest 是 5.0.3，lock 解析到 5.1.0，所用 API 一致。
- 验证：`bash -n scripts/ci` 0（工作区先转 LF，CRLF 下 bash 报 `{\r` 语法错）；`tsc` 0；`vitest run` 52 文件 485 例；`vitest run --silent=passed-only` 同样 485 例；`pnpm run test:quiet` 在本机因 junction 失败（见④）。
- 下一步：G2.9——删除 `exporter/src/` 与 shadow-cljs 构建，把 `docs/technical-guide/developer/architecture/exporter.md` 切到 `src-ts/`，再在联调环境跑 bitmap/pdf/svg 金样本对拍。

### 7.77 本轮（2026-11-19，第七十六批：G2.9 删除 CLJS 树并切换文档）

- 口径：G2 第九片。G2.7b/G2.8 之后运行期、构建与测试都走 TypeScript，CLJS 树只剩回退价值。本片删掉 `exporter/src/`、`exporter/vendor/`、`deps.edn`、`shadow-cljs.edn` 与相关脚本，把 `shared.js` 的生成位置改到 `resources/wasm/`，并更新文档与 CI。
- 改动：删除 34 个 CLJS 源文件与 `vendor/cuerdas` 垫片；删 `exporter/deps.edn`、`exporter/shadow-cljs.edn`；根 `deps.edn` 去掉 `dev/exporter`（只为 clojure-lsp 服务全仓）。`render-wasm/_build_env` 的 `EXPORT_SHARED_DEST` 改到 `../exporter/resources/wasm/shared.js`，`exporter/scripts/build` 的校验路径随之改，`esbuild.config.mjs` 把 `shared.js` 与 wasm 产物一起复制进 `target/resources/wasm/`（必需项）。`wasm.ts` 的 `init()` 新增 `dir` 参数并在启动模块前 `fromShared()` 注册枚举表；新增 `wasm/init.test.ts`（2 例：启动并注册、缺导出时抛 `stale-wasm-enums`）。`package.json` 删 `build:cljs`、`watch:cljs`、`clear:shadow-cache`、`fmt:clj`、`check-fmt:clj`、`lint:clj`；`scripts/ci` 的 exporter lint/fmt/paren-repair 置空；`scripts/check-fmt-clj` 去掉 `exporter/src/`；`.gitignore` 去掉 `.shadow-cljs` 与 `shared.js` 的特例。`tests-exporter.yml` 删掉 CLJ lint 步骤，只留 `./scripts/test`；`docs/technical-guide/developer/architecture/exporter.md` 的路径图与模块说明切到 `src-ts/`，技术栈改为 TypeScript/Node.js 与 Playwright；`frontend-nextjs/lib/workspace-export.ts` 的注释同步。
- 决策与偏差：① `shared.js` 跟着 wasm 产物走，不再写进源码树，因此被 `/exporter/resources/wasm/` 一并忽略，不需要单独条目；② `init` 在 `default()` 之前注册枚举表，缺项在启动时失败，不等到第一次序列化；③ `dir` 参数只为测试注入，默认值仍是 `artifactDir`；④ 本机 pnpm 仍受 junction 影响，验证用 `node esbuild.config.mjs` 与 `node node_modules/vitest/vitest.mjs run`；⑤ 金样本对拍仍缺后端、真实 wasm 与文件，留到联调环境。
- 验证：`bash -n scripts/ci`、`scripts/check-fmt-clj`、`exporter/scripts/build` 均 0；`package.json` 可解析；`tsc` 0；`vitest run` 53 文件 487 例；以占位 wasm 跑 `node esbuild.config.mjs 9.9.9`，`target/resources/wasm/` 含 `render-wasm.js`、`render-wasm.wasm`、`shared.js`，`app.js` 379 KB。
- 下一步：在联调环境跑 bitmap/pdf/svg 金样本对拍，收尾 G2（清理 `rewrite.md` 与记忆中的旧路径）。

### 7.78 本轮（2026-11-19，第七十七批：G2.10 联调对拍与 stroke 修复）

- 口径：G2 收尾片。G2.9 之后 exporter 全部走 TypeScript，但只在单测与占位 wasm 上验证过。本片在本机 docker stack（penpot 2.18）上用真实文件 `e5420a7e-43de-81e9-8008-f6ca99c229d1`（`my board` 帧 750×485，20 个 shape）跑通 `/api/export` 全链路，导出 svg/png/pdf 并与 CLJS 版金样本逐项对比，顺手修掉联调暴露的两处协议级问题。
- 改动：`wasm/props.ts` 的 `writeShapeStrokes` 改为逐条描边「加 stroke → 可选四边宽度 → 写填充分配 → `_add_shape_stroke_fill`」，无 paint 的描边不分配；`writeStrokeData` 只留给 batch 上传的内联记录。`wasm/props.test.ts` 与 `wasm/serialize.test.ts` 的 fake wasm 补 `_add_shape_stroke_fill`，断言改成分配指针列表与 fill 记录首字节。`transit.ts` 的 reader 增 `shape`/`matrix`/`point`/`rect` 四个标签解包：页面 scene 以 `~#shape` tagged record 传输，此前解码后仍是 tagged 包装，`type` 等字段读不到；`transit.test.ts` 补一条解包用例。另给 `transit.ts`、`transit.test.ts` 补上文件末尾换行（`.editorconfig` 要求，此前漏掉）。
- 决策与偏差：① wasm 的一次分配只能配一个消费端——`_add_shape_stroke_fill` 用 `mem::bytes()` 取走整个 buffer，旧实现把 N 条描边的 36 字节头与填充记录打包进一次 `alloc`，只消费第一条，剩余字节留在 `BUFFERU8` 里，下一次 `_alloc_bytes` 直接 `CriticalError("Bytes already allocated")`，Rust 侧再 `panic in a function that cannot unwind`、worker code=1；修复对齐 CLJS `props.cljs`，每条描边一个 `FILL_U8_SIZE` 分配。② 无 paint 的描边不写 fill，保留渲染器默认值；多写一条空记录会让 Rust 侧 `try_from` 失败。③ `PENPOT_INTERNAL_URI`/`PENPOT_PUBLIC_URI` 必须指 frontend nginx（9001），不是 backend（6060）：`/internal/gfonts/font/*`、`/fonts/*`、`/assets/by-id/*` 都由 nginx 提供，指后端时导出仍回 200，但字体全部 404（SVG `font-face` 0、PDF 只剩一个内置字体），失败只体现在产物里。④ 诊断用的逐 shape 日志、scene dump 与字体探针脚本验证后全部删除，未入库。⑤ 本机 `exporter/node_modules` 是指向 `frontend-nextjs/node_modules` 的 junction，`pnpm exec` 会触发依赖自检失败并尝试重装，验证统一用 `node node_modules/typescript/bin/tsc` 与 `node node_modules/vitest/vitest.mjs run`。
- 验证：`tsc -p exporter/tsconfig.json` 0；`vitest run` 53 文件 488 例全过。端到端（esbuild 产物 `target/app.js`，`PENPOT_INTERNAL_URI=http://localhost:9001`）三类导出均 200：SVG 750×485，`text` 15（参考 15）、`font-face` 3（参考 7）、`path` 11（参考 13）、`g` 3（参考 135）、`clipPath` 2=2、`fill="none"` 7=7，21.8 KB（参考 42.5 KB）；PNG 750×485，与参考同尺寸，逐像素 mean 通道差 2.483/255、超过 8/255 的像素占 4.3%、最大 255，64×64 tile 图显示差异集中在文字（字体度量与抗锯齿），元素无缺失，52.3 KB（参考 47.7 KB）；PDF 1 页，MediaBox 750×485（参考 563.04×364.08）、字体 SourceSansPro-Regular / WorkSans-Medium / WorkSans-SemiBold（参考另有 LiberationSerif），21.1 KB（参考 22.7 KB）。修复前同一请求在序列化带描边的 path 后 panic，日志为 `WASM error: [Critical] Bytes already allocated`（`src/wasm/mem.rs`）。
- 下一步：G3 library TS 重写。对拍余项登记为保真项，不阻塞 G3：SVG 的 `g` 结构比参考少（参考每 shape 一层）、PDF MediaBox 基准差、LiberationSerif 回退、文字度量差。

### 7.79 本轮（2026-11-19，第七十八批：G3.1 library TS 基础层）

- 口径：G3 第一片。`library/src/lib` 只有 `builder.cljs`（312 行）与 `export.cljs`（279 行），真正的工作量在它们依赖的 `common` 构建器、形状/页面/文件类型、几何与路径数据。本片先把这层落到 `library/src-ts/`，产出可单测的 `BuildContext`，暂不碰 `.penpot` 导出与构建切换。
- 新增：`src-ts/model.ts`（公共类型，camelCase，对齐 `getInternalState` 的 JSON 面）、`uuid.ts`（v8 时间有序 ID、14 位计数、时钟回退保护）、`data.ts`（`withoutNils`/`uniqueName`）、`geometry.ts`（rect/point 互转、`transformPoint(s)`、`shapeToRect`、`updateGroupSelrect`）、`path.ts`（段归一化 + float32 量化、SVG 序列化/解析、含三次贝塞尔精确极值的 `calcSelrect`）、`shapes.ts`（最小属性表、`makeMinimalShape`/`setupRect`/`setupPath`/`setupImage`/`setupProportions`/`setupShape`、命名）、`files.ts`（version 67、features、84 条 migrations、空页与根 frame、`makeFileData`/`makeFile`）、`changes.ts`（add-page/add-obj/mod-obj/del-obj/add-color/add-typography/add-component/set-tokens-lib）、`builder.ts`（状态机与 `toInternalState`）、`api.ts`（`BuilderError`/`createBuildContext`）、`errors.ts`、`index.ts`；`tsconfig.json`（noEmit 校验）+ `tsconfig.build.json`（`target/ts`，`.ts` 说明符重写为 `.js`）。测试：`test-ts/{uuid,path,shapes,builder}.test.ts`，39 例。
- 决策与偏差：① 命名去重按设计生效：上游 `unique-name` 读 `[:unames page-id]` 而 `track-used-name` 写 `[::unames page-id]`，键不一致使 CLJS 从不去重（`probe3` 两个 `Rect 1` 都保留）；TS 版统一按页存名并去重，后缀格式沿用 `unique-name` 的连字符（`Rectangle-1`）。这是本片唯一有意偏离已发布行为的地方。② 最小形状与几何逐项对齐 `make-minimal-shape`/`setup-shape`：path/bool 的 `x/y/width/height` 为 `null`，其它为 `0/0/0.01/0.01`；`flipX/flipY` 恒为 `null`；text 不带 fills/strokes/proportion。③ 路径内部用段数组，`getInternalState` 时转 SVG 字符串，导出用的数组视图留到 G3.2。④ 不引 Malli：手写校验抛 `BuilderFailure`，API 边界统一转 `BuilderError`（type/code/hint 与 `handle-exception` 一致，hint 保留 `invalid file`、`expected valid shape`、`expected valid color`、`invalid arguments passed for add-component`）。⑤ `addBool` 与 `addTokensLib` 需要布尔路径运算与 2,100 行 tokens-lib，本片只留入口，调用时抛 `type=validation, code=not-implemented`；G3.3 补齐。⑥ 文件 features 每次复制成数组，避免多文件共享同一引用；`createdAt/modifiedAt` 用 ISO 字符串。⑦ 导出入口（`exportAsBytes`/`exportAsBlob`/`exportStream`）尚未进入 `index.ts`，G3.2 与 zip 一起接。
- 验证：`tsc -p library/tsconfig.json` 0；`tsc -p library/tsconfig.build.json` 产出 `target/ts`；`node --test "library/target/ts/test-ts/*.test.js"` 39 例全过。对照 `probe2.log` 的 path/text/circle/group/颜色/排版字段与 `probe.log` 的 board/rect 字段，逐项一致（除①的去重）。
- 下一步：G3.2——`@zip.js/zip.js` 打包与 `export.cljs` 的条目布局/编码，用 `out.penpot`/`out2.penpot` 做金样本对拍。

### 7.80 本轮（2026-11-19，第七十九批：G3.2 library 导出与金样本）

- 口径：G3 第二片。`export.cljs`（279 行）与它依赖的 `app.util.zip` 在本片落到 TS：把构建器状态打成 `.penpot` 压缩包，条目布局与 JSON 文档跟 CLJS 产物一致。`addBool`/`addTokensLib` 仍留空，构建切换留到 G3.4。
- 新增：`src-ts/export.ts`（`collectEntries`、manifest/file/page/shape/color/typography/media 六个编码器、`exportAsBytes`/`exportAsBlob`/`exportStream`、进度回调）、`src-ts/media.ts`（`mtypeToExtension`）、`src-ts/version.ts`（`LIBRARY_VERSION`）、`src-ts/state.ts`（`RAW_STATE` 符号）。测试：`test-ts/export.test.ts` 9 例。
- 扩展：`api.ts` 在 `BuildContext` 上加符号键 `[RAW_STATE]()`，对应 CLJS 里 `createBuildContext` 同时实现 `IDeref`；`index.ts` 导出三个导出函数与进度类型，公开面与 shadow-cljs `:exports` 的 5 个名字对齐。
- 决策与偏差：① 用 `@zip.js/zip.js`（`library/package.json` 早已声明 2.8.34，本机补了一次 `pnpm install`，lock 未变），压缩参数保持默认，与 `app.util.zip` 一致。② 导出直接在原始状态上工作，不经过 `toInternalState`：path/bool 的 `content` 写成段数组（`(update shape :content vec)`），所以内部状态仍是 SVG 字符串，归档里是数组。③ `generatedBy` 取 `LIBRARY_VERSION` 常量；CLJS 是构建后 `sed` 替换 `%version%`，G3.4 改成构建期注入时把常量删掉，测试已读 `package.json` 校验两者一致。④ features 用数组顺序，CLJS 的 `#{}` 迭代顺序是哈希序（gold 里 `plugins/runtime` 打头）；消费端按集合读，视为等价。⑤ 文件与页的遍历顺序取插入序，CLJS 哈希映射的顺序不可复现，单文件场景不可观测。⑥ 颜色去掉 `fileId`，`path` 为空串时删除；file media 去掉 `fileId`；manifest 用 `withoutNils` 去掉未设的 `referer`。
- 验证：`tsc -p library/tsconfig.json` 0；`tsc -p library/tsconfig.build.json` 0；`node --test "library/target/ts/test-ts/*.test.js"` 48 例全过（39 + 9）。金样本对拍：用同一份探针上下文（`probe.mjs` 的 board 用例与 `probe2.mjs` 的全量用例）跑 TS 导出，与 `out.penpot`（6 条目）和 `out2.penpot`（13 条目）逐文档比对，全部一致。两处已知漂移：gold 的 migrations 是 70 条（发布包早于源码新增的 14 条），TS 按当前源码 84 条；gold 的 path 默认描边是 `inner/2`（早于 `0dd40776f8` 与 `217284b1e1`），TS 按当前源码 `center/1`。名称去重差异同上片。对拍用的临时脚本已删。
- 下一步：G3.3——`addBool` 的布尔路径运算与 `addTokensLib`（`read-multi-set-dtcg` 与 tokens-lib 编码）；之后 G3.4 切 `package.json`/`exports`、删 CLJS 与 shadow-cljs。

### 7.81 本轮（2026-11-19，第八十批：G3.3a library tokens 导入导出）

- 口径：G3 第三片拆两半。本片只做 tokens：`addTokensLib`（`read-multi-set-dtcg` 的校验、解析、值转换）与 `tokens.json` 的 DTCG 编码。`addBool` 需要先移植 helpers/segment/subpath/shape_to_path/impl 约 3,400 行 CLJC，留到 G3.3b。
- 新增：`src-ts/tokens.ts`（898 行）。Token/TokenSet/TokenTheme/TokensLib 模型与构造器，`G-`/`S-` 前缀的集与主题树（`addSet`/`addTheme`/`getSets`/`getThemes`/`getThemeByName`/`updateTheme`），DTCG 类型映射与复合值转换（typography/shadow/font-family），`checkMultiSetDtcg`/`parseMultiSetDtcg`/`readMultiSetDtcg`，`tokensTree`/`tokenToDtcg`/`exportDtcgThemes`/`exportDtcgJson`，以及隐藏主题常量。测试：`test-ts/tokens.test.ts` 9 例。
- 改动：`builder.ts` 的 `addTokensLib` 由占位改为 `readMultiSetDtcg` + `commitChange({type: "set-tokens-lib"})`；`export.ts` 的 tokens 条目改用 `encodeJson(exportDtcgJson(...))`，所以归档里是 DTCG 多集文档而不是内部树。
- 决策与偏差：① 主题 description：CLJS 的 `parse-multi-set-dtcg-json` 构造主题时不传 `:description`，导入后一律为空串，TS 照此丢弃文档里的值（测试覆盖）。② 内部键名：CLJS 的 `clj->js` 产出 kebab-case，TS 用 camelCase；内部状态不是文件契约，对拍时归一后比对。③ 空库：CLJS 抛普通 `ex-info`，经 `handle-exception` 成为 `unknown`/`unknown`，TS 同样用 `unknown` 而不是 `data-validation`。④ 旧包漂移：发布版 1.2.0-RC1 的 schema 拒收 shadow 复合值数组与无 `$type` 的 token，当前源码已接受；对拍输入收敛到两者交集，TS 按当前源码实现。
- 验证：`tsc -p library/tsconfig.json` 0；`tsc -p library/tsconfig.build.json` 0；`node --test "library/target/ts/test-ts/*.test.js"` 57 例全过（48 + 9）。金样本对拍：同一份 DTCG 分别喂给发布包与 TS，`tokens.json` 与内部状态均一致；另加一组无主题输入，验证默认隐藏主题与 `$metadata` 默认值也一致。对拍脚本与临时文件已删。
- 下一步：G3.3b——`addBool`（`path/bool` 的并/交/差/异或、`calc-bool-content*`、`update-bool-shape`）；之后 G3.4 切 `package.json`/`exports`、删 CLJS 与 shadow-cljs。

### 7.82 本轮（2026-11-19，第八十一批：G3.3b library bool 布尔运算）

- 口径：G3 第四片，`addBool` 全链路。移植 `types/path/{helpers,subpath,bool}.cljc`（约 2,700 行），加上 `path.cljc` 的 `update-geometry`、`shape_to_path.cljc` 的 `calc-bool-content*`/`update-bool-shape`、`files/builder.cljc` 的 `add-bool`/`update-bool-style-properties`。
- 新增：`src-ts/path-helpers.ts`（831 行，点/线/三次曲线的求值、分割、包围盒、交点、绕数）、`path-subpath.ts`（237 行，子路径拆合、方向、`close-subpaths`）、`path-bool.ts`（518 行，四种布尔的内容算法与 `remove-duplicated-segments`）、`shape-to-path.ts`（411 行，形状转路径与布尔结果几何）。测试：`test-ts/bool.test.ts` 6 例。
- 改动：`path.ts` 新增 `transformSegment`/`transformContent`/`updateGeometry`，`calcSelrect` 转由 helpers 的 `contentToSelrect` 计算（含三次曲线极值）；`geometry.ts` 补矩阵组合、点集与中心/矩形互转；`builder.ts` 的 `addBool` 从占位改为完整实现（校验、样式继承、内容计算、几何更新、单条 mod-obj 提交）。
- 决策与偏差：① `removeDuplicatedSegments` 用线性扫描。参考实现把段四元组放进 `sorted-set-by`，比较器带 0.001 容差，这个序不传递，`contains?` 会漏命中，于是一段本该去掉的零长曲线留了下来（difference 有两条重复）。TS 只留一条，`selrect`/`points` 与另外三种布尔逐字段一致；零长段不改变几何。② 曾试过把 `|t| < 1e-9` 的根吸到 0/1 来消掉零长段，但参考正是靠这些退化段留在路径里，吸附后 intersection/exclude 也不再逐字节一致，已回退。③ `lineCurveCrossing` 用 `translate(rotateMatrix(-theta), -from)` 组合矩阵，沿用参考的浮点运算顺序；手写 dx/dy 解会把边界根算成 `1.0000000000000007`，被 `[0,1]` 过滤，union 会缺一段。④ `updateGeometry` 只写 `content`/`points`/`selrect`，`x/y/width/height` 由 `addBool` 的 mod-obj 单独设置，与参考一致。⑤ 参数校验失败统一 `assertion`/`data-validation`/`check error`（对应参考的 schema 校验），空组为 `validation`/`empty-children`。
- 验证：`tsc -p library/tsconfig.json` 0；`tsc -p library/tsconfig.build.json` 0；`node --test "library/target/ts/test-ts/*.test.js"` 63 例全过（57 + 6）。对拍：同一组形状（rect 100×100 与 circle 100×100）分别走发布包与 TS 的 `addBool`，union/intersection/exclude 的 `content`/`selrect`/`points`/`fills`/`strokes` 全部一致，difference 只差两条零长曲线。对拍脚本与临时文件已删。
- 下一步：G3.4——切 `package.json`/`exports` 到 TS 构建，删 CLJS 源码与 shadow-cljs；之后进 G4。

### 7.83 本轮（2026-11-19，第八十二批：G3.4 library 构建切换）

- 口径：G3 最后一片。把 `@penpot/library` 的构建切到 TS：新增 esbuild 配置，`package.json` 的入口与脚本改指 `target/library/penpot.js`，删掉 CLJS 源码、shadow-cljs/deps.edn 与 cljfmt/lint 管线。对外 API 与 `.penpot` 产物格式不变。
- 新增：`esbuild.config.mjs`（`src-ts/index.ts` → `target/library/penpot.js`，ESM、`platform: neutral`、`target: es2020`、sourcemap，`define` 注入 `__PENPOT_LIBRARY_VERSION__`；`--watch` 走 `context().watch()`，一次性构建前先清 `outdir`）。
- 删除：`src/lib/builder.cljs`、`src/lib/export.cljs`（`src/` 清空）、`shadow-cljs.edn`、`deps.edn`、`scripts/repl`、`scripts/build`（sed 替换版本的包装脚本）、`tsconfig.build.json`。
- 改动：`package.json` 的 scripts 改为 `build`/`watch`/`test`（`test` = `pnpm run build && node --test`），devDependencies 只留 `@types/node`、`@zip.js/zip.js`、`esbuild`；`version.ts` 从 esbuild 的 define 取版本，源码直跑时回退 `0.0.0-test`；`test/builder.test.js` 通过 `#self` 读产物并解压检查 manifest 的 `generatedBy`、文件条目与 ZipReader 可读性；`test-ts/export.test.ts` 删去「源码常量等于 `package.json`」的测试，由产物级测试接管；`scripts/test` 去掉 `build:bundle`；`.github/workflows/tests-library.yml` 去掉 m2/gitlibs 卷与 Lint 步骤；`scripts/ci` 的 library lint/fmt/paren-repair 置空。
- 决策与偏差：① 版本单一来源是 `package.json`，构建期经 `define` 注入；esbuild 不折叠 `typeof` 的死分支，产物里留 `false ? "0.0.0-test" : "1.2.0-RC1"`，值正确且无 `%version%` 占位。② 单测直接跑 `test-ts/*.test.ts`（Node 24 type stripping），产物契约测试留在 `test/builder.test.js`，不再编译一份 TS 到 `target/ts`；后者起初被 `node --test` 重复发现，用例数从 72 虚增到 135，删除后恢复。③ `platform: neutral` 配 `conditions`/`mainFields` 让 `@zip.js/zip.js` 走浏览器入口，与 `app.util.zip` 一致。④ `rm -rf` 在 Windows cmd 下不可用，清理交给 esbuild 配置里的 `rm(outdir)`。⑤ 删 `scripts/build`：版本不再靠 sed，`pnpm run build` 即成，`build:bundle` 无调用者。
- 验证：`pnpm install` 0（`allowBuilds` 放行 esbuild 0.28.2）；`pnpm run build` 0，产物 362,599 字节 + map，导出 7 个名字（`BuilderError`/`createBuildContext`/`createState`/`exportAsBlob`/`exportAsBytes`/`exportStream`/`toInternalState`）；`pnpm run test` 0，72 例全过（63 个 TS 单测 + 9 个产物级测试）。
- 下一步：G4——frontend 旧端逐命名空间迁移，最终删 `frontend/src` 与 shadow-cljs。

### 7.84 本轮（2026-11-19，第八十三批：G4.1 render-wasm 引擎核心）

- 口径：G4 第一片。G4 的前置结论是「先移植渲染引擎」：新端的 viewer/workspace/缩略图 worker 仍经 `lib/render-wasm/bridge.ts` 加载未入库的 CLJS 产物 `public/js/main.js` + `shared.js`（约 22 MB），经 `$APP` 调用 `app.render_wasm.api/*` 的 40 余个键；直接删 `frontend/src` 会失去可重建的运行时。
- 新增：`frontend-nextjs/lib/render-wasm/engine/` 六个文件。`module.ts`：emscripten 产物生命周期——`loadModule` 幂等加载并缓存 in-flight promise、`locateFile` 固定到传入的 wasm URL（含 `?version=` 缓存键）、`moduleReady`/`live`/`ready` 三级就绪、`resetModule` 测试与重载缝。`call.ts`：`app.common.render-wasm.helpers/call` 的 TS 版，wasm 抛出后读 `_read_error_code`，1→`wasm-non-blocking`、2→`wasm-panic`、其余 `wasm-critical`，原始 throwable 留在 `cause`。`memory.ts`：`offset32`、`HEAPU8/32/F32` 视图、`_alloc_bytes`/`_free_bytes`、`writeBuffer`/`slice`/`readString`。`enums.ts`：36 个序列化枚举表。`errors.ts`：`EngineError(code)`；`index.ts` 汇总。
- 事实依据：前端产物按 `-sENVIRONMENT=web,worker,node` 构建，Node 下可直接实例化并 `_init_headless(1920,1080)`（实测 176 个 `_` 导出、`HEAPU8` 270,336,000 字节、`_alloc_bytes`/`_free_bytes` 往返正常），因此引擎核心能用真实产物做集成测试，不必等浏览器。
- 决策与偏差：① 引擎放 `frontend-nextjs/lib/render-wasm/engine/`，不新建跨模块共享包；exporter 的 `src-ts/app/wasm/*` 是同一套移植的另一份（G2 产物），两者服务的运行时不同（Node headless 与浏览器 GL），来历写在文件头，统一留到 G5 之后评估。② 枚举表内联而不是运行时读 `shared.js`：前端构建目前只把 `render_wasm_shared.js` 拷到 `frontend/src/app/render_wasm/api/`（未入库），`public/js` 里没有；测试在本机存在 Rust 构建产物时逐键对拍，没有则跳过。③ 本轮不改 `lib/render-wasm/module.ts` 的 `$APP` 启动路径：CLJS 的 `wasm/internal-module` 是 `defonce` 值，TS 另起实例会多占 270 MB 堆，切换必须整片进行；G4.1 只交付可验证的底座。
- 验证：`pnpm exec vitest run lib/render-wasm/engine` 0（4 文件 29 例：call 7、memory 9、module 9、enums 4，含真实产物集成用例）；`pnpm test` 0（108 文件 2249 例）；`pnpm run typecheck` 0。
- 下一步：G4.2 画布与视口——按 `api.cljs` 顺序移植 `init-canvas-context`、`initialize-viewport`、`resize-canvas`、`clear-canvas`、`set-view-box` 与渲染循环，并在浏览器对 viewer/workspace 冒烟。

### 7.85 本轮（2026-11-19，第八十四批：G4.2 画布与视口）

- 口径：G4 第二片，交付画布/GL 生命周期、视口原语、渲染循环与 rulers 的 TS 实现，仍不切换现有 `$APP` 启动路径（双实例各占 270 MB 堆，必须整片切换）。
- 新增：`frontend-nextjs/lib/render-wasm/engine/` 五个源文件 + 五个测试。`colors.ts`：`hexToArgbU32`，ARGB 结果统一 `>>> 0`。`viewport.ts`：`setView`（vbox 取负）、`setViewerViewport`（`ready` 守卫 + `_set_view_end`）、`resizeViewbox`/`setRenderOptions`（`live` 守卫）、`setCanvasBackground`、`debugFlags`（1/4/8）、`numericValue`/`readNumericParam`/`applyRouteParams`（5 个 `?*_threshold`/`max_blocking_time_ms` 参数）、`objectCount`、`initializeViewport`。`canvas.ts`：`MAX_SURFACE_SIZE=8192`、`CONTEXT_ATTRIBUTES`、`browserCode`（translate-browser 0–4）、`readDpr`、`clampPhysicalSize`、`canvasCssSize`、`resizeCanvas`、`resizeOffscreenCanvas`、`initCanvasContext`（`registerContext`/`makeContextCurrent`/`_init`/`_set_render_options`/route 参数/`_set_browser`/上下文监听/尺寸同步）、`freeGpuResources`、`clearCanvas`。`render-loop.ts`：`RenderLoop` 类。`rulers.ts`：5 个 setter + `syncRulers`。
- 关键语义：守卫分级照旧——`resize-viewbox`/`_set_render_options`/rulers/`_set_canvas_background` 用 `live`（重载内部可跑），`set-view-box`/`set-viewer-viewport!`/`view-interaction-*` 用 `ready`（重载期间挡住外部调用）。`request-render` 也走 `live`，并用递增的 seq 让已排队的 rAF 失效（只 cancel 不够，正在跑的 `_render` 会自己续帧）；`_render` 返回 1（partial）或 3（viewport-ready）时自动再排一帧。`set-view-box` 在页面过渡期冻结并记 dirty；`finalize-view-interaction` 以 `SYNC-TILES` 直接渲染而不是 `request-render`；`render-finish` 走 100 ms debounce，手势仍在进行时只重建 tile、不结束交互。
- 决策与偏差：① 快照监听、页面过渡 overlay、context-loss toast 属应用外壳，引擎改为 `onContextLost`/`onContextRestored` 回调；`reload-renderer!` 也不进引擎，由回调重新调 `initCanvasContext`。② `initialize-viewport` 末尾的 `set-objects` 以 `setObjects` 回调注入，G4.3 接上传实现时调用顺序不变（stop → 背景 → `_set_view` → `_init_shapes_pool` → 上传）。③ 分散的 `defonce` 原子收进 `RenderLoop` 类，状态转移显式可测；渲染异常经 `onError` 上报而不在 rAF 回调里重抛（无人能接）。④ `hexToArgbU32` 修正了 CLJS 对短写的错误：原实现把 `#fff` 解析成 `0x00000FFF`，TS 版展开 3/4 位并额外接受 `#rrggbbaa`。⑤ `_init` 失败不吞：会话保留注册，让 `clearCanvas` 仍能释放 GL 上下文。
- 验证：`pnpm exec vitest run lib/render-wasm/engine` 0（9 文件 94 例，本轮新增 65 例：colors 6、canvas 20、viewport 15、render-loop 15、rulers 9）；`pnpm test` 0（113 文件 2314 例）；`pnpm run typecheck` 0。测试用假 module 记录导出调用与参数，GL/canvas 用桩，不需要 DOM/WebGL。
- 下一步：G4.3 形状上传与 modifiers——`set-objects`（含 `ASYNC_THRESHOLD` 分批与 `on-shapes-ready`）、结构/几何 modifier、`set-modifiers`/`clean-modifiers`，把 `initializeViewport` 的 `setObjects` 接上真实上传；接上后整片切到 TS 引擎，再在浏览器对 viewer/workspace 冒烟。

### 7.86 本轮（2026-11-19，第八十五批：G4.3 形状上传与 modifiers）

- 口径：G4 第三片，交付冷加载的形状批量上传与交互期 modifier 的 TS 实现；仍不切 `$APP` 启动路径（双实例各约 270 MB 堆，必须整片切换）。
- 新增：`frontend-nextjs/lib/render-wasm/engine/` 八个源文件 + 七个测试。`uuid.ts`（33 行）：`ZERO_UUID`、严格 `isUuid`、`uuidToU32`（大端四字）、`u32ToUuid`（回到 8-4-4-4-12）。`serializers.ts`（186 行）：36 张枚举表之上的 translator 层（缺失值走表内默认，shape-type→rect、blend-mode→normal、stroke-cap→none），加 `translateStructureModifierType`（remove-children 1、add-children 2、scale-content 3）。`fills.ts`（246 行）：solid 4 字节、gradient 156（16 个 8 字节色标）、image 36（uuid + keep-aspect/transform 标志）、fill 记录 160、描边头 36。`props.ts`（296 行）：blur/背景 blur、shadow、masked、svg-attrs、svg-raw、path content（256 KiB 分块）、fills/strokes setter。`upload.ts`（491 行）：104 字节 base props、section mask（CHILDREN/BLUR/SHADOWS/MASKED/BOOL/GROW/LAYOUT-ITEM/FLEX/FILLS/STROKES）、`[u32 payload_len][payload]` 记录与 `_set_shapes_batch`。`select.ts`（25 行）：`useShape`/`hasShape`。`objects.ts`（291 行）：树序、tail（svg attrs 与 path/bool 内容经 `_use_shape`）、`setObject`、`setObjects`。`modifiers.ts`（249 行）：`setModifiers`（40 字节/条）、`setStructureModifiers`（44）、`propagateModifiers`（44 输入 → count + 10×u32 输出）、`setModifiersStart/End`、`cleanModifiers`、`pixelPrecision`。`render-loop.ts` 补 `resetViewInteraction()`。
- 关键语义：FLEX 段必须先于 LAYOUT-ITEM（Rust 在读 flex 时清 layout）；记录容量由 `payloadByteSize` 与写入游标交叉校验，不等即抛 `wasm-critical`；`_set_shapes_batch` 一次调用把整块交给 Rust，缓冲由 Rust 接管，不能再 `_free_bytes`。树序先找零 uuid 根做前序深度优先，找不到则以「父不在 map 中」的形状为顶层，visited 集合防环。同步路径 `< ASYNC_THRESHOLD(100)` 或 `forceSync`；异步按 `BATCH_MAX_SHAPES(512)` 分块、块间 yield，顺序为 beginShapesLoading → `_begin_loading` → 分块上传 + `onShape` → `onShapesReady` → `_end_loading` → endShapesLoading → `_set_view_end` → `resetViewInteraction` → `requestRender("set-objects-complete")`。
- 决策与偏差：① 宿主属性（文本、图片、grid、svg-raw 的应用）不进引擎，经 `setObjects` 的 `onShape` 钩子交给调用方；本片只保证结构与样式位，G4.4 填钩子。② CLJS 在描边无 paint 时会留下 pending allocation（`_add_shape_*_stroke` 不消费 BUFFERU8，只有 `_add_shape_stroke_fill` 消费），下一次 alloc 会撞上 "Bytes already allocated"；TS 版显式 `_free_bytes`。③ 未知 structure modifier type 在 CLJS 里写成 0，让 Rust 的 `unreachable!` 直接陷；TS 在分配前抛 `wasm-critical`，并把原因写进消息。④ `propagateModifiers` 的 `kind` 缺省为 child（传播根），与已验收的 `lib/render-wasm/propagate.ts` 的 `propagate ?? true` 一致；未知 kind 走表默认 parent。⑤ 异步分块抛错只清 loading 并 `console.error`，不向上 reject：调用方在 await 之前已替换模型，没人接收这个异常。⑥ `initializeViewport` 仍以回调注入上传，本片加了一条接线用例，调用顺序保持 stop → background → `_set_view` → `_init_shapes_pool` → 上传。
- 验证：`pnpm exec vitest run lib/render-wasm/engine` 0（16 文件 172 例，本轮新增 78 例：uuid 6、serializers 4、fills 11、props 13、upload 12、objects 18、modifiers 13，另有一条 `initializeViewport → setObjects` 接线）；`pnpm test` 0（120 文件 2392 例）；`pnpm run typecheck` 0。测试用真实 `Uint8Array` 堆的假 module 记录调用并逐字节断言偏移。
- 下一步：G4.4 字体/文本/图片与 svg-derived——`text-content`（段落/span/位置数据）、`svg-derived`（defs 展开）、font/image 宿主数据，把 `onShape` 钩子填满；之后整片切 TS 引擎并在浏览器对 viewer/workspace 冒烟。

### 7.87 本轮（2026-11-19，第八十六批：G4.4 文本、svg-derived、图片宿主与 onShape 钩子）

- 口径：G4 第四片，把 G4.3 留下的 `onShape` 钩子填满：文本内容与字体、svg-derived 派生属性、flex/grid 与 layout-item、图片缓存与字节加载、svg-raw 静态标记；仍不切 `$APP` 启动路径（双实例各约 270 MB 堆，必须整片切换）。
- 新增：`frontend-nextjs/lib/render-wasm/engine/` 八个源文件 + 八个测试。`text.ts`（349 行）：段落记录 `[u32 span_count][12B 段落 attrs][每 span 64B 头 + 8×160B fills][span 文本 UTF-8 拼接]`，`serializeFontSize`/`serializeFontWeight`/`serializeLineHeight`/`serializeLetterSpacing` 与 CLJS 的字符串数字解析一致，`writeShapeText` 写单段、`writeTextContent` 跳过空段、`setShapeTextContent` 依次 `_clear_shape_text` → 垂直对齐 → `prepareFonts` → 写段落 → `afterWrite` → `_update_shape_text_layout`。`fonts.ts`（170 行）：`gfont-`/`custom-` 前缀到 uuid 的映射、`storeFont`/`storeFontUrl`/`isFontUploaded`、`updateTextLayout`/`forceUpdateTextLayout`、`serializeFontStyle`。`svg.ts`（372 行）：6 元矩阵的乘法/变换/平移/缩放/旋转/斜切、`parseNumbers`/`parseTransform`/`parseStyle`/`extractIds`、`parseColor`（hex、rgb、CSS 名）与 `rgbToHex`。`svg-derived.ts`（700 行）：defs 查找、linear/radial 渐变与色标、`url(#id)` 填充、blur 与 drop-shadow 滤镜、`applySvgFilters` 与 `resolveShapeFills`，`applySvgDerived` 先跑滤镜再解析填充。`numbers.ts`（19 行）：`parseDouble`。`layouts.ts`（229 行）：`isFlexLayout`/`isGridLayout`、flex 12 参数、grid data 11 参数、track 8 字节与 cell 40 字节、`setLayoutData` 17 参数、`clearLayout`、`setShapeLayout`。`image.ts`（220 行）：`shapeImageIds`（fills + 可见 stroke，group 忽略 stroke）、`textImageIds`（只看第一个 paragraph-set）、`isImageCached`、`storeImage`、`storeImageUrl`、`loadImage`/`loadShapeImages`/`loadTextImages` 与 `ImageHost` 注入点。`host.ts`（138 行）：`writeHostAttrs` 复刻 `set-object-host-attrs` 的顺序并返回缩略图/全量两条 Promise 与字体句柄。
- 修改：`uuid.ts` 增加 `nextUuid`（派生渐变/滤镜记录用）；`upload.ts` 的 `Shape` 补 `layout-grid-dir/rows/columns/cells` 与 `GridTrack`/`GridCell`；`svg-derived.ts` 的 `applySvgDerived` 泛型化为 `<T extends SvgDerivedShape>` 并返回 `T & SvgDerivedResult`；`objects.ts` 的 `serializeShape`/`serializeShapesBatch` 在上传前跑 `applySvgDerived` 并返回派生副本；`index.ts` 汇总新导出。
- 关键语义：`writeHostAttrs` 的顺序是「算 content → 需要时 `_use_shape` → svg-raw 静态标记 → `skipLayout` 时只写 grid，否则 `setShapeLayout` + `setLayoutData` → 文本内容 → 文本图片（缩略图）→ fills/strokes → shape 图片（缩略图）」，完整镜像 CLJS。图片头 36 字节：`0..16` shape uuid、`16..32` image uuid、`32..36` thumbnail 标志、其后是原始字节；Rust 自己解码 PNG/JPEG/WebP/SVG。grid 空列表仍要调 setter：Rust 走 `mem::bytes_or_empty` 读 0 条目，不分配 0 字节；`setShapeLayout` 先 `_clear_shape_layout`，再按 flex/grid 分支。`loadImage` 先注册 URL（命中缓存也注册），命中即返回 `undefined`；未命中才 fetch，失败交 `onError` 且永不 reject。
- 决策与偏差：① 图片宿主做成注入点（`resolveUrl`/`fetchBytes`/`onError`），引擎不依赖 React 的 `image-store`/`image-hydrate`；应用层现有的 hydration 保持原样，切整片时再替换。② 冷加载批量已写 flex 与 layout-item，宿主用 `skipLayout` 只补 grid；同一批已写 fills/strokes 时用 `skipFillsStrokes` 避免重复记录。③ 文本图片只取第一个 paragraph-set，与 CLJS 一致；多组文本的图片不在本轮范围。④ `applySvgDerived` 返回新对象而非改模型，`serializeShape` 也返回派生副本，避免把渲染用的 fills 写回模型。⑤ `host.ts` 只在需要时 `_use_shape`（文本、fills/strokes、svg-raw、grid、layout 任一成立），纯几何的增量形状零调用。⑥ `storeImage` 不释放分配：`_store_image` 接管缓冲，与批量上传同一约定。
- 验证：`pnpm exec vitest run lib/render-wasm/engine` 0（23 文件 272 例，G4.4 新增 100 例：text 13、fonts 13、svg 12、svg-derived 22、layouts 14、image 16、host 8、objects 2）；`pnpm test` 0（127 文件 2492 例）；`pnpm run typecheck` 0。
- 下一步：G4.5 整片切换——viewer/workspace/缩略图 worker 直接调 `engine/`，删 `frontend/src` 与 shadow-cljs 构建，浏览器对 viewer/workspace 冒烟。

### 7.88 本轮（2026-11-20，第八十七批：G4.5a viewer 准备层）

- 口径：G4.5 前半，纯增量：viewer 需要的几何与准备层先进 `engine/`，viewer 自身仍走 `$APP`，保证同一路由只跑一个 wasm 实例（各约 270 MB 堆）；整片切换留给 G4.5b。
- 新增：`frontend-nextjs/lib/render-wasm/engine/` 三个源文件 + 三个测试。`bounds.ts`（475 行）：`makeRect`/`pointsRect`/`joinRects`/`rectToPoints`、`calculatePadding`（path 的实心描边额外加一段对角线、cap marker 按 4.25×描边宽）、`shapeFilters`/`calculateFilterBounds`/`getRectFilterBounds`（layer blur 每侧乘 2）、`getShapeFilterBounds`（svg-raw 非 svg 根取 selrect）、`calculateBaseBounds`、`reduceObjects`、`objectBounds`。`path.ts`（228 行）：路径段读取与 `shapeWithOpenPath`（开放路径判定喂给描边 margin）。`transform.ts`（182 行）：`transformMatrix`/`transformMatrixString`/`translateShape`/`shapeCenter`。另新增 `prepare.ts`（92 行，`prepareObjects`/`preparePageObjects`）与 `bundle.ts`（160 行：transit 解码、两轮指针解析、`loadDecodedBundle` 进程内缓存、`pageObjects`/`shapeById`）。
- 修改：`engine/viewport.ts` 补 `renderSync`/`renderSyncShape`（都走 `ready()` 守卫，后者按 uuid 四字调 `_render_sync_shape`）；`engine/index.ts` 汇总 bounds/path/transform 与两个 render-sync。
- 关键语义：`objectBounds` 与 CLJS 同序——根形状用调用方的 `ignore-margin`，子形状走 `calculateBaseBounds(child)` 的默认值（子形状的描边不撑大 bounds，只有根自己的 padding 生效），frame 未开 `show-content` 时不遍历、masked group 与 bool 不遍历；这段假设在 sizes 的测试里专门纠过一次。
- 验证：本轮新增 13 文件 1974 行（测试含 bounds 303 行、bundle 157 行、prepare 91 行、path 87 行、transform 117 行）；与 G4.5b 合并验证：`pnpm test` 0（134 文件 2569 例）、`pnpm run typecheck` 0。
- 下一步：G4.5b 整片切换——viewer 组件、缩略图与一次性出图改调 `engine/`，去掉 viewer 路径上的 `$APP`。

### 7.89 本轮（2026-11-20，第八十八批：G4.5b viewer 整片切到 TS 引擎）

- 口径：G4.5 后半，viewer 整片切到 TS 引擎：`viewer-wasm-viewport`、`viewer-thumbnails` 与一次性出图不再经 `lib/render-wasm/bridge.ts` 加载 CLJS 产物、不再调 `$APP`；workspace 画布与缩略图 worker 仍走 `$APP`，两者分属不同 wasm 实例但不同路由，不并存。
- 新增：`engine-boot.ts`（45 行：`<public-uri>/js/render-wasm.js|.wasm?version=<tag>`，空 `publicUri` 落 `/`）；`render-queue.ts`（53 行：进程级串行队列与 `drawBitmap` 的 ImageBitmap blit，不含 `$APP`）；`viewer-host.ts`（图片 URL 经 `resolveFileMedia`，字体取 bundle 的 `payload.fonts` 变体配 `closestVariant`，带 in-flight 去重与失败缓存，`hostAttrs` 包 `writeHostAttrs`，`settle` 复刻 `process-pending`）；`viewer-render.test.ts`。
- 修改：`viewer-render.ts` 重写为引擎版（snapshot 复用 + fresh 重建 + 排队 pass）；`frame-render.ts` 重写为一次性引擎 pass；`sizes.ts`、`viewer-shapes.ts`、`position-data.ts` 改读解码后的 bundle 对象；`pass-common.ts` 瘦身成 `$APP` 剩余的 `renderSync`/`renderSyncShape`/`readDpr`；`engine/objects.ts` 的 `pathBytes` 接受解码后的 PathData（`{ bytes }`）；两个组件改接新入口；`frame-render.test.ts` 重写、`sizes.test.ts` 修正断言。
- 关键语义：`renderViewerFrame` 先看 snapshot（osCanvas/pageKey/尺寸/dpr，且 `ready()`），同页同尺寸直接复用，否则 `clearCanvas({loseBrowserContext:false})` → `initCanvasContext` → `initializeViewport{backgroundOpacity:0, forceSync}`；`setObjects` 的 `onShape` 交给 host 写文本/图片，`render` 回调里先 `await host.settle()`（图片与字体落盘并重排文本），再 rulers 全关 → `setViewerViewport` → `renderSyncShape` → `drawBitmap`。一次性出图末尾 `clearCanvas` + `resetViewerSnapshot`，所以 viewport 下一趟必然重建。
- 挂载计数：主 viewport 与每个打开的 overlay 共用同一个 GL 上下文，卸载只在最后一个释放者才 clear + reset（`acquireViewerContext`/`releaseViewerContext`），关闭 overlay 不会清掉背后 viewport 的场景；CLJS 卸载从不清，计数是更窄的等价做法。
- 决策与偏差：① 引擎不暴露 `wasm/disable-request-render?`，pass 无法翻这个开关；所有 pass 走同一队列，零散的 scheduled render 只会重画同一视图、不再 blit。② 固定滚动层的 include/clear-fills 掩码没有引擎 API，viewer 暂时整页一面。③ `pageKey` 就是 page id（CLJS 调用点传的也是 page id）。④ position-data 在 viewport 自己的模型上算，CLJS 用的是专用离屏上下文。⑤ 同步 pass 的 `on-render` 早于图片/字体，`host.settle()` 补上这段等待。
- 验证：`pnpm exec vitest run lib/render-wasm` 0；`pnpm test` 0（134 文件 2569 例）；`pnpm run typecheck` 0。新增 viewer-render 4 例（fresh 顺序含 clear 在 init 前、snapshot 复用/换页重建/尺寸 resize、init 失败仍 finish、挂载计数），frame-render 3 例（完整顺序含 host.settle 在 set-objects 之后、init 失败 reject、队列串行）；引擎 barrel 用 mock，断言的是调用顺序。
- 下一步：G4.6 把 workspace 画布与缩略图 worker 也切到 `engine/`（`viewport_wasm.cljs` 的 `$APP` 调用面），之后删 `frontend/src` 与 shadow-cljs 构建，浏览器对 viewer/workspace 冒烟。

### 7.90 本轮（2026-11-20，第八十九批：G4.6a 缩略图 worker 切到 TS 引擎）

- 口径：G4.6 前半，dashboard 的缩略图 worker 整片切到 `engine/`：`lib/thumbnail-render.ts` 与 `lib/thumbnail.worker.ts` 不再 `import` `$APP`、不再注册 globals 与 transit 读取器；workspace 画布仍走 `$APP`（G4.6b），两者分属不同 wasm 实例但不同路由，不并存。
- 修改：`thumbnail-render.ts` 全部重写（`decodeThumbnailPage` 用 `lib/transit` 解码并取 `thumbnail-frame-id`/`background`；`collectRootBounds` 遍历根对象的 `shapes`，frame 只取自身且不进入；`computeViewBox` 选 frame 或有根 bounds 合并后 `fixAspectRatio`；`renderThumbnail` 走 `initCanvasContext` → `initializeViewport` → `setObjects{forceSync,onShape,render}` → `await host.settle()` → `renderSyncShape`/`renderSync` → `convertToBlob` → 背景合成 → `clearCanvas`）。`thumbnail.worker.ts` 去掉 globals/transit handler/`ensureWasmModule`，改用 `loadEngineModule()` 单例与 `renderThumbnailFromRaw`；`thumbnail-worker-client.ts` 请求格式不变（`raw`/`width`/`publicUri`）。
- 关键语义：`createHost` 的 `onShape` 对每个形状调 `writeHostAttrs`（图片 URL 走 `resolveFileMedia`，文本字体经 `fontIdToUuid` 回退 builtin，`skipLayout`/`skipFillsStrokes` 因为冷批量已写），并收集缩略图/全量两条 Promise 与文本 id；`settle` 复刻 `process-pending`：先逐文本 `updateTextLayout`，再 `allSettled` 缩略图，再按顺序 await 全量，最后二次 `updateTextLayout`。引擎的 `render` 回调早于 host 完成，所以必须先 await 再出图。
- 决策与偏差：① 字体仍是文档化偏差：worker 没有字体目录与 bundle 变体，文本用 builtin face。② 引用实现把 PNG 包进 SVG 再经 rasterizer 出图，这里直接在 2D OffscreenCanvas 上画背景再叠渲染位图，省掉一次往返。③ `clearCanvas` 用默认值（丢浏览器上下文），每个 pass 独占自己的 OffscreenCanvas，没有可复用的快照。④ 缩略图对象解码成普通 record，类型别名 `ThumbnailObjects`：引擎也收 Map，但 bounds 遍历按 id 索引，`ReadonlyMap` 没有索引签名。
- 验证：`pnpm exec vitest run lib/thumbnail-render.test.ts` 0（12 例：解码 3、根 bounds 2、viewBox 2、渲染流程 5，含调用顺序、252×168 画布、frame/无 frame 分支、host attrs 顺序与字体回退、GL 失败）；`pnpm exec vitest run` 0（134 文件 2567 例）；`pnpm run typecheck` 0。浏览器冒烟（`.git/g46a-smoke.mjs`，headless Chrome + 登录 + drafts 网格）：worker 拉起后请求 `/js/render-wasm.js?version=2.18.0` 与 `render-wasm.wasm`，从不请求 `shared.js`/`main.js`，12 张卡出现缩略图、2 次 `create-file-thumbnail`，worker 控制台零错误。
- 下一步：G4.6b workspace 画布——`workspace-render.ts`、`shape-upload.ts`、`modifiers.ts`、`propagate.ts`、`image-store.ts`、`bool.ts`、hydrate 与 `workspace-data.ts` 整体改调 `engine/`，然后 G4.7 删 `frontend/src` 与 shadow-cljs 构建。

### 7.91 本轮（2026-11-23，第九十批：G4.6b workspace 画布切到 TS 引擎）

- 口径：G4.6 后半，workspace 画布整片切到 `engine/`。`workspace-wasm-canvas.tsx` 不再加载 `public/js/main.js`/`shared.js`，不再持有 `$APP`；新端 workspace/viewer/缩略图 worker 三个运行时至此都只跑 TS 引擎。CLJS 源树与构建脚本仍在，留到 G4.7 删除。
- 新增：`lib/render-wasm/workspace-app.ts`（`createWorkspaceApp`：共享 wasm module、`RenderLoop`、workspace host；`createWorkspaceHost` 以 `writeHostAttrs` 写文本/grid/fills/strokes，字体按 URL 去重、失败按 module 缓存，字体落地后对等待的文本形状 `forceUpdateTextLayout` 并 `onFontsReady` → `loop.requestRender("fonts-loaded")`，对应 CLJS `process-pending` 的 `images-loaded` 行为）。
- 修改：`workspace-render.ts` 改为引擎调用（`initCanvasContext`/`resizeCanvas`/`initializeViewport`/`setObjects`/rulers；`setViewBox` 走 `RenderLoop`；`clearWorkspaceCanvas` 先 `loop.dispose()` 再 `clearCanvas`）。`shape-upload.ts` 改吃 `WorkspaceApp`，统一 `setObject(module, shape, {onShape: host.hostAttrs})`，保留 shape → parent → render 顺序；`modifiers.ts`/`propagate.ts`/`bool.ts`/`image-store.ts`/`image-hydrate.ts` 全部改调引擎；`bool.ts` 保留 `_start_temp_objects`/`_init_shapes_pool`/`setObject`/`_calculate_bool`/`_free_bytes`/`_end_temp_objects` 协议。`lib/workspace-selection.ts` 删除底部 `$APP` 适配器，新增纯 TS `sortZIndexIds`（front-most first，含 `bottomFrames` 与 flex/grid `layout-item-z-index` 分支）；`fonts.ts` 加 `idQuartet` 修正 `uuidToU32` 返回值类型。
- 组件：`workspace-wasm-canvas.tsx` 的 `appRef` 改为 `WorkspaceApp`，删除 bridge/interop/workspace-data/font-hydrate 依赖与旧 modifier/propagate ABI；冷加载改 `loadEngineModule()` + `createWorkspaceApp`，StrictMode 与页面切换复用同一 GL context；只使用组件已有的 `canvasObjects`，不再第二次 `get-file`；selection adapters 实时读 `appRef`/`objectsRef`（`sortZIndexIds`、`intersectPositionInShape`、`topNestedFrameAt`）；move 提交的无 reparent 路径改为 `endModifiers` → `cleanModifiers` → `uploadShapeGeometry`，reparent 仍走 `uploadChangedShapes`；文本提交删除单独 hydrate，交给 workspace host；卸载直接用 `appRef.current` 调 `clearWorkspaceCanvas`。
- 删除：`lib/render-wasm/workspace-data.ts`、`font-hydrate.ts`、`font-hydrate.test.ts`、`fonts-store.ts`、`fonts-store.test.ts`、`pass-common.ts`（最后两个 `$APP` 消费者随本片消失；`fonts.ts` 保留为纯解析层）。
- 关键语义：① `viewGestureRef` 此前只读不写，导致 `RenderLoop.isGestureActive` 恒 false；现按 CLJS `view-gesture-active?`/`finish-panning` 补上——pan 按下置位，pointerup/pointercancel 清位并 `finalizeViewInteraction()`，页面切换时复位，避免悬空手势让 debounce 永远不 finalize。② 冷批量已写 layout 与 fills/strokes，host 用 `coldLoad` 映射 `skipLayout`/`skipFillsStrokes`，只补 grid 与文本。③ `propagate` 的布尔 `propagate` 映射为引擎 `child`/`parent` kind；pixel precision 0/1/2/3 映射为关闭/双轴/忽略 y/忽略 x。④ `setObject` 的尾段按 shape 顺序保留，布尔临时池协议与 CLJS 一致。
- 验证：`pnpm run typecheck` 0；`pnpm test` 0（133 文件 2534 例，含重写的 `shape-upload`/`modifiers`/`propagate`/`image-hydrate`/`workspace-selection` 测试，以及新增 `workspace-app.test.ts` 7 例：coldLoad 映射、字体按 URL 去重、失败缓存、已上传只补 URL、自定义字体解析、非 live 不写、fonts-loaded 请求渲染）；`pnpm lint` 仍 exit 1，但本轮改到的 workspace 文件零 error——剩余 45 条 error 全在既有 `viewer-*`、`engine/*.test.ts`、`engine/host.ts`、`engine/objects.ts`、`render-loop.ts` 等（`no-assign-module-variable` 与 `useShape` 的 hooks 误报），`workspace-wasm-canvas.tsx` 只有 4 条既有 `exhaustive-deps` warning。
- 残留搜索：`$APP`/`loadRenderer`/`ensureWasmModule` 只剩 `app/dev/render-wasm/page.tsx` 与 `bridge.ts`/`interop.ts`/`values.ts`（G4.7 删除范围）；workspace 链路不再引用 `workspace-data`/`font-hydrate`/`fonts-store`/旧 `makeApp*` 适配器。viewer 的 `bundle.ts` 是 RPC 解码层，与 CLJS 无关。
- 浏览器冒烟：本轮未做。3450/6060/9001 全部未监听，docker 不可用；恢复 dev 栈后补验：workspace 出图与 `data-shapes`/`data-rendered`、Network 无 `shared.js`/`main.js`、平移/缩放/绘制/拖动/样式/布尔/撤销/文本/评论 pin/图片插入、StrictMode 单 context、console 零 error。D11 的“字形 paint 零像素”是 render-wasm 上游缺口，本次切线不改变结论（字体仍请求 builtin TTF，落地后强制重排）。
- 下一步：G4.7——删 `frontend/src`、`frontend/test`、shadow-cljs 构建与前端 CLJS 产物目标，清掉 dev 页与 bridge/interop/values；随 CI/脚本收口补做 workspace 浏览器冒烟。

### 7.92 本轮（2026-11-23，第九十一批：G4.7 删除旧 CLJS 前端与产物目标）

- 口径：G4 收尾。三个画布运行时已经全部走 TS 引擎（G4.5/G4.6），本片删除旧端的源码、测试与构建链：`frontend/src`（1,060 文件）、`frontend/test`（141）、`frontend/dev`、`frontend/externs`、`frontend/scripts`、`frontend/playwright`、`frontend/.storybook`、`frontend/resources`、`frontend/.yarn`、`frontend/patches`，以及 `shadow-cljs.edn`、`deps.edn`、`vite.config.js`、`vitest.shims.d.ts`、`playwright.config.js`、`stylelint.config.mjs`、`.prettierrc.json`。
- 翻译：49 个 gettext 源从 `frontend/translations/` 迁到 `frontend-nextjs/translations/`；`scripts/extract-translations.mjs` 改读同目录，生成文件头与 `lib/i18n.ts`/README 的路径同步更新。重跑抽取：en 1,302/1,302、zh_cn 1,146、zh_hant 1,282，产物只有头注释变化。
- 桥接删除：`app/dev/render-wasm/page.tsx`、`lib/render-wasm/{bridge,interop,values,module,packages,bridged-packages}.ts|d.ts` 与两个测试全部删除；`$APP` 在新端清零。`frontend-nextjs/package.json` 去掉 `@penpot/{draft-js,mousetrap,text-editor,tokenscript,svgo,ua-parser}`、`@tokens-studio/sd-transforms`、`draft-js`、`immutable`，lock 收窄到 504 项；`next.config.mjs` 删除对应的 linked-tree alias。
- 保留：`frontend/` 只剩 JS 包工作区（`packages/{draft-js,mousetrap,tokenscript,ui}`、`text-editor`）。设计系统 SCSS 从旧 CLJS 树移到 `frontend/packages/ui/src/styles/ds/`（51 个文件），`vite.config.mts` 的 `loadPaths` 改指新位置并删掉向旧 `resources/public` 复制 CSS 的插件；`pnpm --dir packages/ui run build` 0（dist 4.92 kB CSS）。根 `package.json` 收成构建工具加 `build:ui`，`pnpm install` 0、lock 1,255 项。
- 产物重定向：`render-wasm/_build_env` 的前端目标改为 `../frontend-nextjs/public/js`；不再生成 CLJS 用的 `shared.js` 与 `worker/render.js`。Source Sans Pro 的 12 个 TTF 复制到 `frontend-nextjs/public/fonts/`，内置字体 URL 仍为 `/fonts/sourcesanspro-*.ttf`。
- 工具与 CI：`deps.edn` 去掉 `dev/frontend`；`scripts/check-fmt-clj` 去掉 `frontend/src|test`；`scripts/ci` 的模块改为 `frontend-nextjs`（typecheck + vitest，lint 仍被引擎既有误报阻断）；`scripts/nrepl-eval.mjs` 删除 `--frontend`。`tests-frontend.yml` 改为 Next 的 install/typecheck/vitest；`tests-e2e.yml` 删除（它只驱动旧 bundle）。
- 部署目标：`manage.sh` 移除 frontend/storybook bundle 与 image 目标、`build-bundle`/`build-docker-images` 对应条目及 config.js 播种；删 `Dockerfile.frontend`、`Dockerfile.storybook`；`build-docker.yml` 与 `release.yml` 的镜像矩阵去掉 frontend/storybook。devenv 的 Caddy `:3450` 改指 Next dev `:3460`，`start-tmux.sh` 运行 `frontend-nextjs` 的 `dev:devenv`，nginx 静态根改指 `frontend-nextjs/public` 并删 storybook/wasm-playground location。
- 关键决策与偏差：① `frontend/` 没有整目录删除：它是 Next 端未来要接的共享 JS 包（尤其 `@penpot/ui`）的家，且 `rewrite.md` 早已把 JS 包排除在 CLJS 范围外。② 翻译放 `frontend-nextjs/translations/` 而不是根目录，抽取器与生成物同仓一 workspace，路径最短。③ 旧前端 Docker 镜像直接退役，不在本片仓促造 Next 生产镜像；生产 nginx 改写、`penpot-frontend` compose 服务与新镜像留作后续部署片。④ MCP 的 `import_penpot_file`/CLJS REPL 工具与两个 plugin e2e 驱动仍指旧 bundle，属 `mcp/`、`plugins/` 范围，单独收口。⑤ `docs/technical-guide/developer/` 的 CLJS 架构页只改了 frontend.md，其余随文档批处理。
- 验证：`pnpm run typecheck` 0；`pnpm test` 0（131 文件 2,524 例）；`frontend/packages/ui` 构建 0；`pnpm build` 仍 exit 1，失败点是既有 45 条 `no-assign-module-variable` 与 `useShape` hooks 误报，与 G4.6b 同因，非本片引入。浏览器冒烟未做：dev 栈未运行；恢复后按 7.91 的 workspace 清单补验。
- 残留：Next 生产镜像与生产 nginx；MCP/插件 e2e 的新入口；`docs/technical-guide` 其他 CLJS 页面；D11 的 render-wasm 字形上游缺口不变。
- 下一步：G5 common 前端分支镜像；或先补 Next 生产部署片，让 `docker/` 与 CI 重新闭环。

### 7.93 本轮（2026-11-24，第九十二批：G5.1 颜色镜像与构建解阻）

- 口径：阶段 G 只剩 G5（common 前端分支镜像）。本片先补 TS 侧覆盖最薄的一块 `app.common.types.color`，同时解除 `pnpm build` 的 lint 阻塞，让生产构建重新可用。
- 构建解阻：41 条 `@next/next/no-assign-module-variable` 全部来自引擎以 `module` 命名 Emscripten 实例；在 `.eslintrc.json` 对 `lib/render-wasm/**`、缩略图与三个画布组件做作用域关闭并写明理由，规则在 app 其余部分保持开启。4 条 `react-hooks/rules-of-hooks` 来自引擎里的普通函数 `useShape`，改名 `selectShape`（`select.ts`/`host.ts`/`objects.ts`/`position-data.ts`/`index.ts`）。
- G5.1：新增 `frontend-nextjs/lib/common/color.ts`，镜像 `app.common.types.color` 的非 schema 部分：调色常量、约 140 个 CSS 颜色名、hex/rgb/hsl/hsv/hsb 互转、`expand-hex`/`prepend-hash`/`remove-hash`/`parse`、rgba/hsla 格式化、`next-rgb`/`reduce-range`/`sort-colors`，以及渐变插值、均匀分布与 `uniform-spread?`。保留 CLJS 语义：HSL 的 s/l 取 0..1、HSV 亮度 0..255、HSB 亮度 0..100、`hex->rgb` 不展开短写、`rgb->hex` 对越界通道抛错。
- 接线：`lib/inspect-css.ts` 删除本地 `expandHex`/`hexToRgb`/`rgbToHsl`/`formatRgba`/`formatHsla`/`formatPrecision` 副本，改为引用镜像；公开导出签名不变，`viewer-inspect` 与既有测试不用改。
- 验证：`pnpm run typecheck` 0；`pnpm run lint` 0（此前 45 error）；`pnpm test` 0（132 文件 2,548 例，新增 `color.test.ts` 24 例）；`pnpm build` 0（此前 exit 1，产物含全部 app 路由）。
- 决策与偏差：① 新增 `lib/common/` 作为 common 镜像的落点，不建跨模块包，避免 frontend-nextjs 反向依赖 exporter 的 `src-ts`。② 镜像只覆盖纯函数；`schema:color`、`library-color->color`、`stroke->color`、`grid->color` 等与文件数据形状耦合的部分留到后续分片。③ `parseHexColor` 是给 UI 的小扩展（接受不带 `#` 的 3/6 位十六进制），不属于 CLJS 原命名空间。
- 下一步：G5.2 几何与路径镜像——`geom.point`/`matrix`/`rect`/`bounds` 现在分散在 `workspace-*`、`inspect-css` 与 `engine/`，先按调用点收拢并补对拍测试，再进入 schema 与 file-change 分片。

### 7.94 本轮（2026-11-24，第九十三批：G5.2 几何与路径镜像）

- 口径：G5 第二片。把前端散落在 `inspect-*`、`workspace-path` 与渲染引擎里的几何、路径副本收拢到 `frontend-nextjs/lib/common/`，只做 `app.common.geom.*` 与 `app.common.types.path.*` 的前端/Node 侧 TS 等价实现；`.cljc` 源码与后端分支不动。
- 新增几何层：`lib/common/geom/point.ts`（点构造与 Transit 字符串解码、向量运算、角度/象限、归一化、投影、旋转、矩阵变换）、`matrix.ts`（SVG 顺序合成、平移/缩放/旋转/斜切、逆矩阵、格式化与解析、容差比较）、`rect.ts`（0.01 最小尺寸、角点维护、点集包围盒、矩形联合/相交/包含、裁剪与比例修正）、`index.ts`。测试 `point.test.ts` 13 例、`matrix.test.ts` 10 例、`rect.test.ts` 10 例。
- 新增路径层：`lib/common/path/segment.ts`（move/line/curve/close 命令、Transit 解码对象/段数组/28 字节 packed content、三次曲线求值/极值/分割/交点、内容包围盒、点在线内/边界内）、`subpath.ts`（子路径提取与连接、反向、闭合、`clock-wise`、`shape-with-open-path?`）、`index.ts`。测试 `segment.test.ts` 9 例、`subpath.test.ts` 9 例。
- 接线：`inspect-css.ts` 的矩阵构造/合成/逆矩阵/中心变换改引 common matrix；`inspect.ts` 的 `unionSelrect` 改用 `makeRect` + `joinRects`；`workspace-path.ts` 改接 `pointsToSegments`、`pointsToRect`、`contentToSelrect`、`rectToPoints`、`makeRect`；`render-wasm/engine/path.ts` 删除本地 227 行路径实现，只 re-export common path；`engine/bounds.ts` 改接 common rect，并保留原有 `makeRect`/`pointsRect`/`joinRects`/`rectToPoints` 导出面。
- 语义保留：`angleToPoint` 使用弧度；`matrixOf` 同时接受普通对象与 `matrix(...)` 字符串；`multiplyAll` 保持 SVG 组合顺序；`joinRects` 使用存储的 `x2`/`y2`，不从 width/height 反推；`cornersToRect` 的点重载取第一个点的 `y`；路径点重合用 `< 0.1`，几何比较用 `1e-4`/`1e-3` 容差。`reverseCommand` 反向 line-to 时只带前一段端点，反向 curve-to 时交换两组控制点。
- 验证：`pnpm exec vitest run lib/common/geom lib/common/path lib/workspace-path.test.ts lib/render-wasm/engine/path.test.ts lib/render-wasm/engine/bounds.test.ts` 0（8 文件 104 例）；`pnpm run typecheck` 0；`pnpm run lint` 0（余既有 warning）；`pnpm test` 0（137 文件 2,599 例，新增 51 例）；`pnpm build` 0（全部 34 个静态页生成）。
- 边界：本轮只镜像纯几何/路径函数，不改 `backend/`，不修改 `CHANGES.md`。schema 与 file-change 的读写适配、以及仍依赖文件数据形状的 common 接口留到 G5.3。
- 下一步：G5.3 schema 与文件变更适配——先盘点前端/Node 实际消费的 `common.schema` 与 `file-change` 入口，按调用面补 TS 类型守卫、变更构造与反演测试，再收口 README 与阶段状态。

### 7.95 本轮（2026-11-24，第九十四批：G5.3 schema 与文件变更适配）

- 口径：G5 第三片。只补前端/Node 实际消费的 `app.common.schema` 基础谓词与 `app.common.files.changes` 的页面变更面；components、tokens、media、guide、flow 等完整 change 族不移植，`.cljc` 与后端分支不动。
- 新增 schema 镜像：`lib/common/schema.ts` 覆盖 UUID、`Integer/MAX_VALUE` 边界的 safe-int/safe-number、非空文本、email、one-of 与 map 判定。`workspace-file-change.ts` 的变更校验复用这些谓词。
- 新增变更适配：`lib/workspace-file-change.ts` 在 socket 边界验证整条 change vector——已知类型深检 UUID、页码、操作、枚举与页面属性，未知类型保留为可跳过项，避免别的客户端提交的组件/令牌/媒体变更被判成坏消息。形状变更的 `page-id`/`component-id` 按 schema 记为可选，组件目标的变更校验后由页面过滤器跳过；`mod-obj` 的 assign/set-touched/set-remote-synced 操作被接受，应用器只消费 set。`applyPageChanges` 纯函数应用 `add-page`/`mod-page`/`del-page`/`mov-page`，复用 `lib/workspace-pages` 的 file 重写。
- 页面模型：`workspace-pages.ts` 新增 `WorkspacePagePatch`、`withPageModified`、`withPageMoved`；`withPageRenamed` 委托前者。`mod-page` 区分“缺省保留”和“显式 null 删除”，`mov-page` 按 `d/insert-at-index` 的移除后索引定位，越界按 split-at 追加/前置。
- 接线：`workspace-collab.ts` 的 `classifyMessage` 先校验再投递；`isPageChange` 移入变更模块并纳入 `mov-page`；workspace canvas 的 `applyRemoteFileChange` 把 `plan.pageChanges` 写入 store 的 file 切片，远端删除当前页时在同一次 store 写入切到剩余首页。load effect 的 revn/vern 守卫改为同文件单调 max，页面重载不会回退版本号。
- Transit：`UpdateFileModPageChange` 扩为可选 `name`/`background`/`background-token`/`pixel-grid-color`/`pixel-grid-opacity`，新增 `UpdateFileMovPageChange`；writer 支持 `mov-page` 与 `mod-page` 全属性。携带整页 map 的 `add-page` 只读，shell 写入时明确报错。
- 语义与偏差：重复 `add-page` 视为 no-op（避免重放擦掉本地页）；未知 id 的 `mod-page`/`mov-page` 忽略；open page 的 background 仍走 canvas load key 重载（引擎需要新颜色），其余页面变更不重载画布。
- 验证：聚焦 6 文件 139 例；新增 `common/schema.test.ts`（9 例）与 `workspace-file-change.test.ts`（23 例），并在 pages/collab/undo/transit 补页面与操作类型用例；`pnpm run typecheck` 0；`pnpm run lint` 0（仅既有 warning）；`pnpm test` 0（139 文件 2,638 例）；`pnpm build` 0。
- 边界：不改 `backend/`，不修改 `CHANGES.md`。浏览器冒烟未做（dev 栈未运行）；G5 剩余完整 change 族与 common 读写接口按消费者后补。
- 下一步：G5 收口盘点——列清 `lib/common/` 的调用面与剩余 common 依赖，再转阶段 B（backend-rust）或补 Next 生产部署片。

### 7.96 本轮（2026-11-24，第九十五批：G5 收口盘点）

- 口径：G5 收口，只做调用面与依赖盘点，不改产品代码；目标是判断前端还剩多少 `common/` 耦合，以及下一阶段该接哪一片。
- 调用面：`frontend-nextjs/lib/common/` 现有 7 个源文件、248 个导出——`color.ts` 63、`schema.ts` 12、`geom/point.ts` 53、`geom/matrix.ts` 30、`geom/rect.ts` 28、`path/segment.ts` 47、`path/subpath.ts` 15；两个 barrel 只做命名空间与类型转发。生产消费者 6 个：`inspect.ts`（rect）、`inspect-css.ts`（color、matrix）、`workspace-file-change.ts`（color、schema）、`workspace-path.ts`（rect、path）、`render-wasm/engine/bounds.ts`（rect）、`render-wasm/engine/path.ts`（path）。`common/path` 内部只依赖 `common/geom` 的 point/rect。
- 依赖结论：`frontend-nextjs` 已无 `app.common`、`common/src` 或 `@penpot/common` 的源码 import；其余命中都是注释里的移植出处、`packages/api-types` 构建期读取后端与 `common` 的 schema，以及翻译 `.po` 的源位置注释。运行时的 `common` 耦合只剩 Transit/RPC 契约。
- 仍存的小重复：UUID 正则 5 处（`file-data.ts`、`plugin-context.ts`、`transit.ts`、`render-wasm/engine/uuid.ts`、`render-wasm/fonts.ts`；`transit.ts` 只收小写是有意收紧），坐标上限 `2147483647` 在 `transit.ts` 与 `common/schema.ts` 各一份，rect 辅助在 `thumbnail.ts`、`workspace-viewport.ts`、`workspace-index.ts` 各按自己的 null/默认值语义保留。结论：均不阻塞 G5，随消费者迁移或 backend-rust 接管时再合并。
- 决策：G5 标为完成。按计划顺序，下一里程碑是 backend-rust 的 M0 → M1（transit）；Next 生产部署片（镜像、生产 nginx、compose 服务）仍受阶段 B 门禁「不改 `docker/`」约束，需要单独立项并改门禁后才能动。
- 验证：`rg` 盘点 import 面与重复定义；G5.3 提交 `e1971edca2` 后 `pnpm run typecheck`、`pnpm run lint`、`pnpm test`（139 文件 2,638 例）均 0。本轮只改文档，无产品代码差异。

### 7.97 本轮（2026-11-24，第九十六批：backend-rust M0 工作区基线）

- 口径：阶段 B 的 M0，只搭工作区与本地门禁；不接 nginx/反代，不改 `backend/`、`docker/`、`scripts/ci`，不承接流量。
- 工作区：`backend-rust/Cargo.toml`（resolver 3、成员 `crates/*`、workspace lint）、`Cargo.lock`、`rust-toolchain.toml`（stable，不钉小版本）、`.gitignore`（`target/`、`fixtures/online/`）与本地 `Makefile`（`build`/`test`/`doc`/`fmt`/`fmt-check`/`lint`/`check`/`check-offline`/`capture`/`clean`）已就位。
- M0 解阻：`serde_json` 打开 `float_roundtrip`，修复最短十进制浮点写回后落到相邻 f64 的字节漂移；`malformed` 用例按 JSON/transit 规范改正（非法 surrogate、原始控制字符、奇数项 cmap、空 pointer 应报错），clippy 的 `unused_self` 与测试里的数值转换告警按语义处理。
- 文档：`README.md` 改为 M0 完成 / M1 进行中，补本地验证命令；`PLAN.md` 的工具链口径改为 stable，并记录 M0 落地与 M1 现状；`HANDOFF.md` 的仓库快照同步。
- 验证：`cargo fmt --all --check` 0；`cargo clippy --workspace --all-targets -- -D warnings` 0；`cargo test --workspace --locked --offline` 0（28 例）；`cargo build --workspace --locked --offline` 0。本机没有 `make` 命令，用 Makefile 对应的 cargo 命令验收。
- 下一步：M1 收尾——T1.6 真实后端应答语料与 `~u`/`~#uuid`、`~m`/`~#inst` 写侧定案；未获提交授权前只保留工作区改动。

### 7.98 本轮（2026-11-24，第九十七批：backend-rust M1 transit 收尾）

- 口径：M1 只补离线可证的部分；不接部署、不改 `backend/`/`docker/`/`scripts/ci`，不采集线上语料。
- 缓存长度：`is_cacheable` 从 UTF-8 字节数改为 **UTF-16 code unit** 计数，对齐 JavaScript
  `String.length` 与 Java `String.length()`。`"éé"` 是 2 units（不缓存），`"😀😀"` 是 4 units
  （缓存）；旧实现会把前者错误占槽，导致后续 `^N` 解码错位。新增 1 条单测与 3 条金样本
  （`cache-utf16-key-length`、`cache-utf16-value-length`、`cache-utf16-astral-key`）。
- URI 写侧：`Value::Uri` 从 transit 的 `~r` 改为 Penpot 的 `["~#uri", …]`。依据是
  `transit.cljc` 的 `:id "uri"`，且 `frontend-nextjs/lib/transit.ts` 只注册 `uri` reader；
  transit-js 会把 `~r` 读成未解析的 `TaggedValue`。读取仍接受 `~r`，归一到同一变体。
- 单字符 tag 判定：同样从 Rust 字符数改为 UTF-16 code unit。astral tag 是 2 units，
  必须走 `["~#😀", rep]`；旧实现会误写成 `~😀rep`。新增 `tagged-astral-tag` 金样本。
- 语料：`gen-transit-corpus.mjs` 生成 103 条（92 条已 canonical、7 条手钉期望），新增
  `uri-penpot-tag` 原始样本，并把 `uri`/`transit-r-uri` 的期望钉为 `~#uri`。
- 兼容清单：新增 `crates/transit/TODO-ONLINE.md`，列 10 项待真实应答确认的形态
  （`~u`/`~#uuid`、`~m`/`~#inst`、`~r`/`~#uri`、JVM `file`/`path`、嵌套 tagged probe、
  `path-data` 非 binary rep、objects-map 嵌套文档、顶层 quote、非 ASCII 缓存、`cmap`、
  `duration`）与 4 项离线定案（不建 `CacheRef` 变体、`Quoted` 仅写侧、`file`/`path` 保留
  `Tagged`、vector/array 必须分家）。
- 文档：`README.md`/`PLAN.md`/`HANDOFF.md` 同步 M1 离线完成与下一步 M2。
- 验证：`cargo fmt --all --check` 0；`cargo clippy --workspace --all-targets --locked -- -D warnings` 0；
  `cargo test --workspace --locked --offline` 0（5 个测试目标共 29 例）；`cargo build --workspace
  --locked --offline` 0。语料生成 `node fixtures/gen-transit-corpus.mjs` 稳定输出 103 条。
- 下一步：M2 `errors` + `config`；C2 真实应答到位后按 `TODO-ONLINE.md` 回填金样本。
- 提交：未提交（等用户明确要求）。

### 7.99 本轮（2026-11-24，第九十八批：backend-rust M2 errors + config）

- 口径：M2 仍是「实现但不接入部署」；不接 nginx、不改 `backend/`/`common/`/`docker/`/`scripts/ci`，
  不承接流量，未获授权不 commit。
- `errors`：新增 `crates/errors`，`ErrorType`/`ErrorCode`/`ExError`/`Cause`/`HttpError` 逐条对齐
  `backend/src/app/http/errors.clj`。受控错误覆盖 authentication(401)、authorization(403)、
  restriction(405/400)、rate-limit(429)、concurrency-limit(429)、validation(400/409/413)、
  assertion(500)、not-found(404)、nitrate 两条(503)、internal(500) 与 default；异常覆盖
  PostgreSQL(504/500)、IOException(500)、无 `ex-data`(unexpected)、未知 `ex-data`(unhandled)、
  `Completion/ExecutionException` 解包与 next.jdbc 的 rollback/handling 取 handling。
  body 用 `transit::Value` 保留未知键，只删 `errors.clj` 明确删除的键；rate-limit body 固定
  四键（缺值写 nil），concurrency-limit 只发 429 + headers。
- verbose 应答：`app.http/router-handler` 用 `t/encode-str body {:type :json-verbose}`，所以
  `IntoResponse` 走新增的 `transit::encode_verbose` 并标 `application/transit+json`。
  verbose writer 覆盖 map/array/quoting/单字符 tag/整数键/nil 键/cmap/URI/Instant，已对
  transit-js 实测；compact writer 行为不变。
- `config`：新增 18 个 `PENPOT_*` 键（secret-key、auth-token-cookie-*、public-uri、host、tenant、
  is-saas、objects-storage-*、redis-uri、telemetry-enabled、worker-*-parallelism、flags），
  类型化解码含 `15m`/`168h`/`1h30m`/`500ms` 等 duration 形式；`enable-`/`disable-` 按顺序应用；
  http 且非 localhost 的 `public-uri` 关闭 secure cookie，`telemetry-enabled` 加 telemetry flag。
  未识别的 `PENPOT_*` 进 `Config::unknown`，再由 `pending` / `unrecognized` 区分「schema 已定义、
  Rust 未接」与真未知（143 个未接键在 `PENDING_KEYS` 里可运行时查询）。
- 表对齐：flag 三集合与 `default` 向量对 `common/src/app/common/flags.cljc`；`KNOWN_KEYS` 的名字
  和 `ValueKind` 对 `backend/src/app/config.clj` 的 `schema:config`；其余 143 个 schema 键进显式
  `PENDING_KEYS`（任何一边新增/改名都会失败）；PG hint 与 `strip-internal-fields` 对 `errors.clj`。
- 依赖：workspace 启用 `axum 0.8.9`（`default-features = false`）。新成员触发解析后，
  `Cargo.lock` 把 `js-sys`/`libc`/`rustix`/`wasm-bindgen` 收到 Rust 1.85 兼容的最新补丁版，
  离线构建与 `--locked` 均通过。
- 验证：`cargo fmt --all --check` 0；`cargo clippy --workspace --all-targets --locked --offline
  -- -D warnings` 0；`cargo test --workspace --locked --offline` 0（95 例，含 doctest）；
  `cargo build --workspace --locked --offline` 0；`cargo doc --workspace --no-deps --offline` 0。
- 下一步：M3 `rpc`（axum 骨架）——三组路由、GET `get-` 前缀、`Registry`、中间件顺序与
  `tower::ServiceExt::oneshot` 测试；C2 真实应答到位后回填 M1 金样本。
- 提交：未提交（等用户明确要求）。

### 7.100 本轮（2026-11-24，第九十九批：backend-rust M3 rpc 骨架）

- 口径：M3 仍是「实现但不接入部署」；不接 nginx、不改 `backend/`/`common/`/`docker/`/`scripts/ci`，
  不承接流量，未获授权不 commit。
- 新增 `crates/rpc`：`context`（`Module`/`AuthType`/`Identity`/`CommandContext`）、`registry`
  （`Command`/`AuthPolicy`/`Registry`/`authorize`）、`params`（query 解码与薄 schema）、
  `response`（`CommandResult`/SSE/compact+verbose 编码）、`router`（axum 路由与分发）、
  `main`（`127.0.0.1:6061` 的 DB-free 服务）。
- 路由契约：`/api/main/methods/{name}`、`/api/rpc/command/{name}`、
  `/api/management/methods/{name}`；`/api/_doc`、`/api/doc`、`/api/openapi`、`/api/openapi.join`
  以 308 跳到 `public-uri` 对应文档地址。GET/HEAD 的 `get-` 前缀检查放在命令查找之前，
  对齐 `rpc.clj` 的先后顺序；未知的非 `get-` 名字返回 405，未知的 `get-` 命令返回 404。
- 鉴权：`AuthPolicy::default()` 等同 `(::auth mdata true)`，需要会话；三条错误分支
  `authentication-required`(401)、`token-auth-required`(403)、`missing-perms`(403，body 带
  `:required` 集合) 复用 `errors` crate。management 路由先校验
  `x-shared-key: <id> <key>`（常量时间比较）；`client-header-check` 打开时 main 路由要求 `x-client`。
- CORS：`allowed-origins` 非空时挂 `mw/wrap-cors` 的等价行为——OPTIONS 直接 204 空体；
  所有应答带 `Vary: Origin`；只有命中 allowlist 的 `Origin` 才得到
  `access-control-allow-origin/credentials/methods/headers` 与 `expose-headers` 五组头。
- 参数与应答：query 拆成 keyword map，重复键变 vector；POST 只接 `application/transit+json`，
  body map 与 query 合并且 body 优先；schema 支持 str/UUID/int/bool/keyword/set/vector、
  required 与 closed map；`nil`→204；成功体默认 compact transit，`transit-readable-response`
  或 `transit_verbose` 查询参数切 verbose；`::http/status`/`::http/headers` 可透传。
- 上下文：`request-id` 每请求一枚 UUID；`x-session-id` 可解析时写入；IP 按 `inet/parse-request`
  的优先级取 `x-real-ip` → `x-forwarded-for` 首跳 → socket peer，非 IP 字面量会跳过；
  本地服务用 `into_make_service_with_connect_info::<SocketAddr>()` 提供 peer。事务命令走
  `TransactionHook` 占位，metrics 用 tracing span 记录耗时。
- 契约测试：`tests/clj_contract.rs` 直接 `include_str!` 读取 `backend/src/app/rpc.clj`，
  断言三组路径、4 条重定向目标与 `get-` 前缀规则仍在源码里，路由漂移会直接失败。
- 验证：`cargo fmt --all --check` 0；`cargo clippy --workspace --all-targets --locked --offline
  -- -D warnings` 0；`cargo test --workspace --locked --offline` 0（142 例，含 15 条 rpc 单测、
  29 条 rpc oneshot、3 条 rpc 契约测试、1 条 transit doctest）；`cargo build --workspace
  --locked --offline` 0；`cargo doc --workspace --no-deps --offline` 0。本地冒烟：
  `get-echo` 200 compact transit、`get-health` 200、未知名字 405、`/api/openapi` 308。
- 明确未做：真实 session/access-token 解码（M4）、sqlx 事务（M5）、长连接 SSE（M7）、
  `Accept: application/json`、multipart。multipart 需要 axum 的 `multipart` feature 与
  `multer` crate，本地缓存没有，需单独批准联网拉依赖。
- 下一步：M4 `session`——HKDF(HMAC-BLAKE2b-512)、A256KW + A256GCM、claims/verify；JWE
  逐字节兼容仍要等 C1 向量。
- 提交：未提交（等用户明确要求）。

---

### 7.101 本轮（2026-11-24，第一百批：backend-rust M4 session）

- 口径：仍是「实现但不接入部署」；不改 `backend/`/`common/`/`docker/`/`scripts/ci`，
  未获授权不 commit。
- 新增 `crates/session` 六个模块：`key`（HKDF-HMAC-BLAKE2b-512，salt `"tokens"`，空 `info`，
  32B）、`aes_kw`（RFC 3394，建在 `aes 0.8` 上，因为 `aes-kw 0.3.1` 需要未缓存的 `aes 0.9`）、
  `jwe`（A256KW + A256GCM，五段 compact，AAD = protected 段 ASCII，IV 12B、tag 16B、CEK 32B）、
  `claims`、`cookie`、`error`。
- claims：按 Clojure 键序写、nil 省略、`iat` 缺省补当前时间、未知 claim 原样保留；
  `exp` 只接受 transit Instant，类型不符直接拒绝（比 Clojure 的 `inst?` 守卫更保守）。
- verify：先 `exp` 再 `iss`；`exp == now` 仍有效（严格早于才算过期）；`iss` 只在调用方给出时检查。
- cookie：默认 idle 7 天、absolute 30 天、renewal 6 小时；`Expires = modified-at + idle`；
  `SameSite` 为 cors→None、strict→Strict、否则 Lax；`Comment="Renewal at: …"`；清除只写
  `Path=/` 与 `Max-Age=0`。RFC1123 按 Java 的「日号不补零」（`httpdate` 会补，去掉一个 `0`）。
- 交叉验证：`fixtures/gen-jwe-vector.mjs` 用 Node/OpenSSL 独立产出 HKDF、AES-KW、GCM；
  Rust 编码端逐字节相同，解码端解出同一份 claims。RFC 3394 的 128/192/256 位 KEK 三条标准向量通过。
- 边界：**buddy 逐字节兼容仍待 C1**。`tests/buddy_vector.rs` 以 `#[ignore]` 挂起，
  解锁条件是 `PENPOT_TOKEN` 与 `PENPOT_SECRET`。
- 验证：`cargo fmt --all`、`clippy -D warnings`、`test`、`build`、`doc` 全部退出 0；
  workspace 192 例通过 + 1 ignored（session 自身 50 例）。`Cargo.lock` 已更新。
- 下一步：M5 `storage`——metadata 闭包 schema、hash 去重与状态机、`ObjectStore` 的 fs 实现。
- 提交：未提交（等用户明确要求）。

---

### 7.102 本轮（2026-11-24，第一百零一批：backend-rust M5 storage）

- 口径：仍是「实现但不接入部署」；不改 `backend/`/`common/`/`docker/`/`scripts/ci`，
  未获授权不 commit。
- 新增 `crates/storage` 十一个模块：`content`（BLAKE2b-256 与 `blake2b:` 前缀）、`metadata`
  （11 bucket 闭包 schema）、`path`（UUID 路径与 FS URL）、`object`（backend/status/row）、
  `error`、`repository`（trait + 内存 fake）、`service`（写入/去重/读取/软删）、`store`
  （`ObjectStore` trait）、`fs`、`s3`、`gc`。
- metadata：verbose transit 与 plain JSON 双读双写，sniff 锚定文档开头的 `{"~:`；必填
  `bucket`/`content-type`，未知键拒绝；旧 `reference` 提升为 bucket，空 bucket 回退
  reference，再回退 `file-media-object`；`upload-id`/`chunk-index` 归一化时丢弃；
  `organization` 要 `organization-id`，`file-data` 要 `file-id` 与 `id`。
- 生命周期：写入前校验 metadata，再插 `pending`、写 blob、提升 `valid`；普通读取只认 valid 且未过期；
  dedup 只查 valid、`deleted_at IS NULL`，`tempfile`/`upload-session` 不参与；命中且 blob
  存在则复用，缺失则按同 id 重写修复；`expired_at == now` 不可读，重复软删返回 false。
- 后端：FS 用同目录临时文件 + rename 覆盖，UUID 路径 `aa/bb/<剩余 28 hex>`；S3 用
  `aws-config` 默认凭证链，显式 region，自定义 endpoint 强制 path-style，读旧
  `PENPOT_STORAGE_ASSETS_S3_*` 再读新 `PENPOT_OBJECTS_STORAGE_S3_*`；bulk delete 每批
  1000 条，整批请求失败按全部失败上报；presigned GET 支持 `max_age` 与
  `content-disposition`。
- GC：pending 24h/100 条、touched 默认 2h/10 条、deleted 25 条、失败 7 次放弃并延后
  1 天；三条 SQL 常量保留 `FOR UPDATE SKIP LOCKED`；有引用 freeze（清 `touched_at`），
  无引用 delete；poison metadata 延后 1 天；`file-data-fragment`/`file-change` 在 touched
  收集器中报错。
- 依赖与门禁：新增 `async-trait`/`aws-config`/`aws-sdk-s3`/`bytes`/`chrono`/`tempfile`；
  `aws-sdk-s3 1.123` 与 `aws-config 1.8` 声明 Rust 1.91，workspace MSRV 从 1.85 提到 1.91。
  同时修掉当前 clippy 新增的 `duration_suboptimal_units` 与 `manual_is_multiple_of` 告警
  （config/session/transit，仅等价改写）。
- 验证：`cargo fmt --all`、`clippy -D warnings`、`test`、`build`、`doc` 全部退出 0；
  workspace 237 条通过 + 2 ignored（storage 45 + 1 ignored；session buddy 向量 1 ignored）。
- 边界：没有 live PG，`sqlx` 仓储与 GC 执行器未实现；真实 S3 桶集成测试以
  `PENPOT_TEST_S3_BUCKET` + AWS 凭证解锁；`x-accel-redirect` 只登记路径，不接 HTTP。
- 下一步：M6 `worker`——Quartz 6 段 cron、task 状态机、dispatcher 与 runner。
- 提交：未提交（等用户明确要求）。

---

### 7.103 本轮（2026-11-24，第一百零二批：backend-rust M6 worker）

- 口径：仍是「实现但不接入部署」；不改 `backend/`/`common/`/`docker/`/`scripts/ci`，
  未获授权不 commit。
- 新增 `crates/worker` 八个模块：`cron`、`task`、`tasks`、`repository`、`dispatcher`、
  `runner`、`handler`、`error`。边界分为纯解析/状态机、PG/Redis trait、编排循环与 handler 注入；
  离线测试全部使用内存 fake。
- cron：六段加可选 year；支持 `*`、`?`、列表、范围、步长、月份与星期名称、`L`、`W`、`#`。
  `#penpot/cron` 现有 10 条表达式逐条从 `main.clj` 取源码对拍；时间计算按显式时区，
  夏令时重叠取最早有效时刻。
- task：状态为 `new/retry/scheduled/running/completed/failed`；`props` 按 Transit JSONB
  处理，提交默认 queue `default`、priority `100`、max_retries `3`、首延迟 1 秒；
  dedupe 只删尚未 due 的 `new` 行；所有时间落库前按毫秒截断。
- dispatcher：每轮先重排超过 5 分钟的 `scheduled` 行，再把超过 24 小时的 `running` 行
  标为 `failed` 且 error 为 `orphan with running status`；随后按
  `priority DESC, scheduled_at` 认领 due 的 `new`/`retry` 行。按 `tenant:queue` 分组
  RPUSH 到 `penpot.worker.queue:<tenant>:<queue>`，成功后才标 `scheduled`。
- Redis payload：Transit `[uuid scheduled-at]`；编码复用 transit crate，解码严格检查
  vector 长度、UUID 与 instant 范围。
- runner：先查行、核对 scheduled 毫秒，再标 `running`；handler 未注册时按 Clojure 行为
  完成任务。未捕获失败在达到 `max_retries` 前转 `retry`：首次延迟取配置值，后续按新的
  `retry_num` 指数增长；`::noop` 失败不增加计数。completed/retry/failed 都持久化后返回。
- handlers：注册 `sendmail`、`objects-gc`、`tasks-gc`、`session-gc`、`run-webhook` 五个
  offline 任务。邮件、对象 GC、任务 GC、session GC、webhook 都是 trait 边界；dispatcher、
  GC 与 webhook 的 SQL 以常量保存，并由契约测试断言锁定顺序、`FOR UPDATE SKIP LOCKED`、
  5 分钟/24 小时阈值与 orphan 文案。
- 兼容设计：`crates/worker/tests/DESIGN.md` 记录 Clojure↔Rust 双向兼容测试的进程、
  数据准备、payload 与恢复场景；代码等 live devenv。
- 依赖与门禁：Tokio 增加 `time` feature。`cargo fmt`、`clippy -D warnings`、`test`、
  `build`、`doc` 全部退出 0；workspace 304 条通过 + 2 ignored（worker 67 条）。
- 边界：没有 live PG/Redis，`sqlx` 仓储与 Redis `TaskQueue` 适配器未实现；
  `scripts/db-schema` 的 DDL 快照未到位，SQL 常量仍需在 devenv 对真表复核。
- 下一步：M7 `ws`——msgbus topic、订阅计数、消息多态与 axum WebSocket。
- 提交：未提交（等用户明确要求）。

---

### 7.104 本轮（2026-11-24，第一百零三批：backend-rust M7 ws）

- 口径：仍是「实现但不接入部署」；不改 `backend/`/`common/`/`docker/`/`scripts/ci`，
  未获授权不 commit。
- 新增 `crates/ws` 五个模块：`bus`、`error`、`heartbeat`、`protocol`、`server`。
  离线测试全部走 `InMemoryBus` 与 `FixedIdentity`，不依赖 Redis、PG 或浏览器。
- bus：`prefix_topic` 复刻 `app.msgbus/prefix-topic` 的 `<tenant>.<topic>`。本地状态按逻辑
  topic 计数；第一个订阅才真正打开，最后一个退订才关闭；重复退订幂等；发布补逻辑
  `:topic`，慢订阅丢弃，已关闭的 sender 自动移除并释放计数。
- protocol：解码 `subscribe-team`、`subscribe-file`、`unsubscribe-file`、`pointer-update`、
  `broadcast`、`keepalive` 与未知类型；file/team id 必须是 Transit UUID，字符串 id 拒绝。
  open 订阅 profile 与 `uuid/zero`；team 经 `AccessControl` 校验并加组织 topic；file 订阅
  发布 `join-file`，退订发布 `leave-file`，收到他人的 join/leave/disconnect 后再发 presence；
  pointer/broadcast 补 `subs-id`/`profile-id`/`session-id`；本 session 的消息不回流；
  shutdown 发布不带 `file-id` 的 disconnect 并清理全部订阅。
- server：`/ws/notifications?session-id=<uuid>` 缺 id 或非法 UUID → 400，未认证 → 401，
  非 upgrade → 400；合法握手返回 101 与 RFC 6455 accept key。升级后由
  `hyper::upgrade` + `tokio-tungstenite` 读写，文本帧走 `transit::encode`，
  二进制帧忽略并告警，客户端 Ping 回 Pong；入站上限 1 MiB/消息、256 KiB/帧。
- heartbeat：8 字节大端序号；默认 profile 16、scope 64、输出/输入 64、5 秒、最多 3 个
  未答 ping；第三个 ping 后仍无 pong 即按 Clojure 的 8802 关闭。
- 契约：`tests/clj_contract.rs` 从 `http/websocket.clj`、`msgbus.clj`、
  `util/websocket.clj` 锁定路由、`session-id`、tenant 前缀、缓冲/心跳默认值与八种客户端
  消息处理分支。
- 验证：`cargo fmt --all --check`、`clippy --workspace --all-targets -D warnings`、
  `test`、`build`、`doc` 全部退出 0；workspace 337 条通过 + 2 ignored（ws 33 条，
  其中 protocol 10 条、server 7 条、heartbeat 4 条、bus 7 条、clj_contract 5 条）。
- 边界：没有 live Redis，真实 `RedisBus` 适配器未实现；`crates/ws/tests/DESIGN.md`
  记录单连接订阅管理、重连重订阅、live 集成与两标签页联调用例。前端 F8 客户端已在
  `rewrite.md` §7.46–§7.48 完成，本轮只补后端边界。
- 下一步：本阶段 M0–M7 代码交付收口；devenv 起来后补 M6/M7 的 live PG/Redis 适配器、
  C1–C4 采集与真实浏览器对拍。M8 仍不交付。
- 提交：未提交（等用户明确要求）。

---

### 7.105 本轮（2026-11-24，第一百零四批：backend-rust M7 Redis 适配器）

- 口径不变：只写 `backend-rust/`，不接部署、不改 `backend/`/`common/`/`docker/`/
  `scripts/ci`。本机 Redis `127.0.0.1:6379` 可用，PostgreSQL 与 Clojure 仍不可用。
- 依赖：加入 `redis 0.27.6`（`tokio-comp`，关闭默认 feature）。该 crate 原先不在缓存，
  联网拉取一次后已锁进 `Cargo.lock`；后续 `--offline` 门禁可复现。
- 新增 `crates/ws/src/redis.rs`：`RedisBusClient::connect(url, tenant)` 建一条多路复用
  PUBLISH 连接和一条独立 Pub/Sub 连接。后台监听任务持有通道集合；首个本地订阅发送
  `SUBSCRIBE <tenant>.<topic>`，最后一个退订发送 `UNSUBSCRIBE`，订阅确认后才向调用方返回。
- 发布只走 Redis，payload 是 transit map，并补逻辑 `:topic`；监听端解码后交给
  `InMemoryBus::deliver`，因此同一进程的多个 sender 各收一次，不会重复投递。
  关闭的 sender 在投递时清理，返回的空 topic 会同步释放 Redis 通道。
- 容错：Pub/Sub 断线后按 100ms 到 5s 退避重连，并对仍活跃的通道重发订阅；坏 channel、
  非法 UTF-8/Transit、非 map payload 只记告警并跳过，不终止监听。取消订阅后迟到消息
  找不到本地 sender，直接丢弃。
- live 测试：`tests/redis.rs` 7 条 `#[ignore]`，默认地址
  `redis://127.0.0.1:6379/15`，可用 `PENPOT_TEST_REDIS_URL` 覆盖；每个用例使用随机
  tenant。覆盖发布往返、同 topic 两个本地订阅共享一个 Redis 订阅、外部连接直投前缀
  通道、租户隔离、退订后重订阅、坏 payload 后继续投递、单次发布不重复投递。7 条全过。
- 验证：`cargo test -p ws --test redis -- --ignored` 7 passed；
  `cargo fmt --all --check`、`clippy --workspace --all-targets -D warnings`、
  `test`、`build`、`doc` 均退出 0。默认 workspace 为 337 passed + 9 ignored
  （ws 33 passed + 7 ignored）。
- 边界：未做浏览器两标签页联调、Clojure/Rust 混合集群对拍、强制断线重连的自动化；
  Redis Cluster/Sentinel、消息持久化与断线补发仍不在本阶段。M8 仍不交付。
- 提交：本条目随实现单独提交；不 push。

---

### 7.106 本轮（2026-11-25，第一百零五批：backend-rust M6 Redis 队列）

- 口径不变：只改 `backend-rust/`，不接部署、不改 `backend/`/`common/`/`docker/`/
  `scripts/ci`。本机 Redis 可用；PostgreSQL 5432/5433 与 Docker daemon 仍不可用，M8
  继续不启动。
- 新增 `crates/worker/src/queue.rs`：`RedisTaskQueue::connect(url)` 实现 `TaskQueue`。
  `push` 用独立多路复用连接一次 `RPUSH` 整个批次；`pop` 用可复用连接池执行阻塞
  `BLPOP`，每条连接一次只服务一个 pop，保证多个 runner 并行等待而 dispatcher 不被阻塞。
- 键和值完全沿用 `penpot.worker.queue:<tenant>:<queue>` 与 Transit `[uuid scheduled-at]`；
  adapter 不改写调用方传入的完整 key，避免和 Clojure dispatcher/runner 的格式分叉。
- Redis 错误映射为 `WorkerError::Queue`，配合现有 runner/dispatcher 的退避循环；空批次
  不写 Redis。无效 URI 在连接阶段返回结构化 queue 错误。
- live 测试：`tests/redis_queue.rs` 5 条 `#[ignore]`，默认
  `redis://127.0.0.1:6379/15`，可用 `PENPOT_TEST_REDIS_URL` 覆盖。覆盖 FIFO、批量追加
  顺序、超时 `None`、阻塞 pop 不挡 push、并发 pop 共享同一列表；连续 5 轮通过。另有 1 条
  默认测试锁定无效 URI 的错误类型。
- 验证：`cargo fmt --all --check`、clippy `-D warnings`、workspace `test`、`build`、`doc`
  均退出 0。默认 workspace 为 338 passed + 14 ignored；worker 为 68 passed + 5 ignored。
- 边界：PG `TaskRepository`、真实 task 表、Clojure↔Rust 混合集群与 Redis 故障后的 5 分钟
  重排仍未验；这些需要 live PostgreSQL。M8 不交付。
- 提交：未提交（等用户明确要求）。

---

### 7.107 本轮（2026-11-25，第一百零六批：backend-rust rpc 鉴权接线）

- 口径不变：只改 `backend-rust/`，不接部署、不改 `backend/`/`common/`/`docker/`/
  `scripts/ci`。本机 Redis 可用；PostgreSQL 5432/5433 与 Docker daemon 仍不可用。
- 新增 `crates/rpc/src/auth.rs`：`TokenResolver` 实现 `SessionResolver`。凭据顺序照
  `mw/wrap-auth` 的 `some-fn`：`auth-token` cookie 先于 `Authorization`；空 cookie 视为
  没有并继续看请求头；`Bearer` 是会话令牌，`Token` 是访问令牌，其他 scheme 忽略。
- 会话令牌先读 `{:kid 1 :ver 1}` 头，再用 `:iss "authentication"` 校验 JWE，最后用
  claims 的 `:sid` 查 `http_session_v2`。行不存在或 `modified_at + 7 天 < now` 都按匿名
  处理；`exp == now` 仍有效，与 `ct/is-before?` 的严格比较一致。
- 访问令牌用 `:iss "access-token"` 校验，取 `:tid` 查 `access_token`；`profile_id`、
  `perms`、`expires_at` 进入 `Identity`。`expires_at <= now` 视为无效，store 之外的
  二次检查防止实现放宽过期语义。
- 解码失败一律降级为未认证：对应 `decode-token` 捕获异常后返回 nil。只有存储错误上抛，
  由 `errors` 映射为 500，与 Clojure 让数据库异常冒泡的行为一致。
- 存储走 `SessionStore` / `AccessTokenStore` 两个 trait，`rpc` 不引入 sqlx；测试用内存
  store。PG 实现仍等 devenv，业务模块只依赖 trait。
- 顺带补齐 `session::decode_header`（对应 `app.tokens/decode-header`）：不耗密钥即可读
  `alg`/`enc`/`kid`/`ver`，坏段、非 JSON、错算法、缺 `kid` 都有单测。
- 测试：`auth` 16 条单测 + 10 条 `oneshot` 集成。覆盖 cookie/bearer、空 cookie 回落、
  cookie 优先、错密钥、`exp` 过期、`exp == now`、异 `kid`、缺行、idle 过期、访问令牌
  perms 通过/拒绝、`Token` 策略拒绝会话、存储故障 500、自定义 cookie 名。
- 验证：workspace 366 passed + 14 ignored；`fmt --check`、clippy `-D warnings`、
  `build`、`doc` 均退出 0。
- 边界：没有 sqlx 存储、没有 cookie 续期写回、没有 `::actoken/type` 审计字段；
  `x-session-id` 仍不参与鉴权（与 Clojure 相同，它只做请求上下文）。M8 仍不交付。
- 提交：未提交（等用户明确要求）。

---

### 7.108 本轮（2026-11-25，第一百零七批：backend-rust M10 db 与 PG 认证存储）

- 口径不变：只改 `backend-rust/`，不接部署、不改 `backend/`/`common/`/`docker/`/
  `scripts/ci`。PostgreSQL 5432/5433 与 Docker daemon 仍不可用，live PG 用例保持 `#[ignore]`。
- 新增 `crates/db`：`DbOptions` 复刻 `app.db/defaults`（60 连接、30s 获取、2min idle、
  30min lifetime）与 `initsql` 的 `statement_timeout`/`idle_in_transaction_session_timeout`
  各 300s；`connect_lazy_with` 不建连，等同 Hikari 的 `initializationFailTimeout -1`；
  `read_only` 用 `SET SESSION CHARACTERISTICS AS TRANSACTION READ ONLY`。
- `table_name`/`snake_case`/`kebab_case` 按 `app.db.sql` 只换 `-` 与 `_`，不改大小写；
  `DbError → Cause` 保留 SQLSTATE，57014/25P03 仍走 504，IO 与池故障按 500。
  `Database::begin` 返回 sqlx 事务，未 commit 直接 drop 即回滚。
- 新增 `crates/pg`：`PgSessionStore` 查询 `http_session_v2`（跳过 `profile_id IS NULL`，
  `modified_at` 转毫秒）；`PgAccessTokenStore` 查询 `access_token`（过滤过期行，
  `perms` 转集合）。SQL 逐条对照 `app.http.session` 与 `app.http.access-token`。
- 鉴权 trait 改为 async：`SessionResolver`/`SessionStore`/`AccessTokenStore` 用
  `async-trait`，router 的鉴权阶段改为 await。`rpc` 本身仍不依赖 sqlx，SQL 只在 `pg`。
- 依赖：`sqlx` 固定 `=0.9.0`。解析到 0.9.1 时 cargo 需要未缓存的 `sqlx-mysql 0.9.1`，
  离线构建失败；0.9.0 的 `runtime-tokio`/`postgres`/`uuid` 均已缓存，TLS 关闭。
- 测试：db 11 条单测 + 1 条 doc test；pg 2 条 live `#[ignore]`（只读随机 UUID，
  需要 `PENPOT_TEST_DATABASE_URL` 与已迁移 schema）。workspace 378 passed + 18 ignored；
  fmt/clippy/build/doc 均退出 0。
- 边界：live PG 未实跑；示例二进制仍用 `NoSessions`；`TransactionHook` 未接 sqlx；
  M5/M6 的 PG 仓储仍未开始。M8 不交付。
- 提交：未提交（等用户明确要求）。

### 7.109 本轮（2026-11-25，第一百零八批：backend-rust M11 worker PG 仓储）

- 口径不变：只改 `backend-rust/`，不接部署、不改 `backend/`/`common/`/`docker/`/
  `scripts/ci`。PostgreSQL 5432/5433 与 Docker daemon 仍不可用，live PG 用例保持 `#[ignore]`。
- 新增 `worker::DispatchBatch`：dispatcher 每轮先 `begin_batch`，丢失重排、orphan 清理、
  `FOR UPDATE SKIP LOCKED` 认领与 `mark_scheduled` 全在一个事务；空批次 commit 释放锁，
  Redis 发布失败时 drop 回滚。`TaskRepository::begin_batch` 带默认实现（顺序调用旧方法），
  现有内存 fake 与测试不动。
- 新增 `crates/pg/src/task.rs`：`PgTaskRepository` 实现 `TaskRepository`。认领 SQL 保留
  `ORDER BY t.priority DESC, t.scheduled_at` 与 `SKIP LOCKED`，队列条件为
  `queue ~~* $2` 加 `<tenant>:%`；ack 用 `id = ANY($1::uuid[])`；重排/orphan 的阈值
  用 `PgInterval` 绑定，不再写死 5 分钟/24 小时。
- 行映射：`props::text` 走 verbose Transit reader（对齐 `app.db/tjson` 的
  `{:type :json-verbose}`）；四个时间列统一取毫秒；`label` 空值读空串，
  `priority` 空值回退 100。`get`/`mark_running`/`save` 对齐 `app.worker.runner`
  的三条 `db/update!`；另加与 `sql:insert-new-task` 同列的 `insert`
  （`$3::text::jsonb` 绑定 verbose Transit），供后续 submit 接线。
- 依赖：`pg` 增加 `chrono`/`transit`/`worker`；`sqlx` feature 不变（仍只开
  `runtime-tokio`/`postgres`/`uuid`，时间戳用 `to_timestamp($n::bigint::double
  precision / 1000.0)` 在 SQL 内换算）。
- 测试：pg 4 条单测（verbose props、非 map 拒绝、毫秒换算、interval 换算）+ 1 条
  live `#[ignore]`（insert → begin_batch 认领 → mark_scheduled → mark_running →
  save completed → delete，需要 `PENPOT_TEST_DATABASE_URL`）；worker 2 条 batch
  commit 测试。workspace 384 passed + 19 ignored；fmt/clippy/build/doc 均退出 0。
- 边界：live PG 未实跑；Clojure↔Rust 混合集群、dispatcher 在 Redis 故障后的 5 分钟
  重排与 M5 的 storage PG 仓储仍未验。M8 不交付。
- 提交：未提交（等用户明确要求）。

---

### 7.110 本轮（2026-11-25，第一百零九批：backend-rust M12 storage PG 仓储）

- 口径不变：只改 `backend-rust/`，不接部署、不改 `backend/`/`common/`/`docker/`/
  `scripts/ci`。PostgreSQL 5432/5433 与 Docker daemon 仍不可用，live PG 用例保持 `#[ignore]`。
- 新增 `crates/pg/src/storage.rs` 的 `PgStorageRepository`，实现
  `storage::StorageRepository`。`get_valid` 只返回 `status='valid'` 且
  `deleted_at IS NULL` 的行；`find_dedup` 用 `UNION ALL` 同时匹配 legacy
  `~:hash`/`~:bucket` 与 plain `hash`/`bucket` 的 metadata；`insert` 写 `deleted_at`
  （对应模型的 `expired_at`）、`touched_at`、`status` 与 `created_at`；
  `promote`/`set_touched`/`soft_delete` 对齐 `app.storage` 的三条更新。
- 行映射：`deleted_at` → `StorageObject.expired_at`，`metadata::text` 交给
  `StorageMetadata::decode`（Transit/plain 双读），`deletion_attempts` 从 bigint
  收窄到 `u32`，未知 backend/status 报结构化错误；时间戳统一毫秒。
- 写编码：默认 verbose Transit（对齐 `:storage-metadata-as-json` 未设时的后端），
  `with_metadata_encoding` 可切 plain JSON；该配置键在 Rust `config` 里仍是 pending。
- 依赖：`pg` 增加 `storage`。
- 测试：pg 4 条 storage 单测（Transit metadata、缺失 metadata、毫秒换算、默认编码）+
  1 条 live `#[ignore]`（pending 不可见 → promote → dedup → touch → soft delete →
  二次删除 false → 清理）；pg 共 8 条单测 + 4 条 live `#[ignore]`。workspace
  388 passed + 20 ignored；fmt/clippy/build/doc 均退出 0。
- 边界：live PG 未实跑；`ObjectsGc` 执行器未做，纯决策与 SQL 常量仍在 `storage::gc`；
  Clojure↔Rust 混合集群未验。M8 不交付。
- 提交：未提交（等用户明确要求）。

---

### 7.111 本轮（2026-11-25，第一百一十批：backend-rust M13 storage GC 执行器）

- 口径不变：只改 `backend-rust/`，不接部署、不改 `backend/`/`common/`/`docker/`/
  `scripts/ci`。PostgreSQL 5432/5433 与 Docker daemon 仍不可用，live PG 用例保持 `#[ignore]`。
- 新增 `crates/storage/src/gc_runner.rs` 的 `StorageGc`：pending、touched、deleted
  三个批次循环，默认 chunk 100/10/25；`run_all` 按 pending → touched → deleted 顺序
  合并 `GcReport`。
- 新增 `GcTransaction`/`GcRepository` 事务边界：行选择、批量更新、行删除与提交都在
  同一 `sqlx` 事务内。`GcReport` 记录 reclaim、freeze、mark-delete、poison 延后、
  物理删除、放弃与 blob 失败数。
- 新增 `crates/pg/src/storage_gc.rs` 的 `PgStorageGcRepository`：三组
  `FOR UPDATE SKIP LOCKED` 选择；touched 按 bucket 查 `file_media_object`、
  `team_font_variant`、`profile`、`file_tagged_object_thumbnail`、`file_thumbnail`
  与 `file_data` 引用；poison 行延后一天；删除行前先清 `upload_session_chunk`。
- 行为对齐 `app.storage`：pending 先提交行删除再 best-effort 删 blob；touched 先处理
  poison 再评估健康行；deleted 在事务内锁行、按物理 backend 分组 `delete_bulk`，
  失败 `deletion_attempts+1` 且延后一天，第 7 次放弃并删行。
- 测试：storage 7 条 `gc_runner` 单测（三阶段批量计数、poison 延后、兼容 bucket
  报错、blob 失败重试与放弃、`run_all`）+ pg 1 条 live `#[ignore]`（pending 行与
  blob 一并回收）。workspace 395 passed + 21 ignored；fmt/clippy/build/doc 均退出 0。
- 边界：live PG 未实跑；worker 的 `objects-gc` 任务接线（软删域对象并 touch 存储
  对象）未做；Clojure↔Rust 混合集群未验。M8 不交付。
- 提交：未提交（等用户明确要求）。

---

### 7.112 本轮（2026-11-25，第一百一十一批：backend-rust M14 worker 的 tasks-gc 与 session-gc）

- 口径不变：只改 `backend-rust/`，不接部署、不改 `backend/`/`common/`/`docker/`/
  `scripts/ci`。PostgreSQL 5432/5433 与 Docker daemon 仍不可用，live PG 用例保持 `#[ignore]`。
- 新增 `crates/pg/src/task_services.rs` 的 `PgTasksGc`：实现 `worker::TasksGc`。
  默认最小年龄 7 天，`run(min_age, rollback)` 在事务内执行 `worker::SQL_TASKS_GC`，
  `min_age` 用 `PgInterval` 绑定；`rollback?` 为真时执行后回滚，行数照常返回。
- 新增 `PgSessionGc`：实现 `worker::SessionGc`。按 idle/absolute 两条阈值删除
  `http_session_v2`；absolute 小于 idle 时在连库前返回 `ServiceError`。时间戳用
  毫秒参数加 `to_timestamp`，与其它适配器一致。
- 测试：pg 2 条单测（默认删除延迟、阈值校验）+ 2 条 live `#[ignore]`
  （`tasks-gc` 删除旧行且 `rollback?` 保留、`session-gc` 删除过期行并保留新行）。
  workspace 397 passed + 23 ignored；fmt/clippy/build/doc 均退出 0。
- 边界：live PG 未实跑；`objects-gc`、`run-webhook` 与 `sendmail` 服务仍未接；
  Clojure↔Rust 混合集群未验。M8 不交付。
### 7.113 本轮（2026-11-26，第一百一十二批：backend-rust M15 run-webhook）

- 口径不变：只改 `backend-rust/`，不接部署、不改 `backend/`/`common/`/`docker/`/
  `scripts/ci`。PostgreSQL 5432/5433 与 Docker daemon 仍不可用，live PG 用例保持 `#[ignore]`。
- 新增 `crates/httpclient`：移植 `app.util.ssrf` 的网段判定（私网、loopback、
  link-local、multicast、CGNAT、文档段、240/4、IPv6 ULA/链路本地、
  NAT64/6to4/Teredo、IPv4-mapped）与 `PENPOT_SSRF_ALLOWED_HOSTS`、
  `PENPOT_SSRF_EXTRA_BLOCKED_CIDRS`。校验一次后把地址用 `resolve_to_addrs`
  固定到连接，消除 Clojure 侧 validate 与连接之间的 DNS rebinding 窗口。
- `ReqwestTransport`：POST、禁止重定向、不用系统代理、4s 超时；错误映射到
  `invalid-uri`/`blocked-request:<hint>`/`timeout`/`connection-error`/
  `ssl-validation-error`/`unknown`；响应体截到 64 KiB 再写库。
- 新增 `crates/pg/src/webhook.rs` 的 `PgWebhookRunner`：JSON body 用 camelCase 键
  加 2 空格缩进，transit 用紧凑编码，legacy form 用表单串；200/204 成功，其余
  `unexpected-status:<code>`。每次投递写一条 `webhook_delivery`（verbose Transit
  JSONB），失败累计 `error_count` 并在第 3 次停用，成功清零。
- 语义注记：传输失败只记录、不返回错误，任务完成而不消耗重试，和 Clojure 一致；
  只有数据库失败才返回 `ServiceError`。未分类错误统一记 `unknown`，避免 Clojure
  的 `nil` 把计数器静默清零。
- 测试：httpclient 12 条（固定网段、白名单、scheme、localhost、真实 loopback POST、
  错误码映射）+ pg 7 条（三种 body、未知 mtype、缺 id、状态判定、camelCase）
  + 2 条 live `#[ignore]`（连续失败停用、成功后清零）；workspace 416 passed +
  25 ignored；fmt/clippy/build/doc 均退出 0。
- 边界：live PG 未实跑，真实外网投递未验；`objects-gc` 与 `sendmail` 仍未接；
  Clojure↔Rust 混合集群未验。M8 不交付。
- 提交：未提交（等用户明确要求）。

### 7.114 本轮（2026-11-26，第一百一十三批：backend-rust M16 objects-gc）

- 口径不变：只改 `backend-rust/`，不接部署、不改 `backend/`/`common/`/`docker/`/
  `scripts/ci`。本机 PostgreSQL 5432/5433 仍不可用，live PG 用例保持 `#[ignore]`。
- 新增 `crates/pg/src/objects_gc.rs` 的 `PgObjectsGc`：实现 `worker::ObjectsGc`。
  11 个 procedure 按 Clojure `deletion-proc-vars` 同序执行（upload sessions →
  profiles → file media → object thumbnails → file thumbnails → file data →
  file changes → files → projects → fonts → teams）；每段独立事务，先
  `SET LOCAL rules.deletion_protection TO off`，再按 `LIMIT` 分块循环到 0。
- 配置对齐：`chunk-size` 默认 100；`skip-delay` 把运行时间戳推到 3650 天后；
  非法 props 在连库前报错。
- 级联与引用：profile 只级联未删的 owned teams；team 软删 project/font，
  project 软删 file，file 软删 change/data/media/thumbnail；上传会话先删
  `upload_session_chunk` 再删会话，并把 chunk 的 storage object 标记 touched。
  `file_data.metadata->>'storage-ref-id'` 指向的对象也 touch；值不是 UUID 时报错，
  对齐 Clojure 的 metadata 校验。
- 语义注记：touch 使用墙钟 `now()`（对齐 `sto/touch-object!`），软删标记使用运行
  时间戳；否则 `skip-delay` 会把 `touched_at` 写到十年后，storage GC 反而无法回收。
  project/file 级联查询包含已软删行，和 Clojure `db/query` 的行为一致。
- 边界：`objects-gc` 只走 profile → team → project → file，Clojure 在这条路径
  绑定 `*team-deletion*` 并跳过 library absorb，所以本适配器不需要 Fressian；
  独立 `delete-object` 的 absorb 仍随 M8 排除。live PG 与 `sendmail` 未接。
- 测试：pg 6 条 objects-gc 单测（默认配置、props、非法配置连库前失败、
  skip-delay 时间戳、procedure 全序）+ 1 条 live `#[ignore]`（profile 级联、
  upload-session chunk 删除与墙钟 touch，需一次性数据库）；workspace 422 passed +
  26 ignored；fmt/clippy/build/doc 均退出 0。
- 提交：未提交（等用户明确要求）。

### 7.115 本轮（2026-11-26，第一百一十四批：backend-rust M17 sendmail）

- 口径不变：只改 `backend-rust/` 与进度文档，不接部署、不改 `backend/`/`common/`/
  `docker/`/`scripts/ci`。本机没有可用的 live SMTP 收件箱，真实投递用例保持
  `#[ignore]`。
- 新增 `crates/mailer`：`SmtpMailer` 实现 `worker::Mailer`，`SmtpClient` 实现可替换的
  `SmtpTransport`。`smtp` flag 关闭时不连网；`log-emails` 开启时只写 id、收件人、
  主题与截断后的纯文本正文，不打印附件、自定义头或 `X-Penpot-Data`。
- 配置：`smtp-default-from`、`smtp-default-reply-to`、`smtp-host`、`smtp-port`、
  `smtp-ssl`、`smtp-tls`、`smtp-username`、`smtp-password` 从 `PENDING_KEYS` 移入
  `KNOWN_KEYS`。未配置端口时，隐式 TLS 用 465，明文/STARTTLS 用 25；超时 30s。
- 邮件解析：Transit props 支持 `to`/`cc`/`bcc` 的单地址或向量、`from`、`reply-to`、
  `subject`、`headers`、`extra-data`、字符串或 `text/plain`+`text/html` map 的
  `body`，以及 `map<string,string>` 附件。缺收件人、缺主题、缺正文或类型错误都在
  连网前失败。
- 安全边界：地址只接受 ASCII 本地部分与域名（SMTPUTF8 未实现）；本地部分、域名标签
  与域长按 RFC 5321/5322 限制；显示名支持 RFC 2047；头部名按 token 集校验，值拒绝
  CR/LF 与控制字符；`Bcc`、`Content-Type` 等结构头不允许由 props 覆盖。
- MIME：外层固定 `multipart/mixed`，正文可嵌套 `multipart/alternative`，文本附件按
  `text/plain; charset=…` + base64 + `Content-Disposition` 写入。边界用随机 UUID 并
  检查不与正文/附件冲突；非 ASCII 附件名走 RFC 2231。单封上限 25 MiB。
- 语义注记：`Bcc` 只进 SMTP envelope，不写消息头，避免泄露密送人；正文与附件统一
  base64（Jakarta Mail 会按内容在 7bit/base64 间选择），客户端可正常解码；未设置
  `extra-data` 时不写空的 `X-Penpot-Data`。
- SMTP：隐式 TLS 与 `smtp-tls` 的 STARTTLS 都使用 rustls + 平台根证书；
  `smtp-tls` 开启而服务器未广告 STARTTLS 时直接失败，不做明文降级。认证优先
  AUTH PLAIN，其次 AUTH LOGIN；密码只进 base64 负载，debug 日志固定打
  `<redacted>`。回复按 4 KiB 单行、64 KiB 总长截断，错误文本会清掉控制字符。
- 测试：mailer 37 条（地址与显示名、头部注入、MIME 结构、附件编码、配置默认值、
  多行回复、能力解析、点填充、完整 AUTH/SMTP 会话、STARTTLS 强制、RCPT 拒绝）
  + 1 条 live `#[ignore]`（`PENPOT_TEST_SMTP_*` 指向一次性收件箱）；
  workspace 459 passed + 27 ignored；fmt/clippy/build/doc 均退出 0。
- 边界：邮件模板工厂（`app/email/*` 资源渲染）与 `send!` 的入队封装不在本切片；
  真实 SMTP/STARTTLS 握手与投递未验；live PG 仍待 devenv。M8 不交付。
- 提交：未提交（等用户明确要求）。

---

### 7.116 本轮（2026-11-26，第一百一十五批：backend-rust M18 登录纵切）

- 口径不变：只改 `backend-rust/`、`frontend-nextjs/` 的入口提示与进度文档，
  不接部署、不改 `backend/`/`common/`/`docker/`/`scripts/ci`。
- 新增 `crates/password`：解析 buddy 的六段 `argon2id`
  （`argon2id$salt$memory$iterations$parallelism$hash`），按行内参数重算并做
  常量时间比较；盐 8–64 B、摘要 ≤64 B、内存 ≤256 MiB、迭代 ≤16、并行度 ≤16，
  只接受 `argon2id`。`derive` 只给测试与夹具用。
- 新增 `crates/rpc/src/commands/auth.rs`：`login-with-password` 的校验顺序对齐
  Clojure（active → blocked → no-password → 哈希），`clean-email` 去空格、
  转小写、去 `mailto:` 与尖括号；成功后写 `http_session_v2`、签
  A256KW/A256GCM 会话令牌、写 `auth-token` cookie（HttpOnly、SameSite，
  Secure/Strict 按 flags），应答带 `is-admin`。`get-profile` 回
  `photo-id`/`auth-backend`/`subscription` 等字段，匿名回零 UUID 与
  `subscription: nil`。
- 新增 `crates/pg/src/profile.rs`：profile 查询带 `deleted_at IS NULL`，
  列与 `get-profile` 对齐，时间戳换毫秒；session 插入复刻
  `app.http.session`。
- 新增 `crates/rpc/src/commands/dashboard.rs` 与 `crates/pg/src/dashboard.rs`：
  `get-teams` 按 `team_profile_rel` 返回团队，把三个关系标志合成
  `permissions`，`is-default` 按 profile 的 `default-team-id` 判定；
  `get-projects` 返回 `is-pinned`、`count`、`total-count` 与时间戳，非成员回
  `not-found/object-not-found`。仪表盘因此能完成登录后的首次渲染。
- 新增 `crates/server`：读 `PENPOT_SECRET_KEY` 与 `PENPOT_DATABASE_URI`，接
  `Config`、`Database`、`TokenResolver` 与 `AuthCommands`，注册
  `get-health`/`get-echo`/`login-with-password`/`get-profile`/`get-teams`/
  `get-projects`，默认监听 `127.0.0.1:6061`。`config` 把 `database-uri` 与
  `admins` 移入 `KNOWN_KEYS`。
- 前端：`pnpm dev:rust` 的探活失败提示改为 `cargo run -p server`，并列出两个
  必需环境变量；README 说明 `cargo run -p rpc` 仍是 DB-free 示例。
- 真机验证：本机 PostgreSQL（`127.0.0.1:5432`，WSL relay）跑通 `auth_live`
  （插 profile → 校验密码 → 读回 → 写 `http_session_v2` → 清理，清理在事务内
  关掉删除保护）；Rust `:6061` 直连登录 200、带 cookie 的 `get-profile` 200；
  `pnpm dev:rust` 后 Next `:3450` 经反代登录 200、`get-profile` 200；Chrome
  headless 驱动真实登录页，提交后跳到 `/dashboard/recent`，侧栏、项目与草稿
  正常渲染；其余数据增强请求（最近文件、字体、成员、模板）仍 404，按前端
  既有分支降级为空。注意 `server` 启动后按 Hikari 默认占 60 条连接，跑 live
  测试前先停服务，否则会 `PoolTimedOut`。
- 测试：password 6 条（含已知哈希向量与畸形输入）、config 23 条、rpc login
  4 条与 dashboard 4 条、pg 1 条 live；workspace 473 passed + 28 ignored；
  fmt/clippy/build/doc 均退出 0。
- 边界：注册、OIDC/SSO、`invitation-token` 的接受逻辑、`subscription` 的真实
  查询与 `login-lockout` 的失败计数/锁定都不在 M18；`get-profile` 的
  `subscription` 固定 nil。M8 不交付。
- 提交：未提交（等用户明确要求）。

### 7.117 本轮（2026-11-26，第一百一十六批：backend-rust M19 仪表盘只读命令）

- 口径不变：只改 `backend-rust/` 与进度文档，不接部署、不改
  `backend/`/`common/`/`docker/`/`scripts/ci`。
- `get-team-recent-files`：照搬 `sql:team-recent-files`，按 `project_id` 分区取
  各项目最近 10 个文件，缩略图按 `file_thumbnail.revn = file.revn` 且未软删
  连接。`file.revn` 是 `bigint`、`file.vern` 是 `integer`，Rust 各按
  `i64`/`i32` 读取。
- `get-font-variants`：team → project → file 的优先级与 Clojure `cond` 一致；
  file 范围经 `file → project → team` 解析。先做团队成员校验，再读未软删的
  `team_font_variant`，行里带 `variant_name` 与四个字体文件 id。
- `get-team-members`：`team_profile_rel` 的角色标志加 profile 的
  email/fullname/photo/is-active；`id` 取 profile id，与 Clojure 中重复列名
  后者覆盖的结果一致。
- `get-unread-comment-threads`：读 profile 的 transit props，把
  `notifications.dashboard-comments` 映射为 all/partial/off；SQL 复刻
  `DISTINCT ON (ct.id)` + `first_value` 取首条评论，统计总回复与未读回复。
  `position` 用 `point[0]/[1]` 取坐标并以 `point` 标签写回，`participants`
  解 transit，`mentions` 写 uuid 集合。
- 授权：四条命令都要求会话；非成员回 `not-found/object-not-found`，不泄露
  对象是否存在。跨团队 share-link 读取未承接，`share-id` 只做参数接收。
- 测试：rpc 新增 6 条（最近文件、字体范围、缺范围 400、成员、未读线程、
  非成员 404），dashboard 共 10 条；pg 5 条 props/participants 单测 + 1 条
  live（建 profile/team/project/file/font/thread/comment → 四类读取 →
  partial/off 偏好 → 事务内关删除保护清理）。workspace 484 passed +
  29 ignored；fmt/clippy/build/doc 均退出 0。真实 PG 上 live 用例通过。
- 真机验证：Chrome 登录后 `/dashboard/recent`、`/dashboard/fonts`、
  `/dashboard/members` 三条页面均无 404；侧栏、项目、字体页与成员角色正常
  渲染。`get-builtin-templates` 仍 404，属模板配置切片。
- 提交：未提交（等用户明确要求）。

### 7.118 本轮（2026-11-26，第一百一十七批：backend-rust M20 内置模板）

- 口径不变：只改 `backend-rust/` 与进度文档，不接部署、不改
  `backend/`/`common/`/`docker/`/`scripts/ci`。
- `get-builtin-templates`：`app.setup.templates` 把
  `backend/resources/app/onboarding.edn` 读成模板表，
  `app.rpc.commands.management` 只投影 `id`/`name`。Rust 用
  `include_str!` 读同一文件（只读引用），列表不会与 Clojure 版本漂移。
- 解析器：严格 EDN 子集，只接受该文件使用的 vector-of-maps、关键字键与
  字符串值；缺字段、非字符串值、尾随数据都报错。解析失败让 `server`
  启动失败，不静默降级成空列表。
- 命令注册为默认鉴权；应答是 `[{"~:id" … "~:name" …}]`，不暴露
  `file-uri`。
- 测试：解析器 4 条（真实文件、id 唯一、缺字段、畸形输入）+ 路由 1 条
  （15 条模板、只回 id/name、未登录 401）；rpc 35 条通过；workspace 489
  passed + 29 ignored；fmt/clippy/build/doc 均退出 0。
- 真机验证：Chrome 登录后仪表盘模板列表正常显示，RPC 请求无 404；剩余
  404 只是 `/images/thumbnails/template-*.jpg` 静态缩略图。
- 提交：未提交（等用户明确要求）。

---

### 7.119 本轮（2026-11-26，第一百一十八批：backend-rust M21 项目写操作）

- 口径不变：只改 `backend-rust/` 与进度文档，不接部署、不改
  `backend/`/`common/`/`docker/`/`scripts/ci`。
- 五个命令：`create-project`、`update-project-pin`、`rename-project`、
  `delete-project`、`get-project-files`。权限合并 `team_profile_rel` 与
  `project_profile_rel`，owner/admin/can-edit 任一可写；拒绝统一回
  `not-found/object-not-found`，不泄露对象是否存在。
- 写路径：创建项目在事务内写项目、owner 关系与 pin 行；改名先锁行；
  删除默认项目回 `validation/non-deletable-project` 并回滚，非默认项目写
  未来 `deleted_at` 并同事务入队 `delete-object`（queue
  `<tenant>:default`、priority 100、最多 3 次重试）。`config` 新增
  `deletion-delay`，服务默认 7 天。
- 读路径：`get-project-files` 按 `modified_at DESC` 回 id、项目、团队、
  文件名、revn/vern、共享标志、缩略图与时间戳。
- 测试：rpc 12 条 oneshot；pg 1 条 live 往返覆盖权限、创建、pin、改名、
  默认项目删除回滚、非默认项目删除与任务 Transit props。live 清理先删
  文件与项目，再删 team 与 profile，因为 `0115`/`0116` 把外键改成不带
  级联的 `DEFERRABLE`。workspace 501 passed + 30 ignored；
  fmt/clippy/build/doc 均退出 0。
- 真机验证：Chrome 登录后 `/dashboard/recent` 完成新建、内联重命名、
  置顶、删除；`/dashboard/files` 正常读取项目文件；RPC 无 4xx/5xx。
- 提交：未提交（等用户明确要求）。

---

### 7.120 本轮（2026-11-26，第一百一十九批：backend-rust M22 文件元数据写操作）

- 口径不变：只改 `backend-rust/` 与进度文档，不接部署、不改
  `backend/`/`common/`/`docker/`/`scripts/ci`。
- 五个命令：`rename-file`、`delete-file`、`move-files`、`get-file-info`
  与 `get-all-projects`（文件菜单的移动目标）。文件权限按
  `file_profile_rel`、`team_profile_rel`、`project_profile_rel` 三表
  并集，owner/admin/can-edit 任一可写；拒绝统一回
  `not-found/object-not-found`。
- 写路径：`rename-file` 只改 live 行，名字按 UTF-16 计
  `1..=250` 且不 trim；`delete-file` 写未来 `deleted_at`、删
  `file_library_rel` 并在同事务入队 `delete-object`；`move-files`
  重指 `file.project_id`、清失效库关系，目标项目 `modified_at` 最晚、
  源项目依次加 10ms。跨团队移动暂回
  `restriction/cross-team-move-unsupported`，等团队与文件 feature
  兼容表移植。
- 读路径：`get-file-info` 公开，只回 `{id, deleted-at}`，缺失或已逻辑
  删除的文件回 `not-found/object-not-found`；`get-all-projects` 按
  `sql:all-projects` 回可编辑的 live 项目，带 `team-name` 与
  `is-default-team`。
- 暂不承接：`create-file`、`duplicate-file`、`get-file-summary` 与
  `set-file-shared` 的取消发布路径，因为它们要解码或改写 Fressian
  `file.data`。删除也不发 Clojure 的 `:file-deleted` msgbus。
- 测试：rpc 14 条 oneshot；pg 1 条 live 往返覆盖三表权限、改名、
  同团队移动与项目时间、库关系保留、删除写未来时间/清库关系/任务
  Transit props、删除后探针不可见与清理。workspace 515 passed +
  31 ignored；fmt/clippy/build/doc 均退出 0。
- 真机验证：Rust `:6061` + Next `:3450`，Chrome 在
  `/dashboard/files` 完成重命名、移动到同团队另一项目、删除；
  `get-all-projects` 让移动菜单出现，RPC 只有缩略图
  `get-file-data-for-thumbnail` 的预期 404。
- 提交：未提交（等用户明确要求）。

---

### 7.121 本轮（2026-11-27，第一百二十批：backend-rust M23 团队回收站）

- 口径不变：只改 `backend-rust/` 与进度文档，不接部署、不改
  `backend/`/`common/`/`docker/`/`scripts/ci`。
- 三个命令：`get-team-deleted-files`、`permanently-delete-team-files`
  与 `restore-deleted-team-files`。列表要团队读权限；两条写命令要团队
  编辑权限，拒绝统一回 `not-found/object-not-found`。
- 列表路径：按 `sql:team-deleted-files` 取本团队中项目或文件
  `deleted_at > now` 的行，左连同 revn 的缩略图，按项目分区生成
  `row_num`，整体按 `modified_at` 倒序；回 `will-be-deleted-at`、
  `thumbnail-id` 与 `team-id`。
- 立即删除：只取本团队 live 团队下的文件，逐个写
  `deleted_at = request-at` 并在同一事务入队 `delete-object`；SSE 每个
  处理行发 `progress`，最后 `end` 回文件 id set，`total` 用候选行数。
- 恢复：只恢复本团队可解析的文件，同一事务清 `file.deleted_at` 与
  `has_media_trimmed`、五张子表（media object/change/data/thumbnail/
  tagged object thumbnail）的删除标记与相关项目的 `deleted_at`；进度
  总数按请求 id 数，`end` 回实际恢复集。
- 已知偏差：权限与参数错误走普通 transit HTTP 错误，不走 SSE `error`
  帧；SSE 帧在事务提交后一次组好，浏览器效果与 Clojure 相同，但服务端
  不会边处理边推送。审计日志与 `:file-deleted` msgbus 仍留待总线接线。
- 测试：rpc 19 条 oneshot（新增 5 条）；pg 1 条 live 回收站往返
  （列表 → 立即删 → 任务 → 恢复 → 子表与项目清理/还原）；workspace
  521 passed + 32 ignored；fmt/clippy/build/doc 均退出 0。
- 真机验证：Rust `:6061` + Next `:3450`，Chrome 在
  `/dashboard/deleted` 完成删除、恢复、再删除与永久删除，两条 SSE 均
  200；RPC 只有缩略图 `get-file-data-for-thumbnail` 的预期 404。
- 提交：未提交（等用户明确要求）。

---

### 7.122 本轮（2026-11-27，第一百二十一批：backend-rust M24 文件搜索）

- 口径不变：只改 `backend-rust/` 与进度文档，不接部署、不改
  `backend/`/`common/`/`docker/`/`scripts/ci`。
- 命令：`search-files`（POST，Penpot 的路由只把 `get-*` 当 GET）。
  要团队读权限；按 `sql:search-files` 在团队关系与项目关系里取
  owner/admin/can-edit 的项目，只在 live 文件的 `name` 上做
  `ILIKE '%term%'`，大小写不敏感，按创建时间升序。
- 返回：`id`、`revn`、`project-id`、`created-at`、`modified-at`、
  `name`、`is-shared` 与 `thumbnail-id`；缩略图按
  `(file_id, revn)` 左连，保持 Clojure 不过滤缩略图删除标记。
- 参数：`team-id` 必填；`search-term` 可选，按 UTF-16 计长
  `<=250`。缺词时仍先查团队读权限再回 204；越权团队回
  `not-found/object-not-found`。
- 已知偏差：搜索走 `ILIKE` 全表匹配，没有新增 trigram 或专用索引，
  与当前 Clojure SQL 一致；文件缩略图仍由未承接的
  `get-file-data-for-thumbnail` 提供。
- 测试：rpc dashboard 15 条（新增 4 条：正常行、缺词 204、越权
  含缺词 404、超 250 回 400）；pg dashboard live 1 条，新增只读团队
  成员加单项目编辑权夹具，验证同团队不可编辑项目不进入结果；
  workspace 525 passed + 32 ignored；fmt/clippy/build/doc 均退出 0。
- 真机验证：Rust `:6061` + Next `:3450`，Chrome 登录后
  `/dashboard/search?team-id=…&search-term=M24` 显示
  `M24 Search Fixture`，`search-files` 200；RPC 只有缩略图
  `get-file-data-for-thumbnail` 的预期 404。
- 提交：未提交（等用户明确要求）。

---

### 7.123 本轮（2026-11-27，第一百二十二批：backend-rust M25 设置页资料写操作）

- 口径不变：只改 `backend-rust/` 与进度文档，不接部署、不改
  `backend/`/`common/`/`docker/`/`scripts/ci`。
- 命令：`update-profile`、`update-profile-password`、
  `update-profile-notifications`、`update-profile-props`。四条都要求
  登录，命令层保留参数与 props 校验，PG 适配器在一个事务里做行锁、
  更新与会话清理。
- `update-profile`：锁 live profile 后改 `fullname`/`lang`/`theme`。
  `fullname` 按 `::sm/word-string` 校验（不空白、UTF-16 ≤250）再 trim；
  `lang`/`theme` 缺省时保留原值，空串按原样写入。响应去掉密码哈希与
  nil 字段。
- `update-profile-password`：先锁行，再验旧密码（`"!"` 哨兵账号跳过），
  然后按 Passay 口径验强度（ASCII 大小写、数字、标点，长度 ≥8）与
  「邮箱当密码」；改哈希后删除该 profile 的其它 `http_session_v2` 行。
  当前会话靠新增的 `Identity.auth_session_id` 保留；access token 调用
  没有该值，不删会话。
- `update-profile-notifications`：三键闭集枚举，整体替换
  `props.notifications`，同样检查体积。
- `update-profile-props`：闭集 `schema:props-writeable`，枚举与嵌套 map
  归一化后合并进已有 props，系统键与命名空间键不可写；按 verbose
  transit 的 UTF-8 字节计体积，默认 2 MiB，新增
  `PENPOT_PROFILE_PROPS_MAX_SIZE` 配置键（已从 `PENDING_KEYS` 移到
  `KNOWN_KEYS`）。
- 已知偏差：`password-changed` 邮件未发（`mailer` 缺模板工厂）；
  命令未接 `:auth/global` 限流；`update-profile` 不生成 nitrate 订阅
  字段；`update-profile-photo`（multipart）未承接；
  `update-profile-props` 与 Clojure 一样返回过滤后的 props map。
- 测试：rpc profile 9 条；pg profile live 1 条；workspace 537 passed +
  33 ignored；fmt/clippy/build/doc/diff-check 均退出 0。
- 真机验证：Rust `:6061` + Next `:3450`，Chrome 用一次性账号登录后，
  `/settings/profile` 改名 200 且侧栏同步，`/settings/options` 保存
  es/light 200、WebGL 开关写 `renderer: wasm` 200，
  `/settings/notifications` 204 + toast，`/settings/password` 改密 204、
  旧密码错回 `validation/old-password-not-match` 400；仅既有静态资源
  404。夹具账号与临时脚本验后已删。
- 提交：未提交（等用户明确要求）。

### 7.124 本轮（2026-11-27，第一百二十三批：backend-rust M26 访问令牌与 MCP key）

- 口径不变：只改 `backend-rust/` 与进度文档，不接部署、不改
  `backend/`/`common/`/`docker/`/`scripts/ci`。
- 命令：`get-access-tokens`、`create-access-token`、
  `delete-access-token`。三条都要求登录；集成页此前会因三条命令 404
  无法加载。
- `get-access-tokens`：按 `expires_at ASC, created_at ASC` 返回当前
  profile 的行，去掉 `perms`；普通令牌去掉 `token`，`type = "mcp"`
  的行保留明文令牌，供页面拼服务器 URL。
- `create-access-token`：`name` 按 1–250 个 UTF-16 单元校验；可选
  `expiration` 从前端字符串（如 `720h`）经 `config::parse_duration`
  解析；可选 `type` 原样入库。命令生成 UUID 与无头 JWE，claims 为
  `iss`/`uid`/`iat`/`tid`；普通令牌 issuer 为 `access-token`，MCP 为
  `urn:penpot:mcp-token`。PG 在一个事务里插入空 `perms` 行；若是 MCP，
  再删同 profile 的其它 MCP 行。
- `delete-access-token`：按 `(id, profile_id)` 删除，缺失行也算成功，
  回 204。
- 会话包：`SessionClaims` 新增可选 `tid`；`TokenCodec` 增加不写也不
  要求 `kid`/`ver` 的访问令牌模式，`TokenResolver` 的 `Token` 分支
  改用它，并按 Clojure 的无头格式解码（单测覆盖）。cookie/Bearer 仍
  要求 `kid=1/ver=1`。
- 接线：`server` 注册三条命令并列入启动清单；`PENPOT_FLAGS` 含
  `access-tokens` 时，`Authorization: Token` 走
  `PgAccessTokenStore` 读取 profile/perms/expires_at。
- 已知偏差：`quotes-access-tokens-per-profile` 未接（默认上限本身是
  `Integer/MAX_VALUE`，与其它 Rust 切片一致）；弃用的
  `get-current-mcp-token` 不承接；MCP 令牌 issuer 不同，正常
  access-token resolver 不接受；遥测与 broadcast channel 不发送。
- 测试：rpc access token 7 条（列表隐藏规则、创建与过期、无过期、
  MCP 替换、五类 400、按 profile 删除、未登录 401）；session 新增
  无头访问令牌与 `tid` 往返 1 条；rpc auth 新增无头令牌解析 1 条；
  pg access token live 1 条。workspace 546 passed + 34 ignored；
  fmt/clippy/build/doc/diff-check 均退出 0。
- 真机验证：Rust `:6061` + Next `:3451`（`:3450` 被既有进程占用），
  Chrome 用一次性账号登录。`/settings/integrations` 个人令牌创建
  200、列表显示 `December 27, 2026` 过期并删除 204；MCP key 生成与
  重生成各 200，始终只有一行且服务器 URL 随令牌变化；删除 MCP 后
  URL 消失并恢复生成入口。API 请求无 4xx/5xx；一次性账号与临时脚本
  验后已删。
- 提交：未提交（等用户明确要求）。

### 7.125 本轮（2026-11-27，第一百二十四批：backend-rust M27 团队 webhook 设置）

- 口径不变：只改 `backend-rust/` 与进度文档，不接部署、不改
  `backend/`/`common/`/`docker/`/`scripts/ci`。
- 命令：`get-webhooks`、`create-webhook`、`update-webhook`、
  `delete-webhook`。`/dashboard/webhooks` 此前因四条命令 404 无法加载。
- `get-webhooks`：任一团队成员可读；按 `uri` 排序，返回
  `id`/`uri`/`mtype`/`is-active`/`error-code`/`error-count`/
  `profile-id`；`uri` 写成 Transit URI 值，前端 `uri` handler 还原
  字符串。
- `create-webhook`：owner/admin/editor/`can-edit` 可写；每队上限 8 条，
  先查配额再发 HEAD；`mtype` 只接受 `application/json` 与
  `application/transit+json`；`is-active` 不在 Clojure 的 schema 里
  但会入库，故 Rust schema 保持开放。
- `update-webhook`：先读 hook 再按所属队伍校验；URI 未变时跳过 HEAD；
  清空 `error_code` 并把 `error_count` 置 0，不改 `updated_at`。
- `delete-webhook`：按 hook 所属队伍校验后删除，回 204。
- HEAD：3 秒超时、无 body；200/204 通过；其它状态
  `webhook-validation` hint `unexpected-status:<n>`；非法 URI/超时/
  连接/TLS/SSRF 分别映射 `invalid-uri`/`timeout`/`connection-error`/
  `ssl-validation-error`/`blocked-request:<hint>`，未分类失败回
  `internal/webhook-validation`。传输类错误额外带 `webhook-uri`。
- 包：`rpc` 新增 `ParamKind::Uri`；命令与 trait 在
  `crates/rpc/src/commands/webhooks.rs`，PG 实现在
  `crates/pg/src/webhook_store.rs`；权限复用
  `ProjectStore::team_permissions`。
- 接线：`server` 注册四条命令并列入启动清单；真实通道用
  `ReqwestTransport` + `SsrfPolicy::from_config`。
- 已知偏差：读取权限未接组织 owner 回退（与 M19–M24 一致）；变更
  不发 broadcast；HEAD 不设 User-Agent；`quotes` 与遥测不接。
- 测试：rpc 路由 16 条（列表列、viewer 可读、非成员 404、创建权限、
  配额先于 HEAD、状态与传输 hint、更新同 URI 跳过、换 URI 探测、
  清错误、viewer 拒绝、删除 204、未登录 401）、命令内 3 条（HEAD
  方法/超时、状态 hint、失败映射）；pg live 1 条（计数、排序、读写、
  删除与清理）。workspace 565 passed + 35 ignored；fmt/clippy/build/
  doc/diff-check 均退出 0。
- 提交：未提交（等用户明确要求）。

### 7.126 本轮（2026-11-27，第一百二十五批：backend-rust M28 团队、成员与邀请管理）

- 口径不变：只改 `backend-rust/` 与进度文档，不接部署、不改
  `backend/`/`common/`/`docker/`/`scripts/ci`。
- 命令：`get-team-info`、`get-team-users`、`get-team-invitations`、
  `create-team`、`update-team`、`delete-team`、
  `update-team-member-role`、`delete-team-member`、`leave-team`、
  `update-team-invitation-role`、`delete-team-invitation`。
  `/dashboard/members`、`/dashboard/invitations` 与
  `/dashboard/settings` 的读写路径由此接上。
- `get-team-info`：公开命令，只读 `:id`，回 `id`/`is-default`/
  `features`；只有 `file-id` 时按 Clojure 的 `db/get*` 语义回 204。
  两个 id 都没有时回 `params-validation`。
- `get-team-users`：支持 `team-id` 或 `file-id`，先验团队读权限；
  非成员与不存在的文件都回 `not-found/object-not-found`。查询取团队、
  项目与文件三张关系表的并集。
- `get-team-invitations`：成员可读，按 `valid_until` 倒序、`created_at`
  倒序；`expired` 由服务端时钟与 `valid_until` 比较得出。
- `create-team`：一个事务写团队、owner 关系、默认 `Drafts` 项目与项目
  owner 关系，回团队行加 `default-project-id`。团队名去空白，长度按
  UTF-16 计 1–250，拒绝 `.`/`:`/`/`。
- `update-team`：要 `can-edit`；权限失败回 204 的读口径是
  `not-found/object-not-found`。
- `delete-team`：只允许 owner，默认团队回 `non-deletable-team`；
  软删 `deleted_at` 与 `delete-object` 任务同事务。
- 成员写：`update-team-member-role` 要求 owner/admin，目标 owner 不可改，
  admin 不可提升 owner；提升 owner 时同事务降级当前 owner。
  `delete-team-member` 拒绝删自己和 admin 删 owner；
  `leave-team` 在只剩一人时回 `no-enough-members-for-leave`，
  owner 不带 `reassign-to` 回 `owner-cant-leave-team`，
  非 owner 的 `reassign-to` 按 Clojure 忽略。
- 邀请写：`update-team-invitation-role` 与
  `delete-team-invitation` 要求 admin；admin 不可把邀请提升 owner；
  邮箱先去空白再转小写，与 `profile/clean-email` 一致。
- 包：命令与 trait 在 `crates/rpc/src/commands/teams.rs`，PG 实现在
  `crates/pg/src/team.rs`；`server` 注册十一条命令并列入启动清单。
- 已知偏差：邀请创建、邀请 token 与邮件模板、团队照片（multipart）、
  组织/Nitrate 分支、配额、broadcast 与审计事件未接；`create-team`
  直接存前端送来的 features，尚未按构建 flag 过滤。
- 测试：rpc 路由 18 条（公开 info、缺参、file-id 分支、成员读权限、
  邀请过期、创建/改名/删除、默认团队保护、角色与移出、owner 转移、
  邮箱清洗、未登录 401）；pg live 1 条（创建四表、`Drafts`、文件解析、
  邀请过期、改角色、改名、owner 转移、默认团队拒删、软删与任务入队、
  清理）。workspace 583 passed + 36 ignored；fmt/clippy/build/doc/
  diff-check 均退出 0；live PG `teams_live` 1 条通过。
- 提交：未提交（等用户明确要求）。

### 7.127 本轮（2026-11-27，第一百二十六批：backend-rust M29 团队邀请创建与邀请邮件）

- 口径不变：只改 `backend-rust/` 与进度文档，不接部署、不改
  `backend/`/`common/`/`docker/`/`scripts/ci`。
- 命令：`create-team-invitations` 与 `get-team-invitation-token`。
  `/dashboard/members` 的邀请弹窗与邀请列表「复制链接」由此接上；M28
  记录的「邀请创建/token/邮件未接」偏差在本片补齐。
- 参数：`create-team-invitations` 兼容 `emails + role` 与
  `invitations: [{email, role}]` 两种形态，二者互斥，缺一即
  `params-validation`。仅 owner/admin 可写（否则
  `insufficient-permissions`）；admin 不能邀请 owner
  （`cant-promote-to-owner`）；单请求上限 25
  （`max-invitations-by-request`），`emails` 形态先按 `clean-email`
  去重再计数，与 Clojure 的 `(into #{} (map clean-email emails))` 一致；
  `invitations` 向量是开放值，逐条邮箱再按 `is_email` 查形状（Clojure
  由 `::sm/email` 负责）。
- 过滤：已有成员跳过，重复地址只留第一条；邀请者与被邀请者的
  `is_muted` 都回 `validation/member-is-muted`；`global_complaint_report`
  命中 bounce/complaint 分别回 `restriction/email-has-permanent-bounces`
  与 `restriction/email-has-complaints`。全部检查在写第一行之前完成，
  被拒地址不留下半批数据。
- 存储：`upsert-team-invitation` 冲突时保留原 `created_by`，刷新
  `role`/`valid_until`/`updated_at`；5 分钟内重复请求只刷新不重发
  （`sql:check-recent-invitation`）；邀请行与 `sendmail` 任务同事务提交，
  任务优先级 200、最多重试 4 次、队列 `<tenant>:default`。
- 令牌：新增 `Token::encode_claims`，接受任意 claims map（缺 `iat` 自动
  补）。邀请令牌 `iss=team-invitation`、7 天有效，`profile-id` 取邀请行
  的 `created_by`（`get-team-invitation-token` 同样取行内创建者）；邮件
  `extra-data` 另附 30 天 `profile-identity` 令牌。两者都经
  `without_header()` 签发，不带 `kid`/`ver`，与 `app.tokens/generate`
  一致，鉴权解析器也不会把它们当会话。
- 邮件：新增 `crates/mailer/src/template.rs`，编译期内嵌
  `invite-to-team/{en.subj,en.txt,en.html}` 与 footer，实现最小 Selmer
  子集：变量、`abbreviate:N`、单层/多行 `{% if %}` 与 `include`；HTML
  转义变量，文本与主题不转义。`props.notifications.email-invites = :none`
  时只建邀请行、不发信；无 profile 或 props 不可解析时按允许处理。
- 包：命令与 trait 在 `crates/rpc/src/commands/invitations.rs`，PG 实现
  在 `crates/pg/src/invitation.rs`，模板在 `crates/mailer/`；`server`
  注册两条命令并列入启动清单，`main.rs` 顺手拆出 `serve` 与
  `register_invitation_commands` 两个助手以便过行数门禁。
- 已知偏差：组织/Nitrate 分支、团队访问请求自动入队、`quotes` 配额、
  审计/broadcast、`create-team-with-invitations`、邮箱域黑名单与
  `allow-send-emails?` 的按 profile 统计阈值未接；邮箱验证关闭时
  「已有 profile 直接入队」的捷径未接；批量不是单事务（逐行提交，失败
  会留下前面的行）；`invitations` 向量里的重复地址折叠成一行，Clojure
  会写两次并回两个 token。
- 测试：rpc 路由 18 条（未登录、非管理员、admin 邀 owner、两种参数
  互斥、缺参、26 个去重后仍超限、重复邮件不越限、被邀请者静音、邀请者
  静音、bounce 中止整批、跳过成员、逐邮件角色、opt-out 只建行、
  邮件任务形态、向量里邮箱形状非法、token 命令权限/签发/缺行 404/
  未登录）；命令内 2 条；mailer 模板 5 条；session 2 条
  （`encode_claims` 补 `iat`、保留显式 `iat`）；pg 单测 3 条；pg live
  1 条（建团队与 profile、权限与团队读、opt-out 属性、两次 upsert 只发
  一封、角色与创建者、bounce 报告、清理）。workspace 613 passed +
  37 ignored；fmt/clippy/build/doc/
  diff-check 均退出 0；live PG `invitations_live` 与回归 `teams_live`
  各 1 条通过。
- 提交：未提交（等用户明确要求）。

### 7.128 本轮（2026-11-27，第一百二十七批：backend-rust M30 团队邀请接受）

- 口径不变：只改 `backend-rust/` 与进度文档，不接部署、不改
  `backend/`/`common/`/`docker/`/`scripts/ci`。
- 命令：公开 `verify-token`。邀请邮件与「复制链接」生成的 token 都从
  `/auth/verify-token?token=...` 进入，前端据此走登录、注册或接受后
  到最近文件页。
- 解码：新增 `Token::decode_claims`，解无头 JWE 后直接返回 Transit
  值，不套 session claims 的字段检查；邀请 token 的关键字 `iss`、
  `team-id`、`role` 等可原样读取。错误密钥与篡改仍在 JWE 层拒绝，
  单测覆盖关键字 issuer、未知 claim 往返与异密钥拒绝。
- 校验：`token` 必填且最多 5000 个字符；`exp < now` 回
  `validation/invalid-token` 加 `reason=token-expired`。只接受
  `iss=team-invitation`；其它 issuer 回 `invalid-token`，带
  `organization-id` 的 token 回 `invalid-invitation-token`。
- 匿名分支：要求同团队、同清洗后邮箱的邀请行仍有效，回
  `state=pending`、原始邀请 token 与 `iss=team-invitation`；token 有
  `member-id` 时 `redirect-to=auth-login`，否则
  `auth-register`。
- 登录分支：读取当前 profile，按 token 的 `member-id` 或清洗后的
  `member-email` 匹配；不符回 `invalid-token` 加
  `reason=email-mismatch`，不写任何行；被封锁 profile 回
  `restriction/profile-blocked`。成功后回原始 claims 加
  `state=created`，`profile-id` 取邀请行 `created_by`（兼容旧 token），
  `member-id` 取当前 profile。
- 存储：`PgVerifyTokenStore` 先读 profile 与有效邀请行；接受事务再用
  `FOR UPDATE` 锁行并复查 `valid_until`，按行内角色写
  `team_profile_rel`，冲突时 `DO NOTHING` 不改已有角色；inactive
  profile 置 active；删除邀请与同成员的同队 `team_access_request`；
  全部提交后才回成功。
- 包：命令与 trait 在 `crates/rpc/src/commands/verify_token.rs`，PG
  实现在 `crates/pg/src/verify_token.rs`；`server` 注册公开命令并列入
  启动清单。
- 已知偏差：`verify-email`、`change-email` 与 `auth` issuer 属注册
  流程，本片不接；组织/Nitrate 邀请明确回
  `invalid-invitation-token`；`quotes` 配额、审计事件、broadcast 与
  admin-console 成员探针不接。邀请行在预读后、接受事务内再次校验并
  加锁，代价是多一次查询，换来并发消费的一致性。
- 测试：rpc 路由 13 条（缺 token、超长 token、过期、异密钥、错误
  issuer、组织 token、匿名注册/登录重定向、无有效邀请、成功接受、
  邮箱不符、profile 封锁、member-id 命中改名 profile）；session
  新增 3 条 `decode_claims`；pg live 2 条（成功接受后成员标志、
  profile 激活、邀请与访问请求删除、二次消费为空，以及过期邀请不可
  预读或接受）。workspace 629 passed + 39 ignored；
  fmt/clippy/build/doc/diff-check 全绿；live PG
  `verify_token_live` 2 条通过。
- 提交：未提交（等用户明确要求）。

### 7.129 本轮（2026-11-27，第一百二十八批：backend-rust M31 注册与邮箱验证闭环）

- 目标：接上注册页与验证邮件之间缺失的两条命令
  `prepare-register-profile`、`register-profile`，并把 `verify-token`
  的 `:verify-email` issuer 补齐；完成「注册 → 邮件 → 点链接 → 进
  应用」的闭环。
- 准备阶段：`prepare-register-profile` 要求
  `login-with-password` flag；没有邀请时必须开 `registration`，带
  有效邀请时允许注册关闭；邀请 token 用无头 JWE 解码并校验
  `iss=team-invitation`、`team-id` 与 `member-email`，邮箱不一致回
  `restriction/email-does-not-match-invitation`。邮箱域先查黑名单
  （含子域）再查白名单；邮箱不得等于密码；密码走 M25 的强度规则。
  `global_complaint_report` 的 bounce/complaint 命中分别回
  `email-has-permanent-bounces`/`email-has-complaints`。active profile
  在准备阶段就回 `email-already-exists`，且 `prepared-register` JWE
  刻意不写已有 profile 的 `profile-id`。
- 寄存阶段：`register-profile` 解 7 天
  `iss=prepared-register` 的 claims，读取 `email/fullname/password/
  props/invitation-token`；`utm_*`/`mtm_*` 参数统一转为
  `:penpot/utm-*`/`:penpot/mtm-*` props，`release-notes-viewed` 等
  默认 props 与 Clojure 的 `create-profile` 一致。PG 事务先
  `FOR UPDATE` 锁有效邀请行，再插 `profile`、默认 `Default` 团队、
  团队 owner 关系、`Drafts` 项目与项目 owner 关系，回填
  `default_team_id`/`default_project_id`，并在同一事务里入队
  `sendmail`。默认团队 features 由 `config::enabled_features` 从
  flags 派生，映射表与 `common/src/app/common/features.cljc` 做源码
  对齐测试。
- 三种结果：新 profile 且邮箱验证开启时保持 inactive，发 72 小时
  `verify-email` JWE（邀请 token 嵌在 claims 内）与 30 天
  `profile-identity` 的 `extra-data`，只回 `{id,email}`；验证关闭
  或 claims 声明已激活时直接激活、建 `http_session_v2`、回完整
  profile 与 cookie。新 profile 带匹配邀请且已激活时，重签邀请
  token 并写入新 `member-id`，回 `{id,email,invitation-token}`。
  已有 profile 走重复注册分支：blocked 只回 `{id,email}`；验证关闭
  回 `email-already-exists`；验证开启且距 `modified_at` 超过
  `email-verify-threshold`（默认 15 分钟）时，同事务刷新
  `modified_at` 并入队重发邮件。该分支从不创建 session。
- 验证阶段：`verify-token` 新增 `:verify-email` issuer。PG 事务锁
  profile 行；inactive 时邮箱不符回 `validation/invalid-token`，否则
  置 active；已 active 的 profile 允许旧链接继续登录（与 Clojure 的
  `process-token :verify-email` 一致）。命令随后建 session、写 cookie、
  返回原始 claims 加 `profile`，`invitation-token` 原样透传，供前端
  接着完成团队邀请。
- 登录补充：`login-with-password` 现在解析可选的
  `invitation-token`；当邀请里的 `member-id` 等于当前 profile 时，
  响应只回 `{invitation-token}`（同时照常建 session），让前端跳到
  `auth-verify-token`，不匹配时照常回 profile。
- 配置：`email-verify-threshold`（默认 `15m`）、
  `registration-domain-whitelist`（集合）、`email-domain-blacklist`
  与 `email-domain-whitelist`（文件路径）进入已实现键表；`server`
  在 `email-blacklist`/`email-whitelist` flag 打开时读取域列表文件，
  读失败只警告并忽略。
- 包：命令与 trait 在 `crates/rpc/src/commands/registration.rs`；
  邀请解码、邮箱验证与 `VerifyTokenStore` 的 PG 实现在
  `crates/pg/src/registration.rs` 与 `crates/pg/src/verify_token.rs`；
  注册邮件模板在 `crates/mailer/src/template.rs`；`server` 注册两条
  公开命令并把 `PgSessionCreator` 传给 `verify-token`。
- 已知偏差：`change-email` 与 `auth` issuer 不接；`climit` 的
  `:auth/global` 并发限制、profile 级 bounce/complaint 阈值与静音
  判断、审计事件、broadcast 与 UTM 审计元数据不接；注册邀请
  行不消费，留给后续 `verify-token` 接受；重复邀请注册只重发普通
  验证邮件，不带邀请 token。
- 测试：rpc 注册 16 条（基础注册与邮件 token、验证关闭、邀请注册
  与 member-id 重签、邀请邮箱不符、inactive 邀请邮件透传、阈值内
  不重发、阈值外重发、blocked、active 不可准备、验证关闭时 inactive
  已占用、注册关闭需邀请、黑白名单、bounce、邮箱作密码、登录邀请
  透传与不匹配）；`verify_token` 新增 5 条 verify-email 与 1 条
  未接 issuer；config 新增 features 与配置键源码对齐；mailer
  新增 2 条注册模板；pg live 1 条覆盖 profile、默认团队/Drafts、
  task、重发与激活。workspace 计数与门禁见提交前记录。
- 提交：未提交（等用户明确要求）。

### 7.130 本轮（2026-11-27，第一百二十九批：backend-rust M32 密码恢复闭环）

- 目标：接上前端已有的「忘记密码 → 收邮件 → 设新密码 → 回登录」
  流程，命令为 `request-profile-recovery` 与 `recover-profile`；同时
  补上设置页改密的 `password-changed` 邮件。
- 请求阶段：`request-profile-recovery` 清洗邮箱后读 profile 与两组报告。
  未注册、`is_muted`、全局 bounce/complaint、profile 级
  `profile_complaint_report` 达到 `profile-bounce-threshold`（默认 10）
  或 `profile-complaint-threshold`（默认 2）、以及距 `modified_at`
  不超过 `email-verify-threshold` 的请求都静默回 204，不暴露账号
  是否存在。命中时同事务刷新 `modified_at` 并排队 `sendmail`；邮件
  带 15 分钟 `iss=password-recovery` 无头 JWE，`extra-data` 附 30 天
  `profile-identity` 令牌。
- 重置阶段：`recover-profile` 先按 Clojure 顺序调用 Passay 同口径的
  强度校验，再解令牌、检查过期与 `iss`，读取 `profile-id`。未知
  profile 静默回 204；命中时同一事务写新 `password`、置
  `is_active = true` 并排队 `password-changed` 邮件。重置不主动删除
  其它 `http_session_v2` 会话，与 Clojure 一致。
- 邮件：`password-recovery` 与 `password-changed` 两个模板编译期内嵌，
  Selmer 子集渲染沿用 M29 的实现；HTML 转义、页脚与重置链接都有
  golden 断言。设置页 `update-profile-password` 现在把模板渲染函数
  交给 PG 事务，在改哈希、清旧会话的同一条事务里入队通知，关闭了
  M25 的「改密邮件未发」偏差。
- 配置：`profile-complaint-max-age`、`profile-complaint-threshold`、
  `profile-bounce-max-age`、`profile-bounce-threshold` 从
  `PENDING_KEYS` 移入 `KNOWN_KEYS`，默认值分别为 `7d`、`2`、`7d`、
  `10`，与 `schema:config` 的源码表对齐测试通过。
- 包：命令与 trait 在 `crates/rpc/src/commands/recovery.rs`，PG 实现在
  `crates/pg/src/recovery.rs`；两条模板在 `crates/mailer/src/template.rs`；
  `server` 注册两条公开命令并列入启动清单。
- 已知偏差：Redis 登录锁定（`app.auth.login-lockout`）与审计事件未接；
  `recover-profile` 的 `clear-attempts!` 因此没有对应组件；恢复邮件
  仍受全局报告和 profile 级窗口阈值双重限制，profile 级实现只覆盖
  恢复路径，注册路径仍只看全局报告。
- 测试：rpc recovery 13 条（未知地址、muted、全局 bounce/complaint、
  profile 阈值、重发窗口、清洗邮箱后发信、15 分钟令牌、30 天
  identity、过期、错误 issuer、弱密码先于令牌、成功改密与通知、
  未知 profile、坏邮箱、超长 token）；mailer 新增 2 条模板；
  `profile` 测试补改密邮件断言；pg live 1 条覆盖候选报告计数、
  `modified_at`、两条 `sendmail` 任务与密码/active 写入；
  `profile_live` 补任务断言。workspace 计数与门禁见提交前记录。
- 提交：未提交（等用户明确要求）。

### 7.131 本轮（2026-11-30，第一百三十批：backend-rust M33 资料邮箱变更闭环）

- 目标：接上设置页的「修改邮箱」，命令为 `request-email-change`；
  邮件里的链接走公开 `verify-token` 的 `:change-email` issuer。M31 遗留的
  `change-email` issuer 到此收口。
- 无 SMTP：地址与当前不同时先按 `profile/get-profile-by-email` 口径查
  占用（含等待物理删除的行），冲突回 `email-already-exists`；命中后在
  行锁下直接改库并回 `{changed true}`。
- 有 SMTP：按 Clojure 顺序先查地址冲突，再查 profile 的 `is_muted` 与
  profile 级 bounce/complaint 窗口阈值，然后查新地址与当前地址的全局
  bounce/complaint 报告；任一命中回既有错误码。通过后排队 15 分钟
  `change-email` 无头 JWE（claims 带 `iss/exp/profile-id/email`）到当前
  地址，`extra-data` 附 30 天 `profile-identity` 令牌。
- 验证链接：`verify-token` 匿名接受 `:change-email`，不建 session；
  PG 锁 profile 行，地址已被任何 profile 占用（包括自己）回
  `email-already-exists`，否则写回并原样回 claims。
- 模板：`change-email` 三件套编译期内嵌，沿用 M29/M32 的 Selmer 子集；
  待确认地址、链接与 HTML 转义都有 golden 断言。`server` 注册命令并把
  `PgEmailChangeStore` 接上。
- 已知偏差：未知 profile 的链接回 `invalid-token`（Clojure 是无行更新）；
  审计事件未接；请求阶段的事务边界比 Clojure 细（候选读取、占用查询与
  入队各自一事务）。
- 测试：rpc email-change 10 条（无 SMTP 改址与冲突、SMTP 冲突/静音/
  profile 阈值/四个全局报告、15 分钟令牌、30 天 identity、收件人与
  正文、未登录与坏地址）；`verify-token` 新增 4 条 change-email；mailer
  新增 2 条模板；pg live 1 条（本机 PG 未起，待补跑）；workspace
  689 passed + 42 ignored，fmt/clippy/build/doc 全绿。
- 提交：未提交（等用户明确要求）。

### 7.132 本轮（2026-11-30，第一百三十一批：backend-rust M34 文件评论纵切）

- 目标：把 `app.rpc.commands.comments` 的命令组接到真实 PG，覆盖前端
  已调用的 `get-comment-threads`/`get-comment-thread`/`get-comments`/
  `get-profiles-for-file-comments`/`create-comment-thread`/
  `create-comment`/`update-comment`/`update-comment-thread`/
  `update-comment-thread-status`/`update-comment-thread-position`/
  `update-comment-thread-frame`/`delete-comment`/`delete-comment-thread`/
  `mark-all-threads-as-read`。
- 权限：沿用文件关系三表并集（`file_profile_rel`、`team_profile_rel`、
  `project_profile_rel`），任一关系行可读且可评论；`share-id` 可传但不
  授权，匿名分享链接与页面级过滤另立一片。
- 读：线程列表与单线程复用 `get-comment-threads-sql` 的 joined 行
  （owner 联表、file/page/team/project、首条评论、评论总数与未读数），
  `participants` 从 Transit JSONB 解码，`mentions` 为 `uuid[]`，position
  由 PG point 转成 tagged point；评论列表按 `created_at` 升序并带
  `file-id` 与作者字段；评论用户查询取该文件评论过的 profile 并并入
  当前 profile。
- 写：`create-comment-thread` 锁 file 行取 `comment_thread_seqn + 1`，
  同事务插线程、首条评论、作者已读状态并回写 seqn，返回 `comment-id`；
  `create-comment` 锁线程行，合并 participants/mentions、刷新
  `modified_at` 并标读；`update-comment` 只允许作者改内容并合并 mentions；
  删除按 `owner_id` 在 SQL 里原子过滤，非作者回 `validation/not-allowed`。
- 未接：mention/thread 评论邮件、配额（quotes）、审计与 webhook 事件；线程缓存
  `page-name` 存在 `file.data` 里，需要 Fressian，新线程写 `NULL`（旧行
  照原样读）。
- 测试：rpc 路由 11 条（成员校验、列表行与 position、单线程 404、
  评论列表按线程文件鉴权、评论用户、创建线程参数与 mentions、坏
  position 与超长内容、非作者改删、状态/位置/解决、创建评论、批量已读）；
  rpc 单元 3 条（position 数值与有限性、mention 集合）；pg live 1 条覆盖
  线程/评论/参与者/mentions/解决/移动/已读/删除（本机 PG 未起，待补跑）；
  workspace 703 passed + 43 ignored，fmt/clippy/build/doc 全绿。
- 提交：未提交（等用户明确要求）。

### 7.133 本轮（2026-11-30，第一百三十二批：backend-rust M35 文件打开只读纵切）

- 目标：让前端 workspace 的 `get-file` + `get-file-fragment` 两条命令走
  Rust 后端，第一次把 `file.data` / `file_data.data` 的二进制 blob 读进
  Rust。
- 新增 `crates/fdata`（只读）：解析六字节头 `version(i16)` +
  `uncompressed-length(i32)`；支持 v1 Transit JSON + LZ4 block、v3
  Transit JSON + zstd、v4 Fressian + zstd、v5 Fressian + LZ4 frame。
  离线缓存没有 LZ4 crate，所以自写最小 LZ4 block/frame 解码器；zstd 用
  workspace 新钉的 `zstd 0.13.3`。
- Fressian 子集：整数 packed 编码与 priority/struct 缓存、列表、字符串、
  bytes、UUID、instant、`clj/keyword`、`clj/symbol`、`clj/map`、
  `linked/map`、`clj/set`、`linked/set`、`clj/vector`/`clj/list`/
  `clj/seq`，以及 Penpot 的 `penpot/pointer-map/v1` 与
  `penpot/objects-map/v2`；128 层读取上限与集合元素上限防解压炸弹。
  只做读取，不实现 Fressian/blob 写入。
- `get-file`：登录必需；先查 `sql:file-permissions` 三表并集，任一行即
  可读，否则 404；再取 `sql:files-with-data` 的行，`db`/`legacy-db`
  两个后端解码 blob，`storage` 后端回 `restriction/
  file-data-storage-unsupported`；返回 id、features（去重字符串集合）、
  has-media-trimmed、comment-thread-seqn、name、revn、vern、
  modified-at、is-shared、project-id、created-at、data 与 permissions
  （membership，owner/admin 折叠成 can-edit，is-logged true）。
- `get-file-fragment`：登录必需，文件关系可读后按 `(file_id, id,
  type='fragment')` 取 fragment 并解码，返回 id/file-id/created-at/data；
  `share-id` 可传但不授权（分享链接另立一片）。
- 未接：`storage` 后端（需要把对象存储服务接进进程）、apply-migrations
  与团队/客户端 feature 交集、老客户端的 realize-pointers/realize-objects
  （前端声明了两个 fdata feature，Pointer/ObjectsMap 原样回传）、
  `get-file-etag` 条件缓存与 304、`get-view-only-bundle` 与匿名 share-link。
- 测试：`fdata` 17 条（四个版本、UUID/instant、keyword、pointer、
  objects-map、深度与大小上限、坏头/坏版本）；rpc 路由 5 条新增
  （未登录 401、解码后的 data 与权限、无关系/缺行 404、storage 限制、
  fragment 解码与越权 404）；rpc 单元 3 条（后端名闭集、storage 限制、
  缺/坏 blob）；pg live 1 条覆盖 db/legacy-db 选择与 fragment（`#[ignore]`，
  本机 PG 未起，待补跑）；backend-rust 728 passed + 44 ignored，`cargo
  clippy --workspace --all-targets --offline -- -D warnings` 与 fmt 通过。
- 提交：未提交（等用户明确要求）。

### 7.134 本轮（2026-11-30，第一百三十三批：backend-rust M36 storage 文件数据读取）

- 目标：补齐 M35 留下的 `storage` 数据后端，让 `get-file` 与
  `get-file-fragment` 能读 `file_data.metadata.storage-ref-id` 指向的
  `storage_object`。
- `rpc::commands::files` 新增 `FileBlobStore` 异步读取端口；
  `FileBundleRow` 与 `FileFragmentRow` 增加 `storage_ref_id`。
  `get-file` 与 `get-file-fragment` 把 backend、行内 data、storage 引用
  与可选 reader 一起交给 `decode_file_blob`。未配置 reader 仍回
  `restriction/file-data-storage-unsupported`；缺引用或非法 UUID 回
  `internal/file-data-storage-ref-missing`；读取失败回
  `internal/file-data-storage-read-failed`；读到的字节解码失败回
  `internal/file-data-corrupt`。
- `pg::PgFileStore` 的主文件与 fragment 查询都读
  `fd.metadata->>'storage-ref-id'`；`storage` 行的 `data` 保持 NULL，
  不把对象引用误当 blob。
- `server` 新增 `StorageFileBlobs` 适配器。启动时构造
  `Storage<PgStorageRepository>`，默认注册 `FsStore`；配置了 S3 时
  再挂 `S3Store`。`register_file_commands` 注入同一个
  `Arc<dyn FileBlobStore>`。
- 测试：rpc 文件路由 26 条，其中新增主文件与 fragment 经 fake reader
  解码的端到端用例；rpc 单元 4 条，补缺引用、非法引用与 reader 失败；
  pg live 用例新增主文件与 fragment 的 `backend='storage'`、`data
  NULL`、`metadata.storage-ref-id` 行并断言映射（`#[ignore]`，本机未设置
  `PENPOT_TEST_DATABASE_URL`，待补跑）；backend-rust 731 passed + 44
  ignored，fmt 与 clippy（all targets, `-D warnings`）通过。
- 提交：未提交（等用户明确要求）。

### 7.135 本轮（2026-11-30，第一百三十四批：backend-rust M37 文件 ETag 与 304）

- 目标：补齐 M35 留下的 `get-file` 条件缓存。Clojure 用最小文件行和
  权限生成弱 `ETag`，请求带匹配的 `If-None-Match` 时回 304；Rust 也
  要在不读取完整 blob 的前提下完成。
- `FileStore` 新增 `file_etag`，返回只含 `modified_at`、`revn`、`vern`
  的 `FileEtagRow`。`PgFileStore` 用独立轻量查询，`get-file` 命中
  304 时不取下一条完整 bundle。
- `rpc::commands::files` 新增 ETag 生成：源串只含声明字段，
  权限折成固定顺序的 `type/is-owner/is-admin/can-edit/can-read/
  is-logged`，再用 BLAKE2b-256 和 URL-safe base64 写成
  `W/"<digest>"`。`get-file` 先查权限和轻量行；匹配
  `If-None-Match` 时回空体 304 并带同一 `ETag`；未命中才读 blob
  解码。普通 200 也带 `ETag`。
- 迁移集合尚未移植，源串用固定
  `backend-rust-file-migrations-v1` 标记。切换 Clojure/Rust 后端后的
  第一次请求可能各回一次 200；通用 RPC COND 中间件仍未移植。
- 测试：rpc 文件路由 27 条，新增首请求取 `ETag`、携带
  `If-None-Match` 再请求回 304 且空体；rpc 单元 5 条，新增 ETag
  稳定性与版本/权限/修改时间变化；pg live 1 条补轻量 `ETag` 行断言
  （`#[ignore]`，本机未设置 `PENPOT_TEST_DATABASE_URL`，待补跑）；
  backend-rust 733 passed + 44 ignored，fmt 与 clippy（all targets,
  `-D warnings`）通过。
- 提交：未提交（等用户明确要求）。

### 7.136 本轮（2026-11-30，第一百三十五批：backend-rust M38 文件 feature 兼容检查）

- 目标：对齐 Clojure `get-file` 的团队、客户端与文件 feature 检查，
  在读取或解码文件 blob 前挡住不兼容的老客户端与未迁移团队。
- 配置表：`crates/config` 新增 frontend-only、backend-only、
  no-migration 三张分区表，以及从全局 feature 集和团队 features
  计算并集的 `team_enabled_from`/`team_enabled_features`；团队行的
  `ephimeral/` feature 会被过滤。三张分区表与
  `common/src/app/common/features.cljc` 做全量源码对齐，不只手写
  抽查。
- 读取路径：文件 bundle SQL 联表 `team` 并读取 `t.features`，
  `FileBundleRow` 增加 `team_features`。`get-file` 取得完整 bundle
  后、解码主 blob 前执行两组检查：先用团队启用集检查客户端声明，
  再检查文件缺少非 no-migration feature、components v1 或含未启用
  feature。错误码为 `feature-not-supported`、
  `file-feature-mismatch` 与 `file-in-components-v1`，带
  `feature` 与 Clojure 同口径的 hint。
- 接线：`server` 从当前 flags 派生全局 feature 集并注入
  `FileCommands`；测试夹具默认关闭全局 feature 集，新增显式注入
  入口，避免旧路由用例受默认集影响。
- 测试：config 单测 22 条 + CLJC 表对齐 8 条；rpc 文件路由 32 条，
  新增客户端缺 feature、客户端可省略 frontend/backend-only feature、
  文件缺迁移 feature、components v1 与文件含未启用 feature 五条；
  backend-rust 741 passed + 44 ignored；fmt 与 clippy（all targets,
  `-D warnings`）通过。
- 已知偏差：旧 feature 名称迁移与老客户端 pointer/objects-map
  realize 未接；`get-file-fragment` 不执行这组团队/文件兼容检查；
  匿名 share-link 仍未接。
- 提交：未提交（等用户明确要求）。

---

### 7.137 本轮（2026-11-30，第一百三十六批：backend-rust M39 只读查看器纵切）

- 目标：接上公开 `get-view-only-bundle`，让团队成员与匿名
  share-link 两种读路径拿到同一形状的信封。
- 命令与权限：参数为 `file-id`（必填）、`share-id`、`features`；
  新增独立 `ViewerStore`，先查文件成员关系，再按
  `(share-id, file-id)` 复合条件查分享链接，顺序同
  `get-file-permissions`。拿别的文件的 share id 回 `object-not-found`。
- 信封：`users`、`profiles`、`fonts`、`project`、`share-links`、
  `libraries`、`file`、`team`、`permissions` 九个顶层键。成员路径
  回完整成员、全部分享链接与完整链接库；分享链接路径只回当前
  链接，主文件页面按 `pages` 过滤，成员邮箱脱敏，顶层
  `permissions` 与 `team.permissions` 都带 `in-team`，链接库
  清空页面、只保留主文件实例引用到的组件。
- 指针与裁剪：分享链接路径先 realize 主文件与链接库的
  `pages-index`、`components` 顶层指针，再按 main instance 子树
  收集组件引用并递归跟随嵌套组件，最后裁掉未用组件。
- 接线：`PgFileStore` 同时实现 `ViewerStore`；SQL 覆盖项目、
  团队、成员、字体、分享链接、递归链接库与 fragment；`server`
  复用同一个 `PgFileStore` 与 blob store 注册 `ViewerCommands`。
  M38 的团队、客户端与文件 feature 检查在解码 blob 前执行。
- 测试：rpc 路由 5 条（匿名 404、成员完整信封九键、分享链接
  页面过滤/邮箱脱敏/单链接/链接库裁剪、跨文件 share id、
  feature 不匹配）；pg live 1 条 `#[ignore]` 覆盖成员与分享
  链接权限、跨文件拒绝、成员/字体/分享链接/链接库映射。
  backend-rust workspace 全绿，fmt 与 clippy（all targets,
  `-D warnings`）通过；本机 5433 未监听，live 用例只做编译校验。
- 已知偏差：objects-map 老形态未 realize；`get-file` 与
  `get-file-fragment` 未复用这组信封逻辑；分享链接路径的
  团队权限只读 `in-team`，不回组织级成员关系。
- 提交：未提交（等用户明确要求）。

---

### 7.138 本轮（2026-11-30，第一百三十七批：backend-rust M40 老客户端 fdata realize）

- 目标：补 `get-file` 对老客户端的 `fdata` 兼容步，并与 M39 查看器
  共用同一套走查。
- 新增 `commands/realize.rs`：`PointerLoader` trait、`client_claims`、
  `needs_realize`、`realize_pointers` 与 `realize_objects`。
  `realize_pointers` 先解顶层每个值，再解 `pages-index` 的每页，
  对齐 `app.features.fdata/process-pointers`；`realize_objects` 把每页
  `objects` 里的 `ObjectsMap` 展平成普通 map，对齐 `process-objects`。
- `get-file`：解码 blob 后按 Clojure 条件补两步——文件带
  `fdata/pointer-map` 且客户端没声明时解析指针；带 `fdata/objects-map`
  且客户端没声明时展平 objects-map。缺 fragment 回内部
  `fragment-not-found`。
- 查看器：M39 的 pointer realize 改用共享走查，删掉本地
  `resolve_pointer`，行为不变。
- 测试：realize 单测 7 条；rpc 文件路由新增指针解析/声明保留、
  objects-map 展平/声明保留 4 条；backend-rust workspace 全绿，
  fmt 与 clippy（all targets, `-D warnings`）通过。
- 已知偏差：Fressian 的 legacy `penpot/objects-map/v1`（打包字节）
  不展平；`get-file-fragment` 不做 realize。
- 提交：`98080fbbd0 :sparkles: Realize old-client file data in backend-rust`。

---

### 7.139 本轮（2026-11-30，第一百三十八批：backend-rust M41 主模块环境与会话探针）

- 目标：补齐主模块剩余的匿名探针与会话/单条读取命令，让前端外壳可以
  直接问部署形态、读 flags、登出、取单个项目和团队。
- 新增 `commands/environment.rs`：`get-environment-data` 回
  `deployment`（`saas`/`selfhost`）与 `flags`；`get-enabled-flags`
  回同一组旗帜。两者都只暴露 `audit-log`、`telemetry` 与当前配置的
  交集，并保持匿名可调用。
- `logout`：`profile-id` 与请求 profile 相等时删除当前
  `http_session_v2` 行并写清空 cookie；不相等时原样回 `{}` 且不动会话。
  匿名且不带 `profile-id` 时按 Clojure 的 `nil == nil` 行为仍清 cookie。
  SSO `logout-uri` 重定向不在本片。
- `get-project`：登录必需，`project_permissions` 有行才读
  `project_detail`，回 `id`、`team-id`、`name`、`is-default`、
  `created-at`、`modified-at`、`deleted-at`。
- `get-team`：登录必需，`id` 或 `file-id` 至少一个；`file-id` 先经
  `team_for_file` 解析。`team_detail` 联 `team_profile_rel`，行不存在
  或非成员时回 204；返回值含完整 team 字段、`is-default`
  （按 profile 默认团队计算）与折叠后的 `permissions`
  （owner/admin 蕴含更高位）。
- PG：`PgProjectStore::project_detail`、`PgTeamStore::team_detail`、
  `PgSessionRevoker::delete_session` 三条新查询/写入；`server` 注册
  `EnvironmentCommands` 与 `LogoutCommands`。
- 测试：rpc 环境/登出 6 条 + 项目读 2 条 + 团队读 2 条；pg live
  扩展项目与团队断言各 1 条（`#[ignore]`，本机 5433 未监听只编译）；
  backend-rust workspace 772 passed + 45 ignored；fmt 与 clippy
  （all targets, `-D warnings`）通过。
- 已知偏差：SSO logout redirect、`get-penpot-version`、management
  的 `get-profile-by-id/email`、组织 owner 读取回退与审计/broadcast
  未接。
- 提交：本批提交（见 `git log -1`）。

---

### 7.140 本轮（2026-11-30，第一百三十九批：backend-rust M42 分享链接写操作）

- 目标：把查看器已经读到的 `share_link` 行变成可创建、可删除的资源，
  让前端分享对话框不再缺后端命令。
- 新增 `commands/shares.rs`：`ShareStore` 四个方法
  （`file_permissions`、`share_link`、`create_share_link`、
  `delete_share_link`）与 `ShareCommands` 两个命令。
- `create-share-link`：参数 `file-id`、`who-comment`、`who-inspect`、
  `pages`（uuid 集合）；先要求文件编辑权限，`who-*` 超过 250 个
  UTF-16 码元回 `params-validation`；插入后回完整分享链接行，
  `pages` 编码为 transit set。
- `delete-share-link`：未知 id 回 `object-not-found`；文件权限不足同样
  回 `object-not-found`；只有链接 `owner-id` 是调用者或文件
  admin/owner 才可删，否则 `authorization/not-share-link-owner`
  （403）。删除成功回 204。
- PG：`PgFileStore` 实现 `ShareStore`，`file_permissions` 直接复用
  `FileStore` 的实现；新增单行读取、插入与删除 SQL，`server` 用同一个
  store 注册 `ShareCommands`。
- 测试：rpc 7 条（创建成功/无权限/超长字段、owner 删除、admin 删除、
  非 owner 编辑者拒绝、未知 id）；新增 pg live 1 条
  （`#[ignore]`，本机 5433 未监听只编译）；backend-rust workspace
  779 passed + 46 ignored；fmt 与 clippy（all targets, `-D warnings`）
  通过。
- 已知偏差：`share_link.flags` 废弃列不读不写；审计、webhook、
  分享链接配额与 `share-link` 的组织级策略未接。
- 提交：本批提交（见 `git log -1`）。

---

### 7.141 本轮（2026-11-30，第一百四十批：backend-rust M43 页面读取与分享链接读路径）

- 目标：补导出与渲染都要用的 `get-page`，并把 `get-file-fragment` 的
  `share-id` 从占位参数改成真实作用域校验。
- 新增 `ReadGrant` 与 `resolve_read_grant`：成员关系优先，其次按
  `(share_id, file_id)` 读 `share_link.pages`；两者都没有即 404。
- `get-page`：`object-id` 必须同时给 `page-id`，否则 `params-validation`；
  `page-id` 缺省取 `:pages` 首项；分享链接只能读授权页；页值若是
  pointer 用 `FilePointers` 解码 fragment；去掉每个 shape 的
  `thumbnail` 属性；给 `object-id`（uuid 或集合）时按 `:shapes`
  递归保留自身与后代，其余对象丢弃。
- `get-file-fragment`：分享链接时按 `get-used-pointer-ids` 的口径判断
  可达性——只查 file data 顶层值与授权页的页值；不可达回
  `object-not-found`。
- PG：`FileStore::share_link_scope`（`select pages from share_link where
  id = $1 and file_id = $2`）。
- 测试：rpc 5 条（首页返回并去缩略图、分享链接限页与 object-id 规则、
  对象树裁剪、pointer 页解析、fragment 页作用域）；`shares_live` 扩
  3 条断言（scope 命中、错文件、删除后为空，`#[ignore]`）；backend-rust
  workspace 784 passed + 46 ignored；fmt 与 clippy（all targets,
  `-D warnings`）通过。
- 已知偏差：`get-page` 不跑文件 migration；fragment 结果键沿用 M35 的
  `data`（Clojure 的 schema 写 `content`，实现同样回 `data`）；分享
  链接读路径仍不读组织级成员关系。
- 提交：本批提交（见 `git log -1`）。

---

### 7.142 本轮（2026-11-30，第一百四十一批：backend-rust M44 文件库引用只读命令）

- 目标：补齐库面板与导出/删除流程要用的四条只读命令：
  `get-file-libraries`、`get-library-file-references`、
  `get-library-usage`、`has-file-libraries`。
- 新增 `commands/libraries.rs`：`LibraryStore: FileStore` 四个读方法 +
  `LibraryCommands`。四条命令统一走 `bfc/check-file-exists` +
  `check-read-permissions!`：先查 live file 行，再查成员关系，任一缺失
  回 `object-not-found`。
- 返回形态对齐 Clojure 实现：库列表回 `sql:get-file-libraries` 的整行
  （features 为集合，含 `synced-at` 与 `is-indirect`）；引用列表回
  `{:id :name}` 向量；`get-library-usage` 按实现回 `{:used-in n}`
  （schema 写的是 int，按源码为准）；`has-file-libraries` 回裸布尔。
- 类型与适配器：`LibraryRow` 从 `viewer` 移到 `files` 并由 `viewer`
  重导出；`PgFileStore` 的 `file_libraries` 复用查看器递归查询，其余三条
  各写一条 SQL；`server` 用同一个 `PgFileStore` 注册 `LibraryCommands`。
- 测试：rpc 5 条（库列表与权限、live 文件缺失、引用列表、usage 形态、
  裸布尔）；新增 `libraries_live` 1 条（`#[ignore]`，覆盖直连库、
  usage、引用与 `is-indirect`）；backend-rust workspace
  789 passed + 47 ignored；fmt 与 clippy（all targets, `-D warnings`）
  通过。
- 已知偏差：`get-library-usage` 保留 Clojure 实现的 map 形态而非 schema
  的整数；库行的 `library-summary`、组织级成员关系与库同步状态写入
  不在本片。
- 提交：本批提交（见 `git log -1`）。

---

### 7.143 本轮（2026-11-30，第一百四十二批：backend-rust M45 文件库关联写操作）

- 目标：把库解析向导的确认动作落地：`link-file-to-library`、
  `unlink-file-from-library` 与 `update-file-library-sync-status`。
- 三条命令共用 `check-edition-permissions!` 与
  `check-library-team-ownership!`：文件和库都要编辑权限，且必须同团队，
  否则回 `object-not-found`。
- `link-file-to-library`：自链回 `validation/invalid-library`；先算目标库
  的递归依赖，若包含当前文件回 `validation/circular-library-reference`；
  插入 `file_library_rel` 与 upsert `file_library_sync` 在同一事务；成功后
  再取一次递归依赖回集合（对齐 Clojure 的 `bfc/get-libraries`）。
- `unlink-file-from-library`：删关系行后回 204；
  `update-file-library-sync-status`：upsert `synced_at` 后回 204。
- PG：`library_dependencies`（`get-libraries` 递归 SQL）、`file_team`、
  `link_file_to_library`（事务）、`unlink_file_from_library`、
  `upsert_file_library_sync` 五条新查询/写入。
- 测试：rpc 5 条（成功回依赖并记录写入、自链、环依赖、跨团队、取消与
  同步 204）；`libraries_live` 扩展（`#[ignore]`）覆盖递归依赖、文件团队、
  同步时间回读与取消后的 usage 归零；backend-rust workspace
  794 passed + 47 ignored；fmt 与 clippy（all targets, `-D warnings`）
  通过。
- 已知偏差：审计/webhook 与 broadcast、`set-file-shared` 的
  absorb-library 迁移、`ignore-file-library-sync-status` 未接。
- 提交：本批提交（见 `git log -1`）。

---

### 7.144 本轮（2026-11-30，第一百四十三批：backend-rust M46 文件统计）

- 目标：承接 `get-file-stats`，一次返回页面、图形、组件、颜色、字体与
  双向库引用计数，避免只取指标时拉整份 `get-file`。
- 纯函数：新增 `commands/stats.rs`，按 `calc-file-stats` 走
  `pages-index`；页面数取索引长度，图形总数跳过顶层根对象
  `Uuid::nil()`，`by-type` 只统计带 keyword `type` 的图形；
  components/deleted-components/colors/typographies 按容器长度计数。
- 命令：`get-file-stats` 参数为 `id`，需登录与文件读关系；读取
  `file_bundle` 后支持 `db`/`legacy-db`/`storage` 三种后端，并用
  `FilePointers` 还原顶层指针和 `pages-index` 每页指针，再做统计。
  响应回 `file-id`、`revn`、`updated-at` 与完整计数。`PgFileStore`
  新增 `file_library_counts`，SQL 与 Clojure 的
  `sql:file-stats-library-counts` 一致，排除软删库文件。
- 测试：stats 纯函数 2 条；rpc 2 条（pointer 页面还原与完整计数、
  未登录/无关系隐藏）；`files_live` 扩展消费方与库方的双向计数断言
  （`#[ignore]`）。backend-rust workspace 798 passed + 47 ignored；
  fmt 与 clippy（all targets, `-D warnings`）通过。
- 已知偏差：bundle 与库计数分两次读，未包进 Clojure 命令级事务；
  文件迁移与审计/webhook 仍未接。
- 提交：本批提交（见 `git log -1`）。

---

### 7.145 本轮（2026-11-30，第一百四十四批：backend-rust M47 文件摘要）

- 目标：承接 `get-file-summary`，一次回本地库摘要（组件样本、变体、颜色、
  字体与 token 计数），避免只渲染侧栏时拉整份 `get-file`。
- 纯函数：新增 `commands/summary.rs`，对齐 `calculate-library-summary` 的
  无缓存分支。组件只取未删除项，按 `variant-id` 去重；计数保留全部未删
  组件，样本按名称小写排序取前 4 个。颜色与字体各取前 3。token、set 与
  theme 从 `tokens-lib` 的 tagged 值递归收集，隐藏主题
  `__PENPOT__HIDDEN__TOKEN__THEME__` 不计。样本组件缺 `objects` 时按
  `main-instance-page`/`main-instance-id` 从 `pages-index` 递归取自身与后代。
- 命令：`get-file-summary` 参数为 `id`，需登录与文件读关系；与
  `get-file-stats` 共用 `load_realized_file_data`，支持 `db`/`legacy-db`/
  `storage` 三种后端并还原顶层与页面指针，回摘要再加 `name`。
- 测试：summary 纯函数 2 条；rpc 2 条（指针页面组件与计数、未登录隐藏）；
  backend-rust workspace 802 passed + 47 ignored；fmt 与 clippy
  （all targets, `-D warnings`）通过。
- 已知偏差：Redis 摘要缓存（`penpot.library-summary.<tenant>.<id>`，30 天）
  未接，每次现算；文件迁移与审计/webhook 仍未接。
- 提交：本批提交（见 `git log -1`）。

---

### 7.146 本轮（2026-11-30，第一百四十五批：backend-rust M48 文件共享开关）

- 目标：承接 `set-file-shared`，给共享库开关补上真实 PG 写路径。
- 命令：参数 `id` 与布尔 `is-shared`，需登录与文件编辑权限。
  `PgFileStore::set_file_shared` 在单事务里锁 `file` 行：请求值与现值相同
  回原行且不写；false→true 只改 `is_shared` 与 `modified_at`；true→false
  先用 `sql:get-referenced-files` 的消费方检查，再删 `file_library_rel`
  的入边并落盘。回 `{id,name,is-shared}`。
- 保守偏差：Clojure 关闭共享前会对每个消费方跑 `absorb-library`（重写
  blob 并升 revn）。Rust 写路径不含 Fressian，所以有消费方时回
  `restriction/library-absorb-unsupported`，事务回滚且不删任何关系；无
  消费方时与 Clojure 同结果。`check-version!`、团队 feature 检查与
  审计/webhook 未接。
- 测试：rpc 5 条（开共享回行、幂等、消费方拒 absorb、只读成员隐藏、
  非布尔参数）；`libraries_live` 增 1 条 `#[ignore]`，覆盖依赖拒写、幂等、
  解链后关闭共享与重新开启；backend-rust workspace 807 passed +
  48 ignored；fmt 与 clippy（all targets, `-D warnings`）通过。
- 提交：本批提交（见 `git log -1`）。

---

### 7.147 本轮（2026-11-30，第一百四十六批：backend-rust M49 团队共享文件）

- 目标：承接 `get-team-shared-files`，让库面板一次拿到团队的已发布文件，
  每行带库摘要与它引用的库 id。
- 命令：参数 `team-id`，需登录与团队读关系（任何成员关系即可，非成员回
  404）。`PgFileStore::team_shared_files` 复用 `sql:team-shared-files`，
  按 `modified_at` 倒序取 `is_shared = true` 的活文件，并聚合
  `file_library_rel` 的 `library_file_id` 数组。
- 行形态对齐 `get-file-with-summary`：文件字段加 `library-summary` 与
  `library-file-ids`（集合）；`features` 去掉 frontend-only/backend-only
  项，重复项靠集合收敛。摘要复用 M47 的纯函数，指针走 M46 的
  `load_realized_file_data`，`storage` 后端同样可用。
- 偏差：外层集合不保证顺序（Clojure 也是 set）；每个文件一次
  `file_bundle` 与一次解码（N+1，与 Clojure 相同）；Redis 摘要缓存、
  缩略图 id、`check-version!` 与审计/webhook 未接。
- 测试：rpc 2 条（成员看到行与摘要、非成员隐藏）；`libraries_live` 扩展
  团队共享行断言（`#[ignore]`）；backend-rust workspace 809 passed +
  48 ignored；fmt 与 clippy（all targets, `-D warnings`）通过。
- 提交：本批提交（见 `git log -1`）。

---

### 7.148 本轮（2026-11-30，第一百四十七批：backend-rust M50 库同步静默期）

- 目标：承接 `ignore-file-library-sync-status`，补齐 M45 遗留的最后一条
  库关联写命令。
- 参数：`file-id` 与 `date`（transit inst）。`ParamKind` 新增 `Instant`，
  只接受 `Value::Instant`，不把毫秒整数当成日期。
- 命令：需登录与文件编辑权限；`PgFileStore::ignore_file_library_sync`
  用一条 UPDATE 写 `ignore_sync_until = date` 与 `modified_at = now`，
  只命中活文件，随后复用 `file_bundle` 回整行。
- 响应：对齐 `db/update!` 加 `::db/return-keys true` 的 `file` 行，但去掉
  legacy `data` 列（Clojure 的 `RETURNING *` 会连旧 blob 一起回）；
  `features` 解成集合并去掉前后端独占项。
- 测试：rpc 2 条（写入回行、只读成员隐藏）；`libraries_live` 扩展静默期
  断言（`#[ignore]`）；backend-rust workspace 811 passed + 48 ignored；
  fmt 与 clippy（all targets, `-D warnings`）通过。
- 已知偏差：`data` 列不回、审计/webhook 未接。
- 提交：本批提交（见 `git log -1`）。

---

### 7.149 本轮（2026-11-30，第一百四十八批：backend-rust M51 文件快照列表）

- 目标：承接 `get-file-snapshots`，给版本面板提供文件快照列表。
- 命令：参数 `file-id`，需登录与文件读关系；新增 `commands/snapshots.rs`
  与 `SnapshotStore`。
- SQL：复述 `sql:get-visible-snapshots`：只取 `label` 非空的 `file_change`
  行；系统快照要求 `deleted_at` 为空或未到期，用户快照要求
  `deleted_at` 为空；两侧各 500 条。外层按 `created_at` 倒序、再用 id
  定序（Clojure 的 UNION ALL 不保证外层顺序，这里补稳定排序）。
- 回包：`id`/`label`/`revn`/`version`/`created-at`/`modified-at`
  （`updated_at`）/`created-by`/`locked-by`/`profile-id`/`deleted-at`；
  与 Clojure 列表一样不含 `features`、`migrations` 与 blob。
- 偏差：创建、预览与恢复快照都要写 blob（`app.util.blob/encode`），本阶段
  仍排除；`update`/`delete`/`lock`/`unlock`、配额与 climit 未接。
- 测试：rpc 2 条（列表映射、外来文件隐藏）；新增 `snapshots_live` 1 条
  `#[ignore]`，覆盖系统过期过滤、用户行与排序；backend-rust workspace
  813 passed + 49 ignored；fmt 与 clippy（all targets, `-D warnings`）通过。
- 提交：本批提交（见 `git log -1`）。

---

### 7.150 本轮（2026-11-30，第一百四十九批：backend-rust M52 快照元数据写）

- 目标：承接 `update-file-snapshot`、`delete-file-snapshot`、
  `lock-file-snapshot` 与 `unlock-file-snapshot`，补齐版本面板的改名、
  删除与锁定操作。
- 命令：四条都需登录。先取 `fsnap/get-minimal-snapshot` 口径的行
  （只认 `label` 非空；用户行要求未删除，系统行允许未到期），再按行内
  `file-id` 查文件编辑权限；查不到行或无权都回 `object-not-found`，
  与 Clojure 的权限检查一致。
- 写路径：`update-file-snapshot` 参数 `id`、`label`（空白串回
  `params-validation`），同事务清 `file_data` 的删除标记并把
  `file_change` 改回 `created-by='user'`、写 `label`/`updated_at`；
  `delete-file-snapshot` 拒绝系统行（`system-snapshots-cant-be-deleted`）
  与他人锁（`snapshot-is-locked`），同事务软删 `file_change` 与
  `file_data` 两行并入队带 `file-id` 的 `delete-object` 任务；
  `lock-file-snapshot` 依次拒绝系统行、非创建者
  （`only-creator-can-lock`）与已锁行（`snapshot-already-locked`）；
  `unlock-file-snapshot` 用对应的三条错误码并清空 `locked_by`。
- 回包：四条都回裸布尔，和 `fsnap/update!`、`delete!`、`lock-by!`、
  `unlock!` 的返回值一致。
- 偏差：删除期限用配置 `deletion-delay`，未按团队订阅类型细分；
  `delete-object` 的 `:snapshot` worker 处理器尚未移植，两行已由命令
  直接软删，任务只留待后续处理器；配额、climit、审计与 broadcast 未接。
- 测试：rpc 新增 10 条（改名成功、空白标签、未知快照、删除入队、系统行、
  他人锁、非创建者、加锁、解锁、未锁拒绝），`files` 测试 76 passed；
  `snapshots_live` 扩为同一 `#[ignore]` 用例，覆盖最小行过滤、改名清标记、
  加解锁与删除两行加任务参数；backend-rust workspace 823 passed +
  49 ignored；fmt 与 clippy（all targets, `-D warnings`）通过。
- 提交：本批提交（见 `git log -1`）。

---

### 7.151 本轮（2026-11-30，第一百五十批：backend-rust M53 快照预览）

- 目标：承接 `get-file-snapshot`，给版本预览提供历史页面的只读文件包。
- 命令：参数 `file-id`、`id` 与可选 `features`；需登录与文件读关系。
  先按创建者规则取可见快照（用户行未删、系统行未到期），查不到回
  `snapshot-not-found`；再取当前文件元数据行，用快照的
  `data`/`revn`/`version`/`features` 覆盖。
- 数据：`file_data` 按 `(file_id, id, type='snapshot')` 左连接，兼容
  `db`、`legacy-db` 与 `storage` 三种后端；`storage` 走对象存储读取，
  复用 `decode_file_blob`。解码后不再跑迁移或 realize，和 Clojure 的预览
  口径一致。
- 回包：与 `get-file` 同形（名称、时间、`is-shared`、`comment-thread-seqn`
  等），另带快照的 `revn`/`version`/`features` 与 `permissions`。
- 偏差：`vern` 用时钟取 0–99999 的稳定值，Clojure 是 `rand-int`；
  预览不做 ETag/304；`features` 参数只校验不参与计算；创建与恢复快照
  仍需写 blob，继续排除。
- 测试：rpc 新增 4 条（覆盖字段、缺失行、外来文件、storage 读取），
  `files` 测试 80 passed；`snapshots_live` 扩展快照包与跨文件查询；
  backend-rust workspace 827 passed + 49 ignored；fmt 与 clippy
  （all targets, `-D warnings`）通过。
- 提交：本批提交（见 `git log -1`）。

---

### 7.152 本轮（2026-11-30，第一百五十一批：backend-rust M54 团队列表）

- 目标：承接 `get-teams`，给仪表盘侧栏与团队切换器提供当前账号的团队列表。
- 命令：无参数，需登录；按 `sql:get-teams-with-permissions` 取
  `team_profile_rel` 里属于该 profile 且团队未软删的行，按关系
  `created_at` 升序；`is-default` 用 `profile.default_team_id` 比对。
- 回包：复用 `get-team` 的行映射：`id`/`name`/`is-default`/`features`/
  `photo-id`/时间与 `permissions`（owner/admin 折叠成 `can-edit`）。
- 偏差：`subscriptions` flag 的订阅摘要（owner profile props）、
  `admin-console` 的组织信息与过期许可过滤未接。
- 测试：rpc 2 条（列表顺序与权限折叠、未登录拒绝），`teams` 测试
  22 passed；新增 `teams_live` 1 条 `#[ignore]`，覆盖软删过滤、
  默认团队与关系排序；backend-rust workspace 829 passed + 49 ignored；
  fmt 与 clippy（all targets, `-D warnings`）通过。
- 提交：本批提交（见 `git log -1`）。

---

### 7.153 本轮（2026-11-30，第一百五十二批：backend-rust M55 团队统计与 SSO 探针）

- 目标：补齐团队统计只读命令与登录页的公开 SSO 域名探针。
- `get-team-stats`：参数 `team-id`，需登录与团队读关系；复述
  `sql:team-stats`，回项目数与文件数。与 Clojure 一样，两个计数都不额外
  过滤软删项目或文件。
- `get-sso-provider`：公开命令，参数 `email`；取最后一个 `@` 后的域名，
  trim 后转小写，按 `sso_provider.domain` 查一条，只回 `{id}`。未命中
  回 204，不检查 `is_enabled`，保持与 Clojure 的 `db/get*` 口径一致。
- 接线：新增 `commands/sso.rs`、`pg/src/sso.rs` 与 `SsoStore`；
  `server` 复用同一个 `PgProfileStore` 注册 SSO 命令。
- 测试：团队统计 rpc 2 条；SSO 路由 3 条（公开命中与规范化、未命中 204、
  非法邮箱）；域名提取单测 2 条；新增 `sso_live` 1 条 `#[ignore]`，
  覆盖禁用行仍命中与未知域。backend-rust workspace 836 passed +
  51 ignored；fmt 与 clippy（all targets, `-D warnings`）通过。
- 已知偏差：SSO 只支持 OIDC 行且仍只回 id；团队统计没有额外软删过滤，
  这是参考实现的现有行为。
- 提交：本批提交（见 `git log -1`）。

---

### 7.154 本轮（2026-11-30，第一百五十三批：backend-rust M56 仪表盘缩略图数据）

- 目标：接上仪表盘卡片的缩略图取数命令，让前端 worker 能按页/帧渲染。
- `get-file-data-for-thumbnail`：参数 `file-id`（必填）、`revn` 与
  `strip-frames-with-thumbnails`（可选）。需登录与文件读关系；团队与
  文件 feature 检查沿用 `get-page` 的口径。
- 页选择：按 `pages-index` 插入顺序找第一个 `use-for-thumbnail`（兼容
  旧 `use-for-thumbnail?`）的 frame；命中则页面写 `thumbnail-frame-id`，
  `objects` 只保留该 frame 与后代；未命中取 `data.pages` 第一页。
- 指针页：先做 pointer realize（与 `get-file` 同一条走查），页对象保持
  原容器类型，`penpot/objects-map/v2` 标签在改写后仍然保留。
- 缩略图裁剪：`strip-frames-with-thumbnails` 缺省 true。true 时查
  `file_tagged_object_thumbnail`（`file_id` 与 `object_id = ANY`，排除
  软删行），按 `<file>/<page>/<frame>/frame` 命中就写 `thumbnail-id`
  并把 `shapes` 清空；未命中只删旧的 `thumbnail` 属性（与参考实现一致，
  命中分支保留 `thumbnail`）。`show-content` 为真时按帧与后代的
  `points` 求并集写 `children-bounds`。false 时不查表也不改帧内容。
- 返回：`{file-id, revn, page}`；`revn` 取库内行，不信任参数。
- 接线：`FileStore` 新增只读 `file_object_thumbnails`，`PgFileStore`
  走 `text[]` 的 `ANY($2)`；测试夹具直接注入 object-id → media-id 映射。
- 测试：rpc 路由 6 条（子树裁剪与 no-strip、默认裁剪与
  `children-bounds`、无标记帧回退首页、pointer 页、无关系 404、参数兼容
  与 closed schema）；`live` 新增 1 条 `#[ignore]` 覆盖 SQL 与空列表。
  workspace 842 passed + 52 ignored；fmt 与 clippy（all targets,
  `-D warnings`）通过。
- 已知偏差：`file_bundle` 只读未软删文件（参考实现用
  `include-deleted? true`）；`revn` 参数只做兼容，不校验也不回显客户端
  值。
- 提交：本批提交（见 `git log -1`）。

---

### 7.155 本轮（2026-11-30，第一百五十四批：backend-rust M57 对象缩略图列表）

- 目标：补 `get-file-object-thumbnails`，把同一张表按文件（可再按 tag）
  读成 object-id → media-id 映射，供查看器判断哪些对象已有存量缩略图。
- 参数：`file-id` 必填、`tag` 可选且 ≤50 字符（超长回
  `params-validation`）；需登录与文件读关系。
- 结果：`{object-id: media-id}`；与 Clojure 一样丢弃 `media_id` 为空的行。
- 接线：`FileStore` 增加 `file_object_thumbnails_by_tag`；PG 侧用
  `($2::text IS NULL OR tag = $2::text)` 一条 SQL 覆盖有无 tag 两种口径。
- 测试：rpc 2 条（无 tag/命中 tag/未命中 tag；无关系 404 与超长 tag
  400）；live 的缩略图 SQL 测试扩展两条断言。workspace 844 passed +
  52 ignored；fmt 与 clippy（all targets, `-D warnings`）通过。
- 已知偏差：`media-id` 按 UUID 值返回（参考实现的结果 schema 写成字符串，
  但该命令在前端没有调用方）。
- 提交：本批提交（见 `git log -1`）。

---

### 7.156 本轮（2026-11-30，第一百五十五批：backend-rust M58 对象缩略图删除）

- 目标：补 `delete-file-object-thumbnail` 与 `delete-file-object-thumbnails`，
  把对象缩略图的软删与媒体对象 touch 接上。
- `delete-file-object-thumbnail`：参数 `file-id`、`object-id`（≤250 字符），
  需文件编辑关系；事务内 `FOR UPDATE` 取一行（按 tag 定序取第一条），
  先 `touched_at = now()` 标记旧媒体对象，再按下发 `deleted_at`。回 nil。
- `delete-file-object-thumbnails`：参数 `object-ids`（≤200 条，每条
  ≤250 字符），从每条的 `/<...>` 前段解析文件 id，逐个文件查编辑关系；
  一条 `UPDATE ... RETURNING media_id` 软删全部命中行并 touch 返回的
  媒体对象。空列表直接回 nil，不查库。
- 接线：`FileStore` 增加 `delete_object_thumbnail` 与
  `delete_object_thumbnails`；PG 适配器两个事务，touch 复用
  `UPDATE storage_object SET touched_at = now()`（与 `sto/touch-object!`
  同义）。注册从 `register` 拆出 `register_thumbnail_writes` 与
  `register_trash`，避免单方法过长。
- 测试：rpc 2 条（单删编辑权限与调用记录；批量编辑权限、空列表、201 条
  越界、251 字符越界）；`live` 缩略图用例补两条空结果断言。
  workspace 846 passed + 52 ignored；fmt 与 clippy（all targets,
  `-D warnings`）通过。
- 已知偏差：批量删除会跳过无法从 object-id 解析出的文件 id（参考实现会
  把它们并入权限集合）；单删按 tag 取第一条（参考实现的 `db/get*` 在多
  tag 行时会报错）。climit、重试与审计未接。
- 提交：本批提交（见 `git log -1`）。

---

### 7.157 本轮（2026-11-30，第一百五十六批：backend-rust M59 multipart 上传解析）

- 目标：让 RPC 路由接受 `multipart/form-data`，为缩略图上传等带文件的
  命令铺路（`multer` 不在离线缓存里，自己解析一次性 body）。
- 解析规则：从 content-type 取 `boundary`（允许引号）；按
  `--boundary` 切段，读段头（`Content-Disposition`/`Content-Type`），
  普通字段进 `Value::Str`，文件字段转
  `{filename,size,mtype,path}`，`path` 存原始字节（`Value::Binary`）。
  文本字段沿用既有 schema 强转（uuid/int/bool 都接受字符串）。
- 错误：缺 boundary、段未闭合、段头缺冒号、文本字段非 UTF-8 都回
  `params-validation`；非 transit 且非 multipart 的 content-type 同样拒绝。
- 测试：router 2 条（file-id/revn/media 三字段解析与文件字节；三种畸形
  body）。workspace 848 passed + 52 ignored；fmt 与 clippy（all targets,
  `-D warnings`）通过。
- 已知偏差：一次性解析，无流式/分块上传；请求体上限仍是 16 MiB；
  带引号且含 `;` 的文件名不支持。上传命令本身在 M60 接。
- 提交：本批提交（见 `git log -1`）。

---

### 7.158 本轮（2026-11-30，第一百五十七批：backend-rust M60 文件缩略图写入）

- 目标：补 `create-file-thumbnail`，把仪表盘生成的缩略图真正写进对象存储
  并落到 `file_thumbnail`，为前端 `thumbnail-persist.ts` 的
  `cmdUpload("create-file-thumbnail", …)` 提供后端。
- 参数：`file-id`（uuid）、`revn`（int）、`media`（multipart upload）。
  `media` 必须是 `{filename,size,mtype,path}`，`mtype` 限
  `image/jpeg`、`image/png`、`image/webp`、`image/gif`、`image/svg+xml`，
  `size` 上限默认 30 MiB（`media-max-file-size`）。类型不符回
  `validation/media-type-not-allowed`，超限回
  `restriction/media-max-file-size-reached`。
- 权限与写库：先查文件编辑关系，非编辑者回 `object-not-found`。存储用
  `Bucket::FileThumbnail`，BLAKE2b-256 内容哈希 + 去重 + `touched_at`。
  PG 事务先确认文件行存在（含软删文件），`FOR UPDATE` 取
  `(file-id, revn)` 旧行；`media_id` 变化时 touch 旧 `storage_object`，
  再执行 `INSERT … ON CONFLICT DO UPDATE`，`deleted_at` 跟随文件的
  删除标记，`props` 写 `{}`，`updated_at` 用命令时钟。
- 应答：`{id: <media-id>, uri: "<public-uri>/assets/by-id/<media-id>"}`。
- 接线：`FileStore` 增加 `upsert_file_thumbnail`；新增
  `FileMediaStore::put_file_thumbnail`，`server` 用
  `Storage<PgStorageRepository>` 实现，`FileCommands` 增加
  `with_media_store`/`with_public_uri`/`with_media_max_file_size`。
- 测试：rpc 2 条（multipart 成功路径，校验存储字节、mtype、upsert 参数
  与应答 URI；非法 mtype、超限、只读成员三条拒绝）；`live` 新增 1 条
  `#[ignore]` 用例（首插、同 revn 替换并 touch 旧媒体、软删文件后新 revn
  继承 `deleted_at`、缺文件回 `None`）。workspace 850 passed + 53
  ignored；fmt 与 clippy（all targets, `-D warnings`）通过。
- 已知偏差：参考实现的 `:props` 参数没有进入线 schema（闭合参数表），
  当前固定写 `{}`；climit、重试与审计未接；multipart 仍是一次性解析且
  路由 body 上限 16 MiB，小于媒体的 30 MiB 上限；哈希从内存字节现算，
  没有临时文件预计算路径。
- 提交：本批提交（见 `git log -1`）。

---

### 7.159 本轮（2026-11-30，第一百五十八批：backend-rust M61 对象缩略图写入）

- 目标：补 `create-file-object-thumbnail`，把单帧或组件的预览图写进
  `file-object-thumbnail` 桶，并按 `(file-id, tag, object-id)` 落
  `file_tagged_object_thumbnail`。
- 参数：`file-id`（uuid）、`object-id`（非空，≤250 字符）、`media`
  （multipart upload）、`tag`（可选，≤50 字符，缺省 `frame`）。媒体类型与
  大小校验复用 M60：五种图片 mtype、默认 30 MiB。
- 顺序：校验媒体 → 文件编辑关系 → 确认 `file` 行存在（含软删）→ 写对象
  存储 → PG upsert。文件行不存在时回 204，且不写存储；M60 也补了同样的
  预检查，避免为缺失文件留下孤儿对象。
- 存储：BLAKE2b-256 哈希、去重与 `touched_at`，桶为
  `file-object-thumbnail`；`FileMediaStore` 增加
  `put_object_thumbnail`，`server` 与文件缩略图共用同一个写入助手。
- 写库：事务内先 `SELECT media_id … FOR UPDATE`，再执行
  `INSERT … ON CONFLICT (file_id, tag, object_id) DO UPDATE`，更新
  `updated_at`、`media_id`、`deleted_at`（跟随文件）；`RETURNING` 回整行。
  提交后若旧 media id 变化则 touch 旧 `storage_object`。首次插入沿用
  `created_at DEFAULT now()`，`updated_at` 为 nil，与参考实现一致。
- 应答：回 `file-id`、`object-id`、`tag`、`media-id`、`created-at`、
  `updated-at`、`deleted-at`（时间转 transit instant）。
- 接线：`FileStore` 增加 `file_exists` 与 `upsert_object_thumbnail`；
  `ObjectThumbnailRow` 承载返回行。
- 测试：rpc 2 条（缺省 tag 的成功路径、存储桶/字节/upsert 参数与行应答；
  显式 tag、超长 tag、超长 object-id、非法 mtype、只读成员、缺失文件六种
  分支）；`live` 新增 1 条 `#[ignore]`（首插、同 tag 替换并 touch 旧媒体、
  不同 tag 分行、软删继承、缺文件回 `None`）。workspace 852 passed + 54
  ignored；fmt 与 clippy（all targets, `-D warnings`）通过。
- 已知偏差：`:props`、climit、重试与审计未接；multipart 仍是一次性解析
  且路由 body 上限 16 MiB；`created_at` 用数据库时钟而非命令时钟。
- 提交：本批提交（见 `git log -1`）。

---

### 7.160 本轮（2026-11-30，第一百五十九批：backend-rust M62 媒体对象克隆）

- 目标：补 `clone-file-media-object`，让上传后的媒体行可以复制到另一个
  文件，同时继续引用原 `storage_object`，不复制 blob。
- 参数与权限：`file-id`、`is-local`、`id` 都是必填；先查目标文件编辑
  关系，再按 id 查未软删的源媒体行，最后查源文件读关系。缺源行回
  `object-not-found`，缺目标编辑或源读权限回 404。
- 写库：生成新 UUID，复制 `name`、`media_id`、`thumbnail_id`、宽高与
  mtype，`file_id` 写目标、`is_local` 取请求覆盖值；回完整媒体行，
  时间转 transit instant。媒体引用计数共享，所以不 touch 旧对象。
- 兼容：`db/get-by-id :file-media-object` 默认排除软删行，SQL 补
  `deleted_at IS NULL`；UUID 用 v4，不追求 `uuid/next` 的顺序语义。
- 测试：rpc 2 条（成功复制与字段/调用断言；缺源、源不可读、目标只读
  三条拒绝）；`pg/tests/live.rs` 新增 1 条 `#[ignore]`（源查询、复制、
  新 id、共享 media id、缺行与软删行回 `None`）。workspace 854 passed
  + 55 ignored；fmt 与 clippy（all targets, `-D warnings`）通过。
- 已知偏差：处理器是按命令顺序多次查询，没有把整条 Clojure
  `::db/transaction` 合成一个 Rust 事务；climit、审计与 webhook 未接。
- 提交：本批提交（见 `git log -1`）。

---

### 7.161 本轮（2026-11-30，第一百六十批：backend-rust M63 团队概览查询）

- 目标：补 `get-member-teams` 与 `get-owned-teams`，覆盖管理外壳需要
  的紧凑团队列表。
- `get-member-teams`：登录必需、无参数；查当前 profile 的
  `team_profile_rel`，只回未软删团队的 `{id,name,is-default}`，
  `is-default` 取 team 行本身。
- `get-owned-teams`：登录必需、无参数；只取非默认、当前 profile
  为 owner 的团队，回 `{id,name,total-members,total-editors}`；
  总数统计团队关系，编辑数统计 `can_edit = true`。
- 接线：`TeamStore` 增加 `member_teams` 与 `owned_teams`；PG 适配器
  按 Clojure 的两条 SQL 复述，命令注册进现有团队读集合。
- 测试：rpc 2 条（成员团队紧凑行；拥有团队与成员/编辑计数）；
  `teams_live` 的端到端团队用例外扩两个查询。workspace 856 passed +
  55 ignored；fmt 与 clippy（all targets, `-D warnings`）通过。
- 已知偏差：组织/Nitrate 分支、SSO 过滤与审计/webhook 未接。
- 提交：本批提交（见 `git log -1`）。

---

---

### 7.162 本轮（2026-11-30，第一百六十一批：backend-rust M64 媒体上传纵切）

- 目标：补 `upload-file-media-object`，把画布里的图片素材真正落到
  `file-media-object` 桶与 `file_media_object` 行；这是 M60/M61 之后的
  主上传写路径。
- 参数与权限：`file-id`（uuid）、`is-local`（bool）、`name`（≤250）、
  `content`（multipart upload）。先验文件编辑关系（只读成员回 404），再做
  媒体类型（五种图片 mtype）与大小（默认 30 MiB）校验，最后按
  `get-minimal-file` 口径确认文件未软删。
- 图片处理：新增 `crates/rpc/src/media.rs`，用 `image 0.25`
  （只开 jpeg/png/gif/webp）替代 ImageMagick 的 `:info` 与
  `:generic-thumbnail`。光栅图先按魔数核对声明 mtype（不符回
  `media-type-mismatch`），解码后取宽高；大于 100×100 时按 `100x100>`
  等比缩小、不放大，编码成 quality 85 的 JPEG 缩略图。像素面积超过
  128MP 时直接拒绝，替代 ImageMagick 的 `MAGICK_AREA_LIMIT`。
- SVG：用 `quick-xml 0.41` 流式重写，删 `script`、`foreignObject`、
  `set`/`animate*`、`on*` 属性与 `javascript:` 的 `href`，DOCTYPE 与
  注释/处理指令一并丢弃；主对象只存净化后的字节。宽高先读根节点
  `width`/`height`，失败再读 `viewBox`，都没有则 100×100；根节点不是
  `svg` 回 `unable-to-parse-svg`。
- 存储：`FileMediaStore` 增加 `put_file_media_object`，`server` 复用
  同一去重/touched-at 助手写 `file-media-object` 桶；缩略图以
  `image/jpeg` 再写一次同桶。
- 写库：`FileStore::insert_file_media_object` 单事务内先确认活文件，
  再按 `sql:create-file-media-object` 的 `ON CONFLICT (id) DO UPDATE`
  插行并 `RETURNING` 整行，最后把 `file.modified_at` 推到命令时钟并清
  `has_media_trimmed`。应答沿用 M62 的 `media_object_response`。
- 兼容：`Option<Uuid>` 的 `thumbnail_id` 直接写 NULL；SVG 的
  `mtype` 保持 `image/svg+xml`，光栅保持请求 mtype。
- 测试：rpc 4 条（小图无缩略图、400×200 生成 100×50 JPEG、SVG 去脚本
  并按 viewBox 取宽高、六种拒绝分支）；`media` 模块 5 条单测；
  `pg/tests/live.rs` 新增 1 条 `#[ignore]`（插行、文件 `modified_at`/
  `has_media_trimmed` 被刷新、软删文件回 `None`）。workspace 865 passed
  + 56 ignored；fmt 与 clippy（all targets, `-D warnings`）通过。
- 已知偏差：EXIF 方向、ICC 颜色管理与 ImageMagick 完整 resource policy
  未接；缩略图重采样算法与 ImageMagick 不完全一致；`quotes` 媒体配额、
  climit、重试、审计/webhook 未接；multipart 仍是一次性解析且路由 body
  上限 16 MiB，小于 30 MiB 的媒体上限；缩略图 `touched_at` 用写入时刻。
- 提交：本批提交（见 `git log -1`）。

---

### 7.163 本轮（2026-11-30，第一百六十二批：backend-rust M65 媒体 URL 导入）

- 目标：补 `create-file-media-object-from-url`，让画布从外部地址导入
  图片；下载与校验按 `app.media/download-image` 实现，落库复用 M64 的
  媒体行写入。
- 参数与权限：`file-id`（uuid）、`is-local`（bool）、`url`（uri）、
  可选 `name`（≤250，缺省 `unknown`）。先验文件编辑关系（只读成员回
  404），再按 `get-minimal-file` 口径确认文件未软删，最后才发出下载
  请求。
- 传输层：`httpclient` 新增 `BinaryTransport`、`FetchRequest` 与
  `FetchResponse`。GET 按 `req-with-redirects` 跟随最多 3 跳，Location
  按 RFC 3986 相对解析；每一跳都重新走 `SsrfPolicy` 并把解析结果钉在
  client 上。body 按 `max_body` 流式截断，不整包缓冲任意大的响应。
- 下载校验：状态必须 2xx（否则 `unable-to-download-image`）；必须有可
  解析的 `content-length`（否则 `unknown-size`）；`content-type` 必须是
  五种图片类型之一（否则 `media-type-not-allowed`）；声明大小超过
  `media-max-file-size` 回 `media-max-file-size-reached`；实收字节少于
  声明大小回 `internal/mismatch-write-size`，多出的按参考实现丢弃。
- EOF 截断：新增 `truncate_after_eof`。PNG 取最后一个 IEND 块末尾、
  JPEG 取最后一个 `FFD9`、GIF 取最后一个 `0x3B`、WebP 取 RIFF 声明
  长度；SVG 与空 body 原样返回，找不到标记回 `invalid-image`。WebP
  声明长度超过实收时按实收长度收口（参考实现会返回更大的数值，但不
  影响落库）。
- 落库：下载的字节仍走 `process_image`（魔数核对、宽高、缩略图、SVG
  净化），再把 M64 的“写桶 + 插行”提成 `persist_file_media_object`，
  上传与 URL 导入共用；`insert_file_media_object` 继续在同一事务里刷新
  文件元数据。
- 测试：`httpclient` 4 条（跟随重定向取最终 body、超过 3 跳返回最后
  一个 3xx、重定向目标重新校验 SSRF、body 截断）；rpc 3 条集成（导入
  并丢掉 IEND 之后的字节、缺省名 `unknown`、六种拒绝分支与只读成员
  404）；`media` 3 条单测（PNG/JPEG/GIF/WebP 截断、SVG 与空 body、
  缺标记）。workspace 876 passed + 56 ignored；fmt 与 clippy
  （all targets, `-D warnings`）通过。
- 已知偏差：单跳 30 秒超时，不接 `climit` 与重试；没有 `quotes` 媒体
  配额、审计/webhook 事件；`content-type` 精确匹配，带 charset 的响应
  会被拒（与参考实现一致）；图片处理偏差沿用 M64。
- 提交：本批提交（见 `git log -1`）。

---

### 7.164 本轮（2026-11-30，第一百六十三批：backend-rust M66 分块上传会话）

- 目标：补 `create-upload-session` 与 `upload-chunk`，建立分块上传的前
  半段（会话、分片落桶与槽位绑定）；`assemble-file-media-object` 留到
  下一批。
- 参数：`create-upload-session` 只要 `total-chunks`（≥1，超过
  `quotes-upload-chunks-per-session`（默认 20）回
  `restriction/max-quote-reached`）；`upload-chunk` 要 `session-id`、
  `index`（整数，负数也接受，随后判越界）与 multipart `content`
  （`filename`、`size`、可选 `mtype`、`path`）。
- 槽位：`reserve_upload_chunk` 单事务 `FOR UPDATE` 锁会话行，依次判
  会话存在且属于当前 profile、未被消费、索引在 `0..total_chunks`、声明
  大小不超过 `upload-max-chunk-size`（默认 30 MiB）、槽位未被占用，再插
  入 `object_id = NULL` 的占位行。错误码沿用参考实现：
  `invalid-chunk-index`、`chunk-too-large`、`chunk-already-exists`；
  未知会话与已消费会话回 `not-found/object-not-found`（参考实现对未知
  会话会因空指针回 500，这里改成显式 404）。
- 落桶：`FileMediaStore::put_upload_chunk` 写 `upload-session` 桶，不
  参与去重，`touched_at` 取命令时钟 +1 小时
  （`ct/in-future {:hours 1}`）。写入失败或绑定抛错时删掉占位行，客户端
  可在同一会话重试该索引；绑定影响 0 行（会话被并发消费或清理）回
  `object-not-found`，对象留给 touched-gc。
- 数据库：`FileStore` 新增 `create_upload_session`、
  `reserve_upload_chunk`、`link_upload_chunk`、`delete_upload_chunk`；
  `upload_session` 与 `upload_session_chunk` 沿用既有 DDL，没有新迁移。
- 配置：`FileCommands::with_upload_limits` 读
  `quotes-upload-chunks-per-session` 与 `upload-max-chunk-size`；
  `server` 从 `Config` 注入，缺省 20 与 30 MiB。
- 测试：rpc 5 条（会话上限与插入、分片落桶与绑定、五种槽位错误、存储
  失败删占位、绑定丢失回 404）；`pg/tests/live.rs` 新增 1 条
  `#[ignore]`（预留、绑定、重复、越界、超限、他人会话、已消费）；
  workspace 881 passed + 57 ignored；fmt 与 clippy 通过。
- 已知偏差：`quotes/upload-sessions-per-profile` 配额、climit、审计/
  webhook 未接；`assemble-file-media-object` 与对象 GC 的端到端仍未接；
  `upload-chunk` 不要求 `content-type` 是图片（参考实现也不要求）。
- 提交：本批提交（见 `git log -1`）。

---

### 7.165 本轮（2026-11-30，第一百六十四批：backend-rust M67 分块媒体组装）

- 目标：补 `assemble-file-media-object`，把已上传的分片按索引拼成一张图片，
  复用 M64/M65 的图片处理与媒体行写入，闭合分块上传后端链路。
- 参数与权限：`session-id`、`file-id`、`is-local`、`name`（≤250）与
  `mtype`。先验目标文件的编辑关系；只读成员与不可见文件都回
  `not-found/object-not-found`。
- 分片读取：`upload_session_chunks` 先查会话归属与消费状态，再按
  `chunk_index` 顺序 join `storage_object`，只取
  `status = 'valid'` 且未软删的对象。未知会话、他人会话回 `NotFound`，
  已消费会话回 `Consumed`，数量不等于 `total_chunks` 回
  `validation/missing-chunks`；读取失败回 `internal/media-read-failed`。
- 组装：按顺序读取各对象并拼接到一个 buffer，再校验 mtype 属于五种图片、
  拼接后大小不超过 `media-max-file-size`，随后走 `process_image`
  （魔数、尺寸、缩略图与 SVG 净化）。主图和缩略图的落桶逻辑提成
  `store_processed_image`，与 M64/M65 共用。
- 事务：`insert_file_media_object_from_session` 在单事务内确认活文件、
  条件更新 `upload_session.deleted_at`（同时匹配 id/profile 且未消费）、
  插入 `file_media_object` 行、刷新 `file.modified_at` 并清
  `has_media_trimmed`。并发下只有一个请求能消费会话；失败时事务回滚，
  会话仍可重试。该设计把参考实现“读分片时消费”推迟到最终插行事务，
  避免图片处理中途失败后会话已被烧掉。
- 数据库：`FileStore` 增加 `upload_session_chunks` 与
  `insert_file_media_object_from_session`；PG 适配器新增三条 SQL 常量，
  沿用既有 DDL，无新迁移。
- 测试：rpc 3 条（两分片按序拼接并插行、未知/已消费/缺分片错误、
  非法 mtype 与只读成员）；`pg/tests/live.rs` 新增 2 条 `#[ignore]`
  （分片顺序/归属/valid 过滤/消费状态；会话插入只成功一次且落媒体行）。
  workspace 884 passed + 59 ignored；fmt 与 clippy（all targets,
  `-D warnings`）通过。
- 已知偏差：拼接仍整块进内存，未做流式磁盘临时文件；
  `upload-sessions-per-profile` 配额、climit、审计/webhook 未接；
  多出的分片对象留给后续 GC。
- 提交：本批提交（见 `git log -1`）。

---

### 7.166 本轮（2026-11-30，第一百六十五批：backend-rust M68 删除对象任务）

- 目标：把项目、文件、快照、团队与账号删除时排队的
  `delete-object` 接到真实 PG 级联，让 `objects-gc` 的输入不再悬空。
- 服务：新增 `worker::DeleteObject` 与 `PgDeleteObject`。单个任务在
  一个事务内按对象类型软删；snapshot 同时标记 `file_change` 与
  `file_data`，file 标记主行与五张子表，project 下钻其活动文件，
  team 标记字体并下钻活动项目，profile 只下钻 owned teams。
- 参数：`object`、`id` 与 `deleted-at` 必填；snapshot 另要
  `file-id`。未知对象记录 warning 后完成，和 Clojure 的 default
  method 一致。共享文件删除前会 warning 说明 library absorb 尚未
  移植，随后仍按参考实现继续删除，避免把清理链卡死。
- 注册：`penpot_registry` 从 5 条扩到 6 条，新增
  `TASK_DELETE_OBJECT`，并补 worker 分发测试。
- 测试：pg 3 条单测（props 解码、非法值、snapshot 缺 file-id）；
  `pg/tests/delete_object_live.rs` 新增 1 条 `#[ignore]`，验证项目
  删除会软删文件，随后 `objects-gc` 把两行真正清除。workspace
  888 passed + 60 ignored；fmt 与 clippy（all targets, `-D warnings`）
  通过。
- 已知偏差：`server` 仍未启动 worker 运行时，任务需要独立 worker
  消费；library absorb、审计与 broadcast 未接。
- 提交：本批提交（见 `git log -1`）。

---

### 7.167 本轮（2026-11-30，第一百六十六批：backend-rust M69 worker 运行时）

- 目标：让 `delete-object`、`sendmail` 与 webhook 等已注册任务在
  `backend-worker` flag 下真正被消费，不再依赖外部 worker。
- 运行时：新增 `server/src/worker_runtime.rs`。启动时连接
  `redis-uri`，注册 `penpot_registry` 的六条处理器，起 1 个
  dispatcher、`default` 与 `webhooks` 两个 runner pool；并行度读
  `worker-default-parallelism` 与 `worker-webhook-parallelism`，
  队列名用 `worker::task_queue` 生成 `<tenant>:<queue>`，与
  `task.queue` 的存储形状一致。
- 服务装配：`PgTaskRepository` + `RedisTaskQueue`；
  `PgDeleteObject`、`PgObjectsGc`、`PgTasksGc`（默认最小年龄取
  `deletion-delay`）、`PgSessionGc`（cookie 的 idle 与 absolute
  age）、`PgWebhookRunner` 与 `SmtpMailer::from_config`。
- 关闭：HTTP 与 worker 共用一个 `watch` 通道，Ctrl-C 同时停止
  监听器、dispatcher 与两条 runner；主流程等所有句柄结束后再关
  连接池。
- 降级：Redis 不可达时打印错误并继续提供 HTTP，队列任务留给带
  Redis 的部署执行；`disable-backend-worker` 可显式关掉运行时。
- 测试：`server` 新增 2 条单测（默认 `default:default` /
  `default:webhooks` 与 1/1 并行度；`acme` 租户、4 并列、0 归一
  为 1）。workspace 890 passed + 60 ignored；fmt 与 clippy
  （all targets, `-D warnings`）通过。
- 已知偏差：Quartz 定时执行器与 `storage-gc-*` 三类处理器尚未接，
  每日清理任务要在下一批补上。
- 提交：本批提交（见 `git log -1`）。

---

### 7.168 本轮（2026-11-30，第一百六十七批：backend-rust M70 cron 排期与存储 GC 任务）

- 目标：补齐 worker 运行时的另一半：按 Quartz 表排期，并让
  `storage-gc-deleted` / `storage-gc-touched` / `storage-pending-gc`
  三类维护任务真正有处理器。
- 排期：新增 `worker::CronScheduler`。启动时把六条日任务写进
  `scheduled_task`（`on conflict do nothing`，与 Clojure 一致），
  之后按 `next_after_local` 计算下一次触发；每个到期项在
  `SELECT ... FOR UPDATE SKIP LOCKED` 的行锁下直接调用已注册
  处理器，跑完提交并推进下一次。多副本只有一个节点能拿到行。
- 处理器：`worker::StorageGcTasks` 一个 trait 三个方法，注册
  `storage-pending-gc`、`storage-gc-touched`（读 `skip-delay`
  prop）、`storage-gc-deleted`；`penpot_registry` 从 6 条扩到
  9 条，`PENPOT_TASK_NAMES` 与 Clojure registry 契约测试同步。
- 适配：`pg` 新增 `PgCronLock`（行锁事务、把 `statement_timeout`
  与 `idle_in_transaction_session_timeout` 置 0）与
  `PgStorageGcTasks`（复用 `storage::StorageGc` 的三阶段执行器）。
  `server` 按 HTTP 同样的 FS/S3 存储装配 GC 执行器，并把 cron
  循环放进同一个关闭信号。
- 测试：worker 6 条 cron 单测（正常执行并释放、别处持锁跳过、
  处理器失败仍释放、无处理器报告、ensure 写行、六条日任务表）；
  handler 单测扩到 14 条；pg 新增 1 条 `#[ignore]` live 用例，
  验证同一行在第一个节点持锁时第二个节点拿不到。workspace
  900 passed + 61 ignored；fmt 与 clippy（all targets,
  `-D warnings`）通过。
- 已知偏差：`file-gc-scheduler`、`telemetry` 与两条 audit-log
  任务没有处理器，未进排期表；cron 任务在线程里运行，Ctrl-C
  只停循环，不打断已在跑的那一次。
- 提交：本批提交（见 `git log -1`）。

---

### 7.169 本轮（2026-11-30，第一百六十八批：backend-rust M71 WebSocket 通知纵切）

- 目标：把 `/ws/notifications` 挂到可运行服务上，补齐协议的
  两处边界：会话鉴权与团队/文件读权限。
- 鉴权：`ws::WebSocketAuth::profile` 改为 async；`server` 的
  `SocketAuth` 复用 RPC 的 `TokenResolver`，所以 cookie、Bearer
  与 session 行检查跟 HTTP 完全一致，忽略客户端 `session-id`
  查询参数（它是每个标签页的连接 id，不是会话 id）。
- 权限：`SocketAccess` 用 `TeamStore::team_permissions` 判团队、
  `FileStore::file_permissions` 判文件；没有行即拒绝订阅。
- 装配：`build_notifications_router` 连 `redis-uri` 建
  `RedisBusClient`，连不上时打印警告并退回 `InMemoryBus`（单机
  可用），随后与 RPC 路由 merge。
- 测试：`server` 新增 2 条路由单测（缺 `session-id` → 400，无
  cookie → 401，均不触库）；ws 的 identity 测试改 async。
  workspace 902 passed + 61 ignored；fmt 与 clippy（all
  targets, `-D warnings`）通过。
- 已知偏差：`file_permissions` 不区分软删文件；团队组织 id
  （Nitrate）恒为 nil；未接审计与连接指标。
- 提交：本批提交（见 `git log -1`）。

---

### 7.170 本轮（2026-12-01，第一百六十九批：backend-rust M72 实时通知发布端）

- 目标：团队与文件写命令在成功后向 msgbus 发布事件，让 M71 的
  `/ws/notifications` 有真实消息可推。
- 抽象：`rpc::notify` 新增 `Notifier` trait、`NoopNotifier` 与
  `message` 辅助函数；`TeamCommands`、`FileCommands` 都加
  `with_notifier`，默认丢弃，现有测试构造不变。
- 团队：`update-team-member-role` 向成员 topic 发
  `:team-role-change`；`delete-team-member` 先读团队名再发
  `:team-membership-change :change :removed`；`leave-team` 转让
  owner 时向新 owner 发 `:team-role-change :role :owner`。Clojure
  在事务内发布，Rust 改在写成功之后发布，避免回滚也广播。
- 文件：`delete-file` 成功软删后向文件 topic 发 `:file-deleted`
  （带 `file-id` 与 `profile-id`）。
- 装配：`server::ws_runtime` 新增 `BusNotifier`；`notifications_bus`
  先建一条 `RedisBus`，同时交给 WebSocket router 与 RPC 命令，所以
  单节点与多节点都走同一组主题。`build_notifications_router` 改成
  同步函数并接收这条 bus。
- 测试：rpc teams 4 条（角色变更、成员移除、owner 转让、校验失败
  不发布），files 1 条（`file-deleted`），server 1 条（`BusNotifier`
  经 `InMemoryBus` 送达）。workspace 908 passed + 61 ignored；fmt 与
  clippy（all targets, `-D warnings`）通过。
- 已知偏差：组织 owner 被移除时降级为 viewer 的 Nitrate 分支未接；
  审计与前端 F8 客户端仍未接。
- 提交：本批提交（见 `git log -1`）。

---

### 7.171 本轮（2026-12-01，第一百七十批：backend-rust M73 通知通道端到端测试）

- 目标：把 M71 的路由与 M72 的发布端放进同一条自动化链路，不再
  只测单层。
- 装配：`SocketAuth` 改持 `Arc<dyn SessionResolver>`；新增
  `notification_router(bus, auth, access)`，PG 版的
  `build_notifications_router` 装配完 `SocketAuth`/`SocketAccess`
  后转调它，测试可以用假身份与放行策略。
- 测试：`server` 在随机端口起 `axum::serve`，用
  `tokio-tungstenite` 真握手连 `/ws/notifications`；等 profile 订阅
  打开后经 `BusNotifier` 发 `:team-role-change`，断言客户端收到
  同一条 transit 消息（`type` 与 `topic`）。链路不依赖 PG/Redis。
- 依赖：`server` 的 dev-deps 增加 `tokio-tungstenite`（`connect`）与
  `futures-util`；`connect` 特性带入 `data-encoding`，`Cargo.lock`
  因此多一条只走测试路径的条目。
- 验证：server 6 条单测；workspace 909 passed + 61 ignored；fmt 与
  clippy（all targets, `-D warnings`）通过。
- 已知偏差：浏览器两标签页、Clojure/Rust 混合集群与强制断线重连
  仍未自动化（HANDOFF §7 第 3 条）；组织 id 与审计未接。
- 提交：本批提交（见 `git log -1`）。

---

### 7.172 本轮（2026-12-01，第一百七十一批：backend-rust M74 Redis 重连 live 用例）

- 目标：补 DESIGN 第 6 项——pub/sub 连接断开后，仍在订阅的主题要
  自动重开并继续收消息。
- 测试：`ws/tests/redis.rs` 新增一条 `#[ignore]` live 用例：订阅
  唯一主题后，用 `CLIENT KILL TYPE pubsub` 掐掉监听连接，轮询
  `PUBSUB NUMSUB` 等监听从退避中重连并重新订阅，再发布一条
  `join-file`，断言本地订阅者收到。
- 运行方式：`PENPOT_TEST_REDIS_KILL=1` 才执行，且要
  `--test-threads=1`；它会杀掉同一 Redis 上所有 pub/sub 客户端。
  本机已用 `redis://127.0.0.1:6379/15` 实跑通过。
- 验证：`cargo test -p ws` 与 fmt/clippy（all targets,
  `-D warnings`）通过；默认 workspace 用例不受影响。
- 已知偏差：混合 Clojure/Rust 双进程与浏览器两标签页仍未自动化。
- 提交：本批提交（见 `git log -1`）。

---

### 7.173 本轮（2026-12-01，第一百七十二批：backend-rust M75 push-audit-events）

- 目标：接上前端事件采集命令 `push-audit-events`，把事件落到
  `audit_log`；这是审计子系统的第一个写入口。
- 校验：新增 `rpc::commands::audit`。name 最多 250 字符且符合
  ASCII `[\w-]{1,50}`；type 只收 `action`/`identify`/`trigger`；
  props 必须是 map；timestamp 必须是 instant；context 可选。
  时间戳落后或超前 1 小时以上时改用请求时间，并在 context 记
  `:original-tracked-at`。
- 上下文：从请求头收 `x-event-origin`、`user-agent`、
  `x-frontend-version`、`x-external-session-id`，再加 `request-id`
  与 `initiator`（管理 key，或 `app`）。
- 分流：`audit-log` flag 写 `source="frontend"` 的完整行；
  `telemetry` flag 另写 `telemetry:frontend`，props 只留
  keyword→uuid/bool/number，context 只留四个安全键，时间截到天，
  IP 固定 `0.0.0.0`。两个 flag 都关时直接回 204。
- 存储：`pg::PgAuditStore` 逐行写 `audit_log`，`props`/`context`
  用 verbose Transit JSON；`server` 按 flags 注册命令。写失败只记
  日志，不影响 204，与 Clojure 的 `try/catch` 一致。
- 测试：rpc 4 条（正常两行与时间调整、telemetry 裁剪、flag 关闭
  与存储失败、畸形事件 400）。workspace 913 passed + 62 ignored；
  fmt 与 clippy（all targets, `-D warnings`）通过。
- 已知偏差：没有 `db/read-only?` 判定；`ip_addr` 取 `client_ip`，
  缺失回 `0.0.0.0`；行 id 用 v4 而非 Clojure 的 `uuid/next`；本机
  PG 未起，live 写入未验。
- 提交：本批提交（见 `git log -1`）。

---

### 7.174 本轮（2026-12-01，第一百七十三批：backend-rust M76 审计归档与清理）

- 目标：补上 M75 之后的两个维护任务，让 `audit_log` 不再只进不出。
- 归档：`worker::audit` 新增 `AuditLogEvent`、`AuditArchiveSink` 与
  `AuditLogTasks`。归档处理器按 128 行一批循环，发送成功才继续，
  批间停 100ms；目标拒绝时立即停，行保持未归档。
- 存储：`pg::PgAuditTasks` 在事务里用
  `FOR UPDATE SKIP LOCKED` 取最老的未归档行，解码 props/context 后交给
  sink，收到成功再写 `archived_at=now()`；发送失败回滚，不标行。
  `audit-log-gc` 删除所有已归档行，与 Clojure 的
  `DELETE ... WHERE archived_at IS NOT NULL` 一致。旧行的
  `tracked_at`、`ip_addr`、props/context 为空时有回退值。
- 发送端：`server::audit_archive::NexusAuditArchiveSink` 发
  `application/transit+json`，带 `origin` 与
  `x-shared-key: nexus <key>`，只有 204 才算成功；非 204 或网络错误
  记日志并保留分块。配置侧新增 `audit-log-archive-uri`、
  `nexus-shared-key`、`telemetry-uri` 三个键。
- 安全边界：新增 `SsrfPolicy::unrestricted()`，只给部署配置的归档 URI
  使用，对应 Clojure 的 `:skip-ssrf-check? true`；用户输入的 webhook
  仍走原策略。
- 排期：`penpot_cron_entries(include_audit)` 增加两条五分钟任务，
  `audit-log-archive` 在 `0 */5`、`audit-log-gc` 在 `30 */5`。
  只有 `nexus` flag 同时具备 URI 与共享 key 时才注册；仅
  `admin-console` 时打警告并保持关闭，因为 nitrate 分支尚未移植。
- 测试：worker 归档/GC 3 条、任务注册 2 条、cron 1 条；server
  发送端 2 条与开关判定 1 条；pg 1 条 `#[ignore]` live（拒绝不标行、
  接受后标行、GC 删除）。workspace 922 passed + 63 ignored；
  fmt 与 clippy（all targets, `-D warnings`）通过。
- 已知偏差：`admin-console`/nitrate 归档未实现；归档 HTTP 未对真实
  Nexus 实跑；事务在 HTTP 调用期间持有行锁，行为与 Clojure 相同；
  `file-gc-scheduler` 与 `telemetry` 仍无处理器。
- 提交：本批提交（见 `git log -1`）。

---

### 7.175 本轮（2026-12-01，第一百七十四批：backend-rust M77 telemetry 事件发送）

- 目标：把 M75 写入 `telemetry:*` 的事件行批量送到 telemetry 端点，
  并限制缓冲区长度。
- 处理器：新增 `worker::telemetry::TelemetryHandler`。任务的 `send?`
  默认 true，`enabled?` 默认取 `telemetry` flag；关闭时直接完成。
  开启后先删 7 天前的 telemetry 行，再按 10,000 行取批、发送、
  成功后删批，直到空批。`audit-log` flag 开启时只做清理，不发送
  事件，与 Clojure 的分流一致。发送失败立即停，行留在库里。
- 存储：`pg::PgTelemetryTasks` 用 `source LIKE 'telemetry:%'` 取行，
  props/context 解 Transit；`delete_batch` 按 id 删除。
  `instance_id()` 从 `server_prop` 读 `instance-id` 的 Transit UUID。
- 发送端：`server::telemetry::TelemetryHttpSink` 组
  `{"type":"telemetry-events","version":...,"instance-id":...,"events":[...]}`，
  事件含 name/type/source/tracked-at/profile-id/props/context；
  status ≤ 206 算成功。Transit 值转为普通 JSON，keyword 键去掉冒号，
  UUID 用字符串，Instant 用 RFC 3339。端点由部署配置，仍用
  `SsrfPolicy::unrestricted()`。
- 排期：`telemetry` cron 固定注册在 `0 30 */3,23 * * ?`，与
  Clojure 的 entries 一致。
- 测试：worker 4 条（多批发送与删除、拒绝保留、audit-log 模式、
  `send?` 关闭）；server 2 条 JSON 契约（206 成功、207 失败）；
  pg 1 条 `#[ignore]` live（7 天清理、取批、删批）。workspace
  929 passed + 64 ignored；fmt 与 clippy（all targets, `-D warnings`）
  通过。
- 已知偏差：Clojure 的 legacy 聚合报告与“仅订阅邮箱”分支未移植；
  启动后的 0–10 秒随机延迟未移植；payload 的 version 用 crate 版本
  `0.1.0`，不是 Clojure 的完整构建版本；真实 telemetry 端点未实跑。
- 提交：本批提交（见 `git log -1`）。

---

### 7.176 本轮（2026-12-01，第一百七十五批：backend-rust M78 nitrate 审计镜像）

- 目标：补上 M76 留下的 `admin-console` 分支，让审计分块在只有
  nitrate 或同时有 nitrate/Nexus 时都能正确归档。
- 配置：`admin-console-uri`（URI）与 `admin-console-shared-key`
  （字符串）进入 `KNOWN_KEYS`，并提供访问方法。
- nitrate 发送端：`NitrateAuditArchiveSink` 按 `archive_task.clj` 的
  41 个事件名过滤，POST 到 `<admin-console-uri>/api/audit-log`。
  JSON 用 camelCase 键（`profileId`/`createdAt`/`trackedAt`/`ipAddr`），
  带 `x-shared-key`；2xx 成功，4xx/5xx 失败。传输异常最多尝试 3 次。
- 组合发送端：`CompositeAuditArchiveSink` 先发 nitrate，失败就停止，
  分块保持未归档；nitrate 成功后发 Nexus。Nexus 未启用时，nitrate
  成功即可标记分块。
- 排期：`audit-log-archive`/`audit-log-gc` 现在在 `nexus` 或
  `admin-console` 任一配置完整时注册；active flag 缺少 URI 或共享 key
  时启动记录错误并保持关闭。
- 测试：server 新增 nitrate 过滤与 camelCase 契约、5xx 拒绝、
  组合失败停止、无 Nexus 标记 4 条；开关判定改用两种配置组合。
  workspace 933 passed + 64 ignored；fmt 与 clippy（all targets,
  `-D warnings`）通过。
- 已知偏差：未对真实 Admin Console 实跑；nitrate 请求未带
  `x-profile-id`（归档任务本身没有请求身份）；组合失败只会让分块
  下轮重试，不会区分 nitrate 与 Nexus 的错误原因。
- 提交：本批提交（见 `git log -1`）。

---

### 7.177 本轮（2026-12-01，第一百七十六批：backend-rust M79 legacy 遥测报告）

- 目标：补上 `app.tasks.telemetry` 的旧版聚合报告与订阅邮箱兜底，
  让 `telemetry` 任务与 Clojure 的主分支顺序一致。
- worker：新增 `LegacyStats`、`TelemetryLegacyTasks` 与
  `TelemetryLegacySink`。启用 telemetry 时先清理旧行，随机等 0–10 秒，
  发送完整报告，再按 `audit-log` 开关决定是否发送事件批次。发送失败
  只记日志，不阻塞事件批次。
- 关闭 telemetry 时：公开 URI 不是官方实例且存在 newsletter 订阅，
  就只发送版本、实例 id 与邮箱列表。
- PG：一条 CTE 取团队、项目、文件、用户、字体、评论数量，当日
  file-change 与 touched-file 数量，四组平均值/最大值与邮箱域；
  另查认证后端计数与当日 `telemetry:*` 事件计数。
- server：`TelemetryLegacyHttpSink` 组 `telemetry-legacy-report`
  JSON，status ≤206 算成功。保留 Clojure 的键名与
  `total-accomulated-events` 拼写；OS 信息取编译常量与 CPU 数，
  堆内存与系统版本不提供。
- 配置：`telemetry-with-taiga` 进入已知键，`Config::telemetry_excluded`
  按 `public-uri` 主机排除 `penpot.dev`/`penpot.app` 及其子域。
- 测试：worker 新增订阅兜底与官方实例跳过 2 条，config 新增主机
  判定 1 条，server 新增完整报告与 newsletter 报告 2 条，pg 新增
  1 条 `#[ignore]` live。workspace 938 passed + 65 ignored；fmt 与
  clippy（all targets，`-D warnings`）通过。
- 已知偏差：没有 JVM 堆内存与 OS 版本；`user-tz` 只读 `TZ`；真实
  telemetry 端点未实跑；随机延迟在测试中固定为 0。
- 提交：本批提交（见 `git log -1`）。

---

### 7.178 本轮（2026-12-01，第一百七十七批：backend-rust M80 demo 清理任务）

- 目标：补上 `app.tasks.demo-purge`，让演示账号到期后先软删资料，
  再进入现有的 `delete-object` 级联。
- worker：新增 `DemoPurgeTasks` 与 `DemoPurgeHandler`，从
  `profile-id` 读取 UUID；缺失或类型不对时返回可重试失败，不调用服务。
  任务注册表从 12 条扩到 13 条，`PENPOT_TASK_NAMES` 与 Clojure
  registry 契约测试同步。
- PG：`PgDemoPurge` 单事务写 `profile.deleted_at`，再复用
  `enqueue_delete_object` 入队 `delete-object`（`profile`、同一时间戳、
  `acme:default` 队列）。`PgTaskRepository::insert` 抽出通用
  `insert_task`，事务与连接池共用同一段 SQL。
- server：worker 运行时按当前 tenant 装配 `PgDemoPurge`。
- 测试：worker 新增参数缺失与正常转发 2 条单测、注册表调用 1 条集成
  测试；pg 新增 1 条 `#[ignore]` live，覆盖软删与任务行。workspace
  941 passed + 66 ignored；fmt 与 clippy（all targets，`-D warnings`）
  通过。
- 已知偏差：并发重复清理时每次都会再入队一条 `delete-object`，
  与 Clojure 一致；真实 PG live 待 devenv 补跑。
- 提交：本批提交（见 `git log -1`）。

---

### 7.179 本轮（2026-12-01，第一百七十八批：backend-rust M81 上传会话配额）

- 目标：补上 M66 留下的 `quotes-upload-sessions-per-profile` 缺口。
- RPC：`create-upload-session` 在插入前调用
  `FileStore::count_upload_sessions`，达到配置上限就回
  `restriction/max-quote-reached`，`target` 为
  `upload-sessions-per-profile`，并带 `quote` 与 `count`。默认上限 5。
- PG：计数只算 `deleted_at IS NULL` 的会话，与
  `quotes.clj` 的统计口径一致。检查与插入分开，保留 Clojure 的
  先查后写行为。
- 配置：`quotes-upload-sessions-per-profile`、
  `quotes-upload-chunks-per-session` 和 `upload-max-chunk-size`
  从待接入表提升为已知键，默认值分别为 5、20 与 30 MiB；此前这两项
  分块配置在 Rust 侧读不到环境变量覆盖。
- server：`FileCommands` 读配置装配会话上限；测试路由固定为 2。
- 测试：rpc 新增“已有 2 个会话时拒绝新建”1 条；workspace
  942 passed + 66 ignored；fmt 与 clippy（all targets，
  `-D warnings`）通过。
- 已知偏差：检查与插入不在同一事务，与 Clojure 一致；并发请求仍可能
  同时越过上限。
- 提交：本批提交（见 `git log -1`）。

---

### 7.186 本轮（2026-12-01，第一百八十五批：backend-rust M88 fdata 写入器）

- 目标：补 `app.util.blob/encode` 的 Rust 侧，让后续 `create-file`、
  binfile 清理和已删组件能把数据写回。
- Fressian：`fressian::encode` 按 `app.common.fressian` 的 handler
  写 `clj/map`、`linked/map`、`clj/set`、`linked/set`、`clj/vector`、
  `clj/keyword`、`clj/symbol`、`uuid`、`java/instant`、`char`、`uri`
  与 `penpot/pointer-map/v1`、`penpot/objects-map/v2`；
  `Tagged` 按字段数回写。整数一律写 INT + 8 字节大端，字符串用
  STRING + 长度；不写 priority/struct 缓存，Fressian 允许省略。
- 向量：解码端把 `clj/vector`、`clj/list`、`clj/seq` 都折成
  `Value::List`，写回时统一写 `clj/vector`，避免把 Clojure 里需要
  `assoc` 的向量变成 list。
- blob：`fdata::encode` 把 Fressian 负载用 zstd（级别 3）压成 v4，
  头部仍是 `version=4` + 未压缩长度；解码端与 Clojure 都接受。
  负载超过 `max_uncompressed_bytes` 直接拒绝。
- 测试：fdata 新增 6 条（文件形状值 round-trip、指针与对象映射
  round-trip、多斜杠关键字、不可编码值、v4 编解码、超限拒绝）；
  `cargo test -p fdata` 23 passed；fmt 与 clippy（all targets，
  `-D warnings`）通过。
- 已知偏差：未在 JVM 上做字节级互读验证；`bigdec`/`cmap`/`quoted`/
  `with-meta`/`path-data` 暂不编码。
- 提交：本批提交（见 `git log -1`）。

---

### 7.471 本轮（2026-12-03，第四百七十批：backend-rust M376 复制文件 pointer 分片）

- 目标：补 `duplicate-file`/`duplicate-project` 的 pointer-map 分片
  缺口。Clojure 的 `bfc/process-file` 会按 `pages-index` 与
  `components` wrap 指针，再由 `persist-pointers!` 写 `fragment` 行；
  Rust 之前只写一块扁平主 blob，却保留了 `fdata/pointer-map` 特性。
- rpc：`FileCopy` 新增 `fragments`；`prepare_file_copy` 在特性含
  `fdata/pointer-map` 时把每个页值与 `components` 值换成
  `Value::Pointer`，正文各自编码成 fragment blob；指针 id 与 fragment
  id 一致，meta 带 `created-at`。
- PG：`insert_file_copy` 为每个 fragment 写 `file_data` 行，`db`/
  `legacy-db` 写内联 `data`，`storage` 先 `put_file_data` 再写
  `storage-ref-id`；抽出 `insert_file_fragments` 保持函数体长度。
- 测试：rpc files 178 条（`duplicate_file` 6 条，新增分片用例断言
  两个指针、两个 fragment 与页面/组件正文）、rpc lib 360 条、pg lib
  76 条通过；fmt 与 clippy（rpc/pg，all targets，`-D warnings`）通过。
- 已知偏差：未跑 live PG；`duplicate-file` 仍不复制缩略图行，与参考
  实现一致。
- 提交：本批提交（见 `git log -1`）。

---

### 7.470 本轮（2026-12-03，第四百六十九批：backend-rust M375 webhook 事件身份）

- 目标：销 M371 登记的 webhook `profile-id` 偏差。
- 事件：`webhook_events::event_payload` 接收 replace-props 与 actor；
  有 replace-props 时整体替换请求参数，否则结果属性覆盖参数，最后
  统一走 `clean-props`。`profile-id` 先取结果 actor，再回退请求身份。
  router 把审计阶段同一份元数据交给 webhook 阶段。
- 测试：rpc router 37 条（新增 actor 覆盖、replace-props 掩码与
  token 丢弃 1 条）、rpc lib 360 条通过；fmt 与 clippy（rpc，all
  targets，`-D warnings`）通过。
- 已知偏差：webhook 仍不带 `context`，与 Clojure 的
  `process-webhook-event` 参数剔除规则一致；未跑 live PG。
- 提交：本批提交（见 `git log -1`）。

---

### 7.469 本轮（2026-12-03，第四百六十八批：backend-rust M374 注册新建审计）

- 目标：补 `register-profile` 新建 profile 的三个返回分支，沿用 M373
  的 replace-props / context 通道。
- 命令：新建 profile 的 props 取 `profile->props` 并补
  `from-invitation`；未激活分支 context 为 `email-verification`，带邀请
  的激活分支为 `accept-invitation`，普通激活分支为 `login`。三个分支
  actor 都取新 profile id，审计名保持 `register-profile`。
- 测试：rpc registration 22 条（新增未激活、普通激活与邀请激活审计行
  3 条）、rpc lib 360 条通过；fmt 与 clippy（rpc，all targets，
  `-D warnings`）通过。
- 已知偏差：未跑 live PG；webhook 的 profile-id 仍未用 actor 覆盖。
- 提交：本批提交（见 `git log -1`）。

---

### 7.468 本轮（2026-12-03，第四百六十七批：backend-rust M373 注册重试审计）

- 目标：补 `register-profile` 对既有 profile 的审计元数据，覆盖 blocked
  与普通重试两个分支。
- 通道：`CommandResult` 新增 `replace-props` 与 `audit/context`；
  `AuditRecorder`、`build_row`、`build_telemetry_row` 与 router 一并透传。
  有 `replace-props` 时整体替换请求参数，否则沿用参数合并；context
  先放命令值，再让请求字段覆盖同名键，对应 Clojure 的
  `(merge result-context request-context)`。
- 命令：blocked 分支回 `register-profile-retry`，props 取
  `profile->props` 并补 `from-invitation`，context 为
  `ignore-because-blocked`；普通重试按报告与 15 分钟阈值选
  `ignore-because-complaints`、`resend-email-verification` 或 `ignore`，
  props 不带 `from-invitation`，actor 都取 profile id。
- 测试：rpc registration 19 条（新增重发、投诉优先与 blocked 审计行 3
  条）、rpc lib 360 条（新增 replace-props 与 context 合并 2 条）、
  audit 5 条通过；fmt 与 clippy（rpc，all targets，`-D warnings`）通过。
- 已知偏差：未跑 live PG；`create` 分支的审计属性仍未接。
- 提交：本批提交（见 `git log -1`）。

---

### 7.467 本轮（2026-12-03，第四百六十六批：backend-rust M372 import-binfile 审计属性）

- 目标：销 M370 登记的 `import-binfile` 审计缺口。
- 属性：命令结果带 `{file nil, generated-by, referer}`。`file` 置 nil
  用来盖住上传描述参数（路径、文件名、大小），`clean-props` 再把 nil
  丢掉，与 Clojure 的 `::audit/props` 同形。
- 来源：v3 取 manifest 的 `generatedBy` 与 `referer`
  （`ImportWritePlan` 的 `StoredFile` 已带这两个字段）；v1 没有
  manifest，两个键都为空。
- 测试：rpc binfile 32 条（新增一条审计行用例，断言 manifest 值与
  `file` 掩码）、rpc lib 358 条通过；fmt 与 clippy（rpc，all
  targets，`-D warnings`）通过。
- 已知偏差：未跑 live PG；v1 的审计属性只保留 name 与 project-id。
- 提交：本批提交（见 `git log -1`）。

---

### 7.466 本轮（2026-12-03，第四百六十五批：backend-rust M371 verify-token 审计元数据）

- 目标：销 M370 登记的 `verify-token` 两个分支的审计缺口。
- 名称：`CommandResult` 新增 `audit_name`；审计与 webhook 事件先取它，
  再回退命令名（main 模块不加前缀），对应 Clojure 的 `::audit/name`。
- verify-email：结果带 `profile->props` 的九个字段，actor 取 profile
  id，审计名为 `verify-profile-email`。
- change-email：结果带 `{email}`，actor 取 token 里的 profile id，审计名
  为 `update-profile-email`。
- 测试：rpc verify_token 24 条（新增两条审计行用例）、rpc lib 358 条
  （新增审计名覆盖用例）、audit 5 条通过；fmt 与 clippy（rpc，all
  targets，`-D warnings`）通过。
- 已知偏差：webhook 的 `profile-id` 仍取请求身份，未用结果里的
  `::audit/profile-id`；未跑 live PG。
- 提交：本批提交（见 `git log -1`）。

---

### 7.465 本轮（2026-12-03，第四百六十四批：backend-rust M370 邀请删除与访问申请审计属性）

- 目标：继续销 M362 登记的“其余 `::audit/props` 未接”。本批补
  `delete-team-invitation` 与 `create-team-access-request`。
- 邀请：`TeamStore::delete_invitation` 从 `Result<(), Cause>` 改为
  返回被删行 id；PG 的 `DELETE` 加 `RETURNING id`，审计 props 带
  `invitation-id`，与 Clojure 的 `{:invitation-id (:id invitation)}`
  一致。
- 访问申请：`create-team-access-request` 的结果属性带 `request: 1`，
  与 Clojure 的 `::audit/props {:request 1}` 一致。
- 测试：rpc teams 39 条（新增删除邀请审计行用例）、invitations 37 条
  （新增访问申请审计行用例）、rpc lib 357 条、pg lib 76 条通过；
  fmt 与 clippy（rpc/pg，all targets，`-D warnings`）通过。
- 已知偏差：未跑 live PG（`teams_live` 已适配新返回类型）。
- 提交：本批提交（见 `git log -1`）。

---

### 7.464 本轮（2026-12-03，第四百六十三批：backend-rust M369 登录与资料审计属性）

- 目标：继续销 M362 登记的“其余 `::audit/props` 未接”。本批先补
  命令能覆盖审计身份的通道，再接 `login-with-password`、
  `login-with-ldap` 与 `update-profile`。
- 身份：`CommandResult` 新增 `actor`，审计与 webhook 阶段用它覆盖
  请求身份；匿名登录因此能把事件记到刚认证的 profile 上，对应
  Clojure 的 `::audit/profile-id`。
- 属性：新增 `profile_audit_props`，按 `profile->props` 取九个字段
  （id/is-active/is-muted/auth-backend/email/default-team-id/
  default-project-id/fullname/lang）再合并 profile 自带 `props`；
  空值仍由 `clean_props` 丢弃。
- 命令：`complete_login` 同时带属性与 actor，密码登录与 LDAP 登录
  共用；`update-profile` 带同一份属性。
- 测试：rpc login 9 条（新增登录审计行用例）、profile 17 条（新增
  资料审计行用例）、rpc lib 357 条通过；fmt 与 clippy
  （rpc，all targets，`-D warnings`）通过。
- 已知偏差：`verify-token` 的两个分支与 `delete-team-invitation`、
  `import-binfile`、`create-team-access-request` 尚未接；未跑 live PG。
- 提交：本批提交（见 `git log -1`）。

---

### 7.463 本轮（2026-12-03，第四百六十二批：backend-rust M368 团队与邀请审计属性）

- 目标：继续销 M362 登记的“其余 `::audit/props` 未接”。本批补
  `create-team`、`create-team-invitations` 与
  `create-team-with-invitations` 三条命令。
- 团队：`create-team` 的结果属性带 `id`，与 Clojure 的
  `with-meta ... {::audit/props {:id (:id team)}}` 一致。
- 邀请：`create-team-invitations` 带实际创建的邀请数
  （`invitations`），`create-team-with-invitations` 带随团队写入的
  邀请行数；两者都取准备阶段的真实行数，不含被跳过或去重的地址。
- 测试：rpc teams 新增 1 条审计行用例（38 条通过），rpc invitations
  新增 2 条（36 条通过），rpc lib 357 条通过；fmt 与 clippy
  （rpc，all targets，`-D warnings`）通过。
- 已知偏差：测试辅助新增可选 `AuditRecorder` 参数，未接 live PG。
- 提交：本批提交（见 `git log -1`）。

---

### 7.462 本轮（2026-12-03，第四百六十一批：backend-rust M367 文件审计属性）

- 目标：继续销 M362 登记的“其余 `::audit/props` 未接”。本批补
  `rename-file`、`set-file-shared` 与 `delete-file` 三条命令。
- 文件：`rename-file` 的结果属性带 `project-id`、`created-at`、
  `modified-at`；`set-file-shared` 带 `name`、`project-id`、
  `is-shared`；`delete-file` 带 `project-id`、`name`、`created-at`、
  `modified-at`。三条都与请求参数合并后写审计与 webhook。
- 存储：`RenamedFile` 与 `FileSharedRow` 增加 `project_id`；新增
  `DeletedFileAudit`，`FileStore::delete_file` 从 `bool` 改为
  `Option<DeletedFileAudit>`，PG 的软删 `UPDATE` 用 `RETURNING`
  一次取回审计字段，与 Clojure 同事务读一致。
- 测试：rpc files 新增 3 条审计行用例，共 177 条通过；pg lib 76 条、
  rpc lib 357 条通过；fmt 与 clippy（rpc/pg，all targets，
  `-D warnings`）通过。测试辅助改为把 `AuditRecorder` 挂到路由，
  只覆盖本批命令，避免给 update-file 的既有审计用例多写一行。
- 已知偏差：`delete-file` 的返回体仍是 204，审计属性只在元数据里；
  未跑 live PG（`live.rs` 的 `delete_file` 断言已改为新返回类型）。
- 提交：本批提交（见 `git log -1`）。

---

### 7.461 本轮（2026-12-03，第四百六十批：backend-rust M366 项目与字体审计属性）

- 目标：继续销 M362 登记的“其余 `::audit/props` 未接”。本批补
  `rename-project`、`delete-project`、`delete-font` 与
  `delete-font-variant` 四条命令。
- 项目：`rename-project` 先读项目行，结果属性带 `team-id` 与
  `prev-name`；`delete-project` 带 `team-id`、`name`、`created-at`、
  `modified-at`，与参考实现一致。
- 字体：`delete-font` 带 `id`、`team-id`、字族名与 `profile-id`；
  `delete-font-variant` 先读变体行，带 `font-family` 与 `font-id`。
- 测试：rpc projects 新增 2 条审计行用例（过滤登录事件后断言
  props），projects 24 条、fonts 25 条、rpc lib 357 条通过；fmt 与
  clippy（rpc，all targets，`-D warnings`）通过。
- 已知偏差：字体两条命令只跑现有行为用例，未单测审计行；读取行与
  写入仍分两步，与 Clojure 的事务内读不同；未跑 live PG。
- 提交：本批提交（见 `git log -1`）。

---

### 7.460 本轮（2026-12-03，第四百五十九批：backend-rust M365 复制项目库关系重映射）

- 目标：修 M364 记下的库关系偏差。Clojure 的 `duplicate-file` 把
  `file_library_rel` 两端都过同一张索引；`duplicate-project` 时库文件
  也在项目里，关系必须指向副本。Rust 之前用 SQL 原样复制，仍指原文件。
- rpc：新增 `FileLibraryRelation` 与 `FileStore::file_library_relations`
  （默认从 `file_library_ids` 推导、时间戳为空）；`FileCopy` 带
  `libraries`，`prepare_file_copy` 用共享索引重映射 `library_file_id`
  并保留 `synced_at`。
- PG：`insert_file_copy` 从 SQL 直接复制改为按行插入关系与同步行，
  `synced_at` 缺失时回退复制时间；`PgFileStore` 实现关系查询
  （`file_library_rel` 左连 `file_library_sync`，毫秒输出）。
- 测试：rpc files 新增 1 条两文件项目用例（A 依赖 B，副本 A 必须
  指向副本 B 且保留同步时间）；`duplicate_project` 6 条、files 174 条、
  rpc lib 357 条、pg lib 76 条通过；fmt 与 clippy（rpc/pg，all targets，
  `-D warnings`）通过。
- 已知偏差：未跑 live PG；关系只在复制时读取，复制后到提交之间的新增
  依赖不在快照内，与 Clojure 一样。
- 提交：本批提交（见 `git log -1`）。

---

### 7.459 本轮（2026-12-03，第四百五十八批：backend-rust M364 复制项目共享索引）

- 目标：修 `duplicate-project` 的跨文件引用。Clojure 在一个
  `bfc/*state*` 索引里同时登记项目与全部文件，`process-file` 重链时
  会把文件 A 指向文件 B 的引用改成指向副本 B；Rust 之前逐文件复制，
  每个文件各建一张只含自身 id 的索引，跨文件引用仍指向原文件。
- rpc：`prepare_file_copy` 增加共享 `index` 参数；`duplicate-project`
  先为项目内每个文件预分配新 id，再逐个准备副本；`duplicate-file`
  仍传空表，由准备函数生成自身 id。媒体 id 继续写入同一索引。
- 测试：rpc files 新增 1 条：两文件项目里 A 的图形 `component-file`
  指向 B，复制后必须等于副本 B 的 id；`duplicate_project` 5 条、
  files 173 条、rpc lib 357 条通过；fmt 与 clippy（rpc，all targets，
  `-D warnings`）通过。
- 已知偏差：库关系行（`file_library_rel`）仍按源 id 原样复制，
  跨文件库关系待下一批；未跑 live PG。
- 提交：本批提交（见 `git log -1`）。

---

### 7.458 本轮（2026-12-03，第四百五十七批：backend-rust M363 评论审计属性）

- 目标：继续销 M34 登记的“评论审计未接”。Clojure 的
  `create-comment-thread` 与 `create-comment` 用
  `vary-meta ... ::audit/props <row>`，把整行结果作为审计与
  webhook 属性。
- rpc：两条命令在返回结果时用 M362 的 `CommandResult::with_props`
  挂同一份行映射，与响应体一致；审计与 webhook 阶段按
  `(merge params result-props)` 处理。
- 测试：rpc comments 14 条通过（响应体断言保持不变）；fmt 与
  clippy（rpc，all targets，`-D warnings`）通过。
- 已知偏差：属性与响应共用同一份 map，未单独加审计行断言；评论
  邮件、配额以外的 webhook 负载仍未做 live 验证。
- 提交：本批提交（见 `git log -1`）。

---

### 7.457 本轮（2026-12-03，第四百五十六批：backend-rust M362 命令级审计属性）

- 目标：补 `create-file` 的审计与 webhook 事件属性。Clojure 的
  `::create-file` 用 `vary-meta` 给结果挂
  `::audit/props {:team-id team-id}`，审计与 webhook 取
  `(merge params result-props)`；Rust 的中间件只看请求参数。
- rpc：`CommandResult` 新增 `props` 与 `with_props`；
  `AuditRecorder::record`、`build_row`、`build_telemetry_row` 接受
  结果属性并覆盖同名参数后再走 `clean-props`；webhook
  `event_payload` 用同一份合并结果。router 在命令成功后把结果属性
  同时交给审计与 webhook 两个阶段。
- 命令：`create-file` 返回结果时带上 `team-id`，与参考实现的
  `::audit/props` 一致。
- 测试：rpc lib 357 条（新增合并覆盖与 `create-file` 属性 2 条）、
  audit 5 条、`create_file` 19 条通过；fmt 与 clippy
  （rpc/server，all targets，`-D warnings`）通过。
- 已知偏差：只有 `create-file` 接了结果属性；评论、邀请、团队等
  其余带 `::audit/props` 的命令仍只写请求参数，后续按需补。
- 提交：本批提交（见 `git log -1`）。

---

### 7.456 本轮（2026-12-03，第四百五十五批：backend-rust M361 评论线程页面名）

- 目标：补掉 M34 登记的偏差。Clojure 的评论命令先调
  `bfc/get-file`，把 `[:pages-index page-id :name]` 缓存进
  `comment_thread.page_name`；Rust 侧一直写 `NULL`。
- rpc：新增 `CommentFileData` trait 与 `FilePageNames` 实现，内部走
  `file_bundle` + `read_file_data_for_analytics`，与 `get-file`
  共用迁移、写回与指针解析口径。`CommentCommands` 构造时接收该
  依赖；`create-comment-thread` 在插入前取页面名，
  `create-comment` 与 `update-comment` 在改线程时刷新它。
  `NewThread`/`NewComment`/`CommentStore::update_comment` 增加
  `page_name` 参数。
- PG：线程 INSERT 从硬编码 `NULL` 改为绑定参数；创建评论与编辑
  评论的线程 `UPDATE` 都写 `page_name`，与参考实现的
  “同值也写”语义一致。
- server：评论注册处额外构造一份配置了 writer 的 `PgFileStore`，
  与文件命令共用同一读路径。
- 测试：rpc comments 14 条（新增评论刷新页面名、页面名取值 2 条）、
  rpc lib 355 条、pg lib 76 条通过；fmt 与 clippy（rpc/pg/server，
  all targets，`-D warnings`）通过。
- 已知偏差：`page-name` 查询与线程写入不在同一事务，与 Clojure
  一样存在读后写窗口；未跑 live PG。
- 提交：本批提交（见 `git log -1`）。

---

### 7.455 本轮（2026-12-03，第四百五十四批：backend-rust M360 分享链接 fragment 迁移）

- 目标：补掉 M357 登记的偏差。Clojure 的 `check-fragment-scope!` 先调
  `bfc/get-file :read-only? true`，旧文件会先迁移再算可用指针集合。
- rpc：`read_file_data` 增加 `realize` 开关；`get-file`、`get-page` 与
  统计路径仍走原有的按 feature realize 逻辑，fragment 范围检查传
  `false`，模拟 `bfc/get-file` 不主动 realize 的行为。旧文件仍走
  迁移分支（迁移内部会 realize），结果不写回。
- 测试：rpc files 新增 1 条（带 `fdata/pointer-map` 的旧文件走分享
  链接读 fragment，断言不持久化迁移，并按参考顺序在迁移后回
  not-found）；fragment 4 条与 files 全量 172 条通过；fmt 与 clippy
  （rpc，all targets，`-D warnings`）通过。
- 已知偏差：参考实现迁移后会丢掉指针 id，导致旧文件的分享链接
  fragment 检查回 404；本实现按同一顺序复刻，未做行为修正。
- 提交：本批提交（见 `git log -1`）。

---

### 7.454 本轮（2026-12-03，第四百五十三批：backend-rust M359 缩略图 props）

- 目标：补掉 `create-file-thumbnail` 不保存 `props` 的偏差。Clojure 用
  `(or (:props params) {})` 取参数，再以 `db/tjson` 写
  `file_thumbnail.props`。
- rpc：命令多读一个可选的 `props` 参数（`ParamKind::Any`），缺省或
  `nil` 归一为空 map；`FileStore::upsert_file_thumbnail` 增加
  `props: &Value`，由存储层决定编码。
- PG：`SQL_UPSERT_FILE_THUMBNAIL` 的 `props` 从固定 `'{}'::jsonb`
  改为 `$5::text::jsonb`，绑定 `transit::encode_verbose(props)`；插入与
  冲突更新都写同一份值。
- 测试：rpc 新增 1 条（JSON 请求带 map，断言记录到 fake 的 props），
  原上传测试断言缺省为空 map；`create_file_thumbnail` 3 条与 files
  全量 171 条通过；fmt 与 clippy（rpc/pg，all targets，
  `-D warnings`）通过。pg live 用例改为传 props 并按 transit 解码
  断言。
- 已知偏差：未跑 live PG；multipart 请求里的 `props` 仍是字符串，
  与 Clojure 的 multipart 行为一致。
- 提交：本批提交（见 `git log -1`）。

---

### 7.453 本轮（2026-12-03，第四百五十二批：backend-rust M358 审计跳过清单）

- 目标：补掉审计中间件对所有命令都落库的偏差。Clojure 只对未标
  `::audit/skip true` 的命令写 `audit_log`。
- rpc：`registry` 增加 `AUDIT_SKIP_COMMANDS` 七项
  （`create-file-thumbnail`、`create-file-object-thumbnail`、
  `delete-file-object-thumbnail(s)`、`get-environment-data`、
  `get-enabled-flags`、`push-audit-events`），注册时把 `audit` 置
  false；其余命令仍沿用默认 true。
- 测试：registry 新增 1 条断言七个命令都不写审计、`create-file` 仍写；
  rpc lib 354 条、audit 5 条通过；fmt 与 clippy（rpc，all targets，
  `-D warnings`）通过。
- 已知偏差：只按命令名跳过，未建模 module 级别的审计元数据；未跑
  live PG。
- 提交：本批提交（见 `git log -1`）。

---

### 7.452 本轮（2026-12-03，第四百五十一批：backend-rust M357 页面读取只读迁移）

- 目标：补掉 M43 登记的 `get-page` 不跑迁移偏差。Clojure 用
  `bfc/get-file ... :read-only? true`，旧文件会迁移但不会写回。
- rpc：`get-page` 改走 `read_file_data`（不调用持久化），页面从迁移后
  的数据读取；`check-file-features` 改用迁移返回的 features，顺序仍是
  先查客户端声明。只读路径保持 `read-only?` 语义，不写
  `file`/`file_data`/`file_migration`。
- 测试：rpc files 新增 1 条（旧文件迁移后仍能取到页，且迁移未被
  持久化），`get-page` 5 条与 files 全量 170 条通过；fmt 与 clippy
  （rpc，all targets，`-D warnings`）通过。
- 已知偏差：分享链接的 fragment 范围检查仍直接解码、未迁移；未跑
  live PG。
- 提交：本批提交（见 `git log -1`）。

---

### 7.451 本轮（2026-12-03，第四百五十批：backend-rust M356 团队共享文件读时迁移）

- 目标：补掉 M49 登记的团队共享文件摘要缺口。Clojure 的
  `get-team-shared-files` 逐行调用 `get-file-with-summary`，其非缓存
  分支同样经过 `bfc/get-file`，旧文件应先迁移再算摘要。
- rpc：`cached_library_summary` 改用
  `read_file_data_for_analytics`，缓存未命中时才迁移并写回；命中缓存
  仍直接返回，保持参考实现的短路顺序。原 `load_realized_file_data`
  已无调用者，删掉，避免留下不迁移的兼容入口。
- 测试：rpc files 新增 1 条（旧文件在 `library-summary` 计算前迁移并
  写回版本），团队共享文件 5 条与 files 全量 169 条通过；fmt 与
  clippy（rpc，all targets，`-D warnings`）通过。
- 已知偏差：未跑 live PG；缓存命中时不会触发迁移，与 Clojure 一致。
- 提交：本批提交（见 `git log -1`）。

---

### 7.450 本轮（2026-12-03，第四百四十九批：backend-rust M355 文件摘要读时迁移）

- 目标：补掉 M47 登记的 `get-file-summary` 迁移缺口。Clojure 的
  `get-file-with-summary` 非缓存分支同样调 `bfc/get-file`，旧文件会
  先迁移再计算库摘要。
- rpc：`get-file-summary` 改走 M354 新增的
  `read_file_data_for_analytics`，与统计共用迁移、写回与指针解析
  口径；`file_permissions` 仍需文件读关系，缓存分支仍未接。
- 测试：rpc files 新增 2 条（旧文件迁移并断言写回版本与 86 条迁移；
  当前文件不写回），files 全量 168 条通过；fmt 与 clippy（rpc，
  all targets，`-D warnings`）通过。
- 已知偏差：`redis-cache` 摘要缓存未接；`get-team-shared-files`
  仍走 `load_realized_file_data`，未迁移；未跑 live PG。
- 提交：本批提交（见 `git log -1`）。

---

### 7.449 本轮（2026-12-03，第四百四十八批：backend-rust M354 文件统计读时迁移）

- 目标：补掉 M46 登记的 `get-file-stats` 迁移缺口。Clojure 的
  `get-file-stats` 先调 `bfc/get-file`，旧文件会先迁移再统计。
- rpc：抽出 `read_file_data_and_persist` 供 `get-file` 与统计共用；
  `get-file-stats` 改走新增的 `read_file_data_for_analytics`。旧文件
  按链接库迁移并把结果写回 `file`/`file_data`/`file_migration`；当前
  文件仍在 `pmap/*load-fn*` 口径下解析指针后再统计，不做 feature
  校验（参考命令也没有 `:features` 参数）。
- 测试：rpc files 新增 2 条（旧文件迁移并断言写回版本与 86 条迁移；
  当前文件不写回），`stats_files` 夹具改为当前版本；files 全量 166
  条通过；fmt 与 clippy（rpc，all targets，`-D warnings`）通过。
- 已知偏差：迁移写法沿用 M351/M348 的存储后端策略，`storage` 上传
  后回滚仍会留下待 GC 的孤儿对象；未跑 live PG。
- 提交：本批提交（见 `git log -1`）。

---

### 7.448 本轮（2026-12-03，第四百四十七批：backend-rust M353 fragment 回包字段）

- 目标：修正 `get-file-fragment` 的回包字段，与 Clojure 的
  `schema:file-fragment` 对齐。
- rpc：解码后的 fragment 改放在 `:content`，不再使用 `:data`。
  Clojure 的 `get-file-fragment` helper 只把 `file-data.data` 解码后
  放进 `content`，前端类型也按这个字段读取。
- 测试：`cargo test -p rpc --test files get_file_fragment` 3 条通过
  （内联 blob、storage blob、分享链接页范围）；fmt 与 clippy
  （rpc，all targets，`-D warnings`）通过。
- 已知偏差：fragment 仍不做 pointer/objects realize，与参考实现一致。
- 提交：本批提交（见 `git log -1`）。

---

### 7.447 本轮（2026-12-03，第四百四十六批：backend-rust M352 复制文件后端与元数据）

- 目标：让 `duplicate-file`/`duplicate-project` 按配置的
  `file-data-backend` 写副本，并保留源 `file_data.metadata`。
- rpc：`FileBundleRow` 与 `FileCopy` 新增 `metadata`；准备副本时去掉
  源 `storage-ref-id`，避免把旧对象引用带到新文件。
- PG：文件 bundle 查询补 `metadata`；`insert_file_copy` 接收后端与
  writer，`storage` 上传新 blob 后写对象 id，`db`/`legacy-db` 写
  内联 `data` 与元数据。`PgProjectStore` 增加同一套配置，server 在
  装配项目 store 时传入 writer 与后端。
- 测试：rpc `duplicate_*` 9 条、viewer 5 条、pg lib 76 条通过；
  新增 1 条 `#[ignore]` live 用例，断言复制后的 storage 后端、
  对象 id、`generated-by` 与迁移行；fmt 与 clippy
  （rpc/pg/server，all targets，`-D warnings`）通过。
- 已知偏差：live 用例待 devenv 补跑；`storage` 分片与缩略图复制
  仍未接。
- 提交：本批提交（见 `git log -1`）。

---

### 7.446 本轮（2026-12-03，第四百四十五批：backend-rust M351 存储后端读时迁移）

- 目标：补掉 M348 登记的 `storage` 后端不写回偏差，让读时迁移在
  对象存储配置下也能持久化。
- PG：`persist_read_migration` 不再按源行后端直接返回 false，而是按
  服务配置的 `file-data-backend` 选择写入口。`storage` 用
  `FileDataWriter::put_file_data` 上传新 blob，再把对象 id 写进
  `file_data.metadata.storage-ref-id`；`db`/`legacy-db` 仍写内联
  `data`。文件行、迁移行与主数据仍在同一事务提交。
- 测试：新增 1 条 `#[ignore]` live 用例，插入 storage 主数据后调用
  读时迁移，断言返回对象 id、`data` 为空、版本与迁移行已更新；
  pg lib 76 条通过；fmt 与 clippy（pg，all targets，
  `-D warnings`）通过。
- 已知偏差：live 用例待 devenv 补跑；对象上传后事务回滚会留下
  待 GC 的孤儿对象；`storage` 分片复制仍未接。
- 提交：本批提交（见 `git log -1`）。

---

### 7.445 本轮（2026-12-03，第四百四十四批：backend-rust M350 复制文件迁移）

- 目标：补掉 M94 登记的 `duplicate-file` 迁移缺口。复制旧文件时
  先跑文件迁移，再把完整的 `file_migration` 集合写进副本。
- rpc：`FileCopy` 新增 `migrations`；`prepare_file_copy` 在解码
  之后按 `need_migration` 判断，旧文件先加载链接库并调用
  `migrate_file_with_libraries`，回写新版本、迁移集合与迁移带来的
  features，然后才做 id 重链与编码。`duplicate-project` 复用同一
  准备函数，因此项目复制也走这条路径。
- PG：`insert_file_copy` 在同一事务里按 `unnest(text[])` 写
  `file_migration`，与读时迁移共用同一条去重插入语句。
- 测试：rpc files 新增 1 条旧版本复制用例，断言副本版本为当前值、
  迁移集合补齐 86 条、数据去掉 `version` 且换上新 id；
  `duplicate_file` 5 条与 files 全量 164 条通过；fmt 与 clippy
  （rpc/pg，all targets，`-D warnings`）通过。
- 已知偏差：缩略图重建、审计事件与 webhook 仍未接；`storage`
  后端只读复制尚未补写入口；未跑 live PG。
- 提交：本批提交（见 `git log -1`）。

---

### 7.444 本轮（2026-12-03，第四百四十三批：backend-rust M349 建文件团队特性回写）

- 目标：补掉 M90 登记的 `create-file` 偏差，把客户端带来的
  no-migration 特性按 Clojure 的做法并回团队 `features`，并在事务内
  对团队行加锁避免并发丢失更新。
- 实现：`NewFile` 带 `team_id`；`rpc::commands::update_file` 的
  `team_feature_update` 公开复用（缺什么补什么，排除
  `no-team-inheritable-features`，无事可做回 `None`）；
  `PgFileCreateStore::create_file` 在锁项目后锁团队行，重读
  `features` 并只在有新增时 UPDATE，再插文件、迁移行、主数据与
  owner 关系。
- 测试：rpc lib 新增 3 条纯函数用例；`cargo test -p rpc --test files
  create_file` 18 条通过（写回调用断言团队 id）；rpc files 全量 163
  条通过；fmt 与 clippy（rpc/pg，all targets，`-D warnings`）通过。
- 已知偏差：审计事件与 webhook 仍未接；未跑 live PG。
- 提交：本批提交（见 `git log -1`）。

---

### 7.443 本轮（2026-12-03，第四百四十二批：backend-rust M348 读取时迁移写回）

- 目标：补掉 M347 登记的“迁移只在内存返回”偏差，让 `get-file`
  读取旧文件时像 Clojure `bfc/get-file` 一样写回迁移结果。
- 实现：`FileStore` 新增 `persist_read_migration`，默认回 false；
  `ReadFileData` 带 `migrated` 标记，`get-file` 只在真正迁移时调用。
  PG 在单事务里锁活文件行并重查 `version`/迁移集合，若已被并发请求
  迁移就跳过；否则更新 `file.version` 与 `features`，按
  `file_migration` 去重插入，再用 `fdata::encode` 覆盖主
  `file_data` 行（`db`/`legacy-db`），保留原 `modified_at`。
- 存储后端：`storage` 后端暂无写入口，返回 false 并记警告，等后续
  接入对象存储写入。
- 测试：rpc files 163 条通过（新增当前版本不写回用例；旧文件用例
  断言写回 file-id、版本、迁移集合与 features）；fmt 与 clippy
  （rpc/pg，all targets，`-D warnings`）通过。
- 已知偏差：`storage` 后端不写回；未跑 live PG。
- 提交：本批提交（见 `git log -1`）。

---

### 7.442 本轮（2026-12-03，第四百四十一批：backend-rust M347 读取时迁移）

- 目标：对齐 Clojure `bfc/get-file`，让 `get-file` 读到旧版本文件时
  先迁移再返回，不再把待迁移文件直接交给客户端。
- 实现：`FileStore` 新增 `file_library_ids`，PG 委托
  `LibraryStore::library_dependencies` 做递归库遍历；`get-file` 用
  `need_migration(version, migrations)` 判断，旧文件先
  `decode_realized_file`、补 `:id`，再按链接库调用
  `migrate_file_with_libraries`，回写 `data`/`version`/`migrations`
  与迁移带来的 features；当前版本文件仍走客户端 feature 决定的
  realize 路径。解码与迁移分支抽成 `read_file_data`，保持函数可读。
- 测试：`cargo test -p rpc --test files` 162 条通过（新增旧文件读取
  迁移用例，bundle 夹具改为当前版本并带全量迁移）；`cargo test -p pg
  --lib` 76 条通过；fmt 与 clippy（rpc/pg，all targets，
  `-D warnings`）通过。
- 已知偏差：迁移只在内存中返回，尚未写回 `file`/`file_data`/
  `file_migration`；未跑 live PG。
- 提交：本批提交（见 `git log -1`）。

---

### 7.441 本轮（2026-12-03，第四百四十批：backend-rust M346 迁移读取链接库）

- 目标：让 `update-file` 的迁移步骤拿到
  `get-resolved-file-libraries` 的库数据，补掉“只有验证 flag 打开时
  才加载库”的偏差。
- 实现：新增 `rpc::file_update::libraries_required`，迁移待执行或任一
  验证 flag 打开时返回真；PG 适配器先算
  `need_migration(version, migrations)`，需要时调用 `load_libraries`，
  迁移与引用完整性校验共用同一份 `Libraries`，与 Clojure
  `update-file-data!` 在 `fmg/migrate-file libs` 前解析库的顺序一致。
- 测试：rpc lib 350 条（新增 3 条判定用例）、pg lib 76 条通过；
  fmt 与 clippy（rpc/pg，all targets，`-D warnings`）通过。
- 已知偏差：导入路径在参考实现里同样是空库集合（relations 要等所有
  文件保存后才写），因此不改；`get-file` 读路径仍不执行迁移；未跑
  live PG。
- 提交：本批提交（见 `git log -1`）。

---

### 7.440 本轮（2026-12-03，第四百三十九批：backend-rust M345 导入文件 schema 校验）

- 目标：把 `save-file!` 的 schema 步骤接到 binfile 导入与模板克隆，
  补掉 M344 登记的 `file-schema-validation` 偏差。
- 实现：`BinfileImportCommands` 与 `CloneTemplateCommands` 新增
  `with_file_schema_validation(strict, soft)`，共享
  `ImportSchemaValidation`；v1/v3 管线在 `apply_file_migrations` 之后
  调用 `validate_imported_files`：strict 用
  `fileschema::schema_invalid`（`assertion/data-validation`）中止导入，
  soft 只 `tracing::error!` 后继续；`server` 按
  `file-schema-validation`/`soft-file-schema-validation` 两个 flag 接线。
- 测试：rpc binfile 31 条（新增 strict 中止、soft 放行、无 flag 放行、
  clone strict 中止 4 条）、rpc lib 347 条通过；fmt 与 clippy
  （rpc/server，all targets，`-D warnings`）通过。
- 已知偏差：v3 无条件的 `ctf/check-file`（整条 file 记录）未移植，
  Rust 侧由类型保证必需字段；校验的是自写 schema 子集；未跑 live PG。
- 提交：本批提交（见 `git log -1`）。

---

### 7.439 本轮（2026-12-03，第四百三十八批：backend-rust M344 导入时文件迁移）

- 目标：关掉 binfile 导入登记的偏差，让 v1/v3 导入都走
  `process-file` 的迁移步骤，导入文件直接落到当前 `file.version` 并
  记录迁移。
- 实现：`StoredFile` 新增 `migrations` 字段；命令新增
  `apply_file_migrations`，对每个写计划文件调用
  `file_migrations::migrate_file`（空历史按声明版本合成 legacy 集合），
  回写 `data`、`version` 与迁移集合，并合并迁移带来的 features；
  v1 与 v3 两条管线都在合并团队 features 之前执行。PG
  `write_import` 在写 `file_data` 后按
  `INSERT ... unnest(text[]) ON CONFLICT DO NOTHING` 写
  `file_migration` 行。
- 测试：rpc binfile 27 条（v1/v3 用例断言 `version` 为 67、迁移条数
  等于全部可用迁移、data 不再带 `version` 键）、binfile 122 条、
  rpc lib 347 条、pg lib 76 条通过；fmt 与 clippy（binfile/rpc/pg，
  all targets，`-D warnings`）通过。
- 已知偏差：迁移使用空的库集合，跨文件组件引用不解析；未跑 live PG；
  文件 schema 校验（`file-schema-validation` flag）仍未接。
- 提交：本批提交（见 `git log -1`）。

---

### 7.438 本轮（2026-12-03，第四百三十七批：backend-rust M343 binfile v1 导入）

- 目标：让 `import-binfile` 与 `clone-template` 接受 v1 binfile；v2
  仍按 `unsupported-version` 拒绝。
- 实现：新增 `crates/binfile/src/v1.rs`：17 字节头（mark/magic/
  version）后接 zstd 流，四个 label 段（metadata/files/rels/
  sobjects）按 mark 1/2/3/4/5 与 Fressian 对象解码，对象用
  `fdata::decode_fressian`；文件段解析出元数据、`data`、media 行与
  thumbnails 行。`plan_write` 为新文件与 media 行分配新 UUID；
  `stored.rs` 抽出 `process_file_data`（v3 共用），重映射
  `pages-index`/`components`/`media`/`colors`、去掉 `:recent-colors`
  与 nil 槽。命令新增 `run_import_v1`：按缩略图 media-id 选择
  `file-object-thumbnail`/`file-media-object` 桶上传对象，合并团队
  features 后写事务；`ImportOutcome` 用 `plan: None` 表示 v1，
  `import_events` 改为从写计划生成事件。
- 测试：binfile 122 条（新增 6 条 v1 用例）、rpc binfile 27 条
  （新增 v1 导入、损坏 v1、v1 模板克隆，版本拒绝只留 v2）、rpc lib
  347 条、pg lib 76 条通过；fmt 与 clippy（binfile/rpc，all targets，
  `-D warnings`）通过。
- 已知偏差：v2 仍不支持；v1 不跑文件迁移、不写导出元数据；
  媒体行缺存储对象时报 `invalid-binfile-v1`（参考实现回退旧 id）；
  未跑 live PG。
- 提交：本批提交（见 `git log -1`）。

---

### 7.437 本轮（2026-12-03，第四百三十六批：backend-rust M342 binfile 外部库解析）

- 目标：让 v3 `import-binfile` 解析 manifest 的 `externalLibraries`，
  自动链接唯一可编辑的共享库，并在 `end` 事件回真实 `resolution`。
- 实现：`crates/binfile` 拆出共享的 `relink`（`relink_refs`/
  `relink_media`/`relink_colors`/`lookup`）与 `resolution`
  （`Resolution`/`DoneEntry`/`PendingEntry`/`SharedLibraryFile`），按
  导入文件聚合 `done`/`pending`；`stored_file` 改为接收完整 ID 索引，
  导入数据重映射 `pages-index`、`components`、`media`、`colors` 与
  `tokens-source`。`BinfileImportStore` 新增 `shared_files_by_slug` 与
  `file_can_edit`，PG 按团队 slug 查共享文件并校验编辑权限。
  `run_import` 只有一个候选且可编辑时自动链接，把外部库旧 ID 并入
  `file_ids`（`component-file` 因此指向目标库），追加
  `file-library-rel`；`end` 事件输出 `resolution`。
- 测试：binfile 116 条（新增 4 条 resolution 用例）、rpc binfile 24 条
  （新增自动链接、多候选待选、无编辑权限、无匹配四类）、rpc lib
  347 条、rpc files 161 条、pg lib 76 条通过；fmt 与 clippy
  （binfile/rpc/pg，all targets，`-D warnings`）通过。
- 已知偏差：未跑 live PG；`link-later` 只回 `pending` 候选，不写同步
  状态；`clone-template` 仍忽略 `resolution`。
- 提交：本批提交（见 `git log -1`）。

---

### 7.436 本轮（2026-12-03，第四百三十五批：backend-rust M341 binfile 上传会话消费）

- 目标：关掉 M166 登记的偏差，让 `import-binfile` 的 `upload-id`
  分支消费上传会话，避免同一会话被重复导入。
- 实现：`FileStore` 新增 `consume_upload_session`，PG 适配器用
  `UPDATE upload_session SET deleted_at = now()` 原子消费；
  `BinfileImportSessions` 新增 `consume_session`。命令在分片全部读完
  并拼接成功后调用；会话已消失或已被并发消费时回 `object-not-found`，
  与参考的 `assemble-chunks` 顺序一致。
- 测试：rpc binfile 20 条（新增已消费会话拒绝用例，分片导入用例断言
  消费一次）、rpc lib 347 条、rpc files 161 条、pg lib 76 条通过。
- 验证：fmt 与 clippy（rpc/pg，all targets，`-D warnings`）通过。
- 已知偏差：未跑 live PG；分片映射与会话行的清理由
  `objects-gc` 继续处理。
- 提交：本批提交（见 `git log -1`）。

---

### 7.435 本轮（2026-12-03，第四百三十四批：backend-rust M340 组织团队照片）

- 目标：关掉 M339 登记的偏差，把 Nitrate 团队回包里的
  `organization.logo-id` 合成为通知需要的 `custom-photo`。
- 实现：`NitrateCommands` 把 `public-uri` 传给
  `add-team-to-organization`；Nitrate 回包先经 `add_organization_photo`
  处理，在 `organization` 下写入
  `<public-uri>/assets/by-id/<logo-id>`。没有团队、没有组织或没有
  logo id 时保持原值，缺回包时仍回退到 `{id}`。
- 测试：rpc nitrate 119 条通过；客户端用例断言 `logoId` 转成 UUID
  形状的 `logo-id`，通知用例断言 `custom-photo` 使用测试 public URI。
- 验证：rpc lib 347 条通过；fmt 与 clippy（rpc，all targets，
  `-D warnings`）通过。
- 已知偏差：未跑真实 Nitrate；通知只认 UUID 形状的 logo id。
- 提交：本批提交（见 `git log -1`）。

---

### 7.434 本轮（2026-12-03，第四百三十三批：backend-rust M339 Nitrate 团队回传）

- 目标：关掉 M338 登记的偏差，把 `set-team-organization` 返回的团队
  带进 `team-belong-organization` 通知，而不是只发 `team.id`。
- 实现：`NitrateClient::set_team_organization` 改为 `Option<Value>`；
  真实客户端走 `post_fetch`，把 JSON 对象的 camelCase 键转成 kebab-case
  关键字，UUID 形状的字符串转 `Value::Uuid`，数组与嵌套对象递归转换。
  命令在 Nitrate 未回 body 时仍回退到 `{id}`。
- 测试：rpc nitrate 119 条通过；客户端单测断言返回团队 id 与组织名，
  add-team 通知断言透传组织信息。
- 验证：rpc lib 347 条通过；fmt 与 clippy（rpc，all targets，
  `-D warnings`）通过。
- 已知偏差：没有像参考 `set-team-organization-api` 那样用
  `organization.logo-id` 合成 `custom-photo`；未跑真实 Nitrate。
- 提交：本批提交（见 `git log -1`）。

---

### 7.433 本轮（2026-12-03，第四百三十二批：backend-rust M338 组织团队变更通知）

- 目标：补 `app.rpc.notifications/notify-team-change` 在
  `remove-team-from-organization` 与 `add-team-to-organization` 的写入后
  通知。
- 实现：两条命令接可选 `Notifier`，在 Nitrate 写入成功后向团队主题发布
  `team-organization-change`。移出组织带 `team.organization.name` 与
  `dashboard.team-no-longer-belong-organization`；加入组织带团队 id 与
  `dashboard.team-belong-organization`。通知失败只记日志，不回滚 Nitrate
  写入，与参考的 Pub/Sub 语义一致。
- 测试：rpc nitrate 119 条通过；新增移出与加入两条通知断言，覆盖主题、
  消息类型、团队 id 与通知常量。
- 验证：rpc lib 347 条通过；fmt 与 clippy（rpc，all targets，
  `-D warnings`）通过。
- 已知偏差：加入组织的消息体只带 `team.id`，参考实现透传 Nitrate
  `set-team-organization` 返回的完整团队；Nitrate 客户端当前只回空。
  未跑真实 Nitrate 与 Redis Pub/Sub。
- 提交：本批提交（见 `git log -1`）。

---

### 7.432 本轮（2026-12-03，第四百三十一批：backend-rust M337 tokens-lib 普通 map 深校验）

- 目标：关掉 M332/M333 登记的偏差——`set-tokens-lib` 的普通 map 形态只
  通过外形，内部集合树没有检查。
- 实现：`check_set_tokens_lib` 的 map 分支改为调用
  `check_tokens_lib_value`，与 v1.4 标签载荷走同一套三字段与树检查；
  缺 `:sets`/`:themes`/`:active-themes` 或叶子非法都会报错。
- 测试：changes 84 条（新增 1 条普通 map 用例：合法三字段通过、缺
  `:themes` 报错、集合树叶子非法报错；合法变更表改用三字段 map）、
  rpc lib 347 条通过；fmt 与 clippy（changes/rpc，all targets，
  `-D warnings`）通过。
- 已知偏差：普通 map 仍要求三个字段齐全，参考实现是 TokensLib 记录
  谓词；DTCG JSON 解码路径未接。`bigdec` 等 token value 细节不变。
- 提交：本批提交（见 `git log -1`）。

---

### 7.431 本轮（2026-12-03，第四百三十批：backend-rust M336 建团队与邀请同事务）

- 目标：关掉 M335 登记的偏差——团队创建与邀请行写入分成两次事务，
  批量写库失败会留下空团队。
- 实现：`TeamCreationStore` 的 `create_team` 换成
  `create_team_with_invitations`，由命令先选好 `team_id`，适配层在同一
  事务里插 `team`、owner 关系、`Drafts` 项目、项目 owner 与全部邀请行；
  邀请令牌因此能在插入前就带上团队 id。
- 复用：`InvitationStore::upsert_invitation` 改成 `upsert_invitations`，
  PG 用 `upsert_invitations_tx` 一次提交整批，`create-team-invitations`
  也改为整批原子写，对齐参考的 `db/tx-run!`。
- 测试：invitations 34 条（建团队用例外改为断言邀请行随团队写入一次
  调用、邀请存储零行级调用）、rpc lib 347 条、pg lib 76 条通过；fmt
  与 clippy（rpc/pg/server，all targets，`-D warnings`）通过。
- 已知偏差：`create-team-with-invitations` 的配额检查仍在事务外，并发
  请求仍可能同时通过；审计与 broadcast 未接。
- 提交：本批提交（见 `git log -1`）。

---

### 7.430 本轮（2026-12-03，第四百二十九批：backend-rust M335 建团队邀请预检）

- 目标：`create-team-with-invitations` 的邀请人检查（静音、bounce、
  complaint）此前在 `create_team` 之后，拒绝时会留下孤儿团队。
- 实现：`pending_invitations` 的 `team_id` 改成 `Option<Uuid>`；
  新团队传 `None`，跳过成员表查询，其余检查照旧。调用点移到
  `create_team` 之前，配额与参数的先后顺序不变。
- 测试：invitations 34 条（新增 1 条：静音被邀请人被拒时团队创建
  调用为零、邀请写入为零）；rpc lib 347 条；fmt 与 clippy（rpc，
  all targets，`-D warnings`）通过。
- 已知偏差：团队创建与邀请行写入仍是两次事务，批量写库失败仍可能
  留下团队；参考实现整条命令在一个事务里。审计与 broadcast 仍未接。
- 提交：本批提交（见 `git log -1`）。

---

### 7.429 本轮（2026-12-03，第四百二十八批：backend-rust M334 库摘要 Redis 缓存）

- 目标：补 `get-file-with-summary` 的 `redis-cache` 分支；此前
  `get-team-shared-files` 每次请求都重新解码 blob 算摘要。
- 实现：rpc 新增 `SummaryCache` trait 与 `file_summary_cache_key`
  （`penpot.library-summary.<tenant>.<file-id>`，30 天 TTL）。
  `get-team-shared-files` 命中缓存时直接反序列化交回 summary；未命中时
  照旧还原文件数据、计算并写回缓存。缓存读写出错只记警告，回退到
  数据库路径。
- server：新增 `RedisSummaryCache`（`GET` / `SET … EX`）；
  `redis-cache` flag 打开时连接 `redis-uri` 并注入 `LibraryCommands`，
  连接失败只告警、不阻塞启动。默认关闭。
- 测试：rpc 新增 2 条（未命中写入缓存且 TTL 为 30 天；命中优先返回
  缓存值且不重写）；rpc lib 347 条、server 32 条、文件集成 161 条通过；
  fmt 与 clippy（rpc + server，all targets，`-D warnings`）通过。
- 已知偏差：未跑真实 Redis 的 live 用例；缓存没有主动失效，只靠
  30 天 TTL，与参考实现一致。
- 提交：本批提交（见 `git log -1`）。

---

### 7.428 本轮（2026-12-03，第四百二十七批：backend-rust M333 tokens-lib 树与叶子）

- 目标：对齐 `schema:token-sets` 与 `schema:token-themes` 的树结构。
  外层三项此前只查容器类型，组与叶子都还没下钻。
- 实现：`check_token_sets_tree` 递归走集合树：组必须是有序 map，键必须
  是字符串；叶子走 `check_token_set_attrs`；跨树重复的 `:id` 报
  「has a repeated set id」。`check_token_themes_tree` 走
  组 → 名称 → 主题三层，两层容器都必须是有序 map，叶子复用
  `check_token_theme_attrs`。
- 口径：叶子判定按 tagged `penpot/token-set*` 或带 `:id` 的有序 map，
  普通组按字符串键递归；顶层与中层非有序 map 分别报
  「is not an ordered map」。
- 测试：changes 83 条（新增 1 条覆盖合法嵌套、非字符串键、非集合叶子、
  叶子缺 `:name`、重复 id、主题内层非有序、主题叶子缺 `:name`）；
  pg 76 条、rpc lib 347 条、rpc 文件集成 159 条通过；fmt 与 clippy
  （changes，all targets，`-D warnings`）通过。
- 已知偏差：普通 map 形态的库仍未深校验；集合名称与树路径的一致性
  由既有 `set-token-set` 检查覆盖，库树本身只查结构。
- 提交：本批提交（见 `git log -1`）。

---

### 7.427 本轮（2026-12-03，第四百二十六批：backend-rust M332 tokens-lib 外层结构）

- 目标：对齐 `schema:change` 的 `:set-tokens-lib` 分支
  `[:tokens-lib [:maybe ctob/schema:tokens-lib]]`；此前任何
  `penpot/tokens-lib*` tagged 值都直接放行。
- 实现：`check_set_tokens_lib` 只接受 `penpot/tokens-lib/v1.4`；
  payload 为 list/array 时必须是三项，`sets`/`themes` 必须是有序 map，
  `active-themes` 必须是字符串集合；tagged map 形态要求三个键齐全并
  按同样口径检查；其它 tag 报「has unsupported tag」，标量 payload
  报「payload is not a list or map」。
- 普通 map 维持开放口径：DTCG/JSON 解码路径还没接，本轮不收紧。
- 测试：changes 82 条（新增 1 条覆盖合法值、旧 tag、两项列表、
  非有序 sets/themes、向量与非字符串 active-themes、标量 payload、
  map 缺键）；fmt 与 clippy（changes，all targets，`-D warnings`）通过。
- 已知偏差：普通 map 未做深校验；v1.1–v1.3 tag 现在被拒，旧库读侧
  迁移仍未移植。
- 提交：本批提交（见 `git log -1`）。

---

### 7.426 本轮（2026-12-03，第四百二十五批：backend-rust M331 assign 操作键口径）

- 目标：对齐 `schema:operation` 的 `:assign` 分支
  `[:value [:map-of :keyword ::sm/any]]`；此前只要求 `:value` 是 map。
- 实现：`check_operation` 的 assign 分支逐个检查 `:value` 的键都是关键字，
  字符串键报「has a non-keyword key」；值仍按 `::sm/any`。
- 测试：changes 81 条（新增字符串键拒绝分支）、pg 76 条、rpc lib 347 条、
  rpc 文件集成 159 条通过；fmt 与 clippy（changes，all targets，
  `-D warnings`）通过。
- 已知偏差：无。
- 提交：本批提交（见 `git log -1`）。

---

### 7.425 本轮（2026-12-03，第四百二十四批：backend-rust M330 set-token-set tokens 有序 map）

- 目标：`schema:change` 的 `:set-token-set` 用 `schema:token-set-attrs`，
  其中 `:tokens` 带 `[:fn d/ordered-map?]`；变更侧此前只查普通 map 外形。
- 实现：`check_token_set_attrs` 的 `:tokens` 只接受
  `Value::OrderedMap`，普通 map 与标量都报「is not an ordered map」并停止
  下钻；合法夹具改用 ordered map。
- 测试：changes 81 条（新增普通 map 拒绝分支）、pg 76 条、rpc lib 347 条、
  rpc 文件集成 159 条通过；fmt 与 clippy（changes，all targets，
  `-D warnings`）通过。
- 已知偏差：`mod-obj` 的 assign/set 值仍按 `::sm/any` 口径。
- 提交：本批提交（见 `git log -1`）。

---

### 7.424 本轮（2026-12-03，第四百二十三批：backend-rust M329 token-theme sets 集合口径）

- 目标：对齐 `schema:token-theme-attrs` 的 `[:sets [:set :string]]`。
- 实现：`check_token_theme_attrs` 只接受 transit 集合；向量与普通 map
  报「is not a set of strings」，集合内非字符串仍报「holds a non-string」。
- 测试：changes 81 条（新增 1 条向量拒绝分支）、pg 76 条、rpc lib 347 条
  通过；fmt 与 clippy（changes，all targets，`-D warnings`）通过。
- 已知偏差：token-set 的 `:tokens` 仍接受普通 map（参考要求有序 map）。
- 提交：本批提交（见 `git log -1`）。

---

### 7.423 本轮（2026-12-03，第四百二十二批：backend-rust M328 处理期形状校验补齐）

- 目标：对齐参考 `process-change` 余下三处 `validate-shape` 调用：
  `:mod-obj` 在操作后、`:reg-objects` 在重算后、`:mov-objects` 在移动后。
- 实现：`mod_obj` 执行完操作列表调用 `ensure_valid_shape`；`mov_objects`
  对每个已移动且仍在对象表里的形状校验；`reg_objects` 改为返回
  `Result`，候选组按子先父后的顺序逐个校验，遇错保留已写入的重组结果
  并停止后续候选。三处失败都回 `assertion/data-validation`，带
  `page-id`、`shape-id` 与 `details`。
- 测试夹具：新增 `with_shape_defaults` 给 `data_with_shape` 补齐
  `fileschema` 必填字段；`geometry_shape` 补 `:name`；文本内容夹具改用
  字符串节点类型并补 paragraph-set 层；bool 夹具补 `:bool-type` 与空
  PathData。
- 测试：changes 81 条（新增 3 条错误分支）、pg 76 条、rpc lib 347 条、
  rpc 文件集成 159 条通过；fmt 与 clippy（changes/rpc/pg，all targets，
  `-D warnings`）通过。
- 已知偏差：`mod-obj` 的 assign/set 操作值仍按 `::sm/any` 口径检查。
- 提交：本批提交（见 `git log -1`）。

---

### 7.422 本轮（2026-12-03，第四百二十一批：backend-rust M327 set-tokens-status 集合口径）

- 目标：对齐 `schema:change` 的 `[:set ::sm/uuid]`，`set-tokens-status` 的
  theme-ids 与 set-ids 只接受集合。
- 实现：新增 `check_uuid_set`；两条字段改用集合校验，向量报
  「is not a set of uuids」。
- 测试：changes 78 条（新增 1 条分支）、rpc lib 347 条、pg 76 条通过；
  fmt 与 clippy（changes/rpc/pg，all targets，`-D warnings`）通过。
- 已知偏差：`:shapes` 在参考里声明为 `::sm/any`，保持现状。
- 提交：本批提交（见 `git log -1`）。

---

### 7.421 本轮（2026-12-03，第四百二十批：backend-rust M326 add-obj 处理期形状校验）

- 目标：对齐参考 `process-change :add-obj` 的 `validate-shape`：即使
  `skip-validate` 跳过 schema，处理期仍要拒绝坏形状。
- 实现：`add_obj` 写入前调用 `ensure_valid_shape`；失败回
  `assertion/data-validation`，hint 为 `invalid shape found '<id>'`，并带
  page-id、shape-id 与 fileschema 的 details。
- 测试：changes 78 条（新增 1 条）、pg 76 条、rpc 文件集成 159 条通过；
  fmt 与 clippy（changes/rpc/pg，all targets，`-D warnings`）通过。
- 已知偏差：mod-obj/reg-objects/mov-objects 的处理期校验还没接。
- 提交：本批提交（见 `git log -1`）。

---

### 7.420 本轮（2026-12-03，第四百一十九批：backend-rust M325 set-touched 只接受集合）

- 目标：对齐 `schema:operation` 的 `[:set :keyword]`，`mod-obj` 的
  set-touched 只接受 transit 集合，向量不再放行。
- 实现：`check_operation` 只接 `Value::Set` 与 `Value::OrderedSet`；非集合
  报「not a set of keywords or nil」，集合内非 keyword 单独报
  「holds a non-keyword」。
- 测试：changes 77 条（新增两条分支）、rpc lib 347 条、pg 76 条通过；fmt
  与 clippy（changes/rpc/pg，all targets，`-D warnings`）通过。
- 已知偏差：assign/set 操作值仍按参考的 `::sm/any` 口径。
- 提交：本批提交（见 `git log -1`）。

---

### 7.419 本轮（2026-12-03，第四百一十八批：backend-rust M324 库颜色变更闭集）

- 目标：对齐 `ctc/schema:library-color` 的 `:closed true`，让变更侧也拒绝
  未知键。
- 实现：`fileschema::check_closed` 公开复用；`add-color`/`mod-color` 的
  color、gradient、image、transform 四层都按参考白名单检查未知键。
- 测试：changes 77 条（新增 3 个未知键分支）、fileschema 59 条、pg 76 条、
  rpc 文件集成 159 条通过；fmt 与 clippy（fileschema/changes/rpc/pg，all
  targets，`-D warnings`）通过。
- 已知偏差：gradient 的 stop 子 map 在参考里也不是闭集，保持开放。
- 提交：本批提交（见 `git log -1`）。

---

### 7.418 本轮（2026-12-03，第四百一十七批：backend-rust M323 add-obj 完整形状 schema）

- 目标：把 `add-obj :obj` 从浅检查提升到参考的 `cts/schema:shape`。除
  id/type/name/x/y/width/height 外，还要求 selrect、points、transform、
  transform-inverse、parent-id 与 frame-id，并复用 fileschema 的类型分支。
- 实现：`fileschema::validate_shape` 提供不依赖容器的入口；
  `check_add_obj` 统一转调它，错误统一加 `add-obj :obj: ` 前缀；测试形状
  helper 补成完整 rect。
- 测试：changes 77 条、fileschema 59 条、pg 76 条、rpc 全量（含文件集成
  159 条）通过；fmt 与 clippy（fileschema/changes/rpc/pg，all targets，
  `-D warnings`）通过。
- 已知偏差：`mod-obj` 的 assign/set 值仍按操作类型做浅检查；malli 的其余
  交叉约束继续补。
- 提交：本批提交（见 `git log -1`）。

---

### 7.417 本轮（2026-12-03，第四百一十六批：backend-rust M322 抽出共享 fileschema）

- 目标：让文件数据校验与变更校验共用同一份形状检查，为 `add-obj` 接完整
  `cts/schema:shape` 做准备。
- 实现：`rpc::file_schema` 的全部检查移到新 crate `crates/fileschema`；
  `rpc/src/file_schema.rs` 改成一层 `pub use` 转发，`pg` 里
  `rpc::file_schema::*` 的调用路径保持不变。
- 测试：fileschema 58 条、rpc lib 347 条、pg 76 条通过；fmt 与 clippy
  （fileschema/rpc/pg，all targets，`-D warnings`）通过。
- 已知偏差：本轮只是搬家，`add-obj :obj` 仍是浅检查，下一批再接完整形状
  schema。
- 提交：本批提交（见 `git log -1`）。

---

### 7.416 本轮（2026-12-03，第四百一十五批：backend-rust M321 change schema 默认校验）

- 目标：对齐参考 `process-changes` 的默认行为，让 `update-file` 无条件
  校验变更形状，不再依赖 `file-schema-validation` flag。
- 实现：`ValidationMode` 增加 `skip_changes`，`update-file` 从
  `skip-validate` 参数填充；pg 的 `check_change_schema` 默认严格校验，
  `soft-file-schema-validation` 时只记日志，`skip-validate` 时整段跳过。
- 测试：pg 新增默认拒绝、soft 放行与 skip 旁路三条用例（76 条通过）；
  rpc 文件集成 159 条、changes 77 条、rpc lib 405 条通过；fmt 与 clippy
  （changes/rpc/pg，all targets，`-D warnings`）通过。
- 已知偏差：变更校验仍是 Rust 自写的子集校验，完整 malli 对齐继续；
  真实客户端回归待 devenv。
- 提交：本批提交（见 `git log -1`）。

---

### 7.415 本轮（2026-12-03，第四百一十四批：backend-rust M320 change schema 接入 update-file）

- 目标：让 `update-file` 在应用变更前先跑 change schema 校验，对齐
  参考 `process-changes` 的默认 verify 分支。
- 实现：`changes::check_changes` 汇总逐条 `validate_change` 的错误，
  以 `validation/invalid-change` 返回带 `change N:` 前缀的 hint；
  pg 的 `build_data` 在 strict/soft schema flag 下调用新校验，strict
  直接拒绝，soft 记日志后继续应用。
- 兼容：token/set/theme attrs 同时接受普通 map 与 `penpot/token*`
  tagged 值；主题 id 兼容 uuid 与历史 uuid 字符串。
- 测试：changes 新增批次错误与 tagged token 两条用例（77 条通过）；
  pg 新增 strict 拒绝与 soft 放行两条用例（75 条通过）；rpc lib 405
  条通过；fmt 与 clippy（changes/rpc/pg，all targets，`-D warnings`）
  通过。
- 已知偏差：参考实现总是校验，Rust 侧当前仍由 `file-schema-validation`
  / `soft-file-schema-validation` flag 控制；完整 live 校验待 devenv。
- 提交：本批提交（见 `git log -1`）。

---

### 7.414 本轮（2026-12-03，第四百一十三批：backend-rust M319 token change schema）

- 目标：补十类 token 变更校验，覆盖库、token、集合、主题、状态、集合
  路径与来源。
- 实现：`changes::validate_change` 增加 set-tokens-lib、set-token、
  set-token-set、set-token-theme、set-tokens-status、
  rename-token-set-group、move-token-set、move-token-set-group、
  set-base-font-size 与 set-tokens-source 分派；新增 token 类型闭集、
  字符串集合与可空布尔辅助函数。
- 字段：token attrs 要求 id、token 名、20 类 token type 与 value，
  description/modified-at 可选；集合 attrs 要求 id 与 name，tokens 为
  字符串键的 token map；主题 attrs 要求 id 与 name，sets 为字符串集合；
  status 要求两个 UUID 集合；移动两类要求 from/to 字符串路径与可空
  before-path/before-group；来源要求 file-id 与可空 library-id。
- 测试：新增合法表与 23 个错误分支表；changes 75 条、rpc lib 405 条
  通过；fmt 与 clippy（changes/rpc，all targets，`-D warnings`）通过。
- 已知偏差：tokens-lib 只查 tagged/map 外形，深层集合树仍由
  `rpc::file_schema` 负责；集合名只查字符串，未做 normalize 比较；
  尚未接 RPC 入口。
- 提交：本批提交（见 `git log -1`）。

---

### 7.413 本轮（2026-12-03，第四百一十二批：backend-rust M318 component/typography change schema）

- 目标：补组件增改删、恢复、清除与排版增改删的变更校验。
- 实现：`changes::validate_change` 增加 add/mod/del/restore/purge-component
  与 add/mod/del-typography 分派；新增可空字符串与 variant-properties
  检查。
- 字段：add-component 要求 id/name/path/main-instance-id/main-instance-page，
  可选 variant-id 与 variant-properties；mod-component 要求 id，其余可选；
  del-component 要求 id，delta 为 point，skip-undelete? 为布尔；
  restore-component 要求 id 与 page-id；purge-component 要求 id；
  variant-properties 的 name/value 为不超过 60 字符的字符串；排版要求
  id 与十个字体字符串，modified-at 为 instant，path 与 plugin-data 可空。
- 测试：新增合法表与 17 个错误分支表；changes 73 条、rpc lib 405 条
  通过；fmt 与 clippy（changes/rpc，all targets，`-D warnings`）通过。
- 已知偏差：尚未接 RPC 入口；token 变更 schema 留待下一片。
- 提交：本批提交（见 `git log -1`）。

---

### 7.412 本轮（2026-12-03，第四百一十一批：backend-rust M317 color/media change schema）

- 目标：补库颜色与文件媒体的增改删变更校验，让资产侧畸形值在进入
  应用器前被拒绝。
- 实现：`changes::validate_change` 增加 add-color、mod-color、
  del-color、add-media、mod-media 与 del-media 分派；新增非空文本、
  安全整数、0..1 单位区间与 instant 辅助函数。
- 字段：库颜色要求 id 与 name，path/opacity/modified-at/plugin-data
  可选，且 color/gradient/image 恰有其一；渐变检查 linear/radial、
  四个坐标与宽度、非空 stops 和每档 color/offset/opacity；图片颜色
  检查非负宽高、mtype、id 与可选 name/keep-aspect-ratio/transform；
  媒体要求 id/name/width/height/mtype/media-id，可空 file-id/
  thumbnail-id/is-local/created-at/deleted-at。
- 测试：新增合法表与 18 个错误分支表；changes 71 条、rpc lib 405 条
  通过；fmt 与 clippy（changes/rpc，all targets，`-D warnings`）通过。
- 已知偏差：库颜色未做 closed-map 键白名单；尚未接 RPC 入口；组件、
  排版与 token 变更 schema 留待后续。
- 提交：本批提交（见 `git log -1`）。

---

### 7.411 本轮（2026-12-03，第四百一十批：backend-rust M316 object change schema）

- 目标：补对象增改删、移动、重排、重新注册与修复七类变更的形状校验。
- 实现：`changes::validate_change` 增加 add-obj、mod-obj、del-obj、
  mov-objects、reorder-children、reg-objects 与 fix-obj 分派；新增
  maybe/optional bool、maybe integer 与 UUID 集合辅助函数。
- 字段：add-obj 要求 id、frame-id 与 obj；obj 的 id/type/name 必填，
  几何字段与 frame/parent 可选但类型受检；mod-obj 要求 operations 为
  操作向量，逐项检查 assign/set/set-touched/set-remote-synced 的必填
  字段与可选布尔；del-obj 与 fix-obj 检查 id，fix 可选 keyword；
  mov-objects 与 reorder-children 要求 parent-id 与 UUID shapes；
  reg-objects 要求 UUID shapes。
- 测试：新增合法表与 19 个错误分支表；changes 69 条、rpc lib 405 条
  通过；fmt 与 clippy（changes/rpc，all targets，`-D warnings`）通过。
- 已知偏差：`:obj` 只查身份与标量类型，完整 shape schema 仍由
  `rpc::file_schema` 负责；尚未接 RPC 入口；颜色、媒体、组件、排版与
  token 变更 schema 留待后续。
- 提交：本批提交（见 `git log -1`）。

---

### 7.410 本轮（2026-12-03，第四百零九批：backend-rust M315 comment/page change schema）

- 目标：补齐 `set-comment-thread-position` 与 add/mod/del/mov-page 的
  变更形状校验，让评论落位与页面增删移动在进入应用器前拒绝畸形值。
- 实现：`changes::validate_change` 新增上述五类分派；补充
  `check_maybe_uuid`、`check_optional_string`、`check_required_integer`、
  `check_maybe_safe_number`、`check_point_at`、`check_maybe_hex` 与
  `valid_token_name` 辅助函数。
- 字段：评论位置要求 thread-id 与 page-id UUID，frame-id 为 UUID 或
  nil，position 为 map 或 nil，point 的 x/y 为安全数；add-page 可选
  UUID id 与字符串 name；mod-page 必填 UUID id，name 为字符串、
  background/pixel-grid-color 为 hex 或 nil、background-token 为 token
  名或 nil、pixel-grid-opacity 为安全数或 nil；del-page 必填 id；
  mov-page 必填 id 与整数 index。
- 测试：新增合法变更表、16 个错误分支与未知类型放行用例；changes 67
  条、rpc lib 405 条通过；fmt 与 clippy（changes/rpc，all targets，
  `-D warnings`）通过。
- 已知偏差：尚未接到 RPC 入口或 `process_changes` 的默认验证路径；
  对象、颜色、媒体、组件、排版与 token 变更 schema 继续分批补齐。
- 提交：本批提交（见 `git log -1`）。

---

### 7.409 本轮（2026-12-03，第四百零八批：backend-rust M314 page-level change schema）

- 目标：补 `common/files/changes.cljc` 中页面级变更的静态形状校验，
  让 guide、flow、default-grid 与 plugin-data 在进入变更应用器前
  可以按 schema 拒绝明显错误。
- 实现：`changes::validate_change` 接受单个 Transit 值，先要求 map 与
  keyword `:type`，再按类型分派。未知类型返回空错误，保留 dispatcher
  对“尚未移植”变更的最终权威。
- 字段：`set-guide` 要求 page/id UUID、axis 为 x/y、position 为安全数，
  可选 frame-id 与 3/6 位 hex color；`set-flow` 要求 name 与
  starting-frame；`set-default-grid` 分 square 与 column/row，检查
  grid-type、color/opacity、尺寸下限和可选轨道字段；`set-plugin-data`
  检查对象类型、shape 的 page-id、keyword namespace、string key 与
  string/nil value。
- 测试：新增 3 条用例，覆盖 7 个合法变更、13 个错误分支和未知类型
  放行；changes 65 条、rpc lib 405 条通过；fmt 与 clippy
  （changes/rpc，all targets，`-D warnings`）通过。
- 已知偏差：尚未接到 RPC 入口或 `process_changes` 的默认验证路径；
  `set-comment-thread-position` 与 add/mod/del/mov-page 的 schema
  留给下一片。
- 提交：本批提交（见 `git log -1`）。

---

### 7.408 本轮（2026-12-03，第四百零七批：backend-rust M313 file metadata schema）

- 目标：补 `ctf/schema:file-metadata`，为文件级元数据提供独立校验，
  不再只依赖 binfile manifest 的字符串解析。
- 实现：`file_schema::validate_file_metadata` 接受开放 map，三个字段
  全部可选；`storage-ref-id` 必须是 UUID，`generated-by` 与 `referer`
  必须是字符串，未知键保持允许。取值同时接受 keyword 与字符串键，
  方便 transit 值和 JSON 解码后的值共用。
- 测试：新增一条用例，覆盖空 map、完整合法 map 与未知键、三个字段
  的错误类型以及非 map 输入；rpc lib 405 条通过；fmt 与 clippy
  （rpc，all targets，`-D warnings`）通过。
- 已知偏差：尚未接到完整 `check-file` 入口；binfile 导入目前由强类型
  manifest 保证 generated-by/referer，storage-ref-id 在读取路径另行
  检查。该函数留给 M8 的完整文件校验。
- 提交：本批提交（见 `git log -1`）。

---

### 7.407 本轮（2026-12-03，第四百零六批：backend-rust M312 token value schema）

- 目标：补 `app.common.files.tokens/make-token-value-schema`，让
  token 的 `:value` 不再只检查“存在”，而是按 token 类型检查形状。
- 实现：`file_schema::check_token_value` 按 `:type` 分派。generic、
  numeric、percent、opacity、font-family、font-weight、typography 与
  shadow 都补上类型检查；文本按 `::sm/text` 拒绝空白串，numeric 与
  percent 保留 resolver 处理引用和公式的余地。opacity 对 numeric
  字符串解析百分比并要求落在 0..1，和源码只在 numeric 分支检查的
  行为一致。
- 复合值：font-family 接受非空文本向量或 `{token.name}` 引用；
  typography 接受文本或非空 map，map 内按字段检查，并要求
  `:line-height` 必须伴随 `:font-size`；shadow 接受文本或至少一项
  的向量，每项要求 offset-x/offset-y/blur/spread/color，blur 与
  spread 为字符串且非负，inset 可选布尔。
- 测试：`file_schema` 新增 1 条表驱动用例，覆盖 6 种合法值、8 种
  非法值（空串、错误引用、负 blur、空 typography 等）；rpc lib
  404 条通过；fmt 与 clippy（rpc，all targets，`-D warnings`）通过。
- 已知偏差：不是完整 malli 运行时移植；错误文案是英文描述，未使用
  上游 i18n 键；数值语法按 `cuerdas.core/numeric?` 的常用形态实现，
  未逐字符比对全部边界。
- 提交：本批提交（见 `git log -1`）。

---

### 7.406 本轮（2026-12-03，第四百零五批：backend-rust M311 前端异常 mattermost 通知）

- 目标：把 M310 的前端异常报告接到 `PENPOT_ERROR_REPORT_WEBHOOK`，
  补齐 `app.loggers.mattermost` 的 audit 分支。
- 实现：新增 server 的 `mattermost` 模块，收拢 `d/escape-markdown`
  字符集与后台 POST；rlimit 通知改用同一模块。`MattermostExceptionReporter`
  按 `send-mattermost-notification!` 排版：`#exception | <hint>`、错误页
  链接加 `(pid: #ip-<uuid>)`（Clojure 的 profile-id 是非 uuid 字符串，
  走 `#ip-` 分支）、host/tenant/origin、可选的 href 与 backend-version，
  最后是 `Trace:` 代码围栏；`ExceptionFanout` 同时驱动 PG 与 mattermost。
- 测试：server 32 条 + 2 条 ignored（新增模板排版、缺省行省略、fanout
  三例，另有转义单测）；fmt 与 clippy（rpc/server，all targets，
  `-D warnings`）通过。
- 已知偏差：webhook 未配置时不发（Clojure 会尝试并告警）；没有真实
  mattermost 端点或 live PG 验证。
- 提交：本批提交（见 `git log -1`）。

---

### 7.405 本轮（2026-12-03，第四百零四批：backend-rust M310 前端异常事件落库）

- 目标：补 `push-audit-events` 的错误报告分支。Clojure 在检查
  `audit-log`/`telemetry` flag 之前，先把 `unhandled-exception` 与
  `exception-page` 两个 action 事件发给数据库与 mattermost 报告器。
- 实现：rpc 新增 `ExceptionReporter` 与 `ExceptionEvent`；
  `push-audit-events` 先解析事件、筛出异常事件并各自生成 id，
  audit-log 行复用同一 id，两个 flag 都关也照样上报。server 新增
  `PgExceptionReporter`，按 `audit-event->report` 组装 content：前端
  context 的键改到 `:frontend/` 命名空间，再补 `:backend/host`、
  `:backend/public-uri`、`:backend/tenant`、`:backend/version` 与
  `:frontend/ip-addr`，按 sorted-map 排序；kind/profile-id/href/hint/
  trace/tenant/version 逐项保留，缺的键丢弃，写 `server_error_report`
  source 4。
- 测试：rpc audit 5 条（新增「无 flag 仍上报、identify 不报」）；
  rpc 全量 403 条、server 28 条 + 2 条 ignored；fmt 与 clippy
  （rpc/server，all targets，`-D warnings`）通过。
- 已知偏差：context 用单行 EDN 近似 `pp/pprint-str`；mattermost
  分支未接；没有 live PG 用例。
- 提交：本批提交（见 `git log -1`）。

---

### 7.404 本轮（2026-12-03，第四百零三批：backend-rust M309 rlimit mattermost 排版对齐）

- 目标：让 rlimit 拒绝的 mattermost 通知按 `app.loggers.mattermost`
  的模板排版，而不是自拟摘要。
- 实现：hint 走 `d/escape-markdown` 的字符集；正文给出 URL 行
  （保留 Clojure 的尾随空格）、host/tenant/origin 与
  `backend-version`（空版本省略）；rlimit 报告没有 href 与
  前端版本，因此不再输出 href 行；info 放进 ``` 围栏，`Rejected by:`
  与 `Results & Config:` 两段与模板同序，结果行按 sorted-map 键序并
  带 `:rlimit/method`。
- 测试：server 25 条 + 2 条 ignored（新增空版本省略一行）；fmt 与
  clippy（rpc/server，all targets，`-D warnings`）通过。
- 已知偏差：`pp/pprint` 的换行用「一键一行」近似；每行只含 limiter
  跟踪的 allowed/method/name/remaining/reset/strategy，Clojure 还会
  打印 capacity/rate/interval/opts/keys 等内部字段。
- 提交：本批提交（见 `git log -1`）。

---

### 7.403 本轮（2026-12-03，第四百零二批：backend-rust M308 rlimit 事件与落库报告对齐）

- 目标：对齐 `app.rpc.rlimit` 事件里的 `::method` 与
  `app.loggers.database/rlimit-event->report` 的 context。
- 实现：`RateLimitEvent.method` 改为命令名（如 `get-file`），不再拼接
  模块前缀；Clojure 的 `::method` 取被拒 limit 的 `:name`，本来就没有
  `main.` 前缀。`PgRateLimitReporter` 增加 host 参数，落库 context 按
  sorted-map 顺序补上 `:backend/host`，与 `:backend/public-uri`、
  `:backend/tenant`、`:backend/version`、`:rlimit/method`、
  `:rlimit/uid` 一起输出。
- 测试：rpc rlimit 22 条（拒绝事件断言改为 `x`）；server 24 条 + 2 条
  ignored（context 断言新增 host 前缀）；fmt 与 clippy（rpc/server，
  all targets，`-D warnings`）通过。
- 已知偏差：`context`/`value` 仍是单行手写布局，没有复刻 Clojure
  `pp/pprint-str` 的换行；拒绝报告仍无 live PG 用例。
- 提交：本批提交（见 `git log -1`）。

---

### 7.402 本轮（2026-12-03，第四百零一批：backend-rust M307 rlimit mattermost 通知）

- 目标：补 `app.loggers.mattermost` 的 rlimit 分支：拒绝时向
  `PENPOT_ERROR_REPORT_WEBHOOK` POST 一条 Markdown 通知。
- 差异：M306 只落库；Clojure 还会发 mattermost（M296 起登记为偏差）。
- 实现：config 新增 `error-report-webhook` 键；`MattermostRateLimitReporter`
  用 `ReqwestTransport` 异步 POST `{"text": ...}`，文本含方法、uid、错误页
  链接、host/tenant/origin 与被拒 limit 摘要；`FanoutReporter` 同时驱动
  PG 与 mattermost。
- 测试：config 28+9 条、server 24 条（新增通知文本 1 条）+ 2 条 live；
  fmt 与 clippy（config/rpc/server）通过。
- 已知偏差：webhook 未配置时不发（Clojure 会尝试并告警）；文本排版与
  Clojure 逐字格式不同；未跑真实 mattermost 端点。
- 提交：本批提交（见 `git log -1`）。

---

### 7.401 本轮（2026-12-02，第四百批：backend-rust M306 rlimit 拒绝事件落库）

- 目标：补 `app.rpc.rlimit/process-limits` 的拒绝日志：每次 429 生成一条
  `server_error_report`（source 5），供管理端错误报告列表读取。
- 差异：Rust 只打 warn，Clojure 还发 mattermost 与数据库两条；
  M296 的已知偏差登记了这一点。
- 实现：`RateLimiter` 新增 `RateLimitReporter` 槽位，拦截到 Blocked 时
  生成 `RateLimitEvent`（id、method、uid、tenant、各 limit 结果）；server
  用 `PgRateLimitReporter` 异步写 `server_error_report`，content 是 Transit
  JSON（`~:hint`/`~:context`/`~:value`/`~:tenant`/`~:version`/`~:href`）。
  `soft-rpc-rlimit` 也会上报，与 Clojure 一致。
- 测试：rpc lib 403 条（新增拒绝上报、soft 仍上报）+ server 23 条
  （新增 content 键 1 条）+ 2 条 live；fmt 与 clippy 通过。
- 已知偏差：mattermost 未接；context/value 用简化文本，不是 Clojure
  pprint 的逐字格式；未跑 live PG 插入。
- 提交：本批提交（见 `git log -1`）。

---

### 7.400 本轮（2026-12-02，第三百九十九批：backend-rust M305 rlimit 启动重试）

- 目标：对齐 `rlimit/init-key` 的启动语义：配置文件存在但解析失败时，
  服务照常启动并继续按 5s 轮询，修好文件后无需重启。
- 差异：Rust 在首次解析失败时直接关掉 rlimit，且不再启动 watcher；
  Clojure 的 agent 保留空表，`refresh-config` 继续重试。
- 实现：新增 `initial_limit_table`：路径是普通文件但解析失败时返回空表
  （`refresh` 默认 5s），watcher 照常启动；路径不存在时保持关闭，对应
  `get-config-path` 返回 nil。修好文件后由 M304 的 mtime 分支重载。
- 测试：server 22 条（新增坏文件空表恢复、缺失文件关闭 2 条）+ 2 条
  live；fmt 与 clippy（rpc/server）通过。
- 已知偏差：修复后的首次重载最多等一个刷新周期。
- 提交：本批提交（见 `git log -1`）。

---

### 7.399 本轮（2026-12-02，第三百九十八批：backend-rust M304 rlimit 配置改动检测）

- 目标：对齐 `rlimit/refresh-config` 的 reload 前置判断：文件 mtime 未变
  时不重新解析。
- 差异：M303 之后 watcher 每轮都 `slurp` 并解析 `rlimit.edn`，即使文件
  没动；Clojure 先取 `last-modified-time`，相同就跳过。
- 实现：`RateLimiter` 记录上次成功加载的 mtime，新增
  `reload_if_modified`：mtime 相同返回 false；不同才解析并换表。解析失败
  不记录新 mtime，下一轮继续重试。watcher 只在真正换表时打 info 日志。
- 测试：rpc lib 402 条（新增未改动跳过、改动重载、坏文件保留旧表 1 条）
  与 server 20 条 + 2 条 live 通过；fmt 与 clippy（rpc/server）通过。
- 已知偏差：mtime 在解析前读取，解析期间再改文件要等下一轮。
- 提交：本批提交（见 `git log -1`）。

---

### 7.398 本轮（2026-12-02，第三百九十七批：backend-rust M303 rlimit 刷新间隔自适应）

- 目标：对齐 `rlimit/refresh-config` 的调度语义：下一次刷新间隔取自刚
  读到的配置，而不是启动时的值。
- 差异：Rust 的 watcher 用固定 ticker，`rlimit.edn` 把 `:refresh` 从
  30s 改成 5s 后仍按旧节奏跑，直到重启。
- 实现：watcher 改成每轮 `sleep(refresh_interval(table.refresh()))` 再
  reload；reload 换表后下一轮自然读到新的 `:refresh`。低于 100ms 的值
  会被抬到 100ms，避免空配置造成忙循环。
- 测试：server 20 条（新增刷新间隔下限 1 条）+ 2 条 live；fmt 与
  clippy（rpc/server，all targets，`-D warnings`）通过。
- 已知偏差：reload 仍每轮解析文件，没有先比 mtime。
- 提交：本批提交（见 `git log -1`）。

---

### 7.397 本轮（2026-12-02，第三百九十六批：backend-rust M302 rlimit 桶补令牌时钟）

- 目标：对齐 `rlimit/bucket.lua` 的补令牌起点。
- 差异：Lua 在每次放行的请求上都写 `timestamp`，即使这一轮没有攒够一个
  整令牌；Rust 只在有整令牌入账时写，导致分数时间被保留、后续补令牌
  比 Clojure 更早。
- 实现：`bucket_step` 改为在 `allowed` 分支里更新 `last`，与 Lua 一致；
  未放行时保持原时间戳，让不足一个令牌的余量继续累积。
- 测试：rlimit lib 20 条（新增「满桶连续请求会刷新补令牌时钟」用例）；
  rpc 全量 1091 条通过；fmt 与 clippy（rpc/server，all targets，
  `-D warnings`）通过。
- 已知偏差：未加真实 Redis 的 live 对拍；`bucket.lua` 的 TTL 口径
  （`floor(fillTime*2)` 毫秒当秒用）未照搬。
- 提交：本批提交（见 `git log -1`）。

---

### 7.396 本轮（2026-12-02，第三百九十五批：backend-rust M301 rlimit 内存后端回收）

- 目标：没有 Redis 时的进程内计数器也要按窗口/桶的生命周期回收，不能
  按用户数无限增长。
- 实现：`MemoryRateLimitBackend` 的每条状态带 `expires_at_ms`：fixed
  window 取窗口结束，bucket 取补满到 `capacity` 的时刻；按注入时钟每
  60 秒扫描一次，丢弃已过期条目。未到期、仍在补令牌的桶保持原状。
- 测试：rlimit lib 19 条（新增窗口回收、桶回收、未到期计数保留 3 条）；
  rpc 全量 1090 条通过；fmt 与 clippy（rpc/server，all targets，
  `-D warnings`）通过。
- 已知偏差：扫描由请求触发，没有独立后台任务；Redis 后端的键过期仍由
  `EXPIRE` 负责，两者生命周期口径一致但不共享代码。
- 提交：本批提交（见 `git log -1`）。

---

### 7.395 本轮（2026-12-02，第三百九十四批：backend-rust M300 climit 空闲回收）

- 目标：对齐 `app.rpc.climit` 的 `:keepalive "5m"`，避免按 profile 建的
  信号量只增不减。
- 实现：`ConcurrencyLimiter` 的缓存改成 `Registry`，每个条目存
  `Arc<LimitState>` 与 `last_used`；`state()` 按 `min(keepalive, 60s)`
  的节奏扫描，只淘汰 `Arc::strong_count == 1` 且空闲超过 keepalive 的
  桶。正在执行或排队的请求持有 Arc，不会被误删。
- 配置：keepalive 默认 5 分钟；`with_keepalive` 供测试注入短值。
- 测试：climit 12 条（新增空闲桶淘汰、使用中的桶不被淘汰 2 条）；
  rpc 全量 1087 条通过；fmt 与 clippy（rpc/server，all targets，
  `-D warnings`）通过。
- 已知偏差：扫描只在有请求进入时触发，没有独立的后台清理任务；未把
  Clojure 的 climit 指标与 enqueued/acquired 日志一起移植。
- 提交：本批提交（见 `git log -1`）。

---

### 7.394 本轮（2026-12-02，第三百九十三批：backend-rust M299 rlimit 默认规则合并）

- 目标：对齐 `app.rpc.rlimit/read-config` 的第二遍编译：命令专属规则要和
  `:default` 合并，按 limit 名去重后才生效。
- 实现：`LimitTable::parse` 先把 `#{}` 条目收进独立的命令表，读完 `:default`
  后逐条合并：命令规则在前、默认规则在后，同名时保留命令自身的定义。合并结果
  存回 `by_command`，`limits_for` 直接返回已合并的切片，请求路径不额外分配。
  `len()` 仍统计有专属条目的命令数，不含 `:default`。
- 效果：带专属条目的命令不再绕过全局 `200000/h` 窗口；例如
  `login-with-password` 同时受 `auth-password` 桶与默认窗口约束，和 Clojure
  的响应头与拦截结果一致。
- 测试：rpc lib 16 条 rlimit（新增命令专属规则与默认规则并存、默认规则仍能
  拦住专属命令、同名规则由命令覆盖 3 条）；rpc 全量 1085 条通过；fmt 与
  clippy（rpc/server，all targets，`-D warnings`）通过。
- 已知偏差：未加真实 Redis 的多规则 live 用例；拒绝时的 mattermost/db 事件
  日志仍未移植。
- 提交：本批提交（见 `git log -1`）。

---

### 7.393 本轮（2026-12-02，第三百九十二批：backend-rust M298 rlimit 配置热刷新）

- 目标：补 `app.rpc.rlimit/refresh-config`，让 `rlimit.edn` 改动无需重启。
- 实现：`LimitTable` 读取 `^{:refresh "30s"}`，缺省 5 秒；`RateLimiter`
  把表放进 `RwLock<Arc<LimitTable>>`，新增 `reload(path)`，只在内容变化时
  换表，解析失败保留旧表。server 启动限流器后按该间隔起 ticker，
  每秒级别重复解析，但不重建后端或计数器。
- 测试：rpc lib 14 条 rlimit（新增元数据解析与 reload 换表）；router 429
  仍通过；rpc 全量 1083 条通过；server 19 条 + 2 条 live 通过；fmt 与
  clippy（rpc/server，all targets，`-D warnings`）通过。
- 已知偏差：Clojure 先比 mtime 再解析，这里每轮直接解析（文件很小）；
  reload 不清空既有计数，与 Clojure 换配置后的行为一致。
- 提交：本批提交（见 `git log -1`）。

---

### 7.392 本轮（2026-12-02，第三百九十一批：backend-rust M297 rlimit 响应头）

- 目标：补齐 Clojure 在限流成功与 429 应答上回写的
  `x-rate-limit-remaining` 与 `x-rate-limit-reset`。
- 实现：`rpc::rlimit` 增加 `LimitSample`、`BackendOutcome` 与
  `RateLimitOutcome`；每个 limit 返回剩余量与 reset 的 epoch 秒，两个头
  按 `<limit>=<值>&...` 拼接。内存与 Redis 后端使用同一套样本计算；
  window 的 reset 取窗口结束，bucket 的 reset 取补满所缺令牌的时间。
- 路由：允许时把两个头合并进命令结果；拒绝时同样的头随 429 返回。
  `soft-rpc-rlimit` 仍只计数、不带头，与 Clojure 的 `enabled false` 分支
  一致。
- 测试：rpc lib 12 条 rlimit（新增头值断言）；`cargo test -p rpc` 34 个
  target 共 1081 条通过；router 429 用例新增两个头的断言；server 19 条
  + 2 条 live 保持通过；fmt 与 clippy（rpc/server，all targets，
  `-D warnings`）通过。
- 已知偏差：`rlimit.edn` 的 5 秒热刷新仍未移植。
- 提交：本批提交（见 `git log -1`）。

---

### 7.391 本轮（2026-12-02，第三百九十批：backend-rust M296 rlimit Redis 后端）

- 目标：把 RPC 限流计数从单进程迁到 Redis，键格式与 Clojure 共用；补
  `soft-rpc-rlimit` 采样开关。
- 实现：`rpc::rlimit` 抽出 `RateLimitBackend` 与进程内
  `MemoryRateLimitBackend`，`RateLimiter` 增加 `with_backend` 与
  `with_soft`。window 改为按日历时窗截断（周从周一起算），键为
  `penpot.rlimit.<tenant>.window.<name>.<module>.<command>.<subject>.<ISO 时刻>`；
bucket 键为 `...bucket.<name>.<module>.<command>.<subject>`。多个 limit
  全部计数后才取最长 reset，与 Clojure 一致。
- Redis：server 新增 `rlimit_redis.rs`，内嵌 window（`INCR` + `EXPIRE`）
  与 bucket（hash 补令牌）两份 Lua；Redis 出错按 Clojure 口径 fail-open。
  启动时连不上 Redis 则退回进程内计数并告警。
- 接线：路由把 `main`/`management` 模块名传给限流键；未登录且无 IP 时
  主体用零 UUID。server 在 `rlimit` flag 下连接 `redis-uri`，并读
  `soft-rpc-rlimit`；soft 模式仍计数但不阻断。
- 测试：rpc lib 11 条（键形状、周截断、fail-open、soft、window/bucket）；
  router 429 用例通过；`cargo test -p rpc` 34 个 target 共 1080 条通过；
  server 19 条 + 2 条 `#[ignore]` live；本机 Redis db15 实跑 window 与
  bucket 两条共享计数用例通过；fmt 与 clippy（rpc/server，all targets，
  `-D warnings`）通过。
- 已知偏差：`x-rate-limit-remaining`/`x-rate-limit-reset` 响应头仍未回写；
  `rlimit.edn` 的 5 秒热刷新未移植；启动时 Redis 不可达走单进程计数，
  运行期出错才 fail-open。
- 提交：本批提交（见 `git log -1`）。

---

### 7.390 本轮（2026-12-02，第三百八十九批：backend-rust M295 订阅保留期接入字体删除）

- 目标：`delete-font` 与 `delete-font-variant` 的删除标记改用套餐延迟。
- 实现：`FontStore` 增加默认返回 `None` 的 `team_subscription(team_id)`；
  `PgFontStore` 委托 `PgTeamStore` 的同一查询。`FontCommands` 增加
  `with_subscriptions(bool)`，两个处理器经 `font_delay` 复用
  `logical_deletion::deletion_delay_ms`。
- 接线：server 建 `FontCommands` 时传入 `register_file_commands` 的同一
  `subscriptions` flag。
- 测试：fonts 集成新增 2 条（unlimited 30 天、canceled 回 7 天），25 条通过；
  fmt 与 clippy（rpc/pg/server，all targets，`-D warnings`）通过。
- 已知偏差：未跑 live PG；后台 GC 只按已写入的到期时间清理。
- 提交：本批提交（见 `git log -1`）。

---

### 7.389 本轮（2026-12-02，第三百八十八批：backend-rust M294 订阅保留期接入文件快照）

- 目标：`restore-file-snapshot` 的自动备份与 `delete-file-snapshot` 的删除标记
  改用套餐延迟。
- 实现：`SnapshotCommands` 增加 `with_subscriptions(bool)`；两个处理器都经
  `snapshot_delay` 复用 `FileStore::team_subscription`（快照存储本身是
  `PgFileStore`，无需新增查询）。
- 接线：server 的 `register_snapshot_commands` 收 `subscriptions`，由
  `register_file_commands` 的同一 flag 透传。
- 测试：files 集成新增 2 条（unlimited 30 天删除、enterprise 90 天备份），
  159 条通过；fmt 与 clippy（rpc/pg/server，all targets，`-D warnings`）通过。
- 已知偏差：字体删除仍用全局延迟；未跑 live PG。
- 提交：本批提交（见 `git log -1`）。

---

### 7.388 本轮（2026-12-02，第三百八十七批：backend-rust M293 订阅保留期接入 delete-project）

- 目标：把 `ldel/get-deletion-delay` 的套餐规则扩到 `delete-project`。
- 实现：`ProjectStore` 增加默认返回 `None` 的 `team_subscription(project_id)`；
  `PgProjectStore` 从项目所属团队的 owner profile `props` 读取 `subscription`。
  `ProjectCommands` 增加 `with_subscriptions(bool)`，只有 `subscriptions` flag
  打开时才查询，`delete-project` 用结果写入 `deleted_at`。
- 接线：server 建 `ProjectCommands` 时传入与文件命令相同的
  `flags.contains("subscriptions")`。
- 测试：`projects` 集成新增 1 条，覆盖 enterprise 90 天与 unpaid 回 7 天；
  22 条通过；fmt 与 clippy（rpc/pg/server，all targets，`-D warnings`）通过。
- 已知偏差：快照与字体删除仍用全局延迟；未跑 live PG。
- 提交：本批提交（见 `git log -1`）。

---

### 7.387 本轮（2026-12-02，第三百八十六批：backend-rust M292 订阅保留期接入 delete-team）

- 目标：把 `ldel/get-deletion-delay` 的套餐规则扩到 `delete-team`。
- 实现：`TeamStore` 增加默认返回 `None` 的 `team_subscription(team_id)`；
  `PgTeamStore` 按团队 owner profile 的 `props` 查询 `subscription`，jsonb
  构造与 `teams/get-team` 一致，`professional` 缺省为 `active`。
  `TeamCommands` 增加 `with_subscriptions(bool)`，只有 `subscriptions` flag
  打开时才查询，`delete-team` 用结果写入 `deleted_at`。
- 接线：server 的 `register_team_commands` 收 `subscriptions`，与文件命令共用
  `flags.contains("subscriptions")`。
- 测试：`teams` 集成新增 1 条，覆盖 unlimited 30 天、canceled 回 7 天、
  flag 关闭仍回全局值；37 条通过；fmt 与 clippy（rpc/pg/server，all targets，
  `-D warnings`）通过。
- 已知偏差：项目、快照与字体删除仍用全局延迟；未跑 live PG。
- 提交：本批提交（见 `git log -1`）。

---

### 7.386 本轮（2026-12-02，第三百八十五批：backend-rust M291 订阅保留期接入 delete-file）

- 目标：把 `ldel/get-deletion-delay` 的套餐规则从自动快照扩到 `delete-file`。
- 实现：新增 `crates/rpc/src/logical_deletion.rs`，提供 `TeamSubscription`（解析 SQL
  返回的 `jsonb_build_object(type,status)`）与 `deletion_delay_ms`：`unlimited`
  30 天，`enterprise`/`nitrate` 90 天，`canceled`/`unpaid` 回全局值。
  `pg::file_update` 改为复用同一实现。`FileStore` 增加默认返回 `None` 的
  `team_subscription`，`PgFileStore` 按文件所属团队的 owner profile props 查询；
  `FileCommands` 增加 `with_subscriptions`，只有 `subscriptions` flag 打开时才查询，
  `delete-file` 用结果写入 `deleted_at`。
- 测试：rpc lib 2 条（套餐窗口、JSON 解析）；`files` 集成 2 条（unlimited 30 天、
  canceled 回 7 天）；pg `file_update` 10 条保持通过；fmt 与 clippy（rpc/pg/server，
  all targets，`-D warnings`）通过。
- 已知偏差：`delete-team`、`delete-project`、快照与字体删除仍用全局延迟；
  未跑 live PG。
- 提交：本批提交（见 `git log -1`）。

---
### 7.385 本轮（2026-12-02，第三百八十四批：backend-rust M290 rlimit 计数与路由）

- 目标：让 `rlimit` 真正拦住请求：按命令取限流规则，窗口与令牌桶在进程内计数，
  超限回 429。
- 实现：`rlimit.rs` 新增 `RateLimiter`、`RateCheck` 与 `blocked_cause`。
  window 首次请求开窗，窗内计数达到 `permits` 就拒绝，`retry-after` 取剩余窗口，
  窗口过期自动重置；bucket 初始满桶，按 `elapsed * rate / interval` 补令牌，
  不足一个就拒绝，`retry-after` 取补一个令牌的时间。键是
  `<limit 名>:<主体>`，主体优先用 profile id，未登录用 `client-ip`，都没有用
  `unknown`。错误形状对齐 `handle-error :rate-limit`：`type=rate-limit`、
  `code=request-blocked`、`hint=rate limit reached`、`ttl` 秒。
- 接线：`AppState` 增加 `rate_limiter` 与 `with_rate_limiter`，dispatch 在建 ctx
  之后、进入 handler 之前检查；`server` 在 `rlimit` flag 打开时读
  `rpc-rlimit-config`（默认 `resources/rlimit.edn`），读失败只告警并按关闭处理。
- 测试：rpc lib 8 条 rlimit 测试（窗口、桶、独立主体、命令条目优先、错误形状）；
  router 新增 `a_rate_limited_command_answers_429`（第一次 200、第二次 429 且带
  `retry-after`）。`cargo test -p rpc` 1067 条通过；fmt 与 clippy（rpc/server，
  all targets，`-D warnings`）通过。
- 已知偏差：计数只在单进程，多实例不同步；Clojure 的 Redis Lua 后端与
  `soft-rpc-rlimit` 采样日志未移植；未跑真实 Redis。
- 提交：本批提交（见 `git log -1`）。

---
### 7.384 本轮（2026-12-02，第三百八十三批：backend-rust M289 rlimit 配置与查找）

- 目标：补 `app.rpc.rlimit` 的第一片，让限流配置能被 Rust 读取并按命令查找。
- 实现：新增 `crates/rpc/src/rlimit.rs`。解析 `backend/resources/rlimit.edn` 的
  `^{...}` 文件元数据、`;;` 注释、`#{}` 命令集合与 `:default` 条目；每条
  `[name strategy opts]` 转成 `LimitSpec::Window{permits, window}` 或
  `LimitSpec::Bucket{capacity, rate, interval}`。window 支持 `w/d/h/m/s`
  五种单位，bucket 支持 `h/m/s`。命令名去掉 `main/` 前缀后按 registry 的名字
  存放，未命中的命令回 `:default`（文件里是 200000/h）。
- 测试：rpc lib 新增 4 条，覆盖仓库自带文件的条目数与代表项、window 单位、
  注释与元数据、8 类畸形输入。`cargo test -p rpc --lib rlimit` 4 条通过。
- 已知偏差：本轮只有解析与查找；计数与 429 折返留给 M290，Redis Lua 后端
  仍未移植。
- 提交：本批提交（见 `git log -1`）。

---
### 7.383 本轮（2026-12-02，第三百八十二批：backend-rust M288 管理端默认团队配额）

- 目标：补上 `create-default-organization-team` 的
  `teams-per-profile` 检查，修正
  `notify-user-added-to-organization` 在配额超限时仍建默认团队的问题。
- 实现：`ManagementCommands` 增加可选 `QuoteChecker` 与
  `with_quotes`；`notify_user_added_to_organization` 在确认参数后、
  调用 `create_default_team` 前检查 profile 范围配额。拒绝时不写团队。
- 接线：server 的 `register_management_commands` 收下与主命名空间共用
  的 `quote_checker()`，`quotes` flag 关闭时保持 `None`。
- 测试：rpc management 新增一条配额拒绝用例，断言 400
  `max-quote-reached` 且存储层没有建队调用；31 条通过。无 checker 时
  的既有建队路径仍通过。fmt 与 clippy（rpc/pg/server，all targets，
  `-D warnings`）通过。
- 已知偏差：未跑真实 PG/Redis 的配额检查；未在真实 Nitrate 回放。
- 提交：本批提交（见 `git log -1`）。

---

### 7.382 本轮（2026-12-02，第三百八十一批：backend-rust M287 非成员邀请命令归并）

- 目标：清掉 M286 引入的重复注册，把两条非成员邀请命令收回到唯一的
  管理端实现。
- 发现：`ManagementCommands` 早已注册
  `exists-organization-team-invitations-for-non-members` 与
  `delete-organization-team-invitations-for-non-members`；全局
  registry 后注册覆盖同名命令，因此 M286 在 `NitrateCommands` 里加的
  路径实际不会生效。
- 实现：删除 `NitrateInvitationStore` 的三条扩展方法、两条重复命令
  与对应单测/live 用例。管理端参数从 `Any` 收紧为
  `Vec<Uuid>`；delete 处理器把 `member-ids` 直接交给存储层。
- PG：`PgProfileStore::delete_non_member_invitations` 在单事务内重读
  未删除 profile 的邮箱，再执行带 `RETURNING email_to` 的删除。空成员
  数组继续保持 PostgreSQL `<> ALL(empty)` 语义。
- 测试：rpc management 30 条、rpc nitrate 119 条通过；pg
  `management_live` 新增 1 条 `#[ignore]`，覆盖邮箱解析、空成员集、
  删除后保留成员邀请与二次 exists 为假；fmt 与 clippy（all targets，
  `-D warnings`）通过。
- 已知偏差：本机未跑新增 live PG 用例。
- 提交：本批提交（见 `git log -1`）。

---

### 7.381 本轮（2026-12-02，第三百八十批：backend-rust M286 非成员团队邀请清理）

- 目标：补上 `app.rpc.management.nitrate` 里最后两条未注册命令，
  对齐 `exists-organization-team-invitations-for-non-members` 与
  `delete-organization-team-invitations-for-non-members`。
- 参数：两条命令都收 `team-ids` 与 `member-ids` 两个 UUID 向量，
  走默认登录鉴权；命令只在 nitrate flag 打开时注册。
- 查询：`NitrateInvitationStore` 新增三条方法。`profile_emails` 按
  member id 读未删除 profile 的邮箱；exists 用
  `team_invitation.team_id = ANY($1) AND email_to <> ALL($2)` 判断；
  delete 在同一事务内重读邮箱并执行同条件删除，保留
  `RETURNING email_to`。
- 语义：空成员数组保持 PostgreSQL `<> ALL(empty)` 的结果，即团队内
  任何邀请都算非成员邀请。exists 回 `{:exists boolean}`，delete 回
  204。
- 测试：rpc nitrate 新增 3 条，覆盖 exists 真、exists 假与 delete
  传参；122 条通过。pg live 新增 1 条 `#[ignore]`，覆盖成员邮箱解析、
  空成员集、删除后仅保留成员邀请与二次 exists 为假。fmt 与 clippy
  （all targets，`-D warnings`）通过。
- 已知偏差：本机未跑新增 live PG 用例；exists 的邮箱读取与 EXISTS
  仍是两次连接级查询，与 Clojure `db/run!` 一样不在事务内。
- 后续：M287 发现管理端已有同名实现且会覆盖本批注册，已删除这里的
  重复路径，统一走管理端事务实现。
- 提交：本批提交（见 `git log -1`）。

---

### 7.380 本轮（2026-12-02，第三百七十九批：backend-rust M285 软配额管理员邮件）

- 目标：补上 `soft-quotes` 下 `send-notification!` 的管理员邮件，此前
  Rust 侧只打一条 warn。
- 实现：`rpc::quotes` 新增 `QuoteReport` 与 `QuoteNotifier` trait，
  `QuoteChecker::with_notifier` 接线；软限流分支在 warn 后调用通知器，
  通知失败只记 warn，不把软限流变成命令失败。
- 落库：`pg::PgQuoteNotifier` 读 `:admins`，按 `<tenant>:default` 队列
  写 `sendmail` task：延迟 30 秒、priority 200、max-retries 4、label
  `quotes-notification`，并按 `wrk/submit!` 的 dedupe 规则先删同 label
  未开始的 pending task。
- 接线：`server` 的 `quote_checker` 用 `config.admins()` 装配通知器；
  没有管理员时保持只记日志。
- 测试：rpc 单元新增 2 条（软限流发一次、硬限流不发）；pg 单元新增
  1 条（主题、正文与空收件人）；rpc quotes 7 条、pg quotes 3 条通过；
  fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：邮件正文保留上游 profile-id 行末尾多出的 `}`；task 行插入
  未跑 live PG。
- 提交：本批提交（见 `git log -1`）。

---

### 7.379 本轮（2026-12-02，第三百七十八批：backend-rust M284 建团队邀请配额前置）

- 目标：消除 `create-team-with-invitations` 在邀请配额超限时留下
  孤儿团队的问题。
- 实现：把 `invitations-per-team` 与 `profiles-per-team` 检查移到
  `create_team` 之前，用一个新的候选 UUID 作为团队 id。新团队没有
  usage 行，配额上限与计数同创建后一致；拒绝时不会写团队、owner 关系
  与默认项目。
- 测试：邀请集成新增一条，两条邀请超过上限 1 时回 400
  `max-quote-reached`（`target=invitations-per-team`），断言团队与邀请
  均未写入；邀请集成 33 条通过；fmt 与 clippy（all targets，
  `-D warnings`）通过。
- 已知偏差：检查与写入仍非同一数据库事务；并发请求仍可能竞争同一
  profile 的配额。
- 提交：本批提交（见 `git log -1`）。

---

### 7.378 本轮（2026-12-02，第三百七十七批：backend-rust M283 组织默认团队配额）

- 目标：补上 Clojure `create-default-organization-team` 里的
  `teams-per-profile` 检查，Rust 侧此前只在 `create-team` 与
  `create-team-with-invitations` 检查。
- 实现：`NitrateCommands` 增加 `with_quotes`；
  `initialize_user_in_organization` 在确认成员尚未入组织、创建默认团队
  之前执行一条 profile 范围检查，拒绝时不会建团队，也不会调用
  `add-profile-to-organization`。
- 接线：`server` 的 `register_nitrate_commands` 收下
  `quote_checker()`；`quotes` flag 关闭时传 `None`，行为不变。
- 测试：nitrate 集成新增一条，超限回 400 `max-quote-reached`
  （`target=teams-per-profile`），断言未建默认团队、未登记组织成员；
  nitrate 集成 119 条通过；fmt 与 clippy（all targets，`-D warnings`）
  通过。
- 结果：15 个配额目标与组织默认团队路径全部接线。
- 提交：本批提交（见 `git log -1`）。

---

### 7.377 本轮（2026-12-02，第三百七十六批：backend-rust M282 媒体存储配额）

- 目标：把 `media-storage-bytes-per-team` 接到
  `upload-file-media-object`。
- 实现：`FileStore` 新增 `file_team_id`（`pg` 侧一条 join `project` 的
  查询；名字避开 `LibraryStore::file_team`）；上传命令在媒体类型与大小
  校验后、落盘前按团队检查，`incr` 取原始上传字节数，与 Clojure
  `(:size content)` 一致。
- 接线：复用 `FileCommands` 的 `quotes`；`quotes` flag 关闭时传 `None`。
- 测试：文件集成新增一条，断言超限回 400 `max-quote-reached`
  （`target=media-storage-bytes-per-team`），且不写媒体行、不落对象；
  文件集成 155 条通过；fmt 与 clippy（all targets，`-D warnings`）通过。
- 结果：15 个配额目标全部接线。已知偏差：`create-default-organization-team`
  的组织初始化路径未接；`pg::file_team_id` 未跑 live PG。
- 提交：本批提交（见 `git log -1`）。

---

### 7.376 本轮（2026-12-02，第三百七十五批：backend-rust M281 上传会话配额）

- 目标：让 `upload-sessions-per-profile` 走统一配额引擎。
- 实现：`FileCommands` 增加 `with_quotes`；`create-upload-session` 在
  分片数校验后优先执行 profile 范围检查。没有 checker 时仍用
  `count_upload_sessions` 与固定上限，行为不变。
- 接线：`register_file_list_commands` 收下 `quote_checker()` 结果并传给
  文件命令组；`with_upload_session_quota` 保留为回退口径。
- 测试：文件集成新增一条，断言超限回 400 `max-quote-reached`
  （`target=upload-sessions-per-profile`）且不写会话；文件集成 154 条
  通过；fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：`quotes` flag 关闭时仍用固定配置；组织初始化未接；仅剩
  `media-storage-bytes-per-team` 未接线。
- 提交：本批提交（见 `git log -1`）。

---

### 7.375 本轮（2026-12-02，第三百七十四批：backend-rust M280 访问申请配额）

- 目标：把 `team-access-requests-per-team` 与
  `team-access-requests-per-requester` 接到 `create-team-access-request`。
- 实现：解析出团队与团队 owner 后、静音与邮件信誉检查前执行两条
  配额检查（team 先、requester 后），与 Clojure 顺序一致；检查抽成
  `check_access_request_quotes`，避免处理函数超出 100 行。
- 接线：复用 `InvitationCommands` 已有的 `quotes`，注册
  `create-team-access-request` 时传入；`quotes` flag 关闭时传 `None`。
- 测试：邀请集成新增两条，分别覆盖团队目标与申请人目标拒绝，均断言
  400 `max-quote-reached` 且不写请求行；邀请集成 32 条通过；fmt 与
  clippy（all targets，`-D warnings`）通过。
- 已知偏差：组织初始化未接；其余 2 个配额目标
  （`upload-sessions-per-profile`、`media-storage-bytes-per-team`）未接线。
- 提交：本批提交（见 `git log -1`）。

---

### 7.374 本轮（2026-12-02，第三百七十三批：backend-rust M279 快照配额）

- 目标：让 `snapshots-per-file` 与 `snapshots-per-team` 走统一的配额
  引擎，不再只读启动时的固定配置。
- 实现：`SnapshotCommands` 增加 `with_quotes`；`create-file-snapshot`
  在取到文件（含 `team_id`/`project_id`）后先按 file 再按 team 检查。
  没有 checker（`quotes` flag 关闭）时仍走原有的 `snapshot_counts` 与
  固定上限，行为不变。
- 接线：`register_snapshot_commands` 收下 `quote_checker()` 结果并传给
  快照命令组；`with_snapshot_quota` 保留为回退口径。
- 测试：文件集成新增两条，分别覆盖 file 与 team 目标经配额引擎拒绝，
  均断言 400 `max-quote-reached` 且不写快照；文件集成 153 条通过；
  fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：`quotes` flag 关闭时仍用固定配置，不会读 `usage_quote`；
  组织初始化未接；其余 4 个配额目标未接线。
- 提交：本批提交（见 `git log -1`）。

---

### 7.373 本轮（2026-12-02，第三百七十二批：backend-rust M278 评论配额）

- 目标：把 `comment-threads-per-file` 与 `comments-per-file` 接到
  `create-comment-thread` 与 `create-comment`。
- 实现：`CommentStore` 新增 `file_scope`，按文件取 `team_id` 与
  `project_id`（`pg` 侧一条 join `project` 的查询）；`CommentCommands`
  增加 `with_quotes`，创建线程先查线程数再查评论数，创建回复只查
  评论数，顺序与 Clojure 一致。配额检查在权限检查之后、写库之前。
- 接线：`register_comment_commands` 收下 `quote_checker()` 结果并传给
  `CommentCommands`；`quotes` flag 关闭时传 `None`，行为不变。
- 测试：评论集成新增两条，一条覆盖线程命令的两条配额（线程有余、评论
  到顶），一条覆盖回复的评论配额，均断言 400 `max-quote-reached` 且不
  写库；评论集成 13 条通过；fmt 与 clippy（all targets，`-D warnings`）
  通过。
- 已知偏差：`pg` 侧 `file_scope` 只有编译验证，未跑 live PG；组织初始化
  未接；其余 6 个配额目标未接线。
- 提交：本批提交（见 `git log -1`）。

---

### 7.372 本轮（2026-12-02，第三百七十一批：backend-rust M277 字体配额）

- 目标：把 `font-variants-per-team` 接到 `create-font-variant`。
- 实现：`FontCommands` 增加 `with_quotes`；建变体时在团队编辑权限与
  font 归属检查之后、读取上传分片之前执行一条 team 范围检查，与
  Clojure 命令的检查顺序一致。请求带 `profile_id` 与 `team_id`。
- 接线：`register_file_commands` 收下 `quote_checker()` 结果并传给
  `FontCommands`；`quotes` flag 关闭时传 `None`，行为不变。
- 测试：字体集成新增两条，一条断言超限回 400 `max-quote-reached`
  （`target=font-variants-per-team`）且不写元数据、不读分片，一条断言
  未超限正常插入；字体集成 23 条通过；fmt 与 clippy（all targets，
  `-D warnings`）通过。
- 已知偏差：`create-default-organization-team` 未接；其余 8 个配额目标
  未接线。
- 提交：本批提交（见 `git log -1`）。

---

### 7.371 本轮（2026-12-02，第三百七十批：backend-rust M276 团队配额）

- 目标：把 `teams-per-profile` 接到普通 `create-team`。
- 实现：`TeamCommands` 增加 `with_quotes`；`create-team` 在参数校验后、
  写库前执行一条 profile 范围检查。请求只带 `profile_id`，与 Clojure
  `::create-team` 的 `quotes/check!` 口径一致。
- 接线：`server` 的 `register_team_commands` 收下已有的
  `quote_checker()`；`quotes` flag 关闭时传 `None`，行为不变。
- 测试：团队集成新增两条，一条断言超限回 400 `max-quote-reached`
  （`target=teams-per-profile`）且不写库，一条断言未超限正常创建；
  团队集成 36 条、rpc lib 374 条通过；fmt 与 clippy（all targets，
  `-D warnings`）通过。
- 已知偏差：`create-default-organization-team` 仍只在 Clojure 侧检查，
  Rust 路径未接组织初始化；其余 9 个配额目标未接线。
- 提交：本批提交（见 `git log -1`）。

---

### 7.370 本轮（2026-12-02，第三百六十九批：backend-rust M275 邀请配额）

- 目标：把 `invitations-per-team` 与 `profiles-per-team` 接到团队邀请
  的两条创建路径。
- 实现：`InvitationCommands` 增加 `with_quotes`；常规邀请在权限检查后、
  查邀请人前按本次邮箱数执行两条配额检查。`create-team-with-invitations`
  在建团队前检查 `teams-per-profile`，建团队后再按新团队 id 检查另外
  两条。
- 接线：`server` 把已有的 `quote_checker()` 结果传给邀请命令组；
  `quotes` flag 关闭时仍传入 `None`，行为不变。
- 测试：邀请集成新增三条，覆盖邀请数超限、人数超限与建团队前团队数
  超限，均断言 400 `max-quote-reached` 且不写邀请；邀请集成 30 条、
  rpc lib 374 条通过；fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：`create-team-with-invitations` 在建团队后才发现邀请配额
  超限时会留下团队，因为 Rust 路径尚无覆盖整条命令的事务；其余 10 个
  配额目标仍未接线。
- 提交：本批提交（见 `git log -1`）。

---

### 7.369 本轮（2026-12-02，第三百六十八批：backend-rust M274 配额接线）

- 目标：把 M273 的配额引擎接到三个写命令。
- 实现：`QuoteChecker` 改为持有 `Arc<dyn QuoteStore>`，便于命令组
  注入；`ProjectCommands`、`CreateFileCommands`、
  `AccessTokenCommands` 增加 `with_quotes`，分别在建项目、建文件、
  建访问令牌前执行 `projects-per-team`、`files-per-project` 与
  `access-tokens-per-profile` 检查。
- 接线：`server` 在 `quotes` flag 打开时构造检查器，逐目标读取
  `PENPOT_QUOTES_*` 作为缺行回退，`soft-quotes` 打开时只告警；
  flag 关闭时命令组拿到 `None`，行为与之前一致。
- 测试：`rpc/tests/projects.rs` 新增两条（超限回 400
  `max-quote-reached` 且不写库、未超限正常创建）；projects 集成
  21 条通过；rpc lib 374 条；fmt 与 clippy（all targets，
  `-D warnings`）通过。
- 已知偏差：其余 12 个目标仍未接线；配额检查与写入不在同一
  事务（Clojure 的 `db/run!` 包住整条命令）。
- 提交：本批提交（见 `git log -1`）。

---

### 7.368 本轮（2026-12-02，第三百六十七批：backend-rust M273 用量配额引擎）

- 目标：移植 `app.rpc.quotes` 的 `generic-check!`，为后续命令接线
  准备统一入口。
- 实现：新增 `rpc::quotes`：15 个目标及 profile/team/project/file
  四种 scope、`QuoteRequest`、`QuoteStore` trait 与 `QuoteChecker`。
  限额取 `usage_quote` 匹配行的最大值，缺行回退配置值；
  `soft-quotes` 只记警告。超限回
  `:restriction/:max-quote-reached`，带 target/quote/count。
  `media-storage-bytes-per-team` 默认 20 GiB，其余默认不限。
- 适配：`pg::PgQuoteStore` 按四种 scope 复述 `sql:get-quotes-1..4`，
  并为 15 个目标复述计数 SQL（含 profiles-per-team 的成员加有效邀请、
  media 的六路 UNION 字节和）。
- 测试：rpc 5 条（最后一位通过、下一位拒绝、缺行回退、soft 模式、
  scope 缺参、media 默认值），pg 2 条（每个目标有计数语句、scope
  对齐）；rpc lib 374 条通过；fmt 与 clippy（all targets，
  `-D warnings`）通过。
- 已知偏差：尚未接入任何命令；未发送 `send-notification!` 的
  管理员邮件。
- 提交：本批提交（见 `git log -1`）。

---

### 7.367 本轮（2026-12-02，第三百六十六批：backend-rust M272 网格轨道数值）

- 目标：补齐 M271 留下的 `schema:grid-track` 数值口径。
- 实现：`check_grid_tracks` 的 `:value` 改走
  `check_non_negative_safe`，nil 仍表示未设置，负数与超出有符号
  32 位范围的值报错。旧的非负检查已无调用者，一并删除。
- 测试：新增 `grid_track_values_use_safe_range`，覆盖正整数、
  正小数与 nil 通过，以及 `2_147_483_648` 与 `-1` 被拒；rpc lib
  369 条；fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：无。
- 提交：本批提交（见 `git log -1`）。

---

### 7.366 本轮（2026-12-02，第三百六十五批：backend-rust M271 布局数值范围）

- 目标：对齐 `schema:layout-attrs` 与 `schema:layout-child-attrs`
  的数值口径，并允许 margin 使用负值。
- 实现：`check_layout_gap`、padding 与 min/max 改走
  `check_non_negative_safe`；margin 增加 signed 分支并走
  `check_safe_number`；`layout-item-z-index` 也只接受安全数值。
  错误信息会明确区分非负安全数值与有符号安全数值。
- 测试：新增 `layout_numbers_use_safe_ranges_and_signed_margins`，
  覆盖合法负 margin、合法正/零布局值，以及 gap、padding、margin、
  min/max、z-index 超范围时的报错；rpc lib 368 条；fmt 与 clippy
  （all targets，`-D warnings`）通过。
- 已知偏差：grid track 的 `:value` 仍沿用旧的非负检查，留待下一批。
- 提交：本批提交（见 `git log -1`）。

---

### 7.365 本轮（2026-12-02，第三百六十四批：backend-rust M270 网格 nil 尺寸）

- 目标：对齐 grid 与 default-grids 参数里 `[:maybe ...]` 的可空数值。
- 实现：`check_grid` 与 `check_default_grids` 的 `:size` 改用
  `check_optional_safe_number`；default-grids 的
  margin/item-length/gutter 同样允许 nil。`check_min` 仍跳过 nil。
- 测试：新增 `nil_grid_sizes_are_allowed`，覆盖 shape square grid 与
  page column default-grid 的 nil size/margin；rpc lib 367 条；fmt 与
  clippy（all targets，`-D warnings`）通过。
- 已知偏差：无。
- 提交：本批提交（见 `git log -1`）。

---

### 7.364 本轮（2026-12-02，第三百六十三批：backend-rust M269 库颜色闭集）

- 目标：对齐 `schema:library-color-attrs` 的 `:closed true`。
- 实现：`check_colors` 对每个库颜色调用 `check_closed`，只允许
  id/name/path/opacity/modified-at/plugin-data 与
  color/gradient/image 三种颜色来源。
- 测试：颜色用例增加未知键并断言 `has unknown key`；rpc lib 366
  条；fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：无。
- 提交：本批提交（见 `git log -1`）。

---

### 7.363 本轮（2026-12-02，第三百六十二批：backend-rust M268 frame variant 字段）

- 目标：补齐 frame 合并的 `ctv/schema:variant-shape` 与
  `ctv/schema:variant-container`。
- 实现：frame 分支新增 `variant-id` 的 uuid 检查、
  `variant-name`/`variant-error` 的字符串检查，以及
  `is-variant-container` 的布尔检查。
- 测试：新增 `frame_variant_fields_are_checked`，四种字段各给一个
  错误值并逐项断言；rpc lib 366 条；fmt 与 clippy（all targets，
  `-D warnings`）通过。
- 已知偏差：无。
- 提交：本批提交（见 `git log -1`）。

---

### 7.362 本轮（2026-12-02，第三百六十一批：backend-rust M267 typography 附加字段）

- 目标：补齐 `schema:typography` 的 `:modified-at` 与 `:plugin-data`。
- 实现：`check_typographies` 对每条排版调用
  `check_optional_instant` 与 `check_plugin_data`，错误标签带
  typography id。
- 测试：新增 `typography_optional_fields_are_checked`，覆盖非
  instant 时间与非 keyword 插件 id；rpc lib 365 条；fmt 与 clippy
  （all targets，`-D warnings`）通过。
- 已知偏差：无。
- 提交：本批提交（见 `git log -1`）。

---

### 7.361 本轮（2026-12-02，第三百六十批：backend-rust M266 shape touched 集合）

- 目标：对齐 `schema:shape-generic-attrs` 中 `:touched` 的
  `[:maybe [:set :keyword]]`。
- 实现：`check_shape_touched` 只接受 set/ordered-set；nil 仍放行，
  vector 等普通集合报 `is not a set`，非关键字条目继续逐项报错。
- 测试：非关键字夹具改成 set，新增 vector 被拒断言；rpc lib 364
  条；fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：无。
- 提交：本批提交（见 `git log -1`）。

---

### 7.360 本轮（2026-12-02，第三百五十九批：backend-rust M265 shape plugin-data）

- 目标：补齐 `schema:shape-generic-attrs` 的 `:plugin-data`。
- 实现：`check_plugin_data` 改为接受标签；顶层仍用 `plugin-data`，
  页面/组件容器与库颜色带上自身 id。`check_shape_generic` 对每个
  shape 的 `:plugin-data` 调用同一检查。
- 测试：`plugin_data_and_overlay_positions_are_checked` 增加 shape 级
  非 map 与嵌套非字符串值两条断言；rpc lib 364 条；fmt 与 clippy
  （all targets，`-D warnings`）通过。
- 已知偏差：无。
- 提交：本批提交（见 `git log -1`）。

---

### 7.359 本轮（2026-12-02，第三百五十八批：backend-rust M264 token 集合字段收紧）

- 目标：对齐 `schema:active-themes`（`[:set :string]`）、
  `schema:token-theme-attrs` 的 `:sets`（`[:set :string]`）与
  `schema:tokens-status-attrs` 的两个 id 集合（`[:set ::sm/uuid]`）。
- 实现：新增 `check_string_set` 与 `check_uuid_set`，只接受
  `Value::Set` 与 `Value::OrderedSet`；tokens-lib 的 active-themes、
  token-theme 的 sets、tokens-status 的 active-theme-ids 与
  active-set-ids 全部改走新助手。
- 测试：夹具里的 active-themes 与主题 sets 改成 set；非字符串、非
  uuid 断言保留，新增 vector 被拒的断言；过长测试拆成独立的
  tokens-lib、tokens-status 与 theme-sets 用例。rpc lib 364 条；fmt
  与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：active-themes 只按 malli 校验字符串集合，不校验主题路径
  是否存在。
- 提交：本批提交（见 `git log -1`）。

---

### 7.358 本轮（2026-12-02，第三百五十七批：backend-rust M263 token-set tokens 有序 map）

- 目标：对齐 `schema:token-set-attrs` 中 `:tokens` 的
  `[:fn d/ordered-map?]` 约束。
- 实现：`check_token_set` 在检查 token 内容前先要求 `:tokens` 是
  `Value::OrderedMap`；普通 map 直接报错并停止下钻，避免后续按
  token 名继续产生噪声。
- 测试：`token_sets_and_tokens_are_checked` 的两处 token 夹具改用
  ordered map，新增普通 map 被拒绝的断言；rpc lib 362 条；fmt 与
  clippy（all targets，`-D warnings`）通过。
- 已知偏差：无；`schema:token` 的 `:value` 是 `::sm/any`，只要求键
  存在，与 malli 一致。
- 提交：本批提交（见 `git log -1`）。

---

### 7.357 本轮（2026-12-02，第三百五十六批：backend-rust M262 shadow/export/blur 口径）

- 目标：与 malli 的非闭集 map 对齐，并补齐 shadow 的必填字段。
- 实现：`check_shadow` 去掉多余键拒绝（malli 未标 `:closed`），改为
  要求 style/offset-x/offset-y/blur/spread/hidden/color 全部存在；
  export 与 background-blur 同样不再拒绝多余键，后者补要求 value 与
  hidden。删除不再使用的 `SHADOW_KEYS`。
- 测试：shadow 用例把「未知键」断言换成「缺 offset-x」断言；rpc lib
  362 条；fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：完整 malli `schema:data` 未逐项移植。
- 提交：本批提交（见 `git log -1`）。

---

### 7.356 本轮（2026-12-02，第三百五十五批：backend-rust M261 网格/导出/动画数值）

- 目标：补齐 shape grid、export 与 interaction animation 的数值口径。
- 实现：`check_grid` 的 `:size` 增加安全数值检查，margin/gutter/
  item-length 改走允许 nil 的 `check_optional_safe_number`；export
  `:scale` 必须是正的安全数值；animation `:duration` 必须是安全整数
  （有符号 32 位）。删除不再使用的 `check_optional_number`。
- 测试：既有断言改用新文案；rpc lib 362 条；fmt 与 clippy
  （all targets，`-D warnings`）通过。
- 已知偏差：完整 malli `schema:data` 未逐项移植。
- 提交：本批提交（见 `git log -1`）。

---

### 7.355 本轮（2026-12-02，第三百五十四批：backend-rust M260 几何原语数值范围）

- 目标：让 rect、point、matrix 与圆角半径对齐 `::sm/safe-number` /
  `::sm/safe-double`。
- 实现：`check_rect` 要求 x/y/width/height 与四个角点
  (x1/y1/x2/y2) 都是安全数值，缺失同样报错；`check_point_at` 的
  x/y、`check_matrix` 的 a–f、rect/circle 的 rx/ry 改走
  `safe_number`。
- 测试：夹具补齐角点字段；既有断言改用 `is not a safe number`。
  rpc lib 362 条；fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：完整 malli `schema:data` 未逐项移植。
- 提交：本批提交（见 `git log -1`）。

---

### 7.354 本轮（2026-12-02，第三百五十三批：backend-rust M259 库颜色附加字段）

- 目标：补齐 `schema:library-color` 的 `:modified-at` 与
  `:plugin-data`。
- 实现：`check_colors` 对每个库颜色调用 `check_optional_instant`
  与 `check_plugin_data`，与 typography、container 的口径一致。
- 测试：`a_color_needs_one_kind_and_a_unit_opacity` 增加非 instant
  的 `modified-at` 与非 map 的 `plugin-data` 两个断言；rpc lib 362
  条通过，fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：完整 malli `schema:data` 未逐项移植。
- 提交：本批提交（见 `git log -1`）。

---

### 7.353 本轮（2026-12-02，第三百五十二批：backend-rust M258 文本 fills 与 position-data）

- 目标：让文本节点的 `:fills` 走完整 fill 校验，position-data 的几何
  字段对齐 `::sm/safe-number`。
- 实现：`check_maybe_paints` 逐项调用 `check_fill`（标签带
  `:fills[index]`），不再只看条目是否为 map；position-data 的
  x/y/width/height 改用 `safe_number`。
- 测试：新增 `text_node_fills_are_validated`（opacity 2.0 报
  `not between 0 and 1`）；既有 position-data 断言改用新文案。
  rpc lib 362 条；fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：malli 的 `schema:fills` 向量上限未设；完整 malli
  `schema:data` 未逐项移植。
- 提交：本批提交（见 `git log -1`）。

---

### 7.352 本轮（2026-12-02，第三百五十一批：backend-rust M257 shape 数值范围与 blur）

- 目标：把 shape、描边、阴影、渐变与 blur 的数值字段对齐
  `::sm/safe-number` 与 `::sm/non-negative-safe-number`。
- 实现：新增 `non_negative_safe_number` 与 `check_non_negative_safe`。
  几何 x/y/width/height、rotation、proportion、opacity、渐变几何、
  stroke-opacity/dash/gap、shadow 的 offset/spread 改为安全数值；
  r1–r4、stroke-width 与四边、shadow/blur 的 blur 值改为非负安全
  数值。`check_blur` 补齐 `schema:blur`：必须有 UUID `:id`、
  `:type` 为 `layer-blur`、非负安全 `:value` 与布尔 `:hidden`。
- 测试：新增 `shape_numbers_keep_safe_ranges`；既有断言改用新文案。
  rpc lib 361 条；fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：text 专属数值字段（字号/字重等）未做范围检查；完整
  malli `schema:data` 未逐项移植。
- 提交：本批提交（见 `git log -1`）。

---

### 7.351 本轮（2026-12-02，第三百五十批：backend-rust M256 page 数值范围）

- 目标：让 page 的整型与数值字段对齐 `::sm/int` 与
  `::sm/safe-number`。
- 实现：新增 `safe_number`（有限且落在有符号 32 位范围内）与
  `check_safe_number`。`check_page_fields` 要求 `:index` 为整数、
  `:pixel-grid-opacity` 为安全数值；guide 的 `:position`、
  default-grids 的 `:size`/`:margin`/`:item-length`/`:gutter` 与
  grid-color 的 `:opacity` 同样按安全数值校验，原有下限检查保留。
- 测试：新增 `page_numbers_keep_integer_and_safe_ranges`，覆盖小数
  index、超范围 opacity、guide position 与 square 参数；既有断言
  改为新错误文案。rpc lib 360 条；fmt 与 clippy（all targets，
  `-D warnings`）通过。
- 已知偏差：shape 的数值字段仍只校验类型，未做范围检查；完整
  malli `schema:data` 未逐项移植。
- 提交：本批提交（见 `git log -1`）。

---

### 7.350 本轮（2026-12-02，第三百四十九批：backend-rust M255 token set 路径一致性）

- 目标：保证 sets 树的键与 token set 自身的 `:name` 一致，并拒绝
  `S-`/`G-` 前缀混用。
- 实现：`check_token_set_map` 增加 `prefix`；节点键必须以 `S-` 或
  `G-` 开头，其余报 `unexpected set key`。带 keyword 属性的节点按
  token set 校验，`:name` 必须等于由树键拼出的全路径，且必须挂在
  `S-` 键下；组节点必须挂在 `G-` 键下、为 ordered map，并把全路径
  传给下一层。
- 测试：`token_set_paths_must_match_their_names` 覆盖裸键、组内
  路径与名称不匹配、组键下直接放 token set 三种情况；既有夹具改为
  `G-core -> S-colors`。rpc lib 359 条；fmt 与 clippy（all targets，
  `-D warnings`）通过。
- 已知偏差：完整 malli `schema:data` 仍未逐项移植。
- 提交：本批提交（见 `git log -1`）。

---

### 7.349 本轮（2026-12-02，第三百四十八批：backend-rust M254 token 主题路径一致性）

- 目标：保证 themes 树的键与主题自身的 `:group`/`:name` 一致。
- 实现：`check_token_theme_map` 逐项校验后，把 `:group` 与组键、
  `:name` 与主题键分别比较；不一致时报
  `does not match its key`。缺失或类型错误仍由 `check_token_theme`
  负责。
- 测试：rpc lib 358 条（新增组键与名称不匹配断言）；fmt 与 clippy
  （all targets，`-D warnings`）通过。
- 已知偏差：token set 的树键与 `:name` 一致性未检查；完整 malli
  `schema:data` 仍未逐项移植。
- 提交：本批提交（见 `git log -1`）。

---

### 7.348 本轮（2026-12-02，第三百四十七批：backend-rust M253 component 容器字段）

- 目标：补 `cty/schema:component` 的组件专属字段。
- 实现：新增 `check_component_fields`，要求 `:path` 为字符串、
  `:main-instance-id` 与 `:main-instance-page` 为 UUID；`:variant-id`
  可选 UUID；`:variant-properties` 可选向量，每项要求字符串
  `:name`/`:value` 且长度不超过 60。页面继续走 `check_page_fields`。
- 测试：rpc lib 357 条（新增组件缺 path、缺主实例引用与超长属性
  断言）；fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：组件 `:objects` 仍按 schema 可选；未跑真实组件文件语料。
- 提交：本批提交（见 `git log -1`）。

---

### 7.347 本轮（2026-12-02，第三百四十六批：backend-rust M252 token 有序 map 与重复 id）

- 目标：补齐 `schema:token-sets` 与 `schema:token-themes` 的
  ordered-map 约束和 `not-repeated-ids`。
- 实现：tokens-lib 的 `:sets` 与 `:themes` 必须是 `linked/map`；
  sets 组树的每个组节点也必须是 ordered map。遍历 sets 时收集
  token set 的 `:id`，重复即报 `repeats a token set id`。
- 测试：rpc lib 356 条（新增有序 map 拒绝、组节点拒绝与重复 id
  3 条断言）；全量 rpc 集成测试通过；fmt 与 clippy
  （all targets，`-D warnings`）通过。
- 已知偏差：完整 malli `schema:data` 仍未逐项移植；旧文件若把
  tokens-lib 写成普通 map，会被拒绝，与 Clojure schema 一致。
- 提交：本批提交（见 `git log -1`）。

---

### 7.346 本轮（2026-12-02，第三百四十五批：backend-rust M251 tokens-status 名称解析）

- 目标：补 `cfo/names->ids`，把 binfile 的 `tokens-status.json` 里的
  主题路径与集合名还原成 UUID。
- 实现：`ImportedFile.tokens_status` 改存 `Value`；`assemble_file`
  读取 `activeThemes`/`activeSets`（同时兼容 JSON 文档 kebab 化后的
  `active-themes`/`active-sets`），按库中主题路径与集合全名查 id，
  未知名称丢弃、重复只留一次；没有 tokens-lib 时两个集合都为空。
- 形态：输出 `penpot/tokens-status/v1` tagged 值，与 Clojure 的
  Fressian handler 同名；主题路径按 `/` 切分并去空格，集合树深度
  上限 64。
- schema：`check_tokens_status` 接受带版本后缀的标签，并解开单字段
  列表后再校验；迁移 0027 生成的标签同步改为 `/v1`，避免 Clojure
  读回时找不到 handler。
- 测试：binfile 110 条（新增名称解析、重复/未知名称、空库与导入
  纵切）；rpc lib 355 条与全量集成测试通过；fmt 与 clippy
  （all targets，`-D warnings`）通过。
- 已知偏差：`$extensions` 与 token 引用解析仍未移植；没有真实老
  binfile 的 tokens-status 语料。
- 提交：本批提交（见 `git log -1`）。

---

### 7.345 本轮（2026-12-02，第三百四十四批：backend-rust M250 shape 引用与 touched）

- 目标：补 `schema:shape-generic-attrs` 的 `:page-id` 与 `:touched`。
- 实现：抽出 `check_shape_refs` 统一校验 `:component-id`、
  `:component-file`、`:shape-ref`（nil 或 UUID）与 `:page-id`（UUID）；
  新增 `check_shape_touched`，`:touched` 允许 nil，否则必须是 keyword
  集合。`check_shape_fields` 保持 100 行以内。
- 测试：`file_schema` 42 条（新增 1 条：合法 UUID/关键字集合、nil
  touched，以及非 UUID page-id 与非 keyword 集合），rpc 全量 355 条，
  fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：`touched` 只校验元素类型，不校验允许的关键字闭集；完整
  malli `schema:data` 仍未逐项移植。
- 提交：本批提交（见 `git log -1`）。

### 7.344 本轮（2026-12-02，第三百四十三批：backend-rust M249 default-grids）

- 目标：补 `ctg/schema:default-grids` 的页面网格默认值。
- 实现：`check_default_grids` 接受可选的 `:square`/`:row`/`:column`，
  每项必须是 map 且有 `:color`（复用 `check_grid_color` 校验 hex 与
  opacity）；square 的 `:size` 下限 0.01，row/column 的 `:type` 取
  `GRID_ALIGNMENTS`、`:size` 下限 1，`margin`/`item-length`/`gutter`
  可选数字。
- 测试：`file_schema` 41 条（新增 1 条：合法 square/row 与越界 size、
  缺 opacity、未知对齐、非数字 gutter），rpc 全量 354 条，fmt 与
  clippy（all targets，`-D warnings`）通过。
- 已知偏差：网格默认值只做类型与范围检查，不校验跨字段一致性；
  完整 malli `schema:data` 仍未逐项移植。
- 提交：本批提交（见 `git log -1`）。

### 7.343 本轮（2026-12-02，第三百四十二批：backend-rust M248 container 公共字段）

- 目标：补 `ctn/schema:container` 中 page 与 component 共用的字段。
- 实现：`check_container` 共用 `check_optional_string` 与
  `check_optional_instant` 校验 `:path`（字符串或 nil）与
  `:modified-at`（instant），并把 `:plugin-data` 检查从 page 专用
  提升到容器层，避免页面与组件各写一份。
- 测试：`file_schema` 40 条（新增 1 条：字符串/nil path、millis 与
  verbose instant，以及非法 path 与 modified-at），rpc 全量 353 条，
  fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：`:objects` 的元素仍只按 shape 校验，组件容器的额外元数据
  未逐项移植；`:default-grids` 未校验。
- 提交：本批提交（见 `git log -1`）。

### 7.342 本轮（2026-12-02，第三百四十一批：backend-rust M247 page 字段）

- 目标：补 `ctp/schema:page` 除 `:objects` 外的页面字段。
- 实现：`check_page_fields` 校验 `:background`/`:pixel-grid-color` 为
  hex 颜色、`:pixel-grid-opacity` 为数字、`:background-token` 为
  token 名（允许 nil），并复用 `check_plugin_data`。`check_page_flows`
  要求 UUID 键与 `:id`/`:name`/`:starting-frame`；`check_page_guides`
  要求 UUID 键、`:id`、`:axis` 为 x/y、数字 `:position`，可选
  `:frame-id` 与 hex `:color`；`check_comment_thread_positions` 要求
  UUID 键、`:frame-id` 与 x/y 点。
- 测试：`file_schema` 39 条（新增 2 条：合法页面字段与各类非法值），
  rpc 全量 352 条，fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：`:default-grids` 未校验；完整 malli `schema:data` 仍未
  逐项移植；无真实老文件语料。
- 提交：本批提交（见 `git log -1`）。

### 7.341 本轮（2026-12-02，第三百四十批：backend-rust M246 token-theme 树）

- 目标：按 `ctob/schema:token-themes` 与
  `ctob/schema:token-theme-attrs` 校验主题组与主题叶子。
- 实现：`check_token_theme_map` 要求主题组 `字符串 -> 字符串 -> 主题`
  的两层结构，组键与主题键都是字符串、组节点是 map；主题节点先解包
  `penpot/token-theme*` 标签。`check_token_theme` 要求 UUID `:id` 与
  字符串 `:name`，`:group`/`:description`/`:external-id` 为可选字符串、
  `:is-source` 为可选布尔、`:modified-at` 为可选 instant、`:sets` 为
  可选字符串集合。
- 测试：`file_schema` 37 条（新增 1 条：合法主题与非法 id、name、
  group、is-source、sets、modified-at），rpc 全量 350 条，fmt 与
  clippy（all targets，`-D warnings`）通过。
- 已知偏差：完整 malli `schema:data` 仍未逐项移植；有序 map、重复 id
  与主题路径一致性没有在 transit 值上检查；无真实老文件语料。
- 提交：本批提交（见 `git log -1`）。

### 7.340 本轮（2026-12-02，第三百三十九批：backend-rust M245 token-set 与 token 叶子）

- 目标：按 `ctob/schema:token-sets`、`ctob/schema:token-set-attrs`
  与 `cto/schema:token-attrs` 校验 sets 树与 token 叶子。
- 实现：`check_token_set_map` 递归走组节点，键必须是字符串、节点必须
  是 map、嵌套上限 64 层；带 keyword 属性的节点按 token set 校验。
  `check_token_set` 要求 UUID `:id`、规范化 `:name`（无首尾空格、
  无空段）、可选字符串 `:description`、可选 instant `:modified-at`
  与字符串键的 `:tokens` map。`check_token` 要求 UUID `:id`、合法
  token 名、20 种 token 类型之一、存在 `:value`，并复用 M225 的
  `valid_token_name`。`penpot/token-set`/`penpot/token` 的 Fressian
  单对象标签会先解包再校验。
- 测试：`file_schema` 36 条（新增 1 条：合法组/集/令牌与非法 id、
  未规范化集名、非法令牌名、未知类型、缺 value），rpc 全量 349 条，
  fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：只校验 sets 侧；token-theme 树仍停在 map 层；有序 map
  与 `not-repeated-ids` 无法在 transit 值上区分；无真实老文件语料。
- 提交：本批提交（见 `git log -1`）。

### 7.339 本轮（2026-12-02，第三百三十八批：backend-rust M244 tokens-lib 与 tokens-status 外层结构）

- 目标：按 `ctob/schema:tokens-lib` 与 `ctos/schema:tokens-status`
  校验 file-data 中令牌库与令牌状态的外层结构。
- 实现：`check_tokens_lib` 接受 `penpot/tokens-lib*` 标签的三段
  `[sets themes active-themes]`，也接受旧文件里的普通 map；要求
  `:sets`/`:themes` 为 map、`:active-themes` 为字符串集合，段数不符
  、未知标签与非集合都报错。`check_tokens_status` 接受
  `penpot/tokens-status` 标签或普通 map，`:active-theme-ids` 与
  `:active-set-ids` 可选，存在时必须是 UUID 集合。
- 测试：`file_schema` 35 条（新增 1 条：段数不足、非 map 集合、普通
  map 形态与非法 UUID 条目），rpc 全量 348 条，fmt 与 clippy（all
  targets，`-D warnings`）通过。
- 已知偏差：只校验外层，token-set、token-theme 与 token 叶子字段
  未逐层移植；没有真实老文件语料做回归。
- 提交：本批提交（见 `git log -1`）。

### 7.338 本轮（2026-12-02，第三百三十七批：backend-rust M243 plugin-data 与 overlay 坐标）

- 目标：补 `schema:plugin-data` 与 interaction 的 `overlay-position`。
- 实现：`check_plugin_data` 要求顶层 key 是 keyword、值是从字符串到
  字符串的 map；`overlay-position` 复用新的 `check_point_at`，x/y
  都必填且为数字，缺 y 会报错。
- 测试：`file_schema` 34 条（新增 1 条：plugin-data 键值与缺 y 的
  overlay 坐标），rpc 全量 347 条，fmt 与 clippy（all targets，
  `-D warnings`）通过。
- 已知偏差：`tokens-lib`/`tokens-status` 的 file-data 结构仍未校验；
  没有真实老文件语料做回归。
- 提交：本批提交（见 `git log -1`）。

### 7.337 本轮（2026-12-02，第三百三十六批：backend-rust M242 shape 基础字段必填）

- 目标：按 `schema:shape-base-attrs` 与 `schema:shape-geom-attrs` 把
  shape 的必填字段补齐。
- 实现：`:name` 必须是字符串；`:x`/`:y`/`:width`/`:height` 必填，
  bool/path 允许 nil，其它类型必须是数字；`:parent-id`/`:frame-id`
  必填 UUID；`:selrect` 必填 rect（x/y/width/height 数字）；`:points`
  必填点集合（每点 x/y 数字）；`:transform` 与 `:transform-inverse`
  必填 a–f 数字。`check_geometry` 拆成
  `check_rect`/`check_point`/`check_matrix`。
- 测试：`file_schema` 33 条（新增 3 条：缺基础字段、字段类型、
  bool/path 的 nil 几何），rpc 全量 346 条，fmt 与 clippy（all
  targets，`-D warnings`）通过。
- 已知偏差：`plugin-data` 未校验；`overlay-position` 只校验 x/y；
  没有真实老文件语料做回归。
- 提交：本批提交（见 `git log -1`）。

### 7.336 本轮（2026-12-02，第三百三十五批：backend-rust M241 interaction 必填字段）

- 目标：让 `schema:interaction` 与 `schema:animation` 的必填项与
  `action-type`/`animation-type` 分支对齐。
- 实现：interaction 必须有 `action-type` 与 `event-type`；`open-url`
  必须带字符串 `url`；animation 必须有 `animation-type` 与 `easing`；
  slide 还要求 `way`、`direction`、`offset-effect`，push 要求
  `direction`。新增 `require_key` 统一报缺键。
- 测试：`file_schema` 30 条（新增 1 条：缺 action/url 与 slide/push
  动画部件），rpc 全量 343 条，fmt 与 clippy（all targets，
  `-D warnings`）通过。
- 已知偏差：`plugin-data` 未校验；图形基础字段仍是「存在才校验」；
  `overlay-position` 只校验 x/y 数字，未校验 point record。
- 提交：本批提交（见 `git log -1`）。

### 7.335 本轮（2026-12-02，第三百三十四批：backend-rust M240 svg 溯源与 viewer 标记）

- 目标：补 `schema:shape-generic-attrs` 剩余的 `hide-in-viewer` 与四个
  `svg-*` 字段。
- 实现：`hide-in-viewer` 进入通用布尔位；`svg-attrs`、`svg-defs`、
  `svg-transform`、`svg-viewbox` 存在时必须是 map；旧文件里的
  `svg-transform`/`svg-viewbox` 可能是普通 map 而不是 record，检查
  停留在 map 层，与 schema 的宽口径一致。
- 测试：`file_schema` 29 条（新增 1 条：viewer 标记与 svg 字段类型），
  rpc 全量 342 条，fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：`plugin-data` 仍未校验；图形基础字段（name/selrect/points/
  transform/parent-id/frame-id 与几何必填）仍是「存在才校验」。
- 提交：本批提交（见 `git log -1`）。

### 7.334 本轮（2026-12-02，第三百三十三批：backend-rust M239 枚举取值与可空字段）

- 目标：把 `check_shape_scalars` 里只校验「是 keyword」的字段收紧到
  `::sm/one-of` 的实际取值集合，并对齐两处 `[:maybe …]` 字段。
- 实现：shape `:type` 按 `shape-types` 闭集校验；`blend-mode`、
  `constraints-h`/`constraints-v`、`layout-item-h-sizing`/
  `layout-item-v-sizing`、`layout-item-align-self` 与 bool `:bool-type`
  改用 `check_one_of`；`rotation`、`flip-x`、`flip-y` 接受 nil，
  `check_optional_bool` 支持可空布尔。
- 测试：`file_schema` 28 条（新增 2 条：未知 shape 类型与各枚举取值、
  可空 rotation/flip），rpc 全量 341 条，fmt 与 clippy（all targets，
  `-D warnings`）通过。
- 已知偏差：基础几何与 `selrect`/`points`/`transform` 仍按存在才校验；
  `svg-attrs` 等四个 map 字段与 interaction 的 action 闭集未收紧。
- 提交：本批提交（见 `git log -1`）。

### 7.333 本轮（2026-12-02，第三百三十二批：backend-rust M238 图形专属属性 schema）

- 目标：补 `schema:group-attrs`、`schema:frame-attrs`、`schema:bool-attrs`、
  `schema:rect-attrs`/`schema:circle-attrs`、`schema:image-attrs` 与
  `schema:svg-raw-attrs`，让各类 shape 的专属字段进入文件校验。
- 实现：group/frame/bool 必须有 `:shapes`（条目 UUID 由通用检查负责）；
  bool 必须有 keyword `:bool-type` 与路径 `:content`，复用 `check_path`；
  frame 的 `hide-fill-on-export`/`show-content`/`use-for-thumbnail` 必须是
  布尔；rect/circle 的 `rx`/`ry` 必须是数字；image 的 `metadata` 必须有
  整数 `width`/`height`、UUID `id` 与可选字符串 `mtype`；svg-raw 的
  `content` 只能是 map 或 string。
- 测试：`file_schema` 26 条（新增 3 条：组/帧/布尔子项与帧开关、图片
  metadata、svg-raw 内容与圆角），rpc 全量 339 条，fmt 与 clippy
  （all targets，`-D warnings`）通过。
- 已知偏差：x/y/width/height 与 `selrect`/`points`/`transform` 仍是
  「存在才校验」，未按 `schema:shape-base-attrs` 强制必填；shape `:type`
  仍未做闭集检查。
- 提交：本批提交（见 `git log -1`）。

### 7.332 本轮（2026-12-02，第三百三十一批：backend-rust M237 布局属性 schema）

- 目标：补 `schema:layout-attrs` 与 `schema:layout-child-attrs`，让
  flex/grid 布局、间距、内边距与网格轨道/单元格进入文件校验。
- 实现：`check_layout_attrs` 校验 layout/flex 方向/换行/间距与内边距
  类型、justify/align 枚举、grid 方向；`check_layout_gap` 与非负的
  row/column gap；`check_layout_box` 校验 p1–p4 必填内边距与 m1–m4
  可选外边距；`check_grid_tracks` 校验 percent/flex/auto/fixed 与非负
  value；`check_grid_cells` 校验单元格 id、行列整数、position/
  align-self/justify-self 枚举与 shapes UUID 列表。
- 测试：`file_schema` 23 条（新增 2 条：布局盒模型与轨道、网格单元格），
  rpc 全量 336 条，fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：图形专属字段（ellipse/rect/image/mask 等）尚未逐项移植；
  布局属性未做跨字段一致性检查。
- 提交：本批提交（见 `git log -1`）。

### 7.331 本轮（2026-12-02，第三百三十批：backend-rust M236 网格/导出/交互 schema）

- 目标：补齐图形通用字段里除布局外的结构校验：`grids`、`exports`、
  `interactions`、`background-blur`、`applied-tokens` 与组件/滚动布尔位。
- 实现：`check_grid` 校验 column/row/square、display、颜色参数与
  size 下限；`check_export` 校验类型、正数倍率与后缀；`check_interaction`
  校验 action/event 枚举、目标 UUID、overlay 位置与动画（类型、时长、
  缓动、方向、way）；`check_background_blur` 校验固定类型与非负值；
  `check_applied_tokens` 校验 keyword 键和 token 名称格式；
  `component-root`/`main-instance`/`remote-synced`/`collapsed`/
  `fixed-scroll` 补布尔校验，`grow-type` 与 `proportion` 补类型校验。
- 测试：`file_schema` 21 条（新增 3 条：网格/导出/交互、背景模糊与
  应用 token、通用布尔与 grow-type），rpc 全量 334 条，fmt 与 clippy
  （all targets，`-D warnings`）通过。
- 已知偏差：`layout-*` 系列（flex/grid 布局、间距、内边距、轨道与
  单元格）仍未逐项校验；interaction 未做按 action-type 的闭集检查。
- 提交：本批提交（见 `git log -1`）。

### 7.330 本轮（2026-12-02，第三百二十九批：backend-rust M235 填充/描边/阴影 schema）

- 目标：把图形上的 `:fills`、`:strokes` 与 `:shadow` 从"只查是否
  map"补到 malli 的属性级校验，并覆盖库颜色的渐变与图片分支。
- 实现：`check_fill`/`check_stroke` 校验闭集键、颜色/渐变/图片三选一、
  0–1 透明度、hex 颜色、描边样式/对齐/端点/非负宽度；`check_gradient`
  校验 linear/radial、五个几何数字与至少一个 stop（颜色、offset、
  可选 opacity）；`check_image` 校验宽高整数、mtype、UUID 与 transform；
  `check_shadow` 校验样式、偏移/模糊/扩散与纯色；库颜色复用同一组
  渐变/图片检查。
- 测试：`file_schema` 18 条（新增 4 条：填充多色源与透明度、描边
  样式/宽度/端点、阴影样式与颜色、库颜色渐变与图片），rpc 全量 331 条，
  fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：`grids`/`exports`/`interactions`、布局属性与
  `applied-tokens` 仍未逐项校验。
- 提交：本批提交（见 `git log -1`）。

### 7.329 本轮（2026-12-02，第三百二十八批：backend-rust M234 DTCG tokens 导入）

- 目标：补齐 DTCG 导入方向，让 binfile 的 `tokens.json` 能重新变成
  `penpot/tokens-lib/v1.4` tagged 值，形成可往返的 tokens 管线。
- 实现：新增 `binfile::dtcg::import_dtcg`，按
  `ctob/parse-multi-set-dtcg-json` 读取 `$themes` 与 `$metadata`，
  其余顶层键按 `tokenSetOrder` 建集合树；组上的 `$type` 向下继承，
  未知类型 token 丢弃；typography、shadow 与 font-family 复合值转回
  内部键；主题恢复 id/group/description/isSource/selectedTokenSets，
  隐藏主题承接 `activeSets`，`activeThemes` 按组激活且保留隐藏主题。
- 接线：`assemble_file` 的 `import_tokens` 直接解析 JSON 并调用
  `import_dtcg`，`file.data` 的 `tokens-lib` 改为写 tagged 值；DTCG
  文档不再做 kebab-case 改写，避免破坏大小写敏感的类型键。
- 测试：binfile 108 条（新增 5 条导入用例，覆盖集合顺序、主题与活动
  选择、组类型继承、复合值、空文档报错与导出→导入→导出往返），
  rpc `binfile` 19 条，fmt 与 clippy（all targets，`-D warnings`）
  通过。
- 已知偏差：`tokens-status` 仍保留名称，尚未接 `names->ids`；DTCG
  `$extensions` 与引用解析未移植。
- 提交：本批提交（见 `git log -1`）。

### 7.328 本轮（2026-12-02，第三百二十七批：backend-rust M233 DTCG tokens 导出）

- 目标：把 binfile 的 `tokens.json` 从原始内部结构改为可重新导入的
  多集 DTCG 文档。
- 实现：新增 `binfile::dtcg::export_dtcg`，按 `ctob/export-dtcg-json`
  展平 `penpot/tokens-lib` 的 sets/themes/active-themes：集合按树序
  输出为顶层键，token 名按 `.` 嵌套，token 转
  `$value`/`$type`/`$description`；typography 复合值改名成 DTCG 键并
  丢弃非排版键，shadow 值只保留
  offsetX/offsetY/blur/spread/color/inset。主题输出
  id/name/group/description/isSource/selectedTokenSets；`$metadata`
  带 tokenSetOrder、activeThemes 与 activeSets。隐藏主题不输出，
  但仍是 activeSets 的向后兼容来源。
- 接线：`export_entries` 用导出结果写 `files/<id>/tokens.json`，空库
  不写。旧实现把 `tokens-lib` 当普通 map 读取，tagged 值会被判空而
  整体丢失，本次一并修正；已是 DTCG 文档的值原样透传。
- 测试：binfile 103 条（新增 6 条：集合/主题/元数据、排版与阴影值、
  活动主题、空库、DTCG 透传与 layout 入口），rpc `binfile` 回归，
  fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：只做导出；导入仍把 DTCG 文档直接放进 `file.data`，反向
  转换留 M234。
- 提交：本批提交（见 `git log -1`）。

### 7.327 本轮（2026-12-02，第三百二十六批：backend-rust M232 文本与路径 schema）

- 目标：补 `schema:text-attrs` 与 `schema:path-attrs`，让 `update-file`
  与 `file-gc` 的 schema 校验覆盖文本内容树、排版位置数据与路径段。
- 实现：`check_text` 校验 `:content` 的 root → paragraph-set →
  paragraph → 文本叶四层；各层 `:type` 必须匹配，三个容器层的
  `:children` 必须非空，叶节点必须有字符串 `:text`，可选 `:key`、
  字体字段为字符串，`typography-ref-id`/`typography-ref-file` 为
  UUID，`:fills` 为 nil 或 map 集合。`check_position_data` 要求每项
  是 map，`x`/`y`/`width`/`height` 为数字，必须有 `:fills`，可选
  `rtl` 为布尔，文本属性为字符串。`check_path` 要求 `:content` 为
  packed `path-data` 值。
- 整理：`check_shape_fields` 拆出 `check_shape_scalars` 与
  `check_shape_specific`，守住 clippy 的行数上限。
- 测试：`file_schema` 14 条（新增文本树/position-data 与路径内容
  两条反例），rpc 全量 327 条、fmt 与 clippy（all targets，
  `-D warnings`）通过。
- 已知偏差：文本只校验结构，`:grow-type`、装饰与富文本 span 未逐项
  移植；各图形专属字段仍待补。
- 提交：本批提交（见 `git log -1`）。

### 7.326 本轮（2026-12-02，第三百二十五批：backend-rust M231 absorb-library）

- 目标：补 `absorb-library`，让关闭共享库与删除共享文件不再丢消费方资产。
- 实现：新增 `pg::library::absorb_library`，按 `sql:get-referenced-files`
  顺序锁住每个存活消费方，解码并 realize 指针页后调用
  `binfile::merge::absorb_assets`，再按配置后端写回 `file_data`，
  消费方 `revn + 1`、刷新 `modified_at` 并清 `has_media_trimmed`。
  库文件本身按 `:include-deleted? true` 读取，缺失片段或存储写失败
  会中止并回滚。
- 接线：`set-file-shared` 关闭共享时先吸收再删 `file_library_rel` 并
  清 `is_shared`；`delete-file` 对共享文件先吸收再软删；worker 的
  `delete-object` 在 savepoint 内吸收，失败只记警告并继续删除。
  `PgFileStore`/`PgDeleteObject` 增加 blob 读、写与目标后端注入，
  `server` 与 worker 运行时都接同一组文件数据存储。
- 测试：pg 库 70 条（新增 2 条吸收与幂等用例），rpc `files` 151 条
  （共享依赖用例改为成功路径），`libraries_live` 扩展为真实 blob 吸收
  断言（`#[ignore]`，待 PG）；fmt 与 clippy（all targets，`-D warnings`）
  通过。
- 已知偏差：消费方吸收前不跑文件迁移；指针页写回为已 realize 的
  内联数据，不再重新打包为 fragment；无 live PG 实跑。
- 提交：本批提交（见 `git log -1`）。

### 7.325 本轮（2026-12-02，第三百二十四批：backend-rust M230 merge-libraries 导出）

- 目标：补 `export-binfile` 的 `merge-libraries`（`embed-assets`）模式。
- 实现：新增 `crates/binfile/src/merge.rs` 的 `absorb_assets`，按
  `ctf/absorb-assets` 的口径把被本文件使用的库组件、颜色与字体排版
  复制进文件；组件主实例放到 `Main components` 页（无则新建，含
  root frame），保持原 id、移动 selrect/points/position-data 与 path
  内容，并把所有实例的 `:component-file` 与颜色/字体引用改指本文件。
- 接线：`export-binfile` 在 merge 模式下先验权限，再递归读取全部
  `get-libraries` 结果并逐个吸收；单文件包，不写 library 文件与
  relations。
- 测试：`binfile` 97 条（新增 2 条：组件/颜色/字体吸收、只拷贝使用中
  资产）、rpc `binfile` 19 条（merge 与 embed-assets 两条参数都回
  200，归档含本文件颜色条目且引用改指本文件）、rpc 全量 325 条、
  fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：组件网格用 frame 边界而非旋转后的 bounding box；
  boolean 内容不随移动；DTCG tokens 导出仍未接。
- 提交：本批提交（见 `git log -1`）。

### 7.324 本轮（2026-12-02，第三百二十三批：backend-rust M229 图形标量字段 schema）

- 目标：补齐图形上常用的布尔、keyword 与数值字段。
- 实现：`check_shape_fields` 新增 `:hidden`/`:blocked`/`:locked`/
  `:masked-group`/`:proportion-lock`/`:flip-x`/`:flip-y` 布尔，
  `:blend-mode`/`:constraints-h`/`:constraints-v`/`:layout-item-*`
  keyword，`:opacity`/`:r1`–`:r4`/`:stroke-width` 数字，以及
  `:blur` 的 keyword `:type` 与数字 `:value`。
- 测试：`file_schema` 12 条（新增标量反例），rpc 全量 325 条、pg
  库 68 条、fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：文本 `:content` 树、路径段与各图形专属字段仍未逐项移植。
- 提交：本批提交（见 `git log -1`）。

### 7.323 本轮（2026-12-02，第三百二十二批：backend-rust M228 审计 webhook 分支）

- 目标：补齐 `mw/wrap-audit` 的 `::webhooks/event?` 入队分支。
- 实现：`Command` 增加 `webhook` 元数据，`Registry` 按参考清单给
  23 条命令打标（`update-file` 仍由自身提交批量事件，避免重复）；
  路由在命令成功后用 `event_payload` 生成事件，按
  `rpc:<name>` 标签、零延迟、不合并入队；`WebhookEvents::submit`
  增加 `dedupe` 参数，只有 `update-file` 的 2 分钟批量路径去重。
- 接线：`server` 在 `webhooks` flag 下同时给 `AppState` 注入
  `PgWebhookEvents`，与 `update-file` 共用同一队列。
- 测试：router 36 条（新增打标/未打标/批量键三例）、rpc 全量 324 条、pg
  库 68 条、fmt 与 clippy（all targets，`-D warnings`）通过。
- 批量：`update-project-pin` 按 `profile-id + project-id` 组成标签、
  延迟 5 秒并去重，与参考的 `batch-key`/`batch-timeout` 一致。
- 已知偏差：无。
- 提交：本批提交（见 `git log -1`）。

### 7.322 本轮（2026-12-02，第三百二十一批：backend-rust M227 图形字段 schema）

- 目标：把图形层的类型与集合字段纳入结构校验。
- 实现：`check_shape` 新增 `:name` 字符串、必填 keyword `:type`、
  `:component-id`/`:component-file`/`:shape-ref` 的 UUID、
  `:shapes` 的 UUID 列表、`:fills`/`:strokes` 的 map 列表；
  `:selrect` 与每个 `:points` 项按 `x`/`y`/`width`/`height` 数字校验。
- 测试：`file_schema` 11 条（新增子级/几何与缺失 type 反例），rpc
  全量 324 条、pg 库 68 条、fmt 与 clippy（all targets，`-D warnings`）
  通过。
- 已知偏差：图形类型各自的字段集合（frame/rect/path/text 等）与
  token 库结构仍未逐字段移植。
- 提交：本批提交（见 `git log -1`）。

### 7.321 本轮（2026-12-02，第三百二十批：backend-rust M226 审计 telemetry 分支）

- 目标：补齐 `mw/wrap-audit` 的 telemetry 复制行与请求上下文来源字段。
- 实现：`AuditRecorder` 增加 `audit`/`telemetry` 开关；telemetry 开启时
  在完整行之外再写一行 `source="telemetry:backend"`、`ip=0.0.0.0`、
  时间截到天、props 只留 UUID/布尔/数字、context 只留
  `version`/`initiator`/`client-version`/`client-user-agent` 的副本。
  基础 context 增加 `initiator`（管理 key 或 `app`）、
  `client-version`（`x-frontend-version`）、`client-user-agent` 与
  `external-session-id`（`x-external-session-id`）。
- 接线：`server` 在 `audit-log` 或 `telemetry` 任一开启时注册审计
  中间件，两个 flag 分别控制完整行与 telemetry 行。
- 测试：`audit_middleware` 6 条（新增上下文头与双行过滤用例），rpc
  全量 322 条、fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：审计 webhook 事件入队未接；`version` 字段仍无配置来源。
- 提交：本批提交（见 `git log -1`）。

### 7.320 本轮（2026-12-02，第三百一十九批：backend-rust M225 资产与 options schema）

- 目标：把 M223 的核心结构校验推进到 malli `schema:data` 的资产层。
- 实现：`validate_file_data` 新增 `colors`（UUID 键、`:id` 一致、`:name`、
  可选 `:path`/`:opacity`，且 `:color`/`:gradient`/`:image` 恰有一个）、
  `typographies`（`:id` 一致与十个必填字符串字段）、`options`
  （`:components-v2` 布尔、`:base-font-size` 字符串）与
  `tokens-source` 的 UUID 校验；容器可选 `:type` 限定为
  `:page`/`:component`。
- 测试：`file_schema` 9 条（新增四种反例），rpc 全量 320 条、pg 库
  68 条、fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：图形与 token 库的完整 malli 结构、`:plugin-data` 仍待补。
- 提交：本批提交（见 `git log -1`）。

### 7.319 本轮（2026-12-02，第三百一十八批：backend-rust M224 file-gc storage 写回）

- 目标：让 `file-gc` 对 `storage` 后端的清理结果落库，清掉 M219–M222
  只在内存视图生效的偏差。
- 实现：`PgFileGc` 新增可选的 `FileDataBlobStore` 写端；组件清理对
  `storage` 文件同样执行，realize/clean/prune 任一有变化时把数据重新
  编码为 v4 blob，写入 `file-data` 桶的新对象，并把 `file_data` 行的
  `metadata.storage-ref-id` 指向该对象、`data` 置空、`modified_at`
  刷新；旧对象留给 touched-object GC。
- 接线：`server` 的 `file-gc` 同时注入 `StorageFileDataBlobs` 的读端
  与写端；未配置写端时保持旧行为，只在内存里清理。
- 测试：`file_gc` 新增写回用例（校验上传的 file/id、blob 可解码且
  重编码字节一致），pg 库 68 条、clippy（all targets，`-D warnings`）
  通过。
- 已知偏差：仍无 live PostgreSQL 用例；写回失败只回滚本文件事务。
- 提交：本批提交（见 `git log -1`）。

### 7.318 本轮（2026-12-02，第三百一十七批：backend-rust M223 文件 schema 校验）

- 目标：补 `ctf/check-file-data` 的结构校验，让 `update-file` 与
  `file-gc` 能在写库前挡下明显损坏的文件数据。
- 实现：新增 `rpc::file_schema::validate_file_data`：检查 `pages`
  向量、`pages-index` 与可选 `components` 的 UUID 键，容器 `:id`
  与键一致、`:name` 为字符串、页面必须有 `:objects`，图形
  `:id`/`:parent-id`/`:frame-id` 为 UUID、几何字段为数字；错误按
  Clojure 的 `:assertion/:data-validation` + `details` 返回。
- 接线：`ValidationMode` 增加 `schema_strict`/`schema_soft`，
  `server` 从 `file-schema-validation` 与
  `soft-file-schema-validation` 两个 flag 注入；`skip-validate`
  跳过严格模式。`file-gc` 在 `clean-file` 后硬校验，失败即回滚
  该文件。
- 测试：`file_schema` 5 条、rpc `files` 150 条、pg 库 67 条、
  fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：完整 malli `schema:data` 未移植，只覆盖核心结构不变量；
  更深的字段级 schema 与 `:explain` 形态仍待补。
- 提交：本批提交（见 `git log -1`）。

### 7.317 本轮（2026-12-02，第三百一十六批：backend-rust M222 file-gc clean-file 后置清洗）

- 目标：补 `bfl/clean-file`，让 `file-gc` 在组件与媒体清理前先把
  解码数据整理成参考实现的样子。
- 实现：新增 `rpc::file_migrations::clean_file_data`，对
  `pages-index` 与 `components` 的每个图形做阴影颜色收敛、旧
  `layout-flex-dir` 改名（补齐 `reverse-column`）与 `svg-attrs`
  React prop 转换；容器对象去掉 `nil` 键，顶层去掉 `nil` 值。
  `file-gc` 在指针页 realize 后调用，变化时与 realize/组件清理
  结果一起写回 `db`/`legacy-db`。
- 测试：`file_migrations` 108 条（新增 2 条：清洗变化与幂等），
  pg 库 67 条、fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：根图形几何重建仍只在迁移 `0003-fix-root-shape`；
  `storage` 后端不写回。
- 提交：本批提交（见 `git log -1`）。

### 7.316 本轮（2026-12-02，第三百一十五批：backend-rust M221 通用审计中间件）

- 目标：补 `mw/wrap-audit`，让成功执行的 RPC 命令按 Clojure 口径写
  `audit_log`，不再依赖命令自己记账。
- 实现：新增 `rpc::audit_middleware::AuditRecorder` 与 `build_row`：
  `type=action`、`source=backend`、管理端命令加 `management-` 前缀，
  匿名请求用零 profile 与 `0.0.0.0`；`props` 去掉 nil、限定键与
  `session-id`/`password`/`old-password`/`token`/`client-secret`，
  `context` 带 `request-id`。路由在命令成功后写库，写失败只 warn，
  不影响应答。
- 开关：`Command::skip_audit` 对应 `::audit/skip`，已标注
  `push-audit-events` 与四条缩略图命令；`server` 在 `audit-log` flag
  打开时注入 `PgAuditStore`。
- 测试：router 33 条（新增 2 条：成功命令写一行、skip 命令不写）；
  rpc 全量 309 条与各集成套件通过，fmt 与 clippy（all targets，
  `-D warnings`）通过。
- 已知偏差：telemetry 过滤、webhook 批量与更完整的 context
  （UA/SSO/客户端信息）未接；失败命令不记账，与参考实现一致。
- 提交：本批提交（见 `git log -1`）。

### 7.315 本轮（2026-12-02，第三百一十四批：backend-rust M220 file-gc 指针页 realize）

- 目标：对齐 `bfc/get-file :realize? true`，让 `file-gc` 在检查图形前
  先把 pointer 页展开成完整页面。
- 实现：`SQL_FILE_FRAGMENT` 取本文件的活 fragment；
  `realize_file_pointers` 先收集顶层与 `pages-index` 的 pointer id，
  逐个解码（`storage` 行走 `FileDataBlobReader`），再由
  `apply_resolved_pointers` 原位替换，保持 map 变体与键顺序。展开后
  的 `db`/`legacy-db` 数据与组件清理结果一起写回。
- 效果：媒体引用、frame 缩略图 id 与已删组件引用判定都能看到指针页
  里的图形；fragment 缺失时保留 pointer，组件清理按安全规则跳过。
- 测试：`file_gc` 17 条（新增 2 条：顶层与页面 pointer 替换、缺失
  fragment 不改数据）；pg 库 67 条、fmt 与 clippy（all targets，
  `-D warnings`）通过。
- 已知偏差：`storage` 后端的 realize 结果不写回（缺 blob 写入器），
  只在本次 GC 的内存视图里生效。
- 提交：本批提交（见 `git log -1`）。

### 7.314 本轮（2026-12-02，第三百一十三批：backend-rust M219 file-gc 清理已删组件）

- 目标：补 `app.tasks.file-gc/clean-deleted-components!`，让闲置文件
  清掉没有任何文件引用的已删组件。
- 实现：`prune_deleted_components` 收集 `:deleted true` 的组件，先用
  `component_used_in` 查当前文件的页面与组件对象；再按
  `sql:get-files-for-library` 查把本文件当库的活文件，逐个解码后按
  `component-id`/`component-file` 判定引用。未被引用的组件从
  `components` 中删除，`Map`/`OrderedMap`/`ObjectsMap` 变体原样保留；
  `db` 与 `legacy-db` 后端把重新编码的 blob 写回原列。
- 安全：当前文件或消费方的 `pages-index` 仍含 pointer 时跳过本轮，
  避免把指针页当成空页而误删在用组件；消费方读不到或解码失败也
  中止清理。
- 测试：`file_gc` 15 条（新增 6 条：删除标记筛选、同库引用、异库
  不误判、map 变体保留、无命中不改数据、pointer 页识别）；pg 库
  65 条、fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：`storage` 后端的组件清理未回写（缺 blob 写入器）；
  pointer 页照参考实现应先 realize，留到下一里程碑。
- 提交：本批提交（见 `git log -1`）。

### 7.313 本轮（2026-12-02，第三百一十二批：backend-rust M218 其余迁移外部库引用）

- 目标：把 M217 的库解析接到其余会走组件引用的迁移。
- 覆盖面：`0009-add-partial-text-touched-flags` 用库内参照图形比对
  文本差异；`0019-fix-missing-swap-slots` 的 `is-swapped-subhead`
  与 `find-near-match` 交叉文件取近邻；`0020`/`0022` 的
  `sync-component-ids` 按库内参照图形回写或清除 `component-id`/
  `component-file`。
- 实现：上述函数统一改走 `find_ref_shape_in`，由 `apply-one` 传入
  本次解析的 `Libraries`；`legacy-47` 保持参考实现的克隆兼容写法
  （强制用本文件数据解析），不查库。
- 测试：`file_migrations` 106 条（新增库内近邻交换槽、库内组件
  同步两条）；pg 单测 59 条、rpc 全量、fmt 与 clippy（all targets，
  `-D warnings`）通过。
- 已知偏差：`legacy-47` 按参考实现只看本文件；库没有弱引用缓存；
  `update-file` 仍无 live PG 用例。
- 提交：本批提交（见 `git log -1`）。

### 7.312 本轮（2026-12-02，第三百一十一批：backend-rust M217 迁移外部库引用）

- 目标：补上 `0010-fix-swap-slots-pointing-non-existent-shapes`
  只解析本文件引用的已知偏差。
- 迁移层：`migrate_file` 保留旧入口（空库），新增
  `migrate_file_with_libraries`；`apply-one` 统一走带库的分派。
  `find-ref-shape` 改为 `find_ref_shape_in`：按实例头的
  `component-file` 在当前文件或已解析库文件中取组件，未加载的库
  继续跳过。`0010` 的 swap-slot 链（`find-ref-id-for-swapped`、
  `find-next-related-swap-shape-id`）全部带库递归。
- 接线：`pg` 的 `update-file` 把已解码的 `Libraries` 同时交给迁移
  与校验；库仍在任一校验开关开启时加载，与参考实现一致。
- 测试：`file_migrations` 104 条（新增库内交换槽保留、无库时按
  未解析删除两条）；pg 单测 59 条、rpc 全量 303 条、fmt 与 clippy
  （all targets，`-D warnings`）通过。
- 已知偏差：`0009`、`0019`、`0020`、`0022` 与 `legacy-47` 仍只解析
  本文件引用；库没有弱引用缓存；`update-file` 仍无 live PG 用例。
- 提交：本批提交（见 `git log -1`）。

### 7.311 本轮（2026-12-02，第三百一十批：backend-rust M216 外部库组件解析）

- 目标：让 `update-file` 校验解析跨文件组件引用，不再把 `:libs`
  一律当作不可判定。
- 校验层：`file_validation` 新增 `Libraries`（file-id → 解码后的
  `:data`）与 `validate_affected_with_libraries`，`validate_affected`
  保留空库入口。`library-exists?`、`resolve-component`、
  `find-ref-shape` 与 `shape-in-reference` 都按 `component-file`
  在当前文件或库文件里取组件与页面；`RefShape` 增加所属文件。
  未加载的库仍跳过，不产生误报。
- 数据层：`pg` 的 `update-file` 在开启任一校验开关时按
  `bfc/get-file-libraries` 的递归 CTE 读取直接与间接库，逐行用
  `decode_file_blob` 解码（`db`/`legacy-db`/`storage` 三态一致），
  再把 `Libraries` 交给校验。库不做迁移，与参考实现的
  `:migrate? false` 一致。
- 测试：`file_validation` 30 条（新增库内组件解析成功、缺失参照
  报 `ref-shape-not-found`、未加载库保持不可判定）；pg
  `file_update` 10 条、rpc 全量、fmt 与 clippy（all targets，
  `-D warnings`）通过。
- 已知偏差：库在事务内逐文件解码，没有参考实现的弱引用缓存；
  `file-schema-validation` 与通用审计中间件仍未移植；
  `update-file` 仍没有 live PG 用例。
- 提交：本批提交（见 `git log -1`）。

### 7.310 本轮（2026-12-02，第三百零九批：backend-rust M215 组件上下文校验）

- 目标：把 `validate-file-affected` 的组件实例上下文与同文件引用
  解析接入 `update-file` 校验。
- 上下文：新增 `main-top`、`main-nested`、`copy-top`、`copy-nested`、
  `main-any`、`copy-any` 与 `not-component` 的递归判定；补
  root main/copy 嵌套限制、嵌套 main 限制、copy 内部非头图形限制、
  main 内混入普通图形限制。
- 组件：按 `component-file = 当前文件` 解析同文件组件；检查主实例
  头、`main-instance-id`/`main-instance-page`、实例根标记、
  `shape-ref` 存在性与头部一致性、未换槽时的 component-id/file
  一致性、换槽缺失检测。
- 引用解析：活组件从 `main-instance-page` 的 objects 按主实例子树
  递归找参照图形；已删组件直接读 `component.objects`。near match
  按父级 children 的同下标取回。
- 变体与组件级：变体容器的子实例必须同 variant-id 且属性名一致；
  变体主实例检查名称、variant-name、组件名与 variant-id；组件级补
  main-inside-main 与变体主实例检查。
- 测试：`file_validation` 27 条（新增一致组件副本、缺失参照、
  参照头部、组件缺失、主实例页、嵌套 copy、main 的 swap-slot、
  变体组件、变体名拼接）；rpc 单测、pg 单测、fmt 与 clippy
  （all targets，`-D warnings`）通过。
- 已知偏差：外部库 `:libs` 仍未解析，跨文件引用按“不可判定”跳过；
  `file-schema-validation` 与通用审计中间件仍未移植。
- 提交：本批提交（见 `git log -1`）。

### 7.309 本轮（2026-12-02，第三百零八批：backend-rust M214 update-file 引用完整性校验）

- 目标：开始补齐 `update-file` 的完整校验，先落页面与组件的引用
  完整性部分。
- 新增 `rpc::file_validation`：移植
  `validate-file-affected` 的受影响范围提取（图形变更带 page/component，
  页面变更带 page，组件变更带 component）与错误汇总
  `validation/referential-integrity`。
- 页面检查：几何字段、父级存在、父子双向链接、重复子级、缺失子级、
  frame 存在与类型、frame-id 指向、实例头必须是 frame、重复 swap-slot、
  文本 touched 与 content touched 的一致性；根图形从零 id 起遍历，
  再补父级缺失的孤儿图形。
- 组件检查：`objects` 显式为 nil、未删组件仍带图形、已删组件的
  重复 swap-slot 与 `shape-ref` 自引用。外部库与完整实例上下文
  仍留待下一批。
- 接线：`UpdateFileCommands` 新增 `file-validation` /
  `soft-file-validation` 开关与 `skip-validate` 处理；严格校验失败
  回 `validation/referential-integrity`，软校验只记日志。`update-file`
  同时补 `files/check-version!`，文件版本高于 `FILE_VERSION` 时回
  `restriction/file-version-not-supported`。
- 测试：`file_validation` 18 条（有效页面、受影响过滤、缺失父级、
  子级链接、重复/缺失子级、几何、frame、实例头、swap-slot、
  文本 touched、组件 nil/未删/自引用、范围提取）；rpc 全量、pg
  单测、fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：组件实例上下文（`main-top` / `copy-nested` 等）与
  `resolve-component` / `find-ref-shape` 尚未接入，外部库引用不校验；
  `file-schema-validation` 仍未移植。
- 提交：本批提交（见 `git log -1`）。

### 7.308 本轮（2026-12-02，第三百零七批：backend-rust M212–M213 收口文件迁移）

- 目标：补齐最后两条文件迁移，确认 `available-migrations` 的 86 条
  全部有 Rust 实现。
- 新增 `0010-fix-swap-slots-pointing-non-existent-shapes`：对有
  swap-slot 的页面图形，沿 parent-id 找实例头，再沿同文件组件引用链
  找对应图形；解析不到就删掉 swap-slot，解析成功则保留。
- 新增 `0009-add-partial-text-touched-flags`：只处理带 `shape-ref`
  的文本复制件；比较复制内容与参照内容，按文本、文本节点属性、结构
  三类差异补 `:touched` 组。属性比较忽略 `:key`、默认值和空值，
  数字使用 `0.001` 容差。
- 测试：`file_migrations` 102 条通过（新增 3 条，覆盖 swap-slot
  有效/无效/无标记、文本 touched 写入、默认值与数值漂移）；`rpc`
  全量、fmt 与 clippy 通过。
- 已实现 86/86 条迁移。
- 已知偏差：`0010` 的组件引用链仍只解析本文件，外部库引用按未解析
  处理；文本差异比较按 `types.text/get-diff-type` 的当前规则手写，
  未复用 Clojure 运行时。
- 提交：本批提交（见 `git log -1`）。

### 7.307 本轮（2026-12-02，第三百零六批：backend-rust M211 组件引用修复迁移）

- 目标：把同文件引用解析接到组件复制修复，补齐 `0019`、`0020`、
  `0022`。
- 新增 `ctf/update-all-shapes` 等价遍历：页面从零 id 根、组件从
  `main-instance-id` 起深度优先，替换每个返回新值的图形。
- 新增 `0019-fix-missing-swap-slots`：subcopy head 的 shape-ref 不在
  参照父级的 children 里时，用 near match（同下标）补 swap-slot。
- 新增 `0020-sync-component-id-with-near-main`：subcopy head 无
  swap-slot 时，按参照图形的 component-id/component-file 回写，最多
  迭代 21 轮。
- 新增 `0022-normalize-component-root-and-resync`：先把显式
  `component-root false` 归一为缺省，再依次跑 0019 与 0020。
- 测试：`file_migrations` 99 条通过（新增 3 条）；`rpc` 全量通过；
  fmt 与 clippy 通过。
- 已实现 84/86 条迁移，剩 2 条（`0009`、`0010`）。
- 已知偏差：外部库引用仍未解析；遍历遇缺失根时跳过该容器，而不是像
  参考实现那样放弃整次迁移。
- 提交：本批提交（见 `git log -1`）。

### 7.306 本轮（2026-12-02，第三百零五批：backend-rust M210 swap-slot 参照迁移）

- 目标：补上同文件组件引用的解析底座，并交付 `legacy-47`。
- 新增同文件 `find-ref-shape`：按 parent-id 收集实例头，按
  `:component-file` 找到本文件组件；活组件按 `main-instance-page`、
  `main-instance-id` 在页面里递归找对应图形，已删组件直接读
  `:objects`；返回图形与它所在的 objects 容器。
- 新增 `legacy-47`：复制件上的 swap-slot 与参照图形的 swap-slot 相同、
  且参照图形的父级是 main instance 时，删除该 swap-slot；克隆文件里
  失效的 `component-file` 按参考实现忽略该字段。
- 测试：`file_migrations` 96 条通过（新增 1 条，覆盖相同槽位删除与
  不同槽位保留）；`rpc` 全量通过；fmt 与 clippy 通过。
- 已实现 81/86 条迁移，剩 5 条。
- 已知偏差：只解析本文件组件，外部库引用按未解析处理（参考实现会读
  `:libs` 中的库数据）；组件查找为递归遍历，不做索引缓存。
- 提交：本批提交（见 `git log -1`）。

### 7.305 本轮（2026-12-02，第三百零四批：backend-rust M209 组件复制环迁移）

- 目标：修复旧组件里 `:shape-ref` 指向自身的复制环，避免实例关系
  自引用。
- 新增 `legacy-62`：只看 `:components` 的 `:objects`；找出 `:id` 等于
  `:shape-ref` 的图形，沿 `:parent-id` 找到最近的实例头，再按
  `:shapes` 收集该实例内的图形，遇到嵌套实例头即停止；命中的图形按
  `ctk/detach-shape` 删除 component-id、component-file、component-root、
  main-instance、remote-synced、shape-ref 与 touched。
- 测试：`file_migrations` 95 条通过（新增 2 条，覆盖复制环整段摘除
  与无环组件保持原样）；`rpc` 全量通过；fmt 与 clippy
  （`-p rpc -p pg --all-targets -D warnings`）通过。
- 已实现 80/86 条迁移，剩 6 条。
- 已知偏差：`:id` 缺失的图形不参与环检测（参考实现会把它当作
  nil 环候选）；组件对象保持原 map 变体。
- 提交：本批提交（见 `git log -1`）。

### 7.304 本轮（2026-12-02，第三百零三批：backend-rust M208 token 集 id 去重迁移）

- 目标：补齐旧 tokens-lib 里重复 token-set id 的修复，让主题引用的集合
  id 恢复唯一。
- 新增 `0014-fix-tokens-lib-duplicate-ids`：从 tokens-lib 的 `:sets`
  递归进入分组，按遍历顺序保留首个 id，后续重复项生成新的 v4 UUID；
  tagged `penpot/token-set`、普通 map 与 tagged tokens-lib 的 List/Map
  rep 都保持原容器形态。
- 测试：`file_migrations` 93 条通过（新增 3 条，覆盖嵌套分组去重、
  map 形态保留与缺库/缺 sets 容错）；`rpc` 全量通过；fmt 与 clippy
  （`-p rpc -p pg --all-targets -D warnings`）通过。
- 已实现 79/86 条迁移，剩 7 条。
- 已知偏差：新 id 用 v4（参考实现是 `uuid/next` 的自定义 v8）；
  未执行 `ctob/check` 的 schema 校验；非 tagged 的旧 TokenSetLegacy
  map 也参与去重（参考实现只处理 TokenSet 实例）。
- 提交：本批提交（见 `git log -1`）。

### 7.303 本轮（2026-12-02，第三百零二批：backend-rust M207 页面位置与 token 状态迁移）

- 目标：补齐旧页面的 comment 位置、nil 页面清理、文本 fills 恢复和
  token 状态拆分。
- 新增 `legacy-57`：从 `:pages` 删除 nil 项，从 `:pages-index` 删除
  nil 键；页面 comment-thread-positions 的 position 合法 map 转 tagged
  point，已是 tagged point 的保留，无效值改为 `(0,0)`。
- 新增 `0016-copy-fills-from-position-data-to-text-node`：当文本叶节点
  全部没有 fills、position-data 全部有 fills 且数量一致时，按顺序把
  fills 写回文本叶节点。
- 新增 `0027-separate-tokens-status`：从 legacy tokens-lib 的
  active-themes 解析主题 id 和主题启用的 set 名，映射为 set id，写入
  tagged `penpot/tokens-status`。
- 测试：`file_migrations` 90 条通过（新增 3 条）；`rpc` 全量通过；
  fmt 与 clippy（`-p rpc -p pg --all-targets -D warnings`）通过。
- 已实现 78/86 条迁移。
- 已知偏差：token 主题路径按 legacy `/` 分组名解析，不覆盖更老的
  非 tagged token 数据形态。
- 提交：本批提交（见 `git log -1`）。

### 7.302 本轮（2026-12-02，第三百零一批：backend-rust M206 swap-slot 与页面选项迁移）

- 目标：补齐 swap-slot touched 清理、库颜色校验、页面选项上移和旧
  fills/shape-ref 清洗。
- 新增 `legacy-48`：页面对象带有效 `swap-slot-*` touched 时，只保留
  subcopy head 上的槽位；其它对象删除全部 swap-slot touched，并保留
  普通 touched。
- 新增 `legacy-51`：全局 `:colors` 逐项按库颜色 schema 校验，无效项
  删除。
- 新增 `legacy-55`：页面 `:options` 的 saved-grids、background、guides
  和 comment-threads-position 迁到页面同名或映射后的字段；目标已存在
  时不覆盖；flows 按 id 建索引。
- 新增 `legacy-56`：页面与组件对象过滤无效 fills，删除值为 nil 的
  `:shape-ref`，并递归过滤文本内容节点的 fills。
- 测试：`file_migrations` 87 条通过（新增 4 条）；`rpc` 全量通过；
  fmt 与 clippy（`-p rpc -p pg --all-targets -D warnings`）通过。
- 已实现 75/86 条迁移。
- 已知偏差：swap-slot 判定只接受可解析为 UUID 的槽位 id；组件与库
  交叉校验留待后续组件族迁移。
- 提交：本批提交（见 `git log -1`）。

### 7.301 本轮（2026-12-02，第三百批：backend-rust M205 默认引用与路径参数）

- 目标：补齐 parent/frame 默认值、thumbnail 清理、交互可见性和旧
  路径 segment 参数。
- 新增 `legacy-45`：页面对象缺少 frame-id 时补零 UUID，缺少
  parent-id 时补 frame-id。
- 新增 `legacy-46`：页面与组件对象统一删除 `:thumbnail`。
- 新增 `legacy-49`：页面里只要对象带 interactions（空 vector 也算）
  或是任一 interaction 的 destination，就删除 `:hide-in-viewer`。
- 新增 `legacy-50`：path 的 content 逐段规整 params；非 map 的
  params 按 key/value 对转 map，curve-to 缺 c1x/c1y/c2x/c2y 时用
  x/y 补齐。
- 顺带修正路径边界读取 command 的位置：`legacy-3`/`legacy-6` 的
  content 边界现在会真正计入 curve-to 的控制点。
- 测试：`file_migrations` 83 条通过（新增 4 条）；`rpc` 全量通过；
  fmt 与 clippy（`-p rpc -p pg --all-targets -D warnings`）通过。
- 已实现 71/86 条迁移。
- 已知偏差：params 的 points 记录只按 key/value 序列近似转换；其余
  15 条变换未移植。
- 提交：本批提交（见 `git log -1`）。

### 7.300 本轮（2026-12-02，第二百九十九批：backend-rust M204 父链与文本节点清洗）

- 目标：补齐 frame-id 重算、文本引用、文本节点属性和旧阴影颜色。
- 新增 `legacy-28`：页面与组件对象沿 `:parent-id` 链向上找最近的
  frame 祖先，把它的 id 写入 `:frame-id`；找不到则保留原值。
- 新增 `legacy-29`：text 的 content 里只处理 root、paragraph 和文本
  叶节点，跳过 paragraph-set；把非 UUID 且非 nil 的 typography/fill
  引用 id 置 nil。
- 新增 `legacy-43`：同样遍历文本内容节点，按当前 fill 规则过滤
  `:fills`，把数字型 `:font-size`/`:font-weight` 转字符串，并做浅层
  去 nil。
- 新增 `legacy-44`：`:shadow` 里的字符串 color 转成
  `{:color <hex> :opacity 1}`，再按当前 shadow 规则过滤无效项。
- 测试：`file_migrations` 79 条通过（新增 4 条）；`rpc` 全量通过；
  fmt 与 clippy（`-p rpc -p pg --all-targets -D warnings`）通过。
- 已实现 67/86 条迁移。
- 已知偏差：文本节点遍历用 postwalk，paragraph-set 不处理；阴影颜色
  复用已有 `valid_shadow` 近似 malli 校验；其余 19 条变换未移植。
- 提交：本批提交（见 `git log -1`）。

### 7.299 本轮（2026-12-02，第二百九十八批：backend-rust M203 图片填充与文本位置清洗）

- 目标：补齐旧图片填充、扁平填充/描边属性、重复图片填充与文本
  position-data 校验。
- 新增 `legacy-14`：页面与组件里的 image 若仍是默认灰色填充
  （`#B1B2B5` 或 `#7B7D85` 且 opacity 为 1），删除扁平的
  `:fill-color`/`:fill-opacity`，并删除其 frame 的 `:thumbnail`；
  最后对容器做浅层去 nil。
- 新增 `legacy-16`：页面与组件的非 text 图形在缺少 `:fills` 或
  `:strokes` 时，把旧扁平字段收进单元素列表，nil 字段不写入；旧
  扁平字段本身保留。
- 新增 `legacy-17`：image 已有单个默认灰 fill 且与旧扁平字段一致时，
  把 `:fills` 置空，避免重复渲染。
- 新增 `legacy-19`：text 的 position-data 非空且所有条目都不与图形
  包围盒相交时删除它；重叠判断按旧规则先把条目 y 减去 height，再
  做包含边界的矩形相交。
- 测试：`file_migrations` 75 条通过（新增 4 条）；`rpc` 全量通过；
  fmt 与 clippy（`-p rpc -p pg --all-targets -D warnings`）通过。
- 已实现 63/86 条迁移。
- 已知偏差：颜色比较统一转大写并接受数值 1/1.0；position-data 缺
  points 时按不相交处理；其余 23 条变换未移植。
- 提交：本批提交（见 `git log -1`）。

### 7.298 本轮（2026-12-02，第二百九十七批：backend-rust M202 子引用与几何清洗）

- 目标：补齐 frame 子引用、文本位置数据、旧 selrect 与根图形清洗。
- 新增 `legacy-11`：页面里的 frame 只保留仍存在于 objects 的子 id；
  非 frame 图形的 shapes 不动。
- 新增 `legacy-18`：页面与组件里的 text 图形删除 `:position-data`。
- 新增 `legacy-25`：页面与组件里的非根图形把 selrect 交给
  `make-rect` 规整（缺失时补 0.01 默认矩形）；根 frame（type 为
  frame 且 id 为零）跳过；本迁移登记 `fdata/shape-data-type`。
- 新增 `legacy-33`：页面里 id 为零 UUID 的图形复用根图形重建，重设
  parent/frame id，删除旧 selrect/points，按几何补 selrect、四点和
  最小属性；组件不处理。
- 测试：`file_migrations` 71 条通过（新增 4 条）；`rpc` 全量通过；
  fmt 与 clippy（`-p rpc -p pg --all-targets -D warnings`）通过。
- 已实现 59/86 条迁移。
- 已知偏差：Rust 侧地图值不需要 `create-shape` 记录转换；selrect
  规整会重建普通 map，缺失 selrect 时补默认矩形；其余 27 条变换
  未移植。
- 提交：本批提交（见 `git log -1`）。

### 7.297 本轮（2026-12-02，第二百九十六批：backend-rust M201 旧路径与空组迁移）

- 目标：补齐旧曲线/路径几何与空组件清洗。
- 新增 `legacy-3`：页面对象里的 `:curve` 转 `:path`，用旧 `:segments`
  顶点生成 `move-to`/`line-to` 命令与 `:content`，按内容边界重建
  selrect/points；非零 id 的 frame 按几何重算 selrect/points；空
  points 的图形按 selrect 补 parent/frame、矩阵与 proportions。
- 新增 `legacy-6`：path 的 points 宽或高接近零时，从 content 重算
  selrect、points 并重置单位矩阵；判断用未钳制的原始边界，避免
  `make-rect` 的 0.01 下限掩盖零轴。
- 新增 `legacy-8`：页面与组件容器反复删除无 shapes、空 shapes 或缺
  selrect 的 group，同步清理父级 shapes 引用，最多 1000 轮，最后对
  容器做浅层去 nil。
- 新增 `legacy-9`：页面内反复删除空 group 或子 id 全部不存在的
  group，同步清理父级引用；组件不处理。
- 测试：`file_migrations` 67 条通过（新增 4 条：旧路径、零宽 path、
  嵌套空组、孤儿组）；`rpc` 全量通过；fmt 与 clippy
  （`-p rpc -p pg --all-targets -D warnings`）通过。
- 已实现 55/86 条迁移。
- 已知偏差：旧 `:segments` 只按顶点读 x/y，没有旧曲线控制点语义；
  legacy-3 的中间 content 仍是命令 map 列表，后续
  `0003-convert-path-content-v2` 才打包；其余 31 条变换未移植。
- 提交：本批提交（见 `git log -1`）。

### 7.296 本轮（2026-12-02，第二百九十五批：backend-rust M200 交互与根图形迁移）

- 目标：补齐旧交互数据的 JSON 类型转换与页面根图形重建。
- 新增 `0002-clean-shape-interactions`：页面与组件对象里的
  `interactions` 逐项解码 action/event/overlay 枚举、UUID、布尔值、
  point 与动画字段；有效项保留，无效项删除，结果统一为 vector。
- 新增 `0003-fix-root-shape`：只处理 id 为零 UUID 的根图形，重设
  parent/frame id，删除旧 `selrect`/`points`，按当前几何与变换重建
  selrect 和四点，补单位矩阵、最小属性与 proportions，最后对顶层
  data 做 `without-nils`。
- 测试：`file_migrations` 63 条通过；`rpc` 全量通过；fmt 与 clippy
  （`-p rpc -p pg --all-targets -D warnings`）通过。
- 已实现 51/86 条迁移。
- 已知偏差：交互字段按当前 schema 手写解码，未知键原样保留；path/bool
  根图形的 selrect 仍用几何回退，没有从 content 计算边界。其余 35 条
  变换未移植。
- 提交：本批提交（见 `git log -1`）。

---

### 7.295 本轮（2026-12-02，第二百九十四批：backend-rust M199 路径内容与位置数据）

- 目标：补齐旧路径内容的二进制表示和文本布局数据的 JSON 类型转换。
- 新增 `0003-convert-path-content-v2`：path/bool shape 的旧 segment
  向量按 28 字节格式打包为 `PathData`，nil 或缺失 content 变为空
  路径，已是 `PathData` 的值保持不变，并登记
  `fdata/path-data` feature。
- 新增 `0012-fix-position-data`：文本 shape 的 `position-data` 按
  schema JSON transformer 解码数字、UUID、布尔值和渐变类型，覆盖
  fill、gradient stop、image 与 image transform。
- 测试：`file_migrations` 61 条通过；`rpc` 全量通过；fmt 与 clippy
  （`-p rpc -p pg --all-targets -D warnings`）通过。
- 已实现 49/86 条迁移。
- 已知偏差：路径 segment 只接受 map 形式的旧内容，非法坐标会让迁移
  失败；位置数据仍按当前 position schema 的字段手写转换。其余 37 条
  变换未移植。
- 提交：本批提交（见 `git log -1`）。

---

### 7.294 本轮（2026-12-02，第二百九十三批：backend-rust M198 组 token、库颜色与组件对象）

- 目标：继续补组件与库数据的清洗变换。
- 新增 `0001-remove-tokens-from-groups`（组 shape 去掉
  `applied-tokens`，含 fill 时清空 fills）、
  `0008-fix-library-colors-v4`（库颜色只留白名单键，nil opacity
  回 1）、`0009-clean-library-colors`（按库颜色 schema 删无效
  行）、`0018-remove-unneeded-objects-from-components`（删除的
  组件补空 `:objects`，存活组件去掉 `:objects`）。
- 新增库颜色校验器与 `clear_library_color` 助手。
- 测试：`file_migrations` 58 条通过；`rpc` 全量通过；fmt 与 clippy
  （`-p rpc -p pg --all-targets -D warnings`）通过。
- 已实现 47/86 条迁移。
- 已知偏差：库颜色 name/path 用非空字符串近似 `::sm/text`；
  modified-at 只接受 transit instant 两种变体；其余 39 条变换
  未移植。
- 提交：本批提交（见 `git log -1`）。

---

### 7.293 本轮（2026-12-02，第二百九十二批：backend-rust M197 描边填充清洗与阴影颜色）

- 目标：按当前 schema 清洗旧描边、填充与阴影数据，并修空白文本属性。
- 新增 `0013-clear-invalid-strokes-and-fills`（stroke/fill 白名单、
  嵌套 fill 展开、`svg`/`none` 描边样式转 `solid`、文本 content
  与 position-data 同步清洗、paragraph-set 去掉 fills）、
  `0015-clean-shadow-color`（颜色键收敛，`:id`/`:file-id` 转
  `ref-id`/`ref-file`，过滤无效阴影）、`legacy-54`（阴影颜色去
  nil 后过滤）、`0015-fix-text-attrs-blank-strings`（空白字体属性
  回默认值）。
- 新增 stroke/fill/gradient/image/color/shadow 校验器与属性白名单。
- 测试：`file_migrations` 54 条通过；`rpc` 全量通过；fmt 与 clippy
  （`-p rpc -p pg --all-targets -D warnings`）通过。
- 已实现 43/86 条迁移。
- 已知偏差：malli 的 json 解码只按字段与类型手写检查；渐变
  stops 数量上限未限制；其余 43 条变换未移植。
- 提交：本批提交（见 `git log -1`）。

---

### 7.292 本轮（2026-12-02，第二百九十一批：backend-rust M196 附件、touched 与旧文本填充迁移）

- 目标：继续补不依赖 libs 的小型清洗变换。
- 新增 `legacy-53`（复用 `legacy-26` 的单位矩阵补齐）、
  `legacy-59`（touched 集合里的字符串转关键字）、
  `legacy-65`（plugin-data 去 nil，覆盖文件、页面、页面对象、
  颜色、字体与组件）、`legacy-66`（`rx` 复制到 r1–r4）、
  `legacy-67`（shadow 列表反转）、`0006-fix-old-texts-fills`
  （文本节点的扁平 fill 键收进 `:fills`，引用字符串转 UUID）。
- 新增 `transform_text_nodes`、`strip_plugin_data_nils` 与
  `fix_old_text_node_fills` 等助手。
- 测试：`file_migrations` 50 条通过；`rpc` 全量通过；fmt 与 clippy
  （`-p rpc -p pg --all-targets -D warnings`）通过。
- 已实现 39/86 条迁移。
- 已知偏差：`0006` 在无填充时不补 nil `:fills`；其余 47 条变换
  未移植。
- 提交：本批提交（见 `git log -1`）。

---

### 7.291 本轮（2026-12-02，第二百九十批：backend-rust M195 文本、tokens 与形状迁移）

- 目标：补一批不依赖 libs 的清洗类变换，继续压缩剩余迁移。
- 新增 `legacy-26`（缺失的 transform/transform-inverse 补单位矩阵）、
  `legacy-32`（同 0021 的 svg 属性转换并登记
  `fdata/shape-data-type`）、`0011-fix-invalid-text-touched-flags`
  （有文本级 touched 时补 `:content-group`，跳过 swap-slot）、
  `0025-repair-empty-text-content`（root/paragraph-set/paragraph/span
  四层补默认节点，保留 `:vertical-align`）、
  `0026-fix-svg-raw-shapes-uuids`（`:shapes` 字符串 id 转 UUID）、
  `0023-repair-token-themes-with-inexistent-sets`（主题 `:sets`
  与现存 token set 名求交集）。
- 新增 `identity_matrix`、`add_touched_group`、文本树修复与
  token set 名收集助手。
- 测试：`file_migrations` 44 条通过；`rpc` 全量通过；fmt 与 clippy
  （`-p rpc -p pg --all-targets -D warnings`）通过。
- 已实现 33/86 条迁移。
- 已知偏差：主题缺少 `:sets` 时不补空集；svg 属性白名单过滤未做；
  其余 53 条变换未移植。
- 提交：本批提交（见 `git log -1`）。

---

### 7.290 本轮（2026-12-02，第二百八十九批：backend-rust M194 文本树与几何迁移）

- 目标：补齐依赖文本树与几何/约束归一化的四条变换，并让迁移新增
  feature 进入 `file_change` 与 `file` 行。
- 新增 `legacy-38`（填充里的字符串渐变类型转关键字，含文本 content
  与 position-data）、`legacy-41`（selrect 回填缺失
  x/y/width/height，跳过 path/bool）、`0021-fix-shape-svg-attrs`
  （svg-attrs 键转 React prop 名、style 字符串转映射、svg-viewbox
  转 rect；登记 `fdata/shape-data-type`）、
  `0028-normalize-constrained-values`（圆角、布局间距/内边距、描边
  宽度、阴影/模糊、导出缩放、网格、变体属性按 UTF-16 截到 60）。
- 新增 `postwalk`、`map_values_infallible`、`prop_key`/`camelize`
  与 `make_rect` 等助手；`MigrationOutcome` 增 `features`。
- `PgFileUpdateStore` 把迁移后的 feature 并进自动快照、
  `file_change` 与 `file.features`。
- 测试：`file_migrations` 38 条通过；`rpc` 全量通过；`pg`
  `file_update` 10 条通过；fmt 与 clippy
  （`-p rpc -p pg --all-targets -D warnings`）通过。
- 已知偏差：svg 属性白名单过滤未做；其余 59 条变换未移植。
- 提交：本批提交（见 `git log -1`）。

---

### 7.289 本轮（2026-12-02，第二百八十八批：backend-rust M193 第三批文件迁移）

- 目标：继续扩迁移覆盖面，本轮再落 11 条不依赖几何/文本库的变换。
- 新增 `legacy-7`（删除指向缺失图形的交互）、`legacy-27`
  （五个 `?` 后缀形状标志改名）、`legacy-31`
  （`use-for-thumbnail?`）、`legacy-34`（path/bool 去掉
  x/y/width/height）、`legacy-36`（objects 里的 nil 键）、
  `legacy-39`（bool/path 补空 content）、`legacy-40`（带路径内容
  的 frame 改回 path）、`legacy-42`（frame/group/bool 补空
  shapes）、`0002-normalize-bool-content-v2`（bool-content 并入
  content）、`0005-deprecate-image-type`（image 转 rect +
  fill-image）、`0013-fix-component-path`（path 缺省空串）。
- 新增通用助手：`filter_sequence` 保留 List/Array 变体，
  `is_empty_sequence` 对齐 `(seq x)`，`update_container_maps`
  支持只改容器层。
- 测试：`file_migrations` 32 条通过；fmt 与 clippy
  （`-p rpc --all-targets -D warnings`）通过。
- 已知偏差：仍未接文本树/几何库；`legacy-38`、`0028` 等依赖
  walk 的变换留到下一批；`legacy-25`/`legacy-32` 的 feature
  登记未接。
- 提交：本批提交（见 `git log -1`）。

---

### 7.288 本轮（2026-12-02，第二百八十七批：backend-rust M192 迁移执行接线）

- 目标：再落 7 条变换，并把迁移接进 `update-file` 的同一事务。
- 新增 `legacy-10`（页面根对象去掉 points/selrect）、`legacy-12`
  （`:auto` 网格尺寸置 nil）、`legacy-13`（图片补 rx/ry=0）、
  `legacy-37`（顶层 without-nils）、`legacy-52`（`:no-wrap` →
  `:nowrap`，仅页面）、`0014-clear-components-nil-objects`（组件
  去掉 nil 值键）、`0024b`（形状级描边端点移入首条描边）。
- PG：`build_data` 在解码后、快照前、应用 changes 前跑
  `need_migration`/`migrate_file`；迁移后的版本与迁移全集随
  `BuiltData` 返回。`persist` 用新版本写 `file_change` 与 `file`，
  并在同一事务按 `ON CONFLICT DO NOTHING` 写 `file_migration`；
  自动快照也记录迁移后的版本与集合。
- 测试：rpc 22 条、pg `file_update` 10 条（含「迁移先于快照与
  changes」与「当前文件跳过迁移」）；workspace 1563 passed + 82
  ignored；fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：其余迁移仍回 `migration-not-implemented`；迁移新增
  feature、`libs` 解析与 `check-file-data` 未移植；未跑真实 PG。
- 提交：本批提交（见 `git log -1`）。

---

### 7.287 本轮（2026-12-02，第二百八十六批：backend-rust M191 文件迁移骨架）

- 目标：把 `app.common.files.migrations` 的判定与集合规则搬进
  Rust，并落第一批不依赖几何库的变换；迁移执行仍未接
  `update-file`。
- 新增 `rpc::file_migrations`：`pending_migrations` 按
  `available-migrations` 顺序求差集；`generate_migrations_from_version`
  从数字版本合成 `legacy-N`；`need_migration` 覆盖缺版本、版本不是
  67、以及缺任意迁移三种情况。
- `migrate_file` 在无历史迁移时先用版本合成 legacy 集，再按顺序
  应用待办；`data` 补 `:id`、跑完删掉内嵌 `:version`，返回完整
  迁移集、实际应用列表与 v67 版本号。容器遍历同时覆盖
  `:pages-index` 与 `:components`，并保留
  `Map`/`OrderedMap`/`ObjectsMap` 变体。
- 已移植 5 条：`legacy-2`（shapes 序列转向量）、`legacy-5`
  （本地组件实例补 `component-file`）、`0017`（flex 方向关键字）、
  `0029`（background blur 移出 `:blur`）、`0030`（删
  `stroke-per-side`）。其余迁移遇到时回
  `internal/migration-not-implemented`，不静默标记为已迁移。
- 测试：15 条，覆盖顺序、版本合成、need-migration、5 条变换、
  完整集回报、未实现失败与幂等；`cargo test -p rpc file_migrations`
  15 passed；fmt 与 clippy（`-p rpc --all-targets -D warnings`）
  通过。
- 已知偏差：未接 `update-file`（M192）；`check-file-data`、迁移
  新增 feature（`cfeat/*new*`）与库解析（`libs`）未移植；v4
  fressian 把 vector/seq 折成同一变体，`legacy-2` 只对 v1/v3
  transit 块有可观察效果。
- 提交：本批提交（见 `git log -1`）。

---

### 7.286 本轮（2026-12-02，第二百八十五批：backend-rust M190 命令级限流元数据）

- 目标：M189 只给 `update-file` 挂了命令级桶；这一批把 Clojure 里
  其余 `::climit/id` 元数据补齐，让 `rpc-climit` 打开时每条命令都按
  参考实现的桶名限流。
- `climit::COMMAND_LIMITS` 用 21 条 `(命令名, 桶列表)` 表描述元数据，
  顺序即包裹顺序：向量形式的
  `[[:x/by-profile ::rpc/profile-id] [:x/global]]` 经 `get-limits`
  反转后是 global → by-profile；裸关键字（`auth/global`、
  `submit-audit-events/by-profile`）是单个全局桶，Clojure 的
  `::climit/key-fn` 在 `wrap` 里不生效，这里照抄。
- 注册处统一写 `.climits(command_limits("..."))`：auth 三条
  （登录/找回/注册）、profile 三条、缩略图三条、媒体三条、快照两条、
  binfile 导入、字体、插件两条、反馈、审计推送与 `update-file`。
- 测试：`climit` 新增 1 条 `COMMAND_LIMITS` 顺序用例与 1 条
  Clojure 源对拍（递归读 `backend/src/app/rpc/**/*.clj`，解析
  `(sv/defmethod ::x` 与 `::climit/id`，要求与 `COMMAND_LIMITS` 全等）；
  workspace 1539 passed + 82 ignored；fmt 与 clippy（all targets，
  `-D warnings`）通过。
- 已知偏差：`::climit/key-fn` 与 Clojure 一样被忽略；`rpc-climit-*`
  指标与 bucket 回收仍未接；未跑真实 PG。
- 提交：本批提交（见 `git log -1`）。

---

### 7.285 本轮（2026-12-02，第二百八十四批：backend-rust M189 RPC 并发限流）

- 目标：把 `app.rpc.climit` 的并发限流中间件搬到 Rust：按
  `resources/climit.edn` 的 `:permits`/`:queue`/`:timeout` 建信号量，
  超出队列回 `:concurrency-limit/:queue-full`，等待超时回
  `:concurrency-limit/:timeout`。
- `rpc::climit` 用最小 EDN 读取器解析真实配置文件（map/keyword/int），
  缺失 `:permits` 或为 0 直接报错；`ConcurrencyLimiter` 按
  `(limit-id, key)` 缓存信号量，`Global` 一个桶、`Profile` 每个 profile
  一个桶，无登录态时跳过 profile 桶（对应 `::auth false` 分支）。
- `Command` 新增 `climits` 元数据与 `.climits([...])`；`update-file`
  声明 `[update-file/global, update-file/by-profile]`（Clojure 写
  `[[:update-file/by-profile] [:update-file/global]]`，`get-limits` 用
  `rseq` 反转）。`scope` 固定先取 `root/global`、`root/by-profile`，
  再取命令自己的 id，与 `wrap` 拼接 `global-limits` 的顺序一致。
- 路由在 metrics span 之内、db-transaction 之外接入：`AppState` 新增
  `climiter: Option<Arc<ConcurrencyLimiter>>` 与 `with_climiter`；
  server 在 `rpc-climit` flag 打开时读 `rpc-climit-config`（新登记为
  已知键，缺省 `resources/climit.edn`，找不到时回退到 `backend/` 下
  同名文件），解析失败只 warn 并保持限流关闭。
- 测试：climit 8 条（真实配置解析、缺 permits、尾随数据、队列满、
  超时、profile 分桶、缺 id 跳过、命令桶顺序），router 2 条（满桶
  429、未配 limiter 直通），files 1 条（update-file 元数据顺序）；
  workspace 1537 passed + 82 ignored；fmt 与 clippy（all targets，
  `-D warnings`）通过。
- 已知偏差：只在 `update-file` 上声明命令级桶，其余命令仍只有 root
  两桶；`rpc-climit-*` 指标与 enqueued/acquired/rejected 日志未接；
  bucket 不像 Clojure 缓存那样 5 分钟回收。
- 提交：本批提交（见 `git log -1`）。

---

### 7.284 本轮（2026-12-02，第二百八十三批：backend-rust M188 update-file webhook）

- 目标：`update-file` 带 `::webhooks/event?`，成功后把事件批量交给
  `webhooks` 队列，由 `process-webhook-event` 找活动 hook 再逐个投递。
- rpc 新增 `WebhookEvents` trait；`UpdateFileCommands` 在 `webhooks`
  flag 下注入 `PgWebhookEvents`。提交 `process-webhook-event`，label 为
  `rpc:update-file:<profile>:<file>`、延迟 2 分钟、`max-retries 0`；
  先按 label 删未开始的 pending 行再插入，复刻 `wrk/submit!` 去重。
- worker 新增 `process-webhook-event` handler 与 `WebhookFanout` trait。
  pg `PgWebhookFanout` 按 team-id → project-id → file-id 取第一个可用的
  hook 集合，写一条 `webhook`/`trigger` 审计行（props: `name`、
  `total-affected`），再为每个 hook 入一条 `run-webhook`
  （`max-retries 3`）。
- 事件 payload 复用 `update-file` 的文件身份 props，去掉 type、
  context、ip 与 source。
- 测试：rpc 新增 1 条（14 条 update-file 用例）、worker 新增 1 条
  handler 用例（21 条）、pg 新增 1 条 lookup 顺序单测；workspace
  1526 passed + 82 ignored；fmt 与 clippy（all targets，
  `-D warnings`）通过。
- 已知偏差：未跑真实 PG/Redis；通用审计中间件仍未移植；`event-id`
  与 Clojure 一样取不到（事件本身没有 id）。
- 提交：本批提交（见 `git log -1`）。

---

### 7.283 本轮（2026-12-02，第二百八十二批：backend-rust M187 ETag 迁移标记）

- 目标：`get-file-etag` 的迁移分量要像 Clojure 的
  `(hash fmg/available-migrations)` 一样跟随注册迁移集合，而不是
  写死一个占位串。
- `files::etag_migrations()` 用 `OnceLock` 缓存
  `AVAILABLE_MIGRATIONS` 拼接串的 BLAKE2b-256 摘要（base64url），
  替换常量 `backend-rust-file-migrations-v1`。
- 测试：新增 1 条断言摘要与迁移集合一致且跨调用稳定，`rpc --lib`
  两条 etag 用例通过；workspace 1523 passed + 82 ignored；fmt 与
  clippy（all targets，`-D warnings`）通过。
- 已知偏差：摘要算法与 Clojure 的 murmur3 `hash` 不同，同一后端
  内稳定；新迁移上线会让所有文件 ETag 变一次，与参考行为一致。
- 提交：本批提交（见 `git log -1`）。

---

### 7.282 本轮（2026-12-02，第二百八十一批：backend-rust M186 update-file 审计）

- 目标：`update-file` 成功后要像 Clojure 命令一样落一条审计事件，
  字段取文件身份，不取请求参数。
- `UpdateFileCommands` 增加可选 `AuditStore` 与 `with_audit`；server
  只在 `audit-log` flag 打开时注入 `PgAuditStore`，与
  `clone-template` 的做法一致。
- 事件 `name = update-file`、`source = backend`、`kind = action`，
  props 为 `id`/`name`/`features`/`project-id`/`team-id`，context
  带 `request-id`；ip 取客户端地址，缺省 `0.0.0.0`。
- 写审计失败只记 warn，不影响应答，复刻中间件的 try/catch。
- server 拆出 `register_file_list_commands` 与
  `register_update_file_commands`，保持 clippy 的行数上限。
- 测试：files 新增 1 条审计用例，update-file 相关 13 条通过；
  workspace 1522 passed + 82 ignored；fmt 与 clippy
  （all targets，`-D warnings`）通过。
- 已知偏差：只在命令层发事件，`audit` 中间件阶段仍为空操作；
  真实 PG 未跑。
- 提交：本批提交（见 `git log -1`）。

---

### 7.281 本轮（2026-12-02，第二百八十批：backend-rust M185 快照迁移）

- 目标：快照要保存创建时的迁移集合，预览要返回它，恢复要把它
  写回 `file_migration`，与 `fsnap/create!`/`restore!` 对齐。
- `NewSnapshot` 增加 `migrations`；手动快照从锁文件读到的
  `FileBundleRow` 复制，恢复前的系统备份也从当前文件复制。
  `SQL_INSERT_SNAPSHOT_CHANGE` 不再写空数组，改为绑定迁移集合。
- 自动快照的 `SQL_INSERT_AUTO_SNAPSHOT` 同样绑定
  `locked.migrations`；`SQL_LOCK_FILE` 增加 `file_migration`
  聚合列。
- `SnapshotBundleRow` 用 `Option<Vec<String>>` 区分旧快照的 NULL
  与新快照的空集；`get-file-snapshot` 返回 `migrations`。
- `restore_snapshot` 在同一事务里先删当前 `file_migration`，再按
  快照集合批量插入；快照为 NULL 时回退到 `legacy-*` 子集，复刻
  `generate-migrations-from-version 67`。
- 测试：pg 新增恢复回退单测；rpc 快照相关 26 条通过；
  workspace 1521 passed + 82 ignored；fmt 与 clippy
  （all targets，`-D warnings`）通过。
- 已知偏差：相关 SQL 未跑真实 PG；旧快照空集与 NULL 的区分依赖
  `Option`，未做数据回填。
- 提交：本批提交（见 `git log -1`）。

---

### 7.280 本轮（2026-12-02，第二百七十九批：backend-rust M184 文件迁移读取）

- 目标：让文件读取路径返回真实的 `version` 与已执行迁移，
  不再只靠新建时的登记。
- `SQL_FILE_BUNDLE` 增加相关子查询，从 `file_migration` 按
  `created_at` 聚合成 `text[]`；`FileBundleRow` 增加
  `migrations` 字段并解析该列。
- `get-file` 应答补 `version` 与 `migrations` 集合；查看器的
  文件信封也补 `migrations`，让 `get-view-only-bundle` 与旧端
  形状一致。
- 测试：`get-file` 用例断言 `version = 67` 且迁移集合含
  `0030-remove-stroke-per-side-attr`；viewer 5 条通过；
  workspace 1520 passed + 82 ignored；fmt 与 clippy
  （all targets，`-D warnings`）通过。
- 已知偏差：摘要/统计不返回迁移；ETag 仍使用固定迁移标记；
  `array_agg` 未跑真实 PG。
- 提交：本批提交（见 `git log -1`）。

---

### 7.279 本轮（2026-12-02，第二百七十八批：backend-rust M183 迁移登记）

- 目标：新建文件要像 `ctf/make-file` 一样带上
  `fmg/available-migrations`，否则 Clojure 读回会把所有迁移都当成
  未执行。
- `rpc::commands::file_create::AVAILABLE_MIGRATIONS` 抄录 v67 的
  86 个迁移名；`NewFile` 增加 `migrations`，创建命令与应答共用该
  集合。
- `PgFileCreateStore` 在插 `file` 行后执行
  `INSERT INTO file_migration ... SELECT $1, unnest($2::text[])`
  并带 `ON CONFLICT DO NOTHING`，与
  `fmigr/upsert-migrations!` 同义。
- 测试：新增源码对齐测试，解析
  `common/src/app/common/files/migrations.cljc` 的
  `available-migrations` 集合；create-file 路由测试断言应答带 86
  项并含最后一项；workspace 1520 passed + 82 ignored；fmt 与
  clippy（all targets，`-D warnings`）通过。
- 已知偏差：迁移变换本身仍未移植；快照应答的 `migrations` 仍为
  空集；`file_migration` 插入未跑真实 PG。
- 提交：本批提交（见 `git log -1`）。

---

### 7.278 本轮（2026-12-02，第二百七十七批：backend-rust M182 订阅保留期）

- 目标：把自动快照的 `deleted_at` 从固定全局延迟改成
  `ldel/get-deletion-delay` 的团队订阅口径。
- `SQL_LOCK_FILE` 增加相关子查询：按 `team_profile_rel.is_owner`
  找团队 owner，从 `profile.props['~:subscription']` 取
  `type`/`status`；`professional` 固定 `active`，其余缺省
  `incomplete`，没有 owner 时为 NULL。
- `TeamSubscription` 解析该 JSON；`snapshot_deletion_delay_ms`
  复刻参考分支：`unlimited` 且未取消为 30 天，
  `enterprise`/`nitrate` 且未取消为 90 天，`canceled`/`unpaid`
  或未知类型回全局 `deletion-delay`。
- 自动快照插入改为接收算好的延迟；`AutoSnapshotSettings` 仍只
  保存全局回退值，团队信息随锁行读取。
- 测试：pg `file_update` 8 条（新增 2 条：四类订阅分支与 JSON
  字段校验）；workspace 1519 passed + 82 ignored；fmt 与 clippy
  （all targets，`-D warnings`）通过。
- 已知偏差：相关子查询未跑真实 PG；团队没有 owner 时回全局值。
- 提交：本批提交（见 `git log -1`）。

---

### 7.277 本轮（2026-12-02，第二百七十六批：backend-rust M181 storage 写后端）

- 目标：让 `update-file` 按 `file-data-backend` 写主 `file_data`；选了
  `storage` 就把编码后 blob 放进 `file-data` 桶，行里只留
  `storage-ref-id`。
- `rpc::file_update::FileDataWriter` 定义上传接口；
  `PgFileUpdateStore::with_file_data_backend` 接收后端与 writer。
  写路径先应用变更、修媒体引用、编码，再按后端得到
  `FileDataWrite::Db`/`Storage`，随后在同一事务里写变更行与
  `file_data` 行。
- `storage` 分支上传到 `Bucket::FileData`，metadata 带 hash、
  `file-id` 与 `application/octet-stream`；SQL 写
  `backend = 'storage'`、`data = NULL`，并从现有 metadata 复制
  其余键后覆盖 `storage-ref-id`。`db` 分支仍清掉旧引用，避免
  读路径误判。
- `StorageFileBlobs` 实现 `FileDataWriter`，server 按
  `file-data-backend` 选择后端；config 把该键从待接入表提升为
  已知键，默认 `db`，并让 CLJC 表对齐测试认识 `[:enum ...]`。
- 测试：config 表对齐通过；pg `file_update` 6 条（新增 metadata
  引用替换）；workspace 1517 passed + 82 ignored；fmt 与 clippy
  （all targets，`-D warnings`）通过。
- 已知偏差：真实对象存储未跑；上传发生在事务提交前且在事务
  之外，回滚可能留下待 GC 对象（与 Clojure 注释同口径）；
  `legacy-db` 写路径仍按 `db` 行处理；快照仍固定写 `db`。
- 提交：本批提交（见 `git log -1`）。

---

### 7.276 本轮（2026-12-02，第二百七十五批：backend-rust M180 更新时媒体引用修复）

- 目标：接上 `bfc/update-media-references!`，`:add-obj` 带进来的媒体
  引用若指向别的文件，就复制 `file_media_object` 行并把形状改指新 id。
- 新模块 `crates/changes/src/media_refs.rs`：扫描 `:add-obj` 的
  `:obj`，收集 `:fill-image`、`:metadata`、`:fills[].fill-image`、
  `:strokes[].stroke-image` 与文本 `:content` 树里的 `:fills`，
  按 `(page-id, shape-id, id)` 去重。
- `relink-refs` 复刻为形状内 postwalk：`fill-image`/`stroke-image`
  的 `:id`、image 的 `:metadata.id`，以及
  `fill-color-ref-file`/`stroke-color-ref-file`/`typography-ref-file`/
  `component-file`/`file-id` 引用键走同一查找表；只有命中复制表的
  id 才改写。
- `PgFileUpdateStore` 在变更应用后、编码前查
  `file_media_object WHERE id = ANY($1) AND file_id <> $2`；命中的行
  以新 id、当前 `file_id` 复制（保留原 storage 引用），再改形状。
- 测试：changes 62 条（新增 6 条：五类槽位收集、文本 content、
  非 add-obj 忽略、引用改写、页面定位、组件跳过）；workspace
  1516 passed + 82 ignored；fmt 与 clippy（all targets，
  `-D warnings`）通过。
- 已知偏差：组件 add-obj 没有 `:page-id`，与参考实现一样只复制行、
  不改写组件里的形状。
- 提交：本批提交（见 `git log -1`）。

---

### 7.275 本轮（2026-12-02，第二百七十四批：backend-rust M179 自动快照）

- 目标：给 `update-file` 接上 Clojure 的 `take-snapshot?`，按修订号
  频率或空闲超时在变更落库前保存一份系统快照。
- `rpc::file_update::AutoSnapshotPolicy`：flag 关闭不拍；`every = 1`
  每次都拍；否则 `revn % every == 0` 或距 `modified_at` 超过
  `timeout_ms` 时拍。非正频率按 1 处理，避免除零。
- `PgFileUpdateStore::with_auto_snapshot`：锁行时读 `f.modified_at`，
  用事务时钟判定；命中时在同一事务、写主变更行之前插 `file_change`
  （`created_by = system`，label `internal/snapshot/<旧 revn>`，
  `deleted_at = now + deletion-delay`）与 `file_data`（type snapshot、
  backend db），快照内容是变更前的主文件数据。
- config 新增 `auto-file-snapshot-every`（默认 5）与
  `auto-file-snapshot-timeout`（默认 3h），server 按
  `auto-file-snapshot` flag 装配。
- 测试：rpc 7 条策略单测；pg 2 条字节级用例确认快照是旧数据、更新后
  是新数据；workspace 1510 passed + 82 ignored；fmt 与 clippy
  （all targets，`-D warnings`）通过。
- 已知偏差：删除延迟取全局 `deletion-delay`，没有按团队订阅类型
  计算；快照固定写 `db` 后端；`migrations` 仍写空数组。
- 提交：本批提交（见 `git log -1`）。

---

### 7.274 本轮（2026-12-02，第二百七十三批：backend-rust M178 对象重组）

- 目标：补上最后一个未分派的文件变更 `:reg-objects`，让 shape 增删改
  后分组与布尔容器能重算几何。
- 新模块 `crates/changes/src/reg_objects.rs`：从请求的 shape 出发收集
  自身与全部父级，只保留 `:group`/`:bool`，按父级深度稳定排序，子级
  先于父级刷新；页面走 `[:pages-index <id> :objects]`，组件走
  `[:components <id> :objects]`；缺页、缺组件、缺对象静默跳过，
  `:shapes` 非法回 `validation/invalid-change`。
- 普通组复刻 `update-group-selrect`：子点经组逆变换回到基准坐标，
  重建轴对齐框，再正变换回组坐标；空组不动；蒙版组复制首个子对象的
  `selrect`/`points`/`x`/`y`/`width`/`height`/`flip-x`/`flip-y`。
  导入 SVG 的 `svg-viewbox` 随新包围盒平移缩放。
- 布尔组按子点重建包围盒。参考实现会先跑路径布尔引擎重写 `:content`；
  该引擎尚未移植，本轮只重算几何，`:content` 保持不变。
- 测试：changes 56 条（新增 5 条：嵌套组子先父后、蒙版组复制、
  组件容器、空组与缺失目标、布尔包围盒）；workspace 1501 passed +
  82 ignored；fmt 与 clippy（workspace，all targets，`-D warnings`）通过。
- 结果：41 类 `process-change` 类型全部有分派；余项转为 `update-file`
  的行为补齐（迁移/校验/自动 snapshot/媒体引用/审计与 storage 写后端）。
- 已知偏差：布尔组的 `:content` 不重算。
- 提交：本批提交（见 `git log -1`）。

---

### 7.273 本轮（2026-12-02，第二百七十二批：backend-rust M177 token 集合路径变更）

- 目标：补齐 token 变更族剩余的集合路径操作，让分组改名与拖动
  能随 `update-file` 落库。
- `:rename-token-set-group`：按 `set-group-path` 取子树，把组名末段
  换成 `set-group-fname`，逐个重命名集合；沿用 `update-set` 的
  移动规则，命中主题时同步改写主题里的集合名并更新时间。
- `:move-token-set`：按 `from-path`/`to-path` 移动单个集合；
  `before-path` 存在时插到目标前，`before-group?` 决定是否按组
  前缀解析；同路径时按 `before-path` 重排；跨组时更新主题引用。
- `:move-token-set-group`：整棵组子树挪到 `to-path`，保序插入或
  重排；每个后代集合按旧前缀替换成新名称并盖 `modified-at`，
  主题里的集合名替换但不改主题时间，与参考实现一致。
- 测试：changes 51 条（新增 4 条：组改名、跨组插入、同路径重排、
  组移动同步改主题）；workspace 1496 passed + 82 ignored；fmt 与
  clippy（workspace，all targets，`-D warnings`）通过。
- 已知偏差：`:reg-objects` 仍未移植，继续按
  `validation/invalid-change` 拒绝；`update-file` 的迁移、自动
  snapshot、媒体引用修复、审计/webhook/climit 与 storage 写后端
  仍未接。
- 提交：本批提交（见 `git log -1`）。

---

### 7.272 本轮（2026-12-02，第二百七十一批：backend-rust M176 token 数据变更）

- 目标：补齐 token 变更族里只动数据的前七类，让设计令牌能随
  `update-file` 落库。
- 新模块 `crates/changes/src/tokens.rs`：把 `:tokens-lib` 按
  `penpot/tokens-lib/v1.4` 的三字段结构读写，集合树按
  `G-<group>` / `S-<set>` 前缀嵌套，主题树按组 → 名称两级有序
  映射，token 集合保持有序映射，写回时保留原有容器变体。
- `:set-tokens-lib`：整库替换。`:set-token` / `:set-token-set` /
  `:set-token-theme`：attrs 缺失即删除；新增走
  `make-token-set` / `make-token-theme`；更新按参考实现合并、重命名
  保持位置并更新主题里的集合名。`:set-tokens-status` 重建激活
  主题/集合 id；`:set-base-font-size` 写 `[:options
  :base-font-size]`；`:set-tokens-source` 为 nil 时清除来源。
- `cfo/ensure-tokens-lib` 语义：文件没有外部令牌来源时自动建空库
  与隐藏主题，缺失状态时补空 `tokens-status`；有外部来源时只补状态。
- 测试：changes 47 条（新增 10 条：建库与状态、token 增改删、
  集合重命名/删除、主题增改移删、状态替换、基础字号、令牌来源、
  外部来源不建库、整库替换）；workspace 1492 passed + 82 ignored；
  fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：集合组重命名与集合移动（3 类）与 `:reg-objects` 仍未
  移植，继续按 `validation/invalid-change` 拒绝；老版本
  `tokens-lib` v1.1–v1.3 的读侧迁移不在本片。
- 提交：本批提交（见 `git log -1`）。

---

### 7.271 本轮（2026-12-02，第二百七十批：backend-rust M175 组件变更）

- 目标：补齐组件变更族，让组件增删改、软删除与恢复能走
  `update-file`。
- `:add-component`：校验 `id`/`name`/`path`/`main-instance-id`/
  `main-instance-page`，可选 `annotation`/`variant-id`/
  `variant-properties` 原样带入，最后盖 `modified-at`。
- `:mod-component`：只覆盖请求出现的字段；`:objects` 为 nil 时删除；
  `:modified-at` 与其它字段比较，实际变化才更新时间。
- `:del-component`：默认把主实例及全部子孙复制进组件 `:objects`，按
  `delta` 移动坐标与 `selrect`/`points`/路径内容；`skip-undelete?`
  为真时直接移除组件行；否则写 `:deleted` 并更新时间。
- `:restore-component`：清 `:objects` 与 `:deleted`，写新的
  `:main-instance-page`；组件带 `:variant-id` 时按主实例刷新变体引用。
- `:purge-component`：永久移除组件行。
- 测试：changes 37 条（新增 4 条：新增、修改与 touched 规则、
  删除/恢复、跳过备份与永久删除）；workspace 1482 passed + 82
  ignored；fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：`:reg-objects` 与 token 变更族仍未移植；这两类仍按
  `validation/invalid-change` 拒绝。
- 提交：本批提交（见 `git log -1`）。

---

### 7.270 本轮（2026-12-02，第二百六十九批：backend-rust M172–M174 图形变更与 update-file）

- M172（`71da8174f8`）：补 `:reorder-children` 与 `:fix-obj`。
  `reorder-children` 保留 `-1` 排序规则，未列出的子项排前面；组件
  copy 默认拒绝结构变更。`fix-obj` 默认清理不存在的子 id；未知
  `:fix` 回 `internal/fix-not-implemented`。changes 33 条测试。
- M173（`8c1f90cf20`）：新增 `pg::PgFileUpdateStore`。事务内
  `FOR UPDATE` 锁文件行，复查 `revn`/`vern`，解码主 blob、应用
  changes、浅层去 nil，按 v4 fdata 编码；写 `file_change`、项目
  时间、`file` 与 `file_data`，并解码 lagged changes 行。pg 50 条
  单测。
- M174：接上 `update-file`。命令先查编辑权限，做客户端与文件
  feature 检查，再按 `vern`/`revn` 回 `vern-conflict`（409）或
  `revn-conflict`（400）；`changes-with-metadata` 按顺序展平。
  应答只回 `{revn}`（提交前值），不把 `lagged` 带进公开 body。
  提交后发 `:file-change`；共享文件且含库相关变更时，另发
  `:library-change` 到团队 topic，过滤表与 Clojure 的 13 条库
  类型、8 条 token 类型、5 条图形类型一致。server 用
  `PgFileUpdateStore` 装配该命令。
- 测试：rpc 新增 8 条（成功写入与旧 revn、metadata 展平、
  vern 冲突、revn 冲突、无编辑权限、未登录、共享文件库广播、
  非数组 changes）；workspace 1478 passed + 82 ignored；fmt 与
  clippy（all targets，`-D warnings`）通过。
- 已知偏差：文件迁移、完整 schema 校验、自动 snapshot、媒体引用
  修复、审计/webhook/climit 仍未接；写路径固定 `db` 后端；
  `:reg-objects` 仍未移植。
- 提交：本批提交（见 `git log -1`）。

---

### 7.269 本轮（2026-12-02，第二百六十八批：backend-rust M171 图形移动）

- 目标：补 `:mov-objects`，让跨父级拖动与重排能落到后端。
- 校验：先算被移子树的全部子孙，拒绝把形状放进自己或自己的子孙；
  `cfh/components-nesting-loop?` 用 `:component-id` 集合判断主件嵌套环；
  非 `allow-altering-copies`/`syncing` 时，旧父或新父带 `:shape-ref`
  即整体拒绝（copy 结构不可改）。
- 落位：`after-shape` 存在时取父级 `:shapes` 中它的下标 +1，否则用
  `:index`；`d/insert-at-index` 先按原序列 split 再插入并去掉重复项，
  无 index 时按 `cfh/append-at-the-end` 只补缺。
- 链接：逐个改 `:parent-id`；旧父与目标父不同时从旧父 `:shapes` 去掉；
  `update-frame-id` 递归刷新 `:frame-id`，但被移的是 frame 时不改其
  子孙（它们已经指向该 frame）。
- 测试：changes 29 条（新增 4 条：跨父级与 frame-id、index 与
  after-shape、自嵌套拒绝、copy 结构与 `allow-altering-copies`）。
- 已知偏差：`:reg-objects`、`:reorder-children`、`:fix-obj` 仍未移植；
  `syncing` 只作为放行开关，旧版同步语义未单独模拟。
- 提交：本批提交（见 `git log -1`）。

---

### 7.268 本轮（2026-12-02，第二百六十七批：backend-rust M170 图形属性变更）

- 目标：补 `:mod-obj` 与它的 operations。
- 操作：`:set`（`attr`/`val`）、`:assign`（跳过 `:type` 与未变值后
  逐项走 `:set`）、`:set-touched`、`:set-remote-synced`；未知操作回
  `not-implemented/operation-not-implemented`，带 `:context.type`。
- `ctn/set-shape-attr`：按 `component.cljc` 的 `sync-attrs` 完整表
  解析同步组（`:content` 按 path/text 分流）；几何组用 1 像素容差
  （`width`/`height` 除外），其它属性 0.001；`position-data` 与
  `ignore-touched` 跳过标记；copy（有 `:shape-ref`）且命中组时写入
  `:touched` 集合并删 `:remote-synced`；`ignore-geometry` 只抑制几何组。
- 文本：`cttx/get-diff-type` 的递归比较已移植，区分
  `text-content-text` / `text-content-attribute` /
  `text-content-structure`；属性比较只看 text node 属性，默认值与空值
  视为相等，数值按 0.001 容差。
- tokens：`:applied-tokens` 的变更按前后 map 的差异求同步组，
  `fill`→`fills`、`stroke-*`→`strokes`，文本形状的排版类 token 追加
  `content-group` 与 `text-content-attribute`。
- 测试：changes 25 条（新增 7 条：set/清空、assign 去重、touched 与
  remote-synced 依赖 copy、几何容差、文本 diff、tokens、未知操作）。
- 已知偏差：参考的 `::touched` metadata 第二遍处理未移植（本端没有
  消费方）；`applied-tokens` 用前后键并集代替 `ctt/all-keys` 白名单。
- 提交：本批提交（见 `git log -1`）。

---

### 7.267 本轮（2026-12-02，第二百六十六批：backend-rust M169 图形增删）

- 目标：接上 shape 族的前两条：`:add-obj` 与 `:del-obj`。
- 容器路由：有 `page-id` 走 `pages-index`，否则按 `component-id` 走
  `components`；两者都缺按 `d/update-in-when` 静默。
- `:add-obj`：复刻 `ctst/add-shape`。`parent-id` 缺省取 `frame-id`；
  两者都要在 objects 里存在，否则回 `uuid/zero`；写入前补
  `:id`/`:parent-id`/`:frame-id`；父级 `:shapes` 已有该 id 时不重复、
  有 `:index` 走 split-at 插入、否则 append，随后去掉 nil；父级带
  `:shape-ref` 且未 `ignore-touched` 时删 `:remote-synced`。
- `:del-obj`：复刻 `ctst/delete-shape`。递归收集子孙（防环）、整体
  从 objects 删除，再按 `cfh/get-children-ids` 的规则从父级 `:shapes`
  去掉该 id；同样按 `:shape-ref` + `ignore-touched` 处理
  `:remote-synced`；未知 id 是静默 no-op。
- 测试：changes 18 条（新增 5 条：父子与幂等、index 与失配回退、
  组件容器、子树删除与 copy 父级、未知 id）；workspace 1452 passed +
  82 ignored；fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：`:mod-obj`、`:mov-objects`、`:reg-objects`、
  `:reorder-children`、`:fix-obj` 仍未移植，按 `invalid-change` 拒绝。
- 提交：本批提交（见 `git log -1`）。

---

### 7.266 本轮（2026-12-02，第二百六十五批：backend-rust M168 页面变更处理器）

- 目标：为 `update-file` 落 `app.common.files.changes` 的页面与集合族。
- 新 crate：`crates/changes` 提供 `process_changes`（系统时钟）与
  `process_changes_at`（注入毫秒时间戳，测试用）。未移植的
  `:type` 回 `validation/invalid-change`，不静默落盘。
- 覆盖：`set-comment-thread-position`、`set-guide`、`set-flow`、
  `set-default-grid`、`add-page`、`mod-page`、`set-plugin-data`、
  `del-page`、`mov-page`，以及 color / media / typography 的
  add、mod、del。
- 语义对齐：`add-page` 的 `:id`+`:name` 形式走 `ctp/make-empty-page`
  （root frame 与 `create-file` 共用 `changes::make_empty_page`），
  `:page` 形式支持 `:index` 并在入库前去掉该键，重复 id 幂等；
  `mov-page` 复刻 `d/insert-at-index` 的 split-at 语义；所有“目标不存在”
  路径按 `d/update-in-when` 静默；`set-plugin-data` 删键后保留空
  namespace 与空 `:plugin-data`（与参考一致）；`add-color` 直接 assoc，
  `mod-color` 整体替换，media / typography 的 mod 走 merge，
  颜色与字体写 `:modified-at`。
- config：新增 `NO_TEAM_INHERITABLE_FEATURES`
  （`fdata/path-data`、`fdata/shape-data-type`），对齐 CLJC。
- 测试：changes 新增 13 条（空页与幂等、双形式冲突、页改名与清空、
  删/移页、guide/flow/grid、评论位置、plugin data、颜色、媒体、字体、
  未知类型）；workspace 1447 passed + 82 ignored；fmt 与 clippy
  （all targets，`-D warnings`）通过。
- 已知偏差：shape 族（`add-obj` 等）仍回 `invalid-change`，属下一批；
  未与 Clojure 做逐字节 diff。
- 提交：本批提交（见 `git log -1`）。

---

### 7.265 本轮（2026-12-01，第二百六十四批：backend-rust M167 clone-template）

- 目标：补 `management.clj` 的 `clone-template`，把内置模板导入项目。
- RPC：新增 `commands/clone_template.rs` 与 `TemplateSource` 接口。先查
  项目编辑权限，未知项目回 `object-not-found`；未知模板回
  `template-not-found`；ZIP 魔数判 v3，v1 回 `unsupported-version`。
- 复用：把 M166 的归档流水线抽成
  `commands::binfile_import::run_import`（解析、feature 检查、对象上传、
  feature 并集、事务），`import-binfile` 与 `clone-template` 共用；
  progress/end 事件同样复用。
- 模板来源：server 新增 `BuiltinTemplateSource`，先读
  `builtin-templates/<id>`，缺文件再按 `onboarding.edn` 的 `:file-uri`
  走 `BinaryTransport` 下载；只接受 200，上限取
  `binfile-import-max-binary-entry-size`。模板 URI 是内置常量，传输用
  unrestricted SSRF 策略。
- 审计：`audit-log` flag 打开时按每个新文件写一条 `create-file`
  （source=backend、type=action，props 带 project-id/template-id/id）；
  写失败只记日志。
- 测试：rpc binfile 19 条（新增 4 条：成功导入与审计、权限先于模板读取、
  未知模板、v1 拒绝）；workspace 1434 passed + 82 ignored；fmt 与
  clippy（all targets，`-D warnings`）通过。
- 已知偏差：v1 未移植；模板整包读入内存（不落 tempfile）；审计 context
  只带 request-id，未写 telemetry 镜像行；下载上限与 30 秒单跳超时是
  Rust 侧新增保护。
- 提交：本批提交（见 `git log -1`）。

---

### 7.264 本轮（2026-12-01，第二百六十三批：backend-rust M166 import-binfile）

- 目标：把导入事务接到 RPC，覆盖 multipart 与 upload-id 两条输入。
- 实现：`commands/binfile_import.rs` 注册 `import-binfile`。先校验
  `name`/`project-id` 与项目编辑权限，再读 archive（Clojure 同样先查
  权限再 assemble）；`PK\x03\x04` 判为 v3，其余按 v1 回
  `unsupported-version`；`read_archive` → `plan_import` →
  `SUPPORTED_FEATURES` 检查 → 逐对象写存储 → `plan_write` →
  team/文件 feature 并集去 frontend-only → `write_import` 事务 →
  SSE `progress`/`end`。`end.file-ids` 是新 id，progress 的 `file-id`
  用 manifest 原 id，媒体 progress 的 `id` 用映射后的媒体 id。
- 接口：`config::SUPPORTED_FEATURES` 与 `features.cljc` 表对齐；
  `files::ready_chunks` 抽出上传会话校验；命令只依赖
  `BinfileImportSessions`。
- server：`StorageFileBlobs` 实现 `BinfileImportStorage`（bucket 校验、
  BLAKE2b 去重、touch），导入限制读 `binfile-import-*` 四个配置键。
- 测试：rpc 新增 8 条（v3 写入、权限先于分块、v1/v2、未知 feature、
  坏 ZIP、缺对象、upload-id、缺 archive），binfile 测试 15 条全过；
  config 表对齐 9 条；workspace 1430 passed + 82 ignored；fmt 与
  clippy（all targets，`-D warnings`）通过。
- 已知偏差：v1 未移植；外部库解析未接，`resolution` 恒空；
  upload-id 会话未消费；`file_data` 固定 db 后端；progress 为成功后
  一次回放。
- 提交：本批提交（见 `git log -1`）。

---

### 7.263 本轮（2026-12-01，第二百六十二批：backend-rust M165 导入事务）

- 目标：把 M164 的写计划落进一个 PostgreSQL 事务。
- 接口：新增 `crates/rpc/src/binfile_import.rs`，`BinfileImportStore`
  暴露 `team_features` 与 `write_import`；另加窄接口
  `BinfileImportSessions`（`FileStore` 走 blanket impl），让命令只依赖
  上传会话读取。
- 实现：`crates/pg/src/binfile_import.rs` 锁活项目后按 archive 顺序写
  `file`、`file_data`、媒体行、对象缩略图与库关系，最后 touch 项目；
  `file_data` 用 `fdata::encode` 产出 v4 blob，`metadata` 只留
  `generated-by`/`referer`，后端固定 `db`；媒体与缩略图冲突显式
  `ON CONFLICT DO NOTHING`；重复文件 id 映射成
  `object-not-found`/`file already exists`。与参考实现一致，不写
  `file_profile_rel`。
- `MediaRowPlan` 增 `is_local`，导入固定为 true。
- 测试：pg 单测 3 条（v4 blob 回读、metadata、媒体行）通过；
  新增 live 1 条 `#[ignore]`，覆盖文件/数据/媒体行与项目 touch。
  `cargo check -p pg --offline --locked` 通过。
- 已知偏差：`file_data` 后端固定 `db`；migrations 未入计划；
  overwrite 分支未接。
- 提交：本批提交（见 `git log -1`）。

---

### 7.262 本轮（2026-12-01，第二百六十一批：backend-rust M164 导入写计划）

- 目标：把预检、组装、行计划与 id 映射收成一份导入写计划，
  供事务逐条执行。
- 实现：`crates/binfile::write` 提供 `ImportWritePlan`/
  `FileWritePlan` 与 `plan_write`。按 archive 顺序组装，`file_ids`
  给出目标文件 id，tokens-source 随之重映射；media 与 thumbnail 行
  改用目标文件 id（`media_rows`/`thumbnail_rows` 增 `file_id` 参数）；
  relations 只有两端都能映射时才保留；存储对象原样带出待上传。
- 测试：4 条（目标 id 与行、relations 丢弃、缺文件 id 报错、
  行使用重映射文件 id）；binfile 95 passed；workspace 1418 passed
  + 81 ignored；fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：上传顺序与事务边界由适配层执行；未做 fdata 编码、
  objects-map/pointer-map 变换与迁移。
- 提交：本批提交（见 `git log -1`）。

---

### 7.261 本轮（2026-12-01，第二百六十批：backend-rust M163 导入文件落库计划）

- 目标：把组装好的导入文件定稿成 `file` 行与 `file_data` 负载，
  交给导入事务。
- 实现：`crates/binfile::stored` 提供 `StoredFile` 与 `stored_file`。
  文件名取 manifest 条目；revn/vern/version/features/is-shared/
  has-media-trimmed 取文件文档；created-at/modified-at 一律用导入
  时间戳，非 overwrite 时 `ignore-sync-until` 为时间戳加 5 秒；
  metadata 取 manifest 的 generated-by/referer。`file.data` 去掉
  顶层 nil，注入新文件 id、解码后的 options 与重映射的
  tokens-source。`FileDoc` 增 is-shared/has-media-trimmed/migrations
  解析。
- 测试：3 条（行字段与时间戳、overwrite 跳过同步窗、data 去 nil
  与 id/options/tokens-source），document 2 条补断言；binfile 91
  passed；workspace 1414 passed + 81 ignored；fmt 与 clippy
  （all targets，`-D warnings`）通过。
- 已知偏差：migrations 未入计划；features 与运行时的并集留给命令
  层；objects-map/pointer-map 变换与 fdata 编码未接。
- 提交：本批提交（见 `git log -1`）。

---

### 7.260 本轮（2026-12-01，第二百五十九批：backend-rust M162 文件数据值组装）

- 目标：把 `ImportedFile` 组装成 `v3.clj/read-file-data` 的
  `file.data` transit 值，供后续写库。
- 实现：`crates/binfile::assemble::file_data` 产出八个键：`pages`
  （按 index 的向量）、`pages-index`（同一批页面映射）、
  `colors`/`typographies`/`components`（uuid 键映射，空则 nil）、
  `tokens-lib`/`tokens-status`/`plugin-data`（可选，缺省 nil）。
  页面带 id/name/字段/objects；图形带 id/type/page-id 与字段。
  `typed` 增 plugin-data 转换（外层关键字、内层字符串键），
  对象键是 UUID 时还原 uuid。
- 测试：6 条（file.data 键序与页面、分类与组件 uuid 键、tokens 与
  plugin-data、真实归档 fixture 端到端）；binfile 88 passed；
  workspace 1411 passed + 81 ignored；fmt 与 clippy（all targets，
  `-D warnings`）通过。
- 已知偏差：tokens-lib 暂存 DTCG JSON，不是
  `penpot/tokens-lib/v1.4` 标记值；tokens-status 的名字→id 未解；
  未做 schema 校验。
- 提交：本批提交（见 `git log -1`）。

---

### 7.259 本轮（2026-12-01，第二百五十八批：backend-rust M161 归档 JSON 回转 transit）

- 目标：把导入读到的 JSON 文档转回 `file.data` 存的 transit 值，
  补 malli JSON transformer 的逆变换。
- 实现：`crates/binfile::typed` 提供 `value_from_json` 与
  `svg_attrs_from_json`。对象键转 kebab-case 关键字，`svg-attrs`
  内保持 camelCase；`KEYWORD_VALUE_KEYS` 列的枚举字符串转关键字；
  `*-at` 的 RFC 3339 转 instant，UUID 形状的字符串转 uuid；
  `touched` 数组转关键字集合；数组转向量、对象转映射。
- 测试：4 条（真实导出图形样本、instant、touched、标量与枚举）；
  `cargo test -p binfile` 82 passed；workspace 1405 passed + 81
  ignored；fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：枚举键表按 schema 列举，未接 malli 校验；UUID 形状的
  普通字符串无法与 uuid 区分；集合只还原 `touched`。
- 提交：本批提交（见 `git log -1`）。

---

### 7.258 本轮（2026-12-01，第二百五十七批：backend-rust M160 媒体与缩略图行计划）

- 目标：把 `v3.clj/import-file` 的媒体行与对象缩略图行算成可执行计划，
  存储 id 全部换成上传结果。
- 实现：`crates/binfile::rows` 提供 `MediaRowPlan`/`ThumbnailRowPlan`、
  `media_rows` 与 `thumbnail_rows`。媒体文档现在带 `name`/`width`/
  `height`/`mtype` 与可选 `created-at`（缺省导入时间戳），行内 id、
  media-id 与 thumbnail-id 走 `object_remap` 的结果；缩略图 `object-id`
  按 `<file>/<page>/<frame>/<tag>` 拼。
- 测试：4 条（媒体行与时间默认、去重后的 id 映射、缩略图 object-id、
  引用缺映射报错）；`cargo test -p binfile` 78 passed；fmt 与 clippy
  （all targets，`-D warnings`）通过。
- 已知偏差：只出计划，不写库；媒体行的 `is-local` 由插入层补；
  `file-tagged-object-thumbnail` 的冲突策略未接。
- 提交：本批提交（见 `git log -1`）。

---

### 7.257 本轮（2026-12-01，第二百五十六批：backend-rust M159 导入对象校验与 id 映射）

- 目标：补齐 `v3.clj/import-storage-objects` 写库前的两道关：hash 校验与
  存储对象 id 映射，为媒体与缩略图行提供最终 id。
- 实现：`StorageObjectPlan` 增 `hash`；`read_object` 读 metadata 的 `hash`，
  按 `impl/calculate-hash` 口径算 `blake2b:<hex>` 比对，不一致回
  `ObjectHashMismatch`。新增 `object_remap`，要求 `ImportPlan` 里每个对象
  都能在上传结果里找到，缺失回 `MissingStoredObject`。
- 测试：2 条（声明 hash 命中与不命中、映射齐全与缺失）；
  `cargo test -p binfile` 74 passed；fmt 与 clippy（all targets，
  `-D warnings`）通过。
- 已知偏差：上传本身（去重、pending→valid）仍由 storage 层执行，本批只
  定映射契约；元数据缺 hash 时不计算比对，与 Clojure 一致。
- 提交：本批提交（见 `git log -1`）。

---

### 7.256 本轮（2026-12-01，第二百五十五批：backend-rust M158 文件数据组装）

- 目标：把导入预检带出的文档拼成 `v3.clj/read-file-data` 的中间结果，
  为写入 `file_data` 与导入事务做准备。
- 实现：`crates/binfile::assemble` 提供 `ImportedFile`/`ImportedPage` 与
  `assemble_file`/`assemble_import`。页面按 `index` 排序后剥离 `index`，
  形状按 `(file, page)` 归入页面 `objects`，文档 id 与归档路径不一致时
  跳过，和 `read-file-pages`/`read-file-shapes` 一致。
- 文档：颜色、字体排版、组件按路径 id 过滤后放进以 id 为键的映射；组件
  内嵌的 `objects` 逐个跑图形清理；tokens、tokens-status 与 plugin-data
  作为可选 JSON 保留，键统一成 kebab-case。
- 测试：4 条（页面排序与形状挂载、集合与可选文档、路径不一致跳过、
  缺条目与坏 JSON）；`cargo test -p binfile` 72 passed；fmt 与 clippy
  （all targets，`-D warnings`）通过。
- 已知偏差：`tokens-status` 的 `names->ids` 未做；`fix-root-shape` 的
  `setup-shape` 未做；没有 malli schema 校验与 `check-file`。
- 提交：本批提交（见 `git log -1`）。

---

### 7.255 本轮（2026-12-01，第二百五十四批：backend-rust M157 图形文档解码）

- 目标：给 `files/<file>/pages/<page>/<shape>.json` 一个类型化入口，并把
  `cleaner.clj` 中不依赖完整 shape schema 的清理规则固定下来。
- 实现：`crates/binfile::shape::ShapeDoc` 解 `id`、`type`、`pageId`，
  其余字段放进 `fields`；`json::kebabize` 按 `json/read-kebab-key` 口径
  把嵌套键改成 kebab-case，`svg-attrs` 内部保留 camelCase，等价于
  Clojure 的 `fix-svg-attrs`。
- 清理：`bool-content` 覆盖为 `content`；阴影颜色的旧 `id`/`file-id` 挪到
  `ref-id`/`ref-file`，只留 schema 认识的键；非 UUID 的阴影颜色 `id`
  删除；`layout-flex-dir` 的 `reverse-row`/`reverse-column` 改成
  `row-reverse`/`column-reverse`。
- 测试：7 条（身份与字段保留、bool content、阴影引用迁移、非法阴影 id、
  旧 flex 方向、svg attrs 大小写、缺字段）；`cargo test -p binfile`
  68 passed；fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：`fix-root-shape` 的 `setup-shape` 重算未做，根对象
  `selrect`/`points` 维持原值；`svg-attrs` 未做 `attrs->props` 的过滤与
  style 解析；malli schema 校验未做。
- 提交：本批提交（见 `git log -1`）。

---

### 7.254 本轮（2026-12-01，第二百五十三批：backend-rust M156 页面文档解码）

- 目标：给 `files/<id>/pages/<page>.json` 一个类型化入口，并把
  `v3.clj/read-file-pages` 的字段处理固定下来。
- 实现：`crates/binfile::document::PageDoc` 解 `id`、`name`、`index`，
  其余字段放进 `fields`；按 Clojure 口径去掉 `id`/`name`/`index`、
  `objects` 与 `options`。`index` 缺省 0，供导入侧排序。
- 形状：页面对象仍由独立图形文档提供，`PageDoc` 不合并 `objects`；
  合并与排序由导入器在下一批完成。
- 测试：2 条（页面字段保留与四个键剥离、index 缺省）；
  `cargo test -p binfile` 59 passed；fmt 与 clippy（all targets，
  `-D warnings`）通过。
- 已知偏差：`fields` 仍是 camelCase JSON，未做 schema 类型还原；
  图形文档未解。
- 提交：本批提交（见 `git log -1`）。

---

### 7.253 本轮（2026-12-01，第二百五十二批：backend-rust M155 文件文档解码）

- 目标：给 `files/<id>.json` 一个类型化入口，后续导入器不用再从
  `serde_json::Value` 里手取值。
- 实现：`crates/binfile::document::FileDoc` 解 `id`、`name`、`revn`、
  `createdAt`、`modifiedAt`、`vern`、`version`、`features`、`options`
  与 `tokensSource`；camelCase 与 kebab-case 都收，未知键忽略。
- 默认：`revn` 缺省 1，`created-at`/`modified-at` 缺省导入时间戳，
  `version` 与 `tokens-source` 的 null 视为缺省，与
  `v3.clj/read-file` 的 `d/nilv` 对齐。
- 时间：导出把 instant 写成 RFC 3339 字符串，解码接受 RFC 3339 与整数
  毫秒两种形态；损坏时间与非法 UUID 各有独立错误。
- 测试：5 条（完整文档、时间戳默认、camelCase 与 null、缺字段/类型错、
  非法 UUID 与坏 JSON）；`cargo test -p binfile` 57 passed；fmt 与
  clippy（all targets，`-D warnings`）通过。
- 已知偏差：`options` 保留原始 JSON；`vern` 超出 i32 时钳到 `i32::MAX`；
  页面与图形文档仍留给下一批。
- 提交：本批提交（见 `git log -1`）。

---

### 7.252 本轮（2026-12-01，第二百五十一批：backend-rust M154 导入预检）

- 目标：导入侧第四步。在写库前把 manifest、文件文档、媒体、缩略图与
  存储对象核对一遍，形成 `ImportPlan`。
- 文件：每个 manifest file 必须有 `files/<id>.json`；计划同时带出该
  文件的页面、颜色、组件、字体排版、tokens、tokens-status 与
  plugin-data 路径。
- 媒体与缩略图：解析 `files/<id>/media/<id>.json` 的
  `id`/`mediaId`/`thumbnailId`，与索引路径不一致就跳过（对齐 Clojure
  的静默跳过）；缩略图文档校验 page/frame/tag 与路径一致后带出
  `mediaId`。
- 存储对象：媒体与缩略图引用的 id 去重排序后逐个要求
  `objects/<id>.json`，按 `contentType` 用 `mtype_extension` 拼出
  `objects/<id><ext>`，缺失即报错；metadata 的 `size` 必须等于二进制
  长度，`id` 必须与路径一致。
- 测试：7 条（完整计划、对象去重、缺 manifest/文件文档、缺对象
  metadata/二进制、大小不符、路径与文档不一致时跳过、坏 JSON）；
  `cargo test -p binfile` 52 passed；fmt 与 clippy（all targets，
  `-D warnings`）通过。
- 已知偏差：features 未对编译期支持表；对象 hash 未验；除媒体/缩略图
  必需字段外不做完整 schema 解码，留给导入器。
- 提交：本批提交（见 `git log -1`）。

---

### 7.251 本轮（2026-12-01，第二百五十批：backend-rust M153 manifest 解码）

- 目标：导入侧第三步。`import-files` 先读 `manifest.json` 并校验
  `type`/`version`，本批把这个入口补齐。
- 实现：`crates/binfile::manifest` 解码 `version`、`type`、`referer`、
  `generatedBy`、`files`（id/name/features）、`relations` 二元组与
  `externalLibraries`（id/name/slug/usedBy）。同时接受 camelCase 与
  kebab-case 键；未知键保留不报错（Clojure schema 非 closed）。
- 校验：`validate_for_import` 只放行 `penpot/export-files` 与 version 1；
  缺少字段、类型不符、非法 UUID、关系不是二元组各有独立错误。
- 测试：7 条（完整导出形态、kebab-case、缺 files、features 类型错、
  非法 id 与关系、kind/version 校验、坏 JSON）；`cargo test -p binfile`
  45 passed；fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：features 只按字符串收集，尚未对编译期 feature 表做差集；
  重复 file id 不报错（与 Clojure 一致）。
- 提交：本批提交（见 `git log -1`）。

---

### 7.250 本轮（2026-12-01，第二百四十九批：backend-rust M152 归档索引）

- 目标：导入侧第二步。把 M151 读出的条目按 `app.binfile.v3/index-entry-name`
  的规则一次分类，让导入器按文件与页面取文档，不再反复扫全包。
- 规则：`objects/<id>.json`；`files/<file>/tokens.json` 与
  `tokens-status.json`；`files/<file>/thumbnails/<tag>/<page>/<frame>.json`；
  `files/<file>/pages/<page>.json` 与
  `files/<file>/pages/<page>/<shape>.json`；
  `files/<file>/<media|colors|components|typographies>/<id>.json`。
  后缀按字面 `.json` 匹配，未知路径忽略。
- 类型：`ArchiveIndex` 的 file/page 键用 `Uuid`，集合用 `BTreeMap` 保证
  顺序；同一文件重复的 tokens 文档保留在向量里，与 Clojure 的
  `conj-vec` 一致。
- 边界：`files/<id>.json`、`plugin-data.json` 与 `objects/<id><ext>`
  二进制不进索引，和 JVM 的索引范围一致；非法 UUID 段直接忽略
  （Clojure 会落到 nil 键，同样不可用）。
- 测试：5 条（十种已知路径、重复文档、未知路径与前缀陷阱、非法 UUID、
  `index_archive` 读 map 键）；`cargo test -p binfile` 38 passed；
  fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：路径段大小写不归一；索引只存路径，不复制内容；导入器未接。
- 提交：本批提交（见 `git log -1`）。

---

### 7.249 本轮（2026-12-01，第二百四十八批：backend-rust M151 ZIP 读取器）

- 目标：导入侧第一步。JVM 导出的 v3 归档由
  `java.util.zip.ZipOutputStream` 写成 deflate，而现有 RPC 写包器只会
  stored；导入需要一个能读真实产物的读取器。
- 实现：`crates/binfile::archive` 直接解析 EOCD、central directory 与
  local header。支持 stored 与 deflate；逐条校验 CRC-32、解压后大小与
  local/central 名称一致；拒绝 ZIP64、加密条目与未知压缩方法。
- 路径安全：名称必须是 UTF-8，拒绝空名、绝对路径、盘符、反斜杠、NUL、
  空段与 `.`/`..` 段；重复条目按名报错。
- 限额：默认沿用 `app.binfile.common` 的 100MiB/单条二进制、
  20MiB/单条 JSON、200MiB/JSON 累计、500,000 条；`ArchiveLimits`
  可逐项覆盖。deflate 用 `take(limit + 1)` 边解压边截断，声明大小只作
  预检，实际字节仍是权威判据。
- 输出：`BTreeMap<String, Vec<u8>>`，名称保留归档形式，顺序稳定。
- 测试：12 条新单测（stored/deflate、CRC、重复名、四种穿越、
  非 UTF-8、条目数、单条文本/二进制、累计文本、未知压缩、坏 central、
  截断）；`cargo test -p binfile` 33 passed；fmt 与 clippy
  （all targets，`-D warnings`）通过。
- 已知偏差：ZIP64 未实现；显式目录条目（以 `/` 结尾）会被拒绝；
  整包读入内存；v3 索引与导入器尚未接。
- 提交：本批提交（见 `git log -1`）。

---

### 7.248 本轮（2026-12-01，第二百四十七批：backend-rust M150 库导出模式）

- 目标：支持 `include-libraries` 与 `link-later`，只剩
  `merge-libraries`。
- include-libraries：`bfc/get-libraries` 递归展开多文件；每个文件各自
  产出页面、图形、媒体与缩略图；manifest 的 `files` 带全部文件，
  `relations` 由每个文件的有效直接库边组成，只保留导出集合内的边。
- link-later：只导出请求文件，manifest 的 `externalLibraries` 列出直接
  库的 id/name/slug 与 `usedBy`；slug 按 `bfc/slugify-name` 规则
  （小写、非字母数字串变 `-`、去首尾），空 slug 丢弃。
- 权限：仍只校验请求文件的读权限，库文件按既有链接关系读取。
- 类型：`type` 与 legacy 布尔映射不变；`merge-libraries` 及
  `embed-assets=true` 回 `restriction/export-type-not-implemented`。
- 接线：`FileBinfileSource` 增 `Arc<dyn LibraryStore>`；
  `BinfileSource` 增 `libraries`/`direct_libraries`；server 在
  `LibraryCommands` 之后复用同一 store。
- 测试：binfile 21 条（新增 slug 用例）；rpc binfile 7 条（多文件关系、
  link-later 外部库）；workspace 1344 passed + 81 ignored；fmt 与
  clippy 通过。
- 已知偏差：`merge-libraries`（embed-assets）未做；DTCG tokens 与
  `tokens-status` 仍未接；间接库边不写进 relations。
- 提交：本批提交（见 `git log -1`）。

---

### 7.247 本轮（2026-12-01，第二百四十六批：backend-rust M149 binfile 媒体与对象）

- 目标：补齐 `export-binfile` 的媒体行、缩略图与存储对象原始字节。
- 媒体：`collect-used-media` 得到的 id 经 `file-media-objects` 取行，
  写 `files/<id>/media/<media-id>.json`；字段按 `ctf/schema:media`
  转 camelCase，去 `file-id`，保留 `deleted-at`/`thumbnail-id`/
  `is-local`。
- 缩略图：`file-tagged-object-thumbnail` 的有效行按
  `<file>/<page>/<frame>/<tag>` 解析，写
  `files/<id>/thumbnails/<tag>/<page>/<frame>.json`。
- 对象：媒体与缩略图的 storage id 去重排序后逐个读元数据与字节，写
  `objects/<id>.json`（id、size、contentType、bucket、可选 hash）与
  `objects/<id><ext>`；扩展名按 `cmedia/mtype->extension` 表映射，
  未知类型回退空后缀。缺对象回 `internal/binfile-storage-object`。
- 接线：`BinfileSource` 增 `media`/`thumbnails` 读；`BinfileStorage`
  增 `read_object`，server 用 `Storage` 的 metadata 与 data 实现。
- 测试：binfile 5 条新单测（媒体行、删除时刻、缩略图、对象、扩展名）；
  rpc binfile 5 条（新增媒体/缩略图/对象导出与缺对象 500）；
  workspace 1341 passed + 81 ignored；fmt 与 clippy 通过。
- 已知偏差：DTCG tokens 与 `tokens-status`、三种库模式仍未做；
  缩略图对象 id 的 file 段未校验与请求一致。
- 提交：本批提交（见 `git log -1`）。

---

### 7.246 本轮（2026-12-01，第二百四十五批：backend-rust M148 export-binfile 命令）

- 目标：把 M147 的布局接进 RPC 注册表与 server 存储层。
- 命令：`export-binfile` 参数 `file-id`，可选 `type`、
  `include-libraries` 与 `embed-assets`；`type` 优先，旧布尔分别映射到
  `include-libraries` 与 `merge-libraries`，缺省 `detach-libraries`。
- 流程：先验登录与读权限（无权限回 `object-not-found`），再 realize
  文件数据，按 v3 布局生成条目与 `manifest.json`，用 stored ZIP 写入
  `tempfile` 桶（`application/zip`、不去重、touch 一小时后），最后回
  SSE `end` 帧，值为 `{public-uri}/assets/by-id/<id>`。
- 边界：当前只放行 `detach-libraries`；其它类型回
  `restriction/export-type-not-implemented`；文件引用媒体时回
  `restriction/media-export-not-implemented`，等下一批补原始对象。
- 接线：`rpc` 依赖 `binfile`；server 给 `StorageFileBlobs` 实现
  `BinfileStorage`，并在 `SnapshotCommands` 取走 blob store 之前注册
  命令；`public-uri` 去尾部斜杠后拼接。
- 测试：`rpc/tests/binfile.rs` 4 条（成功 SSE 与 ZIP、无读权限 404、
  两种库类型拒绝、媒体拒绝）；rpc + binfile 790 passed；workspace
  1335 passed + 81 ignored；fmt 与 clippy（all targets，`-D warnings`）
  通过。
- 已知偏差：媒体、缩略图、`objects/`、`tokens-status`、DTCG tokens 与
  三种库模式未做；tokens-lib 仍按原样写。
- 提交：本批提交（见 `git log -1`）。

---

### 7.245 本轮（2026-12-01，第二百四十四批：backend-rust M147 binfile 导出布局）

- 目标：给 `crates/binfile` 加 `layout`，产出 v3 归档的 JSON 条目与
  `manifest.json`。
- 路径：`files/<id>.json`；`files/<id>/pages/<page>.json` 去掉 `objects`
  并补 `index`；`files/<id>/pages/<page>/<shape>.json` 补 `page-id`；
  另有 `components/`、`colors/`（去 `file-id`、空 `path` 删除）、
  `typographies/` 与 `tokens.json`。
- detach：按 `ctf/detach-external-references` 去掉指向别的文件的
  fill/stroke 颜色引用、组件引用与文本节点引用；导出时同时删
  `:libraries`。
- manifest：`type`/`version`/`generatedBy`/`referer`/`files`/`relations`，
  有外部库时再带 `externalLibraries`。
- 测试：6 条布局用例（路径与内容、颜色清理、detach 外部与同文件引用、
  manifest、空 tokens）；`cargo test -p binfile` 15 passed；clippy 干净。
- 已知偏差：媒体二进制、对象存储、缩略图与 `tokens-status` 仍留待上层；
  `tokens-lib` 暂按原样写，DTCG 导出未移植。
- 提交：本批提交（见 `git log -1`）。

---

### 7.244 本轮（2026-12-01，第二百四十三批：backend-rust M146 binfile JSON 编码器）

- 目标：新增 `crates/binfile`，为 `export-binfile` 提供 transit→JSON 的
  文档编码。
- 规则：关键字键转 lowerCamelCase（`page-id`→`pageId`），字符串键保持
  原样；关键字与符号值去掉标记；UUID 与 instant 转字符串；集合与向量转
  数组；二进制转 base64；`PathData` 转段数组（`{command,x,y,…}`）。
- 边界：非有限浮点、未知 tag 与非标量键直接报错，避免静默写出错误数据。
- 测试：9 条（camel 键、关键字值、UUID/instant、嵌套 map、字符串键、
  集合、非法值、路径段、二进制）；`cargo test -p binfile` 全过，clippy
  干净。
- 已知偏差：BigDecimal 走 JSON 数字，可能丢尾随零；未与真实
  `export-binfile` 产物逐字节比对。
- 提交：本批提交（见 `git log -1`）。

---

### 7.243 本轮（2026-12-01，第二百四十二批：backend-rust M145 LDAP 登录命令）

- 目标：把 `login-with-ldap` 接进 RPC 注册表，并补齐 `ldap-*` 配置解码。
- 配置：11 个 `ldap-*` 键从待接入表提升为已知键；`ldap-ssl`/
  `ldap-starttls` 默认 false，查询与三个属性名取 `app.auth.ldap` 的
  默认值；`ldap-port` 无默认，缺省时 provider 不启用，与
  `try-connectivity` 的必填判断一致。
- 命令：公开命令，参数 `email`、`password` 与可选
  `invitation-token`。provider 只在 `login-with-ldap` flag 打开且
  host 与 bind 凭证齐全时建立，否则回 `restriction/ldap-not-initialized`。
- 流程：先按输入邮箱查 profile 做锁定门；目录拒绝时记录失败，阈值
  命中回 `rate-limit/account-locked`；目录应答缺属性回
  `restriction/wrong-ldap-response`。认证通过后按目录邮箱查 profile，
  缺行走注册事务建 `auth-backend = ldap`、已激活、密码占位 `!` 的资料
  （默认团队与 `Drafts` 同事务写入），props 与 `create-profile` 默认值
  一致；随后清锁定计数并复用密码登录的 session/cookie 应答。
- 测试：`ldap_login` 6 条（既有资料、首登建号、密码被拒、provider
  未配置、目录邮箱决定身份、默认 props）；workspace 1316 passed + 81
  ignored；fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：属性 option、分页、referral、SASL 未做；
  `wrong-ldap-response` 不带 `::sm/explain`；邀请 token 按密码登录现有
  实现原样回传，不重新签发。
- 提交：本批提交（见 `git log -1`）。

---

### 7.242 本轮（2026-12-01，第二百四十一批：backend-rust M144 LDAP 客户端）

- 目标：新增 `crates/ldap`，为 `login-with-ldap` 打底。
- 连接：明文、LDAPS（内置 TLS）与 `StartTLS` 三条路径，证书走系统
  trust store；每次请求 10 秒超时，单条消息上限 1 MiB。
- 协议：自写最小 BER 编解码，覆盖 bind、search、extended
  （StartTLS）与 search 结果；先以服务账号 bind，再按邮箱检索
  （sizeLimit 1），最后以条目 DN 与用户密码 bind。
- 过滤：支持 RFC 4515 子集 `&`、`|`、`!`、`attr=value`、`attr=*`，
  值按 RFC 4515 转义后再代入 `ldap-user-query`。
- 测试：4 条（检索并绑定成功、密码被拒回 None、过滤转义与畸形
  输入、端口不可达）；crate 测试全过，clippy 干净。
- 已知偏差：RPC 命令与自动建号未接（下一批）；属性 option、
  分页、referral 与 SASL 未做。
- 提交：本批提交（见 `git log -1`）。

---

### 7.241 本轮（2026-12-01，第二百四十批：backend-rust M143 字体变体创建）

- 目标：补 `create-font-variant`。
- 行为：需团队编辑权限；`font-id` 已有别队变体时回
  `object-not-found`。校验 `font-family`、`font-weight`
  （100–950 的十档）与 `font-style`（normal/italic），`uploads` 为
  `{mtype: session-id}` 映射。
- 上传：逐个复用 chunked-upload 的会话列表与对象读取，mtype 限
  `font/otf`、`font/ttf`、`font/woff`、`font/woff2`，默认上限
  30 MiB；超过回 `font-max-file-size-reached`。
- 存储：每个字体文件写入 `team-font-variant` 桶（去重），再插入
  `team_font_variant` 行并回整行。
- 测试：rpc fonts 21 条（新增组装、越权/错参数、超限/缺块）；
  workspace 1306 passed + 81 ignored；fmt 与 clippy（all targets，
  `-D warnings`）通过。RPC 清单 184/189。
- 已知偏差：媒体服务的缺格式转换未移植（只存客户端上传的格式）；
  字体变体配额、审计与 webhook 未接；`font-max-file-size` 仍走
  默认值。
- 提交：本批提交（见 `git log -1`）。

---

### 7.240 本轮（2026-12-01，第二百三十九批：backend-rust M142 团队访问请求）

- 目标：补 `create-team-access-request`。
- 行为：公开但需会话；`team-id` 与 `file-id` 至少给一个。请求人
  muted 回 `member-is-muted`；owner 邮箱有 bounce 或 complaint 回
  `email-has-permanent-bounces` / `email-has-complaints`；团队已有
  未过期请求回 `request-already-sent`。
- 模板：按 file/default/viewer 选
  `request-team-access`、`request-file-access`、
  `request-file-access-yourpenpot`、
  `request-file-access-yourpenpot-view` 四类，新增 `urlescape`
  过滤器。
- 写库：请求行与邮件任务在同一事务写入；请求有效 24 小时，自动加入
  有效 7 天；回 `{request: {id, team-id, requester-id, valid-until,
  auto-join-until}}`。
- PG：`PgInvitationStore` 实现 `TeamAccessStore`，含团队、文件所属
  团队、owner、文件首页、邮箱报告计数、现有请求与 upsert。
- 测试：rpc invitations 27 条、mailer 63 条；workspace 1303 passed
  + 81 ignored；fmt 与 clippy（all targets，`-D warnings`）通过。
  RPC 清单 183/189。
- 已知偏差：webhook 与审计未接；未跑真实 PG。
- 提交：本批提交（见 `git log -1`）。

---

### 7.239 本轮（2026-12-01，第二百三十八批：backend-rust M141 临时文件上传）

- 目标：补 `upload-tempfile`。
- 行为：管理端命令，需会话；`content` 为上传映射，类型必须在
  `cm/tempfile-types`（五种图片加 PDF、ZIP），否则回
  `media-type-not-allowed`。通过后写入 `tempfile` 桶，`touched-at`
  为当前时间加 10 分钟，`deduplicate? false`，元数据带上传者；回
  `{id, uri}`，`uri` 为 `public-uri` 拼 `/assets/by-id/<id>`。
- 存储：新增 `TempfileStore`，server 用 `StorageFileBlobs` 实现，按给定
  content-type 与 touched-at 写入并计算对象哈希。
- 测试：rpc management 30 条（写入与 TTL、类型拒绝、缺会话）；workspace
  1295 passed + 81 ignored；fmt 与 clippy（all targets，`-D warnings`）
  通过。RPC 清单 182/189。
- 已知偏差：未接 webhook 与审计；未跑真实 PG/S3。
- 提交：本批提交（见 `git log -1`）。

---

### 7.238 本轮（2026-12-01，第二百三十七批：backend-rust M140 批量建号）

- 目标：补 `bulk-create-profiles`。
- 行为：公开命令；`password` 须非空且不超 500 个 UTF-16 单位，
  `emails` 为地址向量。`admin-console-bulk-create-profiles` 未开启时回
  400 `bulk-create-profiles-not-allowed`。开启后按请求顺序处理：地址过
  `clean_email`（去空白、转小写、去 `mailto:` 与尖括号），已有 profile
  的记入 `skipped`，其余写入已激活账号并记入 `created`。同一批里的重复
  地址会被后面那条看到，从而进入 `skipped`。
- 建号：密码只派生一次，所有新账号共用同一哈希；`fullname` 取 `@` 前
  的本地部分；props 为 `{:onboarding-viewed true}` 再合并
  `create-profile` 的默认值（`viewed-tutorial?`、`viewed-walkthrough?`、
  `nudge`、`v2-info-shown`、`release-notes-viewed`）；不写验证邮件，
  直接置为 active。
- 存储：新增窄接口 `NitrateBulkCreateStore`，由 `PgRegistrationStore`
  复用注册事务实现（无邀请、无邮件）；server 按
  `admin-console-bulk-create-profiles` 旗标接线。
- 测试：rpc nitrate 118 条（清洗与去重、旗标关闭、空密码）；workspace
  1292 passed + 81 ignored；fmt 与 clippy（all targets，`-D warnings`）
  通过。RPC 清单 181/189。
- 已知偏差：逐账号独立事务，Clojure 是整个循环共用一个事务；未跑真实
  PG；`release-notes-viewed` 沿用注册流程的 `0.0`。
- 提交：本批提交（见 `git log -1`）。

---

### 7.237 本轮（2026-12-01，第二百三十六批：backend-rust M139 组织 SSO 变更通知）

- 目标：补 `notify-organization-sso-change`。
- 行为：公开命令；`organization-id` 必填 uuid，`updated-props` 与
  `announce-activation` 必填布尔。`updated-props` 为 true 时先清掉该组织
  的 SSO 会话（`~:sso` 与 `~u<uuid>` 两种 props 键）；无论哪种取值都向
  组织主题发布 `{:type :organization-change-sso :organization-id ...}`
  并回 204。
- 激活邮件：`announce-activation` 为 true 时读 Nitrate 组织摘要与成员
  id，收集成员邮箱、组织邀请与摘要团队邀请的邮箱，按小写去重并保留首个
  原始写法；跳过 muted、bounce 或 complaint 超阈值的 profile，逐个排队
  `organization-setup-sso` 邮件。`mailer` 新增同模板的渲染函数。
- 存储：新增窄接口 `NitrateSsoChangeStore`（成员邮箱、报告计数、邮件
  入队），由 `PgTeamStore` 实现；`SsoSessionStore` 增
  `clear_organization_sso_sessions`。
- 测试：rpc nitrate 115 条（清会话并发布、未更新 props 保留会话、成员与
  邀请去重加报告过滤）；mailer 60 条；workspace 1289 passed + 81
  ignored；fmt 与 clippy（all targets，`-D warnings`）通过。RPC 清单
  180/189。
- 已知偏差：未跑真实 Redis/PG/SMTP；逐封邮件独立事务，Clojure 是整个
  收件人流水线共用一个事务。
- 提交：本批提交（见 `git log -1`）。

---

### 7.236 本轮（2026-12-01，第二百三十五批：backend-rust M138 组织 SSO 配置检查）

- 目标：补 `check-organization-sso`。
- 行为：公开命令；`organization-id` 必填，`active`/`provider`/
  `client-id`/`client-secret`/`issuer` 可选。先要求非空 issuer 通过
  http(s)、host 与 IP literal 黑名单，再做 OIDC 发现，读取
  authorization/token endpoint，用固定 `penpot-sso-config-probe`
  auth code POST token endpoint。只有 JSON `error = invalid_grant`
  才回 `{valid true}`；发现、传输、凭据或解析失败的其余情况都回
  `false`。
- HTTP：`OidcDiscovery` 增 `validate_organization_sso`；
  `HttpOidcDiscovery` 抽出 `discover` 同时读取两个 endpoint；
  `UnavailableOidc` 固定回 false。
- 测试：rpc nitrate 112 条（有效配置、IP 阻断、缺 issuer 三条）；
  nitrate lib 增 3 条（invalid_grant、invalid_client、不完整配置）；
  workspace 1284 passed + 81 ignored；fmt 与 clippy（all targets，
  `-D warnings`）通过。RPC 清单 179/189。
- 已知偏差：域名解析后的完整 SSRF 检查交给 HTTP transport 执行；
  未跑真实 OIDC provider。
- 提交：本批提交（见 `git log -1`）。

---

### 7.235 本轮（2026-12-01，第二百三十四批：backend-rust M137 续费邮件）

- 目标：补 `send-renewal-email`。
- 行为：公开命令；`estimated-amount` 按 `$%.2f` 格式化，
  `user-name` 为 null 时取 `profile.fullname`，显式字符串（含 ""）
  只 trim 后使用；组织列表只取 `name`，全程渲染进
  `renewal-notice` 模板后写一条 `sendmail` 任务。
- 邮件：`mailer` 新增 `renewal-notice` 渲染；为此给最小模板引擎
  补 `{% for org in organizations %}` 的单块展开、`|empty?` 过滤器，
  并让 `{% if %}` 走同一表达式求值（带过滤器）。
- 存储：新增 `NitrateRenewalStore` 与 PG 实现（`profile.fullname`
  读、`sendmail` 任务事务写入），server 接 `PgTeamStore`。
- 测试：rpc nitrate 109 条（覆盖名与组织列表、姓名回退、空姓名
  三条）；mailer 新增 4 条；workspace 1278 passed + 81 ignored；
  fmt 与 clippy（all targets，`-D warnings`）通过。RPC 清单 178/189。
- 已知偏差：组织头像字段未参与渲染（模板只用 `name`）；审计未接；
  未跑真实 SMTP/PG。
- 提交：本批提交（见 `git log -1`）。

---

### 7.234 本轮（2026-12-01，第二百三十三批：backend-rust M136 组织移除成员）

- 目标：补 `remove-from-organization`（组织 owner 移除成员）。
- 行为：需会话；`profile-id`/`organization-id`/`organization-name`/
  `default-team-id` 四个参数。按 Nitrate 摘要团队与 `calculate_valid_teams`
  得到待删、待移交、待退出三组；移交组用新增
  `NitrateReassignStore::reassign_target`（管理员优先，其次最早加入的
  非 owner 成员）选接手人，选不到回 `validation/nobody-to-reassign-team`。
- 复用：把 `leave-organization` 的执行段抽成 `run_leave_plan`，两条命令
  共用删除、退出、默认团队前缀/删除、detach 与 Nitrate 移除调用；
  `remove-from-organization` 跳过成员侧校验，`user-who-delete-member`
  取 actor（`uuid/zero` 视为系统、传 null），`deleted-by-role` 为
  `organization-owner`。
- 通知：结束后向被移除 profile 主题发 `:user-organization-change`，
  带组织 id/名称与 `dashboard.user-no-longer-belong-organization`。
- 测试：rpc nitrate 106 条（完整计划与通知、无接手人、零 actor 三条）；
  workspace 1271 passed + 81 ignored；fmt 与 clippy（all targets，
  `-D warnings`）通过。RPC 清单 177/189。
- 已知偏差：PG 的 `sql:get-reassign-to` 只做编译与语句复述，未跑 live
  PG；审计事件未接；Nitrate 摘要缺失时沿用 Clojure 的 `not-valid-teams`
  口径（本命令不做 owner 校验）。
- 提交：本批提交（见 `git log -1`）。

---

### 7.233 本轮（2026-12-01，第二百三十二批：backend-rust M135 组织邀请）

- 目标：补 `invite-to-organization`（`create-organization-invitation`）。
- 行为：需会话；`email` 先清洗，`organization.id` 只用于查 Nitrate
  摘要。摘要 owner 不是调用者、Nitrate 未配置或摘要缺失都回
  `not-found/object-not-found`。品牌全部取摘要：`logo-id` 拼
  `assets/by-id` 并清空首字母，无 logo 才用 `avatar-bg-url`，
  `sso-active` 为 true 时邮件带 SSO 说明；请求里的
  `organization` 名称与链接不参与渲染。
- 写入：新增 `NitrateOrganizationInviteStore` 与 PG 实现，按
  `(org_id, email_to, team_id IS NULL)` upsert 邀请行，角色
  `editor`、有效期 100 年；`updated_at` 在 5 分钟内时不重复排队。
  邀请令牌 `iss=team-invitation`，带 `organization-id` /
  `organization-name`，`profile-id` 沿用行内原创建者；邮件任务与
  行同事务写入 `sendmail`，附 30 天 `profile-identity` 令牌。
- 邮件：`mailer` 新增 `invite-to-organization` 模板渲染，补
  `{% else %}` 支持，`organization.*` 字段按扁平键查值。
- 测试：rpc nitrate 103 条（权威品牌与写入、非 owner、未知组织、
  未登录四条）；mailer 新增 5 条；rpc 单测新增摘要品牌解析与
  `initials` 两条；pg `nitrate_live` 新增组织邀请 upsert 一条
  （`#[ignore]`）。workspace 1268 passed + 81 ignored；fmt 与
  clippy（all targets，`-D warnings`）通过。RPC 清单 176/189。
- 已知偏差：`email-verification` 关闭时“已有 profile 直接入组织”
  的捷径未接（与 M29 一致）；审计事件未接；邀请者静音未额外校验
  （Clojure 该命令也不校验）；未跑真实 Nitrate/PG/Redis。
- 提交：本批提交（见 `git log -1`）。

---

### 7.232 本轮（2026-12-01，第二百三十一批：backend-rust M134 用户组织删除通知）

- 目标：补 `notify-user-organizations-deletion`，复用 M133 的删除计划。
- 行为：需会话，`profile-id` 必须 uuid（命令用它查 Nitrate，不比对
  会话本人，与 Clojure 一致）；用新增的
  `NitrateClient::owned_organizations`
  （`api/users/<id>/owned-organizations`，
  `[:vector schema:organization-summary]`）取该用户拥有的组织，逐个跑
  `manage_deleted_organization_teams`；列表为空、Nitrate 未配置直接
  回 204。
- HTTP：把单条摘要解析抽成 `parse_organization_summary_value`，单条与
  数组入口共用；数组任一元素不合 schema 就整体回 `None`。
- 测试：rpc nitrate 99 条（新增跨两个组织的前缀与软删及两条通知、
  未登录 401、空列表 204 三条）+ lib 新增数组解析 1 条；workspace
  1258 passed + 80 ignored；fmt 与 clippy（all targets，`-D warnings`）
  通过。RPC 清单 175/189。
- 已知偏差：逐组织顺序执行（Clojure 也是 `doseq`）；未跑真实
  Nitrate/PG/Redis。
- 提交：本批提交（见 `git log -1`）。

---

### 7.231 本轮（2026-12-01，第二百三十批：backend-rust M133 组织删除通知）

- 目标：补 `notify-organization-deletion`，并把
  `manage-deleted-organization-teams` 抽成共享逻辑供下一批复用。
- 行为：公开命令，`organization-id` 必须 uuid；取 Nitrate 组织摘要，
  Nitrate 未配置、摘要不可用或团队为空时直接回 204，不通知。
- 计划：组织自有团队原样保留；`is-your-penpot` 团队按活跃文件数分
  两路：有文件的加 `[<净化后的组织名>] ` 前缀并清 `is_default`，
  没文件的按 `deletion-delay` 软删并入队 `delete-object`（允许默认
  团队，对应 Clojure 里不带默认团队判断的 UPDATE）。
- 通知：向组织主题发 `:organization-deleted`，带组织 id、组织名、
  全部团队 id 与被删团队 id。
- 公共件：`manage_deleted_organization_teams` 复用
  `NitrateTeamStore` 既有的 `team_file_counts`、
  `prefix_team_name_and_unset_default` 与 `delete_team`；前缀用文件里
  已有的 `sanitize_string`。
- 测试：rpc nitrate 96 条（新增带文件团队加前缀并净化组织名、空团队
  软删并通知、空摘要不通知三条）；workspace 1254 passed + 80 ignored；
  fmt 与 clippy（all targets，`-D warnings`）通过。RPC 清单 174/189。
- 已知偏差：Clojure 的批量 UPDATE 在一个事务里，Rust 逐团队发写；
  未跑 live PG 与真实 Redis。
- 提交：本批提交（见 `git log -1`）。

---

### 7.230 本轮（2026-12-01，第二百二十九批：backend-rust M132 团队组织变化通知）

- 目标：补 `app.rpc.management.nitrate/notify-team-change`。
- 行为：公开命令。参数 `id`（uuid）、`organization`（必须带非空
  `name`，`id` 可选但存在时必须是 uuid）、可选 `is-your-penpot`
  （布尔）。命令把 `select-keys` 后的团队（`id`、有值时
  `is-your-penpot`、原样的 `organization`）连同
  `:type :team-organization-change` 发到 `team-id` 主题；组织没有
  `id` 时 `notification` 为
  `dashboard.team-no-longer-belong-organization`，否则为 nil。回 204。
- 公共件：`NitrateCommands::with_notifier`；server 用
  `ws_runtime::BusNotifier` 接到与 WebSocket 同一条 bus，命令只在
  `admin-console` 打开时注册。
- 测试：rpc nitrate 93 条（新增带组织 id 的发布、缺 id 时带通知、
  空白组织名 400 三条）；workspace 1251 passed + 80 ignored；fmt 与
  clippy（all targets，`-D warnings`）通过。RPC 清单 173/189。
- 已知偏差：`is-your-penpot` 缺省时不补 `false`（与 `select-keys`
  一致）；未跑真实 Redis 的端到端投递。
- 提交：本批提交（见 `git log -1`）。

---

### 7.229 本轮（2026-12-01，第二百二十八批：backend-rust M131 组织团队明细）

- 目标：补 `app.rpc.management.nitrate/get-teams-detail`。
- 行为：需会话，`organization-id` 必须 uuid；先取 Nitrate 组织摘要的
  团队 id，空则直接回 `[]`（不查库）。否则按 `sql:get-teams-detail`
  查未删、非默认团队，回 `id`/`name`/`created-at`/
  `last-activity-at`/`owner-profile-id`/`owner-name`/`num-projects`/
  `num-files`/`num-members`；有照片 id 才补 `photo-url` 与
  `owner-photo-url`，与 Clojure 的 `cond-> assoc` 一致。
- SQL：最后活动时间是项目、文件、非 owner 成员关系与邀请
  `updated_at` 四路并集的最大值；`created_at` 与最后活动在 SQL 里
  转 epoch 毫秒，PG 侧不碰 chrono。排序沿用
  `last_activity_at DESC NULLS LAST`。
- 公共件：`TeamDetailRow` 与 `NitrateTeamDetailStore`，由
  `PgTeamStore` 实现；`NitrateCommands::with_team_details` 装配，
  server 注册；命令只在 `admin-console` 打开时出现。
- 测试：rpc nitrate 90 条（新增行映射与两种照片 URL、无团队回空且
  不查库、未登录 401 三条）；workspace 1248 passed + 80 ignored；
  fmt 与 clippy（all targets，`-D warnings`）通过。RPC 清单 172/189。
- 已知偏差：未跑 live PG；`is_your_penpot` 不在结果里（Clojure 也不选）。
- 提交：本批提交（见 `git log -1`）。

---

### 7.228 本轮（2026-12-01，第二百二十七批：backend-rust M130 组织 logo 上传）

- 目标：补 `app.rpc.management.nitrate/upload-organization-logo`。
- 行为：需会话。`content` 复用文件上传那张 upload 映射（`filename`、
  `size`、`mtype`、`path`），`mtype` 必须落在 `cm/image-types`
  五种内，否则 400 `media-type-not-allowed`；`organization-id`
  必填，`previous-id` 可选。
- 存储：有 `previous-id` 时先 `touch-object!` 刷新旧对象；随后按
  内容哈希、`organization` 桶、`content-type` 与 `organization-id`
  元数据 `put-object!`（`deduplicate? true`，不设 touched-at，与
  Clojure 一致），回 `{id}`。
- 公共件：新增 `OrganizationLogoStore`（`touch_object` 与
  `put_organization_logo`）；`StorageFileBlobs` 转
  `Storage::touch`/`Storage::put`，`ManagementCommands::with_logo_store`
  装配，server 与文件媒体共用同一 storage。
- 测试：rpc management 27 条（新增替换先 touch 再落库、非图片类型
  400、未登录 401 三条）；workspace 1245 passed + 80 ignored；fmt 与
  clippy（all targets，`-D warnings`）通过。RPC 清单 171/189。
- 已知偏差：不做图片解码与缩略图（Clojure 只校验 mtype），SVG 原样
  入库并可从公共 `/assets/by-id` 取；大小只受 HTTP body 上限约束。
- 提交：本批提交（见 `git log -1`）。

---

### 7.227 本轮（2026-12-01，第二百二十六批：backend-rust M129 管理端组织邀请）

- 目标：补 `get-organization-invitations`、
  `delete-organization-invitations` 与
  `delete-all-organization-invitations` 三条组织邀请命令。
- 范围：三条都先用 `noh/get-organization-team-ids`，从 Nitrate 组织摘要
  取团队 id；Nitrate 未配置时读回空集，与 `nitrate/call` 回 nil 一致。
- 列表：需会话，`organization-id` 必须是 uuid。`sql:get-organization-invitations`
  在组织行与摘要团队里筛 `valid_until >= now()`，按 `valid_until`、
  `created_at` 倒序对每个邮箱取一条，左连 `profile` 补 `name` 与
  `profile-id`；有 `photo_id` 才回 `photo-url`
  （`<public-uri>/assets/by-id/<id>`），回一条值列表。
- 删除：`delete-organization-invitations` 需会话，`email` 过
  `clean_email` 后按组织行或摘要团队删除；`delete-all-organization-invitations`
  公开，删组织与团队的全部邀请。两条都回 204。
- 公共件：新增 `NitrateInvitationStore` 与 `OrganizationInvitation`，
  `PgTeamStore` 用三条 SQL 实现。`created_at` 在 SQL 里转成 epoch
  毫秒（`sent_at_ms`），避免 PG 侧解码 chrono。
- 装配：`NitrateCommands::with_invitations`，server 复用 `PgTeamStore`；
  命令只在 `admin-console` 打开时注册。
- 测试：rpc nitrate 87 条（新增列表带 profile 与照片、无照片省略
  `photo-url` 且 `name` 为 nil、删除前清洗邮箱并带上摘要团队 id、
  公开 delete-all、列表与删除未登录回 401）；workspace 1242 passed +
  80 ignored；fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：未跑 live PG；`DISTINCT ON` 只按邮箱去重，跨组织共用的
  邮箱仍取最新一条。
- 提交：本批提交（见 `git log -1`）。

---

### 7.226 本轮（2026-12-01，第二百二十五批：backend-rust M128 管理端非成员邀请）

- 目标：补成对的 `exists-organization-team-invitations-for-non-members`
  与 `delete-organization-team-invitations-for-non-members`。
- 行为：都需会话，封闭参数 `team-ids`/`member-ids`（每个元素必须是
  uuid 的向量，否则 `params-validation` 400）。先用
  `sql:get-profile-emails-by-ids` 取成员邮箱，再用
  `email_to <> ALL(成员邮箱)` 判定/删除这些团队里发给非成员的邀请；
  `exists` 回 `{exists bool}`，删除回 204。
- 公共件：`ManagementStore` 增 `profile_emails`、
  `non_member_invitation_exists`、`delete_non_member_invitations`，
  由 `PgProfileStore` 用三条 SQL 实现（空成员表时空数组的
  `<> ALL` 仍然成立，与 Clojure 一致）。
- 测试：rpc management 24 条（新增 exists 布尔、删除 204、非向量与
  未登录三条）；workspace 1237 passed + 80 ignored；fmt 与 clippy
  （all targets，`-D warnings`）通过。
- 已知偏差：未跑 live PG。
- 提交：本批提交（见 `git log -1`）。

---

### 7.225 本轮（2026-12-01，第二百二十四批：backend-rust M127 管理端移除摘要）

- 目标：补 `get-remove-from-organization-summary`，Nitrate 移除成员前
  取团队处置摘要。
- 行为：需会话（Clojure 未标 `::rpc/auth false`），封闭参数
  `profile-id`/`organization-id`/`default-team-id`；读组织摘要、团队
  行与文件数，按 `calculate-valid-teams` 与留队计划算出
  `teams-to-delete`/`teams-to-transfer`/`teams-to-exit`/
  `teams-to-detach` 四个计数。默认团队不在组织团队里回
  `not-valid-teams`。
- 公共件：把留队读路径抽成 `leave_state`，与主命名空间的
  `get-leave-organization-summary` 共用；命令在
  `NitrateCommands::register` 里只在 `admin-console` 打开时注册，
  复用现有 `NitrateClient`/`NitrateTeamStore`。
- 测试：rpc nitrate 82 条（新增四计数、带文件改 detach、未知默认团队
  400、无会话 401 与 flag 关闭 404 四条）；workspace 1234 passed +
  80 ignored；fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：注册在 nitrate 注册表（命令表按名字全局），因此
  `admin-console` 打开时也能从主路由调到；未跑真实 Nitrate 与 live PG。
- 提交：本批提交（见 `git log -1`）。

---

### 7.224 本轮（2026-12-01，第二百二十三批：backend-rust M126 管理端默认团队通知）

- 目标：补 `notify-user-added-to-organization`，Nitrate 在用户加入组织
  后回调 Penpot 建默认团队。
- 行为：公开命令（`::rpc/auth false`），封闭参数
  `profile-id`/`organization-id`/`role`；`role` 按 `::sm/text` 要求
  非空，但命令本身不使用。调用
  `teams/create-default-organization-team` 的 Rust 实现建
  `Personal Projects` 默认团队（owner 关系 + `Drafts` 项目），回
  `{id team-id}`。Clojure 端 `db/tx-run!` 返回
  `create-default-organization-team` 的 `select-keys`，所以是 200
  带体，不是 204。
- 公共件：`ManagementCommands` 增可选 `NitrateOrganizationStore` 与
  默认团队 features，由 `with_organization(...)` 打开；server 复用
  `PgTeamStore` 与 `default_organization_team_features(config)`。
- 测试：rpc 21 条（新增 200 建队、空白 `role` 400、缺
  `organization-id` 400 三条）；workspace 1230 passed + 80 ignored；
  fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：`quotes/check!` 团队配额未接；未在真实 Nitrate 回放；未跑
  live PG。
- 提交：本批提交（见 `git log -1`）。

---

### 7.223 本轮（2026-12-01，第二百二十二批：backend-rust M125 管理端 props 写入）

- 目标：补管理端 `update-profile-props`，写当前会话资料的 props。
- 行为：需会话；`props` 先过闭集 `schema:props-writeable` 的
  `validate_props`，再按主命名空间同一套 `merge_profile_props` 锁行合并
  （跳过 `plugins`/`subscription` 与命名空间键，`nil` 删键，按序列化字节
  限 `props-max-size`），最后 `filter_props` 回未限定键的 props。
  非法键、非法值与非 map 补丁回 `validation/params-validation`（400）。
- 公共件：`ManagementCommands` 增可选 `ProfileSettingsStore` 与
  `props-max-size`，由 `with_profile_settings(...)` 打开；server 在
  `admin-console` 打开时注入 `PgProfileSettingsStore`，上限取
  `profile-props-max-size`（默认 2 MiB）。
- 测试：rpc 18 条（新增合并并过滤命名空间键、非法/命名空间键 400、
  未登录 401 三条）；workspace 1227 passed + 80 ignored；fmt 与 clippy
  （all targets，`-D warnings`）通过。
- 已知偏差：未跑 live PG；400 不细分字段名。
- 提交：本批提交（见 `git log -1`）。

---

### 7.222 本轮（2026-12-01，第二百二十一批：backend-rust M124 管理端主题写入）

- 目标：补管理端第一条写命令 `update-profile-theme`，并修正 M122 的
  `authenticate` 缺行错误码。
- 行为：`update-profile-theme` 需会话，`theme` 只接受 `light`/`dark`/
  `system`，非法值回 `validation/params-validation`（400）；写入后回
  204。资料行不存在时按 Clojure 的 `profile/get-profile` →
  `db/get-by-id` 语义回 `not-found/object-not-found`。
- 修正：`authenticate` 走的也是 `profile/get-profile`，缺行同样是
  `object-not-found`；M122 当时用了 `profile-not-found`，本批改为
  `object-not-found` 并补一条固定身份 + 空资料库的路由测试。
  `get-profile-by-id`/`get-profile-by-email` 保持各自的
  `profile-not-found`（它们的 SQL 与异常是命令里自己的）。
- 公共件：`ManagementStore` 增 `update_theme`，由 `PgProfileStore` 用
  单条 `UPDATE profile SET theme = $2 WHERE id = $1 AND deleted_at IS
  NULL` 实现，0 行受影响即回 `object-not-found`。
- 测试：rpc 15 条（新增主题 204、非法主题 400、缺行 404 三条）+ pg 2 条
  `#[ignore]` live（团队/文件/成员读、主题写与缺行）；workspace 1224
  passed + 80 ignored；fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：`update-profile-props` 尚未接；`update_theme` 用单条 UPDATE
  代替 Clojure 的 `FOR UPDATE` 读后写；未跑 live PG。
- 提交：本批提交（见 `git log -1`）。

---

### 7.221 本轮（2026-12-01，第二百二十批：backend-rust M123 管理端摘要读）

- 目标：补管理端第二批只读命令：`get-penpot-version`、
  `get-teams-summary`、`get-managed-profiles`、
  `get-organization-member-team-counts`。
- 版本：新增 `config::Version::parse`，按 `app.common.version/parse` 的
  正则形状拆出 `full/branch/base/main/major/minor/patch/modifier/commit/
  commit-hash`；`%…%` 与 `develop` 都回 develop 形状。取值顺序是
  `PENPOT_VERSION` → 工作目录 `version.txt` → `develop`（Clojure 读
  classpath 的 `version.txt`，Rust 侧换成这两个来源）。
- 行为：`get-teams-summary` 需会话，`ids` 收单个 uuid 或 uuid 列表；
  空列表直接回 `{teams [], num-files 0}`，否则回团队
  `{id,name,is-default}` 与这些团队下未删除文件的合计。
  `get-managed-profiles` 需会话，回调用者作为 owner 的非默认团队里的
  其他成员 `{id,name,email}`。`get-organization-member-team-counts`
  公开，按给定团队统计每个成员所属的非默认团队数，空输入回 `[]`。
- 公共件：新增 `ManagementStore` 四条读（团队摘要、文件合计、可管理
  资料、组织成员团队数），由 `PgProfileStore` 实现；SQL 逐字对应
  `sql:get-teams-summary`、`sql:get-files-count`、
  `sql:get-managed-profiles`、`sql:get-organization-member-team-counts`。
- 测试：rpc 路由新增 6 条（版本字段、单 id 摘要、空列表跳库、无会话
  401、可管理资料、公开计数）+ config 5 条版本解析 + pg 1 条
  `#[ignore]` live；workspace 1221 passed + 79 ignored；fmt 与 clippy
  （all targets，`-D warnings`）通过。
- 已知偏差：`get-teams-summary` 的团队顺序依赖数据库返回顺序（Clojure
  同样不排序）；`version.txt` 读取路径与 Clojure 的 classpath 不同；未跑
  live PG。
- 提交：本批提交（见 `git log -1`）。

---

### 7.220 本轮（2026-12-01，第二百一十九批：backend-rust M122 管理端起步）

- 目标：打通 `/api/management/methods` 的入口，并补管理端前四条只读命令：
  `authenticate`、`get-profile-by-id`、`get-profile-by-email`、
  `get-air-gapped`。
- 入口：Rust 的 management 路由原本已有，但 server 从未注入共享键，等于
  恒 403。本轮按 `app.setup/shared-keys` 补 `admin-console`：显式配置
  `PENPOT_ADMIN_CONSOLE_SHARED_KEY` 优先，空白配置视为关闭；缺省用
  `PENPOT_SECRET_KEY` 做 HKDF-BLAKE2b-512（salt 即服务名）取 32 字节，
  再以标准 base64 作为 `x-shared-key: admin-console <key>` 的值。
  `admin-console` flag 关闭时不注册这几条命令，与
  `resolve-management-methods` 一致。
- 行为：`authenticate` 需会话，回 `{id, name, email, created-at,
  photo-url, theme, lang}`；`photo-url` 拼接
  `<public-uri>/assets/by-id/<photo-id>`，无照片为 nil。两条 profile
  查询回同样的摘要但不带 theme/lang，查不到时按 Clojure 抛
  `not-found/profile-not-found`（ex-data 里带 `id` 或 `email`）。
  `get-air-gapped` 公开，按 `air-gapped-conf` flag 回
  `{air-gapped bool}`。
- 公共件：`session::derive_bytes(secret, salt)` 把原 `TokenKey::derive`
  的 HKDF 步骤抽出来复用；`ManagementCommands` 注入
  `ProfileStore`、`public-uri` 与 flag 集。
- 测试：rpc 路由 6 条（共享键缺失/错误 403、无会话 401、三份载荷、
  flag 开关）+ session 1 条 HKDF 向量（与 OpenSSL
  `hkdfSync("blake2b512", …)` 对齐）；workspace 1210 passed + 78
  ignored；fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：management 命名空间还剩 23 条未接；`exporter`/`nexus`/
  `media-processor` 三条共享键尚未接线；未跑 live Nitrate 与 live PG。
- 提交：本批提交（见 `git log -1`）。

---

### 7.219 本轮（2026-12-01，第二百一十八批：backend-rust M121 团队加入组织）

- 目标：补 `add-team-to-organization`，把自有团队挂到组织下并初始化新成员。
- 参数：`team-id`、`organization-id`。
- 行为：要求请求者是团队 owner 且团队非默认团队（`cant-move-default-team`）；
  flag 关闭按 `nitrate/call` 的 nil 语义回 `organization-does-not-exist`。打开
  时先 `assert-membership`，再读团队成员、团队当前组织与双方组织权限：目标
  权限读不到或 `create-teams` 不放行回 `not-allowed`（hint 区分“无法验证”与
  “无权添加”）；团队已在其他组织时按源组织 `move-teams` 判断，`never` 拒绝、
  `myOrganizations` 仅同 owner、缺省 `always` 放行。随后对不在组织里的团队
  成员逐个建 `Personal Projects` 默认团队并 `POST add-user`，再 `POST
  add-team`；最后按 `new-team-members` 策略删除不属于组织的待处理邀请，回
  204。
- 公共件：`NitrateClient` 增 `team_organization`、`set_team_organization`
  与 `add_profile_to_organization`；新增 `NitrateOrganizationStore`
  （`create_default_team` 复用 `TeamStore::create_team`、
  `delete_team_external_invitations`），server 注入并传入默认团队 feature
  （全局 feature 去掉 frontend-only 与 no-team-inheritable）；权限结构补
  `allows_create_team` 与 `allows_move_team_to`。
- 测试：rpc 路由 10 条 + 命令内 5 条单测（解析、策略、三条请求形状）+ pg
  1 条 `#[ignore]` live；workspace 1203 passed + 78 ignored；fmt 与 clippy
  （all targets，`-D warnings`）通过。
- 已知偏差：未发 `dashboard.team-belong-organization` broadcast 与组织 SSO
  通知邮件；成员初始化按人独立事务，整条命令非单事务；未跑真实 Nitrate 与
  live PG。
- 提交：本批提交（见 `git log -1`）。

---

### 7.218 本轮（2026-12-01，第二百一十七批：backend-rust M120 组织 SSO 检查）

- 目标：补 `check-nitrate-sso`，让工作区跳转前能判断是否需要先走组织 SSO。
- 参数：可选 `team-id`、可选 `organization-id`、必填 `url`；两者都缺回
  `params-validation`（对应 schema `contains-any`）。
- 行为：flag 关闭直接回 `{authorized true, reason sso-satisfied}`。打开时
  先查团队读权限，不可读回 `{authorized true, reason no-team-access}`，不
  触发 IdP。随后按组织或团队读 Nitrate 的
  `api/organizations/<org>/sso` 与 `api/teams/<team>/sso`：无配置或
  `active` 为假回 satisfied；活跃且会话
  `http_session_v2.props[:sso][org]` 未过期也回 satisfied。活跃但缺 issuer
  回 `{authorized false, redirect-uri null}`；否则做 OIDC 发现，取
  `authorization_endpoint`，签 4 小时无头 JWE state（`iss=oidc`、
  `dest-url`、`organization-id`、`issuer`、`exp`），拼接
  `client_id`/`redirect_uri`/`response_type=code`/`state`/`scope`，回调
  固定为 `<public-uri>/api/auth/oidc/callback`。
- 公共件：`NitrateClient` 增 `organization_sso` 与
  `organization_sso_by_team`；新增 `SsoSessionStore`（`PgSessionStore`
  解 `props` 的 Transit JSONB）与 `OidcDiscovery`（`HttpOidcDiscovery`
  走共享传输）；`NitrateCommands::with_sso` 注入会话存储、发现器与令牌，
  server 完成装配。
- 测试：rpc 路由 9 条 + 命令内 7 条单测（解析、两条请求形状、发现及失败、
  redirect、回调）+ pg 1 条 `#[ignore]` live；workspace 1188 passed +
  77 ignored；fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：未发 SSO 审计事件（started/failed）、发现请求没有重试、
  `public-uri` 的 query 与 fragment 被丢弃；未跑真实 Nitrate、OIDC 提供方
  与 live PG。
- 提交：本批提交（见 `git log -1`）。

---

### 7.217 本轮（2026-12-01，第二百一十六批：backend-rust M119 离开组织）

- 目标：补 `leave-organization`，完成成员离开组织的整条写入流程。
- 参数：`id`、`name`、`default-team-id`、`teams-to-delete`（uuid 向量）与
  `teams-to-leave`（`{id, reassign-to?}` 向量）；逐项校验后不合规回
  `params-validation`。
- 行为：flag 关闭回 `not-valid-teams`（`nitrate/call` 的 nil 摘要）。打开时
  先读组织摘要与 `sql:get-member-teams-info`，复算可删/可转/可退集合；
  组织 owner 回 `organization-owner-cannot-leave`，其余不匹配回
  `not-valid-teams`。校验要求删除集合与请求完全一致、转移加退出集合同样
  一致，转移的 `reassign-to` 必须是该团队成员且不是请求者，退出项不得带
  `reassign-to`。随后 `assert-membership`，按文件数生成计划：无文件团队
  软删并入队 `delete-object`，有文件的自有团队脱离组织，默认团队有文件时
  改名成 `"[<清洗后的组织名>] "` 前缀并清 `is_default`，无文件则删除。
  每个删除同时调 Nitrate `DELETE api/teams/<id>`；最后 POST
  `api/organizations/<org>/remove-user`，体为
  `{userId, userWhoDeleteMember, deletedByRole: "organization-member"}`，
  成功回 204。
- 公共件：`NitrateClient` 增 `remove_profile_from_organization` 与
  `delete_team`；`NitrateTeamStore` 增 `leave_team`、可放行默认团队的
  `delete_team` 与 `prefix_team_name_and_unset_default`；`PgTeamStore`
  抽出 `soft_delete_team` 供两条删除路径共用；`NitrateCommands` 增
  `queue`/`deletion-delay`/`clock`，服务器注入 `{tenant}:default`。
- 测试：rpc 路由 7 条 + 命令内 4 条（HTTP 两条、清洗与校验各一条）；
  workspace 1172 passed + 76 ignored；fmt 与 clippy（all targets，
  `-D warnings`）通过。
- 已知偏差：Clojure 整条命令一个事务，Rust 的删除、离开、改名各自事务，
  中途失败会留下部分结果；未发 broadcast；未跑真实 Nitrate 与 live PG。
- 提交：本批提交（见 `git log -1`）。

---

### 7.216 本轮（2026-12-01，第二百一十五批：backend-rust M118 团队移出组织）

- 目标：补 `remove-team-from-organization`，把自有团队从组织里移出。
- 参数：`team-id`、`organization-id` 与 `organization-name`；组织名在
  Clojure 里只用于通知，Rust 未发广播，但仍按 schema 要求接收。
- 行为：先按 `teams/get-permissions` 要求团队 owner，非 owner 回
  `insufficient-permissions`；默认团队回 `cant-move-default-team`。
  flag 关闭时按 Clojure 的 nil membership 回
  `organization-does-not-exist`。打开后先 `assert-membership`，再读组织
  权限：`move-teams` 缺省 `"always"` 放行，`"myOrganizations"`、
  `"never"` 与其它值拒绝；权限载荷不可用同样回 `not-allowed`。最后
  POST `api/organizations/<org>/remove-team`，请求体为
  `{"teamId": "<uuid>"}`，空 `x-profile-id`，成功回 204。
- 公共件：`NitrateClient` 增 `remove_team_from_organization` 与通用
  POST 助手；`NitrateTeamStore` 增 `team_is_default`；
  `OrganizationPermissions` 增 `allows_move_team`。
- 测试：rpc 路由 7 条 + 命令内 1 条 HTTP 单测；workspace 1161 passed +
  76 ignored；fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：未发 `dashboard.team-no-longer-belong-organization`
  broadcast；未跑真实 Nitrate。
- 提交：本批提交（见 `git log -1`）。

---

### 7.215 本轮（2026-12-01，第二百一十四批：backend-rust M117 建团队并邀请）

- 目标：补 `create-team-with-invitations`，一次创建团队并向邮箱列表发
  邀请。
- 参数：`name`、可选 `features`、必填 `emails` 集合与必填 `role`；
  参数 schema 封闭，未知字段（包括 `id`）回 `params-validation`。
- 行为：先按 `profile/clean-email` 清理并去重邮箱，超过 25 个直接回
  `max-invitations-by-request`；确认邀请者未静音后调用
  `TeamStore::create_team`（团队、owner 关系、`Drafts` 项目与项目
  owner 同事务）。随后复用 `create-team-invitations` 的流水线：过滤已有
  成员与重复地址，检查受邀者静音、退信与投诉，签发邀请令牌，把邀请行与
  `sendmail` 任务写在同一事务。结果回创建出的团队对象。
- 公共件：邀请模块新增窄 trait `TeamCreationStore`，`PgTeamStore` 实现
  并转发 `TeamStore::create_team`；服务器把 `PgTeamStore` 注入
  `InvitationCommands`；`team_name` 与 `created_team_map` 提升为 crate
  内可复用。
- 测试：邀请路由 22 条（新增 4 条：建团队并写两行邀请、超 25 个邮箱、
  静音邀请者、非法团队名）；workspace 1153 passed + 76 ignored；fmt 与
  clippy（all targets，`-D warnings`）通过。
- 已知偏差：quotes、audit、broadcast 与客户端 feature 白名单未接；
  Clojure 整条命令一个事务，Rust 的团队与每行邀请各自事务，后续失败会
  留下团队和已写入的邀请；未跑真实 Nitrate 与邮件投递。
- 提交：本批提交（见 `git log -1`）。

---

### 7.214 本轮（2026-12-01，第二百一十三批：backend-rust M116 离开组织摘要）

- 目标：补 `get-leave-organization-summary`，在成员离开组织前给出团队
  处理计划。
- 参数：`id` 与 `default-team-id`，两者都是必填 uuid；flag 关闭时按
  Clojure 的下游路径回 `validation/not-valid-teams`。
- 行为：读 `api/organizations/<org>/summary` 取组织团队 id，再用
  `sql:get-member-teams-info` 取请求者所在的团队、owner 标志与成员数。
  默认团队必须在请求者团队列表内，否则回 `not-valid-teams`。自有单人
  团队进删除候选；自有多人团队进转移列表；非自有多人团队进退出列表。
  随后读组织成员关系（含 `created-at`）与成员列表，再用
  `sql:get-teams-files-counts` 判断删除候选与默认团队：无文件的候选可
  删，有文件的候选与有文件的默认团队改为脱离组织。转移列表用
  `teams/get-team-members` 批量取成员，排除请求者后回
  `id/name/email/is-admin`。
- 结果：`teams-to-delete`、`teams-to-transfer`、`teams-to-exit`、
  `teams-to-detach`、`team-ids-to-delete`、`transferable-teams`、
  `member-added-at`、`organization-member-count-before`。
- 公共件：`NitrateClient` 增 `organization_summary`；
  `OrganizationMembership` 增 `created_at`；`NitrateTeamStore` 增
  `organization_teams_for_profile`、`team_file_counts`、
  `team_member_rows`，`PgTeamStore` 按 Clojure SQL 实现。
- 测试：rpc 路由 5 条 + 命令内 4 条单测 + pg 1 条 `#[ignore]` live；
  workspace 1149 passed + 76 ignored；fmt 与 clippy（all targets，
  `-D warnings`）通过。
- 已知偏差：`::db/transaction` 未移植；flag 关闭时 Clojure 可能在
  构造空 uuid 数组时报错，Rust 统一回 `not-valid-teams`；未跑真实
  Nitrate 与 live PG。
- 提交：本批提交（见 `git log -1`）。

---

### 7.213 本轮（2026-12-01，第二百一十二批：backend-rust M115 团队外部邀请检查）

- 目标：补 `check-team-external-invitations`，判断团队是否还有不属于
  组织的待处理邀请。
- 参数：`team-id` 与 `organization-id`；flag 关闭回
  `{has-external-invitations false, allows-anybody false}`。
- 行为：打开时先按 `teams/get-permissions` 要求 owner/admin，再做组织
  `assert-membership`；随后读 `api/organizations/<org>/permissions`，按
  `cto/allowed? :add-anybody-to-team` 的默认值判断：权限载荷不可用或缺少
  `new-team-members` 键都按 `"anyone"`，直接回 `allows-anybody = true`。
  否则取 `sql:get-team-invitation-emails`（未过期、按邮箱去重），用
  `sql:get-profiles-by-emails` 把邮箱映射到 profile，再对照
  `members-list` 找出不属于组织的邀请邮箱；有任意一个就回
  `has-external-invitations = true`，没有 profile 的邮箱算外部。
- 公共件：`NitrateClient` 增 `organization_permissions`（camelCase 权限
  名折成 kebab-case）；`NitrateTeamStore` 增
  `team_invitation_emails`，`PgTeamStore` 按 Clojure SQL 实现。
- 测试：rpc 路由 6 条 + 命令内 3 条单测 + pg 1 条 `#[ignore]` live；
  workspace 1140 passed + 75 ignored；fmt 与 clippy（all targets，
  `-D warnings`）通过。
- 已知偏差：`::db/transaction` 未移植；权限载荷 schema 不符时按 Clojure
  的 nil 处理（从而 `allows-anybody` 为 true）；未跑真实 Nitrate 与
  live PG。
- 提交：本批提交（见 `git log -1`）。

---

### 7.212 本轮（2026-12-01，第二百一十一批：backend-rust M114 团队成员与多组织交集）

- 目标：补 `all-team-members-in-organizations`，一次判断团队成员是否
  都在给定的一组组织内。
- 参数：`team-id` 与 `organization-ids`（uuid 向量）；flag 关闭回 `{}`。
- 行为：打开时会话鉴权，先按 `teams/get-permissions` 要求 owner/admin；
  取 `team_profile_rel` 成员集合后，先对每个组织做 `assert-membership`
  （与 Clojure 一致，任一组织不通过就整体失败，不取任何成员列表）；
  再逐个组织比对团队成员是否为组织成员的子集，回 `{org-id: bool}`。
  成员列表不可用时按空集处理，团队非空即回 false。
- 复用 M113 的 `NitrateTeamStore`，没有新增存储方法。
- 测试：rpc 路由 5 条；workspace 1131 passed + 74 ignored；fmt 与
  clippy（all targets，`-D warnings`）通过。
- 已知偏差：未跑真实 Nitrate 与 live PG；组织成员逐个顺序查询，
  没有并发。
- 提交：本批提交（见 `git log -1`）。

---

### 7.211 本轮（2026-12-01，第二百一十批：backend-rust M113 组织成员与团队交集）

- 目标：补 `all-organization-members-in-team`，判断组织的全部成员是否
  都在某个团队内。
- 参数：`team-id` 与 `organization-id`；flag 关闭回 `false`。
- 行为：打开时会话鉴权，先按 `teams/get-permissions` 取团队角色，非成员
  或非 owner/admin 回 `validation/insufficient-permissions`；再做组织
  `assert-membership`；随后取组织成员集合与 `team_profile_rel` 的团队
  成员集合，回组织成员是否为团队成员的子集。组织成员列表不可用时按空集
  处理，空集恒为 true（与 Clojure 的 `(every? ... #{})` 一致）。
- 公共件：新增 `NitrateTeamStore`，只含 `team_permissions` 与
  `team_member_ids` 两条读，由 `PgTeamStore` 实现；`NitrateCommands`
  增加团队存储注入口，server 复用同一个 PG 团队仓储。
- 测试：rpc 路由 6 条 + pg 1 条 `#[ignore]` live（团队关系列表）；
  workspace 1126 passed + 74 ignored；fmt 与 clippy（all targets，
  `-D warnings`）通过。
- 已知偏差：`teams/get-read-permissions` 的组织 owner 回退未接，与
  Clojure 本命令一致（只调 `get-permissions`）；未跑真实 Nitrate 与
  live PG。
- 提交：本批提交（见 `git log -1`）。

---

### 7.210 本轮（2026-12-01，第二百零九批：backend-rust M112 组织成员检查）

- 目标：补 `check-organization-members`，让组织的邀请与成员表单
  不再依赖 Java 后端。
- 参数：`organization-id`（uuid）与 `emails`（`[:vector ::sm/email]`）。
- 行为：flag 关闭回 `{}`；打开时会话鉴权，先 `assert-membership`
  （`api/organizations/<org>/members/<profile>`，要求 `isMember` 为真
  且 `organizationId` 非空；组织不存在回 `organization-does-not-exist`，
  非成员回 `user-doesnt-belong-organization`），再按
  `sql:get-profiles-by-emails` 查未删除 profile，最后读
  `api/organizations/<org>/members-list`。结果按输入邮箱逐个回布尔值，
  未知邮箱或已知但非组织成员都为 false。
- 公共件：`NitrateClient` 增 `organization_membership` 与
  `organization_members`；`NitrateProfileStore` 增
  `profile_ids_by_emails`，pg 侧按 `email = ANY($1)` 读未删除行。
  成员列表不可用时按 Clojure 的 `(into #{} nil)` 处理为全 false。
- 顺带：Rust 1.98 的 pedantic lint 命中旧代码，修了 `parse_warning`
  的重复分支、`parse_redeem` 与 `optional_integer` 的
  `Option<Option<_>>`、测试里多余 raw 字符串；`demo.rs` 的
  `parse_duration_ms` 加 `#[must_use]` 并标注两处有意 cast。
- 测试：rpc 路由 6 条 + 命令内 3 条单测 + pg 1 条 `#[ignore]` live；
  workspace 1120 passed + 73 ignored；fmt 与 clippy（all targets，
  `-D warnings`）通过。
- 已知偏差：Clojure 的 `::db/transaction` 未移植（这里只有两次只读）；
  参数邮箱的去重依赖 Transit map，与 Clojure `into {}` 一致；未跑真实
  Nitrate 与 live PG。
- 提交：本批提交（见 `git log -1`）。

---

### 7.209 本轮（2026-12-01，第二百零八批：backend-rust M111 激活码请求与兑换）

- 目标：补 Nitrate 激活码两条命令：
  `get-nitrate-activation-code-request` 与
  `redeem-nitrate-activation-code`。
- `get-nitrate-activation-code-request`：会话鉴权、无参数；先读当前
  profile 的邮箱，flag 关闭时按 Clojure 的 nil 分支回
  `validation/nitrate-identity-unavailable`；打开时 `GET api/identity`
  （要求 `nitrate-id`/`public-key`），拼
  `{nitrateId, publicKey, email, iat}`（`iat` 为秒），标准 base64 后回
  `text/plain`，并带 `content-disposition: attachment` 与文件名
  `penpot-activation-code-request.txt`。
- `redeem-nitrate-activation-code`：会话鉴权，`activation-code` 必填
  字符串；读邮箱后 `POST api/activation-codes/redeem`，体为
  `{code, penpotId, email}`。5xx 回 `nitrate-unavailable`；4xx 映射为
  `nitrate-http-error`（带 `status`），命令再把 410 转
  `expired-activation-code`、409 转 `used-activation-code`、其它转
  `invalid-activation-code`；空体或 flag 关闭同样回
  `invalid-activation-code`。成功回 `{cancel-at: instant|null}`。
- 公共件：`response` 新增 `CommandBody::Text` 与 `CommandResult::text`，
  用于原样输出附件文本；pg 新增 `PgNitrateProfiles`，按
  `(db/get cfg :profile {:id id})` 的口径读未删除行的邮箱。
- 测试：rpc 路由 17 条（新增请求文档解码、缺 identity、三种兑换错误、
  cancel 日期、空体、缺参数）+ 命令内 14 条单测（identity/redeem
  解析）+ response 1 条文本体单测；workspace 1111 passed + 72
  ignored；fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：映射后的校验错误不带 `:cause`；缺行 profile 按
  `email: null` 发送（与 Clojure 相同）；JSON 键序不保证与 Clojure
  一致；未跑真实 Nitrate。
- 提交：本批提交（见 `git log -1`）。

---

### 7.208 本轮（2026-12-01，第二百零七批：backend-rust M110 Nitrate 只读探针）

- 目标：把两个不碰数据库的 Nitrate 只读命令接上：
  `get-nitrate-connectivity` 与 `get-owned-organizations-summary`。
- `get-nitrate-connectivity`：会话鉴权、无参数；`admin-console` 关闭
  回 `null`，打开时 `GET api/connectivity`，按
  `[:map [:licenses ::sm/boolean]]` 解析，回 `{licenses}`；字段不符回
  `null`。
- `get-owned-organizations-summary`：会话鉴权、无参数；flag 关闭回
  `[]`，打开时 `GET api/users/<profile-id>/owned-organizations-summary`，
  每条要求 `id`/`name`/`slug`/`team-count`/`member-count`，可选
  `avatar-bg-url` 与 `logo-id`；有 `logo-id` 时补
  `custom-photo = <public-uri>/assets/by-id/<logo-id>`。任一元素不符
  回 `[]`（对应 Clojure 的 `(or ... [])`）。
- 适配器：把 M109 的请求逻辑抽成 `fetch`，两条新命令复用它的
  3 次传输重试、4xx/204 回空、5xx 回 `nitrate-unavailable` 语义；
  请求头仍带 `x-shared-key`，`x-profile-id` 在无 profile 参数时为
  空串（与 Clojure 一致）。
- 测试：rpc 路由 11 条（M109 六条 + 新增 flag 关闭、许可证探针、
  组织列表、`custom-photo`、空列表五条）+ 命令内 13 条单测（新增
  连通性与组织解析、坏行、`custom-photo` 拼接、两条路径断言）；
  workspace 1103 passed + 72 ignored；fmt 与 clippy（all targets，
  `-D warnings`）通过。
- 已知偏差：可选字段显式 `null` 按缺省处理；非法 JSON 回 `null`/`[]`
  （Clojure 在解码处抛错）；组织列表未做分页。
- 提交：本批提交（见 `git log -1`）。

---

### 7.207 本轮（2026-12-01，第二百零六批：backend-rust M109 订阅到期提醒）

- 目标：补 `get-subscription-warning`，让设置页不再依赖 Java 后端
  读取 Nitrate 的许可证到期提醒。
- rpc：新增 `NitrateCommands`/`NitrateClient`。命令会话鉴权、无参数；
  `admin-console` flag 关闭时直接回 `null`（与 `nitrate/call` 一致），
  打开但没有 URI/共享密钥时回 `nitrate-not-configured`。
- 适配器：`NitrateHttpClient` 发 `GET` 到
  `<admin-console-uri>/api/subscription-warning/<profile-id>`，带
  `content-type`/`accept`、`x-shared-key` 与
  `x-profile-id`，与 Clojure 的 `request-to-nitrate` 一致；传输失败共试
  3 次，之后回 `nitrate-unavailable`。5xx 不重试、回
  `nitrate-unavailable`（带 `status`）；4xx（含 404）与 204 回 `null`；
  成功体按警告 schema 解析，字段不符回 `null`。
- 结果：`null` 或 `{type?, days-from-expiry?, days-until-expiry?,
  expiration-date?}`；到期时间同时接受 ISO 字符串与毫秒整数，输出
  Transit instant。
- 测试：rpc 6 条路由（未登录 401、flag 关闭回 null、缺配置 503、
  完整结果、空 map、客户端错误透传）+ 命令内 7 条单测（解析、
  字段校验、请求形态、三次重试、5xx/4xx/204）；workspace
  1092 passed + 72 ignored；fmt 与 clippy（all targets，
  `-D warnings`）通过。
- 已知偏差：非法 JSON 回 `null`（Clojure 会在解码处抛 500）；显式
  `null` 字段按缺省处理；共享密钥缺失也按未配置处理（Clojure 只查
  URI）；SSRF 检查按 Clojure 的 `skip-ssrf-check?` 关闭。
- 提交：本批提交（见 `git log -1`）。

---

### 7.206 本轮（2026-12-01，第二百零五批：backend-rust M108 演示账号创建）

- 目标：补 `create-demo-profile`，让 auth 流程的「试用账号」不再
  依赖 Java 后端。
- rpc：新增 `DemoCommands`/`DemoStore`。命令公开（`auth false`），
  由 `demo-users` flag 把关；参数 `skip-onboarding`（bool）、
  `expires-in`（duration/整数/字符串）、`renderer`（`:svg`/`:wasm`）。
  有效清理延迟取 `expires-in`，缺省用全局删除延迟；低于 5 分钟或
  高于全局延迟都回 `validation/invalid-expires-in`。邮箱
  `demo-<uuid>@demo.example.com`、密码 16 随机字节的 URL-safe
  base64，回 `{email, password}`。
- PG：`PgDemoProfiles` 在单事务里插 profile（`is_demo = true`）、
  `Default` 团队与 owner 关系、`Drafts` 项目与项目 owner 关系、
  回填两张默认引用，并按 `now + 延迟` 入队优先级 100、重试 3 的
  `demo-purge` 任务。
- 偏差：Clojure 用弱 `pbkdf2+sha256` 哈希演示密码，本实现改用默认
  argon2id，保证同一行也能走 Rust 登录路径；props 仍按
  `auth/create-profile` 的默认集合生成。
- 测试：rpc 5 条路由（缺省值、参数覆盖、duration/整数、
  非法值、flag 关闭）+ pg 1 条 `#[ignore]` live（资料、团队/项目
  关系、默认引用与 `demo-purge` 的排期）；workspace
  1079 passed + 72 ignored；fmt 与 clippy（all targets，
  `-D warnings`）通过。live 用例因本机未设
  `PENPOT_TEST_DATABASE_URL` 未跑。
- 提交：本批提交（见 `git log -1`）。

---

### 7.205 本轮（2026-12-01，第二百零四批：backend-rust M107 订阅用量）

- 目标：补 `get-subscription-usage`，让设置页的订阅用量不再依赖
  Java 后端。
- rpc：`ProfileSettingsStore` 新增 `subscription_editors`；命令无参数，
  走默认会话鉴权，回 `{editors: [{id, name, email}]}`。
- PG：按 `sql:get-subscription-editors` 复述：以当前 profile 为
  `is_owner` 的存活团队为范围，列出团队内 `can_edit` 的不同 profile
  （id、fullname、email）。
- 测试：rpc 1 条路由（含未登录 401）+ pg 1 条 `#[ignore]` live
  （owner/editor/outsider，且普通成员查询为空）；workspace
  1072 passed + 71 ignored；fmt 与 clippy（all targets，
  `-D warnings`）通过。live 用例因本机未设
  `PENPOT_TEST_DATABASE_URL` 未跑。
- 已知偏差：Clojure 不校验该结果 schema，本实现同样只透出三列；
  `climit` 与组织/Nitrate 分支未接。
- 提交：本批提交（见 `git log -1`）。

---

### 7.204 本轮（2026-12-01，第二百零三批：backend-rust M106 错误报告浏览）

- 目标：补 `get-error-reports` 与 `get-error-report`，让运维查询脱离
  Java 后端。
- 鉴权：两条命令都只接受 Access Token，要求 `error-reports:read`；
  会话 cookie 回 `token-auth-required`。
- 列表：`since`/`since-id`、`until`、`limit`（1–200，缺省 50）、
  `source`（名字映射 1–5，未知名字忽略）、`profile-id`、`kind`、
  `tenant`、`version` 与 `hint`（ILIKE）全部下推 SQL；按
  `(created_at, id)` 升序，SQL 多取一行判断下一页，返回
  `next-since`/`next-id`。
- 详情：按 id 读原始 Transit content，按 Clojure 的
  `merge → source->name → (assoc :kind (or kind origin)) →
  (assoc :version content-version) → without-nils` 合成；缺行回
  `not-found/report-not-found`。
- 参数：`ParamKind::Instant` 现在也接受 RFC 3339 字符串，与
  `ct/schema:inst` 的 `:decode/string` 一致，GET 游标可直接传 ISO
  时间。
- 装配：`pg::PgErrorReportStore` 读 `server_error_report`，server 注册
  两条命令并打印路由。
- 测试：rpc 8 条路由 + 2 条命令内单测 + pg 1 条 `#[ignore]` live；
  workspace 1071 passed + 70 ignored；fmt 与 clippy（all targets，
  `-D warnings`）通过。live 用例因本机未设
  `PENPOT_TEST_DATABASE_URL` 未跑。
- 已知偏差：`climit` 未接；详情内容不是合法 Transit 时回
  `internal/invalid-error-report-content`，Clojure 直接抛解码异常。
- 提交：本批提交（见 `git log -1`）。

---

### 7.203 本轮（2026-12-01，第二百零二批：backend-rust M105 恢复文件快照）

- 目标：补 `restore-file-snapshot`，让“恢复此版本”脱离 Java 后端。
- 流程：校验编辑权限后读当前文件并 realize，先以
  `created_by = system` 写一份备份快照（`deleted_at = now + 删除延迟`），
  再读目标快照，解码 blob 后重新编码为 realize 态数据。
- PG：单事务 `FOR UPDATE` 锁文件行；`revn` 不一致回
  `conflict/file-modified`，行缺失回 `conflict/file-locked`；复查快照
  仍可见，否则 `not-found/snapshot-not-found`；随后 upsert
  `file_data` 主数据（`backend = db`），更新 file 行的 `revn + 1`、
  `vern`、`version`、`features`、`has_media_trimmed = false` 与
  `modified_at`，并标删 `file_tagged_object_thumbnail` 与
  `file_thumbnail`。
- 广播：提交后向文件 topic 发 `file-restored`（`file-id`、`vern`）。
- 测试：rpc 4 条路由（成功含备份与广播、缺快照、无编辑权、未登录）
  + pg 1 条 `#[ignore]` live（数据替换与 revn 冲突）；
  workspace 1060 passed + 69 ignored；fmt 与 clippy（all targets，
  `-D warnings`）通过。live 用例因本机未设
  `PENPOT_TEST_DATABASE_URL` 未跑。
- 已知偏差：`file-restored` 消息未带 `session-id`；缩略图只标删，
  未 touch 对象存储；团队订阅档位的删除延迟未接，统一用全局
  `deletion-delay`；备份与主数据固定写 `backend = db`；备份存 realize
  后的数据，Clojure 存未 realize 的指针数据；`climit` 限流未接。
- 提交：本批提交（见 `git log -1`）。

---

### 7.202 本轮（2026-12-01，第二百零一批：backend-rust M104 创建文件快照）

- 目标：补 `create-file-snapshot`，让版本相机不再依赖 Java 后端。
- rpc：`SnapshotStore` 新增 `snapshot_counts` 与 `create_snapshot`；
  `SnapshotCommands` 装配 `quotes-snapshots-per-file` 与
  `quotes-snapshots-per-team`，缺省 `Integer/MAX_VALUE`。
- 流程：先校验编辑权限（非成员或只读回 not-found），读
  `file_bundle`，按文件与团队两份 live user 快照计数检查配额；超限回
  `restriction/max-quote-reached`，带 `target`、`quote`、`count`。
  随后解码并 realize 文件数据（pointer-map/objects-map），用
  `fdata::encode` 压缩编码。
- 写库：单事务写 `file_change`（`created_by = user`、features、
  migrations 空数组、`created_at = updated_at = now`）与 `file_data`
  （`type = snapshot`、`backend = db`、同一时间），返回 snapshot map，
  不含文件数据。
- label：缺省 `snapshot-<ISO>`，把 `T`、`:`、`.` 折成短横线；精确到
  毫秒，整秒不带小数部分。
- server：装配两条快照配额键，默认不设限。
- 测试：rpc 6 条路由 + 2 条标签单测 + pg 1 条 `#[ignore]` live；
  workspace 1056 passed + 68 ignored；fmt 与 clippy（all targets，
  `-D warnings`）通过。live 用例因本机未设
  `PENPOT_TEST_DATABASE_URL` 未跑。
- 已知偏差：`usage_quote` 的 profile/team 档位覆盖未接；Rust 侧
  `file.migrations` 尚无来源，快照写空数组；配额计数同时看
  `file_change.data` 与 `file_data.data`，Clojure 只数前者（db 后端下
  恒为 0）；`session_id` 未写。
- 提交：本批提交（见 `git log -1`）。

---

### 7.201 本轮（2026-12-01，第二百批：backend-rust M103 删除账户）

- 目标：补 `delete-profile`，让设置页的删除账户操作不再依赖 Java
  后端。
- rpc：`ProfileSettingsStore` 新增 `owned_teams`（复用
  `sql:owned-teams` 口径，返回团队 id 与其他成员数）和
  `delete_profile`。有成员时回 `validation/owner-teams-with-people`，
  hint 与 Clojure 一致，`context.teams` 带全部 owned team id。
- PG：`owned_teams` 只算 live 团队；成功路径在一个事务里
  `FOR UPDATE` 锁 profile、再次检查成员数、立即写 `deleted_at`、
  同事务入队 `delete-object` 并删除全部 `http_session_v2`。事务内
  复查避免检查与删除之间的成员变更。
- 响应：成功回 204 并清 `auth-token` cookie。Nitrate/admin-console
  的 `cleanup-deleted-penpot-user` 仍未移植。
- server：`ProfileCommands` 接收实际 `CookiePolicy`；启动横幅补齐
  头像与删除账户端点。
- 测试：rpc 新增有成员拒绝、无成员入队与清 cookie、未登录三条；
  pg 新增 `#[ignore]` live 用例覆盖计数、拒绝、删除、任务与 session
  清理。workspace 1048 passed + 67 ignored；fmt 与 clippy（all
  targets，`-D warnings`）通过。live 用例因本机未设
  `PENPOT_TEST_DATABASE_URL` 未跑。
- 提交：本批提交（见 `git log -1`）。

---

### 7.200 本轮（2026-12-01，第一百九十九批：backend-rust M102 字体家族 ZIP 下载）

- 目标：补 `download-font-family`，让字体页把整族打包下载。
- rpc：按 `font-id` 取全部 live variant（跨团队，与 Clojure 查询
  一致），空集合回 `object-not-found`；用第一条的 team 做读权限检查，
  每个变体按 TTF、OTF、WOFF2、WOFF 取文件，任一缺失回 not-found。
- 资产：`FontAssetStore` 增加 `font_data` 与 `put_temp_zip`；server 用
  `StorageFileBlobs` 读对象字节，并把 ZIP 写进 `tempfile` 桶，
  `touched_at = now + 30 分钟`、`profile_id = 调用者`、去重开启。
- ZIP：新增 `zipfile::store_zip`（stored 方法，不压缩），手写 local
  header、central directory 与 EOCD；条目名设 UTF-8 标志位，复用
  `variant_filename`。CRC-32 自实现，单元用
  `123456789 → 0xCBF43926` 校验。
- 应答：`{id, uri, name}`，`name` 为 `家族.zip`。
- 测试：rpc 路由 4 条（两变体打包并检查条目名、空族 404、非成员
  404、变体无文件 404）与 zipfile 单元 2 条（CRC 向量、往返解析）；
  workspace 1046 passed + 66 ignored；fmt 与 clippy（all targets，
  `-D warnings`）通过。
- 已知偏差：不写 ZIP64（超过 4 GiB 直接报错）；条目不写修改时间；
  组织 owner 读兜底未接；未跑对象存储 live。
- 提交：本批提交（见 `git log -1`）。

---

### 7.199 本轮（2026-12-01，第一百九十八批：backend-rust M101 单字体下载）

- 目标：补 `download-font`，让字体页可以下载单个变体。
- rpc：`FontCommands` 增加 `download-font`。按 id 取 live variant，
  缺失或已软删回 `object-not-found`；要求团队读权限（任意成员），
  非成员同样回 not-found。按 TTF、OTF、WOFF2、WOFF 的顺序挑第一个
  非空文件，全空回 not-found。
- 资产：新增 `FontAssetStore`，只暴露存储对象的 content-type；server
  用 `StorageFileBlobs` 实现，读 `storage_object` 元数据。对象缺失回
  not-found，未装配回 `restriction/media-storage-unsupported`。
- 应答：`{id :uri :name}`。`uri` 为 `{public-uri}/assets/by-id/{id}`，
  `name` 为 `家族-字重[-斜体]扩展名`，扩展名表对齐
  `cm/mtype->extension`，未知类型不加后缀。
- 测试：rpc 路由 6 条（TTF 优先与命名、OTF 回退与斜体后缀、缺失或
  非成员 404、无已存文件 404、对象缺失 404、未装配 400）与扩展名
  单元 1 条；workspace 1040 passed + 66 ignored；fmt 与 clippy
  （all targets，`-D warnings`）通过。
- 已知偏差：`download-font-family`（ZIP 打包）未接；组织 owner 读
  兜底未接；未跑真实对象存储 live。
- 提交：本批提交（见 `git log -1`）。

---

### 7.198 本轮（2026-12-01，第一百九十七批：backend-rust M100 字体元数据写）

- 目标：补 `update-font`、`delete-font` 与 `delete-font-variant`，让字体
  家族的改名与逻辑删除可用；`create-font-variant` 依赖分片上传与字体
  转换，仍留到后续。
- rpc：新增 `FontCommands`/`FontStore`。三条命令都要求团队编辑权限
  （owner/admin/can-edit），非成员或只读回
  `not-found/object-not-found`；参数是 `team-id` + `id`，改名多一个
  `name`。
- 校验：`name` 按 `types.font/schema:font-family` 处理：非空白、
  UTF-16 长度 ≤ 250、字符集为 `[\p{L}\d _.-]`（Rust 用
  `char::is_alphabetic` + ASCII 数字 + 四个符号）。
- 语义：`update-font` 按 `(font-id, team-id)` 改全部 variant 的
  `font-family`，包含软删行（Clojure `db/update!` 不过滤
  `deleted_at`），无匹配也回 204。`delete-font` 锁 live variants，
  无行回 `object-not-found`；`delete-font-variant` 锁单行，缺失或已删
  回 `object-not-found`。两者都把 `deleted_at` 写成
  `now + deletion-delay`。
- pg：新增 `PgFontStore`，复用 `PgTeamStore` 的权限查询；删除在单事务
  里 `FOR UPDATE` 后写时间戳，改名一条 UPDATE。
- 接线：server 在文件命令注册处装配 `PgFontStore`，启动横幅补三条
  端点。
- 测试：rpc 路由 8 条（改名、非法字符、删除写延迟、无 live 行 404、
  变体删除、变体缺失 404、只读/非成员三命令均 404、未登录）与
  `font_family` 单元 3 条；workspace 1033 passed + 66 ignored；fmt 与
  clippy（all targets，`-D warnings`）通过。
- 已知偏差：未接订阅档位延迟、审计/webhook、`font-variants-per-team`
  配额与 `get-font-variants`；未跑 PG live。
- 提交：本批提交（见 `git log -1`）。

---

### 7.197 本轮（2026-12-01，第一百九十六批：backend-rust M99 插件注册表读时裁剪）

- 目标：补 Clojure `profile/decode-row` 的
  `clamp-plugins-registry`，避免历史超限 registry 撑大 `get-profile`，
  也让后续 props 写入从裁剪后的数据起步。
- 规则：只处理 map 形态的 `props.plugins`；按 `ids` 顺序保留前 50 个
  确有 `data` 的 id，去重并丢弃悬挂 id 与未被 id 引用的 data 条目；
  其他 props 与 registry 键不变。`name`/`description`/`host`/`code`/
  `icon` 按 UTF-16 上限截断，最多到 500/4096/500/500/500，且不拆开
  surrogate pair。
- 接线：`profile_map` 在过滤命名空间键后裁剪响应；PG 的 `decode_props`
  在读取 JSONB 后裁剪，资料写命令与插件命令因此都从同一口径开始。
  读取不写回，下一次写命令再保存裁剪后的 registry。
- 测试：registry 单元新增 1 条（50 条上限、悬挂 id、其他 props、
  表情边界、五个字段上限）；`get-profile` 路由新增 1 条；pg 新增 1 条
  （解码裁剪后可通过 props 写入上限）。login 8 条、plugins 3 条、
  pg profile 单测通过；workspace 1022 passed + 66 ignored；fmt 与
  clippy（all targets，`-D warnings`）通过。
- 已知偏差：非 map 的 `plugins` 值原样保留，与 Clojure `cond->` 一致；
  未跑 PG live。
- 提交：本批提交（见 `git log -1`）。

---

### 7.196 本轮（2026-12-01，第一百九十五批：backend-rust M98 插件注册）

- 目标：补 `add-profile-plugin` 与 `remove-profile-plugin`，让 profile
  的插件注册表可以写入和删除。
- rpc：新增 `PluginCommands` 与 `PluginRegistryStore`。命令要求会话；
  add 校验 `plugin-id`、可选 `version`、`name`、`description`、`host`、
  `code`、`icon` 与 `permissions`，字符串上限按 UTF-16 计为
  500/4096/500/500/500；权限只接受 11 个已知值，非法值回
  `validation/invalid-plugin-permissions` 并带 `invalid-permissions`
  集合。一个 profile 最多 50 条，已有 id 可覆盖；返回提交的 registry
  entry。remove 只收 UUID，删 `ids` 与 `data` 两处；不存在时回 204
  且不写库。
- 数据：registry 纯函数保留 profile 其余 props，默认
  `{:ids [] :data {}}`，去重 ids、覆盖 data，写前按 verbose transit
  检查完整 props 的 `profile-props-max-size`，超限回
  `validation/props-too-large`。
- pg：`PgPluginRegistryStore` 单事务锁 profile、读写 `props::jsonb`；
  复用 profile 的 Transit 解码器。server 与资料命令共用同一 props
  上限装配，启动横幅补两条端点。
- 测试：rpc 路由 7 条（添加与返回、非法权限、第 51 条拒绝但覆盖已有
  id 允许、删除两处、删除不存在不写、props 超限、未登录）与 registry
  单元 2 条；`cargo test -p rpc --test plugins` 与 plugins 单元测试
  通过；workspace 1019 passed + 66 ignored；fmt 与 clippy（all targets，
  `-D warnings`）通过。
- 已知偏差：未接特征开关、审计、限流与 profile 读取时的 registry
  裁剪；未跑 PG live。
- 提交：本批提交（见 `git log -1`）。

---

### 7.195 本轮（2026-12-01，第一百九十四批：backend-rust M97 send-user-feedback）

- 目标：补反馈表单的后端，让 `user-feedback` flag 下的“发送反馈”可用。
- mailer：内嵌 `app/email/feedback` 三件套，新增 `FeedbackEmail` 与
  `render_feedback`；模板引擎接受 `{% endif -%}` 的 trim 标记，模板里的
  `profile.*` 以扁平键传入。`linebreaks-br` 未实现，HTML 正文保留原始
  换行。
- rpc：新增 `FeedbackCommands`。命令要求会话，flag 关闭回
  `restriction/feedback-disabled`；按 schema 校验 `subject`（≤500）、
  `content`（≤2500）、`error-href`（≤2500）与 `error-report`（≤1 MiB，
  UTF-16 计数），`type` 缺省为 `not-specified`。读 profile 后渲染邮件，
  `to` 取 `user-feedback-destination`，`reply-to` 为报告人邮箱，错误
  报告作 `error-report.txt` 附件。
- pg：`PgFeedbackMailQueue` 在一个事务里插入 `sendmail` 任务（优先级
  200、最多重试 4 次），与 `app.email/send!` 一致。
- config：`user-feedback-destination` 从待接入表提升为已知键。
- server：按 `user-feedback` flag 与目标地址装配，启动横幅补一行。
- 测试：mailer 2 条、rpc 6 条（入队与邮件字段、缺省类型、flag 关闭、
  profile 缺失、字段超限、未登录）；
  `cargo test -p rpc --test feedback` 6 条通过；workspace 1010 passed +
  66 ignored；fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：未接 legacy `feedback-destination` 回退（`schema:config` 无
  此键）、`linebreaks-br` 与反馈限流；未跑 SMTP/PG live。
- 提交：本批提交（见 `git log -1`）。

---

### 7.194 本轮（2026-12-01，第一百九十三批：backend-rust M96 get-current-mcp-token）

- 目标：补弃用的 `get-current-mcp-token`，让旧版集成页仍能取回
  当前 MCP key。
- rpc：命令复用 `AccessTokenSettingsStore::list_tokens`
  （`expires_at, created_at` 排序），只留 `type = "mcp"` 且未过期的
  第一行；`expires-at` 与请求时刻相等仍算有效，与
  `ct/is-after?` 的严格大于一致。命中时只回 `token` 与 `expires-at`，
  没有 MCP key 回 nil，与 Clojure `first` 的形态一致。
- server：启动横幅补 `get-current-mcp-token` 与 M95 的
  `duplicate-project`。
- 测试：rpc 新增 3 条（返回 MCP key、跳过过期行、无 key 回 nil），
  并把它加进“每条命令都要会话”的清单；
  `cargo test -p rpc --test access_token` 10 条通过；workspace
  1002 passed + 66 ignored；fmt 与 clippy（all targets，`-D warnings`）
  通过。
- 已知偏差：过期判断用命令时钟代替 `::rpc/request-at`；限流与配额
  仍未接；未跑 PG live。
- 提交：本批提交（见 `git log -1`）。

---

### 7.193 本轮（2026-12-01，第一百九十二批：backend-rust M95 duplicate-project）

- 目标：补 `duplicate-project`，让仪表盘的项目复制可用。
- rpc：`ProjectCommands` 新增可选的 `FileStore`/`FileBlobStore` 装配与
  `duplicate-project` 命令。参数为必填 `project-id` 与可选 `name`
  （≤250 UTF-16 单元，trim）；读源项目后按
  `teams/check-edition-permissions!` 只校验源团队编辑权限，不要求
  项目关系。逐个取项目内的 live 文件（`bfc/get-project-files` 口径），
  复用 M94 抽出的 `prepare_file_copy`：realize pointer/object map、
  复制引用媒体、重链后再编码；文件保留原名与 `is-shared`
  （`reset-shared-flag false`）。
- PG：`ProjectStore::duplicate_project` 一个事务插新项目（沿用源
  `is-default`，`created-at`/`modified-at` 取当前时间）、owner 关系，
  再逐个写文件、主 data、owner、库关系与媒体行；单文件写入抽成
  `pg::files::insert_file_copy`，`duplicate-file` 改为共用。任一步失败
  整个事务回滚，不会留下半个项目。
- 测试：rpc 新增 4 条（复制文件并保留共享标记、默认沿用源名、无团队
  编辑权、名字超长）；`cargo test -p rpc --test files duplicate_project`
  4 条通过；workspace 999 passed + 66 ignored；fmt 与 clippy（all
  targets，`-D warnings`）通过。
- 已知偏差：Clojure 的 `create-project` 不写
  `team_project_profile_rel` 固定行，这里保持一致，所以新项目按未置顶
  处理；未接 feature 迁移、缩略图重建、审计与 webhook；软删源项目按
  not-found 处理（Clojure 的 `db/get-by-id` 仍会复制）；未跑 PG live。
- 提交：本批提交（见 `git log -1`）。

---

### 7.192 本轮（2026-12-01，第一百九十一批：backend-rust M94 duplicate-file）

- 目标：补 `duplicate-file`，让仪表盘的文件复制可用。
- rpc：新增命令与 `FileStore::duplicate_file`。读取源文件
  `file_bundle`，要求源项目编辑权限；按源 features 决定是否
  realize pointer/objects map，再 `collect_used_media` 取引用到的
  媒体行。索引只含源文件 id 与媒体 id（各自换新），按
  `cfh/relink-refs` 的槽位重链形状/颜色引用，`bfc/relink-media`
  重写媒体表键与 `:id`，最后设置 `:id`、去掉 `:recent-colors` 并
  用 `fdata::encode` 写 v4 blob。
- 复用：`collect_used_media` 从 `pg::file_gc` 移到
  `rpc::commands::media_refs`，file-gc 改为引用同一实现，避免两份
  口径漂移。
- PG：一个事务插入 `file`（沿用源 revn/vern/version/is-shared/
  features）、主 `file_data`、owner 关系、复制的 `file_library_rel`
  与 `file_library_sync`，再按新 id 插入媒体行。
- 测试：rpc 新增 4 条（复制并重链媒体、无编辑权、名字超长、源文件
  缺失）；`cargo test -p rpc --test files duplicate_file` 4 条通过；
  workspace 995 passed + 66 ignored；fmt 与 clippy（all targets，
  `-D warnings`）通过。
- 已知偏差：未接 feature 迁移（`fmg/migrate-file`）、缩略图重建、
  审计事件与 webhook；未跑 PG live。
- 提交：本批提交（见 `git log -1`）。

---

### 7.191 本轮（2026-12-01，第一百九十批：backend-rust M93 update-team-photo）

- 目标：补 `update-team-photo`，让团队设置页可以换头像。
- rpc：`TeamCommands` 新增 `with_media` 与独立注册函数。命令先
  `parse_thumbnail_upload`，只收 JPEG/PNG/WebP 并校验
  `media-max-file-size`；随后按 `get-team` 口径要求成员身份
  （非成员回 `not-found/team-does-not-exist`），再按
  `check-admin-permissions!` 要求 owner/admin（否则回
  `not-found/object-not-found`）。缩略图走与资料头像相同的
  256x256 JPEG 生成器，写进 `profile` 桶；成功后重读团队行并回
  完整团队 map。
- PG：`TeamStore::set_team_photo` 在一个事务里锁团队行，touch
  旧 `photo_id` 对象再写新值。
- server：团队命令装配同一个 `StorageFileBlobs` 媒体写入器。
- 测试：rpc 新增 4 条（成功上传并回 256x256 JPEG、非 admin、
  媒体类型、未配媒体仓）；目标测试 4 条通过；workspace 989 passed
  + 66 ignored；fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：上传对象在 admin 检查前后次序上有意收紧（先验权限再
  写桶，避免留下孤儿对象）；审计事件与 webhook 未接；未跑 PG live。
- 提交：本批提交（见 `git log -1`）。

---

### 7.190 本轮（2026-12-01，第一百八十九批：backend-rust M92 move-files 跨团队）

- 目标：移除 `move-files` 的跨团队临时限制，补齐团队与文件特性
  兼容检查。
- rpc：`ProjectCommands` 的 `check_teams_compatibility` 改为
  `pub(crate)`，供文件命令复用。`move-files` 在目标与所有源项目
  编辑权限通过后，取首个源项目所在团队，按
  `cfeat/check-teams-compatibility!` 比较源/目标团队 features；
  再以目标团队启用集逐一调用 `check_file_features`，逐个校验
  待移动文件的 features。任一检查失败回
  `team-feature-mismatch` 或 `file-feature-mismatch`，且不落库。
- PG：`FileStore` 新增 `file_features`，按
  `sql:get-files` 口径读 `file.features`。
- 测试：原「跨团队必拒绝」用例改为「兼容团队可移动」，另加团队
  features 不兼容、文件缺少目标 features 两条拒绝用例；
  `cargo test -p rpc --test files move_files` 7 条通过；workspace
  985 passed + 66 ignored；fmt 与 clippy（all targets，
  `-D warnings`）通过。
- 已知偏差：审计事件与 webhook 未接；未跑 PG live。
- 提交：本批提交（见 `git log -1`）。

---

### 7.189 本轮（2026-12-01，第一百八十八批：backend-rust M91 move-project）

- 目标：补 `move-project`，把项目从一个团队搬到另一个团队。
- rpc：`ProjectCommands` 注册 `move-project`，参数 `team-id` 与
  `project-id`。项目不存在回 `not-found/object-not-found`；目标与源
  同团队回 `validation/cant-move-to-same-team`；源团队与目标团队都要
  编辑权限，任一不足同样按 not-found 处理。
- 兼容：`check_teams_compatibility` 复刻
  `cfeat/check-teams-compatibility!`。任一侧带
  `ephimeral/migration` 回 `restriction/migration-in-progress`；两侧
  features 去掉 `no-migration-features` 与 `default-features` 后必须
  互为子集，否则回 `restriction/team-feature-mismatch`，并带首个缺失
  特性与提示。之后按目标团队启用 features 逐一校验项目内文件的
  `check_file_features`。
- config：`ProjectCommands` 新增 `with_enabled_features`，server 传
  全局启用集；缺省空集让测试只按团队 features 计算。
- PG：`team_features` 读 live 团队；`project_file_features` 读项目下
  全部文件的 features；`move_project` 在一个事务里锁项目、
  取源团队全部项目 id、改 `team_id`、再执行
  `sql:delete-broken-relations`，清理跨团队的库引用。
- 测试：rpc 新增 4 条（成功移动、同团队、目标无编辑权、团队/文件
  不兼容）；`cargo test -p rpc --test projects move_project` 通过；
  workspace 983 passed + 66 ignored；fmt 与 clippy（all targets，
  `-D warnings`）通过。
- 已知偏差：审计事件与 webhook 未接；团队兼容检查沿用当前特性表，
  未跑 PG live。
- 提交：本批提交（见 `git log -1`）。

---

### 7.188 本轮（2026-12-01，第一百八十七批：backend-rust M90 create-file）

- 目标：补 `create-file`，让新建文件不再依赖 Java 后端。
- rpc：新增 `CreateFileCommands`、`FileCreateStore` 与 `NewFile`。
  `name` 上限 250，`project-id` 必填，`is-shared` 缺省 false。
  先查项目编辑权限（无权限按 Clojure 语义回
  `not-found/object-not-found`），再读团队 features、用
  `check_client_features` 校验客户端声明，并合并客户端带来的
  `no-migration` 特性。
- 数据：`default_file_data` 生成 `{:id :pages :pages-index :options}`
  与首屏 `Page 1`；页面内放 `uuid/zero` 的 Root Frame（含默认白色
  fill、selrect 与 points），`options` 写 `components-v2` 和
  `base-font-size "16px"`。整块用 `fdata::encode` 压成 v4 后入库。
- PG：新增 `PgFileCreateStore`。事务先锁项目行，再插 `file`
  （`revn=0`、`vern=0`、`version=67`、`features`）、主
  `file_data`（`type='main'`、`backend='db'`）、owner 的
  `file_profile_rel`，最后更新项目 `modified_at`。
- server：装配 `PgFileCreateStore`，复用同一份 `ProjectStore`。
- 测试：rpc 新增 2 条路由测试（默认页面与 owner、只读与超长名称）；
  `cargo test -p rpc --test files create_file` 通过；workspace
  979 passed + 66 ignored；fmt 与 clippy（all targets，
  `-D warnings`）通过。
- 已知偏差：团队 features 的并集回写、`files-per-project` 配额、
  迁移表、审计事件与 webhook 未移植；`file.data` 走新表不再写旧列；
  未做 PG live 测试。
- 提交：本批提交（见 `git log -1`）。

---

### 7.187 本轮（2026-12-01，第一百八十六批：backend-rust M89 头像上传与删除）

- 目标：补齐 `update-profile-photo` 与 `delete-profile-photo` 两个
  RPC，让设置页可以改头像。
- rpc：新增 `ProfileMediaStore`（写入头像桶并返回对象 id）与
  `ProfileSettingsStore::set_profile_photo`（锁 profile、touch 旧
  `photo_id`、写新 id 或置空）。上传只接受 JPEG、PNG、WebP，先做
  `validate-media-type!` 与 `validate-media-size!`；没有装配媒体存储时
  回 `restriction/media-storage-unsupported`。
- 图像：`media::profile_thumbnail` 解码原图，按短边缩放到 256，再从中
  心裁成 256x256，JPEG 质量 85；等价于 Clojure 的
  `:profile-thumbnail` 选项。
- 复用：`ThumbnailUpload`、`parse_thumbnail_upload` 与
  `validate_media_size` 从 `files` 命令改为 crate 内可见，避免两套
  上传解析。
- PG：`PgProfileSettingsStore::set_profile_photo` 在一个事务里
  `FOR UPDATE` 读 profile，touch 旧对象后写回新值；删除时把
  `photo_id` 置空。
- server：`StorageFileBlobs` 同时实现 `ProfileMediaStore`，写
  `Bucket::Profile`，内容为 `image/jpeg`，带 hash、touch 与去重。
- 测试：rpc 新增 4 条路由测试（上传后 256x256 JPEG 并链接、拒 GIF 与
  超限、无媒体存储、删除置空），media 新增 2 条（三种长宽比裁剪、非法
  输入）；profile 测试 13 passed；workspace 977 passed + 66 ignored；fmt 与 clippy
  （all targets，`-D warnings`）通过。
- 已知偏差：没有移植 EXIF 方向与 ICC 元数据；重编码会丢掉原图元数据；
  头像对象与图片压缩细节未和 ImageMagick 做逐字节对比。
- 提交：本批提交（见 `git log -1`）。

---

### 7.185 本轮（2026-12-01，第一百八十四批：backend-rust M87 file-gc 读存储后端）

- 目标：让 `file-gc` 处理 `offload-file-data` 搬进对象存储的
  `file_data` 行；此前这类文件会被整次跳过。
- worker：新增 `FileDataBlobReader` trait（按对象 id 读编码块），
  由 `lib.rs` 导出；处理器与服务接口不变。
- PG：`PgFileGc` 增加可选 blob reader。`sql:get-file` 与快照查询
  多取 `fd.metadata->>'storage-ref-id'`；新增 `load_file_data`
  统一解析三种后端：`legacy-db`/`db` 直接用行内字节，`storage`
  解析 UUID 后交给 reader。没有 reader 时仍跳过该文件；引用缺失或
  不是 UUID 时报错，让调度端次日重排。
- 清理顺序未变：媒体、旧缩略图、对象缩略图、分片标记；只是数据来源
  不再限于数据库内联块。
- server：`StorageFileDataWriter` 改名 `StorageFileDataBlobs`，同时
  实现 `FileDataBlobStore` 与 `FileDataBlobReader`；`task_services`
  只建一份实例，同时装配给 `file-gc` 与 `offload-file-data`。
- 测试：pg 新增 4 条 `load_file_data` 测试（内联、走 reader、
  无 reader 跳过、坏引用报错）；workspace 965 passed + 66 ignored；
  fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：未跑真实 PG + FS/S3 live 用例；storage 读失败按任务失败
  处理，靠次日调度重试，不做单文件局部降级。
- 提交：本批提交（见 `git log -1`）。

---

### 7.184 本轮（2026-12-01，第一百八十三批：backend-rust M86 file-gc 分片清理）

- 目标：补 `app/tasks/file_gc.clj` 的 `clean-fragments!`，标删不再被
  指针引用的 `file_data` 分片。
- PG：`PgFileGc` 在原有清理事务里追加
  `sql:mark-deleted-data-fragments`：按 `file_id` 取 `type = 'fragment'`
  且未删的行，`id` 不在指针集合内就写 `deleted_at`。
- 指针集合按 Clojure `feat.fdata/get-used-pointer-ids` 的口径：只看
  顶层 data map 的每个值与 `pages-index` 的每个值，是
  `penpot/pointer-map/v1` 指针就取其 UUID。与 Clojure 一致，快照数据
  不参与这一步；快照自己的分片由其 `file_change` 行和删除流程处理。
- 测试：pg 新增 2 条纯函数测试（已知位置的指针被收集、无指针文件
  回空集）；`cargo test -p pg --lib` 39 passed。
- 已知偏差：已删分片的实际行清除仍由 `objects-gc` 负责；未跑真实 PG
  live 用例。
- 提交：本批提交（见 `git log -1`）。

---

### 7.183 本轮（2026-12-01，第一百八十二批：backend-rust M85 offload-file-data）

- 目标：补 `app/tasks/offload_file_data.clj`，把库内编码块搬到对象存储。
- worker：新增 `OffloadFileDataTasks`、`FileDataBlobStore` 与
  `OffloadFileDataHandler`；处理器要求 UUID `file-id`，转交服务。
- PG：`PgFileDataOffload` 在单事务里取 `backend = 'db'` 且未删的
  `file_data` 行，逐条把 `data` 写入存储，再把行改成
  `backend = 'storage'`、`metadata = {"storage-ref-id": ...}`、
  `data = NULL`。存储写失败时事务回滚，已写 blob 留在 pending，
  由既有 storage GC 回收。
- server：`StorageFileDataWriter` 把内容写进 `file-data` 桶
  （带 `file-id`/`id` 元数据、touch、不去重），装配进
  `PenpotTaskServices`。
- 触发：`tiered-file-data-storage` 开启时，`file-gc` 清理成功后
  在同一事务入队 `offload-file-data`（优先级 10、延迟 1 秒、3 次
  重试），与 Clojure 一致；未开启时只做清理。
- 测试：worker 2 条处理器测试 + 1 条注册表贯通测试；workspace
  959 passed + 66 ignored；fmt 与 clippy（all targets，
  `-D warnings`）通过。
- 已知偏差：未加真实 PG + 对象存储的 live 用例；`file_data` 的
  `type` 列未参与筛选（Clojure 也不筛）；未处理存储写成功但
  blob 永久 pending 的对账。
- 提交：本批提交（见 `git log -1`）。

---

### 7.182 本轮（2026-12-01，第一百八十一批：backend-rust M84 file-gc 处理器）

- 目标：补 `app/tasks/file_gc.clj` 的清理主体。
- worker：新增 `FileGcTasks` 与 `FileGcHandler`。处理器要求 `file-id`
  为 UUID，`revn` 可选；服务返回是否真的清理了该文件。
- PG：`PgFileGc` 在单事务里 `FOR UPDATE OF f` 锁文件；`revn` 与任务
  属性不一致、文件已删或不存在时直接跳过。数据按 `file_data.backend`
  选择 `file.data` 或 `file_data.data`，用 `fdata::decode` 解码。
- 媒体集合按 Clojure `collect-used-media` 的口径汇总：页面与组件的
  每个 shape 取 `fill-image`、`metadata`、`fills[].fill-image`、
  `strokes[].stroke-image` 与 `content` 子树的 `fills`，再加
  `media` 的键。快照数据（含已删快照）也参与汇总，避免误删仍被
  快照引用的媒体。
- 清理：`file_media_object` 中标删不在集合内的行；`file_thumbnail`
  标删 `revn` 小于当前版本的行；`file_tagged_object_thumbnail` 按
  页面帧对象格式 `<file>/<page>/<frame>/{frame,component}` 标删
  未引用行；最后把 `file.has_media_trimmed` 置真并更新
  `modified_at`。
- 安全边界：文件或任一快照数据不在库内（storage 后端）时整次跳过，
  留待带对象存储的路径处理；解码失败按错误返回，交给任务记录。
- 测试：worker 2 条处理器测试；pg 3 条纯函数测试覆盖各位置的媒体
  引用、帧对象 id 与异常输入；workspace 956 passed + 66 ignored；
  fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：`binfile.cleaner`、已删组件与未引用 `file_data` 分片未
  清理（数据不改写），storage 后端跳过；未跑真实 PG live 用例。
- 提交：本批提交（见 `git log -1`）。

---

### 7.181 本轮（2026-12-01，第一百八十批：backend-rust M83 file-gc 调度器）

- 目标：补 `app/tasks/file_gc_scheduler.clj`，让闲置文件进入
  `file-gc` 队列。
- worker：新增 `FileGcSchedulerTasks` 与 `FileGcSchedulerHandler`。
  处理器读 `min-age` 任务属性（时长或毫秒整数），缺省时用装配传入的
  `file-clean-delay`；非法或负值直接失败，不调用服务。
- PG：`PgFileGcScheduler` 在单事务里按 Clojure 原查询取候选
  （`has_media_trimmed IS false`、`modified_at` 早于阈值、
  `deleted_at IS NULL`、`ORDER BY modified_at DESC` +
  `FOR UPDATE OF f SKIP LOCKED`），逐行入队 `file-gc`。
- 入队参数与 Clojure 一致：`{file-id, revn}`，优先级 10、
  `max_retries = 0`、延迟 10 秒，队列 `<tenant>:default`。
- cron：`file-gc-scheduler` 进入 `penpot_cron_entries`，每天
  02:00（`0 0 2 * * ?`）；任务名表由 13 条扩到 14 条。
- 配置：`file-clean-delay` 从待接入表提升为已知键，默认 `2d`。
- server：`WorkerRuntime` 抽出 `task_services` 函数装配适配器，新增
  `PgFileGcScheduler` 与默认 48 小时阈值。
- 测试：worker 新增 3 条处理器测试与 1 条注册表贯通测试；workspace
  951 passed + 66 ignored；fmt 与 clippy（all targets，
  `-D warnings`）通过。
- 已知偏差：`file-gc` 处理器尚未落地（下一批），因此此刻调度的任务
  会一直等待；未加真实 PG 的 live 用例。
- 提交：本批提交（见 `git log -1`）。

---

### 7.180 本轮（2026-12-01，第一百七十九批：backend-rust M82 登录失败锁定）

- 目标：补 `backend/src/app/auth/login_lockout.clj` 的登录锁定链路。
- RPC：`AuthCommands` 新增 `lockout: Option<Arc<dyn LoginLockout>>`。
  `login-with-password` 在 `is-blocked` 之后、密码校验之前读计数；
  命中阈值回 `rate-limit/account-locked`，带 hint 与剩余秒 `ttl`。
  密码失败时自增；达到阈值同样回 429。创建会话成功后清除计数。
- Redis：`server::RedisLoginLockout` 用
  `penpot.login-lockout.<profile-id>` 作键，值与 Clojure 一样是
  `count:window_start`；自增走同一条 Lua 脚本，原子写回并设
  `EX`。`locked()` 只读状态并按窗口判断是否过期。
- 失败策略：Redis 连接或命令出错时 `locked()` 回未锁定、
  `record_failure()` 回 `None`、`clear()` 只记日志，全部 fail-open，
  与 Clojure 一致。
- 配置：`login-lockout-max-attempts`（默认 5）与
  `login-lockout-window`（默认 15m）从待接入表提升为已知键。
  server 在 `account-lockout` flag 下校验阈值 >= 1、窗口 >= 60 秒，
  再连接 Redis 装配。
- 测试：rpc 新增锁定前拦截、连续失败达到阈值、成功登录清除计数
  3 条；server 新增窗口状态解析 2 条。workspace 947 passed +
  66 ignored；fmt 与 clippy（all targets，`-D warnings`）通过。
- 已知偏差：LDAP 登录未接锁定；未加真实 Redis 的 `#[ignore]` live
  用例。
- 提交：本批提交（见 `git log -1`）。

---

## 8. 开发环境备注（本机）

| 工具 | 状态 | 备注 |
| --- | --- | --- |
| Node | v24.21.0 | 与 `.nvmrc`（v24.21.0）一致 |
| pnpm | 12.6.0 | 可用；`frontend-nextjs` 用独立工作区，`storeDir: ../.pnpm-store` |
| 网络 | 可达 | 本轮 `pnpm install` 正常下载 `next@15.5.27` 等（早期修订的 40kB/s 限制不再适用） |
| Clojure CLI / JVM | 未确认 | S2（OpenAPI 快照）需要；解锁见下 |
| Rust | rustc/cargo 1.98.0；registry 走 `sparse+https://rsproxy.cn/index/`（crates.io 直连被 TLS 拦，`static.crates.io` 通） | axum 0.8.9 等关键依赖已在本地缓存；换机器先跑 `backend-rust/HANDOFF.md` §4 自检 |
| docker | 旧机器 **没有** `docker` 命令（`command not found`）；新机器由用户开启 devenv | C1–C4 采集依赖 devenv |
| PowerShell | 5.1 | 5.1 直接调 `apply_patch` 会吞掉参数里的换行与引号（报 "last line must be '*** End Patch'"）。可用做法：把补丁写进临时文件（`WriteAllText` + 单引号 here-string，LF、无 BOM），再用一个 node 小脚本 `spawnSync(codex.exe, ["--codex-run-as-apply-patch", patch])` 传参 |

- 行尾/编码：`.editorconfig` 要求 LF + UTF-8 + 末尾换行；本轮所有新文件遵循。
- `/assets` 反代：`fs` 存储下后端只回空 204 + `x-accel-redirect`，dev 要设
  `PENPOT_ASSETS_ORIGIN=http://localhost:9001`（compose 里的 frontend nginx）才看得到头像与缩略图。
- exporter 联调：`PENPOT_INTERNAL_URI` 与 `PENPOT_PUBLIC_URI` 都指 `http://localhost:9001`（frontend nginx），字体（`/internal/gfonts/font/*`、`/fonts/*`）与 asset（`/assets/by-id/*`）由它提供；指 `:6060` 后端时导出照旧回 200，但字体全部 404，产物里才会看出来。
- 本机 docker 端口：backend `:6060`、frontend nginx `:9001`、mailcatch `:1080`；
  postgres 本轮实测在 `127.0.0.1:5432`（WSL relay，`5433` 未监听）。外壳 dev
  server 默认跑在 `:3450`（早期几轮因端口被占自动落到 `:3451`），Rust `server`
  跑在 `:6061`。
- `rewrite.md` 已入库（`git ls-files rewrite.md` 可见），随每轮的 `:books:` 文档提交更新。
- S2 解锁：装好 Clojure CLI 后用 `enable-backend-openapi-doc` flag 起后端抓
  `GET /api/main/doc/openapi.json`（`/api/openapi` 与 `/api/_doc` 只是重定向），或用 devenv 容器；
  S1/S4 不依赖运行时，S3/S5 需要活的 PG / 已登录会话。

---

（本计划以 archify 架构图为事实来源；如仓库结构变化，先更新架构图再回填本文。）



