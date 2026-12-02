//! tRPC errors in the default shape: `{ message, code, data: { code, httpStatus, path } }`
//! with JSON-RPC numeric codes (`TRPC_ERROR_CODES_BY_KEY`).

use serde_json::{Value, json};

#[derive(Debug)]
pub struct TrpcError {
    pub code: &'static str,
    pub message: String,
    /// for a failed sign-in: the step that failed and why, so clients need not read the
    /// message text
    pub cause: Option<(&'static str, &'static str)>,
}

impl TrpcError {
    pub fn new(code: &'static str, message: &str) -> Self {
        Self {
            code,
            message: message.to_owned(),
            cause: None,
        }
    }

    pub fn because(mut self, stage: &'static str, reason: &'static str) -> Self {
        self.cause = Some((stage, reason));
        self
    }

    pub fn internal(error: impl std::fmt::Display) -> Self {
        tracing::error!("internal error: {error}");
        Self::new("INTERNAL_SERVER_ERROR", "Internal server error")
    }

    fn numbers(&self) -> (i64, u16) {
        match self.code {
            "PARSE_ERROR" => (-32700, 400),
            "BAD_REQUEST" => (-32600, 400),
            "UNAUTHORIZED" => (-32001, 401),
            "FORBIDDEN" => (-32003, 403),
            "NOT_FOUND" => (-32004, 404),
            "METHOD_NOT_SUPPORTED" => (-32005, 405),
            "TIMEOUT" => (-32008, 408),
            "CONFLICT" => (-32009, 409),
            "PRECONDITION_FAILED" => (-32012, 412),
            "PAYLOAD_TOO_LARGE" => (-32013, 413),
            "UNPROCESSABLE_CONTENT" => (-32022, 422),
            "TOO_MANY_REQUESTS" => (-32029, 429),
            "CLIENT_CLOSED_REQUEST" => (-32099, 499),
            _ => (-32603, 500),
        }
    }

    pub fn shape(&self, path: Option<&str>) -> Value {
        let (code, http_status) = self.numbers();
        let mut data = json!({ "code": self.code, "httpStatus": http_status });

        if let Some(path) = path {
            data["path"] = Value::from(path);
        }

        if let Some((stage, reason)) = self.cause {
            data["stage"] = Value::from(stage);
            data["reason"] = Value::from(reason);
        }

        json!({ "message": self.message, "code": code, "data": data })
    }

    pub fn log(&self, path: &str) {
        if self.code == "INTERNAL_SERVER_ERROR" {
            tracing::error!("{path}: {}", self.message);
        } else {
            tracing::debug!("{path}: {} {}", self.code, self.message);
        }
    }
}

impl From<sqlx::Error> for TrpcError {
    fn from(error: sqlx::Error) -> Self {
        Self::internal(error)
    }
}

/// `invariant(condition, { code, message })`
pub fn invariant(condition: bool, code: &'static str, message: &str) -> Result<(), TrpcError> {
    if condition {
        Ok(())
    } else {
        Err(TrpcError::new(code, message))
    }
}
