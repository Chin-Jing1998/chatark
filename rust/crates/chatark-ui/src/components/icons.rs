//! 内联精简 SVG 图标集合（零表情符号、零外部图标依赖，统一继承 currentColor）。
//! 作者：Chin_Jing1998；修订日期：2026-12-19（北京时间）。

use leptos::prelude::*;

fn svg_icon(path_d: &'static str, size: u32) -> impl IntoView {
    view! {
        <svg
            width=size
            height=size
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="1.75"
            stroke-linecap="round"
            stroke-linejoin="round"
            style="flex-shrink:0;display:inline-block;vertical-align:middle;"
        >
            <path d=path_d />
        </svg>
    }
}

pub fn icon_folder(size: u32) -> impl IntoView {
    svg_icon("M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2Z", size)
}
pub fn icon_search(size: u32) -> impl IntoView {
    svg_icon("M21 21l-4.3-4.3M11 19a8 8 0 1 0 0-16 8 8 0 0 0 0 16Z", size)
}
pub fn icon_star(size: u32) -> impl IntoView {
    svg_icon("M12 2l3.09 6.26L22 9.27l-5 4.87 1.18 6.88L12 17.77l-6.18 3.25L7 14.14 2 9.27l6.91-1.01L12 2Z", size)
}
pub fn icon_pin(size: u32) -> impl IntoView {
    svg_icon("M12 17v5M9 10.76a2 2 0 0 1-1.11 1.79l-1.78.9A2 2 0 0 0 5 15.24V16a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1v-.76a2 2 0 0 0-1.11-1.79l-1.78-.9A2 2 0 0 1 15 10.76V7a1 1 0 0 1 1-1 2 2 0 0 0 0-4H8a2 2 0 0 0 0 4 1 1 0 0 1 1 1Z", size)
}
pub fn icon_sun(size: u32) -> impl IntoView {
    svg_icon("M12 16a4 4 0 1 0 0-8 4 4 0 0 0 0 8Z M12 2v2 M12 20v2 M4.93 4.93l1.41 1.41 M17.66 17.66l1.41 1.41 M2 12h2 M20 12h2 M6.34 17.66l-1.41 1.41 M19.07 4.93l-1.41 1.41", size)
}
pub fn icon_moon(size: u32) -> impl IntoView {
    svg_icon("M12 3a6 6 0 0 0 9 9 9 9 0 1 1-9-9Z", size)
}
pub fn icon_monitor(size: u32) -> impl IntoView {
    svg_icon(
        "M4 3h16a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2Z M8 21h8 M12 17v4",
        size,
    )
}
pub fn icon_settings(size: u32) -> impl IntoView {
    svg_icon("M12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6Z M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9c.26.6.85 1 1.51 1H21a2 2 0 1 1 0 4h-.09c-.66 0-1.25.4-1.51 1Z", size)
}
pub fn icon_x(size: u32) -> impl IntoView {
    svg_icon("M18 6L6 18 M6 6l12 12", size)
}
pub fn icon_refresh(size: u32) -> impl IntoView {
    svg_icon("M21 12a9 9 0 0 0-9-9 9.75 9.75 0 0 0-6.74 2.74L3 8 M3 3v5h5 M3 12a9 9 0 0 0 9 9 9.75 9.75 0 0 0 6.74-2.74L21 16 M16 16h5v5", size)
}
pub fn icon_chevron_right(size: u32) -> impl IntoView {
    svg_icon("M9 18l6-6-6-6", size)
}
pub fn icon_chevron_down(size: u32) -> impl IntoView {
    svg_icon("M6 9l6 6 6-6", size)
}
pub fn icon_file(size: u32) -> impl IntoView {
    svg_icon(
        "M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8Z M14 2v6h6",
        size,
    )
}
pub fn icon_external(size: u32) -> impl IntoView {
    svg_icon(
        "M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6 M15 3h6v6 M10 14L21 3",
        size,
    )
}
pub fn icon_menu(size: u32) -> impl IntoView {
    svg_icon("M4 6h16 M4 12h16 M4 18h10", size)
}
pub fn icon_terminal(size: u32) -> impl IntoView {
    svg_icon("M4 17l6-6-6-6 M12 19h8", size)
}
pub fn icon_package(size: u32) -> impl IntoView {
    svg_icon("M16.5 9.4l-9-5.19 M21 16V8a2 2 0 0 0-1-1.73l-7-4a2 2 0 0 0-2 0l-7 4A2 2 0 0 0 3 8v8a2 2 0 0 0 1 1.73l7 4a2 2 0 0 0 2 0l7-4A2 2 0 0 0 21 16Z M3.27 6.96L12 12.01l8.73-5.05 M12 22.08V12", size)
}
pub fn icon_check(size: u32) -> impl IntoView {
    svg_icon("M20 6L9 17l-5-5", size)
}
pub fn icon_alert(size: u32) -> impl IntoView {
    svg_icon("M12 9v4 M12 17h.01 M10.29 3.86L1.82 18a2 2 0 0 0 1.71 3h16.94a2 2 0 0 0 1.71-3L13.71 3.86a2 2 0 0 0-3.42 0Z", size)
}
