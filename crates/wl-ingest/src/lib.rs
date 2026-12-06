//! 织界导入层（ingest）。
//!
//! 本 crate 只做**确定性**解析与切分：编码识别、`txt` / `md` / `docx` / `epub`
//! 解析、章节切分、增量导入规划。
//!
//! 明确边界：
//! - 不调用任何 LLM，不访问数据库，不做异步。
//! - 不依赖任何其他内部 crate（见 `docs/OWNERSHIP.md` 依赖方向）。
//!
//! 主要入口：
//! - [`parse_bytes`] / [`parse_file`]：把字节或文件解析成 [`ParsedDocument`]
//! - [`split`]：把正文切成 [`SplitChapter`]，产出 [`SplitPreview`] 供 UI 预览
//! - [`fingerprint`] / [`plan_incremental`]：增量导入去重与编号规划

mod error;
mod incremental;
mod parse;
mod split;

pub use error::IngestError;
pub use incremental::{fingerprint, plan_incremental, ExistingChapter, IncrementalPlan};
pub use parse::{parse_bytes, parse_file, DocFormat, ParsedDocument};
pub use split::{count_words_zh, split, SplitChapter, SplitOptions, SplitPreview};
