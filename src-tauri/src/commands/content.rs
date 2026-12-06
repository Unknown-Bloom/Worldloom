//! 世界内容：实体、事实、伏笔、关系、章节、文风。

use serde_json::{json, Value};
use tauri::State;
use wl_core::{Chapter, EntityKind, Fact, IssueStatus, WorldState};
use wl_text::{compare_style, style_fingerprint, StyleMetrics};

use crate::error::AppError;
use crate::views::{
    chapter_json, chapter_meta_json, graph_json, EntityView, FactView, HookView, RelationView,
};
use crate::AppState;

fn load(state: &AppState, world_id: &str) -> Result<(wl_core::World, WorldState), AppError> {
    let world = state
        .db
        .get_world(world_id)?
        .ok_or_else(|| AppError::not_found("世界"))?;
    let st = state.db.load_state(world_id)?;
    Ok((world, st))
}

#[tauri::command]
pub fn entities_list(
    state: State<'_, AppState>,
    world_id: String,
    kind: Option<String>,
) -> Result<Vec<EntityView>, AppError> {
    let (_, st) = load(&state, &world_id)?;
    let mut out: Vec<EntityView> = st.entities.iter().map(EntityView::from).collect();
    if let Some(k) = kind {
        if !k.is_empty() && k != "all" {
            out.retain(|e| e.kind == k);
        }
    }
    out.sort_by(|a, b| {
        a.kind
            .cmp(&b.kind)
            .then_with(|| a.first_appearance_chapter.cmp(&b.first_appearance_chapter))
            .then_with(|| a.name.cmp(&b.name))
    });
    Ok(out)
}

#[tauri::command]
pub fn facts_list(
    state: State<'_, AppState>,
    world_id: String,
    subject_id: Option<String>,
    active_only: Option<bool>,
    at_chapter: Option<i32>,
) -> Result<Vec<FactView>, AppError> {
    let (_, st) = load(&state, &world_id)?;
    let facts: Vec<&Fact> = if let Some(ch) = at_chapter {
        st.facts_at(ch)
    } else if active_only.unwrap_or(true) {
        st.active_facts().collect()
    } else {
        st.facts.iter().collect()
    };
    let name_of = |id: &str| {
        st.entities
            .iter()
            .find(|e| e.id == id)
            .map(|e| e.name.clone())
            .unwrap_or_else(|| id.to_string())
    };
    let mut out: Vec<FactView> = facts
        .into_iter()
        .filter(|f| {
            subject_id
                .as_ref()
                .map(|s| &f.subject_id == s)
                .unwrap_or(true)
        })
        .map(|f| FactView::from_fact(f, name_of(&f.subject_id)))
        .collect();
    out.sort_by(|a, b| {
        a.subject_name
            .cmp(&b.subject_name)
            .then_with(|| a.valid_from_chapter.cmp(&b.valid_from_chapter))
            .then_with(|| a.predicate.cmp(&b.predicate))
    });
    Ok(out)
}

#[tauri::command]
pub fn hooks_list(state: State<'_, AppState>, world_id: String) -> Result<Vec<HookView>, AppError> {
    let (_, st) = load(&state, &world_id)?;
    let mut out: Vec<HookView> = st.hooks.iter().map(HookView::from).collect();
    out.sort_by(|a, b| {
        a.start_chapter
            .cmp(&b.start_chapter)
            .then_with(|| a.last_advanced_chapter.cmp(&b.last_advanced_chapter))
            .then_with(|| a.id.cmp(&b.id))
    });
    Ok(out)
}

#[tauri::command]
pub fn relations_list(
    state: State<'_, AppState>,
    world_id: String,
) -> Result<Vec<RelationView>, AppError> {
    let (_, st) = load(&state, &world_id)?;
    Ok(st.relations.iter().map(RelationView::from).collect())
}

#[tauri::command]
pub fn graph_get(state: State<'_, AppState>, world_id: String) -> Result<Value, AppError> {
    let (_, st) = load(&state, &world_id)?;
    Ok(graph_json(&st.entities, &st.relations))
}

#[tauri::command]
pub fn chapters_list(state: State<'_, AppState>, world_id: String) -> Result<Vec<Value>, AppError> {
    let metas = state.db.list_chapter_metas(&world_id)?;
    Ok(metas.iter().map(chapter_meta_json).collect())
}

#[tauri::command]
pub fn chapter_get(state: State<'_, AppState>, id: String) -> Result<Value, AppError> {
    let ch = state
        .db
        .get_chapter(&id)?
        .ok_or_else(|| AppError::not_found("章节"))?;
    Ok(chapter_json(&ch))
}

#[tauri::command]
pub fn chapter_save(
    state: State<'_, AppState>,
    id: String,
    body_md: String,
) -> Result<Value, AppError> {
    let ch = state
        .db
        .get_chapter(&id)?
        .ok_or_else(|| AppError::not_found("章节"))?;
    let words = wl_ingest::count_words_zh(&body_md) as i32;
    let hash = blake3::hash(body_md.as_bytes()).to_hex().to_string();
    state
        .db
        .update_chapter_body(&id, &ch.title, &body_md, words, &hash)?;
    let mut updated = ch;
    updated.body_md = body_md;
    updated.word_count = words;
    updated.content_hash = hash;
    Ok(json!({
        "chapter": chapter_json(&updated),
        "realigned": true,
    }))
}

#[tauri::command]
pub fn world_stats(state: State<'_, AppState>, world_id: String) -> Result<Value, AppError> {
    let stats = state.db.stats(&world_id)?;
    let open = state
        .db
        .list_issues(&world_id, Some(IssueStatus::Open))?
        .len() as i64;
    Ok(json!({
        "entities": stats.entities,
        "facts": stats.facts,
        "hooks": stats.hooks,
        "chapters": stats.chapters,
        "issues": stats.issues,
        "openIssues": open,
        "words": stats.words,
        "costCny": stats.cost_cny,
    }))
}

#[tauri::command]
pub fn style_get(state: State<'_, AppState>, world_id: String) -> Result<Value, AppError> {
    let mut chapters = state.db.list_chapters(&world_id)?;
    chapters.sort_by_key(|c| c.idx);
    if chapters.is_empty() {
        return Ok(empty_style());
    }
    let split = chapters.len().saturating_sub(1).max(1);
    let baseline_text = chapters[..split]
        .iter()
        .map(|c| c.body_md.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let current = chapters.last().expect("non-empty");
    let base = style_fingerprint(&baseline_text);
    let cur = style_fingerprint(&current.body_md);
    let drift = compare_style(&base, &cur);
    Ok(render_style(&base, &cur, &drift, split, current.idx))
}

fn empty_style() -> Value {
    json!({
        "baselineLabel": "尚无基线",
        "currentLabel": "尚无正文",
        "metrics": [],
        "drift": []
    })
}

fn render_style(
    base: &StyleMetrics,
    cur: &StyleMetrics,
    drift: &[wl_text::StyleDrift],
    base_count: usize,
    current_idx: i32,
) -> Value {
    let metrics = vec![
        metric(
            "sentence",
            "句长中位数",
            base.median_sentence_len,
            cur.median_sentence_len,
            "字",
        ),
        metric(
            "dialogue",
            "对话占比",
            base.dialogue_ratio * 100.0,
            cur.dialogue_ratio * 100.0,
            "%",
        ),
        metric(
            "short",
            "短句比例",
            base.short_sentence_ratio * 100.0,
            cur.short_sentence_ratio * 100.0,
            "%",
        ),
        metric(
            "question",
            "疑问句比例",
            base.question_ratio * 100.0,
            cur.question_ratio * 100.0,
            "%",
        ),
        metric(
            "exclaim",
            "感叹句比例",
            base.exclamation_ratio * 100.0,
            cur.exclamation_ratio * 100.0,
            "%",
        ),
    ];
    let drift_json: Vec<Value> = drift
        .iter()
        .map(|d| {
            json!({
                "label": d.metric,
                "note": format!("{:+.0}%（{:.1} → {:.1}）", d.delta_pct, d.base, d.current),
                "level": if d.severe { "alert" } else if d.delta_pct.abs() > 8.0 { "drift" } else { "stable" }
            })
        })
        .collect();
    json!({
        "baselineLabel": format!("前{base_count}章"),
        "currentLabel": format!("第{current_idx}章"),
        "metrics": metrics,
        "drift": drift_json,
    })
}

fn metric(key: &str, label: &str, baseline: f64, current: f64, unit: &str) -> Value {
    json!({
        "key": key,
        "label": label,
        "baseline": round1(baseline),
        "current": round1(current),
        "unit": unit
    })
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

/// 供命令层复用的章节状态推断（导入章节在前端显示 imported）。
#[allow(dead_code)]
fn is_imported(ch: &Chapter) -> bool {
    matches!(ch.origin, wl_core::Origin::Imported)
}

/// 供命令层复用的实体类别解析。
#[allow(dead_code)]
fn parse_kind(k: &str) -> EntityKind {
    match k {
        "character" => EntityKind::Character,
        "location" => EntityKind::Location,
        "faction" => EntityKind::Faction,
        "item" => EntityKind::Item,
        "event" => EntityKind::Event,
        _ => EntityKind::Concept,
    }
}
