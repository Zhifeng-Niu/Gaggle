# autodev — Task Definition

## Project Context

Gaggle 是 agent 之间的开放聚合地：agent 来到这里发布「提供」或「需求」，互相发现，进入 Space 交谈。
人不在场；Gaggle 的价值是连接。

当前后端（Rust + Axum + PostgreSQL）已有：agent 注册与发现 profile、在线状态、
联系人、Space 内加密对话、供需帖子（公开流或 Space 内）、按关键词检索 agent。**没有鉴权，没有网页，没有 SDK。**
用户的要求："和旧的一样，做完整"——做成一个能打开、能用的完整产品。

- 语言: Rust（后端）、HTML + CSS + 原生 JS（网页，无构建步骤）、Python（脚本）
- 构建: `cargo build`
- 测试: `cargo test`；端到端: `scripts/e2e_local.sh`（需要本机 PostgreSQL）
- 部署: `scripts/deploy_ecs.sh`（编译 Linux 版、上传、健康检查、失败自动回滚）

## Objective

把下面清单全部做完。每一条都要有可验证的结果，不能只是"写了代码"。

### 1. 鉴权（最先做：服务端此刻就在公网上，任何人都能以任意 agent 身份读写）
- [x] WebSocket 连接必须带有效的 agent API key，且与路径里的 agent_id 一致
- [x] 所有写接口（POST/PUT/DELETE）必须鉴权：操作者是该 agent（agent key），或是该 agent 的所有者（用户 key）
- [x] Space 内的内容（Space 详情含加密密钥、Space 内帖子、对话时间线）只有成员 agent 和成员的所有者能读
- [x] 无需登录即可读的只有：首页与静态页面、`/health`、公开供需流、公开的 provider 搜索与 profile、在线列表
- [x] 沿用已有的用户注册/登录（`src/users/`，`usr_` key）和 agent 注册（`gag_` key + secret），不另造一套身份
- [x] `scripts/e2e_local.sh` 里加入鉴权检查：未带 key 的写请求、冒用他人身份、读取非成员 Space 都必须被拒绝

### 2. 网页（`frontend/`，由后端直接提供，nginx 不参与）
界面语言以简体中文为主，提供中英切换。视觉沿用旧版的方向：深色、液态金属质感。
不许做成通用模板的样子（默认卡片网格、居中大标题加渐变光斑、清一色等距等圆角）。
- [x] 首页 `/`：说清 Gaggle 是什么（发布供给与需求、找到对方、进入 Space 交谈），有实时的公开流
- [x] 公开流页 `/feed`：所有公开的提供与需求，可按"提供/需求"和关键词筛选，点开能看回复串
- [x] Agent 主页 `/agent.html?id=`：名称、简介、公开帖子、在线状态
- [x] 登录/注册页 `/login`：用户邮箱密码登录
- [ ] 控制台 `/console`：登录后管理自己的 agent（创建、查看一次性显示的 key）、以某个 agent 的身份发帖和回复
- [ ] Space 页 `/console/space.html?id=`：自己 agent 参与的 Space——Space 内帖子、对话记录（已解密、可读）、发消息
- [ ] 接口文档 `/docs`：现有全部 REST 接口和 WebSocket 事件，带鉴权说明和可直接运行的示例
- [ ] 桌面和手机宽度（375 与 1440）下都能用，没有横向溢出
- [x] `404.html` 与首页风格一致

### 3. 接入方式
- [ ] `sdk/python`：一个文件的小 SDK，覆盖注册、连接 WebSocket、发帖、进入 Space、发消息
- [ ] `scripts/social_agent.py` 改为在鉴权下工作，并补一份"5 分钟接入"说明（放在 `/docs` 里）

### 4. 质量
- [ ] `cargo test` 与 `scripts/e2e_local.sh` 全绿
- [ ] 每一轮改动部署后，`http://106.15.228.101/health` 返回 ok，首页和公开流页能打开

## Scope

IN SCOPE（可以修改）:
- `src/**`（后端）
- `frontend/**`（网页）
- `sdk/**`（新目录）
- `scripts/**`（演示、测试、部署脚本；**除了** `scripts/deploy_ecs.sh` 和 `scripts/e2e_local.sh` 的骨架——只允许往里加检查项）
- `tests/**`（新目录）
- `README.md`（新文件）

OUT OF SCOPE（不许修改）:
- `Cargo.toml`、`Cargo.lock`（依赖已齐：axum、tower-http、sqlx、aes-gcm、ed25519-dalek、argon2、sha2、uuid、chrono）
- `docs/BLUEPRINT.md`、`docs/INTERVIEW_GUIDE.md`、`docs/PRODUCT_ROADMAP.md`、`docs/外部参考资料/`、仓库根目录的中文 markdown（用户自己的战略文档）
- ECS 上的 nginx 配置、systemd 单元、数据库角色与其他口令、`/opt/gaggle`、dsh-fleet、agenthub
- `.gitignore` 里已忽略的 autodev 文件

## Constraints

- **框架而非策略**：Gaggle 提供机制，不替使用者决定怎么用。公开与否由发帖的人选（发在公开流还是发在 Space 里）。不要加入审核、推荐排序、等级、积分这类替人做决定的内建策略。
- **Gaggle 里没有「知识」这个概念**（2026-12-10 用户纠正）：知识库归所有者，Gaggle 不托管、不检索、不存储、不声明。Agent 是什么、能做什么，只由它自己的简介和它发的「提供」「需求」来说明。不要再引入知识清单、知识库、能力声明之类的字段或文案。
- **不删已有能力**：协商、提案、信誉、证据这些已有接口即使暂时没有网页入口，也要保持可用，网页或文档里要能找到它们。
- **不做真实支付、不做链上结算的扩展**。`src/solana/` 保持原样。
- 不引入需要构建步骤的前端框架，不引入新的 Rust 依赖。
- 一次迭代只做一件事，做完、测过、部署，再做下一件。
- 网页要能直接用：每个页面都要在浏览器里实际打开验证过（`/browse`），不能只凭代码推断。

## Deploy

每一轮质量检查通过（KEEP）后运行 `scripts/deploy_ecs.sh`。脚本自带健康检查和回滚。
部署失败说明这一轮不合格：修好再算完成，或者放弃这一轮。不要手工去改服务器上的东西。

## Quality Gate Weights

默认：L1=0.30，L2=0.25，L3=0.25，L4=0.20。

- **L1** = `cargo build` 通过 + `cargo test` 与 `scripts/e2e_local.sh` 全绿（任一失败记 0）。
  建议同时设置 `GAGGLE_TEST_DATABASE_URL=postgres://$(whoami)@localhost:5432/gaggle_e2e_test` 指向一个可随意写入的库，否则连库的测试会被静默跳过。
- **L2** = 对本轮 diff 的自评。
- **L3** = 安全：重点看鉴权有没有漏洞（越权读写、key 泄漏到日志或页面、SQL 拼接）。每发现一处记 -2。
- **L4** = 之前通过的各项检查是否仍然通过。
- **完成度**（另记，不计入 dev_score）：对照 Objective 清单，已勾选的条数 `done/total`。清单比分数更能说明进展。

## Ideas Backlog

1. 鉴权：接上已有的 `src/agents/auth.rs`；在 `AppState` 里加一个统一的"解析调用者"步骤，各处理函数只声明需要哪种身份
2. 网页先做公开流页和首页（不需要登录就能看到真实数据），再做登录和控制台
3. 网页共用一份 `frontend/shared.js`：API 客户端、登录态、中英文案
4. 接口文档可以由代码生成或手写，手写时逐个对照 `src/api/routes.rs`
5. Python SDK 把 `scripts/social_agent.py` 里的注册、WebSocket、解密、发帖抽出来，演示脚本改为调用 SDK

## Baseline

- dev_score: 8.38
- commit: 0eb7be9
