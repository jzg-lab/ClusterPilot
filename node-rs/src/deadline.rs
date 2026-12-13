//! Absolute UTC cutoffs survive reconnects. Never turn a late arrival into a fresh timeout.
use super::single;
use axum::http::{HeaderMap, StatusCode};

pub const HEADER: &str = "x-clusterpilot-deadline-ms";
pub type Failure = (StatusCode, &'static str);

pub fn parse(headers: &HeaderMap, now_ms: i64) -> Result<i64, Failure> {
    let value = single(headers, HEADER)
        .filter(|text| text.len() == 13 && text.bytes().all(|n| n.is_ascii_digit()))
        .and_then(|text| text.parse::<i64>().ok())
        .ok_or((StatusCode::BAD_REQUEST, "invalid_deadline"))?;
    if value > now_ms.saturating_add(120_000) {
        return Err((StatusCode::BAD_REQUEST, "invalid_deadline"));
    }
    Ok(value)
}

pub fn read(headers: &HeaderMap, now_ms: i64, required: bool) -> Result<(), Failure> {
    if !required && !headers.contains_key(HEADER) {
        return Ok(()); // existing unversioned read clients
    }
    if parse(headers, now_ms)? <= now_ms {
        return Err((StatusCode::REQUEST_TIMEOUT, "request_expired"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn boundaries_and_ambiguity() {
        let t = 1_800_000_000_000;
        let mut h = HeaderMap::new();
        assert!(read(&h, t, false).is_ok());
        assert!(read(&h, t, true).is_err());
        for s in [
            "",
            "-100000000000",
            "001a",
            "1800000120001",
            "+800000000000",
        ] {
            h.insert(HEADER, s.parse().unwrap());
            assert_eq!(read(&h, t, false).unwrap_err().1, "invalid_deadline");
        }
        h.insert(HEADER, "1800000000000".parse().unwrap());
        assert_eq!(read(&h, t, true).unwrap_err().1, "request_expired");
        assert!(read(&h, t - 1, true).is_ok());
        h.append(HEADER, "1800000001000".parse().unwrap());
        assert_eq!(read(&h, t - 1, false).unwrap_err().1, "invalid_deadline");
    }
}
