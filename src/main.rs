#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod clipboard;
mod db;
mod models;
mod runtime;
mod store;
mod ui;
mod updater;

use std::{process, time::Duration};

use gpui::{
    point, px, size, App, AppContext, Bounds, Entity, Global, KeyBinding, WindowBounds, WindowKind,
    WindowOptions,
};
use gpui_kit as gpui;
use gpui_kit::{
    component::{Theme, ThemeMode},
    Styled,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::Foundation::CloseHandle;

use crate::{
    runtime::{AppEvent, NativeBridge},
    store::{SharedStore, SETTING_AUTO_UPDATE, SETTING_PASTE_AFTER_SELECT},
    ui::{
        panel::{
            ClosePanel, CopySelected, DeleteSelected, FocusSearch, OpenSettings, PanelView,
            PasteSelected, SelectNext, SelectPrevious, ToggleFavorite, TogglePinned,
        },
        settings::SettingsView,
    },
};

struct PanelWindow {
    window: gpui::AnyWindowHandle,
    view: Entity<PanelView>,
}

struct SettingsWindow {
    window: gpui::AnyWindowHandle,
    view: Entity<SettingsView>,
}

struct Keeper;

impl gpui::Render for Keeper {
    fn render(
        &mut self,
        _window: &mut gpui::Window,
        _cx: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        gpui::div().size(px(1.))
    }
}

struct RuntimeState {
    store: SharedStore,
    bridge: NativeBridge,
    panel: Option<PanelWindow>,
    panel_opening: bool,
    settings: Option<SettingsWindow>,
}

impl Global for RuntimeState {}

fn main() {
    if let Some(code) = updater::apply_update_if_requested() {
        process::exit(code);
    }

    let args: Vec<String> = std::env::args().collect();
    if let Some(code) = run_shortcut_cli(&args) {
        process::exit(code);
    }
    let background = args.iter().any(|arg| arg == "--background");
    let instance_guard = match runtime::acquire_single_instance() {
        Ok(Some(handle)) => handle,
        Ok(None) => {
            runtime::signal_existing_instance();
            process::exit(0);
        }
        Err(error) => {
            runtime::show_native_message("FuckThePaste 无法启动", &error.to_string(), true);
            process::exit(1);
        }
    };

    if let Err(error) = db::migrate_legacy_data_dir() {
        runtime::show_native_message("FuckThePaste 无法迁移旧数据", &error.to_string(), true);
        process::exit(1);
    }
    updater::cleanup_old_updates();
    let data_dir = db::default_data_dir();
    let database = match db::Database::open(&data_dir.join("history.db")) {
        Ok(database) => database,
        Err(error) => {
            runtime::show_native_message(
                "FuckThePaste 无法读取历史",
                &format!("{}\n\n数据目录：{}", error, data_dir.display()),
                true,
            );
            process::exit(1);
        }
    };
    let store = SharedStore::new(database, data_dir);
    if let Err(error) = runtime::enforce_shortcut_mode(&store) {
        runtime::show_native_message("FuckThePaste 无法应用快捷键模式", &error.to_string(), true);
        process::exit(1);
    }
    let bridge = match NativeBridge::start(store.clone()) {
        Ok(bridge) => bridge,
        Err(error) => {
            runtime::show_native_message("FuckThePaste 无法启动后台服务", &error.to_string(), true);
            process::exit(1);
        }
    };
    let bridge_for_app = bridge.clone();

    gpui_kit::application()
        .with_quit_mode(gpui::QuitMode::Explicit)
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            Theme::change(
                if store.setting(store::SETTING_THEME).as_deref() == Some("light") {
                    ThemeMode::Light
                } else {
                    ThemeMode::Dark
                },
                None,
                cx,
            );
            bind_keys(cx);

            cx.set_global(RuntimeState {
                store: store.clone(),
                bridge: bridge_for_app.clone(),
                panel: None,
                panel_opening: false,
                settings: None,
            });

            // A hidden 1px GPUI window keeps the foreground executor alive
            // when FuckThePaste starts silently (--background) or after the
            // popup has been destroyed. It is never shown or given focus.
            let keeper = gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(-10_000.), px(-10_000.)),
                        size(px(1.), px(1.)),
                    ))),
                    titlebar: None,
                    focus: false,
                    show: false,
                    kind: WindowKind::PopUp,
                    is_resizable: false,
                    is_minimizable: false,
                    is_movable: false,
                    ..Default::default()
                },
                cx,
                |_, cx| cx.new(|_| Keeper),
            );
            cx.spawn(async move |cx| {
                if let Ok((_window, _view)) = keeper.await {
                    cx.update(|cx| cx.refresh_windows());
                }
            })
            .detach();

            let event_receiver = bridge.events.clone();
            cx.spawn(async move |cx| {
                while let Ok(event) = event_receiver.recv().await {
                    cx.update(|cx| handle_app_event(cx, event));
                }
            })
            .detach();

            cx.on_window_closed(|cx, window_id| {
                let state = cx.global_mut::<RuntimeState>();
                if state
                    .panel
                    .as_ref()
                    .is_some_and(|panel| panel.window.window_id() == window_id)
                {
                    state.panel = None;
                    runtime::mark_panel_open(false);
                }
                if state
                    .settings
                    .as_ref()
                    .is_some_and(|settings| settings.window.window_id() == window_id)
                {
                    state.settings = None;
                }
            })
            .detach();

            if store.setting_bool(SETTING_AUTO_UPDATE, true) {
                let sender = bridge.sender.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_secs(6));
                    runtime::run_update_check(sender);
                });
            }

            if !background {
                let store = cx.global::<RuntimeState>().store.clone();
                let sender = cx.global::<RuntimeState>().bridge.sender.clone();
                let bounds = popup_bounds(cx);
                open_panel(cx, store, sender, bounds);
            }
        });

    if !instance_guard.is_null() {
        unsafe {
            CloseHandle(instance_guard);
        }
    }
}

fn run_shortcut_cli(args: &[String]) -> Option<i32> {
    let requested = if args.iter().any(|arg| arg == "--restore-native-clipboard") {
        Some(false)
    } else {
        args.windows(2)
            .find(|pair| pair[0] == "--set-shortcut-mode")
            .and_then(|pair| match pair[1].as_str() {
                "replace" => Some(true),
                "isolate" => Some(false),
                _ => None,
            })
    }?;
    let _ = db::migrate_legacy_data_dir();
    let data_dir = db::default_data_dir();
    let database = db::Database::open(&data_dir.join("history.db")).ok()?;
    let store = SharedStore::new(database, data_dir);
    Some(match runtime::set_shortcut_mode(&store, requested) {
        Ok(()) => 0,
        Err(_) => 1,
    })
}

fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("escape", ClosePanel, Some("PasteflowPanel")),
        KeyBinding::new("enter", PasteSelected, Some("PasteflowPanel")),
        KeyBinding::new("up", SelectPrevious, Some("PasteflowPanel")),
        KeyBinding::new("down", SelectNext, Some("PasteflowPanel")),
        KeyBinding::new("ctrl-c", CopySelected, Some("PasteflowPanel")),
        KeyBinding::new("ctrl-f", FocusSearch, Some("PasteflowPanel")),
        KeyBinding::new("ctrl-d", ToggleFavorite, Some("PasteflowPanel")),
        KeyBinding::new("ctrl-p", TogglePinned, Some("PasteflowPanel")),
        KeyBinding::new("delete", DeleteSelected, Some("PasteflowPanel")),
        KeyBinding::new("ctrl-comma", OpenSettings, Some("PasteflowPanel")),
    ]);
}

fn popup_bounds(cx: &App) -> Bounds<gpui::Pixels> {
    let display = cx.primary_display();
    display
        .map(|display| {
            let bounds = display.bounds();
            let width = px(420.);
            let height = px(640.);
            Bounds::new(
                point(
                    bounds.right() - width - px(12.),
                    bounds.bottom() - height - px(12.),
                ),
                size(width, height),
            )
        })
        .unwrap_or_else(|| Bounds::new(point(px(800.), px(120.)), size(px(420.), px(640.))))
}

fn open_panel(
    cx: &mut App,
    store: SharedStore,
    sender: async_channel::Sender<AppEvent>,
    bounds: Bounds<gpui::Pixels>,
) {
    if cx.global::<RuntimeState>().panel.is_some() || cx.global::<RuntimeState>().panel_opening {
        return;
    }
    cx.global_mut::<RuntimeState>().panel_opening = true;
    let store_for_view = store.clone();
    let sender_for_view = sender.clone();
    let display_id = cx
        .displays()
        .into_iter()
        .find(|display| display.bounds().contains(&bounds.center()))
        .map(|display| display.id())
        .or_else(|| cx.primary_display().map(|display| display.id()));
    let opening = gpui_kit::open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            // GPUI 默认按主显示器校验 window_bounds；不指定目标显示器时，
            // 第二块屏幕上的坐标会被误判为越界并回退到主屏默认大窗口。
            display_id,
            titlebar: None,
            focus: true,
            show: true,
            kind: WindowKind::PopUp,
            is_movable: true,
            is_resizable: false,
            is_minimizable: false,
            window_background: gpui::WindowBackgroundAppearance::Transparent,
            ..Default::default()
        },
        cx,
        move |window, cx| {
            if let Ok(handle) = window.window_handle() {
                if let RawWindowHandle::Win32(handle) = handle.as_raw() {
                    runtime::tune_popup_window(handle.hwnd.get() as _);
                }
            }
            window.activate_window();
            cx.new(|cx| PanelView::new(window, cx, store_for_view, sender_for_view))
        },
    );
    cx.spawn(async move |cx| {
        let result = opening.await;
        cx.update(|cx| {
            cx.global_mut::<RuntimeState>().panel_opening = false;
            match result {
                Ok((window, view)) => {
                    runtime::mark_panel_open(true);
                    cx.global_mut::<RuntimeState>().panel = Some(PanelWindow { window, view });
                    cx.activate(true);
                }
                Err(error) => {
                    runtime::mark_panel_open(false);
                    runtime::show_native_message(
                        "无法打开 FuckThePaste 面板",
                        &error.to_string(),
                        true,
                    );
                }
            }
        });
    })
    .detach();
}

fn open_settings(cx: &mut App) {
    if let Some(settings) = cx.global::<RuntimeState>().settings.as_ref() {
        let handle = settings.window;
        let view = settings.view.clone();
        view.update(cx, |view, cx| view.refresh(cx));
        let _ = handle.update(cx, |_, window, _| window.activate_window());
        return;
    }
    remove_panel(cx);
    let store = cx.global::<RuntimeState>().store.clone();
    let sender = cx.global::<RuntimeState>().bridge.sender.clone();
    // 侧栏 196px + 内容区左右留白 60px + 内容最大宽度 760px。
    // 初始窗口必须覆盖完整内容，不能让右侧控件在首次打开时被裁切。
    let bounds = WindowBounds::centered(None, size(px(1040.), px(680.)), cx);
    let opening = gpui_kit::open_window(
        WindowOptions {
            window_bounds: Some(bounds),
            titlebar: Some(gpui::TitlebarOptions {
                title: Some("FuckThePaste 设置".into()),
                appears_transparent: false,
                traffic_light_position: None,
            }),
            kind: WindowKind::Normal,
            is_resizable: true,
            is_minimizable: true,
            window_min_size: Some(size(px(1000.), px(580.))),
            ..Default::default()
        },
        cx,
        move |window, cx| cx.new(|cx| SettingsView::new(window, cx, store, sender)),
    );
    cx.spawn(async move |cx| {
        let result = opening.await;
        cx.update(|cx| match result {
            Ok((window, view)) => {
                cx.global_mut::<RuntimeState>().settings = Some(SettingsWindow { window, view });
                cx.activate(true);
            }
            Err(error) => {
                runtime::show_native_message("无法打开设置窗口", &error.to_string(), true);
            }
        });
    })
    .detach();
}

fn remove_panel(cx: &mut App) {
    if let Some(panel) = cx.global_mut::<RuntimeState>().panel.take() {
        runtime::mark_panel_open(false);
        let _ = panel
            .window
            .update(cx, |_, window, _| window.remove_window());
    }
}

fn remove_settings(cx: &mut App) {
    if let Some(settings) = cx.global_mut::<RuntimeState>().settings.take() {
        let _ = settings
            .window
            .update(cx, |_, window, _| window.remove_window());
    }
}

fn handle_app_event(cx: &mut App, event: AppEvent) {
    match event {
        AppEvent::ShowPanel { x, y } => {
            // 设置窗与剪贴板弹层同时存在时，部分 DPI 环境会重复计算第二个
            // GPUI 窗口的缩放因子。呼出前关闭设置窗，保持面板尺寸稳定。
            if cx.global::<RuntimeState>().settings.is_some() {
                remove_settings(cx);
            }
            if cx.global::<RuntimeState>().panel.is_some()
                || cx.global::<RuntimeState>().panel_opening
            {
                remove_panel(cx);
                return;
            }
            let store = cx.global::<RuntimeState>().store.clone();
            let sender = cx.global::<RuntimeState>().bridge.sender.clone();
            let bounds = Bounds::new(
                point(px(x.max(8.)), px(y.max(8.))),
                size(px(420.), px(640.)),
            );
            open_panel(cx, store, sender, bounds);
        }
        AppEvent::ShowSettings => open_settings(cx),
        AppEvent::HidePanels => remove_panel(cx),
        AppEvent::ForegroundLost => remove_panel(cx),
        AppEvent::ClipboardChanged(id) => {
            let panel = cx
                .global::<RuntimeState>()
                .panel
                .as_ref()
                .map(|panel| panel.view.clone());
            if let Some(view) = panel {
                view.update(cx, |view, cx| view.reload(Some(id), cx));
            }
            let settings = cx
                .global::<RuntimeState>()
                .settings
                .as_ref()
                .map(|settings| settings.view.clone());
            if let Some(view) = settings {
                view.update(cx, |view, cx| view.refresh(cx));
            }
        }
        AppEvent::PasteSelected(id) => paste_item(cx, id),
        AppEvent::UpdateCheckFinished(result) => {
            let settings = cx
                .global::<RuntimeState>()
                .settings
                .as_ref()
                .map(|settings| settings.view.clone());
            if let Some(view) = settings {
                view.update(cx, |view, cx| view.update_result(result, cx));
            } else if let Ok(Some(update)) = result {
                runtime::show_native_message(
                    "FuckThePaste 有新版本",
                    &format!(
                        "发现 v{}。打开“设置 → 更新与关于”即可下载并安装。",
                        update.version
                    ),
                    false,
                );
            }
        }
        AppEvent::UpdateDownloadFinished(result) => {
            let settings = cx
                .global::<RuntimeState>()
                .settings
                .as_ref()
                .map(|settings| settings.view.clone());
            if let Some(view) = settings {
                view.update(cx, |view, cx| view.download_result(result, cx));
            }
        }
        AppEvent::Quit => {
            cx.global::<RuntimeState>().bridge.shutdown();
            cx.quit();
        }
    }
}

fn paste_item(cx: &mut App, id: i64) {
    let store = cx.global::<RuntimeState>().store.clone();
    let Ok(Some(item)) = store.get(id) else {
        return;
    };
    store.ignore_next_clipboard();
    if clipboard::write(std::ptr::null_mut(), &item).is_err() {
        return;
    }
    let _ = store.touch(id);
    remove_panel(cx);
    if store.setting_bool(SETTING_PASTE_AFTER_SELECT, true) {
        runtime::paste_to_target(
            NativeBridge::paste_target() as isize,
            Duration::from_millis(85),
        );
    }
}
