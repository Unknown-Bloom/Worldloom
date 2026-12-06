//! 内部辅助：枚举 ↔ TEXT、JSON 列、时间戳、行解析。
//!
//! **枚举统一走 serde**：`wl_core` 的枚举都 `#[serde(rename_all = "snake_case")]`，
//! 这里借 `serde_json` 做双向转换，保证 DB 里存的字面量与前端 JSON、`apply_delta`
//! 完全一致，杜绝手写 `match` 漂移。

use crate::error::StoreError;
use rusqlite::types::Type;
use serde::de::DeserializeOwned;
use serde::Serialize;

/// UTC RFC3339（秒级、`Z` 结尾），与 `wl-core` 的 `now_rfc3339` 同格式。
pub(crate) fn now_rfc3339() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

/// 枚举 → snake_case 字面量（如 `EntryMode::Scratch` → `"scratch"`）。
pub(crate) fn enum_str<T: Serialize>(v: &T) -> Result<String, StoreError> {
    Ok(serde_json::from_value(serde_json::to_value(v)?)?)
}

/// 任意可序列化值 → JSON 文本（数组/对象列、快照 blob）。
pub(crate) fn json_str<T: Serialize>(v: &T) -> Result<String, StoreError> {
    Ok(serde_json::to_string(v)?)
}

/// TEXT → 枚举。失败映射为 `rusqlite::Error`，以便直接在行映射闭包里 `?`。
pub(crate) fn parse_enum<T: DeserializeOwned>(s: String) -> rusqlite::Result<T> {
    serde_json::from_value(serde_json::Value::String(s))
        .map_err(|e| rusqlite::Error::FromSqlConversionFailure(0, Type::Text, Box::new(e)))
}

/// JSON TEXT → 任意反序列化目标（数组/对象列、快照 blob）。
pub(crate) fn parse_json<T: DeserializeOwned>(s: String) -> rusqlite::Result<T> {
    serde_json::from_str(&s)
        .map_err(|e| rusqlite::Error::FromSqlConversionFailure(0, Type::Text, Box::new(e)))
}
