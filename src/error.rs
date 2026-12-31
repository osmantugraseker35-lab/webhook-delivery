use std::fmt;

#[derive(Debug, Clone)]
pub enum Error {
    /// İstek hatalı, sebebi çağırana gösterilir.
    Invalid(String),
    NotFound(&'static str),
    /// Kim olduğu belli ama bu işe yetkisi yok.
    Forbidden(String),
    Conflict(String),
    /// İçerideki bir sorun. Ayrıntısı günlüğe yazılır, dışarı verilmez.
    Internal(String),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Invalid(message)
            | Error::Forbidden(message)
            | Error::Conflict(message)
            | Error::Internal(message) => f.write_str(message),
            Error::NotFound(what) => write!(f, "{what} bulunamadı."),
        }
    }
}

impl std::error::Error for Error {}

impl From<rusqlite::Error> for Error {
    fn from(error: rusqlite::Error) -> Self {
        Error::Internal(format!("veritabanı: {error}"))
    }
}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Error::Internal(format!("dosya: {error}"))
    }
}
