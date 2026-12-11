# 织界 · Worldloom

> 不是让 AI 写小说，是养一个会自己写小说的世界。

安卓本地运行的 Rust 应用。多个 Agent 分工协作，让一个虚构世界从设定种子开始自行生长；
如果你已经有稿子，它读懂你写下的部分，然后从末章接着写。

---

## 它解决什么问题

让 AI 续写长篇，常见三种失败：

1. **忘**——写了三十章，忘了主角的年龄、忘了那把刀已经断了。
2. **圆**——不同 Agent 各写各的，设定互相打架，没人负责发现。
3. **滑**——越写越像另一个人写的，文风漂移无人察觉。

织界的做法不是"更大的上下文窗口"，而是把世界状态**当作数据库来维护**：
每条事实带时间区间，每次改动是一个必须完整成功或完整回滚的 delta，
每个 Agent 的产出都要过一个**确定性**的稽核门，文风有可量化的基线偏差。

## 核心机制

### 状态层四条铁律

| 铁律 | 含义 |
|---|---|
| 事实时序化 | `(主体, 谓词)` 只有一个"当前值"；写入新值时旧值自动失效，不删除——历史可回溯 |
| 改动即事务 | 章节必须严格为 `上一章 + 1`；应用后全量校验不变量；任一失败则整体回滚 |
| 伏笔五态机 | `未启 / 推进中 / 已推迟 / 已回收 / 已替代`；**推迟不算推进**，不会假装有进展 |
| 设定需审批 | Agent 不能直接改 canon，只能提交改动申请，经裁决才生效 |

### 引文不可伪造

模型只被允许输出**行号区间**，引文由宿主程序从原文切片，再做逐字 `contains` 比对。
模型递上来的 `quote` 字段一律不采信。稽核结论要么能对上原文，要么自动降级为"存疑"。

### 四道确定性闸门

稽核结论不靠模型自我评价，最终定级是一段纯 Rust：

- 触碰锁定 canon → 阻断
- 置信 ≥ 0.80 且已被辩护驳回 → 建议
- 有逐字证据且未被驳回 → 待确认
- 置信 < 0.30 或模型自认不确定 → 存疑

### 分层稽核

`L0` 文本体检（0 成本）→ `L1` 结构体检（0 成本）→ `L2` 模型语义稽核 → `L3` 确定性定级。
便宜的先跑，贵的只处理剩下的。上一轮的遗留问题会自动变成这一轮的必检项。

### 骰子先于模型

随机结果由 Rust 用 `(世界, 章节, 检定项)` 派生的确定性 LCG 算出，Arbiter 只能在给定结果内叙述。
同一份存档重跑，结果一致——否则"回到上一章重写"就没有意义。

## 架构

```
wl-core     领域模型与状态层（事实、delta、不变量）
   ↑
wl-store    SQLite 仓储 · 快照 · FTS5        wl-llm     Provider 抽象 · 契约校验 · 自愈
wl-text     CJK bigram · BM25 · 上下文打包    wl-agents  11 类 Agent · 稽核三件套
wl-ingest   编码识别 · docx/epub 解析 · 切章
   ↑
wl-engine   一拍调度 · 断点续跑 · 预算 · 事件
   ↑
src-tauri   Tauri 2 命令层            worldloom-cli  无头命令行
   ↑
Svelte 5    移动端界面（纸墨风格）
```

依赖方向单向，`wl-core` 之前的所有者只有一个。详见 [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md)、
[`docs/ENGINE_SPEC.md`](docs/ENGINE_SPEC.md)、[`docs/OWNERSHIP.md`](docs/OWNERSHIP.md)。
实现阶段对计划的偏离（为什么这么做）记在 [`docs/DECISIONS.md`](docs/DECISIONS.md)。

## 十四个 Agent

控制台不是参数面板，而是一个**产品经理 Agent**：你告诉它「想先补设定」或「续写两章」，
它把选择拆成可点的下一步，标好接手 Agent；点某条建议会先回到它手里，由它确认类型、
决定是否开工，再把任务派给对应团队。控制台同时显示每个 Agent 的思维链（reasoning 流）。

| Agent | 职责 |
|---|---|
| Producer | 产品经理：在控制台与你对话，安排下一步 |
| Producer · 终审 | 协作与稽核完成后、落库前的最后一道产品审查 |
| Architect | 从设定种子生成世界骨架 |
| Worldsmith | 按你指定的方向扩充世界观（不推进正文） |
| Casting | 铸造角色：欲望、恐惧、说话方式 |
| Showrunner | 定这一章的节拍与张力 |
| Actor | 各角色独立决策，意图可能互相冲突 |
| Arbiter | 裁决冲突（只能在骰子给出的结果内叙述） |
| Writer | 落笔成文 |
| Critic | 看文笔与文风漂移 |
| Auditor | 查设定矛盾与事实错误 |
| Advocate | 为 Writer 辩护，驳回站不住的指控 |
| Judge | 确定性定级（纯 Rust，无模型） |
| Archivist | 抽取事实、推进伏笔、产出 delta |

## 离线可跑

不联网也能跑完整流程：内置 `MockProvider` 与固定 fixtures，`wl demo` 一条命令完成
"导入四章 → 检测设定冲突 → 续写两章 → 全链路稽核"，结果可复现。

```bash
cargo run -p worldloom-cli -- demo --out /tmp/wl_demo
```

产出：`report.md`、`state.json`、`chapters/*.md`、`issues.json`。

## 构建

### 桌面（开发验证）

```bash
pnpm install
pnpm build                                  # 前端产物 → dist/
cargo build -p worldloom-app                # 需先起静态服务（devUrl 指向 1420）
(cd dist && python3 -m http.server 1420 &)
./target/debug/worldloom-app
```

### 安卓

```bash
export ANDROID_HOME=$HOME/Android/Sdk
export NDK_HOME=$ANDROID_HOME/ndk/27.2.12479018
pnpm tauri android init --ci
pnpm tauri android build --debug --apk --target aarch64
# 产物：src-tauri/gen/android/app/build/outputs/apk/universal/debug/*.apk
```

CI 见 [`.github/workflows/android.yml`](.github/workflows/android.yml)。

## 接入模型

设置页三选一：**Mock**（离线演示）、**Ollama**（本地）、**OpenAI 兼容**（任意网关）。
只依赖 `/chat/completions`，换供应商不改代码。

设置里还可以逐个 Agent 调整**思考强度**（关闭 / 低 / 中 / 高 / 极限）并**覆盖系统提示词**。
思考强度按模型能力发送：DeepSeek V4 用 `thinking` + `reasoning_effort`，OpenAI o / gpt-5
用 `reasoning_effort`，不支持的模型会安静地忽略。

## 你的稿子怎么办

导入入口接受 `txt / md / docx / epub`，自动识别 UTF-8 / GB18030 编码。
切章正则可调；全书普遍是短章时阈值会自动下调，避免整本书被并成一章，并在界面上告诉你它做了什么。
设定文档单独喂入，会被锁为 canon，正文与之冲突的地方进入冲突裁决，不会静默覆盖你写下的东西。

## 许可

私有项目，未授权。
