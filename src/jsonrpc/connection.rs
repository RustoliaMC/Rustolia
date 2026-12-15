use std::collections::HashMap;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU32, Ordering},
    mpsc,
};
use std::time::{Duration, Instant};

use serde::de::DeserializeOwned;
use serde_json::Value;

use super::errors::{JsonRpcErrors, RpcError};
use super::internalapi::MinecraftApi;
use super::methods::ClientInfo;
use super::protocol::JsonRpcUtils;
use super::registry::{IncomingRpcMethods, OutgoingRpcMethod};

const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
const UNKNOWN_ERROR: &str = "Unknown error handling request - check server logs for stack trace";
static CONNECTION_IDS: AtomicU32 = AtomicU32::new(0);

type LogSink = dyn Fn(&str) + Send + Sync;

#[derive(Clone)]
pub struct JsonRpcLogger(Arc<LogSink>);

impl JsonRpcLogger {
    pub fn new(log: impl Fn(&str) + Send + Sync + 'static) -> Self {
        Self(Arc::new(log))
    }

    pub fn log(&self, client: ClientInfo, message: impl std::fmt::Display) {
        (self.0)(&format!(
            "RPC Connection #{}: {message}",
            client.connection_id
        ));
    }
}

impl Default for JsonRpcLogger {
    fn default() -> Self {
        Self::new(|message| eprintln!("{message}"))
    }
}

pub struct PendingRpcRequest {
    method: &'static str,
    result: mpsc::Sender<Result<Value, RpcError>>,
    deadline: Instant,
}

impl PendingRpcRequest {
    pub fn timed_out(&self, now: Instant) -> bool {
        now > self.deadline
    }

    fn accept(self, result: Result<Value, RpcError>) {
        let _ = self.result.send(result);
    }
}

pub struct PendingReply(mpsc::Receiver<Result<Value, RpcError>>);

impl PendingReply {
    pub fn recv<T: DeserializeOwned>(self) -> Result<T, RpcError> {
        let value = self.0.recv().map_err(|_| RpcError::Disconnected)??;
        serde_json::from_value(value).map_err(|error| RpcError::Encode(error.to_string()))
    }
}

#[derive(Default)]
struct PendingRequests {
    next_id: i32,
    entries: HashMap<i32, PendingRpcRequest>,
}

pub struct Connection {
    pub client: ClientInfo,
    api: Arc<MinecraftApi>,
    logger: JsonRpcLogger,
    pending: Mutex<PendingRequests>,
    closed: Arc<AtomicBool>,
}

impl Connection {
    pub fn new(api: Arc<MinecraftApi>, logger: JsonRpcLogger) -> Self {
        let id = CONNECTION_IDS
            .fetch_add(1, Ordering::Relaxed)
            .wrapping_add(1);
        Self {
            client: ClientInfo { connection_id: id },
            api,
            logger,
            pending: Mutex::default(),
            closed: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn tick(&self, now: Instant) {
        self.pending.lock().unwrap().entries.retain(|_, request| {
            if request.timed_out(now) {
                let _ = request
                    .result
                    .send(Err(RpcError::Timeout(request.method.into())));
                false
            } else {
                true
            }
        });
    }

    pub fn disconnect(&self) {
        self.closed.store(true, Ordering::Release);
        for (_, request) in self.pending.lock().unwrap().entries.drain() {
            request.accept(Err(RpcError::Disconnected));
        }
    }

    pub fn parse_error(&self, message: &str) -> Value {
        JsonRpcErrors::ParseError.response(Value::Null, Some(message))
    }

    pub fn handle_text(&self, text: &str) -> Option<Value> {
        self.handle_websocket_text(text).ok().flatten()
    }

    pub(super) fn handle_websocket_text(
        &self,
        text: &str,
    ) -> Result<Option<Value>, InvalidBatchEntry> {
        if text.trim_matches([' ', '\t', '\r', '\n']).is_empty() {
            return self.handle_message(Value::Null);
        }
        match super::websocket::WebSocketToJsonCodec::decode_json(text) {
            Ok(value) => self.handle_message(value),
            Err(error) => Ok(Some(self.parse_error(&error.to_string()))),
        }
    }

    pub fn handle(&self, value: Value) -> Option<Value> {
        self.handle_message(value).ok().flatten()
    }

    fn handle_message(&self, value: Value) -> Result<Option<Value>, InvalidBatchEntry> {
        match value {
            Value::Array(batch) => {
                let mut responses = Vec::new();
                for item in batch {
                    if !item.is_object() {
                        return Err(InvalidBatchEntry);
                    }
                    responses.extend(self.handle_entry(item));
                }
                Ok(Some(Value::Array(responses)))
            }
            value => Ok(self.handle_entry(value)),
        }
    }

    fn handle_entry(&self, value: Value) -> Option<Value> {
        let Value::Object(mut object) = value else {
            return Some(JsonRpcErrors::InvalidRequest.response(Value::Null, None));
        };
        let id = object.swap_remove("id");
        let method = match object.swap_remove("method") {
            None => None,
            Some(Value::String(name)) => Some(name),
            Some(value @ (Value::Bool(_) | Value::Number(_))) => Some(value.to_string()),
            _ => return Some(self.invalid_envelope()),
        };
        let result = object.swap_remove("result");
        let error = match object.swap_remove("error") {
            None => None,
            Some(value @ Value::Object(_)) => Some(value),
            _ => return Some(self.invalid_envelope()),
        };

        match (method, result, error) {
            (Some(method), None, None) => {
                if matches!(
                    id,
                    Some(Value::Array(_) | Value::Object(_) | Value::Bool(_))
                ) {
                    return Some(JsonRpcErrors::InvalidRequest.response(
                        Value::Null,
                        Some("Invalid request id - only String, Number and NULL supported"),
                    ));
                }
                let result = self.dispatch_incoming_request(&method, object.swap_remove("params"));
                id.map(|id| match result {
                    Ok(result) => JsonRpcUtils::create_success_result(id, result),
                    Err(error) => error.response(id),
                })
            }
            (None, Some(result), None) if id.is_some() => {
                self.complete(id.as_ref(), Ok(result));
                None
            }
            (None, None, Some(error)) => {
                self.complete(
                    id.as_ref(),
                    Err(RpcError::Remote {
                        id: id.clone().unwrap_or(Value::Null),
                        error,
                    }),
                );
                None
            }
            _ => Some(JsonRpcErrors::InvalidRequest.response(id.unwrap_or(Value::Null), None)),
        }
    }

    fn invalid_envelope(&self) -> Value {
        self.logger
            .log(self.client, "Error while handling RPC request");
        JsonRpcErrors::InternalError.response(Value::Null, Some(UNKNOWN_ERROR))
    }

    fn complete(&self, id: Option<&Value>, result: Result<Value, RpcError>) {
        let request = id.and_then(Value::as_number).and_then(|id| {
            let id = super::protocol::java_int(id);
            self.pending.lock().unwrap().entries.remove(&id)
        });
        if let Some(request) = request {
            request.accept(result);
        } else {
            self.logger
                .log(self.client, "Received unsolicited RPC reply");
        }
    }

    pub fn dispatch_incoming_request(
        &self,
        name: &str,
        params: Option<Value>,
    ) -> Result<Value, RpcError> {
        let (namespace, path) = name.split_once(':').unwrap_or(("minecraft", name));
        let valid = |byte: u8| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'-' | b'.')
        };
        if !namespace.bytes().all(valid) || !path.bytes().all(|byte| byte == b'/' || valid(byte)) {
            return Err(RpcError::InvalidRequest(format!(
                "Failed to parse method value: {name}"
            )));
        }
        let method = IncomingRpcMethods::get(name)
            .ok_or_else(|| RpcError::MethodNotFound(format!("Method not found: {name}")))?;
        self.check_initialized(name, method.allow_pre_server_init)?;
        if method.run_on_main_thread {
            let api = Arc::clone(&self.api);
            let closed = Arc::clone(&self.closed);
            let client = self.client;
            let result = self.api.submit(move || {
                if closed.load(Ordering::Acquire) {
                    return Err(RpcError::Disconnected);
                }
                method.apply(&api, params, client)
            })?;
            loop {
                match result.recv_timeout(Duration::from_millis(50)) {
                    Ok(value) => break value,
                    Err(_) if self.closed.load(Ordering::Acquire) => {
                        break Err(RpcError::Disconnected);
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => break Err(RpcError::Internal),
                }
            }
        } else {
            method.apply(&self.api, params, self.client)
        }
    }

    fn check_initialized(&self, method: &str, allowed: bool) -> Result<(), RpcError> {
        if !allowed && !self.api.is_initialized() {
            return Err(RpcError::InvalidRequest(format!(
                "Method cannot be dispatched pre server initialization: {method}"
            )));
        }
        Ok(())
    }

    pub fn notification(
        &self,
        method: OutgoingRpcMethod,
        params: Option<Value>,
    ) -> Result<Value, RpcError> {
        self.check_initialized(method.name, method.allow_pre_server_init)?;
        Ok(JsonRpcUtils::create_request(
            None,
            method.name,
            method.encode_params(params)?,
        ))
    }

    pub fn send_request(
        &self,
        method: OutgoingRpcMethod,
        params: Option<Value>,
    ) -> Result<(Value, PendingReply), RpcError> {
        self.check_initialized(method.name, method.allow_pre_server_init)?;
        if !method.expects_result() {
            return Err(RpcError::InvalidRequest(format!(
                "No response defined for {}",
                method.name
            )));
        }
        let params = method.encode_params(params)?;
        let (send, receive) = mpsc::channel();
        let mut pending = self.pending.lock().unwrap();
        if self.closed.load(Ordering::Acquire) {
            return Err(RpcError::Disconnected);
        }
        let id = loop {
            pending.next_id = pending.next_id.wrapping_add(1);
            if !pending.entries.contains_key(&pending.next_id) {
                break pending.next_id;
            }
        };
        pending.entries.insert(
            id,
            PendingRpcRequest {
                method: method.name,
                result: send,
                deadline: Instant::now() + REQUEST_TIMEOUT,
            },
        );
        Ok((
            JsonRpcUtils::create_request(Some(id), method.name, params),
            PendingReply(receive),
        ))
    }
}

#[derive(Debug)]
pub(super) struct InvalidBatchEntry;
