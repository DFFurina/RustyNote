//! RustyNote 界面层。
//!
//! 纯 egui 自绘：零外部图片、零 emoji，图标都是 `Shape` 矢量路径。
//! app 每帧构造 [`UiCtx`] 调 [`UiState::show`]，再执行返回的 [`UiAction`]。
//!
//! ```ignore
//! let mut ui = UiState::new(Lang::Zh, false);
//! let params = UiCtx { /* ... */ };
//! for action in ui.show(ctx, &params).take() {
//!     match action { /* 执行 */ _ => {} }
//! }
//! let canvas = ui.canvas_area(); // GPU 画布铺在这里
//! ```

pub mod action;
pub mod i18n;
pub mod icons;
pub mod mirror;
pub mod pages;
pub mod qr;
pub mod settings;
pub mod state;
pub mod theme;
pub mod toast;
pub mod toolbar;
pub mod topbar;
pub mod widgets;

#[cfg(test)]
mod tests;

pub use action::{UiAction, UiOutput};
pub use i18n::{Extra, Lang, TextKey};
pub use mirror::{MirrorPanelState, PanelPlacement};
pub use qr::{pairing_content, pairing_qr, sort_devices};
pub use state::{CanvasLayout, HostInfo, RecorderState, UiCtx, UiState};
pub use theme::Theme;

/// 界面层版本。
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
