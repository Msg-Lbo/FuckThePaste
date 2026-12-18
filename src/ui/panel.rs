use std::time::{Duration, Instant};

use crate::{
    clipboard,
    models::ClipRow,
    runtime::AppEvent,
    store::SharedStore,
    ui::theme::{
        icon, Palette, ICON_CLIPBOARD, ICON_FOLDER, ICON_GRID, ICON_IMAGE, ICON_LINK, ICON_MORE,
        ICON_PIN, ICON_SEARCH, ICON_SETTINGS, ICON_STAR, ICON_TEXT, ICON_TRASH, ICON_X,
    },
};
use chrono::{DateTime, Local};
use gpui::{
    div, img, px, uniform_list, Animation, AnimationExt as _, AnyElement, Context, Entity,
    Focusable, FontWeight, InteractiveElement, IntoElement, ObjectFit, ParentElement,
    ScrollStrategy, SharedString, Subscription, UniformListScrollHandle, Window,
};
use gpui_kit as gpui;
use gpui_kit::{
    actions,
    component::input::{Input, InputEvent, InputState},
    prelude::*,
};

actions!(
    fuckthepaste_panel,
    [
        ClosePanel,
        PasteSelected,
        CopySelected,
        SelectPrevious,
        SelectNext,
        FocusSearch,
        ToggleFavorite,
        TogglePinned,
        DeleteSelected,
        OpenSettings,
    ]
);

const FILTERS: [(&str, i64); 5] = [
    ("全部", 0),
    ("收藏", 1),
    ("文本", 3),
    ("图片", 4),
    ("文件", 5),
];

pub struct PanelView {
    store: SharedStore,
    sender: async_channel::Sender<AppEvent>,
    search: Entity<InputState>,
    rows: Vec<ClipRow>,
    selected: Option<usize>,
    filter: i64,
    scroll: UniformListScrollHandle,
    menu_open: bool,
    activated_once: bool,
    notice: Option<(String, Instant)>,
    _subscriptions: Vec<Subscription>,
}

impl PanelView {
    pub fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        store: SharedStore,
        sender: async_channel::Sender<AppEvent>,
    ) -> Self {
        let search = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("搜索剪贴板、链接或文件…")
                .default_value("")
        });
        let input_subscription = cx.subscribe(&search, |this, _, event, cx| match event {
            InputEvent::Change => this.reload(None, cx),
            InputEvent::PressEnter { .. } => {
                if let Some(id) = this.selected_id() {
                    let _ = this.sender.send_blocking(AppEvent::PasteSelected(id));
                }
            }
            InputEvent::Focus | InputEvent::Blur => {}
        });
        let activation_subscription = cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.activated_once = true;
            } else if this.activated_once {
                window.remove_window();
            }
            cx.notify();
        });

        let mut panel = Self {
            store,
            sender,
            search: search.clone(),
            rows: Vec::new(),
            selected: None,
            filter: 0,
            scroll: UniformListScrollHandle::new(),
            menu_open: false,
            activated_once: true,
            notice: None,
            _subscriptions: vec![input_subscription, activation_subscription],
        };
        panel.reload(None, cx);
        window.focus(&search.read(cx).focus_handle(cx), cx);
        panel
    }

    pub fn reload(&mut self, preferred_id: Option<i64>, cx: &mut Context<Self>) {
        let query = self.search.read(cx).value().to_string();
        match self.store.list(&query, self.filter) {
            Ok(rows) => {
                self.rows = rows;
                self.selected = preferred_id
                    .and_then(|id| self.rows.iter().position(|row| row.id == id))
                    .or_else(|| (!self.rows.is_empty()).then_some(0));
                if let Some(index) = self.selected {
                    self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
                }
            }
            Err(error) => self.notice = Some((format!("读取历史失败：{error}"), Instant::now())),
        }
        cx.notify();
    }

    fn selected_id(&self) -> Option<i64> {
        self.selected
            .and_then(|index| self.rows.get(index))
            .map(|row| row.id)
    }

    fn send(&self, event: AppEvent) {
        let _ = self.sender.send_blocking(event);
    }

    fn close(&self) {
        self.send(AppEvent::HidePanels);
    }

    fn paste_action(&mut self, _: &PasteSelected, _window: &mut Window, _cx: &mut Context<Self>) {
        if let Some(id) = self.selected_id() {
            self.send(AppEvent::PasteSelected(id));
        }
    }

    fn copy_action(&mut self, _: &CopySelected, _window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.selected_id() {
            self.copy_by_id(id, cx);
        }
    }

    fn copy_by_id(&mut self, id: i64, cx: &mut Context<Self>) {
        match self.store.get(id) {
            Ok(Some(item)) => {
                self.store.ignore_next_clipboard();
                match clipboard::write(std::ptr::null_mut(), &item) {
                    Ok(()) => {
                        let _ = self.store.touch(id);
                        self.notice = Some(("已复制到剪贴板".into(), Instant::now()));
                        self.reload(Some(id), cx);
                    }
                    Err(error) => {
                        self.notice = Some((format!("复制失败：{error}"), Instant::now()));
                        cx.notify();
                    }
                }
            }
            _ => {
                self.notice = Some(("记录不存在或已被清理".into(), Instant::now()));
                cx.notify();
            }
        }
    }

    fn close_action(&mut self, _: &ClosePanel, _window: &mut Window, _cx: &mut Context<Self>) {
        self.close();
    }

    fn select_previous(
        &mut self,
        _: &SelectPrevious,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.move_selection(-1, cx);
    }

    fn select_next(&mut self, _: &SelectNext, _window: &mut Window, cx: &mut Context<Self>) {
        self.move_selection(1, cx);
    }

    fn move_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.rows.is_empty() {
            return;
        }
        let current = self.selected.unwrap_or(0) as isize;
        let next = (current + delta).clamp(0, self.rows.len() as isize - 1) as usize;
        self.selected = Some(next);
        self.scroll.scroll_to_item(next, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn focus_search(&mut self, _: &FocusSearch, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.search.read(cx).focus_handle(cx), cx);
        cx.notify();
    }

    fn toggle_favorite(
        &mut self,
        _: &ToggleFavorite,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(id) = self.selected_id() {
            self.toggle_row_favorite(id, cx);
        }
    }

    fn toggle_pinned(&mut self, _: &TogglePinned, _window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.selected_id() {
            self.toggle_row_pinned(id, cx);
        }
    }

    fn delete_action(&mut self, _: &DeleteSelected, _window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.selected_id() {
            self.delete_row(id, cx);
        }
    }

    fn open_settings(&mut self, _: &OpenSettings, _window: &mut Window, _cx: &mut Context<Self>) {
        self.send(AppEvent::ShowSettings);
    }

    fn toggle_row_favorite(&mut self, id: i64, cx: &mut Context<Self>) {
        if let Err(error) = self.store.toggle_favorite(id) {
            self.notice = Some((format!("更新收藏失败：{error}"), Instant::now()));
        }
        self.reload(Some(id), cx);
    }

    fn toggle_row_pinned(&mut self, id: i64, cx: &mut Context<Self>) {
        if let Err(error) = self.store.toggle_pinned(id) {
            self.notice = Some((format!("更新置顶失败：{error}"), Instant::now()));
        }
        self.reload(Some(id), cx);
    }

    fn delete_row(&mut self, id: i64, cx: &mut Context<Self>) {
        if let Err(error) = self.store.delete(id) {
            self.notice = Some((format!("删除失败：{error}"), Instant::now()));
        }
        self.reload(None, cx);
    }

    fn clear_unprotected(&mut self, cx: &mut Context<Self>) {
        match self.store.clear_unprotected() {
            Ok(count) => {
                self.notice = Some((format!("已清理 {count} 条普通记录"), Instant::now()));
                self.reload(None, cx);
            }
            Err(error) => {
                self.notice = Some((format!("清理失败：{error}"), Instant::now()));
                cx.notify();
            }
        }
    }

    fn render_menu(&self, palette: Palette, cx: &mut Context<Self>) -> AnyElement {
        let weak = cx.entity().downgrade();
        let view_settings = weak.clone();
        let view_clear = weak.clone();
        let view_pause = weak.clone();
        let view_exit = weak.clone();
        let paused = self.store.capture_paused();

        div()
            .absolute()
            .top(px(48.))
            .right(px(12.))
            .w(px(190.))
            .p_1()
            .rounded_lg()
            .border_1()
            .border_color(palette.border)
            .bg(palette.bg_elevated)
            .shadow_lg()
            .occlude()
            .child(menu_button(
                "设置与偏好",
                ICON_SETTINGS,
                palette,
                move |_, _, cx| {
                    let _ = view_settings.update(cx, |this, cx| {
                        this.menu_open = false;
                        this.send(AppEvent::ShowSettings);
                        cx.notify();
                    });
                },
            ))
            .child(menu_button(
                if paused {
                    "继续记录剪贴板"
                } else {
                    "暂停记录剪贴板"
                },
                ICON_GRID,
                palette,
                move |_, _, cx| {
                    let _ = view_pause.update(cx, |this, cx| {
                        let next = !this.store.capture_paused();
                        let _ = this.store.set_capture_paused(next);
                        this.notice = Some((
                            if next {
                                "已暂停记录新的剪贴板内容".into()
                            } else {
                                "已继续记录剪贴板".into()
                            },
                            Instant::now(),
                        ));
                        this.menu_open = false;
                        cx.notify();
                    });
                },
            ))
            .child(menu_button(
                "清理未保护记录",
                ICON_TRASH,
                palette,
                move |_, _, cx| {
                    let _ = view_clear.update(cx, |this, cx| {
                        this.menu_open = false;
                        this.clear_unprotected(cx);
                    });
                },
            ))
            .child(div().my(px(4.)).h(px(1.)).bg(palette.border))
            .child(menu_button(
                "退出 FuckThePaste",
                ICON_X,
                palette,
                move |_, _, cx| {
                    let _ = view_exit.update(cx, |this, _| {
                        this.send(AppEvent::Quit);
                    });
                },
            ))
            .with_animation(
                "more-menu-enter",
                Animation::new(Duration::from_millis(130)),
                |menu, delta| menu.opacity(delta).top(px(42. + 6. * (1. - delta))),
            )
            .into_any_element()
    }
}

impl Render for PanelView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // A rendered panel is ready to react to the next deactivation. Setting
        // this in `new` is racy because Windows may report the first activation
        // just after the activation observer is installed.
        self.activated_once = true;
        let palette = Palette::from_store(&self.store);
        let weak = cx.entity().downgrade();
        let count = self.rows.len();
        let selected = self.selected;
        let menu_open = self.menu_open;
        let notice = self
            .notice
            .as_ref()
            .filter(|(_, at)| at.elapsed() < Duration::from_secs(4))
            .map(|(text, _)| text.clone());

        let view_more = weak.clone();
        let view_settings = weak.clone();
        let view_rows = weak.clone();
        let rows_snapshot = self.rows.clone();
        let store = self.store.clone();

        let content = if rows_snapshot.is_empty() {
            div()
                .flex()
                .flex_1()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .child(
                    div()
                        .size(px(48.))
                        .rounded_xl()
                        .border_1()
                        .border_color(palette.border)
                        .bg(palette.card)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon(ICON_SEARCH, palette.muted, 22.)),
                )
                .child(
                    div()
                        .text_size(px(15.))
                        .font_weight(FontWeight::MEDIUM)
                        .child("没有匹配的剪贴板记录"),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(palette.muted)
                        .child("复制文本、图片或文件后会自动出现在这里"),
                )
                .into_any_element()
        } else {
            let scroll = self.scroll.clone();
            div()
                .flex_1()
                .overflow_hidden()
                .child(
                    uniform_list(
                        "fuckthepaste-clipboard-list",
                        rows_snapshot.len(),
                        move |range, _window, _cx| {
                            range
                                .map(|index| {
                                    let row = rows_snapshot[index].clone();
                                    render_card(
                                        index,
                                        row,
                                        selected == Some(index),
                                        palette,
                                        &store,
                                        view_rows.clone(),
                                    )
                                })
                                .collect::<Vec<_>>()
                        },
                    )
                    .track_scroll(&scroll)
                    .h_full(),
                )
                .into_any_element()
        };

        div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .overflow_hidden()
            .rounded_2xl()
            .bg(palette.bg)
            .text_color(palette.text)
            .font_family("Microsoft YaHei UI")
            .key_context("PasteflowPanel")
            .on_action(cx.listener(Self::close_action))
            .on_action(cx.listener(Self::paste_action))
            .on_action(cx.listener(Self::copy_action))
            .on_action(cx.listener(Self::select_previous))
            .on_action(cx.listener(Self::select_next))
            .on_action(cx.listener(Self::focus_search))
            .on_action(cx.listener(Self::toggle_favorite))
            .on_action(cx.listener(Self::toggle_pinned))
            .on_action(cx.listener(Self::delete_action))
            .on_action(cx.listener(Self::open_settings))
            .child(
                // Brand header
                div()
                    .h(px(56.))
                    .px(px(14.))
                    .flex()
                    .items_center()
                    .gap_3()
                    // Windows owns the move loop through GPUI's native drag
                    // hit-test, avoiding re-entrant window messages in a
                    // GPUI callback.
                    .window_control_area(gpui::WindowControlArea::Drag)
                    .child(
                        div()
                            .size(px(34.))
                            .rounded_lg()
                            .bg(palette.accent)
                            .border_1()
                            .border_color(palette.cyan)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon(ICON_CLIPBOARD, gpui::rgb(0xffffff), 19.)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(1.))
                            .child(
                                div()
                                    .text_size(px(18.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("FuckThePaste"),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(palette.muted)
                                    .child("本地剪贴板 · 不上传"),
                            ),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .border_1()
                            .border_color(palette.border)
                            .bg(palette.bg_elevated)
                            .text_size(px(11.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(palette.cyan)
                            .child("WIN + V"),
                    )
                    .child(icon_button(
                        "open-settings",
                        ICON_SETTINGS,
                        palette,
                        move |_, _, cx| {
                            let _ = view_settings.update(cx, |this, cx| {
                                this.send(AppEvent::ShowSettings);
                                cx.notify();
                            });
                        },
                    ))
                    .child(icon_button(
                        "open-menu",
                        ICON_MORE,
                        palette,
                        move |_, _, cx| {
                            let _ = view_more.update(cx, |this, cx| {
                                this.menu_open = !this.menu_open;
                                cx.notify();
                            });
                        },
                    )),
            )
            .child(
                // Search
                div()
                    .mx(px(14.))
                    .rounded_xl()
                    .border_1()
                    .border_color(palette.border)
                    .bg(palette.input_bg)
                    .child(
                        Input::new(&self.search)
                            .cleanable(true)
                            .appearance(false)
                            .bordered(false)
                            .focus_bordered(false)
                            .h(px(40.))
                            .w_full()
                            .px_2()
                            .text_size(px(14.))
                            .prefix(icon(ICON_SEARCH, palette.muted, 17.)),
                    ),
            )
            .child(
                // Named filters
                div()
                    .h(px(48.))
                    .px(px(14.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .children(FILTERS.iter().enumerate().map(|(index, (label, value))| {
                        let active = self.filter == *value;
                        let view = weak.clone();
                        let filter = *value;
                        div()
                            .id(("filter", index))
                            .px_3()
                            .h(px(30.))
                            .rounded_full()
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
                            .text_size(px(12.))
                            .font_weight(if active {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if active {
                                if palette.light {
                                    palette.accent
                                } else {
                                    palette.text
                                }
                            } else {
                                palette.text_soft
                            })
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .hover(|style| style.bg(palette.card_hover))
                            .on_click(move |_, _, cx| {
                                let _ = view.update(cx, |this, cx| {
                                    this.filter = filter;
                                    this.reload(None, cx);
                                });
                            })
                            .child(*label)
                    }))
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("clear-unprotected")
                            .size(px(30.))
                            .rounded_md()
                            .border_1()
                            .border_color(palette.border)
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .text_color(palette.danger)
                            .hover(|style| style.bg(palette.card_hover))
                            .on_click({
                                let view = weak.clone();
                                move |_, _, cx| {
                                    let _ = view.update(cx, |this, cx| {
                                        this.clear_unprotected(cx);
                                    });
                                }
                            })
                            .child(icon(ICON_TRASH, palette.danger, 15.)),
                    ),
            )
            .child(content)
            .child(
                // Footer
                div()
                    .h(px(38.))
                    .px_4()
                    .flex()
                    .items_center()
                    .justify_between()
                    .border_t_1()
                    .border_color(palette.border)
                    .text_size(px(11.))
                    .text_color(palette.muted)
                    .child(
                        notice
                            .map(SharedString::from)
                            .unwrap_or_else(|| SharedString::from(format!("{count} 条记录"))),
                    )
                    .child("↑↓ 选择  ·  Enter 粘贴  ·  Esc 收起"),
            )
            .when(menu_open, |root| {
                let close_menu = weak.clone();
                root.child(
                    div()
                        .id("more-menu-backdrop")
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .occlude()
                        .on_click(move |_, _, cx| {
                            let _ = close_menu.update(cx, |this, cx| {
                                this.menu_open = false;
                                cx.notify();
                            });
                        }),
                )
                .child(self.render_menu(palette, cx))
            })
            .with_animation(
                "clipboard-panel-enter",
                Animation::new(Duration::from_millis(170)),
                |panel, delta| panel.opacity(delta).top(px((1. - delta) * 10.)),
            )
    }
}

fn render_card(
    index: usize,
    row: ClipRow,
    selected: bool,
    palette: Palette,
    store: &SharedStore,
    view: gpui::WeakEntity<PanelView>,
) -> AnyElement {
    let (label, icon_bytes, type_color) = kind_info(&row.kind, palette);
    let view_paste = view.clone();
    let view_favorite = view.clone();
    let view_pin = view.clone();
    let view_delete = view;
    let id = row.id;
    let background = if selected {
        palette.card_selected
    } else {
        palette.card
    };
    let border = if selected {
        palette.border_selected
    } else {
        palette.border
    };

    let body = if row.kind == "image" {
        let thumbnail_path = store.ensure_thumbnail(id);
        div()
            .flex()
            .items_center()
            .gap_3()
            .child(
                img(thumbnail_path)
                    .w(px(58.))
                    .h(px(32.))
                    .rounded_md()
                    .border_1()
                    .border_color(type_color.opacity(0.45))
                    .object_fit(ObjectFit::Contain)
                    .bg(palette.bg_elevated),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_size(px(15.))
                    .child(row.preview.clone()),
            )
            .into_any_element()
    } else {
        div()
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis()
            .text_size(px(15.))
            .child(row.preview.clone())
            .into_any_element()
    };

    div()
        .id(("clip-row", id as u64))
        .h(px(86.))
        .px(px(14.))
        .pb(px(8.))
        .child(
            div()
                .id(("clip-card", id as u64))
                .group("clip-card-actions")
                .relative()
                .h(px(78.))
                .w_full()
                .rounded_xl()
                .border_1()
                .border_color(border)
                .bg(background)
                .overflow_hidden()
                .cursor_pointer()
                .hover(|style| {
                    style.bg(if selected {
                        palette.card_selected
                    } else {
                        palette.card_hover
                    })
                })
                .on_click(move |_, _, cx| {
                    let id = row.id;
                    let _ = view_paste.update(cx, |this, cx| {
                        this.selected = Some(index);
                        this.send(AppEvent::PasteSelected(id));
                        cx.notify();
                    });
                })
                .when(selected, |card| {
                    card.child(
                        div()
                            .absolute()
                            .left(px(2.))
                            .top(px(13.))
                            .bottom(px(13.))
                            .w(px(3.))
                            .rounded_full()
                            .bg(palette.cyan),
                    )
                })
                .child(
                    div()
                        .h(px(38.))
                        .px_3()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .size(px(28.))
                                .rounded_md()
                                .bg(palette.bg_elevated)
                                .border_1()
                                .border_color(type_color.opacity(0.38))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(icon(icon_bytes, type_color, 15.)),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(type_color)
                                .child(label),
                        )
                        .child(div().flex_1())
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(if selected {
                                    palette.text_soft
                                } else {
                                    palette.muted
                                })
                                .child(format_card_time(row.used_at)),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(1.))
                                .opacity(if selected || row.favorite || row.pinned {
                                    1.0
                                } else {
                                    0.0
                                })
                                .group_hover("clip-card-actions", |style| style.opacity(1.0))
                                .child(
                                    div()
                                        .id(("favorite", id as u64))
                                        .size(px(26.))
                                        .rounded_md()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .hover(|style| style.bg(palette.card_hover))
                                        .on_click(move |_, _, cx| {
                                            cx.stop_propagation();
                                            let _ = view_favorite.update(cx, |this, cx| {
                                                this.toggle_row_favorite(id, cx);
                                            });
                                        })
                                        .child(icon(
                                            ICON_STAR,
                                            if row.favorite {
                                                palette.gold
                                            } else {
                                                palette.icon
                                            },
                                            15.,
                                        )),
                                )
                                .child(
                                    div()
                                        .id(("pin", id as u64))
                                        .size(px(26.))
                                        .rounded_md()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .hover(|style| style.bg(palette.card_hover))
                                        .on_click(move |_, _, cx| {
                                            cx.stop_propagation();
                                            let _ = view_pin.update(cx, |this, cx| {
                                                this.toggle_row_pinned(id, cx);
                                            });
                                        })
                                        .child(icon(
                                            ICON_PIN,
                                            if row.pinned {
                                                palette.cyan
                                            } else {
                                                palette.icon
                                            },
                                            14.,
                                        )),
                                )
                                .child(
                                    div()
                                        .id(("delete", id as u64))
                                        .size(px(26.))
                                        .rounded_md()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .hover(|style| style.bg(palette.card_hover))
                                        .on_click(move |_, _, cx| {
                                            cx.stop_propagation();
                                            let _ = view_delete.update(cx, |this, cx| {
                                                this.delete_row(id, cx);
                                            });
                                        })
                                        .child(icon(ICON_TRASH, palette.danger, 14.)),
                                ),
                        ),
                )
                .child(div().px_3().child(body)),
        )
        .into_any_element()
}

fn kind_info(kind: &str, palette: Palette) -> (&'static str, &'static [u8], gpui::Rgba) {
    match kind {
        "image" => ("图片", ICON_IMAGE, gpui::rgb(0xa78bfa)),
        "files" => ("文件", ICON_FOLDER, palette.gold),
        "link" => ("链接", ICON_LINK, palette.cyan),
        _ => ("文本", ICON_TEXT, gpui::rgb(0x60a5fa)),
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

fn icon_button(
    id: &'static str,
    icon_bytes: &'static [u8],
    palette: Palette,
    handler: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .size(px(30.))
        .rounded_md()
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .text_color(palette.icon)
        .occlude()
        .hover(|style| style.bg(palette.card_hover).text_color(palette.text))
        .on_click(handler)
        .child(icon(icon_bytes, palette.icon, 17.))
}

fn menu_button(
    label: &'static str,
    icon_bytes: &'static [u8],
    palette: Palette,
    handler: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(label)
        .h(px(34.))
        .px_2()
        .rounded_md()
        .flex()
        .items_center()
        .gap_2()
        .text_size(px(13.))
        .cursor_pointer()
        .hover(|style| style.bg(palette.card_hover))
        .on_click(handler)
        .child(icon(icon_bytes, palette.icon, 15.))
        .child(label)
}
