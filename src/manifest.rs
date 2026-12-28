//! 插件清单（manifest）唯一声明来源：功能注册（命令/菜单）、文件绑定与声明式界面/风格。

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Deserialize)]
pub struct Manifest {
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub file_bindings: Vec<FileBinding>,
    #[serde(default)]
    pub commands: Vec<CommandDecl>,
    #[serde(default)]
    pub menus: Vec<MenuContribution>,
    pub views: HashMap<String, ViewDecl>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FileBinding {
    #[serde(default)]
    pub extensions: Vec<String>,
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
pub struct ViewDecl {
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

/// 设置页「样式注入」：按功能覆盖 manifest 的样式 token。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StyleOverride {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canvas: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paper: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub toolbar: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub panel: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ink: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub muted: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_font: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub editor_font: Option<String>,
}

impl StyleOverride {
    fn non_empty(v: &Option<String>) -> bool {
        v.as_deref().is_some_and(|s| !s.trim().is_empty())
    }

    pub fn is_empty(&self) -> bool {
        !Self::non_empty(&self.surface)
            && !Self::non_empty(&self.canvas)
            && !Self::non_empty(&self.paper)
            && !Self::non_empty(&self.toolbar)
            && !Self::non_empty(&self.panel)
            && !Self::non_empty(&self.ink)
            && !Self::non_empty(&self.muted)
            && !Self::non_empty(&self.accent)
            && !Self::non_empty(&self.line)
            && !Self::non_empty(&self.preview_font)
            && !Self::non_empty(&self.editor_font)
    }

    pub fn validate(&self) -> Result<(), String> {
        let colors = [
            ("canvas", &self.canvas),
            ("paper", &self.paper),
            ("toolbar", &self.toolbar),
            ("panel", &self.panel),
            ("ink", &self.ink),
            ("muted", &self.muted),
            ("accent", &self.accent),
            ("line", &self.line),
        ];
        for (key, value) in colors {
            if let Some(v) = value {
                let v = v.trim();
                if v.is_empty() {
                    continue;
                }
                let hex = v.strip_prefix('#').unwrap_or("");
                if !(hex.len() == 3 || hex.len() == 6 || hex.len() == 8)
                    || !hex.chars().all(|c| c.is_ascii_hexdigit())
                {
                    return Err(format!(
                        "样式 {key} 需要 #RGB / #RRGGBB / #RRGGBBAA 颜色值：{v}"
                    ));
                }
            }
        }
        if let Some(v) = &self.surface {
            let v = v.trim();
            if !v.is_empty() && v != "dark" && v != "paper" {
                return Err(format!("样式 surface 只能是 dark 或 paper：{v}"));
            }
        }
        Ok(())
    }

    pub fn apply(&self, style: &mut ViewStyle) {
        macro_rules! apply_str {
            ($($f:ident),+ $(,)?) => {
                $(
                    if let Some(v) = &self.$f {
                        let v = v.trim();
                        if !v.is_empty() {
                            style.$f = v.to_string();
                        }
                    }
                )+
            };
        }
        apply_str!(
            surface, canvas, paper, toolbar, panel, ink, muted, accent, line
        );
        if let Some(v) = &self.preview_font {
            let v = v.trim();
            style.preview_font = if v.is_empty() {
                None
            } else {
                Some(v.to_string())
            };
        }
        if let Some(v) = &self.editor_font {
            let v = v.trim();
            style.editor_font = if v.is_empty() {
                None
            } else {
                Some(v.to_string())
            };
        }
    }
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
    pub clean: Manifest,
    pub monitor: Manifest,
    pub notes: Manifest,
    pub clipboard: Manifest,
    pub desktop: Manifest,
    pub recommend: Manifest,
    pub browser: Manifest,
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
        clean: Manifest::load(include_str!("../plugins/clean/manifest.json")),
        monitor: Manifest::load(include_str!("../plugins/monitor/manifest.json")),
        notes: Manifest::load(include_str!("../plugins/notes/manifest.json")),
        clipboard: Manifest::load(include_str!("../plugins/clipboard/manifest.json")),
        desktop: Manifest::load(include_str!("../plugins/desktop/manifest.json")),
        recommend: Manifest::load(include_str!("../plugins/recommend/manifest.json")),
        browser: Manifest::load(include_str!("../plugins/browser/manifest.json")),
    })
}
