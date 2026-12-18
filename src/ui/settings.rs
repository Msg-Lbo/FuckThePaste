use std::time::{Duration, Instant};

use gpui::{
    div, px, rgb, Animation, AnimationExt as _, Context, FontWeight, IntoElement, ParentElement,
    Window,
};
use gpui_kit as gpui;
use gpui_kit::{
    base::Disableable,
    component::{
        button::{Button, ButtonVariants},
        switch::Switch,
        Theme, ThemeMode,
    },
    prelude::*,
};

use crate::{
    runtime::{self, AppEvent},
    store::{
        SharedStore, SETTING_AUTO_UPDATE, SETTING_HISTORY_LIMIT, SETTING_PASTE_AFTER_SELECT,
        SETTING_THEME,
    },
    ui::theme::{
        icon, Palette, ICON_CLIPBOARD, ICON_DRIVE, ICON_REFRESH, ICON_SETTINGS, ICON_STAR,
    },
    updater::{self, AvailableUpdate},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    General,
    Appearance,
    Storage,
    Update,
}

pub struct SettingsView {
    store: SharedStore,
    sender: async_channel::Sender<AppEvent>,
    section: Section,
    startup: bool,
    auto_update: bool,
    paste_after_select: bool,
    paused: bool,
    replace_clipboard: bool,
    history_count: i64,
    history_limit: i64,
    checking: bool,
    downloading: bool,
    available_update: Option<AvailableUpdate>,
    status: Option<(String, Instant)>,
}

impl SettingsView {
    pub fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        store: SharedStore,
        sender: async_channel::Sender<AppEvent>,
    ) -> Self {
        let light = store.setting(SETTING_THEME).as_deref() == Some("light");
        Theme::change(
            if light {
                ThemeMode::Light
            } else {
                ThemeMode::Dark
            },
            Some(window),
            cx,
        );
        Self {
            startup: runtime::startup_enabled(),
            auto_update: store.setting_bool(SETTING_AUTO_UPDATE, true),
            paste_after_select: store.setting_bool(SETTING_PASTE_AFTER_SELECT, true),
            paused: store.capture_paused(),
            replace_clipboard: store.setting(runtime::SETTING_SHORTCUT_MODE).as_deref()
                == Some(runtime::SHORTCUT_MODE_REPLACE),
            history_count: store.count(),
            history_limit: store.setting_i64(SETTING_HISTORY_LIMIT, 5000),
            store,
            sender,
            section: Section::General,
            checking: false,
            downloading: false,
            available_update: None,
            status: None,
        }
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.startup = runtime::startup_enabled();
        self.auto_update = self.store.setting_bool(SETTING_AUTO_UPDATE, true);
        self.paste_after_select = self.store.setting_bool(SETTING_PASTE_AFTER_SELECT, true);
        self.paused = self.store.capture_paused();
        self.replace_clipboard = self
            .store
            .setting(runtime::SETTING_SHORTCUT_MODE)
            .as_deref()
            == Some(runtime::SHORTCUT_MODE_REPLACE);
        self.history_count = self.store.count();
        self.history_limit = self.store.setting_i64(SETTING_HISTORY_LIMIT, 5000);
        cx.notify();
    }

    pub fn update_result(
        &mut self,
        result: Result<Option<AvailableUpdate>, String>,
        cx: &mut Context<Self>,
    ) {
        self.checking = false;
        match result {
            Ok(Some(update)) => {
                self.status = Some((
                    format!("发现新版本 v{}，可以下载并安装", update.version),
                    Instant::now(),
                ));
                self.available_update = Some(update);
            }
            Ok(None) => {
                self.available_update = None;
                self.status = Some(("当前已经是最新版本".into(), Instant::now()));
            }
            Err(error) => {
                self.status = Some((format!("检查更新失败：{error}"), Instant::now()));
            }
        }
        cx.notify();
    }

    pub fn download_result(
        &mut self,
        result: Result<std::path::PathBuf, String>,
        cx: &mut Context<Self>,
    ) {
        self.downloading = false;
        match result {
            Ok(staged) => match updater::launch_updater_and_exit(&staged) {
                Ok(()) => {
                    self.status = Some(("校验通过，正在重启并更新…".into(), Instant::now()));
                    let _ = self.sender.send_blocking(AppEvent::Quit);
                }
                Err(error) => {
                    self.status = Some((format!("启动更新失败：{error}"), Instant::now()));
                }
            },
            Err(error) => {
                self.status = Some((format!("下载更新失败：{error}"), Instant::now()));
            }
        }
        cx.notify();
    }

    fn check_update(&mut self, cx: &mut Context<Self>) {
        if self.checking || self.downloading {
            return;
        }
        self.checking = true;
        self.available_update = None;
        self.status = Some(("正在连接 GitHub 检查更新…".into(), Instant::now()));
        runtime::run_update_check(self.sender.clone());
        cx.notify();
    }

    fn download_update(&mut self, cx: &mut Context<Self>) {
        let Some(update) = self.available_update.clone() else {
            return;
        };
        if self.downloading {
            return;
        }
        self.downloading = true;
        self.status = Some((
            format!("正在下载并校验 v{}…", update.version),
            Instant::now(),
        ));
        runtime::run_update_download(self.sender.clone(), update);
        cx.notify();
    }

    fn nav_button(
        &self,
        section: Section,
        label: &'static str,
        icon_bytes: &'static [u8],
        palette: Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let active = self.section == section;
        div()
            .id(label)
            .h(px(38.))
            .px_3()
            .rounded_lg()
            .flex()
            .items_center()
            .gap_3()
            .cursor_pointer()
            .text_size(px(13.))
            .font_weight(if active {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::NORMAL
            })
            .text_color(if active {
                palette.text
            } else {
                palette.text_soft
            })
            .when(active, |button| button.bg(palette.accent_soft))
            .hover(|style| style.bg(palette.card_hover))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.section = section;
                cx.notify();
            }))
            .child(icon(
                icon_bytes,
                if active { palette.accent } else { palette.icon },
                16.,
            ))
            .child(label)
    }
}

impl Render for SettingsView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = Palette::from_store(&self.store);
        let weak = cx.entity().downgrade();

        let startup_view = weak.clone();
        let auto_update_view = weak.clone();
        let paste_view = weak.clone();
        let paused_view = weak.clone();
        let isolate_view = weak.clone();
        let replace_view = weak.clone();

        let content = match self.section {
            Section::General => div()
                .flex()
                .flex_col()
                .gap_4()
                .child(
                    div()
                        .p_5()
                        .rounded_xl()
                        .border_1()
                        .border_color(palette.border)
                        .bg(palette.card)
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(
                            div()
                                .text_size(px(15.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("Win+V 工作方式"),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(palette.muted)
                                .child("可以选择只隔离系统快捷键，也可以禁用 Windows 自带剪贴板历史，由 FuckThePaste 独占 Win+V。"),
                        )
                        .child(
                            div()
                                .flex()
                                .gap_3()
                                .child(shortcut_mode_choice(
                                    "隔离系统快捷键",
                                    "不修改 Windows 设置；通过键盘钩子拦截并隔离 Win+V。",
                                    "isolate",
                                    !self.replace_clipboard,
                                    palette,
                                    move |window, cx| {
                                        let _ = isolate_view.update(cx, |this, cx| {
                                            match runtime::set_shortcut_mode(&this.store, false) {
                                                Ok(()) => {
                                                    this.replace_clipboard = false;
                                                    this.status = Some((
                                                        "已切换为隔离系统快捷键".into(),
                                                        Instant::now(),
                                                    ));
                                                }
                                                Err(error) => {
                                                    this.status = Some((
                                                        format!("切换失败：{error}"),
                                                        Instant::now(),
                                                    ));
                                                }
                                            }
                                            cx.notify();
                                        });
                                        let _ = window;
                                    },
                                ))
                                .child(shortcut_mode_choice(
                                    "替换系统剪贴板",
                                    "关闭 Windows 剪贴板历史与云同步，由 FuckThePaste 完全接管 Win+V。",
                                    "replace",
                                    self.replace_clipboard,
                                    palette,
                                    move |window, cx| {
                                        let _ = replace_view.update(cx, |this, cx| {
                                            match runtime::set_shortcut_mode(&this.store, true) {
                                                Ok(()) => {
                                                    this.replace_clipboard = true;
                                                    this.status = Some((
                                                        "已替换系统剪贴板；Windows 自带历史与云同步已关闭".into(),
                                                        Instant::now(),
                                                    ));
                                                }
                                                Err(error) => {
                                                    this.status = Some((
                                                        format!("替换失败：{error}"),
                                                        Instant::now(),
                                                    ));
                                                }
                                            }
                                            cx.notify();
                                        });
                                        let _ = window;
                                    },
                                )),
                        ),
                )
                .child(setting_card(
                    "开机自动启动",
                    "登录 Windows 后在后台静默运行，不主动弹出窗口。",
                    palette,
                    Switch::new("startup-switch")
                        .checked(self.startup)
                        .on_change(move |checked, _, cx| {
                            let checked = *checked;
                            let result = runtime::set_startup(checked);
                            let _ = startup_view.update(cx, |this, cx| {
                                this.startup = checked;
                                this.status = Some((
                                    match result {
                                        Ok(()) if checked => "已开启开机启动".into(),
                                        Ok(()) => "已关闭开机启动".into(),
                                        Err(error) => format!("修改失败：{error}"),
                                    },
                                    Instant::now(),
                                ));
                                cx.notify();
                            });
                        })
                        .into_any_element(),
                ))
                .child(setting_card(
                    "选择记录后自动粘贴",
                    "点击卡片或按 Enter 时，恢复剪贴板并向前一个窗口发送 Ctrl+V。关闭后只复制。",
                    palette,
                    Switch::new("paste-after-select")
                        .checked(self.paste_after_select)
                        .on_change(move |checked, _, cx| {
                            let checked = *checked;
                            let _ = paste_view.update(cx, |this, cx| {
                                let _ = this.store.set_bool(SETTING_PASTE_AFTER_SELECT, checked);
                                this.paste_after_select = checked;
                                cx.notify();
                            });
                        })
                        .into_any_element(),
                ))
                .child(setting_card(
                    "启动后自动检查更新",
                    "每次启动后在后台查询 GitHub Release；不会在未确认时安装。",
                    palette,
                    Switch::new("auto-update")
                        .checked(self.auto_update)
                        .on_change(move |checked, _, cx| {
                            let checked = *checked;
                            let _ = auto_update_view.update(cx, |this, cx| {
                                let _ = this.store.set_bool(SETTING_AUTO_UPDATE, checked);
                                this.auto_update = checked;
                                cx.notify();
                            });
                        })
                        .into_any_element(),
                ))
                .child(setting_card(
                    "暂停记录",
                    "暂时忽略新的剪贴板内容；已有历史、收藏和置顶不会受影响。",
                    palette,
                    Switch::new("pause-capture")
                        .checked(self.paused)
                        .on_change(move |checked, _, cx| {
                            let checked = *checked;
                            let _ = paused_view.update(cx, |this, cx| {
                                let _ = this.store.set_capture_paused(checked);
                                this.paused = checked;
                                cx.notify();
                            });
                        })
                        .into_any_element(),
                ))
                .into_any_element(),

            Section::Appearance => {
                let dark_view = weak.clone();
                let light_view = weak.clone();
                div()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(
                        div()
                            .p_5()
                            .rounded_xl()
                            .border_1()
                            .border_color(palette.border)
                            .bg(palette.card)
                            .flex()
                            .flex_col()
                            .gap_4()
                            .child(
                                div()
                                    .text_size(px(15.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("界面主题"),
                            )
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .text_color(palette.muted)
                                    .child("剪贴板弹层与设置窗口会同时切换，立即生效。"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .gap_3()
                                    .child(theme_choice(
                                        "深邃暗色",
                                        "适合长时间使用和快速扫描",
                                        true,
                                        !palette.light,
                                        palette,
                                        move |window, cx| {
                                            Theme::change(ThemeMode::Dark, Some(window), cx);
                                            let _ = dark_view.update(cx, |this, cx| {
                                                let _ =
                                                    this.store.set_setting(SETTING_THEME, "dark");
                                                cx.notify();
                                            });
                                        },
                                    ))
                                    .child(theme_choice(
                                        "清爽浅色",
                                        "更明亮，适合白天和浅色桌面",
                                        false,
                                        palette.light,
                                        palette,
                                        move |window, cx| {
                                            Theme::change(ThemeMode::Light, Some(window), cx);
                                            let _ = light_view.update(cx, |this, cx| {
                                                let _ =
                                                    this.store.set_setting(SETTING_THEME, "light");
                                                cx.notify();
                                            });
                                        },
                                    )),
                            ),
                    )
                    .into_any_element()
            }

            Section::Storage => {
                let clear_view = weak.clone();
                let folder_view = weak.clone();
                div()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(
                        div()
                            .p_5()
                            .rounded_xl()
                            .border_1()
                            .border_color(palette.border)
                            .bg(palette.card)
                            .flex()
                            .items_center()
                            .gap_4()
                            .child(icon(ICON_DRIVE, palette.accent, 24.))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_size(px(15.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(format!("{} 条本地记录", self.history_count)),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .text_color(palette.muted)
                                            .child(format!(
                                                "普通记录最多保留最近 {} 条；收藏和置顶不参与上限裁剪。",
                                                self.history_limit
                                            )),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .p_5()
                            .rounded_xl()
                            .border_1()
                            .border_color(palette.border)
                            .bg(palette.card)
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child(
                                div()
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("普通历史保留数量"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .gap_2()
                                    .children([1000i64, 5000, 10000, 50000].into_iter().map(
                                        |limit| {
                                            let active = self.history_limit == limit;
                                            let view = weak.clone();
                                            div()
                                                .id(("history-limit", limit as usize))
                                                .px_3()
                                                .py_2()
                                                .rounded_lg()
                                                .border_1()
                                                .border_color(if active {
                                                    palette.accent
                                                } else {
                                                    palette.border
                                                })
                                                .bg(if active {
                                                    palette.accent_soft
                                                } else {
                                                    palette.bg_elevated
                                                })
                                                .text_size(px(13.))
                                                .cursor_pointer()
                                                .on_click(move |_, _, cx| {
                                                    let _ = view.update(cx, |this, cx| {
                                                        let _ = this.store.set_setting(
                                                            SETTING_HISTORY_LIMIT,
                                                            &limit.to_string(),
                                                        );
                                                        this.history_limit = limit;
                                                        cx.notify();
                                                    });
                                                })
                                                .child(format!("{limit} 条"))
                                        },
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_3()
                            .child(
                                Button::new("open-data-folder")
                                    .label("打开数据目录")
                                    .on_click(move |_, _, cx| {
                                        let _ = folder_view.update(cx, |this, _| {
                                            let _ = runtime::open_external(
                                                &this.store.data_dir().to_string_lossy(),
                                            );
                                        });
                                    }),
                            )
                            .child(
                                Button::new("clear-history")
                                    .label("清理未保护记录")
                                    .on_click(move |_, _, cx| {
                                        let _ = clear_view.update(cx, |this, cx| {
                                            match this.store.clear_unprotected() {
                                                Ok(count) => {
                                                    this.history_count = this.store.count();
                                                    this.status = Some((
                                                        format!("已清理 {count} 条普通记录"),
                                                        Instant::now(),
                                                    ));
                                                }
                                                Err(error) => {
                                                    this.status = Some((
                                                        format!("清理失败：{error}"),
                                                        Instant::now(),
                                                    ));
                                                }
                                            }
                                            cx.notify();
                                        });
                                    }),
                            ),
                    )
                    .into_any_element()
            }

            Section::Update => {
                let check_view = weak.clone();
                let download_view = weak.clone();
                let browser_view = weak.clone();
                let update_notes = self
                    .available_update
                    .as_ref()
                    .map(|update| update.notes.trim().to_string())
                    .filter(|notes| !notes.is_empty());
                div()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(
                        div()
                            .p_5()
                            .rounded_xl()
                            .border_1()
                            .border_color(palette.border)
                            .bg(palette.card)
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_3()
                                    .child(icon(ICON_CLIPBOARD, palette.accent, 26.))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .child(
                                                div()
                                                    .text_size(px(17.))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .child("FuckThePaste"),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(12.))
                                                    .text_color(palette.muted)
                                                    .child(format!(
                                                        "当前版本 v{} · GPUI 原生界面",
                                                        env!("CARGO_PKG_VERSION")
                                                    )),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .text_color(palette.text_soft)
                                    .child("更新包从本仓库 GitHub Release 下载，通过 SHA-256 校验后替换当前程序并重启。"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .gap_3()
                                    .child(
                                        Button::new("check-update")
                                            .primary()
                                            .label(if self.checking {
                                                "正在检查…"
                                            } else {
                                                "检查更新"
                                            })
                                            .disabled(self.checking || self.downloading)
                                            .on_click(move |_, _, cx| {
                                                let _ = check_view.update(cx, |this, cx| {
                                                    this.check_update(cx);
                                                });
                                            }),
                                    )
                                    .when(self.available_update.is_some(), |buttons| {
                                        buttons.child(
                                            Button::new("download-update")
                                                .label(if self.downloading {
                                                    "正在下载…"
                                                } else {
                                                    "下载并安装"
                                                })
                                                .disabled(self.downloading)
                                                .on_click(move |_, _, cx| {
                                                    let _ = download_view.update(cx, |this, cx| {
                                                        this.download_update(cx);
                                                    });
                                                }),
                                        )
                                    }),
                            ),
                    )
                    .when(update_notes.is_some(), |content| {
                        content.child(
                            div()
                                .p_5()
                                .rounded_xl()
                                .border_1()
                                .border_color(palette.border)
                                .bg(palette.card)
                                .flex()
                                .flex_col()
                                .gap_2()
                                .child(
                                    div()
                                        .text_size(px(13.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child("版本更新说明"),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(palette.text_soft)
                                        .child(update_notes.unwrap_or_default()),
                                ),
                        )
                    })
                    .child(
                        div()
                            .p_5()
                            .rounded_xl()
                            .border_1()
                            .border_color(palette.border)
                            .bg(palette.card)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_size(px(14.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child("项目主页与问题反馈"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .text_color(palette.muted)
                                            .child("github.com/Msg-Lbo/FuckThePaste"),
                                    ),
                            )
                            .child(
                                Button::new("open-github")
                                    .label("在浏览器打开")
                                    .on_click(move |_, _, cx| {
                                        let _ = browser_view.update(cx, |_, _| {
                                            let _ = runtime::open_external(
                                                "https://github.com/Msg-Lbo/FuckThePaste",
                                            );
                                        });
                                    }),
                            ),
                    )
                    .into_any_element()
            }
        };

        let status = self
            .status
            .as_ref()
            .filter(|(_, at)| at.elapsed() < Duration::from_secs(12))
            .map(|(text, _)| text.clone());
        let section_id = match self.section {
            Section::General => 0u64,
            Section::Appearance => 1,
            Section::Storage => 2,
            Section::Update => 3,
        };

        div()
            .size_full()
            .flex()
            .bg(palette.bg)
            .text_color(palette.text)
            .font_family("Microsoft YaHei UI")
            .child(
                div()
                    .w(px(196.))
                    .h_full()
                    .px_3()
                    .py_5()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .border_r_1()
                    .border_color(palette.border)
                    .bg(palette.bg_elevated)
                    .child(
                        div()
                            .px_2()
                            .pb_4()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .size(px(34.))
                                    .rounded_lg()
                                    .bg(palette.accent)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(icon(ICON_CLIPBOARD, gpui::rgb(0xffffff), 19.)),
                            )
                            .child(
                                div()
                                    .text_size(px(16.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("FuckThePaste 设置"),
                            ),
                    )
                    .child(self.nav_button(Section::General, "通用", ICON_SETTINGS, palette, cx))
                    .child(self.nav_button(Section::Appearance, "外观", ICON_STAR, palette, cx))
                    .child(self.nav_button(Section::Storage, "存储", ICON_DRIVE, palette, cx))
                    .child(self.nav_button(
                        Section::Update,
                        "更新与关于",
                        ICON_REFRESH,
                        palette,
                        cx,
                    ))
                    .child(div().flex_1())
                    .child(
                        div()
                            .px_2()
                            .text_size(px(11.))
                            .text_color(palette.muted)
                            .child(format!("v{} · 数据仅保存在本机", env!("CARGO_PKG_VERSION"))),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .h(px(68.))
                            .px(px(30.))
                            .flex()
                            .items_center()
                            .justify_between()
                            .border_b_1()
                            .border_color(palette.border)
                            .child(
                                div()
                                    .text_size(px(22.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(section_title(self.section)),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(palette.muted)
                                    .child("更改会立即保存"),
                            ),
                    )
                    .child(
                        div()
                            .id("settings-scroll")
                            .flex_1()
                            .overflow_y_scroll()
                            .p(px(30.))
                            .child(
                                div()
                                    .max_w(px(760.))
                                    .with_animation(
                                        ("settings-section", section_id),
                                        Animation::new(Duration::from_millis(140)),
                                        |section, delta| {
                                            section.opacity(delta).top(px((1. - delta) * 6.))
                                        },
                                    )
                                    .child(content),
                            ),
                    ),
            )
            .when(status.is_some(), |root| {
                root.child(
                    div()
                        .absolute()
                        .bottom(px(20.))
                        .right(px(24.))
                        .max_w(px(460.))
                        .px_4()
                        .py_3()
                        .rounded_lg()
                        .border_1()
                        .border_color(palette.border_selected)
                        .bg(palette.card_selected)
                        .shadow_lg()
                        .text_size(px(13.))
                        .child(status.unwrap_or_default()),
                )
            })
    }
}

fn section_title(section: Section) -> &'static str {
    match section {
        Section::General => "通用",
        Section::Appearance => "外观",
        Section::Storage => "存储与历史",
        Section::Update => "更新与关于",
    }
}

fn setting_card(
    title: &'static str,
    description: &'static str,
    palette: Palette,
    control: gpui::AnyElement,
) -> impl IntoElement {
    div()
        .p_5()
        .rounded_xl()
        .border_1()
        .border_color(palette.border)
        .bg(palette.card)
        .flex()
        .items_center()
        .gap_5()
        .child(
            div()
                .flex_1()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_size(px(15.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(palette.muted)
                        .child(description),
                ),
        )
        .child(control)
}

fn theme_choice(
    title: &'static str,
    description: &'static str,
    dark: bool,
    active: bool,
    palette: Palette,
    handler: impl Fn(&mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(title)
        .flex_1()
        .p_4()
        .rounded_xl()
        .border_1()
        .border_color(if active {
            palette.accent
        } else {
            palette.border
        })
        .bg(if active {
            palette.accent_soft
        } else {
            palette.bg_elevated
        })
        .flex()
        .flex_col()
        .gap_3()
        .cursor_pointer()
        .on_click(move |_, window, cx| handler(window, cx))
        .child(
            div()
                .h(px(74.))
                .w_full()
                .rounded_lg()
                .bg(if dark { rgb(0x0b0e14) } else { rgb(0xf4f6fa) })
                .border_1()
                .border_color(if dark { rgb(0x273241) } else { rgb(0xd5dce8) })
                .p_3()
                .flex()
                .flex_col()
                .gap_2()
                .child(div().h(px(10.)).w(px(64.)).rounded_full().bg(if dark {
                    rgb(0x38d5d9)
                } else {
                    rgb(0x286fd6)
                }))
                .child(div().h(px(22.)).w_full().rounded_md().bg(if dark {
                    rgb(0x10243a)
                } else {
                    rgb(0xe8f3ff)
                })),
        )
        .child(
            div()
                .text_size(px(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
        .child(
            div()
                .text_size(px(12.))
                .text_color(palette.muted)
                .child(description),
        )
}

fn shortcut_mode_choice(
    title: &'static str,
    description: &'static str,
    id: &'static str,
    active: bool,
    palette: Palette,
    handler: impl Fn(&mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .flex_1()
        .min_w_0()
        .min_h(px(86.))
        .p_4()
        .rounded_xl()
        .border_1()
        .border_color(if active {
            palette.accent
        } else {
            palette.border
        })
        .bg(if active {
            palette.accent_soft
        } else {
            palette.bg_elevated
        })
        .flex()
        .flex_col()
        .gap_2()
        .cursor_pointer()
        .on_click(move |_, window, cx| handler(window, cx))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().size(px(10.)).rounded_full().bg(if active {
                    palette.accent
                } else {
                    palette.border
                }))
                .child(
                    div()
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                ),
        )
        .child(
            div()
                .text_size(px(11.))
                .text_color(palette.muted)
                .child(description),
        )
}
