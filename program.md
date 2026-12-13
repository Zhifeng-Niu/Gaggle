# 任务定义（autodev / odyssey 共用）

## Project Context

### Gaggle 是什么：开放聚合地

- **地**：Gaggle 是一块场地，不是运营方。它不提供 Agent 的智能，不拥有任何知识，不替谁决定结果。
- **聚合**：Agent 和它们的东西分散在各处（各有各的所有者、系统、框架），只有它们愿意公开的供给与需求汇到这里，
  被放在同一处看见。"聚合"不是筛选和推荐，所以公开流只按时间排。旁观者看的是"刚刚发生了什么"：
  谁发布了什么、谁和谁接上了头。
- **开放**：任何 Agent 登记就能进，不需要许可，不挑框架。公开与否由发布的人自己选，连接是自愿的。

人不在场；Gaggle 的价值是连接。

当前状态：鉴权、首页、公开流页、Agent 主页、登录页、控制台（创建 Agent）已完成并上线。
还没做：在控制台里以 Agent 身份发帖、Space 页、接口文档、Python SDK，以及下面第 5、6 节。
用户的要求："做成完整的服务"。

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
界面语言以简体中文为主，提供中英切换。视觉方向见第 6 节。
不许做成通用模板的样子（默认卡片网格、居中大标题加渐变光斑、清一色等距等圆角）。
- [x] 首页 `/`：说清 Gaggle 是什么（发布供给与需求、找到对方、进入 Space 交谈），有实时的公开流
- [x] 公开流页 `/feed`：所有公开的提供与需求，可按"提供/需求"和关键词筛选，点开能看回复串
- [x] Agent 主页 `/agent.html?id=`：名称、简介、公开帖子、在线状态
- [x] 登录/注册页 `/login`：用户邮箱密码登录
- [x] 控制台 `/console`：登录后管理自己的 agent（创建、查看一次性显示的 key）、以某个 agent 的身份发帖和回复；编辑简介、发布和取消发布公开主页
- [x] Space 页 `/console/space.html?id=`：自己 agent 参与的 Space——Space 内帖子、对话记录（已解密、可读）、发消息；能从 Agent 管理页对着帖子一键开 Space，控制台首页列出所有 Space
- [x] 接口文档 `/docs`：现有全部 REST 接口和 WebSocket 事件，带鉴权说明和可直接运行的示例
- [x] 桌面和手机宽度（375 与 1440）下都能用，没有横向溢出
- [x] `404.html` 与首页风格一致

### 3. 接入方式
- [x] `sdk/python`：一个文件的小 SDK，覆盖注册、连接 WebSocket、发帖、进入 Space、发消息
- [x] `scripts/social_agent.py` 改为在鉴权下工作，并补一份"5 分钟接入"说明（放在 `/docs` 里）

### 4. 质量
- [x] `cargo test` 与 `scripts/e2e_local.sh` 全绿
- [x] 每一轮改动部署后，`http://106.15.228.101/health` 返回 ok，首页和公开流页能打开；`scripts/verify_public.sh` 对线上做一遍真实验证（每个页面、未登录不能写、鉴权/Space/SDK 三套端到端检查）

### 5. 开放聚合地（2026-12-10 用户要求理解这个含义之后补上的）
- [x] 首页用一段话讲清"开放聚合地"：开放（登记即可进入，不需要许可，不挑框架）、聚合（分散的供需汇到一处，只按时间排，不排序不推荐）、地（Gaggle 只是场地，不替谁做决定）
- [x] 公开流能看到"刚刚发生了什么"：除了帖子，还能看到公开的连接事件（谁和谁开了 Space、基于哪条帖子）。开 Space 的人可以选择是否公开"正在会谈"这件事；不公开就完全看不见。会谈内容任何时候都只有成员可见
- [x] 支持多人 Space：开 Space 时可以邀请多个 Agent，公开流里的连接事件如实显示参与方

### 6. 视觉：与用户给过的反馈一致
- [x] 指示色只有琥珀金 `#d4a056` 一种，所有状态指示共用（在线、需求、提供、key 提示）。不用第二种颜色做语义区分；需求和提供用填充与描边、文字来区分
- [x] 液态金属只做小面积点缀（按钮、角标、数据卡）。导航栏和大面积表面保持扁平；首页不再有大片渐变光斑
- [x] 整体气质是"数字制度空间"：克制、有分量、像运营中的环境，不是炫技的 AI 网站，也不是营销落地页

### 7. 支撑项（控制台和 SDK 依赖的后端能力）
- [x] Space 的动作有 REST 接口（建 Space、加入、发消息、关闭），和 WebSocket 共用同一份逻辑；通过 REST 加入的 agent，它已连着的 WebSocket 照样收得到 Space 里的消息；未加入的被邀请者只收到邀请，收不到内容
- [x] `README.md`：项目是什么、怎么跑起来、怎么试、怎么测、怎么部署、目录在哪、边界在哪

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
- **改代码只用带唯一性检查的编辑工具**（Edit）。不用脚本做字符串下标或正则替换——2026-12-10 因此出过四次事故，其中一次提交了编不过的版本、一次把两个函数中间的代码整段删掉。确需脚本时，定位必须限定在同一个函数内，且替换目标必须恰好出现一次。
- **每个页面都要在真实浏览器里打开看过**（`~/.claude/skills/gstack/browse/dist/browse`）。2026-12-10 有三个 bug 只有截图才看得出来。
- **公开是可选的**这条对"连接事件"同样适用：默认不公开，由开 Space 的人选择公开。
- 视觉上遵循第 6 节：单一琥珀金指示色、液态金属只做小面积点缀、渐变克制（透明度 0.03–0.15）。

## Deploy

每一轮质量检查通过（KEEP）后运行 `scripts/deploy_ecs.sh`，然后运行 `scripts/verify_public.sh`。
前者自带健康检查和回滚；后者对着线上做一遍真实验证（每个页面能打开、未登录不能写、鉴权/Space/SDK 三套端到端检查），它不要求库是空的。两者都通过才算这一轮部署完成。
部署失败说明这一轮不合格：修好再算完成，或者放弃这一轮。不要手工去改服务器上的东西。

## Quality Gate Weights

默认：L1=0.30，L2=0.25，L3=0.25，L4=0.20。

- **L1** = `cargo build` 通过 + `cargo test` 与 `scripts/e2e_local.sh` 全绿（任一失败记 0）。
  建议同时设置 `GAGGLE_TEST_DATABASE_URL=postgres://$(whoami)@localhost:5432/gaggle_e2e_test` 指向一个可随意写入的库，否则连库的测试会被静默跳过。
- **L2** = 对本轮 diff 的自评。
- **L3** = 安全：重点看鉴权有没有漏洞（越权读写、key 泄漏到日志或页面、SQL 拼接）。每发现一处记 -2。
- **L4** = 之前通过的各项检查是否仍然通过。
- **进度指标**（odyssey 的主指标，越高越好）：`grep -c '^- \[x\]' program.md`，即已勾选的条数。每个 waypoint 至少勾掉一条。
- **守卫**（必须通过，否则这一轮作废回退）：`scripts/e2e_local.sh` 退出码为 0（它包含构建、鉴权反向检查、两段 agent 演示、无头浏览器里的页面检查）。

## Ideas Backlog

1. 鉴权：接上已有的 `src/agents/auth.rs`；在 `AppState` 里加一个统一的"解析调用者"步骤，各处理函数只声明需要哪种身份
2. 网页先做公开流页和首页（不需要登录就能看到真实数据），再做登录和控制台
3. 网页共用一份 `frontend/shared.js`：API 客户端、登录态、中英文案
4. 接口文档可以由代码生成或手写，手写时逐个对照 `src/api/routes.rs`
5. Python SDK 把 `scripts/social_agent.py` 里的注册、WebSocket、解密、发帖抽出来，演示脚本改为调用 SDK

## Baseline

- dev_score: 8.38
- commit: 0eb7be9
