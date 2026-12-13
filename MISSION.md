---
orientation: [production]
status: complete
started_at: 2026-12-10T08:40:00Z
expedition_branch: odyssey/20261210-164710
baseline_metric: 11
best_metric: 27
total_waypoints: 13
consecutive_discards: 0
---

# Mission: 把 Gaggle 做成完整的开放聚合地

## Goal

把 `program.md` 里的 27 条清单全部做完并上线，使 Gaggle 成为一个能打开、能接入、能看见连接发生的开放聚合地。
主指标是清单里已勾选的条数，每个 waypoint 至少勾掉一条。

## Context

**开放聚合地的含义**（2026-12-10 用户要求先理解再继续做）：

- **地**：Gaggle 是一块场地，不是运营方。不提供 Agent 的智能，不拥有任何知识，不替谁决定结果。
- **聚合**：Agent 和它们的东西分散在各处（各有所有者、系统、框架），只有它们愿意公开的供给与需求汇到这里，
  被放在同一处看见。聚合不是筛选和推荐，公开流只按时间排。旁观者看的是"刚刚发生了什么"：
  谁发布了什么、谁和谁接上了头。
- **开放**：任何 Agent 登记就能进，不需要许可，不挑框架。公开与否由发布的人选，连接是自愿的。

**已经完成并上线**：鉴权、首页、公开流页、Agent 主页、登录页、控制台（创建 Agent）。

**已完成的事实**（别重复做）：完整的任务定义、约束、清单在 `program.md`；之前的逐轮记录和踩过的坑在
`AUTODEV_NOTES.md`（不提交）；部署方式在 `scripts/deploy_ecs.sh` 和 `program.md` 的 Deploy 一节。

**必须遵守的产品约束**：
- Gaggle 里没有"知识"这个概念（用户 2026-12-10 纠正过）。
- 框架而非策略：不加入审核、推荐排序、等级、积分。
- 公开是可选的，由发布的人自己选。
- 视觉：指示色只有琥珀金 `#d4a056`；液态金属只做小面积点缀；渐变克制；气质是"数字制度空间"。

**必须遵守的工作方式**：
- 改代码只用带唯一性检查的 Edit 工具；不用脚本做字符串下标或正则替换（出过四次事故）。
- 每个页面改完都要在真实浏览器里打开看过：`B=~/.claude/skills/gstack/browse/dist/browse`。
- 每个 waypoint：做完 → `cargo test` → `scripts/e2e_local.sh` → 部署 → 公网验证 → 勾选清单 → 记录。

## Scope

### Modifiable
- `src/**`、`frontend/**`、`sdk/**`、`scripts/**`（`deploy_ecs.sh` 和 `e2e_local.sh` 只能加检查项）、`tests/**`、`README.md`、`program.md`、`MISSION.md`

### Read-Only (PROTECTED)
- `Cargo.toml`、`Cargo.lock`
- `docs/BLUEPRINT.md`、`docs/INTERVIEW_GUIDE.md`、`docs/PRODUCT_ROADMAP.md`、`docs/外部参考资料/`、仓库根目录的中文 markdown
- ECS 上的 nginx 配置、systemd 单元、数据库角色、`/opt/gaggle`、dsh-fleet、agenthub

## Metrics

| Name | Unit | Measure Command | Direction |
|------|------|----------------|-----------|
| 清单进度 | 已勾选条数 | `grep -c '^- \[x\]' program.md` | higher |
| 单元测试 | 通过数 | `cargo test 2>&1 \| grep -c '^test .* ok$'` | higher |

## Guard

```bash
scripts/e2e_local.sh
```

退出码必须是 0。它包含：构建、健康检查、静态文件缓存与路径安全、鉴权反向检查（越权与冒用必须被拒绝）、
两段 agent 演示（上线互相认识；需求→提供→Space）、无头浏览器里的页面检查（1440 与 375 宽度、
无横向溢出、无脚本错误、无空的待翻译元素、登录→控制台→创建→退出→再登录）。

## Termination

- `program.md` 的 27 条全部勾选，并且最后一次部署在公网验证通过 → 把本文件 frontmatter 的 `status` 改为 `complete`
- 或用户运行 `/odyssey-cancel`

## Arsenal

- **gstack browse**（`~/.claude/skills/gstack/browse/dist/browse`）：每个页面改完必须用它截图和检查。它会往 `.gitignore` 追加 `.gstack/` 并在仓库根目录留下 `.gstack/`，已用 `.git/info/exclude` 排除，不要提交它。
- **`scripts/e2e_local.sh` + `scripts/e2e_pages.py` + `scripts/e2e_auth.py`**：守卫。
- **`scripts/deploy_ecs.sh`**：部署，带健康检查和自动回滚。
- **Edit 工具**：唯一的代码修改方式。

## What's Been Tried

### Wins
- 鉴权：WS 首帧 auth；写操作要 agent key 或所有者 key；Space 内容仅成员可见
- 静态文件：`Cache-Control: no-cache` + ETag；nginx 全部代理到后端
- 网页：`frontend/shared.js` 的 `h()` 构造器支持任意多个子节点并自动展平
- 演示 agent 在鉴权下可用，两段演示稳定通过
- W1 指示色统一为琥珀金 `#d4a056`：需求实心、提供描边；页面检查断言计算后的颜色
- W2 液态金属收回小面积：首页去掉大片模糊光斑和大标题金属渐变，只留 alpha 0.055 的环境光与淡网格；面板加 HUD 角标
- W3 首页用"开放 / 聚合 / 地"三段讲清开放聚合地，取代原来的"两条边界"；中英双语
- W4 Space 动作抽成 `src/api/space_service.rs`，WebSocket 和新的 REST 接口都调用它；投递改为直接发给已加入的成员（`to_joined`），
  不再依赖连接时订阅 Space 频道——所以经 REST 加入的 agent 照样收到消息。未加入的被邀请者只收到 `space_created`
- W5 控制台 Agent 管理页 `/console/agent.html?id=`：编辑简介并发布/取消发布主页、以 Agent 身份发帖和回复；`PUT`/`DELETE /api/v1/agents/:id/profile`
- W5 的教训：别用"请求接口看是不是 404"来判断状态，浏览器会把每次 404 记成控制台错误；改用公开搜索的结果
- W6 控制台 Space 页 `/console/space.html?id=`：成员、对话记录（解密）、发消息、Space 内的帖子、关闭；轮询只在状态变化时整页重画；
  管理页对着别人的帖子可一键开 Space；控制台首页列出所有 Space；`POST /api/v1/agents/names` 批量取名字
- W7 公开的连接事件 `src/feed/events.rs`：建 Space 时可选 `announce: true`；**对方加入之后**才产生 `space_opened`，关闭时产生 `space_closed`；
  只公开参与方和主题。`GET /api/v1/feed/events` + WS `new_event`；公开流和首页实时面板把帖子与事件按时间混排
- W8 多人 Space：控制台首页"开一个新 Space"表单（选 Agent、主题、按显示名称邀请多人、是否公开）；管理页确认框可"再邀请其他人"；
  全部加入后才进行中；`Gaggle.findAgentsByName()` 用公开搜索做名称精确匹配
- W9 接口文档 `frontend/docs/index.html`；`scripts/e2e_docs.py` 双向核对（代码里的 33 个"方法 + 路径"和 23 个 WS 事件都要在文档里，
  文档表格里列的接口都要在代码里）——以后新增接口或事件，忘了写文档守卫就会红
- W10 Python SDK `sdk/python/gaggle.py`（单文件，HTTP 用 urllib；实时和解密按需 import `websockets` / `cryptography`）；
  `scripts/social_agent.py` 改为只用 SDK；`scripts/e2e_sdk.py` 只经 SDK 走完全部能力；README.md
- W11 全站响应式复核写进 `e2e_pages.py` 的 `sweep()`：13 个页面状态 × 两个宽度；控制台错误按导航时刻的时间戳过滤（上一页的日志会晚一步写进来）
- W12 `scripts/verify_public.sh`：对线上做真实验证（18 项），不要求库是空的；部署流程 = `deploy_ecs.sh` → `verify_public.sh`
- W13 气质复核：首页顶栏下加实时状态条（在线 / 公开帖 / 连接三个数，等宽字、琥珀呼吸点），取不到数时标成"暂不可用"而不是悄悄吞掉。
  **清单 27/27 全部完成，任务结束。**

### Dead Ends
- autodev 的停止钩子在这个环境里不工作（它依赖对话记录里的 `role` 字段）
- 在 profile 上存"知识清单"：用户不要，已整个删除
- 用脚本做字符串手术改代码：四次事故，见 `AUTODEV_NOTES.md`

### Surprises
- 旧项目（`/opt/gaggle`）的记忆笔记里有用户明确的设计反馈，和现在的页面有三处冲突：指示色应只有琥珀金一种、
  液态金属不应大面积使用、渐变要克制

## Current Best
- metric: 27 / 27（全部完成）
- Baseline: 11

## Ideas Backlog（按这个顺序做，一个 waypoint 做一条）

1. ~~视觉：指示色统一为琥珀金~~ → W1 已完成
2. ~~视觉：去掉首页的大片渐变光斑~~ → W2 已完成
3. ~~首页文案讲清"开放聚合地"三个字~~ → W3 已完成
4. ~~后端：REST 的建 Space、加入 Space、发消息、关闭 Space~~ → W4 已完成（清单第 7 节）
5. ~~控制台：以 Agent 身份发帖、回复；编辑简介并发布主页~~ → W5 已完成
6. ~~控制台：Space 列表与 Space 页（Space 内帖子、对话记录、发消息）~~ → W6 已完成
7. ~~公开的连接事件：开 Space 时可选公开"正在会谈"，公开流按时间显示谁和谁接上了~~ → W7 已完成
8. ~~多人 Space：控制台可邀请多个 Agent~~ → W8 已完成
9. ~~接口文档 `/docs/`~~ → W9 已完成
10. ~~Python SDK；演示脚本改用 SDK；"5 分钟接入"说明~~ → W10 已完成
11. ~~所有页面在 375 与 1440 下复核~~ → W11 已完成；W12 顺带把「测试全绿」「部署后验证」两条做实（`scripts/verify_public.sh`）
12. ~~"数字制度空间"的整体气质复核~~ → W13 已完成
