use serde_json::Value;
use std::fmt;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(i32)]
pub enum JsonRpcErrors {
    ParseError = -32700,
    InvalidRequest = -32600,
    MethodNotFound = -32601,
    InvalidParams = -32602,
    InternalError = -32603,
}

impl JsonRpcErrors {
    pub const fn message(self) -> &'static str {
        match self {
            Self::ParseError => "Parse error",
            Self::InvalidRequest => "Invalid Request",
            Self::MethodNotFound => "Method not found",
            Self::InvalidParams => "Invalid params",
            Self::InternalError => "Internal error",
        }
    }

    pub fn response(self, id: Value, data: Option<&str>) -> Value {
        super::protocol::JsonRpcUtils::create_error(id, self.message(), self as i32, data)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RpcError {
    InvalidParameter(String),
    InvalidRequest(String),
    MethodNotFound(String),
    Encode(String),
    Internal,
    Remote { id: Value, error: Value },
    Timeout(String),
    Disconnected,
}

impl RpcError {
    pub fn response(&self, id: Value) -> Value {
        let (kind, data) = match self {
            Self::InvalidParameter(data) => (JsonRpcErrors::InvalidParams, Some(data.as_str())),
            Self::InvalidRequest(data) => (JsonRpcErrors::InvalidRequest, Some(data.as_str())),
            Self::MethodNotFound(data) => (JsonRpcErrors::MethodNotFound, Some(data.as_str())),
            Self::Encode(data) => (JsonRpcErrors::InternalError, Some(data.as_str())),
            _ => (JsonRpcErrors::InternalError, None),
        };
        kind.response(id, data)
    }
}

impl fmt::Display for RpcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidParameter(data)
            | Self::InvalidRequest(data)
            | Self::MethodNotFound(data)
            | Self::Encode(data) => f.write_str(data),
            Self::Internal => f.write_str("Internal error"),
            Self::Remote { id, error } => write!(f, "Remote RPC error (id: {id}): {error}"),
            Self::Timeout(method) => {
                write!(f, "RPC method {method} timed out waiting for response")
            }
            Self::Disconnected => f.write_str("RPC connection closed"),
        }
    }
}

impl std::error::Error for RpcError {}
