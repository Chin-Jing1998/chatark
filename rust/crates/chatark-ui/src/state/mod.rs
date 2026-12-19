//! 全局响应式状态管理（六套界面方案、12 套明暗主题、三端会话筛选与非 HTML 原生详情加载）。
//! 作者：Chin_Jing1998；修订日期：2026-12-19（北京时间）。

use crate::tauri_bridge;
use chatark_shared::{
    palette_to_chrome_vars, preset_conversation_tokens, BackfillProgress, ConversationDetail,
    ConversationSummary, MigrationProgress, NativeFilePreview, OpResult, OrgMetaPatch,
    SourceClient, ThemeChangedPayload, ThemeMode, UiScheme,
};
use leptos::prelude::*;
use std::collections::BTreeMap;
use wasm_bindgen::JsCast;

pub const MAX_RECENT: usize = 20;

/// 原生非 HTML 阅读模式切换（各方案内随时秒切）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ReaderViewMode {
    #[default]
    Structured,
    Markdown,
    Jsonl,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToastItem {
    pub id: u64,
    pub message: String,
    pub is_error: bool,
    pub action_label: Option<String>,
    pub action_section: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ContextMenuState {
    pub x: i32,
    pub y: i32,
    pub conv: ConversationSummary,
}

#[derive(Clone, Copy)]
pub struct AppStore {
    pub platform: RwSignal<String>,
    pub library_root: RwSignal<String>,
    pub summaries: RwSignal<Vec<ConversationSummary>>,
    pub by_category: RwSignal<BTreeMap<String, usize>>,
    pub by_source: RwSignal<BTreeMap<String, usize>>,
    pub recent_ids: RwSignal<Vec<String>>,

    // 筛选与当前激活会话（零 iframe 原生详情）
    pub source_filter: RwSignal<Option<SourceClient>>,
    pub category_filter: RwSignal<Option<String>>,
    pub only_starred: RwSignal<bool>,
    pub filter_query: RwSignal<String>,
    pub active_id: RwSignal<Option<String>>,
    pub active_detail: RwSignal<Option<ConversationDetail>>,
    pub detail_loading: RwSignal<bool>,
    pub detail_error: RwSignal<Option<String>>,
    pub detail_req_seq: RwSignal<u64>,
    pub view_mode: RwSignal<ReaderViewMode>,

    // 原生文件预览弹层（零 iframe）
    pub file_preview: RwSignal<Option<NativeFilePreview>>,
    pub file_preview_loading: RwSignal<bool>,

    // 外壳 UI 与弹层状态
    pub drawer_open: RwSignal<bool>,
    pub command_open: RwSignal<bool>,
    pub settings_open: RwSignal<bool>,
    pub settings_section: RwSignal<String>,
    pub about_open: RwSignal<bool>,
    pub rename_target: RwSignal<Option<ConversationSummary>>,
    pub ctx_menu: RwSignal<Option<ContextMenuState>>,
    pub toasts: RwSignal<Vec<ToastItem>>,
    pub toast_seq: RwSignal<u64>,
    pub migration_progress: RwSignal<Option<MigrationProgress>>,
    pub backfill_progress: RwSignal<Option<BackfillProgress>>,

    // 六套方案与明暗外观状态（01 编年刊印默认）
    pub theme_mode: RwSignal<ThemeMode>,
    pub is_dark: RwSignal<bool>,
    pub scheme: RwSignal<UiScheme>,
}

fn storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok()?
}

pub fn ls_get(key: &str) -> Option<String> {
    storage()?.get_item(key).ok()?
}

pub fn ls_set(key: &str, val: &str) {
    if let Some(s) = storage() {
        let _ = s.set_item(key, val);
    }
}

fn system_prefers_dark() -> bool {
    web_sys::window()
        .and_then(|w| w.match_media("(prefers-color-scheme: dark)").ok().flatten())
        .map(|mql| mql.matches())
        .unwrap_or(false)
}

impl AppStore {
    pub fn new() -> Self {
        let recent_ids: Vec<String> = ls_get("chatark-recent")
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();

        let mode = ls_get("platform-theme")
            .map(|s| ThemeMode::parse(&s))
            .unwrap_or(ThemeMode::System);

        // 旧版 classic/m3e/archive/glass 统一规范化回退为默认 01 编年刊印
        let scheme = UiScheme::normalize(ls_get("chatark-ui-scheme-v2").as_deref());
        let init_dark = match mode {
            ThemeMode::Dark => true,
            ThemeMode::Light => false,
            ThemeMode::System => system_prefers_dark(),
        };

        Self {
            platform: RwSignal::new("darwin".into()),
            library_root: RwSignal::new(String::new()),
            summaries: RwSignal::new(Vec::new()),
            by_category: RwSignal::new(BTreeMap::new()),
            by_source: RwSignal::new(BTreeMap::new()),
            recent_ids: RwSignal::new(recent_ids),

            source_filter: RwSignal::new(None),
            category_filter: RwSignal::new(None),
            only_starred: RwSignal::new(false),
            filter_query: RwSignal::new(String::new()),
            active_id: RwSignal::new(None),
            active_detail: RwSignal::new(None),
            detail_loading: RwSignal::new(false),
            detail_error: RwSignal::new(None),
            detail_req_seq: RwSignal::new(0),
            view_mode: RwSignal::new(ReaderViewMode::Structured),

            file_preview: RwSignal::new(None),
            file_preview_loading: RwSignal::new(false),

            drawer_open: RwSignal::new(false),
            command_open: RwSignal::new(false),
            settings_open: RwSignal::new(false),
            settings_section: RwSignal::new("appearance".into()),
            about_open: RwSignal::new(false),
            rename_target: RwSignal::new(None),
            ctx_menu: RwSignal::new(None),
            toasts: RwSignal::new(Vec::new()),
            toast_seq: RwSignal::new(1),
            migration_progress: RwSignal::new(None),
            backfill_progress: RwSignal::new(None),

            theme_mode: RwSignal::new(mode),
            is_dark: RwSignal::new(init_dark),
            scheme: RwSignal::new(scheme),
        }
    }

    pub fn filtered_summaries(&self) -> Vec<ConversationSummary> {
        let src = self.source_filter.get();
        let cat = self.category_filter.get();
        let starred = self.only_starred.get();
        let q = self.filter_query.get().trim().to_lowercase();

        let mut list: Vec<ConversationSummary> = self
            .summaries
            .get()
            .into_iter()
            .filter(|c| src.is_none_or(|s| c.source == s))
            .filter(|c| cat.as_deref().is_none_or(|ct| c.category == ct))
            .filter(|c| !starred || c.org.favorite || c.org.pinned)
            .filter(|c| {
                if q.is_empty() {
                    true
                } else {
                    c.title.to_lowercase().contains(&q)
                        || c.category.to_lowercase().contains(&q)
                        || c.model.to_lowercase().contains(&q)
                        || c.cwd.to_lowercase().contains(&q)
                        || c.source.label().to_lowercase().contains(&q)
                }
            })
            .collect();

        // 置顶项优先，其余按开始时间倒序
        list.sort_by(|a, b| {
            b.org
                .pinned
                .cmp(&a.org.pinned)
                .then_with(|| b.started_at.cmp(&a.started_at))
        });
        list
    }

    pub fn push_toast(
        &self,
        message: impl Into<String>,
        is_error: bool,
        action: Option<(&str, &str)>,
        ttl_ms: i32,
    ) {
        let id = self.toast_seq.get_untracked();
        self.toast_seq.set(id + 1);
        let item = ToastItem {
            id,
            message: message.into(),
            is_error,
            action_label: action.map(|(l, _)| l.to_string()),
            action_section: action.map(|(_, s)| s.to_string()),
        };
        self.toasts.update(|list| list.push(item));
        let toasts = self.toasts;
        if let Some(win) = web_sys::window() {
            let cb = wasm_bindgen::closure::Closure::once(move || {
                toasts.update(|list| list.retain(|t| t.id != id));
            });
            let _ = win.set_timeout_with_callback_and_timeout_and_arguments_0(
                cb.as_ref().unchecked_ref(),
                ttl_ms,
            );
            cb.forget();
        }
    }

    pub fn reload_library(&self) {
        let store = *self;
        wasm_bindgen_futures::spawn_local(async move {
            if let Ok(root) = tauri_bridge::library_get_root().await {
                store.library_root.set(root);
            }
            if let Ok(res) = tauri_bridge::conv_list(None).await {
                let first_pick = res.items.first().map(|c| (c.id.clone(), c.title.clone()));
                let active_still_exists = store
                    .active_id
                    .get_untracked()
                    .is_some_and(|aid| res.items.iter().any(|c| c.id == aid));
                store.summaries.set(res.items);
                store.by_category.set(res.by_category);
                store.by_source.set(res.by_source);

                if !active_still_exists {
                    if let Some((id, title)) = first_pick {
                        store.open_conversation(id, title);
                    } else {
                        store.active_id.set(None);
                        store.active_detail.set(None);
                    }
                }
            }
        });
    }

    pub fn open_conversation(&self, id: String, _title: String) {
        self.active_id.set(Some(id.clone()));
        self.drawer_open.set(false);
        self.detail_loading.set(true);
        self.detail_error.set(None);

        let seq = self.detail_req_seq.get_untracked() + 1;
        self.detail_req_seq.set(seq);

        self.recent_ids.update(|r| {
            r.retain(|x| x != &id);
            r.insert(0, id.clone());
            r.truncate(MAX_RECENT);
            if let Ok(json) = serde_json::to_string(r) {
                ls_set("chatark-recent", &json);
            }
        });

        let store = *self;
        wasm_bindgen_futures::spawn_local(async move {
            match tauri_bridge::conv_get_detail(id).await {
                Ok(OpResult::Ok(ok)) => {
                    if store.detail_req_seq.get_untracked() == seq {
                        store.active_detail.set(Some(ok.data));
                        store.detail_loading.set(false);
                    }
                }
                Ok(OpResult::Err(err)) => {
                    if store.detail_req_seq.get_untracked() == seq {
                        store.detail_error.set(Some(err.message));
                        store.detail_loading.set(false);
                    }
                }
                Err(e) => {
                    if store.detail_req_seq.get_untracked() == seq {
                        store.detail_error.set(Some(e));
                        store.detail_loading.set(false);
                    }
                }
            }
        });
    }

    pub fn open_file(&self, abs_path: String) {
        self.file_preview_loading.set(true);
        let store = *self;
        wasm_bindgen_futures::spawn_local(async move {
            match tauri_bridge::file_read_preview(abs_path).await {
                Ok(preview) => {
                    store.file_preview.set(Some(preview));
                }
                Err(e) => {
                    store.push_toast(format!("文件预览失败：{e}"), true, None, 3800);
                }
            }
            store.file_preview_loading.set(false);
        });
    }

    /// 将当前选中的方案（6 套之一）及其对应的明/暗色板实时写入根 DOM。
    pub fn apply_theme_to_dom(&self) {
        let dark = self.is_dark.get_untracked();
        let scheme = self.scheme.get_untracked();
        let preset = scheme.preset();
        let palette = if dark { &preset.dark } else { &preset.light };

        let chrome_vars = palette_to_chrome_vars(palette);
        let tokens = preset_conversation_tokens(preset, dark, scheme);

        if let Some(doc) = web_sys::window().and_then(|w| w.document()) {
            if let Some(el) = doc.document_element() {
                let _ = el.class_list().toggle_with_force("dark", dark);
                let _ = el.set_attribute("data-scheme", scheme.as_str());
                let _ = el.set_attribute("data-mode", if dark { "dark" } else { "light" });
                if let Ok(html_el) = el.dyn_into::<web_sys::HtmlElement>() {
                    let style = html_el.style();
                    for (k, v) in &chrome_vars {
                        let _ = style.set_property(k, v);
                    }
                    for (k, v) in &tokens {
                        let _ = style.set_property(k, v);
                    }
                    let brand = if dark {
                        preset.brand.dark
                    } else {
                        preset.brand.light
                    };
                    let _ = style.set_property("--brand", brand);
                    let _ = style.set_property("--ring", brand);
                }
            }
        }
    }

    pub fn set_theme_mode(&self, mode: ThemeMode) {
        self.theme_mode.set(mode);
        ls_set("platform-theme", mode.as_str());
        // 同步乐观更新本地 is_dark，避免等待 IPC 导致一帧延迟
        let optimistic = match mode {
            ThemeMode::Light => false,
            ThemeMode::Dark => true,
            ThemeMode::System => system_prefers_dark(),
        };
        self.is_dark.set(optimistic);
        self.apply_theme_to_dom();

        let store = *self;
        wasm_bindgen_futures::spawn_local(async move {
            if let Ok(dark) = tauri_bridge::set_theme_source(mode).await {
                store.is_dark.set(dark);
                store.apply_theme_to_dom();
            }
        });
    }

    pub fn set_scheme(&self, scheme: UiScheme) {
        self.scheme.set(scheme);
        ls_set("chatark-ui-scheme-v2", scheme.as_str());
        self.drawer_open.set(false);
        self.apply_theme_to_dom();
    }

    pub fn update_summary_in_place(&self, old_id: &str, updated: ConversationSummary) {
        let new_id = updated.id.clone();
        let new_org = updated.org.clone();
        let new_title = updated.title.clone();
        let new_cat = updated.category.clone();

        self.summaries.update(|list| {
            if let Some(pos) = list.iter().position(|c| c.id == old_id) {
                list[pos] = updated;
            }
        });

        let list = self.summaries.get_untracked();
        let mut counts = BTreeMap::new();
        for c in &list {
            *counts.entry(c.category.clone()).or_insert(0) += 1;
        }
        self.by_category.set(counts);

        if self.active_id.get_untracked().as_deref() == Some(old_id) {
            self.active_id.set(Some(new_id.clone()));
            self.active_detail.update(|d| {
                if let Some(ref mut det) = d {
                    det.id = new_id;
                    det.title = new_title;
                    det.category = new_cat;
                    det.org = new_org;
                }
            });
        }
    }

    pub fn toggle_org_flag(&self, conv: &ConversationSummary, field: &'static str) {
        let patch = match field {
            "pinned" => OrgMetaPatch {
                pinned: Some(!conv.org.pinned),
                ..Default::default()
            },
            "favorite" => OrgMetaPatch {
                favorite: Some(!conv.org.favorite),
                ..Default::default()
            },
            "archived" => OrgMetaPatch {
                archived: Some(!conv.org.archived),
                ..Default::default()
            },
            _ => return,
        };
        let id = conv.id.clone();
        let store = *self;
        wasm_bindgen_futures::spawn_local(async move {
            match tauri_bridge::conv_set_org(id.clone(), patch).await {
                Ok(OpResult::Ok(ok)) => store.update_summary_in_place(&id, ok.data),
                Ok(OpResult::Err(err)) => store.push_toast(err.message, true, None, 4000),
                Err(e) => store.push_toast(e, true, None, 4000),
            }
        });
    }

    pub fn bootstrap(&self) {
        let store = *self;

        tauri_bridge::listen_event("evt:library", move |_| {
            store.reload_library();
        });
        tauri_bridge::listen_event("evt:open-command", move |_| {
            store.command_open.update(|v| *v = !*v);
        });
        tauri_bridge::listen_event("theme:changed", move |payload| {
            if let Ok(p) = serde_wasm_bindgen::from_value::<ThemeChangedPayload>(payload) {
                store.theme_mode.set(p.source);
                store.is_dark.set(p.dark);
                store.apply_theme_to_dom();
            }
        });
        tauri_bridge::listen_event("evt:migration", move |payload| {
            if let Ok(p) = serde_wasm_bindgen::from_value::<MigrationProgress>(payload) {
                store.migration_progress.set(Some(p));
            }
        });
        tauri_bridge::listen_event("evt:backfill", move |payload| {
            if let Ok(p) = serde_wasm_bindgen::from_value::<BackfillProgress>(payload) {
                store.backfill_progress.set(Some(p));
            }
        });

        // 立刻应用本地色板确保首帧零闪烁
        store.apply_theme_to_dom();

        wasm_bindgen_futures::spawn_local(async move {
            let plat = tauri_bridge::get_platform().await;
            store.platform.set(plat.clone());
            if plat == "darwin" {
                if let Some(el) = web_sys::window()
                    .and_then(|w| w.document())
                    .and_then(|d| d.document_element())
                {
                    let _ = el.class_list().add_1("is-mac");
                }
            }
            if let Ok(dark) = tauri_bridge::set_theme_source(store.theme_mode.get_untracked()).await
            {
                store.is_dark.set(dark);
                store.apply_theme_to_dom();
            }
            store.reload_library();

            if let Ok(st) = tauri_bridge::hook_status().await {
                if st.needs_update {
                    store.push_toast(
                        "检测到旧版自动导出钩子，建议在设置中更新为当前版本。",
                        false,
                        Some(("前往更新", "auto-export")),
                        12_000,
                    );
                }
            }
        });
    }
}
