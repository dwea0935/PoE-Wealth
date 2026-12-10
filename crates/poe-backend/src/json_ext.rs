//! Ergonomic typed JSON field accessors for `serde_json::Value` used across GGG / poe.ninja / poe2scout parsers.

use serde_json::Value;

pub trait JsonObjExt {
    fn str_field(&self, key: &str) -> Option<&str>;
    fn str_or<'a>(&'a self, key: &str, default: &'a str) -> &'a str;
    fn bool_field(&self, key: &str) -> bool;
    fn u8_field(&self, key: &str) -> Option<u8>;
    fn u16_field(&self, key: &str) -> Option<u16>;
    fn u32_field(&self, key: &str) -> Option<u32>;
    fn u64_field(&self, key: &str) -> Option<u64>;
    fn i32_field(&self, key: &str) -> Option<i32>;
    fn f64_field(&self, key: &str) -> Option<f64>;
    fn arr_field(&self, key: &str) -> Option<&[Value]>;
    fn str_vec(&self, key: &str) -> Vec<String>;
}

impl JsonObjExt for Value {
    fn str_field(&self, key: &str) -> Option<&str> {
        self.get(key).and_then(Value::as_str)
    }

    fn str_or<'a>(&'a self, key: &str, default: &'a str) -> &'a str {
        self.str_field(key).unwrap_or(default)
    }

    fn bool_field(&self, key: &str) -> bool {
        self.get(key).and_then(Value::as_bool).unwrap_or(false)
    }

    fn u8_field(&self, key: &str) -> Option<u8> {
        self.get(key).and_then(Value::as_u64).map(|v| v as u8)
    }

    fn u16_field(&self, key: &str) -> Option<u16> {
        self.get(key).and_then(Value::as_u64).map(|v| v as u16)
    }

    fn u32_field(&self, key: &str) -> Option<u32> {
        self.get(key).and_then(Value::as_u64).map(|v| v as u32)
    }

    fn u64_field(&self, key: &str) -> Option<u64> {
        self.get(key).and_then(Value::as_u64)
    }

    fn i32_field(&self, key: &str) -> Option<i32> {
        self.get(key).and_then(Value::as_i64).map(|v| v as i32)
    }

    fn f64_field(&self, key: &str) -> Option<f64> {
        self.get(key).and_then(Value::as_f64)
    }

    fn arr_field(&self, key: &str) -> Option<&[Value]> {
        self.get(key).and_then(Value::as_array).map(Vec::as_slice)
    }

    fn str_vec(&self, key: &str) -> Vec<String> {
        self.arr_field(key)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default()
    }
}
