//! 运行期语言包：简体中文为源文案，繁体中文由系统 `LCMapStringEx` 转换，
//! 英文从内置映射读取；未收录的文案保持原文，避免出现空白界面。

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::sync::atomic::AtomicU8;

use serde::{Deserialize, Serialize};
use windows_sys::Win32::Globalization::{
    GetUserDefaultLocaleName, LCMAP_TRADITIONAL_CHINESE, LCMapStringEx,
};

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default, Debug)]
#[serde(rename_all = "kebab-case")]
pub enum LanguagePref {
    System,
    #[default]
    ZhCn,
    ZhTw,
    En,
}

impl LanguagePref {
    pub const ALL: [LanguagePref; 4] = [
        LanguagePref::System,
        LanguagePref::ZhCn,
        LanguagePref::ZhTw,
        LanguagePref::En,
    ];

    pub fn native_name(self) -> &'static str {
        match self {
            LanguagePref::System => t("跟随系统"),
            LanguagePref::ZhCn => "简体中文",
            LanguagePref::ZhTw => "繁體中文",
            LanguagePref::En => "English",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            LanguagePref::System => t("根据系统显示语言自动切换简体中文、繁体中文或英文。"),
            LanguagePref::ZhCn => "界面与提示使用简体中文。",
            LanguagePref::ZhTw => "介面與提示使用繁體中文。",
            LanguagePref::En => "Use English for the interface and built-in text.",
        }
    }

    pub fn resolved(self) -> Self {
        match self {
            LanguagePref::System => system_language(),
            other => other,
        }
    }

    fn code(self) -> u8 {
        match self {
            LanguagePref::ZhCn | LanguagePref::System => 0,
            LanguagePref::ZhTw => 1,
            LanguagePref::En => 2,
        }
    }

    fn from_code(code: u8) -> Self {
        match code {
            1 => LanguagePref::ZhTw,
            2 => LanguagePref::En,
            _ => LanguagePref::ZhCn,
        }
    }
}

fn system_language() -> LanguagePref {
    let mut buf = [0u16; 128];
    let len = unsafe { GetUserDefaultLocaleName(buf.as_mut_ptr(), buf.len() as i32) };
    if len <= 1 {
        return LanguagePref::ZhCn;
    }
    let locale = String::from_utf16_lossy(&buf[..(len as usize - 1).min(buf.len())]).to_lowercase();
    if locale.starts_with("zh-tw")
        || locale.starts_with("zh-hk")
        || locale.starts_with("zh-mo")
        || locale.starts_with("zh-hant")
    {
        LanguagePref::ZhTw
    } else if locale.starts_with("zh") {
        LanguagePref::ZhCn
    } else {
        LanguagePref::En
    }
}

static LANGUAGE: AtomicU8 = AtomicU8::new(0);

pub fn set_language(language: LanguagePref) {
    LANGUAGE.store(language.resolved().code(), std::sync::atomic::Ordering::Relaxed);
}

pub fn language() -> LanguagePref {
    LanguagePref::from_code(LANGUAGE.load(std::sync::atomic::Ordering::Relaxed))
}

/// 翻译静态文案；未收录的英文返回原文。
pub fn t(key: &'static str) -> &'static str {
    match language() {
        LanguagePref::System => unreachable!(),
        LanguagePref::ZhCn => key,
        LanguagePref::En => en_map().get(key).copied().unwrap_or(key),
        LanguagePref::ZhTw => traditional_static(key),
    }
}

/// 翻译运行时拼接的文案（例如 manifest 标题）。
pub fn s(text: &str) -> String {
    match language() {
        LanguagePref::System => unreachable!(),
        LanguagePref::ZhCn => text.to_string(),
        LanguagePref::En => en_map()
            .get(text)
            .map(|value| (*value).to_string())
            .unwrap_or_else(|| text.to_string()),
        LanguagePref::ZhTw => to_traditional(text),
    }
}

pub fn disk_space(free: &str, total: &str) -> String {
    match language() {
        LanguagePref::System => unreachable!(),
        LanguagePref::En => format!("{free} free / {total} total"),
        LanguagePref::ZhTw => to_traditional(&format!("可用 {free} / 共 {total}")),
        LanguagePref::ZhCn => format!("可用 {free} / 共 {total}"),
    }
}

pub fn page_label(page: usize, total: usize) -> String {
    match language() {
        LanguagePref::System => unreachable!(),
        LanguagePref::En => format!("Page {page}/{total}"),
        LanguagePref::ZhTw => format!("第 {page}/{total} 頁"),
        LanguagePref::ZhCn => format!("第 {page}/{total} 页"),
    }
}

pub fn zoom_percent(percent: i32) -> String {
    match language() {
        LanguagePref::System => unreachable!(),
        LanguagePref::En => format!("Zoom {percent}%"),
        LanguagePref::ZhTw => format!("縮放 {percent}%"),
        LanguagePref::ZhCn => format!("缩放 {percent}%"),
    }
}

pub fn sibling_gallery(count: usize) -> String {
    match language() {
        LanguagePref::System => unreachable!(),
        LanguagePref::En => format!("Sibling images ({count})"),
        LanguagePref::ZhTw => to_traditional(&format!("同級圖片目錄（{count}）")),
        LanguagePref::ZhCn => format!("同级图片目录（{count}）"),
    }
}

pub fn save_to(path: &str) -> String {
    match language() {
        LanguagePref::System => unreachable!(),
        LanguagePref::En => format!("Saved to {path}"),
        LanguagePref::ZhTw => to_traditional(&format!("儲存到 {path}")),
        LanguagePref::ZhCn => format!("保存到 {path}"),
    }
}

pub fn downloaded(size: &str) -> String {
    match language() {
        LanguagePref::System => unreachable!(),
        LanguagePref::En => format!("Downloaded {size}"),
        LanguagePref::ZhTw => to_traditional(&format!("已下載 {size}")),
        LanguagePref::ZhCn => format!("已下载 {size}"),
    }
}

pub fn chunk_progress(done: u64, total: u64, size: &str) -> String {
    match language() {
        LanguagePref::System => unreachable!(),
        LanguagePref::En => format!("Chunks {done}/{total} · downloaded {size}"),
        LanguagePref::ZhTw => to_traditional(&format!("分片 {done}/{total} · 已下載 {size}")),
        LanguagePref::ZhCn => format!("分片 {done}/{total} · 已下载 {size}"),
    }
}

pub fn remaining(eta: &str) -> String {
    match language() {
        LanguagePref::System => unreachable!(),
        LanguagePref::En => format!("{eta} left"),
        LanguagePref::ZhTw => to_traditional(&format!("剩餘 {eta}")),
        LanguagePref::ZhCn => format!("剩余 {eta}"),
    }
}

pub fn task_count(count: usize) -> String {
    match language() {
        LanguagePref::System => unreachable!(),
        LanguagePref::En => format!("{count} tasks"),
        LanguagePref::ZhTw => to_traditional(&format!("共 {count} 個任務")),
        LanguagePref::ZhCn => format!("共 {count} 个任务"),
    }
}

pub fn active_tasks(count: usize) -> String {
    match language() {
        LanguagePref::System => unreachable!(),
        LanguagePref::En => format!("{count} active"),
        LanguagePref::ZhTw => to_traditional(&format!("進行中 {count}")),
        LanguagePref::ZhCn => format!("进行中 {count}"),
    }
}

pub fn total_speed(speed: &str) -> String {
    match language() {
        LanguagePref::System => unreachable!(),
        LanguagePref::En => format!("Total speed {speed}"),
        LanguagePref::ZhTw => to_traditional(&format!("總速度 {speed}")),
        LanguagePref::ZhCn => format!("总速度 {speed}"),
    }
}

pub fn speed_limit(label: &str) -> String {
    match language() {
        LanguagePref::System => unreachable!(),
        LanguagePref::En => format!("Limit: {label}"),
        LanguagePref::ZhTw => to_traditional(&format!("限速：{label}")),
        LanguagePref::ZhCn => format!("限速：{label}"),
    }
}

pub fn archive_items(count: usize) -> String {
    match language() {
        LanguagePref::System => unreachable!(),
        LanguagePref::En => format!("{count} items"),
        LanguagePref::ZhTw => to_traditional(&format!("{count} 項")),
        LanguagePref::ZhCn => format!("{count} 项"),
    }
}

pub fn items(count: usize) -> String {
    match language() {
        LanguagePref::System => unreachable!(),
        LanguagePref::En => format!("{count} items"),
        LanguagePref::ZhTw => to_traditional(&format!("{count} 个项目")),
        LanguagePref::ZhCn => format!("{count} 个项目"),
    }
}

pub fn hidden_items(count: usize) -> String {
    match language() {
        LanguagePref::System => unreachable!(),
        LanguagePref::En => format!("{count} hidden items (Ctrl+H to show)"),
        LanguagePref::ZhTw => to_traditional(&format!("另有 {count} 個隱藏項 (Ctrl+H 顯示)")),
        LanguagePref::ZhCn => format!("另有 {count} 个隐藏项 (Ctrl+H 显示)"),
    }
}

pub fn selected_items(count: usize) -> String {
    match language() {
        LanguagePref::System => unreachable!(),
        LanguagePref::En => format!("Selected {count}"),
        LanguagePref::ZhTw => to_traditional(&format!("已選擇 {count} 個")),
        LanguagePref::ZhCn => format!("已选择 {count} 个"),
    }
}

pub fn modified_at(time: &str) -> String {
    match language() {
        LanguagePref::System => unreachable!(),
        LanguagePref::En => format!("Modified {time}"),
        LanguagePref::ZhTw => to_traditional(&format!("修改於 {time}")),
        LanguagePref::ZhCn => format!("修改于 {time}"),
    }
}

pub fn created_at(time: &str) -> String {
    match language() {
        LanguagePref::System => unreachable!(),
        LanguagePref::En => format!("Created {time}"),
        LanguagePref::ZhTw => to_traditional(&format!("建立於 {time}")),
        LanguagePref::ZhCn => format!("创建于 {time}"),
    }
}

pub fn today_time(hour: u8, minute: u8) -> String {
    match language() {
        LanguagePref::System => unreachable!(),
        LanguagePref::En => format!("Today {hour}:{minute:02}"),
        LanguagePref::ZhTw => to_traditional(&format!("今天 {hour}:{minute:02}")),
        LanguagePref::ZhCn => format!("今天 {hour}:{minute:02}"),
    }
}

pub fn yesterday_time(hour: u8, minute: u8) -> String {
    match language() {
        LanguagePref::System => unreachable!(),
        LanguagePref::En => format!("Yesterday {hour}:{minute:02}"),
        LanguagePref::ZhTw => to_traditional(&format!("昨天 {hour}:{minute:02}")),
        LanguagePref::ZhCn => format!("昨天 {hour}:{minute:02}"),
    }
}

pub fn month_day(month: u8, day: u8) -> String {
    match language() {
        LanguagePref::System => unreachable!(),
        LanguagePref::En => format!("{month}/{day}"),
        LanguagePref::ZhTw => format!("{month}月{day}日"),
        LanguagePref::ZhCn => format!("{month}月{day}日"),
    }
}

pub fn searching() -> &'static str {
    match language() {
        LanguagePref::System => unreachable!(),
        LanguagePref::En => "Searching…",
        LanguagePref::ZhTw => "正在搜尋…",
        LanguagePref::ZhCn => "正在搜索…",
    }
}

pub fn no_results() -> &'static str {
    match language() {
        LanguagePref::System => unreachable!(),
        LanguagePref::En => "No matches found",
        LanguagePref::ZhTw => "找不到符合項目",
        LanguagePref::ZhCn => "没有找到匹配项",
    }
}

pub fn found_results(count: usize) -> String {
    match language() {
        LanguagePref::System => unreachable!(),
        LanguagePref::En => format!("{count} results"),
        LanguagePref::ZhTw => to_traditional(&format!("找到 {count} 項")),
        LanguagePref::ZhCn => format!("找到 {count} 项"),
    }
}

pub fn cleaning() -> &'static str {
    match language() {
        LanguagePref::System => unreachable!(),
        LanguagePref::En => "Cleaning…",
        LanguagePref::ZhTw => "正在清理…",
        LanguagePref::ZhCn => "正在清理…",
    }
}

pub fn clean_selected(categories: usize, size: &str) -> String {
    match language() {
        LanguagePref::System => unreachable!(),
        LanguagePref::En => format!("Clean selected ({categories} categories / {size})"),
        LanguagePref::ZhTw => to_traditional(&format!("清理所選（{categories} 類 / {size}）")),
        LanguagePref::ZhCn => format!("清理所选（{categories} 类 / {size}）"),
    }
}

pub fn scan_summary(categories: usize, files: usize, size: &str) -> String {
    match language() {
        LanguagePref::System => unreachable!(),
        LanguagePref::En => format!("Found {categories} categories, {files} files, {size}"),
        LanguagePref::ZhTw => to_traditional(&format!(
            "發現 {categories} 類可清理項，共 {files} 個檔案，{size}"
        )),
        LanguagePref::ZhCn => format!("发现 {categories} 类可清理项，共 {files} 个文件，{size}"),
    }
}

pub fn category_counts(files: usize, targets: usize) -> String {
    match language() {
        LanguagePref::System => unreachable!(),
        LanguagePref::En => format!("{files} files · {targets} targets"),
        LanguagePref::ZhTw => to_traditional(&format!("{files} 個檔案 · {targets} 項")),
        LanguagePref::ZhCn => format!("{files} 个文件 · {targets} 项"),
    }
}

pub fn more_targets(shown: usize, total: usize) -> String {
    match language() {
        LanguagePref::System => unreachable!(),
        LanguagePref::En => format!("Showing the first {shown} of {total} targets; cleaning handles all of them"),
        LanguagePref::ZhTw => to_traditional(&format!(
            "僅顯示前 {shown} 項，共 {total} 項目標；清理時會處理全部"
        )),
        LanguagePref::ZhCn => format!("仅显示前 {shown} 项，共 {total} 项目标；清理时会处理全部"),
    }
}

pub fn confirm_clean(categories: usize, size: &str) -> String {
    match language() {
        LanguagePref::System => unreachable!(),
        LanguagePref::En => format!(
            "Permanently delete the selected {categories} categories (about {size})? This cannot be undone."
        ),
        LanguagePref::ZhTw => to_traditional(&format!(
            "將永久刪除所選 {categories} 類目標（約 {size}），刪除後無法復原，確認繼續？"
        )),
        LanguagePref::ZhCn => format!(
            "将永久删除所选 {categories} 类目标（约 {size}），删除后无法恢复，确认继续？"
        ),
    }
}

pub fn memory_percent(value: f32) -> String {
    match language() {
        LanguagePref::System => unreachable!(),
        LanguagePref::En => format!("Mem {value:.0}%"),
        LanguagePref::ZhTw => format!("記憶體 {value:.0}%"),
        LanguagePref::ZhCn => format!("内存 {value:.0}%"),
    }
}

pub fn cursor_label(line: usize, col: usize) -> String {
    match language() {
        LanguagePref::System => unreachable!(),
        LanguagePref::En => format!("Ln {line}, Col {col}"),
        LanguagePref::ZhTw => format!("第 {line} 行，第 {col} 欄"),
        LanguagePref::ZhCn => format!("行 {line}，列 {col}"),
    }
}

pub fn line_count(count: usize) -> String {
    match language() {
        LanguagePref::System => unreachable!(),
        LanguagePref::En => format!("{count} lines"),
        LanguagePref::ZhTw => to_traditional(&format!("共 {count} 行")),
        LanguagePref::ZhCn => format!("共 {count} 行"),
    }
}

pub fn char_count(count: usize) -> String {
    match language() {
        LanguagePref::System => unreachable!(),
        LanguagePref::En => format!("{count} chars"),
        LanguagePref::ZhTw => to_traditional(&format!("{count} 字元")),
        LanguagePref::ZhCn => format!("{count} 字符"),
    }
}

pub fn word_count(count: usize) -> String {
    match language() {
        LanguagePref::System => unreachable!(),
        LanguagePref::En => format!("{count} words"),
        LanguagePref::ZhTw => to_traditional(&format!("{count} 詞")),
        LanguagePref::ZhCn => format!("{count} 词"),
    }
}

pub fn top_line(line: usize) -> String {
    match language() {
        LanguagePref::System => unreachable!(),
        LanguagePref::En => format!("Line {line}"),
        LanguagePref::ZhTw => to_traditional(&format!("第 {line} 行")),
        LanguagePref::ZhCn => format!("第 {line} 行"),
    }
}

pub fn size_label(size: &str) -> String {
    match language() {
        LanguagePref::System => unreachable!(),
        LanguagePref::En => format!("Size {size}"),
        LanguagePref::ZhTw => to_traditional(&format!("體積 {size}")),
        LanguagePref::ZhCn => format!("体积 {size}"),
    }
}

pub fn index_progress(percent: i32, lines: usize) -> String {
    match language() {
        LanguagePref::System => unreachable!(),
        LanguagePref::En => format!("Indexing {percent}% · {lines} lines indexed"),
        LanguagePref::ZhTw => to_traditional(&format!(
            "建立索引中 {percent}% · 已索引 {lines} 行"
        )),
        LanguagePref::ZhCn => format!("索引中 {percent}% · 已索引 {lines} 行"),
    }
}

pub fn undo_action(verb: &str) -> String {
    match language() {
        LanguagePref::System => unreachable!(),
        LanguagePref::En => format!("Undo “{verb}”"),
        LanguagePref::ZhTw => to_traditional(&format!("復原「{verb}」")),
        LanguagePref::ZhCn => format!("撤销「{verb}」"),
    }
}

pub fn redo_action(verb: &str) -> String {
    match language() {
        LanguagePref::System => unreachable!(),
        LanguagePref::En => format!("Redo “{verb}”"),
        LanguagePref::ZhTw => to_traditional(&format!("重做「{verb}」")),
        LanguagePref::ZhCn => format!("重做「{verb}」"),
    }
}

pub fn copy_selected(count: usize) -> String {
    match language() {
        LanguagePref::System => unreachable!(),
        LanguagePref::En => format!("Copy {count} selected items"),
        LanguagePref::ZhTw => to_traditional(&format!("複製所選 {count} 項")),
        LanguagePref::ZhCn => format!("复制所选 {count} 项"),
    }
}

pub fn cut_selected(count: usize) -> String {
    match language() {
        LanguagePref::System => unreachable!(),
        LanguagePref::En => format!("Cut {count} selected items"),
        LanguagePref::ZhTw => to_traditional(&format!("剪下所選 {count} 項")),
        LanguagePref::ZhCn => format!("剪切所选 {count} 项"),
    }
}

pub fn feature_disabled(name: &str) -> String {
    match language() {
        LanguagePref::System => unreachable!(),
        LanguagePref::En => format!("{name} is turned off"),
        LanguagePref::ZhTw => to_traditional(&format!("「{name}」功能已關閉")),
        LanguagePref::ZhCn => format!("「{name}」功能已关闭"),
    }
}

pub fn confirm_delete(name: &str, permanent: bool) -> String {
    match language() {
        LanguagePref::System => unreachable!(),
        LanguagePref::En if permanent => {
            format!("Permanently delete “{name}”? This cannot be undone.")
        }
        LanguagePref::En => format!("Move “{name}” to the Recycle Bin?"),
        LanguagePref::ZhTw if permanent => {
            to_traditional(&format!("確定永久刪除「{name}」？此操作無法復原"))
        }
        LanguagePref::ZhTw => to_traditional(&format!("確定將「{name}」移入資源回收筒？")),
        LanguagePref::ZhCn if permanent => format!("确定永久删除「{name}」？此操作不可恢复"),
        LanguagePref::ZhCn => format!("确定将「{name}」移入回收站？"),
    }
}

pub fn confirm_delete_many(count: usize, permanent: bool) -> String {
    match language() {
        LanguagePref::System => unreachable!(),
        LanguagePref::En if permanent => {
            format!("Permanently delete the selected {count} items? This cannot be undone.")
        }
        LanguagePref::En => format!("Move the selected {count} items to the Recycle Bin?"),
        LanguagePref::ZhTw if permanent => {
            to_traditional(&format!("確定永久刪除所選的 {count} 項？此操作無法復原"))
        }
        LanguagePref::ZhTw => {
            to_traditional(&format!("確定將所選的 {count} 項移入資源回收筒？"))
        }
        LanguagePref::ZhCn if permanent => {
            format!("确定永久删除所选的 {count} 项？此操作不可恢复")
        }
        LanguagePref::ZhCn => format!("确定将所选的 {count} 项移入回收站？"),
    }
}

fn en_map() -> &'static HashMap<&'static str, &'static str> {
    static MAP: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    MAP.get_or_init(|| EN_ENTRIES.iter().copied().collect())
}

fn traditional_static(key: &'static str) -> &'static str {
    static CACHE: OnceLock<Mutex<HashMap<&'static str, &'static str>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock()
        && let Some(value) = guard.get(key)
    {
        return value;
    }
    let converted: &'static str = Box::leak(to_traditional(key).into_boxed_str());
    if let Ok(mut guard) = cache.lock() {
        guard.insert(key, converted);
    }
    converted
}

fn to_traditional(text: &str) -> String {
    if text.is_empty() || !text.chars().any(is_han) {
        return text.to_string();
    }
    let locale: Vec<u16> = "zh-TW\0".encode_utf16().collect();
    let source: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let mut dest = vec![0u16; source.len().max(2)];
    let mapped = unsafe {
        LCMapStringEx(
            locale.as_ptr(),
            LCMAP_TRADITIONAL_CHINESE,
            source.as_ptr(),
            -1,
            dest.as_mut_ptr(),
            dest.len() as i32,
            std::ptr::null(),
            std::ptr::null(),
            0,
        )
    };
    if mapped <= 0 {
        return text.to_string();
    }
    let len = (mapped as usize).saturating_sub(1);
    String::from_utf16_lossy(&dest[..len.min(dest.len())])
}

fn is_han(ch: char) -> bool {
    matches!(ch as u32, 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF)
}

static EN_ENTRIES: &[(&str, &str)] = &[
    // 外壳 / 设置导航
    ("设置", "Settings"),
    ("功能开关", "Features"),
    ("文件关联", "File associations"),
    ("AI 对话", "AI Chat"),
    ("主题", "Theme"),
    ("样式", "Style"),
    ("功能插件市场", "Plugins"),
    ("关于", "About"),
    ("语言", "Language"),
    ("跟随系统", "Follow system"),
    ("根据系统显示语言自动切换简体中文、繁体中文或英文。", "Automatically switch between Simplified Chinese, Traditional Chinese and English based on the system display language."),
    ("系统", "System"),
    ("语言与地区", "Language & region"),
    ("界面语言", "Interface language"),
    ("选择后立即应用到所有窗口。", "Applied to all windows immediately."),
    ("创建新的功能标签页", "Create a new feature tab"),
    ("文件管理", "File manager"),
    ("图像查看", "Image viewer"),
    ("文本编辑器", "Text editor"),
    ("压缩包", "Archive"),
    ("媒体播放", "Media player"),
    ("下载", "Downloads"),
    ("未打开压缩包", "No archive open"),
    ("正在读取 PDF…", "Reading PDF…"),
    ("未打开 Office 文件", "No Office file open"),
    ("解压此文件…", "Extract this file…"),
    ("解压此文件夹…", "Extract this folder…"),
    ("不限速", "Unlimited"),
    ("双击在文件管理中定位", "double-click to reveal in File manager"),
    ("显示主窗口", "Show main window"),
    ("退出 omall", "Exit omall"),
    ("试试调整关键词或筛选项", "try different keywords or filters"),
    ("暂停", "Pause"),
    ("开始", "Start"),
    ("移除", "Remove"),
    ("删文件", "Delete files"),
    ("全选", "Select all"),
    ("全不选", "Select none"),
    ("开始下载", "Start download"),
    ("选择文件", "Select files"),
    ("下载管理", "Downloads"),
    ("粘贴 http(s) 链接 / m3u8 视频链接 / magnet 磁力链接，或选择 .torrent 种子", "Paste an HTTP(S), m3u8 or magnet link, or choose a .torrent file"),
    ("预览", "Preview"),
    ("已实时保存", "Saved automatically"),
    ("引用", "Quote"),
    ("• 列表", "• List"),
    ("1. 列表", "1. List"),
    ("链接", "Link"),
    ("图片", "Image"),
    ("音视频", "Audio / video"),
    ("字幕文件", "Subtitle file"),
    ("BitTorrent 种子", "BitTorrent torrent"),
    ("ZIP 压缩包", "ZIP archive"),
    ("RAR 压缩包", "RAR archive"),
    ("Office 文档", "Office document"),
    ("Word 文档", "Word document"),
    ("Excel 表格", "Excel workbook"),
    ("PowerPoint 演示", "PowerPoint presentation"),
    ("选择解压目标文件夹", "Choose extraction folder"),
    ("选择要压缩的文件", "Choose files to archive"),
    ("选择下载保存目录", "Choose download folder"),
    ("表格", "Table"),
    ("分隔线", "Divider"),
    ("`代码`", "`Code`"),
    ("```代码块```", "```Code block```"),
    ("衬线阅读预览", "Serif reading preview"),
    ("Markdown 源码编辑", "Markdown source editing"),
    ("编辑与实时预览同屏", "Editor and live preview side by side"),
    ("阅读模式", "Reading"),
    ("编辑模式", "Editing"),
    ("分栏模式", "Split"),
    ("系统清理", "System cleanup"),
    ("记事本", "Notes"),
    ("任务栏监控", "Taskbar monitor"),
    ("文件历史栏", "File history"),
    ("文件历史", "File history"),
    ("返回功能开关", "Back to Features"),
    ("关闭该功能", "Disable feature"),
    ("开启该功能", "Enable feature"),
    ("功能设置", "Feature settings"),
    ("布局", "Layout"),
    ("窗口行为", "Window behavior"),
    ("点击关闭按钮时", "When closing the window"),
    ("每次询问", "Ask every time"),
    ("最小化到任务栏", "Minimize to tray"),
    ("直接退出", "Exit"),
    ("已开启", "On"),
    ("已关闭", "Off"),
    ("开启", "On"),
    ("关闭", "Off"),
    ("应用", "Apply"),
    ("应用到", "Applies to"),
    ("每个功能（包括文件历史栏）均可独立开启或关闭；点击各功能的「设置」进入详情页配置布局与样式。", "Each feature can be enabled or disabled independently. Open a feature’s settings to configure its layout and style."),
    ("关闭某项功能后，打开对应类型文件时会提示前往此处重新开启。", "When a feature is off, opening a matching file will prompt you to re-enable it here."),
    ("选择「每次询问」时，点击关闭按钮会弹出提示，可勾选「下次不再提醒」记住本次选择；选择「最小化到任务栏」后窗口隐藏到任务栏通知区域，点击托盘图标可恢复。", "With “Ask every time”, closing the window shows a prompt where you can remember your choice. With “Minimize to tray”, the window hides to the notification area; click the tray icon to restore it."),
    ("关闭窗口并结束 omall 进程", "Close the window and exit omall"),
    ("隐藏到任务栏通知区域，点击托盘图标可恢复", "Hide to the notification area; click the tray icon to restore"),
    ("点击关闭按钮时希望如何处理？可在 设置 → 功能开关 → 窗口行为 中修改。", "What should happen when you close the window? You can change this in Settings → Features → Window behavior."),
    ("下次不再提醒", "Don’t ask again"),
    ("取消", "Cancel"),
    ("确定", "OK"),
    ("创建", "Create"),
    ("继续", "Continue"),
    ("删除", "Delete"),
    ("关闭", "Close"),
    ("关闭 omall", "Close omall"),
    ("保存", "Save"),
    ("恢复默认", "Reset to default"),
    ("重试", "Retry"),
    // 设置标签
    ("方位", "Position"),
    ("上", "Top"),
    ("下", "Bottom"),
    ("左", "Left"),
    ("右", "Right"),
    ("模式", "Mode"),
    ("停靠", "Docked"),
    ("悬浮", "Floating"),
    ("默认固定展开", "Pinned by default"),
    ("固定展开", "Always expanded"),
    ("自动隐藏", "Auto-hide"),
    ("侧栏宽度", "Sidebar width"),
    ("窄 220", "Narrow 220"),
    ("标准 260", "Standard 260"),
    ("宽 320", "Wide 320"),
    ("预览栏宽度", "Preview width"),
    ("窄 320", "Narrow 320"),
    ("标准 420", "Standard 420"),
    ("宽 520", "Wide 520"),
    ("滚轮操作", "Mouse wheel"),
    ("缩放", "Zoom"),
    ("上一张 / 下一张", "Previous / next"),
    ("同级图片栏固定", "Pin sibling image strip"),
    ("大文件只读阈值", "Large-file read-only threshold"),
    ("默认编辑模式", "Default edit mode"),
    ("阅读", "Reading"),
    ("编辑", "Editing"),
    ("分栏", "Split"),
    ("默认显示大纲", "Show outline by default"),
    ("显示", "Show"),
    ("隐藏", "Hide"),
    ("预览字号", "Preview font size"),
    ("小", "Small"),
    ("标准", "Standard"),
    ("大", "Large"),
    ("特大", "Extra large"),
    ("压缩包内嵌预览", "Inline archive preview"),
    ("默认解码方式", "Default decoding"),
    ("硬件解码优先", "Prefer hardware decoding"),
    ("软件解码", "Software decoding"),
    ("音频解码", "Audio decoding"),
    ("软件解码（回退）", "Software decoding (fallback)"),
    ("硬件解码", "Hardware decoding"),
    ("默认音量", "Default volume"),
    ("libmpv 路径", "libmpv path"),
    ("留空自动查找（同目录 / OMALL_MPV_DLL）", "Leave empty to auto-detect (app folder / OMALL_MPV_DLL)"),
    ("选择 DLL", "Choose DLL"),
    ("保存路径", "Save path"),
    ("libmpv 路径已保存", "libmpv path saved"),
    ("已清除 libmpv 路径，将使用自动查找", "libmpv path cleared; auto-detection will be used"),
    ("可指定 libmpv-2.dll 文件或其所在目录；留空时依次查找 OMALL_MPV_DLL、程序同目录与 mpv 子目录。修改后对后续加载生效。", "Point to libmpv-2.dll or its folder. When empty, lookup checks OMALL_MPV_DLL, the app folder and the mpv subfolder. Changes apply to future loads."),
    ("未找到 libmpv-2.dll（请在 设置 → 功能开关 → 媒体播放 → 设置 中指定路径，或放在 omall.exe 同目录 / 设置环境变量 OMALL_MPV_DLL）。", "libmpv-2.dll not found. Set its path in Settings → Features → Media player → Settings, place it beside omall.exe, or set OMALL_MPV_DLL."),
    ("默认显示隐藏文件", "Show hidden files by default"),
    ("Markdown 目录导航", "Markdown outline navigation"),
    ("刷新间隔", "Refresh interval"),
    ("1 秒", "1 s"),
    ("2 秒", "2 s"),
    ("5 秒", "5 s"),
    ("显示 CPU", "Show CPU"),
    ("显示内存", "Show memory"),
    ("显示网速", "Show network speed"),
    ("CPU 颜色（#RRGGBB）", "CPU color (#RRGGBB)"),
    ("内存 颜色（#RRGGBB）", "Memory color (#RRGGBB)"),
    ("网速 颜色（#RRGGBB）", "Network color (#RRGGBB)"),
    ("保存外观", "Save appearance"),
    ("服务配置", "Service"),
    ("请求格式", "Request format"),
    ("打开 AI 对话配置", "Open AI Chat settings"),
    ("默认保存目录", "Default save folder"),
    ("更改目录", "Change folder"),
    ("下载代理（HTTP / HLS；留空使用系统代理）", "Download proxy (HTTP / HLS; empty uses the system proxy)"),
    ("附加请求头 / Cookie（每行一个 Key: Value）", "Extra headers / cookies (one Key: Value per line)"),
    ("保存网络设置", "Save network settings"),
    ("保存样式", "Save style"),
    ("保存样式注入", "Save style override"),
    ("样式注入", "Style override"),
    ("自定义样式注入", "Custom style override"),
    ("保存配置", "Save settings"),
    ("打开默认模式", "Default open mode"),
    ("右侧内嵌预览", "Inline preview on the right"),
    // 功能描述
    ("已打开文件的历史记录；数据保存在程序同级目录 history.json，可放在上 / 下 / 左 / 右四个方位，支持停靠或悬浮", "History of opened files, stored in history.json beside the program. Dock it on any side or show it as a floating panel."),
    ("图片 / PDF 页面查看、同级目录缩略图、拖拽打开与壁纸；白天主题自动跟随浅色样式", "Image and PDF viewing with sibling thumbnails, drag-to-open and wallpaper support. Light themes automatically use light content styling."),
    ("纯文本编辑 + 实时统计；达到阈值自动进入只读大文件极速模式（内存映射 + 稀疏行索引）", "Text editing with live statistics. Large files switch to a fast read-only mode using memory mapping and a sparse line index."),
    ("大纲 + 阅读 / 编辑切换 + 衬线预览", "Outline, reading/editing modes and a serif preview."),
    ("DOCX / XLSX / PPTX 内嵌预览；菜单栏「编辑」调用系统「打开方式」选择本机 Office 编辑软件（DOC / XLS / PPT 交给系统 Office）", "Inline DOCX / XLSX / PPTX preview. The Edit command opens the system “Open with” picker for local Office software."),
    ("按目录层级查看 / 解压 / 新建压缩包（zip / 7z / rar / tar / tar.gz / tar.xz / tar.zst / tar.bz2 等）", "Browse, extract and create archives by folder hierarchy, including zip / 7z / rar / tar and common compressed tar formats."),
    ("基于 mpv / libmpv 的音视频播放；可在播放栏临时切换解码方式，此处设置新打开媒体时的默认解码方式", "Audio and video playback powered by mpv / libmpv. You can switch decoding from the playback bar; this sets the default for newly opened media."),
    ("HTTP 多连接分片、磁力 / 种子（BT）与 m3u8 视频下载：断点续传、限速、暂停 / 继续 / 停止与文件删除；支持代理、Cookie 与自定义请求头", "HTTP multi-connection downloads, magnet/torrent and m3u8 video downloads with resume, speed limits, pause/resume/stop and file deletion. Supports proxies, cookies and custom headers."),
    ("Arke 风格本地文件管理器（默认首页）：侧栏收藏 / 回收站 / 磁盘容量 / 多标签、多视图与 DOCX 预览", "Arke-style local file manager with favorites, recycle bin, disk usage, tabs, multiple views and DOCX preview."),
    ("OpenAI 兼容 / Anthropic / Gemini 流式对话；服务地址、模型与 API Key 在左侧「AI 对话」页配置", "Streaming chat with OpenAI-compatible, Anthropic and Gemini APIs. Configure the endpoint, model and API key on the AI Chat page."),
    ("无需管理员权限的用户级系统清理：临时文件、浏览器 / AI 工具 / 社交软件缓存、GPU 着色器缓存与崩溃转储", "User-level cleanup without administrator rights: temporary files, browser/app/social caches, GPU shader caches and crash dumps."),
    ("Obsidian 风格 Markdown 记事本：层级目录树、新建 / 删除 / 重命名与实时保存", "Obsidian-style Markdown notes with a hierarchy tree, create/delete/rename and live saving."),
    ("在任务栏通知区域左侧显示 CPU / 内存 / 网络实时读数（无需管理员权限）；关闭后停止后台采样并移除监控窗口，右键监控区域可关闭", "Show live CPU, memory and network readings next to the notification area without administrator rights. Turning it off stops sampling and removes the monitor; right-click the monitor to close it."),
    // 更多功能 / 文件历史 / 文件管理
    ("更多功能", "More"),
    ("后续更多功能将陆续加入", "More features will be added over time"),
    ("还没有打开记录", "No history yet"),
    ("打开文件后会出现在这里", "Opened files will appear here"),
    ("清空", "Clear"),
    ("可在 设置 → 功能开关 中重新开启该功能", "You can re-enable this feature in Settings → Features"),
    ("打开功能开关设置", "Open feature settings"),
    ("主页", "Home"),
    ("详细信息", "Details"),
    ("列表", "List"),
    ("图标", "Icons"),
    ("照片", "Photos"),
    ("文档", "Documents"),
    ("桌面", "Desktop"),
    ("直达", "Quick access"),
    ("收藏夹", "Favorites"),
    ("收藏夹 · 此电脑 · 最近浏览", "Favorites · This PC · Recent"),
    ("加入收藏夹", "Add to favorites"),
    ("从收藏夹移除", "Remove from favorites"),
    ("右键文件或文件夹可加入收藏夹", "Right-click a file or folder to add it to favorites"),
    ("暂无收藏，右键文件或文件夹可加入", "No favorites yet. Right-click a file or folder to add one."),
    ("此电脑", "This PC"),
    ("回收站", "Recycle Bin"),
    ("网络", "Network"),
    ("网络位置", "Network locations"),
    ("标签页", "Tabs"),
    ("关闭除此之外全部", "Close other tabs"),
    ("关闭左侧", "Close tabs to the left"),
    ("关闭右侧", "Close tabs to the right"),
    ("关闭所有标签页", "Close all tabs"),
    ("首行", "First line"),
    ("中间", "Middle"),
    ("末行", "Last line"),
    ("纯文本", "Plain text"),
    ("大文件只读", "Large file, read-only"),
    ("请先在 设置 → AI 对话 中配置服务地址与模型", "Configure the endpoint and model in Settings → AI Chat first"),
    ("已停止生成", "Generation stopped"),
    ("模型没有返回内容", "The model returned no content"),
    ("AI 请求线程意外退出", "The AI request worker exited unexpectedly"),
    ("正在生成", "Generating"),
    ("生成中", "Generating"),
    ("未配置模型", "No model configured"),
    ("就绪", "Ready"),
    ("未配置", "Not configured"),
    ("复制到此处", "Copy here"),
    ("移动到此处", "Move here"),
    ("正在加载…", "Loading…"),
    ("未发现网络位置", "No network locations found"),
    ("映射驱动器或 Windows 网络位置会显示在这里", "Mapped drives and Windows network locations appear here"),
    ("松开鼠标，将文件复制到当前文件夹", "Release to copy files into this folder"),
    ("文件夹", "Folder"),
    ("名称 / 位置", "Name / Location"),
    ("修改时间", "Modified"),
    ("大小", "Size"),
    ("类型", "Type"),
    ("当前文件夹为空", "This folder is empty"),
    ("选择左侧条目预览", "Select an item on the left to preview"),
    ("选择一个文件以预览", "Select a file to preview"),
    ("正在生成预览…", "Generating preview…"),
    ("已截断预览", "Preview truncated"),
    ("该文件类型暂无内嵌预览，按 Enter 或双击打开", "No inline preview for this file type. Press Enter or double-click to open it."),
    ("信息", "Info"),
    ("有些名称已被占用", "Some names are already in use"),
    // 各视图
    ("当前", "Current"),
    ("全部：", "All:"),
    ("相似结果", "Similar results"),
    ("暂无下载任务", "No download tasks"),
    ("暂无标题", "Untitled"),
    ("空文档", "Empty document"),
    ("（空文件）", "(empty file)"),
    ("大纲", "Outline"),
    ("目录", "Folders"),
    ("范围", "Scope"),
    ("跳转", "Go"),
    ("跳转到", "Go to"),
    ("较新", "Newer"),
    ("行号 / +100 / -100 / 50% / $", "Line number / +100 / -100 / 50% / $"),
    ("重命名为", "Rename to"),
    ("名称", "Name"),
    ("路径", "Path"),
    ("状态", "Status"),
    ("保存到", "Save to"),
    ("打开", "Open"),
    ("添加", "Add"),
    ("继续", "Continue"),
    ("返回", "Back"),
    ("刷新", "Refresh"),
    ("停止", "Stop"),
    ("开始扫描", "Scan"),
    ("正在扫描…", "Scanning…"),
    ("重新扫描", "Scan again"),
    ("尚未扫描", "Not scanned yet"),
    ("正在扫描当前用户可写的缓存与临时目录…", "Scanning user-writable caches and temporary folders…"),
    ("安全", "Safe"),
    ("需谨慎", "Use caution"),
    ("较高风险", "Higher risk"),
    ("确认清理", "Confirm cleanup"),
    ("点击「开始扫描」检查可清理缓存", "Click Scan to check for cleanable caches"),
    ("未在当前用户目录找到该分类的缓存", "No cache found for this category in your user folder"),
    ("仅扫描当前用户可写目录（无需管理员权限），清理前会二次确认", "Scans only user-writable folders (no administrator rights) and asks for confirmation before cleaning."),
    ("覆盖用户临时文件、浏览器缓存、AI 工具缓存、社交软件缓存、GPU 着色器缓存与崩溃转储；不会触碰聊天记录、登录状态与个人文件。", "Covers temporary files, browser/app/social caches, GPU shader caches and crash dumps. Chat history, sign-in state and personal files are left untouched."),
    ("正在读取压缩包…", "Reading archive…"),
    ("无法打开压缩包", "Couldn’t open archive"),
    ("打开或新建压缩包", "Open or create an archive"),
    ("打开压缩包", "Open archive"),
    ("支持 zip / 7z / rar / tar / tar.gz / tar.xz / tar.zst / tar.bz2 / gz / xz / zst / bz2", "Supports zip / 7z / rar / tar / tar.gz / tar.xz / tar.zst / tar.bz2 / gz / xz / zst / bz2"),
    ("正在加载图片…", "Loading image…"),
    ("松开鼠标打开图片", "Release to open image"),
    ("此文件夹没有图片或视频", "No images or videos in this folder"),
    ("支持 png / jpg / jpeg / gif / webp / bmp / pdf", "Supports png / jpg / jpeg / gif / webp / bmp / pdf"),
    ("正在生成…", "Generating…"),
    ("有什么可以帮你？", "How can I help?"),
    ("配置 AI 服务", "Configure AI service"),
    ("请输入消息", "Type a message"),
    ("输入消息，Enter 发送，Shift+Enter 换行", "Type a message. Enter to send, Shift+Enter for newline"),
    ("Enter 发送 · Shift+Enter 换行", "Enter to send · Shift+Enter for newline"),
    ("支持 OpenAI 兼容 / Anthropic / Gemini，回复实时流式呈现", "Supports OpenAI-compatible, Anthropic and Gemini APIs with live streaming replies"),
    ("还没有配置服务。设置地址、模型与 API Key 后即可开始。", "No service configured yet. Set the endpoint, model and API key to get started."),
    ("支持 MP4 / MKV / MOV / AVI / WebM 与 MP3 / FLAC / WAV / AAC 等常见格式", "Supports MP4 / MKV / MOV / AVI / WebM and MP3 / FLAC / WAV / AAC and other common formats"),
    ("打开音视频文件", "Open audio or video file"),
    ("打开媒体", "Open media"),
    ("无法播放媒体", "Couldn’t play media"),
    ("左侧目录树可新建笔记、文件夹、重命名与删除", "Create notes and folders, rename and delete from the tree on the left"),
    ("还没有笔记，点击「新建笔记」开始", "No notes yet. Click New note to get started"),
    ("选择或新建一篇 Markdown 笔记", "Select or create a Markdown note"),
    ("保存中…", "Saving…"),
    ("已保存", "Saved"),
    ("新建笔记", "New note"),
    ("新建文件夹", "New folder"),
    ("重命名", "Rename"),
    ("全屏", "Fullscreen"),
    ("下载驱动", "Download driver"),
    ("正在下载驱动…", "Downloading driver…"),
    ("纯音频", "Audio only"),
    ("正在加载媒体…", "Loading media…"),
    ("正在准备画面…", "Preparing video…"),
    ("音频播放", "Audio playback"),
    ("已暂停", "Paused"),
    ("播放中", "Playing"),
    ("软解", "Software"),
    ("硬解优先", "Hardware preferred"),
    ("媒体文件", "Media file"),
    // 关联 / 关于 / 其他
    ("全部设为默认", "Set all as default"),
    ("打开系统「默认应用」设置", "Open Default Apps settings"),
    ("系统照片等受保护的默认应用需由你在系统设置中确认，程序无法静默替换", "Protected defaults such as Photos must be confirmed in system settings; apps cannot replace them silently."),
    ("输入扩展名（如 webp），添加后立即设为默认；点击 × 移除并恢复原关联", "Enter an extension (for example webp). New entries become the default immediately; click × to remove and restore the previous association."),
    ("支持 DOCX / XLSX / PPTX 内嵌预览（含图片）；DOC / XLS / PPT 可点击工具栏「编辑」用系统 Office 打开", "Inline DOCX / XLSX / PPTX preview including images. DOC / XLS / PPT files can be opened in system Office via Edit."),
    ("打开 Office 文件", "Open Office file"),
    ("旧版 Office 格式", "Legacy Office format"),
    ("无法预览该 Office 文件", "Couldn’t preview this Office file"),
    ("对话入口：标题栏菜单 → AI 对话。API Key 不会写入 settings.json，单独加密保存在 %APPDATA%\\omall\\ai_key.dat。", "Open AI Chat from the title-bar menu. The API key is never written to settings.json; it is encrypted separately in %APPDATA%\\omall\\ai_key.dat."),
    ("配置服务地址、模型与 API Key；支持 OpenAI 兼容、Anthropic 与 Gemini 三种主流格式。", "Configure the endpoint, model and API key. Supports OpenAI-compatible, Anthropic and Gemini formats."),
    ("服务地址", "Endpoint"),
    ("模型", "Model"),
    ("仅保存在本机，使用 Windows DPAPI 加密；本地 Ollama 可留空", "Stored locally and encrypted with Windows DPAPI. Leave empty for local Ollama."),
    ("OpenAI 兼容填到 /v1；Anthropic 填域名；Gemini 填到 /v1beta", "For OpenAI-compatible APIs use /v1; for Anthropic use the host name; for Gemini use /v1beta."),
    ("例如 gpt-4o-mini / deepseek-chat / claude-3-5-sonnet-latest / gemini-2.0-flash", "For example gpt-4o-mini / deepseek-chat / claude-3-5-sonnet-latest / gemini-2.0-flash"),
    ("自定义样式注入", "Custom style override"),
    ("主题设置", "Theme settings"),
    ("内置主流主题预设与全局自定义样式注入，切换后立即生效并同步到所有窗口。", "Built-in theme presets plus a global custom style override. Changes apply immediately to all windows."),
    ("样式设置", "Style settings"),
    ("全局默认样式", "Global defaults"),
    ("文本编辑器独立样式", "Text editor overrides"),
    ("默认字体", "Default font"),
    ("默认字体可选择系统字体、输入字体名或选择本地字体文件（ttf / otf / ttc）；默认字体大小改变后界面图标同步缩放。", "Choose a system font, type a font name or pick a local font file (ttf / otf / ttc). Interface icons scale with the default font size."),
    ("仅作用于文本编辑器（含大文件视图与 Markdown 编辑区）；配置为空则跟随全局默认设置。", "Applies only to the text editor, including large-file view and Markdown editing. Empty values follow the global defaults."),
    ("默认字体大小", "Default font size"),
    ("字体文件", "Font file"),
    ("行间距", "Line height"),
    ("字间距", "Letter spacing"),
    ("文本字体大小", "Text font size"),
    ("选择字体文件", "Choose font file"),
    ("选择系统字体", "Choose system font"),
    ("选择系统字体（全局默认）", "Choose system font (global)"),
    ("选择系统字体（文本编辑器）", "Choose system font (text editor)"),
    ("保存样式设置", "Save style settings"),
    ("恢复默认设置", "Reset to defaults"),
    ("图标大小会随默认字体大小同步缩放", "Icon size scales with the default font size"),
    ("功能插件市场", "Plugins"),
    ("已启用", "Enabled"),
    ("规划中", "Planned"),
    ("哈希校验", "Hash check"),
    ("图片格式转换", "Image format conversion"),
    ("本地计算 SHA-256 / SHA-512", "Compute SHA-256 / SHA-512 locally"),
    ("PNG / JPEG / WebP 互转，本地完成", "Convert PNG / JPEG / WebP locally"),
    ("所有工具以声明式插件接入：功能注册、文件类型与界面风格均由 manifest 声明。", "All tools are declarative plugins: features, file types and UI styles are declared in manifests."),
    ("一个入口，装下所有小工具", "One place for all your tools"),
    ("Rust + GPUI 原生绘制，不使用 WebView2", "Native rendering with Rust + GPUI; no WebView2"),
    ("主程序单文件绿色运行（媒体播放可用 OMALL_MPV_DLL 指定 libmpv-2.dll）", "Portable single executable (OMALL_MPV_DLL can point to libmpv-2.dll for media playback)"),
    ("作者 @fangyihang · 全程使用 deepseek-flash 制作", "By @fangyihang · built with deepseek-flash"),
    ("插件以 manifest 声明命令、文件绑定、界面配置与风格 token", "Plugins declare commands, file bindings, UI config and style tokens in manifests"),
    ("本地优先：文件默认留在本机", "Local-first: files stay on your machine by default"),
    ("视觉基准参考 Argus / Arke 的开源实现思路", "Visual direction inspired by Argus / Arke open-source implementations"),
    // 输入占位与提示
    ("0（跟随默认，单位 px）", "0 (follows default, px)"),
    ("1.65（跟随默认）", "1.65 (follows default)"),
    ("http://127.0.0.1:7890（留空使用系统代理）", "http://127.0.0.1:7890 (empty uses the system proxy)"),
    ("sk-...（留空表示不需要 Key）", "sk-... (leave empty if no key is required)"),
    ("每行一个，如 Cookie: a=b\nReferer: https://example.com", "One per line, e.g. Cookie: a=b\nReferer: https://example.com"),
    ("留空使用默认字体（Segoe UI Variable Text）", "Leave empty for the default font (Segoe UI Variable Text)"),
    ("跟随全局默认", "Follow global default"),
    ("跟随全局默认字体", "Follow global default font"),
    ("输入扩展名，如 rar", "Enter an extension, e.g. rar"),
    ("输入路径后回车", "Enter a path and press Enter"),
    ("搜索 (Ctrl+F)", "Search (Ctrl+F)"),
    ("新名称", "New name"),
    ("密码", "Password"),
    ("密码错误，请重试", "Incorrect password. Try again."),
    ("输入压缩包密码", "Enter archive password"),
    ("该压缩包已加密，请输入密码：", "This archive is encrypted. Enter the password:"),
    ("该条目已加密，请输入密码后预览：", "This item is encrypted. Enter the password to preview it:"),
    ("输入解压密码", "Enter extraction password"),
    ("创建压缩包", "Create archive"),
    ("设置压缩密码（留空则不加密）：ZIP 使用 AES-256，RAR 使用 RAR5 AES-256", "Set an archive password (leave empty for none). ZIP uses AES-256; RAR uses RAR5 AES-256."),
    ("该压缩包已加密，请输入解压密码：", "This archive is encrypted. Enter the extraction password:"),
    ("上一级", "Up one level"),
    ("子文件夹", "Subfolders"),
    ("当前文件夹", "Current folder"),
    ("支持 HTTP/HTTPS 链接、m3u8 视频链接、magnet 磁力链接与 .torrent 种子文件", "Supports HTTP/HTTPS, m3u8 video, magnet links and .torrent files"),
    ("支持 type: ext: size: dm: file: folder: content:  * ?  folder\\name", "Supports type: ext: size: dm: file: folder: content:  * ?  folder\\name"),
    ("点击切换；未勾选的功能不显示文件历史栏。文件管理、记事本、AI 对话与系统清理等工具页不参与。", "Click to toggle. Unchecked features will not show file history. File manager, Notes, AI Chat and System cleanup do not participate."),
    ("关联写入当前用户注册表（HKCU\\Software\\Classes + Windows 默认应用能力注册 + 通知资源管理器刷新）；未被系统应用占用的格式会直接生效，系统照片等受保护的默认应用需在系统「默认应用」中确认，或在双击弹窗中选择 omall 并勾选「始终使用此应用」。", "Associations are written to the current-user registry and Windows default-app capabilities. Unclaimed formats take effect immediately. Protected defaults such as Photos must be confirmed in Default Apps, or chosen with “Always use this app” from the open-with prompt."),
    // 主题说明
    ("暖纸面浅色样式，文本与 Markdown 保持纸面色彩。", "Warm paper light theme that keeps a paper-like tone for text and Markdown."),
    ("Argus 风格深色样式，整体低对比护眼。", "Argus-inspired dark theme with low-contrast, eye-friendly tones."),
    ("Atom One Dark 经典配色，蓝色强调。", "Classic Atom One Dark palette with blue accents."),
    ("高对比深色搭配紫色强调。", "High-contrast dark theme with purple accents."),
    ("北欧冷色调，柔和蓝灰配色。", "Nordic cool tones with soft blue-grey colors."),
    ("东京夜，深蓝底色与亮蓝强调。", "Tokyo Night palette with deep blue backgrounds and bright blue accents."),
    ("经典 Monokai 深色，绿色强调。", "Classic Monokai dark theme with green accents."),
    ("GitHub 浅色界面，清爽白底蓝强调。", "Clean GitHub light theme with white surfaces and blue accents."),
    ("Solarized 浅色，柔和米黄底色。", "Soft Solarized light theme with warm beige backgrounds."),
    ("白天 · 暖纸", "Light · Warm paper"),
    ("暗黑 · Argus", "Dark · Argus"),
    ("滚轮：缩放图片", "Wheel: zoom image"),
    ("滚轮：上一张 / 下一张", "Wheel: previous / next"),
    // AI 服务提示
    ("OpenAI 兼容", "OpenAI-compatible"),
    ("兼容 OpenAI / DeepSeek / Qwen / Moonshot / OpenRouter / Ollama：地址以 /v1 结尾", "OpenAI / DeepSeek / Qwen / Moonshot / OpenRouter / Ollama compatible; the endpoint should end with /v1"),
    ("Claude 原生 Messages API：地址填 https://api.anthropic.com", "Native Claude Messages API; use https://api.anthropic.com"),
    ("Google Gemini 原生 API：地址填 .../v1beta", "Native Google Gemini API; use the .../v1beta endpoint"),
    ("仅保存在本机，使用 Windows DPAPI 加密；本地 Ollama 可留空", "Stored locally and encrypted with Windows DPAPI. Leave empty for local Ollama."),
    ("用户临时文件", "User temporary files"),
    ("崩溃转储与诊断", "Crash dumps & diagnostics"),
    ("GPU 着色器缓存", "GPU shader cache"),
    ("浏览器缓存", "Browser cache"),
    ("AI 工具缓存", "AI tool cache"),
    ("社交软件缓存", "Social app cache"),
    ("当前用户的 TEMP / TMP 临时目录内容；被占用的文件会自动跳过。", "Contents of the current user’s TEMP / TMP folders. Files in use are skipped automatically."),
    ("用户级崩溃转储（CrashDumps）等诊断文件，不影响应用数据。", "User-level crash dumps and other diagnostic files. Application data is not affected."),
    ("DirectX / NVIDIA / AMD 着色器编译缓存，删除后首次运行应用时会自动重新生成。", "DirectX / NVIDIA / AMD shader compilation caches. They are regenerated automatically the next time an app runs."),
    ("Chrome / Edge / Firefox / Brave / Opera / QQ浏览器 / 360浏览器 的网页与代码缓存（不含 Cookie、密码、书签与登录状态）。", "Web and code caches from Chrome / Edge / Firefox / Brave / Opera / QQ Browser / 360 Browser. Cookies, passwords, bookmarks and sign-in state are not touched."),
    ("Claude Code / Codex / Cursor / Trae / Windsurf / Continue / CodeBuddy / Gemini CLI / Doubao 等客户端缓存（仅匹配 Cache、日志、崩溃报告等明确缓存目录）。", "Caches for Claude Code / Codex / Cursor / Trae / Windsurf / Continue / CodeBuddy / Gemini CLI / Doubao and similar clients, limited to explicit cache, log and crash-report folders."),
    ("微信 / QQ / 钉钉 / 飞书 等聊天软件的临时缓存与日志（仅匹配明确的 Cache / Temp / Log 等目录名，不清理聊天记录、图片和接收文件）。", "Temporary caches and logs for WeChat / QQ / DingTalk / Feishu. Only explicit Cache / Temp / Log folders are touched; chats, images and received files are not removed."),
    // 插件市场描述
    ("打开即看，支持同级图片目录与缩略图面板、拖拽图片/PDF 到窗口打开、右键设置滚轮缩放或上一张下一张、缩放旋转、PDF 页面渲染与设为壁纸；白天主题跟随浅色背景。", "Open-and-view image/PDF support with a sibling thumbnail strip, drag-and-drop opening, wheel zoom or previous/next, rotation, PDF page rendering and wallpaper support. Light themes use a light background."),
    ("纸面风格文本编辑器：小文件可编辑，大文件自动进入只读虚拟滚动模式，极速打开与跳转。", "Paper-style text editor: editable for small files, with a fast read-only virtual-scroll mode for large files."),
    ("左侧大纲 + 阅读 / 编辑 / 分栏同屏实时预览的 Markdown 视图，附编辑格式工具栏。", "Markdown view with an outline, reading/editing modes and a live split preview, plus a formatting toolbar."),
    ("按目录层级查看 / 解压 / 新建压缩包：zip / 7z / rar / tar / tar.gz / tar.xz / tar.zst / tar.bz2 等；查看时按目录层级浏览，双击文件夹进入，支持上一级与面包屑返回；列表右键可只解压所选文件或文件夹。", "Browse, extract and create archives by folder hierarchy. Double-click folders to enter, use Up or breadcrumbs to go back, and extract only selected files or folders from the context menu."),
    ("基于 mpv 播放内核，支持常见音视频格式与字幕、倍速播放，硬件解码优先并支持软件解码。", "mpv-powered playback for common audio/video formats, subtitles, speed control and hardware or software decoding."),
    ("参考 Arke 的本地文件管理器：收藏夹/回收站/磁盘容量/网络位置/跨重启标签页侧栏、面包屑与实时搜索、复制剪切粘贴、详细信息/列表/图标/分栏/照片五种视图、DOCX/图片/文本右侧预览面板、多选与批量文件操作。", "Arke-inspired local file manager with favorites, recycle bin, disk usage, network locations, persistent tabs, breadcrumbs, live search, copy/cut/paste, five view modes, a preview pane and batch file operations."),
    ("原生 AI 对话插件：支持 OpenAI 兼容 / Anthropic / Gemini 三种主流请求格式，流式输出，API Key 使用 Windows DPAPI 加密保存在本机。", "Native AI chat with OpenAI-compatible, Anthropic and Gemini request formats, streaming output and an API key encrypted locally with Windows DPAPI."),
    ("无需管理员权限的用户级系统清理：扫描并清理临时文件、浏览器缓存、AI 工具缓存、社交软件缓存、GPU 着色器缓存与崩溃转储。", "User-level cleanup without administrator rights: scans and removes temporary files, browser/app/social caches, GPU shader caches and crash dumps."),
    ("HTTP 多连接分片、磁力/种子（BT）与 m3u8 视频并发分片下载，支持断点续传、限速、暂停/继续/停止、列表与文件删除；磁力/种子元数据就绪后可勾选部分文件下载；HTTP/HLS 支持代理、Cookie 与自定义请求头；可从更多功能进入，已完成任务双击在内置文件管理中定位并选中。", "HTTP multi-connection, magnet/torrent and m3u8 downloads with resume, speed limits, pause/resume/stop, list and file deletion. Select individual torrent files once metadata is ready. Supports proxies, cookies and custom headers for HTTP/HLS."),
    ("Obsidian 风格的 Markdown 笔记本：层级目录树、新建 / 删除 / 重命名与实时保存。", "Obsidian-style Markdown notes with a hierarchy tree, create/delete/rename and live saving."),
    ("Office 文档预览：DOCX / XLSX / PPTX 内嵌查看，渲染结果支持鼠标拖选与 Ctrl+C 复制；菜单栏「编辑」按钮通过系统「打开方式」选择本机 Office 编辑软件打开，旧版 DOC / XLS / PPT 可交给系统 Office。", "Office document preview for DOCX / XLSX / PPTX, with mouse selection and Ctrl+C. The Edit command opens the system Open-with picker for local Office software; legacy DOC / XLS / PPT can be handed to system Office."),
    // 设置页补漏
    ("图像", "Image"),
    ("文本", "Text"),
    ("媒体", "Media"),
    ("Office 查看", "Office viewer"),
    ("配置全局默认字体 / 字体大小（图标大小同步跟随），以及文本编辑器独立字体、行间距与字间距；空项跟随全局默认。", "Configure the global default font and size (icons scale too), plus independent text-editor font, line height and letter spacing. Empty values follow the global defaults."),
    ("为每个功能自定义关联的扩展名；同一扩展名只能属于一个功能，冲突会被拒绝。", "Customize extensions for each feature. An extension can belong to only one feature; conflicts are rejected."),
    ("字体大小（px，留空跟随全局默认）", "Font size (px; empty follows the global default)"),
    ("字体（留空跟随全局默认字体）", "Font (empty follows the global default font)"),
    ("字间距（px，留空跟随默认 0）", "Letter spacing (px; empty follows the default 0)"),
    ("行间距（倍数，留空跟随默认 1.65）", "Line height (multiple; empty follows the default 1.65)"),
    ("默认字体大小（px，范围 10–28）", "Default font size (px, range 10–28)"),
    ("默认：用户下载文件夹", "Default: user Downloads folder"),
    ("选择默认下载保存目录", "Choose the default download folder"),
    ("冲突", "Conflict"),
    ("拒绝", "Rejected"),
    ("失败", "Failed"),
    ("未配置格式", "No formats configured"),
    ("长度", "Length"),
    ("只能包含", "Can contain only"),
    (" · 一个入口，装下所有小工具", " · One place for all your tools"),
    // 文件管理菜单
    ("还原", "Restore"),
    ("还原全部", "Restore all"),
    ("永久删除", "Delete permanently"),
    ("移入回收站", "Move to Recycle Bin"),
    ("清空回收站", "Empty Recycle Bin"),
    ("新建文本文档", "New text document"),
    ("粘贴", "Paste"),
    ("复制", "Copy"),
    ("剪切", "Cut"),
    ("在终端中打开", "Open in terminal"),
    ("打开文件夹", "Open folder"),
    ("使用 omall 解压…", "Extract with omall…"),
    ("用系统默认程序打开", "Open with system default"),
    ("打开方式…", "Open with…"),
    ("删除到回收站", "Delete to Recycle Bin"),
    ("移到新文件夹", "Move to new folder"),
    ("复制到另一窗格", "Copy to other pane"),
    ("移到另一窗格", "Move to other pane"),
    ("压缩为 ZIP", "Compress to ZIP"),
    ("在资源管理器中显示", "Show in Explorer"),
    ("复制路径", "Copy path"),
    ("复制相对路径", "Copy relative path"),
    ("属性", "Properties"),
    ("两者都保留", "Keep both"),
    ("替换", "Replace"),
    ("查找", "Find"),
    ("查找…", "Find…"),
    ("无匹配", "No matches"),
    ("大文件只读模式暂不支持查找", "Find is not supported in large read-only mode"),
    ("仅 PDF 支持查找", "Find is only available for PDF"),
    ("正在提取文本…", "Extracting text…"),
    ("跳过", "Skip"),
    ("全部保留两者", "Keep both for all"),
    ("全部替换", "Replace all"),
    ("全部跳过", "Skip all"),
    ("创建日期", "Created"),
    ("修改日期", "Modified"),
    ("删除时间", "Deleted"),
    ("正在加载文件夹…", "Loading folder…"),
    ("回收站为空", "Recycle Bin is empty"),
    ("没有匹配搜索条件的项目", "No items match the search"),
    ("此文件夹为空", "This folder is empty"),
    ("位置", "Location"),
    ("请先在 设置 → AI 对话 中配置服务地址与模型", "Configure the endpoint and model in Settings → AI Chat first"),
    ("已停止生成", "Generation stopped"),
    ("模型没有返回内容", "The model returned no content"),
    ("AI 请求线程意外退出", "The AI request worker exited unexpectedly"),
    ("正在生成", "Generating"),
    ("生成中", "Generating"),
    ("未配置模型", "No model configured"),
    ("就绪", "Ready"),
    ("未配置", "Not configured"),
    // 工具栏命令
    ("新对话", "New chat"),
    ("AI 配置", "AI settings"),
    ("新建压缩包", "New archive"),
    ("解压全部", "Extract all"),
    ("清理所选", "Clean selected"),
    ("扫描垃圾", "Scan junk"),
    ("选择种子", "Choose torrent"),
    ("全部暂停", "Pause all"),
    ("全部开始", "Start all"),
    ("适应窗口", "Fit to window"),
    ("下一张", "Next"),
    ("打开图片", "Open image"),
    ("上一张", "Previous"),
    ("向右旋转", "Rotate right"),
    ("设为桌面壁纸", "Set as wallpaper"),
    ("放大", "Zoom in"),
    ("缩小", "Zoom out"),
    ("打开 Markdown", "Open Markdown"),
    ("切换阅读 / 编辑 / 分栏", "Switch reading / edit / split"),
    ("加载字幕", "Load subtitles"),
    ("切换倍速", "Playback speed"),
    ("切换解码", "Switch decoding"),
    ("播放/暂停", "Play / pause"),
    ("打开文本", "Open text"),
    ("打印", "Print"),
    ("打印预览", "Print preview"),
    ("当前内容不可打印", "Current content cannot be printed"),
    ("大文件只读模式：打印将调用系统默认打印程序", "Large-file read-only mode: printing uses the system default print handler"),
    ("已发送到系统打印", "Sent to the system printer"),
    ("已调用系统打印", "System print dialog opened"),
    ("打印失败", "Print failed"),
    // 新版设置中心
    ("常规", "General"),
    ("启动与关闭、开机自启、数据与缓存、运行日志查看与删除、配置备份与恢复。", "Startup and close behavior, auto-start, data and cache, log viewing and deletion, backup and restore."),
    ("启动与关闭", "Startup & close"),
    ("控制窗口关闭行为与当前用户的登录启动项。", "Control close behavior and the current user’s sign-in startup entry."),
    ("已开启，点击关闭", "On · click to turn off"),
    ("开启开机自启", "Enable auto-start"),
    ("开机自启", "Start automatically"),
    ("已写入当前用户启动项", "Registered for the current user"),
    ("未开启", "Off"),
    ("已开启开机自启", "Auto-start enabled"),
    ("已关闭开机自启", "Auto-start disabled"),
    ("数据与缓存", "Data & cache"),
    ("打开配置目录，清空文件历史或预览/缩略图缓存，查看或删除运行日志；不会删除个人文件。", "Open the config folder, clear file history or preview/thumbnail caches, and view or delete runtime logs. Personal files are not deleted."),
    ("操作", "Actions"),
    ("打开配置目录", "Open config folder"),
    ("清空文件历史", "Clear file history"),
    ("清空预览/缩略图缓存", "Clear preview & thumbnails"),
    ("已清空文件历史", "File history cleared"),
    ("已清空预览/缩略图缓存", "Preview and thumbnail caches cleared"),
    ("日志", "Logs"),
    ("查看日志", "View logs"),
    ("收起日志", "Hide logs"),
    ("删除日志", "Delete logs"),
    ("已删除日志", "Logs deleted"),
    ("暂无日志", "No logs yet"),
    ("暂无日志可删除", "No logs to delete"),
    ("配置备份与恢复", "Backup & restore"),
    ("导出或导入 settings.json，也可以把全部设置恢复为默认值。", "Export or import settings.json, or reset all settings to defaults."),
    ("配置文件", "Configuration"),
    ("导出设置", "Export settings"),
    ("导入设置", "Import settings"),
    ("全部恢复默认", "Reset everything"),
    ("设置已导出", "Settings exported"),
    ("设置已导入并应用", "Settings imported and applied"),
    ("已将全部设置恢复默认", "All settings reset to defaults"),
    ("外观", "Appearance"),
    ("主题与强调色、界面字体与字号、界面缩放、列表密度、文件管理背景与编辑器样式。", "Theme and accent, interface font and size, UI scale, list density, file manager background and editor style."),
    ("强调色", "Accent color"),
    ("用于选中项、焦点与主要按钮；可选择预设或输入 #RRGGBB 自定义颜色。", "Used for selections, focus and primary buttons. Pick a preset or enter a custom #RRGGBB color."),
    ("恢复主题默认", "Use theme default"),
    ("强调色已更新", "Accent updated"),
    ("已恢复主题默认强调色", "Restored the theme’s default accent"),
    ("界面缩放与密度", "UI scale & density"),
    ("界面缩放同步调整默认字号与图标；列表密度影响设置行与文件列表行高。", "UI scale adjusts fonts and icons together; list density controls settings and file list row heights."),
    ("界面缩放", "UI scale"),
    ("列表密度", "List density"),
    ("紧凑", "Compact"),
    ("宽松", "Comfortable"),
    ("文件管理背景", "File manager background"),
    ("在文件列表后方显示自定义背景图片，并调节其不透明度。", "Show a custom image behind the file list and adjust its opacity."),
    ("背景图片", "Background image"),
    ("未设置背景图片", "No background image"),
    ("选择图片", "Choose image"),
    ("清除", "Clear"),
    ("不透明度", "Opacity"),
    ("低透明度可保持文字清晰", "Lower opacity keeps text readable"),
    ("已清除文件管理背景图片", "File manager background removed"),
    ("搜索设置…", "Search settings…"),
    ("没有匹配的设置", "No matching settings"),
    ("没有找到匹配项，试试调整关键词或筛选项", "No matches found. Try different keywords or filters."),
    ("重置本页", "Reset page"),
    ("已重置本页设置", "This page’s settings were reset"),
    ("已恢复默认语言", "Default language restored"),
    ("根据系统应用深浅模式自动选择浅色或暗色主题。", "Automatically choose a light or dark theme based on the system app mode."),
    ("搜索系统字体", "Search system fonts"),
    // 更新
    ("关于与更新", "About & updates"),
    ("版本信息、检查更新、自动更新设置、更新日志与开源许可。", "Version information, update checks, automatic update settings, changelog and licenses."),
    ("软件更新", "Software update"),
    ("从 GitHub Releases 检查最新版本；下载后手动替换程序即可。", "Check GitHub Releases for the latest version. Download and replace the executable manually."),
    ("尚未检查更新", "Update not checked yet"),
    ("正在检查更新…", "Checking for updates…"),
    ("本次更新内容", "What's new in this release"),
    ("暂无更新说明", "No release notes available"),
    ("已是最新版本", "Up to date"),
    ("发现新版本", "New version available"),
    ("已忽略此版本", "This version is ignored"),
    ("检查失败", "Check failed"),
    ("正在检查…", "Checking…"),
    ("立即检查", "Check now"),
    ("新版本", "New version"),
    ("打开发布页", "Open release page"),
    ("忽略此版本", "Ignore this version"),
    ("自动检查更新", "Check for updates automatically"),
    ("检查频率", "Check interval"),
    ("已忽略版本：", "Ignored version: "),
    ("打开系统「默认应用」设置", "Open Default Apps settings"),
    ("点击切换；未勾选的项目不会出现在文件管理右键菜单中。", "Click to toggle. Unchecked items are hidden from the file manager context menu."),
    ("右键菜单", "Context menu"),
    ("字体预览", "Font preview"),
    ("实际界面字体与字号预览；保存样式后立即应用。", "Preview of the actual interface font and size; applied immediately after saving."),
    ("Aa 字体预览 · 文件管理 · Markdown 0123456789", "Aa Font preview · File manager · Markdown 0123456789"),
    ("发布时间：", "Published: "),
];
