use thiserror::Error;

#[derive(Clone, Copy, Debug, Eq, Error, PartialEq)]
/// A sanitized failure returned by a runtime provider adapter.
pub enum ProviderError {
    /// The requested runtime instance name is invalid.
    #[error("provider request contains an invalid name")]
    InvalidName,
    /// The image is not pinned by an immutable sha256 digest.
    #[error("provider request requires an immutable sha256 image reference")]
    InvalidImage,
    /// The immutable image reference is not present in the provider image store.
    #[error("runtime provider image is unavailable")]
    ImageUnavailable,
    /// The requested CPU allocation is outside provider limits.
    #[error("provider request contains an invalid CPU limit")]
    InvalidCpuLimit,
    /// The requested memory allocation is outside provider limits.
    #[error("provider request contains an invalid memory limit")]
    InvalidMemoryLimit,
    /// The requested disk allocation is outside provider limits.
    #[error("provider request contains an invalid disk limit")]
    InvalidDiskLimit,
    /// The requested command exceeds provider bounds.
    #[error("provider request contains an invalid command")]
    InvalidCommand,
    /// The requested labels are invalid or use a reserved namespace.
    #[error("provider request contains invalid or reserved labels")]
    InvalidLabels,
    /// The provider does not implement the requested operation.
    #[error("provider does not support this operation")]
    Unsupported,
    /// The provider instance does not exist.
    #[error("runtime instance was not found")]
    NotFound,
    /// The operation conflicts with the current provider state.
    #[error("runtime operation conflicts with the provider state")]
    Conflict,
    /// The provider rejected the request parameters.
    #[error("runtime provider rejected the operation")]
    Rejected,
    /// The provider endpoint is unavailable or returned a server failure.
    #[error("runtime provider is unavailable")]
    Unavailable,
    /// The provider response is missing required fields.
    #[error("runtime provider returned an invalid response")]
    InvalidResponse,
}
