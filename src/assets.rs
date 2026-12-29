use std::borrow::Cow;
use std::cell::RefCell;
use std::sync::Arc;

use gpui_kit::{
    AssetSource, Hsla, Image, ImageFormat, IntoElement, Pixels, SharedString, Styled as _, Svg, svg,
};

macro_rules! icons {
    ($($variant:ident => $name:literal),* $(,)?) => {
        const ICONS: &[(&str, &[u8])] = &[
            $(($name, include_bytes!(concat!("../assets/icons/", $name, ".svg")))),*
        ];

        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Icon {
            $($variant),*
        }

        impl Icon {
            pub const fn path(self) -> &'static str {
                match self {
                    $(Icon::$variant => concat!("icons/", $name, ".svg")),*
                }
            }
        }
    };
}

icons![
    Brand => "brand",
    Ai => "ai",
    Image => "image",
    Text => "text",
    Markdown => "markdown",
    Open => "open",
    Save => "save",
    Prev => "prev",
    Next => "next",
    ZoomOut => "zoom_out",
    ZoomIn => "zoom_in",
    Rotate => "rotate",
    Fit => "fit",
    Read => "read",
    Edit => "edit",
    WinMin => "win_min",
    WinMax => "win_max",
    WinClose => "win_close",
    Menu => "menu",
    Settings => "settings",
    Store => "store",
    Info => "info",
    Sun => "sun",
    Moon => "moon",
    Link => "link",
    History => "history",
    Layout => "layout",
    Archive => "archive",
    Extract => "extract",
    Wallpaper => "wallpaper",
    Media => "media",
    Play => "play",
    Pause => "pause",
    Stop => "stop",
    Volume => "volume",
    Mute => "mute",
    Fullscreen => "fullscreen",
    Chip => "chip",
    Memory => "memory",
    Gpu => "gpu",
    Motherboard => "motherboard",
    Power => "power",
    Display => "display",
    Download => "download",
    Magnet => "magnet",
    Files => "files",
    File => "file",
    Clean => "clean",
    Up => "up",
    Refresh => "refresh",
    Trash => "trash",
    Office => "office",
    Home => "home",
    Pin => "pin",
    Drive => "drive",
    Network => "network",
    Plus => "plus",
    User => "user",
    Search => "search",
    ChevronRight => "chevron_right",
    ChevronDown => "chevron_down",
    ArrowRight => "arrow_right",
    Cut => "cut",
    Copy => "copy",
    Paste => "paste",
    Sort => "sort",
    ViewDetails => "view_details",
    ViewList => "view_list",
    ViewIcons => "view_icons",
    ViewColumns => "view_columns",
    ViewPhotos => "view_photos",
    PreviewPane => "preview",
    SplitPane => "split",
    Tabs => "tabs",
    Calendar => "calendar",
    Clipboard => "clipboard",
    Desktop => "desktop",
    Recommend => "recommend",
    Browser => "browser",
    Star => "star",
    StarFilled => "star_filled",
    Miniapp => "miniapp",
    MiniDots => "mini_dots",
    MiniClose => "mini_close",
];

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        let name = path
            .strip_prefix("icons/")
            .and_then(|p| p.strip_suffix(".svg"));
        Ok(name.and_then(|name| {
            ICONS
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, bytes)| Cow::Borrowed(*bytes))
        }))
    }

    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        Ok(ICONS
            .iter()
            .map(|(n, _)| SharedString::from(format!("icons/{n}.svg")))
            .filter(|p| p.starts_with(path))
            .collect())
    }
}

pub fn icon_raw(icon: Icon, size: f32, color: Hsla) -> Svg {
    svg()
        .path(icon.path())
        .w(Pixels::from(size))
        .h(Pixels::from(size))
        .text_color(color)
}

pub fn icon(icon: Icon, size: f32, color: Hsla) -> Svg {
    icon_raw(icon, size * crate::theme::ui_scale(), color)
}

pub fn _into(icon: Icon, size: f32, color: Hsla) -> impl IntoElement {
    self::icon(icon, size, color)
}

thread_local! {
    static BRAND_IMAGE: RefCell<Option<Arc<Image>>> = const { RefCell::new(None) };
}

/// 彩色品牌位图（用于标题栏/关于页），从嵌入的 256px PNG 懒加载并缓存。
pub fn brand_image() -> Arc<Image> {
    BRAND_IMAGE.with(|slot| {
        let mut slot = slot.borrow_mut();
        slot.get_or_insert_with(|| {
            Arc::new(Image::from_bytes(
                ImageFormat::Png,
                include_bytes!("../assets/omall-icon-256.png").to_vec(),
            ))
        })
        .clone()
    })
}
