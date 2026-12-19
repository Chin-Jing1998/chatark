//! convo:// 协议统一请求处理器（同时兼容 Unix 主机路由与 Windows 路径前缀路由）。

use crate::fs::sensitive_roots::{is_within, is_within_canonical};
use crate::library::LibraryService;
use crate::protocol::file_view::{is_previewable, render_file_response, ProtocolResponse};
use crate::protocol::theme_state::ThemeState;
use crate::protocol::transform::transform_conversation_html;
use chatark_shared::{FILE_HTML, FILE_VIEW_HOST};
use percent_encoding::percent_decode_str;
use std::path::Path;

fn content_type_for_ext(ext: &str) -> &'static str {
    match ext {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "md" => "text/markdown; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        _ => "application/octet-stream",
    }
}

enum ParsedRoute {
    OpenFile(String),
    Conversation { host: String, rel_path: String },
}

fn parse_convo_uri(uri: &http::Uri) -> Result<ParsedRoute, &'static str> {
    let host = uri.host().unwrap_or("");
    let raw_path = uri.path().trim_start_matches('/');

    // 1. 直接主机形态：convo://open-file/<encodedPath>
    if host == FILE_VIEW_HOST {
        let decoded = percent_decode_str(raw_path)
            .decode_utf8()
            .map_err(|_| "bad path")?
            .into_owned();
        return Ok(ParsedRoute::OpenFile(decoded));
    }

    // 2. Windows WebView2 / 固定 localhost 路径前缀形态：
    //    http://convo.localhost/open-file/<encodedPath>
    //    http://convo.localhost/c/<host>/<encodedFile>
    if host == "convo.localhost" || host == "localhost" || host.is_empty() {
        if let Some(rest) = raw_path.strip_prefix(&format!("{FILE_VIEW_HOST}/")) {
            let decoded = percent_decode_str(rest)
                .decode_utf8()
                .map_err(|_| "bad path")?
                .into_owned();
            return Ok(ParsedRoute::OpenFile(decoded));
        }
        if let Some(rest) = raw_path.strip_prefix("c/") {
            let (h, file_seg) = rest.split_once('/').unwrap_or((rest, ""));
            let rel = if file_seg.is_empty() {
                FILE_HTML.to_string()
            } else {
                percent_decode_str(file_seg)
                    .decode_utf8()
                    .map_err(|_| "bad path")?
                    .trim_start_matches('/')
                    .to_string()
            };
            return Ok(ParsedRoute::Conversation {
                host: h.to_string(),
                rel_path: if rel.is_empty() {
                    FILE_HTML.to_string()
                } else {
                    rel
                },
            });
        }
    }

    // 3. 标准 macOS/Linux 对话主机形态：convo://<16hex>/<encodedFile>
    let rel = if raw_path.is_empty() {
        FILE_HTML.to_string()
    } else {
        percent_decode_str(raw_path)
            .decode_utf8()
            .map_err(|_| "bad path")?
            .trim_start_matches('/')
            .to_string()
    };
    Ok(ParsedRoute::Conversation {
        host: host.to_string(),
        rel_path: if rel.is_empty() {
            FILE_HTML.to_string()
        } else {
            rel
        },
    })
}

/// 处理 convo:// 请求。
pub async fn handle_convo_request(
    uri: &http::Uri,
    library: &LibraryService,
    theme_state: &ThemeState,
) -> ProtocolResponse {
    let route = match parse_convo_uri(uri) {
        Ok(r) => r,
        Err(msg) => return ProtocolResponse::text(400, msg),
    };

    match route {
        ParsedRoute::OpenFile(abs_str) => {
            if abs_str.is_empty() {
                return ProtocolResponse::text(400, "bad path");
            }
            let p = Path::new(&abs_str);
            if !p.is_absolute() {
                return ProtocolResponse::text(400, "bad path");
            }
            if !is_previewable(p) {
                return ProtocolResponse::text(403, "文件类型不支持预览");
            }
            library.ensure_loaded().await;
            let real_file = match tokio::fs::canonicalize(p).await {
                Ok(rf) => rf,
                Err(_) => return ProtocolResponse::text(404, "文件不存在"),
            };
            let allowed_roots = library.allowed_file_roots().await;
            let permitted = allowed_roots
                .iter()
                .any(|root| is_within_canonical(root, &real_file));
            if !permitted {
                return ProtocolResponse::text(403, "该文件不在历史库或对话项目目录内，已拒绝预览");
            }
            render_file_response(&real_file, theme_state).await
        }
        ParsedRoute::Conversation { host, rel_path } => {
            library.ensure_loaded().await;
            let Some(dir) = library.resolve_host(&host).await else {
                return ProtocolResponse::text(404, "未找到对话");
            };
            let target = dir.join(&rel_path);
            if !is_within(&dir, &target) {
                return ProtocolResponse::text(403, "forbidden");
            }
            let (Ok(real_dir), Ok(real_target)) = (
                tokio::fs::canonicalize(&dir).await,
                tokio::fs::canonicalize(&target).await,
            ) else {
                return ProtocolResponse::text(404, "读取失败");
            };
            if !is_within(&real_dir, &real_target) {
                return ProtocolResponse::text(403, "forbidden");
            }

            let ext = real_target
                .extension()
                .and_then(|e| e.to_str())
                .map(str::to_lowercase)
                .unwrap_or_default();
            if ext == "html" || ext == "htm" {
                match tokio::fs::read_to_string(&real_target).await {
                    Ok(raw) => {
                        let transformed = transform_conversation_html(
                            &raw,
                            theme_state.inject_theme(),
                            &theme_state.build_injected_css(),
                        );
                        ProtocolResponse::html_csp(transformed)
                    }
                    Err(_) => ProtocolResponse::text(404, "读取失败"),
                }
            } else {
                match tokio::fs::read(&real_target).await {
                    Ok(bytes) => ProtocolResponse {
                        status: 200,
                        content_type: content_type_for_ext(&ext).into(),
                        csp: None,
                        body: bytes,
                    },
                    Err(_) => ProtocolResponse::text(404, "读取失败"),
                }
            }
        }
    }
}
