//! 最小 Agent 工具循环（参考 dsh 的「工具注册 + action/observation 循环」）。
//!
//! 设计取舍：
//! - Provider 不要求支持原生 function calling；模型每轮只输出一个 JSON 动作，
//!   宿主执行后把结果作为工具消息回灌。这样 DeepSeek / OpenAI 兼容网关 / Ollama
//!   都能用同一套协议。
//! - 工具只读文本，不碰数据库、不写文件；真正的副作用由调用方（切章预览）持有。
//! - 每一轮都会通过 [`ToolObserver`] 广播「思考、动作、观察」，UI 因此能看见
//!   Agent 是在读稿、搜索还是已经卡住。

use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;
use serde_json::{json, Value};
use wl_llm::{Message, Role};

use crate::ctx::AgentCtx;
use crate::AgentError;

/// 单次工具循环最多多少轮。防止模型互相踢皮球烧钱，而不是限制它读多少内容。
pub const MAX_TOOL_STEPS: u32 = 40;
/// 单次 `read_lines` 最多返回多少行。
pub const MAX_READ_LINES: usize = 1_500;
/// 单次工具结果最多多少字符（避免一轮把上下文撑爆）。
pub const MAX_TOOL_RESULT_CHARS: usize = 80_000;
/// 工具调用期间的心跳间隔。
const HEARTBEAT: Duration = Duration::from_secs(5);

/// 工具循环事件，供界面实时显示。
#[derive(Debug, Clone)]
pub struct ToolEvent {
    /// `thinking` / `thought` / `action` / `observation` / `heartbeat` / `finish`
    pub kind: String,
    /// 第几轮（从 1 开始）。
    pub step: u32,
    /// 短标题。
    pub title: String,
    /// 详细内容（模型思考或工具结果摘要）。
    pub detail: String,
}

/// 事件观察者。
pub type ToolObserver = Arc<dyn Fn(ToolEvent) + Send + Sync>;

/// 工具执行结果。
#[derive(Debug, Clone)]
pub struct ToolOutcome {
    /// 给界面看的摘要。
    pub summary: String,
    /// 回灌给模型的内容。
    pub content: String,
}

/// 模型的一轮动作。
#[derive(Debug, Clone, Deserialize)]
struct ToolCall {
    #[serde(default)]
    thought: String,
    #[serde(default)]
    action: String,
    #[serde(default)]
    args: Value,
}

/// 工具循环的最终产物。
#[derive(Debug, Clone)]
pub struct ToolLoopOutput {
    /// `finish` 动作提交的 JSON。
    pub finish: Value,
    /// 实际轮数。
    pub steps: u32,
}

/// 一套可插拔的工具箱。
///
/// `execute` 处理普通动作（读文件、搜索、查数据库……），`finish` 收口最终答案。
/// 新增工具时实现这个 trait，不需要改 agent loop。
pub trait AgentToolbox: Send + Sync {
    /// 执行一个工具动作，返回给模型与界面的结果。
    fn execute(&self, action: &str, args: &Value) -> Result<ToolOutcome, String>;
    /// 处理 `finish` 动作并归一化最终 JSON。
    fn finish(&self, args: &Value) -> Result<Value, String>;
}

impl AgentToolbox for TextWindow {
    fn execute(&self, action: &str, args: &Value) -> Result<ToolOutcome, String> {
        TextWindow::execute(self, action, args)
    }

    fn finish(&self, args: &Value) -> Result<Value, String> {
        TextWindow::finish(self, args)
    }
}

/// 只读文本工具箱：按行号读、按关键词搜、最后提交切章结果。
pub struct TextWindow {
    name: String,
    lines: Vec<String>,
}

impl TextWindow {
    /// 用整份文本构造窗口。
    pub fn new(name: &str, text: &str) -> Self {
        Self {
            name: name.to_string(),
            lines: text.lines().map(str::to_string).collect(),
        }
    }

    /// 总行数。
    pub fn total_lines(&self) -> usize {
        self.lines.len()
    }

    fn execute(&self, action: &str, args: &Value) -> Result<ToolOutcome, String> {
        match action {
            "read_lines" => Ok(self.read_lines(args)),
            "search_text" => self.search_text(args),
            other => Err(format!(
                "未知工具「{other}」；可用：read_lines / search_text / finish"
            )),
        }
    }

    fn read_lines(&self, args: &Value) -> ToolOutcome {
        let total = self.lines.len();
        if total == 0 {
            return ToolOutcome {
                summary: "文件是空的".into(),
                content: "文件没有任何行。".into(),
            };
        }
        let start = args
            .get("start")
            .and_then(Value::as_u64)
            .unwrap_or(1)
            .max(1) as usize;
        let requested_end = args
            .get("end")
            .and_then(Value::as_u64)
            .map(|v| v as usize)
            .unwrap_or(start.saturating_add(300))
            .max(start);
        let end = requested_end.min(total);
        if start > total {
            return ToolOutcome {
                summary: format!("起始行 {start} 超过总行数 {total}"),
                content: format!("文件共 {total} 行，start 不能超过 {total}。"),
            };
        }

        let mut body = String::new();
        let mut chars = 0usize;
        let mut last = start - 1;
        let mut hit_char_limit = false;
        for idx in start..=end {
            let line = &self.lines[idx - 1];
            let line_chars = line.chars().count() + 12;
            if idx > start && chars + line_chars > MAX_TOOL_RESULT_CHARS {
                hit_char_limit = true;
                break;
            }
            if idx - start >= MAX_READ_LINES {
                hit_char_limit = true;
                break;
            }
            body.push_str(&format!("{idx}|{line}\n"));
            chars += line_chars;
            last = idx;
        }
        let shown = if last >= start { last } else { start };
        let mut content = format!(
            "【文件】{}（共 {total} 行）\n【本次返回】第 {}–{} 行\n{}",
            self.name, start, shown, body
        );
        if hit_char_limit && shown < end {
            content.push_str(&format!(
                "\n（单次返回已达上限；继续读请从第 {} 行开始）",
                shown + 1
            ));
        }
        ToolOutcome {
            summary: format!("读取第 {start}–{shown} 行"),
            content,
        }
    }

    fn search_text(&self, args: &Value) -> Result<ToolOutcome, String> {
        let query = args
            .get("query")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        if query.is_empty() {
            return Err("search_text 需要非空的 query".into());
        }
        let limit = args
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(80)
            .clamp(1, 200) as usize;
        let needle = query.to_lowercase();
        let mut hits: Vec<String> = Vec::new();
        let mut total_hits = 0usize;
        let mut chars = 0usize;
        for (i, line) in self.lines.iter().enumerate() {
            if !line.to_lowercase().contains(&needle) {
                continue;
            }
            total_hits += 1;
            if hits.len() >= limit {
                continue;
            }
            let text = if line.chars().count() > 160 {
                format!("{}…", line.chars().take(160).collect::<String>())
            } else {
                line.clone()
            };
            let entry = format!("{}|{}\n", i + 1, text);
            chars += entry.chars().count();
            if chars > MAX_TOOL_RESULT_CHARS {
                break;
            }
            hits.push(entry);
        }
        let mut content = if hits.is_empty() {
            format!("没有找到「{query}」。可以换一个关键词，或直接 read_lines 抽查。")
        } else {
            format!(
                "【搜索】{query}\n【命中】{total_hits} 处{}\n{}",
                if total_hits > hits.len() {
                    format!("，本次显示 {} 处", hits.len())
                } else {
                    String::new()
                },
                hits.concat()
            )
        };
        if content.chars().count() > MAX_TOOL_RESULT_CHARS {
            content = content.chars().take(MAX_TOOL_RESULT_CHARS).collect();
        }
        Ok(ToolOutcome {
            summary: format!("搜索「{query}」：{total_hits} 处"),
            content,
        })
    }

    /// 归一化 `finish` 提交的章节区间。
    ///
    /// 关键规则：按 start_line 排序后，每章的结束行固定为下一章 start-1，
    /// 保证正文连续、不重叠、不丢字；最后一章尊重模型给的 end_line（可用来
    /// 排除文末附记），缺省到文件末尾。
    fn finish(&self, args: &Value) -> Result<Value, String> {
        let total = self.lines.len().max(1);
        let Some(items) = args.get("chapters").and_then(Value::as_array) else {
            return Err("finish 需要 chapters 数组".into());
        };
        let mut picked: Vec<(String, usize, usize, u32)> = Vec::new();
        for item in items {
            let start = item
                .get("start_line")
                .and_then(Value::as_u64)
                .unwrap_or(0) as usize;
            if start == 0 || start > self.lines.len() {
                continue;
            }
            if picked.iter().any(|(_, s, _, _)| *s == start) {
                continue;
            }
            let title = item
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            let explicit_end = item
                .get("end_line")
                .and_then(Value::as_u64)
                .map(|v| v as usize)
                .filter(|v| *v >= start)
                .map(|v| v.min(self.lines.len()));
            let level = item
                .get("level")
                .and_then(Value::as_u64)
                .unwrap_or(1)
                .clamp(1, 9) as u32;
            picked.push((title, start, explicit_end.unwrap_or(total), level));
        }
        if picked.is_empty() {
            return Err(format!(
                "没有合法的 start_line（文件共 {} 行，行号从 1 开始）",
                self.lines.len()
            ));
        }
        picked.sort_by_key(|(_, start, _, _)| *start);

        let mut normalized: Vec<Value> = Vec::with_capacity(picked.len());
        for i in 0..picked.len() {
            let (title, start, explicit_end, level) = picked[i].clone();
            let end = if i + 1 < picked.len() {
                picked[i + 1].1.saturating_sub(1)
            } else {
                explicit_end.min(total)
            };
            if end < start {
                continue;
            }
            normalized.push(json!({
                "title": title,
                "start_line": start,
                "end_line": end,
                "level": level,
            }));
        }
        if normalized.is_empty() {
            return Err("切章区间全部非法：start_line 必须递增且落在文件范围内".into());
        }
        let notes = args
            .get("notes")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        Ok(json!({ "chapters": normalized, "notes": notes }))
    }
}

/// 执行工具循环，直到模型提交 `finish`。
#[allow(clippy::too_many_arguments)]
pub async fn run_tool_loop(
    ctx: &AgentCtx<'_>,
    task: &str,
    system: &str,
    initial_user: String,
    schema: Value,
    window: &dyn AgentToolbox,
    observer: Option<&ToolObserver>,
) -> Result<ToolLoopOutput, AgentError> {
    let mut messages = vec![Message::new(Role::User, initial_user)];
    let mut seen_traces = 0usize;
    for step in 1..=MAX_TOOL_STEPS {
        notify(
            observer,
            ToolEvent {
                kind: "thinking".into(),
                step,
                title: format!("第 {step} 轮：请求模型"),
                detail: String::new(),
            },
        );
        let call: ToolCall = with_heartbeat(
            ctx.json_messages(task, system, messages.clone(), schema.clone()),
            observer.cloned(),
            step,
        )
        .await?;

        // 把这一轮的 reasoning_content 实时推给界面；它不是 JSON 的 thought 字段，
        // 而是推理模型真正的思考内容。
        let traces = ctx.traces();
        if traces.len() > seen_traces {
            for trace in &traces[seen_traces..] {
                if !trace.reasoning.trim().is_empty() {
                    notify(
                        observer,
                        ToolEvent {
                            kind: "reasoning".into(),
                            step,
                            title: format!("第 {step} 轮：模型推理"),
                            detail: trace.reasoning.clone(),
                        },
                    );
                }
            }
            seen_traces = traces.len();
        }

        if !call.thought.trim().is_empty() {
            notify(
                observer,
                ToolEvent {
                    kind: "thought".into(),
                    step,
                    title: format!("第 {step} 轮：Agent 的想法"),
                    detail: call.thought.clone(),
                },
            );
        }
        if call.action.trim().is_empty() {
            return Err(AgentError::InvalidOutput(format!(
                "{task}: 第 {step} 轮没有给出 action"
            )));
        }
        if call.action == "finish" {
            let finish = window
                .finish(&call.args)
                .map_err(|e| AgentError::InvalidOutput(format!("{task}: {e}")))?;
            return Ok(ToolLoopOutput {
                finish,
                steps: step,
            });
        }

        let outcome = window
            .execute(&call.action, &call.args)
            .map_err(|e| AgentError::InvalidOutput(format!("{task}: {e}")))?;
        notify(
            observer,
            ToolEvent {
                kind: "action".into(),
                step,
                title: format!("第 {step} 轮：{}", call.action),
                detail: outcome.summary.clone(),
            },
        );
        notify(
            observer,
            ToolEvent {
                kind: "observation".into(),
                step,
                title: "工具结果".into(),
                detail: truncate(&outcome.content, 600),
            },
        );

        let assistant = serde_json::to_string(&json!({
            "thought": call.thought,
            "action": call.action,
            "args": call.args,
        }))
        .unwrap_or_else(|_| "{}".into());
        messages.push(Message::new(Role::Assistant, assistant));
        messages.push(Message::new(
            Role::User,
            format!("【{} 的结果】\n{}", call.action, outcome.content),
        ));
    }
    Err(AgentError::InvalidOutput(format!(
        "{task}: 工具循环达到 {MAX_TOOL_STEPS} 轮仍未提交结果"
    )))
}

fn notify(observer: Option<&ToolObserver>, event: ToolEvent) {
    if let Some(observer) = observer {
        observer(event);
    }
}

fn truncate(text: &str, max: usize) -> String {
    let count = text.chars().count();
    if count <= max {
        return text.to_string();
    }
    format!("{}…", text.chars().take(max).collect::<String>())
}

/// 带心跳地等待一个模型调用：调用期间每 5 秒广播一次，界面能区分「正在生成」和「卡死」。
pub async fn with_heartbeat<F, T>(future: F, observer: Option<ToolObserver>, step: u32) -> T
where
    F: std::future::Future<Output = T>,
{
    tokio::pin!(future);
    let Some(observer) = observer else {
        return future.await;
    };
    let mut ticker = tokio::time::interval(HEARTBEAT);
    let started = std::time::Instant::now();
    ticker.tick().await;
    loop {
        tokio::select! {
            out = &mut future => return out,
            _ = ticker.tick() => {
                let observer = observer.clone();
                observer(ToolEvent {
                    kind: "heartbeat".into(),
                    step,
                    title: "模型仍在生成".into(),
                    detail: format!("已等待 {} 秒，可以继续等；中断后进度会保留。", started.elapsed().as_secs()),
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_and_search_are_numbered() {
        let w = TextWindow::new("a.txt", "第一章程\n第一天\n第二天\n尾");
        let out = w.read_lines(&json!({"start": 2, "end": 3}));
        assert!(out.content.contains("2|第一天"));
        assert!(out.content.contains("3|第二天"));
        assert!(!out.content.contains("1|第一章程"));
        let hit = w.search_text(&json!({"query": "第一"})).unwrap();
        assert!(hit.content.contains("1|第一章程"));
        assert!(hit.content.contains("2|第一天"));
    }

    #[test]
    fn finish_normalizes_to_contiguous_ranges() {
        let w = TextWindow::new("a.txt", "书名\n第一章程\n正文\n第二章程\n正文");
        let out = w
            .finish(&json!({"chapters":[
                {"title":"第一章程","start_line":2,"end_line":2},
                {"title":"第二章程","start_line":4}
            ]}))
            .unwrap();
        let chapters = out["chapters"].as_array().unwrap();
        assert_eq!(chapters[0]["end_line"], json!(3));
        assert_eq!(chapters[1]["end_line"], json!(5));
    }

    #[test]
    fn finish_rejects_out_of_range() {
        let w = TextWindow::new("a.txt", "只有一行");
        assert!(w.finish(&json!({"chapters":[{"start_line":9}]})).is_err());
    }

    #[test]
    fn duplicate_starts_are_collapsed() {
        let w = TextWindow::new("a.txt", "一\n二\n三");
        let out = w
            .finish(&json!({"chapters":[
                {"title":"a","start_line":1},
                {"title":"b","start_line":1}
            ]}))
            .unwrap();
        assert_eq!(out["chapters"].as_array().unwrap().len(), 1);
    }
}
