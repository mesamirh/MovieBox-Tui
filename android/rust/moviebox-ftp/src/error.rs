use suppaftp::{FtpError, Status};

#[derive(Debug, thiserror::Error)]
pub enum FtpSourceError {
    #[error("invalid server settings: {0}")]
    InvalidConfig(String),
    #[error("cannot connect to the server ({0})")]
    Connect(String),
    #[error("the server did not answer in time")]
    Timeout,
    #[error("the server rejected the user name or password")]
    Authentication,
    #[error("the server certificate is not trusted")]
    UntrustedCertificate { sha256: Option<String> },
    #[error("secure connection failed ({0})")]
    Tls(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("the server refused access to this location")]
    PermissionDenied,
    #[error("the server has too many connections; try again shortly")]
    Busy,
    #[error("the data connection failed; a firewall may be blocking passive FTP ports")]
    DataConnection,
    #[error("the server cannot resume transfers at an offset")]
    ResumeUnsupported,
    #[error("server error: {0}")]
    Server(String),
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("cancelled")]
    Cancelled,
}

impl FtpSourceError {
    /// Maps protocol errors, using the reply code to give an actionable message.
    pub(crate) fn from_ftp(error: FtpError, context: &str) -> Self {
        match error {
            FtpError::ConnectionError(io) => match io.kind() {
                std::io::ErrorKind::TimedOut => FtpSourceError::Timeout,
                _ => FtpSourceError::Connect(io.kind().to_string()),
            },
            FtpError::SecureError(message) => FtpSourceError::Tls(message),
            FtpError::UnexpectedResponse(response) => match response.status {
                Status::NotLoggedIn => FtpSourceError::Authentication,
                Status::NotAvailable => FtpSourceError::Busy,
                Status::CannotOpenDataConnection | Status::TransferAborted => {
                    FtpSourceError::DataConnection
                }
                Status::FileUnavailable | Status::RequestFileActionIgnored => {
                    let body = String::from_utf8_lossy(&response.body).to_ascii_lowercase();
                    if body.contains("denied") || body.contains("permission") {
                        FtpSourceError::PermissionDenied
                    } else {
                        FtpSourceError::NotFound(context.to_string())
                    }
                }
                other => FtpSourceError::Server(format!("{} ({context})", other.code())),
            },
            FtpError::BadResponse => FtpSourceError::Server(format!("malformed reply ({context})")),
            FtpError::InvalidAddress(_) => FtpSourceError::Connect("invalid address".to_string()),
            FtpError::DataConnectionAlreadyOpen => {
                FtpSourceError::Server("transfer already in progress".to_string())
            }
        }
    }

    /// Short, user-presentable text (never contains credentials).
    pub fn user_message(&self) -> String {
        let text = self.to_string();
        let mut chars = text.chars();
        match chars.next() {
            Some(first) => first.to_uppercase().collect::<String>() + chars.as_str() + ".",
            None => String::new(),
        }
    }
}
