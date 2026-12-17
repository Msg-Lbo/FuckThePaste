use std::{
    ffi::c_void,
    mem::{size_of, zeroed},
    ptr::{null, null_mut},
    sync::{
        atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicU64, Ordering},
        mpsc, Arc,
    },
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result};
use async_channel::{Receiver, Sender};
use windows_sys::Win32::{
    Foundation::{GetLastError, HANDLE, HWND, LPARAM, LRESULT, POINT, WPARAM},
    Graphics::{
        Dwm::{DwmExtendFrameIntoClientArea, DwmSetWindowAttribute},
        Gdi::{GetMonitorInfoW, MonitorFromPoint, MONITORINFO},
    },
    System::{
        DataExchange::{AddClipboardFormatListener, RemoveClipboardFormatListener},
        LibraryLoader::GetModuleHandleW,
        Registry::{
            RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW,
            RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_DWORD,
            REG_SZ,
        },
        Threading::{CreateMutexW, GetCurrentProcessId},
    },
    UI::{
        Controls::MARGINS,
        HiDpi::{GetDpiForSystem, GetDpiForWindow},
        Input::KeyboardAndMouse::{
            GetAsyncKeyState, ReleaseCapture, SendInput, INPUT, INPUT_KEYBOARD, KEYBDINPUT,
            KEYEVENTF_KEYUP,
        },
        Shell::{
            ShellExecuteW, Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE,
            NOTIFYICONDATAW,
        },
        WindowsAndMessaging::{
            AppendMenuW, CallNextHookEx, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
            DestroyMenu, DestroyWindow, DispatchMessageW, FindWindowW, GetCursorPos,
            GetForegroundWindow, GetMessageW, GetWindowLongPtrW, GetWindowThreadProcessId,
            KillTimer, LoadIconW, MessageBoxW, PostMessageW, PostQuitMessage, PostThreadMessageW,
            RegisterClassExW, SendMessageW, SetForegroundWindow, SetTimer, SetWindowLongPtrW,
            TrackPopupMenu, TranslateMessage, UnhookWindowsHookEx, CREATESTRUCTW, HICON, HTCAPTION,
            MB_ICONERROR, MB_ICONINFORMATION, MB_OK, MF_SEPARATOR, MF_STRING, MSG, TPM_NONOTIFY,
            TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_APP, WM_CLIPBOARDUPDATE, WM_CLOSE, WM_CREATE,
            WM_DESTROY, WM_KEYDOWN, WM_KEYUP, WM_NCCREATE, WM_NCDESTROY, WM_NCLBUTTONDOWN,
            WM_SYSKEYDOWN, WM_SYSKEYUP, WM_TIMER, WNDCLASSEXW,
        },
    },
};

use crate::{
    clipboard,
    store::SharedStore,
    updater::{self, AvailableUpdate},
};

const CONTROL_CLASS: &str = "PasteFlow.NativeControl";
const CONTROL_TITLE: &str = "PasteFlow Native Runtime";
const MUTEX_NAME: &str = "Local\\PasteFlow.SingleInstance";
const STARTUP_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const STARTUP_VALUE: &str = "PasteFlow";
const CLIPBOARD_SETTINGS_KEY: &str = "Software\\Microsoft\\Clipboard";
const HISTORY_VALUE: &str = "EnableClipboardHistory";
const CLOUD_VALUE: &str = "EnableCloudClipboard";
pub const SETTING_SHORTCUT_MODE: &str = "shortcut_mode";
pub const SHORTCUT_MODE_ISOLATE: &str = "isolate";
pub const SHORTCUT_MODE_REPLACE: &str = "replace";
const SAVED_HISTORY: &str = "native_clipboard_history_original";
const SAVED_CLOUD: &str = "native_clipboard_cloud_original";
const SAVED_MARKER: &str = "native_clipboard_settings_saved";
const WM_APP_HOTKEY: u32 = WM_APP + 21;
const WM_APP_TRAY: u32 = WM_APP + 22;
const WM_APP_SECOND_INSTANCE: u32 = WM_APP + 23;
const WM_APP_OPEN_SETTINGS: u32 = WM_APP + 24;
const FOREGROUND_TIMER_ID: usize = 1;
const FOREGROUND_TIMER_MS: u32 = 120;
const MENU_OPEN: usize = 3001;
const MENU_SETTINGS: usize = 3002;
const MENU_EXIT: usize = 3003;
const PASTEFLOW_INPUT_MARKER: usize = 0x5041_5354;

static HELPER_HWND: AtomicIsize = AtomicIsize::new(0);
static PASTE_TARGET: AtomicIsize = AtomicIsize::new(0);
static HOOK_THREAD_ID: AtomicU32 = AtomicU32::new(0);
static PANEL_OPEN: AtomicBool = AtomicBool::new(false);
static PANEL_OPENED_AT: AtomicU64 = AtomicU64::new(0);
static FOREGROUND_LOST_SENT: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Debug)]
pub enum AppEvent {
    ShowPanel { x: f32, y: f32 },
    ShowSettings,
    HidePanels,
    ClipboardChanged(i64),
    PasteSelected(i64),
    UpdateCheckFinished(Result<Option<AvailableUpdate>, String>),
    UpdateDownloadFinished(Result<std::path::PathBuf, String>),
    Quit,
    ForegroundLost,
}

#[derive(Clone)]
pub struct NativeBridge {
    pub events: Receiver<AppEvent>,
    pub sender: Sender<AppEvent>,
    hwnd: Arc<AtomicIsize>,
}

impl NativeBridge {
    #[allow(clippy::manual_dangling_ptr)]
    pub fn start(store: SharedStore) -> Result<Self> {
        let (sender, events) = async_channel::unbounded();
        let hwnd_slot = Arc::new(AtomicIsize::new(0));
        let thread_hwnd = hwnd_slot.clone();
        let helper_sender = sender.clone();
        let (ready_tx, ready_rx) = mpsc::channel();

        thread::Builder::new()
            .name("pasteflow-native-runtime".into())
            .spawn(move || unsafe {
                let instance = GetModuleHandleW(null());
                let class_name = wide(CONTROL_CLASS);
                let title = wide(CONTROL_TITLE);
                let window_class = WNDCLASSEXW {
                    cbSize: size_of::<WNDCLASSEXW>() as u32,
                    style: 0,
                    lpfnWndProc: Some(control_window_proc),
                    cbClsExtra: 0,
                    cbWndExtra: 0,
                    hInstance: instance,
                    hIcon: null_mut(),
                    hCursor: null_mut(),
                    hbrBackground: null_mut(),
                    lpszMenuName: null(),
                    lpszClassName: class_name.as_ptr(),
                    hIconSm: null_mut(),
                };
                if RegisterClassExW(&window_class) == 0 && GetLastError() != 1410 {
                    let _ = ready_tx.send(Err(anyhow::anyhow!("无法注册原生控制窗口")));
                    return;
                }

                let helper = Box::new(HelperWindow {
                    hwnd: null_mut(),
                    store,
                    sender: helper_sender.clone(),
                    icon: LoadIconW(instance, 1 as *const u16),
                    tray_added: false,
                });
                let helper_ptr = Box::into_raw(helper);
                let hwnd = CreateWindowExW(
                    0,
                    class_name.as_ptr(),
                    title.as_ptr(),
                    0,
                    0,
                    0,
                    0,
                    0,
                    null_mut(),
                    null_mut(),
                    instance,
                    helper_ptr as *const c_void,
                );
                if hwnd.is_null() {
                    drop(Box::from_raw(helper_ptr));
                    let _ = ready_tx.send(Err(anyhow::anyhow!("无法创建原生控制窗口")));
                    return;
                }
                HELPER_HWND.store(hwnd as isize, Ordering::SeqCst);
                thread_hwnd.store(hwnd as isize, Ordering::SeqCst);

                let hook_result = install_keyboard_hook(hwnd);
                let _ = ready_tx.send(hook_result);

                let mut message: MSG = zeroed();
                while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            })
            .context("启动粘贴目标与托盘线程失败")?;

        let ready = ready_rx
            .recv_timeout(Duration::from_secs(3))
            .context("原生控制窗口启动超时")?;
        ready?;

        Ok(Self {
            events,
            sender,
            hwnd: hwnd_slot,
        })
    }

    pub fn paste_target() -> HWND {
        PASTE_TARGET.load(Ordering::SeqCst) as HWND
    }

    pub fn shutdown(&self) {
        let hwnd = self.hwnd.load(Ordering::SeqCst) as HWND;
        if !hwnd.is_null() {
            unsafe {
                PostMessageW(hwnd, WM_CLOSE, 0, 0);
            }
        }
        let hook_thread = HOOK_THREAD_ID.swap(0, Ordering::SeqCst);
        if hook_thread != 0 {
            unsafe {
                PostThreadMessageW(hook_thread, WM_CLOSE, 0, 0);
            }
        }
    }
}

pub fn mark_panel_open(open: bool) {
    PANEL_OPEN.store(open, Ordering::SeqCst);
    FOREGROUND_LOST_SENT.store(false, Ordering::SeqCst);
    if open {
        PANEL_OPENED_AT.store(unix_millis(), Ordering::SeqCst);
    }
}

pub fn begin_window_drag(hwnd: HWND) {
    unsafe {
        ReleaseCapture();
        SendMessageW(hwnd, WM_NCLBUTTONDOWN, HTCAPTION as WPARAM, 0);
    }
}

fn unix_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

struct HelperWindow {
    hwnd: HWND,
    store: SharedStore,
    sender: Sender<AppEvent>,
    icon: HICON,
    tray_added: bool,
}

unsafe fn add_tray_icon(helper: &mut HelperWindow) {
    let mut data = tray_data(helper.hwnd, helper.icon);
    put_text(&mut data.szTip, "PasteFlow · Win+V 剪贴板");
    helper.tray_added = Shell_NotifyIconW(NIM_ADD, &data) != 0;
}

unsafe fn show_tray_menu(helper: &mut HelperWindow) {
    let menu = CreatePopupMenu();
    if menu.is_null() {
        return;
    }
    AppendMenuW(menu, MF_STRING, MENU_OPEN, wide("打开 PasteFlow").as_ptr());
    AppendMenuW(menu, MF_STRING, MENU_SETTINGS, wide("设置").as_ptr());
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    AppendMenuW(menu, MF_STRING, MENU_EXIT, wide("退出").as_ptr());
    let mut point: POINT = zeroed();
    GetCursorPos(&mut point);
    let previous_target = GetForegroundWindow();
    SetForegroundWindow(helper.hwnd);
    let command = TrackPopupMenu(
        menu,
        TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
        point.x,
        point.y,
        0,
        helper.hwnd,
        null(),
    ) as usize;
    DestroyMenu(menu);
    PostMessageW(helper.hwnd, 0, 0, 0);
    match command {
        MENU_OPEN => send_show_panel_for(helper, previous_target),
        MENU_SETTINGS => {
            let _ = helper.sender.send_blocking(AppEvent::ShowSettings);
        }
        MENU_EXIT => {
            let _ = helper.sender.send_blocking(AppEvent::Quit);
        }
        _ => {}
    }
}

fn send_show_panel(helper: &mut HelperWindow) {
    send_show_panel_for(helper, unsafe { GetForegroundWindow() });
}

fn send_show_panel_for(helper: &mut HelperWindow, target_window: HWND) {
    let target = target_window as isize;
    if target != 0 && target != HELPER_HWND.load(Ordering::SeqCst) {
        PASTE_TARGET.store(target, Ordering::SeqCst);
    }
    let (x, y) = popup_position(target_window);
    let _ = helper.sender.send_blocking(AppEvent::ShowPanel { x, y });
}

fn popup_position(target_window: HWND) -> (f32, f32) {
    const WIDTH: f32 = 420.0;
    const HEIGHT: f32 = 640.0;
    unsafe {
        let mut cursor: POINT = zeroed();
        GetCursorPos(&mut cursor);
        let monitor = MonitorFromPoint(cursor, 2);
        let mut info: MONITORINFO = zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        let dpi = if target_window.is_null() {
            GetDpiForSystem()
        } else {
            GetDpiForWindow(target_window)
        }
        .max(96) as f32;
        let scale = 96.0 / dpi;
        if GetMonitorInfoW(monitor, &mut info) != 0 {
            let left = info.rcWork.left as f32 * scale;
            let top = info.rcWork.top as f32 * scale;
            let right = info.rcWork.right as f32 * scale;
            let bottom = info.rcWork.bottom as f32 * scale;
            let cursor_x = cursor.x as f32 * scale;
            let cursor_y = cursor.y as f32 * scale;
            let gap = 18.0;
            let margin = 8.0;
            let max_x = (right - WIDTH - margin).max(left + margin);
            let max_y = (bottom - HEIGHT - margin).max(top + margin);
            let x = (cursor_x - WIDTH / 2.0).clamp(left + margin, max_x);
            let y = if cursor_y + gap + HEIGHT <= bottom - margin {
                cursor_y + gap
            } else {
                cursor_y - HEIGHT - gap
            }
            .clamp(top + margin, max_y);
            (x, y)
        } else {
            (
                (cursor.x as f32 * scale - WIDTH / 2.0).max(8.0),
                (cursor.y as f32 * scale - HEIGHT - 18.0).max(8.0),
            )
        }
    }
}

unsafe extern "system" fn control_window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_NCCREATE {
        let create = lparam as *const CREATESTRUCTW;
        if !create.is_null() {
            SetWindowLongPtrW(hwnd, -21, (*create).lpCreateParams as isize);
        }
        return DefWindowProcW(hwnd, message, wparam, lparam);
    }
    let pointer = GetWindowLongPtrW(hwnd, -21) as *mut HelperWindow;
    if pointer.is_null() {
        return DefWindowProcW(hwnd, message, wparam, lparam);
    }
    let helper = &mut *pointer;
    match message {
        WM_CREATE => {
            helper.hwnd = hwnd;
            AddClipboardFormatListener(hwnd);
            add_tray_icon(helper);
            SetTimer(hwnd, FOREGROUND_TIMER_ID, FOREGROUND_TIMER_MS, None);
            0
        }
        WM_CLIPBOARDUPDATE => {
            if !helper.store.take_ignore_next_clipboard() && !helper.store.capture_paused() {
                if let Ok(Some(clip)) = clipboard::capture(hwnd) {
                    if let Ok(id) = helper.store.capture(&clip) {
                        let _ = helper.sender.send_blocking(AppEvent::ClipboardChanged(id));
                    }
                }
            }
            0
        }
        WM_APP_HOTKEY => {
            // Never inject input from inside WH_KEYBOARD_LL. Doing so can
            // exceed Windows' low-level hook timeout and let the native
            // Win+V handler run. The hook now returns immediately; the
            // control-window thread emits the harmless chord marker.
            inject_chord_marker();
            send_show_panel(helper);
            0
        }
        WM_APP_SECOND_INSTANCE => {
            send_show_panel(helper);
            0
        }
        WM_APP_OPEN_SETTINGS => {
            let _ = helper.sender.send_blocking(AppEvent::ShowSettings);
            0
        }
        WM_APP_TRAY => {
            let mouse = lparam as u32;
            if mouse == 0x0202 || mouse == 0x0205 {
                show_tray_menu(helper);
            } else if mouse == 0x0201 {
                send_show_panel(helper);
            }
            0
        }
        WM_TIMER if wparam == FOREGROUND_TIMER_ID => {
            if PANEL_OPEN.load(Ordering::SeqCst)
                && unix_millis().saturating_sub(PANEL_OPENED_AT.load(Ordering::SeqCst)) >= 180
            {
                let foreground = GetForegroundWindow();
                let mut process_id = 0u32;
                if !foreground.is_null() {
                    GetWindowThreadProcessId(foreground, &mut process_id);
                }
                if process_id != GetCurrentProcessId() {
                    if !FOREGROUND_LOST_SENT.swap(true, Ordering::SeqCst) {
                        let _ = helper.sender.send_blocking(AppEvent::ForegroundLost);
                    }
                } else {
                    FOREGROUND_LOST_SENT.store(false, Ordering::SeqCst);
                }
            }
            0
        }
        WM_CLOSE => {
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            if helper.tray_added {
                let data = tray_data(hwnd, helper.icon);
                Shell_NotifyIconW(NIM_DELETE, &data);
                helper.tray_added = false;
            }
            RemoveClipboardFormatListener(hwnd);
            KillTimer(hwnd, FOREGROUND_TIMER_ID);
            HELPER_HWND.store(0, Ordering::SeqCst);
            PostQuitMessage(0);
            0
        }
        WM_NCDESTROY => {
            SetWindowLongPtrW(hwnd, -21, 0);
            let result = DefWindowProcW(hwnd, message, wparam, lparam);
            drop(Box::from_raw(pointer));
            result
        }
        _ => DefWindowProcW(hwnd, message, wparam, lparam),
    }
}

fn tray_data(hwnd: HWND, icon: HICON) -> NOTIFYICONDATAW {
    let mut data: NOTIFYICONDATAW = unsafe { zeroed() };
    data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = hwnd;
    data.uID = 1;
    data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    data.uCallbackMessage = WM_APP_TRAY;
    data.hIcon = icon;
    data
}

#[derive(Debug, Default)]
struct HotkeyState {
    left_win: bool,
    right_win: bool,
    v_down: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum HotkeyAction {
    Pass,
    SwallowV,
    TriggerAndSwallowV,
}

impl HotkeyState {
    fn feed(&mut self, key: u32, down: bool, other_modifier: bool) -> HotkeyAction {
        match key {
            0x5B if down => self.left_win = true,
            0x5B => self.left_win = false,
            0x5C if down => self.right_win = true,
            0x5C => self.right_win = false,
            0x56 if down => {
                let win_down = self.left_win || self.right_win;
                if win_down && !other_modifier {
                    let first = !self.v_down;
                    self.v_down = true;
                    return if first {
                        HotkeyAction::TriggerAndSwallowV
                    } else {
                        HotkeyAction::SwallowV
                    };
                }
            }
            0x56 => self.v_down = false,
            _ => {}
        }
        HotkeyAction::Pass
    }
}

unsafe extern "system" fn keyboard_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        let event =
            &*(lparam as *const windows_sys::Win32::UI::WindowsAndMessaging::KBDLLHOOKSTRUCT);
        if event.dwExtraInfo != PASTEFLOW_INPUT_MARKER {
            let down = matches!(wparam as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
            let up = matches!(wparam as u32, WM_KEYUP | WM_SYSKEYUP);
            let other_modifier = GetAsyncKeyState(0x11) < 0
                || GetAsyncKeyState(0x12) < 0
                || GetAsyncKeyState(0x10) < 0;
            thread_local! {
                static STATE: std::cell::RefCell<HotkeyState> = std::cell::RefCell::new(HotkeyState::default());
            }
            let action = STATE.with(|state| {
                state
                    .borrow_mut()
                    .feed(event.vkCode, down && !up, other_modifier)
            });
            match action {
                HotkeyAction::Pass => {}
                HotkeyAction::SwallowV => return 1,
                HotkeyAction::TriggerAndSwallowV => {
                    let hwnd = HELPER_HWND.load(Ordering::SeqCst) as HWND;
                    if !hwnd.is_null() {
                        PostMessageW(hwnd, WM_APP_HOTKEY, 0, 0);
                    }
                    return 1;
                }
            }
        }
    }
    CallNextHookEx(null_mut(), code, wparam, lparam)
}

fn inject_chord_marker() {
    let inputs = [key_input(0xA2, false), key_input(0xA2, true)];
    unsafe {
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            size_of::<INPUT>() as i32,
        );
    }
}

fn key_input(vk: u16, up: bool) -> INPUT {
    unsafe {
        let mut input: INPUT = zeroed();
        input.r#type = INPUT_KEYBOARD;
        input.Anonymous.ki = KEYBDINPUT {
            wVk: vk,
            wScan: 0,
            dwFlags: if up { KEYEVENTF_KEYUP } else { 0 },
            time: 0,
            dwExtraInfo: PASTEFLOW_INPUT_MARKER,
        };
        input
    }
}

fn install_keyboard_hook(hwnd: HWND) -> Result<()> {
    use windows_sys::Win32::UI::WindowsAndMessaging::SetWindowsHookExW;
    let (ready_tx, ready_rx) = mpsc::channel();
    thread::Builder::new()
        .name("pasteflow-win-v-hook".into())
        .spawn(move || unsafe {
            HOOK_THREAD_ID.store(
                windows_sys::Win32::System::Threading::GetCurrentThreadId(),
                Ordering::SeqCst,
            );
            let hook = SetWindowsHookExW(13, Some(keyboard_hook), GetModuleHandleW(null()), 0);
            if hook.is_null() {
                let _ = ready_tx.send(false);
                return;
            }
            let _ = ready_tx.send(true);
            let mut message: MSG = zeroed();
            while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {}
            UnhookWindowsHookEx(hook);
        })
        .context("启动 Win+V 键盘监听线程失败")?;
    if !ready_rx
        .recv_timeout(Duration::from_secs(3))
        .unwrap_or(false)
    {
        anyhow::bail!("无法安装 Win+V 键盘监听；请检查安全软件是否拦截了低级键盘钩子");
    }
    HELPER_HWND.store(hwnd as isize, Ordering::SeqCst);
    Ok(())
}

pub fn acquire_single_instance() -> Result<Option<HANDLE>> {
    let name = wide(MUTEX_NAME);
    let handle = unsafe { CreateMutexW(null(), 0, name.as_ptr()) };
    if handle.is_null() {
        anyhow::bail!("无法创建 PasteFlow 单实例互斥量");
    }
    let already_running = unsafe { GetLastError() } == 183;
    Ok((!already_running).then_some(handle))
}

pub fn signal_existing_instance() {
    let class_name = wide(CONTROL_CLASS);
    for _ in 0..30 {
        let hwnd = unsafe { FindWindowW(class_name.as_ptr(), null()) };
        if !hwnd.is_null() {
            unsafe {
                PostMessageW(hwnd, WM_APP_SECOND_INSTANCE, 0, 0);
            }
            return;
        }
        thread::sleep(Duration::from_millis(100));
    }
}

pub fn set_shortcut_mode(store: &SharedStore, replace_native: bool) -> Result<()> {
    if replace_native {
        if store.setting(SAVED_MARKER).as_deref() != Some("1") {
            let history = read_clipboard_dword(HISTORY_VALUE)?;
            let cloud = read_clipboard_dword(CLOUD_VALUE)?;
            store.set_setting(SAVED_HISTORY, &encode_original(history))?;
            store.set_setting(SAVED_CLOUD, &encode_original(cloud))?;
            store.set_setting(SAVED_MARKER, "1")?;
        }
        write_clipboard_dword(HISTORY_VALUE, 0)?;
        write_clipboard_dword(CLOUD_VALUE, 0)?;
        store.set_setting(SETTING_SHORTCUT_MODE, SHORTCUT_MODE_REPLACE)?;
    } else {
        if store.setting(SAVED_MARKER).as_deref() == Some("1") {
            restore_clipboard_dword(
                HISTORY_VALUE,
                store.setting(SAVED_HISTORY).as_deref().unwrap_or("missing"),
            )?;
            restore_clipboard_dword(
                CLOUD_VALUE,
                store.setting(SAVED_CLOUD).as_deref().unwrap_or("missing"),
            )?;
            store.set_setting(SAVED_HISTORY, "")?;
            store.set_setting(SAVED_CLOUD, "")?;
            store.set_setting(SAVED_MARKER, "0")?;
        }
        store.set_setting(SETTING_SHORTCUT_MODE, SHORTCUT_MODE_ISOLATE)?;
    }
    Ok(())
}

pub fn enforce_shortcut_mode(store: &SharedStore) -> Result<()> {
    if store.setting(SETTING_SHORTCUT_MODE).as_deref() == Some(SHORTCUT_MODE_REPLACE) {
        set_shortcut_mode(store, true)?;
    }
    Ok(())
}

fn encode_original(value: Option<u32>) -> String {
    value
        .map(|value| value.to_string())
        .unwrap_or_else(|| "missing".into())
}

fn restore_clipboard_dword(name: &str, original: &str) -> Result<()> {
    if original == "missing" {
        delete_clipboard_value(name)
    } else {
        let value = original
            .parse::<u32>()
            .with_context(|| format!("无效的系统剪贴板设置快照：{original}"))?;
        write_clipboard_dword(name, value)
    }
}

fn read_clipboard_dword(name: &str) -> Result<Option<u32>> {
    let path = wide(CLIPBOARD_SETTINGS_KEY);
    let name = wide(name);
    let mut key: HKEY = null_mut();
    let status = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            path.as_ptr(),
            0,
            KEY_QUERY_VALUE,
            &mut key,
        )
    };
    if status == 2 {
        return Ok(None);
    }
    if status != 0 {
        anyhow::bail!("无法读取 Windows 剪贴板设置（错误 {status}）");
    }
    let mut kind = 0u32;
    let mut value = 0u32;
    let mut bytes = size_of::<u32>() as u32;
    let status = unsafe {
        RegQueryValueExW(
            key,
            name.as_ptr(),
            null_mut(),
            &mut kind,
            &mut value as *mut u32 as *mut u8,
            &mut bytes,
        )
    };
    unsafe {
        RegCloseKey(key);
    }
    if status == 2 {
        return Ok(None);
    }
    if status != 0 || kind != REG_DWORD {
        anyhow::bail!("Windows 剪贴板设置格式异常（错误 {status}）");
    }
    Ok(Some(value))
}

fn write_clipboard_dword(name: &str, value: u32) -> Result<()> {
    let path = wide(CLIPBOARD_SETTINGS_KEY);
    let name = wide(name);
    let mut key: HKEY = null_mut();
    let mut disposition = 0u32;
    let status = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            path.as_ptr(),
            0,
            null_mut(),
            0,
            KEY_SET_VALUE,
            null(),
            &mut key,
            &mut disposition,
        )
    };
    if status != 0 {
        anyhow::bail!("无法打开 Windows 剪贴板设置（错误 {status}）");
    }
    let status = unsafe {
        RegSetValueExW(
            key,
            name.as_ptr(),
            0,
            REG_DWORD,
            &value as *const u32 as *const u8,
            size_of::<u32>() as u32,
        )
    };
    unsafe {
        RegCloseKey(key);
    }
    if status != 0 {
        anyhow::bail!("无法修改 Windows 剪贴板设置（错误 {status}）");
    }
    Ok(())
}

fn delete_clipboard_value(name: &str) -> Result<()> {
    let path = wide(CLIPBOARD_SETTINGS_KEY);
    let name = wide(name);
    let mut key: HKEY = null_mut();
    let status =
        unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, path.as_ptr(), 0, KEY_SET_VALUE, &mut key) };
    if status == 2 {
        return Ok(());
    }
    if status != 0 {
        anyhow::bail!("无法打开 Windows 剪贴板设置（错误 {status}）");
    }
    let status = unsafe { RegDeleteValueW(key, name.as_ptr()) };
    unsafe {
        RegCloseKey(key);
    }
    if status != 0 && status != 2 {
        anyhow::bail!("无法恢复 Windows 剪贴板设置（错误 {status}）");
    }
    Ok(())
}

pub fn startup_enabled() -> bool {
    let path = wide(STARTUP_KEY);
    let name = wide(STARTUP_VALUE);
    let mut key: HKEY = null_mut();
    unsafe {
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            path.as_ptr(),
            0,
            KEY_QUERY_VALUE,
            &mut key,
        ) != 0
        {
            return false;
        }
        let mut kind = 0;
        let mut bytes = 0;
        let status = RegQueryValueExW(
            key,
            name.as_ptr(),
            null_mut(),
            &mut kind,
            null_mut(),
            &mut bytes,
        );
        RegCloseKey(key);
        status == 0 && bytes > 0
    }
}

pub fn set_startup(enabled: bool) -> Result<()> {
    let path = wide(STARTUP_KEY);
    let name = wide(STARTUP_VALUE);
    let mut key: HKEY = null_mut();
    let status =
        unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, path.as_ptr(), 0, KEY_SET_VALUE, &mut key) };
    if status != 0 {
        anyhow::bail!("无法打开开机启动注册表项（错误 {status}）");
    }
    let status = if enabled {
        let exe = std::env::current_exe().context("无法定位当前程序")?;
        let command = wide(&format!("\"{}\" --background", exe.display()));
        unsafe {
            RegSetValueExW(
                key,
                name.as_ptr(),
                0,
                REG_SZ,
                command.as_ptr() as *const u8,
                (command.len() * 2) as u32,
            )
        }
    } else {
        unsafe { RegDeleteValueW(key, name.as_ptr()) }
    };
    unsafe {
        RegCloseKey(key);
    }
    if status != 0 && (enabled || status != 2) {
        anyhow::bail!("无法修改开机启动设置（错误 {status}）");
    }
    Ok(())
}

pub fn open_external(target: &str) -> Result<()> {
    let operation = wide("open");
    let target = wide(target);
    let result = unsafe {
        ShellExecuteW(
            null_mut(),
            operation.as_ptr(),
            target.as_ptr(),
            null(),
            null(),
            1,
        )
    } as isize;
    if result <= 32 {
        anyhow::bail!("系统无法打开链接（错误 {result}）");
    }
    Ok(())
}

pub fn show_native_message(title: &str, message: &str, error: bool) {
    let title = wide(title);
    let message = wide(message);
    unsafe {
        MessageBoxW(
            null_mut(),
            message.as_ptr(),
            title.as_ptr(),
            MB_OK
                | if error {
                    MB_ICONERROR
                } else {
                    MB_ICONINFORMATION
                },
        );
    }
}

pub fn run_update_check(sender: Sender<AppEvent>) {
    thread::spawn(move || {
        let result = updater::check().map_err(|error| error.to_string());
        let _ = sender.send_blocking(AppEvent::UpdateCheckFinished(result));
    });
}

pub fn run_update_download(sender: Sender<AppEvent>, update: AvailableUpdate) {
    thread::spawn(move || {
        let result = updater::download_and_stage(&update).map_err(|error| error.to_string());
        let _ = sender.send_blocking(AppEvent::UpdateDownloadFinished(result));
    });
}

pub fn paste_to_target(target: isize, delay: Duration) {
    if target == 0 {
        return;
    }
    thread::spawn(move || unsafe {
        thread::sleep(delay);
        SetForegroundWindow(target as HWND);
        thread::sleep(Duration::from_millis(35));
        let inputs = [
            key_input(0x11, false),
            key_input(0x56, false),
            key_input(0x56, true),
            key_input(0x11, true),
        ];
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            size_of::<INPUT>() as i32,
        );
    });
}

pub fn tune_popup_window(hwnd: HWND) {
    // GPUI removes the Windows 11 caption border for PopUp windows. Disable
    // DWM non-client rendering too, otherwise the rectangular shadow surface
    // can leak around the GPUI-rendered rounded corners.
    const DWMWA_NCRENDERING_POLICY: u32 = 2;
    const DWMNCRP_DISABLED: i32 = 1;
    let policy = DWMNCRP_DISABLED;
    let margins = MARGINS {
        cxLeftWidth: 0,
        cxRightWidth: 0,
        cyTopHeight: 0,
        cyBottomHeight: 0,
    };
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_NCRENDERING_POLICY,
            &policy as *const _ as *const c_void,
            size_of::<i32>() as u32,
        );
        DwmExtendFrameIntoClientArea(hwnd, &margins);
    }
}

fn put_text(buffer: &mut [u16], value: &str) {
    buffer.fill(0);
    let max = buffer.len().saturating_sub(1);
    for (slot, word) in buffer.iter_mut().take(max).zip(value.encode_utf16()) {
        *slot = word;
    }
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::{HotkeyAction, HotkeyState};

    #[test]
    fn win_v_triggers_once_and_never_swallows_windows_key() {
        let mut state = HotkeyState::default();
        assert_eq!(state.feed(0x5B, true, false), HotkeyAction::Pass);
        assert_eq!(
            state.feed(0x56, true, false),
            HotkeyAction::TriggerAndSwallowV
        );
        assert_eq!(state.feed(0x56, true, false), HotkeyAction::SwallowV);
        assert_eq!(state.feed(0x56, false, false), HotkeyAction::Pass);
        assert_eq!(state.feed(0x5B, false, false), HotkeyAction::Pass);
        assert_eq!(
            state.feed(0x56, true, false),
            HotkeyAction::Pass,
            "a normal V press works after the shortcut"
        );
    }

    #[test]
    fn modified_win_combinations_pass_through() {
        let mut state = HotkeyState::default();
        state.feed(0x5B, true, false);
        assert_eq!(state.feed(0x56, true, true), HotkeyAction::Pass);
        assert_eq!(state.feed(0x5B, false, false), HotkeyAction::Pass);
    }
}
