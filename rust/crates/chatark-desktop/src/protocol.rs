//! convo:// 自定义异步协议接入 Tauri 2。

use crate::state::AppState;
use chatark_core::protocol::handler::handle_convo_request;
use http::Response;
use tauri::{Manager, UriSchemeContext, UriSchemeResponder, Wry};

pub fn handle_convo_protocol(
    ctx: UriSchemeContext<'_, Wry>,
    request: http::Request<Vec<u8>>,
    responder: UriSchemeResponder,
) {
    let app = ctx.app_handle().clone();
    let uri = request.uri().clone();

    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        let resp = handle_convo_request(&uri, &state.library, &state.theme).await;
        let mut builder = Response::builder()
            .status(resp.status)
            .header("Content-Type", resp.content_type)
            .header("Access-Control-Allow-Origin", "*");
        if let Some(csp) = resp.csp {
            builder = builder.header("Content-Security-Policy", csp);
        }
        let http_resp = builder
            .body(resp.body)
            .unwrap_or_else(|_| Response::new(Vec::new()));
        responder.respond(http_resp);
    });
}
