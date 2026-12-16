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
  app.rs                    壳层：标题栏（OneSoft | 文件名）、顶部工具菜单栏、下拉多功能菜单、打开设置窗口；命令行文件路径 → manifest.file_bindings 路由
  prefs.rs                  应用偏好持久化（%APPDATA%\OneSoft\settings.json）：主题、关联状态、原关联备份、面板布局
  assoc.rs                  Windows 文件关联（HKCU\Software\Classes 的 ProgID / 扩展名 / OpenWithProgids / 命令）
  history.rs                文件历史记录（程序同级目录 history.json，不可写回退 %APPDATA%\OneSoft）
  settings.rs               设置窗口：布局 / 文件关联 / 主题设置 / 功能插件市场 / 关于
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

## 4. 顶部区域、菜单与设置窗口

- **标题栏**：`OneSoft │ 当前文件名`（打开文件后自动更新）+ 拖拽区 + 右侧窗口控制按钮。在**最小化按钮左侧**新增最小化多功能菜单按钮，点击下拉 设置 / 功能插件市场 / 关于（右对齐悬浮在按钮下方）。
- **工具菜单栏**：当前视图 manifest 声明的工具栏命令，右侧为视图名称与版本胶囊。不设视图 tab 分类——文件类型由双击/命令行路径经 `file_bindings` 自动判断，从工具栏「打开…」选其他文件即可切换对应视图。
- **动态布局与文件历史**：
  - 文件历史栏默认停靠在左侧，记录已打开文件的名称、路径、打开时间与类型；点击条目重新打开并置顶历史；「清空」清空历史；数据保存为程序同级目录 `history.json`。
  - 布局配置（`prefs.layout`）支持 4 个面板（history / image / text / markdown），每个面板有 `enabled`、`side`（上 / 下 / 左 / 右）、`mode`（停靠 / 悬浮）。
  - 停靠面板按方位聚合：上 / 下形成横向条带（高 250），左 / 右形成纵向条带（宽 260，含视图面板时 400）；悬浮面板以绝对定位锚定在对应方位（历史 280×340，视图 500×360）。
  - 当前文件对应的功能面板开启时，文件在其面板中显示，中间区域显示「工作台」概览；未开启时直接显示在中间主区域。
  - 旧版图像查看自带的底部缩略图条已移除，图像视图仅保留画布与状态栏。
- **设置窗口**（点击菜单「设置」弹出独立新窗口，左侧导航切换五个页面，默认进入布局页）：
  - **布局**：开关各面板并选择方位、停靠 / 悬浮，修改立即刷新所有窗口。
  - **文件关联**：图片 / 文本 / Markdown 三组格式，可一键「设为默认打开方式」或「取消关联」。关联时在 `HKCU\Software\Classes` 写入 ProgID（`OneSoft.Image/Text/Markdown`）、图标、`shell\open\command`（`"exe" "%1"`）、扩展名默认值与 `OpenWithProgids`，并尽力清除旧的 UserChoice；原默认值备份到 settings.json，取消关联时恢复。
  - **主题设置**：`白天`（全局浅色壳层 + 文本 / Markdown 使用 manifest 纸面色彩）与 `暗黑`（全局 Argus 暗色，文本查看与 Markdown 阅读 / 编辑保持一致暗色），切换立即应用到所有窗口并持久化。
  - **功能插件市场**：列出内置启用的三个插件与规划中的插件（Office 查看、视频播放、压缩解压、文件下载、图片格式转换、哈希校验、PDF 阅读）。
  - **关于**：版本 v0.1.0 与产品说明。
- **下拉菜单**：左键点击外部自动收起；菜单项直接打开设置窗口的对应页面（设置 → 文件关联，功能插件市场 → 插件市场页，关于 → 关于页）。

## 4.1 三个视图

配色由 manifest.style 与当前主题共同决定：暗黑主题下文本 / Markdown 切到暗色内容配色（纸面 #17191d、墨迹 #e7e9ef、强调 #4cc2ff），白天主题使用 manifest 声明的暖纸面配色（#faf7f0 / #26231d / #b45309）；图像查看保持 manifest 声明的深色沉浸画布。

1. **图像查看（深色沉浸）**：顶部工具菜单栏（`image.open/prev/next/zoom_out/zoom_in/rotate/fit`）+ 居中画布（`canvas` + `window.paint_image` + `RenderImage`，按容器尺寸 fit × zoom，支持 25%–400%）+ 状态栏（尺寸、体积、缩放、序号）；自带缩略图条已移除。支持打开本地图片（rfd，最大边 2400 重采样）、旋转（重编码 PNG）、切换示例图。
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
  - `20261216_onesoft-menu.png`（左侧多功能下拉菜单：设置 / 功能插件市场 / 关于）
  - `20261216_onesoft-settings-associations.png`（设置 · 文件关联，暗色）
  - `20261216_onesoft-settings-theme-dark.png` / `...-theme-light.png`（主题设置 · 暗黑 / 白天）
  - `20261216_onesoft-settings-market.png` / `...-about.png`（插件市场 / 关于）
  - `20261216_onesoft-markdown-dark.png` / `...-markdown-light.png`（暗黑与白天主题下的 Markdown）
  - `20261216_onesoft-text-dark.png`（暗黑主题下的文本编辑器）
  - `20261216_onesoft-image-light.png`（白天主题下的主窗口）
- 交互验证：缩放按钮 → 状态栏 `缩放 125%` 且画布放大；旋转 → 尺寸由 `1200 × 800` 变 `800 × 1200` 且缩略图同步；Markdown 点击「编辑」切换成功（mono 源码模式），点击编辑区后状态栏由 `行 1，列 1` 变为 `行 10，列 99`；命令行传 `.md` / `.json` 文件均按 manifest.file_bindings 正确路由到对应视图并显示在标题栏。

### 动态布局与文件历史（2026-12-16 追加验证）

- `cargo test`：`assoc` / `prefs` 共 3 项测试通过（旧配置缺 layout 字段自动回退默认布局、布局序列化往返、隔离注册表关联恢复）。
- 默认布局：左侧 260px 文件历史栏（显示打开的截图文件，历史写入 `target/debug/history.json`）+ 中间图像主视图（已无缩略图条）。
- 混合布局（将 settings.json 配为 history 左停靠 / image 上停靠 / markdown 下停靠 / text 右悬浮）：顶部图像面板、底部 Markdown 面板、左侧历史栏、右侧悬浮文本面板与中间工作台同时正确显示。
- 设置 → 布局页：4 张面板配置卡（已开启徽标、方位四选、停靠 / 悬浮二选、开启 / 关闭按钮）正常渲染。
- 截图：`_outPut/20261216_onesoft-layout-default.png`、`20261216_onesoft-layout-mixed.png`、`20261216_onesoft-settings-layout.png`。

## 7. 已知限制 / 下一步

- 工具栏上的快捷键（`Ctrl+O` / `R` / `Ctrl+E` 等）仅声明在 manifest，尚未接入 GPUI 动作键位绑定。
- 文本/Markdown 行号栏未做；图片双击放大未接线（按钮已可用）；保存首次会弹保存对话框。
- 文件关联写入 HKCU 并尽力清除 UserChoice；在 Windows 10/11 上如仍弹出「选择打开方式」，需选择 OneSoft 并勾选「始终使用此应用」。取消关联可恢复关联前的 `.ext` 默认 ProgID 备份（已删除的 UserChoice 不可恢复，系统会回落到备份的默认程序）。
- 插件市场目前为展示页（内置 3 个启用 + 规划中列表），安装 / 卸载第三方插件包待后续实现。
- 悬浮面板使用固定尺寸与预设锚点位置，暂不支持拖拽移动 / 缩放；停靠条带尺寸为固定值。
- 下一阶段：Office / 视频 / 压缩包三个视图，以及插件包目录扫描 + 运行时加载。
