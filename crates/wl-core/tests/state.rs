//! wl-core 验收测试：状态层语义与刁难场景。
//!
//! 覆盖：章节推进 / 事实时序 / 锁定冲突 / 回滚 / hook 状态机 / 引用完整性 /
//! 设定按章回溯 / 快照 / 哈希顺序无关 / serde roundtrip。

use serde_json::json;
use wl_core::*;

// ---------- 构造辅助 ----------

fn empty_delta(chapter: i32) -> Delta {
    Delta {
        chapter,
        entities: Vec::new(),
        relations: Vec::new(),
        facts: FactOps::default(),
        hooks: HookOps::default(),
        summary: None,
        setting_changes: Vec::new(),
    }
}

fn char_patch(id: &str, name: &str) -> EntityPatch {
    EntityPatch {
        id: id.into(),
        kind: EntityKind::Character,
        name: name.into(),
        aliases: Vec::new(),
        one_liner: String::new(),
        sheet: json!({}),
        status: None,
        first_appearance_chapter: Some(1),
    }
}

fn fact_input(sub: &str, pred: &str, obj: &str, locked: bool) -> FactInput {
    FactInput {
        subject_id: sub.into(),
        predicate: pred.into(),
        object_text: obj.into(),
        fact_type: FactType::Derived,
        confidence: 0.9,
        origin: Origin::Derived,
        source_chapter: None,
        locked,
    }
}

fn open_hook(id: &str, start: Option<i32>) -> HookOpen {
    HookOpen {
        id: id.into(),
        title: format!("title {id}"),
        kind: "mystery".into(),
        expected_payoff: "later".into(),
        notes: String::new(),
        depends_on: Vec::new(),
        pays_off_in_arc: None,
        start_chapter: start,
    }
}

fn make_hook(id: &str, start: i32, last: i32, status: HookStatus) -> Hook {
    Hook {
        id: id.into(),
        world_id: "w1".into(),
        title: String::new(),
        kind: String::new(),
        status,
        start_chapter: start,
        last_advanced_chapter: last,
        expected_payoff: String::new(),
        notes: String::new(),
        depends_on: Vec::new(),
        pays_off_in_arc: None,
    }
}

fn summary(chapter: i32) -> ChapterSummary {
    ChapterSummary {
        world_id: "w1".into(),
        chapter,
        title: "第 X 章".into(),
        characters: Vec::new(),
        events: Vec::new(),
        state_changes: Vec::new(),
        hook_activity: Vec::new(),
        mood: String::new(),
        chapter_type: String::new(),
    }
}

fn roundtrip<T>(v: &T)
where
    T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug,
{
    let s = serde_json::to_string(v).unwrap();
    let back: T = serde_json::from_str(&s).unwrap();
    assert_eq!(*v, back);
}

// ---------- 1. 正常三章推进 + 事实失效 + 历史回溯 ----------

#[test]
fn three_chapters_fact_expiry_and_history() {
    let mut d1 = empty_delta(1);
    d1.entities.push(char_patch("char_a", "A"));
    d1.facts
        .upsert
        .push(fact_input("char_a", "位置", "城南", false));
    let s1 = apply_delta(&WorldState::empty("w1"), &d1).unwrap();
    let s2 = apply_delta(&s1, &empty_delta(2)).unwrap();
    let mut d3 = empty_delta(3);
    d3.facts
        .upsert
        .push(fact_input("char_a", "位置", "地牢", false));
    let s3 = apply_delta(&s2, &d3).unwrap();

    assert_eq!(s3.last_applied_chapter, 3);
    assert_eq!(s3.active_facts().count(), 1);
    assert_eq!(s3.active_facts().next().unwrap().object_text, "地牢");

    let at1: Vec<String> = s3
        .facts_at(1)
        .into_iter()
        .map(|f| f.object_text.clone())
        .collect();
    assert_eq!(at1, vec!["城南".to_string()]);
    let at3: Vec<String> = s3
        .facts_at(3)
        .into_iter()
        .map(|f| f.object_text.clone())
        .collect();
    assert_eq!(at3, vec!["地牢".to_string()]);
    // 旧事实 valid_until = 2
    let old = s3.facts.iter().find(|f| f.object_text == "城南").unwrap();
    assert_eq!(old.valid_until_chapter, Some(2));
}

// ---------- 2. 跳章被拒 ----------

#[test]
fn projection_gap_rejected() {
    let err = apply_delta(&WorldState::empty("w1"), &empty_delta(2)).unwrap_err();
    assert_eq!(
        err,
        StateError::ProjectionGap {
            last: 0,
            requested: 2
        }
    );
}

// ---------- 3. 重复章被拒 ----------

#[test]
fn chapter_already_applied_rejected() {
    let s1 = apply_delta(&WorldState::empty("w1"), &empty_delta(1)).unwrap();
    let err = apply_delta(&s1, &empty_delta(1)).unwrap_err();
    assert_eq!(err, StateError::ChapterAlreadyApplied(1));
}

// ---------- 4. 世界 id 不匹配（快照） ----------

#[test]
fn restore_world_mismatch_rejected() {
    let s1 = apply_delta(&WorldState::empty("w1"), &empty_delta(1)).unwrap();
    let mut snap = make_snapshot(&s1);
    snap.world_id = "other".into();
    assert_eq!(
        restore_snapshot(&snap).unwrap_err(),
        StateError::WorldMismatch
    );
}

// ---------- 5. 相同三元组幂等 ----------

#[test]
fn identical_triple_is_idempotent() {
    let mut d1 = empty_delta(1);
    d1.entities.push(char_patch("char_a", "A"));
    d1.facts
        .upsert
        .push(fact_input("char_a", "位置", "城南", false));
    let s1 = apply_delta(&WorldState::empty("w1"), &d1).unwrap();

    let mut d2 = empty_delta(2);
    d2.facts
        .upsert
        .push(fact_input("char_a", "位置", "城南", false));
    let s2 = apply_delta(&s1, &d2).unwrap();

    assert_eq!(s2.facts.len(), 1, "不产生重复事实");
    assert_eq!(s2.active_facts().count(), 1);
}

// ---------- 6. locked 事实被覆盖报错 ----------

#[test]
fn locked_fact_conflict_errors() {
    let mut d1 = empty_delta(1);
    d1.entities.push(char_patch("char_a", "A"));
    d1.facts
        .upsert
        .push(fact_input("char_a", "年龄", "20", true));
    let s1 = apply_delta(&WorldState::empty("w1"), &d1).unwrap();

    let mut d2 = empty_delta(2);
    d2.facts
        .upsert
        .push(fact_input("char_a", "年龄", "21", false));
    let err = apply_delta(&s1, &d2).unwrap_err();
    assert_eq!(
        err,
        StateError::LockedFact {
            subject: "char_a".into(),
            predicate: "年龄".into()
        }
    );
}

// ---------- 7. 校验失败整体回滚（base 完全不变） ----------

#[test]
fn invalid_delta_rolls_back() {
    let mut d1 = empty_delta(1);
    d1.entities.push(char_patch("char_a", "A"));
    let s1 = apply_delta(&WorldState::empty("w1"), &d1).unwrap();
    let before = s1.clone();

    // 加了新实体，但事实主体不存在 -> 应用中途失败，必须整体丢弃
    let mut bad = empty_delta(2);
    bad.entities.push(char_patch("char_b", "B"));
    bad.facts
        .upsert
        .push(fact_input("char_missing", "位置", "x", false));
    let err = apply_delta(&s1, &bad).unwrap_err();
    assert!(matches!(err, StateError::MissingEntity(_)));

    assert_eq!(s1, before, "base 不得被修改");
    assert_eq!(s1.state_hash(), before.state_hash());
    assert_eq!(s1.entities.len(), 1, "delta 中的新实体不得残留");
}

// ---------- 8. summary 章节不匹配报错 ----------

#[test]
fn summary_chapter_mismatch_rejected() {
    let mut bad = empty_delta(1);
    bad.summary = Some(summary(2)); // delta 是第 1 章，摘要却写第 2 章
    let err = apply_delta(&WorldState::empty("w1"), &bad).unwrap_err();
    match err {
        StateError::Invalid(vs) => assert!(vs.iter().any(|v| v.code == "INV-14")),
        other => panic!("expected Invalid, got {other:?}"),
    }
}

// ---------- 9. defer 不推进 last_advanced ----------

#[test]
fn hook_defer_does_not_advance() {
    let mut d1 = empty_delta(1);
    d1.hooks.open.push(open_hook("hook_a", Some(1)));
    let s1 = apply_delta(&WorldState::empty("w1"), &d1).unwrap();

    let mut d2 = empty_delta(2);
    d2.hooks.advance.push(HookAdvance {
        id: "hook_a".into(),
        note: "推进".into(),
    });
    let s2 = apply_delta(&s1, &d2).unwrap();
    assert_eq!(s2.hooks[0].last_advanced_chapter, 2);

    let mut d3 = empty_delta(3);
    d3.hooks.defer.push(HookDefer {
        id: "hook_a".into(),
        reason: "以后再说".into(),
    });
    let s3 = apply_delta(&s2, &d3).unwrap();
    assert_eq!(s3.hooks[0].status, HookStatus::Deferred);
    assert_eq!(
        s3.hooks[0].last_advanced_chapter, 2,
        "推迟承诺不是进展的证据"
    );
}

// ---------- 10. resolved 之后不能 advance / supersede ----------

#[test]
fn resolved_hook_is_terminal() {
    let mut d1 = empty_delta(1);
    d1.hooks.open.push(open_hook("hook_a", Some(1)));
    let s1 = apply_delta(&WorldState::empty("w1"), &d1).unwrap();

    let mut d2 = empty_delta(2);
    d2.hooks.resolve.push(HookResolve {
        id: "hook_a".into(),
        resolution: "回收".into(),
    });
    let s2 = apply_delta(&s1, &d2).unwrap();
    assert_eq!(s2.hooks[0].status, HookStatus::Resolved);

    let mut d3 = empty_delta(3);
    d3.hooks.advance.push(HookAdvance {
        id: "hook_a".into(),
        note: String::new(),
    });
    assert!(matches!(
        apply_delta(&s2, &d3).unwrap_err(),
        StateError::IllegalHookTransition {
            from: HookStatus::Resolved,
            ..
        }
    ));

    let mut d3b = empty_delta(3);
    d3b.hooks.supersede.push(HookSupersede {
        id: "hook_a".into(),
        reason: "放弃".into(),
        replacement_id: None,
    });
    assert!(matches!(
        apply_delta(&s2, &d3b).unwrap_err(),
        StateError::IllegalHookTransition { .. }
    ));
}

// ---------- 11. supersede 缺 reason 报错 ----------

#[test]
fn supersede_requires_reason() {
    let mut d1 = empty_delta(1);
    d1.hooks.open.push(open_hook("hook_a", Some(1)));
    let s1 = apply_delta(&WorldState::empty("w1"), &d1).unwrap();

    let mut d2 = empty_delta(2);
    d2.hooks.supersede.push(HookSupersede {
        id: "hook_a".into(),
        reason: "   ".into(),
        replacement_id: None,
    });
    assert!(matches!(
        apply_delta(&s1, &d2).unwrap_err(),
        StateError::Invalid(_)
    ));
}

// ---------- 12. depends_on 成环报错 ----------

#[test]
fn hook_depends_cycle_rejected() {
    let mut d1 = empty_delta(1);
    let mut a = open_hook("hook_a", Some(1));
    a.depends_on = vec!["hook_b".into()];
    let mut b = open_hook("hook_b", Some(1));
    b.depends_on = vec!["hook_a".into()];
    d1.hooks.open.push(a);
    d1.hooks.open.push(b);

    assert!(matches!(
        apply_delta(&WorldState::empty("w1"), &d1).unwrap_err(),
        StateError::HookCycle(_)
    ));
}

// ---------- 13. 关系引用不存在实体报错 ----------

#[test]
fn relation_missing_entity_rejected() {
    let mut d1 = empty_delta(1);
    d1.entities.push(char_patch("char_a", "A"));
    d1.relations.push(RelationPatch {
        id: "rel_1".into(),
        src_id: "char_a".into(),
        dst_id: "char_x".into(),
        kind: "朋友".into(),
        label: String::new(),
        strength: 0.5,
        note: String::new(),
    });
    assert!(matches!(
        apply_delta(&WorldState::empty("w1"), &d1).unwrap_err(),
        StateError::MissingEntity(_)
    ));
}

// ---------- 14. 同 delta 内新建实体可被关系引用 + strength clamp ----------

#[test]
fn relation_to_entity_created_same_delta_ok_and_clamped() {
    let mut d1 = empty_delta(1);
    d1.entities.push(char_patch("char_a", "A"));
    d1.entities.push(char_patch("char_b", "B"));
    d1.relations.push(RelationPatch {
        id: "rel_1".into(),
        src_id: "char_a".into(),
        dst_id: "char_b".into(),
        kind: "朋友".into(),
        label: "挚友".into(),
        strength: 1.5, // 超范围，应被 clamp 到 1.0
        note: String::new(),
    });
    let s1 = apply_delta(&WorldState::empty("w1"), &d1).unwrap();
    assert_eq!(s1.relations.len(), 1);
    assert_eq!(s1.relations[0].strength, 1.0);
}

// ---------- 15. 12 章后仍能查到第 10 章的旧值 ----------

#[test]
fn facts_at_historical_value() {
    let mut base = WorldState::empty("w1");
    let mut d1 = empty_delta(1);
    d1.entities.push(char_patch("char_a", "A"));
    d1.facts
        .upsert
        .push(fact_input("char_a", "位置", "城南", false));
    base = apply_delta(&base, &d1).unwrap();
    for ch in 2..12 {
        base = apply_delta(&base, &empty_delta(ch)).unwrap();
    }
    let mut d12 = empty_delta(12);
    d12.facts
        .upsert
        .push(fact_input("char_a", "位置", "地牢", false));
    base = apply_delta(&base, &d12).unwrap();

    let at10: Vec<String> = base
        .facts_at(10)
        .into_iter()
        .map(|f| f.object_text.clone())
        .collect();
    assert_eq!(at10, vec!["城南".to_string()]);
    let at12: Vec<String> = base
        .facts_at(12)
        .into_iter()
        .map(|f| f.object_text.clone())
        .collect();
    assert_eq!(at12, vec!["地牢".to_string()]);
}

// ---------- 16. settings_at_chapter 取最新 applied、忽略 pending/rejected ----------

#[test]
fn settings_at_chapter_latest_applied() {
    let mut s = WorldState::empty("w1");
    s.last_applied_chapter = 5;
    let mk = |id: &str, val: &str, status: ChangeStatus, src: i32| SettingChange {
        id: id.into(),
        world_id: "w1".into(),
        entity_id: "char_a".into(),
        field: "年龄".into(),
        old_value: String::new(),
        new_value: val.into(),
        status,
        source_chapter: src,
        reason: String::new(),
        created_at: String::new(),
        resolved_at: None,
    };
    s.setting_changes = vec![
        mk("c1", "21", ChangeStatus::Applied, 2),
        mk("c2", "22", ChangeStatus::Applied, 4),
        mk("c3", "99", ChangeStatus::Pending, 1),
        mk("c4", "88", ChangeStatus::Rejected, 3),
    ];

    let g3 = s.settings_at_chapter(3);
    assert_eq!(g3.len(), 1);
    assert_eq!(g3[0].new_value, "21");

    let g5 = s.settings_at_chapter(5);
    assert_eq!(g5.len(), 1);
    assert_eq!(g5[0].new_value, "22");
}

// ---------- 17. 快照 roundtrip 与篡改拒绝 ----------

#[test]
fn snapshot_roundtrip_and_tamper() {
    let mut d1 = empty_delta(1);
    d1.entities.push(char_patch("char_a", "A"));
    d1.facts
        .upsert
        .push(fact_input("char_a", "位置", "城南", false));
    let s1 = apply_delta(&WorldState::empty("w1"), &d1).unwrap();

    let snap = make_snapshot(&s1);
    assert_eq!(snap.chapter, s1.last_applied_chapter);
    assert_eq!(restore_snapshot(&snap).unwrap(), s1);

    let mut bad_hash = snap.clone();
    bad_hash.state_hash = "deadbeef".into();
    assert_eq!(
        restore_snapshot(&bad_hash).unwrap_err(),
        StateError::SnapshotHashMismatch
    );

    let mut bad_chapter = snap.clone();
    bad_chapter.chapter += 1;
    assert_eq!(
        restore_snapshot(&bad_chapter).unwrap_err(),
        StateError::SnapshotHashMismatch
    );

    // 篡改内嵌状态但不更新 hash
    let mut bad_state = snap.clone();
    bad_state.state.facts.clear();
    assert_eq!(
        restore_snapshot(&bad_state).unwrap_err(),
        StateError::SnapshotHashMismatch
    );
}

// ---------- 18. 哈希与插入顺序无关 ----------

#[test]
fn hash_is_insertion_order_independent() {
    let mut d1 = empty_delta(1);
    d1.entities.push(char_patch("char_a", "A"));
    d1.entities.push(char_patch("char_b", "B"));
    d1.facts
        .upsert
        .push(fact_input("char_a", "位置", "城南", false));
    d1.facts
        .upsert
        .push(fact_input("char_b", "位置", "北城", false));
    d1.relations.push(RelationPatch {
        id: "rel_1".into(),
        src_id: "char_a".into(),
        dst_id: "char_b".into(),
        kind: "朋友".into(),
        label: String::new(),
        strength: 0.5,
        note: String::new(),
    });
    let s = apply_delta(&WorldState::empty("w1"), &d1).unwrap();

    let mut reordered = s.clone();
    reordered.entities.reverse();
    reordered.facts.reverse();
    reordered.relations.reverse();

    assert_eq!(s.state_hash(), reordered.state_hash());
}

// ---------- 19. overdue_hooks 用 last_advanced 而非 start_chapter ----------

#[test]
fn overdue_hooks_uses_last_advanced() {
    let mut s = WorldState::empty("w1");
    s.last_applied_chapter = 12;
    s.hooks = vec![
        make_hook("hook_a", 1, 5, HookStatus::Progressing), // 12-5=7，未超 8
        make_hook("hook_b", 1, 1, HookStatus::Open),        // 12-1=11，超期
        make_hook("hook_c", 1, 0, HookStatus::Resolved),    // 终态，排除
    ];
    let over = s.overdue_hooks(12, 8);
    let ids: Vec<&str> = over.iter().map(|h| h.id.as_str()).collect();
    assert_eq!(ids, vec!["hook_b"]);
}

// ---------- 20. serde roundtrip ----------

#[test]
fn serde_roundtrip_public_types() {
    let world = World {
        id: "w1".into(),
        title: "书名".into(),
        premise: "前提".into(),
        genre: "玄幻".into(),
        tags: vec!["玄幻".into()],
        tone: "冷峻".into(),
        entry_mode: EntryMode::Import,
        canon_rules: vec!["灵气守恒".into()],
        config: json!({"seed": 42}),
        created_at: "2026-12-06T00:00:00Z".into(),
    };
    roundtrip(&world);

    let entity = Entity {
        id: "char_a".into(),
        world_id: "w1".into(),
        kind: EntityKind::Character,
        name: "林昭".into(),
        aliases: vec!["阿昭".into()],
        one_liner: "档案室小吏".into(),
        sheet: json!({"age": 20}),
        origin: Origin::Imported,
        status: EntityStatus::Active,
        first_appearance_chapter: Some(1),
        updated_at: "2026-12-06T00:00:00Z".into(),
    };
    roundtrip(&entity);

    let issue = Issue {
        id: "iss_1".into(),
        world_id: "w1".into(),
        chapter_id: Some("ch_1".into()),
        code: "C-AGE".into(),
        issue_type: "contradiction".into(),
        severity: Severity::Blocker,
        confidence: 0.9,
        evidence: vec![Evidence {
            source_id: "ch_1".into(),
            start_line: 3,
            end_line: 4,
            quote: "刚满二十".into(),
        }],
        conflicting_fact_ids: vec!["fact_1".into()],
        explanation: "年龄矛盾".into(),
        suggested_fix: "核对设定".into(),
        user_note: String::new(),
        status: IssueStatus::Open,
        layer: AuditLayer::L2,
        created_at: "2026-12-06T00:00:00Z".into(),
    };
    roundtrip(&issue);

    let chapter = Chapter {
        id: "ch_1".into(),
        world_id: "w1".into(),
        idx: 1,
        title: "第一章".into(),
        outline: json!({"beats": []}),
        body_md: "正文".into(),
        word_count: 1200,
        content_hash: "abc".into(),
        status: ChapterStatus::Draft,
        origin: Origin::Generated,
        created_at: "2026-12-06T00:00:00Z".into(),
    };
    roundtrip(&chapter);

    // 完整状态 + 完整 delta
    let mut d1 = empty_delta(1);
    d1.entities.push(char_patch("char_a", "A"));
    d1.facts
        .upsert
        .push(fact_input("char_a", "位置", "城南", false));
    d1.hooks.open.push(open_hook("hook_a", Some(1)));
    d1.summary = Some(summary(1));
    d1.setting_changes.push(SettingChangeProposal {
        entity_id: "char_a".into(),
        field: "年龄".into(),
        old_value: "20".into(),
        new_value: "21".into(),
        reason: "生日".into(),
    });
    roundtrip(&d1);

    let s1 = apply_delta(&WorldState::empty("w1"), &d1).unwrap();
    roundtrip(&s1);
    roundtrip(&make_snapshot(&s1));
}

// ---------- 21. 实体合并语义 ----------

#[test]
fn entity_patch_merges() {
    let mut d1 = empty_delta(1);
    let mut p = char_patch("char_a", "A");
    p.aliases = vec!["阿昭".into()];
    p.sheet = json!({"age": 20});
    d1.entities.push(p);
    let s1 = apply_delta(&WorldState::empty("w1"), &d1).unwrap();

    let mut d2 = empty_delta(2);
    let mut q = char_patch("char_a", "");
    q.aliases = vec!["林昭".into(), "阿昭".into()];
    q.sheet = json!({"age": 24, "hair": "黑"});
    d2.entities.push(q);
    let s2 = apply_delta(&s1, &d2).unwrap();

    let e = &s2.entities[0];
    assert_eq!(e.name, "A", "空 name 不覆盖");
    assert!(e.aliases.contains(&"阿昭".to_string()));
    assert!(e.aliases.contains(&"林昭".to_string()));
    assert_eq!(e.aliases.len(), 2, "别名并集去重");
    assert_eq!(e.sheet["age"], json!(24), "sheet 浅合并，新值覆盖");
    assert_eq!(e.sheet["hair"], json!("黑"));
}

// ---------- 22. open 重复 hook id 被拒 ----------

#[test]
fn duplicate_hook_id_rejected() {
    let mut d1 = empty_delta(1);
    d1.hooks.open.push(open_hook("hook_a", Some(1)));
    d1.hooks.open.push(open_hook("hook_a", Some(1)));
    assert!(matches!(
        apply_delta(&WorldState::empty("w1"), &d1).unwrap_err(),
        StateError::Invalid(_)
    ));
}

// ---------- 23. superseded 后不能 advance ----------

#[test]
fn advance_after_supersede_rejected() {
    let mut d1 = empty_delta(1);
    d1.hooks.open.push(open_hook("hook_a", Some(1)));
    let s1 = apply_delta(&WorldState::empty("w1"), &d1).unwrap();

    let mut d2 = empty_delta(2);
    d2.hooks.supersede.push(HookSupersede {
        id: "hook_a".into(),
        reason: "改成另一条线".into(),
        replacement_id: None,
    });
    let s2 = apply_delta(&s1, &d2).unwrap();
    assert_eq!(s2.hooks[0].status, HookStatus::Superseded);

    let mut d3 = empty_delta(3);
    d3.hooks.advance.push(HookAdvance {
        id: "hook_a".into(),
        note: String::new(),
    });
    assert!(matches!(
        apply_delta(&s2, &d3).unwrap_err(),
        StateError::IllegalHookTransition {
            from: HookStatus::Superseded,
            ..
        }
    ));
}
