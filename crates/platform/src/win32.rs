//! Win32 platform services behind safe interfaces: window + message loop,
//! clipboard, tray icon, global hotkey, folder picker (COM, hand-declared
//! vtables like `d2d.rs`), directory watcher, and the single-instance
//! lock. All `unsafe` is quarantined in this crate.

#![cfg(windows)]

use std::ffi::c_void;
use std::path::PathBuf;
use std::ptr;
use std::sync::mpsc::{channel, Receiver};
use std::time::{SystemTime, UNIX_EPOCH};

use windows_sys::core::BOOL;
use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    InvalidateRect, ScreenToClient, UpdateWindow, ValidateRect, HBRUSH,
};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, RegisterHotKey, ReleaseCapture, SetCapture, UnregisterHotKey, MOD_ALT,
    MOD_CONTROL, VK_CONTROL, VK_MENU, VK_SHIFT,
};
use windows_sys::Win32::UI::Shell::{
    ShellExecuteW, Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const WM_TRAYICON: u32 = WM_APP + 1;
pub const WM_FOLDER_CHANGED: u32 = WM_APP + 2;
pub const HOTKEY_TOGGLE_TRAY: i32 = 1;
pub const VK_SPACE: u32 = 0x20;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Paint,
    Resize {
        width: u32,
        height: u32,
    },
    KeyDown {
        vk: u32,
        ctrl: bool,
        shift: bool,
        alt: bool,
    },
    Char(char),
    MouseMove {
        x: f32,
        y: f32,
    },
    LeftDown {
        x: f32,
        y: f32,
    },
    LeftUp {
        x: f32,
        y: f32,
    },
    DoubleClick {
        x: f32,
        y: f32,
    },
    MouseWheel {
        delta: i32,
        x: f32,
        y: f32,
    },
    Hotkey(i32),
    /// Tray icon mouse event (WM_LBUTTONUP / WM_RBUTTONUP / WM_LBUTTONDBLCLK).
    TrayIcon(u32),
    /// A tray context-menu item was chosen; payload is the item id.
    TrayMenuCmd(u32),
    Timer(u32),
    FolderChanged,
    CloseRequested,
    Destroy,
}

pub trait Handler {
    fn on_event(&mut self, ev: Event, win: &Window);
}

/// The app's embedded icon (resource id 1, linked from
/// `assets/resource.rc`), falling back to the stock application icon
/// when the resource is not linked (e.g. non-MinGW toolchains).
unsafe fn app_hicon() -> HICON {
    let module = GetModuleHandleW(ptr::null());
    if !module.is_null() {
        let icon = LoadIconW(module, ptr::without_provenance_mut::<u16>(1));
        if !icon.is_null() {
            return icon;
        }
    }
    LoadIconW(ptr::null_mut(), IDI_APPLICATION)
}

#[derive(Clone, Copy)]
pub struct Window {
    hwnd: HWND,
}

impl Window {
    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }
    pub fn invalidate(&self) {
        unsafe {
            InvalidateRect(self.hwnd, ptr::null(), 0);
        }
    }
    pub fn client_size(&self) -> (u32, u32) {
        unsafe {
            let mut rect = std::mem::zeroed();
            GetClientRect(self.hwnd, &mut rect);
            (
                (rect.right - rect.left).max(0) as u32,
                (rect.bottom - rect.top).max(0) as u32,
            )
        }
    }
    /// DPI scale factor (1.0 at 96 DPI).
    pub fn dpi_scale(&self) -> f32 {
        unsafe { GetDpiForWindow(self.hwnd) as f32 / 96.0 }
    }
    pub fn set_timer(&self, id: u32, millis: u32) {
        unsafe {
            SetTimer(self.hwnd, id as usize, millis, None);
        }
    }
    pub fn kill_timer(&self, id: u32) {
        unsafe {
            KillTimer(self.hwnd, id as usize);
        }
    }
    pub fn show(&self) {
        unsafe {
            ShowWindow(self.hwnd, SW_SHOW);
            SetForegroundWindow(self.hwnd);
        }
    }
    pub fn hide(&self) {
        unsafe {
            ShowWindow(self.hwnd, SW_HIDE);
        }
    }
    pub fn is_visible(&self) -> bool {
        unsafe { IsWindowVisible(self.hwnd) != 0 }
    }
    pub fn close(&self) {
        unsafe {
            PostMessageW(self.hwnd, WM_CLOSE, 0, 0);
        }
    }
    pub fn destroy(&self) {
        unsafe {
            DestroyWindow(self.hwnd);
        }
    }
    pub fn set_title(&self, title: &str) {
        let w = wide(title);
        unsafe {
            SetWindowTextW(self.hwnd, w.as_ptr());
        }
    }
}

struct LoopState<H: Handler> {
    handler: H,
    window: Window,
}

fn key_flags() -> (bool, bool, bool) {
    unsafe {
        (
            GetKeyState(VK_CONTROL as i32) < 0,
            GetKeyState(VK_SHIFT as i32) < 0,
            GetKeyState(VK_MENU as i32) < 0,
        )
    }
}

unsafe extern "system" fn wndproc<H: Handler>(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let state_ptr = if msg == WM_NCCREATE {
        let cs = &*(lparam as *const CREATESTRUCTW);
        let ptr = cs.lpCreateParams as *mut LoopState<H>;
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, ptr as isize);
        ptr
    } else {
        GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut LoopState<H>
    };
    if state_ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let state = &mut *state_ptr;
    state.window = Window { hwnd };
    let win = state.window;
    let dispatch = |state: &mut LoopState<H>, ev: Event| {
        state.handler.on_event(ev, &win);
    };
    match msg {
        WM_PAINT => {
            dispatch(state, Event::Paint);
            ValidateRect(hwnd, ptr::null());
            0
        }
        WM_SIZE => {
            let width = (lparam & 0xffff) as u32;
            let height = ((lparam >> 16) & 0xffff) as u32;
            dispatch(state, Event::Resize { width, height });
            0
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let (ctrl, shift, alt) = key_flags();
            dispatch(
                state,
                Event::KeyDown {
                    vk: wparam as u32,
                    ctrl,
                    shift,
                    alt,
                },
            );
            0
        }
        WM_CHAR => {
            if let Some(c) = char::from_u32(wparam as u32) {
                if !c.is_control() || c == '\t' {
                    dispatch(state, Event::Char(c));
                }
            }
            0
        }
        WM_MOUSEMOVE => {
            dispatch(
                state,
                Event::MouseMove {
                    x: (lparam & 0xffff) as i16 as f32,
                    y: ((lparam >> 16) & 0xffff) as i16 as f32,
                },
            );
            0
        }
        WM_LBUTTONDOWN => {
            SetCapture(hwnd);
            dispatch(
                state,
                Event::LeftDown {
                    x: (lparam & 0xffff) as i16 as f32,
                    y: ((lparam >> 16) & 0xffff) as i16 as f32,
                },
            );
            0
        }
        WM_LBUTTONUP => {
            ReleaseCapture();
            dispatch(
                state,
                Event::LeftUp {
                    x: (lparam & 0xffff) as i16 as f32,
                    y: ((lparam >> 16) & 0xffff) as i16 as f32,
                },
            );
            0
        }
        WM_LBUTTONDBLCLK => {
            dispatch(
                state,
                Event::DoubleClick {
                    x: (lparam & 0xffff) as i16 as f32,
                    y: ((lparam >> 16) & 0xffff) as i16 as f32,
                },
            );
            0
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam >> 16) & 0xffff) as i16 as i32;
            let mut pt = POINT {
                x: (lparam & 0xffff) as i16 as i32,
                y: ((lparam >> 16) & 0xffff) as i16 as i32,
            };
            ScreenToClient(hwnd, &mut pt);
            dispatch(
                state,
                Event::MouseWheel {
                    delta,
                    x: pt.x as f32,
                    y: pt.y as f32,
                },
            );
            0
        }
        WM_HOTKEY => {
            dispatch(state, Event::Hotkey(wparam as i32));
            0
        }
        WM_TRAYICON => {
            dispatch(state, Event::TrayIcon(lparam as u32));
            0
        }
        WM_COMMAND => {
            let id = (wparam & 0xffff) as u32;
            dispatch(state, Event::TrayMenuCmd(id));
            0
        }
        WM_TIMER => {
            dispatch(state, Event::Timer(wparam as u32));
            0
        }
        WM_FOLDER_CHANGED => {
            dispatch(state, Event::FolderChanged);
            0
        }
        WM_CLOSE => {
            dispatch(state, Event::CloseRequested);
            0
        }
        WM_DESTROY => {
            dispatch(state, Event::Destroy);
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Create the main window and run the message loop until WM_QUIT.
/// The handler owns all application state; events arrive synchronously.
pub fn run_message_loop<H: Handler>(
    title: &str,
    width: i32,
    height: i32,
    handler: H,
) -> Result<(), String> {
    unsafe {
        let hinstance = GetModuleHandleW(ptr::null());
        let class_name = wide("PromptForgeLocalWindow");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
            lpfnWndProc: Some(wndproc::<H>),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: app_hicon(),
            hCursor: LoadCursorW(ptr::null_mut(), IDC_ARROW),
            hbrBackground: 0 as HBRUSH,
            lpszMenuName: ptr::null(),
            lpszClassName: class_name.as_ptr(),
            hIconSm: ptr::null_mut(),
        };
        RegisterClassExW(&wc);
        let mut state = Box::new(LoopState {
            handler,
            window: Window {
                hwnd: ptr::null_mut(),
            },
        });
        // The handler must be reachable from wndproc before WM_NCCREATE
        // returns; the pointer travels in lpCreateParams.
        let state_ptr = state.as_mut() as *mut LoopState<H>;
        let title_w = wide(title);
        let hwnd = CreateWindowExW(
            0,
            class_name.as_ptr(),
            title_w.as_ptr(),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            width,
            height,
            ptr::null_mut(),
            ptr::null_mut(),
            hinstance,
            state_ptr as *const c_void,
        );
        if hwnd.is_null() {
            return Err("CreateWindowExW failed".to_string());
        }
        state.window = Window { hwnd };
        ShowWindow(hwnd, SW_SHOW);
        UpdateWindow(hwnd);
        let mut msg = std::mem::zeroed::<MSG>();
        loop {
            let ret = GetMessageW(&mut msg, ptr::null_mut(), 0, 0);
            if ret == 0 || ret == -1 {
                break;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        // Reclaim the handler box.
        drop(state);
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Clipboard (CF_UNICODETEXT). In-process on Windows — no external helper,
// no hang path like a D-Bus clipboard on other platforms.
// ---------------------------------------------------------------------------

pub enum ClipboardOutcome {
    Set,
    Failed(String),
}

pub fn set_clipboard_text(text: &str) -> ClipboardOutcome {
    unsafe {
        if OpenClipboard(ptr::null_mut()) == 0 {
            return ClipboardOutcome::Failed("Could not open the clipboard.".to_string());
        }
        let result = (|| {
            EmptyClipboard();
            let wide_text: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
            let bytes = wide_text.len() * 2;
            let handle = GlobalAlloc(GMEM_MOVEABLE, bytes);
            if handle.is_null() {
                return Err("Out of memory preparing clipboard text.".to_string());
            }
            let dst = GlobalLock(handle) as *mut u16;
            if dst.is_null() {
                return Err("Could not lock clipboard memory.".to_string());
            }
            ptr::copy_nonoverlapping(wide_text.as_ptr(), dst, wide_text.len());
            GlobalUnlock(handle);
            if SetClipboardData(13 /* CF_UNICODETEXT */, handle).is_null() {
                return Err("The clipboard rejected the text.".to_string());
            }
            Ok(())
        })();
        CloseClipboard();
        match result {
            Ok(()) => ClipboardOutcome::Set,
            Err(m) => ClipboardOutcome::Failed(m),
        }
    }
}

// ---------------------------------------------------------------------------
// Tray icon + context menu.
// ---------------------------------------------------------------------------

pub struct TrayMenu {
    hwnd: HWND,
    added: bool,
}

impl TrayMenu {
    pub fn new(win: &Window, tooltip: &str) -> TrayMenu {
        let mut tray = TrayMenu {
            hwnd: win.hwnd(),
            added: false,
        };
        tray.set_icon(tooltip);
        tray
    }

    fn data(&self, tooltip: &str) -> NOTIFYICONDATAW {
        let mut data: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = self.hwnd;
        data.uID = 1;
        data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        data.uCallbackMessage = WM_TRAYICON;
        data.hIcon = unsafe { app_hicon() };
        let tip = wide(tooltip);
        let n = tip.len().min(data.szTip.len() - 1);
        data.szTip[..n].copy_from_slice(&tip[..n]);
        data
    }

    pub fn set_icon(&mut self, tooltip: &str) {
        let data = self.data(tooltip);
        unsafe {
            if self.added {
                Shell_NotifyIconW(NIM_MODIFY, &data);
            } else if Shell_NotifyIconW(NIM_ADD, &data) != 0 {
                self.added = true;
            }
        }
    }

    /// Show a context menu at the cursor; chosen items arrive as
    /// `Event::TrayMenuCmd(id)`.
    pub fn show_menu(&self, items: &[(u32, &str)]) {
        unsafe {
            let menu = CreatePopupMenu();
            if menu.is_null() {
                return;
            }
            for (id, label) in items {
                if label.is_empty() {
                    AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());
                } else {
                    let w = wide(label);
                    AppendMenuW(menu, MF_STRING, *id as usize, w.as_ptr());
                }
            }
            let mut pt = POINT::default();
            GetCursorPos(&mut pt);
            SetForegroundWindow(self.hwnd);
            TrackPopupMenu(menu, TPM_RIGHTBUTTON, pt.x, pt.y, 0, self.hwnd, ptr::null());
            DestroyMenu(menu);
        }
    }
}

impl Drop for TrayMenu {
    fn drop(&mut self) {
        if self.added {
            let data = self.data("");
            unsafe {
                Shell_NotifyIconW(NIM_DELETE, &data);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Global hotkey (Ctrl+Alt+Space toggles the window).
// ---------------------------------------------------------------------------

pub fn register_toggle_hotkey(win: &Window) -> bool {
    unsafe {
        RegisterHotKey(
            win.hwnd(),
            HOTKEY_TOGGLE_TRAY,
            MOD_CONTROL | MOD_ALT,
            VK_SPACE,
        ) != 0
    }
}

pub fn unregister_toggle_hotkey(win: &Window) {
    unsafe {
        UnregisterHotKey(win.hwnd(), HOTKEY_TOGGLE_TRAY);
    }
}

// ---------------------------------------------------------------------------
// Folder picker — IFileOpenDialog via hand-declared COM vtables.
// IFileDialog slots (IUnknown 0-2, IModalWindow Show=3): SetOptions=9,
// GetOptions=10, GetResult=20. IFileOpenDialog adds GetResults=27 (unused).
// IShellItem: GetDisplayName=5.
// ---------------------------------------------------------------------------

unsafe fn com_slot<F>(obj: *mut c_void, idx: usize) -> F {
    let vtbl = *(obj as *const *const *const c_void);
    std::mem::transmute_copy(&*vtbl.add(idx))
}

unsafe fn com_release(obj: *mut c_void) {
    if !obj.is_null() {
        let f: unsafe extern "system" fn(*mut c_void) -> u32 = com_slot(obj, 2);
        f(obj);
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ComGuid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

const CLSID_FILE_OPEN_DIALOG: ComGuid = ComGuid {
    data1: 0xdc1c_5a9c,
    data2: 0xe88a,
    data3: 0x4dde,
    data4: [0xa5, 0xa1, 0x60, 0xf8, 0x2a, 0x20, 0xae, 0xf7],
};
const IID_FILE_OPEN_DIALOG: ComGuid = ComGuid {
    data1: 0xd57c_7288,
    data2: 0xd4ad,
    data3: 0x4768,
    data4: [0xbe, 0x02, 0x9d, 0x96, 0x95, 0x32, 0xd9, 0x60],
};

#[link(name = "ole32")]
extern "system" {
    fn CoInitializeEx(reserved: *const c_void, coinit: u32) -> i32;
    fn CoCreateInstance(
        clsid: &ComGuid,
        outer: *mut c_void,
        cls_context: u32,
        riid: &ComGuid,
        object: *mut *mut c_void,
    ) -> i32;
    fn CoTaskMemFree(mem: *mut c_void);
}

const COINIT_APARTMENTTHREADED: u32 = 0x2;
const CLSCTX_INPROC_SERVER: u32 = 0x1;
const FOS_PICKFOLDERS: u32 = 0x20;
const FOS_FORCEFILESYSTEM: u32 = 0x40;
const SIGDN_FILESYSPATH: u32 = 0x8005_8000;

pub fn pick_folder() -> Option<PathBuf> {
    unsafe {
        CoInitializeEx(ptr::null(), COINIT_APARTMENTTHREADED);
        let mut dialog: *mut c_void = ptr::null_mut();
        let hr = CoCreateInstance(
            &CLSID_FILE_OPEN_DIALOG,
            ptr::null_mut(),
            CLSCTX_INPROC_SERVER,
            &IID_FILE_OPEN_DIALOG,
            &mut dialog,
        );
        if hr != 0 || dialog.is_null() {
            return None;
        }
        let result = (|| {
            let get_options: unsafe extern "system" fn(*mut c_void, *mut u32) -> i32 =
                com_slot(dialog, 10);
            let set_options: unsafe extern "system" fn(*mut c_void, u32) -> i32 =
                com_slot(dialog, 9);
            let mut opts: u32 = 0;
            if get_options(dialog, &mut opts) != 0 {
                return None;
            }
            if set_options(dialog, opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM) != 0 {
                return None;
            }
            let show: unsafe extern "system" fn(*mut c_void, *mut c_void) -> i32 =
                com_slot(dialog, 3);
            if show(dialog, ptr::null_mut()) != 0 {
                return None; // cancelled
            }
            let get_result: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> i32 =
                com_slot(dialog, 20);
            let mut item: *mut c_void = ptr::null_mut();
            if get_result(dialog, &mut item) != 0 || item.is_null() {
                return None;
            }
            let get_name: unsafe extern "system" fn(*mut c_void, u32, *mut *mut u16) -> i32 =
                com_slot(item, 5);
            let mut name_ptr: *mut u16 = ptr::null_mut();
            let ok = get_name(item, SIGDN_FILESYSPATH, &mut name_ptr);
            let path = if ok == 0 && !name_ptr.is_null() {
                let mut len = 0usize;
                while *name_ptr.add(len) != 0 {
                    len += 1;
                }
                let s = String::from_utf16_lossy(std::slice::from_raw_parts(name_ptr, len));
                CoTaskMemFree(name_ptr as *mut c_void);
                Some(PathBuf::from(s))
            } else {
                None
            };
            com_release(item);
            path
        })();
        com_release(dialog);
        result
    }
}

// ---------------------------------------------------------------------------
// Directory watcher: one thread per root, ReadDirectoryChangesW, posts
// WM_FOLDER_CHANGED to the window. Failures are silent (the app's manual
// Rescan command always remains available).
// ---------------------------------------------------------------------------

pub struct Watcher {
    _threads: Vec<std::thread::JoinHandle<()>>,
    pub receiver: Receiver<()>,
}

extern "system" {
    fn ReadDirectoryChangesW(
        dir: *mut c_void,
        buffer: *mut c_void,
        buffer_len: u32,
        watch_subtree: BOOL,
        filter: u32,
        bytes_returned: *mut u32,
        overlapped: *mut c_void,
        completion: *const c_void,
    ) -> BOOL;
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security: *const c_void,
        creation: u32,
        flags: u32,
        template: *mut c_void,
    ) -> *mut c_void;
}

const FILE_LIST_DIRECTORY: u32 = 0x0001;
const FILE_SHARE_READ: u32 = 0x1;
const FILE_SHARE_WRITE: u32 = 0x2;
const FILE_SHARE_DELETE: u32 = 0x4;
const OPEN_EXISTING: u32 = 3;
const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
const NOTIFY_FILTER: u32 = 0x1 | 0x2 | 0x10; // FILE_NAME | DIR_NAME | LAST_WRITE

pub fn watch_paths(hwnd: HWND, paths: &[String]) -> Watcher {
    let (tx, receiver) = channel::<()>();
    let mut threads = Vec::new();
    for raw in paths {
        let path = PathBuf::from(raw);
        if !path.is_dir() {
            continue;
        }
        let tx = tx.clone();
        let target = hwnd as usize;
        threads.push(std::thread::spawn(move || unsafe {
            let w = wide(&path.to_string_lossy());
            let handle = CreateFileW(
                w.as_ptr(),
                FILE_LIST_DIRECTORY,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS,
                ptr::null_mut(),
            );
            if handle as isize == -1 {
                return;
            }
            let mut buffer = vec![0u8; 8192];
            loop {
                let mut returned: u32 = 0;
                let ok = ReadDirectoryChangesW(
                    handle,
                    buffer.as_mut_ptr() as *mut c_void,
                    buffer.len() as u32,
                    1,
                    NOTIFY_FILTER,
                    &mut returned,
                    ptr::null_mut(),
                    ptr::null(),
                );
                if ok == 0 {
                    break;
                }
                let _ = tx.send(());
                PostMessageW(target as HWND, WM_FOLDER_CHANGED, 0, 0);
            }
            CloseHandle(handle);
        }));
    }
    Watcher {
        _threads: threads,
        receiver,
    }
}

// ---------------------------------------------------------------------------
// Single-instance lock: file holds "pid timestamp". A lock is stale when
// unreadable, older than 24 h, or its PID is dead. Ported from v0.1.2.
// ---------------------------------------------------------------------------

const LOCK_STALE_AFTER_SECS: i64 = 24 * 60 * 60;

pub struct InstanceLock {
    path: PathBuf,
    pid: u32,
}

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn pid_alive(pid: u32) -> bool {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            false
        } else {
            CloseHandle(handle);
            true
        }
    }
}

impl InstanceLock {
    /// Returns None when a live instance already holds the lock.
    pub fn acquire(path: PathBuf) -> Option<InstanceLock> {
        let pid = std::process::id();
        if let Ok(existing) = std::fs::read_to_string(&path) {
            let mut parts = existing.split_whitespace();
            let old_pid: Option<u32> = parts.next().and_then(|p| p.parse().ok());
            let stamp: Option<i64> = parts.next().and_then(|p| p.parse().ok());
            let stale = match (old_pid, stamp) {
                (Some(p), Some(t)) => now_unix() - t > LOCK_STALE_AFTER_SECS || !pid_alive(p),
                _ => true,
            };
            if !stale {
                return None;
            }
            eprintln!(
                "PromptForge: reclaiming stale instance lock at {}",
                path.display()
            );
        }
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let body = format!("{pid} {}", now_unix());
        if std::fs::write(&path, body).is_err() {
            return None;
        }
        Some(InstanceLock { path, pid })
    }
}

impl Drop for InstanceLock {
    fn drop(&mut self) {
        if let Ok(existing) = std::fs::read_to_string(&self.path) {
            let owner: Option<u32> = existing
                .split_whitespace()
                .next()
                .and_then(|p| p.parse().ok());
            if owner == Some(self.pid) {
                let _ = std::fs::remove_file(&self.path);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Console attach for CLI mode: a GUI-subsystem binary has no console, so
// CLI verbs attach to the parent terminal first (output otherwise lost).
// ---------------------------------------------------------------------------

extern "system" {
    fn AttachConsole(process_id: u32) -> BOOL;
}

pub fn attach_parent_console() {
    unsafe {
        AttachConsole(0xFFFF_FFFF /* ATTACH_PARENT_PROCESS */);
    }
}

/// Open a file with its default application (used to pop the log open in
/// the user's text editor after exit).
pub fn open_text_file(path: &std::path::Path) {
    let op = wide("open");
    let file = wide(&path.to_string_lossy());
    unsafe {
        ShellExecuteW(
            ptr::null_mut(),
            op.as_ptr(),
            file.as_ptr(),
            ptr::null(),
            ptr::null(),
            SW_SHOWNORMAL,
        );
    }
}
