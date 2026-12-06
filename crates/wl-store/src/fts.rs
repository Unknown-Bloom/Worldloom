//! FTS5 全文索引。
//!
//! 中文不做词典分词：由 `wl-text` 把相邻双字用空格拼成 token 串写入 `tokens` 列，
//! 这里只负责存储与 `MATCH` 查询（`world_id` 作为 `UNINDEXED` 过滤列）。这样避免
//! 依赖 jieba 词典，也绕开 SQLite 默认分词器对中文的处理。

use crate::db::Db;
use crate::error::StoreError;
use rusqlite::params;

impl Db {
    /// 向全文索引追加一行 token（`tokens` 为空格分隔的 term 串）。
    pub fn index_memory_terms(&self, world_id: &str, tokens: &str) -> Result<(), StoreError> {
        let conn = self.conn()?;
        conn.execute(
            "INSERT INTO memory_fts(tokens, world_id) VALUES (?1, ?2)",
            params![tokens, world_id],
        )?;
        Ok(())
    }

    /// `MATCH` 查询，返回命中的各行 `tokens` 原文。
    pub fn search_memory_terms(&self, query: &str) -> Result<Vec<String>, StoreError> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare("SELECT tokens FROM memory_fts WHERE memory_fts MATCH ?1")?;
        let rows = stmt.query_map(params![query], |r| r.get::<_, String>(0))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use crate::Db;

    #[test]
    fn fts5_build_insert_and_match() {
        let db = Db::open_memory().unwrap();
        db.migrate().unwrap();

        db.index_memory_terms("w1", "林昭 昭档 档案 案室 铜钱")
            .unwrap();
        db.index_memory_terms("w1", "沈砚 师父 剑意").unwrap();

        let hits = db.search_memory_terms("档案").unwrap();
        assert_eq!(hits.len(), 1, "MATCH 应只命中包含该 token 的行");
        assert!(hits[0].contains("档案"));

        let none = db.search_memory_terms("不存在的词").unwrap();
        assert!(none.is_empty());
    }
}
