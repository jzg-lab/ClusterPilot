//! Only the resource pilot adds a grant and execution routes to Studio.
use super::*;
use axum::http::StatusCode;
use ontobraid_studio::server::{dispatch, listen as serve, reply};
use std::sync::Mutex;

pub async fn listen(
    k: Kernel,
    directory: String,
    port: u16,
    page: pilot::page::Page,
) -> Result<(), Box<dyn std::error::Error>> {
    let graph = Mutex::new(k);
    serve(root(), port, move |input| {
        let mut k = graph.lock().map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
        let until = page.authorize().map_err(|_| StatusCode::FORBIDDEN)?.until;
        if (input == "workspace" || input.get("pilot").is_some())
            && matches!(k.stamp(&ctx("editor", "focus", now())), Err(Fault::Stale))
        {
            *k = open_workspace(&directory).map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
        }
        let result = if let Some(question) = input.get("assistant") {
            drop(k);
            page.ask(question.clone())
        } else if let Some(action) = input.get("pilot") {
            page.handle(&mut k, action.clone())
        } else if input == "workspace" {
            dispatch(&mut k, &Value::Null, input).and_then(|mut v| {
                v["pilot"] = json!(true);
                v["until"] = json!(until);
                page.workspace_status(&mut v)?;
                Ok(v)
            })
        } else {
            dispatch(&mut k, &Value::Null, input)
        };
        if now() >= until {
            return Err(StatusCode::FORBIDDEN);
        }
        Ok(reply(result))
    })
    .await
}
