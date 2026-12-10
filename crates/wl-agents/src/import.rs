//! 导入（入口 B）的 Agent 侧：分批抽取、设定对齐、分批器。

use wl_llm::{Message, Role};

use crate::ctx::AgentCtx;
use crate::prompts;
use crate::schema;
use crate::tools::{run_tool_loop, TextWindow, ToolObserver};
use crate::types::{ChapterSplitOutput, ImportOutput, ImportPlanOutput, ReconcileOutput};
use crate::AgentError;

/// 追加式抽取会话的默认字符预算。超过后丢掉最早的批次对，保留设定根消息与最近上下文。
pub const DEFAULT_TRANSCRIPT_CHARS: usize = 120_000;

/// 导入抽取的追加式会话。
///
/// 反直觉但关键：每批请求都必须包含上一批的完整原文与模型输出。这样下一次请求的
/// messages 是上一次的**字节级前缀扩展**，DeepSeek 等 provider 的 prefix cache
/// 才能命中；如果每批都独立组装，只有 system + 设定集能命中，命中率会非常低。
pub struct ExtractTranscript {
    /// 已提交的消息流。第一条永远是稳定的任务/设定根消息。
    pub messages: Vec<Message>,
    /// 字符预算；超过后从最老的批次对开始丢弃。
    pub max_chars: usize,
}

impl ExtractTranscript {
    /// 新建会话。`settings` 会进入永远不丢的根消息。
    pub fn new(settings: &str, max_chars: usize) -> Self {
        let root = if settings.trim().is_empty() {
            "你是旧稿逆向工程师。接下来会分批给你正文；只抽取文本里确实出现的信息，\
             已在前几批出现过的实体沿用原名，不要重复创建。"
                .to_string()
        } else {
            format!(
                "【设定文档（canon）】\n{settings}\n\n\
                 你是旧稿逆向工程师。接下来会分批给你正文；只抽取文本里确实出现的信息，\
                 已在前几批出现过的实体沿用原名，不要重复创建。"
            )
        };
        Self {
            messages: vec![Message::new(Role::User, root)],
            max_chars: max_chars.max(20_000),
        }
    }

    /// 从断点恢复。空消息流按新会话处理。
    pub fn from_messages(messages: Vec<Message>, max_chars: usize) -> Self {
        if messages.is_empty() {
            Self::new("", max_chars)
        } else {
            Self {
                messages,
                max_chars: max_chars.max(20_000),
            }
        }
    }

    /// 当前消息流总字符数。
    pub fn chars(&self) -> usize {
        self.messages
            .iter()
            .map(|m| m.content.chars().count())
            .sum()
    }

    /// 在加入下一批前做上下文压缩：保留根消息与最近的批次对。
    fn compact_for(&mut self, next_chars: usize) {
        while self.messages.len() > 3 && self.chars() + next_chars > self.max_chars {
            // messages[0] 是根消息；[1] 是旧批次 user，[2] 是旧批次 assistant。
            self.messages.drain(1..=2);
        }
    }

    /// 构造下一批的 user 消息（不写入消息流，成功后才提交）。
    pub fn batch_user(&mut self, batch: &[(i32, String)]) -> Message {
        let first = self.messages.len() == 1;
        let mut user = String::new();
        if first {
            user.push_str("【待抽取正文】\n");
        } else {
            user.push_str(
                "【下一批正文】\n请继续抽取；已在前几批出现过的实体沿用原名，不要重复创建。\n",
            );
        }
        for (_, text) in batch {
            user.push_str(text);
            user.push_str("\n\n");
        }
        self.compact_for(user.chars().count());
        Message::new(Role::User, user)
    }

    /// 提交一批成功结果：追加 user + assistant 原文，形成下次请求的稳定前缀。
    pub fn commit(&mut self, user: Message, assistant_raw: String) {
        self.messages.push(user);
        self.messages.push(Message::new(Role::Assistant, assistant_raw));
    }
}

/// 在追加式会话里抽取一批章节。
pub async fn extract_batch_in_session(
    ctx: &AgentCtx<'_>,
    transcript: &mut ExtractTranscript,
    batch: &[(i32, String)],
) -> Result<ImportOutput, AgentError> {
    let system = ctx.resolve_system(
        "import_extract",
        &prompts::system("import_extract"),
        true,
    );
    let user = transcript.batch_user(batch);
    let mut messages = transcript.messages.clone();
    messages.push(user.clone());
    let (out, raw) = ctx
        .json_raw(
            "import_extract",
            &system,
            messages,
            schema::import_extract(),
        )
        .await?;
    transcript.commit(user, raw);
    Ok(out)
}

/// 让 Agent 用工具阅读全文、自己决定章节边界。
///
/// 不再限制「候选行」或固定前缀：Agent 可以先读目录、搜索关键词、分页读正文，
/// 最后提交带起止行号的区间。工具协议见 [`prompts::SPLIT_TOOL_PROTOCOL`]。
pub async fn split_chapters(
    ctx: &AgentCtx<'_>,
    file_name: &str,
    text: &str,
    observer: Option<&ToolObserver>,
) -> Result<ChapterSplitOutput, AgentError> {
    let window = TextWindow::new(file_name, text);
    let total_lines = window.total_lines();
    let system = match ctx.custom_prompt("chapter_split") {
        Some(custom) => format!(
            "{custom}\n\n{}\n\n{}",
            prompts::SPLIT_TOOL_PROTOCOL,
            prompts::JSON_SUFFIX
        ),
        None => format!(
            "{}\n\n{}\n\n{}",
            prompts::CHAPTER_SPLIT,
            prompts::SPLIT_TOOL_PROTOCOL,
            prompts::JSON_SUFFIX
        ),
    };
    let user = format!(
        "【文件】{file_name}\n【总行数】{total_lines}\n【总字数】{}\n\n\
         请先阅读开头与目录，再抽查章节边界，最后用 finish 提交切章结果。\
         这本书可能有实验性排版（卷/章程/日/幕混排），由你决定导入单元的层级与范围。",
        text.chars().count()
    );
    let out = run_tool_loop(
        ctx,
        "chapter_split",
        &system,
        user,
        schema::tool_action(),
        &window,
        observer,
    )
    .await?;
    serde_json::from_value(out.finish).map_err(|e| {
        AgentError::InvalidOutput(format!("chapter_split: 切章结果无法映射: {e}"))
    })
}

/// 导入前的规划：判断每个文件是设定集 / 正文 / 编辑区草稿，并总结书名、前提、类型与标签。
///
/// `brief` 是宿主整理的「文件清单 + 开头摘要」，`hint` 是用户补充说明。
pub async fn plan_import(
    ctx: &AgentCtx<'_>,
    brief: &str,
    hint: &str,
) -> Result<ImportPlanOutput, AgentError> {
    let mut user = String::from("【待导入文件清单】\n");
    user.push_str(brief);
    if !hint.trim().is_empty() {
        user.push_str("\n\n【用户补充说明】\n");
        user.push_str(hint.trim());
    }
    user.push_str(
        "\n\n请为每个文件给出 role（settings / manuscript / draft / ignore），\
         并总结这本书的 title / premise / genre / tags / tone。\
         path 必须原样回抄文件清单里的路径。",
    );
    ctx.json(
        "import_plan",
        &prompts::system("import_plan"),
        &user,
        schema::import_plan(),
    )
    .await
}

/// 抽取一批章节（3–5 章）。`settings` 为可选的设定文档原文。
pub async fn extract_batch(
    ctx: &AgentCtx<'_>,
    chapters: &[(i32, String)],
    settings: Option<&str>,
) -> Result<ImportOutput, AgentError> {
    let mut user = String::new();
    if let Some(s) = settings {
        user.push_str("【设定文档】\n");
        user.push_str(s);
        user.push_str("\n\n");
    }
    user.push_str("【待抽取正文】\n");
    for (idx, text) in chapters {
        user.push_str(&format!("=== 第{idx}章 ===\n{text}\n\n"));
    }
    ctx.json(
        "import_extract",
        &prompts::system("import_extract"),
        &user,
        schema::import_extract(),
    )
    .await
}

/// 设定与正文抽取结果的对齐报告（不自动合并）。
pub async fn reconcile(
    ctx: &AgentCtx<'_>,
    extract: &ImportOutput,
    settings: &str,
) -> Result<ReconcileOutput, AgentError> {
    let extract_json = serde_json::to_string_pretty(extract).unwrap_or_default();
    let user = format!(
        "【设定文档】\n{settings}\n\n【正文抽取结果】\n{extract_json}\n\n请给出对齐报告：冲突、疑似同人、遗漏。"
    );
    ctx.json(
        "reconcile",
        &prompts::system("reconcile"),
        &user,
        schema::reconcile(),
    )
    .await
}

/// 把章节序列切成带重叠的批次。
///
/// - `size` 为 0 时按 1 处理；`overlap` 不小于 `size` 时夹到 `size-1`，保证步进 ≥ 1。
/// - 保证**每章至少出现在一个批次里**（不丢章），且相邻批次重叠 `overlap` 章。
pub fn batch_chapters(
    chapters: &[(i32, String)],
    size: usize,
    overlap: usize,
) -> Vec<Vec<(i32, String)>> {
    if chapters.is_empty() {
        return Vec::new();
    }
    let size = size.max(1);
    let overlap = overlap.min(size.saturating_sub(1));
    let step = size - overlap;
    let mut out = Vec::new();
    let mut start = 0usize;
    while start < chapters.len() {
        let end = (start + size).min(chapters.len());
        out.push(chapters[start..end].to_vec());
        if end == chapters.len() {
            break;
        }
        start += step;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chapters(n: i32) -> Vec<(i32, String)> {
        (1..=n).map(|i| (i, format!("正文{i}"))).collect()
    }

    #[test]
    fn overlap_is_correct_and_no_chapter_lost() {
        let batches = batch_chapters(&chapters(5), 2, 1);
        assert_eq!(batches.len(), 4);
        assert_eq!(
            batches[0].iter().map(|c| c.0).collect::<Vec<_>>(),
            vec![1, 2]
        );
        assert_eq!(
            batches[1].iter().map(|c| c.0).collect::<Vec<_>>(),
            vec![2, 3]
        );
        let mut seen = std::collections::HashSet::new();
        for b in &batches {
            for (i, _) in b {
                seen.insert(*i);
            }
        }
        assert_eq!(seen.len(), 5);
    }

    #[test]
    fn whole_book_fits_in_one_batch() {
        let batches = batch_chapters(&chapters(3), 10, 2);
        assert_eq!(batches.len(), 1);
        assert_eq!(batches[0].len(), 3);
    }

    #[test]
    fn empty_input_yields_no_batches() {
        assert!(batch_chapters(&[], 3, 1).is_empty());
    }

    #[test]
    fn zero_size_is_treated_as_one() {
        let batches = batch_chapters(&chapters(3), 0, 0);
        assert_eq!(batches.len(), 3);
    }
}
