//! AI 控制本软件的统一工具注册表、配置门禁、权限与执行器。
//!
//! 工具定义采用 MCP 风格 JSON Schema；破坏性工具默认不暴露，只有用户在
//! `%APPDATA%/omall/ai_tools.json` 中手动设置 `"allow_destructive": true` 后才可用。

use std::collections::HashSet;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use gpui_kit::prelude::*;
use gpui_kit::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::ai::{ToolCall, ToolSpec};
use crate::app::Omall;
use crate::prefs::Prefs;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Risk {
    Read,
    Write,
    Destructive,
    External,
}

impl Risk {
    pub fn label(self) -> &'static str {
        match self {
            Risk::Read => "只读",
            Risk::Write => "写入",
            Risk::Destructive => "破坏性",
            Risk::External => "外部操作",
        }
    }

    pub fn requires_config(self) -> bool {
        self == Risk::Destructive
    }
}

#[derive(Clone, Debug)]
pub struct ToolDef {
    pub name: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub risk: Risk,
    pub schema: Value,
}

impl ToolDef {
    pub fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: self.name.to_string(),
            description: format!("{}：{}", self.title, self.description),
            parameters: self.schema.clone(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ToolConfig {
    #[serde(default)]
    pub allow_destructive: bool,
    #[serde(default)]
    pub auto_allow_readonly: bool,
    #[serde(default = "default_max_rounds")]
    pub max_rounds: u32,
    #[serde(default)]
    pub disabled_tools: Vec<String>,
    /// AI 写类工具允许操作的根目录；为空时默认仅允许当前用户主目录。
    #[serde(default)]
    pub write_roots: Vec<String>,
}

fn default_max_rounds() -> u32 {
    8
}

impl Default for ToolConfig {
    fn default() -> Self {
        Self {
            allow_destructive: false,
            auto_allow_readonly: false,
            max_rounds: default_max_rounds(),
            disabled_tools: Vec::new(),
            write_roots: Vec::new(),
        }
    }
}

pub fn config_path() -> PathBuf {
    Prefs::dir().join("ai_tools.json")
}

pub fn permissions_path() -> PathBuf {
    Prefs::dir().join("ai_permissions.json")
}

/// 读取工具配置；文件不存在时写入默认配置（破坏性工具关闭），方便用户手动编辑开启。
pub fn load_config() -> ToolConfig {
    let path = config_path();
    if let Ok(text) = std::fs::read_to_string(&path) {
        if let Ok(cfg) = serde_json::from_str::<ToolConfig>(&text) {
            return cfg;
        }
        return ToolConfig::default();
    }
    let cfg = ToolConfig::default();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(text) = serde_json::to_string_pretty(&cfg) {
        let _ = std::fs::write(&path, text);
    }
    cfg
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct PermissionStore {
    #[serde(default)]
    always: Vec<String>,
}

pub fn load_always_allowed() -> HashSet<String> {
    std::fs::read_to_string(permissions_path())
        .ok()
        .and_then(|t| serde_json::from_str::<PermissionStore>(&t).ok())
        .map(|s| s.always.into_iter().collect())
        .unwrap_or_default()
}

/// 会话级「允许所有只读工具」标记（存入 `session_allowed`，不落盘）。
pub const READ_SESSION_ALL: &str = "*read_only*";

/// 保存工具配置（保持其它字段不变，写入 `ai_tools.json`）。
pub fn save_config(cfg: &ToolConfig) {
    let path = config_path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(text) = serde_json::to_string_pretty(cfg) {
        let _ = std::fs::write(&path, text);
    }
}

/// 设置「只读工具自动允许」：开启后所有只读工具不再逐条弹授权（写入/外部/破坏性仍需确认）。
pub fn set_auto_allow_readonly(enabled: bool) {
    let mut cfg = load_config();
    cfg.auto_allow_readonly = enabled;
    save_config(&cfg);
}

/// 设置单条消息内的工具调用轮次上限（1–32，默认 8）。
pub fn set_max_rounds(rounds: u32) {
    let mut cfg = load_config();
    cfg.max_rounds = rounds.clamp(1, 32);
    save_config(&cfg);
}

pub fn add_always_allowed(tool: &str) {
    let mut store = PermissionStore {
        always: load_always_allowed().into_iter().collect(),
    };
    if !store.always.iter().any(|t| t == tool) {
        store.always.push(tool.to_string());
    }
    store.always.sort();
    if let Some(dir) = permissions_path().parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(text) = serde_json::to_string_pretty(&store) {
        let _ = std::fs::write(permissions_path(), text);
    }
}

#[derive(Clone)]
pub struct PendingToolApproval {
    pub call: ToolCall,
    pub title: &'static str,
    pub description: &'static str,
    pub summary: String,
    pub risk: Risk,
}

macro_rules! tool {
    ($name:literal, $title:literal, $desc:literal, $risk:ident, $schema:expr) => {
        ToolDef {
            name: $name,
            title: $title,
            description: $desc,
            risk: Risk::$risk,
            schema: $schema,
        }
    };
}

fn schema(properties: Value, required: &[&str]) -> Value {
    json!({
        "type": "object",
        "properties": properties,
        "required": required,
        "additionalProperties": false,
    })
}

fn s(desc: &str) -> Value {
    json!({"type": "string", "description": desc})
}

fn b(desc: &str) -> Value {
    json!({"type": "boolean", "description": desc})
}

fn n(desc: &str) -> Value {
    json!({"type": "number", "description": desc})
}

fn arr(desc: &str) -> Value {
    json!({"type": "array", "items": {"type": "string"}, "description": desc})
}

/// 共享的静态工具表：schema 为手写 JSON，避免每次查找/列工具时重复构建。
fn tools_static() -> &'static Vec<ToolDef> {
    static TOOLS: std::sync::OnceLock<Vec<ToolDef>> = std::sync::OnceLock::new();
    TOOLS.get_or_init(all_tools)
}

/// 清理类工具摘要（供清理页「AI 接口」面板展示）：(名称, 权限标签, 说明)。
pub fn clean_tool_listing() -> Vec<(&'static str, &'static str, &'static str)> {
    tools_static()
        .iter()
        .filter(|t| t.name.starts_with("clean."))
        .map(|t| (t.name, t.risk.label(), t.description))
        .collect()
}

/// 全部工具定义（未过滤配置）。
pub fn all_tools() -> Vec<ToolDef> {
    vec![
        // ---- 应用与窗口 ----
        tool!(
            "app.get_state",
            "获取应用状态",
            "返回当前标签、文件及功能开关状态",
            Read,
            schema(json!({}), &[])
        ),
        tool!(
            "app.open_path",
            "打开路径",
            "用 omall 打开文件或进入目录",
            Read,
            schema(json!({"path": s("文件或目录绝对路径")}), &["path"])
        ),
        tool!(
            "app.open_url",
            "打开外部链接",
            "使用系统默认浏览器打开 URL",
            External,
            schema(json!({"url": s("完整 URL")}), &["url"])
        ),
        tool!(
            "app.show_tab",
            "切换功能页",
            "切换到指定功能页面",
            Read,
            schema(
                json!({"tab": {"type": "string", "enum": ["files","download","ai","clean","monitor","notes","clipboard","desktop","recommend","browser","settings","image","text","markdown","office","archive","media"]}}),
                &["tab"]
            )
        ),
        tool!(
            "app.minimize_window",
            "最小化主窗口",
            "最小化 omall 主窗口",
            Write,
            schema(json!({}), &[])
        ),
        tool!(
            "app.quit",
            "退出应用",
            "退出 omall（请先确保无未保存操作）",
            Write,
            schema(json!({}), &[])
        ),
        tool!(
            "app.get_history",
            "读取文件历史",
            "返回最近打开的文件历史记录",
            Read,
            schema(
                json!({"limit": {"type": "integer", "description": "最多返回条数，默认 30"}}),
                &[]
            )
        ),
        // ---- 文件管理 ----
        tool!(
            "files.list",
            "列出目录",
            "列出目录中的文件与文件夹",
            Read,
            schema(
                json!({"path": s("目录路径"), "show_hidden": b("是否显示隐藏文件")}),
                &["path"]
            )
        ),
        tool!(
            "files.stat",
            "文件属性",
            "读取路径元数据（存在、大小、是否目录、修改时间）",
            Read,
            schema(json!({"path": s("路径")}), &["path"])
        ),
        tool!(
            "files.search",
            "搜索文件",
            "按文件名/扩展名/类型/大小/内容等条件递归搜索目录",
            Read,
            schema(
                json!({"dir": s("搜索根目录"), "query": s("搜索表达式"), "show_hidden": b("是否包含隐藏项"), "limit": {"type": "integer", "description": "最多返回条数，默认 50"}}),
                &["dir", "query"]
            )
        ),
        tool!(
            "files.mkdir",
            "新建文件夹",
            "在指定目录下新建文件夹",
            Write,
            schema(
                json!({"dir": s("父目录"), "name": s("新文件夹名称")}),
                &["dir", "name"]
            )
        ),
        tool!(
            "files.rename",
            "单文件重命名",
            "重命名单个文件或文件夹",
            Write,
            schema(
                json!({"path": s("原路径"), "new_name": s("新名称（不含路径）")}),
                &["path", "new_name"]
            )
        ),
        tool!(
            "files.rename_batch",
            "批量重命名",
            "按给定映射批量重命名多个文件；支持 dry_run 预览",
            Write,
            schema(
                json!({"items": {"type": "array", "items": {"type": "object", "properties": {"path": {"type": "string"}, "new_name": {"type": "string"}}, "required": ["path", "new_name"], "additionalProperties": false}}, "dry_run": b("仅预览不执行")}),
                &["items"]
            )
        ),
        tool!(
            "files.copy",
            "复制文件",
            "将文件/文件夹复制到目标目录",
            Write,
            schema(
                json!({"sources": arr("源路径列表"), "dest_dir": s("目标目录")}),
                &["sources", "dest_dir"]
            )
        ),
        tool!(
            "files.move",
            "移动文件",
            "将文件/文件夹移动到目标目录",
            Write,
            schema(
                json!({"sources": arr("源路径列表"), "dest_dir": s("目标目录")}),
                &["sources", "dest_dir"]
            )
        ),
        tool!(
            "files.delete",
            "删除到回收站",
            "将路径移入回收站（可恢复）",
            Write,
            schema(json!({"paths": arr("待删除路径列表")}), &["paths"])
        ),
        tool!(
            "files.delete_permanent",
            "永久删除",
            "永久删除文件/文件夹（不可恢复，需配置文件开启破坏性工具）",
            Destructive,
            schema(json!({"paths": arr("待永久删除路径列表")}), &["paths"])
        ),
        tool!(
            "files.recycle_list",
            "列出回收站",
            "列出当前回收站项目",
            Read,
            schema(json!({}), &[])
        ),
        tool!(
            "files.recycle_restore",
            "还原回收站项",
            "按 original_path 或 name 还原回收站项目",
            Write,
            schema(json!({"name": s("原文件名/路径匹配关键字")}), &["name"])
        ),
        tool!(
            "files.recycle_empty",
            "清空回收站",
            "永久清空回收站（需配置文件开启破坏性工具）",
            Destructive,
            schema(json!({}), &[])
        ),
        tool!(
            "files.favorite_list",
            "列出收藏夹",
            "读取文件管理收藏夹",
            Read,
            schema(json!({}), &[])
        ),
        tool!(
            "files.favorite_add",
            "加入收藏夹",
            "将目录加入文件管理收藏夹",
            Write,
            schema(json!({"path": s("目录路径")}), &["path"])
        ),
        tool!(
            "files.favorite_remove",
            "移出收藏夹",
            "从收藏夹移除目录",
            Write,
            schema(json!({"path": s("目录路径")}), &["path"])
        ),
        tool!(
            "files.reveal",
            "在资源管理器显示",
            "打开资源管理器并选中路径",
            External,
            schema(json!({"path": s("路径")}), &["path"])
        ),
        tool!(
            "files.open_terminal",
            "在终端打开目录",
            "在目录中打开系统终端",
            External,
            schema(json!({"dir": s("目录路径")}), &["dir"])
        ),
        tool!(
            "files.lockers",
            "查看文件占用",
            "查询占用指定文件或文件夹的进程（Restart Manager，标准用户）",
            Read,
            schema(json!({"paths": arr("文件或文件夹路径列表")}), &["paths"])
        ),
        tool!(
            "files.unlock",
            "解除文件占用",
            "结束占用指定文件或文件夹的进程以解除占用（可能丢失未保存内容，需配置文件开启破坏性工具）",
            Destructive,
            schema(json!({"paths": arr("文件或文件夹路径列表")}), &["paths"])
        ),
        // ---- 图像 / PDF ----
        tool!(
            "image.open",
            "打开图片/PDF",
            "打开图片或 PDF 文件并切换到图像视图",
            Read,
            schema(json!({"path": s("文件路径")}), &["path"])
        ),
        tool!(
            "image.prev",
            "上一张",
            "查看同级目录上一张图片/PDF 页",
            Read,
            schema(json!({}), &[])
        ),
        tool!(
            "image.next",
            "下一张",
            "查看同级目录下一张图片/PDF 页",
            Read,
            schema(json!({}), &[])
        ),
        tool!(
            "image.zoom_in",
            "放大图片",
            "放大当前图片/PDF 显示",
            Read,
            schema(json!({}), &[])
        ),
        tool!(
            "image.zoom_out",
            "缩小图片",
            "缩小当前图片/PDF 显示",
            Read,
            schema(json!({}), &[])
        ),
        tool!(
            "image.fit",
            "适应窗口",
            "当前图片/PDF 适应窗口大小",
            Read,
            schema(json!({}), &[])
        ),
        tool!(
            "image.rotate",
            "旋转图片",
            "顺时针旋转当前图片",
            Read,
            schema(json!({}), &[])
        ),
        tool!(
            "image.set_wallpaper",
            "设为桌面壁纸",
            "将当前图片设为 Windows 桌面壁纸",
            External,
            schema(json!({}), &[])
        ),
        // ---- 文本 / Markdown / Office ----
        tool!(
            "text.open",
            "打开文本",
            "用文本查看器打开文件",
            Read,
            schema(json!({"path": s("文本文件路径")}), &["path"])
        ),
        tool!(
            "text.read",
            "读取文本",
            "读取文本文件内容（限制返回长度）",
            Read,
            schema(
                json!({"path": s("文件路径"), "max_chars": {"type": "integer", "description": "最多字符数，默认 200000"}}),
                &["path"]
            )
        ),
        tool!(
            "text.write",
            "写入文本",
            "覆盖写入文本文件",
            Write,
            schema(
                json!({"path": s("文件路径"), "content": s("完整文本内容")}),
                &["path", "content"]
            )
        ),
        tool!(
            "text.save",
            "保存当前文本",
            "保存当前已打开的文本编辑器文件",
            Write,
            schema(json!({}), &[])
        ),
        tool!(
            "markdown.open",
            "打开 Markdown",
            "用 Markdown 视图打开文件",
            Read,
            schema(json!({"path": s("Markdown 文件路径")}), &["path"])
        ),
        tool!(
            "markdown.read",
            "读取 Markdown",
            "读取 Markdown 源文本",
            Read,
            schema(json!({"path": s("文件路径")}), &["path"])
        ),
        tool!(
            "markdown.write",
            "写入 Markdown",
            "覆盖写入 Markdown 文件",
            Write,
            schema(
                json!({"path": s("Markdown 路径"), "content": s("完整 Markdown 内容")}),
                &["path", "content"]
            )
        ),
        tool!(
            "markdown.save",
            "保存当前 Markdown",
            "保存当前已打开的 Markdown 文件",
            Write,
            schema(json!({}), &[])
        ),
        tool!(
            "office.open",
            "打开 Office 预览",
            "打开 DOCX/XLSX/PPTX 预览",
            Read,
            schema(json!({"path": s("Office 文件路径")}), &["path"])
        ),
        // ---- 压缩包 ----
        tool!(
            "archive.list",
            "列出压缩包",
            "列出压缩包内条目",
            Read,
            schema(
                json!({"path": s("压缩包路径"), "password": s("可选密码")}),
                &["path"]
            )
        ),
        tool!(
            "archive.extract_all",
            "解压全部",
            "解压压缩包全部内容到目标目录",
            Write,
            schema(
                json!({"path": s("压缩包路径"), "dest": s("解压目标目录")}),
                &["path", "dest"]
            )
        ),
        tool!(
            "archive.extract_entry",
            "解压指定条目",
            "解压压缩包内指定条目到目标目录",
            Write,
            schema(
                json!({"path": s("压缩包路径"), "dest": s("目标目录"), "entry": s("条目名")}),
                &["path", "dest", "entry"]
            )
        ),
        tool!(
            "archive.create",
            "新建压缩包",
            "将多个文件/文件夹压缩为 ZIP / RAR / 7Z / TAR 系列 / 单流压缩（按输出扩展名）",
            Write,
            schema(
                json!({"output": s("输出压缩包路径"), "sources": arr("源路径列表"), "password": s("可选密码（仅 ZIP/RAR）")}),
                &["output", "sources"]
            )
        ),
        tool!(
            "archive.search",
            "包内搜索",
            "不解压全包，按文本内容搜索压缩包内条目",
            Read,
            schema(
                json!({"path": s("压缩包路径"), "query": s("搜索文本"), "case_insensitive": b("是否忽略大小写"), "include": s("可选文件名通配符/子串过滤"), "password": s("可选密码")}),
                &["path", "query"]
            )
        ),
        tool!(
            "archive.test",
            "测试压缩包",
            "逐条目读取校验压缩包完整性",
            Read,
            schema(
                json!({"path": s("压缩包路径"), "password": s("可选密码")}),
                &["path"]
            )
        ),
        tool!(
            "archive.hash",
            "压缩包哈希清单",
            "计算压缩包内每个文件的 SHA-256 / SHA-1 / CRC32",
            Read,
            schema(
                json!({"path": s("压缩包路径"), "algorithm": s("sha256 | sha1 | crc32"), "password": s("可选密码")}),
                &["path"]
            )
        ),
        tool!(
            "archive.diff",
            "对比压缩包",
            "比较两个压缩包条目差异，文本条目附带基础 unified patch",
            Read,
            schema(
                json!({"left": s("左侧压缩包路径"), "right": s("右侧压缩包路径"), "password": s("可选密码")}),
                &["left", "right"]
            )
        ),
        tool!(
            "archive.add",
            "向压缩包添加文件",
            "向已有压缩包追加文件或文件夹",
            Write,
            schema(
                json!({"path": s("压缩包路径"), "sources": arr("待添加源路径列表"), "password": s("可选密码")}),
                &["path", "sources"]
            )
        ),
        tool!(
            "archive.remove",
            "删除压缩包内条目",
            "从压缩包移除指定文件/文件夹条目",
            Write,
            schema(
                json!({"path": s("压缩包路径"), "entries": arr("要移除的条目名列表")}),
                &["path", "entries"]
            )
        ),
        tool!(
            "archive.rename",
            "重命名压缩包内条目",
            "重命名或移动压缩包内条目",
            Write,
            schema(
                json!({"path": s("压缩包路径"), "from": s("原条目路径"), "to": s("新条目路径")}),
                &["path", "from", "to"]
            )
        ),
        tool!(
            "archive.convert",
            "转换压缩包格式",
            "把压缩包转换成由输出扩展名决定的新格式",
            Write,
            schema(
                json!({"source": s("源压缩包路径"), "output": s("输出压缩包路径"), "password": s("输出 ZIP/RAR 可选密码")}),
                &["source", "output"]
            )
        ),
        // ---- 音视频 ----
        tool!(
            "media.open",
            "打开媒体",
            "用内置播放器打开音视频文件",
            Read,
            schema(json!({"path": s("媒体文件路径")}), &["path"])
        ),
        tool!(
            "media.toggle_play",
            "播放/暂停",
            "切换媒体播放状态",
            Read,
            schema(json!({}), &[])
        ),
        tool!(
            "media.stop",
            "停止播放",
            "停止当前媒体",
            Read,
            schema(json!({}), &[])
        ),
        tool!(
            "media.set_volume",
            "设置音量",
            "设置媒体音量（0-100）",
            Write,
            schema(json!({"volume": n("音量 0-100")}), &["volume"])
        ),
        tool!(
            "media.set_speed",
            "设置倍速",
            "设置播放倍速（0.5-2.0）",
            Write,
            schema(json!({"speed": n("倍速 0.5-2.0")}), &["speed"])
        ),
        tool!(
            "media.load_subtitle",
            "加载字幕",
            "为当前媒体加载外挂字幕文件",
            Read,
            schema(json!({"path": s("字幕文件路径")}), &["path"])
        ),
        // ---- 下载 ----
        tool!(
            "download.list",
            "列出下载任务",
            "返回下载任务列表与进度",
            Read,
            schema(json!({}), &[])
        ),
        tool!(
            "download.add_url",
            "添加下载",
            "添加 HTTP/HLS/m3u8/磁力/种子路径下载任务",
            External,
            schema(
                json!({"source": s("下载链接或 .torrent 路径"), "save_dir": s("可选保存目录")}),
                &["source"]
            )
        ),
        tool!(
            "download.pause",
            "暂停下载",
            "暂停指定任务",
            Write,
            schema(
                json!({"id": {"type": "integer", "description": "任务 ID"}}),
                &["id"]
            )
        ),
        tool!(
            "download.resume",
            "继续下载",
            "继续指定任务",
            Write,
            schema(
                json!({"id": {"type": "integer", "description": "任务 ID"}}),
                &["id"]
            )
        ),
        tool!(
            "download.stop",
            "停止下载",
            "停止指定任务",
            Write,
            schema(
                json!({"id": {"type": "integer", "description": "任务 ID"}}),
                &["id"]
            )
        ),
        tool!(
            "download.remove",
            "移除任务",
            "从列表移除指定任务（保留已下载文件）",
            Write,
            schema(
                json!({"id": {"type": "integer", "description": "任务 ID"}}),
                &["id"]
            )
        ),
        tool!(
            "download.delete_files",
            "删除任务及文件",
            "删除任务并删除已下载文件（需配置文件开启破坏性工具）",
            Destructive,
            schema(
                json!({"id": {"type": "integer", "description": "任务 ID"}}),
                &["id"]
            )
        ),
        tool!(
            "download.pause_all",
            "全部暂停",
            "暂停全部下载任务",
            Write,
            schema(json!({}), &[])
        ),
        tool!(
            "download.resume_all",
            "全部继续",
            "继续全部下载任务",
            Write,
            schema(json!({}), &[])
        ),
        tool!(
            "download.set_speed_limit",
            "设置限速",
            "设置全局限速；0 表示不限速",
            Write,
            schema(
                json!({"bytes_per_sec": {"type": "integer", "description": "每秒字节数，0 不限速"}}),
                &["bytes_per_sec"]
            )
        ),
        // ---- 记事本 ----
        tool!(
            "notes.list",
            "列出笔记",
            "递归列出记事本目录文件",
            Read,
            schema(json!({}), &[])
        ),
        tool!(
            "notes.read",
            "读取笔记",
            "读取笔记文件内容",
            Read,
            schema(json!({"path": s("笔记相对路径或绝对路径")}), &["path"])
        ),
        tool!(
            "notes.create",
            "新建笔记",
            "在记事本目录新建 Markdown 笔记",
            Write,
            schema(
                json!({"name": s("文件名（可省略 .md）"), "content": s("初始内容")}),
                &["name"]
            )
        ),
        tool!(
            "notes.write",
            "写入笔记",
            "覆盖写入笔记文件",
            Write,
            schema(
                json!({"path": s("笔记相对/绝对路径"), "content": s("完整内容")}),
                &["path", "content"]
            )
        ),
        tool!(
            "notes.append",
            "追加笔记",
            "向笔记文件追加内容",
            Write,
            schema(
                json!({"path": s("笔记路径"), "content": s("追加内容")}),
                &["path", "content"]
            )
        ),
        tool!(
            "notes.rename",
            "重命名笔记",
            "重命名/移动笔记文件或文件夹",
            Write,
            schema(
                json!({"path": s("原路径"), "new_name": s("新名称")}),
                &["path", "new_name"]
            )
        ),
        tool!(
            "notes.mkdir",
            "新建笔记文件夹",
            "在笔记目录创建子文件夹",
            Write,
            schema(json!({"name": s("文件夹相对路径")}), &["name"])
        ),
        tool!(
            "notes.delete",
            "删除笔记",
            "删除笔记文件或文件夹（不可恢复，需配置文件开启破坏性工具）",
            Destructive,
            schema(json!({"path": s("笔记路径")}), &["path"])
        ),
        // ---- 剪贴板 ----
        tool!(
            "clipboard.list",
            "列出剪贴板",
            "返回剪贴板历史条目",
            Read,
            schema(
                json!({"limit": {"type": "integer", "description": "最多条数，默认 50"}}),
                &[]
            )
        ),
        tool!(
            "clipboard.get",
            "读取剪贴板条目",
            "按 hash 获取剪贴板条目详情",
            Read,
            schema(json!({"hash": s("条目 hash")}), &["hash"])
        ),
        tool!(
            "clipboard.copy",
            "复制剪贴板条目",
            "将指定历史条目写回系统剪贴板",
            Write,
            schema(json!({"hash": s("条目 hash")}), &["hash"])
        ),
        tool!(
            "clipboard.pin",
            "置顶/取消置顶",
            "置顶或取消置顶剪贴板条目",
            Write,
            schema(
                json!({"hash": s("条目 hash"), "pinned": b("是否置顶")}),
                &["hash", "pinned"]
            )
        ),
        tool!(
            "clipboard.delete",
            "删除剪贴板条目",
            "删除指定剪贴板历史条目",
            Write,
            schema(json!({"hash": s("条目 hash")}), &["hash"])
        ),
        tool!(
            "clipboard.clear",
            "清空剪贴板历史",
            "清空全部剪贴板历史（需配置文件开启破坏性工具）",
            Destructive,
            schema(json!({}), &[])
        ),
        tool!(
            "clipboard.pause",
            "暂停剪贴板监听",
            "暂停剪贴板监听",
            Write,
            schema(json!({}), &[])
        ),
        tool!(
            "clipboard.resume",
            "恢复剪贴板监听",
            "恢复剪贴板监听",
            Write,
            schema(json!({}), &[])
        ),
        // ---- 桌面整理 ----
        tool!(
            "desktop.status",
            "桌面整理状态",
            "返回桌面整理配置、栅栏与图标状态",
            Read,
            schema(json!({}), &[])
        ),
        tool!(
            "desktop.list_fences",
            "列出栅栏",
            "列出所有栅栏配置",
            Read,
            schema(json!({}), &[])
        ),
        tool!(
            "desktop.create_fence",
            "新建栅栏",
            "创建虚拟/文件夹/智能栅栏",
            Write,
            schema(
                json!({
                    "title": s("标题"),
                    "kind": {"type": "string", "enum": ["virtual","folder","smart","desktop"]},
                    "folder": s("文件夹门户目录（kind=folder 时）"),
                    "x": n("X"), "y": n("Y"), "w": n("宽"), "h": n("高")
                }),
                &["title"]
            )
        ),
        tool!(
            "desktop.update_fence",
            "修改栅栏",
            "修改栅栏标题、位置尺寸、视图、透明度、锁定、收起、可见等",
            Write,
            schema(
                json!({
                    "id": {"type": "integer"},
                    "title": s("标题"), "visible": b("显示"), "rolled": b("收起"), "locked": b("锁定"),
                    "x": n("X"), "y": n("Y"), "w": n("宽"), "h": n("高"),
                    "view": {"type": "string", "enum": ["list","icons","details"]},
                    "sort": {"type": "string", "enum": ["name","modified","size","kind"]},
                    "ascending": b("升序"), "opacity": n("0.2-1.0"), "icon_size": {"type": "integer"},
                    "color": s("可选 #rrggbb"), "folder": s("文件夹门户目录")
                }),
                &["id"]
            )
        ),
        tool!(
            "desktop.delete_fence",
            "删除栅栏",
            "删除指定栅栏（需配置文件开启破坏性工具）",
            Destructive,
            schema(json!({"id": {"type": "integer"}}), &["id"])
        ),
        tool!(
            "desktop.move_items",
            "移入栅栏",
            "把桌面项移动并归属到指定虚拟栅栏",
            Write,
            schema(
                json!({"paths": arr("文件路径列表"), "fence_id": {"type": "integer"}}),
                &["paths", "fence_id"]
            )
        ),
        tool!(
            "desktop.move_to_desktop",
            "移回桌面",
            "取消虚拟栅栏归属，固定归入桌面栅栏",
            Write,
            schema(json!({"paths": arr("文件路径列表")}), &["paths"])
        ),
        tool!(
            "desktop.apply_rules",
            "应用整理规则",
            "立即按规则整理桌面项",
            Write,
            schema(json!({}), &[])
        ),
        tool!(
            "desktop.icons.list",
            "列出真实桌面图标",
            "读取 Windows 真实桌面图标名称、屏幕坐标、所在显示器与显示器工作区（不依赖栅栏）",
            Read,
            schema(json!({}), &[])
        ),
        tool!(
            "desktop.icons.grid",
            "整理真实桌面图标为网格",
            "按网格重新排版 Windows 真实桌面图标，可按显示器分组、指定列数/间距/边距/排序",
            Write,
            schema(
                json!({
                    "columns": {"type": "integer", "description": "可选列数"},
                    "spacing_x": {"type": "integer", "description": "横向间距像素"},
                    "spacing_y": {"type": "integer", "description": "纵向间距像素"},
                    "margin": {"type": "integer", "description": "工作区边距像素"},
                    "monitor": s("可选显示器 id / primary"),
                    "sort": {"type": "string", "enum": ["name", "kind", "current"]},
                    "dry_run": b("仅计算坐标不实际移动")
                }),
                &[]
            )
        ),
        tool!(
            "desktop.icons.pattern",
            "真实桌面图标图案排版",
            "把 Windows 真实桌面图标排成 heart / star / circle / spiral / wave / text 图案",
            Write,
            schema(
                json!({
                    "pattern": {"type": "string", "enum": ["heart", "star", "circle", "spiral", "wave", "text"]},
                    "text": s("pattern=text 时的内容（A-Z、0-9、空格）"),
                    "spacing_x": {"type": "integer", "description": "图标横向间距"},
                    "spacing_y": {"type": "integer", "description": "图标纵向间距"},
                    "margin": {"type": "integer", "description": "工作区边距"},
                    "monitor": s("目标显示器 id / primary，默认主显示器"),
                    "dry_run": b("仅计算坐标不实际移动")
                }),
                &["pattern"]
            )
        ),
        tool!(
            "desktop.icons.apply",
            "按坐标排版真实桌面图标",
            "按 图标名 → 屏幕坐标 自定义布局 Windows 真实桌面图标（坐标单位为屏幕物理像素，与 list 返回的 screen_x/screen_y 一致）",
            Write,
            schema(
                json!({
                    "positions": {"type": "array", "description": "坐标列表", "items": {"type": "object", "properties": {"name": {"type": "string"}, "x": {"type": "number"}, "y": {"type": "number"}}, "required": ["name", "x", "y"], "additionalProperties": false}},
                    "dry_run": b("仅校验不实际移动")
                }),
                &["positions"]
            )
        ),
        tool!(
            "desktop.icons.history",
            "列出桌面图标布局历史",
            "列出每次排版前自动保存的 Windows 桌面图标布局历史快照（含 id、时间、操作和图标数）",
            Read,
            schema(json!({}), &[])
        ),
        tool!(
            "desktop.icons.restore",
            "恢复真实桌面图标布局",
            "恢复上一次排版前保存的布局；传 snapshot 可恢复任意历史快照",
            Write,
            schema(
                json!({
                    "snapshot": s("可选历史快照 id（先用 desktop.icons.history 获取），留空恢复上一次排版前布局")
                }),
                &[]
            )
        ),
        tool!(
            "desktop.list_rules",
            "列出整理规则",
            "列出自动整理规则",
            Read,
            schema(json!({}), &[])
        ),
        tool!(
            "desktop.add_rule",
            "新增整理规则",
            "新增按扩展名/类型/名称/大小匹配的规则",
            Write,
            schema(
                json!({
                    "name": s("规则名"), "target_fence": {"type": "integer"},
                    "ext": arr("扩展名列表"), "kinds": arr("类型列表"),
                    "name_contains": s("名称包含"), "name_glob": s("名称通配符"),
                    "min_size_mb": n("最小 MB"), "max_size_mb": n("最大 MB"),
                    "modified_within_days": {"type": "integer"}
                }),
                &["name", "target_fence"]
            )
        ),
        tool!(
            "desktop.delete_rule",
            "删除整理规则",
            "删除指定规则",
            Write,
            schema(json!({"id": {"type": "integer"}}), &["id"])
        ),
        tool!(
            "desktop.merge_tabs",
            "合并栅栏为标签页",
            "合并两个栅栏到同一标签组",
            Write,
            schema(
                json!({"a": {"type": "integer"}, "b": {"type": "integer"}}),
                &["a", "b"]
            )
        ),
        tool!(
            "desktop.detach_tab",
            "拆出标签页",
            "把栅栏从标签组拆为独立栅栏",
            Write,
            schema(json!({"id": {"type": "integer"}}), &["id"])
        ),
        tool!(
            "desktop.reorder_tabs",
            "调整标签页顺序",
            "在同一标签组内移动栅栏顺序",
            Write,
            schema(
                json!({"dragged": {"type": "integer"}, "target": {"type": "integer"}}),
                &["dragged", "target"]
            )
        ),
        tool!(
            "desktop.show_all",
            "显示全部栅栏",
            "恢复显示所有已配置栅栏",
            Write,
            schema(json!({}), &[])
        ),
        tool!(
            "desktop.hide_all",
            "隐藏全部栅栏",
            "临时隐藏全部桌面栅栏并恢复桌面图标",
            Write,
            schema(json!({}), &[])
        ),
        tool!(
            "desktop.snapshot_save",
            "保存布局快照",
            "保存当前栅栏与归属布局快照",
            Write,
            schema(json!({"name": s("快照名称")}), &["name"])
        ),
        tool!(
            "desktop.snapshot_list",
            "列出布局快照",
            "列出已保存布局快照",
            Read,
            schema(json!({}), &[])
        ),
        tool!(
            "desktop.snapshot_restore",
            "恢复布局快照",
            "恢复到指定快照的栅栏与归属",
            Write,
            schema(json!({"id": s("快照 ID")}), &["id"])
        ),
        tool!(
            "desktop.backup_now",
            "立即备份",
            "生成当日桌面配置备份",
            Write,
            schema(json!({}), &[])
        ),
        // ---- 浏览器 / 小程序 ----
        tool!(
            "browser.open",
            "打开浏览器弹窗",
            "打开或激活内置独立浏览器弹窗",
            Read,
            schema(json!({}), &[])
        ),
        tool!(
            "miniapp.open",
            "打开小程序中心",
            "打开或激活小程序中心（含内置编程工具集与本地静态 HTML 小程序）",
            Read,
            schema(json!({}), &[])
        ),
        // ---- 磁盘清理（选盘扫描 → 空间图 → 置信度清理清单 → 确认清理） ----
        tool!(
            "clean.drives",
            "列出磁盘",
            "列出本机磁盘：盘符、卷标、类型、总容量、已用与可用空间；只读。",
            Read,
            schema(json!({}), &[])
        ),
        tool!(
            "clean.scan_start",
            "开始扫描磁盘",
            "启动空间扫描并生成空间图数据；可传多个盘符合并成一张图。扫描在后台进行，用 clean.scan_status 轮询直到 state=done。",
            Read,
            schema(
                json!({"drives": {"type": "array", "items": {"type": "string"}, "description": "盘符列表，例如 C:、D:；省略则用界面当前勾选的磁盘"}}),
                &[]
            )
        ),
        tool!(
            "clean.scan_status",
            "查询扫描状态",
            "返回扫描状态（idle / scanning / done）、已发现项数、已读取字节、当前路径与耗时。",
            Read,
            schema(json!({}), &[])
        ),
        tool!(
            "clean.treemap",
            "查看空间图",
            "按路径下钻空间图，返回该层最大的 N 个子项（按大小降序），并标明子项是否属于某条清理建议。用于回答「空间被什么占了」。",
            Read,
            schema(
                json!({
                    "path": s("目录绝对路径；省略表示全部已扫描磁盘"),
                    "limit": {"type": "integer", "description": "返回条数，默认 12，范围 1–50"}
                }),
                &[]
            )
        ),
        tool!(
            "clean.analyze",
            "分析可清理项",
            "按当前可删除目录规则（v2，热重载）后台分析清理建议；完成后用 clean.items 查看。",
            Read,
            schema(json!({}), &[])
        ),
        tool!(
            "clean.items",
            "列出清理建议",
            "列出清理建议，已按置信度排序（safe → low → medium → high，同级按大小降序）。分析未完成时 state=analyzing，请稍后重试。",
            Read,
            schema(
                json!({
                    "level": {"type": "string", "enum": ["all", "safe", "low", "medium", "high"], "description": "按置信度筛选，默认 all"},
                    "limit": {"type": "integer", "description": "返回条数，默认 20，范围 1–100"},
                    "include_paths": {"type": "boolean", "description": "是否返回目标路径（最多 20 条），默认 true"}
                }),
                &[]
            )
        ),
        tool!(
            "clean.item_detail",
            "读取清理项详情",
            "读取单条清理建议的完整证据：目标路径、规则来源、置信度依据（why）、删除后影响（impact）、关联软件、默认是否勾选以及 evidence 列表。解释「为什么能删 / 为什么是这个置信度」前必须先调用本工具。",
            Read,
            schema(json!({"id": s("清理项 id（即规则 id，如 browser_cache）")}), &["id"])
        ),
        tool!(
            "clean.select",
            "调整清理篮",
            "勾选 / 取消勾选清理项（只改选择，不删除文件）；返回已选列表与预计释放字节数。",
            Write,
            schema(
                json!({
                    "ids": {"type": "array", "items": {"type": "string"}, "description": "清理项 id 列表"},
                    "selected": b("true 勾选，false 取消勾选")
                }),
                &["ids", "selected"]
            )
        ),
        tool!(
            "clean.plan",
            "查看清理计划",
            "汇总当前清理篮：项数、预计释放字节、永久删除 / 移入回收站的目标数量、各条目生效的处置方式与前 30 条路径。执行清理前必须先调用并向用户展示。",
            Read,
            schema(
                json!({"mode": {"type": "string", "enum": ["auto", "recycle", "permanent"], "description": "auto=按条目建议（缓存永久删除、个人文件移入回收站）；recycle=全部移入回收站；permanent=全部永久删除"}}),
                &[]
            )
        ),
        tool!(
            "clean.run",
            "执行清理",
            "执行清理篮中的项目（不可恢复；默认按条目建议处置）。必须经权限卡确认，且 confirm 必须为 true；只有用户明确要求清理、并已查看 clean.plan 后才可调用。",
            Destructive,
            schema(
                json!({
                    "confirm": b("必须为 true，表示用户已确认"),
                    "mode": {"type": "string", "enum": ["auto", "recycle", "permanent"], "description": "处置方式，默认 auto"}
                }),
                &["confirm"]
            )
        ),
        tool!(
            "clean.cancel",
            "取消并重置清理",
            "取消进行中的扫描 / 分析 / 清理，并清空空间图与清理清单。",
            Write,
            schema(json!({}), &[])
        ),
        tool!(
            "clean.rules",
            "列出自定义清理规则",
            "列出当前生效的可删除目录规则：版本号、每条规则的 id、置信度、启用状态、来源（内置 / 在线 / 用户）与根目录。",
            Read,
            schema(json!({}), &[])
        ),
        tool!(
            "clean.rules_update",
            "重新加载规则包",
            "重新读取内置 + 在线缓存 + 用户覆盖三层规则文件（热重载），返回最新版本与启用状态；解析失败的层会被忽略并写入 warnings。",
            Write,
            schema(json!({}), &[])
        ),
        // ---- 系统 / 监控 / 更新 / 推荐 / 截图录屏 / 设置 ----
        tool!(
            "system.monitor_samples",
            "读取自身监控",
            "读取最近自身 CPU/内存/网络监控样本",
            Read,
            schema(
                json!({"limit": {"type": "integer", "description": "条数，默认 60"}}),
                &[]
            )
        ),
        tool!(
            "system.monitor_clear",
            "清空自身监控",
            "清空运行监控记录（需配置文件开启破坏性工具）",
            Destructive,
            schema(json!({}), &[])
        ),
        tool!(
            "system.ports_list",
            "读取端口占用",
            "列出本机进程占用的 TCP / UDP 端口与连接（按状态、协议或关键词筛选）",
            Read,
            schema(
                json!({
                    "state": s("状态筛选：listen / established / all，默认 listen"),
                    "protocol": s("协议筛选：all / tcp / udp，默认 all"),
                    "query": s("端口、地址或进程关键词")
                }),
                &[]
            )
        ),
        tool!(
            "system.info",
            "系统与硬件信息",
            "返回本机操作系统、CPU、内存、主板固件、显卡、磁盘、网络适配器与显示器信息（标准用户权限）",
            Read,
            schema(json!({}), &[])
        ),
        tool!(
            "system.check_update",
            "检查更新",
            "访问 GitHub Releases 检查新版本",
            External,
            schema(json!({}), &[])
        ),
        tool!(
            "system.recommend_list",
            "软件推荐列表",
            "返回内置软件推荐列表",
            Read,
            schema(json!({}), &[])
        ),
        tool!(
            "system.recommend_open",
            "打开推荐下载页",
            "用系统浏览器打开推荐软件最新版下载页",
            External,
            schema(
                json!({"key": s("推荐项 key，如 ibisoffice/argus/lightc/arke")}),
                &["key"]
            )
        ),
        tool!(
            "system.screenshot",
            "全屏截图",
            "截取当前虚拟屏幕并保存 PNG",
            Write,
            schema(
                json!({"dir": s("可选保存目录，默认配置目录 screenshots")}),
                &[]
            )
        ),
        tool!(
            "system.record_start",
            "开始录屏",
            "开始录制指定物理屏幕区域到 MP4",
            Write,
            schema(
                json!({"x": {"type": "integer"}, "y": {"type": "integer"}, "w": {"type": "integer"}, "h": {"type": "integer"}, "fps": {"type": "integer"}, "bitrate_kbps": {"type": "integer"}, "dir": s("保存目录")}),
                &[]
            )
        ),
        tool!(
            "system.record_stop",
            "停止录屏",
            "停止当前屏幕录制",
            Write,
            schema(json!({}), &[])
        ),
        tool!(
            "system.record_status",
            "录屏状态",
            "返回是否正在录制及最近结果",
            Read,
            schema(json!({}), &[])
        ),
        tool!(
            "settings.get",
            "读取设置",
            "返回常用设置项",
            Read,
            schema(json!({}), &[])
        ),
        tool!(
            "settings.set_theme",
            "设置主题",
            "切换主题预设（light/dark/system/github-light/one-dark/dracula/nord/tokyo-night/monokai/solarized-light）",
            Write,
            schema(json!({"theme": s("主题标识")}), &["theme"])
        ),
        tool!(
            "settings.set_language",
            "设置语言",
            "切换界面语言（system/zh-cn/zh-tw/en）",
            Write,
            schema(json!({"language": s("语言标识")}), &["language"])
        ),
        tool!(
            "settings.clear_cache",
            "清理缓存",
            "清理文件历史与缩略图缓存（需配置文件开启破坏性工具）",
            Destructive,
            schema(json!({}), &[])
        ),
    ]
}

/// 根据配置过滤后的可用工具。
pub fn available_tools(cfg: &ToolConfig) -> Vec<ToolDef> {
    tools_static()
        .iter()
        .filter(|t| {
            if t.risk.requires_config() && !cfg.allow_destructive {
                return false;
            }
            !cfg.disabled_tools.iter().any(|d| d == t.name)
        })
        .cloned()
        .collect()
}

pub fn tool_specs(cfg: &ToolConfig) -> Vec<ToolSpec> {
    available_tools(cfg).iter().map(ToolDef::spec).collect()
}

pub fn find_tool(name: &str) -> Option<ToolDef> {
    tools_static().iter().find(|t| t.name == name).cloned()
}

pub fn can_auto_allow(
    def: &ToolDef,
    cfg: &ToolConfig,
    always: &HashSet<String>,
    session: &HashSet<String>,
) -> bool {
    // 写/外部/破坏性操作涉及任意参数，记忆授权会变成免确认执行任意参数，禁止自动放行。
    if def.risk != Risk::Read {
        return false;
    }
    session.contains(def.name)
        || session.contains(READ_SESSION_ALL)
        || always.contains(def.name)
        || cfg.auto_allow_readonly
}

pub fn summarize_call(def: &ToolDef, args: &Value) -> String {
    let mut parts = Vec::new();
    if let Some(obj) = args.as_object() {
        for (k, v) in obj {
            let text = match v {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            let text: String = text.chars().take(160).collect();
            parts.push(format!("{k}={text}"));
        }
    }
    if parts.is_empty() {
        def.title.to_string()
    } else {
        format!("{} · {}", def.title, parts.join(" · "))
    }
}

/// 基础 JSON Schema 校验：类型、必填、禁止未声明字段。
pub fn validate_args(schema: &Value, value: &Value) -> Result<(), String> {
    validate_value(schema, value, "$")
}

fn validate_value(schema: &Value, value: &Value, path: &str) -> Result<(), String> {
    if let Some(ty) = schema.get("type").and_then(Value::as_str) {
        let ok = match ty {
            "object" => value.is_object(),
            "array" => value.is_array(),
            "string" => value.is_string(),
            "boolean" => value.is_boolean(),
            "number" => value.is_number(),
            "integer" => value.as_i64().is_some() || value.as_u64().is_some(),
            _ => true,
        };
        if !ok {
            return Err(format!("{path} 类型应为 {ty}"));
        }
    }
    if let Some(enum_vals) = schema.get("enum").and_then(Value::as_array)
        && !enum_vals.contains(value)
    {
        return Err(format!("{path} 取值不在允许枚举范围内"));
    }
    if let Some(obj) = value.as_object() {
        let props = schema.get("properties").and_then(Value::as_object);
        if let Some(req) = schema.get("required").and_then(Value::as_array) {
            for r in req {
                if let Some(k) = r.as_str()
                    && !obj.contains_key(k)
                {
                    return Err(format!("缺少必填参数：{k}"));
                }
            }
        }
        if schema.get("additionalProperties").and_then(Value::as_bool) == Some(false)
            && let Some(props) = props
        {
            for k in obj.keys() {
                if !props.contains_key(k) {
                    return Err(format!("未声明的参数：{k}"));
                }
            }
        }
        if let Some(props) = props {
            for (k, v) in obj {
                if let Some(ps) = props.get(k) {
                    validate_value(ps, v, &format!("{path}.{k}"))?;
                }
            }
        }
    }
    if let Some(items) = schema.get("items")
        && let Some(arr) = value.as_array()
    {
        for (i, v) in arr.iter().enumerate() {
            validate_value(items, v, &format!("{path}[{i}]"))?;
        }
    }
    Ok(())
}

fn get_path(v: &Value, key: &str) -> Result<PathBuf, String> {
    let raw = v
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("缺少路径参数：{key}"))?;
    Ok(PathBuf::from(raw))
}

fn paths_arg(v: &Value, key: &str) -> Result<Vec<PathBuf>, String> {
    let arr = v
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| format!("缺少数组参数：{key}"))?;
    let mut out = Vec::new();
    for item in arr {
        let p = item.as_str().map(str::trim).filter(|s| !s.is_empty());
        let Some(p) = p else {
            return Err(format!("{key} 中存在空路径"));
        };
        out.push(PathBuf::from(p));
    }
    Ok(out)
}

fn normalize_lexical(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// 目标路径最深层已存在祖先规范化后的路径（解析符号链接/联接点），不存在的尾部原样追加。
fn canonical_with_tail(path: &Path) -> PathBuf {
    let clean = normalize_lexical(path);
    let mut cur = clean.clone();
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    loop {
        if let Ok(canon) = std::fs::canonicalize(&cur) {
            let mut out = canon;
            for part in tail.iter().rev() {
                out.push(part);
            }
            return out;
        }
        let Some(name) = cur.file_name().map(|n| n.to_os_string()) else {
            return clean;
        };
        tail.push(name);
        if !cur.pop() {
            return clean;
        }
    }
}

fn path_within(root: &Path, cand: &Path) -> bool {
    let key = |p: &Path| {
        p.to_string_lossy()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_lowercase()
    };
    let root = key(root);
    let cand = key(cand);
    !root.is_empty() && (cand == root || cand.starts_with(&format!("{root}\\")))
}

fn same_path(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| {
        p.to_string_lossy()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_lowercase()
    };
    norm(a) == norm(b)
}

pub fn allowed_write_roots(cfg: &ToolConfig) -> Vec<PathBuf> {
    if !cfg.write_roots.is_empty() {
        return cfg
            .write_roots
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .collect();
    }
    std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty())
        .into_iter()
        .collect()
}

fn check_write_path_with(cfg: &ToolConfig, path: &Path) -> Result<(), String> {
    if path.as_os_str().is_empty() {
        return Err("写入路径为空".into());
    }
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|e| format!("无法解析相对路径：{e}"))?
            .join(path)
    };
    let clean = normalize_lexical(&abs);
    if clean.file_name().is_none() {
        return Err(format!("拒绝对根目录直接写入：{}", path.display()));
    }
    let roots = allowed_write_roots(cfg);
    if roots.is_empty() {
        return Err("未配置 AI 允许写入的目录（ai_tools.json 的 write_roots）".into());
    }
    let cand = canonical_with_tail(&clean);
    for root in &roots {
        let root_canon = canonical_with_tail(root);
        if path_within(&root_canon, &cand) {
            if same_path(&root_canon, &cand) {
                return Err(format!(
                    "不允许直接修改 AI 允许目录本身：{}",
                    path.display()
                ));
            }
            return Ok(());
        }
    }
    Err(format!(
        "路径不在 AI 允许写入的目录内：{}（可在 ai_tools.json 的 write_roots 配置允许目录）",
        path.display()
    ))
}

/// 校验 AI 写类工具的目标路径位于允许目录内。
pub fn check_write_path(path: &Path) -> Result<(), String> {
    let cfg = load_config();
    check_write_path_with(&cfg, path)
}

pub fn check_write_paths(paths: &[PathBuf]) -> Result<(), String> {
    let cfg = load_config();
    for path in paths {
        check_write_path_with(&cfg, path)?;
    }
    Ok(())
}

fn lock_desktop(omall: &Omall) -> std::sync::MutexGuard<'_, crate::views::desktop::DesktopRuntime> {
    omall
        .desktop
        .runtime
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

fn note_path(omall: &Omall, raw: &str) -> Result<PathBuf, String> {
    let p = PathBuf::from(raw.trim());
    let path = if p.is_absolute() {
        p
    } else {
        omall.notes.root.join(p)
    };
    let root = omall.notes.root.clone();
    let normalized = path.components().fold(PathBuf::new(), |mut acc, c| {
        match c {
            std::path::Component::ParentDir => {
                acc.pop();
            }
            std::path::Component::CurDir => {}
            other => acc.push(other.as_os_str()),
        }
        acc
    });
    if !normalized.starts_with(&root) {
        return Err("笔记路径必须位于记事本目录内".into());
    }
    Ok(normalized)
}

fn entry_json(e: &crate::files::FileEntry) -> Value {
    json!({
        "name": e.name,
        "path": e.path.to_string_lossy(),
        "is_dir": e.is_dir,
        "size": e.size,
        "ext": e.ext,
        "kind": e.kind,
    })
}

fn fence_value(f: &crate::desktop::model::Fence) -> Value {
    serde_json::to_value(f).unwrap_or(Value::Null)
}

#[allow(unused_variables)]
fn exec_app(
    omall: &mut Omall,
    window: &mut Window,
    cx: &mut Context<Omall>,
    name: &str,
    args: &Value,
) -> Result<Value, String> {
    match name {
        "app.get_state" => Ok(json!({
            "active_tab": omall.active.key(),
            "files_dir": omall.files.location.as_ref().map(|p| p.to_string_lossy().to_string()),
            "downloads": omall.download.tasks.len(),
            "notes_root": omall.notes.root.to_string_lossy(),
            "desktop_fences": lock_desktop(omall).config.fences.len(),
            "version": crate::update::current_version(),
        })),
        "app.open_path" => {
            let path = get_path(args, "path")?;
            if !path.exists() {
                return Err(format!("路径不存在：{}", path.display()));
            }
            if path.is_dir() {
                omall.show_files_tab(window, cx);
                omall.files.open_dir(path.clone(), window, cx);
                cx.notify();
                Ok(json!({"opened": "dir", "path": path.to_string_lossy()}))
            } else {
                omall.route_path(path.clone(), window, cx);
                cx.notify();
                Ok(json!({"opened": "file", "path": path.to_string_lossy()}))
            }
        }
        "app.open_url" => {
            let url = args
                .get("url")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim();
            if !(url.starts_with("http://") || url.starts_with("https://")) {
                return Err("仅支持 http/https URL".into());
            }
            crate::files::shell_execute_async("open", OsStr::new(url))?;
            Ok(json!({"opened": url}))
        }
        "app.show_tab" => {
            let tab = args.get("tab").and_then(Value::as_str).unwrap_or_default();
            match tab {
                "files" => omall.show_files_tab(window, cx),
                "download" => omall.show_download_tab(window, cx),
                "ai" => omall.show_ai_tab(window, cx),
                "clean" => omall.show_clean_tab(window, cx),
                "monitor" => omall.show_monitor_tab(window, cx),
                "notes" => omall.show_notes_tab(window, cx),
                "clipboard" => omall.show_clipboard_tab(window, cx),
                "desktop" => omall.show_desktop_tab(window, cx),
                "recommend" => omall.show_recommend_tab(window, cx),
                "browser" => omall.open_browser_window(window, cx),
                "settings" => {
                    omall.open_settings(window, cx, crate::settings::SettingsTab::General)
                }
                "image" | "text" | "markdown" | "office" | "archive" | "media" => {
                    let Some(kind) = crate::app::Tab::from_key(tab) else {
                        return Err("未知标签".into());
                    };
                    omall.show_tab_by_kind(kind, window, cx);
                }
                _ => return Err(format!("未知标签：{tab}")),
            }
            cx.notify();
            Ok(json!({"shown": tab}))
        }
        "app.minimize_window" => {
            window.minimize_window();
            Ok(json!({"ok": true}))
        }
        "app.quit" => {
            omall.desktop.shutdown();
            cx.quit();
            Ok(json!({"ok": true}))
        }
        "app.get_history" => {
            let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(30) as usize;
            let items: Vec<Value> = omall
                .history
                .entries
                .iter()
                .take(limit)
                .map(|e| {
                    json!({
                        "name": e.name, "path": e.path, "kind": e.kind, "opened_at": e.opened_at
                    })
                })
                .collect();
            Ok(json!({"entries": items}))
        }
        _ => Err(format!("未知工具：{name}")),
    }
}
/// 可能在主线程上长时间阻塞的纯读工具：由 AI 视图放到后台线程执行，避免界面无响应。
pub fn is_slow_tool(name: &str) -> bool {
    matches!(name, "files.search" | "files.list")
}

/// 在后台线程执行慢工具（不访问界面状态）。
pub fn execute_slow_tool(name: &str, args: &Value, cancel: &AtomicBool) -> Result<Value, String> {
    match name {
        "files.search" => files_search_value(args, cancel),
        "files.list" => files_list_value(args),
        _ => Err(format!("不是后台执行工具：{name}")),
    }
}

fn files_list_value(args: &Value) -> Result<Value, String> {
    let path = get_path(args, "path")?;
    let show_hidden = args
        .get("show_hidden")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let entries = crate::files::list_dir(&path, show_hidden)?;
    Ok(json!({
        "path": path.to_string_lossy(),
        "entries": entries.iter().take(1000).map(entry_json).collect::<Vec<_>>(),
        "truncated": entries.len() > 1000,
    }))
}

fn files_search_value(args: &Value, cancel: &AtomicBool) -> Result<Value, String> {
    let dir = get_path(args, "dir")?;
    let query = args
        .get("query")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let show_hidden = args
        .get("show_hidden")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(50) as usize;
    let hits = crate::search::search(
        crate::search::SearchScope::Subfolders,
        Some(&dir),
        query,
        show_hidden,
        cancel,
    );
    let items: Vec<Value> = hits
        .iter()
        .take(limit)
        .map(|h| {
            json!({
                "name": h.name, "path": h.path.to_string_lossy(), "parent": h.parent.to_string_lossy(),
                "is_dir": h.is_dir, "size": h.size, "similar": h.similar,
            })
        })
        .collect();
    Ok(json!({"total": hits.len(), "items": items}))
}

#[allow(unused_variables)]
fn exec_files(
    omall: &mut Omall,
    window: &mut Window,
    cx: &mut Context<Omall>,
    name: &str,
    args: &Value,
) -> Result<Value, String> {
    match name {
        "files.list" => files_list_value(args),
        "files.stat" => {
            let path = get_path(args, "path")?;
            let meta = std::fs::metadata(&path).map_err(|e| format!("读取属性失败：{e}"))?;
            Ok(json!({
                "path": path.to_string_lossy(),
                "exists": true,
                "is_dir": meta.is_dir(),
                "is_file": meta.is_file(),
                "size": meta.len(),
                "modified_unix": meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()),
            }))
        }
        "files.search" => files_search_value(args, &AtomicBool::new(false)),
        "files.mkdir" => {
            let dir = get_path(args, "dir")?;
            let name = args.get("name").and_then(Value::as_str).unwrap_or_default();
            check_write_path(&dir.join(name))?;
            let path = crate::files::create_folder(&dir, name)?;
            Ok(json!({"path": path.to_string_lossy()}))
        }
        "files.rename" => {
            let path = get_path(args, "path")?;
            let new_name = args
                .get("new_name")
                .and_then(Value::as_str)
                .unwrap_or_default();
            check_write_path(&path)?;
            if let Some(parent) = path.parent() {
                check_write_path(&parent.join(new_name))?;
            }
            let newp = crate::files::rename_entry(&path, new_name)?;
            Ok(json!({"from": path.to_string_lossy(), "to": newp.to_string_lossy()}))
        }
        "files.rename_batch" => {
            let items = args
                .get("items")
                .and_then(Value::as_array)
                .ok_or_else(|| "缺少 items".to_string())?;
            let dry_run = args
                .get("dry_run")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let mut done = Vec::new();
            let mut errors = Vec::new();
            for item in items {
                let Some(path) = item.get("path").and_then(Value::as_str) else {
                    errors.push(json!({"error": "缺少 path"}));
                    continue;
                };
                let Some(new_name) = item.get("new_name").and_then(Value::as_str) else {
                    errors.push(json!({"path": path, "error": "缺少 new_name"}));
                    continue;
                };
                let src = PathBuf::from(path);
                if let Err(e) = check_write_path(&src) {
                    errors.push(json!({"path": path, "error": e}));
                    continue;
                }
                if dry_run {
                    let parent = src.parent().unwrap_or(Path::new("."));
                    done.push(json!({"from": path, "to": parent.join(new_name).to_string_lossy(), "dry_run": true}));
                } else {
                    match crate::files::rename_entry(&src, new_name) {
                        Ok(newp) => done.push(json!({"from": path, "to": newp.to_string_lossy()})),
                        Err(e) => errors.push(json!({"path": path, "error": e})),
                    }
                }
            }
            Ok(json!({"dry_run": dry_run, "renamed": done, "errors": errors}))
        }
        "files.copy" | "files.move" => {
            let sources = paths_arg(args, "sources")?;
            let dest = get_path(args, "dest_dir")?;
            check_write_path(&dest)?;
            if name == "files.move" {
                check_write_paths(&sources)?;
            }
            let mut done = Vec::new();
            for src in sources {
                let res = if name == "files.copy" {
                    crate::files::copy_entry(&src, &dest)
                } else {
                    crate::files::move_entry(&src, &dest)
                };
                done.push(match res {
                    Ok(p) => json!({"from": src.to_string_lossy(), "to": p.to_string_lossy(), "ok": true}),
                    Err(e) => json!({"from": src.to_string_lossy(), "ok": false, "error": e}),
                });
            }
            Ok(json!({"results": done}))
        }
        "files.delete" => {
            let paths = paths_arg(args, "paths")?;
            check_write_paths(&paths)?;
            crate::files::move_many_to_recycle_bin(&paths)?;
            Ok(json!({"deleted_to_recycle": paths.len()}))
        }
        "files.delete_permanent" => {
            let paths = paths_arg(args, "paths")?;
            check_write_paths(&paths)?;
            crate::files::permanent_delete_many(&paths)?;
            Ok(json!({"deleted": paths.len()}))
        }
        "files.recycle_list" => {
            let items: Vec<Value> = crate::files::list_recycle_bin()
                .iter()
                .take(500)
                .map(|r| {
                    json!({
                        "name": r.name, "original_path": r.original_path.to_string_lossy(),
                        "size": r.size, "is_dir": r.is_dir, "kind": r.kind,
                    })
                })
                .collect();
            Ok(json!({"items": items}))
        }
        "files.recycle_restore" => {
            let key = args
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_lowercase();
            let entry = crate::files::list_recycle_bin()
                .into_iter()
                .find(|r| {
                    r.name.to_lowercase().contains(&key)
                        || r.original_path
                            .to_string_lossy()
                            .to_lowercase()
                            .contains(&key)
                })
                .ok_or_else(|| "未找到匹配的回收站项目".to_string())?;
            check_write_path(&entry.original_path)?;
            let restored = crate::files::restore_recycle_item(&entry)?;
            Ok(json!({"restored": restored.to_string_lossy()}))
        }
        "files.recycle_empty" => {
            let items = crate::files::list_recycle_bin();
            let mut removed = 0;
            let mut errors = Vec::new();
            for item in items {
                match crate::files::delete_recycle_item(&item) {
                    Ok(()) => removed += 1,
                    Err(e) => errors.push(e),
                }
            }
            Ok(json!({"removed": removed, "errors": errors}))
        }
        "files.favorite_list" => {
            let prefs = cx.global::<Prefs>().clone();
            Ok(json!({"favorites": prefs.files_favorites}))
        }
        "files.favorite_add" | "files.favorite_remove" => {
            let path = get_path(args, "path")?.to_string_lossy().to_string();
            let mut prefs = cx.global::<Prefs>().clone();
            if name == "files.favorite_add" {
                if !prefs
                    .files_favorites
                    .iter()
                    .any(|f| f.eq_ignore_ascii_case(&path))
                {
                    prefs.files_favorites.push(path);
                }
            } else {
                prefs
                    .files_favorites
                    .retain(|f| !f.eq_ignore_ascii_case(&path));
            }
            crate::settings::commit_prefs(cx, &prefs);
            Ok(json!({"favorites": prefs.files_favorites}))
        }
        "files.reveal" => {
            let path = get_path(args, "path")?;
            crate::files::reveal_in_explorer(&path)?;
            Ok(json!({"ok": true}))
        }
        "files.open_terminal" => {
            let dir = get_path(args, "dir")?;
            crate::files::open_terminal(&dir)?;
            Ok(json!({"ok": true}))
        }
        "files.lockers" | "files.unlock" => {
            let paths = paths_arg(args, "paths")?;
            if name == "files.unlock" {
                check_write_paths(&paths)?;
            }
            if name == "files.lockers" {
                let report = crate::file_locks::find_holders(&paths)?;
                let holders: Vec<Value> = report
                    .holders
                    .iter()
                    .map(|holder| {
                        json!({
                            "pid": holder.pid,
                            "name": holder.display_name(),
                            "app_name": holder.app_name,
                            "service": holder.service,
                            "kind": holder.kind,
                            "kind_label": holder.kind_label(),
                        })
                    })
                    .collect();
                Ok(json!({
                    "files_checked": report.files_checked,
                    "unchecked": report.unchecked,
                    "truncated": report.truncated,
                    "holders": holders,
                }))
            } else {
                let closed = crate::file_locks::unlock_holders(&paths)?;
                Ok(json!({"closed": closed}))
            }
        }
        _ => Err(format!("未知工具：{name}")),
    }
}
#[allow(unused_variables)]
fn exec_image(
    omall: &mut Omall,
    window: &mut Window,
    cx: &mut Context<Omall>,
    name: &str,
    args: &Value,
) -> Result<Value, String> {
    match name {
        "image.open" => {
            let path = get_path(args, "path")?;
            omall.show_tab_by_kind(crate::app::Tab::Image, window, cx);
            omall.image.open_path(path.clone());
            cx.notify();
            Ok(json!({"opened": path.to_string_lossy()}))
        }
        "image.prev" => {
            omall.image.prev();
            cx.notify();
            Ok(json!({"ok": true}))
        }
        "image.next" => {
            omall.image.next();
            cx.notify();
            Ok(json!({"ok": true}))
        }
        "image.zoom_in" => {
            omall.image.zoom_in();
            cx.notify();
            Ok(json!({"ok": true}))
        }
        "image.zoom_out" => {
            omall.image.zoom_out();
            cx.notify();
            Ok(json!({"ok": true}))
        }
        "image.fit" => {
            omall.image.fit();
            cx.notify();
            Ok(json!({"ok": true}))
        }
        "image.rotate" => {
            omall.image.rotate_right();
            cx.notify();
            Ok(json!({"ok": true}))
        }
        "image.set_wallpaper" => {
            omall.image.set_wallpaper()?;
            cx.notify();
            Ok(json!({"ok": true}))
        }
        _ => Err(format!("未知工具：{name}")),
    }
}
#[allow(unused_variables)]
fn exec_text(
    omall: &mut Omall,
    window: &mut Window,
    cx: &mut Context<Omall>,
    name: &str,
    args: &Value,
) -> Result<Value, String> {
    match name {
        "text.open" => {
            let path = get_path(args, "path")?;
            omall.route_path(path.clone(), window, cx);
            cx.notify();
            Ok(json!({"opened": path.to_string_lossy()}))
        }
        "text.read" => {
            let path = get_path(args, "path")?;
            let max_chars = args
                .get("max_chars")
                .and_then(Value::as_u64)
                .unwrap_or(200_000) as usize;
            let bytes = std::fs::read(&path).map_err(|e| format!("读取失败：{e}"))?;
            let text = crate::encoding::decode_text(&bytes);
            let truncated = text.chars().count() > max_chars;
            let content: String = text.chars().take(max_chars).collect();
            Ok(
                json!({"path": path.to_string_lossy(), "content": content, "truncated": truncated, "bytes": bytes.len()}),
            )
        }
        "text.write" => {
            let path = get_path(args, "path")?;
            let content = args
                .get("content")
                .and_then(Value::as_str)
                .unwrap_or_default();
            check_write_path(&path)?;
            if let Some(parent) = path.parent()
                && !parent.as_os_str().is_empty()
            {
                let _ = std::fs::create_dir_all(parent);
            }
            std::fs::write(&path, content.as_bytes()).map_err(|e| format!("写入失败：{e}"))?;
            Ok(json!({"path": path.to_string_lossy(), "bytes": content.len()}))
        }
        "text.save" => {
            if omall.text.path.is_none() {
                return Err("当前没有打开的文本文件".into());
            }
            omall.text.save(cx);
            Ok(json!({"path": omall.text.path.as_ref().map(|p| p.to_string_lossy().to_string())}))
        }
        "markdown.open" => {
            let path = get_path(args, "path")?;
            omall.route_path(path.clone(), window, cx);
            cx.notify();
            Ok(json!({"opened": path.to_string_lossy()}))
        }
        "markdown.read" => {
            let path = get_path(args, "path")?;
            let bytes = std::fs::read(&path).map_err(|e| format!("读取失败：{e}"))?;
            let text = crate::encoding::decode_text(&bytes);
            Ok(json!({"path": path.to_string_lossy(), "content": text}))
        }
        "markdown.write" => {
            let path = get_path(args, "path")?;
            let content = args
                .get("content")
                .and_then(Value::as_str)
                .unwrap_or_default();
            check_write_path(&path)?;
            if let Some(parent) = path.parent()
                && !parent.as_os_str().is_empty()
            {
                let _ = std::fs::create_dir_all(parent);
            }
            std::fs::write(&path, content.as_bytes()).map_err(|e| format!("写入失败：{e}"))?;
            Ok(json!({"path": path.to_string_lossy(), "bytes": content.len()}))
        }
        "markdown.save" => {
            if omall.md.path.is_none() {
                return Err("当前没有打开的 Markdown 文件".into());
            }
            omall.md.save(cx);
            Ok(json!({"path": omall.md.path.as_ref().map(|p| p.to_string_lossy().to_string())}))
        }
        "office.open" => {
            let path = get_path(args, "path")?;
            omall.route_path(path.clone(), window, cx);
            cx.notify();
            Ok(json!({"opened": path.to_string_lossy()}))
        }
        _ => Err(format!("未知工具：{name}")),
    }
}
#[allow(unused_variables)]
fn exec_archive(
    omall: &mut Omall,
    window: &mut Window,
    cx: &mut Context<Omall>,
    name: &str,
    args: &Value,
) -> Result<Value, String> {
    match name {
        "archive.list" => {
            let path = get_path(args, "path")?;
            let pwd = args.get("password").and_then(Value::as_str);
            let doc = crate::archive::list(&path, pwd)?;
            let entries: Vec<Value> = doc
                .entries
                .iter()
                .take(1000)
                .map(|e| json!({"name": e.name, "size": e.size, "is_dir": e.is_dir}))
                .collect();
            Ok(
                json!({"encrypted": doc.encrypted, "total_size": doc.total_size, "entries": entries}),
            )
        }
        "archive.extract_all" => {
            let path = get_path(args, "path")?;
            let dest = get_path(args, "dest")?;
            check_write_path(&dest)?;
            std::fs::create_dir_all(&dest).map_err(|e| format!("创建目标目录失败：{e}"))?;
            let sum = crate::archive::extract(&path, &dest)?;
            Ok(json!({"files": sum.files, "bytes": sum.bytes, "skipped": sum.skipped}))
        }
        "archive.extract_entry" => {
            let path = get_path(args, "path")?;
            let dest = get_path(args, "dest")?;
            let entry = args
                .get("entry")
                .and_then(Value::as_str)
                .unwrap_or_default();
            check_write_path(&dest)?;
            std::fs::create_dir_all(&dest).map_err(|e| format!("创建目标目录失败：{e}"))?;
            let sum = crate::archive::extract_entry(&path, &dest, entry)?;
            Ok(json!({"files": sum.files, "bytes": sum.bytes}))
        }
        "archive.create" => {
            let output = get_path(args, "output")?;
            let sources = paths_arg(args, "sources")?;
            check_write_path(&output)?;
            let pwd = args.get("password").and_then(Value::as_str);
            let sum = crate::archive::create_archive(&output, &sources, pwd)?;
            Ok(json!({"output": output.to_string_lossy(), "files": sum.files, "bytes": sum.bytes}))
        }
        "archive.search" => {
            let path = get_path(args, "path")?;
            let query = args
                .get("query")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let ci = args
                .get("case_insensitive")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let include = args.get("include").and_then(Value::as_str);
            let pwd = args.get("password").and_then(Value::as_str);
            let report = crate::archive::grep_archive(&path, query, ci, include, pwd)?;
            serde_json::to_value(report).map_err(|e| e.to_string())
        }
        "archive.test" => {
            let path = get_path(args, "path")?;
            let pwd = args.get("password").and_then(Value::as_str);
            let report = crate::archive::test_archive(&path, pwd)?;
            serde_json::to_value(report).map_err(|e| e.to_string())
        }
        "archive.hash" => {
            let path = get_path(args, "path")?;
            let algo = args
                .get("algorithm")
                .and_then(Value::as_str)
                .unwrap_or("sha256");
            let pwd = args.get("password").and_then(Value::as_str);
            let report = crate::archive::hash_archive(&path, algo, pwd)?;
            serde_json::to_value(report).map_err(|e| e.to_string())
        }
        "archive.diff" => {
            let left = get_path(args, "left")?;
            let right = get_path(args, "right")?;
            let pwd = args.get("password").and_then(Value::as_str);
            let report = crate::archive::diff_archives(&left, &right, pwd)?;
            serde_json::to_value(report).map_err(|e| e.to_string())
        }
        "archive.add" => {
            let path = get_path(args, "path")?;
            let sources = paths_arg(args, "sources")?;
            check_write_path(&path)?;
            let pwd = args.get("password").and_then(Value::as_str);
            let sum = crate::archive::add_to_archive(&path, &sources, pwd)?;
            Ok(json!({"files": sum.files, "bytes": sum.bytes}))
        }
        "archive.remove" => {
            let path = get_path(args, "path")?;
            check_write_path(&path)?;
            let entries: Vec<String> = args
                .get("entries")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(String::from)
                        .collect()
                })
                .unwrap_or_default();
            let removed = crate::archive::remove_from_archive(&path, &entries)?;
            Ok(json!({"removed": removed}))
        }
        "archive.rename" => {
            let path = get_path(args, "path")?;
            let from = args.get("from").and_then(Value::as_str).unwrap_or_default();
            let to = args.get("to").and_then(Value::as_str).unwrap_or_default();
            check_write_path(&path)?;
            let changed = crate::archive::rename_in_archive(&path, from, to)?;
            Ok(json!({"changed": changed}))
        }
        "archive.convert" => {
            let source = get_path(args, "source")?;
            let output = get_path(args, "output")?;
            check_write_path(&output)?;
            let pwd = args.get("password").and_then(Value::as_str);
            let sum = crate::archive::convert_archive(&source, &output, pwd)?;
            Ok(json!({"output": output.to_string_lossy(), "files": sum.files, "bytes": sum.bytes}))
        }
        _ => Err(format!("未知工具：{name}")),
    }
}
#[allow(unused_variables)]
fn exec_media(
    omall: &mut Omall,
    window: &mut Window,
    cx: &mut Context<Omall>,
    name: &str,
    args: &Value,
) -> Result<Value, String> {
    match name {
        "media.open" => {
            let path = get_path(args, "path")?;
            if !path.is_file() {
                return Err(format!("媒体文件不存在：{}", path.display()));
            }
            // 走统一文件路由：创建带路径的媒体标签并激活，媒体页才会拿到正确的 active 状态。
            omall.route_path(path.clone(), window, cx);
            cx.notify();
            Ok(json!({"opened": path.to_string_lossy()}))
        }
        "media.toggle_play" => {
            omall.media.toggle_play();
            cx.notify();
            Ok(json!({"playing": omall.media.is_playing()}))
        }
        "media.stop" => {
            omall.media.stop();
            cx.notify();
            Ok(json!({"ok": true}))
        }
        "media.set_volume" => {
            let target = args
                .get("volume")
                .and_then(Value::as_f64)
                .unwrap_or(100.0)
                .clamp(0.0, 100.0);
            let cur = cx.global::<Prefs>().media_volume;
            omall.media.volume_step(target - cur, cx);
            cx.notify();
            Ok(json!({"volume": target}))
        }
        "media.set_speed" => {
            let speed = args
                .get("speed")
                .and_then(Value::as_f64)
                .unwrap_or(1.0)
                .clamp(0.5, 2.0);
            omall.media.set_speed(speed);
            cx.notify();
            Ok(json!({"speed": speed}))
        }
        "media.load_subtitle" => {
            let path = get_path(args, "path")?;
            omall.media.open_subtitle(&path);
            cx.notify();
            Ok(json!({"subtitle": path.to_string_lossy()}))
        }
        _ => Err(format!("未知工具：{name}")),
    }
}
#[allow(unused_variables)]
fn exec_download(
    omall: &mut Omall,
    window: &mut Window,
    cx: &mut Context<Omall>,
    name: &str,
    args: &Value,
) -> Result<Value, String> {
    match name {
        "download.list" => {
            let tasks: Vec<Value> = omall
                .download
                .manager
                .snapshot()
                .iter()
                .map(|t| {
                    json!({
                        "id": t.id, "kind": t.kind.label(), "name": t.name, "status": t.status.label(),
                        "done": t.done, "total": t.total, "connections": t.connections,
                        "save_dir": t.save_dir, "output_path": t.output_path, "error": t.error,
                        "selecting": t.selecting,
                    })
                })
                .collect();
            Ok(json!({"tasks": tasks, "save_dir": omall.download.save_dir.to_string_lossy()}))
        }
        "download.add_url" => {
            let source = args
                .get("source")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim();
            if source.is_empty() {
                return Err("缺少下载链接或种子路径".into());
            }
            let explicit = args
                .get("save_dir")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .map(PathBuf::from);
            if let Some(dir) = &explicit {
                check_write_path(dir)?;
            }
            let dir = explicit.unwrap_or_else(|| omall.download.save_dir.clone());
            let id = omall.download.manager.add(source, &dir)?;
            let _ = omall.download.refresh();
            cx.notify();
            Ok(json!({"id": id, "save_dir": dir.to_string_lossy()}))
        }
        "download.pause"
        | "download.resume"
        | "download.stop"
        | "download.remove"
        | "download.delete_files" => {
            let id = args
                .get("id")
                .and_then(Value::as_u64)
                .ok_or_else(|| "缺少任务 id".to_string())?;
            match name {
                "download.pause" => omall.download.manager.pause(id),
                "download.resume" => omall.download.manager.resume(id),
                "download.stop" => omall.download.manager.stop(id),
                "download.remove" => omall.download.manager.delete_task(id, false)?,
                _ => omall.download.manager.delete_task(id, true)?,
            }
            let _ = omall.download.refresh();
            cx.notify();
            Ok(json!({"id": id, "action": name}))
        }
        "download.pause_all" => {
            omall.download.manager.pause_all();
            let _ = omall.download.refresh();
            Ok(json!({"ok": true}))
        }
        "download.resume_all" => {
            omall.download.manager.resume_all();
            let _ = omall.download.refresh();
            Ok(json!({"ok": true}))
        }
        "download.set_speed_limit" => {
            let bps = args
                .get("bytes_per_sec")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            omall
                .download
                .manager
                .set_speed_limit((bps > 0).then_some(bps));
            cx.notify();
            Ok(json!({"bytes_per_sec": bps}))
        }
        _ => Err(format!("未知工具：{name}")),
    }
}
#[allow(unused_variables)]
fn exec_notes(
    omall: &mut Omall,
    window: &mut Window,
    cx: &mut Context<Omall>,
    name: &str,
    args: &Value,
) -> Result<Value, String> {
    match name {
        "notes.list" => {
            let mut items = Vec::new();
            fn walk(dir: &Path, root: &Path, out: &mut Vec<Value>, depth: usize) {
                if depth > 8 || out.len() >= 1000 {
                    return;
                }
                let Ok(rd) = std::fs::read_dir(dir) else {
                    return;
                };
                for e in rd.flatten() {
                    let p = e.path();
                    let is_dir = p.is_dir();
                    if let Ok(rel) = p.strip_prefix(root) {
                        out.push(json!({
                            "path": rel.to_string_lossy(),
                            "abs_path": p.to_string_lossy(),
                            "is_dir": is_dir,
                            "name": e.file_name().to_string_lossy(),
                        }));
                    }
                    if is_dir {
                        walk(&p, root, out, depth + 1);
                    }
                }
            }
            let root = omall.notes.root.clone();
            let _ = std::fs::create_dir_all(&root);
            walk(&root, &root, &mut items, 0);
            Ok(json!({"root": root.to_string_lossy(), "items": items}))
        }
        "notes.read" => {
            let path = note_path(
                omall,
                args.get("path").and_then(Value::as_str).unwrap_or_default(),
            )?;
            let bytes = std::fs::read(&path).map_err(|e| format!("读取笔记失败：{e}"))?;
            Ok(
                json!({"path": path.to_string_lossy(), "content": crate::encoding::decode_text(&bytes)}),
            )
        }
        "notes.create" => {
            let mut name = args
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("未命名")
                .trim()
                .to_string();
            if !name.to_lowercase().ends_with(".md") {
                name.push_str(".md");
            }
            let path = note_path(omall, &name)?;
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("创建目录失败：{e}"))?;
            }
            if path.exists() {
                return Err(format!("笔记已存在：{}", path.display()));
            }
            let content = args.get("content").and_then(Value::as_str).unwrap_or("");
            std::fs::write(&path, content.as_bytes()).map_err(|e| format!("写入失败：{e}"))?;
            omall.notes.open_note(&path, window, cx);
            cx.notify();
            Ok(json!({"path": path.to_string_lossy()}))
        }
        "notes.write" | "notes.append" => {
            let path = note_path(
                omall,
                args.get("path").and_then(Value::as_str).unwrap_or_default(),
            )?;
            let content = args
                .get("content")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("创建目录失败：{e}"))?;
            }
            if name == "notes.append" {
                use std::io::Write as _;
                let mut f = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&path)
                    .map_err(|e| format!("打开笔记失败：{e}"))?;
                f.write_all(content.as_bytes())
                    .map_err(|e| format!("追加失败：{e}"))?;
            } else {
                std::fs::write(&path, content.as_bytes()).map_err(|e| format!("写入失败：{e}"))?;
            }
            if omall.notes.current_file.as_deref() == Some(path.as_path()) {
                omall.notes.open_note(&path, window, cx);
            }
            cx.notify();
            Ok(json!({"path": path.to_string_lossy(), "bytes": content.len()}))
        }
        "notes.rename" => {
            let path = note_path(
                omall,
                args.get("path").and_then(Value::as_str).unwrap_or_default(),
            )?;
            let new_name = args
                .get("new_name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim();
            if new_name.is_empty() || new_name.contains(['/', '\\']) || new_name == ".." {
                return Err("新名称不能包含路径分隔符".into());
            }
            let parent = path.parent().ok_or_else(|| "无法定位父目录".to_string())?;
            let dest = parent.join(new_name);
            if dest.exists() {
                return Err(format!("目标已存在：{}", dest.display()));
            }
            std::fs::rename(&path, &dest).map_err(|e| format!("重命名失败：{e}"))?;
            if omall.notes.current_file.as_deref() == Some(path.as_path()) {
                omall.notes.open_note(&dest, window, cx);
            }
            cx.notify();
            Ok(json!({"from": path.to_string_lossy(), "to": dest.to_string_lossy()}))
        }
        "notes.mkdir" => {
            let dir = note_path(
                omall,
                args.get("name").and_then(Value::as_str).unwrap_or_default(),
            )?;
            std::fs::create_dir_all(&dir).map_err(|e| format!("创建文件夹失败：{e}"))?;
            Ok(json!({"path": dir.to_string_lossy()}))
        }
        "notes.delete" => {
            let path = note_path(
                omall,
                args.get("path").and_then(Value::as_str).unwrap_or_default(),
            )?;
            if path == omall.notes.root {
                return Err("不允许删除记事本根目录".into());
            }
            let res = if path.is_dir() {
                std::fs::remove_dir_all(&path)
            } else {
                std::fs::remove_file(&path)
            };
            res.map_err(|e| format!("删除失败：{e}"))?;
            if omall
                .notes
                .current_file
                .as_ref()
                .is_some_and(|p| p == &path || p.starts_with(&path))
            {
                omall.notes.current_file = None;
                omall.notes.file_name = "记事本".into();
            }
            cx.notify();
            Ok(json!({"deleted": path.to_string_lossy()}))
        }
        _ => Err(format!("未知工具：{name}")),
    }
}
#[allow(unused_variables)]
fn exec_clipboard(
    omall: &mut Omall,
    window: &mut Window,
    cx: &mut Context<Omall>,
    name: &str,
    args: &Value,
) -> Result<Value, String> {
    match name {
        "clipboard.list" => {
            let (_, items) = crate::clipboard::history_snapshot();
            let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(50) as usize;
            let out: Vec<Value> = items
                .iter()
                .take(limit)
                .map(|it| {
                    json!({
                        "hash": it.hash, "kind": format!("{:?}", it.kind).to_lowercase(),
                        "preview": it.preview, "bytes": it.bytes, "pinned": it.pinned,
                        "created_at": it.created_at, "text": it.text, "files": it.files,
                    })
                })
                .collect();
            Ok(json!({"paused": crate::clipboard::is_paused(), "items": out}))
        }
        "clipboard.get" => {
            let hash = args.get("hash").and_then(Value::as_str).unwrap_or_default();
            let (_, items) = crate::clipboard::history_snapshot();
            let item = items
                .into_iter()
                .find(|it| it.hash == hash)
                .ok_or_else(|| "未找到剪贴板条目".to_string())?;
            Ok(json!({
                "hash": item.hash, "kind": format!("{:?}", item.kind).to_lowercase(),
                "preview": item.preview, "text": item.text, "files": item.files,
                "bytes": item.bytes, "pinned": item.pinned, "created_at": item.created_at,
            }))
        }
        "clipboard.copy" | "clipboard.pin" | "clipboard.delete" => {
            let hash = args.get("hash").and_then(Value::as_str).unwrap_or_default();
            let (_, items) = crate::clipboard::history_snapshot();
            let item = items
                .into_iter()
                .find(|it| it.hash == hash)
                .ok_or_else(|| "未找到剪贴板条目".to_string())?;
            match name {
                "clipboard.copy" => crate::clipboard::copy_item_to_clipboard(&item)?,
                "clipboard.pin" => {
                    let pinned = args.get("pinned").and_then(Value::as_bool).unwrap_or(true);
                    crate::clipboard::set_pinned(&item.hash, item.kind, pinned);
                }
                _ => crate::clipboard::remove_item(&item.hash, item.kind),
            }
            omall.clipboard.refresh();
            cx.notify();
            Ok(json!({"hash": hash, "action": name}))
        }
        "clipboard.clear" => {
            crate::clipboard::clear_all();
            omall.clipboard.refresh();
            cx.notify();
            Ok(json!({"ok": true}))
        }
        "clipboard.pause" => {
            crate::clipboard::set_paused(true);
            cx.notify();
            Ok(json!({"paused": true}))
        }
        "clipboard.resume" => {
            crate::clipboard::set_paused(false);
            cx.notify();
            Ok(json!({"paused": false}))
        }
        _ => Err(format!("未知工具：{name}")),
    }
}
#[allow(unused_variables)]
fn exec_desktop(
    omall: &mut Omall,
    window: &mut Window,
    cx: &mut Context<Omall>,
    name: &str,
    args: &Value,
) -> Result<Value, String> {
    match name {
        "desktop.status" => {
            let rt = lock_desktop(omall);
            Ok(json!({
                "active": rt.active,
                "desktop_dir": rt.desktop_dir.to_string_lossy(),
                "items": rt.items.len(),
                "fences": rt.config.fences.len(),
                "rules": rt.config.rules.len(),
                "hidden_all": rt.hidden_all,
                "show_fence_windows": rt.config.settings.show_fence_windows,
                "auto_apply_rules": rt.config.settings.auto_apply_rules,
            }))
        }
        "desktop.list_fences" => {
            let rt = lock_desktop(omall);
            Ok(json!({"fences": rt.config.fences.iter().map(fence_value).collect::<Vec<_>>()}))
        }
        "desktop.create_fence" => {
            let title = args
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or("栅栏")
                .to_string();
            let kind = match args
                .get("kind")
                .and_then(Value::as_str)
                .unwrap_or("virtual")
            {
                "folder" => crate::desktop::model::FenceKind::Folder,
                "smart" => crate::desktop::model::FenceKind::Smart,
                "desktop" => crate::desktop::model::FenceKind::Desktop,
                _ => crate::desktop::model::FenceKind::Virtual,
            };
            let mut rt = lock_desktop(omall);
            let base = crate::desktop::win::primary_work_area();
            let mut f = crate::desktop::model::Fence {
                title,
                kind,
                x: args
                    .get("x")
                    .and_then(Value::as_f64)
                    .map(|v| v as f32)
                    .unwrap_or(base.x + 80.0),
                y: args
                    .get("y")
                    .and_then(Value::as_f64)
                    .map(|v| v as f32)
                    .unwrap_or(base.y + 80.0),
                w: args
                    .get("w")
                    .and_then(Value::as_f64)
                    .map(|v| v as f32)
                    .unwrap_or(340.0),
                h: args
                    .get("h")
                    .and_then(Value::as_f64)
                    .map(|v| v as f32)
                    .unwrap_or(380.0),
                folder: args
                    .get("folder")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                ..Default::default()
            };
            if f.kind == crate::desktop::model::FenceKind::Smart && f.smart.is_none() {
                f.smart = Some(crate::desktop::smart::template_query("recent7"));
            }
            let id = rt.config.add_fence(f);
            let _ = crate::desktop::store::save(&rt.config);
            rt.version += 1;
            Ok(json!({"id": id}))
        }
        "desktop.update_fence" => {
            let id = args
                .get("id")
                .and_then(Value::as_u64)
                .ok_or_else(|| "缺少栅栏 id".to_string())?;
            let mut rt = lock_desktop(omall);
            let Some(f) = rt.config.fence_mut(id) else {
                return Err("栅栏不存在".into());
            };
            if let Some(v) = args.get("title").and_then(Value::as_str) {
                f.title = v.to_string();
            }
            for (key, set) in [
                ("visible", 0),
                ("rolled", 1),
                ("locked", 2),
                ("ascending", 3),
            ] {
                if let Some(v) = args.get(key).and_then(Value::as_bool) {
                    match set {
                        0 => f.visible = v,
                        1 => f.rolled = v,
                        2 => f.locked = v,
                        _ => f.ascending = v,
                    }
                }
            }
            if let Some(v) = args.get("x").and_then(Value::as_f64) {
                f.x = v as f32;
            }
            if let Some(v) = args.get("y").and_then(Value::as_f64) {
                f.y = v as f32;
            }
            if let Some(v) = args.get("w").and_then(Value::as_f64) {
                f.w = v as f32;
            }
            if let Some(v) = args.get("h").and_then(Value::as_f64) {
                f.h = v as f32;
            }
            if let Some(v) = args.get("opacity").and_then(Value::as_f64) {
                f.opacity = (v as f32).clamp(0.2, 1.0);
            }
            if let Some(v) = args.get("icon_size").and_then(Value::as_u64) {
                f.icon_size = v as u32;
            }
            if let Some(v) = args.get("color").and_then(Value::as_str) {
                f.color = Some(v.to_string());
            }
            if let Some(v) = args.get("folder").and_then(Value::as_str) {
                f.folder = Some(v.to_string());
            }
            if let Some(v) = args.get("view").and_then(Value::as_str) {
                f.view = match v {
                    "icons" => crate::desktop::model::DesktopViewMode::Icons,
                    "details" => crate::desktop::model::DesktopViewMode::Details,
                    _ => crate::desktop::model::DesktopViewMode::List,
                };
            }
            if let Some(v) = args.get("sort").and_then(Value::as_str) {
                f.sort = match v {
                    "modified" => crate::desktop::model::FenceSort::Modified,
                    "size" => crate::desktop::model::FenceSort::Size,
                    "kind" => crate::desktop::model::FenceSort::Kind,
                    _ => crate::desktop::model::FenceSort::Name,
                };
            }
            let _ = crate::desktop::store::save(&rt.config);
            rt.version += 1;
            Ok(json!({"id": id}))
        }
        "desktop.delete_fence" => {
            let id = args
                .get("id")
                .and_then(Value::as_u64)
                .ok_or_else(|| "缺少栅栏 id".to_string())?;
            let mut rt = lock_desktop(omall);
            if !rt.config.remove_fence(id) {
                return Err("栅栏不存在".into());
            }
            let _ = crate::desktop::store::save(&rt.config);
            rt.version += 1;
            Ok(json!({"deleted": id}))
        }
        "desktop.move_items" => {
            let paths = paths_arg(args, "paths")?;
            let fence_id = args
                .get("fence_id")
                .and_then(Value::as_u64)
                .ok_or_else(|| "缺少 fence_id".to_string())?;
            let mut rt = lock_desktop(omall);
            let Some(kind) = rt.config.fence(fence_id).map(|f| f.kind) else {
                return Err("目标栅栏不存在".into());
            };
            if kind != crate::desktop::model::FenceKind::Virtual {
                return Err("仅支持移入虚拟栅栏".into());
            }
            let desktop_dir = rt.desktop_dir.clone();
            let mut moved = Vec::new();
            for p in paths {
                let dest = crate::desktop::ops::move_into_dir(&p, &desktop_dir)?;
                let key = crate::desktop::model::path_key(&dest);
                rt.config.assignments.insert(key, fence_id);
                moved.push(dest.to_string_lossy().to_string());
            }
            let _ = crate::desktop::store::save(&rt.config);
            rt.version += 1;
            rt.rescan = true;
            Ok(json!({"moved": moved}))
        }
        "desktop.move_to_desktop" => {
            let paths = paths_arg(args, "paths")?;
            let mut rt = lock_desktop(omall);
            let desktop_id = rt
                .config
                .fences
                .iter()
                .find(|f| f.kind == crate::desktop::model::FenceKind::Desktop)
                .map(|f| f.id);
            let mut moved = Vec::new();
            for p in paths {
                let key = crate::desktop::model::path_key(&p);
                if let Some(did) = desktop_id {
                    rt.config.assignments.insert(key, did);
                } else {
                    rt.config.assignments.remove(&key);
                }
                moved.push(p.to_string_lossy().to_string());
            }
            let _ = crate::desktop::store::save(&rt.config);
            rt.version += 1;
            Ok(json!({"moved": moved}))
        }
        "desktop.apply_rules" => {
            let mut rt = lock_desktop(omall);
            let items = rt.items.clone();
            let changed = crate::desktop::rules::apply_rules(&mut rt.config, &items);
            let _ = crate::desktop::store::save(&rt.config);
            rt.version += 1;
            Ok(json!({"changed": changed}))
        }
        "desktop.list_rules" => {
            let rt = lock_desktop(omall);
            Ok(json!({"rules": rt.config.rules}))
        }
        "desktop.add_rule" => {
            let mut rt = lock_desktop(omall);
            let mut r = crate::desktop::model::Rule {
                name: args
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("规则")
                    .to_string(),
                target_fence: args
                    .get("target_fence")
                    .and_then(Value::as_u64)
                    .unwrap_or(0),
                ext: args
                    .get("ext")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(Value::as_str)
                            .map(|s| s.trim_start_matches('.').to_lowercase())
                            .collect()
                    })
                    .unwrap_or_default(),
                kinds: args
                    .get("kinds")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default(),
                name_contains: args
                    .get("name_contains")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                name_glob: args
                    .get("name_glob")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                min_size_mb: args.get("min_size_mb").and_then(Value::as_u64),
                max_size_mb: args.get("max_size_mb").and_then(Value::as_u64),
                modified_within_days: args
                    .get("modified_within_days")
                    .and_then(Value::as_u64)
                    .map(|v| v as u32),
                ..Default::default()
            };
            if r.target_fence == 0 {
                return Err("target_fence 不能为 0".into());
            }
            let id = rt.config.add_rule(r.clone());
            r.id = id;
            let _ = crate::desktop::store::save(&rt.config);
            rt.version += 1;
            Ok(json!({"id": id}))
        }
        "desktop.delete_rule" => {
            let id = args
                .get("id")
                .and_then(Value::as_u64)
                .ok_or_else(|| "缺少规则 id".to_string())?;
            let mut rt = lock_desktop(omall);
            if !rt.config.remove_rule(id) {
                return Err("规则不存在".into());
            }
            let _ = crate::desktop::store::save(&rt.config);
            rt.version += 1;
            Ok(json!({"deleted": id}))
        }
        "desktop.merge_tabs" | "desktop.detach_tab" | "desktop.reorder_tabs" => {
            let mut rt = lock_desktop(omall);
            let ok = match name {
                "desktop.merge_tabs" => {
                    let a = args.get("a").and_then(Value::as_u64).unwrap_or(0);
                    let b = args.get("b").and_then(Value::as_u64).unwrap_or(0);
                    rt.config.merge_tabs(a, b)
                }
                "desktop.detach_tab" => {
                    let id = args.get("id").and_then(Value::as_u64).unwrap_or(0);
                    rt.config.detach_tab(id)
                }
                _ => {
                    let dragged = args.get("dragged").and_then(Value::as_u64).unwrap_or(0);
                    let target = args.get("target").and_then(Value::as_u64).unwrap_or(0);
                    rt.config.move_tab_to(dragged, target)
                }
            };
            if !ok {
                return Err(format!("{name} 操作失败：栅栏/标签组无效"));
            }
            let _ = crate::desktop::store::save(&rt.config);
            rt.version += 1;
            Ok(json!({"ok": true}))
        }
        "desktop.show_all" => {
            let mut rt = lock_desktop(omall);
            rt.hidden_all = false;
            rt.version += 1;
            Ok(json!({"hidden_all": false}))
        }
        "desktop.hide_all" => {
            let mut rt = lock_desktop(omall);
            rt.hidden_all = true;
            rt.version += 1;
            Ok(json!({"hidden_all": true}))
        }
        "desktop.snapshot_save" => {
            let name = args.get("name").and_then(Value::as_str).unwrap_or("快照");
            let rt = lock_desktop(omall);
            let dir = crate::desktop::store::dir();
            let info = crate::desktop::store::save_snapshot_to(&dir, &rt.config, name)?;
            Ok(json!({"id": info.id, "name": info.name}))
        }
        "desktop.snapshot_list" => {
            let dir = crate::desktop::store::dir();
            let list = crate::desktop::store::list_snapshots_in(&dir);
            Ok(json!({"snapshots": list}))
        }
        "desktop.snapshot_restore" => {
            let id = args.get("id").and_then(Value::as_str).unwrap_or_default();
            let mut rt = lock_desktop(omall);
            let dir = crate::desktop::store::dir();
            crate::desktop::store::restore_snapshot_to(&dir, &mut rt.config, id)?;
            let _ = crate::desktop::store::save(&rt.config);
            rt.version += 1;
            Ok(json!({"restored": id}))
        }
        "desktop.backup_now" => {
            let rt = lock_desktop(omall);
            let res = crate::desktop::store::daily_backup(&rt.config)?;
            Ok(json!({"created": res.is_some()}))
        }
        "desktop.icons.list" => {
            let (icons, monitors) = crate::desktop::icons::list_icons()?;
            let icons_hidden = lock_desktop(omall).icons_hidden;
            Ok(json!({
                "count": icons.len(),
                "icons": icons,
                "monitors": monitors,
                "desktop_icons_hidden": icons_hidden,
                "note": "positions 使用 screen_x/screen_y 屏幕物理像素坐标；work_x/work_y 相对所在显示器工作区"
            }))
        }
        "desktop.icons.grid" => {
            let opts = crate::desktop::icons::GridOptions {
                columns: args
                    .get("columns")
                    .and_then(Value::as_u64)
                    .map(|v| v as u32),
                spacing_x: args
                    .get("spacing_x")
                    .and_then(Value::as_i64)
                    .map(|v| v as i32),
                spacing_y: args
                    .get("spacing_y")
                    .and_then(Value::as_i64)
                    .map(|v| v as i32),
                margin: args.get("margin").and_then(Value::as_i64).map(|v| v as i32),
                monitor: args
                    .get("monitor")
                    .and_then(Value::as_str)
                    .map(String::from),
                sort: args.get("sort").and_then(Value::as_str).map(String::from),
                dry_run: args
                    .get("dry_run")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            };
            let res = crate::desktop::icons::apply_grid(&opts)?;
            let icons_hidden = lock_desktop(omall).icons_hidden;
            Ok(json!({"result": res, "desktop_icons_hidden": icons_hidden}))
        }
        "desktop.icons.pattern" => {
            let opts = crate::desktop::icons::PatternOptions {
                pattern: args
                    .get("pattern")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                text: args.get("text").and_then(Value::as_str).map(String::from),
                spacing_x: args
                    .get("spacing_x")
                    .and_then(Value::as_i64)
                    .map(|v| v as i32),
                spacing_y: args
                    .get("spacing_y")
                    .and_then(Value::as_i64)
                    .map(|v| v as i32),
                margin: args.get("margin").and_then(Value::as_i64).map(|v| v as i32),
                monitor: args
                    .get("monitor")
                    .and_then(Value::as_str)
                    .map(String::from),
                dry_run: args
                    .get("dry_run")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            };
            let res = crate::desktop::icons::apply_pattern(&opts)?;
            let icons_hidden = lock_desktop(omall).icons_hidden;
            Ok(json!({"result": res, "desktop_icons_hidden": icons_hidden}))
        }
        "desktop.icons.apply" => {
            let arr = args
                .get("positions")
                .and_then(Value::as_array)
                .ok_or_else(|| "缺少 positions 数组".to_string())?;
            let mut entries = Vec::new();
            for (i, item) in arr.iter().enumerate() {
                let name = item
                    .get("name")
                    .and_then(Value::as_str)
                    .ok_or_else(|| format!("positions[{i}] 缺少 name"))?;
                let x = item
                    .get("x")
                    .and_then(Value::as_f64)
                    .ok_or_else(|| format!("positions[{i}] 缺少 x"))?
                    as i32;
                let y = item
                    .get("y")
                    .and_then(Value::as_f64)
                    .ok_or_else(|| format!("positions[{i}] 缺少 y"))?
                    as i32;
                entries.push((name.to_string(), x, y));
            }
            let dry_run = args
                .get("dry_run")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let res = crate::desktop::icons::apply_positions(&entries, dry_run)?;
            let icons_hidden = lock_desktop(omall).icons_hidden;
            Ok(json!({"result": res, "desktop_icons_hidden": icons_hidden}))
        }
        "desktop.icons.history" => {
            let snapshots = crate::desktop::icons::list_history();
            Ok(json!({"count": snapshots.len(), "snapshots": snapshots}))
        }
        "desktop.icons.restore" => {
            let snapshot = args.get("snapshot").and_then(Value::as_str);
            let res = crate::desktop::icons::restore_layout(snapshot)?;
            let icons_hidden = lock_desktop(omall).icons_hidden;
            Ok(json!({"result": res, "desktop_icons_hidden": icons_hidden}))
        }
        _ => Err(format!("未知工具：{name}")),
    }
}
#[allow(unused_variables)]
fn exec_browser(
    omall: &mut Omall,
    window: &mut Window,
    cx: &mut Context<Omall>,
    name: &str,
    args: &Value,
) -> Result<Value, String> {
    match name {
        "browser.open" => {
            omall.open_browser_window(window, cx);
            Ok(json!({"ok": true}))
        }
        _ => Err(format!("未知工具：{name}")),
    }
}
#[allow(unused_variables)]
fn exec_miniapp(
    omall: &mut Omall,
    window: &mut Window,
    cx: &mut Context<Omall>,
    name: &str,
    args: &Value,
) -> Result<Value, String> {
    match name {
        "miniapp.open" => {
            omall.open_miniapp_home(window, cx);
            Ok(json!({"ok": true}))
        }
        _ => Err(format!("未知工具：{name}")),
    }
}
#[allow(unused_variables)]
fn exec_clean(
    omall: &mut Omall,
    window: &mut Window,
    cx: &mut Context<Omall>,
    name: &str,
    args: &Value,
) -> Result<Value, String> {
    match name {
        "clean.drives" => Ok(omall.clean.ai_drives()),
        "clean.scan_start" | "clean.scan" => {
            let drives = args.get("drives").and_then(Value::as_array).map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect::<Vec<_>>()
            });
            let out = omall.clean.ai_start_scan(drives)?;
            cx.notify();
            Ok(out)
        }
        "clean.scan_status" => Ok(omall.clean.ai_scan_status()),
        "clean.treemap" => {
            let path = args.get("path").and_then(Value::as_str);
            let limit = args
                .get("limit")
                .and_then(Value::as_u64)
                .map(|v| v as usize)
                .unwrap_or(12);
            omall.clean.ai_treemap(path, limit)
        }
        "clean.analyze" => {
            let out = omall.clean.ai_start_analyze()?;
            cx.notify();
            Ok(out)
        }
        "clean.items" => {
            let level = args.get("level").and_then(Value::as_str);
            let limit = args
                .get("limit")
                .and_then(Value::as_u64)
                .map(|v| v as usize)
                .unwrap_or(20);
            let include_paths = args
                .get("include_paths")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let out = omall.clean.ai_items(level, limit, include_paths)?;
            cx.notify();
            Ok(out)
        }
        "clean.item_detail" => {
            let id = args
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "缺少参数：id".to_string())?;
            omall.clean.ai_item_detail(id)
        }
        "clean.select" => {
            let ids_key = if args.get("ids").is_some() {
                "ids"
            } else {
                "keys"
            };
            let ids: Vec<String> = args
                .get(ids_key)
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            let selected = args
                .get("selected")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let out = omall.clean.ai_select(&ids, selected)?;
            cx.notify();
            Ok(out)
        }
        "clean.plan" => {
            let mode = args.get("mode").and_then(Value::as_str);
            omall.clean.ai_plan(mode)
        }
        "clean.run" => {
            if args.get("confirm").and_then(Value::as_bool) != Some(true) {
                return Err(
                    "clean.run 需要 confirm=true；请先调用 clean.plan 并把计划展示给用户确认".into(),
                );
            }
            let mode = args.get("mode").and_then(Value::as_str);
            let out = omall.clean.ai_run(mode)?;
            cx.notify();
            Ok(out)
        }
        "clean.cancel" => {
            let out = omall.clean.ai_cancel();
            cx.notify();
            Ok(out)
        }
        "clean.rules" => Ok(omall.clean.ai_rules()),
        "clean.rules_update" | "clean.rules_reload" => {
            let out = omall.clean.ai_rules_reload();
            cx.notify();
            Ok(out)
        }
        _ => Err(format!("未知工具：{name}")),
    }
}
#[allow(unused_variables)]
#[allow(unused_variables)]
fn exec_system(
    omall: &mut Omall,
    window: &mut Window,
    cx: &mut Context<Omall>,
    name: &str,
    args: &Value,
) -> Result<Value, String> {
    match name {
        "system.monitor_samples" => {
            let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(60) as usize;
            let samples = crate::self_monitor::load_recent(limit);
            let sum = crate::self_monitor::summarize(&samples);
            Ok(json!({
                "samples": samples.iter().map(|s| json!({
                    "t": s.t, "cpu": s.cpu, "mem": s.mem, "private": s.private,
                    "rx_bps": s.rx_bps, "tx_bps": s.tx_bps,
                })).collect::<Vec<_>>(),
                "summary": {
                    "count": sum.count, "avg_cpu": sum.avg_cpu, "max_cpu": sum.max_cpu,
                    "peak_mem": sum.peak_mem, "rx_bytes": sum.rx_bytes, "tx_bytes": sum.tx_bytes,
                }
            }))
        }
        "system.monitor_clear" => {
            let removed = crate::self_monitor::clear_records()?;
            Ok(json!({"removed": removed}))
        }
        "system.info" => {
            let report = crate::system_info::collect();
            serde_json::to_value(report).map_err(|e| e.to_string())
        }
        "system.ports_list" => {
            let state = match args
                .get("state")
                .and_then(Value::as_str)
                .unwrap_or("listen")
            {
                "listen" | "occupied" => crate::system_monitor::PortStateFilter::Occupied,
                "established" => crate::system_monitor::PortStateFilter::Established,
                "all" => crate::system_monitor::PortStateFilter::All,
                other => return Err(format!("未知状态筛选：{other}")),
            };
            let protocol = match args
                .get("protocol")
                .and_then(Value::as_str)
                .unwrap_or("all")
            {
                "all" => crate::system_monitor::PortProtocolFilter::All,
                "tcp" => crate::system_monitor::PortProtocolFilter::Tcp,
                "udp" => crate::system_monitor::PortProtocolFilter::Udp,
                other => return Err(format!("未知协议筛选：{other}")),
            };
            let query = args.get("query").and_then(Value::as_str).unwrap_or("");
            let entries = crate::system_monitor::list_ports()?;
            let stats = crate::system_monitor::stats(&entries);
            let matched = crate::system_monitor::filter_ports(&entries, state, protocol, query);
            let items: Vec<Value> = matched
                .iter()
                .map(|entry| {
                    json!({
                        "process": entry.process,
                        "pid": entry.pid,
                        "protocol": entry.protocol.key(),
                        "local_address": entry.local_addr,
                        "local_port": entry.local_port,
                        "remote_address": entry.remote_addr,
                        "remote_port": entry.remote_port,
                        "state": entry.state.map(|s| s.key()),
                        "state_label": entry.state_label(),
                        "occupied": entry.occupies_port(),
                    })
                })
                .collect();
            Ok(json!({
                "total": entries.len(),
                "matched": items.len(),
                "listening": stats.listening,
                "established": stats.established,
                "udp": stats.udp,
                "processes": stats.processes,
                "entries": items,
            }))
        }
        "system.check_update" => {
            let info = crate::update::fetch_latest()?;
            Ok(json!({
                "current": crate::update::current_version(),
                "latest": info.version, "html_url": info.html_url,
                "published_at": info.published_at,
                "notes": info.body.chars().take(2000).collect::<String>(),
            }))
        }
        "system.recommend_list" => {
            let items: Vec<Value> = crate::recommend::SOFTWARE
                .iter()
                .map(|r| {
                    json!({
                        "key": r.key, "name": r.name, "version": r.version,
                        "category": r.category, "repo_url": r.repo_url,
                        "download_url": r.download_url,
                    })
                })
                .collect();
            Ok(json!({"items": items}))
        }
        "system.recommend_open" => {
            let key = args.get("key").and_then(Value::as_str).unwrap_or_default();
            if crate::recommend::by_key(key).is_none() {
                return Err(format!("未找到推荐项：{key}"));
            }
            omall.open_recommend_target(key);
            cx.notify();
            Ok(json!({"opened": key}))
        }
        "system.screenshot" => {
            let (img, _origin) = crate::screenshot::capture_virtual_screen()?;
            let png = crate::screenshot::encode_png(&img);
            let dir = args
                .get("dir")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| Prefs::dir().join("screenshots"));
            check_write_path(&dir)?;
            let path = crate::screenshot::save_png_bytes(&dir, &png)?;
            Ok(json!({"path": path.to_string_lossy(), "bytes": png.len()}))
        }
        "system.record_start" => {
            let base = crate::desktop::win::primary_work_area();
            let rect = crate::screenshot::PRect {
                x: args
                    .get("x")
                    .and_then(Value::as_i64)
                    .unwrap_or(base.x as i64) as i32,
                y: args
                    .get("y")
                    .and_then(Value::as_i64)
                    .unwrap_or(base.y as i64) as i32,
                w: args
                    .get("w")
                    .and_then(Value::as_i64)
                    .unwrap_or(base.w as i64) as i32,
                h: args
                    .get("h")
                    .and_then(Value::as_i64)
                    .unwrap_or(base.h as i64) as i32,
            };
            let fps = args.get("fps").and_then(Value::as_u64).unwrap_or(30) as u32;
            let bitrate = args
                .get("bitrate_kbps")
                .and_then(Value::as_u64)
                .unwrap_or(6000) as u32;
            let dir = args
                .get("dir")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| Prefs::dir().join("recordings"));
            check_write_path(&dir)?;
            crate::record::start(rect, fps, bitrate, dir)?;
            Ok(json!({"recording": true}))
        }
        "system.record_stop" => {
            crate::record::stop();
            Ok(json!({"recording": false}))
        }
        "system.record_status" => Ok(json!({
            "recording": crate::record::is_recording(),
            "last_result": crate::record::last_result(),
        })),
        "settings.get" => {
            let p = cx.global::<Prefs>().clone();
            Ok(json!({
                "theme": format!("{:?}", p.theme).to_ascii_lowercase(),
                "language": format!("{:?}", p.language).to_ascii_lowercase(),
                "ui_scale_percent": p.ui_scale_percent,
                "density": format!("{:?}", p.density).to_ascii_lowercase(),
                "close_action": format!("{:?}", p.close_action).to_ascii_lowercase(),
                "files_show_hidden": p.files_show_hidden,
                "notes_show_outline": p.notes_show_outline,
                "self_monitor_enabled": p.self_monitor_enabled,
                "download_connections": p.download_connections,
                "download_max_concurrent": p.download_max_concurrent,
                "download_dir": p.download_dir,
                "ai": {
                    "format": p.ai.format.label(),
                    "base_url": p.ai.base_url,
                    "model": p.ai.model,
                },
                "tools_config_path": config_path().to_string_lossy(),
                "permissions_path": permissions_path().to_string_lossy(),
            }))
        }
        "settings.set_theme" => {
            let theme = args
                .get("theme")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let parsed = match theme {
                "light" => crate::prefs::ThemePref::Light,
                "dark" => crate::prefs::ThemePref::Dark,
                "system" => crate::prefs::ThemePref::System,
                "one-dark" | "onedark" => crate::prefs::ThemePref::OneDark,
                "dracula" => crate::prefs::ThemePref::Dracula,
                "nord" => crate::prefs::ThemePref::Nord,
                "tokyo-night" => crate::prefs::ThemePref::TokyoNight,
                "monokai" => crate::prefs::ThemePref::Monokai,
                "github-light" => crate::prefs::ThemePref::GitHubLight,
                "solarized-light" => crate::prefs::ThemePref::SolarizedLight,
                _ => return Err(format!("未知主题：{theme}")),
            };
            let mut prefs = cx.global::<Prefs>().clone();
            prefs.theme = parsed;
            crate::settings::commit_prefs(cx, &prefs);
            Ok(json!({"theme": theme}))
        }
        "settings.set_language" => {
            let lang = args
                .get("language")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let parsed = match lang {
                "system" => crate::i18n::LanguagePref::System,
                "zh-cn" => crate::i18n::LanguagePref::ZhCn,
                "zh-tw" => crate::i18n::LanguagePref::ZhTw,
                "en" => crate::i18n::LanguagePref::En,
                _ => return Err(format!("未知语言：{lang}")),
            };
            let mut prefs = cx.global::<Prefs>().clone();
            prefs.language = parsed;
            crate::settings::commit_prefs(cx, &prefs);
            Ok(json!({"language": lang}))
        }
        "settings.clear_cache" => {
            crate::history::request_clear_all();
            crate::views::files::clear_thumbnail_caches();
            Ok(json!({"ok": true}))
        }
        _ => Err(format!("未知工具：{name}")),
    }
}

pub fn execute_tool(
    omall: &mut Omall,
    window: &mut Window,
    cx: &mut Context<Omall>,
    name: &str,
    args: &Value,
) -> Result<Value, String> {
    match name.split('.').next().unwrap_or("") {
        "app" => exec_app(omall, window, cx, name, args),
        "files" => exec_files(omall, window, cx, name, args),
        "image" => exec_image(omall, window, cx, name, args),
        "text" => exec_text(omall, window, cx, name, args),
        "markdown" => exec_text(omall, window, cx, name, args),
        "office" => exec_text(omall, window, cx, name, args),
        "archive" => exec_archive(omall, window, cx, name, args),
        "media" => exec_media(omall, window, cx, name, args),
        "download" => exec_download(omall, window, cx, name, args),
        "notes" => exec_notes(omall, window, cx, name, args),
        "clipboard" => exec_clipboard(omall, window, cx, name, args),
        "desktop" => exec_desktop(omall, window, cx, name, args),
        "browser" => exec_browser(omall, window, cx, name, args),
        "miniapp" => exec_miniapp(omall, window, cx, name, args),
        "clean" => exec_clean(omall, window, cx, name, args),
        "system" => exec_system(omall, window, cx, name, args),
        "settings" => exec_system(omall, window, cx, name, args),
        _ => Err(format!("未知工具：{name}")),
    }
}

#[cfg(test)]
mod tests;
