//! Minimal runtime for Axiom-generated Rust programs.
//!
//! Provides capability tokens, region (arena) allocation, checked arithmetic
//! helpers that match the SMT integer semantics, and JSON boundary support.

use bumpalo::Bump;

/// A lexical region backed by a bump arena. Dropping the region frees every
/// allocation in it in O(1) time.
pub struct Region {
    arena: Bump,
}

impl Region {
    pub fn new() -> Self {
        Self { arena: Bump::new() }
    }

    pub fn alloc_str(&self, value: &str) -> &str {
        self.arena.alloc_str(value)
    }

    pub fn alloc_bytes(&self, value: &[u8]) -> &[u8] {
        self.arena.alloc_slice_copy(value)
    }

    pub fn allocated_bytes(&self) -> usize {
        self.arena.allocated_bytes()
    }
}

impl Default for Region {
    fn default() -> Self {
        Self::new()
    }
}

// ---------------------------------------------------------------------------
// Capability tokens
// ---------------------------------------------------------------------------

macro_rules! capability {
    ($($name:ident),* $(,)?) => {
        $(
            #[derive(Clone, Copy, Debug, Default)]
            pub struct $name;
        )*
    };
}

capability!(DbRead, DbWrite, NetHttp, NetListen, FsRead, FsWrite, Clock, Random);

impl Clock {
    pub fn now_unix_secs(&self) -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0)
    }
}

impl FsRead {
    pub fn read_to_string(&self, path: &str) -> Result<String, String> {
        std::fs::read_to_string(path).map_err(|e| e.to_string())
    }
}

impl FsWrite {
    pub fn write_str(&self, path: &str, content: &str) -> Result<(), String> {
        std::fs::write(path, content).map_err(|e| e.to_string())
    }
}

impl Random {
    pub fn next_u64(&self) -> u64 {
        use std::collections::hash_map::RandomState;
        use std::hash::{BuildHasher, Hasher};
        let state = RandomState::new();
        let mut hasher = state.build_hasher();
        hasher.write_u64(0x9e37_79b9_7f4a_7c15);
        hasher.finish()
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Logger;

impl Logger {
    pub fn new() -> Self {
        Self
    }

    pub fn log(&self, message: &str) {
        println!("{message}");
    }

    pub fn warn(&self, message: &str) {
        eprintln!("warning: {message}");
    }
}

// ---------------------------------------------------------------------------
// Checked arithmetic (matches SMT-LIB Int semantics for the proved contracts)
// ---------------------------------------------------------------------------

pub fn add_i64(a: i64, b: i64) -> i64 {
    a.checked_add(b).expect("Axiom: I64 overflow")
}

pub fn sub_i64(a: i64, b: i64) -> i64 {
    a.checked_sub(b).expect("Axiom: I64 overflow")
}

pub fn mul_i64(a: i64, b: i64) -> i64 {
    a.checked_mul(b).expect("Axiom: I64 overflow")
}

pub fn neg_i64(a: i64) -> i64 {
    a.checked_neg().expect("Axiom: I64 overflow")
}

macro_rules! checked_unsigned {
    ($ty:ty, $add:ident, $sub:ident, $mul:ident, $div:ident, $rem:ident) => {
        pub fn $add(a: $ty, b: $ty) -> $ty {
            a.checked_add(b).expect("Axiom: unsigned overflow")
        }

        pub fn $sub(a: $ty, b: $ty) -> $ty {
            a.checked_sub(b).expect("Axiom: unsigned underflow")
        }

        pub fn $mul(a: $ty, b: $ty) -> $ty {
            a.checked_mul(b).expect("Axiom: unsigned overflow")
        }

        pub fn $div(a: $ty, b: $ty) -> $ty {
            assert!(b != 0, "Axiom: division by zero");
            a / b
        }

        pub fn $rem(a: $ty, b: $ty) -> $ty {
            assert!(b != 0, "Axiom: division by zero");
            a % b
        }
    };
}

checked_unsigned!(u8, add_u8, sub_u8, mul_u8, div_u8, rem_u8);
checked_unsigned!(u32, add_u32, sub_u32, mul_u32, div_u32, rem_u32);

pub fn add_u64(a: u64, b: u64) -> u64 {
    a.checked_add(b).expect("Axiom: U64 overflow")
}

pub fn sub_u64(a: u64, b: u64) -> u64 {
    a.checked_sub(b).expect("Axiom: U64 underflow")
}

pub fn mul_u64(a: u64, b: u64) -> u64 {
    a.checked_mul(b).expect("Axiom: U64 overflow")
}

/// Euclidean division, matching the SMT-LIB `div` used by the verifier.
pub fn div_i64(a: i64, b: i64) -> i64 {
    assert!(b != 0, "Axiom: division by zero");
    a.checked_div_euclid(b)
        .expect("Axiom: I64 division overflow")
}

/// Euclidean remainder, matching the SMT-LIB `mod` used by the verifier.
pub fn rem_i64(a: i64, b: i64) -> i64 {
    assert!(b != 0, "Axiom: division by zero");
    a.checked_rem_euclid(b)
        .expect("Axiom: I64 remainder overflow")
}

pub fn div_u64(a: u64, b: u64) -> u64 {
    assert!(b != 0, "Axiom: division by zero");
    a / b
}

pub fn rem_u64(a: u64, b: u64) -> u64 {
    assert!(b != 0, "Axiom: division by zero");
    a % b
}

// ---------------------------------------------------------------------------
// Strings & bytes
// ---------------------------------------------------------------------------

/// Length of a string in UTF-8 bytes (matching the solver's `utf8_len`).
pub fn utf8_len(value: &str) -> u64 {
    value.len() as u64
}

pub fn bytes_len(value: &[u8]) -> u64 {
    value.len() as u64
}

pub fn parse_u64_bytes(value: &[u8]) -> Result<u64, String> {
    let text = std::str::from_utf8(value).map_err(|_| "invalid utf8".to_string())?;
    text.trim()
        .parse::<u64>()
        .map_err(|_| format!("invalid u64: {text}"))
}

/// Bounds-checked byte slice. Returns `None` when the range is invalid.
pub fn bytes_slice(value: &[u8], start: u64, end: u64) -> Option<Vec<u8>> {
    let start = usize::try_from(start).ok()?;
    let end = usize::try_from(end).ok()?;
    if start > end || end > value.len() {
        return None;
    }
    Some(value[start..end].to_vec())
}

pub fn bytes_to_str(value: Vec<u8>) -> Result<String, String> {
    String::from_utf8(value).map_err(|error| error.to_string())
}

// ---------------------------------------------------------------------------
// JSON boundary support
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BoundaryErr {
    pub message: String,
}

impl BoundaryErr {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

pub mod json {
    use super::BoundaryErr;
    use serde_json::Value;

    pub use serde_json::Map as JsonMap;
    pub use serde_json::Number as JsonNumber;
    pub use serde_json::Value as JsonValue;

    pub fn to_string(value: &Value) -> String {
        value.to_string()
    }

    pub fn parse(raw: &[u8]) -> Result<Value, BoundaryErr> {
        serde_json::from_slice(raw).map_err(|e| BoundaryErr::new(format!("invalid JSON: {e}")))
    }

    fn field<'a>(value: &'a Value, key: &str) -> Result<&'a Value, BoundaryErr> {
        value
            .get(key)
            .ok_or_else(|| BoundaryErr::new(format!("missing field `{key}`")))
    }

    pub fn get_field<'a>(value: &'a Value, key: &str) -> Result<&'a Value, BoundaryErr> {
        field(value, key)
    }

    pub fn get_optional_field<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
        match value.get(key) {
            Some(v) if !v.is_null() => Some(v),
            _ => None,
        }
    }

    pub fn as_u64(value: &Value, key: &str) -> Result<u64, BoundaryErr> {
        value
            .as_u64()
            .ok_or_else(|| BoundaryErr::new(format!("field `{key}` must be an unsigned integer")))
    }

    pub fn as_i64(value: &Value, key: &str) -> Result<i64, BoundaryErr> {
        value
            .as_i64()
            .ok_or_else(|| BoundaryErr::new(format!("field `{key}` must be an integer")))
    }

    pub fn as_f64(value: &Value, key: &str) -> Result<f64, BoundaryErr> {
        value
            .as_f64()
            .ok_or_else(|| BoundaryErr::new(format!("field `{key}` must be a number")))
    }

    pub fn as_bool(value: &Value, key: &str) -> Result<bool, BoundaryErr> {
        value
            .as_bool()
            .ok_or_else(|| BoundaryErr::new(format!("field `{key}` must be a boolean")))
    }

    pub fn as_str(value: &Value, key: &str) -> Result<String, BoundaryErr> {
        value
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| BoundaryErr::new(format!("field `{key}` must be a string")))
    }

    pub fn as_array<'a>(value: &'a Value, key: &str) -> Result<&'a Vec<Value>, BoundaryErr> {
        value
            .as_array()
            .ok_or_else(|| BoundaryErr::new(format!("field `{key}` must be an array")))
    }

    pub fn as_bytes(value: &Value, key: &str) -> Result<Vec<u8>, BoundaryErr> {
        let array = value
            .as_array()
            .ok_or_else(|| BoundaryErr::new(format!("field `{key}` must be an array of bytes")))?;
        let mut out = Vec::with_capacity(array.len());
        for item in array {
            let byte = item
                .as_u64()
                .and_then(|n| u8::try_from(n).ok())
                .ok_or_else(|| BoundaryErr::new(format!("field `{key}` must contain bytes")))?;
            out.push(byte);
        }
        Ok(out)
    }

    pub fn get_u64(value: &Value, key: &str) -> Result<u64, BoundaryErr> {
        field(value, key)?
            .as_u64()
            .ok_or_else(|| BoundaryErr::new(format!("field `{key}` must be an unsigned integer")))
    }

    pub fn get_i64(value: &Value, key: &str) -> Result<i64, BoundaryErr> {
        field(value, key)?
            .as_i64()
            .ok_or_else(|| BoundaryErr::new(format!("field `{key}` must be an integer")))
    }

    pub fn get_f64(value: &Value, key: &str) -> Result<f64, BoundaryErr> {
        field(value, key)?
            .as_f64()
            .ok_or_else(|| BoundaryErr::new(format!("field `{key}` must be a number")))
    }

    pub fn get_bool(value: &Value, key: &str) -> Result<bool, BoundaryErr> {
        field(value, key)?
            .as_bool()
            .ok_or_else(|| BoundaryErr::new(format!("field `{key}` must be a boolean")))
    }

    pub fn get_str(value: &Value, key: &str) -> Result<String, BoundaryErr> {
        field(value, key)?
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| BoundaryErr::new(format!("field `{key}` must be a string")))
    }

    pub fn get_bytes(value: &Value, key: &str) -> Result<Vec<u8>, BoundaryErr> {
        let array = field(value, key)?
            .as_array()
            .ok_or_else(|| BoundaryErr::new(format!("field `{key}` must be an array of bytes")))?;
        let mut out = Vec::with_capacity(array.len());
        for item in array {
            let byte = item
                .as_u64()
                .and_then(|n| u8::try_from(n).ok())
                .ok_or_else(|| BoundaryErr::new(format!("field `{key}` must contain bytes")))?;
            out.push(byte);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_slice_is_bounds_checked() {
        assert_eq!(bytes_slice(b"abc", 0, 2), Some(b"ab".to_vec()));
        assert_eq!(bytes_slice(b"abc", 2, 1), None);
        assert_eq!(bytes_slice(b"abc", 0, 4), None);
    }

    #[test]
    fn euclidean_division_matches_smt_semantics() {
        assert_eq!(div_i64(-7, 2), -4);
        assert_eq!(rem_i64(-7, 2), 1);
        assert_eq!(div_i64(7, -2), -3);
        assert_eq!(rem_i64(7, -2), 1);
    }

    #[test]
    fn region_allocates_and_releases() {
        let region = Region::new();
        let text = region.alloc_str("hello");
        assert_eq!(text, "hello");
        assert!(region.allocated_bytes() >= 5);
    }

    #[test]
    fn boundary_json_rejects_wrong_shapes() {
        let value = json::parse(br#"{"id": 1, "title": "hi"}"#).expect("valid json");
        assert_eq!(json::get_u64(&value, "id"), Ok(1));
        assert_eq!(json::get_str(&value, "title"), Ok("hi".to_string()));
        assert!(json::get_u64(&value, "title").is_err());
        assert!(json::parse(b"not json").is_err());
    }

    #[test]
    fn parse_u64_bytes_rejects_garbage() {
        assert_eq!(parse_u64_bytes(b"42"), Ok(42));
        assert!(parse_u64_bytes(b"nope").is_err());
    }
}
