//! wl-store 集成测试。全部用 `open_memory`，不落盘。

use serde_json::json;
use wl_core::{
    make_snapshot, restore_snapshot, AuditLayer, ChangeStatus, Chapter, ChapterStatus,
    ChapterSummary, Entity, EntityKind, EntityStatus, EntryMode, Evidence, Fact, FactType, Hook,
    HookStatus, Issue, IssueStatus, Origin, Relation, SettingChange, Severity, World, WorldState,
};
use wl_store::{AgentRun, Db, ImportJob, StyleProfile};

// ---------------- fixtures ----------------

fn setup() -> Db {
    let db = Db::open_memory().unwrap();
    db.migrate().unwrap();
    db
}

fn sample_world(id: &str) -> World {
    World {
        id: id.into(),
        title: "记忆之城".into(),
        premise: "靠记忆交易的城市".into(),
        genre: "奇幻".into(),
        tags: vec!["奇幻".into(), "悬疑".into()],
        tone: "克制".into(),
        entry_mode: EntryMode::Scratch,
        canon_rules: vec!["禁止书写自己的名字".into(), "记忆可交易".into()],
        config: json!({"chapter_words": 2000}),
        created_at: "2026-12-06T00:00:00Z".into(),
    }
}

fn make_entity(id: &str, name: &str) -> Entity {
    Entity {
        id: id.into(),
        world_id: "w1".into(),
        kind: EntityKind::Character,
        name: name.into(),
        aliases: vec!["阿昭".into()],
        one_liner: "被抹去名字的抄写员".into(),
        sheet: json!({"age": 24, "abilities": ["过目不忘"]}),
        origin: Origin::Imported,
        status: EntityStatus::Active,
        first_appearance_chapter: Some(1),
        updated_at: "2026-12-06T00:00:00Z".into(),
    }
}

/// 一个字段齐全、通过 `validate_state` 的完整状态（可直接用于快照恢复）。
fn full_state(world: &str) -> WorldState {
    let mut a = make_entity("char_a", "林昭");
    a.world_id = world.into();
    let mut b = make_entity("char_b", "沈砚");
    b.world_id = world.into();
    b.kind = EntityKind::Faction;
    b.aliases = vec![];

    let relation = Relation {
        id: "rel_1".into(),
        world_id: world.into(),
        src_id: "char_a".into(),
        dst_id: "char_b".into(),
        kind: "mentor".into(),
        label: "师徒".into(),
        strength: 0.5,
        since_chapter: Some(1),
        until_chapter: None,
        note: "出现裂痕".into(),
    };

    let fact_expired = Fact {
        id: "fact_1".into(),
        world_id: world.into(),
        subject_id: "char_a".into(),
        predicate: "位置".into(),
        object_text: "城南".into(),
        fact_type: FactType::Derived,
        confidence: 0.9,
        origin: Origin::Derived,
        source_chapter: 1,
        valid_from_chapter: 1,
        valid_until_chapter: Some(2),
        locked: false,
        created_at: "2026-12-06T00:00:00Z".into(),
    };
    let fact_active = Fact {
        id: "fact_2".into(),
        world_id: world.into(),
        subject_id: "char_a".into(),
        predicate: "位置".into(),
        object_text: "地牢".into(),
        fact_type: FactType::Canon,
        confidence: 1.0,
        origin: Origin::Imported,
        source_chapter: 3,
        valid_from_chapter: 3,
        valid_until_chapter: None,
        locked: true,
        created_at: "2026-12-06T00:00:00Z".into(),
    };

    let hook_1 = Hook {
        id: "hook_1".into(),
        world_id: world.into(),
        title: "母亲的铜钱".into(),
        kind: "mystery".into(),
        status: HookStatus::Open,
        start_chapter: 1,
        last_advanced_chapter: 1,
        expected_payoff: "揭示身份".into(),
        notes: "".into(),
        depends_on: vec![],
        pays_off_in_arc: Some("arc_1".into()),
    };
    let hook_2 = Hook {
        id: "hook_2".into(),
        world_id: world.into(),
        title: "师父的背叛".into(),
        kind: "relation".into(),
        status: HookStatus::Progressing,
        start_chapter: 2,
        last_advanced_chapter: 3,
        expected_payoff: "反目".into(),
        notes: "第3章埋下疑点".into(),
        depends_on: vec!["hook_1".into()],
        pays_off_in_arc: None,
    };

    let summary = ChapterSummary {
        world_id: world.into(),
        chapter: 3,
        title: "铜钱".into(),
        characters: vec!["林昭".into(), "沈砚".into()],
        events: vec!["档案室发现名册".into()],
        state_changes: vec!["林昭位置→档案室".into()],
        hook_activity: vec!["hook_2 推进".into()],
        mood: "紧张".into(),
        chapter_type: "主线".into(),
    };

    let change = SettingChange {
        id: "chg_1".into(),
        world_id: world.into(),
        entity_id: "char_a".into(),
        field: "年龄".into(),
        old_value: "24".into(),
        new_value: "20".into(),
        status: ChangeStatus::Applied,
        source_chapter: 2,
        reason: "正文更早".into(),
        created_at: "2026-12-06T00:00:00Z".into(),
        resolved_at: Some("2026-12-06T01:00:00Z".into()),
    };

    WorldState {
        world_id: world.into(),
        last_applied_chapter: 3,
        entities: vec![a, b],
        relations: vec![relation],
        facts: vec![fact_expired, fact_active],
        hooks: vec![hook_1, hook_2],
        summaries: vec![summary],
        setting_changes: vec![change],
    }
}

fn empty_at(world: &str, ch: i32) -> WorldState {
    let mut s = WorldState::empty(world);
    s.last_applied_chapter = ch;
    s
}

fn make_chapter(id: &str, idx: i32, body: &str) -> Chapter {
    Chapter {
        id: id.into(),
        world_id: "w1".into(),
        idx,
        title: format!("第{idx}章"),
        outline: json!({"beats": []}),
        body_md: body.into(),
        word_count: body.chars().count() as i32,
        content_hash: format!("hash_{idx}"),
        status: ChapterStatus::Draft,
        origin: Origin::Generated,
        created_at: "2026-12-06T00:00:00Z".into(),
    }
}

fn make_issue(id: &str, chapter: Option<&str>, status: IssueStatus) -> Issue {
    Issue {
        id: id.into(),
        world_id: "w1".into(),
        chapter_id: chapter.map(Into::into),
        code: "fact_conflict".into(),
        issue_type: "fact".into(),
        severity: Severity::Major,
        confidence: 0.8,
        evidence: vec![Evidence {
            source_id: "c1".into(),
            start_line: 1,
            end_line: 2,
            quote: "原文".into(),
        }],
        conflicting_fact_ids: vec!["fact_1".into()],
        explanation: "冲突".into(),
        suggested_fix: "改一处".into(),
        user_note: String::new(),
        status,
        layer: AuditLayer::L2,
        created_at: "2026-12-06T00:00:00Z".into(),
    }
}

fn make_run(id: &str, cost: f64, created_at: &str) -> AgentRun {
    AgentRun {
        id: id.into(),
        world_id: "w1".into(),
        chapter_id: Some("ch_1".into()),
        role: "writer".into(),
        model: "mock".into(),
        provider: "mock".into(),
        prompt_tokens: 100,
        completion_tokens: 50,
        cost_cny: cost,
        latency_ms: 800,
        correction_layer: 0,
        status: "ok".into(),
        error: None,
        created_at: created_at.into(),
    }
}

// ---------------- tests ----------------

#[test]
fn migrate_is_idempotent() {
    let db = Db::open_memory().unwrap();
    db.migrate().unwrap();
    db.migrate().unwrap();
    // 再开一个句柄重复迁移也不报错
    db.migrate().unwrap();
    assert!(db.list_worlds().unwrap().is_empty());
}

#[test]
fn world_crud() {
    let db = setup();
    let w = sample_world("w1");
    db.create_world(&w).unwrap();

    assert_eq!(db.list_worlds().unwrap().len(), 1);
    let got = db.get_world("w1").unwrap().unwrap();
    assert_eq!(got, w);
    assert!(db.get_world("missing").unwrap().is_none());
}

#[test]
fn delete_world_cascades_all_tables() {
    let db = setup();
    db.create_world(&sample_world("w1")).unwrap();
    let state = full_state("w1");
    db.save_state(&state).unwrap();
    db.insert_chapter(&make_chapter("ch_1", 1, "正文")).unwrap();
    db.insert_issues(&[make_issue("is_1", Some("ch_1"), IssueStatus::Open)])
        .unwrap();
    db.log_run(&make_run("run_1", 0.5, "2026-12-06T00:00:00Z"))
        .unwrap();
    db.save_snapshot(&make_snapshot(&state)).unwrap();

    db.delete_world("w1").unwrap();

    assert!(db.get_world("w1").unwrap().is_none());
    assert!(db.load_state("w1").unwrap().entities.is_empty());
    assert!(db.list_chapters("w1").unwrap().is_empty());
    assert!(db.list_issues("w1", None).unwrap().is_empty());
    assert!(db.list_runs("w1", 10).unwrap().is_empty());
    assert!(db.latest_snapshot("w1").unwrap().is_none());
}

#[test]
fn state_roundtrip_preserves_all_fields() {
    let db = setup();
    db.create_world(&sample_world("w1")).unwrap();
    let state = full_state("w1");
    db.save_state(&state).unwrap();

    let loaded = db.load_state("w1").unwrap();
    assert_eq!(loaded, state);
    assert_eq!(loaded.last_applied_chapter, 3);
}

#[test]
fn save_state_replaces_old_rows() {
    let db = setup();
    db.create_world(&sample_world("w1")).unwrap();

    let mut three = empty_at("w1", 1);
    three.entities = vec![
        make_entity("char_a", "A"),
        make_entity("char_b", "B"),
        make_entity("char_c", "C"),
    ];
    db.save_state(&three).unwrap();
    assert_eq!(db.load_state("w1").unwrap().entities.len(), 3);

    let mut one = empty_at("w1", 1);
    one.entities = vec![make_entity("char_a", "A")];
    db.save_state(&one).unwrap();

    let loaded = db.load_state("w1").unwrap();
    assert_eq!(loaded.entities.len(), 1);
    assert_eq!(loaded.entities[0].id, "char_a");
}

#[test]
fn save_state_rolls_back_on_error() {
    let db = setup();
    db.create_world(&sample_world("w1")).unwrap();
    let good = full_state("w1");
    db.save_state(&good).unwrap();

    // 构造重复主键：两行同 id，第二条实体 INSERT 触发 PK 冲突。
    let mut bad = full_state("w1");
    let dup = bad.entities[0].clone();
    bad.entities.push(dup);

    let err = db.save_state(&bad);
    assert!(err.is_err(), "重复主键应导致保存失败");

    // 事务回滚，旧状态完好。
    let loaded = db.load_state("w1").unwrap();
    assert_eq!(loaded, good);
}

#[test]
fn snapshot_roundtrip_and_restore() {
    let db = setup();
    db.create_world(&sample_world("w1")).unwrap();
    let state = full_state("w1");
    db.save_state(&state).unwrap();

    let snap = make_snapshot(&state);
    assert_eq!(snap.chapter, 3);
    db.save_snapshot(&snap).unwrap();

    let loaded = db.load_snapshot("w1", 3).unwrap().unwrap();
    assert_eq!(loaded.state_hash, snap.state_hash);
    assert_eq!(loaded.chapter, 3);

    let restored = restore_snapshot(&loaded).unwrap();
    assert_eq!(restored, state);

    assert!(db.load_snapshot("w1", 99).unwrap().is_none());
}

#[test]
fn snapshot_upsert_same_chapter() {
    let db = setup();
    db.create_world(&sample_world("w1")).unwrap();

    let mut s1 = empty_at("w1", 1);
    s1.entities = vec![make_entity("char_a", "旧名")];
    db.save_snapshot(&make_snapshot(&s1)).unwrap();

    let mut s2 = empty_at("w1", 1);
    s2.entities = vec![make_entity("char_a", "新名")];
    db.save_snapshot(&make_snapshot(&s2)).unwrap();

    let loaded = db.load_snapshot("w1", 1).unwrap().unwrap();
    assert_eq!(loaded.state.entities[0].name, "新名");
}

#[test]
fn latest_snapshot_picks_max_chapter() {
    let db = setup();
    db.create_world(&sample_world("w1")).unwrap();
    for ch in [1, 3, 2] {
        db.save_snapshot(&make_snapshot(&empty_at("w1", ch)))
            .unwrap();
    }
    assert_eq!(db.latest_snapshot("w1").unwrap().unwrap().chapter, 3);
}

#[test]
fn chapter_same_world_idx_is_overwritten() {
    let db = setup();
    db.insert_chapter(&make_chapter("ch_1", 1, "正文")).unwrap();
    // 断点续跑会重写同一章：章节先落库、随后状态保存失败时，重跑不该撞唯一约束。
    db.insert_chapter(&make_chapter("ch_1b", 1, "另一正文"))
        .unwrap();
    let loaded = db.get_chapter("ch_1").unwrap().unwrap();
    assert_eq!(loaded.body_md, "另一正文");
}

#[test]
fn chapter_metas_have_empty_body() {
    let db = setup();
    db.insert_chapter(&make_chapter("ch_1", 1, "第一章正文内容"))
        .unwrap();

    let full = db.get_chapter("ch_1").unwrap().unwrap();
    assert_eq!(full.body_md, "第一章正文内容");

    let metas = db.list_chapter_metas("w1").unwrap();
    assert_eq!(metas.len(), 1);
    assert!(metas[0].body_md.is_empty(), "元信息不应带正文");
    assert_eq!(metas[0].word_count, full.word_count);
}

#[test]
fn get_chapter_by_idx_works() {
    let db = setup();
    db.insert_chapter(&make_chapter("ch_2", 2, "第二章"))
        .unwrap();
    let got = db.get_chapter_by_idx("w1", 2).unwrap().unwrap();
    assert_eq!(got.id, "ch_2");
    assert!(db.get_chapter_by_idx("w1", 5).unwrap().is_none());
}

#[test]
fn next_chapter_idx_empty_and_filled() {
    let db = setup();
    assert_eq!(db.next_chapter_idx("w1").unwrap(), 1);

    for idx in 1..=12 {
        db.insert_chapter(&make_chapter(&format!("ch_{idx}"), idx, "x"))
            .unwrap();
    }
    assert_eq!(db.next_chapter_idx("w1").unwrap(), 13);
}

#[test]
fn issues_filter_by_status_chapter_and_update() {
    let db = setup();
    db.insert_issues(&[
        make_issue("is_1", Some("ch_1"), IssueStatus::Open),
        make_issue("is_2", Some("ch_2"), IssueStatus::Open),
        make_issue("is_3", Some("ch_1"), IssueStatus::Resolved),
    ])
    .unwrap();

    assert_eq!(db.list_issues("w1", None).unwrap().len(), 3);
    assert_eq!(
        db.list_issues("w1", Some(IssueStatus::Open)).unwrap().len(),
        2
    );
    assert_eq!(db.issues_for_chapter("ch_1").unwrap().len(), 2);

    db.update_issue_status("is_1", IssueStatus::Resolved)
        .unwrap();
    assert_eq!(
        db.list_issues("w1", Some(IssueStatus::Resolved))
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        db.list_issues("w1", Some(IssueStatus::Open)).unwrap().len(),
        1
    );
}

#[test]
fn user_note_survives_reaudit_of_same_code() {
    let db = setup();
    let mut first = make_issue("is_1", Some("ch_1"), IssueStatus::Open);
    db.insert_issues(&[first.clone()]).unwrap();
    db.update_issue_note("is_1", "这里其实是对的，墨雨在撒谎")
        .unwrap();

    // 重审同一章：旧问题被替换，新问题 code 相同，意见必须接上。
    let mut second = make_issue("is_2", Some("ch_1"), IssueStatus::Open);
    second.code = first.code.clone();
    first.user_note = "这里其实是对的，墨雨在撒谎".into();
    db.replace_issues_for_chapter("ch_1", &[second]).unwrap();

    let issues = db.issues_for_chapter("ch_1").unwrap();
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].user_note, "这里其实是对的，墨雨在撒谎");
}

#[test]
fn pm_messages_are_saved_in_order() {
    let db = setup();
    let msg = |id: &str, role: &str, at: &str| wl_store::PmMessage {
        id: id.into(),
        world_id: "w1".into(),
        role: role.into(),
        content: id.into(),
        suggestions: json!([]),
        created_at: at.into(),
    };
    db.insert_pm_message(&msg("m1", "user", "2026-12-06T00:00:01Z"))
        .unwrap();
    db.insert_pm_message(&msg("m2", "assistant", "2026-12-06T00:00:02Z"))
        .unwrap();
    let list = db.list_pm_messages("w1", 10).unwrap();
    assert_eq!(
        list.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
        vec!["m1", "m2"]
    );
    db.clear_pm_messages("w1").unwrap();
    assert!(db.list_pm_messages("w1", 10).unwrap().is_empty());
}

#[test]
fn settings_get_set_overwrite() {
    let db = setup();
    assert!(db.get_setting("app.settings").unwrap().is_none());

    db.set_setting("app.settings", "v1").unwrap();
    assert_eq!(
        db.get_setting("app.settings").unwrap().as_deref(),
        Some("v1")
    );

    db.set_setting("app.settings", "v2").unwrap();
    assert_eq!(
        db.get_setting("app.settings").unwrap().as_deref(),
        Some("v2")
    );
}

#[test]
fn agent_runs_and_cost_total() {
    let db = setup();
    db.log_run(&make_run("run_1", 1.5, "2026-12-06T00:00:00Z"))
        .unwrap();
    db.log_run(&make_run("run_2", 2.25, "2026-12-06T01:00:00Z"))
        .unwrap();

    let total = db.cost_total("w1").unwrap();
    assert!((total - 3.75).abs() < 1e-9, "cost_total={total}");

    let runs = db.list_runs("w1", 10).unwrap();
    assert_eq!(runs.len(), 2);
    // 倒序：最近的在前
    assert_eq!(runs[0].id, "run_2");

    let limited = db.list_runs("w1", 1).unwrap();
    assert_eq!(limited.len(), 1);
    assert_eq!(limited[0].id, "run_2");
}

#[test]
fn style_save_load() {
    let db = setup();
    assert!(db.load_style("w1").unwrap().is_none());

    let p = StyleProfile {
        id: "sty_1".into(),
        world_id: "w1".into(),
        source: "import".into(),
        metrics: json!({"median_sentence": 18, "dialogue_ratio": 0.32}),
        sample_text: "范本段落".into(),
        created_at: "2026-12-06T00:00:00Z".into(),
    };
    db.save_style(&p).unwrap();
    assert_eq!(db.load_style("w1").unwrap().unwrap(), p);
}

#[test]
fn import_job_upsert() {
    let db = setup();
    let job = ImportJob {
        id: "job_1".into(),
        world_id: "w1".into(),
        manuscript_id: Some("ms_1".into()),
        stage: "extract".into(),
        progress: 0.3,
        cursor: 4,
        cost_cny: 0.12,
        error: None,
        started_at: "2026-12-06T00:00:00Z".into(),
        finished_at: None,
    };
    db.save_import_job(&job).unwrap();
    assert_eq!(db.get_import_job("job_1").unwrap().unwrap(), job);

    let mut done = job.clone();
    done.stage = "done".into();
    done.progress = 1.0;
    done.finished_at = Some("2026-12-06T02:00:00Z".into());
    db.save_import_job(&done).unwrap();

    let got = db.get_import_job("job_1").unwrap().unwrap();
    assert_eq!(got.stage, "done");
    assert!((got.progress - 1.0).abs() < 1e-9);
}

#[test]
fn manuscript_chapters_overwrite() {
    let db = setup();
    db.save_manuscript_chapters(
        "w1",
        &[
            (1, "一".into(), "正文一".into(), 10),
            (2, "二".into(), "正文二".into(), 20),
        ],
    )
    .unwrap();
    assert_eq!(db.load_manuscript_chapters("w1").unwrap().len(), 2);

    // 覆盖：只留一章
    db.save_manuscript_chapters("w1", &[(1, "一改".into(), "新正文".into(), 30)])
        .unwrap();
    let got = db.load_manuscript_chapters("w1").unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0], (1, "一改".to_string(), "新正文".to_string(), 30));
}

#[test]
fn stats_counts_correctly() {
    let db = setup();
    db.create_world(&sample_world("w1")).unwrap();
    db.save_state(&full_state("w1")).unwrap();

    let mut c1 = make_chapter("ch_1", 1, "a");
    c1.word_count = 100;
    let mut c2 = make_chapter("ch_2", 2, "b");
    c2.word_count = 50;
    db.insert_chapter(&c1).unwrap();
    db.insert_chapter(&c2).unwrap();
    db.insert_issues(&[make_issue("is_1", Some("ch_1"), IssueStatus::Open)])
        .unwrap();
    db.log_run(&make_run("run_1", 1.5, "2026-12-06T00:00:00Z"))
        .unwrap();

    let s = db.stats("w1").unwrap();
    assert_eq!(s.entities, 2);
    // 夹具里有一条已失效事实：统计口径只数当前成立的，和事实列表保持一致。
    assert_eq!(s.facts, 1);
    assert_eq!(s.hooks, 2);
    assert_eq!(s.chapters, 2);
    assert_eq!(s.issues, 1);
    assert_eq!(s.words, 150);
    assert!((s.cost_cny - 1.5).abs() < 1e-9);
}
