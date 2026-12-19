//! 六套界面方案总分发入口（01 编年刊印默认 + 02~06 全量保留）。
//! 作者：Chin_Jing1998；修订日期：2026-12-19（北京时间）。

pub mod desk;
pub mod editorial;
pub mod filmstrip;
pub mod ledger;
pub mod monochrome;
pub mod shared_views;
pub mod trace;

use crate::features::schemes::desk::DeskScheme;
use crate::features::schemes::editorial::EditorialScheme;
use crate::features::schemes::filmstrip::FilmstripScheme;
use crate::features::schemes::ledger::LedgerScheme;
use crate::features::schemes::monochrome::MonochromeScheme;
use crate::features::schemes::trace::TraceScheme;
use crate::state::AppStore;
use chatark_shared::UiScheme;
use leptos::prelude::*;

#[component]
pub fn SchemeWorkspace(store: AppStore) -> impl IntoView {
    view! {
        <div class="workspace-stage">
            {move || match store.scheme.get() {
                UiScheme::Editorial => view! { <EditorialScheme store=store /> }.into_any(),
                UiScheme::Trace => view! { <TraceScheme store=store /> }.into_any(),
                UiScheme::Ledger => view! { <LedgerScheme store=store /> }.into_any(),
                UiScheme::Monochrome => view! { <MonochromeScheme store=store /> }.into_any(),
                UiScheme::Desk => view! { <DeskScheme store=store /> }.into_any(),
                UiScheme::Filmstrip => view! { <FilmstripScheme store=store /> }.into_any(),
            }}
        </div>
    }
}
