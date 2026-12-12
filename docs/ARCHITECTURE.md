# 织界 / Worldloom 架构（唯一事实来源）

> 版本 **v0.1**（M1 状态层）。本文档是架构与公共契约的唯一事实来源；任何接口变更
> 必须先改这里，再改代码。文件所有权见 `docs/OWNERSHIP.md`。
>
> 读者：各模块作者、`src-tauri` 集成方、验收方。

---

## 1. 产品一句话与两条入口

**不是「让 AI 写小说」，而是「养一个会自己写小说的世界」——或者接管你已经在养的那个。**

| 入口 | 用户状态 | 系统行为 |
|---|---|---|
| **A. 从零孵化** | 只有一个念头或几张角色卡 | Architect 生成世界骨架 → Casting 补角色 → 自治循环开始跑 |
| **B. 接管续写** | 已写了若干章、有自己的设定 | 导入 → 逆向重建世界状态 → 设定体检 → 从末章接着写 |

两条入口**同等重要**，共享同一套状态层（本 crate 的 `WorldState`）。入口 B 的「基线化」
本质是：把导入出的实体/事实/伏笔装配成一个合法 `WorldState`，经 `finalize` 校验后作为
创世快照（第 0/1 章检查点）落库，后续 `apply_delta` 从末章继续。

---

## 2. crate 依赖图（单向，禁止回指）

```
                     ┌───────────────┐
                     │   wl-core     │  领域模型 + 状态层（本 crate）
                     └───────▲───────┘
        ┌──────────────┬─────┴────────┬───────────────┬───────────────┐
        │              │              │               │               │
   wl-store       wl-agents       wl-ingest       wl-text         wl-llm
        │              │  │            (独立)         (独立)         (独立)
        │              │  └──▶ wl-llm
        │              └─────▶ wl-text
        │
   src-tauri ──▶ 以上全部        worldloom-cli ──▶ 以上全部
```

规则（`docs/OWNERSHIP.md`）：

- **`wl-core` 不依赖任何内部 crate**，不做 IO，不 async。只有 `serde` / `serde_json` /
  `thiserror` / `chrono` / `blake3`（`uuid` 已声明但当前未用，保留给未来）。
- `wl-llm` / `wl-text` / `wl-ingest` 互不依赖，且只依赖 `wl-core`。
- `wl-agents` 可依赖 `wl-core` / `wl-llm` / `wl-text`，**不得**依赖 `wl-store` / `src-tauri`。
- 持久化只发生在 `wl-store` 与 `src-tauri`。
- 公共类型（`Fact` / `Hook` / `Issue` / `Delta` …）**只在 `wl-core` 定义一次**。

### 各 crate 职责 / 非职责

| crate | 职责 | 非职责 |
|---|---|---|
| `wl-core` | 领域模型、`Delta` 语义、`apply_delta` 原子应用、不变量校验、快照哈希 | IO、持久化、网络、并发、LLM 调用 |
| `wl-llm` | Provider trait、OpenAI 兼容、契约校验、自愈、计费 | 领域状态、DB |
| `wl-text` | bigram、BM25、图扩展、整条打包、文风指纹、L0 lint | 状态变更、DB |
| `wl-ingest` | 编码识别、docx/epub/txt/md 解析、切章 | 状态应用、DB |
| `wl-store` | 迁移、仓储、FTS5、快照持久化（序列化 `WorldState`/`Snapshot`） | 状态语义决策 |
| `wl-agents` | 14 类 Agent、稽核三件套、引擎循环；**构造 `Delta`** | 直接落库、直接改 canon、直接读 store |
| `worldloom-cli` | 无头演示与验收脚本 | 业务逻辑 |
| `src-tauri` | 薄命令层、事件、Tauri 配置、装配 | 业务逻辑 |

---

## 3. `wl-core` 公共 API（真实签名）

### 3.1 模型（`wl_core::model`，扁平 re-export 到 `wl_core::*`）

```rust
pub type Id = String;

pub struct World {
    pub id: Id, pub title: String, pub premise: String, pub genre: String,
    pub tone: String, pub entry_mode: EntryMode, pub canon_rules: Vec<String>,
    pub config: serde_json::Value, pub created_at: String,
}
pub enum EntryMode { Scratch, Import }

pub enum EntityKind { Character, Location, Faction, Item, Concept, Event, Other }
pub enum Origin { Imported, Derived, Generated, User }
pub enum EntityStatus { Active, Dead, Missing, Sealed }

pub struct Entity {
    pub id: Id, pub world_id: String, pub kind: EntityKind, pub name: String,
    pub aliases: Vec<String>, pub one_liner: String, pub sheet: serde_json::Value,
    pub origin: Origin, pub status: EntityStatus,
    pub first_appearance_chapter: Option<i32>, pub updated_at: String,
}

pub struct Relation {
    pub id: Id, pub world_id: String, pub src_id: String, pub dst_id: String,
    pub kind: String, pub label: String, pub strength: f32,
    pub since_chapter: Option<i32>, pub until_chapter: Option<i32>, pub note: String,
}

pub enum FactType { Canon, Derived, Rumor }

pub struct Fact {
    pub id: Id, pub world_id: String, pub subject_id: String, pub predicate: String,
    pub object_text: String, pub fact_type: FactType, pub confidence: f32,
    pub origin: Origin, pub source_chapter: i32, pub valid_from_chapter: i32,
    pub valid_until_chapter: Option<i32>, pub locked: bool, pub created_at: String,
}

pub enum HookStatus { Open, Progressing, Deferred, Resolved, Superseded }
impl HookStatus { pub fn is_terminal(self) -> bool; }

pub struct Hook {
    pub id: Id, pub world_id: String, pub title: String, pub kind: String,
    pub status: HookStatus, pub start_chapter: i32, pub last_advanced_chapter: i32,
    pub expected_payoff: String, pub notes: String, pub depends_on: Vec<String>,
    pub pays_off_in_arc: Option<String>,
}

pub struct ChapterSummary {
    pub world_id: String, pub chapter: i32, pub title: String,
    pub characters: Vec<String>, pub events: Vec<String>, pub state_changes: Vec<String>,
    pub hook_activity: Vec<String>, pub mood: String, pub chapter_type: String,
}

pub enum ChangeStatus { Pending, Applied, Rejected, Reverted }

pub struct SettingChange {
    pub id: Id, pub world_id: String, pub entity_id: String, pub field: String,
    pub old_value: String, pub new_value: String, pub status: ChangeStatus,
    pub source_chapter: i32, pub reason: String, pub created_at: String,
    pub resolved_at: Option<String>,
}

pub enum ChapterStatus { Draft, Auditing, NeedsFix, Final, Archived }

pub struct Chapter {
    pub id: Id, pub world_id: String, pub idx: i32, pub title: String,
    pub outline: serde_json::Value, pub body_md: String, pub word_count: i32,
    pub content_hash: String, pub status: ChapterStatus, pub origin: Origin,
    pub created_at: String,
}
```

所有枚举 `#[serde(rename_all = "snake_case")]`：`scratch`、`import`、`character`、
`imported`、`active`、`canon`、`open`、`pending`…，与 PLAN §12 SQL 字面量一致。

### 3.2 Issue（`wl_core::issue`）

```rust
pub enum Severity { Blocker, Major, Minor, Pending }
pub enum IssueStatus { Open, AutoFixed, HumanPending, Dismissed, Resolved }
pub enum AuditLayer { L0, L1, L2, L3, Checkup }   // 序列化为 l0 / l1 / … / checkup

pub struct Evidence { pub source_id: String, pub start_line: u32, pub end_line: u32, pub quote: String }

pub struct Issue {
    pub id: String, pub world_id: String, pub chapter_id: Option<String>,
    pub code: String, pub issue_type: String, pub severity: Severity, pub confidence: f32,
    pub evidence: Vec<Evidence>, pub conflicting_fact_ids: Vec<String>,
    pub explanation: String, pub suggested_fix: String, pub status: IssueStatus,
    pub layer: AuditLayer, pub created_at: String,
}
```

### 3.3 Delta（`wl_core::delta`）

```rust
pub struct Delta {
    pub chapter: i32, pub entities: Vec<EntityPatch>, pub relations: Vec<RelationPatch>,
    pub facts: FactOps, pub hooks: HookOps, pub summary: Option<ChapterSummary>,
    pub setting_changes: Vec<SettingChangeProposal>,
}

pub struct EntityPatch {
    pub id: String, pub kind: EntityKind, pub name: String, pub aliases: Vec<String>,
    pub one_liner: String, pub sheet: serde_json::Value, pub status: Option<EntityStatus>,
    pub first_appearance_chapter: Option<i32>,
}

pub struct RelationPatch {
    pub id: String, pub src_id: String, pub dst_id: String, pub kind: String,
    pub label: String, pub strength: f32, pub note: String,
}

pub struct FactInput {
    pub subject_id: String, pub predicate: String, pub object_text: String,
    pub fact_type: FactType, pub confidence: f32, pub origin: Origin,
    pub source_chapter: Option<i32>, pub locked: bool,
}

pub struct FactSelector { pub subject_id: Option<String>, pub predicate: Option<String> }
pub struct FactOps { pub upsert: Vec<FactInput>, pub expire: Vec<FactSelector> }  // Default

pub struct HookOpen {
    pub id: String, pub title: String, pub kind: String, pub expected_payoff: String,
    pub notes: String, pub depends_on: Vec<String>, pub pays_off_in_arc: Option<String>,
    pub start_chapter: Option<i32>,
}
pub struct HookAdvance  { pub id: String, pub note: String }
pub struct HookDefer    { pub id: String, pub reason: String }
pub struct HookResolve  { pub id: String, pub resolution: String }
pub struct HookSupersede{ pub id: String, pub reason: String, pub replacement_id: Option<String> }

pub struct HookOps {
    pub open: Vec<HookOpen>, pub advance: Vec<HookAdvance>, pub defer: Vec<HookDefer>,
    pub resolve: Vec<HookResolve>, pub supersede: Vec<HookSupersede>,
}  // Default

pub struct SettingChangeProposal {
    pub entity_id: String, pub field: String, pub old_value: String,
    pub new_value: String, pub reason: String,
}
```

### 3.4 状态层（`wl_core::state`）

```rust
pub struct WorldState {
    pub world_id: String, pub last_applied_chapter: i32,
    pub entities: Vec<Entity>, pub relations: Vec<Relation>, pub facts: Vec<Fact>,
    pub hooks: Vec<Hook>, pub summaries: Vec<ChapterSummary>,
    pub setting_changes: Vec<SettingChange>,
}

impl WorldState {
    pub fn empty(world_id: impl Into<String>) -> Self;          // last_applied_chapter = 0
    pub fn active_facts(&self) -> impl Iterator<Item = &Fact>;
    pub fn facts_at(&self, chapter: i32) -> Vec<&Fact>;        // 闭区间 [valid_from, valid_until]
    pub fn hooks_ranked(&self) -> Vec<&Hook>;                  // start → last_advanced → id
    pub fn overdue_hooks(&self, chapter: i32, threshold: i32) -> Vec<&Hook>;
    pub fn settings_at_chapter(&self, chapter: i32) -> Vec<&SettingChange>;
    pub fn state_hash(&self) -> String;                        // blake3(canonical_json)
}

pub fn apply_delta(base: &WorldState, delta: &Delta) -> Result<WorldState, StateError>;
pub fn validate_state(state: &WorldState) -> Vec<InvariantViolation>;
pub fn finalize(state: WorldState) -> Result<WorldState, StateError>;

pub struct Snapshot {
    pub world_id: String, pub chapter: i32, pub state_hash: String, pub state: WorldState,
}
pub fn make_snapshot(state: &WorldState) -> Snapshot;
pub fn restore_snapshot(snap: &Snapshot) -> Result<WorldState, StateError>;

pub struct InvariantViolation { pub code: String, pub detail: String }
```

### 3.5 错误（`wl_core::error`）

```rust
pub enum StateError {
    ProjectionGap { last: i32, requested: i32 },
    ChapterAlreadyApplied(i32),
    WorldMismatch,
    Invalid(Vec<InvariantViolation>),
    LockedFact { subject: String, predicate: String },
    IllegalHookTransition { id: String, from: HookStatus, to: HookStatus },
    MissingEntity(String),
    HookCycle(String),
    SnapshotHashMismatch,
    Serde(String),
}
impl From<serde_json::Error> for StateError;   // -> Serde
```

`StateError` 派生 `thiserror::Error`、`Clone`、`PartialEq`、`Eq`，便于测试断言与上层分类。

---

## 4. Delta 语义表

`apply_delta(base, delta)` 先做章号门禁，再在 `base.clone()` 上按
**entities → relations → facts → hooks → summary → setting_changes** 顺序应用，
最后 `validate_state`；任一失败返回 `Err`，`base` 不变。

| op | 前置条件 | 失败模式 | 幂等性 |
|---|---|---|---|
| 章号门禁 | `chapter == last+1` | `<=last`→`ChapterAlreadyApplied`；`>last+1`→`ProjectionGap` | 否（每章只进一次） |
| `EntityPatch`（id 不存在） | — | 无（新实体 `origin=Derived`） | 否（重复同 id 走合并分支） |
| `EntityPatch`（id 存在） | — | 无 | 合并本身幂等：aliases 并集去重、sheet 浅合并、name/one_liner 空则保留 |
| `RelationPatch`（新增） | 端点存在（可同 delta 新建） | 缺失→`MissingEntity` | strength 已 clamp，重复应用等价 |
| `RelationPatch`（更新） | `src/dst` 不变 | 改端点→`Invalid(INV-REL-ENDPOINTS)` | 覆盖可变字段，幂等 |
| `FactOps.expire` | 命中 active 且非 locked | 命中 locked→`LockedFact` | 幂等（只失效 active） |
| `FactOps.upsert` | subject 存在 | 主体缺失→`MissingEntity`；冲突 locked→`LockedFact` | 相同 active 三元组**跳过**，不产生重复 |
| `HookOps.open` | id 不重复 | 重复→`Invalid(INV-04)` | 否 |
| `HookOps.advance` | 非终态 | 终态→`IllegalHookTransition` | 幂等（重复 advance 只刷新同章 last_advanced） |
| `HookOps.defer` | 非终态 | 终态→`IllegalHookTransition` | 幂等；**不更新** `last_advanced_chapter` |
| `HookOps.resolve` | 非终态 | 终态→`IllegalHookTransition` | 幂等 |
| `HookOps.supersede` | 非终态、reason 非空、replacement 存在 | 空 reason→`Invalid(INV-HOOK-SUPERSEDE-REASON)`；replacement 缺→`MissingEntity` | 幂等 |
| `summary` | `chapter == delta.chapter` | 不等→`Invalid(INV-14)`；重复章→`Invalid(INV-05)` | 每章唯一 |
| `SettingChangeProposal` | entity_id 为空或存在 | 不存在→`Invalid(INV-13)` | 落为 `Pending`，可重复（id 内容派生） |

**事实失效规则**（PLAN §4.1）：upsert 前，把同 `(subject_id, predicate)` 的所有 active 事实
的 `valid_until_chapter = max(chapter-1, fact.valid_from_chapter)`。`expire` 同理。因此
「第 N 章新值」写入后，旧值在 `[valid_from, N-1]` 仍可回溯。

**strength 取值**：`clamp(0.0, 1.0)`（选择 clamp 而非拒绝，见 §8 差异记录）。
`Relation.since_chapter` 新增时取当前章号；`until_chapter` 当前恒 `None`（留给未来「关系终结」）。

---

## 5. 不变量清单（`validate_state` 产出，`apply_delta`/`finalize`/`restore` 强制执行）

| 编号 | 断言 |
|---|---|
| **INV-01** | entity id 唯一 |
| **INV-02** | relation id 唯一 |
| **INV-03** | fact id 唯一 |
| **INV-04** | hook id 唯一 |
| **INV-05** | summary 每章唯一（chapter 唯一） |
| **INV-06** | relation 的 `src_id`/`dst_id` 实体存在 |
| **INV-07** | fact 的 `subject_id` 实体存在 |
| **INV-08** | `1 <= valid_from_chapter <= valid_until.unwrap_or(i32::MAX)` |
| **INV-09** | 同一 `(subject_id, predicate)` 至多一条 active（`valid_until == None`） |
| **INV-10** | hook 的 `depends_on` 全部存在 |
| **INV-11** | hook 依赖图无环 |
| **INV-12** | `entity.first_appearance_chapter <= last_applied_chapter + 1`（若 Some） |
| **INV-13** | setting_change 的 `entity_id` 存在（为空表示世界级设定，跳过） |
| **INV-14** | summary.chapter ∈ `[1, last_applied_chapter]`；且 apply 时 `== delta.chapter` |
| **INV-15** | 所有实体的 `world_id` 与 `WorldState.world_id` 一致（relations/facts/hooks/setting_changes/summaries 同） |
| **INV-16** | relation.strength ∈ `[0,1]` |
| **INV-17** | setting_change id 唯一 |

附加（非编号、应用期即时错误）：`INV-REL-ENDPOINTS`（关系端点不可改）、
`INV-HOOK-SUPERSEDE-REASON`（取代必须写理由）。

---

## 6. 章节推进、快照与重写策略

### 6.1 推进

```text
snap(N-1) --apply_delta(delta_N)--> state(N) --make_snapshot--> snap(N)
```

- `apply_delta` 只接受 `delta.chapter == base.last_applied_chapter + 1`。
- 在 clone 上构建 `next`，全量 `validate_state` 通过才返回；失败 `base` 完全不变（无部分写入）。
- 每章结束由上层（`wl-store` / `src-tauri`）写 `Snapshot { chapter, state_hash, state }`。

### 6.2 快照与哈希

- `make_snapshot`：内嵌完整 `WorldState` + `chapter = last_applied_chapter` + `state_hash`。
- `restore_snapshot`：依次校验 `world_id`（→`WorldMismatch`）、`chapter`（→`SnapshotHashMismatch`）、
  重算 `state_hash`（→`SnapshotHashMismatch`），再跑 `validate_state`。
- `state_hash = blake3(canonical_json)`：哈希前把 `entities/relations/facts/hooks/setting_changes`
  按 id 排序、`summaries` 按 chapter 排序，实体 `aliases`、hook `depends_on` 内部再排序。
  因此**同一状态的不同插入顺序得到同一 hash**。`serde_json::Map` 默认 `BTreeMap`，对象键天然有序。

### 6.3 为什么取消 `allow_reapply`

PLAN §4.2 引用的 InkOS 原型有 `allow_reapply` 开关（允许 `delta.chapter <= last` 原地重放）。
**本实现不提供**，原因：

1. **原地重放会破坏事实时序**。事实失效是「把旧值 `valid_until` 设为 `chapter-1`」的副作用，
   重放同一章会把已经失效的历史事实再改一次，产生无法回溯的边界。
2. **hook 与 summary 的副作用不可逆**。`advance` 推进了 `last_advanced`，重放无法区分「再次推进」
   与「首次推进」；`resolve`/`supersede` 是终态，重放直接非法。
3. **正确做法是回到上一章快照重放**：`snap(N-1)` → 用新 delta 重跑第 N 章。语义干净、可验证，
   代价只是一次 clone + 重算，对单章数据量可忽略。

因此重写第 N 章 = 载入第 N-1 章快照 + 新 `delta_N` 重放，由上层调度，`wl-core` 不提供后门。

### 6.4 导入基线

入口 B：抽取结果装配成 `WorldState`（`origin=Imported`、设定 `fact_type=Canon`、`locked=1`），
`last_applied_chapter` 设为末章号，经 `finalize` 校验通过后作为创世快照落库。后续 `apply_delta`
从 `last+1` 继续。

---

## 7. 下游集成契约

### 7.1 id 规则（上层生成，`wl-core` 只校验唯一性/引用完整性）

| 前缀 | 含义 | 例 |
|---|---|---|
| `char_*` | 角色 | `char_linzhao` |
| `loc_*` | 地点 | `loc_dungeon` |
| `faction_*` | 势力 | `faction_archive` |
| `item_*` | 物品 | `item_copper_coin` |
| `concept_*` | 概念 | `concept_qi` |
| `event_*` | 事件 | `event_raid` |
| `rel_*` | 关系 | `rel_linzhao_shenyan` |
| `hook_*` | 伏笔 | `hook_coin_007` |
| `fact_*` | 事实（`wl-core` 内容派生） | `fact_1a2b…` |
| `chg_*` | 设定变更（`wl-core` 内容派生） | `chg_9f8e…` |

**名称 → id 必须在上层解析**：LLM 只会输出「林昭」「档案室」等名称。`wl-agents` 负责
先把名称映射到稳定 id（查既有实体/别名表，未命中再新建），再构造 `EntityPatch.id` /
`FactInput.subject_id` / `RelationPatch.src_id`。`wl-core` **不**接受裸名称，也不做名字匹配。

### 7.2 构造 Delta 的顺序纪律

- 同 delta 内：先 `entities`（保证关系/事实可引用），再 `relations`，再 `facts`，再 `hooks`。
- `FactInput.source_chapter = None` 时取当前章号；历史回填时显式给章号。
- `locked=true` 仅用于导入的 canon 事实；正文抽取一律 `locked=false`。
- 设定修改只走 `setting_changes`（落 `Pending`），**绝不**直接改实体/事实的 canon 值。

### 7.3 LLM 输出先过契约

`wl-agents` 不得直接 `serde_json::from_str` 模型输出。所有模型产出必须经 `wl-llm::contract`
做 schema 校验 + 自愈，再映射成 `Delta` / `Issue`。`wl-core` 只信任已通过契约的强类型输入。

---

## 8. 与 PLAN 的差异记录

| # | PLAN | 本实现 | 理由 |
|---|---|---|---|
| D1 | 有 `allow_reapply` 参数 | 移除，重写靠快照重放 | 见 §6.3 |
| D2 | 事实 id 未规定 | `fact_*` / `chg_*` 由内容 blake3 派生 | 同 delta 重放得同 id，`state_hash` 可复现（MockProvider 离线复现） |
| D3 | strength 未定 | `clamp(0,1)` | 选 clamp 而非拒绝：关系强度是软信号，越界应夹取而非阻断整章 |
| D4 | `EntityPatch.kind` 未明说是否可变 | 允许随 patch 更新 | 实体的分类随信息丰富可修正 |
| D5 | `Entity.origin` 未明说合并时是否改 | 合并保持原 `origin` | 导入实体不应被后续派生静默改标 |
| D6 | hook `notes` 记录方式未定 | advance/defer/resolve/supersede 的 note/reason/resolution 追加到 `notes`（换行分隔） | 保留变更轨迹，`notes` 为自由文本 |
| D7 | 设定变更 `old_value` 乐观并发（§5.2） | 本 crate 仅存储 `old_value`，并发比对留给上层 | `wl-core` 无 IO，比对在校验前由调用方做 |
| D8 | 关系 `until_chapter` | 恒 `None` | 未来「关系终结」语义未定，先占位 |

> 章节状态 `ChapterStatus`、`Chapter` 结构已按公共 API 冻结实现，但状态层不消费它们（章节正文/状态
> 归属 `wl-store` 与 `src-tauri`）。

---

## 9. 版本变更记录

### v0.1 — M1 状态层（本版）

- 新增 `wl-core` 全部公共类型与状态层实现：`WorldState` / `apply_delta` / `validate_state` /
  `finalize` / `Snapshot`（`make_snapshot` / `restore_snapshot`）/ `state_hash`。
- 事实时序化、写入即失效、locked 保护、幂等三元组。
- hook 五态状态机（defer 不算进展、终态锁定、supersede 需理由、依赖无环）。
- 设定四态审批 + `settings_at_chapter` 按章回溯；`facts_at` 历史回溯。
- 规范化哈希（插入顺序无关）；快照三重校验（world / chapter / hash）。
- 23 个验收测试（含跳章/重复章/回滚/锁定/终态/环/引用/快照/顺序无关/serde roundtrip）。
- 与 PLAN 的差异见 §8。
