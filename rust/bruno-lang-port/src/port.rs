//! Hands each function to the `bruno-lang` crate, so that rust-anything can call it from Node.js.

#![forbid(unsafe_code)]

use serde_json::Value;

pub fn parse_request_file(text: String) -> Result<Value, String> {
    bruno_lang::bru_to_json(&text)
}
pub fn parse_collection_file(text: String) -> Result<Value, String> {
    bruno_lang::collection_bru_to_json(&text)
}
pub fn parse_environment_file(text: String) -> Result<Value, String> {
    bruno_lang::bru_to_env_json(&text)
}
pub fn parse_dot_env_file(text: String) -> Result<Value, String> {
    Ok(Value::Object(bruno_lang::dotenv_to_json(&text)))
}
pub fn write_request_file(json: Value) -> Result<String, String> {
    Ok(bruno_lang::json_to_bru(&json))
}
pub fn write_collection_file(json: Value) -> Result<String, String> {
    Ok(bruno_lang::json_to_collection_bru(&json))
}
pub fn write_environment_file(json: Value) -> Result<String, String> {
    Ok(bruno_lang::env_json_to_bru(&json))
}
