//! 迁移脚本。
//!
//! `MIGRATIONS[i]` 把库从版本 `i` 升到 `i+1`，版本号用 SQLite 内置的 `PRAGMA user_version`
//! 记录。`Db::migrate` 逐条在**独立事务**里执行：中途失败不会留下半套表。
//!
//! v1/v2 的建表与拷贝都能重复执行；v3 的 `ALTER TABLE ... ADD COLUMN` 依赖
//! `PRAGMA user_version` 保证只跑一次。如果外部强行改写版本号，请先把库备份——
//! SQLite 不支持 `ADD COLUMN IF NOT EXISTS`，这里不假装它是幂等的。
//!
//! 设计要点（对应 PLAN §12 与任务书）：
//! - 枚举存 TEXT（snake_case 字面量），数组/对象存 JSON TEXT，布尔存 INTEGER 0/1。
//! - `facts` 唯一索引 `(world_id, subject_id, predicate) WHERE valid_until_chapter IS NULL`
//!   保证同一 `(主体, 谓词)` 至多一条“当前有效”。
//! - `chapters` 唯一 `(world_id, idx)`；`snapshots` 唯一 `(world_id, chapter)`。
//! - `issues` 建 `(world_id, status)`、`(world_id, code)` 索引。
//! - 快照 blob 用 JSON TEXT 而非 BLOB，便于 `sqlite3` 直接查看与调试；`state_hash` 单列冗余校验。

/// 迁移脚本列表。只追加、不改历史项（否则已升级的库会与脚本不一致）。
pub(crate) const MIGRATIONS: &[&str] = &[
    /* v1：全部核心表 */
    r#"
CREATE TABLE IF NOT EXISTS worlds (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    premise TEXT NOT NULL DEFAULT '',
    genre TEXT NOT NULL DEFAULT '',
    tone TEXT NOT NULL DEFAULT '',
    entry_mode TEXT NOT NULL,
    canon_rules TEXT NOT NULL DEFAULT '[]',
    config TEXT NOT NULL DEFAULT '{}',
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    last_applied_chapter INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS entities (
    id TEXT PRIMARY KEY,
    world_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    name TEXT NOT NULL,
    aliases TEXT NOT NULL DEFAULT '[]',
    one_liner TEXT NOT NULL DEFAULT '',
    sheet TEXT NOT NULL DEFAULT '{}',
    origin TEXT NOT NULL,
    status TEXT NOT NULL,
    first_appearance_chapter INTEGER,
    updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS ix_entities_world_kind ON entities(world_id, kind);

CREATE TABLE IF NOT EXISTS relations (
    id TEXT PRIMARY KEY,
    world_id TEXT NOT NULL,
    src_id TEXT NOT NULL,
    dst_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    label TEXT NOT NULL DEFAULT '',
    strength REAL NOT NULL DEFAULT 0,
    since_chapter INTEGER,
    until_chapter INTEGER,
    note TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS ix_relations_world ON relations(world_id);

CREATE TABLE IF NOT EXISTS facts (
    id TEXT PRIMARY KEY,
    world_id TEXT NOT NULL,
    subject_id TEXT NOT NULL,
    predicate TEXT NOT NULL,
    object_text TEXT NOT NULL,
    fact_type TEXT NOT NULL,
    confidence REAL NOT NULL DEFAULT 0,
    origin TEXT NOT NULL,
    source_chapter INTEGER NOT NULL,
    valid_from_chapter INTEGER NOT NULL,
    valid_until_chapter INTEGER,
    locked INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL
);
CREATE UNIQUE INDEX IF NOT EXISTS ux_fact_active
    ON facts(world_id, subject_id, predicate) WHERE valid_until_chapter IS NULL;
CREATE INDEX IF NOT EXISTS ix_facts_world_subject ON facts(world_id, subject_id);
CREATE INDEX IF NOT EXISTS ix_facts_world_predicate ON facts(world_id, predicate);

CREATE TABLE IF NOT EXISTS hooks (
    id TEXT PRIMARY KEY,
    world_id TEXT NOT NULL,
    title TEXT NOT NULL,
    kind TEXT NOT NULL,
    status TEXT NOT NULL,
    start_chapter INTEGER NOT NULL,
    last_advanced_chapter INTEGER NOT NULL,
    expected_payoff TEXT NOT NULL DEFAULT '',
    notes TEXT NOT NULL DEFAULT '',
    depends_on TEXT NOT NULL DEFAULT '[]',
    pays_off_in_arc TEXT
);
CREATE INDEX IF NOT EXISTS ix_hooks_world_status ON hooks(world_id, status);

CREATE TABLE IF NOT EXISTS chapter_summaries (
    world_id TEXT NOT NULL,
    chapter INTEGER NOT NULL,
    title TEXT NOT NULL,
    characters TEXT NOT NULL DEFAULT '[]',
    events TEXT NOT NULL DEFAULT '[]',
    state_changes TEXT NOT NULL DEFAULT '[]',
    hook_activity TEXT NOT NULL DEFAULT '[]',
    mood TEXT NOT NULL DEFAULT '',
    chapter_type TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (world_id, chapter)
);

CREATE TABLE IF NOT EXISTS chapters (
    id TEXT PRIMARY KEY,
    world_id TEXT NOT NULL,
    idx INTEGER NOT NULL,
    title TEXT NOT NULL,
    outline TEXT NOT NULL DEFAULT '{}',
    body_md TEXT NOT NULL DEFAULT '',
    word_count INTEGER NOT NULL DEFAULT 0,
    content_hash TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL,
    origin TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE UNIQUE INDEX IF NOT EXISTS ux_chapters_world_idx ON chapters(world_id, idx);

CREATE TABLE IF NOT EXISTS setting_changes (
    id TEXT PRIMARY KEY,
    world_id TEXT NOT NULL,
    entity_id TEXT NOT NULL DEFAULT '',
    field TEXT NOT NULL,
    old_value TEXT NOT NULL DEFAULT '',
    new_value TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL,
    source_chapter INTEGER NOT NULL,
    reason TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL,
    resolved_at TEXT
);
CREATE INDEX IF NOT EXISTS ix_setting_changes_world ON setting_changes(world_id);

CREATE TABLE IF NOT EXISTS snapshots (
    id TEXT PRIMARY KEY,
    world_id TEXT NOT NULL,
    chapter INTEGER NOT NULL,
    state_hash TEXT NOT NULL,
    blob TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE UNIQUE INDEX IF NOT EXISTS ux_snapshots_world_chapter ON snapshots(world_id, chapter);

CREATE TABLE IF NOT EXISTS issues (
    id TEXT PRIMARY KEY,
    world_id TEXT NOT NULL,
    chapter_id TEXT,
    code TEXT NOT NULL,
    issue_type TEXT NOT NULL,
    severity TEXT NOT NULL,
    confidence REAL NOT NULL DEFAULT 0,
    evidence TEXT NOT NULL DEFAULT '[]',
    conflicting_fact_ids TEXT NOT NULL DEFAULT '[]',
    explanation TEXT NOT NULL DEFAULT '',
    suggested_fix TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL,
    layer TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS ix_issues_world_status ON issues(world_id, status);
CREATE INDEX IF NOT EXISTS ix_issues_world_code ON issues(world_id, code);

CREATE TABLE IF NOT EXISTS settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL,
    encrypted INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS agent_runs (
    id TEXT PRIMARY KEY,
    world_id TEXT NOT NULL,
    chapter_id TEXT,
    role TEXT NOT NULL,
    model TEXT NOT NULL,
    provider TEXT NOT NULL,
    prompt_tokens INTEGER NOT NULL DEFAULT 0,
    completion_tokens INTEGER NOT NULL DEFAULT 0,
    cost_cny REAL NOT NULL DEFAULT 0,
    latency_ms INTEGER NOT NULL DEFAULT 0,
    correction_layer INTEGER NOT NULL DEFAULT 0,
    status TEXT NOT NULL,
    error TEXT,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS ix_agent_runs_world ON agent_runs(world_id, created_at);

CREATE TABLE IF NOT EXISTS style_profiles (
    id TEXT PRIMARY KEY,
    world_id TEXT NOT NULL,
    source TEXT NOT NULL,
    metrics_json TEXT NOT NULL DEFAULT '{}',
    sample_text TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS ix_style_profiles_world ON style_profiles(world_id);

CREATE TABLE IF NOT EXISTS import_jobs (
    id TEXT PRIMARY KEY,
    world_id TEXT NOT NULL,
    manuscript_id TEXT,
    stage TEXT NOT NULL,
    progress REAL NOT NULL DEFAULT 0,
    cursor INTEGER NOT NULL DEFAULT 0,
    cost_cny REAL NOT NULL DEFAULT 0,
    error TEXT,
    started_at TEXT NOT NULL,
    finished_at TEXT
);
CREATE INDEX IF NOT EXISTS ix_import_jobs_world ON import_jobs(world_id);

CREATE TABLE IF NOT EXISTS manuscript_chapters (
    id TEXT PRIMARY KEY,
    world_id TEXT NOT NULL,
    idx INTEGER NOT NULL,
    title TEXT NOT NULL,
    body TEXT NOT NULL DEFAULT '',
    word_count INTEGER NOT NULL DEFAULT 0
);
CREATE UNIQUE INDEX IF NOT EXISTS ux_manuscript_world_idx ON manuscript_chapters(world_id, idx);

-- 检索：中文不分词，由 wl-text 把相邻双字用空格拼成 token 后写入 tokens 列。
CREATE VIRTUAL TABLE IF NOT EXISTS memory_fts USING fts5(tokens, world_id UNINDEXED, tokenize='unicode61');
"#,
    /* v2：实体/关系/事实/伏笔的 id 只在世界内唯一。
     *
     * v1 里 `id TEXT PRIMARY KEY` 是全局唯一的，而这些 id 由名字派生
     * （`char_linzhao`、`fact_0000`、`hook_name_search`）——两个世界都造出「林昭」，
     * 第二个世界就写不进去（`UNIQUE constraint failed: entities.id`）。
     * SQLite 改不了主键，只能重建表；数据原样搬过去。 */
    r#"
CREATE TABLE entities_v2 (
    id TEXT NOT NULL,
    world_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    name TEXT NOT NULL,
    aliases TEXT NOT NULL DEFAULT '[]',
    one_liner TEXT NOT NULL DEFAULT '',
    sheet TEXT NOT NULL DEFAULT '{}',
    origin TEXT NOT NULL,
    status TEXT NOT NULL,
    first_appearance_chapter INTEGER,
    updated_at TEXT NOT NULL,
    PRIMARY KEY (world_id, id)
);
INSERT INTO entities_v2
SELECT id,world_id,kind,name,aliases,one_liner,sheet,origin,status,first_appearance_chapter,updated_at
FROM entities;
DROP TABLE entities;
ALTER TABLE entities_v2 RENAME TO entities;
CREATE INDEX IF NOT EXISTS ix_entities_world_kind ON entities(world_id, kind);

CREATE TABLE relations_v2 (
    id TEXT NOT NULL,
    world_id TEXT NOT NULL,
    src_id TEXT NOT NULL,
    dst_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    label TEXT NOT NULL DEFAULT '',
    strength REAL NOT NULL DEFAULT 0,
    since_chapter INTEGER,
    until_chapter INTEGER,
    note TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (world_id, id)
);
INSERT INTO relations_v2
SELECT id,world_id,src_id,dst_id,kind,label,strength,since_chapter,until_chapter,note
FROM relations;
DROP TABLE relations;
ALTER TABLE relations_v2 RENAME TO relations;
CREATE INDEX IF NOT EXISTS ix_relations_world ON relations(world_id);

CREATE TABLE facts_v2 (
    id TEXT NOT NULL,
    world_id TEXT NOT NULL,
    subject_id TEXT NOT NULL,
    predicate TEXT NOT NULL,
    object_text TEXT NOT NULL,
    fact_type TEXT NOT NULL,
    confidence REAL NOT NULL DEFAULT 0,
    origin TEXT NOT NULL,
    source_chapter INTEGER NOT NULL,
    valid_from_chapter INTEGER NOT NULL,
    valid_until_chapter INTEGER,
    locked INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    PRIMARY KEY (world_id, id)
);
INSERT INTO facts_v2
SELECT id,world_id,subject_id,predicate,object_text,fact_type,confidence,origin,
       source_chapter,valid_from_chapter,valid_until_chapter,locked,created_at
FROM facts;
DROP TABLE facts;
ALTER TABLE facts_v2 RENAME TO facts;
CREATE UNIQUE INDEX IF NOT EXISTS ux_fact_active
    ON facts(world_id, subject_id, predicate) WHERE valid_until_chapter IS NULL;
CREATE INDEX IF NOT EXISTS ix_facts_world_subject ON facts(world_id, subject_id);
CREATE INDEX IF NOT EXISTS ix_facts_world_predicate ON facts(world_id, predicate);

CREATE TABLE hooks_v2 (
    id TEXT NOT NULL,
    world_id TEXT NOT NULL,
    title TEXT NOT NULL,
    kind TEXT NOT NULL,
    status TEXT NOT NULL,
    start_chapter INTEGER NOT NULL,
    last_advanced_chapter INTEGER NOT NULL,
    expected_payoff TEXT NOT NULL DEFAULT '',
    notes TEXT NOT NULL DEFAULT '',
    depends_on TEXT NOT NULL DEFAULT '[]',
    pays_off_in_arc TEXT,
    PRIMARY KEY (world_id, id)
);
INSERT INTO hooks_v2
SELECT id,world_id,title,kind,status,start_chapter,last_advanced_chapter,
       expected_payoff,notes,depends_on,pays_off_in_arc
FROM hooks;
DROP TABLE hooks;
ALTER TABLE hooks_v2 RENAME TO hooks;
CREATE INDEX IF NOT EXISTS ix_hooks_world_status ON hooks(world_id, status);
"#,
    /* v3：问题清单允许用户写意见；控制台的产品经理对话落库。
     *
     * `user_note` 直接挂在 issue 上：重审同一章时按 `code` 迁移旧意见，
     * 用户写下的判断不会因为一次重新稽核就消失。 */
    r#"
ALTER TABLE issues ADD COLUMN user_note TEXT NOT NULL DEFAULT '';

CREATE TABLE IF NOT EXISTS pm_messages (
    id TEXT PRIMARY KEY,
    world_id TEXT NOT NULL,
    role TEXT NOT NULL,
    content TEXT NOT NULL,
    suggestions TEXT NOT NULL DEFAULT '[]',
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS ix_pm_messages_world ON pm_messages(world_id, created_at);
"#,
    /* v4：世界支持多标签。
     *
     * 原来只有单值 `genre`，而实际作品往往是「硬科幻 + BL + 群像」这种复合类型。
     * 保留 `genre` 作主类型，新增 `tags` JSON 数组存完整标签；旧行默认空数组。 */
    r#"
ALTER TABLE worlds ADD COLUMN tags TEXT NOT NULL DEFAULT '[]';
"#,
];
