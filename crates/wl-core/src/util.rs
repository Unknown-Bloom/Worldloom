//! 内部工具：时间戳与确定性 id。

use chrono::SecondsFormat;

/// UTC RFC3339，秒级精度，`Z` 结尾。例如 `2026-12-06T08:30:00Z`。
pub(crate) fn now_rfc3339() -> String {
    chrono::Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true)
}

/// 由内容派生确定性 id：`{prefix}_{blake3(parts 以 0x1f 连接) 前 16 位 hex}`。
///
/// 用内容派生而非 uuid 的理由：同一 delta 在同一基线上重放必须得到同一 id，
/// 从而 `state_hash` 可复现（MockProvider 离线复现的前提，PLAN §6 原则 4）。
pub(crate) fn stable_id(prefix: &str, parts: &[&str]) -> String {
    let mut hasher = blake3::Hasher::new();
    for p in parts {
        hasher.update(p.as_bytes());
        hasher.update(b"\x1f");
    }
    let hex = hasher.finalize().to_hex();
    format!("{prefix}_{}", &hex[..16])
}
