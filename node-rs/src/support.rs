//! Bounded local operations and wire primitives shared by the service processes.
use crate::state_io::{Result, bad};
use axum::{
    Json,
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use ring::rand::{SecureRandom, SystemRandom};
use serde_json::Value;
use std::{fmt::Write, path::Path};
use subtle::ConstantTimeEq;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

pub fn valid_id(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}
pub fn hex(data: &[u8]) -> String {
    let mut s = String::with_capacity(2 * data.len());
    for b in data {
        write!(s, "{b:02x}").unwrap()
    }
    s
}
pub fn sha(data: &[u8]) -> String {
    hex(ring::digest::digest(&ring::digest::SHA256, data).as_ref())
}
pub fn unhex<const N: usize>(s: &str) -> Result<[u8; N]> {
    if s.len() != N * 2 || !s.is_ascii() {
        return Err(bad("invalid hex length"));
    }
    let mut data = [0; N];
    for (i, b) in data.iter_mut().enumerate() {
        *b = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).map_err(|_| bad("invalid hex"))?;
    }
    Ok(data)
}
pub fn random<const N: usize>() -> Result<[u8; N]> {
    let mut data = [0; N];
    SystemRandom::new()
        .fill(&mut data)
        .map_err(|_| bad("randomness unavailable"))?;
    Ok(data)
}
pub fn nonce() -> Result<String> {
    Ok(hex(&random::<16>()?))
}
pub fn token(path: &Path) -> Result<String> {
    let token = std::fs::read_to_string(path)?.trim().to_owned();
    unhex::<32>(&token)?;
    Ok(token)
}
pub fn single<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    let mut all = headers.get_all(name).iter();
    let first = all.next()?.to_str().ok()?;
    all.next().is_none().then_some(first)
}
pub fn authorized(headers: &HeaderMap, token: &str) -> bool {
    !token.is_empty()
        && single(headers, "authorization")
            .and_then(|s| s.strip_prefix("Bearer "))
            .is_some_and(|s| s.as_bytes().ct_eq(token.as_bytes()).into())
}
pub fn respond(code: u16, v: Value) -> Response {
    (
        StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
        [(header::CACHE_CONTROL, "no-store")],
        Json(v),
    )
        .into_response()
}
pub fn stamp() -> String {
    OffsetDateTime::now_utc().format(&Rfc3339).unwrap()
}
pub fn millis() -> i64 {
    (OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000) as i64
}
pub fn date(v: &Value) -> Option<OffsetDateTime> {
    OffsetDateTime::parse(v.as_str()?, &Rfc3339).ok()
}
pub fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
pub fn pick(v: &Value, keys: &[&str]) -> Value {
    Value::Object(
        keys.iter()
            .filter_map(|k| v.get(k).map(|x| ((*k).to_owned(), x.clone())))
            .collect(),
    )
}
