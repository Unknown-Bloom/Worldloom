//! 导入（入口 B）的 Agent 侧：分批抽取、设定对齐、分批器。

use crate::ctx::AgentCtx;
use crate::prompts;
use crate::schema;
use crate::types::{ChapterSplitOutput, ImportOutput, ImportPlanOutput, ReconcileOutput};
use crate::AgentError;

/// 让 Agent 按原书结构切章。
///
/// 只给它「候选行号 + 行内容」，章节起点必须从候选行里选，避免模型编造行号。
pub async fn split_chapters(
    ctx: &AgentCtx<'_>,
    file_name: &str,
    total_lines: usize,
    candidates: &str,
) -> Result<ChapterSplitOutput, AgentError> {
    let user = format!(
        "【文件】{file_name}\n【总行数】{total_lines}\n\n\
         【候选行（行号|内容）】\n{candidates}\n\n\
         请按这本书自己的排版切章，返回章节/分段的起始行。\
         start_line 必须是上面出现过的行号；目录、书名页、读法说明不要算作章节。"
    );
    ctx.json(
        "chapter_split",
        &prompts::system("chapter_split"),
        &user,
        schema::chapter_split(),
    )
    .await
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
