//! 命令层统一错误。前端只认 `{ code, message, detail }`。

use serde::Serialize;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppError {
    pub code: String,
    pub message: String,
    pub detail: Option<String>,
}

impl AppError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_string(),
            message: message.into(),
            detail: None,
        }
    }

    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn not_found(what: &str) -> Self {
        Self::new("not_found", format!("找不到{what}"))
    }

    pub fn bad_request(message: impl Into<String>) -> Self {
        Self::new("bad_request", message)
    }
}

impl From<wl_store::StoreError> for AppError {
    fn from(err: wl_store::StoreError) -> Self {
        Self::new("store", "数据库操作失败").with_detail(err.to_string())
    }
}

impl From<wl_core::StateError> for AppError {
    fn from(err: wl_core::StateError) -> Self {
        Self::new("state", "世界状态校验失败").with_detail(err.to_string())
    }
}

impl From<wl_agents::EngineError> for AppError {
    fn from(err: wl_agents::EngineError) -> Self {
        Self::new("engine", "生成流程失败").with_detail(err.to_string())
    }
}
