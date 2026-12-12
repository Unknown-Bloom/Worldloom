//! 上下文装配：从世界状态里挑出这一拍真正需要的东西。
//!
//! 三条纪律（PLAN §10.3）：
//! 1. 永远不传全文，只传装配结果；
//! 2. 装不下就整条跳过，绝不截半（截断可能切掉否定词，语义反转）；
//! 3. 设定与记忆预算独立，互不挤占。

use std::collections::{HashMap, HashSet};

use wl_core::{Fact, World, WorldState};
use wl_text::{expand_one_hop, pack, Bm25Index, Doc, PackItem};

pub struct ContextRequest<'a> {
    pub world: &'a World,
    pub state: &'a WorldState,
    pub chapter: i32,
    /// 这一拍的关键词：节拍目标 + 冲突 + 出场角色名。
    pub query: &'a str,
    /// 必须出场的实体 id。
    pub cast: &'a [String],
    pub style_sample: &'a str,
    /// 最近几章摘要。
    pub recent: usize,
    pub settings_budget: usize,
    pub memory_budget: usize,
    /// 检索候选实体数。
    pub search_hits: usize,
    /// 最终注入的实体数。
    pub entities: usize,
    /// 注入的未收伏笔数。
    pub hooks: usize,
}

#[derive(Debug, Default, Clone)]
pub struct ContextBundle {
    pub settings_text: String,
    pub memory_text: String,
    pub entity_ids: Vec<String>,
    pub omitted: usize,
}

pub fn build(req: &ContextRequest<'_>) -> ContextBundle {
    let state = req.state;

    // ---------- 1. 排序：BM25 + 名称强匹配 + 一跳图扩展 ----------
    let docs: Vec<Doc> = state
        .entities
        .iter()
        .map(|e| Doc {
            id: e.id.clone(),
            name: e.name.clone(),
            text: format!("{} {}", e.one_liner, render_sheet(&e.sheet)),
            priority: 0.0,
            aliases: e.aliases.clone(),
        })
        .collect();
    let index = Bm25Index::build(docs);
    let hits = index.search(req.query, req.search_hits.max(1));

    let edges: Vec<(String, String)> = state
        .relations
        .iter()
        .filter(|r| r.until_chapter.is_none())
        .map(|r| (r.src_id.clone(), r.dst_id.clone()))
        .collect();
    let mut scores: HashMap<String, f64> =
        expand_one_hop(&hits, &edges, 100.0).into_iter().collect();
    // 出场角色永远优先，哪怕查询没提到名字
    for id in req.cast {
        *scores.entry(id.clone()).or_insert(0.0) += 500.0;
    }

    let mut ranked: Vec<(String, f64)> = scores.into_iter().collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    ranked.truncate(req.entities.max(1));
    let selected: HashSet<String> = ranked.iter().map(|(id, _)| id.clone()).collect();

    let mut entity_ids: Vec<String> = ranked.into_iter().map(|(id, _)| id).collect();

    // ---------- 2. 设定包 ----------
    let mut items: Vec<PackItem> = Vec::new();
    let mut meta: Vec<String> = Vec::new();
    if !req.world.genre.trim().is_empty() {
        meta.push(format!("类型：{}", req.world.genre.trim()));
    }
    if !req.world.tags.is_empty() {
        meta.push(format!("标签：{}", req.world.tags.join(" + ")));
    }
    if !req.world.tone.trim().is_empty() {
        meta.push(format!("基调：{}", req.world.tone.trim()));
    }
    if !meta.is_empty() {
        items.push(PackItem {
            id: "world_meta".into(),
            title: "作品定位".into(),
            text: meta.join("\n"),
            kind: "设定".into(),
        });
    }
    if !req.world.canon_rules.is_empty() {
        items.push(PackItem {
            id: "canon".into(),
            title: "世界铁律".into(),
            text: req
                .world
                .canon_rules
                .iter()
                .map(|r| format!("- {r}"))
                .collect::<Vec<_>>()
                .join("\n"),
            kind: "设定".into(),
        });
    }

    for id in &entity_ids {
        let Some(e) = state.entities.iter().find(|e| &e.id == id) else {
            continue;
        };
        let mut head = format!("{}（{}）", e.name, kind_label(&e.kind));
        if !e.aliases.is_empty() {
            head.push_str(&format!("，又称：{}", e.aliases.join("、")));
        }
        let mut body = head;
        if !e.one_liner.is_empty() {
            body.push('\n');
            body.push_str(&e.one_liner);
        }
        let sheet = render_sheet(&e.sheet);
        if !sheet.is_empty() {
            body.push('\n');
            body.push_str(&sheet);
        }
        items.push(PackItem {
            id: e.id.clone(),
            title: e.name.clone(),
            text: body,
            kind: "角色卡".into(),
        });
    }

    // 事实按主语分组，保证一条记录完整
    let mut facts_by_subject: HashMap<&str, Vec<&Fact>> = HashMap::new();
    for f in state.active_facts() {
        if selected.contains(&f.subject_id) {
            facts_by_subject.entry(&f.subject_id).or_default().push(f);
        }
    }
    let mut subject_ids: Vec<&&str> = facts_by_subject.keys().collect();
    subject_ids.sort();
    for sid in subject_ids {
        let mut lines: Vec<String> = facts_by_subject[sid]
            .iter()
            .map(|f| {
                let tag = match f.fact_type {
                    wl_core::FactType::Canon => "正典",
                    wl_core::FactType::Derived => "推导",
                    wl_core::FactType::Rumor => "传闻",
                };
                format!("{}：{}（{}）", f.predicate, f.object_text, tag)
            })
            .collect();
        lines.sort();
        let name = state
            .entities
            .iter()
            .find(|e| e.id == **sid)
            .map(|e| e.name.clone())
            .unwrap_or_else(|| (**sid).to_string());
        items.push(PackItem {
            id: format!("facts_{sid}"),
            title: name,
            text: lines.join("\n"),
            kind: "已知事实".into(),
        });
    }

    let mut hooks: Vec<_> = state
        .hooks_ranked()
        .into_iter()
        .filter(|h| {
            matches!(
                h.status,
                wl_core::HookStatus::Open
                    | wl_core::HookStatus::Progressing
                    | wl_core::HookStatus::Deferred
            )
        })
        .take(req.hooks.max(1))
        .collect();
    hooks.sort_by_key(|h| h.id.clone());
    for h in hooks {
        items.push(PackItem {
            id: h.id.clone(),
            title: h.title.clone(),
            text: format!(
                "第{}章埋下，最后推进第{}章；打算：{}",
                h.start_chapter, h.last_advanced_chapter, h.expected_payoff
            ),
            kind: "未收伏笔".into(),
        });
    }

    let settings_pack = pack(&items, req.settings_budget);

    // ---------- 3. 记忆包 ----------
    let mut mem_items: Vec<PackItem> = Vec::new();
    let recent: Vec<_> = state
        .summaries
        .iter()
        .filter(|s| s.chapter < req.chapter)
        .rev()
        .take(req.recent)
        .collect();
    for s in recent.into_iter().rev() {
        let text = format!(
            "事件：{}\n变化：{}\n伏笔：{}",
            s.events.join("；"),
            s.state_changes.join("；"),
            s.hook_activity.join("；")
        );
        mem_items.push(PackItem {
            id: format!("summary_{}", s.chapter),
            title: format!("第{}章 {}", s.chapter, s.title),
            text,
            kind: "前情".into(),
        });
    }
    if !req.style_sample.is_empty() {
        mem_items.push(PackItem {
            id: "style".into(),
            title: "文风样本".into(),
            text: req.style_sample.to_string(),
            kind: "文风".into(),
        });
    }
    let memory_pack = pack(&mem_items, req.memory_budget);

    entity_ids.truncate(settings_pack.included.len().max(6));

    ContextBundle {
        settings_text: settings_pack.text,
        memory_text: memory_pack.text,
        entity_ids,
        omitted: settings_pack.skipped.len()
            + settings_pack.excerpted.len()
            + memory_pack.skipped.len(),
    }
}

fn kind_label(k: &wl_core::EntityKind) -> &'static str {
    match k {
        wl_core::EntityKind::Character => "角色",
        wl_core::EntityKind::Location => "地点",
        wl_core::EntityKind::Faction => "势力",
        wl_core::EntityKind::Item => "物品",
        wl_core::EntityKind::Concept => "概念",
        wl_core::EntityKind::Event => "事件",
        wl_core::EntityKind::Other => "其他",
    }
}

/// 把角色卡 JSON 压成可读的键值行。嵌套对象只展开一层，避免 prompt 里出现大段 JSON。
fn render_sheet(sheet: &serde_json::Value) -> String {
    let Some(obj) = sheet.as_object() else {
        return String::new();
    };
    let mut lines = Vec::new();
    for (k, v) in obj {
        let text = match v {
            serde_json::Value::String(s) => s.clone(),
            serde_json::Value::Number(n) => n.to_string(),
            serde_json::Value::Bool(b) => {
                if *b {
                    "是".into()
                } else {
                    "否".into()
                }
            }
            serde_json::Value::Array(a) => a
                .iter()
                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                .collect::<Vec<_>>()
                .join("、"),
            serde_json::Value::Null => continue,
            _ => continue,
        };
        if !text.is_empty() {
            lines.push(format!("{k}：{text}"));
        }
    }
    lines.join("\n")
}
