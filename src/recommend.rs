//! 软件推荐数据：近期值得关注的轻量原生 Windows 软件（当前最新版快照，信息来自各项目 GitHub Releases）。

pub const SNAPSHOT_DATE: &str = "2026-12-21";

pub struct SoftwareRec {
    pub key: &'static str,
    pub name: &'static str,
    pub monogram: &'static str,
    pub color: u32,
    pub version: &'static str,
    pub updated: &'static str,
    pub license: &'static str,
    pub category: &'static str,
    pub stars: &'static str,
    pub tagline: &'static str,
    pub highlights: &'static [&'static str],
    pub repo_url: &'static str,
    pub download_url: &'static str,
    pub download_label: &'static str,
}

pub const SOFTWARE: &[SoftwareRec] = &[
    SoftwareRec {
        key: "ibisoffice",
        name: "ibisOffice",
        monogram: "ib",
        color: 0x2563eb,
        version: "v0.8.13",
        updated: "2026-12-18",
        license: "AGPL-3.0",
        category: "办公套件",
        stars: "785",
        tagline: "纯 Rust + GPU 的全新 Office 套件：DOCX / XLSX / PPTX 打开即与 Microsoft Office 同版式。",
        highlights: &[
            "从零实现的文字、表格、演示三合一，支持查看、编辑与保存，文件可回到 Office 无损打开",
            "像素级对齐 Office 渲染（7 万+ 对比测试），覆盖公式、图表、SmartArt、动画与东亚排版",
            "Windows / macOS / Linux / 浏览器 WebGPU 同源，内置无头导出与 MCP 接口",
        ],
        repo_url: "https://github.com/ibisjp/ibis-office",
        download_url: "https://github.com/ibisjp/ibis-office/releases/download/v0.8.13/ibisOffice-0.8.13-Windows.zip",
        download_label: "Windows x64 压缩包 · 约 111 MB",
    },
    SoftwareRec {
        key: "argus",
        name: "Argus",
        monogram: "Ag",
        color: 0x4f46e5,
        version: "v0.9.1",
        updated: "2026-12-17",
        license: "AGPL-3.0",
        category: "任务管理器",
        stars: "29.8k",
        tagline: "现代 Windows 任务管理器：进程、性能、网络与历史记录一站查看，Rust + GPUI 原生绘制。",
        highlights: &[
            "进程 / 应用 / 服务树状视图，支持结束进程树、优先级、效率模式与窗口定位",
            "逐进程 CPU、内存、磁盘、GPU、网络监控，以及系统读数历史记录与曲线",
            "深色 / 浅色主题、11 种语言、托盘与迷你监控；原生 GPU 界面，轻量流畅",
        ],
        repo_url: "https://github.com/Ray-lea/Argus",
        download_url: "https://github.com/Ray-lea/Argus/releases/download/v0.9.1/Argus_0.9.1_x64-setup.exe",
        download_label: "Windows x64 安装包 · 约 14.4 MB",
    },
    SoftwareRec {
        key: "lightc",
        name: "LightC",
        monogram: "LC",
        color: 0x16a34a,
        version: "v2.20.0",
        updated: "2026-12-18",
        license: "Source Available",
        category: "C 盘清理",
        stars: "5.2k",
        tagline: "免费简洁的 C 盘清理工具：快速定位大文件、缓存与系统垃圾，释放磁盘空间。",
        highlights: &[
            "一键扫描 C 盘空间占用，分类展示可清理项目与大文件，清理前可逐项确认",
            "Tauri + Rust 实现，启动快、界面简洁，支持深色主题与离线 WebView2 版本",
            "专注磁盘清理与空间分析，适合日常快速瘦身；使用前请阅读其 Source Available 许可",
        ],
        repo_url: "https://github.com/Chunyu33/light-c",
        download_url: "https://github.com/Chunyu33/light-c/releases/download/v2.20.0/LightC_2.20.0_x64-setup.exe",
        download_label: "Windows x64 安装包 · 约 5.9 MB",
    },
    SoftwareRec {
        key: "arke",
        name: "Arke",
        monogram: "Ak",
        color: 0xea580c,
        version: "v0.14.1",
        updated: "2026-12-20",
        license: "AGPL-3.0",
        category: "文件管理器",
        stars: "21.8k",
        tagline: "永不等候的 Windows 文件资源管理器：Rust + GPUI 原生绘制，多标签、双栏与即时搜索。",
        highlights: &[
            "GPU 渲染 + 后台并行，十万文件目录依然流畅；快速复制、回收站与全盘搜索",
            "多标签 / 分栏双窗格、Everything 风格搜索语法、Quick Look 快速预览与照片视图",
            "布局编辑器、主题与强调色、键盘与读屏支持；omall 文件管理即基于其源码二次开发",
        ],
        repo_url: "https://github.com/Koimsurai/Arke",
        download_url: "https://github.com/Koimsurai/Arke/releases/download/v0.14.1/arke-0.14.1-setup.exe",
        download_label: "Windows x64 安装包 · 约 16.9 MB",
    },
];

pub fn by_key(key: &str) -> Option<&'static SoftwareRec> {
    SOFTWARE.iter().find(|s| s.key == key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recommendations_are_well_formed() {
        assert!(SOFTWARE.len() >= 4);
        let mut keys = std::collections::HashSet::new();
        for rec in SOFTWARE {
            assert!(keys.insert(rec.key), "duplicate key {}", rec.key);
            assert!(rec.repo_url.starts_with("https://github.com/"));
            assert!(rec.download_url.starts_with("https://github.com/"));
            assert!(rec.version.starts_with('v'));
            assert!(!rec.highlights.is_empty());
        }
        assert_eq!(by_key("ibisoffice").map(|r| r.name), Some("ibisOffice"));
        assert_eq!(by_key("argus").map(|r| r.name), Some("Argus"));
        assert_eq!(by_key("lightc").map(|r| r.name), Some("LightC"));
        assert_eq!(by_key("arke").map(|r| r.name), Some("Arke"));
        assert!(by_key("missing").is_none());
    }
}
