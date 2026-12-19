//! ChatArk 跨进程与跨端共享契约库（原生后端与 Leptos WASM 前端共用）。
//! 作者：Chin_Jing1998；修订日期：2026-12-18（北京时间）。

pub mod constants;
pub mod themes;
pub mod types;
pub mod viewer;

pub use constants::*;
pub use themes::*;
pub use types::*;
pub use viewer::*;
