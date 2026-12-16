//! 插件清单（manifest）唯一声明来源：功能注册（命令/菜单）、权限、文件绑定、声明式界面与风格。
#![allow(dead_code)] // 声明式 schema：部分字段（settings/shortcut/surface 等）供后续宿主阶段消费

use std::collections::HashMap;

use serde::Deserialize;
use serde_json::Value;

#[derive(Debug, Clone, Deserialize)]
pub struct Manifest {
    pub manifest_version: String,
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub capabilities: Vec<String>,
    #[serde(default)]
    pub file_bindings: Vec<FileBinding>,
    #[serde(default)]
    pub commands: Vec<CommandDecl>,
    #[serde(default)]
    pub menus: Vec<MenuContribution>,
    #[serde(default)]
    pub settings: Vec<SettingDecl>,
    pub views: HashMap<String, ViewDecl>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FileBinding {
    #[serde(default)]
    pub extensions: Vec<String>,
    #[serde(default)]
    pub view: String,
    #[serde(default)]
    pub priority: i32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CommandDecl {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub shortcut: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MenuContribution {
    pub slot: String,
    #[serde(default)]
    pub items: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SettingDecl {
    pub key: String,
    pub label: String,
    #[serde(rename = "type", default)]
    pub kind: String,
    #[serde(default)]
    pub default: Value,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ViewDecl {
    pub title: String,
    #[serde(default)]
    pub style: ViewStyle,
    pub layout: LayoutNode,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ViewStyle {
    #[serde(default)]
    pub surface: String,
    #[serde(default)]
    pub canvas: String,
    #[serde(default)]
    pub paper: String,
    #[serde(default)]
    pub toolbar: String,
    #[serde(default)]
    pub panel: String,
    #[serde(default)]
    pub ink: String,
    #[serde(default)]
    pub muted: String,
    #[serde(default)]
    pub accent: String,
    #[serde(default)]
    pub line: String,
    #[serde(default)]
    pub preview_font: Option<String>,
    #[serde(default)]
    pub editor_font: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct LayoutNode {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub props: Value,
    #[serde(default)]
    pub fields: Vec<String>,
    #[serde(default)]
    pub slot: Option<String>,
    #[serde(default)]
    pub children: Vec<LayoutNode>,
}

impl Manifest {
    pub fn load(json: &str) -> Self {
        serde_json::from_str(json).expect("valid plugin manifest")
    }

    pub fn main_view(&self) -> &ViewDecl {
        self.views.get("main").expect("manifest has main view")
    }

    pub fn style(&self) -> &ViewStyle {
        &self.main_view().style
    }

    /// 工具栏命令顺序由 manifest.menus[slot=viewer.toolbar].items 声明。
    pub fn toolbar_commands(&self, slot: &str) -> Vec<CommandDecl> {
        let Some(menu) = self.menus.iter().find(|m| m.slot == slot) else {
            return Vec::new();
        };
        menu.items
            .iter()
            .filter_map(|id| self.commands.iter().find(|c| &c.id == id).cloned())
            .collect()
    }

    /// 状态栏展示字段由 layout 中 status_bar.fields 声明。
    pub fn status_fields(&self) -> Vec<String> {
        self.main_view()
            .layout
            .find("status_bar")
            .map(|n| n.fields.clone())
            .unwrap_or_default()
    }

    pub fn layout_has(&self, kind: &str) -> bool {
        self.main_view().layout.find(kind).is_some()
    }

    pub fn layout_prop(&self, kind: &str, prop: &str) -> Option<Value> {
        self.main_view()
            .layout
            .find(kind)
            .and_then(|n| n.props.get(prop).cloned())
    }
}

impl LayoutNode {
    pub fn find(&self, kind: &str) -> Option<&LayoutNode> {
        if self.kind == kind {
            return Some(self);
        }
        self.children.iter().find_map(|c| c.find(kind))
    }
}

#[derive(Clone)]
pub struct BuiltinManifests {
    pub image: Manifest,
    pub text: Manifest,
    pub markdown: Manifest,
    pub office: Manifest,
    pub archive: Manifest,
    pub media: Manifest,
    pub download: Manifest,
    pub files: Manifest,
    pub ai: Manifest,
}

static BUILTIN: std::sync::OnceLock<BuiltinManifests> = std::sync::OnceLock::new();

/// 启动后首次读取时解析全部内置 manifest，之后复用同一份缓存。
pub fn builtin() -> &'static BuiltinManifests {
    BUILTIN.get_or_init(|| BuiltinManifests {
        image: Manifest::load(include_str!("../plugins/image/manifest.json")),
        text: Manifest::load(include_str!("../plugins/text/manifest.json")),
        markdown: Manifest::load(include_str!("../plugins/markdown/manifest.json")),
        office: Manifest::load(include_str!("../plugins/office/manifest.json")),
        archive: Manifest::load(include_str!("../plugins/archive/manifest.json")),
        media: Manifest::load(include_str!("../plugins/media/manifest.json")),
        download: Manifest::load(include_str!("../plugins/download/manifest.json")),
        files: Manifest::load(include_str!("../plugins/files/manifest.json")),
        ai: Manifest::load(include_str!("../plugins/ai/manifest.json")),
    })
}
