/// アプリ全体で使うエラー。利用者と LLM の両方がそのまま読める文にする。
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Message(String),
    #[error("{context}: {source}")]
    Io {
        context: String,
        source: std::io::Error,
    },
    #[error("圧縮ファイルを読めません（{context}）: {source}")]
    Zip {
        context: String,
        source: zip::result::ZipError,
    },
    #[error("Windows の XML 部品（MSXML 6.0）でエラーが起きました（{context}）: {source}")]
    Msxml {
        context: String,
        source: windows::core::Error,
    },
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn msg(text: impl Into<String>) -> Self {
        Self::Message(text.into())
    }
}

pub trait IoContext<T> {
    fn context(self, text: impl Into<String>) -> Result<T>;
}

impl<T> IoContext<T> for std::io::Result<T> {
    fn context(self, text: impl Into<String>) -> Result<T> {
        self.map_err(|source| Error::Io {
            context: text.into(),
            source,
        })
    }
}
