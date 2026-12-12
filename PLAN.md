# Worldloom（织界）实施计划

> 一个跑在 Android 手机上的多 Agent 小说引擎：你给一个念头，它自己长出角色、势力、矛盾，然后一章一章写下去。
> 如果你已经有自己的小说和设定，它接管你的世界，接着往下写，而不是从零重来。

- 版本：**plan v1.2（源码级修订）**
- 日期：2026-12-06
- 形态：Android 原生 APK（Tauri 2），完全本地运行，无自有服务器
- 项目路径：`/workspace/worldloom`

**v1.2 说明**：本版不是 README 转述。以下设计来自对 5 个开源项目、20 个关键文件的源码阅读（合计约 3200 行），
引用的文件路径均可复核。上一版有 4 处设计被源码证伪或明显不足，已重写，见 §13。

---

## 1. 产品定义

### 1.1 一句话

**不是"让 AI 写小说"，而是"养一个会自己写小说的世界"——或者接管你已经在养的那个。**

### 1.2 两条入口，同等重要

| 入口 | 用户状态 | 系统行为 |
|---|---|---|
| **A. 从零孵化** | 只有一个念头，或几张角色卡 | Architect 生成世界骨架 → Casting 补角色 → 自治循环开始跑 |
| **B. 接管续写** | 已写 3 章到 30 万字，有自己的设定 | 导入 → 逆向重建世界状态 → 设定体检 → 从末章接着写 |

> 有 OC 的人大多已经有东西了。**入口 B 不是附属功能，是主路径之一。**

### 1.3 与普通 AI 写作工具的区别

| 维度 | 普通工具 | Worldloom |
|---|---|---|
| 驱动方式 | 用户逐段下 prompt | 世界状态 + 角色欲望驱动，自动推进 |
| 角色 | 提示词里的名字 | 独立 Agent，有私密目标与知识边界 |
| 冲突来源 | 用户设计 | 角色意图互相碰撞，仲裁器裁决 |
| 一致性 | 靠长上下文硬塞 | 结构化状态 + 检索 + **三层稽核** |
| 已有作品 | 只能重开一本 | **逆向解析、接续、增量追平** |
| 手改之后 | 状态全乱 | **差量重对齐，下游冲突自动检出** |
| 产物 | 正文 | 正文 + 设定百科 + 关系图 + 时间线 + 体检报告 |

### 1.4 明确不做（v1）

多人协作 / 云同步 / 账号 / iOS / 图片生成 / 模型训练 / NSFW / 自建推理服务器。

---

## 2. 技术选型（已确认）

| 层 | 选型 | 版本 | 理由 |
|---|---|---|---|
| 应用框架 | **Tauri 2** | 2.13 | Rust 承载全部业务逻辑，Android 打包成熟 |
| 前端 | **Svelte 5 + TypeScript** | 5.60 | 运行时极小，runes 适合移动端 |
| 构建 | Vite | 8.x | 官方模板默认 |
| 样式 | Tailwind CSS 4 | 4.x | 原子类，无运行时 |
| 异步 | Tokio | 1.54 | Agent 并发、任务队列、取消 |
| HTTP | reqwest（`rustls-tls`） | 0.13 | 纯 Rust TLS，交叉编译不碰 OpenSSL |
| 序列化 | serde / serde_json | 1.0 | 结构化协议 |
| Schema | schemars + jsonschema | 1.x | 契约生成与校验（见 §11） |
| 数据库 | **rusqlite**（`bundled`） | 0.43 | 同步、零依赖、交叉编译稳 |
| 检索 | 自实现 BM25 + SQLite FTS5 | — | 中文 bigram，不依赖分词词典（见 §10） |
| 嵌入 | 可选，`Vec<f32>` BLOB | — | v1 默认关闭，纯词法够用 |
| 文档解析 | zip + quick-xml + encoding_rs + chardetng | — | docx/epub 本质是 zip+xml |
| 日志 | tracing | — | 结构化，可导出 |
| 错误 | thiserror + anyhow | — | 领域错误 vs 边界错误 |

**为什么不用 egui / Slint**：60% 的交互是长文本编辑、Markdown 阅读、无限滚动、关系图。WebView 在这些场景的成熟度远高于立即模式 GUI，中文 IME 是系统级支持。Rust 仍是唯一业务语言。

---

## 3. 三层结构

```
┌─────────────────────────────────────────────┐
│  L3  叙事层  Writer / Critic                 │  事件 → 可读文本
├─────────────────────────────────────────────┤
│  L2  议会层  Showrunner / Actor / Arbiter    │  意图碰撞 → 结果裁定
├─────────────────────────────────────────────┤
│  L1  世界层  Entities / Facts / Hooks        │  结构化真相，唯一可信源
└─────────────────────────────────────────────┘
     ▲ 稽核层：Lint → Audit → Gate 横向切三层
```

### 3.1 L1 世界层

不用"把前文塞进上下文"维持一致性，而是维护**可查询、可冲突检测、可回滚**的状态库。

- **Entity**：角色 / 地点 / 势力 / 物品 / 概念，`sheet_json` 存外貌、能力、口癖、欲望、恐惧、秘密
- **Fact**：三元组 `(subject, predicate, object)`，带 `fact_type`（canon / derived / rumor）与**时间有效性**
- **Relation**：有向边，带 `strength` 与有效期
- **Hook**：伏笔，五态状态机（见 §4.3）
- **Event**：已发生事实，按 `tick` 与 `chapter` 排序

### 3.2 L2 议会层

1. **Showrunner** 产出 `Beat`（本拍目标、张力、聚焦谁）
2. **Actor**（每个聚焦角色一个独立 Agent）**并行**生成 `Intent`，只看自己的知识边界
3. **Arbiter** 先做规则判定（能力 + 环境 + 随机种子 → 成功/部分/失败/代价），再让 LLM 在既定区间内叙述

> **规则先行，LLM 叙述**。骰子在 Rust 里掷，LLM 无权改判。

### 3.3 L3 叙事层

- **Writer** 按 `Beat + Outcome` 写场景，800–1500 字
- **Critic** 只管**写得好不好**：节奏、画面、对话密度、AI 味、句式重复
- **Auditor** 只管**对不对**：事实、时间、能力、知识、物品、关系
- **Archivist** 抽 facts、更新 hooks、写摘要，**走 delta 原子提交**

> Critic 和 Auditor 必须分开。混在一起的后果是"文笔 92 分，但主角用了还没学会的功法"。

---

## 4. 状态层：四条铁律

这一节是本版最大的改动。上一版只说了"facts 加 valid_from/until"，实际源码证明这远远不够。

### 4.1 铁律一 · 事实必须时序化，且写入即失效旧值

来源：InkOS `packages/core/src/state/state-reducer.ts` `applyFactOps()`

```rust
struct Fact {
    subject: String,
    predicate: String,
    object: String,
    valid_from_chapter: i32,
    valid_until_chapter: Option<i32>,  // None = 当前有效
    source_chapter: i32,
}

fn apply_fact_ops(state: &mut State, ops: FactOps, chapter: i32) -> Result<()> {
    // expire: 显式失效
    for sel in ops.expire {
        for f in state.facts.iter_mut().filter(|f| f.is_active() && f.matches(&sel)) {
            f.valid_until_chapter = Some((chapter - 1).max(0));
        }
    }
    // upsert: 同 (s,p) 的旧值自动失效，完全相同的三元组幂等跳过
    for input in ops.upsert {
        if state.facts.iter().any(|f| f.is_active() && f.eq_triple(&input)) { continue; }
        for f in state.facts.iter_mut()
            .filter(|f| f.is_active() && f.subject == input.subject && f.predicate == input.predicate) {
            f.valid_until_chapter = Some((chapter - 1).max(0));
        }
        state.facts.push(Fact { valid_from_chapter: chapter, valid_until_chapter: None, ..input });
    }
    Ok(())
}
```

**为什么重要**：`(林昭, 位置, 城南)` 在第 12 章被 `(林昭, 位置, 地牢)` 覆盖，旧值自动 `valid_until = 11`。这样"第 10 章林昭在城南"仍可正确回溯，而"现在林昭在哪"只有一个答案。**不需要 Agent 记得去删旧事实**。

`valid_until_chapter` 是**章节号**而非时间戳，因为小说的时间是叙事顺序，不是真实时钟。

### 4.2 铁律二 · 状态变更必须是原子 delta，且校验失败整体回滚

来源：同文件 `applyRuntimeStateDelta()`

```rust
fn apply_delta(snapshot: &Snapshot, delta: Delta, allow_reapply: bool) -> Result<Snapshot> {
    // 1. 章号连续性
    if delta.chapter > snapshot.manifest.last_applied_chapter + 1 {
        bail!(StateError::ProjectionGap {
            last: snapshot.manifest.last_applied_chapter,
            requested: delta.chapter,
        });
    }
    // 2. 禁止倒退（重写章节时用 allow_reapply）
    if if allow_reapply { delta.chapter < snapshot.manifest.last_applied_chapter }
       else { delta.chapter <= snapshot.manifest.last_applied_chapter } {
        bail!(StateError::ChapterGoesBackwards(delta.chapter));
    }
    // 3. 应用
    let next = Snapshot {
        facts: apply_fact_ops(...)?,
        hooks: apply_hook_ops(...)?,
        summaries: apply_summary(...)?,
        manifest: Manifest { last_applied_chapter: delta.chapter, .. },
    };
    // 4. 全量不变量校验，失败则整个 delta 拒绝
    let issues = validate_state(&next);
    if !issues.is_empty() { bail!(StateError::Invalid(issues)); }
    Ok(next)
}
```

三条纪律：

1. **不允许跳章**：第 12 章的 delta 必须先有第 11 章。防止"漏了一章，状态断层"。
2. **应用后全量校验**：不是只校验本 delta，而是校验整个新快照（引用完整性、时间单调、hook 状态合法）。
3. **失败即回滚**：`next` 只在内存构建，校验通过才落盘。绝不"部分写入"。

**配套**：每章结束写 `snapshot`（state_hash + 二进制），支持任意章回滚。

### 4.3 铁律三 · 伏笔是状态机，不是布尔值

来源：InkOS `models/runtime-state.ts` `HookRecordSchema` + `applyHookOps()`

```rust
enum HookStatus { Open, Progressing, Deferred, Resolved, Superseded }

struct Hook {
    id: String,
    start_chapter: i32,
    kind: String,                    // 身份之谜 / 感情线 / 道具 / 预言
    status: HookStatus,
    last_advanced_chapter: i32,      // 最后一次"真正推进"的章
    expected_payoff: String,         // 打算怎么收
    notes: String,
    depends_on: Vec<String>,         // 依赖的其他 hook
    pays_off_in_arc: Option<String>,
}
```

源码里三条规则值得原样照抄：

| 规则 | 源码注释 | 为什么 |
|---|---|---|
| `defer` **不更新** `last_advanced_chapter` | "Postponing a promise is not evidence that its narrative advanced." | 把"这条线往后放"当成进展，是最常见的自欺 |
| `superseded` 必须写理由，且已 `resolved` 的不能撤回 | "Withdrawal authority is required" / "Cannot withdraw resolved history" | 伏笔可以放弃，但不能悄悄消失 |
| 排序 `start_chapter → last_advanced → id` | 确定性排序 | 同样的状态永远生成同样的 prompt，便于复现与 diff |

**"超期"的定义**：`status ∈ {Open, Progressing}` 且 `chapter - last_advanced_chapter > 8`（可配）。注意不是 `chapter - start_chapter`——埋了没动和埋了在推进是两回事。

### 4.4 铁律四 · 设定要能按章节回溯，变更要有审批生命周期

来源：show-me-the-story `internal/story/settings_sync.go` + `settingsAtChapter()`

```go
// 变更状态：applied / pending / rejected / reverted
type SettingChange struct {
    Status string          `json:"status"`
    Source MemoryReference `json:"source"`  // 出处：哪一章、哪条记忆
    ...
}

// 按章节取设定快照
func settingsAtChapter(s *ProjectSettings, num int) *ProjectSettings
```

两个能力：

1. **`settings_at_chapter(n)`**：查"第 12 章时设定是什么样"。解决"后来的剧情改了设定，回看前文误判为矛盾"。
2. **变更四态**：Agent 提出的设定修改默认 `pending`，用户接受才 `applied`；被拒 `rejected`；用户后悔可 `reverted`。**Agent 不能直接改 canon。**

配套的引用完整性：

```rust
fn can_delete(entity_id: &str) -> Result<()> {
    if relations.iter().any(|r| r.src == entity_id || r.dst == entity_id) {
        bail!("该实体仍被 {} 条关系引用", n);
    }
    if entities.iter().any(|e| e.sheet_refs.contains(entity_id)) {
        bail!("该实体仍被其他角色卡引用");
    }
    Ok(())
}
```

### 4.5 小结：状态层的六张表

| 表 | 作用 | 关键字段 |
|---|---|---|
| `facts` | 时序化三元组 | valid_from / valid_until / fact_type / locked |
| `hooks` | 伏笔状态机 | status / last_advanced_chapter / expected_payoff |
| `chapter_summaries` | 7 字段结构化摘要 | characters / events / state_changes / hook_activity |
| `setting_changes` | 设定变更审批 | status / source_chapter / diff |
| `snapshots` | 章节检查点 | chapter / state_hash / blob |
| `state_ops_log` | delta 审计日志 | chapter / op_type / payload / applied_at |

---

## 5. 导入与续写（入口 B）

原则：**把用户已有的东西当成 canon，系统只做"读懂"和"补齐"，不做"重写"。**

### 5.1 支持输入

| 类型 | 格式 |
|---|---|
| 正文 | `.txt` / `.md` / `.docx` / `.epub` / 粘贴 |
| 设定 | 同上（角色卡、世界观笔记、势力表） |
| 大纲 | 同上，可选 |

编码自动识别 UTF-8 / GBK / GB18030。

### 5.2 五阶段管线

```
① Parse ──▶ ② Extract ──▶ ③ Reconcile ──▶ ④ Baseline ──▶ ⑤ Prime
   切章       抽取实体/事实      对齐与裁决       锁基线       续写启动包
```

#### ① Parse

- 解码 + 归一化（全角/半角、去页眉页脚、去广告行、合并硬换行）
- 切分正则优先级：`^第[零一二三四五六七八九十百千0-9]+[章回节卷]` → `^Chapter\s+\d+` → `^\d{1,3}[、.\s]` → 自定义
- **预览确认**：章数、字数分布、首末章标题，可手动合并/拆分

#### ② Extract

**关键修正**：分批不按字数，按**模型上下文预算**动态计算。

来源：InkOS `agent/import-context.ts`

```rust
// 预留输出 token，剩余才是输入预算
let budget = semantic_input_budget(&client, 16_384);
if estimate_tokens(&complete) <= budget {
    return complete;              // 短稿直接整本进
}
let chunks = split_by_estimated_tokens(&complete, budget);
```

上一版写的"每批 ≤ 4000 字"是拍脑袋的：8k 上下文的模型和 200k 上下文的模型不该用同一个值。

抽取 schema（融合 ainovel-cli `chapterfacts` 与我们的需要）：

```jsonc
{
  "title": "第七章 铜钱",
  "summary": "……",
  "characters": ["林昭", "沈砚"],
  "key_events": ["林昭在档案室发现被涂改的名册"],
  "timeline_events": [
    { "time": "第三日黄昏", "event": "潜入档案室", "characters": ["林昭"] }
  ],
  "foreshadow_updates": [
    { "id": "hook_007", "action": "plant", "description": "母亲留下的半枚铜钱" }
  ],
  "relationship_changes": [
    { "character_a": "林昭", "character_b": "沈砚", "relation": "师徒（出现裂痕）" }
  ],
  "state_changes": [
    { "entity": "林昭", "field": "位置", "old_value": null, "new_value": "档案室", "reason": "潜入" }
  ],
  "cast_intros": [{ "name": "周砚", "brief_role": "档案室看守" }],
  "hook_type": "mystery",
  "dominant_strand": "main"
}
```

`state_changes` 带 `old_value` 是关键：新值写入时可比对当前值，不一致则拒绝并报冲突（乐观并发控制）。

进度按章记 `cursor`，**可中断续跑**。成本先给用户看：10 万字 ≈ 28 批 ≈ ¥0.4–1.2。

#### ③ Reconcile

抽取结果与用户设定之间必然有出入。**不自动合并**，生成对齐报告让人拍板。

去重顺序：名称精确 → 别名交集 → 编辑距离 ≤ 2 → 向量相似 > 0.85。

| 类型 | 例子 | 处理 |
|---|---|---|
| 新增 | 抽出用户没提过的配角 | 默认接受，可删 |
| 合并 | "阿昭" 与 "林昭" 判为同一人 | 确认后合并，保留别名 |
| 冲突 | 设定"24 岁" vs 正文"刚满二十" | **必须人工裁决**，并排显示出处 |
| 低置信 | 只出现一次、无属性的名字 | 标 `tentative`，不参与推理 |

冲突三选一：以设定为准 / 以正文为准 / 都保留（设为 `rumor`——"书里有人记错了"）。

#### ④ Baseline

- 导入内容标 `origin = imported`
- 设定条目 `fact_type = canon`、`locked = 1`
- 正文抽取的事实 `derived`
- 写 `baseline_snapshot`，可回滚到"刚导入完"

#### ⑤ Prime 续写启动包

四样东西：

1. **文风指纹**：见 §10.4，全部可计算
2. **悬置点**：末章 3–5 条未解决线索（`dangling_threads`）
3. **当前状态**：主要角色的位置、目标、情绪、持有物（`settings_at_chapter(max)`）
4. **原文范本**：最后 2 章关键段落（不是摘要），作为 few-shot

**续写硬约束**

- 不重新介绍已登场角色（`first_appearance_chapter` 已占位）
- 不改叙述人称与视角规则
- 章节号从 `max(idx) + 1` 开始，标题格式模仿已有（"第X章 四字" vs "第X章：短句"）
- 第一章必须回应至少一条悬置点

### 5.3 增量导入

用户又手写了几章 → 再导 → 只处理 `idx > max(idx)` → 增量更新 → 可继续让 Agent 写。

> 你写你的，它写它的，谁写都接得上。

### 5.4 导入后立刻体检

旧作自带矛盾是常态。导入完成自动触发全量体检（§8.6），产出矛盾清单、角色一致性、伏笔回收率、时间线不可能事件。

**这份报告本身就是价值**——很多作者第一次看到自己书里有多少坑。

---

## 6. 系统架构

```
┌──────────────────────── Android App（单进程）────────────────────────┐
│  Svelte 5 UI (WebView)                                              │
│   书架 / 导入向导 / 阅读器 / 设定百科 / 关系图 / 控制台 / 问题清单     │
│        │ invoke()                    ▲ event                       │
│        ▼                             │                              │
│  ┌──────────────── Rust Core (src-tauri) ────────────────────────┐  │
│  │  commands/   薄命令层，只做参数校验与转发                        │  │
│  │  engine/     tick 调度、job 队列、取消、checkpoint、预算         │  │
│  │  agents/     14 类 Agent + ContextBuilder                      │  │
│  │  state/      delta 应用、不变量校验、快照、投影                  │  │
│  │  audit/      lint（机械）→ audit（语义）→ gate（确定性）         │  │
│  │  ingest/     parse / split / extract / reconcile / baseline     │  │
│  │  retrieve/   BM25 + bigram 分词 + 一跳图扩展                    │  │
│  │  llm/        Provider trait / 契约层 / SSE / 重试 / 计费         │  │
│  │  store/      rusqlite、迁移、FTS5、导出                          │  │
│  └───────────────────────────────────────────────────────────────┘  │
│                              │                                      │
│                 SQLite (app_data_dir/worldloom.db)  WAL 模式         │
└──────────────────────────────┼──────────────────────────────────────┘
                               │ HTTPS / 局域网
                    ┌──────────┴──────────┐
                    │ OpenAI 兼容 API      │  DeepSeek / Kimi / GLM /
                    │ 或 Ollama / llama.cpp│  SiliconFlow / 本地 GGUF
                    └─────────────────────┘
```

**四条原则**

1. 命令层薄，业务在 `engine` / `state` / `audit` / `ingest`
2. 前端无状态，杀进程重启可完整恢复
3. Agent 无记忆，每次调用是 `(context) -> output` 纯函数
4. `MockProvider` + 固定随机种子，整套循环可离线复现

---

## 7. Agent 编制（11 类）

| # | Agent | 职责 | 输出 | 触发 |
|---|---|---|---|---|
| 1 | **Architect** | 从种子生成世界骨架 | Entity/Fact 提案 | 开局、扩图 |
| 2 | **Casting** | 判断是否需新角色，生成角色卡 | CharacterSheet | 每卷、按需 |
| 3 | **Showrunner** | 定节拍、控节奏、管伏笔 | Beat | 每 tick |
| 4 | **Actor** | 角色视角提意图、台词、内心 | Intent | 每 tick，N 并行 |
| 5 | **Arbiter** | 冲突裁决、规则判定、随机结果 | Outcome/Event | 每 tick |
| 6 | **Writer** | 事件 → 场景正文 | Scene | 每场景 |
| 7 | **Critic** | **写得好不好** | Review | 每章 |
| 8 | **Auditor** | **对不对**（找茬） | Issue[] | 每章 + 全量体检 |
| 9 | **Advocate** | 为文本辩护，过滤误报 | Rebuttal[] | 每条 Issue |
| 10 | **Judge** | 二元裁决（半确定性） | Verdict | 每批 Issue |
| 11 | **Archivist** | 抽事实、更新 hooks、写摘要 | Delta | 每章 |

### 7.1 拓扑

```
Showrunner ──Beat──┬─▶ Actor A ─┐
                   ├─▶ Actor B ─┼─▶ Arbiter ─▶ Writer ─┬─▶ Critic ──┐
                   └─▶ Actor C ─┘                      │             ├─▶ Archivist
                                                        └─▶ Auditor ─▶ Advocate ─▶ Judge
                                                                          │
                                                           blocker ───────┘ 打回 Writer
```

- Actor 并行且隔离 —— 真实冲突的前提
- Critic 与 Auditor 并行 —— 文笔和事实分开评
- **Auditor 必须先于 Archivist** —— 矛盾不能先入库
- Judge 是唯一有权打回章节的角色

### 7.2 职责边界（照抄 InkOS 的 prompt 纪律）

StateValidator 的系统提示里这段值得原样搬过来：

> "Treat the chapter as source evidence to represent, not prose to improve. Do not judge its dramatic impact, pacing, ending, completeness of scenes, or fulfillment of a writing request. Do not rewrite the chapter or silently resolve contradictory sources."

翻译成我们的分工：

| Agent | 可以做什么 | **不可以做什么** |
|---|---|---|
| Auditor | 指出矛盾、给证据、给修复建议 | 改正文、评判文笔、替作者决定哪个设定对 |
| Critic | 评节奏、画面、对话、AI 味 | 判断设定是否矛盾 |
| Archivist | 抽取本章事实、提交 delta | 修改已 resolved 的 hook、直接改 canon |
| Judge | 执行门规则、定 severity | 自由裁量"我觉得还行" |

---

## 8. 稽核体系（重写）

上一版是"Auditor + Advocate + Judge"三段，方向对了，但**只在语义层做检查**，成本高、召回低。源码给出了更好的分层。

### 8.1 三层架构

```
L0  Lint      纯文本规则      0 token   必跑，不阻断
L1  Struct    结构化规则      0 token   必跑，不阻断
L2  Audit     语义稽核        LLM       抽样/必跑，可阻断
L3  Gate      确定性门        0 token   唯一有权定案
```

来源：ainovel-cli `internal/rules/checker.go` 的设计契约写得很清楚：

> - 仅返事实，不下指令（铁律一）
> - 不阻断任何调用方流程
> - severity 按规则类型固定映射

**这条纪律要扩展到整个 L0/L1**：机械层只产出 `Violation`，不改稿、不拦截。

#### L0 · 文本 Lint（0 成本）

| 检查 | 实现 | 级别 |
|---|---|---|
| 用户禁词/雷点 | `text.matches(word).count()` | error |
| 疲劳词（"嘴角勾起"） | 计数 > 阈值 | warning |
| 跨章逐字重复长句 | 归一化后哈希比对 | warning |
| AI 句式（"不是…而是…"） | 正则计数 | warning |
| 章末同构（连续短结尾） | 章末 3 行长度分布 | warning |
| 字数偏离 | 目标 ±20% | warning |
| 标点滥用（连续感叹号） | 正则 | info |

#### L1 · 结构 Lint（0 成本）

| 检查 | 数据来源 |
|---|---|
| 称谓/别名不一致 | `entity.aliases` + 全文扫描 |
| 时间数值矛盾 | `timeline_events.time` 解析 + 旅行距离表 |
| 物品 ledger 断裂 | 物品归属表 + 本章出现/消失 |
| 能力越界（硬） | `sheet.abilities` + 关键词表 |
| 伏笔超期 | `hook.status` + `last_advanced_chapter` |
| 角色同场冲突（已死亡/已离场） | `entity.status` + 本章 `characters[]` |
| 引用完整性 | 外键 + `can_delete` |

**这套能抓住上一版 12 类里的 6 类，且不花钱。**

#### L2 · 语义稽核（LLM，只查 L0/L1 查不出的）

| 类型 | 为什么必须 LLM |
|---|---|
| 事实冲突（语义级） | "剑意斩断铁锁" vs "灵脉受损" 需要理解 |
| 知识越界 | 角色是否"合理地"知道某件事 |
| 因果断裂 | 结果是否有充分原因 |
| 关系突变 | 情感变化是否有过渡 |
| 规则违反 | 世界规则是自然语言写的 |
| 视角/口癖漂移 | 需要语感 |

### 8.2 引文校验：不许模型"编一句原文"

这是本版最重要的技术细节。

来源：InkOS `models/observation.ts`

```rust
// 系统把章节按行编号喂给模型，模型只能报行号
fn resolve_observation_sources(
    observations: &[RawObservation],
    sources: &HashMap<String, String>,
) -> Result<Vec<Observation>> {
    for obs in observations {
        for r in &obs.source_refs {
            let text = sources.get(&r.source_id).ok_or(SourceMismatch)?;
            let quote = text.lines().skip(r.start_line - 1).take(r.end_line - r.start_line + 1)
                            .collect::<Vec<_>>().join("\n");
            if quote.trim().is_empty() {
                bail!(SourceError::BlankLines { nearby: nearby_non_empty_lines(text, r.start_line) });
            }
            if !text.contains(&quote) {
                bail!(SourceMismatch { quote, actual_source: find_which_source_has(quote, sources) });
            }
        }
    }
}
```

三条硬规则：

1. **模型报"行号区间"，宿主切原文**。模型不写字，只指位置。
2. **逐字 `contains` 校验**。对不上就报错，并告诉它"这句话其实在第 3 章"。
3. **`unavailable` 是合法结论**。证据不足时可以明确说"判断不了"，**不允许**编一条来凑。

上一版我写的是"要求给出原文引文"——**光要求没用，必须程序化校验**。这是从"提示词约束"到"系统约束"的差别。

### 8.3 回归审查：上一轮的问题，这一轮必须复查

来源：InkOS `agents/continuity.ts` 的 `priorFindings → requiredChecks`

```rust
// 上一轮 issues 的 code 变成这一轮的必检项
let required: HashMap<String, String> = prior.findings.iter()
    .map(|f| (f.code.clone(), f.review_question.clone()))
    .collect();

// 校验：必检项必须有本章证据，或者明确 unavailable
for finding in &observations {
    if required.contains_key(&finding.code)
        && finding.assessment != Assessment::Unavailable
        && !finding.source_refs.iter().any(|r| r.source_id == current_chapter) {
        bail!("Reassess this content finding using evidence from the current chapter, or report unavailable.");
    }
}
```

意义：改写之后，**上次提的问题必须逐条交代**——修了、没修、还是判断不了。这是软件工程里的回归测试，搬到小说上。

### 8.4 四道确定性门（修正版）

来源：Narrative-Consistency-Engine `reasoning/aggregation.py` + `normalization.py`

源码实际逻辑（不是文章转述）：

```python
# 风险分级：High = Temporal/Physical/Existence/Identity
#          Medium = Ideological/Relational/Political
#          Low = Psychological/Cultural/Symbolic

if risk == "High" and "contradict" in status:          return 0        # 门1 硬约束
if risk != "High" and "contradict" and conf > 0.6:     return 0        # 门2 强矛盾
if "consistent" in status:
    req = 0.55 + (0.1 if risk=="High" else -0.1 if risk=="Low" else 0)
    if conf >= req:                                     return 1        # 门3 证据累积
if conf < 0.3:                                          return 0        # 门4 保守兜底
if "contradict" in status:                              return 0
return 1
```

**三个可借鉴点**：

1. **阈值随风险浮动 ±0.1**，不是一刀切
2. **门 4 的保守兜底 0.3**：证据太弱直接不接受
3. **分类失败时降级到 Low 风险**（源码 `normalize_claim` 的 except 分支）——这里我们**不照抄**：我们降级到 `Unknown`，走门 4，而不是轻放

我们的改造（从"接受/拒绝一条 claim"变成"给一段新文本定 severity"）：

```rust
fn gate(issue: &Issue, rebuttal: &Rebuttal) -> Verdict {
    // 门1：撞 canon 且 locked
    if issue.hits_locked_canon() {
        return Verdict::blocker("硬约束违反");
    }
    // 门2：Auditor 高置信 + Advocate 驳回
    if issue.confidence >= 0.80 && rebuttal.verdict == Rebuttal::Dismiss {
        return Verdict::minor("强共识但可解释，记待办");
    }
    // 门3：有逐字引文 + 未被驳回
    if issue.has_verbatim_evidence() && rebuttal.verdict != Rebuttal::Dismiss {
        return Verdict::major("证据充分，打回一次");
    }
    // 门4：兜底
    if issue.confidence < 0.30 || rebuttal.verdict == Rebuttal::Uncertain {
        return Verdict::pending("证据不足，进人工队列");
    }
    Verdict::minor("默认放行，记录")
}
```

**与源码的差异**：源码是"保守偏置，模糊即拒"；我们是"模糊即挂起"，因为小说场景里**误报会烧钱**（反复重写），漏报会烧设定。折中方案是分级 + 全量体检兜底。

### 8.5 处理策略

| severity | 动作 | 用户感知 |
|---|---|---|
| `blocker` | 强制重写，issue 作为硬约束进 Writer prompt | 红标"已拦下" |
| `major` | 打回 1 次；仍有则 `needs_human` | 黄标"待确认" |
| `minor` | 不阻塞，入待办 | 可批量修 |
| `pending` | 不阻塞，入人工队列 | 灰标"存疑" |

**重写上限 2 次**，超过则挂起等人，防止无限循环烧钱。

### 8.6 全量体检

不写新章时也能跑。5 章一组滑窗交叉检查，产出：

- 矛盾热力图（哪几章问题密度最高）
- 角色一致性曲线（行为偏离度）
- 伏笔回收率（`已收 / 已埋`，烂尾清单）
- 时间线（章节 ↔ 故事时间对照，标不可能行进速度）
- 设定覆盖率（哪些 canon 从未被正文使用，可能是废设）
- **文风漂移**（与 §10.4 的基线比对）

---

## 9. 人工编辑与重对齐

上一版完全没有这个场景，但它是刚需：Agent 写完，用户改了两段，状态就变了。

来源：ainovel-cli `internal/revision/analyze.go`

### 9.1 触发

用户在阅读器里编辑章节 → 保存 → 检测 `content_hash` 变化 → 进入重对齐。

### 9.2 流程

```
diff(before, after)
   │
   ├─▶ 重建本章 facts（复用 Archivist 的 schema）
   │
   ├─▶ story_changed?  ── 否 ──▶ 只更新文风指纹
   │        │是
   │        ▼
   ├─▶ 下游冲突扫描（后面 N 章）
   │      · 引用本章已删除事实的地方
   │      · 依赖本章状态的下游事件
   │
   ├─▶ style_delta 提取
   │      · 用户删掉的表达 → taboos
   │      · 用户改写的句式 → prose preference
   │      · 用户调整的对话 → 角色 voice rules
   │
   └─▶ 生成"重对齐报告"给用户确认
```

### 9.3 从删改中学习

这是 ainovel-cli 最聪明的一处：

```go
style_delta: {
    prose:    []string,              // 从改动确认的叙述偏好
    dialogue: [{ name, rules[] }],   // 角色对白偏好
    taboos:   []string,              // 用户主动删改所体现的禁忌
}
```

**用户删掉的东西，比用户说出来的偏好更可信。** 删掉的"嘴角勾起一抹弧度"应该进禁词表，而不是下次再写一遍。

### 9.4 安全阀

- 重对齐**必须用户确认**才写库（默认 `pending`）
- 扫描出的下游冲突列成清单，不自动改后续章节
- 重对齐失败（LLM 输出不合法）时**保留原状态**，标记 `stale`，提示"第 N 章状态未同步"

---

## 10. 记忆、检索与文风

### 10.1 中文检索：不用分词词典

来源：show-me-the-story `internal/story/knowledge_retrieval.go` `knowledgeTerms()`

```rust
fn knowledge_terms(text: &str) -> HashMap<String, usize> {
    let mut terms = HashMap::new();
    let mut word = String::new();
    let mut prev: Option<char> = None;
    for c in text.to_lowercase().chars() {
        if is_cjk(c) {
            flush(&mut word, &mut terms);
            if let Some(p) = prev { *terms.entry(format!("{}{}", p, c)).or_default() += 1; }  // 相邻双字
            prev = Some(c);
        } else {
            prev = None;
            if c.is_alphanumeric() { word.push(c); } else { flush(&mut word, &mut terms); }
        }
    }
    flush(&mut word, &mut terms);
    terms
}
```

**CJK bigram**：中文按相邻两字切，英文按词切。不需要 jieba（省 5MB 词典）、不需要 embedding API（省钱、离线可用）。

bigram 的召回略低于分词，但对"设定检索"这种名词密集的场景足够。**真需要精度时再上可选的向量召回。**

### 10.2 BM25 + 名称强匹配 + 一跳图扩展

```rust
fn rank(docs: &[Doc], query: &str) -> Vec<usize> {
    const K1: f64 = 1.2;
    const B: f64 = 0.75;
    for doc in docs {
        let mut score = doc.priority;                       // 图扩展给的先验
        if name_match(query, &doc.name) { score += 1000.0; } // 名字命中直接顶到最前
        for term in query_terms {
            let tf = doc.freq(term) as f64;
            if tf == 0.0 { continue; }
            let idf = (1.0 + (n - df + 0.5) / (df + 0.5)).ln();
            score += idf * tf * (K1 + 1.0) / (tf + K1 * (1.0 - B + B * len / avg_len));
        }
    }
}
```

**一跳图扩展**（源码注释："so a large guild cannot pull in the whole book"）：

```
直接命中的实体 → 它的关系边两端 → 同组织成员 → priority = 100
不再递归
```

### 10.3 打包策略：整条记录，不截断

源码注释写得很准：

> "Keep whole records: clipping a setting/fact can remove a negation or condition."

截断一句"他不是不能来"成"他能来"，语义直接反转。所以：

- 装不下就**跳过整条**，不切一半
- 长字段**内部按句节选**，并显式标注 `[节选；省略部分未提供]`
- **预算独立**：settings 8000 字符 / memory 8000 字符，不含系统提示与输出

### 10.4 文风指纹：全部可计算

来源：ainovel-cli `internal/stylestat/stylestat.go`

| 指标 | 算法 | 用途 |
|---|---|---|
| 句式模式计数 | 正则匹配"不是…而是…""在…的映衬下" | AI 味检测 |
| 跨章重复长句 | 归一化后哈希，跨章比对 | 复读交代 |
| 章末形态 | 末 3 行长度、短句比例 | 同构检测 |
| 开头时间词比例 | 首句是否以时间词起 | 套路检测 |
| 标题格式 | `第N章` 前缀混用计数 | 机制痕迹 |
| 句长分布 | 中位数、P90 | 与范本比对 |
| 对话占比 | `""`/「」内字数 / 总字数 | 叙事节奏 |

**关键**：这些不用 LLM，纯统计，0 成本，可解释，可跨章对比基线。**"短结尾本身合法，全书同构才是问题"**——所以用纵向基线而非绝对阈值。

### 10.5 记忆三分量（修正权重）

Generative Agents 论文写 `α = [1, 1, 1]`，但**源码实际是**：

```python
# reverie/backend_server/persona/cognitive_modules/retrieve.py
gw = [0.5, 3, 2]   # recency, relevance, importance
```

注释还留着 `# gw = [1, 1, 1] tends to work decently`。也就是说：**相关性最重要（3），重要性次之（2），最近度最弱（0.5）**。

上一版我照论文写了"α 都为 1"，是错的。用源码权重。

另外源码里有一个细节：`recency` 是按 `last_accessed` 排序后**分档给值**（不是连续衰减），然后 min-max 归一化。我们简化成指数衰减即可，但要知道它不是论文写的那样。

---

## 11. 结构化输出契约

来源：ainovel-cli `internal/llmcontract/`

### 11.1 三层协议选择

```
请求发出前：
  config 显式声明 json_schema? ── 是 ──▶ native_json_schema (strict)
          │否
  adapter 模型能力表支持?      ── 是 ──▶ native_json_schema
          │否
          └──────────────────────────▶ prompt_contract + 本地校验
```

**绝不静默降级**：源码注释——

> "原生请求被拒或违约时原样暴露，禁止静默去掉 schema 重发。"

否则 provider 兼容问题会被掩盖，线上偶发失败永远查不出来。

### 11.2 本地校验器

不信任 provider 的 schema 校验，自己再校一遍：

```rust
fn validate_json(schema: &Schema, raw: &[u8]) -> Result<()> {
    let value: Value = serde_json::from_slice(raw)?;
    // 拒绝尾部多余内容（防止模型输出 "JSON + 解释"）
    ensure_no_trailing(raw)?;
    validate_value(schema, &value, "$")   // 错误路径精确到 $.facts[2].predicate
}
```

支持子集：object / array / string / integer / number / boolean / null / required / enum / additionalProperties。

### 11.3 自愈循环

```
请求 → 校验失败 → 把 {code, path, actual, expected} 回灌 → 重试（≤2）
     → 仍失败 → 降级为"只取首个平衡 JSON 块" → 再失败 → 标记 degraded 并记录
```

每次重试记 `agent_runs.correction_layer`，用于统计哪类 schema 最容易错。

---

## 12. 数据模型

```sql
-- 世界
worlds(id TEXT PK, title, premise, genre, tone, style_sample, canon_rules,
       entry_mode TEXT,            -- scratch | import
       config_json, created_at, updated_at)

-- 实体（带生命周期）
entities(id TEXT PK, world_id, kind, name, aliases, one_liner, sheet_json,
         origin TEXT,               -- imported | derived
         status TEXT,               -- active | dead | missing | sealed
         first_appearance_chapter INTEGER, updated_at)

-- 关系（有向、带强度与有效期）
relations(id TEXT PK, world_id, src_id, dst_id, kind, label,
          strength REAL, since_chapter, until_chapter, note)

-- 事实（时序化，核心）
facts(id TEXT PK, world_id, subject_id, predicate, object_text,
      fact_type TEXT CHECK(fact_type IN ('canon','derived','rumor')),
      confidence REAL, origin TEXT, source_chapter INTEGER,
      valid_from_chapter INTEGER NOT NULL,
      valid_until_chapter INTEGER,        -- NULL = 当前有效
      locked INTEGER DEFAULT 0, created_at)
CREATE UNIQUE INDEX ux_fact_active
  ON facts(world_id, subject_id, predicate)
  WHERE valid_until_chapter IS NULL;      -- 同一 (s,p) 只能有一个当前值

-- 伏笔（状态机）
hooks(id TEXT PK, world_id, kind, status TEXT,
      start_chapter INTEGER, last_advanced_chapter INTEGER,
      expected_payoff, notes, depends_on_json, pays_off_in_arc)

-- 章节摘要（7 字段，不是一段话）
chapter_summaries(world_id, chapter INTEGER, title, characters, events,
                  state_changes, hook_activity, mood, chapter_type,
                  PRIMARY KEY(world_id, chapter))

-- 章节 / 场景
chapters(id TEXT PK, world_id, idx, title, outline_json, body_md, word_count,
         content_hash, status, critic_json, origin TEXT, created_at)
scenes(id TEXT PK, chapter_id, idx, location_id, pov_id, body_md, events_json)

-- 设定变更（审批生命周期）
setting_changes(id TEXT PK, world_id, entity_id, field, old_value, new_value,
                status TEXT,          -- pending | applied | rejected | reverted
                source_chapter INTEGER, reason, created_at, resolved_at)

-- 状态日志与快照
state_ops_log(id TEXT PK, world_id, chapter INTEGER, op_type, payload_json, applied_at)
snapshots(id TEXT PK, world_id, chapter INTEGER, state_hash, blob BLOB, created_at)

-- 检索（token 自己分好，绕开中文分词器）
memory(id TEXT PK, world_id, chapter_id, kind, text, importance REAL,
       last_access_tick INTEGER, tokens TEXT, embedding BLOB, created_at)
memory_fts USING fts5(tokens, content='memory', content_rowid='rowid')

-- 稽核
audits(id TEXT PK, world_id, scope, chapter_id, layer, status, stats_json, created_at)
issues(id TEXT PK, world_id, chapter_id, audit_id,
       type, severity, confidence, evidence_json, conflicting_fact_ids,
       explanation, suggested_fix, verdict_json,
       status TEXT,   -- open | auto_fixed | human_pending | dismissed | resolved
       code TEXT,     -- 稳定标识，用于下一轮回归审查
       created_at)

-- 导入
manuscripts(id TEXT PK, world_id, filename, format, encoding, word_count, imported_at, status)
manuscript_chapters(id TEXT PK, manuscript_id, idx, title, body, word_count, offset_start, offset_end)
import_jobs(id TEXT PK, world_id, manuscript_id, stage, progress, cursor, cost_cny, error, started_at, finished_at)
import_issues(id TEXT PK, import_job_id, kind, entity_hint, detail, resolution, resolved_at)

-- 文风
style_profiles(id TEXT PK, world_id, source, metrics_json, sample_text, created_at)

-- 运行记录
agent_runs(id TEXT PK, world_id, chapter_id, role, model, provider,
           prompt_tokens, completion_tokens, cost_cny, latency_ms,
           correction_layer, status, error, created_at)
jobs(id TEXT PK, world_id, kind, status, progress, payload_json, created_at, updated_at)
settings(key TEXT PK, value TEXT, encrypted INTEGER)
```

**索引**：`entities(world_id, kind)`、`facts(world_id, subject_id)`、`facts(world_id, predicate)`、`hooks(world_id, status)`、`chapters(world_id, idx)`、`issues(world_id, status)`、`issues(world_id, code)`。

**FTS5 参数**（照抄 InkOS 的经验值）：`bm25(table, 5.0, 1.0)` —— 标题权重 5，正文 1。

---

## 13. 源码研读记录与取舍

### 13.1 读了什么

| 项目 | 语言 | 读的关键文件 | 行数 |
|---|---|---|---|
| **InkOS** | TS | `state/state-reducer.ts`、`models/runtime-state.ts`、`agents/continuity.ts`、`agents/state-validator.ts`、`pipeline/chapter-truth-validation.ts`、`models/observation.ts`、`agents/import-context.ts`、`retrieval/local-search.ts`、`agents/review-calculation.ts` | ~1200 |
| **Narrative Consistency Engine** | Python | `reasoning/debate.py`、`reasoning/aggregation.py`、`reasoning/normalization.py`、`retrieval/retrieve.py` | ~260 |
| **ainovel-cli** | Go | `chapterfacts/facts.go`、`arbiter/arbiter.go`、`rules/checker.go`、`llmcontract/contract.go` + `validate.go`、`revision/analyze.go`、`stylestat/stylestat.go` | ~900 |
| **show-me-the-story** | Go | `story/knowledge_retrieval.go`、`story/settings.go`、`story/settings_sync.go`、`story/inject.go` | ~600 |
| **Generative Agents** | Python | `persona/cognitive_modules/retrieve.py` | ~260 |

### 13.2 被源码证伪的四处

| 上一版设计 | 源码事实 | 本版修正 |
|---|---|---|
| "facts 加 valid_from/valid_until 字段" | 只加字段没用，**upsert 时必须自动 expire 同 (s,p) 的旧值**，否则一条事实有多个当前值 | §4.1 |
| "要求 Auditor 给出原文引文" | 光要求没用。必须**模型报行号 → 宿主切原文 → 逐字 `contains` 校验**，对不上就报错 | §8.2 |
| "记忆检索 α 都为 1" | 论文如此，**源码是 `[0.5, 3, 2]`**（recency, relevance, importance） | §10.5 |
| "12 类检查全部交给 LLM" | 至少 6 类可用字符串/数值/状态机在 0 token 下查出，且召回更稳 | §8.1 |

### 13.3 照抄 / 改造 / 拒绝

| 机制 | 来源 | 决策 |
|---|---|---|
| 事实 upsert 自动失效旧值 | InkOS | **照抄**，直接决定数据正确性 |
| Delta 原子应用 + 全量校验 + 失败回滚 | InkOS | **照抄** |
| Hook 五态 + "defer 不算进展" | InkOS | **照抄**，这个洞察很反直觉但正确 |
| 编号行 + 逐字引文校验 | InkOS | **照抄**，是防幻觉引文的唯一可靠手段 |
| `priorFindings → requiredChecks` | InkOS | **照抄**，回归测试思路 |
| 按 token 预算分块导入 | InkOS | **照抄** |
| FTS5 `bm25(5.0, 1.0)` | InkOS | **照抄** |
| 检控/辩护/法官三 Agent | NCE | **改造**：对象从"单条 claim"变成"整章文本" |
| 四门 + 风险浮动阈值 | NCE | **改造**：模糊项从"拒绝"改为"挂起"（小说场景误报代价高） |
| 机械规则只报事实、不阻断 | ainovel-cli | **照抄**，扩展成 L0/L1 两层 |
| 契约层：请求前定协议、禁止静默降级 | ainovel-cli | **照抄** |
| `state_changes.old_value` 乐观并发 | ainovel-cli | **照抄** |
| 人工编辑后重对齐 + `style_delta` | ainovel-cli | **照抄**，补上上一版缺失的场景 |
| 文风统计（正则/重复句/章末形态） | ainovel-cli | **照抄** |
| CJK bigram 免分词 | show-me-the-story | **照抄** |
| BM25 + 名称 +1000 + 一跳扩展 | show-me-the-story | **照抄** |
| 整条记录打包不截断 | show-me-the-story | **照抄**，附理由写进注释 |
| 设定按章快照 + 变更四态 | show-me-the-story | **照抄** |
| 记忆三分量 | Generative Agents | **照抄源码权重**，不用论文值 |
| 全套文件当权威（InkOS 用 JSON 文件） | InkOS | **拒绝**：手机端用 SQLite 事务更稳 |
| 多轮辩论 3 轮 | 学术界 | **拒绝**：成本翻倍，单轮 + 确定性门够用 |
| 向量数据库 / 图数据库 | 通用方案 | **拒绝**：万级数据 BM25 够，省一个依赖 |

---

## 14. Android 工程约束

| 项 | 方案 |
|---|---|
| 包名 | `dev.worldloom.app` |
| minSdk | 26 |
| ABI | `arm64-v8a` 主，debug 加 `x86_64` |
| 包体 | release + strip + `lto="fat"` + `opt-level="z"`，预计 12–16MB |
| 网络 | `INTERNET`；局域网 Ollama 需 cleartext 白名单 |
| 密钥 | AES-256-GCM，密钥由 Android Keystore 派生（自写 Kotlin 插件 ~80 行） |
| 数据库 | `app_data_dir()/worldloom.db`，WAL 模式 |
| 保活 | 前台服务 + 常驻通知；Android 13+ 需 `POST_NOTIFICATIONS` |
| 大文件导入 | SAF 选文件，流式解析 |
| 导出 | Markdown / TXT / EPUB3（自写 zip + XHTML） |
| 息屏 | 生成中持 `PARTIAL_WAKE_LOCK` |

> 保活放 M7，先保证前台稳定。不承诺"锁屏跑一整晚"。

---

## 15. 目录结构

```
worldloom/
├─ PLAN.md
├─ package.json / vite.config.ts / svelte.config.js
├─ src/                                # Svelte
│  ├─ lib/{api,events,stores}.ts
│  ├─ lib/components/{Card,Sheet,IssueList,Graph,HookBoard}.svelte
│  └─ routes/
│     ├─ Shelf.svelte      书架
│     ├─ Import.svelte     导入向导
│     ├─ World.svelte      世界总览
│     ├─ Reader.svelte     阅读器（可编辑）
│     ├─ Codex.svelte      设定百科
│     ├─ Graph.svelte      关系图
│     ├─ Hooks.svelte      伏笔看板
│     ├─ Issues.svelte     问题清单 / 体检报告
│     ├─ Console.svelte    运行控制台
│     └─ Settings.svelte   模型与密钥
├─ src-tauri/
│  ├─ Cargo.toml / tauri.conf.json / build.rs
│  ├─ capabilities/default.json
│  ├─ gen/android/
│  └─ src/
│     ├─ main.rs / lib.rs
│     ├─ commands/{world,chapter,run,import,issue,settings,export}.rs
│     ├─ engine/{loop_,tick,jobs,checkpoint,budget}.rs
│     ├─ state/{mod,delta,validate,snapshot,projection}.rs
│     ├─ agents/{context,schema,architect,casting,showrunner,actor,
│     │          arbiter,writer,critic,auditor,advocate,judge,archivist}.rs
│     ├─ audit/{lint_text,lint_struct,audit,gate,checkup,report}.rs
│     ├─ ingest/{parse,split,extract,reconcile,baseline,prime,style}.rs
│     ├─ retrieve/{tokenize,bm25,expand,pack}.rs
│     ├─ world/{entity,fact,hook,relation,event,invariant}.rs
│     ├─ llm/{provider,contract,openai,mock,llamacpp,stream,pricing}.rs
│     └─ store/{migrations,sqlite,fts,export}.rs
└─ .github/workflows/android.yml
```

---

## 16. 里程碑

| # | 阶段 | 工期 | 交付物 | 验收 |
|---|---|---|---|---|
| **M0** | 骨架 | 0.5d | Tauri + Svelte；Android 工具链；首个 APK | 手机上能启动，无白屏 |
| **M1** | 状态层 | 1.5d | 六张核心表；delta 原子应用；不变量；快照回滚 | 手工造 10 章 delta，跳章/倒退/非法 hook 全部被拒 |
| **M2** | LLM 契约层 | 1d | Provider trait；协议选择；本地 schema 校验；自愈；计费 | 故意喂坏 JSON，能在 2 次内修复；401 不重试 |
| **M3** | 检索 | 0.5d | bigram 分词；BM25；一跳扩展；整条打包 | 给定设定库 + 查询，Top-5 命中人工标注的期望实体 |
| **M4** | 导入管线 | 1.5d | 切章 → 抽取 → 对齐报告 → 基线化 → 启动包 | 导入 8 万字稿，实体/事实/伏笔可用，冲突可裁决 |
| **M5** | 单线闭环 | 1.5d | Architect → Writer → Critic → Archivist | 一句话生成 1 章，状态正确入库 |
| **M6** | 多 Agent 议会 | 2d | Showrunner/Actor/Arbiter + 自治循环 + 控制台 | 挂机 30 分钟 3 章，暂停恢复不丢状态 |
| **M7** | 稽核体系 | 2d | L0/L1 Lint + L2 Audit + 三件套 + 四门 + 回归 + 体检 | 植入 8 处已知矛盾，召回 ≥ 6，误报 ≤ 2 |
| **M8** | 重对齐与打磨 | 1.5d | 手改重对齐；文风指纹；关系图；伏笔看板 | 手改一章删一个事实，下游冲突被列出 |
| **M9** | 打包 | 1d | docx/epub 导入、EPUB 导出、图标、签名、release | 完整跑通两个验收剧本 |

**合计约 13 个执行日。**

- M0–M5 = 能用（能导入、能续写、能读）
- M6–M8 = 好玩且可信（能挂机、不自相矛盾、手改不崩）
- M9 = 能装到手机上日常用

**顺序理由**：M1 状态层必须先做——它是所有功能的底座，做错了后面全要返工。M7 稽核放在议会之后，因为要先有大量真实生成的章节才能校准阈值。

---

## 17. 验收剧本

### 17.1 剧本 A：导入续写（主路径）

> 用户有一本 12 章、8 万字的 OC 小说，外加 3 页角色设定。

1. 导入 `.txt`（GBK）+ 设定 `.md`
2. 切章预览：12 章，字数分布合理 → 确认
3. 抽取进度条，约 4 分钟，显示 ¥0.6
4. 对齐报告：14 角色、9 地点、3 势力；2 处冲突（年龄、发色）；1 组疑似重复
5. 裁决冲突 → 合并别名 → 锁定基线
6. **体检**：5 条矛盾（2 条是作者自己写错的）、伏笔回收 4/11、"三日行两千里"
7. 继续写第 13 章
8. 检查：人称一致、没重新介绍主角、回应了末章悬置点、句长/对话比与原文差异 < 15%
9. 稽核 0 blocker、1 minor
10. 杀进程重开，第 13 章在，成本在，可继续

**10 条全过，入口 B 达标。**

### 17.2 剧本 B：从零孵化

> premise：「一座靠记忆交易的城市，主角是被抹去名字的抄写员」

1. 30 分钟生成 10–15 实体、3 章（1800–2500 字/章）
2. "引入第 4 个主要角色"时暂停等确认
3. Codex 可查每条设定来源章节
4. 关系图 ≥ 8 条边，强度随剧情变化
5. 挂机 60 分钟 ≥ 6 章，无重复情节
6. 注入 canon（"禁止书写自己的名字"），后续遵守
7. 伏笔看板：埋 5 收 3，2 条超期告警

**7 条全过，入口 A 达标。**

### 17.3 剧本 C：稽核压力测试

植入 8 处已知矛盾（含 2 处 canon 硬冲突、2 处时间线、1 处能力越界、1 处物品消失、1 处知识越界、1 处关系突变）：

- 召回 ≥ 6/8
- 误报 ≤ 2
- 0 blocker 误判（不能把正常情节拦下）
- 全量体检能在 10 分钟内跑完 20 章

---

## 18. 风险与对策

| 风险 | 概率 | 影响 | 对策 |
|---|---|---|---|
| Android 构建失败 | 中 | 无法交付 APK | 先装 JDK 17 + cmdline-tools + NDK r27c；失败改 CI 出包 |
| 状态层设计错，后期返工 | 中 | 全盘重做 | M1 先做且写满测试（跳章/倒退/非法 hook/delta 回滚） |
| 导入抽取质量差 | 高 | 基线不可信 | 分批 + 重叠窗口；对齐报告强制人工确认；低置信不参与推理 |
| 稽核误报反复重写 | 高 | 烧钱卡死 | 三层分流；minor 不阻塞；重写上限 2 次；误报率入日志 |
| 稽核漏报 | 中 | 设定崩 | 全量体检兜底；canon 硬门 |
| LLM 输出不合法 | 高 | 流程中断 | 契约层 + 本地校验 + 自愈 2 次 + 降级标记 |
| 中文分词效果差 | 中 | 检索不准 | bigram 打底；预留向量召回开关 |
| 上下文超限 | 中 | 调用失败 | 预算独立分配；超限降级摘要 |
| 角色同质化 | 高 | 不好看 | 独立 system prompt + 私密目标 + 口癖 + 知识边界 |
| 后台被杀 | 高 | 长任务中断 | 前台服务 + 断点续跑 |
| 中文排版粗糙 | 中 | 观感差 | 首行缩进 2em、段距、标点挤压 |

---

## 19. 构建与规范

```bash
# 1. JDK 17 + Android cmdline-tools
# 2. sdkmanager: platform-tools / platforms;android-35 / build-tools / ndk;27.2.12479018
# 3. rustup target add aarch64-linux-android x86_64-linux-android
# 4. npm i && npm run tauri android init
# 5. npm run tauri android build --debug --apk
```

产物：`src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk`

桌面调试 `npm run tauri dev` 承担 90% 迭代，只在关键节点上真机。

**规范**

- Rust：`cargo fmt` + `clippy -D warnings`；业务不进 `commands/`
- 错误：领域层 `thiserror` 枚举，命令层统一 `{ code, message, detail }`
- 命名：无 `m_` 前缀，4 空格缩进，K&R
- 前端：TS strict，组件 < 200 行
- **注释纪律**：凡是"反直觉但正确"的实现（如 defer 不算进展、整条打包不截断），必须写明理由，否则半年后必被"优化"掉

---

## 20. 待确认（不阻塞开工）

1. 应用中文名用「织界」还是另起？
2. 默认单章字数：2000 / 3000 / 可调？
3. 文风默认「网文爽感」还是「文学克制」？
4. 角色口癖强约束默认开启？（我倾向开）
5. 稽核误报倾向：保流畅（默认）还是保严谨？
6. 重写上限 2 次是否够？超过后挂起等人，还是继续尝试？

---

## 21. 下一步

**本计划不写代码，等你批准。**

批准后按 M0 → M9 推进。第一个能验证的点不是 UI，而是 **M1 状态层**：我会写一组"故意刁难"的测试——跳章、倒退、非法 hook 状态、delta 回滚——跑通了，后面所有功能才有地基。

M4 导入做完，你就可以拿自己的稿子跑一遍。**看它能不能读懂、接得上，比任何演示都说明问题。**
