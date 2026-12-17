use std::{
    collections::HashMap,
    ffi::c_void,
    mem::{size_of, zeroed},
    path::PathBuf,
    ptr::{null, null_mut},
    sync::{
        atomic::{AtomicBool, AtomicIsize, Ordering},
        Mutex, OnceLock,
    },
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use chrono::{DateTime, Local};
use image::{imageops::FilterType, RgbaImage};
use windows_sys::Win32::{
    Foundation::{HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::{
        Dwm::DwmSetWindowAttribute,
        Gdi::{
            BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreatePen,
            CreateSolidBrush, DeleteDC, DeleteObject, DrawTextW, EndPaint, GetMonitorInfoW,
            InvalidateRect, MonitorFromPoint, RoundRect, ScreenToClient, SelectObject, SetBkColor,
            SetBkMode, SetTextColor, StretchDIBits, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS,
            HBRUSH, HDC, HFONT, HGDIOBJ, MONITORINFO, PS_SOLID, SRCCOPY, TRANSPARENT,
        },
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
        Controls::SetWindowTheme,
        HiDpi::GetDpiForWindow,
        Input::KeyboardAndMouse::{
            GetAsyncKeyState, GetFocus, SendInput, SetFocus, TrackMouseEvent, INPUT,
            INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, TRACKMOUSEEVENT, VK_CONTROL, VK_V,
        },
        Shell::{
            Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD,
            NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
        },
        WindowsAndMessaging::{
            AppendMenuW, CallNextHookEx, CreateAcceleratorTableW, CreatePopupMenu, CreateWindowExW,
            DefWindowProcW, DestroyAcceleratorTable, DestroyMenu, DestroyWindow, DispatchMessageW,
            FindWindowW, GetClientRect, GetCursorPos, GetForegroundWindow, GetMessageW,
            GetWindowLongPtrW, GetWindowTextLengthW, GetWindowTextW, IsDialogMessageW,
            IsWindowVisible, KillTimer, LoadCursorW, LoadIconW, MessageBoxW, PostMessageW,
            PostQuitMessage, RegisterClassExW, SendMessageW, SetForegroundWindow, SetTimer,
            SetWindowLongPtrW, SetWindowPos, SetWindowTextW, ShowWindow, TrackPopupMenu,
            TranslateAcceleratorW, TranslateMessage, UnhookWindowsHookEx, ACCEL, CREATESTRUCTW,
            FCONTROL, FVIRTKEY, HICON, HMENU, HTCAPTION, HTCLIENT, HWND_TOP, IDC_ARROW,
            IDI_APPLICATION, MB_ICONERROR, MB_ICONINFORMATION, MB_ICONQUESTION, MB_OK, MB_YESNO,
            MF_CHECKED, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, MSG, SWP_NOZORDER, SW_HIDE,
            SW_SHOWNORMAL, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_APP, WM_CLOSE,
            WM_COMMAND, WM_CREATE, WM_CTLCOLOREDIT, WM_DESTROY, WM_DPICHANGED, WM_KEYDOWN,
            WM_KEYUP, WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCCREATE, WM_NCDESTROY,
            WM_NCHITTEST, WM_PAINT, WM_RBUTTONUP, WM_SIZE, WM_SYSKEYDOWN, WM_SYSKEYUP, WM_TIMER,
            WNDCLASSEXW, WS_CHILD, WS_CLIPCHILDREN, WS_POPUP, WS_TABSTOP, WS_VISIBLE,
        },
    },
};

use crate::{
    clipboard,
    db::Database,
    models::{ClipItem, ClipRow},
    updater::{self, AvailableUpdate},
};

const CLASS_NAME: &str = "PasteFlow.MainWindow";
const APP_TITLE: &str = "PasteFlow";
const WM_TRAY: u32 = WM_APP + 10;
const WM_SHOW_REQUEST: u32 = WM_APP + 11;
const WM_UPDATE_EVENT: u32 = WM_APP + 13;
const WM_CLIPBOARDUPDATE: u32 = 0x031D;
const WM_MOUSELEAVE: u32 = 0x02A3;

const ID_SEARCH: usize = 1001;
const COMMAND_OK: usize = 1;
const COMMAND_CANCEL: usize = 2;
const ACCEL_COPY: usize = 1020;
const ACCEL_SEARCH: usize = 1021;

const MENU_PASTE: usize = 2001;
const MENU_COPY: usize = 2002;
const MENU_FAVORITE: usize = 2003;
const MENU_PIN: usize = 2004;
const MENU_DELETE: usize = 2005;
const MENU_SHORTCUTS: usize = 2006;
const MENU_CLEAR: usize = 2007;
const MENU_OPEN: usize = 2101;
const MENU_STARTUP: usize = 2102;
const MENU_UPDATE: usize = 2103;
const MENU_EXIT: usize = 2104;

const STARTUP_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const STARTUP_VALUE: &str = "PasteFlow";

const LOGICAL_WIDTH: i32 = 420;
const LOGICAL_HEIGHT: i32 = 640;
const HEADER_HEIGHT: i32 = 52;
const FILTER_Y: i32 = 104;
const FILTER_HEIGHT: i32 = 32;
const CONTENT_TOP: i32 = 148;
const FOOTER_HEIGHT: i32 = 38;
const CARD_MARGIN: i32 = 14;
const CARD_HEIGHT: i32 = 78;
const CARD_GAP: i32 = 8;
const FILTER_TABS: [(&str, i64); 5] = [
    ("全部", 0),
    ("收藏", 1),
    ("文本", 3),
    ("图片", 4),
    ("文件", 5),
];
const FILTER_WIDTHS: [i32; 5] = [58, 64, 58, 58, 58];
const FILTER_GAP: i32 = 6;

const GLYPH_PIN: &str = "\u{E718}";
const GLYPH_STAR_OUTLINE: &str = "\u{E734}";
const GLYPH_STAR_FILLED: &str = "\u{E735}";
const GLYPH_MORE: &str = "\u{E712}";
const GLYPH_SEARCH: &str = "\u{E721}";
const GLYPH_LINK: &str = "\u{E71B}";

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

#[derive(Clone)]
struct Thumbnail {
    width: i32,
    height: i32,
    bgra: Vec<u8>,
}

pub struct App {
    hwnd: HWND,
    db: Database,
    search: HWND,
    brand_font: HFONT,
    ui_font: HFONT,
    small_font: HFONT,
    icon_font: HFONT,
    edit_brush: HBRUSH,
    icon: HICON,
    dpi: i32,
    rows: Vec<ClipRow>,
    selected: Option<usize>,
    filter: i64,
    scroll_px: i32,
    hover_row: Option<usize>,
    hover_action: Option<(usize, u8)>,
    tracking_mouse: bool,
    thumbs: HashMap<i64, Thumbnail>,
    previous_foreground: HWND,
    tray_added: bool,
    ignore_next_clipboard: bool,
    quitting: bool,
    refreshing: bool,
    checking_update: bool,
    downloading_update: bool,
    toast: String,
    toast_until: Option<Instant>,
}

impl App {
    pub fn new(db: Database) -> Self {
        Self {
            hwnd: null_mut(),
            db,
            search: null_mut(),
            brand_font: null_mut(),
            ui_font: null_mut(),
            small_font: null_mut(),
            icon_font: null_mut(),
            edit_brush: null_mut(),
            icon: null_mut(),
            dpi: 96,
            rows: Vec::new(),
            selected: None,
            filter: 0,
            scroll_px: 0,
            hover_row: None,
            hover_action: None,
            tracking_mouse: false,
            thumbs: HashMap::new(),
            previous_foreground: null_mut(),
            tray_added: false,
            ignore_next_clipboard: false,
            quitting: false,
            refreshing: false,
            checking_update: false,
            downloading_update: false,
            toast: String::new(),
            toast_until: None,
        }
    }

    #[allow(clippy::manual_dangling_ptr)]
    unsafe fn on_create(&mut self, hwnd: HWND) -> Result<()> {
        self.hwnd = hwnd;
        self.dpi = GetDpiForWindow(hwnd).max(96) as i32;
        let instance = GetModuleHandleW(null());
        SetWindowPos(
            hwnd,
            HWND_TOP,
            0,
            0,
            self.s(LOGICAL_WIDTH),
            self.s(LOGICAL_HEIGHT),
            0x0002 | 0x0010,
        );
        self.brand_font = make_font(self.s(18), 600, "Microsoft YaHei UI", self.dpi);
        self.ui_font = make_font(self.s(15), 400, "Microsoft YaHei UI", self.dpi);
        self.small_font = make_font(self.s(12), 400, "Microsoft YaHei UI", self.dpi);
        self.icon_font = make_font(self.s(17), 400, "Segoe MDL2 Assets", self.dpi);
        self.edit_brush = CreateSolidBrush(rgb(13, 17, 24));
        self.icon = LoadIconW(instance, 1 as *const u16);
        if self.icon.is_null() {
            self.icon = LoadIconW(null_mut(), IDI_APPLICATION);
        }
        SendMessageW(hwnd, 0x0080, 0, self.icon as LPARAM);

        let edit_class = wide("EDIT");
        let empty = wide("");
        self.search = CreateWindowExW(
            0,
            edit_class.as_ptr(),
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
        if self.search.is_null() {
            anyhow::bail!("无法创建搜索框");
        }
        let no_theme = wide("");
        SetWindowTheme(self.search, no_theme.as_ptr(), no_theme.as_ptr());
        SendMessageW(self.search, 0x0030, self.ui_font as WPARAM, 1);
        let cue = wide("搜索剪贴板…");
        SendMessageW(self.search, 0x1501, 1, cue.as_ptr() as LPARAM);
        SendMessageW(
            self.search,
            0x00D3,
            3,
            ((self.s(6) as isize) << 16) | self.s(4) as isize,
        );

        let mut preference = 2i32;
        DwmSetWindowAttribute(
            hwnd,
            33,
            &preference as *const _ as *const c_void,
            size_of::<i32>() as u32,
        );
        preference = 2;
        DwmSetWindowAttribute(
            hwnd,
            2,
            &preference as *const _ as *const c_void,
            size_of::<i32>() as u32,
        );

        AddClipboardFormatListener(hwnd);
        self.add_tray_icon();
        self.layout_search();
        self.refresh(None);
        self.start_auto_update_check();
        Ok(())
    }

    fn s(&self, logical: i32) -> i32 {
        logical * self.dpi / 96
    }

    fn logical_x(&self, physical: i32) -> i32 {
        physical * 96 / self.dpi.max(96)
    }

    fn logical_y(&self, physical: i32) -> i32 {
        physical * 96 / self.dpi.max(96)
    }

    unsafe fn layout_search(&self) {
        if self.search.is_null() {
            return;
        }
        SendMessageW(self.search, 0x0030, self.ui_font as WPARAM, 1);
        windows_sys::Win32::UI::WindowsAndMessaging::MoveWindow(
            self.search,
            self.s(52),
            self.s(63),
            self.s(344),
            self.s(24),
            1,
        );
    }

    fn content_height(&self) -> i32 {
        LOGICAL_HEIGHT - CONTENT_TOP - FOOTER_HEIGHT
    }

    fn row_stride(&self) -> i32 {
        CARD_HEIGHT + CARD_GAP
    }

    fn max_scroll(&self) -> i32 {
        if self.rows.is_empty() {
            return 0;
        }
        let total = self.rows.len() as i32 * self.row_stride() - CARD_GAP;
        (total - self.content_height()).max(0)
    }

    fn clamp_scroll(&mut self) {
        self.scroll_px = self.scroll_px.clamp(0, self.max_scroll());
    }

    fn selected_id(&self) -> Option<i64> {
        self.selected
            .and_then(|index| self.rows.get(index))
            .map(|row| row.id)
    }

    fn refresh(&mut self, preferred_id: Option<i64>) {
        if self.refreshing || self.hwnd.is_null() {
            return;
        }
        self.refreshing = true;
        let query = window_text(self.search);
        match self.db.list(&query, self.filter, 5000) {
            Ok(rows) => {
                self.rows = rows;
                self.selected = preferred_id
                    .and_then(|id| self.rows.iter().position(|row| row.id == id))
                    .or_else(|| (!self.rows.is_empty()).then_some(0));
                self.clamp_scroll();
                if let Some(index) = self.selected {
                    self.ensure_visible(index);
                }
                self.thumbs
                    .retain(|id, _| self.rows.iter().any(|row| row.id == *id));
                unsafe {
                    InvalidateRect(self.hwnd, null(), 0);
                }
            }
            Err(error) => self.set_toast(format!("读取历史失败：{error}")),
        }
        self.refreshing = false;
    }

    fn ensure_visible(&mut self, index: usize) {
        let top = index as i32 * self.row_stride();
        let bottom = top + CARD_HEIGHT;
        if top < self.scroll_px {
            self.scroll_px = top;
        } else if bottom > self.scroll_px + self.content_height() {
            self.scroll_px = bottom - self.content_height();
        }
        self.clamp_scroll();
    }

    fn set_toast(&mut self, message: impl Into<String>) {
        self.toast = message.into();
        self.toast_until = Some(Instant::now() + Duration::from_secs(3));
        if !self.hwnd.is_null() {
            unsafe {
                SetTimer(self.hwnd, 1, 3000, None);
                InvalidateRect(self.hwnd, null(), 0);
            }
        }
    }

    fn show_panel(&mut self, from_hotkey: bool) {
        let visible = unsafe { IsWindowVisible(self.hwnd) } != 0;
        if !visible {
            let foreground = unsafe { GetForegroundWindow() };
            if foreground != self.hwnd && !foreground.is_null() {
                self.previous_foreground = foreground;
            }
            if from_hotkey {
                let empty = wide("");
                let query = window_text(self.search);
                if !query.is_empty() {
                    unsafe {
                        SetWindowTextW(self.search, empty.as_ptr());
                    }
                }
                self.filter = 0;
                self.scroll_px = 0;
                self.refresh(None);
            }
        }
        self.position_popup();
        unsafe {
            ShowWindow(self.hwnd, SW_SHOWNORMAL);
            SetForegroundWindow(self.hwnd);
            SetFocus(self.search);
            InvalidateRect(self.hwnd, null(), 0);
        }
    }

    fn position_popup(&self) {
        unsafe {
            let mut cursor: POINT = zeroed();
            GetCursorPos(&mut cursor);
            let monitor = MonitorFromPoint(cursor, 2);
            let mut info: MONITORINFO = zeroed();
            info.cbSize = size_of::<MONITORINFO>() as u32;
            let (left, top, right, bottom) = if GetMonitorInfoW(monitor, &mut info) != 0 {
                (
                    info.rcWork.left,
                    info.rcWork.top,
                    info.rcWork.right,
                    info.rcWork.bottom,
                )
            } else {
                (0, 0, 1280, 800)
            };
            let width = self.s(LOGICAL_WIDTH);
            let height = self.s(LOGICAL_HEIGHT);
            let margin = self.s(12);
            let x = (right - width - margin).max(left);
            let y = (bottom - height - margin).max(top);
            SetWindowPos(self.hwnd, HWND_TOP, x, y, width, height, 4);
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
            self.set_toast("无法读取所选记录");
            return;
        };
        if let Err(error) = self.restore_clipboard(&item) {
            self.set_toast(format!("复制失败：{error}"));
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
    }

    fn copy_selected(&mut self) {
        let Some(id) = self.selected_id() else {
            return;
        };
        match self.db.get(id) {
            Ok(Some(item)) => {
                if let Err(error) = self.restore_clipboard(&item) {
                    self.set_toast(format!("复制失败：{error}"));
                } else {
                    let _ = self.db.touch(id);
                    self.refresh(Some(id));
                    self.set_toast("已复制到剪贴板");
                }
            }
            _ => self.set_toast("无法读取所选记录"),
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
        if let Ok(Some(clip)) = clipboard::capture(self.hwnd) {
            match self.db.capture(&clip) {
                Ok(id) => {
                    self.thumbs.remove(&id);
                    self.refresh(Some(id));
                }
                Err(error) => self.set_toast(format!("保存失败：{error}")),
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
            self.set_toast(format!("更新失败：{error}"));
        } else {
            self.refresh(Some(id));
        }
    }

    fn delete_selected(&mut self) {
        let Some(id) = self.selected_id() else {
            return;
        };
        if let Err(error) = self.db.delete(id) {
            self.set_toast(format!("删除失败：{error}"));
            return;
        }
        self.thumbs.remove(&id);
        self.refresh(None);
        self.set_toast("已删除记录");
    }

    fn clear_unprotected(&mut self) {
        let question = wide("只清理未收藏且未置顶的记录，受保护内容不会删除。\n\n确定继续吗？");
        let title = wide("清理剪贴板历史");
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
                self.thumbs.clear();
                self.scroll_px = 0;
                self.refresh(None);
                self.set_toast(format!("已清理 {count} 条记录"));
            }
            Err(error) => self.set_toast(format!("清理失败：{error}")),
        }
    }

    fn add_tray_icon(&mut self) {
        let mut data = tray_data(self.hwnd, self.icon);
        put_text(&mut data.szTip, "PasteFlow · Win+V 剪贴板");
        self.tray_added = unsafe { Shell_NotifyIconW(NIM_ADD, &data) } != 0;
    }

    fn show_tray_menu(&mut self) {
        let menu = unsafe { CreatePopupMenu() };
        if menu.is_null() {
            return;
        }
        let startup = startup_enabled().unwrap_or(false);
        unsafe {
            AppendMenuW(menu, MF_STRING, MENU_OPEN, wide("打开 PasteFlow").as_ptr());
            AppendMenuW(menu, MF_SEPARATOR, 0, null());
            AppendMenuW(
                menu,
                MF_STRING | if startup { MF_CHECKED } else { MF_UNCHECKED },
                MENU_STARTUP,
                wide("开机自动启动").as_ptr(),
            );
            AppendMenuW(menu, MF_STRING, MENU_UPDATE, wide("检查更新").as_ptr());
            AppendMenuW(menu, MF_STRING, MENU_SHORTCUTS, wide("键盘快捷键").as_ptr());
            AppendMenuW(menu, MF_SEPARATOR, 0, null());
            AppendMenuW(menu, MF_STRING, MENU_EXIT, wide("退出 PasteFlow").as_ptr());
        }
        let mut point: POINT = unsafe { zeroed() };
        unsafe {
            GetCursorPos(&mut point);
        }
        self.popup_menu(menu, point)
    }

    fn show_more_menu(&mut self) {
        let menu = unsafe { CreatePopupMenu() };
        if menu.is_null() {
            return;
        }
        let startup = startup_enabled().unwrap_or(false);
        unsafe {
            AppendMenuW(menu, MF_STRING, MENU_SHORTCUTS, wide("键盘快捷键").as_ptr());
            AppendMenuW(menu, MF_STRING, MENU_CLEAR, wide("清理普通记录").as_ptr());
            AppendMenuW(menu, MF_SEPARATOR, 0, null());
            AppendMenuW(
                menu,
                MF_STRING | if startup { MF_CHECKED } else { MF_UNCHECKED },
                MENU_STARTUP,
                wide("开机自动启动").as_ptr(),
            );
            AppendMenuW(menu, MF_STRING, MENU_UPDATE, wide("检查更新").as_ptr());
            AppendMenuW(menu, MF_SEPARATOR, 0, null());
            AppendMenuW(menu, MF_STRING, MENU_EXIT, wide("退出 PasteFlow").as_ptr());
        }
        let mut point: POINT = unsafe { zeroed() };
        unsafe {
            GetCursorPos(&mut point);
        }
        self.popup_menu(menu, point)
    }

    fn show_card_menu(&mut self) {
        let Some(index) = self.selected else {
            return;
        };
        self.ensure_visible(index);
        let menu = unsafe { CreatePopupMenu() };
        if menu.is_null() {
            return;
        }
        unsafe {
            AppendMenuW(
                menu,
                MF_STRING,
                MENU_PASTE,
                wide("粘贴到刚才的窗口").as_ptr(),
            );
            AppendMenuW(menu, MF_STRING, MENU_COPY, wide("仅复制 Ctrl+C").as_ptr());
            AppendMenuW(menu, MF_SEPARATOR, 0, null());
            AppendMenuW(menu, MF_STRING, MENU_FAVORITE, wide("切换收藏").as_ptr());
            AppendMenuW(menu, MF_STRING, MENU_PIN, wide("切换置顶").as_ptr());
            AppendMenuW(menu, MF_STRING, MENU_DELETE, wide("删除此记录").as_ptr());
        }
        let mut point: POINT = unsafe { zeroed() };
        unsafe {
            GetCursorPos(&mut point);
        }
        self.popup_menu(menu, point)
    }

    fn popup_menu(&mut self, menu: HMENU, point: POINT) {
        unsafe {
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
                self.handle_command(command);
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
        unsafe {
            Shell_NotifyIconW(NIM_MODIFY, &data);
        }
    }

    fn toggle_startup(&mut self) {
        let enabled = startup_enabled().unwrap_or(false);
        let result = if enabled {
            set_startup(false)
        } else {
            set_startup(true)
        };
        match result {
            Err(error) => show_error(self.hwnd, "无法修改开机启动", &error.to_string()),
            Ok(()) if enabled => self.set_toast("已关闭开机自动启动"),
            Ok(()) => self.set_toast("已开启开机自动启动"),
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
                unsafe {
                    PostMessageW(hwnd as HWND, WM_UPDATE_EVENT, 0, 0);
                }
            }
        });
    }

    fn start_update_check(&mut self) {
        if self.checking_update || self.downloading_update {
            self.set_toast("更新任务正在进行");
            return;
        }
        self.checking_update = true;
        self.set_toast("正在检查更新…");
        let hwnd = self.hwnd as isize;
        thread::spawn(move || {
            push_update_event(UpdateEvent::Checked(
                updater::check().map_err(|e| e.to_string()),
            ));
            unsafe {
                PostMessageW(hwnd as HWND, WM_UPDATE_EVENT, 0, 0);
            }
        });
    }

    fn start_download(&mut self, update: AvailableUpdate) {
        self.downloading_update = true;
        self.set_toast(format!("正在下载 v{}…", update.version));
        let hwnd = self.hwnd as isize;
        thread::spawn(move || {
            push_update_event(UpdateEvent::Downloaded(
                updater::download_and_stage(&update).map_err(|e| e.to_string()),
            ));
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
                    if ask_yes_no(self.hwnd, "发现 PasteFlow 更新", &message) {
                        self.start_download(update);
                    } else {
                        self.set_toast("已取消更新");
                    }
                }
                UpdateEvent::Checked(Ok(None)) => {
                    self.checking_update = false;
                    show_info(
                        self.hwnd,
                        "PasteFlow 已是最新版本",
                        &format!("当前版本 v{}。", env!("CARGO_PKG_VERSION")),
                    );
                }
                UpdateEvent::Checked(Err(error)) => {
                    self.checking_update = false;
                    show_error(self.hwnd, "检查更新失败", &error);
                }
                UpdateEvent::Downloaded(Ok(staged)) => {
                    self.downloading_update = false;
                    self.set_toast("校验通过，正在更新…");
                    if let Err(error) = updater::launch_updater_and_exit(&staged) {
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
                    show_error(self.hwnd, "下载更新失败", &error);
                }
                UpdateEvent::AutoFound(update) => self.show_balloon(
                    "PasteFlow 有新版本",
                    &format!("v{} 已发布，打开菜单并选择“检查更新”。", update.version),
                ),
            }
        }
    }

    fn handle_command(&mut self, id: usize) {
        match id & 0xFFFF {
            COMMAND_OK => self.paste_selected(),
            COMMAND_CANCEL => self.hide_panel(),
            ACCEL_COPY => self.copy_selected(),
            ACCEL_SEARCH => unsafe {
                SetFocus(self.search);
            },
            MENU_PASTE => self.paste_selected(),
            MENU_COPY => self.copy_selected(),
            MENU_FAVORITE => self.toggle_selected(true),
            MENU_PIN => self.toggle_selected(false),
            MENU_DELETE => self.delete_selected(),
            MENU_SHORTCUTS => show_info(
                self.hwnd,
                "键盘快捷键",
                "Win+V　显示 PasteFlow\nEnter / 左键单击卡片　粘贴\nCtrl+C　仅复制到剪贴板\nCtrl+F　搜索\n↑ / ↓　选择记录\nSpace　切换置顶\nDelete　删除记录\nEsc　隐藏窗口",
            ),
            MENU_CLEAR => self.clear_unprotected(),
            MENU_OPEN => self.show_panel(false),
            MENU_STARTUP => self.toggle_startup(),
            MENU_UPDATE => self.start_update_check(),
            MENU_EXIT => {
                self.quitting = true;
                unsafe {
                    DestroyWindow(self.hwnd);
                }
            }
            _ => {}
        }
    }

    fn select_filter_tab(&mut self, tab: usize) {
        let Some((_, value)) = FILTER_TABS.get(tab) else {
            return;
        };
        self.filter = *value;
        self.scroll_px = 0;
        self.refresh(None);
    }

    unsafe fn on_left_click(&mut self, x: i32, y: i32) {
        let lx = self.logical_x(x);
        let ly = self.logical_y(y);
        SetForegroundWindow(self.hwnd);
        SetFocus(self.hwnd);

        if rect_contains((LOGICAL_WIDTH - 48, 8, LOGICAL_WIDTH - 6, 46), lx, ly) {
            self.show_more_menu();
            return;
        }
        if (FILTER_Y..FILTER_Y + FILTER_HEIGHT).contains(&ly) {
            let mut left = CARD_MARGIN;
            for (tab, width) in FILTER_WIDTHS.iter().enumerate() {
                let right = left + width;
                if rect_contains((left, FILTER_Y, right, FILTER_Y + FILTER_HEIGHT), lx, ly) {
                    self.select_filter_tab(tab);
                    return;
                }
                left = right + FILTER_GAP;
            }
            if rect_contains(
                (
                    LOGICAL_WIDTH - 46,
                    FILTER_Y,
                    LOGICAL_WIDTH - 14,
                    FILTER_Y + FILTER_HEIGHT,
                ),
                lx,
                ly,
            ) {
                self.clear_unprotected();
                return;
            }
        }

        if (CONTENT_TOP..LOGICAL_HEIGHT - FOOTER_HEIGHT).contains(&ly) {
            if let Some(index) = self.card_at(lx, ly) {
                let top = CONTENT_TOP + index as i32 * self.row_stride() - self.scroll_px;
                let star = (
                    LOGICAL_WIDTH - CARD_MARGIN - 66,
                    top + 5,
                    LOGICAL_WIDTH - CARD_MARGIN - 42,
                    top + 36,
                );
                let pin = (
                    LOGICAL_WIDTH - CARD_MARGIN - 40,
                    top + 5,
                    LOGICAL_WIDTH - CARD_MARGIN - 4,
                    top + 36,
                );
                self.selected = Some(index);
                self.ensure_visible(index);
                if rect_contains(star, lx, ly) {
                    self.toggle_selected(true);
                } else if rect_contains(pin, lx, ly) {
                    self.toggle_selected(false);
                } else {
                    self.paste_selected();
                }
                InvalidateRect(self.hwnd, null(), 0);
            }
        }
    }

    fn card_at(&self, lx: i32, ly: i32) -> Option<usize> {
        if !(CARD_MARGIN..LOGICAL_WIDTH - CARD_MARGIN).contains(&lx) {
            return None;
        }
        for index in 0..self.rows.len() {
            let top = CONTENT_TOP + index as i32 * self.row_stride() - self.scroll_px;
            if ly >= top && ly < top + CARD_HEIGHT {
                return Some(index);
            }
        }
        None
    }

    unsafe fn on_mouse_move(&mut self, x: i32, y: i32) {
        if !self.tracking_mouse {
            let mut tracking: TRACKMOUSEEVENT = zeroed();
            tracking.cbSize = size_of::<TRACKMOUSEEVENT>() as u32;
            tracking.dwFlags = 2;
            tracking.hwndTrack = self.hwnd;
            TrackMouseEvent(&mut tracking);
            self.tracking_mouse = true;
        }
        let lx = self.logical_x(x);
        let ly = self.logical_y(y);
        let row = self.card_at(lx, ly);
        let mut action = None;
        if let Some(index) = row {
            let top = CONTENT_TOP + index as i32 * self.row_stride() - self.scroll_px;
            if ly >= top + 5 && ly < top + 36 {
                if (LOGICAL_WIDTH - CARD_MARGIN - 66..LOGICAL_WIDTH - CARD_MARGIN - 42)
                    .contains(&lx)
                {
                    action = Some((index, 1));
                } else if (LOGICAL_WIDTH - CARD_MARGIN - 40..LOGICAL_WIDTH - CARD_MARGIN)
                    .contains(&lx)
                {
                    action = Some((index, 2));
                }
            }
        }
        if row != self.hover_row || action != self.hover_action {
            self.hover_row = row;
            self.hover_action = action;
            InvalidateRect(self.hwnd, null(), 0);
        }
    }

    fn on_wheel(&mut self, delta: i32) {
        let steps = delta / 120;
        if steps != 0 {
            self.scroll_px -= steps * self.row_stride();
        } else {
            self.scroll_px -= delta / 6;
        }
        self.clamp_scroll();
        unsafe {
            InvalidateRect(self.hwnd, null(), 0);
        }
    }

    fn on_key(&mut self, key: usize) {
        match key as u32 {
            0x26 => self.move_selection(-1),
            0x28 => self.move_selection(1),
            0x21 => self.move_selection(-6),
            0x22 => self.move_selection(6),
            0x24 => self.move_selection(i32::MIN / 2),
            0x23 => self.move_selection(i32::MAX / 2),
            0x0D => self.paste_selected(),
            0x1B => self.hide_panel(),
            0x2E => self.delete_selected(),
            0x20 => self.toggle_selected(false),
            _ => {}
        }
    }

    fn move_selection(&mut self, delta: i32) {
        if self.rows.is_empty() {
            return;
        }
        let current = self.selected.unwrap_or(0) as i32;
        let next = (current + delta).clamp(0, self.rows.len() as i32 - 1) as usize;
        self.selected = Some(next);
        self.ensure_visible(next);
        unsafe {
            InvalidateRect(self.hwnd, null(), 0);
        }
    }

    unsafe fn paint(&mut self) {
        let mut paint: windows_sys::Win32::Graphics::Gdi::PAINTSTRUCT = zeroed();
        let dc = BeginPaint(self.hwnd, &mut paint);
        let mut rect: RECT = zeroed();
        GetClientRect(self.hwnd, &mut rect);
        let width = rect.right - rect.left;
        let height = rect.bottom - rect.top;
        let memory = CreateCompatibleDC(dc);
        let bitmap = CreateCompatibleBitmap(dc, width, height);
        let old_bitmap = SelectObject(memory, bitmap as HGDIOBJ);

        self.paint_scene(memory, width, height);
        BitBlt(dc, 0, 0, width, height, memory, 0, 0, SRCCOPY);

        SelectObject(memory, old_bitmap);
        DeleteObject(bitmap as HGDIOBJ);
        DeleteDC(memory);
        EndPaint(self.hwnd, &paint);
    }

    unsafe fn paint_scene(&mut self, dc: HDC, width: i32, height: i32) {
        let full = RECT {
            left: 0,
            top: 0,
            right: width,
            bottom: height,
        };
        fill_rect(dc, full, Colors::BG);
        SetBkMode(dc, TRANSPARENT as i32);

        // Brand header: the wordmark and shortcut identity make this a
        // PasteFlow panel rather than a generic icon toolbar.
        let logo = self.physical_rect((14, 12, 44, 42));
        round_box(dc, logo, self.s(9), Colors::BLUE, Colors::CYAN, 2);
        let clip_body = self.physical_rect((21, 21, 37, 36));
        round_box(dc, clip_body, self.s(3), Colors::WHITE, Colors::WHITE, 1);
        let clip_top = self.physical_rect((25, 18, 33, 24));
        round_box(dc, clip_top, self.s(2), Colors::BLUE, Colors::BLUE, 1);
        let clip_inner = self.physical_rect((27, 19, 31, 22));
        round_box(dc, clip_inner, self.s(1), Colors::WHITE, Colors::WHITE, 1);
        for (y1, y2) in [(25, 32), (29, 30)] {
            fill_rect(dc, self.physical_rect((24, y1, y2, y1 + 2)), Colors::BLUE);
        }
        draw_text(
            dc,
            self.brand_font,
            "PasteFlow",
            Colors::TEXT,
            self.physical_rect((54, 8, 230, 32)),
            0x20 | 0x4 | 0x800,
        );
        draw_text(
            dc,
            self.small_font,
            "本地剪贴板",
            Colors::MUTED,
            self.physical_rect((55, 29, 190, 48)),
            0x20 | 0x4 | 0x800,
        );
        let shortcut = self.physical_rect((LOGICAL_WIDTH - 126, 15, LOGICAL_WIDTH - 54, 38));
        round_box(dc, shortcut, self.s(8), Colors::CHIP_BG, Colors::BORDER, 1);
        draw_text(
            dc,
            self.small_font,
            "WIN + V",
            Colors::CYAN,
            shortcut,
            0x20 | 0x4 | 0x1 | 0x800,
        );
        self.draw_glyph(
            dc,
            GLYPH_MORE,
            (LOGICAL_WIDTH - 46, 13, LOGICAL_WIDTH - 12, 43),
            Colors::ICON,
            18,
        );

        // Search container. The native EDIT is transparently framed by this box.
        let search = self.physical_rect((14, 56, LOGICAL_WIDTH - 14, 94));
        round_box(dc, search, self.s(11), Colors::SEARCH_BG, Colors::BORDER, 1);
        self.draw_glyph(dc, GLYPH_SEARCH, (27, 66, 43, 86), Colors::MUTED, 14);
        SetBkColor(dc, rgb(13, 17, 24));

        // Named category pills keep filters understandable without relying on
        // a memorized icon-only toolbar.
        let mut left = CARD_MARGIN;
        for (index, (label, value)) in FILTER_TABS.iter().enumerate() {
            let right = left + FILTER_WIDTHS[index];
            let rect = self.physical_rect((left, FILTER_Y, right, FILTER_Y + FILTER_HEIGHT));
            let active = self.filter == *value;
            round_box(
                dc,
                rect,
                self.s(16),
                if active {
                    Colors::FILTER_ACTIVE
                } else {
                    Colors::CHIP_BG
                },
                if active {
                    Colors::BLUE_LIGHT
                } else {
                    Colors::CARD_BORDER
                },
                1,
            );
            draw_text(
                dc,
                self.small_font,
                label,
                if active {
                    Colors::WHITE
                } else {
                    Colors::TEXT_SOFT
                },
                rect,
                0x20 | 0x4 | 0x1 | 0x800,
            );
            left = right + FILTER_GAP;
        }
        let clear = self.physical_rect((
            LOGICAL_WIDTH - 46,
            FILTER_Y + 1,
            LOGICAL_WIDTH - 14,
            FILTER_Y + FILTER_HEIGHT - 1,
        ));
        round_box(
            dc,
            clear,
            self.s(9),
            Colors::CHIP_BG,
            Colors::CARD_BORDER,
            1,
        );
        self.draw_glyph(
            dc,
            "\u{E74D}",
            (
                LOGICAL_WIDTH - 42,
                FILTER_Y + 5,
                LOGICAL_WIDTH - 18,
                FILTER_Y + 28,
            ),
            Colors::DANGER,
            15,
        );

        // Card viewport.
        let content_top = self.s(CONTENT_TOP);
        let footer_top = self.s(LOGICAL_HEIGHT - FOOTER_HEIGHT);
        // Clip cards to the content viewport.
        let clip_region =
            windows_sys::Win32::Graphics::Gdi::CreateRectRgn(0, content_top, width, footer_top);
        windows_sys::Win32::Graphics::Gdi::SelectClipRgn(dc, clip_region);
        for index in 0..self.rows.len() {
            let top = CONTENT_TOP + index as i32 * self.row_stride() - self.scroll_px;
            if top + CARD_HEIGHT < CONTENT_TOP || top > LOGICAL_HEIGHT - FOOTER_HEIGHT {
                continue;
            }
            let row = self.rows[index].clone();
            self.draw_card(dc, index, &row, top);
        }
        windows_sys::Win32::Graphics::Gdi::SelectClipRgn(dc, null_mut());
        windows_sys::Win32::Graphics::Gdi::DeleteObject(clip_region as HGDIOBJ);

        if self.rows.is_empty() {
            self.draw_empty_state(dc, content_top, footer_top);
        } else if self.max_scroll() > 0 {
            self.draw_scrollbar(dc, content_top, footer_top);
        }

        // Footer.
        fill_rect(
            dc,
            RECT {
                left: self.s(12),
                top: footer_top,
                right: width - self.s(12),
                bottom: footer_top + self.s(1),
            },
            Colors::DIVIDER,
        );
        let toast_active = self.toast_until.is_some_and(|until| Instant::now() < until);
        let footer_text = if toast_active {
            self.toast.clone()
        } else {
            format!("共 {} 项", self.rows.len())
        };
        let footer_rect = self.physical_rect((
            16,
            LOGICAL_HEIGHT - 31,
            if toast_active {
                LOGICAL_WIDTH - 16
            } else {
                150
            },
            LOGICAL_HEIGHT - 8,
        ));
        draw_text(
            dc,
            self.small_font,
            &footer_text,
            if toast_active {
                Colors::TEXT
            } else {
                Colors::MUTED
            },
            footer_rect,
            0x20 | 0x4 | 0x8000 | 0x800,
        );
        if !toast_active {
            draw_text(
                dc,
                self.small_font,
                "↑↓ 选择  ·  Enter 粘贴",
                Colors::MUTED,
                self.physical_rect((
                    LOGICAL_WIDTH - 190,
                    LOGICAL_HEIGHT - 31,
                    LOGICAL_WIDTH - 16,
                    LOGICAL_HEIGHT - 8,
                )),
                0x20 | 0x4 | 0x2 | 0x800,
            );
        }
    }

    unsafe fn draw_card(&mut self, dc: HDC, index: usize, row: &ClipRow, top: i32) {
        let rect = self.physical_rect((
            CARD_MARGIN,
            top,
            LOGICAL_WIDTH - CARD_MARGIN,
            top + CARD_HEIGHT,
        ));
        let selected = self.selected == Some(index);
        let hovered = self.hover_row == Some(index);
        let fill = if selected {
            Colors::CARD_SELECTED
        } else if hovered {
            Colors::CARD_HOVER
        } else {
            Colors::CARD
        };
        let border = if selected {
            Colors::SELECTED_BORDER
        } else {
            Colors::CARD_BORDER
        };
        round_box(dc, rect, self.s(12), fill, border, 1);
        if selected {
            let rail = self.physical_rect((
                CARD_MARGIN + 2,
                top + 13,
                CARD_MARGIN + 6,
                top + CARD_HEIGHT - 13,
            ));
            round_box(dc, rail, self.s(2), Colors::CYAN, Colors::CYAN, 1);
        }

        let (label, glyph, tile_color, preview_color) = kind_style(&row.kind);
        let tile = self.physical_rect((28, top + 9, 52, top + 33));
        round_box(dc, tile, self.s(7), Colors::TILE_BG, tile_color, 1);
        self.draw_glyph(dc, glyph, (30, top + 12, 50, top + 32), tile_color, 14);
        draw_text(
            dc,
            self.small_font,
            label,
            tile_color,
            self.physical_rect((60, top + 10, 160, top + 32)),
            0x20 | 0x4 | 0x800,
        );
        draw_text(
            dc,
            self.small_font,
            &format_card_time(row.used_at),
            if selected {
                Colors::TEXT_SOFT
            } else {
                Colors::MUTED
            },
            self.physical_rect((
                LOGICAL_WIDTH - CARD_MARGIN - 174,
                top + 10,
                LOGICAL_WIDTH - CARD_MARGIN - 68,
                top + 32,
            )),
            0x20 | 0x4 | 0x2 | 0x800,
        );

        if row.kind == "image" {
            if self.ensure_thumbnail(row.id) {
                if let Some(thumbnail) = self.thumbs.get(&row.id) {
                    let destination = self.physical_rect((28, top + 41, 82, top + 70));
                    let mut info: BITMAPINFO = zeroed();
                    info.bmiHeader = BITMAPINFOHEADER {
                        biSize: size_of::<BITMAPINFOHEADER>() as u32,
                        biWidth: thumbnail.width,
                        biHeight: -thumbnail.height,
                        biPlanes: 1,
                        biBitCount: 32,
                        biCompression: 0,
                        biSizeImage: (thumbnail.width * thumbnail.height * 4) as u32,
                        biXPelsPerMeter: 0,
                        biYPelsPerMeter: 0,
                        biClrUsed: 0,
                        biClrImportant: 0,
                    };
                    StretchDIBits(
                        dc,
                        destination.left,
                        destination.top,
                        destination.right - destination.left,
                        destination.bottom - destination.top,
                        0,
                        0,
                        thumbnail.width,
                        thumbnail.height,
                        thumbnail.bgra.as_ptr() as *const c_void,
                        &info,
                        DIB_RGB_COLORS,
                        SRCCOPY,
                    );
                }
                draw_text(
                    dc,
                    self.ui_font,
                    &row.preview,
                    Colors::TEXT,
                    self.physical_rect((92, top + 41, LOGICAL_WIDTH - CARD_MARGIN - 14, top + 72)),
                    0x20 | 0x4 | 0x8000 | 0x800,
                );
            }
        } else {
            draw_text(
                dc,
                self.ui_font,
                &row.preview,
                preview_color,
                self.physical_rect((28, top + 41, LOGICAL_WIDTH - CARD_MARGIN - 14, top + 72)),
                0x20 | 0x4 | 0x8000 | 0x800,
            );
        }

        let star_hovered = self.hover_action == Some((index, 1));
        let pin_hovered = self.hover_action == Some((index, 2));
        if selected || hovered || row.favorite {
            self.draw_glyph(
                dc,
                if row.favorite {
                    GLYPH_STAR_FILLED
                } else {
                    GLYPH_STAR_OUTLINE
                },
                (
                    LOGICAL_WIDTH - CARD_MARGIN - 66,
                    top + 7,
                    LOGICAL_WIDTH - CARD_MARGIN - 42,
                    top + 34,
                ),
                if row.favorite {
                    Colors::GOLD
                } else if star_hovered {
                    Colors::TEXT
                } else {
                    Colors::ICON
                },
                15,
            );
        }
        if selected || hovered || row.pinned {
            self.draw_glyph(
                dc,
                GLYPH_PIN,
                (
                    LOGICAL_WIDTH - CARD_MARGIN - 40,
                    top + 7,
                    LOGICAL_WIDTH - CARD_MARGIN - 8,
                    top + 34,
                ),
                if row.pinned {
                    Colors::CYAN
                } else if pin_hovered {
                    Colors::TEXT
                } else {
                    Colors::ICON
                },
                15,
            );
        }
    }

    unsafe fn draw_empty_state(&self, dc: HDC, top: i32, bottom: i32) {
        let center = (top + bottom) / 2;
        round_box(
            dc,
            RECT {
                left: self.s(LOGICAL_WIDTH / 2 - 25),
                top: center - self.s(52),
                right: self.s(LOGICAL_WIDTH / 2 + 25),
                bottom: center - self.s(2),
            },
            self.s(14),
            Colors::CARD,
            Colors::CARD_BORDER,
            1,
        );
        self.draw_glyph(
            dc,
            GLYPH_SEARCH,
            (
                LOGICAL_WIDTH / 2 - 16,
                self.logical_y(center - self.s(40)),
                LOGICAL_WIDTH / 2 + 16,
                self.logical_y(center - self.s(10)),
            ),
            Colors::MUTED,
            20,
        );
        let mut title_rect = self.physical_rect((30, 0, LOGICAL_WIDTH - 30, 0));
        title_rect.top = center - self.s(12);
        title_rect.bottom = center + self.s(15);
        draw_text(
            dc,
            self.ui_font,
            "暂无剪贴板记录",
            Colors::TEXT_SOFT,
            title_rect,
            0x20 | 0x4 | 0x1,
        );
        let mut hint_rect = title_rect;
        hint_rect.top += self.s(26);
        hint_rect.bottom += self.s(26);
        draw_text(
            dc,
            self.small_font,
            "复制文本、图片或文件后会显示在这里",
            Colors::MUTED,
            hint_rect,
            0x20 | 0x4 | 0x1,
        );
    }

    unsafe fn draw_scrollbar(&self, dc: HDC, top: i32, bottom: i32) {
        let track_height = bottom - top - self.s(10);
        let track = RECT {
            left: self.s(LOGICAL_WIDTH - 6),
            top: top + self.s(4),
            right: self.s(LOGICAL_WIDTH - 2),
            bottom: bottom - self.s(6),
        };
        fill_round_rect(dc, track, 2, Colors::SCROLL_TRACK);
        let total = (self.rows.len() as i32 * self.row_stride() - CARD_GAP).max(1);
        let thumb_height = ((self.content_height() as f32 / total as f32) * track_height as f32)
            .max(self.s(34) as f32) as i32;
        let travel = (track_height - thumb_height).max(1);
        let thumb_top = track.top
            + (self.scroll_px as f32 / self.max_scroll().max(1) as f32 * travel as f32) as i32;
        fill_round_rect(
            dc,
            RECT {
                left: track.left,
                top: thumb_top,
                right: track.right,
                bottom: thumb_top + thumb_height,
            },
            2,
            Colors::SCROLL_THUMB,
        );
    }

    fn ensure_thumbnail(&mut self, id: i64) -> bool {
        if self.thumbs.contains_key(&id) {
            return true;
        }
        let Ok(Some(item)) = self.db.get(id) else {
            return false;
        };
        let Some(blob) = item.image_png.as_deref() else {
            return false;
        };
        let Ok(image) = image::load_from_memory(blob) else {
            return false;
        };
        let rgba = image.to_rgba8();
        let resized = resize_for_thumbnail(&rgba, 108, 58);
        let mut bgra = Vec::with_capacity(resized.len() * 4);
        for pixel in resized.pixels() {
            bgra.extend_from_slice(&[pixel[2], pixel[1], pixel[0], 255]);
        }
        if self.thumbs.len() > 160 {
            self.thumbs.clear();
        }
        self.thumbs.insert(
            id,
            Thumbnail {
                width: resized.width() as i32,
                height: resized.height() as i32,
                bgra,
            },
        );
        true
    }

    unsafe fn draw_glyph(
        &self,
        dc: HDC,
        glyph: &str,
        logical_rect: (i32, i32, i32, i32),
        color: u32,
        size: i32,
    ) {
        let font = if size == 17 {
            self.icon_font
        } else {
            make_font(self.s(size), 400, "Segoe MDL2 Assets", self.dpi)
        };
        let temporary = font != self.icon_font;
        draw_text(
            dc,
            font,
            glyph,
            color,
            self.physical_rect(logical_rect),
            0x20 | 0x4 | 0x1 | 0x800,
        );
        if temporary {
            DeleteObject(font as HGDIOBJ);
        }
    }

    fn physical_rect(&self, logical: (i32, i32, i32, i32)) -> RECT {
        RECT {
            left: self.s(logical.0),
            top: self.s(logical.1),
            right: self.s(logical.2),
            bottom: self.s(logical.3),
        }
    }
}

struct Colors;

impl Colors {
    const BG: u32 = rgb(12, 14, 18);
    const CARD: u32 = rgb(18, 22, 30);
    const CARD_HOVER: u32 = rgb(24, 31, 42);
    const CARD_SELECTED: u32 = rgb(16, 34, 53);
    const CARD_BORDER: u32 = rgb(39, 48, 61);
    const SELECTED_BORDER: u32 = rgb(47, 94, 146);
    const SEARCH_BG: u32 = rgb(13, 17, 24);
    const BORDER: u32 = rgb(52, 59, 72);
    const DIVIDER: u32 = rgb(32, 37, 46);
    const BLUE: u32 = rgb(47, 111, 235);
    const BLUE_LIGHT: u32 = rgb(87, 151, 255);
    const CYAN: u32 = rgb(62, 203, 211);
    const CHIP_BG: u32 = rgb(18, 24, 33);
    const FILTER_ACTIVE: u32 = rgb(29, 72, 105);
    const TILE_BG: u32 = rgb(19, 26, 37);
    const TEXT: u32 = rgb(242, 245, 249);
    const TEXT_SOFT: u32 = rgb(207, 213, 222);
    const MUTED: u32 = rgb(142, 150, 165);
    const ICON: u32 = rgb(105, 115, 132);
    const GOLD: u32 = rgb(242, 184, 75);
    const DANGER: u32 = rgb(166, 108, 114);
    const WHITE: u32 = rgb(255, 255, 255);
    const SCROLL_TRACK: u32 = rgb(21, 25, 32);
    const SCROLL_THUMB: u32 = rgb(70, 80, 101);
}

const fn rgb(red: u8, green: u8, blue: u8) -> u32 {
    red as u32 | (green as u32) << 8 | (blue as u32) << 16
}

fn rect_contains(rect: (i32, i32, i32, i32), x: i32, y: i32) -> bool {
    x >= rect.0 && x < rect.2 && y >= rect.1 && y < rect.3
}

fn kind_style(kind: &str) -> (&'static str, &'static str, u32, u32) {
    match kind {
        "image" => ("图片", "\u{E91B}", rgb(101, 73, 194), Colors::TEXT),
        "files" => ("文件", "\u{E8B7}", rgb(180, 124, 37), Colors::TEXT),
        "link" => ("链接", GLYPH_LINK, rgb(62, 190, 206), rgb(108, 218, 228)),
        _ => ("文本", "\u{E8A5}", rgb(36, 100, 224), Colors::TEXT),
    }
}

unsafe fn round_box(dc: HDC, rect: RECT, radius: i32, fill: u32, border: u32, border_width: i32) {
    let brush = CreateSolidBrush(fill);
    let pen = CreatePen(PS_SOLID, border_width, border);
    let old_brush = SelectObject(dc, brush as HGDIOBJ);
    let old_pen = SelectObject(dc, pen as HGDIOBJ);
    RoundRect(
        dc,
        rect.left,
        rect.top,
        rect.right,
        rect.bottom,
        radius * 2,
        radius * 2,
    );
    SelectObject(dc, old_pen);
    SelectObject(dc, old_brush);
    DeleteObject(pen as HGDIOBJ);
    DeleteObject(brush as HGDIOBJ);
}

unsafe fn fill_round_rect(dc: HDC, rect: RECT, radius: i32, color: u32) {
    round_box(dc, rect, radius, color, color, 1);
}

unsafe fn fill_rect(dc: HDC, rect: RECT, color: u32) {
    let brush = CreateSolidBrush(color);
    windows_sys::Win32::Graphics::Gdi::FillRect(dc, &rect, brush);
    DeleteObject(brush as HGDIOBJ);
}

#[allow(clippy::too_many_arguments)]
unsafe fn draw_text(dc: HDC, font: HFONT, value: &str, color: u32, mut rect: RECT, format: u32) {
    let old_font = SelectObject(dc, font as HGDIOBJ);
    SetBkMode(dc, TRANSPARENT as i32);
    SetTextColor(dc, color);
    let text = wide(value);
    DrawTextW(dc, text.as_ptr(), text.len() as i32 - 1, &mut rect, format);
    SelectObject(dc, old_font);
}

fn resize_for_thumbnail(source: &RgbaImage, max_width: u32, max_height: u32) -> RgbaImage {
    let ratio =
        (max_width as f32 / source.width() as f32).min(max_height as f32 / source.height() as f32);
    let target_width = ((source.width() as f32 * ratio).round() as u32).max(1);
    let target_height = ((source.height() as f32 * ratio).round() as u32).max(1);
    image::imageops::resize(source, target_width, target_height, FilterType::Triangle)
}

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
        WM_PAINT => {
            app.paint();
            0
        }
        WM_CTLCOLOREDIT => {
            if lparam as HWND == app.search {
                SetTextColor(wparam as HDC, Colors::TEXT);
                SetBkColor(wparam as HDC, rgb(13, 17, 24));
                app.edit_brush as LRESULT
            } else {
                DefWindowProcW(hwnd, message, wparam, lparam)
            }
        }
        WM_SIZE => {
            app.layout_search();
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_DPICHANGED => {
            app.dpi = (wparam & 0xFFFF) as i32;
            let suggested = lparam as *const RECT;
            if !suggested.is_null() {
                let r = *suggested;
                SetWindowPos(
                    hwnd,
                    HWND_TOP,
                    r.left,
                    r.top,
                    app.s(LOGICAL_WIDTH),
                    app.s(LOGICAL_HEIGHT),
                    SWP_NOZORDER,
                );
            }
            app.layout_search();
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_NCHITTEST => {
            let mut point = POINT {
                x: (lparam & 0xFFFF) as u16 as i16 as i32,
                y: ((lparam >> 16) & 0xFFFF) as u16 as i16 as i32,
            };
            ScreenToClient(hwnd, &mut point);
            let x = app.logical_x(point.x);
            let y = app.logical_y(point.y);
            if y < HEADER_HEIGHT
                && !rect_contains((LOGICAL_WIDTH - 48, 6, LOGICAL_WIDTH - 6, 46), x, y)
            {
                HTCAPTION as LRESULT
            } else {
                HTCLIENT as LRESULT
            }
        }
        WM_MOUSEMOVE => {
            let x = (lparam & 0xFFFF) as u16 as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as u16 as i16 as i32;
            app.on_mouse_move(x, y);
            0
        }
        WM_MOUSELEAVE => {
            app.tracking_mouse = false;
            app.hover_row = None;
            app.hover_action = None;
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_LBUTTONDOWN => {
            let x = (lparam & 0xFFFF) as u16 as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as u16 as i16 as i32;
            app.on_left_click(x, y);
            0
        }
        WM_RBUTTONUP => {
            let x = (lparam & 0xFFFF) as u16 as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as u16 as i16 as i32;
            if let Some(index) = app.card_at(app.logical_x(x), app.logical_y(y)) {
                app.selected = Some(index);
                app.show_card_menu();
            }
            0
        }
        WM_MOUSEWHEEL => {
            app.on_wheel((wparam >> 16) as u16 as i16 as i32);
            0
        }
        WM_KEYDOWN => {
            app.on_key(wparam);
            0
        }
        WM_TIMER if wparam == 1 => {
            KillTimer(hwnd, 1);
            app.toast_until = None;
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_COMMAND => {
            let id = wparam & 0xFFFF;
            let notification = ((wparam >> 16) & 0xFFFF) as u32;
            match id {
                COMMAND_OK | COMMAND_CANCEL | ACCEL_COPY | ACCEL_SEARCH => app.handle_command(id),
                ID_SEARCH if notification == 0x0300 => app.refresh(None),
                _ => {}
            }
            0
        }
        WM_CLOSE => {
            if app.quitting {
                DestroyWindow(hwnd);
            } else {
                app.hide_panel();
            }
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
        WM_CLIPBOARDUPDATE => {
            app.on_clipboard_update();
            0
        }
        WM_UPDATE_EVENT => {
            app.process_update_events();
            0
        }
        WM_DESTROY => {
            if app.tray_added {
                let data = tray_data(hwnd, app.icon);
                Shell_NotifyIconW(NIM_DELETE, &data);
                app.tray_added = false;
            }
            RemoveClipboardFormatListener(hwnd);
            for handle in [app.brand_font, app.ui_font, app.small_font, app.icon_font] {
                if !handle.is_null() {
                    DeleteObject(handle as HGDIOBJ);
                }
            }
            if !app.edit_brush.is_null() {
                DeleteObject(app.edit_brush as HGDIOBJ);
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
            cmd: ACCEL_COPY as u16,
        },
        ACCEL {
            fVirt: FVIRTKEY | FCONTROL,
            key: b'F' as u16,
            cmd: ACCEL_SEARCH as u16,
        },
    ];
    let accelerator_table =
        unsafe { CreateAcceleratorTableW(accelerators.as_ptr(), accelerators.len() as i32) };
    unsafe {
        while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
            let copy_allowed = message.message != WM_KEYDOWN
                || message.wParam != b'C' as usize
                || GetFocus() != search_handle(hwnd);
            if !accelerator_table.is_null()
                && copy_allowed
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

unsafe fn search_handle(hwnd: HWND) -> HWND {
    let pointer = GetWindowLongPtrW(hwnd, -21) as *const App;
    if pointer.is_null() {
        null_mut()
    } else {
        (*pointer).search
    }
}

pub fn register_window_class(instance: *mut c_void) -> Result<()> {
    let class_name = wide(CLASS_NAME);
    let cursor = unsafe { LoadCursorW(null_mut(), IDC_ARROW) };
    let class = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        style: 0x0008 | 0x0002_0000,
        lpfnWndProc: Some(window_proc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: instance,
        hIcon: null_mut(),
        hCursor: cursor,
        hbrBackground: null_mut(),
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
    let hwnd = unsafe {
        CreateWindowExW(
            0x0000_0080 | 0x0001_0000,
            class_name.as_ptr(),
            title.as_ptr(),
            WS_POPUP | WS_CLIPCHILDREN,
            0,
            0,
            LOGICAL_WIDTH,
            LOGICAL_HEIGHT,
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
            (*app).position_popup();
            ShowWindow(hwnd, SW_SHOWNORMAL);
            SetForegroundWindow(hwnd);
        }
    }
    Ok(hwnd)
}

fn tray_data(hwnd: HWND, icon: HICON) -> NOTIFYICONDATAW {
    let mut data: NOTIFYICONDATAW = unsafe { zeroed() };
    data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = hwnd;
    data.uID = 1;
    data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    data.uCallbackMessage = WM_TRAY;
    data.hIcon = icon;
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
        "此版本包含界面改进和稳定性修复。".into()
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

fn format_card_time(timestamp: i64) -> String {
    let Some(datetime) = DateTime::from_timestamp(timestamp, 0) else {
        return "--".into();
    };
    let local = datetime.with_timezone(&Local);
    if local.date_naive() == Local::now().date_naive() {
        local.format("%H:%M").to_string()
    } else {
        local.format("%m-%d %H:%M").to_string()
    }
}

fn make_font(height: i32, weight: i32, face: &str, _dpi: i32) -> HFONT {
    let face = wide(face);
    unsafe {
        CreateFontW(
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
        )
    }
}

pub fn show_info(hwnd: HWND, title: &str, message: &str) {
    let title = wide(title);
    let message = wide(message);
    unsafe {
        MessageBoxW(
            hwnd,
            message.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONINFORMATION,
        );
    }
}

pub fn show_error(hwnd: HWND, title: &str, message: &str) {
    let title = wide(title);
    let message = wide(message);
    unsafe {
        MessageBoxW(hwnd, message.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR);
    }
}

fn ask_yes_no(hwnd: HWND, title: &str, message: &str) -> bool {
    let title = wide(title);
    let message = wide(message);
    unsafe {
        MessageBoxW(
            hwnd,
            message.as_ptr(),
            title.as_ptr(),
            MB_YESNO | MB_ICONQUESTION,
        ) == 6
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
