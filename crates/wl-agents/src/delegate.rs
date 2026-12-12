//! 产品经理任务单的归一化与派发判定。
//!
//! 模型给出的 `kind` 并不可靠：同一件事可能写成 `expand_world`、`setting`、
//! `改设定` 或干脆写成 `freeform`。如果宿主只按 `kind` 精确匹配，改设定的任务
//! 就永远到不了 Worldsmith 手里。这里用「结构参数优先、文本信号兜底」的确定性
//! 规则把任务单归一化，并决定哪一张可以不经用户点击直接派出。
//!
//! 这一层不执行任务，只回答两个问题：**这是什么任务**、**该交给谁**。

use serde_json::{json, Value};

use crate::types::ProducerSuggestion;

/// 产品经理能派给团队的任务类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskKind {
    Write,
    ExpandWorld,
    ReviewIssues,
    TuneStyle,
    Freeform,
}

impl TaskKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Write => "write",
            Self::ExpandWorld => "expand_world",
            Self::ReviewIssues => "review_issues",
            Self::TuneStyle => "tune_style",
            Self::Freeform => "freeform",
        }
    }

    /// 主责 Agent。`review_issues` / `tune_style` 是导航型任务，没有执行 Agent。
    pub fn assignee(self) -> &'static str {
        match self {
            Self::Write => "showrunner",
            Self::ExpandWorld => "worldsmith",
            Self::ReviewIssues => "auditor",
            Self::TuneStyle => "producer",
            Self::Freeform => "",
        }
    }

    /// 是否真的会启动一个后台引擎任务。
    pub fn executable(self) -> bool {
        matches!(self, Self::Write | Self::ExpandWorld)
    }

    /// 解析模型可能写出的各种同义标签；无法识别时返回 `None`。
    pub fn parse(raw: &str) -> Option<Self> {
        let normalized = raw
            .trim()
            .to_ascii_lowercase()
            .replace(['-', ' ', '/'], "_");
        match normalized.as_str() {
            "write" | "write_chapter" | "write_chapters" | "chapter" | "draft" | "generate"
            | "continue" | "continuation" | "续写" | "写作" | "正文" => Some(Self::Write),
            "expand_world" | "world_expand" | "expand" | "worldsmith" | "setting"
            | "setting_change" | "settings_change" | "canon" | "world" | "worldbuilding"
            | "build_world" | "lore" | "扩充" | "扩写" | "设定" | "世界观" => {
                Some(Self::ExpandWorld)
            }
            "review_issues" | "issues" | "issue" | "review" | "audit" | "check" | "inspect"
            | "稽核" | "审查" | "问题" => Some(Self::ReviewIssues),
            "tune_style" | "style" | "tone" | "prompt" | "thinking" | "settings"
            | "app_settings" | "参数" | "文风" | "风格" | "设置" => Some(Self::TuneStyle),
            "freeform" | "chat" | "ask" | "reply" | "other" | "none" | "讨论" | "闲聊" => {
                Some(Self::Freeform)
            }
            _ => None,
        }
    }

    /// 从一张已经归一化过的任务单反推类型。
    pub fn from_suggestion(s: &ProducerSuggestion) -> Self {
        Self::parse(&s.kind).unwrap_or(Self::Freeform)
    }
}

const EXPAND_WORDS: &[&str] = &[
    "设定",
    "世界观",
    "世界",
    "扩充",
    "扩展",
    "扩写",
    "补充",
    "补齐",
    "补完",
    "补厚",
    "补细",
    "canon",
    "正典",
    "铁律",
    "规则",
    "势力",
    "人物卡",
    "角色卡",
    "伏笔",
    "改设定",
    "修改设定",
    "调整设定",
    "加设定",
    "改成",
    "改为",
    "改一下",
    "重设",
    "修订",
];

const WRITE_WORDS: &[&str] = &[
    "续写",
    "写一",
    "写两",
    "写三",
    "写章",
    "下一章",
    "开写",
    "落笔",
    "正文",
    "章节",
    "推进剧情",
    "写下去",
    "接着写",
];

const REVIEW_WORDS: &[&str] = &[
    "问题",
    "矛盾",
    "冲突",
    "稽核",
    "审查",
    "审校",
    "体检",
    "清单",
    "检查",
    "拍板",
    "regression",
];

const STYLE_WORDS: &[&str] = &[
    "文风",
    "风格",
    "提示词",
    "思考强度",
    "温度",
    "参数",
    "调性",
    "文笔",
];

const FREE_WORDS: &[&str] = &["聊聊", "讨论", "怎么看", "意见", "建议", "解释"];

fn words_for(kind: TaskKind) -> &'static [&'static str] {
    match kind {
        TaskKind::Write => WRITE_WORDS,
        TaskKind::ExpandWorld => EXPAND_WORDS,
        TaskKind::ReviewIssues => REVIEW_WORDS,
        TaskKind::TuneStyle => STYLE_WORDS,
        TaskKind::Freeform => FREE_WORDS,
    }
}

fn hits(text: &str, words: &[&str]) -> i32 {
    if text.trim().is_empty() {
        return 0;
    }
    words.iter().filter(|word| text.contains(**word)).count() as i32
}

fn param_str<'a>(params: &'a Value, key: &str) -> Option<&'a str> {
    params
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|v| !v.is_empty())
}

fn param_num(params: &Value, key: &str) -> Option<f64> {
    params.get(key).and_then(Value::as_f64)
}

/// 给某个类型打分。结构参数是最可信的信号，文本只在没有参数时兜底。
fn score(kind: TaskKind, raw: Option<TaskKind>, s: &ProducerSuggestion, message: &str) -> i32 {
    let mut score = 0;

    // 模型明确写对的类型仍然有分量，但不能压过参数里的硬证据。
    if raw == Some(kind) && kind != TaskKind::Freeform {
        score += 6;
    }

    score += hits(&s.label, words_for(kind)).min(2) * 5;
    score += hits(&s.detail, words_for(kind)).min(3);
    score += hits(message, words_for(kind)).min(2);

    let params = &s.params;
    match kind {
        TaskKind::ExpandWorld => {
            if param_str(params, "instruction").is_some() {
                score += 8;
            }
            if param_str(params, "focus").is_some() {
                score += 2;
            }
            // 明确写了章节数/正文指导，基本不是设定任务。
            if param_num(params, "chapters").is_some() {
                score -= 4;
            }
        }
        TaskKind::Write => {
            if param_num(params, "chapters").is_some() {
                score += 6;
            }
            if param_str(params, "guidance").is_some() {
                score += 4;
            }
            // 有 instruction 时更像设定任务，不要因为 detail 里提到正文就抢走。
            if param_str(params, "instruction").is_some() {
                score -= 5;
            }
        }
        TaskKind::ReviewIssues => {
            if param_str(params, "issue").is_some() || param_str(params, "issue_id").is_some() {
                score += 6;
            }
        }
        TaskKind::TuneStyle => {
            if param_str(params, "style").is_some() || param_str(params, "prompt").is_some() {
                score += 6;
            }
        }
        TaskKind::Freeform => {}
    }
    score
}

fn best_kind(s: &ProducerSuggestion, message: &str, raw: Option<TaskKind>) -> (TaskKind, i32) {
    [
        TaskKind::Write,
        TaskKind::ExpandWorld,
        TaskKind::ReviewIssues,
        TaskKind::TuneStyle,
        TaskKind::Freeform,
    ]
    .into_iter()
    .map(|kind| (kind, score(kind, raw, s, message)))
    .max_by_key(|(_, value)| *value)
    .unwrap_or((TaskKind::Freeform, 0))
}

/// 归一化一张任务单，返回最终类型。
///
/// 做四件事：
/// 1. 用 params / label / detail / 用户原话反推真实 `kind`；
/// 2. 补齐 `assignee`，让界面能看见「这张单子交给谁」；
/// 3. 修正常见的参数错位（改设定把内容写进 guidance、续写把章数写进 instruction）；
/// 4. 清掉不可能执行的任务上的 `auto`，避免界面显示「已派出」但什么都没发生。
pub fn normalize_suggestion(s: &mut ProducerSuggestion, message: &str) -> TaskKind {
    normalize_suggestion_with(s, message, 5)
}

/// 与 [`normalize_suggestion`] 相同，但连写章数的上限由设置决定。
pub fn normalize_suggestion_with(
    s: &mut ProducerSuggestion,
    message: &str,
    max_chapters: u32,
) -> TaskKind {
    if !s.params.is_object() {
        s.params = json!({});
    }
    let raw = TaskKind::parse(&s.kind);
    let (best, best_score) = best_kind(s, message, raw);

    let chosen = match raw {
        // 模型给了一个明确、非 freeform 的类型：只有参数/标题给出足够强的反证才推翻。
        Some(kind) if kind != TaskKind::Freeform => {
            let raw_score = score(kind, raw, s, message);
            if best != kind && best_score > raw_score + 1 {
                best
            } else {
                kind
            }
        }
        // freeform / 未知：只要文本或参数有明显信号就接管。
        _ => {
            if best_score >= 4 {
                best
            } else {
                TaskKind::Freeform
            }
        }
    };
    // 有些模型会把「补设定」写成 write，并顺手塞一个 chapters=1。
    // 只要标题与 guidance 都在谈设定、且标题完全没有写作动词，就按设定任务处理。
    let label_expand = hits(&s.label, EXPAND_WORDS);
    let label_write = hits(&s.label, WRITE_WORDS);
    let guidance_expand = param_str(&s.params, "guidance")
        .map(|guidance| hits(guidance, EXPAND_WORDS))
        .unwrap_or(0);
    let chosen = if chosen == TaskKind::Write
        && param_str(&s.params, "instruction").is_none()
        && label_expand > 0
        && label_write == 0
        && guidance_expand > 0
    {
        TaskKind::ExpandWorld
    } else {
        chosen
    };

    s.kind = chosen.as_str().to_string();
    // 接单人跟着最终类型走：模型把「改设定」写成 write 时，不能再显示 showrunner。
    s.assignee = chosen.assignee().to_string();

    match chosen {
        TaskKind::ExpandWorld => {
            let instruction = param_str(&s.params, "instruction")
                .or_else(|| param_str(&s.params, "guidance"))
                .map(str::to_string)
                .or_else(|| non_empty(&s.detail))
                .or_else(|| non_empty(&s.label))
                .or_else(|| non_empty(message))
                .unwrap_or_default();
            let focus = param_str(&s.params, "focus").map(str::to_string);
            let params = s.params.as_object_mut().expect("params is object");
            params.insert("instruction".into(), json!(instruction));
            params.remove("guidance");
            params.remove("chapters");
            if let Some(focus) = focus {
                params.insert("focus".into(), json!(focus));
            }
        }
        TaskKind::Write => {
            let chapters = param_num(&s.params, "chapters")
                .unwrap_or(1.0)
                .round()
                .clamp(1.0, max_chapters.max(1) as f64) as u64;
            let guidance = param_str(&s.params, "guidance")
                .map(str::to_string)
                .or_else(|| non_empty(&s.detail));
            let params = s.params.as_object_mut().expect("params is object");
            params.insert("chapters".into(), json!(chapters));
            if let Some(guidance) = guidance {
                params.insert("guidance".into(), json!(guidance));
            }
            // instruction 是给 Worldsmith 的字段，别把它留在续写任务里。
            params.remove("instruction");
        }
        TaskKind::ReviewIssues | TaskKind::TuneStyle | TaskKind::Freeform => {}
    }

    if !chosen.executable() {
        s.auto = false;
    }
    chosen
}

fn non_empty(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// 批量归一化。返回每张任务单最终的类型，顺序与输入一致。
pub fn normalize_suggestions(
    suggestions: &mut [ProducerSuggestion],
    message: &str,
) -> Vec<TaskKind> {
    normalize_suggestions_with(suggestions, message, 5)
}

/// 与 [`normalize_suggestions`] 相同，但连写章数的上限由设置决定。
pub fn normalize_suggestions_with(
    suggestions: &mut [ProducerSuggestion],
    message: &str,
    max_chapters: u32,
) -> Vec<TaskKind> {
    suggestions
        .iter_mut()
        .map(|s| normalize_suggestion_with(s, message, max_chapters))
        .collect()
}

/// 用户是否把决定权交给了产品经理，或直接下了命令。
///
/// 只在明确的命令句上返回 true；带「怎么 / 哪些 / 看看 / 要不要」的询问句
/// 即使句尾没有问号也不会自动开工。
pub fn looks_like_command(message: &str) -> bool {
    let text = message.trim();
    if text.is_empty() {
        return false;
    }
    let lower = text.to_ascii_lowercase();
    let strong = [
        "你定",
        "你来定",
        "你决定",
        "你安排",
        "听你的",
        "随便",
        "看着办",
        "不用问",
        "别问",
        "就按",
        "开始吧",
        "动手",
        "去做",
        "帮我做",
        "直接做",
        "直接改",
        "直接写",
        "直接补",
        "现在就",
        "马上",
    ];
    if strong.iter().any(|word| lower.contains(word)) {
        return true;
    }

    let asking = [
        "怎么",
        "如何",
        "哪些",
        "哪个",
        "看看",
        "要不要",
        "能不能",
        "是否",
        "值不值",
        "为什么",
        "？",
        "?",
    ];
    if asking.iter().any(|word| lower.contains(word)) {
        return false;
    }

    let head: String = text.chars().take(16).collect();
    let verbs = [
        "续写",
        "写一",
        "写两",
        "写三",
        "开写",
        "接着写",
        "补一",
        "补充",
        "补细",
        "补厚",
        "扩展",
        "扩充",
        "扩写",
        "调整",
        "修改",
        "改成",
        "审一下",
        "检查",
        "整理",
        "把",
    ];
    verbs.iter().any(|verb| head.contains(verb))
}

/// 产品经理的回复是否在等用户确认，而不是已经决定开工。
///
/// 用在「用户点了某条建议、但模型没给 decision」的兜底：如果回复在问问题，
/// 就不能替它按下去。
pub fn reply_needs_confirmation(reply: &str) -> bool {
    let text = reply.trim();
    if text.is_empty() {
        return false;
    }
    if text.ends_with('?') || text.ends_with('？') {
        return true;
    }
    [
        "要不要",
        "是否",
        "需要你",
        "等你",
        "确认一下",
        "你希望",
        "你更想",
        "先不",
        "先别",
        "暂时不",
        "不建议",
        "等它结束",
    ]
    .iter()
    .any(|word| text.contains(word))
}

/// 从用户原话里推断最想做的任务类型。
fn intent_from_message(message: &str) -> Option<TaskKind> {
    let mut best: Option<(TaskKind, i32)> = None;
    for kind in [
        TaskKind::Write,
        TaskKind::ExpandWorld,
        TaskKind::ReviewIssues,
        TaskKind::TuneStyle,
    ] {
        let value = hits(message, words_for(kind));
        if value > 0 && best.map(|(_, v)| value > v).unwrap_or(true) {
            best = Some((kind, value));
        }
    }
    best.map(|(kind, _)| kind)
}

/// 选出这一轮可以「不点按钮直接派」的任务。
///
/// 优先级：
/// 1. 模型明确标了 `auto=true` 且真的可执行；
/// 2. 用户在命令产品经理，且任务类型与用户原话一致；
/// 3. 用户在命令产品经理，且只有一张可执行任务单。
pub fn pick_auto(message: &str, suggestions: &[ProducerSuggestion]) -> Option<usize> {
    let executable = |s: &ProducerSuggestion| TaskKind::from_suggestion(s).executable();

    if let Some(index) = suggestions.iter().position(|s| s.auto && executable(s)) {
        return Some(index);
    }
    if !looks_like_command(message) {
        return None;
    }
    if let Some(intent) = intent_from_message(message) {
        if let Some(index) = suggestions
            .iter()
            .position(|s| executable(s) && TaskKind::from_suggestion(s) == intent)
        {
            return Some(index);
        }
    }
    suggestions.iter().position(executable)
}

/// 任务单的人话摘要，用于回复里告诉用户「已经交给谁」。
pub fn dispatch_note(kind: TaskKind) -> &'static str {
    match kind {
        TaskKind::Write => "已经交给 Showrunner 带队的写作组，写出下一章。",
        TaskKind::ExpandWorld => "已经交给 Worldsmith 的设定组，按你的方向补设定。",
        TaskKind::ReviewIssues => "我把问题清单整理好，等你去拍板。",
        TaskKind::TuneStyle => "这是产品参数，需要你到设置里定。",
        TaskKind::Freeform => "这条我先记下，等你给更明确的方向。",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn suggestion(kind: &str, label: &str, detail: &str, params: Value) -> ProducerSuggestion {
        ProducerSuggestion {
            kind: kind.into(),
            label: label.into(),
            detail: detail.into(),
            params,
            ..Default::default()
        }
    }

    #[test]
    fn mislabeled_setting_task_is_routed_to_worldsmith() {
        let mut s = suggestion(
            "freeform",
            "把记忆税的征收方式补细",
            "补完逃避后果",
            json!({ "instruction": "补完征收方式与逃避后果" }),
        );
        assert_eq!(
            normalize_suggestion(&mut s, "把记忆税补细一点"),
            TaskKind::ExpandWorld
        );
        assert_eq!(s.kind, "expand_world");
        assert_eq!(s.assignee, "worldsmith");
        assert_eq!(
            s.params.get("instruction").and_then(Value::as_str),
            Some("补完征收方式与逃避后果")
        );
    }

    #[test]
    fn write_task_kept_when_guidance_mentions_settings() {
        let mut s = suggestion(
            "write",
            "续写 1 章",
            "顺着补完的设定往下写",
            json!({ "chapters": 2, "guidance": "围绕新设定写一场冲突" }),
        );
        assert_eq!(normalize_suggestion(&mut s, "续写两章"), TaskKind::Write);
        assert_eq!(s.assignee, "showrunner");
        assert_eq!(s.params.get("chapters").and_then(Value::as_u64), Some(2));
    }

    #[test]
    fn misplaced_guidance_is_moved_to_instruction() {
        let mut s = suggestion(
            "write",
            "补完世界铁律",
            "把征收规则写清楚",
            json!({ "guidance": "补完世界铁律的征收规则" }),
        );
        assert_eq!(
            normalize_suggestion(&mut s, "把设定补完"),
            TaskKind::ExpandWorld
        );
        assert_eq!(
            s.params.get("instruction").and_then(Value::as_str),
            Some("补完世界铁律的征收规则")
        );
        assert!(s.params.get("guidance").is_none());
    }

    #[test]
    fn write_with_setting_label_and_guidance_is_reassigned() {
        let mut s = suggestion(
            "write",
            "补充记忆税的征收规则",
            "把逃避后果补清楚",
            json!({ "chapters": 1, "guidance": "补完设定：征收方式与逃避后果" }),
        );
        assert_eq!(
            normalize_suggestion(&mut s, "把设定补完"),
            TaskKind::ExpandWorld
        );
        assert_eq!(s.assignee, "worldsmith");
        assert!(s.params.get("instruction").is_some());
    }

    #[test]
    fn question_reply_blocks_selected_fallback() {
        assert!(reply_needs_confirmation("要不要我先按这个方向扩充两条设定？"));
        assert!(reply_needs_confirmation("先别急着写，等你确认一下。"));
        assert!(!reply_needs_confirmation(
            "好，就按这条来。已经交给 Worldsmith。"
        ));
    }

    #[test]
    fn command_with_question_words_does_not_auto_dispatch() {
        assert!(!looks_like_command(
            "我想先把世界观补厚一点，帮我看看从哪儿下手最值。"
        ));
        assert!(!looks_like_command("最近有哪些问题需要我拍板？"));
        assert!(looks_like_command("先续写一章，保持现在的节奏。"));
        assert!(looks_like_command("你定，直接补设定"));
    }

    #[test]
    fn auto_picks_matching_task_for_command() {
        let write = suggestion(
            "write",
            "续写 1 章",
            "",
            json!({ "chapters": 1, "guidance": "" }),
        );
        let expand = suggestion(
            "expand_world",
            "扩充设定",
            "",
            json!({ "instruction": "补记忆税" }),
        );
        let list = vec![write, expand];
        assert_eq!(pick_auto("把记忆税补细", &list), Some(1));
        assert_eq!(pick_auto("续写一章", &list), Some(0));
        assert_eq!(pick_auto("你怎么看？", &list), None);
    }
}
