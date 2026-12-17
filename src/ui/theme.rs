use gpui::{rgb, Rgba};
use gpui_kit as gpui;
use gpui_kit::{
    component::{Icon, Sizable},
    Styled,
};

use crate::store::{SharedStore, SETTING_THEME};

#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: Rgba,
    pub bg_elevated: Rgba,
    pub card: Rgba,
    pub card_hover: Rgba,
    pub card_selected: Rgba,
    pub border: Rgba,
    pub border_selected: Rgba,
    pub text: Rgba,
    pub text_soft: Rgba,
    pub muted: Rgba,
    pub icon: Rgba,
    pub accent: Rgba,
    pub accent_soft: Rgba,
    pub cyan: Rgba,
    pub gold: Rgba,
    pub danger: Rgba,
    pub input_bg: Rgba,
    pub light: bool,
}

impl Palette {
    pub fn dark() -> Self {
        Self {
            bg: rgb(0x0b0e14),
            bg_elevated: rgb(0x10151e),
            card: rgb(0x121720),
            card_hover: rgb(0x18202c),
            card_selected: rgb(0x10243a),
            border: rgb(0x273241),
            border_selected: rgb(0x315f91),
            text: rgb(0xf2f5f9),
            text_soft: rgb(0xcbd2dd),
            muted: rgb(0x8994a6),
            icon: rgb(0x748095),
            accent: rgb(0x3b82f6),
            accent_soft: rgb(0x173b61),
            cyan: rgb(0x38d5d9),
            gold: rgb(0xf3bd55),
            danger: rgb(0xef777f),
            input_bg: rgb(0x0d121a),
            light: false,
        }
    }

    pub fn light() -> Self {
        Self {
            bg: rgb(0xf4f6fa),
            bg_elevated: rgb(0xffffff),
            card: rgb(0xffffff),
            card_hover: rgb(0xf3f7fd),
            card_selected: rgb(0xe8f3ff),
            border: rgb(0xd5dce8),
            border_selected: rgb(0x5b9be8),
            text: rgb(0x172033),
            text_soft: rgb(0x344158),
            muted: rgb(0x6d788b),
            icon: rgb(0x66758d),
            accent: rgb(0x286fd6),
            accent_soft: rgb(0xdbeaff),
            cyan: rgb(0x0d9ea7),
            gold: rgb(0xb67a0a),
            danger: rgb(0xcf4852),
            input_bg: rgb(0xffffff),
            light: true,
        }
    }

    pub fn from_store(store: &SharedStore) -> Self {
        if store.setting(SETTING_THEME).as_deref() == Some("light") {
            Self::light()
        } else {
            Self::dark()
        }
    }
}

pub fn icon(svg: &'static [u8], color: Rgba, size: f32) -> Icon {
    Icon::default()
        .data(svg)
        .text_color(color)
        .with_size(gpui::px(size))
}

pub const ICON_CLIPBOARD: &[u8] = include_bytes!("../../assets/icons/clipboard.svg");
pub const ICON_SEARCH: &[u8] = include_bytes!("../../assets/icons/search.svg");
pub const ICON_PIN: &[u8] = include_bytes!("../../assets/icons/pin.svg");
pub const ICON_STAR: &[u8] = include_bytes!("../../assets/icons/star.svg");
pub const ICON_TEXT: &[u8] = include_bytes!("../../assets/icons/file-text.svg");
pub const ICON_IMAGE: &[u8] = include_bytes!("../../assets/icons/image.svg");
pub const ICON_FOLDER: &[u8] = include_bytes!("../../assets/icons/folder.svg");
pub const ICON_LINK: &[u8] = include_bytes!("../../assets/icons/link.svg");
pub const ICON_SETTINGS: &[u8] = include_bytes!("../../assets/icons/settings.svg");
pub const ICON_TRASH: &[u8] = include_bytes!("../../assets/icons/trash.svg");
pub const ICON_MORE: &[u8] = include_bytes!("../../assets/icons/ellipsis.svg");
pub const ICON_REFRESH: &[u8] = include_bytes!("../../assets/icons/refresh-cw.svg");
pub const ICON_X: &[u8] = include_bytes!("../../assets/icons/x.svg");
pub const ICON_GRID: &[u8] = include_bytes!("../../assets/icons/layout-grid.svg");
pub const ICON_DRIVE: &[u8] = include_bytes!("../../assets/icons/hard-drive.svg");
