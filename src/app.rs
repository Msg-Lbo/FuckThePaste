use std::{
    ffi::c_void,
    mem::{size_of, zeroed},
    path::PathBuf,
    ptr::{null, null_mut},
    sync::{
        atomic::{AtomicBool, AtomicIsize, Ordering},
        Mutex, OnceLock,
    },
    thread,
    time::Duration,
};

use anyhow::{Context, Result};
use chrono::{DateTime, Local};
use windows_sys::Win32::{
    Foundation::{HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromWindow, UpdateWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    },
    System::{
        DataExchange::{AddClipboardFormatListener, RemoveClipboardFormatListener},
        LibraryLoader::GetModuleHandleW,
        Registry::{
            RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
            HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ,
        },
        Threading::CreateMutexW,
    },
    UI::{
        Controls::{
            LVCF_FMT, LVCF_TEXT, LVCF_WIDTH, LVCOLUMNW, LVIF_PARAM, LVIF_TEXT, LVIS_FOCUSED,
            LVIS_SELECTED, LVITEMW, LVM_DELETEALLITEMS, LVM_GETNEXTITEM, LVM_INSERTCOLUMNW,
            LVM_INSERTITEMW, LVM_SETEXTENDEDLISTVIEWSTYLE, LVM_SETITEMSTATE, LVM_SETITEMTEXTW,
            LVNI_SELECTED, NMHDR, NMITEMACTIVATE, NM_DBLCLK, NM_RCLICK, NM_RETURN,
        },
        Input::KeyboardAndMouse::{
            GetAsyncKeyState, GetFocus, SendInput, INPUT, INPUT_KEYBOARD, KEYBDINPUT,
            KEYEVENTF_KEYUP, VK_CONTROL, VK_V,
        },
        Shell::{
            Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD,
            NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
        },
        WindowsAndMessaging::{
            AppendMenuW, CallNextHookEx, CreateAcceleratorTableW, CreatePopupMenu, CreateWindowExW,
            DefWindowProcW, DestroyAcceleratorTable, DestroyMenu, DestroyWindow, DispatchMessageW,
            FindWindowW, GetClientRect, GetCursorPos, GetDlgItem, GetForegroundWindow, GetMessageW,
            GetSystemMetrics, GetWindowLongPtrW, GetWindowRect, GetWindowTextLengthW,
            GetWindowTextW, IsDialogMessageW, IsWindowVisible, LoadCursorW, LoadIconW, MessageBoxW,
            MoveWindow, PostMessageW, PostQuitMessage, RegisterClassExW, SendMessageW,
            SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, SetWindowTextW, ShowWindow,
            TrackPopupMenu, TranslateAcceleratorW, TranslateMessage, UnhookWindowsHookEx, ACCEL,
            CREATESTRUCTW, FCONTROL, FVIRTKEY, HICON, HMENU, HWND_TOP, IDC_ARROW, IDI_APPLICATION,
            MB_ICONERROR, MB_ICONINFORMATION, MB_ICONQUESTION, MB_OK, MB_YESNO, MF_CHECKED,
            MF_SEPARATOR, MF_STRING, MF_UNCHECKED, MSG, SC_MINIMIZE, SWP_NOSIZE, SWP_SHOWWINDOW,
            SW_HIDE, SW_SHOWNORMAL, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_APP, WM_CLOSE,
            WM_COMMAND, WM_CONTEXTMENU, WM_CREATE, WM_DESTROY, WM_KEYDOWN, WM_KEYUP, WM_NCCREATE,
            WM_NCDESTROY, WM_NOTIFY, WM_SIZE, WM_SYSCOMMAND, WM_SYSKEYDOWN, WM_SYSKEYUP,
            WNDCLASSEXW, WS_CHILD, WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
        },
    },
};

use crate::{
    clipboard,
    db::{unix_now, Database},
    models::{ClipItem, ClipRow},
    updater::{self, AvailableUpdate},
};

const CLASS_NAME: &str = "PasteFlow.MainWindow";
const APP_TITLE: &str = "PasteFlow · 剪贴板";
const WM_TRAY: u32 = WM_APP + 10;
const WM_SHOW_REQUEST: u32 = WM_APP + 11;
const WM_CLIPBOARD_CHANGED: u32 = WM_APP + 12;
const WM_UPDATE_EVENT: u32 = WM_APP + 13;

const ID_SEARCH: usize = 1001;
const ID_FILTER: usize = 1002;
const ID_LIST: usize = 1003;
const ID_STATUS: usize = 1004;
const ID_FAVORITE: usize = 1010;
const ID_PIN: usize = 1011;
const ID_DELETE: usize = 1012;
const ID_CLEAR: usize = 1013;
const ID_UPDATE: usize = 1014;
const ID_ACCEL_COPY: usize = 1020;
const ID_ACCEL_SEARCH: usize = 1021;

const CM_PASTE: usize = 2001;
const CM_COPY: usize = 2002;
const CM_FAVORITE: usize = 2003;
const CM_PIN: usize = 2004;
const CM_DELETE: usize = 2005;
const CM_OPEN: usize = 2101;
const CM_STARTUP: usize = 2102;
const CM_CHECK_UPDATE: usize = 2103;
const CM_EXIT: usize = 2104;

const STARTUP_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const STARTUP_VALUE: &str = "PasteFlow";

static HOTKEY_HWND: AtomicIsize = AtomicIsize::new(0);
static WIN_DOWN: AtomicBool = AtomicBool::new(false);
static V_DOWN: AtomicBool = AtomicBool::new(false);
static SWALLOW_WIN_UP: AtomicBool = AtomicBool::new(false);

static UPDATE_EVENTS: OnceLock<Mutex<Vec<UpdateEvent>>> = OnceLock::new();

enum UpdateEvent {
    Checked(Result<Option<AvailableUpdate>, String>),
    Downloaded(Result<PathBuf, String>),
    AutoFound(AvailableUpdate),
}

pub struct App {
    hwnd: HWND,
    db: Database,
    search: HWND,
    filter: HWND,
    list: HWND,
    status: HWND,
    favorite_button: HWND,
    pin_button: HWND,
    delete_button: HWND,
    clear_button: HWND,
    update_button: HWND,
    font: isize,
    icon: isize,
    rows: Vec<ClipRow>,
    previous_foreground: HWND,
    tray_added: bool,
    ignore_next_clipboard: bool,
    quitting: bool,
    refreshing: bool,
    checking_update: bool,
    downloading_update: bool,
}

impl App {
    pub fn new(db: Database) -> Self {
        Self {
            hwnd: null_mut(),
            db,
            search: null_mut(),
            filter: null_mut(),
            list: null_mut(),
            status: null_mut(),
            favorite_button: null_mut(),
            pin_button: null_mut(),
            delete_button: null_mut(),
            clear_button: null_mut(),
            update_button: null_mut(),
            font: 0,
            icon: 0,
            rows: Vec::new(),
            previous_foreground: null_mut(),
            tray_added: false,
            ignore_next_clipboard: false,
            quitting: false,
            refreshing: false,
            checking_update: false,
            downloading_update: false,
        }
    }

    #[allow(clippy::manual_dangling_ptr)]
    unsafe fn on_create(&mut self, hwnd: HWND) -> Result<()> {
        self.hwnd = hwnd;
        let instance = GetModuleHandleW(null());
        self.font = make_font(16, 400);
        self.icon = LoadIconW(instance, 1 as *const u16) as isize;
        if self.icon == 0 {
            self.icon = LoadIconW(null_mut(), IDI_APPLICATION) as isize;
        }
        let class_edit = wide("EDIT");
        let class_combo = wide("COMBOBOX");
        let class_list = wide("SysListView32");
        let class_button = wide("BUTTON");
        let class_static = wide("STATIC");
        let empty = wide("");
        SendMessageW(hwnd, 0x0080, 0, self.icon as LPARAM);

        self.search = CreateWindowExW(
            0x00000200,
            class_edit.as_ptr(),
            empty.as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | 0x0080,
            0,
            0,
            0,
            0,
            hwnd,
            ID_SEARCH as HMENU,
            instance,
            null(),
        );
        self.filter = CreateWindowExW(
            0,
            class_combo.as_ptr(),
            empty.as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_VSCROLL | 0x0003,
            0,
            0,
            0,
            0,
            hwnd,
            ID_FILTER as HMENU,
            instance,
            null(),
        );
        self.list = CreateWindowExW(
            0x00000200,
            class_list.as_ptr(),
            empty.as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | 0x0001 | 0x0004 | 0x0008,
            0,
            0,
            0,
            0,
            hwnd,
            ID_LIST as HMENU,
            instance,
            null(),
        );
        self.favorite_button =
            self.make_button(class_button.as_ptr(), "☆ 收藏", ID_FAVORITE, instance);
        self.pin_button = self.make_button(class_button.as_ptr(), "置顶", ID_PIN, instance);
        self.delete_button = self.make_button(class_button.as_ptr(), "删除", ID_DELETE, instance);
        self.clear_button = self.make_button(class_button.as_ptr(), "清理", ID_CLEAR, instance);
        self.update_button =
            self.make_button(class_button.as_ptr(), "检查更新", ID_UPDATE, instance);
        self.status = CreateWindowExW(
            0,
            class_static.as_ptr(),
            empty.as_ptr(),
            WS_CHILD | WS_VISIBLE,
            0,
            0,
            0,
            0,
            hwnd,
            ID_STATUS as HMENU,
            instance,
            null(),
        );

        for control in [
            self.search,
            self.filter,
            self.list,
            self.status,
            self.favorite_button,
            self.pin_button,
            self.delete_button,
            self.clear_button,
            self.update_button,
        ] {
            SendMessageW(control, 0x0030, self.font as WPARAM, 1);
        }
        let cue = wide("搜索剪贴板内容…");
        SendMessageW(self.search, 0x1501, 1, cue.as_ptr() as LPARAM);
        for text in ["全部记录", "收藏", "置顶"] {
            let w = wide(text);
            SendMessageW(self.filter, 0x0143, 0, w.as_ptr() as LPARAM);
        }
        SendMessageW(self.filter, 0x014E, 0, 0);
        SendMessageW(
            self.list,
            LVM_SETEXTENDEDLISTVIEWSTYLE,
            0,
            0x00000001 | 0x00000020 | 0x00010000,
        );
        add_column(self.list, 0, "内容", 520);
        add_column(self.list, 1, "类型", 72);
        add_column(self.list, 2, "最近使用", 150);
        add_column(self.list, 3, "状态", 105);

        AddClipboardFormatListener(hwnd);
        self.add_tray_icon();
        self.layout();
        self.refresh(None);
        self.refresh_stats();
        self.start_auto_update_check();
        Ok(())
    }

    fn make_button(&self, class: *const u16, text: &str, id: usize, instance: *mut c_void) -> HWND {
        let text = wide(text);
        // SAFETY: called while the parent window is handling WM_CREATE.
        unsafe {
            CreateWindowExW(
                0,
                class,
                text.as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | 0x0001,
                0,
                0,
                0,
                0,
                self.hwnd,
                id as HMENU,
                instance,
                null(),
            )
        }
    }

    unsafe fn layout(&self) {
        if self.search.is_null() {
            return;
        }
        let mut rect: RECT = zeroed();
        GetClientRect(self.hwnd, &mut rect);
        let width = (rect.right - rect.left).max(760);
        let height = (rect.bottom - rect.top).max(500);
        let margin = 16;
        let filter_w = 126;
        let top_y = 16;
        let control_h = 32;
        MoveWindow(
            self.search,
            margin,
            top_y,
            width - margin * 2 - filter_w - 8,
            control_h,
            1,
        );
        MoveWindow(
            self.filter,
            width - margin - filter_w,
            top_y,
            filter_w,
            control_h,
            1,
        );
        let mut x = margin;
        for (button, button_w) in [
            (self.favorite_button, 92),
            (self.pin_button, 82),
            (self.delete_button, 82),
            (self.clear_button, 82),
            (self.update_button, 108),
        ] {
            MoveWindow(button, x, 60, button_w, 32, 1);
            x += button_w + 8;
        }
        MoveWindow(self.list, margin, 104, width - margin * 2, height - 150, 1);
        MoveWindow(self.status, margin, height - 34, width - margin * 2, 22, 1);
    }

    fn selected_id(&self) -> Option<i64> {
        // SAFETY: list is a live ListView control.
        let index = unsafe {
            SendMessageW(
                self.list,
                LVM_GETNEXTITEM,
                usize::MAX,
                LVNI_SELECTED as LPARAM,
            )
        };
        if index == -1 {
            None
        } else {
            self.rows.get(index as usize).map(|row| row.id)
        }
    }

    fn refresh(&mut self, select_id: Option<i64>) {
        if self.refreshing || self.list.is_null() {
            return;
        }
        self.refreshing = true;
        let query = window_text(self.search);
        // SAFETY: filter is a live ComboBox.
        let filter = unsafe { SendMessageW(self.filter, 0x0147, 0, 0) } as i64;
        match self.db.list(&query, filter, 5000) {
            Ok(rows) => {
                self.rows = rows;
                // SAFETY: list is a live ListView and all text buffers outlive each message.
                unsafe {
                    SendMessageW(self.list, LVM_DELETEALLITEMS, 0, 0);
                    for (index, row) in self.rows.iter().enumerate() {
                        insert_row(self.list, index, row);
                    }
                    let selected = select_id
                        .and_then(|id| self.rows.iter().position(|row| row.id == id))
                        .or_else(|| (!self.rows.is_empty()).then_some(0));
                    if let Some(index) = selected {
                        select_list_row(self.list, index);
                    }
                }
            }
            Err(error) => self.set_status(&format!("读取历史失败：{error}")),
        }
        self.refreshing = false;
    }

    fn refresh_stats(&self) {
        if let Ok((total, favorite, pinned)) = self.db.stats() {
            self.set_status(&format!(
                "{total} 条记录  ·  {favorite} 收藏  ·  {pinned} 置顶    Enter/双击：粘贴    Ctrl+C：仅复制    Esc：隐藏"
            ));
        }
    }

    fn set_status(&self, text: &str) {
        if !self.status.is_null() {
            let value = wide(text);
            // SAFETY: status is a live static control and value is null-terminated.
            unsafe {
                SetWindowTextW(self.status, value.as_ptr());
            }
        }
    }

    fn show_panel(&mut self, from_hotkey: bool) {
        if from_hotkey && unsafe { IsWindowVisible(self.hwnd) } == 0 {
            let foreground = unsafe { GetForegroundWindow() };
            if foreground != self.hwnd {
                self.previous_foreground = foreground;
            }
            let empty = wide("");
            let query = window_text(self.search);
            if !query.is_empty() {
                unsafe {
                    SetWindowTextW(self.search, empty.as_ptr());
                }
            }
            unsafe {
                SendMessageW(self.filter, 0x014E, 0, 0);
            }
            self.refresh(None);
        } else if self.previous_foreground.is_null() {
            let foreground = unsafe { GetForegroundWindow() };
            if foreground != self.hwnd {
                self.previous_foreground = foreground;
            }
        }
        self.position_popup();
        unsafe {
            ShowWindow(self.hwnd, SW_SHOWNORMAL);
            SetForegroundWindow(self.hwnd);
            SendMessageW(self.search, 0x00B1, 0, -1);
            SetForegroundWindow(self.hwnd);
        }
    }

    fn position_popup(&self) {
        unsafe {
            let monitor = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST);
            let mut info: MONITORINFO = zeroed();
            info.cbSize = size_of::<MONITORINFO>() as u32;
            let mut window_rect: RECT = zeroed();
            GetWindowRect(self.hwnd, &mut window_rect);
            let width = window_rect.right - window_rect.left;
            let height = window_rect.bottom - window_rect.top;
            let (left, top, right, bottom) = if GetMonitorInfoW(monitor, &mut info) != 0 {
                (
                    info.rcWork.left,
                    info.rcWork.top,
                    info.rcWork.right,
                    info.rcWork.bottom,
                )
            } else {
                (0, 0, GetSystemMetrics(0), GetSystemMetrics(1))
            };
            let x = left + ((right - left - width) / 2).max(0);
            let y = top + (((right - left) as f32 * 0.06) as i32).max(40);
            SetWindowPos(
                self.hwnd,
                HWND_TOP,
                x,
                y.min(bottom - height),
                width,
                height,
                SWP_NOSIZE | SWP_SHOWWINDOW,
            );
        }
    }

    fn hide_panel(&self) {
        unsafe {
            ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    fn paste_selected(&mut self) {
        let Some(id) = self.selected_id() else {
            return;
        };
        let Ok(Some(item)) = self.db.get(id) else {
            self.set_status("无法读取所选记录");
            return;
        };
        if let Err(error) = self.restore_clipboard(&item) {
            show_error(self.hwnd, "无法复制到剪贴板", &error.to_string());
            return;
        }
        let target = self.previous_foreground;
        self.hide_panel();
        if !target.is_null() && target != self.hwnd {
            unsafe {
                SetForegroundWindow(target);
            }
            thread::sleep(Duration::from_millis(70));
            send_paste();
        }
        let _ = self.db.touch(id);
        self.refresh(Some(id));
        self.refresh_stats();
    }

    fn copy_selected(&mut self) {
        let Some(id) = self.selected_id() else {
            return;
        };
        match self.db.get(id) {
            Ok(Some(item)) => {
                if let Err(error) = self.restore_clipboard(&item) {
                    show_error(self.hwnd, "无法复制到剪贴板", &error.to_string());
                } else {
                    let _ = self.db.touch(id);
                    self.refresh(Some(id));
                    self.set_status("已复制到剪贴板，没有自动粘贴");
                }
            }
            _ => self.set_status("无法读取所选记录"),
        }
    }

    fn restore_clipboard(&mut self, item: &ClipItem) -> Result<()> {
        self.ignore_next_clipboard = true;
        if let Err(error) = clipboard::write(self.hwnd, item) {
            self.ignore_next_clipboard = false;
            return Err(error);
        }
        Ok(())
    }

    fn on_clipboard_update(&mut self) {
        if self.ignore_next_clipboard {
            self.ignore_next_clipboard = false;
            return;
        }
        match clipboard::capture(self.hwnd) {
            Ok(Some(clip)) => match self.db.capture(&clip) {
                Ok(id) => {
                    self.refresh(Some(id));
                    self.refresh_stats();
                }
                Err(error) => self.set_status(&format!("保存剪贴板失败：{error}")),
            },
            Ok(None) => {}
            Err(error) => {
                // Clipboard contention is expected; do not spam the UI.
                let _ = error;
            }
        }
    }

    fn toggle_selected(&mut self, favorite: bool) {
        let Some(id) = self.selected_id() else {
            return;
        };
        let Ok(Some(item)) = self.db.get(id) else {
            return;
        };
        let result = if favorite {
            self.db.set_favorite(id, !item.favorite)
        } else {
            self.db.set_pinned(id, !item.pinned)
        };
        if let Err(error) = result {
            show_error(self.hwnd, "更新记录失败", &error.to_string());
        } else {
            self.refresh(Some(id));
            self.refresh_stats();
        }
    }

    fn delete_selected(&mut self) {
        let Some(id) = self.selected_id() else {
            return;
        };
        if let Err(error) = self.db.delete(id) {
            show_error(self.hwnd, "删除失败", &error.to_string());
            return;
        }
        self.refresh(None);
        self.refresh_stats();
    }

    fn clear_unprotected(&mut self) {
        let question = wide("只清理未收藏且未置顶的记录，受保护内容不会删除。\n\n确定继续吗？");
        let title = wide("清理剪贴板历史");
        // SAFETY: both strings are null-terminated and parent is a live window.
        let answer = unsafe {
            MessageBoxW(
                self.hwnd,
                question.as_ptr(),
                title.as_ptr(),
                MB_YESNO | MB_ICONQUESTION,
            )
        };
        if answer != 6 {
            return;
        }
        match self.db.clear_unprotected() {
            Ok(count) => {
                self.refresh(None);
                self.refresh_stats();
                self.set_status(&format!("已清理 {count} 条未受保护记录"));
            }
            Err(error) => show_error(self.hwnd, "清理失败", &error.to_string()),
        }
    }

    fn add_tray_icon(&mut self) {
        let mut data = tray_data(self.hwnd, self.icon);
        put_text(&mut data.szTip, "PasteFlow · Win+V 剪贴板");
        // SAFETY: NOTIFYICONDATAW is initialized with a live window, icon, and buffers.
        let ok = unsafe { Shell_NotifyIconW(NIM_ADD, &data) } != 0;
        self.tray_added = ok;
    }

    fn show_tray_menu(&mut self) {
        // SAFETY: menu APIs are called on the main UI thread.
        unsafe {
            let menu = CreatePopupMenu();
            if menu.is_null() {
                return;
            }
            AppendMenuW(menu, MF_STRING, CM_OPEN, wide("打开剪贴板").as_ptr());
            AppendMenuW(menu, MF_SEPARATOR, 0, null());
            let startup = startup_enabled().unwrap_or(false);
            AppendMenuW(
                menu,
                MF_STRING | if startup { MF_CHECKED } else { MF_UNCHECKED },
                CM_STARTUP,
                wide("开机自动启动").as_ptr(),
            );
            AppendMenuW(menu, MF_STRING, CM_CHECK_UPDATE, wide("检查更新").as_ptr());
            AppendMenuW(menu, MF_SEPARATOR, 0, null());
            AppendMenuW(menu, MF_STRING, CM_EXIT, wide("退出 PasteFlow").as_ptr());
            let mut point: POINT = zeroed();
            GetCursorPos(&mut point);
            SetForegroundWindow(self.hwnd);
            let command = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
                point.x,
                point.y,
                0,
                self.hwnd,
                null(),
            ) as usize;
            DestroyMenu(menu);
            PostMessageW(self.hwnd, 0, 0, 0);
            if command != 0 {
                self.handle_command(command, 0);
            }
        }
    }

    fn show_balloon(&self, title: &str, message: &str) {
        if !self.tray_added {
            return;
        }
        let mut data = tray_data(self.hwnd, self.icon);
        data.uFlags = NIF_INFO;
        put_text(&mut data.szInfoTitle, title);
        put_text(&mut data.szInfo, message);
        data.dwInfoFlags = NIIF_INFO;
        // SAFETY: data contains valid null-terminated text buffers.
        unsafe {
            Shell_NotifyIconW(NIM_MODIFY, &data);
        }
    }

    fn toggle_startup(&self) {
        let enabled = startup_enabled().unwrap_or(false);
        let result = if enabled {
            set_startup(false)
        } else {
            set_startup(true)
        };
        if let Err(error) = result {
            show_error(self.hwnd, "无法修改开机启动", &error.to_string());
        } else {
            self.set_status(if enabled {
                "已关闭开机自动启动"
            } else {
                "已开启开机自动启动，下次登录 Windows 时会静默运行"
            });
        }
    }

    fn start_auto_update_check(&self) {
        if self
            .db
            .setting("auto_update_check")
            .ok()
            .flatten()
            .as_deref()
            == Some("0")
        {
            return;
        }
        let hwnd = self.hwnd as isize;
        thread::spawn(move || {
            thread::sleep(Duration::from_secs(6));
            if let Ok(Some(update)) = updater::check() {
                push_update_event(UpdateEvent::AutoFound(update));
                // The original UI may have exited during the delay.
                unsafe {
                    PostMessageW(hwnd as HWND, WM_UPDATE_EVENT, 0, 0);
                }
            }
        });
    }

    fn start_update_check(&mut self) {
        if self.checking_update || self.downloading_update {
            self.set_status("更新任务正在进行，请稍候…");
            return;
        }
        self.checking_update = true;
        self.set_status("正在连接 GitHub 检查更新…");
        let hwnd = self.hwnd as isize;
        thread::spawn(move || {
            let result = updater::check().map_err(|e| e.to_string());
            push_update_event(UpdateEvent::Checked(result));
            unsafe {
                PostMessageW(hwnd as HWND, WM_UPDATE_EVENT, 0, 0);
            }
        });
    }

    fn start_download(&mut self, update: AvailableUpdate) {
        self.downloading_update = true;
        self.set_status(&format!("正在下载并校验 v{}…", update.version));
        let hwnd = self.hwnd as isize;
        thread::spawn(move || {
            let result = updater::download_and_stage(&update).map_err(|e| e.to_string());
            push_update_event(UpdateEvent::Downloaded(result));
            unsafe {
                PostMessageW(hwnd as HWND, WM_UPDATE_EVENT, 0, 0);
            }
        });
    }

    fn process_update_events(&mut self) {
        let events = UPDATE_EVENTS
            .get()
            .and_then(|events| {
                events
                    .lock()
                    .ok()
                    .map(|mut queue| std::mem::take(&mut *queue))
            })
            .unwrap_or_default();
        for event in events {
            match event {
                UpdateEvent::Checked(Ok(Some(update))) => {
                    self.checking_update = false;
                    let message = format!(
                        "发现新版本 v{}\n\n{}\n\n是否下载并安装？安装时 PasteFlow 会自动重启。",
                        update.version,
                        updater_notes(&update.notes)
                    );
                    let title = wide("发现 PasteFlow 更新");
                    let message_w = wide(&message);
                    // SAFETY: both strings are null-terminated.
                    let answer = unsafe {
                        MessageBoxW(
                            self.hwnd,
                            message_w.as_ptr(),
                            title.as_ptr(),
                            MB_YESNO | MB_ICONQUESTION,
                        )
                    };
                    if answer == 6 {
                        self.start_download(update);
                    } else {
                        self.refresh_stats();
                    }
                }
                UpdateEvent::Checked(Ok(None)) => {
                    self.checking_update = false;
                    self.refresh_stats();
                    let message = format!("当前已是最新版本 v{}。", env!("CARGO_PKG_VERSION"));
                    show_info(self.hwnd, "PasteFlow 已是最新版本", &message);
                }
                UpdateEvent::Checked(Err(error)) => {
                    self.checking_update = false;
                    self.refresh_stats();
                    show_error(self.hwnd, "检查更新失败", &error);
                }
                UpdateEvent::Downloaded(Ok(staged)) => {
                    self.downloading_update = false;
                    self.set_status("更新已下载并通过 SHA-256 校验，正在重启…");
                    if let Err(error) = updater::launch_updater_and_exit(&staged) {
                        self.refresh_stats();
                        show_error(self.hwnd, "启动更新失败", &error.to_string());
                    } else {
                        self.quitting = true;
                        unsafe {
                            DestroyWindow(self.hwnd);
                        }
                    }
                }
                UpdateEvent::Downloaded(Err(error)) => {
                    self.downloading_update = false;
                    self.refresh_stats();
                    show_error(self.hwnd, "下载更新失败", &error);
                }
                UpdateEvent::AutoFound(update) => {
                    self.show_balloon(
                        "PasteFlow 有新版本",
                        &format!("v{} 已发布，右键托盘图标并选择“检查更新”。", update.version),
                    );
                }
            }
        }
    }

    fn handle_command(&mut self, id: usize, notification: u32) {
        match id & 0xFFFF {
            IDOK_VALUE => self.paste_selected(),
            IDCANCEL_VALUE => self.hide_panel(),
            ID_SEARCH if notification == 0x0300 => self.refresh(None),
            ID_FILTER if notification == 1 => self.refresh(None),
            ID_FAVORITE if notification == 0 => self.toggle_selected(true),
            ID_PIN if notification == 0 => self.toggle_selected(false),
            ID_DELETE if notification == 0 => self.delete_selected(),
            ID_CLEAR if notification == 0 => self.clear_unprotected(),
            ID_UPDATE if notification == 0 => self.start_update_check(),
            ID_ACCEL_COPY => self.copy_selected(),
            ID_ACCEL_SEARCH => unsafe {
                windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus(self.search);
            },
            CM_PASTE => self.paste_selected(),
            CM_COPY => self.copy_selected(),
            CM_FAVORITE => self.toggle_selected(true),
            CM_PIN => self.toggle_selected(false),
            CM_DELETE => self.delete_selected(),
            CM_OPEN => self.show_panel(false),
            CM_STARTUP => self.toggle_startup(),
            CM_CHECK_UPDATE => self.start_update_check(),
            CM_EXIT => {
                self.quitting = true;
                unsafe {
                    DestroyWindow(self.hwnd);
                }
            }
            _ => {}
        }
    }

    fn show_list_context_menu(&mut self) {
        let Some(index) = selected_list_index(self.list) else {
            return;
        };
        let _ = index;
        let menu = unsafe { CreatePopupMenu() };
        if menu.is_null() {
            return;
        }
        let mut point: POINT = unsafe { zeroed() };
        unsafe {
            GetCursorPos(&mut point);
            AppendMenuW(menu, MF_STRING, CM_PASTE, wide("粘贴到刚才的窗口").as_ptr());
            AppendMenuW(menu, MF_STRING, CM_COPY, wide("仅复制到剪贴板").as_ptr());
            AppendMenuW(menu, MF_SEPARATOR, 0, null());
            AppendMenuW(menu, MF_STRING, CM_FAVORITE, wide("切换收藏").as_ptr());
            AppendMenuW(menu, MF_STRING, CM_PIN, wide("切换置顶").as_ptr());
            AppendMenuW(menu, MF_STRING, CM_DELETE, wide("删除此记录").as_ptr());
            let command = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
                point.x,
                point.y,
                0,
                self.hwnd,
                null(),
            ) as usize;
            DestroyMenu(menu);
            if command != 0 {
                self.handle_command(command, 0);
            }
        }
    }
}

const IDOK_VALUE: usize = 1;
const IDCANCEL_VALUE: usize = 2;

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_NCCREATE {
        let create = lparam as *const CREATESTRUCTW;
        if !create.is_null() && !(*create).lpCreateParams.is_null() {
            SetWindowLongPtrW(hwnd, -21, (*create).lpCreateParams as isize);
        }
        return DefWindowProcW(hwnd, message, wparam, lparam);
    }
    let pointer = GetWindowLongPtrW(hwnd, -21) as *mut App;
    if pointer.is_null() {
        return DefWindowProcW(hwnd, message, wparam, lparam);
    }
    let app = &mut *pointer;
    match message {
        WM_CREATE => {
            if let Err(error) = app.on_create(hwnd) {
                show_error(hwnd, "PasteFlow 启动失败", &error.to_string());
                return -1;
            }
            0
        }
        WM_SIZE => {
            app.layout();
            0
        }
        WM_COMMAND => {
            let id = wparam & 0xFFFF;
            let notification = ((wparam >> 16) & 0xFFFF) as u32;
            app.handle_command(id, notification);
            0
        }
        WM_NOTIFY => {
            let header = lparam as *const NMHDR;
            if !header.is_null() && (*header).hwndFrom == app.list {
                match (*header).code {
                    NM_DBLCLK | NM_RETURN => app.paste_selected(),
                    NM_RCLICK => {
                        let item = lparam as *const NMITEMACTIVATE;
                        if !item.is_null() && (*item).iItem >= 0 {
                            select_list_row(app.list, (*item).iItem as usize);
                        }
                        app.show_list_context_menu();
                    }
                    _ => {}
                }
            }
            0
        }
        WM_CONTEXTMENU => {
            if wparam as HWND == app.list {
                app.show_list_context_menu();
                return 0;
            }
            DefWindowProcW(hwnd, message, wparam, lparam)
        }
        WM_CLOSE => {
            if app.quitting {
                DestroyWindow(hwnd);
            } else {
                app.hide_panel();
                app.set_status("PasteFlow 仍在系统托盘运行；按 Win+V 可再次打开");
            }
            0
        }
        WM_SYSCOMMAND if (wparam & 0xFFF0) == SC_MINIMIZE as usize => {
            app.hide_panel();
            0
        }
        WM_TRAY => {
            let mouse = lparam as u32;
            if mouse == 0x0202 || mouse == 0x0205 {
                app.show_tray_menu();
            } else if mouse == 0x0201 {
                app.show_panel(false);
            }
            0
        }
        WM_SHOW_REQUEST => {
            app.show_panel(true);
            0
        }
        WM_CLIPBOARD_CHANGED => {
            app.on_clipboard_update();
            0
        }
        0x031D => {
            app.on_clipboard_update();
            0
        }
        WM_UPDATE_EVENT => {
            app.process_update_events();
            0
        }
        WM_KEYDOWN => {
            if wparam == 0x1B {
                app.hide_panel();
                return 0;
            }
            DefWindowProcW(hwnd, message, wparam, lparam)
        }
        WM_DESTROY => {
            if app.tray_added {
                let data = tray_data(hwnd, app.icon);
                Shell_NotifyIconW(NIM_DELETE, &data);
                app.tray_added = false;
            }
            RemoveClipboardFormatListener(hwnd);
            if app.font != 0 {
                windows_sys::Win32::Graphics::Gdi::DeleteObject(app.font as *mut c_void);
            }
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

unsafe extern "system" fn keyboard_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        let event =
            &*(lparam as *const windows_sys::Win32::UI::WindowsAndMessaging::KBDLLHOOKSTRUCT);
        let message = wparam as u32;
        let down = message == WM_KEYDOWN || message == WM_SYSKEYDOWN;
        let up = message == WM_KEYUP || message == WM_SYSKEYUP;
        let injected = event.flags & 0x10 != 0;
        if !injected {
            if down && matches!(event.vkCode, 0x5B | 0x5C) {
                WIN_DOWN.store(true, Ordering::SeqCst);
            }
            if up && matches!(event.vkCode, 0x5B | 0x5C) {
                WIN_DOWN.store(false, Ordering::SeqCst);
                if SWALLOW_WIN_UP.swap(false, Ordering::SeqCst) {
                    return 1;
                }
            }
            if down && event.vkCode == VK_V as u32 {
                let modifiers = unsafe {
                    GetAsyncKeyState(VK_CONTROL as i32) < 0
                        || GetAsyncKeyState(0x12) < 0
                        || GetAsyncKeyState(0x10) < 0
                };
                if WIN_DOWN.load(Ordering::SeqCst) && !modifiers {
                    let first = !V_DOWN.swap(true, Ordering::SeqCst);
                    let hwnd = HOTKEY_HWND.load(Ordering::SeqCst) as HWND;
                    if first && !hwnd.is_null() {
                        SWALLOW_WIN_UP.store(true, Ordering::SeqCst);
                        PostMessageW(hwnd, WM_SHOW_REQUEST, 0, 0);
                    }
                    return 1;
                }
            }
            if up && event.vkCode == VK_V as u32 {
                V_DOWN.store(false, Ordering::SeqCst);
            }
        }
    }
    CallNextHookEx(null_mut(), code, wparam, lparam)
}

fn install_keyboard_hook() -> Result<()> {
    use windows_sys::Win32::UI::WindowsAndMessaging::SetWindowsHookExW;
    let _hook_thread = thread::spawn(|| unsafe {
        let hook = SetWindowsHookExW(13, Some(keyboard_hook), GetModuleHandleW(null()), 0);
        if hook.is_null() {
            HOTKEY_HWND.store(-1, Ordering::SeqCst);
            return;
        }
        HOTKEY_HWND.store(1, Ordering::SeqCst);
        let mut message: MSG = zeroed();
        while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        UnhookWindowsHookEx(hook);
        HOTKEY_HWND.store(0, Ordering::SeqCst);
    });
    thread::sleep(Duration::from_millis(80));
    if HOTKEY_HWND.load(Ordering::SeqCst) < 0 {
        anyhow::bail!("无法安装全局 Win+V 键盘监听")
    }
    Ok(())
}

pub fn set_hotkey_window(hwnd: HWND) {
    HOTKEY_HWND.store(hwnd as isize, Ordering::SeqCst);
}

pub fn run_message_loop(hwnd: HWND) -> i32 {
    let mut message: MSG = unsafe { zeroed() };
    let accelerators = [
        ACCEL {
            fVirt: FVIRTKEY | FCONTROL,
            key: b'C' as u16,
            cmd: ID_ACCEL_COPY as u16,
        },
        ACCEL {
            fVirt: FVIRTKEY | FCONTROL,
            key: b'F' as u16,
            cmd: ID_ACCEL_SEARCH as u16,
        },
    ];
    let accelerator_table =
        unsafe { CreateAcceleratorTableW(accelerators.as_ptr(), accelerators.len() as i32) };
    // SAFETY: standard Win32 message loop on the thread that created the window.
    unsafe {
        while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
            let copy_accelerator_allowed = message.message != WM_KEYDOWN
                || message.wParam != b'C' as usize
                || GetFocus() == GetDlgItem(hwnd, ID_LIST as i32);
            if !accelerator_table.is_null()
                && copy_accelerator_allowed
                && TranslateAcceleratorW(hwnd, accelerator_table, &message) != 0
            {
                continue;
            }
            if IsDialogMessageW(hwnd, &message) != 0 {
                continue;
            }
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        if !accelerator_table.is_null() {
            DestroyAcceleratorTable(accelerator_table);
        }
        message.wParam as i32
    }
}

pub fn register_window_class(instance: *mut c_void) -> Result<()> {
    let class_name = wide(CLASS_NAME);
    let cursor = unsafe { LoadCursorW(null_mut(), IDC_ARROW) };
    let class = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        style: 0x0002 | 0x0001 | 0x0020,
        lpfnWndProc: Some(window_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: instance,
        hIcon: null_mut(),
        hCursor: cursor,
        hbrBackground: (6 + 1) as *mut c_void,
        lpszMenuName: null(),
        lpszClassName: class_name.as_ptr(),
        hIconSm: null_mut(),
    };
    let atom = unsafe { RegisterClassExW(&class) };
    if atom == 0 {
        use windows_sys::Win32::Foundation::GetLastError;
        let code = unsafe { GetLastError() };
        if code != 1410 {
            anyhow::bail!("RegisterClassExW failed: {code}");
        }
    }
    Ok(())
}

pub fn create_main_window(instance: *mut c_void, app: *mut App, show: bool) -> Result<HWND> {
    let class_name = wide(CLASS_NAME);
    let title = wide(APP_TITLE);
    let style = 0x00CF_0000 | 0x0002_0000; // overlapped window, min/max, clip children
    let hwnd = unsafe {
        CreateWindowExW(
            0x0001_0000, // WS_EX_CONTROLPARENT enables dialog tab navigation
            class_name.as_ptr(),
            title.as_ptr(),
            style,
            0x8000,
            0,
            920,
            650,
            null_mut(),
            null_mut(),
            instance,
            app as *const c_void,
        )
    };
    if hwnd.is_null() {
        anyhow::bail!("CreateWindowExW failed");
    }
    set_hotkey_window(hwnd);
    let _ = install_keyboard_hook();
    if show {
        unsafe {
            ShowWindow(hwnd, SW_SHOWNORMAL);
            UpdateWindow(hwnd);
            SetForegroundWindow(hwnd);
        }
    }
    Ok(hwnd)
}

fn add_column(list: HWND, index: i32, label: &str, width: i32) {
    let mut text = wide(label);
    let mut column: LVCOLUMNW = unsafe { zeroed() };
    column.mask = LVCF_TEXT | LVCF_WIDTH | LVCF_FMT;
    column.fmt = 0x0000;
    column.cx = width;
    column.pszText = text.as_mut_ptr();
    unsafe {
        SendMessageW(
            list,
            LVM_INSERTCOLUMNW,
            index as WPARAM,
            &column as *const _ as LPARAM,
        );
    }
}

unsafe fn insert_row(list: HWND, index: usize, row: &ClipRow) {
    let mut first = wide(&row.preview);
    let mut item: LVITEMW = zeroed();
    item.mask = LVIF_TEXT | LVIF_PARAM;
    item.iItem = index as i32;
    item.iSubItem = 0;
    item.pszText = first.as_mut_ptr();
    item.cchTextMax = first.len() as i32;
    item.lParam = row.id as isize;
    SendMessageW(list, LVM_INSERTITEMW, 0, &item as *const _ as LPARAM);
    set_list_text(list, index, 1, kind_label(&row.kind));
    set_list_text(list, index, 2, &format_time(row.used_at));
    let mut flags = Vec::new();
    if row.pinned {
        flags.push("置顶");
    }
    if row.favorite {
        flags.push("★ 收藏");
    }
    if flags.is_empty() {
        flags.push("—");
    }
    set_list_text(list, index, 3, &flags.join(" · "));
}

unsafe fn set_list_text(list: HWND, index: usize, subitem: usize, value: &str) {
    let mut text = wide(value);
    let mut item: LVITEMW = zeroed();
    item.iItem = index as i32;
    item.iSubItem = subitem as i32;
    item.pszText = text.as_mut_ptr();
    item.cchTextMax = text.len() as i32;
    SendMessageW(list, LVM_SETITEMTEXTW, index, &item as *const _ as LPARAM);
}

unsafe fn select_list_row(list: HWND, index: usize) {
    let mut item: LVITEMW = zeroed();
    item.stateMask = LVIS_SELECTED | LVIS_FOCUSED;
    item.state = LVIS_SELECTED | LVIS_FOCUSED;
    SendMessageW(list, LVM_SETITEMSTATE, index, &item as *const _ as LPARAM);
    SendMessageW(list, 0x1013, index, 0); // LVM_ENSUREVISIBLE
    SendMessageW(list, 0x0100, index, 0); // LVM_SETSELECTIONMARK
}

fn selected_list_index(list: HWND) -> Option<usize> {
    let index = unsafe { SendMessageW(list, LVM_GETNEXTITEM, usize::MAX, LVNI_SELECTED as LPARAM) };
    (index >= 0).then_some(index as usize)
}

fn kind_label(kind: &str) -> &'static str {
    match kind {
        "text" => "文本",
        "image" => "图片",
        "files" => "文件",
        _ => "内容",
    }
}

fn format_time(timestamp: i64) -> String {
    let now = unix_now();
    let Some(datetime) = DateTime::from_timestamp(timestamp, 0) else {
        return "未知时间".into();
    };
    let local = datetime.with_timezone(&Local);
    if now.saturating_sub(timestamp) < 60 {
        "刚刚".into()
    } else if now.saturating_sub(timestamp) < 3600 {
        format!("{} 分钟前", (now - timestamp) / 60)
    } else if local.date_naive() == Local::now().date_naive() {
        local.format("今天 %H:%M").to_string()
    } else {
        local.format("%m-%d %H:%M").to_string()
    }
}

fn tray_data(hwnd: HWND, icon: isize) -> NOTIFYICONDATAW {
    let mut data: NOTIFYICONDATAW = unsafe { zeroed() };
    data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = hwnd;
    data.uID = 1;
    data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    data.uCallbackMessage = WM_TRAY;
    data.hIcon = icon as HICON;
    data
}

fn put_text(buffer: &mut [u16], value: &str) {
    buffer.fill(0);
    let max = buffer.len().saturating_sub(1);
    for (slot, word) in buffer.iter_mut().take(max).zip(value.encode_utf16()) {
        *slot = word;
    }
}

fn updater_notes(notes: &str) -> String {
    let clean = notes.trim();
    if clean.is_empty() {
        "此版本包含功能改进和稳定性修复。".into()
    } else {
        preview_text(clean, 500)
    }
}

fn preview_text(text: &str, limit: usize) -> String {
    let compact = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if compact.chars().count() <= limit {
        compact
    } else {
        format!("{}…", compact.chars().take(limit).collect::<String>())
    }
}

pub fn show_info(hwnd: HWND, title: &str, message: &str) {
    let title_w = wide(title);
    let message_w = wide(message);
    unsafe {
        MessageBoxW(
            hwnd,
            message_w.as_ptr(),
            title_w.as_ptr(),
            MB_OK | MB_ICONINFORMATION,
        );
    }
}

pub fn show_error(hwnd: HWND, title: &str, message: &str) {
    let title_w = wide(title);
    let message_w = wide(message);
    unsafe {
        MessageBoxW(
            hwnd,
            message_w.as_ptr(),
            title_w.as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
}

pub fn bring_existing_to_front() {
    let class_name = wide(CLASS_NAME);
    let hwnd = unsafe { FindWindowW(class_name.as_ptr(), null()) };
    if !hwnd.is_null() {
        unsafe {
            ShowWindow(hwnd, SW_SHOWNORMAL);
            SetForegroundWindow(hwnd);
        }
    }
}

pub fn acquire_single_instance() -> Result<Option<HANDLE>> {
    let name = wide("Local\\PasteFlow.SingleInstance");
    let handle = unsafe { CreateMutexW(null(), 0, name.as_ptr()) };
    if handle.is_null() {
        anyhow::bail!("CreateMutexW failed");
    }
    let already_running = unsafe { windows_sys::Win32::Foundation::GetLastError() } == 183;
    Ok((!already_running).then_some(handle))
}

fn window_text(hwnd: HWND) -> String {
    let length = unsafe { GetWindowTextLengthW(hwnd) };
    if length <= 0 {
        return String::new();
    }
    let mut buffer = vec![0u16; length as usize + 1];
    let copied = unsafe { GetWindowTextW(hwnd, buffer.as_mut_ptr(), buffer.len() as i32) };
    String::from_utf16_lossy(&buffer[..copied.max(0) as usize])
}

fn make_font(height: i32, weight: i32) -> isize {
    let face = wide("Microsoft YaHei UI");
    unsafe {
        windows_sys::Win32::Graphics::Gdi::CreateFontW(
            -height,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            1,
            0,
            0,
            5,
            0,
            face.as_ptr(),
        ) as isize
    }
}

fn send_paste() {
    let inputs = [
        key_input(VK_CONTROL, false),
        key_input(VK_V, false),
        key_input(VK_V, true),
        key_input(VK_CONTROL, true),
    ];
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
            dwExtraInfo: 0,
        };
        input
    }
}

fn startup_enabled() -> Result<bool> {
    let key = open_startup_key(KEY_QUERY_VALUE)?;
    let name = wide(STARTUP_VALUE);
    let mut kind = 0u32;
    let mut bytes = 0u32;
    let status = unsafe {
        RegQueryValueExW(
            key,
            name.as_ptr(),
            null_mut(),
            &mut kind,
            null_mut(),
            &mut bytes,
        )
    };
    unsafe {
        RegCloseKey(key);
    }
    Ok(status == 0 && bytes > 0)
}

fn set_startup(enabled: bool) -> Result<()> {
    let key = open_startup_key(KEY_SET_VALUE)?;
    let name = wide(STARTUP_VALUE);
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
        anyhow::bail!("注册表操作失败（错误 {status}）");
    }
    Ok(())
}

fn open_startup_key(access: u32) -> Result<HKEY> {
    let path = wide(STARTUP_KEY);
    let mut key: HKEY = null_mut();
    let status = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, path.as_ptr(), 0, access, &mut key) };
    if status != 0 {
        anyhow::bail!("无法打开开机启动注册表项（错误 {status}）");
    }
    Ok(key)
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

fn push_update_event(event: UpdateEvent) {
    let queue = UPDATE_EVENTS.get_or_init(|| Mutex::new(Vec::new()));
    if let Ok(mut queue) = queue.lock() {
        queue.push(event);
    }
}
