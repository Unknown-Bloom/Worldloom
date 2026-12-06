//! 导入层错误类型。

/// 导入过程中可能出现的错误。
///
/// 每条错误消息都包含足够定位的信息（文件名、处理阶段），
/// 便于上层把错误原样透出给用户，而不是静默降级。
#[derive(Debug, thiserror::Error)]
pub enum IngestError {
    /// 未知或不支持的文件类型（按扩展名判定）。
    #[error("不支持的文件格式：{0}")]
    UnsupportedFormat(String),

    /// 文件结构损坏（zip 打不开、缺少必需条目、XML 解析失败等）。
    ///
    /// 消息格式约定为 `"{文件} @ {阶段}: {细节}"`，方便定位。
    #[error("文件损坏：{0}")]
    Corrupt(String),

    /// 解码阶段失败或出现不可恢复的乱码。
    #[error("编码错误：{0}")]
    Encoding(String),

    /// 读取文件本身失败（IO）。
    #[error("读取文件失败：{path}: {source}")]
    Io {
        /// 出错的文件路径。
        path: String,
        /// 底层 IO 错误。
        #[source]
        source: std::io::Error,
    },
}
