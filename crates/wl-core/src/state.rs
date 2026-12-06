//! 状态层核心：`WorldState`、`apply_delta`、`validate_state`、快照与哈希。
//!
//! 这是 M1 的全部实现。设计约束见 ARCHITECTURE §4–§6。

use crate::delta::{Delta, EntityPatch, FactOps, HookOps, RelationPatch, SettingChangeProposal};
use crate::error::{InvariantViolation, StateError};
use crate::model::{
    ChangeStatus, ChapterSummary, Entity, EntityStatus, Fact, Hook, HookStatus, Origin, Relation,
    SettingChange,
};
use crate::util::{now_rfc3339, stable_id};
use serde::{Deserialize, Serialize};
use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};

/// 世界的完整运行时状态。所有字段为纯数据，可序列化落库。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorldState {
    pub world_id: String,
    /// 已应用的最后一章。0 表示空状态（尚无任何章节）。
    pub last_applied_chapter: i32,
    pub entities: Vec<Entity>,
    pub relations: Vec<Relation>,
    pub facts: Vec<Fact>,
    pub hooks: Vec<Hook>,
    pub summaries: Vec<ChapterSummary>,
    pub setting_changes: Vec<SettingChange>,
}

impl WorldState {
    /// 空状态。`last_applied_chapter = 0`，因此第一个 delta 必须是第 1 章。
    pub fn empty(world_id: impl Into<String>) -> Self {
        Self {
            world_id: world_id.into(),
            last_applied_chapter: 0,
            entities: Vec::new(),
            relations: Vec::new(),
            facts: Vec::new(),
            hooks: Vec::new(),
            summaries: Vec::new(),
            setting_changes: Vec::new(),
        }
    }

    /// 当前有效的事实（`valid_until_chapter == None`）。
    pub fn active_facts(&self) -> impl Iterator<Item = &Fact> {
        self.facts
            .iter()
            .filter(|f| f.valid_until_chapter.is_none())
    }

    /// 第 `chapter` 章时有效的全部事实（含历史已失效的）。区间闭：`[valid_from, valid_until]`。
    pub fn facts_at(&self, chapter: i32) -> Vec<&Fact> {
        self.facts
            .iter()
            .filter(|f| {
                f.valid_from_chapter <= chapter
                    && chapter <= f.valid_until_chapter.unwrap_or(i32::MAX)
            })
            .collect()
    }

    /// 按 `start_chapter → last_advanced_chapter → id` 确定性排序（PLAN §4.3）。
    pub fn hooks_ranked(&self) -> Vec<&Hook> {
        let mut v: Vec<&Hook> = self.hooks.iter().collect();
        v.sort_by(|a, b| {
            a.start_chapter
                .cmp(&b.start_chapter)
                .then(a.last_advanced_chapter.cmp(&b.last_advanced_chapter))
                .then(a.id.cmp(&b.id))
        });
        v
    }

    /// 超期伏笔：`status ∈ {Open, Progressing}` 且 `chapter - last_advanced_chapter > threshold`。
    ///
    /// 注意按 `last_advanced_chapter` 而非 `start_chapter` 计算——埋了没动和埋了在推进是两回事。
    pub fn overdue_hooks(&self, chapter: i32, threshold: i32) -> Vec<&Hook> {
        let mut v: Vec<&Hook> = self
            .hooks
            .iter()
            .filter(|h| {
                matches!(h.status, HookStatus::Open | HookStatus::Progressing)
                    && chapter - h.last_advanced_chapter > threshold
            })
            .collect();
        v.sort_by(|a, b| {
            a.start_chapter
                .cmp(&b.start_chapter)
                .then(a.last_advanced_chapter.cmp(&b.last_advanced_chapter))
                .then(a.id.cmp(&b.id))
        });
        v
    }

    /// 第 `chapter` 章时的设定视图：只取 `Applied` 且 `source_chapter <= chapter` 的变更，
    /// 同 `(entity_id, field)` 取 `source_chapter` 最新的一条（同章取 id 较大者，确定性）。
    pub fn settings_at_chapter(&self, chapter: i32) -> Vec<&SettingChange> {
        let mut latest: HashMap<(&str, &str), &SettingChange> = HashMap::new();
        for sc in &self.setting_changes {
            if sc.status != ChangeStatus::Applied || sc.source_chapter > chapter {
                continue;
            }
            let key = (sc.entity_id.as_str(), sc.field.as_str());
            match latest.entry(key) {
                Entry::Occupied(mut e) => {
                    let cur = *e.get();
                    if (sc.source_chapter, sc.id.as_str()) > (cur.source_chapter, cur.id.as_str()) {
                        e.insert(sc);
                    }
                }
                Entry::Vacant(e) => {
                    e.insert(sc);
                }
            }
        }
        let mut out: Vec<&SettingChange> = latest.into_values().collect();
        out.sort_by(|a, b| {
            a.entity_id
                .as_str()
                .cmp(b.entity_id.as_str())
                .then(a.field.as_str().cmp(b.field.as_str()))
        });
        out
    }

    /// 规范化哈希：`blake3(canonical_json)`，与数组插入顺序无关。
    pub fn state_hash(&self) -> String {
        let value = self.canonical_value();
        let json = serde_json::to_string(&value).unwrap_or_default();
        blake3::hash(json.as_bytes()).to_hex().to_string()
    }

    /// 构造排序后的规范化 JSON。数组按稳定主键排序，`Vec<String>` 内部也排序，
    /// 保证「同一状态、不同插入顺序」得到同一字符串。
    /// （`serde_json::Map` 默认是 `BTreeMap`，对象键本身已确定有序。）
    fn canonical_value(&self) -> serde_json::Value {
        let mut entities = self.entities.clone();
        entities.sort_by(|a, b| a.id.cmp(&b.id));
        for e in &mut entities {
            e.aliases.sort();
        }

        let mut relations = self.relations.clone();
        relations.sort_by(|a, b| a.id.cmp(&b.id));

        let mut facts = self.facts.clone();
        facts.sort_by(|a, b| a.id.cmp(&b.id));

        let mut hooks = self.hooks.clone();
        hooks.sort_by(|a, b| a.id.cmp(&b.id));
        for h in &mut hooks {
            h.depends_on.sort();
        }

        let mut summaries = self.summaries.clone();
        summaries.sort_by_key(|s| s.chapter);

        let mut setting_changes = self.setting_changes.clone();
        setting_changes.sort_by(|a, b| a.id.cmp(&b.id));

        serde_json::json!({
            "world_id": self.world_id,
            "last_applied_chapter": self.last_applied_chapter,
            "entities": entities,
            "relations": relations,
            "facts": facts,
            "hooks": hooks,
            "summaries": summaries,
            "setting_changes": setting_changes,
        })
    }
}

/// 应用一个 delta，返回新状态。`base` 不被修改（在 clone 上构建，失败即整体丢弃）。
///
/// 前置条件：`delta.chapter == base.last_applied_chapter + 1`。
/// - `<=` → `ChapterAlreadyApplied`（含倒退；不存在 allow_reapply）
/// - `>`  → `ProjectionGap`
pub fn apply_delta(base: &WorldState, delta: &Delta) -> Result<WorldState, StateError> {
    let last = base.last_applied_chapter;
    if delta.chapter <= last {
        return Err(StateError::ChapterAlreadyApplied(delta.chapter));
    }
    if delta.chapter > last + 1 {
        return Err(StateError::ProjectionGap {
            last,
            requested: delta.chapter,
        });
    }
    let chapter = delta.chapter;
    let mut next = base.clone();

    // 顺序很重要：先实体（后续关系/事实引用它们），再关系，再事实，再伏笔。
    apply_entities(&mut next, &delta.entities);
    apply_relations(&mut next, &delta.relations, chapter)?;
    apply_facts(&mut next, &delta.facts, chapter)?;
    apply_hooks(&mut next, &delta.hooks, chapter)?;

    if let Some(summary) = &delta.summary {
        if summary.chapter != chapter {
            return Err(StateError::Invalid(vec![InvariantViolation::new(
                "INV-14",
                format!(
                    "summary chapter {} != delta chapter {}",
                    summary.chapter, chapter
                ),
            )]));
        }
        let mut s = summary.clone();
        s.world_id = next.world_id.clone();
        next.summaries.push(s);
    }

    apply_setting_changes(&mut next, &delta.setting_changes, chapter);

    next.last_applied_chapter = chapter;

    // 语义级引用检查（给出比 Invalid 更具体的错误）。
    check_references(&next)?;
    check_hook_cycles(&next)?;

    let violations = validate_state(&next);
    if !violations.is_empty() {
        return Err(StateError::Invalid(violations));
    }
    Ok(next)
}

fn apply_entities(state: &mut WorldState, patches: &[EntityPatch]) {
    for p in patches {
        if let Some(e) = state.entities.iter_mut().find(|e| e.id == p.id) {
            for a in &p.aliases {
                if !e.aliases.contains(a) {
                    e.aliases.push(a.clone());
                }
            }
            if !p.name.is_empty() {
                e.name = p.name.clone();
            }
            if !p.one_liner.is_empty() {
                e.one_liner = p.one_liner.clone();
            }
            e.kind = p.kind;
            if let Some(st) = p.status {
                e.status = st;
            }
            if let Some(fa) = p.first_appearance_chapter {
                e.first_appearance_chapter = Some(fa);
            }
            e.sheet = merge_sheet(&e.sheet, &p.sheet);
            e.updated_at = now_rfc3339();
        } else {
            state.entities.push(Entity {
                id: p.id.clone(),
                world_id: state.world_id.clone(),
                kind: p.kind,
                name: p.name.clone(),
                aliases: p.aliases.clone(),
                one_liner: p.one_liner.clone(),
                sheet: p.sheet.clone(),
                origin: Origin::Derived,
                status: p.status.unwrap_or(EntityStatus::Active),
                first_appearance_chapter: p.first_appearance_chapter,
                updated_at: now_rfc3339(),
            });
        }
    }
}

/// 双方都是 object 时浅合并（新值覆盖），否则以新值为准；新值为 `null` 时保留旧值。
fn merge_sheet(old: &serde_json::Value, new: &serde_json::Value) -> serde_json::Value {
    match (old, new) {
        (serde_json::Value::Object(o), serde_json::Value::Object(n)) => {
            let mut merged = o.clone();
            for (k, v) in n {
                merged.insert(k.clone(), v.clone());
            }
            serde_json::Value::Object(merged)
        }
        (_, serde_json::Value::Null) => old.clone(),
        _ => new.clone(),
    }
}

fn apply_relations(
    state: &mut WorldState,
    patches: &[RelationPatch],
    chapter: i32,
) -> Result<(), StateError> {
    for p in patches {
        let strength = p.strength.clamp(0.0, 1.0);
        if let Some(r) = state.relations.iter_mut().find(|r| r.id == p.id) {
            if r.src_id != p.src_id || r.dst_id != p.dst_id {
                return Err(StateError::Invalid(vec![InvariantViolation::new(
                    "INV-REL-ENDPOINTS",
                    format!("relation {} endpoints are immutable", p.id),
                )]));
            }
            r.kind = p.kind.clone();
            r.label = p.label.clone();
            r.strength = strength;
            r.note = p.note.clone();
        } else {
            state.relations.push(Relation {
                id: p.id.clone(),
                world_id: state.world_id.clone(),
                src_id: p.src_id.clone(),
                dst_id: p.dst_id.clone(),
                kind: p.kind.clone(),
                label: p.label.clone(),
                strength,
                since_chapter: Some(chapter),
                until_chapter: None,
                note: p.note.clone(),
            });
        }
    }
    Ok(())
}

fn apply_facts(state: &mut WorldState, ops: &FactOps, chapter: i32) -> Result<(), StateError> {
    let world_id = state.world_id.clone();

    // 1) expire：显式失效
    for sel in &ops.expire {
        for f in state.facts.iter_mut() {
            if f.world_id != world_id || f.valid_until_chapter.is_some() {
                continue;
            }
            let subject_ok = match &sel.subject_id {
                Some(s) => s == &f.subject_id,
                None => true,
            };
            let predicate_ok = match &sel.predicate {
                Some(p) => p == &f.predicate,
                None => true,
            };
            if !(subject_ok && predicate_ok) {
                continue;
            }
            if f.locked {
                return Err(StateError::LockedFact {
                    subject: f.subject_id.clone(),
                    predicate: f.predicate.clone(),
                });
            }
            let deadline = (chapter - 1).max(f.valid_from_chapter);
            f.valid_until_chapter = Some(deadline);
        }
    }

    // 2) upsert：同 (subject, predicate) 旧值自动失效，完全相同的活动三元组幂等跳过
    for input in &ops.upsert {
        let identical = state.facts.iter().any(|f| {
            f.valid_until_chapter.is_none()
                && f.subject_id == input.subject_id
                && f.predicate == input.predicate
                && f.object_text == input.object_text
        });
        if identical {
            continue;
        }

        // 先检查锁定冲突（避免部分失效后才报错；虽然本次失败整体丢弃，语义上更干净）
        for f in state.facts.iter() {
            if f.world_id == world_id
                && f.valid_until_chapter.is_none()
                && f.subject_id == input.subject_id
                && f.predicate == input.predicate
                && f.locked
            {
                return Err(StateError::LockedFact {
                    subject: input.subject_id.clone(),
                    predicate: input.predicate.clone(),
                });
            }
        }

        // 再失效旧值
        for f in state.facts.iter_mut() {
            if f.world_id == world_id
                && f.valid_until_chapter.is_none()
                && f.subject_id == input.subject_id
                && f.predicate == input.predicate
            {
                let deadline = (chapter - 1).max(f.valid_from_chapter);
                f.valid_until_chapter = Some(deadline);
            }
        }

        let source_chapter = input.source_chapter.unwrap_or(chapter);
        let id = stable_id(
            "fact",
            &[
                &world_id,
                &input.subject_id,
                &input.predicate,
                &input.object_text,
                &chapter.to_string(),
                &source_chapter.to_string(),
            ],
        );
        state.facts.push(Fact {
            id,
            world_id: world_id.clone(),
            subject_id: input.subject_id.clone(),
            predicate: input.predicate.clone(),
            object_text: input.object_text.clone(),
            fact_type: input.fact_type,
            confidence: input.confidence,
            origin: input.origin,
            source_chapter,
            valid_from_chapter: chapter,
            valid_until_chapter: None,
            locked: input.locked,
            created_at: now_rfc3339(),
        });
    }
    Ok(())
}

fn hook_index(state: &WorldState, id: &str) -> Option<usize> {
    state.hooks.iter().position(|h| h.id == id)
}

fn ensure_transition(h: &Hook, to: HookStatus) -> Result<(), StateError> {
    if h.status.is_terminal() {
        Err(StateError::IllegalHookTransition {
            id: h.id.clone(),
            from: h.status,
            to,
        })
    } else {
        Ok(())
    }
}

fn append_note(notes: &mut String, extra: &str) {
    if extra.is_empty() {
        return;
    }
    if notes.is_empty() {
        notes.push_str(extra);
    } else {
        notes.push('\n');
        notes.push_str(extra);
    }
}

fn apply_hooks(state: &mut WorldState, ops: &HookOps, chapter: i32) -> Result<(), StateError> {
    let world_id = state.world_id.clone();

    // open
    for o in &ops.open {
        if state.hooks.iter().any(|h| h.id == o.id) {
            return Err(StateError::Invalid(vec![InvariantViolation::new(
                "INV-04",
                format!("duplicate hook id {}", o.id),
            )]));
        }
        let start = o.start_chapter.unwrap_or(chapter);
        state.hooks.push(Hook {
            id: o.id.clone(),
            world_id: world_id.clone(),
            title: o.title.clone(),
            kind: o.kind.clone(),
            status: HookStatus::Open,
            start_chapter: start,
            last_advanced_chapter: start,
            expected_payoff: o.expected_payoff.clone(),
            notes: o.notes.clone(),
            depends_on: o.depends_on.clone(),
            pays_off_in_arc: o.pays_off_in_arc.clone(),
        });
    }

    // advance
    for a in &ops.advance {
        let idx = hook_index(state, &a.id)
            .ok_or_else(|| StateError::MissingEntity(format!("hook {}", a.id)))?;
        ensure_transition(&state.hooks[idx], HookStatus::Progressing)?;
        let h = &mut state.hooks[idx];
        h.status = HookStatus::Progressing;
        h.last_advanced_chapter = chapter;
        append_note(&mut h.notes, &a.note);
    }

    // defer —— 关键：绝不更新 last_advanced_chapter
    for d in &ops.defer {
        let idx = hook_index(state, &d.id)
            .ok_or_else(|| StateError::MissingEntity(format!("hook {}", d.id)))?;
        ensure_transition(&state.hooks[idx], HookStatus::Deferred)?;
        let h = &mut state.hooks[idx];
        h.status = HookStatus::Deferred;
        // 推迟承诺不是进展的证据（PLAN §4.3）：这里刻意不写 last_advanced_chapter。
        append_note(&mut h.notes, &d.reason);
    }

    // resolve
    for r in &ops.resolve {
        let idx = hook_index(state, &r.id)
            .ok_or_else(|| StateError::MissingEntity(format!("hook {}", r.id)))?;
        ensure_transition(&state.hooks[idx], HookStatus::Resolved)?;
        let h = &mut state.hooks[idx];
        h.status = HookStatus::Resolved;
        append_note(&mut h.notes, &r.resolution);
    }

    // supersede
    for s in &ops.supersede {
        let idx = hook_index(state, &s.id)
            .ok_or_else(|| StateError::MissingEntity(format!("hook {}", s.id)))?;
        ensure_transition(&state.hooks[idx], HookStatus::Superseded)?;
        if s.reason.trim().is_empty() {
            return Err(StateError::Invalid(vec![InvariantViolation::new(
                "INV-HOOK-SUPERSEDE-REASON",
                format!("supersede of hook {} requires a non-empty reason", s.id),
            )]));
        }
        if let Some(rep) = &s.replacement_id {
            if hook_index(state, rep).is_none() {
                return Err(StateError::MissingEntity(format!(
                    "replacement hook {}",
                    rep
                )));
            }
        }
        let h = &mut state.hooks[idx];
        h.status = HookStatus::Superseded;
        append_note(&mut h.notes, &s.reason);
        if let Some(rep) = &s.replacement_id {
            append_note(&mut h.notes, &format!("superseded_by: {rep}"));
        }
    }

    Ok(())
}

fn apply_setting_changes(
    state: &mut WorldState,
    proposals: &[SettingChangeProposal],
    chapter: i32,
) {
    for p in proposals {
        let id = stable_id(
            "chg",
            &[
                &state.world_id,
                &p.entity_id,
                &p.field,
                &p.new_value,
                &chapter.to_string(),
            ],
        );
        state.setting_changes.push(SettingChange {
            id,
            world_id: state.world_id.clone(),
            entity_id: p.entity_id.clone(),
            field: p.field.clone(),
            old_value: p.old_value.clone(),
            new_value: p.new_value.clone(),
            // Agent 只能提案，默认待审；改 canon 必须人工接受。
            status: ChangeStatus::Pending,
            source_chapter: chapter,
            reason: p.reason.clone(),
            created_at: now_rfc3339(),
            resolved_at: None,
        });
    }
}

fn check_references(state: &WorldState) -> Result<(), StateError> {
    let entity_ids: HashSet<&str> = state.entities.iter().map(|e| e.id.as_str()).collect();
    for r in &state.relations {
        if !entity_ids.contains(r.src_id.as_str()) {
            return Err(StateError::MissingEntity(format!(
                "relation {} src {}",
                r.id, r.src_id
            )));
        }
        if !entity_ids.contains(r.dst_id.as_str()) {
            return Err(StateError::MissingEntity(format!(
                "relation {} dst {}",
                r.id, r.dst_id
            )));
        }
    }
    for f in &state.facts {
        if !entity_ids.contains(f.subject_id.as_str()) {
            return Err(StateError::MissingEntity(format!(
                "fact subject {}",
                f.subject_id
            )));
        }
    }
    let hook_ids: HashSet<&str> = state.hooks.iter().map(|h| h.id.as_str()).collect();
    for h in &state.hooks {
        for d in &h.depends_on {
            if !hook_ids.contains(d.as_str()) {
                return Err(StateError::MissingEntity(format!(
                    "hook {} depends on missing {}",
                    h.id, d
                )));
            }
        }
    }
    Ok(())
}

fn check_hook_cycles(state: &WorldState) -> Result<(), StateError> {
    if has_hook_cycle(&state.hooks) {
        let ids: Vec<&str> = state.hooks.iter().map(|h| h.id.as_str()).collect();
        return Err(StateError::HookCycle(ids.join(",")));
    }
    Ok(())
}

fn has_hook_cycle(hooks: &[Hook]) -> bool {
    let index: HashMap<&str, usize> = hooks
        .iter()
        .enumerate()
        .map(|(i, h)| (h.id.as_str(), i))
        .collect();
    let n = hooks.len();
    let adj: Vec<Vec<usize>> = hooks
        .iter()
        .map(|h| {
            h.depends_on
                .iter()
                .filter_map(|d| index.get(d.as_str()).copied())
                .collect()
        })
        .collect();
    // 0 = 未访问, 1 = 在当前 DFS 栈上, 2 = 已完成
    let mut color = vec![0u8; n];
    for u in 0..n {
        if color[u] == 0 && dfs_cycle(u, &adj, &mut color) {
            return true;
        }
    }
    false
}

fn dfs_cycle(u: usize, adj: &[Vec<usize>], color: &mut [u8]) -> bool {
    color[u] = 1;
    for &v in &adj[u] {
        if color[v] == 1 {
            return true;
        }
        if color[v] == 0 && dfs_cycle(v, adj, color) {
            return true;
        }
    }
    color[u] = 2;
    false
}

/// 全量不变量校验。返回全部违反项（空表示合法）。
///
/// 编号见 ARCHITECTURE §5。
pub fn validate_state(state: &WorldState) -> Vec<InvariantViolation> {
    let mut v = Vec::new();

    // INV-01..INV-03 / INV-05 主键唯一
    check_unique(
        state.entities.iter().map(|e| e.id.as_str()),
        "INV-01",
        "entity",
        &mut v,
    );
    check_unique(
        state.relations.iter().map(|r| r.id.as_str()),
        "INV-02",
        "relation",
        &mut v,
    );
    check_unique(
        state.facts.iter().map(|f| f.id.as_str()),
        "INV-03",
        "fact",
        &mut v,
    );
    check_unique(
        state.hooks.iter().map(|h| h.id.as_str()),
        "INV-04",
        "hook",
        &mut v,
    );
    check_unique(
        state.setting_changes.iter().map(|s| s.id.as_str()),
        "INV-17",
        "setting_change",
        &mut v,
    );

    let mut summary_chapters = HashSet::new();
    for s in &state.summaries {
        if !summary_chapters.insert(s.chapter) {
            v.push(InvariantViolation::new(
                "INV-05",
                format!("duplicate summary for chapter {}", s.chapter),
            ));
        }
    }

    let entity_ids: HashSet<&str> = state.entities.iter().map(|e| e.id.as_str()).collect();

    // INV-06 关系两端存在；INV-16 强度范围
    for r in &state.relations {
        if !entity_ids.contains(r.src_id.as_str()) {
            v.push(InvariantViolation::new(
                "INV-06",
                format!("relation {} src {} missing", r.id, r.src_id),
            ));
        }
        if !entity_ids.contains(r.dst_id.as_str()) {
            v.push(InvariantViolation::new(
                "INV-06",
                format!("relation {} dst {} missing", r.id, r.dst_id),
            ));
        }
        if !(0.0..=1.0).contains(&r.strength) {
            v.push(InvariantViolation::new(
                "INV-16",
                format!("relation {} strength {} out of [0,1]", r.id, r.strength),
            ));
        }
    }

    // INV-07 事实主体存在；INV-08 时间区间；INV-09 (s,p) 至多一条 active
    let mut active_pairs: HashSet<(&str, &str)> = HashSet::new();
    for f in &state.facts {
        if !entity_ids.contains(f.subject_id.as_str()) {
            v.push(InvariantViolation::new(
                "INV-07",
                format!("fact {} subject {} missing", f.id, f.subject_id),
            ));
        }
        let upper = f.valid_until_chapter.unwrap_or(i32::MAX);
        if f.valid_from_chapter < 1 || f.valid_from_chapter > upper {
            v.push(InvariantViolation::new(
                "INV-08",
                format!(
                    "fact {} range [{}, {}] invalid",
                    f.id, f.valid_from_chapter, upper
                ),
            ));
        }
        if f.valid_until_chapter.is_none()
            && !active_pairs.insert((f.subject_id.as_str(), f.predicate.as_str()))
        {
            v.push(InvariantViolation::new(
                "INV-09",
                format!(
                    "multiple active facts for ({}, {})",
                    f.subject_id, f.predicate
                ),
            ));
        }
    }

    // INV-10 depends_on 存在；INV-11 依赖无环
    let hook_ids: HashSet<&str> = state.hooks.iter().map(|h| h.id.as_str()).collect();
    for h in &state.hooks {
        for d in &h.depends_on {
            if !hook_ids.contains(d.as_str()) {
                v.push(InvariantViolation::new(
                    "INV-10",
                    format!("hook {} depends on missing {}", h.id, d),
                ));
            }
        }
    }
    if has_hook_cycle(&state.hooks) {
        v.push(InvariantViolation::new("INV-11", "hook dependency cycle"));
    }

    // INV-12 首登场章不得晚于 last_applied + 1
    for e in &state.entities {
        if let Some(fa) = e.first_appearance_chapter {
            if fa > state.last_applied_chapter + 1 {
                v.push(InvariantViolation::new(
                    "INV-12",
                    format!(
                        "entity {} first_appearance {} > last_applied+1 ({})",
                        e.id,
                        fa,
                        state.last_applied_chapter + 1
                    ),
                ));
            }
        }
    }

    // INV-13 设定变更实体存在（空 entity_id 表示世界级设定，跳过）
    for s in &state.setting_changes {
        if !s.entity_id.is_empty() && !entity_ids.contains(s.entity_id.as_str()) {
            v.push(InvariantViolation::new(
                "INV-13",
                format!("setting_change {} entity {} missing", s.id, s.entity_id),
            ));
        }
    }

    // INV-14 摘要章号区间
    for s in &state.summaries {
        if s.chapter < 1 || s.chapter > state.last_applied_chapter {
            v.push(InvariantViolation::new(
                "INV-14",
                format!(
                    "summary chapter {} out of [1, {}]",
                    s.chapter, state.last_applied_chapter
                ),
            ));
        }
    }

    // INV-15 world_id 一致性
    for e in &state.entities {
        if e.world_id != state.world_id {
            v.push(InvariantViolation::new(
                "INV-15",
                format!(
                    "entity {} world_id {} != {}",
                    e.id, e.world_id, state.world_id
                ),
            ));
        }
    }
    for r in &state.relations {
        if r.world_id != state.world_id {
            v.push(InvariantViolation::new(
                "INV-15",
                format!("relation {} world_id mismatch", r.id),
            ));
        }
    }
    for f in &state.facts {
        if f.world_id != state.world_id {
            v.push(InvariantViolation::new(
                "INV-15",
                format!("fact {} world_id mismatch", f.id),
            ));
        }
    }
    for h in &state.hooks {
        if h.world_id != state.world_id {
            v.push(InvariantViolation::new(
                "INV-15",
                format!("hook {} world_id mismatch", h.id),
            ));
        }
    }
    for s in &state.setting_changes {
        if s.world_id != state.world_id {
            v.push(InvariantViolation::new(
                "INV-15",
                format!("setting_change {} world_id mismatch", s.id),
            ));
        }
    }
    for s in &state.summaries {
        if s.world_id != state.world_id {
            v.push(InvariantViolation::new(
                "INV-15",
                format!("summary chapter {} world_id mismatch", s.chapter),
            ));
        }
    }

    v
}

fn check_unique<'a>(
    ids: impl Iterator<Item = &'a str>,
    code: &str,
    kind: &str,
    out: &mut Vec<InvariantViolation>,
) {
    let mut seen = HashSet::new();
    for id in ids {
        if !seen.insert(id) {
            out.push(InvariantViolation::new(
                code,
                format!("duplicate {kind} id {id}"),
            ));
        }
    }
}

/// 校验后原样返回（导入基线用）。非法 → `Invalid`。
pub fn finalize(state: WorldState) -> Result<WorldState, StateError> {
    let v = validate_state(&state);
    if !v.is_empty() {
        return Err(StateError::Invalid(v));
    }
    Ok(state)
}

/// 章节检查点。`state_hash` 是冗余校验位，用于检测 blob 损坏 / 篡改。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub world_id: String,
    pub chapter: i32,
    pub state_hash: String,
    pub state: WorldState,
}

/// 从状态生成快照（内嵌完整状态 + hash + 章号）。
pub fn make_snapshot(state: &WorldState) -> Snapshot {
    Snapshot {
        world_id: state.world_id.clone(),
        chapter: state.last_applied_chapter,
        state_hash: state.state_hash(),
        state: state.clone(),
    }
}

/// 从快照恢复状态，同时校验 world_id、章节号、hash，并跑一遍不变量校验。
pub fn restore_snapshot(snap: &Snapshot) -> Result<WorldState, StateError> {
    if snap.state.world_id != snap.world_id {
        return Err(StateError::WorldMismatch);
    }
    if snap.state.last_applied_chapter != snap.chapter {
        return Err(StateError::SnapshotHashMismatch);
    }
    if snap.state.state_hash() != snap.state_hash {
        return Err(StateError::SnapshotHashMismatch);
    }
    let v = validate_state(&snap.state);
    if !v.is_empty() {
        return Err(StateError::Invalid(v));
    }
    Ok(snap.state.clone())
}
