//! PromptForge platform layer. Every `unsafe` block and every OS FFI call
//! in the application lives in this crate, behind small safe interfaces:
//! the core crate and the UI never touch a raw handle.
//!
//! On non-Windows hosts the crate compiles to stubs so workspace tests
//! run anywhere; the real implementations are `cfg(windows)`.

pub mod d2d;

#[cfg(windows)]
pub mod win32;

#[cfg(windows)]
pub use win32::{
    attach_parent_console, open_text_file, pick_folder, register_toggle_hotkey, run_message_loop,
    set_clipboard_text, unregister_toggle_hotkey, watch_paths, ClipboardOutcome, Event, Handler,
    InstanceLock, TrayMenu, Watcher, Window,
};

#[cfg(not(windows))]
mod stubs {
    use std::path::PathBuf;

    #[derive(Debug, Clone, PartialEq)]
    pub enum Event {
        CloseRequested,
    }

    #[derive(Clone, Copy)]
    pub struct Window;
    impl Window {
        pub fn invalidate(&self) {}
        pub fn client_size(&self) -> (u32, u32) {
            (0, 0)
        }
        pub fn dpi_scale(&self) -> f32 {
            1.0
        }
        pub fn show(&self) {}
        pub fn hide(&self) {}
        pub fn is_visible(&self) -> bool {
            false
        }
        pub fn close(&self) {}
        pub fn destroy(&self) {}
    }

    pub trait Handler {
        fn on_event(&mut self, ev: Event, win: &Window);
    }

    pub fn run_message_loop<H: Handler>(
        _title: &str,
        _width: i32,
        _height: i32,
        _handler: H,
    ) -> Result<(), String> {
        Err("the GUI is Windows-only".to_string())
    }
    pub fn pick_folder() -> Option<PathBuf> {
        None
    }
    pub enum ClipboardOutcome {
        Set,
        Failed(String),
    }
    pub fn set_clipboard_text(_text: &str) -> ClipboardOutcome {
        ClipboardOutcome::Failed("clipboard is Windows-only".to_string())
    }
    pub fn attach_parent_console() {}
    pub fn register_toggle_hotkey(_win: &Window) -> bool {
        false
    }
    pub fn unregister_toggle_hotkey(_win: &Window) {}

    pub struct Watcher {
        pub receiver: std::sync::mpsc::Receiver<()>,
    }
    pub fn watch_paths(_hwnd: isize, _paths: &[String]) -> Watcher {
        let (_tx, receiver) = std::sync::mpsc::channel();
        Watcher { receiver }
    }

    pub struct TrayMenu;
    impl TrayMenu {
        pub fn new(_win: &Window, _tooltip: &str) -> TrayMenu {
            TrayMenu
        }
        pub fn show_menu(&self, _items: &[(u32, &str)]) {}
    }

    pub struct InstanceLock;
    impl InstanceLock {
        pub fn acquire(_path: PathBuf) -> Option<InstanceLock> {
            Some(InstanceLock)
        }
    }
}

#[cfg(not(windows))]
pub use stubs::{
    attach_parent_console, pick_folder, register_toggle_hotkey, run_message_loop,
    set_clipboard_text, unregister_toggle_hotkey, watch_paths, ClipboardOutcome, Event, Handler,
    InstanceLock, TrayMenu, Watcher, Window,
};
