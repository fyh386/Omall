//! 运行期语言包：简体中文为源文案，繁体中文由系统 `LCMapStringEx` 转换，
//! 英文从内置映射读取；未收录的文案保持原文，避免出现空白界面。

use std::collections::HashMap;
use std::sync::atomic::AtomicU8;
use std::sync::{Mutex, OnceLock};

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
    if ["zh-tw", "zh-hk", "zh-mo", "zh-hant"]
        .iter()
        .any(|p| locale.starts_with(p))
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
    LANGUAGE.store(
        language.resolved().code(),
        std::sync::atomic::Ordering::Relaxed,
    );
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

/// 模板翻译：`key` 为简体模板，占位符写作 `{name}`，英文模板从 `EN_ENTRIES` 读取。
fn tf(key: &'static str, args: &[(&str, &str)]) -> String {
    let tw = language() == LanguagePref::ZhTw;
    let mut out = String::new();
    let mut rest = t(key);
    while let Some(p) = rest.find('{')
        && let Some(e) = rest[p..].find('}')
        && let Some((_, v)) = args.iter().find(|(k, _)| *k == &rest[p + 1..p + e])
    {
        out.push_str(&rest[..p]);
        out.push_str(&if tw {
            to_traditional(v)
        } else {
            (*v).to_string()
        });
        rest = &rest[p + e + 1..];
    }
    out + rest
}

pub fn disk_space(free: &str, total: &str) -> String {
    tf(
        "可用 {free} / 共 {total}",
        &[("free", free), ("total", total)],
    )
}
pub fn page_label(page: usize, total: usize) -> String {
    tf("第 {range} 页", &[("range", &format!("{page}/{total}"))])
}

pub fn zoom_percent(percent: i32) -> String {
    tf("缩放 {n}%", &[("n", &percent.to_string())])
}
pub fn sibling_gallery(count: usize) -> String {
    tf("同级图片目录（{n}）", &[("n", &count.to_string())])
}
pub fn save_to(path: &str) -> String {
    tf("保存到 {path}", &[("path", path)])
}
pub fn downloaded(size: &str) -> String {
    tf("已下载 {size}", &[("size", size)])
}

pub fn chunk_progress(done: u64, total: u64, size: &str) -> String {
    tf(
        "分片 {progress} · 已下载 {size}",
        &[("progress", &format!("{done}/{total}")), ("size", size)],
    )
}

pub fn remaining(eta: &str) -> String {
    tf("剩余 {eta}", &[("eta", eta)])
}
pub fn connections(count: usize) -> String {
    tf("连接 {n}", &[("n", &count.to_string())])
}
pub fn monitor_summary(
    n: usize,
    minutes: &str,
    avg: &str,
    max: &str,
    mem: &str,
    private: &str,
    rx: &str,
    tx: &str,
) -> String {
    tf(
        "最近 {n} 条（约 {minutes} 分钟）：平均 CPU {avg}% · 最高 CPU {max}% · 峰值内存 {mem} · 峰值私有 {private} · 下行累计 {rx} · 上行累计 {tx}",
        &[
            ("n", &n.to_string()),
            ("minutes", minutes),
            ("avg", avg),
            ("max", max),
            ("mem", mem),
            ("private", private),
            ("rx", rx),
            ("tx", tx),
        ],
    )
}
pub fn lock_selection_title(count: usize) -> String {
    tf("{n} 个项目", &[("n", &count.to_string())])
}

pub fn lock_released(count: usize) -> String {
    tf(
        "已解除占用：已请求关闭 {n} 个占用进程",
        &[("n", &count.to_string())],
    )
}

pub fn port_summary(listening: usize, established: usize, udp: usize, processes: usize) -> String {
    tf(
        "监听 {listen} · 已连接 {established} · UDP {udp} · 进程 {processes}",
        &[
            ("listen", &listening.to_string()),
            ("established", &established.to_string()),
            ("udp", &udp.to_string()),
            ("processes", &processes.to_string()),
        ],
    )
}

pub fn port_matched(shown: usize, total: usize) -> String {
    tf(
        "显示 {shown}/{total}",
        &[("shown", &shown.to_string()), ("total", &total.to_string())],
    )
}

pub fn assoc_added(ext: &str) -> String {
    tf("已添加 .{ext} 并设为默认打开方式", &[("ext", ext)])
}

pub fn assoc_added_manual(ext: &str) -> String {
    tf(
        "已添加 .{ext}，但 Windows 默认应用未替换；可在「设置 → 关联」或系统默认应用中调整",
        &[("ext", ext)],
    )
}

pub fn assoc_add_failed(ext: &str, err: &str) -> String {
    tf(
        "已添加 .{ext}，但写入默认关联失败：{err}",
        &[("ext", ext), ("err", err)],
    )
}

pub fn assoc_pick_hint(ext: &str) -> String {
    tf(
        "选择打开功能，之后双击 .{ext} 文件将由该功能打开",
        &[("ext", ext)],
    )
}

pub fn sysinfo_cpu_cores(physical: u32, logical: u32) -> String {
    tf(
        "{p} 核心 · {l} 线程",
        &[("p", &physical.to_string()), ("l", &logical.to_string())],
    )
}

pub fn op_running(label: &str) -> String {
    tf("正在{label}…", &[("label", label)])
}

pub fn sysinfo_duration(days: u64, hours: u64, minutes: u64) -> String {
    if days > 0 {
        tf(
            "{d} 天 {h} 小时 {m} 分钟",
            &[
                ("d", &days.to_string()),
                ("h", &hours.to_string()),
                ("m", &minutes.to_string()),
            ],
        )
    } else if hours > 0 {
        tf(
            "{h} 小时 {m} 分钟",
            &[("h", &hours.to_string()), ("m", &minutes.to_string())],
        )
    } else {
        tf("{m} 分钟", &[("m", &minutes.to_string())])
    }
}

pub fn sysinfo_uptime(days: u64, hours: u64, minutes: u64) -> String {
    if days > 0 {
        tf(
            "运行时间 {d} 天 {h} 小时 {m} 分钟",
            &[
                ("d", &days.to_string()),
                ("h", &hours.to_string()),
                ("m", &minutes.to_string()),
            ],
        )
    } else if hours > 0 {
        tf(
            "运行时间 {h} 小时 {m} 分钟",
            &[("h", &hours.to_string()), ("m", &minutes.to_string())],
        )
    } else {
        tf("运行时间 {m} 分钟", &[("m", &minutes.to_string())])
    }
}

pub fn task_count(count: usize) -> String {
    tf("共 {n} 个任务", &[("n", &count.to_string())])
}
pub fn active_tasks(count: usize) -> String {
    tf("进行中 {n}", &[("n", &count.to_string())])
}
pub fn total_speed(speed: &str) -> String {
    tf("总速度 {speed}", &[("speed", speed)])
}
pub fn speed_limit(label: &str) -> String {
    tf("限速：{label}", &[("label", label)])
}
pub fn archive_items(count: usize) -> String {
    tf("{n} 项", &[("n", &count.to_string())])
}
pub fn items(count: usize) -> String {
    tf("{n} 个项目", &[("n", &count.to_string())])
}

pub fn hidden_items(count: usize) -> String {
    tf(
        "另有 {n} 个隐藏项 (Ctrl+H 显示)",
        &[("n", &count.to_string())],
    )
}

pub fn selected_items(count: usize) -> String {
    tf("已选择 {n} 个", &[("n", &count.to_string())])
}
pub fn modified_at(time: &str) -> String {
    tf("修改于 {time}", &[("time", time)])
}
pub fn created_at(time: &str) -> String {
    tf("创建于 {time}", &[("time", time)])
}

pub fn today_time(hour: u8, minute: u8) -> String {
    tf("今天 {time}", &[("time", &format!("{hour}:{minute:02}"))])
}
pub fn yesterday_time(hour: u8, minute: u8) -> String {
    tf("昨天 {time}", &[("time", &format!("{hour}:{minute:02}"))])
}
pub fn month_day(month: u8, day: u8) -> String {
    tf(
        "{month}月{day}日",
        &[("month", &month.to_string()), ("day", &day.to_string())],
    )
}

pub fn searching() -> &'static str {
    t("正在搜索…")
}
pub fn no_results() -> &'static str {
    t("没有找到匹配项")
}
pub fn found_results(count: usize) -> String {
    tf("找到 {n} 项", &[("n", &count.to_string())])
}
pub fn cleaning() -> &'static str {
    t("正在清理…")
}

pub fn clean_selected(categories: usize, size: &str) -> String {
    tf(
        "清理所选（{categories} 类 / {size}）",
        &[("categories", &categories.to_string()), ("size", size)],
    )
}
pub fn scan_summary(categories: usize, files: usize, size: &str) -> String {
    tf(
        "发现 {categories} 类可清理项，共 {files} 个文件，{size}",
        &[
            ("categories", &categories.to_string()),
            ("files", &files.to_string()),
            ("size", size),
        ],
    )
}
pub fn category_counts(files: usize, targets: usize) -> String {
    tf(
        "{files} 个文件 · {targets} 项",
        &[
            ("files", &files.to_string()),
            ("targets", &targets.to_string()),
        ],
    )
}
pub fn more_targets(shown: usize, total: usize) -> String {
    tf(
        "仅显示前 {shown} 项，共 {total} 项目标；清理时会处理全部",
        &[("shown", &shown.to_string()), ("total", &total.to_string())],
    )
}
pub fn confirm_clean(categories: usize, size: &str) -> String {
    tf(
        "将永久删除所选 {categories} 类目标（约 {size}），删除后无法恢复，确认继续？",
        &[("categories", &categories.to_string()), ("size", size)],
    )
}

pub fn memory_percent(value: f32) -> String {
    tf("内存 {value}%", &[("value", &format!("{value:.0}"))])
}

pub fn cursor_label(line: usize, col: usize) -> String {
    tf(
        "行 {line}，列 {col}",
        &[("line", &line.to_string()), ("col", &col.to_string())],
    )
}

pub fn line_count(count: usize) -> String {
    tf("共 {n} 行", &[("n", &count.to_string())])
}
pub fn char_count(count: usize) -> String {
    tf("{n} 字符", &[("n", &count.to_string())])
}
pub fn word_count(count: usize) -> String {
    tf("{n} 词", &[("n", &count.to_string())])
}
pub fn top_line(line: usize) -> String {
    tf("第 {n} 行", &[("n", &line.to_string())])
}
pub fn size_label(size: &str) -> String {
    tf("体积 {size}", &[("size", size)])
}

pub fn index_progress(percent: i32, lines: usize) -> String {
    tf(
        "索引中 {percent}% · 已索引 {lines} 行",
        &[
            ("percent", &percent.to_string()),
            ("lines", &lines.to_string()),
        ],
    )
}

pub fn undo_action(verb: &str) -> String {
    tf("撤销「{verb}」", &[("verb", verb)])
}
pub fn redo_action(verb: &str) -> String {
    tf("重做「{verb}」", &[("verb", verb)])
}
pub fn copy_selected(count: usize) -> String {
    tf("复制所选 {n} 项", &[("n", &count.to_string())])
}
pub fn cut_selected(count: usize) -> String {
    tf("剪切所选 {n} 项", &[("n", &count.to_string())])
}
pub fn feature_disabled(name: &str) -> String {
    tf("「{name}」功能已关闭", &[("name", name)])
}

pub fn confirm_delete(name: &str, permanent: bool) -> String {
    let key = if permanent {
        "确定永久删除「{name}」？此操作不可恢复"
    } else {
        "确定将「{name}」移入回收站？"
    };
    tf(key, &[("name", name)])
}

pub fn confirm_delete_many(count: usize, permanent: bool) -> String {
    let n = count.to_string();
    let key = if permanent {
        "确定永久删除所选的 {n} 项？此操作不可恢复"
    } else {
        "确定将所选的 {n} 项移入回收站？"
    };
    tf(key, &[("n", &n)])
}

/// 剪贴板历史条数文案。
pub fn clipboard_total(n: usize) -> String {
    tf("共 {n} 条记录", &[("n", &n.to_string())])
}

/// 剪贴板下载弹窗：已选文件数量与总大小。
pub fn prompt_selected_summary(selected: usize, total: usize, size: &str) -> String {
    tf(
        "已选 {selected}/{total} · {size}",
        &[
            ("selected", &selected.to_string()),
            ("total", &total.to_string()),
            ("size", size),
        ],
    )
}

/// 剪贴板下载弹窗：多文件列表超长提示。
pub fn prompt_file_limit(total: usize, shown: usize) -> String {
    tf(
        "共 {total} 个文件，仅显示前 {shown} 个",
        &[("total", &total.to_string()), ("shown", &shown.to_string())],
    )
}

/// 剪贴板搜索命中统计文案。
pub fn clipboard_matched(shown: usize, total: usize) -> String {
    tf(
        "匹配 {shown}/{total} 条",
        &[("shown", &shown.to_string()), ("total", &total.to_string())],
    )
}

fn en_map() -> &'static HashMap<&'static str, &'static str> {
    static MAP: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    MAP.get_or_init(|| EN_ENTRIES.iter().copied().collect())
}

fn traditional_static(key: &'static str) -> &'static str {
    if let Some((_, text)) = TW_OVERRIDES.iter().find(|(zh, _)| *zh == key) {
        return text;
    }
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

// 系统逐字转换无法覆盖的繁体模板（与旧版硬编码文案逐字一致）。
static TW_OVERRIDES: &[(&str, &str)] = &[
    ("保存到 {path}", "儲存到 {path}"),
    ("剩余 {eta}", "剩餘 {eta}"),
    ("修改于 {time}", "修改於 {time}"),
    ("创建于 {time}", "建立於 {time}"),
    ("正在搜索…", "正在搜尋…"),
    ("没有找到匹配项", "找不到符合項目"),
    (
        "发现 {categories} 类可清理项，共 {files} 个文件，{size}",
        "發現 {categories} 類可清理項，共 {files} 個檔案，{size}",
    ),
    (
        "{files} 个文件 · {targets} 项",
        "{files} 個檔案 · {targets} 項",
    ),
    (
        "将永久删除所选 {categories} 类目标（约 {size}），删除后无法恢复，确认继续？",
        "將永久刪除所選 {categories} 類目標（約 {size}），刪除後無法復原，確認繼續？",
    ),
    ("内存 {value}%", "記憶體 {value}%"),
    ("行 {line}，列 {col}", "第 {line} 行，第 {col} 欄"),
    ("{n} 字符", "{n} 字元"),
    (
        "索引中 {percent}% · 已索引 {lines} 行",
        "建立索引中 {percent}% · 已索引 {lines} 行",
    ),
    ("撤销「{verb}」", "復原「{verb}」"),
    ("复制所选 {n} 项", "複製所選 {n} 項"),
    ("剪切所选 {n} 项", "剪下所選 {n} 項"),
    (
        "确定永久删除「{name}」？此操作不可恢复",
        "確定永久刪除「{name}」？此操作無法復原",
    ),
    (
        "确定将「{name}」移入回收站？",
        "確定將「{name}」移入資源回收筒？",
    ),
    (
        "确定永久删除所选的 {n} 项？此操作不可恢复",
        "確定永久刪除所選的 {n} 項？此操作無法復原",
    ),
    (
        "确定将所选的 {n} 项移入回收站？",
        "確定將所選的 {n} 項移入資源回收筒？",
    ),
];

static EN_ENTRIES: &[(&str, &str)] = &[
    // 外壳 / 设置导航
    ("设置", "Settings"),
    ("功能开关", "Features"),
    ("文件关联", "File associations"),
    ("AI 对话", "AI Chat"),
    ("功能插件市场", "Plugins"),
    ("关于", "About"),
    ("语言", "Language"),
    ("跟随系统", "Follow system"),
    (
        "根据系统显示语言自动切换简体中文、繁体中文或英文。",
        "Automatically switch between Simplified Chinese, Traditional Chinese and English based on the system display language.",
    ),
    ("语言与地区", "Language & region"),
    ("界面语言", "Interface language"),
    (
        "选择后立即应用到所有窗口。",
        "Applied to all windows immediately.",
    ),
    ("文件管理", "File manager"),
    ("图像查看", "Image viewer"),
    ("文本编辑器", "Text editor"),
    ("压缩包", "Archive"),
    ("媒体播放", "Media player"),
    ("下载", "Downloads"),
    ("未打开压缩包", "No archive open"),
    ("正在读取 PDF…", "Reading PDF…"),
    ("未打开 Office 文件", "No Office file open"),
    ("尚未打开 Office 文件", "No Office file opened yet"),
    ("解压此文件…", "Extract this file…"),
    ("解压此文件夹…", "Extract this folder…"),
    ("不限速", "Unlimited"),
    (
        "双击在文件管理中定位",
        "double-click to reveal in File manager",
    ),
    ("显示主窗口", "Show main window"),
    ("退出 omall", "Exit omall"),
    ("暂停", "Pause"),
    ("开始", "Start"),
    ("移除", "Remove"),
    ("删文件", "Delete files"),
    ("全选", "Select all"),
    ("全不选", "Select none"),
    ("开始下载", "Start download"),
    ("选择文件", "Select files"),
    ("下载管理", "Downloads"),
    (
        "粘贴 http(s) 链接 / m3u8 视频链接 / magnet 磁力链接，或选择 .torrent 种子",
        "Paste an HTTP(S), m3u8 or magnet link, or choose a .torrent file",
    ),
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
    ("应用", "Apply"),
    ("应用到", "Applies to"),
    (
        "每个功能（包括文件历史栏）均可独立开启或关闭；点击各功能的「设置」进入详情页配置布局与样式。",
        "Each feature can be enabled or disabled independently. Open a feature’s settings to configure its layout and style.",
    ),
    (
        "关闭某项功能后，打开对应类型文件时会提示前往此处重新开启。",
        "When a feature is off, opening a matching file will prompt you to re-enable it here.",
    ),
    (
        "选择「每次询问」时，点击关闭按钮会弹出提示，可勾选「下次不再提醒」记住本次选择；选择「最小化到任务栏」后窗口隐藏到任务栏通知区域，点击托盘图标可恢复。",
        "With “Ask every time”, closing the window shows a prompt where you can remember your choice. With “Minimize to tray”, the window hides to the notification area; click the tray icon to restore it.",
    ),
    (
        "关闭窗口并结束 omall 进程",
        "Close the window and exit omall",
    ),
    (
        "隐藏到任务栏通知区域，点击托盘图标可恢复",
        "Hide to the notification area; click the tray icon to restore",
    ),
    (
        "点击关闭按钮时希望如何处理？可在 设置 → 功能开关 → 窗口行为 中修改。",
        "What should happen when you close the window? You can change this in Settings → Features → Window behavior.",
    ),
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
    ("浏览器", "Browser"),
    ("小程序", "Mini Apps"),
    ("刷新列表", "Refresh list"),
    ("小程序加载失败", "Failed to load mini app"),
    ("正在启动小程序…", "Starting mini app…"),
    ("退出小程序", "Exit mini app"),
    ("本地", "Local"),
    ("内置", "Built-in"),
    (
        "静态 HTML + JS 小程序，复用内置浏览器 WebView 运行",
        "Static HTML + JS mini apps running in the built-in browser WebView",
    ),
    ("扩展方式", "Add your own"),
    (
        "在 %APPDATA%\\omall\\miniapps\\<名称>\\ 放置 index.html（可选 manifest.json）",
        "Place index.html (optional manifest.json) in %APPDATA%\\omall\\miniapps\\<name>\\",
    ),
    ("新标签页", "New Tab"),
    ("输入网址或搜索内容", "Enter URL or search"),
    ("正在启动浏览器…", "Starting browser…"),
    ("浏览器初始化失败", "Failed to start browser"),
    ("收藏与历史", "Bookmarks & History"),
    ("收藏", "Bookmarks"),
    ("历史记录", "History"),
    ("暂无收藏", "No bookmarks yet"),
    ("暂无历史记录", "No history yet"),
    ("主页", "Home"),
    (
        "打开新标签页时自动进入主页；未设置时打开默认起始页",
        "New tabs open the homepage automatically; falls back to the default start page when unset",
    ),
    ("尚未设置主页", "No homepage set"),
    ("打开主页", "Open homepage"),
    ("设当前页为主页", "Set current page as homepage"),
    ("清除主页", "Clear homepage"),
    ("清空历史", "Clear history"),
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
    ("阅读", "Reading"),
    ("编辑", "Editing"),
    ("分栏", "Split"),
    ("显示", "Show"),
    ("隐藏", "Hide"),
    ("预览字号", "Preview font size"),
    ("小", "Small"),
    ("标准", "Standard"),
    ("大", "Large"),
    ("特大", "Extra large"),
    ("默认解码方式", "Default decoding"),
    ("硬件解码优先", "Prefer hardware decoding"),
    ("软件解码", "Software decoding"),
    ("音频解码", "Audio decoding"),
    ("软件解码（回退）", "Software decoding (fallback)"),
    ("硬件解码", "Hardware decoding"),
    ("默认音量", "Default volume"),
    ("libmpv 路径", "libmpv path"),
    (
        "留空自动查找（同目录 / OMALL_MPV_DLL）",
        "Leave empty to auto-detect (app folder / OMALL_MPV_DLL)",
    ),
    ("选择 DLL", "Choose DLL"),
    ("保存路径", "Save path"),
    ("libmpv 路径已保存", "libmpv path saved"),
    (
        "已清除 libmpv 路径，将使用自动查找",
        "libmpv path cleared; auto-detection will be used",
    ),
    (
        "可指定 libmpv-2.dll 文件或其所在目录；留空时依次查找 OMALL_MPV_DLL、程序同目录与 mpv 子目录。修改后对后续加载生效。",
        "Point to libmpv-2.dll or its folder. When empty, lookup checks OMALL_MPV_DLL, the app folder and the mpv subfolder. Changes apply to future loads.",
    ),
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
    (
        "下载代理（HTTP / HLS；留空使用系统代理）",
        "Download proxy (HTTP / HLS; empty uses the system proxy)",
    ),
    (
        "附加请求头 / Cookie（每行一个 Key: Value）",
        "Extra headers / cookies (one Key: Value per line)",
    ),
    ("保存网络设置", "Save network settings"),
    ("保存样式", "Save style"),
    ("保存样式注入", "Save style override"),
    ("样式注入", "Style override"),
    ("自定义样式注入", "Custom style override"),
    ("保存配置", "Save settings"),
    ("打开默认模式", "Default open mode"),
    ("右侧内嵌预览", "Inline preview on the right"),
    // 功能描述
    (
        "已打开文件的历史记录；数据保存在程序同级目录 history.json，可放在上 / 下 / 左 / 右四个方位，支持停靠或悬浮",
        "History of opened files, stored in history.json beside the program. Dock it on any side or show it as a floating panel.",
    ),
    (
        "图片 / PDF 页面查看、同级目录缩略图、拖拽打开与壁纸；白天主题自动跟随浅色样式",
        "Image and PDF viewing with sibling thumbnails, drag-to-open and wallpaper support. Light themes automatically use light content styling.",
    ),
    (
        "纯文本编辑 + 实时统计；达到阈值自动进入只读大文件极速模式（内存映射 + 稀疏行索引）",
        "Text editing with live statistics. Large files switch to a fast read-only mode using memory mapping and a sparse line index.",
    ),
    (
        "大纲 + 阅读 / 编辑切换 + 衬线预览",
        "Outline, reading/editing modes and a serif preview.",
    ),
    (
        "DOCX / XLSX / PPTX 内嵌预览；菜单栏「编辑」调用系统「打开方式」选择本机 Office 编辑软件（DOC / XLS / PPT 交给系统 Office）",
        "Inline DOCX / XLSX / PPTX preview. The Edit command opens the system “Open with” picker for local Office software.",
    ),
    (
        "按目录层级查看 / 解压 / 新建压缩包（zip / 7z / rar / tar / tar.gz / tar.xz / tar.zst / tar.bz2 / lz4 / iso / cab / deb / rpm / cpio 等），限额配置位于 %APPDATA%\\omall\\archive_limits.json",
        "Browse, extract and create archives by folder hierarchy, including zip / 7z / rar / tar and common compressed formats; limits are configurable in %APPDATA%\\omall\\archive_limits.json.",
    ),
    (
        "基于 mpv / libmpv 的音视频播放；可在播放栏临时切换解码方式，此处设置新打开媒体时的默认解码方式",
        "Audio and video playback powered by mpv / libmpv. You can switch decoding from the playback bar; this sets the default for newly opened media.",
    ),
    (
        "HTTP 多连接分片、磁力 / 种子（BT）与 m3u8 视频下载：断点续传、限速、暂停 / 继续 / 停止与文件删除；支持代理、Cookie 与自定义请求头",
        "HTTP multi-connection downloads, magnet/torrent and m3u8 video downloads with resume, speed limits, pause/resume/stop and file deletion. Supports proxies, cookies and custom headers.",
    ),
    (
        "OpenAI 兼容 / Anthropic / Gemini 流式对话；服务地址、模型与 API Key 在左侧「AI 对话」页配置",
        "Streaming chat with OpenAI-compatible, Anthropic and Gemini APIs. Configure the endpoint, model and API key on the AI Chat page.",
    ),
    (
        "无需管理员权限的用户级系统清理：临时文件、浏览器 / AI 工具 / 社交软件缓存、GPU 着色器缓存与崩溃转储",
        "User-level cleanup without administrator rights: temporary files, browser/app/social caches, GPU shader caches and crash dumps.",
    ),
    (
        "Obsidian 风格 Markdown 记事本：层级目录树、新建 / 删除 / 重命名与实时保存",
        "Obsidian-style Markdown notes with a hierarchy tree, create/delete/rename and live saving.",
    ),
    (
        "在任务栏通知区域左侧显示 CPU / 内存 / 网络实时读数（无需管理员权限）；关闭后停止后台采样并移除监控窗口，右键监控区域可关闭",
        "Show live CPU, memory and network readings next to the notification area without administrator rights. Turning it off stops sampling and removes the monitor; right-click the monitor to close it.",
    ),
    // 更多功能 / 文件历史 / 文件管理
    ("更多功能", "More"),
    (
        "后续更多功能将陆续加入",
        "More features will be added over time",
    ),
    ("还没有打开记录", "No history yet"),
    ("打开文件后会出现在这里", "Opened files will appear here"),
    ("清空", "Clear"),
    (
        "可在 设置 → 功能开关 中重新开启该功能",
        "You can re-enable this feature in Settings → Features",
    ),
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
    (
        "右键文件或文件夹可加入收藏夹",
        "Right-click a file or folder to add it to favorites",
    ),
    (
        "暂无收藏，右键文件或文件夹可加入",
        "No favorites yet. Right-click a file or folder to add one.",
    ),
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
    (
        "请先在 设置 → AI 对话 中配置服务地址与模型",
        "Configure the endpoint and model in Settings → AI Chat first",
    ),
    ("已停止生成", "Generation stopped"),
    ("模型没有返回内容", "The model returned no content"),
    (
        "AI 请求线程意外退出",
        "The AI request worker exited unexpectedly",
    ),
    ("正在生成", "Generating"),
    ("展开", "Expand"),
    ("收起", "Collapse"),
    ("执行中", "Running"),
    ("成功", "Success"),
    ("失败", "Failed"),
    ("复制", "Copy"),
    ("复制路径", "Copy path"),
    ("复制表格", "Copy table"),
    ("复制结果", "Copy result"),
    ("重新生成", "Regenerate"),
    ("停靠右侧", "Dock right"),
    ("回到主窗体", "Return to main window"),
    ("AI 对话已停靠在右侧", "AI Chat is docked on the right"),
    (
        "对话在独立窗口中继续运行，并会随主窗体移动与缩放；可随时收回主窗体。",
        "The conversation keeps running in a separate window that follows the main window; bring it back at any time.",
    ),
    ("激活独立窗口", "Focus docked window"),
    ("整理桌面", "Tidy desktop"),
    ("查看当前页面", "Current page"),
    ("总结文件夹", "Summarize folder"),
    (
        "帮我整理桌面上的文件，先看看桌面上有哪些内容",
        "Help me tidy the desktop; first show me what is on it",
    ),
    (
        "现在 omall 打开了哪些标签和功能？",
        "Which tabs and features are open in omall right now?",
    ),
    (
        "帮我查看当前文件夹的文件并做简要总结",
        "Show the files in the current folder and give a brief summary",
    ),
    ("已请求工具", "Requested tools"),
    ("需要授权", "Permission required"),
    (
        "破坏性操作每次都需要手动确认",
        "Destructive operations require manual confirmation every time",
    ),
    (
        "写入操作每次都需要手动确认",
        "Write operations require manual confirmation every time",
    ),
    (
        "外部操作每次都需要手动确认",
        "External operations require manual confirmation every time",
    ),
    ("允许一次", "Allow once"),
    ("本会话允许", "Allow for session"),
    ("始终允许", "Always allow"),
    ("生成中", "Generating"),
    ("未配置模型", "No model configured"),
    ("就绪", "Ready"),
    ("未配置", "Not configured"),
    ("复制到此处", "Copy here"),
    ("移动到此处", "Move here"),
    ("正在加载…", "Loading…"),
    ("未发现网络位置", "No network locations found"),
    (
        "映射驱动器或 Windows 网络位置会显示在这里",
        "Mapped drives and Windows network locations appear here",
    ),
    (
        "松开鼠标，将文件复制到当前文件夹",
        "Release to copy files into this folder",
    ),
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
    (
        "该文件类型暂无内嵌预览，按 Enter 或双击打开",
        "No inline preview for this file type. Press Enter or double-click to open it.",
    ),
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
    (
        "行号 / +100 / -100 / 50% / $",
        "Line number / +100 / -100 / 50% / $",
    ),
    ("重命名为", "Rename to"),
    ("名称", "Name"),
    ("路径", "Path"),
    ("保存到", "Save to"),
    ("添加", "Add"),
    ("刷新", "Refresh"),
    ("停止", "Stop"),
    ("开始扫描", "Scan"),
    ("正在扫描…", "Scanning…"),
    ("重新扫描", "Scan again"),
    ("尚未扫描", "Not scanned yet"),
    (
        "正在扫描当前用户可写的缓存与临时目录…",
        "Scanning user-writable caches and temporary folders…",
    ),
    ("安全", "Safe"),
    ("需谨慎", "Use caution"),
    ("较高风险", "Higher risk"),
    ("确认清理", "Confirm cleanup"),
    (
        "点击「开始扫描」检查可清理缓存",
        "Click Scan to check for cleanable caches",
    ),
    (
        "未在当前用户目录找到该分类的缓存",
        "No cache found for this category in your user folder",
    ),
    (
        "仅扫描当前用户可写目录（无需管理员权限），清理前会二次确认",
        "Scans only user-writable folders (no administrator rights) and asks for confirmation before cleaning.",
    ),
    (
        "覆盖用户临时文件、浏览器缓存、AI 工具缓存、社交软件缓存、GPU 着色器缓存与崩溃转储；不会触碰聊天记录、登录状态与个人文件。",
        "Covers temporary files, browser/app/social caches, GPU shader caches and crash dumps. Chat history, sign-in state and personal files are left untouched.",
    ),
    ("正在读取压缩包…", "Reading archive…"),
    ("无法打开压缩包", "Couldn’t open archive"),
    ("打开或新建压缩包", "Open or create an archive"),
    ("打开压缩包", "Open archive"),
    (
        "支持 zip / 7z / rar / tar / tar.gz / tar.xz / tar.zst / tar.bz2 / gz / xz / zst / bz2",
        "Supports zip / 7z / rar / tar / tar.gz / tar.xz / tar.zst / tar.bz2 / gz / xz / zst / bz2",
    ),
    ("正在加载图片…", "Loading image…"),
    ("松开鼠标打开图片", "Release to open image"),
    (
        "此文件夹没有图片或视频",
        "No images or videos in this folder",
    ),
    (
        "支持 png / jpg / jpeg / jfif / gif / webp / bmp / pdf",
        "Supports png / jpg / jpeg / jfif / gif / webp / bmp / pdf",
    ),
    ("正在生成…", "Generating…"),
    ("有什么可以帮你？", "How can I help?"),
    ("配置 AI 服务", "Configure AI service"),
    (
        "输入消息，Enter 发送，Shift+Enter 换行",
        "Type a message. Enter to send, Shift+Enter for newline",
    ),
    (
        "Enter 发送 · Shift+Enter 换行",
        "Enter to send · Shift+Enter for newline",
    ),
    (
        "支持 OpenAI 兼容 / Anthropic / Gemini，回复实时流式呈现",
        "Supports OpenAI-compatible, Anthropic and Gemini APIs with live streaming replies",
    ),
    (
        "还没有配置服务。设置地址、模型与 API Key 后即可开始。",
        "No service configured yet. Set the endpoint, model and API key to get started.",
    ),
    (
        "支持 MP4 / MKV / MOV / AVI / WebM 与 MP3 / FLAC / WAV / AAC 等常见格式",
        "Supports MP4 / MKV / MOV / AVI / WebM and MP3 / FLAC / WAV / AAC and other common formats",
    ),
    ("打开音视频文件", "Open audio or video file"),
    ("打开媒体", "Open media"),
    ("无法播放媒体", "Couldn’t play media"),
    (
        "左侧目录树可新建笔记、文件夹、重命名与删除",
        "Create notes and folders, rename and delete from the tree on the left",
    ),
    (
        "还没有笔记，点击「新建笔记」开始",
        "No notes yet. Click New note to get started",
    ),
    (
        "选择或新建一篇 Markdown 笔记",
        "Select or create a Markdown note",
    ),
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
    (
        "系统照片等受保护的默认应用需由你在系统设置中确认，程序无法静默替换",
        "Protected defaults such as Photos must be confirmed in system settings; apps cannot replace them silently.",
    ),
    (
        "输入扩展名（如 webp），添加后立即设为默认；点击 × 移除并恢复原关联",
        "Enter an extension (for example webp). New entries become the default immediately; click × to remove and restore the previous association.",
    ),
    (
        "支持 DOCX / XLSX / PPTX 内嵌预览（含图片）；DOC / XLS / PPT 可点击工具栏「编辑」用系统 Office 打开",
        "Inline DOCX / XLSX / PPTX preview including images. DOC / XLS / PPT files can be opened in system Office via Edit.",
    ),
    ("打开 Office 文件", "Open Office file"),
    ("旧版 Office 格式", "Legacy Office format"),
    (
        "无法预览该 Office 文件",
        "Couldn’t preview this Office file",
    ),
    (
        "对话入口：标题栏菜单 → AI 对话。API Key 不会写入 settings.json，单独加密保存在 %APPDATA%\\omall\\ai_key.dat。",
        "Open AI Chat from the title-bar menu. The API key is never written to settings.json; it is encrypted separately in %APPDATA%\\omall\\ai_key.dat.",
    ),
    (
        "配置服务地址、模型与 API Key；支持 OpenAI 兼容、Anthropic 与 Gemini 三种主流格式。",
        "Configure the endpoint, model and API key. Supports OpenAI-compatible, Anthropic and Gemini formats.",
    ),
    ("服务地址", "Endpoint"),
    ("模型", "Model"),
    (
        "仅保存在本机，使用 Windows DPAPI 加密；本地 Ollama 可留空",
        "Stored locally and encrypted with Windows DPAPI. Leave empty for local Ollama.",
    ),
    (
        "OpenAI 兼容填到 /v1；Anthropic 填域名；Gemini 填到 /v1beta",
        "For OpenAI-compatible APIs use /v1; for Anthropic use the host name; for Gemini use /v1beta.",
    ),
    (
        "例如 gpt-4o-mini / deepseek-chat / claude-3-5-sonnet-latest / gemini-2.0-flash",
        "For example gpt-4o-mini / deepseek-chat / claude-3-5-sonnet-latest / gemini-2.0-flash",
    ),
    ("主题设置", "Theme settings"),
    (
        "内置主流主题预设与全局自定义样式注入，切换后立即生效并同步到所有窗口。",
        "Built-in theme presets plus a global custom style override. Changes apply immediately to all windows.",
    ),
    ("样式设置", "Style settings"),
    ("全局默认样式", "Global defaults"),
    ("文本编辑器独立样式", "Text editor overrides"),
    ("默认字体", "Default font"),
    (
        "默认字体可选择系统字体、输入字体名或选择本地字体文件（ttf / otf / ttc）；默认字体大小改变后界面图标同步缩放。",
        "Choose a system font, type a font name or pick a local font file (ttf / otf / ttc). Interface icons scale with the default font size.",
    ),
    (
        "仅作用于文本编辑器（含大文件视图与 Markdown 编辑区）；配置为空则跟随全局默认设置。",
        "Applies only to the text editor, including large-file view and Markdown editing. Empty values follow the global defaults.",
    ),
    ("默认字体大小", "Default font size"),
    ("字体文件", "Font file"),
    ("行间距", "Line height"),
    ("字间距", "Letter spacing"),
    ("文本字体大小", "Text font size"),
    ("选择字体文件", "Choose font file"),
    ("选择系统字体", "Choose system font"),
    ("选择系统字体（全局默认）", "Choose system font (global)"),
    (
        "选择系统字体（文本编辑器）",
        "Choose system font (text editor)",
    ),
    ("保存样式设置", "Save style settings"),
    ("恢复默认设置", "Reset to defaults"),
    (
        "图标大小会随默认字体大小同步缩放",
        "Icon size scales with the default font size",
    ),
    ("已启用", "Enabled"),
    ("规划中", "Planned"),
    ("哈希校验", "Hash check"),
    ("图片格式转换", "Image format conversion"),
    (
        "本地计算 SHA-256 / SHA-512",
        "Compute SHA-256 / SHA-512 locally",
    ),
    (
        "PNG / JPEG / WebP 互转，本地完成",
        "Convert PNG / JPEG / WebP locally",
    ),
    (
        "所有工具以声明式插件接入：功能注册、文件类型与界面风格均由 manifest 声明。",
        "All tools are declarative plugins: features, file types and UI styles are declared in manifests.",
    ),
    (
        "Rust + GPUI 原生绘制，不使用 WebView2",
        "Native rendering with Rust + GPUI; no WebView2",
    ),
    (
        "主程序单文件绿色运行（媒体播放可用 OMALL_MPV_DLL 指定 libmpv-2.dll）",
        "Portable single executable (OMALL_MPV_DLL can point to libmpv-2.dll for media playback)",
    ),
    (
        "作者 @fangyihang · 全程使用 deepseek-flash 制作",
        "By @fangyihang · built with deepseek-flash",
    ),
    (
        "插件以 manifest 声明命令、文件绑定、界面配置与风格 token",
        "Plugins declare commands, file bindings, UI config and style tokens in manifests",
    ),
    (
        "本地优先：文件默认留在本机",
        "Local-first: files stay on your machine by default",
    ),
    (
        "视觉基准参考 Argus / Arke 的开源实现思路",
        "Visual direction inspired by Argus / Arke open-source implementations",
    ),
    // 输入占位与提示
    ("0（跟随默认，单位 px）", "0 (follows default, px)"),
    ("1.65（跟随默认）", "1.65 (follows default)"),
    (
        "http://127.0.0.1:7890（留空使用系统代理）",
        "http://127.0.0.1:7890 (empty uses the system proxy)",
    ),
    (
        "sk-...（留空表示不需要 Key）",
        "sk-... (leave empty if no key is required)",
    ),
    (
        "每行一个，如 Cookie: a=b\nReferer: https://example.com",
        "One per line, e.g. Cookie: a=b\nReferer: https://example.com",
    ),
    (
        "留空使用默认字体（Segoe UI Variable Text）",
        "Leave empty for the default font (Segoe UI Variable Text)",
    ),
    ("跟随全局默认", "Follow global default"),
    ("跟随全局默认字体", "Follow global default font"),
    ("输入扩展名，如 rar", "Enter an extension, e.g. rar"),
    ("输入路径后回车", "Enter a path and press Enter"),
    ("搜索 (Ctrl+F)", "Search (Ctrl+F)"),
    ("新名称", "New name"),
    ("密码", "Password"),
    ("密码错误，请重试", "Incorrect password. Try again."),
    ("输入压缩包密码", "Enter archive password"),
    (
        "该压缩包已加密，请输入密码：",
        "This archive is encrypted. Enter the password:",
    ),
    (
        "该条目已加密，请输入密码后预览：",
        "This item is encrypted. Enter the password to preview it:",
    ),
    ("输入解压密码", "Enter extraction password"),
    ("创建压缩包", "Create archive"),
    (
        "设置压缩密码（留空则不加密）：ZIP 使用 AES-256，RAR 使用 RAR5 AES-256",
        "Set an archive password (leave empty for none). ZIP uses AES-256; RAR uses RAR5 AES-256.",
    ),
    (
        "该压缩包已加密，请输入解压密码：",
        "This archive is encrypted. Enter the extraction password:",
    ),
    ("上一级", "Up one level"),
    ("子文件夹", "Subfolders"),
    ("当前文件夹", "Current folder"),
    (
        "支持 HTTP/HTTPS 链接、m3u8 视频链接、magnet 磁力链接与 .torrent 种子文件",
        "Supports HTTP/HTTPS, m3u8 video, magnet links and .torrent files",
    ),
    (
        "支持 type: ext: size: dm: file: folder: content:  * ?  folder\\name",
        "Supports type: ext: size: dm: file: folder: content:  * ?  folder\\name",
    ),
    (
        "点击切换；未勾选的功能不显示文件历史栏。文件管理、记事本、AI 对话与系统清理等工具页不参与。",
        "Click to toggle. Unchecked features will not show file history. File manager, Notes, AI Chat and System cleanup do not participate.",
    ),
    (
        "关联写入当前用户注册表（HKCU\\Software\\Classes + Windows 默认应用能力注册 + 通知资源管理器刷新）；未被系统应用占用的格式会直接生效，系统照片等受保护的默认应用需在系统「默认应用」中确认，或在双击弹窗中选择 omall 并勾选「始终使用此应用」。",
        "Associations are written to the current-user registry and Windows default-app capabilities. Unclaimed formats take effect immediately. Protected defaults such as Photos must be confirmed in Default Apps, or chosen with “Always use this app” from the open-with prompt.",
    ),
    // 主题说明
    (
        "暖纸面浅色样式，文本与 Markdown 保持纸面色彩。",
        "Warm paper light theme that keeps a paper-like tone for text and Markdown.",
    ),
    (
        "Argus 风格深色样式，整体低对比护眼。",
        "Argus-inspired dark theme with low-contrast, eye-friendly tones.",
    ),
    (
        "Atom One Dark 经典配色，蓝色强调。",
        "Classic Atom One Dark palette with blue accents.",
    ),
    (
        "高对比深色搭配紫色强调。",
        "High-contrast dark theme with purple accents.",
    ),
    (
        "北欧冷色调，柔和蓝灰配色。",
        "Nordic cool tones with soft blue-grey colors.",
    ),
    (
        "东京夜，深蓝底色与亮蓝强调。",
        "Tokyo Night palette with deep blue backgrounds and bright blue accents.",
    ),
    (
        "经典 Monokai 深色，绿色强调。",
        "Classic Monokai dark theme with green accents.",
    ),
    (
        "GitHub 浅色界面，清爽白底蓝强调。",
        "Clean GitHub light theme with white surfaces and blue accents.",
    ),
    (
        "Solarized 浅色，柔和米黄底色。",
        "Soft Solarized light theme with warm beige backgrounds.",
    ),
    ("白天 · 暖纸", "Light · Warm paper"),
    ("暗黑 · Argus", "Dark · Argus"),
    ("滚轮：缩放图片", "Wheel: zoom image"),
    ("滚轮：上一张 / 下一张", "Wheel: previous / next"),
    // AI 服务提示
    ("OpenAI 兼容", "OpenAI-compatible"),
    (
        "兼容 OpenAI / DeepSeek / Qwen / Moonshot / OpenRouter / Ollama：地址以 /v1 结尾",
        "OpenAI / DeepSeek / Qwen / Moonshot / OpenRouter / Ollama compatible; the endpoint should end with /v1",
    ),
    (
        "Claude 原生 Messages API：地址填 https://api.anthropic.com",
        "Native Claude Messages API; use https://api.anthropic.com",
    ),
    (
        "Google Gemini 原生 API：地址填 .../v1beta",
        "Native Google Gemini API; use the .../v1beta endpoint",
    ),
    ("用户临时文件", "User temporary files"),
    ("崩溃转储与诊断", "Crash dumps & diagnostics"),
    ("GPU 着色器缓存", "GPU shader cache"),
    ("浏览器缓存", "Browser cache"),
    ("AI 工具缓存", "AI tool cache"),
    ("社交软件缓存", "Social app cache"),
    (
        "当前用户的 TEMP / TMP 临时目录内容；被占用的文件会自动跳过。",
        "Contents of the current user’s TEMP / TMP folders. Files in use are skipped automatically.",
    ),
    (
        "用户级崩溃转储（CrashDumps）等诊断文件，不影响应用数据。",
        "User-level crash dumps and other diagnostic files. Application data is not affected.",
    ),
    (
        "DirectX / NVIDIA / AMD 着色器编译缓存，删除后首次运行应用时会自动重新生成。",
        "DirectX / NVIDIA / AMD shader compilation caches. They are regenerated automatically the next time an app runs.",
    ),
    (
        "Chrome / Edge / Firefox / Brave / Opera / QQ浏览器 / 360浏览器 的网页与代码缓存（不含 Cookie、密码、书签与登录状态）。",
        "Web and code caches from Chrome / Edge / Firefox / Brave / Opera / QQ Browser / 360 Browser. Cookies, passwords, bookmarks and sign-in state are not touched.",
    ),
    (
        "Claude Code / Codex / Cursor / Trae / Windsurf / Continue / CodeBuddy / Gemini CLI / Doubao 等客户端缓存（仅匹配 Cache、日志、崩溃报告等明确缓存目录）。",
        "Caches for Claude Code / Codex / Cursor / Trae / Windsurf / Continue / CodeBuddy / Gemini CLI / Doubao and similar clients, limited to explicit cache, log and crash-report folders.",
    ),
    (
        "微信 / QQ / 钉钉 / 飞书 等聊天软件的临时缓存与日志（仅匹配明确的 Cache / Temp / Log 等目录名，不清理聊天记录、图片和接收文件）。",
        "Temporary caches and logs for WeChat / QQ / DingTalk / Feishu. Only explicit Cache / Temp / Log folders are touched; chats, images and received files are not removed.",
    ),
    // 插件市场描述
    (
        "打开即看，支持同级图片目录与缩略图面板、拖拽图片/PDF 到窗口打开、右键设置滚轮缩放或上一张下一张、缩放旋转、PDF 页面渲染与设为壁纸；白天主题跟随浅色背景。",
        "Open-and-view image/PDF support with a sibling thumbnail strip, drag-and-drop opening, wheel zoom or previous/next, rotation, PDF page rendering and wallpaper support. Light themes use a light background.",
    ),
    (
        "纸面风格文本编辑器：小文件可编辑，大文件自动进入只读虚拟滚动模式，极速打开与跳转。",
        "Paper-style text editor: editable for small files, with a fast read-only virtual-scroll mode for large files.",
    ),
    (
        "左侧大纲 + 阅读 / 编辑 / 分栏同屏实时预览的 Markdown 视图，附编辑格式工具栏。",
        "Markdown view with an outline, reading/editing modes and a live split preview, plus a formatting toolbar.",
    ),
    (
        "基于 mpv 播放内核，支持常见音视频格式与字幕、倍速播放，硬件解码优先并支持软件解码。",
        "mpv-powered playback for common audio/video formats, subtitles, speed control and hardware or software decoding.",
    ),
    (
        "原生 AI 对话插件：支持 OpenAI 兼容 / Anthropic / Gemini 三种主流请求格式，流式输出，API Key 使用 Windows DPAPI 加密保存在本机。",
        "Native AI chat with OpenAI-compatible, Anthropic and Gemini request formats, streaming output and an API key encrypted locally with Windows DPAPI.",
    ),
    (
        "无需管理员权限的用户级系统清理：扫描并清理临时文件、浏览器缓存、AI 工具缓存、社交软件缓存、GPU 着色器缓存与崩溃转储。",
        "User-level cleanup without administrator rights: scans and removes temporary files, browser/app/social caches, GPU shader caches and crash dumps.",
    ),
    (
        "HTTP 多连接分片、磁力/种子（BT）与 m3u8 视频并发分片下载，支持断点续传、限速、暂停/继续/停止、列表与文件删除；磁力/种子元数据就绪后可勾选部分文件下载；HTTP/HLS 支持代理、Cookie 与自定义请求头；可从更多功能进入，已完成任务双击在内置文件管理中定位并选中。",
        "HTTP multi-connection, magnet/torrent and m3u8 downloads with resume, speed limits, pause/resume/stop, list and file deletion. Select individual torrent files once metadata is ready. Supports proxies, cookies and custom headers for HTTP/HLS.",
    ),
    (
        "Obsidian 风格的 Markdown 笔记本：层级目录树、新建 / 删除 / 重命名与实时保存。",
        "Obsidian-style Markdown notes with a hierarchy tree, create/delete/rename and live saving.",
    ),
    (
        "Office 文档预览：DOCX / XLSX / PPTX 内嵌查看，渲染结果支持鼠标拖选与 Ctrl+C 复制；菜单栏「编辑」按钮通过系统「打开方式」选择本机 Office 编辑软件打开，旧版 DOC / XLS / PPT 可交给系统 Office。",
        "Office document preview for DOCX / XLSX / PPTX, with mouse selection and Ctrl+C. The Edit command opens the system Open-with picker for local Office software; legacy DOC / XLS / PPT can be handed to system Office.",
    ),
    // 设置页补漏
    ("图像", "Image"),
    ("文本", "Text"),
    ("媒体", "Media"),
    ("Office 查看", "Office viewer"),
    (
        "配置全局默认字体 / 字体大小（图标大小同步跟随），以及文本编辑器独立字体、行间距与字间距；空项跟随全局默认。",
        "Configure the global default font and size (icons scale too), plus independent text-editor font, line height and letter spacing. Empty values follow the global defaults.",
    ),
    (
        "为每个功能自定义关联的扩展名；同一扩展名只能属于一个功能，冲突会被拒绝。",
        "Customize extensions for each feature. An extension can belong to only one feature; conflicts are rejected.",
    ),
    (
        "字体大小（px，留空跟随全局默认）",
        "Font size (px; empty follows the global default)",
    ),
    (
        "字体（留空跟随全局默认字体）",
        "Font (empty follows the global default font)",
    ),
    (
        "字间距（px，留空跟随默认 0）",
        "Letter spacing (px; empty follows the default 0)",
    ),
    (
        "行间距（倍数，留空跟随默认 1.65）",
        "Line height (multiple; empty follows the default 1.65)",
    ),
    (
        "默认字体大小（px，范围 10–28）",
        "Default font size (px, range 10–28)",
    ),
    ("默认：用户下载文件夹", "Default: user Downloads folder"),
    ("选择默认下载保存目录", "Choose the default download folder"),
    ("冲突", "Conflict"),
    ("拒绝", "Rejected"),
    ("失败", "Failed"),
    ("未配置格式", "No formats configured"),
    ("长度", "Length"),
    ("只能包含", "Can contain only"),
    (
        " · 一个入口，装下所有小工具",
        " · One place for all your tools",
    ),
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
    ("复制到另一窗格", "Copy to other pane"),
    ("移到另一窗格", "Move to other pane"),
    ("压缩为 ZIP", "Compress to ZIP"),
    ("在资源管理器中显示", "Show in Explorer"),
    ("复制路径", "Copy path"),
    ("属性", "Properties"),
    ("两者都保留", "Keep both"),
    ("替换", "Replace"),
    ("查找", "Find"),
    ("查找…", "Find…"),
    ("无匹配", "No matches"),
    (
        "大文件只读模式暂不支持查找",
        "Find is not supported in large read-only mode",
    ),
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
    // 工具栏命令
    ("新对话", "New chat"),
    ("AI 配置", "AI settings"),
    ("新建压缩包", "New archive"),
    ("测试", "Test"),
    ("哈希", "Hashes"),
    ("7Z 压缩包", "7Z archive"),
    ("TAR / 压缩 TAR", "TAR / compressed TAR"),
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
    ("已取消加载字幕", "Subtitle loading canceled"),
    ("切换倍速", "Playback speed"),
    ("切换解码", "Switch decoding"),
    ("播放/暂停", "Play / pause"),
    ("打开文本", "Open text"),
    ("打印", "Print"),
    ("打印预览", "Print preview"),
    (
        "大文件只读模式：打印将调用系统默认打印程序",
        "Large-file read-only mode: printing uses the system default print handler",
    ),
    ("已调用系统打印", "System print dialog opened"),
    ("打印失败", "Print failed"),
    // 新版设置中心
    ("常规", "General"),
    (
        "启动与关闭、开机自启、数据与缓存、运行日志查看与删除、配置备份与恢复。",
        "Startup and close behavior, auto-start, data and cache, log viewing and deletion, backup and restore.",
    ),
    ("启动与关闭", "Startup & close"),
    (
        "控制窗口关闭行为与当前用户的登录启动项。",
        "Control close behavior and the current user’s sign-in startup entry.",
    ),
    ("已开启，点击关闭", "On · click to turn off"),
    ("开启开机自启", "Enable auto-start"),
    ("开机自启", "Start automatically"),
    ("已写入当前用户启动项", "Registered for the current user"),
    ("未开启", "Off"),
    ("已开启开机自启", "Auto-start enabled"),
    ("已关闭开机自启", "Auto-start disabled"),
    ("数据与缓存", "Data & cache"),
    (
        "打开配置目录，清空文件历史或预览/缩略图缓存，查看或删除运行日志；不会删除个人文件。",
        "Open the config folder, clear file history or preview/thumbnail caches, and view or delete runtime logs. Personal files are not deleted.",
    ),
    ("操作", "Actions"),
    ("打开配置目录", "Open config folder"),
    ("清空文件历史", "Clear file history"),
    ("清空预览/缩略图缓存", "Clear preview & thumbnails"),
    ("已清空文件历史", "File history cleared"),
    (
        "已清空预览/缩略图缓存",
        "Preview and thumbnail caches cleared",
    ),
    ("日志", "Logs"),
    ("查看日志", "View logs"),
    ("收起日志", "Hide logs"),
    ("删除日志", "Delete logs"),
    ("已删除日志", "Logs deleted"),
    ("暂无日志", "No logs yet"),
    ("暂无日志可删除", "No logs to delete"),
    ("配置备份与恢复", "Backup & restore"),
    (
        "导出或导入 settings.json，也可以把全部设置恢复为默认值。",
        "Export or import settings.json, or reset all settings to defaults.",
    ),
    ("配置文件", "Configuration"),
    ("导出设置", "Export settings"),
    ("导入设置", "Import settings"),
    ("全部恢复默认", "Reset everything"),
    ("设置已导入并应用", "Settings imported and applied"),
    ("已将全部设置恢复默认", "All settings reset to defaults"),
    ("外观", "Appearance"),
    (
        "主题与强调色、界面字体与字号、界面缩放、列表密度、文件管理背景与编辑器样式。",
        "Theme and accent, interface font and size, UI scale, list density, file manager background and editor style.",
    ),
    ("强调色", "Accent color"),
    (
        "用于选中项、焦点与主要按钮；可选择预设或输入 #RRGGBB 自定义颜色。",
        "Used for selections, focus and primary buttons. Pick a preset or enter a custom #RRGGBB color.",
    ),
    ("恢复主题默认", "Use theme default"),
    ("强调色已更新", "Accent updated"),
    (
        "已恢复主题默认强调色",
        "Restored the theme’s default accent",
    ),
    ("界面缩放与密度", "UI scale & density"),
    (
        "界面缩放同步调整默认字号与图标；列表密度影响设置行与文件列表行高。",
        "UI scale adjusts fonts and icons together; list density controls settings and file list row heights.",
    ),
    ("界面缩放", "UI scale"),
    ("列表密度", "List density"),
    ("紧凑", "Compact"),
    ("宽松", "Comfortable"),
    ("文件管理背景", "File manager background"),
    (
        "在文件列表后方显示自定义背景图片，并调节其不透明度。",
        "Show a custom image behind the file list and adjust its opacity.",
    ),
    ("背景图片", "Background image"),
    ("未设置背景图片", "No background image"),
    ("选择图片", "Choose image"),
    ("清除", "Clear"),
    ("不透明度", "Opacity"),
    (
        "低透明度可保持文字清晰",
        "Lower opacity keeps text readable",
    ),
    ("已清除文件管理背景图片", "File manager background removed"),
    ("搜索设置…", "Search settings…"),
    ("没有匹配的设置", "No matching settings"),
    (
        "没有找到匹配项，试试调整关键词或筛选项",
        "No matches found. Try different keywords or filters.",
    ),
    ("重置本页", "Reset page"),
    ("已重置本页设置", "This page’s settings were reset"),
    ("已恢复默认语言", "Default language restored"),
    (
        "根据系统应用深浅模式自动选择浅色或暗色主题。",
        "Automatically choose a light or dark theme based on the system app mode.",
    ),
    ("搜索系统字体", "Search system fonts"),
    // 更新
    ("关于与更新", "About & updates"),
    (
        "版本信息、检查更新、自动更新设置、更新日志与开源许可。",
        "Version information, update checks, automatic update settings, changelog and licenses.",
    ),
    ("软件更新", "Software update"),
    (
        "从 GitHub Releases 检查最新版本；下载后手动替换程序即可。",
        "Check GitHub Releases for the latest version. Download and replace the executable manually.",
    ),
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
    (
        "点击切换；未勾选的项目不会出现在文件管理右键菜单中。",
        "Click to toggle. Unchecked items are hidden from the file manager context menu.",
    ),
    ("右键菜单", "Context menu"),
    ("字体预览", "Font preview"),
    (
        "实际界面字体与字号预览；保存样式后立即应用。",
        "Preview of the actual interface font and size; applied immediately after saving.",
    ),
    (
        "Aa 字体预览 · 文件管理 · Markdown 0123456789",
        "Aa Font preview · File manager · Markdown 0123456789",
    ),
    // 动态文案模板（占位符 {name}）
    // 文件 / 图片 / 文本
    ("正在搜索…", "Searching…"),
    ("没有找到匹配项", "No matches found"),
    ("正在清理…", "Cleaning…"),
    ("可用 {free} / 共 {total}", "{free} free / {total} total"),
    ("第 {range} 页", "Page {range}"),
    ("缩放 {n}%", "Zoom {n}%"),
    ("同级图片目录（{n}）", "Sibling images ({n})"),
    ("{n} 项", "{n} items"),
    ("{n} 个项目", "{n} items"),
    (
        "另有 {n} 个隐藏项 (Ctrl+H 显示)",
        "{n} hidden items (Ctrl+H to show)",
    ),
    ("已选择 {n} 个", "Selected {n}"),
    ("找到 {n} 项", "{n} results"),
    ("修改于 {time}", "Modified {time}"),
    ("创建于 {time}", "Created {time}"),
    ("今天 {time}", "Today {time}"),
    ("昨天 {time}", "Yesterday {time}"),
    ("{month}月{day}日", "{month}/{day}"),
    ("行 {line}，列 {col}", "Ln {line}, Col {col}"),
    ("共 {n} 行", "{n} lines"),
    ("{n} 字符", "{n} chars"),
    ("{n} 词", "{n} words"),
    ("第 {n} 行", "Line {n}"),
    ("体积 {size}", "Size {size}"),
    (
        "索引中 {percent}% · 已索引 {lines} 行",
        "Indexing {percent}% · {lines} lines indexed",
    ),
    // 下载
    ("保存到 {path}", "Saved to {path}"),
    ("已下载 {size}", "Downloaded {size}"),
    (
        "分片 {progress} · 已下载 {size}",
        "Chunks {progress} · downloaded {size}",
    ),
    ("剩余 {eta}", "{eta} left"),
    ("共 {n} 个任务", "{n} tasks"),
    ("进行中 {n}", "{n} active"),
    ("总速度 {speed}", "Total speed {speed}"),
    ("限速：{label}", "Limit: {label}"),
    // 清理与任务栏
    (
        "清理所选（{categories} 类 / {size}）",
        "Clean selected ({categories} categories / {size})",
    ),
    (
        "发现 {categories} 类可清理项，共 {files} 个文件，{size}",
        "Found {categories} categories, {files} files, {size}",
    ),
    (
        "{files} 个文件 · {targets} 项",
        "{files} files · {targets} targets",
    ),
    (
        "仅显示前 {shown} 项，共 {total} 项目标；清理时会处理全部",
        "Showing the first {shown} of {total} targets; cleaning handles all of them",
    ),
    (
        "将永久删除所选 {categories} 类目标（约 {size}），删除后无法恢复，确认继续？",
        "Permanently delete the selected {categories} categories (about {size})? This cannot be undone.",
    ),
    ("内存 {value}%", "Mem {value}%"),
    // 操作与确认
    ("撤销「{verb}」", "Undo “{verb}”"),
    ("重做「{verb}」", "Redo “{verb}”"),
    ("复制所选 {n} 项", "Copy {n} selected items"),
    ("剪切所选 {n} 项", "Cut {n} selected items"),
    ("「{name}」功能已关闭", "{name} is turned off"),
    (
        "确定永久删除「{name}」？此操作不可恢复",
        "Permanently delete “{name}”? This cannot be undone.",
    ),
    (
        "确定将「{name}」移入回收站？",
        "Move “{name}” to the Recycle Bin?",
    ),
    (
        "确定永久删除所选的 {n} 项？此操作不可恢复",
        "Permanently delete the selected {n} items? This cannot be undone.",
    ),
    (
        "确定将所选的 {n} 项移入回收站？",
        "Move the selected {n} items to the Recycle Bin?",
    ),
    // 剪贴板
    ("剪贴板", "Clipboard"),
    ("搜索剪贴板…", "Search clipboard…"),
    ("暂停监听", "Pause"),
    ("继续监听", "Resume"),
    ("清空全部", "Clear all"),
    ("确认清空", "Confirm clear"),
    (
        "再次点击确认清空全部剪贴板历史",
        "Click again to clear all clipboard history",
    ),
    ("已暂停监听剪贴板", "Clipboard monitoring paused"),
    ("已恢复监听剪贴板", "Clipboard monitoring resumed"),
    ("已清空剪贴板历史", "Clipboard history cleared"),
    ("已复制到剪贴板", "Copied to clipboard"),
    ("复制失败", "Copy failed"),
    ("已取消置顶", "Unpinned"),
    ("已置顶", "Pinned"),
    ("已删除", "Deleted"),
    (
        "监听已暂停；点击「继续监听」恢复自动记录",
        "Monitoring paused; click Resume to continue recording",
    ),
    (
        "自动记录复制的文本、链接、图片与文件列表；点击条目即可复制回剪贴板",
        "Automatically records copied text, links, images and file lists; click an item to copy it back",
    ),
    ("共 {n} 条记录", "{n} items"),
    ("匹配 {shown}/{total} 条", "{shown} of {total} items"),
    ("暂无剪贴板记录", "No clipboard history yet"),
    ("没有匹配的记录", "No matching items"),
    ("试试调整搜索关键词", "Try a different search keyword"),
    (
        "复制文本、图片或文件后会自动保存在本机；历史文件位于 %APPDATA%\\omall\\clipboard",
        "Copied text, images and files are saved locally; history is stored under %APPDATA%\\omall\\clipboard",
    ),
    ("文本", "Text"),
    ("链接", "Link"),
    ("图片", "Image"),
    ("文件", "Files"),
    ("最大保留条数", "History limit"),
    ("50 条", "50 items"),
    ("100 条", "100 items"),
    ("200 条", "200 items"),
    ("500 条", "500 items"),
    ("记录图片", "Record images"),
    ("记录文件列表", "Record file lists"),
    ("过滤敏感文本", "Filter sensitive text"),
    ("开启", "On"),
    ("关闭", "Off"),
    ("剪贴板历史", "Clipboard history"),
    (
        "本地剪贴板历史：自动记录文本、链接、图片与文件列表，支持搜索、置顶、删除与一键复制回剪贴板；完整遵守 Windows 隐私排除格式。",
        "Local clipboard history: records text, links, images and file lists with search, pin, delete and one-click copy; respects Windows privacy exclusion formats.",
    ),
    ("/ 项", "/ items"),
    // 下载剪贴板监听与确认弹窗
    ("监听剪贴板下载", "Watch clipboard for downloads"),
    (
        "开启后监听复制的下载链接（HTTP / m3u8 / magnet）与 .torrent 文件，命中时弹窗确认下载内容与保存目录",
        "When enabled, watches copied download links (HTTP / m3u8 / magnet) and .torrent files and asks for confirmation with the save folder",
    ),
    ("新建下载任务", "New download task"),
    ("全选", "Select all"),
    (
        "已选 {selected}/{total} · {size}",
        "{selected}/{total} selected · {size}",
    ),
    (
        "共 {total} 个文件，仅显示前 {shown} 个",
        "{total} files, showing the first {shown}",
    ),
    (
        "取消勾选的文件不会下载",
        "Unchecked files will not be downloaded",
    ),
    (
        "磁力链接 · 获取元数据后可选择文件",
        "Magnet link · file selection is available after metadata is fetched",
    ),
    ("m3u8 视频链接", "m3u8 video link"),
    ("大小未知", "Size unknown"),
    ("大小检测中…", "Checking size…"),
    ("种子文件", "Torrent file"),
    ("更改目录", "Change folder"),
    ("下载到", "Save to"),
    ("选择下载保存目录", "Choose download folder"),
    ("稍后查看", "Later"),
    ("立即下载", "Download now"),
    ("请至少选择一个文件", "Select at least one file"),
    ("已从剪贴板添加下载任务", "Added download from clipboard"),
    ("添加下载失败", "Failed to add download"),
    ("连接 {n}", "Connections {n}"),
    ("下载引擎设置", "Download engine"),
    (
        "并发连接数（HTTP / HLS，1-32）",
        "Concurrent connections (HTTP / HLS, 1-32)",
    ),
    (
        "同时下载任务数（0 = 不限制）",
        "Max simultaneous downloads (0 = unlimited)",
    ),
    (
        "BT Tracker 列表（每行一个 http / https / udp 地址）",
        "BT tracker list (one http / https / udp address per line)",
    ),
    (
        "每行一个，如 udp://tracker.example.com:80/announce",
        "One per line, e.g. udp://tracker.example.com:80/announce",
    ),
    (
        "BT 监听端口（重启后生效）",
        "BT listen port (takes effect after restart)",
    ),
    ("留空或 0 为随机端口", "Leave empty or 0 for a random port"),
    (
        "BT 对端连接上限（重启后生效）",
        "BT peer limit (takes effect after restart)",
    ),
    ("留空使用默认", "Leave empty for default"),
    ("保存引擎设置", "Save engine settings"),
    (
        "并发连接数需为 1-32 的整数",
        "Concurrent connections must be an integer from 1 to 32",
    ),
    (
        "同时下载任务数需为 0-99 的整数",
        "Max simultaneous downloads must be an integer from 0 to 99",
    ),
    (
        "BT 监听端口需为 0-65535 的整数",
        "BT listen port must be an integer from 0 to 65535",
    ),
    (
        "BT 对端连接上限需为 1-10000 的整数",
        "BT peer limit must be an integer from 1 to 10000",
    ),
    (
        "下载引擎设置已保存（并发连接数、同时任务数立即生效；Tracker 对新任务生效；BT 端口/对端上限重启后生效）",
        "Download engine settings saved (connections and max simultaneous downloads apply immediately; trackers apply to new tasks; BT port and peer limit take effect after restart)",
    ),
    ("自身运行监控", "Self monitoring"),
    (
        "参考 Argus 进程监控思路：记录 omall 自身进程的 CPU、内存与网络收发历史，可在设置中开启、关闭与查看。",
        "Inspired by Argus process monitoring: records CPU, memory and network traffic history of the omall process itself; enable, disable and view it here.",
    ),
    ("采样方式", "Sampling"),
    (
        "每 5 秒记录一次 omall 自身进程的 CPU、内存（工作集/私有）与网络收发；仅使用标准用户权限，关闭后立即停止后台采样。",
        "Records CPU, memory (working set / private) and network traffic of the omall process every 5 seconds using standard user APIs; turning it off stops sampling immediately.",
    ),
    ("记录文件", "Log file"),
    ("查看记录", "View records"),
    ("收起记录", "Hide records"),
    ("刷新记录", "Refresh records"),
    ("清空记录", "Clear records"),
    (
        "暂无监控记录：开启监控并等待采样后点击“查看记录”刷新。",
        "No monitoring records yet: enable monitoring, wait for a sample, then refresh.",
    ),
    ("已清空自身监控记录", "Self monitoring records cleared"),
    ("暂无监控记录", "No monitoring records"),
    ("时间", "Time"),
    ("CPU", "CPU"),
    ("内存", "Memory"),
    ("私有", "Private"),
    ("下行", "Down"),
    ("上行", "Up"),
    (
        "仅展示最近 60 条，较早记录已保存到记录文件。",
        "Showing the latest 60 samples; older records stay in the log file.",
    ),
    (
        "复制日志（崩溃后续传）",
        "Copy journal (resume after crash)",
    ),
    (
        "复制后校验（大小与修改时间）",
        "Verify copies (size and modified time)",
    ),
    (
        "最近 {n} 条（约 {minutes} 分钟）：平均 CPU {avg}% · 最高 CPU {max}% · 峰值内存 {mem} · 峰值私有 {private} · 下行累计 {rx} · 上行累计 {tx}",
        "Last {n} samples (~{minutes} min): avg CPU {avg}% · max CPU {max}% · peak memory {mem} · peak private {private} · received {rx} · sent {tx}",
    ),
    (
        "原生复刻 PecoFence 的桌面整理：栅栏浮窗收纳桌面图标、文件夹门户、智能栅栏、自动整理规则、标签页与布局快照备份；显示栅栏期间自动隐藏 Windows 桌面图标，退出或关闭功能时恢复",
        "Native desktop organizer mirroring PecoFence: fence windows organize desktop icons, folder portals, smart fences, auto-sort rules, tabs, layout snapshots and backups; hides Windows desktop icons while fences are shown and restores them when exiting or disabling the feature",
    ),
    (
        "新栅栏名称（留空自动命名）",
        "New fence title (leave empty for automatic name)",
    ),
    ("新建栅栏", "New fence"),
    ("新建文件夹门户", "New folder portal"),
    ("立即应用规则", "Apply rules now"),
    ("保存布局快照", "Save layout snapshot"),
    ("立即备份", "Back up now"),
    ("导出配置", "Export config"),
    ("导入配置", "Import config"),
    ("选择作为门户的文件夹", "Choose a folder for the portal"),
    ("桌面管理状态", "Desktop manager status"),
    ("桌面整理状态", "Desktop organizer status"),
    ("桌面整理", "Desktop Organizer"),
    ("桌面图标与显示", "Desktop icons & display"),
    ("修复桌面图标", "Repair desktop icons"),
    ("显示 Windows 桌面图标", "Show Windows desktop icons"),
    ("隐藏 Windows 桌面图标", "Hide Windows desktop icons"),
    ("暂停显示桌面栅栏", "Hide desktop fences"),
    ("显示桌面栅栏", "Show desktop fences"),
    ("自动整理：开", "Auto-organize: on"),
    ("自动整理：关", "Auto-organize: off"),
    ("已隐藏 Windows 桌面图标", "Windows desktop icons hidden"),
    ("已显示 Windows 桌面图标", "Windows desktop icons shown"),
    ("桌面栅栏", "Desktop fences"),
    ("桌面目录", "Desktop folder"),
    ("栅栏", "Fences"),
    ("收起", "Roll up"),
    ("展开", "Expand"),
    ("锁定", "Lock"),
    ("解锁", "Unlock"),
    ("选项", "Options"),
    (
        "暂无栅栏，点击上方「新建栅栏」开始整理桌面",
        "No fences yet. Click New fence above to start organizing your desktop",
    ),
    ("视图", "View"),
    ("详情", "Details"),
    ("图标大小", "Icon size"),
    ("排序", "Sort"),
    ("智能栅栏（保存的搜索）", "Smart fences (saved searches)"),
    (
        "智能栅栏实时显示符合条件的桌面项（不移动文件）；点击模板立即创建：",
        "Smart fences show matching desktop items live without moving files. Click a template to create one:",
    ),
    ("最近 7 天修改", "Modified in the last 7 days"),
    ("大于 100 MB 的文件", "Files larger than 100 MB"),
    ("空栅栏", "Empty fence"),
    ("自动整理规则", "Auto-sort rules"),
    ("暂无规则", "No rules yet"),
    (
        "添加预设规则（目标为第一个虚拟栅栏）：",
        "Add a preset rule (targets the first virtual fence):",
    ),
    ("已停用", "Disabled"),
    ("程序与快捷方式", "Programs & shortcuts"),
    ("视频与音频", "Video & audio"),
    ("布局快照与备份", "Layout snapshots & backups"),
    ("恢复", "Restore"),
    ("暂无布局快照", "No layout snapshots yet"),
    ("最近备份", "Latest backup"),
    ("从该备份恢复", "Restore from this backup"),
    (
        "提示：桌面栅栏窗口可直接拖动标题栏移动、拖动边缘缩放、双击标题栏收起/展开；在设置 → 功能开关中关闭「桌面」会停止管理并恢复 Windows 桌面图标。",
        "Tip: drag a fence title bar to move it, drag its edges to resize, double-click the title bar to roll/unroll. Turning off Desktop in Settings -> Features stops the manager and restores Windows desktop icons.",
    ),
    ("软件推荐", "Recommendations"),
    (
        "精选近期值得关注的轻量原生 Windows 软件 · 当前最新版",
        "Lightweight native Windows apps worth a look · latest versions",
    ),
    (
        "精选近期值得关注的轻量原生 Windows 软件（ibisOffice、Argus、LightC、DBX、Electerm、Arke）及当前最新版，支持一键打开项目主页与下载最新安装包",
        "Lightweight native Windows apps worth a look (ibisOffice, Argus, LightC, DBX, Electerm, Arke) with their current latest versions; open the project page or download the latest installer in one click",
    ),
    ("版本快照", "Version snapshot"),
    ("个项目", "projects"),
    (
        "精选近期值得关注的轻量原生 Windows 软件，以及它们在 omall 中的关联能力。所有项目均为开源或可公开获取。",
        "Lightweight native Windows apps worth a look, and how they relate to omall. Every project is open source or publicly available.",
    ),
    ("项目主页", "Project page"),
    ("下载最新版", "Download latest"),
    (
        "推荐信息与版本号来自各项目 GitHub Releases（2026-12-22 快照）；点击「下载最新版」将打开对应发布文件，细节以项目发布页为准。",
        "Recommendations and versions come from each project's GitHub Releases (2026-12-22 snapshot); \"Download latest\" opens the release file, see the project page for details.",
    ),
    ("办公套件", "Office suite"),
    ("任务管理器", "Task manager"),
    ("C 盘清理", "C: drive cleanup"),
    ("文件管理器", "File manager"),
    (
        "纯 Rust + GPU 的全新 Office 套件：DOCX / XLSX / PPTX 打开即与 Microsoft Office 同版式。",
        "A brand-new pure Rust + GPU office suite: DOCX / XLSX / PPTX open with Microsoft Office layout.",
    ),
    (
        "从零实现的文字、表格、演示三合一，支持查看、编辑与保存，文件可回到 Office 无损打开",
        "Documents, spreadsheets and presentations in one app with view, edit and save; files reopen in Office without loss",
    ),
    (
        "像素级对齐 Office 渲染（7 万+ 对比测试），覆盖公式、图表、SmartArt、动画与东亚排版",
        "Pixel-accurate Office rendering (70k+ comparison tests) covering equations, charts, SmartArt, animations and East Asian typography",
    ),
    (
        "Windows / macOS / Linux / 浏览器 WebGPU 同源，内置无头导出与 MCP 接口",
        "One codebase for Windows, macOS, Linux and browser WebGPU, with headless export and MCP",
    ),
    (
        "Windows x64 压缩包 · 约 111 MB",
        "Windows x64 zip · ~111 MB",
    ),
    (
        "现代 Windows 任务管理器：进程、性能、网络与历史记录一站查看，Rust + GPUI 原生绘制。",
        "A modern Windows task manager: processes, performance, network and history in one native Rust + GPUI app.",
    ),
    (
        "进程 / 应用 / 服务树状视图，支持结束进程树、优先级、效率模式与窗口定位",
        "Tree views for processes, apps and services with end process tree, priority, efficiency mode and window focus",
    ),
    (
        "逐进程 CPU、内存、磁盘、GPU、网络监控，以及系统读数历史记录与曲线",
        "Per-process CPU, memory, disk, GPU and network monitoring plus system history and charts",
    ),
    (
        "深色 / 浅色主题、11 种语言、托盘与迷你监控；原生 GPU 界面，轻量流畅",
        "Dark and light themes, 11 languages, tray and mini monitor; native GPU UI, light and fast",
    ),
    (
        "Windows x64 安装包 · 约 14.4 MB",
        "Windows x64 installer · ~14.4 MB",
    ),
    (
        "免费简洁的 C 盘清理工具：快速定位大文件、缓存与系统垃圾，释放磁盘空间。",
        "A free, simple C: drive cleaner: find large files, caches and junk quickly.",
    ),
    (
        "一键扫描 C 盘空间占用，分类展示可清理项目与大文件，清理前可逐项确认",
        "One-click C: drive usage scan with cleanup categories and large files, reviewed before cleaning",
    ),
    (
        "Tauri + Rust 实现，启动快、界面简洁，支持深色主题与离线 WebView2 版本",
        "Tauri + Rust: fast start, clean UI, dark theme and an offline WebView2 edition",
    ),
    (
        "专注磁盘清理与空间分析，适合日常快速瘦身；使用前请阅读其 Source Available 许可",
        "Focused on disk cleanup and space analysis; read its Source Available license before use",
    ),
    (
        "Windows x64 安装包 · 约 5.9 MB",
        "Windows x64 installer · ~5.9 MB",
    ),
    (
        "永不等候的 Windows 文件资源管理器：Rust + GPUI 原生绘制，多标签、双栏与即时搜索。",
        "A Windows file explorer that never makes you wait: native Rust + GPUI, tabs, dual panes and instant search.",
    ),
    (
        "GPU 渲染 + 后台并行，十万文件目录依然流畅；快速复制、回收站与全盘搜索",
        "GPU rendering and background parallelism keep 100k-file folders smooth; fast copy, recycle bin and whole-disk search",
    ),
    (
        "多标签 / 分栏双窗格、Everything 风格搜索语法、Quick Look 快速预览与照片视图",
        "Tabs, split panes, Everything-style search syntax, Quick Look previews and Photos view",
    ),
    (
        "布局编辑器、主题与强调色、键盘与读屏支持；omall 文件管理即基于其源码二次开发",
        "Layout editor, themes and accents, keyboard and screen reader support; omall's file manager is further developed from its source",
    ),
    (
        "Windows x64 安装包 · 约 16.9 MB",
        "Windows x64 installer · ~16.9 MB",
    ),
    ("全部", "All"),
    ("程序", "Programs"),
    ("其它", "Other"),
    ("打开", "Open"),
    ("进入文件夹", "Enter folder"),
    ("移回桌面", "Move back to desktop"),
    ("已移回桌面", "Moved back to desktop"),
    ("已移到回收站", "Moved to Recycle Bin"),
    ("拖拽项", "Dragged item"),
    ("没有符合条件的项目", "No matching items"),
    ("已移动项目", "Items moved"),
    ("已移入文件夹", "Moved into folder"),
    ("已放入栅栏", "Added to fence"),
    (
        "文件夹门户未设置目录",
        "This folder portal has no folder set",
    ),
    (
        "智能栅栏是只读搜索结果，不能放入文件",
        "Smart fences are read-only search results and cannot accept files",
    ),
    (
        "智能栅栏是只读搜索结果，不能放入项目",
        "Smart fences are read-only search results and cannot accept items",
    ),
    ("尺寸", "Size"),
    ("中", "Medium"),
    ("拆出标签页", "Detach tab"),
    ("已拆出标签页", "Tab detached"),
    ("已合并为标签页", "Merged into tabs"),
    ("拆出为独立栅栏", "Detach as standalone fence"),
    ("已拆出为独立栅栏", "Detached as standalone fence"),
    ("合并为标签页：与", "Merge into tabs with "),
    (
        "已合并为标签页，可在顶部标签切换",
        "Merged into tabs; switch via the top tabs",
    ),
    ("撤销上一步", "Undo last step"),
    ("输入名称", "Enter name"),
    ("已新建文件夹", "Folder created"),
    ("已重命名", "Renamed"),
    ("没有可撤销的操作", "Nothing to undo"),
    (
        "目标位置已存在同名项目",
        "An item with that name already exists",
    ),
    ("名称不能为空", "Name cannot be empty"),
    ("名称包含非法字符", "Name contains invalid characters"),
    ("显示全部栅栏", "Show all fences"),
    ("隐藏全部栅栏", "Hide all fences"),
    ("快捷键", "Shortcuts"),
    (
        "配置全局截图 / 录屏快捷键、保存目录与录制参数；快捷键修改后立即生效。",
        "Configure global screenshot and screen recording hotkeys, save folder and recording options. Changes take effect immediately.",
    ),
    ("已取消快捷键设置", "Hotkey setup cancelled"),
    ("截图快捷键已更新", "Screenshot hotkey updated"),
    ("录屏快捷键已更新", "Recording hotkey updated"),
    (
        "快捷键至少需要 Ctrl / Alt / Shift / Win 之一",
        "A hotkey needs at least one of Ctrl / Alt / Shift / Win",
    ),
    (
        "请按下组合键（Esc 取消）",
        "Press a key combination (Esc to cancel)",
    ),
    ("截图快捷键", "Screenshot hotkey"),
    ("录屏快捷键", "Recording hotkey"),
    ("已恢复默认快捷键", "Default hotkey restored"),
    ("启用截图快捷键", "Enable screenshot hotkey"),
    ("启用录屏快捷键", "Enable recording hotkey"),
    ("全局快捷键", "Global hotkeys"),
    (
        "截图与录屏使用系统级全局快捷键，在任意窗口下均可触发；点击按键框后按下新的组合键即可修改，修改后立即生效。",
        "Screenshot and recording work anywhere through system-wide global hotkeys. Click a key field and press a new combination to change it; changes take effect immediately.",
    ),
    ("注册状态", "Registration status"),
    ("保存目录", "Save folder"),
    ("打开目录", "Open folder"),
    ("保存目录已更新", "Save folder updated"),
    ("保存与录制", "Saving and recording"),
    (
        "截图与录屏文件保存到指定目录；留空时使用用户图片目录下的 omall 文件夹。",
        "Screenshots and recordings are saved to the chosen folder; leave empty to use the omall folder under Pictures.",
    ),
    ("当前目录", "Current folder"),
    ("录制帧率", "Recording frame rate"),
    ("录制码率", "Recording bitrate"),
    ("输出格式", "Output format"),
    (
        "H.264 + MP4（系统 Media Foundation 编码）；再次按下录屏快捷键停止并保存",
        "H.264 + MP4 (system Media Foundation encoder); press the recording hotkey again to stop and save",
    ),
    ("使用说明", "How to use"),
    (
        "截图：拖动框选区域后进入标注，支持矩形、箭头、文字、打码与涂黑（直接改写像素，原始细节不保留）；回车或“完成”保存 PNG 并复制到剪贴板，Esc 取消，Ctrl+Z 撤销。录屏：拖动框选区域后开始录制并显示录制计时浮条，可点浮条“停止”或再次按下录屏快捷键停止。",
        "Screenshot: drag to select a region, then annotate with rectangles, arrows, text, mosaic and black-out (all rewrite pixels directly and discard the original detail); press Enter or Done to save a PNG and copy it to the clipboard, Esc to cancel, Ctrl+Z to undo. Recording: drag to select a region to start recording with a floating timer bar; click Stop on the bar or press the recording hotkey again to stop.",
    ),
    ("留空使用 图片\\omall", "Leave empty to use Pictures\\omall"),
    ("输入文字后回车", "Type text and press Enter"),
    ("矩形", "Rectangle"),
    ("箭头", "Arrow"),
    ("文字", "Text"),
    ("打码", "Mosaic"),
    ("撤销", "Undo"),
    ("完成", "Done"),
    ("偏好", "Preferences"),
    ("本地优先", "Local-first"),
    ("界面语言示例", "Interface language preview"),
    ("实时预览", "Live preview"),
    ("连接正常", "Connection OK"),
    ("隐私与说明", "Privacy & notes"),
    (
        "选择界面语言，或跟随系统显示语言自动切换。",
        "Choose the interface language, or follow the system display language automatically.",
    ),
    ("涂黑", "Black out"),
    ("录制中", "Recording"),
    ("正在保存…", "Saving…"),
    ("保存中", "Saving"),
    ("停止", "Stop"),
    ("录制已结束", "Recording ended"),
    ("已保存", "Saved"),
    ("录制失败", "Recording failed"),
    ("录屏启动失败", "Could not start recording"),
    // 系统监控（端口占用 + 任务栏监控）
    ("系统监控", "System monitor"),
    (
        "查看本机进程占用的 TCP / UDP 端口与网络连接（标准用户权限，无需管理员）",
        "Inspect TCP / UDP ports and network connections owned by local processes (standard user, no administrator rights)",
    ),
    (
        "Argus Network 风格端口占用页与系统信息页：查看 TCP / UDP 端口占用、系统与硬件信息（标准用户权限，无需管理员）；内置任务栏 CPU / 内存 / 网速实时监控设置",
        "Argus Network-style port view plus system info: inspect TCP / UDP port usage and system/hardware information (standard user, no administrator rights), with taskbar CPU / memory / network settings built in",
    ),
    (
        "主页面含「端口占用」「系统信息」两个页签：端口表每 2 秒自动刷新；系统信息首次进入时采集系统与硬件信息并支持手动刷新；离开页面或关闭功能后停止采集。",
        "The page has Ports and System info tabs: the port table refreshes every 2 seconds, while system and hardware information is collected on first visit and can be refreshed manually. Collection stops while the page is hidden or the feature is disabled.",
    ),
    ("搜索端口、地址或进程…", "Search port, address or process…"),
    ("刷新端口", "Refresh ports"),
    ("刷新", "Refresh"),
    ("刷新中…", "Refreshing…"),
    ("状态", "State"),
    ("协议", "Protocol"),
    ("占用端口", "Occupied ports"),
    ("全部协议", "All protocols"),
    ("已绑定", "Bound"),
    ("未知进程", "Unknown process"),
    ("读取端口占用失败", "Couldn’t read port usage"),
    ("正在读取端口占用…", "Reading port usage…"),
    (
        "后台采集 TCP / UDP 端口表与所属进程",
        "Collecting TCP / UDP port tables and owning processes in the background",
    ),
    (
        "点击「刷新」重试；该功能仅使用标准用户权限",
        "Click Refresh to retry; this feature only uses standard user permissions",
    ),
    ("暂无端口占用数据", "No port usage data"),
    (
        "点击「刷新」重新采集本机 TCP / UDP 端口",
        "Click Refresh to collect local TCP / UDP ports again",
    ),
    ("没有匹配的端口或进程", "No matching ports or processes"),
    (
        "调整搜索关键词或筛选条件后重试",
        "Try changing the search keywords or filters",
    ),
    ("清除筛选", "Clear filters"),
    ("监听", "Listening"),
    ("正在连接", "Connecting"),
    ("正在接受", "Accepting"),
    ("已连接", "Established"),
    ("正在关闭", "Closing"),
    ("等待关闭", "Close wait"),
    ("等待超时", "Time wait"),
    ("进程", "Process"),
    ("本地地址", "Local address"),
    ("本地端口", "Local port"),
    ("远程地址", "Remote address"),
    ("远程端口", "Remote port"),
    (
        "监听 {listen} · 已连接 {established} · UDP {udp} · 进程 {processes}",
        "Listening {listen} · Established {established} · UDP {udp} · Processes {processes}",
    ),
    ("显示 {shown}/{total}", "Showing {shown}/{total}"),
    ("读取端口占用", "Read port usage"),
    (
        "列出本机进程占用的 TCP / UDP 端口与连接（按状态、协议或关键词筛选）",
        "List TCP / UDP ports and connections owned by local processes (filter by state, protocol or keyword)",
    ),
    (
        "状态筛选：listen / established / all，默认 listen",
        "State filter: listen / established / all, defaults to listen",
    ),
    (
        "协议筛选：all / tcp / udp，默认 all",
        "Protocol filter: all / tcp / udp, defaults to all",
    ),
    ("端口、地址或进程关键词", "Port, address or process keyword"),
    // 文件占用
    ("查看占用", "View locks"),
    ("解除占用", "Release locks"),
    ("正在检查占用…", "Checking file locks…"),
    ("正在解除占用…", "Releasing file locks…"),
    ("未发现占用进程", "No locking processes found"),
    ("对象", "Target"),
    ("请选择一个文件或文件夹", "Select a file or folder first"),
    (
        "无法启动占用检查线程",
        "Could not start the lock check thread",
    ),
    (
        "占用检查线程异常退出",
        "The lock check thread exited unexpectedly",
    ),
    ("无法启动解除占用线程", "Could not start the unlock thread"),
    (
        "目录内文件较多，仅检查了部分文件",
        "The folder has many files; only some were checked",
    ),
    (
        "部分文件无法检查（可能为系统或受保护文件）",
        "Some files could not be checked (system or protected files)",
    ),
    (
        "解除占用将结束以下占用进程，未保存的内容可能丢失；系统或受保护进程可能无法关闭。",
        "Releasing locks will end the following locking processes; unsaved changes may be lost. System or protected processes may not be closable.",
    ),
    ("确认解除占用", "Confirm release"),
    ("重新检查", "Check again"),
    ("应用", "Application"),
    ("服务", "Service"),
    ("资源管理器", "Explorer"),
    ("控制台", "Console"),
    ("关键进程", "Critical process"),
    ("其他", "Other"),
    ("{n} 个项目", "{n} items"),
    (
        "已解除占用：已请求关闭 {n} 个占用进程",
        "Locks released: requested shutdown of {n} locking processes",
    ),
    ("查看文件占用", "Check file locks"),
    (
        "查询占用指定文件或文件夹的进程（Restart Manager，标准用户）",
        "List processes locking the specified files or folders (Restart Manager, standard user)",
    ),
    ("解除文件占用", "Release file locks"),
    (
        "结束占用指定文件或文件夹的进程以解除占用（可能丢失未保存内容，需配置文件开启破坏性工具）",
        "End processes locking the specified files or folders to release locks (unsaved changes may be lost; requires destructive tools enabled in config)",
    ),
    // 系统信息与硬件信息
    ("端口占用", "Ports"),
    ("系统信息", "System info"),
    (
        "查看本机系统与硬件信息（标准用户权限，无需管理员）",
        "Inspect system and hardware information (standard user, no administrator rights)",
    ),
    ("正在读取系统信息…", "Reading system information…"),
    (
        "后台采集系统与硬件信息",
        "Collecting system and hardware information in the background",
    ),
    ("读取系统信息失败", "Couldn’t read system information"),
    (
        "无法启动系统信息采集线程",
        "Could not start the system info thread",
    ),
    (
        "系统信息采集线程异常退出",
        "The system info thread exited unexpectedly",
    ),
    ("系统与运行环境", "System & runtime"),
    ("计算机名", "Computer name"),
    ("当前用户", "Current user"),
    ("操作系统", "Operating system"),
    ("版本", "Version"),
    ("内部版本", "Build"),
    ("系统架构", "System architecture"),
    ("运行时间", "Uptime"),
    ("运行时间 {d} 天 {h} 小时 {m} 分钟", "Uptime {d}d {h}h {m}m"),
    ("运行时间 {h} 小时 {m} 分钟", "Uptime {h}h {m}m"),
    ("运行时间 {m} 分钟", "Uptime {m}m"),
    ("程序版本", "App version"),
    ("处理器", "Processor"),
    ("型号", "Model"),
    ("物理核心", "Physical cores"),
    ("逻辑核心", "Logical cores"),
    ("基准频率", "Base clock"),
    ("架构", "Architecture"),
    ("缓存", "Cache"),
    ("总容量", "Total"),
    ("已用", "Used"),
    ("可用", "Available"),
    ("使用率", "Usage"),
    ("页面文件", "Page file"),
    ("主板与固件", "Motherboard & firmware"),
    ("系统厂商", "System vendor"),
    ("系统型号", "System model"),
    ("系统家族", "System family"),
    ("主板厂商", "Board vendor"),
    ("主板型号", "Board model"),
    ("主板版本", "Board version"),
    ("BIOS 厂商", "BIOS vendor"),
    ("BIOS 版本", "BIOS version"),
    ("BIOS 日期", "BIOS date"),
    ("显卡", "Graphics"),
    ("厂商", "Vendor"),
    ("驱动版本", "Driver version"),
    ("存储设备", "Storage"),
    ("本地磁盘", "Local disk"),
    ("可移动磁盘", "Removable disk"),
    ("网络驱动器", "Network drive"),
    ("光驱", "Optical drive"),
    ("其他磁盘", "Other disk"),
    ("网络适配器", "Network adapters"),
    ("在线", "Online"),
    ("离线", "Offline"),
    ("显示器", "Display"),
    ("主显示器", "Primary display"),
    ("工作区", "Work area"),
    ("系统与硬件信息", "System & hardware info"),
    (
        "返回本机操作系统、CPU、内存、主板固件、显卡、磁盘、网络适配器与显示器信息（标准用户权限）",
        "Return OS, CPU, memory, motherboard/firmware, GPU, disk, network adapter and display information (standard user)",
    ),
    ("安装类型", "Installation type"),
    ("产品 ID", "Product ID"),
    ("固件类型", "Firmware type"),
    ("安全启动", "Secure Boot"),
    ("系统区域", "System locale"),
    ("时区", "Time zone"),
    ("启动时间", "Boot time"),
    ("内存条", "Memory module"),
    ("电源与电池", "Power & battery"),
    ("供电状态", "Power source"),
    ("交流电源", "AC power"),
    ("电池供电", "On battery"),
    ("电池", "Battery"),
    ("未检测到电池", "No battery detected"),
    ("电池电量", "Battery level"),
    ("充电状态", "Charging state"),
    ("充电中", "Charging"),
    ("未充电", "Not charging"),
    ("预计剩余续航", "Estimated remaining"),
    ("音频设备", "Audio devices"),
    ("播放设备", "Playback devices"),
    ("录音设备", "Recording devices"),
    ("{p} 核心 · {l} 线程", "{p} cores · {l} threads"),
    ("加入关联", "Add association"),
    ("移到回收站", "Move to Recycle Bin"),
    ("继续上次复制", "Resume last copy"),
    ("正在处理…", "Working…"),
    ("文件操作", "File operation"),
    ("正在{label}…", "Working: {label}…"),
    ("正在加载系统菜单…", "Loading system menu…"),
    ("加入关联…", "Add association…"),
    ("系统菜单", "System menu"),
    ("当前关联", "Current"),
    ("文件名", "File name"),
    (
        "扩展名与生效状态可在「设置 → 关联」中管理",
        "Extensions and defaults can be managed in Settings → Associations",
    ),
    ("刷新系统注册失败", "Failed to refresh system registration"),
    (
        "已添加 .{ext} 并设为默认打开方式",
        "Added .{ext} and set as default",
    ),
    (
        "已添加 .{ext}，但 Windows 默认应用未替换；可在「设置 → 关联」或系统默认应用中调整",
        "Added .{ext}, but the Windows default app was not replaced; adjust it in Settings → Associations or Windows Default apps",
    ),
    (
        "已添加 .{ext}，但写入默认关联失败：{err}",
        "Added .{ext}, but writing the default association failed: {err}",
    ),
    (
        "选择打开功能，之后双击 .{ext} 文件将由该功能打开",
        "Choose an open mode; double-clicking .{ext} files will then open with that feature",
    ),
    ("{d} 天 {h} 小时 {m} 分钟", "{d}d {h}h {m}m"),
    ("{h} 小时 {m} 分钟", "{h}h {m}m"),
    ("{m} 分钟", "{m}m"),
];
