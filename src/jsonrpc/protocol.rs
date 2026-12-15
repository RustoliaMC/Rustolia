use serde_json::{Value, json};

pub struct JsonRpcUtils;

impl JsonRpcUtils {
    pub const JSON_RPC_VERSION: &str = "2.0";
    pub const OPEN_RPC_VERSION: &str = "1.3.2";

    pub fn create_success_result(id: Value, result: Value) -> Value {
        json!({"jsonrpc": Self::JSON_RPC_VERSION, "id": id, "result": result})
    }

    pub fn create_request(id: Option<i32>, method: &str, params: Vec<Value>) -> Value {
        let mut request = json!({"jsonrpc": Self::JSON_RPC_VERSION});
        if let Some(id) = id {
            request["id"] = json!(id);
        }
        request["method"] = json!(method);
        if !params.is_empty() {
            request["params"] = Value::Array(params);
        }
        request
    }

    pub fn create_error(id: Value, message: &str, code: i32, data: Option<&str>) -> Value {
        let mut error = json!({"code": code, "message": message});
        if let Some(data) = data.filter(|data| !data.trim().is_empty()) {
            error["data"] = json!(data);
        }
        json!({"jsonrpc": Self::JSON_RPC_VERSION, "id": id, "error": error})
    }
}

/// Equivalent to Number.intValue for the decimal representation used by Gson.
pub(super) fn java_int(number: &serde_json::Number) -> i32 {
    if let Some(n) = number.as_i64() {
        return n as i32;
    }
    let text = number.to_string();
    let negative = text.starts_with('-');
    let (mantissa, exponent) = text
        .trim_start_matches('-')
        .split_once(['e', 'E'])
        .unwrap_or((text.trim_start_matches('-'), "0"));
    let exponent = exponent.parse::<i64>().unwrap_or_else(|_| {
        if exponent.starts_with('-') {
            i64::MIN
        } else {
            i64::MAX
        }
    });
    let point = mantissa.find('.').unwrap_or(mantissa.len()) as i64;
    let digits = mantissa.bytes().filter(|&byte| byte != b'.');
    let count = digits.clone().count();
    let integral = point.saturating_add(exponent).max(0) as usize;
    let extra = integral.saturating_sub(count);
    if extra >= 32 {
        return 0;
    }
    let value = digits
        .take(integral)
        .fold(0_i32, |value, digit| {
            value.wrapping_mul(10).wrapping_add(i32::from(digit - b'0'))
        })
        .wrapping_mul(10_i32.wrapping_pow(extra as u32));
    if negative {
        value.wrapping_neg()
    } else {
        value
    }
}
