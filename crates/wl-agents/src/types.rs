//! Agent 的输入输出结构（与 `docs/ENGINE_SPEC.md` 逐字段一致）。
//!
//! 所有结构均 `serde`（默认 snake_case）。凡枚举语义的字段在 LLM 输出里都先用
//! `String` 承载，再由映射函数解析成 `wl_core` 的强类型——因为模型只会写自然语言标签，
//! 而 `wl-core` 只接受稳定枚举。解析失败的处理见 [`crate::archivist`]。

use serde::{Deserialize, Serialize};

use wl_core::ChapterSummary;

use crate::ids::{prefix_for, slug};

/// Architect 的世界骨架。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchitectOutput {
    pub world_title: String,
    pub logline: String,
    #[serde(default)]
    pub entities: Vec<EntitySeed>,
    #[serde(default)]
    pub relations: Vec<RelationSeed>,
    #[serde(default)]
    pub facts: Vec<FactSeed>,
    #[serde(default)]
    pub hooks: Vec<HookSeed>,
}

/// 实体种子。`key` 是模型给的 ASCII slug（或中文，映射时会被规范化）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EntitySeed {
    pub key: String,
    /// `character` / `location` / `faction` / `item` / `concept` / `event` / `other`。
    pub kind: String,
    pub name: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub one_liner: String,
    #[serde(default)]
    pub sheet: serde_json::Value,
}

impl EntitySeed {
    /// 由 `kind` 前缀 + 规范化 `key` 派生稳定 id。
    ///
    /// 规则见 ARCHITECTURE §7：`character→char_`、`location→loc_`、
    /// `faction→fac_`、`item→item_`、`concept→con_`。key 只保留
    /// `[a-z0-9_]，非 ASCII（如中文）一律丢弃；为空时用 `001` 兜底。
    /// 多个空 key 的唯一化由 [`crate::ids::assign_entity_ids`] 负责。
    pub fn id(&self) -> String {
        let prefix = prefix_for(&self.kind);
        let s = slug(&self.key);
        if s.is_empty() {
            format!("{prefix}001")
        } else {
            format!("{prefix}{s}")
        }
    }
}

/// 关系种子（用 `src`/`dst` 的 key 引用实体）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RelationSeed {
    pub src: String,
    pub dst: String,
    pub kind: String,
    #[serde(default)]
    pub label: String,
    #[serde(default = "half")]
    pub strength: f32,
}

/// 事实种子（`subject` 用 key 引用实体）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FactSeed {
    pub subject: String,
    pub predicate: String,
    #[serde(rename = "object")]
    pub object: String,
    #[serde(default)]
    pub fact_type: String,
    #[serde(default)]
    pub locked: bool,
}

/// 伏笔种子。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HookSeed {
    pub title: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub expected_payoff: String,
}

fn half() -> f32 {
    0.5
}

// ------------------------- Producer / Worldsmith -------------------------

/// 产品经理给出的一个下一步选项，也是一张要派给团队的任务单。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProducerSuggestion {
    /// `write` / `expand_world` / `review_issues` / `tune_style` / `freeform`。
    ///
    /// 模型可能写错（比如把改设定写成 `freeform`）。宿主会用
    /// [`crate::delegate::normalize_suggestion`] 从 params / label / detail 反推真实类型，
    /// 保证任务仍然能派到正确的 Agent 手里。
    pub kind: String,
    pub label: String,
    pub detail: String,
    /// 结构化参数：write 用 chapters/guidance，expand_world 用 instruction/focus。
    pub params: serde_json::Value,
    /// 这张任务单交给谁：`showrunner` / `worldsmith` / `auditor` / `producer`。
    /// 空串表示由宿主按 kind 推断。
    pub assignee: String,
    /// 产品经理已经做出决定、无需用户再点一次。宿主仍会校验设置开关与任务类型。
    pub auto: bool,
    /// `pending` / `dispatched`；只用于界面提示，不阻止用户再跑一次。
    pub status: String,
    /// 真正派出去后拿到的任务 id，界面据此接管进度。
    pub job_id: String,
}

/// 产品经理的一次回复。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProducerOutput {
    #[serde(default)]
    pub reply: String,
    /// `execute` / `ask` / `decline`。空串表示模型没给判断，宿主按旧规则兜底。
    #[serde(default)]
    pub decision: String,
    #[serde(default)]
    pub suggestions: Vec<ProducerSuggestion>,
}

/// 产品经理的终审结论。
///
/// 它不参与前面的协作与互相说服，只对最终成品做产品级判断：
/// 方向是否对、有没有为了达成一致而偷偷改设定、是否还有不能接受的问题。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProducerReview {
    /// `approve` / `revise` / `block`。
    #[serde(default)]
    pub verdict: String,
    #[serde(default)]
    pub reason: String,
    /// 让人看见终审在担心什么。
    #[serde(default)]
    pub concerns: Vec<String>,
    /// `revise` 时交给 Writer 的硬约束（最多 3 条）。
    #[serde(default)]
    pub constraints: Vec<String>,
}

/// Worldsmith 的扩写结果：只含新增部分。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WorldExtendOutput {
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub entities: Vec<EntitySeed>,
    #[serde(default)]
    pub relations: Vec<RelationSeed>,
    #[serde(default)]
    pub facts: Vec<FactSeed>,
    #[serde(default)]
    pub hooks: Vec<HookSeed>,
}

/// Showrunner 输出：一拍节拍。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Beat {
    pub chapter_goal: String,
    pub conflict: String,
    pub stakes: String,
    pub turn: String,
    /// 3-5 个可写的场景节点：地点 + 谁做什么 + 冲突/转折。给 Writer 写长用的骨架。
    #[serde(default)]
    pub scenes: Vec<String>,
    #[serde(default)]
    pub cast: Vec<String>,
    #[serde(default)]
    pub location: String,
    #[serde(default)]
    pub hooks_to_advance: Vec<String>,
    #[serde(default)]
    pub forbidden: Vec<String>,
}

/// Casting 输出：是否需要新角色。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CastingOutput {
    pub needed: bool,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub character: Option<EntitySeed>,
}

/// Showrunner 输出信封。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShowrunnerOutput {
    pub beat: Beat,
}

/// 角色意图。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Intent {
    #[serde(default)]
    pub action: String,
    #[serde(default)]
    pub dialogue: String,
    #[serde(default)]
    pub inner: String,
    #[serde(default)]
    pub target: String,
    #[serde(default)]
    pub deception: bool,
    #[serde(default)]
    pub wants: String,
}

/// Actor 输出信封。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActorOutput {
    pub intent: Intent,
}

/// 骰子结果（Rust 派生，LLM 无权改判）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiceRoll {
    pub check: String,
    pub roll: i32,
    pub dc: i32,
    pub result: String,
}

/// 裁定后的单个事件。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OutcomeEvent {
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub actors: Vec<String>,
    #[serde(default)]
    pub result: String,
    #[serde(default)]
    pub consequence: String,
}

/// 裁定结果。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Outcome {
    #[serde(default)]
    pub events: Vec<OutcomeEvent>,
    #[serde(default)]
    pub notes: String,
}

/// Arbiter 输出信封。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArbiterOutput {
    pub outcome: Outcome,
}

/// 正文草稿。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Draft {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub body_md: String,
    #[serde(default)]
    pub scene_breaks: Vec<i32>,
}

/// Writer 输出信封。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WriterOutput {
    pub chapter: Draft,
}

/// Critic 四维评分（0-100）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Scores {
    #[serde(default)]
    pub prose: i32,
    #[serde(default)]
    pub dialogue: i32,
    #[serde(default)]
    pub pacing: i32,
    #[serde(default)]
    pub originality: i32,
}

/// Critic 输出。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CriticOutput {
    #[serde(default)]
    pub scores: Scores,
    /// AI 味程度（0-100，越低越好）。
    #[serde(default)]
    pub ai_flavor: i32,
    #[serde(default)]
    pub notes: Vec<String>,
    #[serde(default)]
    pub verdict: String,
}

/// 逐字引文证据的**行号引用**。
///
/// 模型只能给行号区间，`quote` 由宿主切片填充（PLAN §8.2）。模型若输出
/// `quote` 字段会被忽略（结构里根本没有该字段）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EvidenceRef {
    #[serde(default)]
    pub source_id: String,
    #[serde(default)]
    pub start_line: u32,
    #[serde(default)]
    pub end_line: u32,
}

/// Auditor 提出的一条问题草稿。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct IssueDraft {
    #[serde(default)]
    pub code: String,
    #[serde(rename = "type", default)]
    pub r#type: String,
    #[serde(default)]
    pub confidence: f32,
    #[serde(default)]
    pub claim: String,
    #[serde(default)]
    pub evidence: Vec<EvidenceRef>,
    #[serde(default)]
    pub conflicting_fact_ids: Vec<String>,
    #[serde(default)]
    pub explanation: String,
    #[serde(default)]
    pub suggested_fix: String,
}

/// Auditor 输出信封。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AuditorOutput {
    #[serde(default)]
    pub issues: Vec<IssueDraft>,
    /// 本轮实际检查过的维度，回归审查据此判断「上轮问题是否复查」。
    #[serde(default)]
    pub checked: Vec<String>,
}

/// Advocate 的一条辩驳。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Rebuttal {
    #[serde(default)]
    pub issue_code: String,
    /// `dismiss` / `uphold` / `uncertain`。
    #[serde(default)]
    pub verdict: String,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub evidence: Vec<EvidenceRef>,
}

/// Advocate 输出信封。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AdvocateOutput {
    #[serde(default)]
    pub rebuttals: Vec<Rebuttal>,
}

// ------------------------- Archivist / Delta -------------------------

/// 实体补丁草稿（kind/status 用 String）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EntityDraft {
    pub id: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub one_liner: String,
    #[serde(default)]
    pub sheet: serde_json::Value,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub first_appearance_chapter: Option<i32>,
}

/// 关系补丁草稿。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RelationDraft {
    pub id: String,
    #[serde(default)]
    pub src_id: String,
    #[serde(default)]
    pub dst_id: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub label: String,
    #[serde(default = "half")]
    pub strength: f32,
    #[serde(default)]
    pub note: String,
}

/// 事实写入草稿（fact_type/origin 用 String）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FactDraft {
    #[serde(default)]
    pub subject_id: String,
    #[serde(default)]
    pub predicate: String,
    #[serde(default)]
    pub object_text: String,
    #[serde(default)]
    pub fact_type: String,
    #[serde(default)]
    pub confidence: f32,
    #[serde(default)]
    pub origin: String,
    #[serde(default)]
    pub source_chapter: Option<i32>,
    #[serde(default)]
    pub locked: bool,
}

/// 事实选择器草稿。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FactSelectorDraft {
    #[serde(default)]
    pub subject_id: Option<String>,
    #[serde(default)]
    pub predicate: Option<String>,
}

/// 事实操作草稿。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FactOpsDraft {
    #[serde(default)]
    pub upsert: Vec<FactDraft>,
    #[serde(default)]
    pub expire: Vec<FactSelectorDraft>,
}

/// 开启伏笔草稿。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HookOpenDraft {
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub expected_payoff: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub depends_on: Vec<String>,
    #[serde(default)]
    pub pays_off_in_arc: Option<String>,
    #[serde(default)]
    pub start_chapter: Option<i32>,
}

/// 推进伏笔草稿。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HookAdvanceDraft {
    pub id: String,
    #[serde(default)]
    pub note: String,
}

/// 推迟伏笔草稿。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HookDeferDraft {
    pub id: String,
    #[serde(default)]
    pub reason: String,
}

/// 回收伏笔草稿。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HookResolveDraft {
    pub id: String,
    #[serde(default)]
    pub resolution: String,
}

/// 取代伏笔草稿。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HookSupersedeDraft {
    pub id: String,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub replacement_id: Option<String>,
}

/// 伏笔操作草稿。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HookOpsDraft {
    #[serde(default)]
    pub open: Vec<HookOpenDraft>,
    #[serde(default)]
    pub advance: Vec<HookAdvanceDraft>,
    #[serde(default)]
    pub defer: Vec<HookDeferDraft>,
    #[serde(default)]
    pub resolve: Vec<HookResolveDraft>,
    #[serde(default)]
    pub supersede: Vec<HookSupersedeDraft>,
}

/// 章节摘要草稿（world_id / chapter 由映射填充）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SummaryDraft {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub characters: Vec<String>,
    #[serde(default)]
    pub events: Vec<String>,
    #[serde(default)]
    pub state_changes: Vec<String>,
    #[serde(default)]
    pub hook_activity: Vec<String>,
    #[serde(default)]
    pub mood: String,
    #[serde(default)]
    pub chapter_type: String,
}

/// 设定变更草稿。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SettingChangeDraft {
    #[serde(default)]
    pub entity_id: String,
    #[serde(default)]
    pub field: String,
    #[serde(default)]
    pub old_value: String,
    #[serde(default)]
    pub new_value: String,
    #[serde(default)]
    pub reason: String,
}

/// 与 `wl_core::Delta` 同形，但枚举字段用 String 承载。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DeltaDraft {
    #[serde(default)]
    pub chapter: Option<i32>,
    #[serde(default)]
    pub entities: Vec<EntityDraft>,
    #[serde(default)]
    pub relations: Vec<RelationDraft>,
    #[serde(default)]
    pub facts: FactOpsDraft,
    #[serde(default)]
    pub hooks: HookOpsDraft,
    #[serde(default)]
    pub summary: Option<SummaryDraft>,
    #[serde(default)]
    pub setting_changes: Vec<SettingChangeDraft>,
}

/// Archivist 输出信封。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchivistOutput {
    pub delta: DeltaDraft,
}

// ------------------------- Import -------------------------

/// 导入抽取的事实（带章号）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ImportFact {
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub predicate: String,
    #[serde(rename = "object", default)]
    pub object: String,
    #[serde(default)]
    pub chapter: i32,
    #[serde(default)]
    pub fact_type: String,
    #[serde(default = "full")]
    pub confidence: f32,
}

fn full() -> f32 {
    1.0
}

/// 导入抽取的伏笔（带起始章）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ImportHook {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub start_chapter: i32,
    #[serde(default)]
    pub expected_payoff: String,
}

/// 一批导入抽取结果。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ImportOutput {
    #[serde(default)]
    pub entities: Vec<EntitySeed>,
    #[serde(default)]
    pub facts: Vec<ImportFact>,
    #[serde(default)]
    pub relations: Vec<RelationSeed>,
    #[serde(default)]
    pub hooks: Vec<ImportHook>,
}

// ------------------------- 导入规划（Librarian） -------------------------

/// 一份稿子在导入计划里的角色。
///
/// - `settings`：设定集 / 人物卡 / 大纲 / 世界观资料，作为 canon 对齐依据；
/// - `manuscript`：已定稿正文，切章后进入状态层；
/// - `draft`：编辑区里的草稿或尚未并入正文的片段，接在正文之后、标记为草稿；
/// - `ignore`：与本书无关的文件。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportFileRole {
    Settings,
    Manuscript,
    Draft,
    Ignore,
}

impl ImportFileRole {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "settings" | "setting" | "设定" | "设定集" => Some(Self::Settings),
            "manuscript" | "正文" | "main" => Some(Self::Manuscript),
            "draft" | "drafts" | "草稿" | "编辑区" => Some(Self::Draft),
            "ignore" | "skip" | "无关" => Some(Self::Ignore),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Settings => "settings",
            Self::Manuscript => "manuscript",
            Self::Draft => "draft",
            Self::Ignore => "ignore",
        }
    }
}

/// 模型对单个文件的归类。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ImportPlanFile {
    /// 输入里给出的文件路径，模型必须原样回抄。
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub reason: String,
}

/// Librarian 的导入规划：先理清文件，再总结这本书该怎么归档。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ImportPlanOutput {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub premise: String,
    #[serde(default)]
    pub genre: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub tone: String,
    #[serde(default)]
    pub files: Vec<ImportPlanFile>,
    #[serde(default)]
    pub notes: String,
}

// ------------------------- 切章（Editor） -------------------------

/// 一个章节/分段的起点（行号从 1 开始）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SplitChapterStart {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub start_line: u32,
    /// 结束行（含）；缺省时由下一章起点或文件末尾决定。
    #[serde(default)]
    pub end_line: Option<u32>,
    /// 结构层级（1 为最外层）。仅用于展示，导入单元仍以区间为准。
    #[serde(default)]
    pub level: Option<u32>,
}

/// 模型给出的切章结果。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ChapterSplitOutput {
    #[serde(default)]
    pub chapters: Vec<SplitChapterStart>,
    #[serde(default)]
    pub notes: String,
}

/// 对齐报告：冲突。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ConflictDraft {
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub entity: String,
    #[serde(default)]
    pub field: String,
    #[serde(default)]
    pub from_setting: String,
    #[serde(default)]
    pub from_text: String,
    #[serde(default)]
    pub chapters: Vec<i32>,
    #[serde(default)]
    pub severity: String,
}

/// 对齐报告：疑似同一对象。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DuplicateDraft {
    #[serde(default)]
    pub names: Vec<String>,
    #[serde(default)]
    pub reason: String,
}

/// 对齐报告。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ReconcileOutput {
    #[serde(default)]
    pub conflicts: Vec<ConflictDraft>,
    #[serde(default)]
    pub duplicates: Vec<DuplicateDraft>,
    #[serde(default)]
    pub missing: Vec<String>,
}

/// 审计统计（各层产出量 + 各严重度终局量）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditStats {
    pub l0: usize,
    pub l1: usize,
    pub l2: usize,
    pub blocked: usize,
    pub major: usize,
    pub minor: usize,
    pub pending: usize,
    pub dropped_citations: usize,
}

/// 审计报告。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AuditReport {
    pub issues: Vec<wl_core::Issue>,
    pub stats: AuditStats,
}

/// 最近若干章的结构化摘要（复用 `wl_core::ChapterSummary`）。
pub type RecentSummary = ChapterSummary;
