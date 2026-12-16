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
  archive.rs                压缩包后端：格式识别、列表/预览、安全解压（路径/限额/压缩炸弹校验）、新建 ZIP
  history.rs                文件历史记录（程序同级目录 history.json，不可写回退 %APPDATA%\OneSoft）
  settings.rs               设置窗口：布局 / 文件关联 / 主题设置 / 功能插件市场 / 关于
  views/mod.rs              TextMeta 统计（行/列/字符/词）
  views/archive.rs          压缩包视图：条目列表 + 文本/图片预览 + 状态栏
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
  - 文件历史栏默认停靠在左侧，记录已打开文件的名称、路径、打开时间与类型；点击条目重新打开并置顶历史；「清空」清空历史；数据保存为程序同级目录 `history.json`（不可写回退 `%APPDATA%\OneSoft`）。
  - **文件历史栏**可在 设置 → 布局 中选择 上 / 下 / 左 / 右 四个方位，以及 停靠 / 悬浮 两种模式：停靠在左右时为 260×全高纵向栏，停靠在上下时为全宽 200 高横向栏；悬浮时为锚定对应方位的浮动面板（左右 300×380，上下 560×240）。
  - **图像查看 / 文本编辑器 / Markdown / 压缩包** 作为四块功能各有 开启 / 关闭 开关：开启时按文件类型在中间主区域显示对应视图；关闭时打开该类文件会在中间显示「功能已关闭」提示并给出「打开布局设置」按钮。
  - 旧版图像查看自带的底部缩略图条已移除，图像视图仅保留画布与状态栏。
- **设置窗口**（点击菜单「设置」弹出独立新窗口，左侧导航切换五个页面，默认进入布局页）：
  - **布局**：文件历史栏的开启、方位、停靠 / 悬浮；图像查看 / 文本编辑器 / Markdown / 压缩包四块功能的开启 / 关闭，修改立即刷新所有窗口。
  - **文件关联**：每个功能（图像查看 / 文本编辑器 / Markdown / 压缩包）维护自己的扩展名列表，可输入新扩展名「添加」或点击 × 移除；添加时校验格式并拒绝跨功能冲突（同一扩展名只能属于一个功能）。添加后立即写入 `HKCU\Software\Classes` 的 ProgID（`OneSoft.Image/Text/Markdown/Archive`）、图标、`shell\open\command`（`"exe" "%1"`）、扩展名默认值与 `OpenWithProgids`，尝试删除 `Explorer\FileExts\.ext\UserChoice`，写入默认应用能力注册（`HKCU\Software\OneSoft\Capabilities` + `RegisteredApplications` + `Applications\OneSoft.exe`），并调用 `SHChangeNotify(SHCNE_ASSOCCHANGED)` 通知资源管理器刷新；原默认值备份到 settings.json，移除扩展名时恢复。若 UserChoice 未被清除（被 Windows 保护），界面会提示用户到系统默认应用中确认。路由层优先使用自定义规则，其次才回退到 manifest.file_bindings。
  - **主题设置**：`白天`（全局浅色壳层 + 文本 / Markdown 使用 manifest 纸面色彩）与 `暗黑`（全局 Argus 暗色，文本查看与 Markdown 阅读 / 编辑保持一致暗色），切换立即应用到所有窗口并持久化。
  - **功能插件市场**：列出内置启用的四个插件（图像查看 / 文本编辑器 / Markdown / 压缩包）与规划中的插件（Office 查看、视频播放、文件下载、图片格式转换、哈希校验）。
  - **关于**：版本 v0.1.0 与产品说明。
- **下拉菜单**：左键点击外部自动收起；菜单项直接打开设置窗口的对应页面（设置 → 文件关联，功能插件市场 → 插件市场页，关于 → 关于页）。

## 4.1 三个视图

配色由 manifest.style 与当前主题共同决定：暗黑主题下文本 / Markdown 切到暗色内容配色（纸面 #17191d、墨迹 #e7e9ef、强调 #4cc2ff），白天主题使用 manifest 声明的暖纸面配色（#faf7f0 / #26231d / #b45309）；图像查看保持 manifest 声明的深色沉浸画布。

1. **图像查看（深色沉浸）**：顶部工具菜单栏（`image.open/prev/next/zoom_out/zoom_in/rotate/fit/set_wallpaper`）+ 居中画布（`canvas` + `window.paint_image` + `RenderImage`，按容器尺寸 fit × zoom，支持 25%–400%）+ 状态栏（尺寸、体积、缩放、序号，附带通知信息）；自带缩略图条已移除。支持打开本地图片（rfd，最大边 2400 重采样）、旋转（重编码 PNG）、切换示例图。
   - **PDF 支持**：`.pdf` 绑定到图像查看；使用纯 Rust `hayro 0.10`（无 C 依赖 / 无 WebView2）把每页渲染为位图，长边约 1600px（缩放 1.0–2.5）；多页作为连续条目以「上一张 / 下一张」翻页，逐页懒加载、切页时释放其它 PDF 页位图控制内存；页数上限 2000。
   - **设为桌面壁纸**：把当前图片或 PDF 当前页编码为 PNG 写入 `%APPDATA%\OneSoft\wallpapers\wallpaper.png`，调用 `SystemParametersInfoW(SPI_SETDESKWALLPAPER, ...)` 设置 Windows 桌面壁纸，结果显示在状态栏。
2. **文本编辑器（paper/light）**：顶部工具菜单栏（打开文本、保存）+ 全高 mono 编辑区（gpui-component `Textarea` / `TextareaState`，可编辑、光标定位）+ 状态栏（行/列、行数、字符、词、UTF-8、纯文本），输入时通过 `InputEvent::Change` 订阅刷新状态。
3. **Markdown（paper/衬线）**：左大纲（段落标题按级别缩进，点击 `ScrollHandle::scroll_to_item` 定位到对应块）+ 右上 `阅读/编辑` 分段切换 + 衬线阅读预览（pulldown-cmark 解析为 Heading/Paragraph/Quote/Code/List/Rule/Table；行内粗体/斜体/行内代码用 `StyledText + TextRun` 渲染并正确折行）+ 状态栏（行列、词数、UTF-8、模式）。

## 4.2 压缩包功能

- 依赖选型（尽量小、纯 Rust、无 C 工具链）：`zip`（仅 deflate-flate2，无加密/ppmd/xz 等默认特性）、`sevenz-rust2`（关闭默认特性，仅开 deflate，LZMA/LZMA2 为内置）、`tar`、`flate2`（rust_backend）、`lzma-rust2`（xz）、`ruzstd`（zstd 解码）、`bzip2-rs`（bzip2 解码）。
- 支持格式：`zip`、`7z`、`tar`、`tar.gz/.tgz`、`tar.xz/.txz`、`tar.zst/.tzst`、`tar.bz2/.tbz2` 与单文件 `gz / xz / zst / bz2`；新建压缩包目前输出 ZIP（Deflate 级别 6）。
- 查看：条目列表（名称/大小/目录）+ 文本类内嵌预览（64 KiB 上限，截断标注）+ 图片内嵌预览（16 MiB 上限，超限提示解压后查看）。
- 安全：`safe_rel_path` 拒绝绝对路径、`..`、盘符/冒号、非法字符、结尾空格/点、Windows 设备名（CON/PRN/AUX/NUL/COM1..）；拒绝重复路径（忽略大小写）；不创建任何符号/硬链接（跳过并计数）；ZIP/7z 解压前校验条目数（10,000）、单文件（1 GiB）、总大小（4 GiB）与压缩比（>200 且 >16 MiB 判为炸弹），流式写出时按实际字节再次限额；目标文件使用 `create_new`，拒绝覆盖已有文件。
- 参考：[packwing](https://github.com/hivepaas/packwing) / hivepack 的格式覆盖与安全原则；实现上按体积约束选择了更小的独立 crate 组合。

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
- 默认布局：左侧 260px 文件历史栏（历史写入程序同级 `history.json`）+ 中间图像主视图（已无缩略图条）。
- 文件历史栏右侧停靠 + 图像查看功能关闭：右侧历史栏、中间「图像查看功能已关闭」提示页（含打开布局设置按钮）正常显示。
- 文件历史栏顶部停靠 + 图像查看开启：顶部全宽历史条 + 下方图像主视图正常显示。
- 截图：`_outPut/20261216_onesoft-history-top.png`、`_outPut/20261216_onesoft-history-right.png`。

### 压缩包功能（2026-12-16 追加验证，纯无窗口测试）

- 新增 `src/archive.rs` 单元测试 4 项，`cargo test` 共 7 项全部通过：
  - ZIP 新建 → 列表 → 预览读取 → 解压往返；
  - 路径穿越 / 绝对路径 / 盘符 / 设备名拒绝，反斜杠与中文路径放行；
  - 重复条目（大小写不敏感）拒绝、目标已存在拒绝覆盖且不改动原文件；
  - tar 列表/解压、tar.gz 列表/解压往返。
- 未启动任何 GUI 窗口（遵守静默测试要求）；界面部分由编译与状态逻辑保证，待用户运行 exe 目视确认。

### PDF 与桌面壁纸（2026-12-16 追加验证，纯无窗口测试）

- 新增 `views::image::tests::pdf_page_renders_to_bitmap`：构造最小 PDF（Helvetica 文本）→ hayro 渲染 → 校验输出位图尺寸 500×250，`cargo test` 10 项全部通过。
- 未启动 GUI、未修改真实桌面壁纸；界面与系统壁纸设置请用户运行 exe 实测。
- 体积：release exe 由 30.3 MB 增至 36.7 MB（+6.4 MB，来自 hayro/vello_cpu 纯 Rust PDF 渲染栈）。
- 发布包：`_outPut/20261216_onesoft-v0.2.0-win64.zip`（v0.1.0 包内 exe 正在运行被锁定，未覆盖）。

## 7. 已知限制 / 下一步

- 工具栏上的快捷键（`Ctrl+O` / `R` / `Ctrl+E` 等）仅声明在 manifest，尚未接入 GPUI 动作键位绑定。
- 文本/Markdown 行号栏未做；图片双击放大未接线（按钮已可用）；保存首次会弹保存对话框。
- 文件关联写入 HKCU（Classes + 默认应用能力注册）并尽力清除 UserChoice、调用 SHChangeNotify；若被 Windows 的 UserChoice 保护机制拦截，界面会提示到系统默认应用中确认。移除扩展名可恢复关联前的 `.ext` 默认 ProgID 备份（已删除的 UserChoice 不可恢复，系统会回落到备份的默认程序）。
- 插件市场目前为展示页（内置 3 个启用 + 规划中列表），安装 / 卸载第三方插件包待后续实现。
- 悬浮文件历史栏使用固定尺寸与预设锚点位置，暂不支持拖拽移动 / 缩放。
- 下一阶段：Office / 视频两个视图，以及插件包目录扫描 + 运行时加载。
- PDF：纯页面渲染浏览（缩放 / 旋转 / 设为壁纸）；不支持文本选择、表单、批注与加密 PDF；设为桌面壁纸仅 Windows。
