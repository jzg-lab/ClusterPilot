//! Receive a public signed roster on the existing management channel.
//! Only the local device store commits versions. A receipt identifies the
//! exact bytes acknowledged, never a declaration of peer reachability.
use super::{Service, deadline, single, valid_hex, windows};
use axum::{
    Json,
    body::Bytes,
    extract::State,
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use ring::digest::{SHA256, digest};
use serde_json::{Value, json};
use std::sync::Arc;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

impl Service {
    fn accept_roster(&self, headers: &HeaderMap, body: &[u8]) -> (StatusCode, Value) {
        let id = single(headers, "x-request-id")
            .filter(|x| valid_hex(x, 32))
            .unwrap_or_default();
        let now = OffsetDateTime::now_utc();
        let mut event = json!({"request_id":id,"at":now.format(&Rfc3339).expect("UTC"),
             "node":self.node,"action":"device_roster","version":self.version});
        let result = (|| {
            let c = self
                .identify(headers)
                .ok_or((StatusCode::UNAUTHORIZED, "unauthenticated"))?;
            event["source"] = json!(c.source);
            event["agent"] = json!(c.agent);
            if !windows::controller(c) || c.expires_unix.is_some_and(|t| t <= now.unix_timestamp())
            {
                return Err((StatusCode::FORBIDDEN, "forbidden"));
            }
            if id.is_empty() || single(headers, "content-type") != Some("application/json") {
                return Err((StatusCode::BAD_REQUEST, "invalid_request"));
            }
            deadline::read(
                headers,
                (now.unix_timestamp_nanos() / 1_000_000) as i64,
                true,
            )?;
            let store = self
                .roster
                .as_ref()
                .ok_or((StatusCode::FORBIDDEN, "forbidden"))?;
            let (version, expires) = store
                .receive(&self.node, body)
                .map_err(|_| (StatusCode::CONFLICT, "roster_unconfirmed"))?;
            let hash: String = digest(&SHA256, body)
                .as_ref()
                .iter()
                .map(|x| format!("{x:02x}"))
                .collect();
            let receipt =
                json!({"node":self.node,"version":version,"expires_unix":expires,"sha256":hash});
            event["roster"] = receipt.clone();
            Ok(receipt)
        })();
        let (code, response) = match result {
            Ok(receipt) => {
                event["result"] = json!("ok");
                (StatusCode::OK, json!({"request_id":id,"roster":receipt}))
            }
            Err((code, e)) => {
                event["result"] = json!(e);
                (code, json!({"request_id":id,"error":e}))
            }
        };
        if self.record(event).is_err() {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                json!({"request_id":id,"error":"audit_unavailable"}),
            );
        }
        (code, response)
    }
}

pub async fn receive(State(s): State<Arc<Service>>, h: HeaderMap, body: Bytes) -> Response {
    let (code, r) = tokio::task::spawn_blocking(move || s.accept_roster(&h, &body))
        .await
        .unwrap_or_else(|_| {
            (
                StatusCode::SERVICE_UNAVAILABLE,
                json!({"error":"unavailable"}),
            )
        });
    (code, [(header::CACHE_CONTROL, "no-store")], Json(r)).into_response()
}
