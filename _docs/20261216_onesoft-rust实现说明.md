# OneSoft Rust 版实现说明（Argus 风格基准 · 首批三视图）

日期：2026-12-16

## 1. 参考的源码与借鉴点

| 项目 | 地址 | 技术栈 | 借鉴内容 |
| --- | --- | --- | --- |
| Argus | https://github.com/Ray-lea/Argus | Rust + GPUI（gpui-kit 0.12） | 暗色语义色板（window-bg #202020 / ink #f1f2f6 / accent #4cc2ff / layer 4% 白 / stroke 7% 白）；自绘标题栏 + `WindowControlArea` 原生最小化/最大化/关闭；顶部导航标签 + 16×3 强调下划线；圆角卡片工作区；底部状态栏；Segoe UI Variable Text + Microsoft YaHei UI 字体体系 |
| Arke | https://github.com/Koimsurai/Arke | Rust + GPUI（gpui-pre） | 设计系统 crate 与 token 组织方式；自绘 SVG 单色图标（`AssetSource` 嵌入 + `text_color` 着色）；Markdown 解析为 block 树后原生渲染（非 WebView）；图片预览用 `RenderImage` 绘制并做 fit / 缩放 |

> 两个参考项目均为 AGPL-3.0；本工程仅借鉴其架构思路、视觉 token 数值与 GPUI 用法，未复制其源码文件。

## 2. 工程结构

```
Cargo.toml
plugins/
  image/manifest.json       图像查看声明：命令、菜单、文件绑定、style、layout
  text/manifest.json        文本编辑器声明
  markdown/manifest.json    Markdown 声明
assets/icons/*.svg          单色线框图标（GPUI 作为 mask 着色）
src/
  main.rs                   应用入口：gpui_kit application + with_assets + open_window
  theme.rs                  Argus 风格基准色 token 与字体常量
  assets.rs                 Icon 枚举 + AssetSource 嵌入 SVG
  manifest.rs               manifest schema（serde）与读取辅助（toolbar/status_fields/layout）
  samples.rs                3 张程序生成的示例图 + 文本/Markdown 示例文档
  app.rs                    壳层：标题栏、导航标签、标签路由；命令行文件路径 → manifest.file_bindings 路由
  views/mod.rs              TextMeta 统计（行/列/字符/词）
  views/image.rs            图像查看（深色沉浸）
  views/text.rs             文本编辑器（paper/light）
  views/markdown.rs         Markdown（大纲 + 阅读/编辑 + 衬线预览 + 解析器）
```

## 3. Manifest 驱动（自定义配置声明界面与风格）

- **功能注册**：`commands` 声明命令 id / 标题 / 快捷键；`menus[slot="viewer.toolbar"].items` 决定工具栏按钮及顺序，宿主按顺序渲染。
- **文件路由**：`file_bindings`（extensions + priority）是唯一的扩展名路由来源，双击/命令行传参按 priority 选中插件。
- **权限/能力**：`capabilities` 声明（`fs.read:image/*` 等），本阶段用于声明展示。
- **界面配置**：`views.main.layout` 描述组件树（`toolbar / image_viewport / thumbnail_strip / code_editor / outline / tabs / markdown_preview / status_bar`），`status_bar.fields` 决定状态栏字段与顺序。
- **风格 token**：`views.main.style` 声明 `surface / canvas / paper / ink / muted / accent / line / preview_font / editor_font`，宿主用 `theme::parse_hex` 解析后传入对应渲染器。每个视图因此拥有独立的配色与字体。

## 4. 三个视图

顶部区域分两层（对齐 Argus 风格）：**标题栏**（品牌 OneSoft + 分隔线 + 当前文件名 + 拖拽区 + 窗口按钮）与**工具菜单栏**（当前视图 manifest 声明的工具栏命令 + 右侧视图/版本胶囊）。不设视图 tab 分类——文件类型由双击/命令行路径经 `file_bindings` 自动判断，从工具栏「打开…」选其他文件即可切换对应视图。各视图卡片内不再有重复的文件信息/按钮行。

1. **图像查看（深色沉浸）**：顶部工具菜单栏（`image.open/prev/next/zoom_out/zoom_in/rotate/fit`）+ 居中画布（`canvas` + `window.paint_image` + `RenderImage`，按容器尺寸 fit × zoom，支持 25%–400%）+ 底部缩略图条 + 状态栏（尺寸、体积、缩放、序号）。支持打开本地图片（rfd，最大边 2400 重采样）、旋转（重编码 PNG 并同步缩略图）、切换示例图。
2. **文本编辑器（paper/light）**：顶部工具菜单栏（打开文本、保存）+ 全高 mono 编辑区（gpui-component `Textarea` / `TextareaState`，可编辑、光标定位）+ 状态栏（行/列、行数、字符、词、UTF-8、纯文本），输入时通过 `InputEvent::Change` 订阅刷新状态。
3. **Markdown（paper/衬线）**：左大纲（段落标题按级别缩进，点击 `ScrollHandle::scroll_to_item` 定位到对应块）+ 右上 `阅读/编辑` 分段切换 + 衬线阅读预览（pulldown-cmark 解析为 Heading/Paragraph/Quote/Code/List/Rule/Table；行内粗体/斜体/行内代码用 `StyledText + TextRun` 渲染并正确折行）+ 状态栏（行列、词数、UTF-8、模式）。

## 5. 构建与运行

```bash
cargo build            # 首次约 5 分钟（gpui-kit 依赖）
./target/debug/onesoft.exe                       # 默认打开图像查看（3 张生成示例图）
./target/debug/onesoft.exe path/to/notes.txt     # 按 manifest.file_bindings 路由到文本编辑器
./target/debug/onesoft.exe path/to/readme.md     # 路由到 Markdown
./target/debug/onesoft.exe path/to/pic.png       # 路由到图像查看
```

工具链：`rustc 1.100.1`（gpui-pre 0.12 用到 `trim_prefix_suffix` 等较新标准库，已通过 `rustup update stable` 升级；Cargo.toml 标 `rust-version = "1.100"`）。

## 6. 实测记录（2026-12-16）

- `cargo check` / `cargo build` 通过，0 warning。
- 截图归档于 `_outPut/`：
  - `20261216_onesoft-image.png`（图像查看：标题栏显示 `OneSoft | morning-mist.png`，工具菜单栏为图片命令）
  - `20261216_onesoft-text.png`（文本视图 + 状态栏统计）
  - `20261216_onesoft-markdown.png`（真实设计文档阅读视图：大纲 / 表格折行 / 引用 / 行内样式）
- 交互验证：缩放按钮 → 状态栏 `缩放 125%` 且画布放大；旋转 → 尺寸由 `1200 × 800` 变 `800 × 1200` 且缩略图同步；Markdown 点击「编辑」切换成功（mono 源码模式），点击编辑区后状态栏由 `行 1，列 1` 变为 `行 10，列 99`；命令行传 `.md` / `.json` 文件均按 manifest.file_bindings 正确路由到对应视图并显示在标题栏。

## 7. 已知限制 / 下一步

- 工具栏上的快捷键（`Ctrl+O` / `R` / `Ctrl+E` 等）仅声明在 manifest，尚未接入 GPUI 动作键位绑定。
- 文本/Markdown 行号栏未做；图片双击放大未接线（按钮已可用）；保存首次会弹保存对话框。
- 样式 token 目前是 hex，后续可扩展为与 Argus 一致的 rgba/semantic token。
- 下一阶段：Office / 视频 / 压缩包三个视图，以及插件包目录扫描 + 运行时加载。
