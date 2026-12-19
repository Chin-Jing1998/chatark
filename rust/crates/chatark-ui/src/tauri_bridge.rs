//! Tauri 2 全局 IPC 桥接（纯 wasm-bindgen，零 npm / 零手写 JS 胶水）。
//! 作者：Chin_Jing1998；修订日期：2026-12-19（北京时间）。

use chatark_shared::{
    ConfirmOptions, ConversationDetail, ConversationSummary, HookStatus, HookTarget, ImportResult,
    ListQuery, ListResult, MigrationOutcome, NativeFilePreview, OpResult, OrgMetaPatch,
    ReexportResult, RelocateResult, RescanSummary, SearchHit, ThemeMode, UnexportedSession,
};
use js_sys::{Function, Object, Promise, Reflect};
use serde::{de::DeserializeOwned, Serialize};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;

fn get_tauri_obj() -> Result<JsValue, String> {
    let win = web_sys::window().ok_or_else(|| "缺少 window 对象".to_string())?;
    let tauri =
        Reflect::get(&win, &JsValue::from_str("__TAURI__")).map_err(|e| format!("{e:?}"))?;
    if tauri.is_undefined() || tauri.is_null() {
        return Err("未检测到 Tauri 运行时（__TAURI__ 未注入）".into());
    }
    Ok(tauri)
}

pub fn to_js_object<T: Serialize + ?Sized>(val: &T) -> Result<JsValue, String> {
    val.serialize(&serde_wasm_bindgen::Serializer::new().serialize_maps_as_objects(true))
        .map_err(|e| e.to_string())
}

pub async fn invoke<A: Serialize, R: DeserializeOwned>(cmd: &str, args: &A) -> Result<R, String> {
    let tauri = get_tauri_obj()?;
    let core = Reflect::get(&tauri, &JsValue::from_str("core")).map_err(|e| format!("{e:?}"))?;
    let invoke_fn = Reflect::get(&core, &JsValue::from_str("invoke"))
        .map_err(|e| format!("{e:?}"))?
        .dyn_into::<Function>()
        .map_err(|_| "__TAURI__.core.invoke 不是函数".to_string())?;

    let js_args = to_js_object(args)?;
    let promise_val = invoke_fn
        .call2(&core, &JsValue::from_str(cmd), &js_args)
        .map_err(|e| format!("{e:?}"))?;
    let promise: Promise = promise_val
        .dyn_into()
        .map_err(|_| "invoke 未返回 Promise".to_string())?;
    let res = JsFuture::from(promise)
        .await
        .map_err(|e| format!("{e:?}"))?;
    serde_wasm_bindgen::from_value(res).map_err(|e| e.to_string())
}

pub async fn invoke_no_args<R: DeserializeOwned>(cmd: &str) -> Result<R, String> {
    let empty = Object::new();
    let tauri = get_tauri_obj()?;
    let core = Reflect::get(&tauri, &JsValue::from_str("core")).map_err(|e| format!("{e:?}"))?;
    let invoke_fn = Reflect::get(&core, &JsValue::from_str("invoke"))
        .map_err(|e| format!("{e:?}"))?
        .dyn_into::<Function>()
        .map_err(|_| "__TAURI__.core.invoke 不是函数".to_string())?;
    let promise_val = invoke_fn
        .call2(&core, &JsValue::from_str(cmd), &empty)
        .map_err(|e| format!("{e:?}"))?;
    let promise: Promise = promise_val
        .dyn_into()
        .map_err(|_| "invoke 未返回 Promise".to_string())?;
    let res = JsFuture::from(promise)
        .await
        .map_err(|e| format!("{e:?}"))?;
    serde_wasm_bindgen::from_value(res).map_err(|e| e.to_string())
}

/// 订阅 Tauri 后端事件（应用级常驻监听）。
pub fn listen_event<F>(event_name: &'static str, mut handler: F)
where
    F: FnMut(JsValue) + 'static,
{
    wasm_bindgen_futures::spawn_local(async move {
        let Ok(tauri) = get_tauri_obj() else {
            return;
        };
        let Ok(ev_mod) = Reflect::get(&tauri, &JsValue::from_str("event")) else {
            return;
        };
        let Ok(listen_fn) = Reflect::get(&ev_mod, &JsValue::from_str("listen"))
            .and_then(|v| v.dyn_into::<Function>())
        else {
            return;
        };
        let closure = Closure::<dyn FnMut(JsValue)>::new(move |ev: JsValue| {
            let payload =
                Reflect::get(&ev, &JsValue::from_str("payload")).unwrap_or(JsValue::UNDEFINED);
            handler(payload);
        });
        let _ = listen_fn.call2(
            &ev_mod,
            &JsValue::from_str(event_name),
            closure.as_ref().unchecked_ref(),
        );
        closure.forget();
    });
}

pub async fn get_platform() -> String {
    invoke_no_args::<String>("get_platform")
        .await
        .unwrap_or_else(|_| "darwin".into())
}

pub async fn set_theme_source(mode: ThemeMode) -> Result<bool, String> {
    #[derive(Serialize)]
    struct Args {
        mode: ThemeMode,
    }
    invoke("theme_set", &Args { mode }).await
}

pub async fn conv_list(query: Option<ListQuery>) -> Result<ListResult, String> {
    #[derive(Serialize)]
    struct Args {
        query: Option<ListQuery>,
    }
    invoke("conv_list", &Args { query }).await
}

pub async fn conv_get_detail(id: String) -> Result<OpResult<ConversationDetail>, String> {
    #[derive(Serialize)]
    struct Args {
        id: String,
    }
    invoke("conv_get_detail", &Args { id }).await
}

pub async fn file_read_preview(abs_path: String) -> Result<NativeFilePreview, String> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Args {
        abs_path: String,
    }
    invoke("file_read_preview", &Args { abs_path }).await
}

pub async fn conv_rescan() -> Result<RescanSummary, String> {
    invoke_no_args("conv_rescan").await
}

pub async fn conv_move(
    id: String,
    to_category: String,
) -> Result<OpResult<ConversationSummary>, String> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Args {
        id: String,
        to_category: String,
    }
    invoke("conv_move", &Args { id, to_category }).await
}

pub async fn conv_trash(id: String) -> Result<OpResult<()>, String> {
    #[derive(Serialize)]
    struct Args {
        id: String,
    }
    invoke("conv_trash", &Args { id }).await
}

pub async fn conv_rename(
    id: String,
    new_title: String,
) -> Result<OpResult<ConversationSummary>, String> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Args {
        id: String,
        new_title: String,
    }
    invoke("conv_rename", &Args { id, new_title }).await
}

pub async fn conv_set_org(
    id: String,
    partial: OrgMetaPatch,
) -> Result<OpResult<ConversationSummary>, String> {
    #[derive(Serialize)]
    struct Args {
        id: String,
        partial: OrgMetaPatch,
    }
    invoke("conv_set_org", &Args { id, partial }).await
}

pub async fn conv_reveal(id: String) -> Result<OpResult<()>, String> {
    #[derive(Serialize)]
    struct Args {
        id: String,
    }
    invoke("conv_reveal", &Args { id }).await
}

pub async fn conv_open_external(id: String) -> Result<OpResult<()>, String> {
    #[derive(Serialize)]
    struct Args {
        id: String,
    }
    invoke("conv_open_external", &Args { id }).await
}

pub async fn conv_relocate_uncategorized() -> Result<OpResult<RelocateResult>, String> {
    invoke_no_args("conv_relocate_uncategorized").await
}

pub async fn file_reveal(abs_path: String) -> Result<(), String> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Args {
        abs_path: String,
    }
    invoke("file_reveal", &Args { abs_path }).await
}

pub async fn search_query(q: String, limit: Option<usize>) -> Result<Vec<SearchHit>, String> {
    #[derive(Serialize)]
    struct Args {
        q: String,
        limit: Option<usize>,
    }
    invoke("search_query", &Args { q, limit }).await
}

pub async fn library_get_root() -> Result<String, String> {
    invoke_no_args("library_get_root").await
}

pub async fn library_pick_root() -> Result<Option<String>, String> {
    invoke_no_args("library_pick_root").await
}

pub async fn library_set_root(new_root: String) -> Result<OpResult<MigrationOutcome>, String> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Args {
        new_root: String,
    }
    invoke("library_set_root", &Args { new_root }).await
}

pub async fn backfill_scan_raw() -> Result<Vec<UnexportedSession>, String> {
    invoke_no_args("backfill_scan_raw").await
}

pub async fn backfill_reexport(session_ids: Vec<String>) -> Result<ReexportResult, String> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Args {
        session_ids: Vec<String>,
    }
    invoke("backfill_reexport", &Args { session_ids }).await
}

pub async fn backfill_pick_import() -> Result<Vec<String>, String> {
    invoke_no_args("backfill_pick_import").await
}

pub async fn backfill_import(dirs: Vec<String>) -> Result<Vec<OpResult<ImportResult>>, String> {
    #[derive(Serialize)]
    struct Args {
        dirs: Vec<String>,
    }
    invoke("backfill_import", &Args { dirs }).await
}

pub async fn hook_status() -> Result<HookStatus, String> {
    invoke_no_args("hook_status").await
}

pub async fn hook_install(
    target: HookTarget,
    replace_python: bool,
) -> Result<OpResult<HookStatus>, String> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Args {
        target: HookTarget,
        replace_python: bool,
    }
    invoke(
        "hook_install",
        &Args {
            target,
            replace_python,
        },
    )
    .await
}

pub async fn hook_uninstall(target: HookTarget) -> Result<OpResult<HookStatus>, String> {
    #[derive(Serialize)]
    struct Args {
        target: HookTarget,
    }
    invoke("hook_uninstall", &Args { target }).await
}

pub async fn ui_confirm(opts: ConfirmOptions) -> Result<bool, String> {
    #[derive(Serialize)]
    struct Args {
        opts: ConfirmOptions,
    }
    invoke("ui_confirm", &Args { opts }).await
}
