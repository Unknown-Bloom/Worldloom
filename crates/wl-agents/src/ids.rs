//! 名称 → id 的解析（ARCHITECTURE §7「铁律」）。
//!
//! `wl-core` 只接受稳定 id，绝不接受裸名称。模型输出的 `key` 可能是中文、大小写混杂，
//! 甚至重复；本模块负责把它们规范化成 `char_*` / `loc_*` 等稳定 id，并保留告警。

use std::collections::HashMap;

use crate::types::EntitySeed;

/// 把任意 `key` 规范化为 `[a-z0-9_]`。
///
/// 规则：ASCII 字母转小写、数字保留；空格 / `-` / `.` 归一为 `_`；其余（含中文）
/// 一律丢弃。最后折叠连续 `_` 并去首尾 `_`。**不引入拼音库**——中文 key 会被判空，
/// 由调用方用序号兜底。
pub fn slug(key: &str) -> String {
    let mut out = String::new();
    let mut prev_us = false;
    for c in key.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
            prev_us = false;
        } else if c == '_' || c == '-' || c == '.' || c.is_whitespace() {
            if !prev_us && !out.is_empty() {
                out.push('_');
            }
            prev_us = true;
        }
        // 其它字符（含非 ASCII）直接丢弃。
    }
    while out.ends_with('_') {
        out.pop();
    }
    out
}

/// 实体 kind → id 前缀。未知 kind 用 `ent_` 兜底（不报错，避免整章失败）。
pub fn prefix_for(kind: &str) -> &'static str {
    match kind.trim().to_ascii_lowercase().as_str() {
        "character" | "char" | "person" | "role" => "char_",
        "location" | "loc" | "place" | "scene" => "loc_",
        "faction" | "fac" | "org" | "organization" => "fac_",
        "item" | "object" | "artifact" => "item_",
        "concept" | "con" | "idea" | "rule" => "con_",
        "event" => "event_",
        _ => "ent_",
    }
}

/// id 解析结果。
#[derive(Debug, Clone)]
pub struct ResolvedIds {
    /// 与传入 seeds 一一对应的 `(key, id)`（仅保留最终生效的实体）。
    pub pairs: Vec<(String, String)>,
    /// key → id（重复 key 取后出现者）。
    pub by_key: HashMap<String, String>,
    /// 处理过程中的告警（重复 key、slug 冲突、空 key 兜底）。
    pub warnings: Vec<String>,
}

impl ResolvedIds {
    /// 查询 key 对应的 id。命中重复 key 时返回后者的 id。
    pub fn id_for(&self, key: &str) -> Option<&str> {
        self.by_key.get(key).map(String::as_str)
    }
}

/// 为一批实体分配稳定 id。
///
/// 语义：
/// - **空 key / 纯中文 key**：用 `{prefix}{3 位序号}` 兜底，序号在每个前缀内自增。
/// - **重复 key**：后者覆盖前者（记 warning），最终只保留一条实体。
/// - **slug 冲突但 key 不同**（如 `Lin Zhao` 与 `lin_zhao`）：追加 `_2`、`_3` 去重。
pub fn assign_entity_ids(seeds: &[EntitySeed]) -> ResolvedIds {
    let mut warnings = Vec::new();
    let mut by_key: HashMap<String, String> = HashMap::new();
    let mut used: HashMap<String, usize> = HashMap::new(); // id -> 出现次数
    let mut server: HashMap<&'static str, usize> = HashMap::new(); // prefix -> 序号
    let mut pairs: Vec<(String, String)> = Vec::new();

    for seed in seeds {
        // 完全相同的 key：后者覆盖（沿用同一 id，不追加后缀）。
        if let Some(prev) = by_key.get(&seed.key) {
            warnings.push(format!("重复 key「{}」，后者覆盖", seed.key));
            let id = prev.clone();
            pairs.push((seed.key.clone(), id.clone()));
            continue;
        }

        let prefix = prefix_for(&seed.kind);
        let base = slug(&seed.key);
        let mut id = if base.is_empty() {
            let n = server.entry(prefix).or_insert(0);
            *n += 1;
            if !seed.key.trim().is_empty() {
                warnings.push(format!(
                    "实体 key「{}」规范化后为空，使用序号 {}{:03}",
                    seed.key, prefix, *n
                ));
            }
            format!("{prefix}{:03}", *n)
        } else {
            format!("{prefix}{base}")
        };

        // slug 冲突（不同 key 撞到同一 id）时追加序号。
        if let Some(count) = used.get_mut(&id) {
            *count += 1;
            let n = *count;
            warnings.push(format!(
                "id 冲突：{} 已存在，{} 追加后缀 _{}",
                id, seed.key, n
            ));
            id = format!("{id}_{n}");
        }
        used.entry(id.clone()).or_insert(1);

        by_key.insert(seed.key.clone(), id.clone());
        pairs.push((seed.key.clone(), id));
    }

    // 重复 key：保留最后出现的那条。
    let mut seen = HashMap::new();
    let mut deduped: Vec<(String, String)> = Vec::new();
    for (key, id) in pairs.into_iter().rev() {
        if seen.contains_key(&key) {
            continue;
        }
        seen.insert(key.clone(), ());
        deduped.push((key, id));
    }
    deduped.reverse();

    ResolvedIds {
        pairs: deduped,
        by_key,
        warnings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seed(key: &str, kind: &str) -> EntitySeed {
        EntitySeed {
            key: key.into(),
            kind: kind.into(),
            name: key.into(),
            ..Default::default()
        }
    }

    #[test]
    fn ascii_key_maps_with_prefix() {
        assert_eq!(seed("LinZhao", "character").id(), "char_linzhao");
        assert_eq!(seed("black-market", "location").id(), "loc_black_market");
        assert_eq!(seed("moyu", "faction").id(), "fac_moyu");
    }

    #[test]
    fn chinese_key_falls_back_to_sequence() {
        let seeds = vec![seed("林昭", "character"), seed("墨雨", "character")];
        let r = assign_entity_ids(&seeds);
        assert_eq!(r.id_for("林昭"), Some("char_001"));
        assert_eq!(r.id_for("墨雨"), Some("char_002"));
        assert!(!r.warnings.is_empty());
    }

    #[test]
    fn duplicate_key_keeps_last_and_warns() {
        let a = EntitySeed {
            key: "linzhao".into(),
            kind: "character".into(),
            name: "林昭".into(),
            ..Default::default()
        };
        let b = EntitySeed {
            name: "林昭（修订）".into(),
            ..a.clone()
        };
        let r = assign_entity_ids(&[a, b]);
        assert_eq!(r.pairs.len(), 1);
        assert_eq!(r.id_for("linzhao"), Some("char_linzhao"));
        assert!(r.warnings.iter().any(|w| w.contains("重复 key")));
    }

    #[test]
    fn slug_collision_gets_suffix() {
        let a = seed("Lin Zhao", "character");
        let b = seed("lin_zhao", "character");
        let r = assign_entity_ids(&[a, b]);
        let ids: Vec<&str> = r.pairs.iter().map(|(_, id)| id.as_str()).collect();
        assert_eq!(ids.len(), 2);
        assert_ne!(ids[0], ids[1]);
    }

    #[test]
    fn slug_drops_non_ascii_and_collapses() {
        assert_eq!(slug("林 昭 abc"), "abc");
        assert_eq!(slug("__a__b__"), "a_b");
        assert_eq!(slug("中文"), "");
    }
}
