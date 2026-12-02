//! The tRPC v11 WebSocket wire format, as implemented by `@trpc/server/adapters/ws`.
//!
//! - the url carries `?connectionParams=1`, and the first frame the client sends is
//!   `{"method":"connectionParams","data":{...}}`
//! - requests are `{"id":1,"method":"query"|"mutation"|"subscription","params":{"path","input"}}`
//! - answers are `{"id":1,"result":{"type":"data","data":...}}` or `{"id":1,"error":{...}}`;
//!   a subscription first answers `{"type":"started"}`, then any number of `data`, and
//!   `{"type":"stopped"}` once it ends
//! - `{"id":1,"method":"subscription.stop"}` ends a subscription from the client side
//! - keep-alive is the plain text frames `PING` and `PONG`, in either direction
//!
//! no data transformer is configured on the Accordance server, so payloads are plain JSON.

use serde::Deserialize;
use serde_json::{Value, json};

pub(crate) const PING: &str = "PING";
pub(crate) const PONG: &str = "PONG";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Method {
    Query,
    Mutation,
    Subscription,
}

impl Method {
    fn as_str(self) -> &'static str {
        match self {
            Method::Query => "query",
            Method::Mutation => "mutation",
            Method::Subscription => "subscription",
        }
    }
}

pub(crate) fn connection_params(params: &Value) -> String {
    json!({ "method": "connectionParams", "data": params }).to_string()
}

pub(crate) fn request(id: u64, method: Method, path: &str, input: Option<Value>) -> String {
    let mut params = json!({ "path": path });

    // a procedure without input is called with no `input` key at all
    if let Some(input) = input {
        params["input"] = input;
    }

    json!({ "id": id, "method": method.as_str(), "params": params }).to_string()
}

pub(crate) fn subscription_stop(id: u64) -> String {
    json!({ "id": id, "method": "subscription.stop" }).to_string()
}

/// the error shape the server sends, `message` is user facing
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct ErrorShape {
    pub message: String,
    #[serde(default)]
    pub code: i64,
    #[serde(default)]
    pub data: Value,
}

impl ErrorShape {
    /// the tRPC error code name (`UNAUTHORIZED`, `NOT_FOUND`, ...) when the server sent one
    pub fn code_name(&self) -> Option<&str> {
        self.data.get("code").and_then(Value::as_str)
    }

    /// which step of signing in failed (`startup` or `join`), when the server says
    pub fn stage(&self) -> Option<&str> {
        self.data.get("stage").and_then(Value::as_str)
    }

    /// why that step failed, such as `credentials_rejected`
    pub fn reason(&self) -> Option<&str> {
        self.data.get("reason").and_then(Value::as_str)
    }
}

#[derive(Debug, PartialEq)]
pub(crate) enum ResultKind {
    Started,
    Data(Value),
    Stopped,
}

#[derive(Debug, PartialEq)]
pub(crate) enum Response {
    Result { id: u64, kind: ResultKind },
    Error { id: Option<u64>, error: ErrorShape },
}

#[derive(Deserialize)]
struct RawResponse {
    id: Option<Value>,
    result: Option<RawResult>,
    error: Option<ErrorShape>,
}

#[derive(Deserialize)]
struct RawResult {
    #[serde(rename = "type")]
    kind: Option<String>,
    data: Option<Value>,
}

/// ids are always numbers we chose, so anything else cannot belong to a pending call
fn parse_id(id: Option<Value>) -> Option<u64> {
    id.and_then(|value| value.as_u64())
}

pub(crate) fn parse_response(text: &str) -> Result<Response, serde_json::Error> {
    let raw: RawResponse = serde_json::from_str(text)?;
    let id = parse_id(raw.id);

    if let Some(error) = raw.error {
        return Ok(Response::Error { id, error });
    }

    let result = raw.result.unwrap_or(RawResult {
        kind: None,
        data: None,
    });

    let kind = match result.kind.as_deref() {
        Some("started") => ResultKind::Started,
        Some("stopped") => ResultKind::Stopped,
        // a missing type is how older servers sent data
        _ => ResultKind::Data(result.data.unwrap_or(Value::Null)),
    };

    match id {
        Some(id) => Ok(Response::Result { id, kind }),
        None => Ok(Response::Error {
            id: None,
            error: ErrorShape {
                message: "response without an id".into(),
                code: 0,
                data: Value::Null,
            },
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_a_request_without_input() {
        let text = request(3, Method::Query, "others.handshake", None);
        let value: Value = serde_json::from_str(&text).unwrap();

        assert_eq!(
            value,
            json!({ "id": 3, "method": "query", "params": { "path": "others.handshake" } })
        );
    }

    #[test]
    fn builds_a_request_with_input() {
        let text = request(
            4,
            Method::Mutation,
            "voice.join",
            Some(json!({ "channelId": 2 })),
        );
        let value: Value = serde_json::from_str(&text).unwrap();

        assert_eq!(value["params"]["input"], json!({ "channelId": 2 }));
        assert_eq!(value["method"], "mutation");
    }

    #[test]
    fn builds_connection_params_and_stop() {
        let params: Value =
            serde_json::from_str(&connection_params(&json!({ "token": "t" }))).unwrap();
        let stop: Value = serde_json::from_str(&subscription_stop(9)).unwrap();

        assert_eq!(
            params,
            json!({ "method": "connectionParams", "data": { "token": "t" } })
        );
        assert_eq!(stop, json!({ "id": 9, "method": "subscription.stop" }));
    }

    #[test]
    fn parses_data_started_and_stopped() {
        assert_eq!(
            parse_response(r#"{"id":1,"result":{"type":"data","data":{"a":1}}}"#).unwrap(),
            Response::Result {
                id: 1,
                kind: ResultKind::Data(json!({ "a": 1 }))
            }
        );
        assert_eq!(
            parse_response(r#"{"id":2,"result":{"type":"started"}}"#).unwrap(),
            Response::Result {
                id: 2,
                kind: ResultKind::Started
            }
        );
        assert_eq!(
            parse_response(r#"{"id":2,"result":{"type":"stopped"}}"#).unwrap(),
            Response::Result {
                id: 2,
                kind: ResultKind::Stopped
            }
        );
    }

    #[test]
    fn parses_an_error_with_its_code_name() {
        let response = parse_response(
            r#"{"id":5,"error":{"message":"Insufficient permissions","code":-32003,"data":{"code":"FORBIDDEN"}}}"#,
        )
        .unwrap();

        let Response::Error { id, error } = response else {
            panic!("expected an error");
        };

        assert_eq!(id, Some(5));
        assert_eq!(error.message, "Insufficient permissions");
        assert_eq!(error.code_name(), Some("FORBIDDEN"));
    }
}
