//! 偏好设置弹窗（六套界面方案 × 12套明暗主题 / 外观模式 / 路径迁移 / 历史补录 / 自动导出钩子 / 关于）。
//! 作者：Chin_Jing1998；修订日期：2026-12-19（北京时间）。

use crate::components::icons::{icon_monitor, icon_moon, icon_sun, icon_x};
use crate::state::AppStore;
use crate::tauri_bridge;
use chatark_shared::{
    HookStatus, ImportStatus, MigrationPhase, OpResult, SourceClient, ThemeMode, UnexportedSession,
    UI_SCHEMES,
};
use leptos::prelude::*;
use std::collections::HashSet;

#[component]
pub fn SettingsDialog(store: AppStore) -> impl IntoView {
    let hook_state = RwSignal::new(Option::<HookStatus>::None);
    let hook_busy = RwSignal::new(false);
    let replace_python = RwSignal::new(true);

    let migrating = RwSignal::new(false);
    let raw_sessions = RwSignal::new(Vec::<UnexportedSession>::new());
    let selected_sids = RwSignal::new(HashSet::<String>::new());
    let scanning_raw = RwSignal::new(false);
    let reexporting = RwSignal::new(false);
    let importing = RwSignal::new(false);

    Effect::new(move |_| {
        if store.settings_open.get() {
            wasm_bindgen_futures::spawn_local(async move {
                if let Ok(st) = tauri_bridge::hook_status().await {
                    hook_state.set(Some(st));
                }
            });
        }
    });

    let nav_sections = [
        ("appearance", "外观与主题"),
        ("storage", "保存路径与迁移"),
        ("backfill", "历史补录与导入"),
        ("auto-export", "自动导出钩子"),
        ("about", "关于 ChatArk"),
    ];

    let start_pick_and_migrate = move |_| {
        if migrating.get_untracked() {
            return;
        }
        wasm_bindgen_futures::spawn_local(async move {
            let Ok(Some(picked)) = tauri_bridge::library_pick_root().await else {
                return;
            };
            migrating.set(true);
            store.migration_progress.set(None);
            match tauri_bridge::library_set_root(picked).await {
                Ok(OpResult::Ok(ok)) => {
                    store.reload_library();
                    store.push_toast(
                        format!("路径迁移完成，共迁移 {} 个文件", ok.data.moved_files),
                        false,
                        None,
                        4000,
                    );
                }
                Ok(OpResult::Err(err)) => store.push_toast(err.message, true, None, 5000),
                Err(e) => store.push_toast(e, true, None, 5000),
            }
            migrating.set(false);
        });
    };

    let scan_raw = move |_| {
        if scanning_raw.get_untracked() {
            return;
        }
        scanning_raw.set(true);
        wasm_bindgen_futures::spawn_local(async move {
            match tauri_bridge::backfill_scan_raw().await {
                Ok(list) => {
                    let all_ids: HashSet<String> =
                        list.iter().map(|s| s.session_id.clone()).collect();
                    let n = list.len();
                    raw_sessions.set(list);
                    selected_sids.set(all_ids);
                    store.push_toast(
                        format!("扫描完成，发现 {n} 条未导出会话"),
                        false,
                        None,
                        3000,
                    );
                }
                Err(e) => store.push_toast(e, true, None, 4000),
            }
            scanning_raw.set(false);
        });
    };

    let run_reexport = move |_| {
        if reexporting.get_untracked() {
            return;
        }
        let ids: Vec<String> = selected_sids.get_untracked().into_iter().collect();
        if ids.is_empty() {
            return;
        }
        reexporting.set(true);
        store.backfill_progress.set(None);
        wasm_bindgen_futures::spawn_local(async move {
            match tauri_bridge::backfill_reexport(ids).await {
                Ok(res) => {
                    store.reload_library();
                    store.push_toast(
                        format!(
                            "补导出完成：成功 {}，跳过 {}，失败 {}",
                            res.exported, res.skipped, res.failed
                        ),
                        res.failed > 0,
                        None,
                        4500,
                    );
                    if let Ok(list) = tauri_bridge::backfill_scan_raw().await {
                        raw_sessions.set(list);
                        selected_sids.set(HashSet::new());
                    }
                }
                Err(e) => store.push_toast(e, true, None, 4500),
            }
            reexporting.set(false);
        });
    };

    let run_import = move |_| {
        if importing.get_untracked() {
            return;
        }
        importing.set(true);
        wasm_bindgen_futures::spawn_local(async move {
            if let Ok(dirs) = tauri_bridge::backfill_pick_import().await {
                if !dirs.is_empty() {
                    match tauri_bridge::backfill_import(dirs).await {
                        Ok(results) => {
                            let mut imported = 0usize;
                            let mut skipped = 0usize;
                            let mut failed = 0usize;
                            for r in results {
                                match r {
                                    OpResult::Ok(ok) => match ok.data.status {
                                        ImportStatus::Imported => imported += 1,
                                        ImportStatus::SkippedDuplicate => skipped += 1,
                                        ImportStatus::Invalid => failed += 1,
                                    },
                                    OpResult::Err(_) => failed += 1,
                                }
                            }
                            store.reload_library();
                            store.push_toast(
                                format!(
                                    "导入完成：新增 {imported}，重复跳过 {skipped}，无效 {failed}"
                                ),
                                failed > 0,
                                None,
                                4500,
                            );
                        }
                        Err(e) => store.push_toast(e, true, None, 4500),
                    }
                }
            }
            importing.set(false);
        });
    };

    view! {
        <Show when=move || store.settings_open.get()>
            <div
                class="modal-backdrop"
                on:click=move |_| store.settings_open.set(false)
            >
                <div
                    class="modal-card settings-modal"
                    on:click=move |ev: web_sys::MouseEvent| ev.stop_propagation()
                >
                    <div class="modal-header">
                        <h2 class="modal-title">"偏好设置"</h2>
                        <button class="icon-btn" on:click=move |_| store.settings_open.set(false)>
                            {icon_x(16)}
                        </button>
                    </div>

                    <div class="settings-layout">
                        <nav class="settings-nav">
                            {nav_sections
                                .into_iter()
                                .map(|(sec_id, label)| {
                                    view! {
                                        <button
                                            class=move || {
                                                if store.settings_section.get() == sec_id {
                                                    "settings-nav-btn active"
                                                } else {
                                                    "settings-nav-btn"
                                                }
                                            }
                                            on:click=move |_| store.settings_section.set(sec_id.into())
                                        >
                                            {label}
                                        </button>
                                    }
                                })
                                .collect_view()}
                        </nav>

                        <div class="settings-content">
                            {move || match store.settings_section.get().as_str() {
                                "appearance" | "scheme" => view! {
                                    <section class="settings-section">
                                        <h3>"明暗外观"</h3>
                                        <p class="settings-desc">
                                            "支持跟随系统外观或手动切换浅色与深色。每套界面方案均独立内置明暗两套主题。"
                                        </p>
                                        <div class="theme-mode-grid">
                                            {[
                                                (ThemeMode::Light, "浅色主题"),
                                                (ThemeMode::Dark, "深色主题"),
                                                (ThemeMode::System, "跟随系统"),
                                            ]
                                            .into_iter()
                                            .map(|(m, lbl)| {
                                                let icon = match m {
                                                    ThemeMode::Light => icon_sun(14).into_any(),
                                                    ThemeMode::Dark => icon_moon(14).into_any(),
                                                    ThemeMode::System => icon_monitor(14).into_any(),
                                                };
                                                view! {
                                                    <button
                                                        class=move || {
                                                            if store.theme_mode.get() == m {
                                                                "pill-btn primary"
                                                            } else {
                                                                "pill-btn"
                                                            }
                                                        }
                                                        on:click=move |_| store.set_theme_mode(m)
                                                    >
                                                        {icon}
                                                        <span>{lbl}</span>
                                                    </button>
                                                }
                                            })
                                            .collect_view()}
                                        </div>

                                        <h3>"六套界面方案（默认 01 · 编年刊印）"</h3>
                                        <p class="settings-desc">
                                            "全部采用原生非 HTML 结构化渲染，切换后立即生效并自动适配当前明暗模式。"
                                        </p>
                                        <div class="scheme-cards-grid">
                                            {UI_SCHEMES
                                                .iter()
                                                .map(|sp| {
                                                    let sid = sp.id;
                                                    view! {
                                                        <button
                                                            class=move || {
                                                                if store.scheme.get() == sid {
                                                                    "preset-card active"
                                                                } else {
                                                                    "preset-card"
                                                                }
                                                            }
                                                            on:click=move |_| store.set_scheme(sid)
                                                        >
                                                            <div class="row-between">
                                                                <strong>{sp.name}</strong>
                                                                <span class="top-count-badge mono">{sp.code}</span>
                                                            </div>
                                                            <span class="muted" style="font-size:12px;line-height:1.5;">
                                                                {sp.desc}
                                                            </span>
                                                            <div class="scheme-swatch-pair mono">
                                                                <span class="sw-group">
                                                                    <span class="muted">"亮"</span>
                                                                    {sp.swatches_light
                                                                        .into_iter()
                                                                        .map(|c| view! { <span class="swatch" style=format!("background:{c};") /> })
                                                                        .collect_view()}
                                                                </span>
                                                                <span class="sw-group">
                                                                    <span class="muted">"暗"</span>
                                                                    {sp.swatches_dark
                                                                        .into_iter()
                                                                        .map(|c| view! { <span class="swatch" style=format!("background:{c};") /> })
                                                                        .collect_view()}
                                                                </span>
                                                            </div>
                                                        </button>
                                                    }
                                                })
                                                .collect_view()}
                                        </div>
                                    </section>
                                }
                                .into_any(),

                                "storage" => view! {
                                    <section class="settings-section">
                                        <h3>"历史库保存路径"</h3>
                                        <p class="settings-desc">
                                            "更换路径时将自动检查磁盘余量、按序复制并校验文件大小；AGY 历史从 ~/.gemini/antigravity/ 只读挂载，不受迁移影响。"
                                        </p>
                                        <div class="path-box mono">
                                            {move || store.library_root.get()}
                                        </div>
                                        <div class="row-gap">
                                            <button
                                                class="pill-btn primary"
                                                disabled=move || migrating.get()
                                                on:click=start_pick_and_migrate
                                            >
                                                {move || if migrating.get() { "迁移进行中..." } else { "选择新路径并迁移" }}
                                            </button>
                                            <button
                                                class="pill-btn"
                                                on:click=move |_| {
                                                    let root = store.library_root.get_untracked();
                                                    wasm_bindgen_futures::spawn_local(async move {
                                                        let _ = tauri_bridge::file_reveal(root).await;
                                                    });
                                                }
                                            >
                                                "在访达中打开"
                                            </button>
                                            <button
                                                class="pill-btn"
                                                on:click=move |_| {
                                                    wasm_bindgen_futures::spawn_local(async move {
                                                        match tauri_bridge::conv_relocate_uncategorized().await {
                                                            Ok(OpResult::Ok(ok)) => {
                                                                store.reload_library();
                                                                store.push_toast(
                                                                    format!("已归位 {} 条未归类对话", ok.data.moved),
                                                                    false,
                                                                    None,
                                                                    3000,
                                                                );
                                                            }
                                                            Ok(OpResult::Err(err)) => {
                                                                store.push_toast(err.message, true, None, 4000);
                                                            }
                                                            Err(e) => store.push_toast(e, true, None, 4000),
                                                        }
                                                    });
                                                }
                                            >
                                                "归位未归类对话"
                                            </button>
                                        </div>
                                        {move || {
                                            let p = store.migration_progress.get()?;
                                            let pct = if p.total_bytes > 0 {
                                                ((p.copied_bytes as f64 / p.total_bytes as f64) * 100.0)
                                                    .clamp(0.0, 100.0)
                                            } else if p.phase == MigrationPhase::Done {
                                                100.0
                                            } else {
                                                0.0
                                            };
                                            let phase_label = match p.phase {
                                                MigrationPhase::Plan => "规划文件清单",
                                                MigrationPhase::Copying => "正在复制文件",
                                                MigrationPhase::Verifying => "正在校验完整性",
                                                MigrationPhase::Switching => "正在切换库根配置",
                                                MigrationPhase::Done => "迁移完成",
                                                MigrationPhase::Error => "迁移中止",
                                            };
                                            Some(view! {
                                                <div style="margin-top:12px;">
                                                    <div class="row-between" style="font-size:12px;">
                                                        <span>{phase_label}</span>
                                                        <span class="mono">
                                                            {format!("{}/{} 文件 ({:.0}%)", p.copied_files, p.total_files, pct)}
                                                        </span>
                                                    </div>
                                                    <div class="progress-bar">
                                                        <div class="progress-fill" style=format!("width:{pct:.1}%;") />
                                                    </div>
                                                </div>
                                            })
                                        }}
                                    </section>
                                }
                                .into_any(),

                                "backfill" => view! {
                                    <section class="settings-section">
                                        <h3>"补导出历史原始会话（Claude Code & Codex）"</h3>
                                        <p class="settings-desc">
                                            "扫描本机 ~/.claude/projects 与 ~/.codex/sessions 中尚未导出的有效会话并补全归档；AGY 会话已通过只读通道实时接入。"
                                        </p>
                                        <div class="row-gap" style="margin-bottom:10px;">
                                            <button
                                                class="pill-btn primary"
                                                disabled=move || scanning_raw.get()
                                                on:click=scan_raw
                                            >
                                                {move || if scanning_raw.get() { "扫描中..." } else { "扫描未导出会话" }}
                                            </button>
                                            <button
                                                class="pill-btn"
                                                disabled=move || reexporting.get() || selected_sids.get().is_empty()
                                                on:click=run_reexport
                                            >
                                                {move || format!("补导出所选 ({})", selected_sids.get().len())}
                                            </button>
                                            <button
                                                class="pill-btn"
                                                disabled=move || importing.get()
                                                on:click=run_import
                                            >
                                                {move || if importing.get() { "导入中..." } else { "导入已有对话包目录" }}
                                            </button>
                                        </div>

                                        {move || {
                                            let bp = store.backfill_progress.get()?;
                                            let pct = if bp.total > 0 {
                                                (bp.done as f64 / bp.total as f64) * 100.0
                                            } else {
                                                0.0
                                            };
                                            Some(view! {
                                                <div style="margin-bottom:10px;">
                                                    <div class="row-between" style="font-size:12px;">
                                                        <span>"补导出进度"</span>
                                                        <span class="mono">{format!("{}/{}", bp.done, bp.total)}</span>
                                                    </div>
                                                    <div class="progress-bar">
                                                        <div class="progress-fill" style=format!("width:{pct:.1}%;") />
                                                    </div>
                                                </div>
                                            })
                                        }}

                                        <div style="max-height:220px;overflow-y:auto;display:flex;flex-direction:column;gap:4px;">
                                            <For
                                                each=move || raw_sessions.get()
                                                key=|s| s.session_id.clone()
                                                children=move |sess| {
                                                    let sid_check = sess.session_id.clone();
                                                    let sid_toggle = sess.session_id.clone();
                                                    let src_badge = match sess.source {
                                                        Some(SourceClient::Codex) => "Codex",
                                                        Some(SourceClient::Agy) => "AGY",
                                                        _ => "Claude",
                                                    };
                                                    view! {
                                                        <label class="row-between backfill-row">
                                                            <div class="row-gap" style="min-width:0;">
                                                                <input
                                                                    type="checkbox"
                                                                    prop:checked=move || selected_sids.get().contains(&sid_check)
                                                                    on:change=move |_| {
                                                                        selected_sids.update(|set| {
                                                                            if !set.remove(&sid_toggle) {
                                                                                set.insert(sid_toggle.clone());
                                                                            }
                                                                        });
                                                                    }
                                                                />
                                                                <span class="truncate" style="font-size:12.5px;">
                                                                    {sess.title.clone()}
                                                                </span>
                                                            </div>
                                                            <div class="row-gap mono muted" style="font-size:11.5px;flex-shrink:0;">
                                                                <span>{src_badge}</span>
                                                                <span>{format!("{}轮", sess.turns)}</span>
                                                            </div>
                                                        </label>
                                                    }
                                                }
                                            />
                                        </div>
                                    </section>
                                }
                                .into_any(),

                                "auto-export" => view! {
                                    <section class="settings-section">
                                        <h3>"自动导出钩子管理"</h3>
                                        <p class="settings-desc">
                                            "自动管理 ~/.claude/settings.json 的 Stop / SessionEnd 钩子；Codex 仅执行只读状态检测。"
                                        </p>
                                        {move || match hook_state.get() {
                                            None => view! { <div class="muted">"正在检测钩子状态..."</div> }.into_any(),
                                            Some(st) => {
                                                let log_path = st.log_path.clone();
                                                let log_exists = st.log_exists;
                                                view! {
                                                    <div style="display:flex;flex-direction:column;gap:10px;">
                                                        <div class="row-between">
                                                            <span>"Claude Code 钩子状态"</span>
                                                            <strong class="mono">
                                                                {if st.installed && !st.needs_update {
                                                                    "已安装（最新）"
                                                                } else if st.installed && st.needs_update {
                                                                    "已安装（需更新）"
                                                                } else {
                                                                    "未安装"
                                                                }}
                                                            </strong>
                                                        </div>
                                                        <div class="row-between">
                                                            <span>"Codex 自动归档状态（只读）"</span>
                                                            <strong class="mono">
                                                                {if st.codex_installed == Some(true) {
                                                                    "已检测到 notify 配置"
                                                                } else {
                                                                    "未配置"
                                                                }}
                                                            </strong>
                                                        </div>
                                                        <div class="row-between">
                                                            <span>"Antigravity (AGY) 实时索引"</span>
                                                            <strong class="mono">"已自动启用（只读）"</strong>
                                                        </div>

                                                        {if st.python_hook_present {
                                                            Some(view! {
                                                                <label class="row-gap" style="font-size:12.5px;">
                                                                    <input
                                                                        type="checkbox"
                                                                        prop:checked=move || replace_python.get()
                                                                        on:change=move |_| replace_python.update(|v| *v = !*v)
                                                                    />
                                                                    <span>"检测到旧版 Python 导出钩子，安装时一并替换"</span>
                                                                </label>
                                                            })
                                                        } else {
                                                            None
                                                        }}

                                                        <div class="row-gap" style="margin-top:4px;">
                                                            <button
                                                                class="pill-btn primary"
                                                                disabled=move || hook_busy.get()
                                                                on:click=move |_| {
                                                                    hook_busy.set(true);
                                                                    let rp = replace_python.get_untracked();
                                                                    wasm_bindgen_futures::spawn_local(async move {
                                                                        match tauri_bridge::hook_install(rp).await {
                                                                            Ok(OpResult::Ok(ok)) => {
                                                                                hook_state.set(Some(ok.data));
                                                                                store.push_toast("Claude Code 自动导出钩子已安装", false, None, 3200);
                                                                            }
                                                                            Ok(OpResult::Err(err)) => {
                                                                                store.push_toast(err.message, true, None, 4500);
                                                                            }
                                                                            Err(e) => store.push_toast(e, true, None, 4500),
                                                                        }
                                                                        hook_busy.set(false);
                                                                    });
                                                                }
                                                            >
                                                                {if st.installed { "更新钩子" } else { "安装钩子" }}
                                                            </button>

                                                            {if st.installed {
                                                                Some(view! {
                                                                    <button
                                                                        class="pill-btn danger"
                                                                        disabled=move || hook_busy.get()
                                                                        on:click=move |_| {
                                                                            hook_busy.set(true);
                                                                            wasm_bindgen_futures::spawn_local(async move {
                                                                                match tauri_bridge::hook_uninstall().await {
                                                                                    Ok(OpResult::Ok(ok)) => {
                                                                                        hook_state.set(Some(ok.data));
                                                                                        store.push_toast("已卸载自动导出钩子", false, None, 3000);
                                                                                    }
                                                                                    Ok(OpResult::Err(err)) => {
                                                                                        store.push_toast(err.message, true, None, 4500);
                                                                                    }
                                                                                    Err(e) => store.push_toast(e, true, None, 4500),
                                                                                }
                                                                                hook_busy.set(false);
                                                                            });
                                                                        }
                                                                    >
                                                                        "卸载钩子"
                                                                    </button>
                                                                })
                                                            } else {
                                                                None
                                                            }}

                                                            <button
                                                                class="pill-btn"
                                                                disabled=!log_exists
                                                                on:click=move |_| {
                                                                    let p = log_path.clone();
                                                                    wasm_bindgen_futures::spawn_local(async move {
                                                                        let _ = tauri_bridge::file_reveal(p).await;
                                                                    });
                                                                }
                                                            >
                                                                "定位导出日志"
                                                            </button>
                                                        </div>
                                                    </div>
                                                }
                                                .into_any()
                                            }
                                        }}
                                    </section>
                                }
                                .into_any(),

                                _ => view! {
                                    <section class="settings-section">
                                        <h3>"关于 ChatArk"</h3>
                                        <p class="settings-desc">
                                            "ChatArk v0.5.0（纯 Rust 原生非 HTML 版）：统一管理 Claude Code、Codex 与 Antigravity 三端历史记录，内置 6 套正式方案与 12 套明暗主题。"
                                        </p>
                                        <div class="mono muted" style="font-size:12px;">
                                            "作者与版权归属：Chin_Jing1998"
                                        </div>
                                    </section>
                                }
                                .into_any(),
                            }}
                        </div>
                    </div>
                </div>
            </div>
        </Show>
    }
}
