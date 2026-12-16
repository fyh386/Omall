# omall Rust 版实现说明（Argus 风格基准 · 首批三视图）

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
assets/omall.ico          品牌图标（16–256 多尺寸 ICO）
omall.rc                  Windows 资源脚本（图标 + VERSIONINFO）
build.rs                    构建时用 Windows SDK rc.exe 编译资源并链接进 exe
src/
  main.rs                   应用入口：gpui_kit application + with_assets + open_window
  theme.rs                  Argus 风格基准色 token 与字体常量
  assets.rs                 Icon 枚举 + AssetSource 嵌入 SVG
  manifest.rs               manifest schema（serde）与读取辅助（toolbar/status_fields/layout）
  samples.rs                3 张程序生成的示例图 + 文本/Markdown 示例文档
  app.rs                    壳层：标题栏（omall | 文件名）、顶部工具菜单栏、下拉多功能菜单、打开设置窗口；命令行文件路径 → manifest.file_bindings 路由
  prefs.rs                  应用偏好持久化（%APPDATA%\omall\settings.json）：主题、关联状态、原关联备份、面板布局
  assoc.rs                  Windows 文件关联（HKCU\Software\Classes 的 ProgID / 扩展名 / OpenWithProgids / 命令）
  archive.rs                压缩包后端：格式识别、列表/预览、安全解压（路径/限额/压缩炸弹校验）、新建 ZIP
  history.rs                文件历史记录（程序同级目录 history.json，不可写回退 %APPDATA%\omall）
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

- **标题栏**：`omall │ 当前文件名`（打开文件后自动更新）+ 拖拽区 + 右侧窗口控制按钮。在**最小化按钮左侧**新增最小化多功能菜单按钮，点击下拉 设置 / 功能插件市场 / 关于（右对齐悬浮在按钮下方）。
- **工具菜单栏**：当前视图 manifest 声明的工具栏命令，右侧为视图名称与版本胶囊。不设视图 tab 分类——文件类型由双击/命令行路径经 `file_bindings` 自动判断，从工具栏「打开…」选其他文件即可切换对应视图。
- **动态布局与文件历史**：
  - 文件历史栏默认停靠在左侧，记录已打开文件的名称、路径、打开时间与类型；点击条目重新打开并置顶历史；「清空」清空历史；数据保存为程序同级目录 `history.json`（不可写回退 `%APPDATA%\omall`）。
  - **文件历史栏**可在 设置 → 布局 中选择 上 / 下 / 左 / 右 四个方位，以及 停靠 / 悬浮 两种模式：停靠在左右时为 260×全高纵向栏，停靠在上下时为全宽 200 高横向栏；悬浮时为锚定对应方位的浮动面板（左右 300×380，上下 560×240）。
  - **图像查看 / 文本编辑器 / Markdown / 压缩包** 作为四块功能各有 开启 / 关闭 开关：开启时按文件类型在中间主区域显示对应视图；关闭时打开该类文件会在中间显示「功能已关闭」提示并给出「打开布局设置」按钮。
  - 旧版图像查看自带的底部缩略图条已移除，图像视图仅保留画布与状态栏。
- **设置窗口**（点击菜单「设置」弹出独立新窗口，左侧导航切换五个页面，默认进入布局页）：
  - **布局**：文件历史栏的开启、方位、停靠 / 悬浮；图像查看 / 文本编辑器 / Markdown / 压缩包 / 媒体播放五块功能的开启 / 关闭，修改立即刷新所有窗口。
  - **文件关联**：每个功能（图像查看 / 文本编辑器 / Markdown / 压缩包 / 媒体播放）维护自己的扩展名列表，可输入新扩展名「添加」或点击 × 移除；添加时校验格式并拒绝跨功能冲突（同一扩展名只能属于一个功能）。添加后立即写入 `HKCU\Software\Classes` 的 ProgID（`omall.Image/Text/Markdown/Archive`）、图标、`shell\open\command`（`"exe" "%1"`）、扩展名默认值与 `OpenWithProgids`，尝试删除 `Explorer\FileExts\.ext\UserChoice`，写入默认应用能力注册（`HKCU\Software\omall\Capabilities` + `RegisteredApplications` + `Applications\omall.exe`），并调用 `SHChangeNotify(SHCNE_ASSOCCHANGED)` 通知资源管理器刷新；原默认值备份到 settings.json，移除扩展名时恢复。若 UserChoice 未被清除（被 Windows 保护），界面会提示用户到系统默认应用中确认。路由层优先使用自定义规则，其次才回退到 manifest.file_bindings。
  - **主题设置**：`白天`（全局浅色壳层 + 文本 / Markdown 使用 manifest 纸面色彩）与 `暗黑`（全局 Argus 暗色，文本查看与 Markdown 阅读 / 编辑保持一致暗色），切换立即应用到所有窗口并持久化。
  - **功能插件市场**：列出内置启用的五个插件（图像查看 / 文本编辑器 / Markdown / 压缩包 / 媒体播放）与规划中的插件（Office 查看、文件下载、图片格式转换、哈希校验）。
  - **关于**：版本 v0.1.0 与产品说明。
- **下拉菜单**：左键点击外部自动收起；菜单项直接打开设置窗口的对应页面（设置 → 文件关联，功能插件市场 → 插件市场页，关于 → 关于页）。

## 4.1 三个视图

配色由 manifest.style 与当前主题共同决定：暗黑主题下文本 / Markdown 切到暗色内容配色（纸面 #17191d、墨迹 #e7e9ef、强调 #4cc2ff），白天主题使用 manifest 声明的暖纸面配色（#faf7f0 / #26231d / #b45309）；图像查看保持 manifest 声明的深色沉浸画布。

1. **图像查看（深色沉浸）**：顶部工具菜单栏（`image.open/prev/next/zoom_out/zoom_in/rotate/fit/set_wallpaper`）+ 居中画布（`canvas` + `window.paint_image` + `RenderImage`，按容器尺寸 fit × zoom，支持 25%–400%）+ 状态栏（尺寸、体积、缩放、序号，附带通知信息）；自带缩略图条已移除。支持打开本地图片（rfd，最大边 2400 重采样）、旋转（重编码 PNG）、切换示例图。
   - **PDF 支持**：`.pdf` 绑定到图像查看；使用纯 Rust `hayro 0.10`（无 C 依赖 / 无 WebView2）把每页渲染为位图，长边约 1600px（缩放 1.0–2.5）；多页作为连续条目以「上一张 / 下一张」翻页，逐页懒加载、切页时释放其它 PDF 页位图控制内存；页数上限 2000。
   - **设为桌面壁纸**：把当前图片或 PDF 当前页编码为 PNG 写入 `%APPDATA%\omall\wallpapers\wallpaper.png`，调用 `SystemParametersInfoW(SPI_SETDESKWALLPAPER, ...)` 设置 Windows 桌面壁纸，结果显示在状态栏。
2. **文本编辑器（paper/light）**：顶部工具菜单栏（打开文本、保存）+ 全高 mono 编辑区（gpui-component `Textarea` / `TextareaState`，可编辑、光标定位）+ 状态栏（行/列、行数、字符、词、UTF-8、纯文本），输入时通过 `InputEvent::Change` 订阅刷新状态。
3. **Markdown（paper/衬线）**：左大纲（段落标题按级别缩进，点击 `ScrollHandle::scroll_to_item` 定位到对应块）+ 右上 `阅读/编辑` 分段切换 + 衬线阅读预览（pulldown-cmark 解析为 Heading/Paragraph/Quote/Code/List/Rule/Table；行内粗体/斜体/行内代码用 `StyledText + TextRun` 渲染并正确折行）+ 状态栏（行列、词数、UTF-8、模式）。

## 4.2 压缩包功能

- 依赖选型（尽量小、纯 Rust、无 C 工具链）：`zip`（仅 deflate-flate2，无加密/ppmd/xz 等默认特性）、`sevenz-rust2`（关闭默认特性，仅开 deflate，LZMA/LZMA2 为内置）、`tar`、`flate2`（rust_backend）、`lzma-rust2`（xz）、`ruzstd`（zstd 解码）、`bzip2-rs`（bzip2 解码）。
- 支持格式：`zip`、`7z`、`tar`、`tar.gz/.tgz`、`tar.xz/.txz`、`tar.zst/.tzst`、`tar.bz2/.tbz2` 与单文件 `gz / xz / zst / bz2`；新建压缩包目前输出 ZIP（Deflate 级别 6）。
- 查看：条目列表（名称/大小/目录）+ 文本类内嵌预览（64 KiB 上限，截断标注）+ 图片内嵌预览（16 MiB 上限，超限提示解压后查看）。
- 安全：`safe_rel_path` 拒绝绝对路径、`..`、盘符/冒号、非法字符、结尾空格/点、Windows 设备名（CON/PRN/AUX/NUL/COM1..）；拒绝重复路径（忽略大小写）；不创建任何符号/硬链接（跳过并计数）；ZIP/7z 解压前校验条目数（10,000）、单文件（1 GiB）、总大小（4 GiB）与压缩比（>200 且 >16 MiB 判为炸弹），流式写出时按实际字节再次限额；目标文件使用 `create_new`，拒绝覆盖已有文件。
- 参考：[packwing](https://github.com/hivepaas/packwing) / hivepack 的格式覆盖与安全原则；实现上按体积约束选择了更小的独立 crate 组合。

## 4.3 媒体播放功能（新增）

- 参考主流开源播放器，采用 **mpv / libmpv** 作为播放内核（FFmpeg 负责多格式解封装与解码；硬件解码支持 D3D11VA 等，`--hwdec=auto-safe` 自动选择并在不可用时回退软件解码）。为控制主程序体积，`libmpv-2.dll` 不静态打包进 exe，而是运行时按顺序从 `OMALL_MPV_DLL`、exe 同级目录（含 `mpv/` 子目录）、`PATH` 动态加载（`libloading` + 手写最小 FFI，`src/media.rs`）；缺失时媒体视图显示明确提示，其余功能不受影响。
- 渲染：`mpv_render_context` 使用 `sw`（软件渲染）后端，独立渲染线程按视频尺寸（长边上限 1920、保持宽高比、偶数对齐）调用 `mpv_render_context_render` 输出 `bgr0` 帧并补齐 alpha=255，经双缓冲 `FrameSlot` 发布最新帧号；UI 侧 16ms 轮询帧号变化，构造 GPUI `RenderImage`（BGRA）并用 `canvas + window.paint_image` 等比绘制，替换帧时调用 `window.drop_image` 释放旧图集条目。音频由 mpv 直接输出到系统声卡（无需额外音频库）。
- 线程模型：事件线程循环 `mpv_wait_event` 处理 `FILE_LOADED / VIDEO_RECONFIG / AUDIO_RECONFIG / PROPERTY_CHANGE / END_FILE`，维护 `MediaSnapshot`（加载状态、暂停、进度、时长、音量、静音、分辨率、编解码器、`hwdec-current`、错误）并监听 `pause / time-pos / duration / volume / mute / hwdec-current / video-codec / audio-codec / width / height / eof-reached`；渲染线程只调用 `mpv_render_*` API，由 update 回调经 Condvar 唤醒；退出时先停渲染线程释放渲染上下文，再 `quit` 并回收事件线程，最后 `mpv_terminate_destroy`。
- 软硬解切换：状态栏与播放栏显示实际解码器（如 `硬件解码 · d3d11va-copy` / `软件解码`）；工具栏「切换解码」或播放栏徽标在「自动（硬解优先）」与「强制软解」间切换。由于 mpv 的 `hwdec` 在解码器初始化时生效，切换时先 `set_property hwdec` 再重新 `loadfile` 当前文件（带 `start=当前位置,pause=是/否`），实测可在播放与暂停状态下从 `d3d11va-copy` 切到 `no` 并切回。
- 视图交互：标题栏显示文件名；工具栏 `打开媒体 / 播放暂停 / 停止 / 切换解码 / 全屏`；画面区支持视频等比缩放绘制与纯音频占位卡；播放控制栏包含播放/暂停、停止、当前时间/总时长、点击跳转进度条、静音、音量 ±5、解码模式徽标、全屏；状态栏由 manifest 声明字段（分辨率、编码、解码器、时长）并展示切换提示。
- 插件声明：`plugins/media/manifest.json` 绑定 mp4 / mkv / mov / avi / webm / flv / ts / m2ts / mpg / 3gp / rmvb 等视频与 mp3 / flac / wav / aac / m4a / ogg / opus / wma / ape / aiff / ac3 等音频扩展名，声明命令、工具栏与状态栏字段；文件关联新增 `omall.Media`；旧版 settings.json 通过 `schema_version` 迁移自动补齐媒体默认关联规则（不覆盖用户已有占用）。

## 4.4 大文本极速查看（参考 bigtext）

- 参考 [Erkinbek/bigtext](https://github.com/Erkinbek/bigtext) 的核心做法（不复制其源码）：**永不整文件加载**——用 `memmap2` 映射文件，只读取当前屏幕可见的行；**后台稀疏行索引**——每 64KB 存一个累计换行计数（`src/large_text.rs`，1GB 索引仅约 128KB），由独立线程按 4MB 批次用 `memchr` 统计换行数，UI 线程 16ms 轮询进度并重绘；**后台未完成时估算、完成后精确修正**——按已索引字节/行平均长度估算越界行位置，索引覆盖该行后通过 `pending_jump` 自动校正顶部偏移。
- 触发阈值 `LARGE_FILE_THRESHOLD = 1MB`：小文件仍走可编辑 `Textarea`；大文件自动切到只读虚拟滚动视图（`render_large_text`）。大文件模式下禁用保存，防止把旧编辑器内容写入大文件；切换文件或关闭视图时取消后台索引线程。
- 虚拟渲染：固定行高 22px，只构造可见行（约 40 行）的 GPUI 元素；行号栏按总行数位数自适应；超长行（单行探测超过 256KB）只解码最多 4KB / 2000 字符前缀并标注省略，下一行起点直接查询稀疏索引（不扫描整行），避免 GB 级单行卡死；制表符展开为 4 空格、CRLF 去除回车。
- 极速跳转：跳转栏输入支持 `1234`（行号）、`+100` / `-100`（相对当前顶部行）、`50%`（按字节百分比换算行号并回退到行首）、`$` / `$-100`（末尾 / 倒数第 N 行，末页贴底显示）；首行 / 中间 / 末行快捷按钮；滚动条可点击按字节比例跳转；视口聚焦后支持滚轮、PageUp / PageDown、方向键、Home / End。跳转到索引尚未覆盖的行先按估算落位并显示目标行号，索引到达后自动精确对齐。
- 实测（2026-12-16，1GB 合成日志 11,185,001 行，Windows release 构建，文件在系统缓存）：`LargeTextDoc::open` 0.56ms、首屏 50 行读取 0.61ms、后台完整索引 359.8ms（约 2.85 GB/s）、跳到中间行 23.2µs、跳到末尾附近 14.6µs；内存中索引约 128KB。`cargo test` 新增 5 项 `large_text` 测试（跳转语法解析、20 万行稀疏索引对齐、70 万字符超长行有界显示与下一行可见、百分比/越界钳制、可选 1GB 性能探针），共 19 项全部通过。
- 限制：只读预览；按 UTF-8 文本与 `
` 换行索引（未做 UTF-16 等编码）；暂不支持搜索、选区复制与语法高亮；Windows 整文件映射的页表开销随文件增大（50GB 级别约百 MB 量级）。未启动 GUI 验收（遵守静默测试约束），界面需运行发布包目视确认。

## 5. 构建与运行

```bash
cargo build            # 首次约 5 分钟（gpui-kit 依赖）
./target/debug/omall.exe                       # 默认打开图像查看（3 张生成示例图）
./target/debug/omall.exe path/to/notes.txt     # 按 manifest.file_bindings 路由到文本编辑器
./target/debug/omall.exe path/to/readme.md     # 路由到 Markdown
./target/debug/omall.exe path/to/pic.png       # 路由到图像查看
```

工具链：`rustc 1.100.1`（gpui-pre 0.12 用到 `trim_prefix_suffix` 等较新标准库，已通过 `rustup update stable` 升级；Cargo.toml 标 `rust-version = "1.100"`）。

## 6. 实测记录（2026-12-16）

- `cargo check` / `cargo build` 通过，0 warning。
- 截图归档于 `_outPut/`：
  - `20261216_omall-image.png`（图像查看：标题栏显示 `omall | morning-mist.png`，工具菜单栏为图片命令）
  - `20261216_omall-menu.png`（左侧多功能下拉菜单：设置 / 功能插件市场 / 关于）
  - `20261216_omall-settings-associations.png`（设置 · 文件关联，暗色）
  - `20261216_omall-settings-theme-dark.png` / `...-theme-light.png`（主题设置 · 暗黑 / 白天）
  - `20261216_omall-settings-market.png` / `...-about.png`（插件市场 / 关于）
  - `20261216_omall-markdown-dark.png` / `...-markdown-light.png`（暗黑与白天主题下的 Markdown）
  - `20261216_omall-text-dark.png`（暗黑主题下的文本编辑器）
  - `20261216_omall-image-light.png`（白天主题下的主窗口）
- 交互验证：缩放按钮 → 状态栏 `缩放 125%` 且画布放大；旋转 → 尺寸由 `1200 × 800` 变 `800 × 1200` 且缩略图同步；Markdown 点击「编辑」切换成功（mono 源码模式），点击编辑区后状态栏由 `行 1，列 1` 变为 `行 10，列 99`；命令行传 `.md` / `.json` 文件均按 manifest.file_bindings 正确路由到对应视图并显示在标题栏。

### 动态布局与文件历史（2026-12-16 追加验证）

- `cargo test`：`assoc` / `prefs` 共 3 项测试通过（旧配置缺 layout 字段自动回退默认布局、布局序列化往返、隔离注册表关联恢复）。
- 默认布局：左侧 260px 文件历史栏（历史写入程序同级 `history.json`）+ 中间图像主视图（已无缩略图条）。
- 文件历史栏右侧停靠 + 图像查看功能关闭：右侧历史栏、中间「图像查看功能已关闭」提示页（含打开布局设置按钮）正常显示。
- 文件历史栏顶部停靠 + 图像查看开启：顶部全宽历史条 + 下方图像主视图正常显示。
- 截图：`_outPut/20261216_omall-history-top.png`、`_outPut/20261216_omall-history-right.png`。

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
- 发布包：`_outPut/20261216_omall-v0.2.0-win64.zip`（v0.1.0 包内 exe 正在运行被锁定，未覆盖）。

### 媒体播放（2026-12-16 追加验证，纯无窗口测试）

- 引擎单元测试（需设置 `OMALL_MPV_DLL`；未设置时自动跳过）：`render_dims_keeps_aspect_and_caps_size`、`mpv_decodes_generated_wav_audio`（临时生成 2s PCM WAV，验证加载 / 时长 / 音频编码 / 播放进度 / 音量 / 静音 / 停止暂停）、`mpv_decodes_video_frames_and_hw_toggle`（需 `OMALL_TEST_VIDEO` 指向 ffmpeg 生成的 2s H.264+AAC MP4；验证视频加载、BGRA 帧输出与 alpha 补齐、`hwdec-current` 从自动 `d3d11va-copy` 切到软件 `no` 再切回、暂停状态下切换仍保持暂停）。`cargo test` 共 14 项全部通过。
- 测试环境：mpv-dev 预编译 `libmpv-2.dll`（shinchiro 20261210 build），DLL 体积 118 MB，不纳入 git，发布包随附于 `_outPut/20261216_omall-v0.3.0/`。
- 未启动 GUI（遵守静默测试要求）；播放界面布局、视频绘制与进度条点击请用户运行发布包目视确认。

## 7. 已知限制 / 下一步

- 工具栏上的快捷键（`Ctrl+O` / `R` / `Ctrl+E` 等）仅声明在 manifest，尚未接入 GPUI 动作键位绑定。
- 文本/Markdown 行号栏未做；图片双击放大未接线（按钮已可用）；保存首次会弹保存对话框。
- 文件关联写入 HKCU（Classes + 默认应用能力注册）并尽力清除 UserChoice、调用 SHChangeNotify；若被 Windows 的 UserChoice 保护机制拦截，界面会提示到系统默认应用中确认。移除扩展名可恢复关联前的 `.ext` 默认 ProgID 备份（已删除的 UserChoice 不可恢复，系统会回落到备份的默认程序）。
- 插件市场目前为展示页（内置 3 个启用 + 规划中列表），安装 / 卸载第三方插件包待后续实现。
- 悬浮文件历史栏使用固定尺寸与预设锚点位置，暂不支持拖拽移动 / 缩放。
- 下一阶段：Office 视图、插件包目录扫描 + 运行时加载。
- 媒体播放依赖同目录 `libmpv-2.dll`（不内置进 exe）；视频经软件渲染回读为 BGRA 帧（长边上限 1920），暂无播放列表 / 字幕 / 音轨切换 / 倍速 / 快捷键；`libmpv-2.dll` 来自开源 mpv 构建（GPL/LGPL），对外分发请遵循其许可证。
- PDF：纯页面渲染浏览（缩放 / 旋转 / 设为壁纸）；不支持文本选择、表单、批注与加密 PDF；设为桌面壁纸仅 Windows。

### 媒体打开卡死排查与修复（v0.4.1，2026-12-16）

- 系统事件日志唯一相关挂起记录（12:13:18 AppHangB1）来自旧包 `_outPut61216_omall-v0.1.0\omall.exe`：v0.1.0 无媒体功能，打开 mp4 会落入文本编辑器整份读入 Textarea 导致卡死；最新版请使用 v0.4.1 并在「关于」确认版本号。
- 新版加固：`MediaState::open` 首次打开改为后台线程创建 `MediaEngine` 并 `load`，通过 mpsc 交回 UI 线程（10 秒超时提示），DLL 加载 / mpv 初始化 / loadfile 不再占用 UI 线程；`media::tests::mpv_decodes_video_frames_and_hw_toggle` 用问题视频复现并修复“切换解码重载时写入 pause=no 覆盖随后暂停/停止”的竞态（重载仅需暂停时写 pause=yes）。
- 离屏不聚焦窗口实测（同问题视频，release）：打开、出帧、paint_image 正常，12 秒内持续渲染 300+ 帧；19 项测试通过。

## 4.5 文件下载功能（v0.5.0）

- 入口：标题栏下拉菜单新增「文件下载」；`.torrent` 文件绑定到下载视图（打开即添加种子任务）；视图内顶部可粘贴 HTTP/HTTPS、m3u8、magnet 链接回车或点「下载」，工具栏提供「选择种子 / 全部暂停 / 全部开始」。任务列表与设置持久化到程序同级 `downloads.json`（回退 `%APPDATA%\omall\downloads.json`），保存目录与限速档位一并持久化。
- 后端 `src/download.rs`（Tokio 多线程运行时，1 个任务可并发多个分片）：
  - **HTTP/HTTPS**：Range 探测（`bytes=0-0` + Content-Range），支持 8 连接并发分片；分片大小按文件大小自适应 256KB–8MB；预分配目标文件；每个分片 5 次指数退避重试（可恢复中断字节计数）；分片完成即原子写侧车 `.osdl`（已完成分片索引），暂停/异常退出后只重下未完成分片；不支持 Range 时降级单流（支持从现有文件长度 + Range 续传，服务器忽略 Range 时自动重下）；文件名优先 Content-Disposition（含 `filename*=`），否则 URL 末段；Windows 非法字符/保留设备名清理与不覆盖已有文件重命名。
  - **m3u8 / HLS**：主播放列表自动选择最高 BANDWIDTH 变体；解析 `EXT-X-MEDIA-SEQUENCE`、`EXT-X-KEY`（AES-128-CBC，显式 IV 或媒体序号默认 IV，PKCS#7 去填充）、`EXT-X-MAP` 初始化分片；8 并发分片下载、5 次重试、分片先 `.part` 再原子改名，已存在分片用于断点续传；全部完成后按「初始化分片 + 分片顺序」合并为 `.ts` 或 `.mp4` 并清理临时目录；`EXT-X-BYTERANGE` 与 SAMPLE-AES/DRM 明确报错。
  - **磁力 / 种子**：使用主流纯 Rust 开源库 **librqbit 9.1**（rqbit 内核，Apache-2.0）：DHT + Tracker + PEX + TCP 入站监听 + 多对端；本地 `.torrent` 缓存到 `%APPDATA%\omall\downloads_torrents\<id>.torrent` 便于重启续传；`AddTorrentOptions{overwrite:true, output_folder:Some(save_dir)}`；每 400ms 轮询 handle 统计更新进度/速度/名称/文件列表，完成后暂停以停止做种；暂停/继续/停止映射到 session.pause/unpause，移除/删文件调用 session.delete(..., delete_files)；重启后不活跃任务恢复为暂停，继续时重新添加种子并按已有文件校验续传。
  - **限速与提高速率**：全局令牌桶（HTTP/HLS 共享配额）与 librqbit `session.ratelimits.download_bps` 同步；限速预设：不限 / 512KB / 1MB / 2MB / 5MB / 10MB 每秒（点击限速按钮循环切换）。借鉴 aria2/主流下载器：多连接 Range 分片、连接池与 keep-alive、分片粒度自适应、失败退避重试、大文件预分配、BT 开启 DHT/Tracker/入站监听提高 Peer 数量。
  - **任务控制**：开始/继续、暂停、停止（HTTP/HLS 中止任务保留断点；BT 暂停会话）、全部暂停/全部开始、移除任务（保留已下载文件并清理内部侧车/分片缓存）、删文件（同时删除任务与输出文件/种子文件；目录型种子仅清理保存目录内该任务文件/目录）。
- 实测（2026-12-16，无窗口测试）：新增 `download` 6 项测试全部通过（共 26 项）：HTTP 3MB Range 分片往返与侧车清理、无 Range 单流下载、256KB/s 限速下暂停/继续生命周期、HLS AES-128 加密 3 分片并发下载解密合并、本地创建 `.torrent` 后 Session 添加/元数据解析/暂停/删除烟雾测试、跳转/播放/压缩包等旧测试无回归。GPUI 界面按静默约束未启动窗口，需发布包目视确认。

## 4.6 文件管理（v0.6.0，参考 Arke 设计思路独立实现）

- 参考 [Koimsurai/Arke](https://github.com/Koimsurai/Arke)（AGPL-3.0）的设计思路，未复制其源码：目录枚举/排序/筛选全部放在后台线程，UI 线程只渲染与交互；自定义虚拟滚动只渲染可见行；快捷位置/磁盘侧栏；可编辑路径栏与前进/后退/上一级；双击/回车打开；文件操作放入后台线程避免阻塞界面。
- 后端 `src/files.rs`：`list_dir`（目录/符号链接识别、Windows 隐藏属性与点文件）；`filter_sort`（目录优先、自然数字排序、名称/修改时间/大小/类型升降序、实时名称筛选、隐藏文件开关）；`list_drives`（GetLogicalDrives/GetDriveTypeW）；`create_folder`（自动去重“新建文件夹 (N)”）；`rename_entry`（非法字符/保留设备名校验、冲突检查）；`move_to_recycle_bin`（SHFileOperationW + FOF_ALLOWUNDO）；`open_with_system`（ShellExecuteW "open"）；`spawn_viewer_window`（`Command::new(current_exe).arg(file).spawn()` 启动新的 omall 进程窗口）。
- 视图 `src/views/files.rs`：默认首页 `Tab::Files`；无参数启动打开上次目录（`Prefs.files_last_dir`）或用户目录；传入目录直接打开文件管理；传入文件按既有扩展名路由打开查看窗口（子进程的文件管理保持懒加载，不额外枚举目录）。后台结果经 `mpsc` + generation 丢弃过期结果；`poll()` 由既有 16ms tick 驱动。行高 28px 虚拟滚动 + 滚轮/滚动条/键盘（↑↓、PageUp/PageDown、Home/End、Enter、Backspace、F2、Delete、F5、Esc）；450ms 内两次点击识别双击；双击文件夹进入；双击 omall 管理格式（自定义关联规则或任一插件 `manifest.file_bindings` 命中）调用 `spawn_viewer_window` 新进程打开，其余文件调用系统默认程序；顶部重命名输入条与移入回收站确认条；工具栏由 manifest 声明（上一级 / 刷新 / 新建文件夹 / 重命名 / 删除到回收站）。
- 多进程：文件管理与每个查看窗口是独立 omall 进程，互不阻塞；关闭文件管理不影响已打开的查看窗口；未做单实例 IPC。
- 测试：`files::tests::list_filter_sort_and_ops` 覆盖目录枚举、隐藏文件、自然排序、筛选、按大小排序、新建文件夹去重、重命名校验与磁盘枚举；`cargo test` 共 27 项通过。按静默约束未启动 GUI 窗口，界面与子进程启动需运行发布包目视确认。


## 4.7 品牌图标（v0.6.1）

- 原因：exe 此前未嵌入图标资源，文件关联 ProgID 的 `DefaultIcon` 虽指向 `"exe",0`，资源管理器只能显示系统通用图标。
- 设计：蓝色对角渐变圆角方块（`#40CDFF → #2A84F6 → #1236A5`）+ 白色 / 冰蓝立体方块，与标题栏 brand 立方体呼应；中间 2048px 超采样绘制，LANCZOS 下采样生成 16 / 20 / 24 / 32 / 40 / 48 / 64 / 128 / 256 多尺寸 `assets/omall.ico`。
- 嵌入：`omall.rc` 声明 `101 ICON "assets/omall.ico"` 与 VERSIONINFO（0.6.1）；`build.rs` 查找 `RC` 环境变量或 Windows SDK `rc.exe` 编译为 `.lib` 并 `cargo:rustc-link-arg-bins` 链接进 exe（首次启动 rc.exe 在部分安全软件环境下短暂拒绝访问，重试最多 3 次）。
- 验证：release exe `ExtractAssociatedIcon` 提取的图标与设计一致，`VersionInfo` 显示 FileVersion / ProductVersion = 0.6.1；`cargo test` 27 项通过。既有注册表 `DefaultIcon` 指向 `target\release\omall.exe,0`，重新编译后即生效；若资源管理器缓存旧图标，刷新或重启资源管理器，或在设置中重新应用关联。

## 4.8 文件关联修复（v0.6.2）

- 现象：图片查看 6 个扩展名只有 .webp 显示「已生效」，其余仍由系统照片打开；`HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.jpg\UserChoice` 仍为 `AppX43hnxtbyyps62jhe9sqpdzxn1790zetc`（系统照片）。
- 根因：
  1. UserChoice 键带针对当前用户的拒绝写入 ACL，`delete_subkey_all`（RegDeleteTreeW）需要 KEY_ALL_ACCESS 权限，打开即失败且错误被忽略；只有只申请 DELETE 权限的 `delete_subkey`（RegDeleteKeyExW）能删除。
  2. 对系统打包应用（ProgId 以 `AppX` 开头，如照片/记事本）的 UserChoice，Windows 会在首次关联解析后重新写回系统应用，程序无法静默替换，必须由用户在系统「默认应用」或打开方式弹窗中确认。
  3. 能力注册 `Capabilities\FileAssociations` 与 `Applications\omall.exe\SupportedTypes` 的值名缺少前导点（写成了 `jpg` 而非 `.jpg`），与 Windows 规范（对照 ImageGlass/WorkBuddy 注册）不符，导致 omall 不能正确出现在系统「默认应用」列表。
- 修复（`src/assoc.rs`、`src/settings.rs`）：
  - 统一用 `delete_user_choice`（`delete_subkey`，失败再回退 `delete_subkey_all`）清理 UserChoice；对 AppX 系统占用的 UserChoice 不再尝试删除，返回未清除并保留原记录；`restore_ext_in` 仅删除指向 omall 的 UserChoice，避免移除规则时误删其他应用的默认选择。
  - 能力注册值名补上前导点，清理后重写 SupportedTypes，并为 `Applications\omall.exe` 写入 `FriendlyAppName`。
  - 新增 `open_default_apps_settings()`：Win11（build ≥ 22000）打开 `ms-settings:defaultapps?registeredAppUser=omall`，Win10 打开 `ms-settings:defaultapps`；设置页新增「打开系统「默认应用」设置」按钮，「全部设为默认」遇到受保护格式时提示原因并自动打开系统设置引导用户确认。
- 测试：新增 `assoc::tests::packaged_user_choice_is_kept_and_reported`（AppX UserChoice 保留、返回未清除、移除规则不误删），`cargo test` 共 28 项通过；实测 `.jpg` 存在 AppX UserChoice 时被判定为系统保护，删除普通 UserChoice 时 RegDeleteKeyExW 返回 0。

## 4.9 文件管理 Arke 对齐（v0.7.0）

参考 `C:\Users\fyh\Desktop\_自测临时文件\ref\arke` 的交互与数据模型（独立实现，未复制源码），按截图补齐功能：

- **后端 `src/files.rs`**：
  - `DriveInfo` / `list_drives_detailed`：`GetLogicalDrives` + `GetDriveTypeW` + `GetVolumeInformationW`（卷标）+ `GetDiskFreeSpaceExW`（可用/总容量）+ `WNetGetConnectionW`（网络驱动器 UNC）；`format_capacity` 生成 `30 GB` 文本。
  - `FileEntry` 新增 `created`、`kind`（按扩展名调用 `SHGetFileInfoW(SHGFI_TYPENAME|SHGFI_USEFILEATTRIBUTES)` 并缓存，得到“DOCX 文档”等系统类型名）；`list_dir` / `filter_sort` 保持后台线程与自然排序。
  - `copy_many` / `move_many`（目录递归、同名自动 ` (2)`、禁止复制/移动到自身子目录、跨卷移动回退复制+删除）、`move_many_to_recycle_bin`（批量 `SHFileOperationW`）、`delete_path`、`set_clipboard_text`（Win32 剪贴板）。
  - 回收站：`list_recycle_bin` 扫描各本机盘 `$Recycle.Bin` 下的 `$I`/`$R` 对，解析 v2/v1 元数据（原路径、大小、删除时间）；`restore_recycle_item`（还原并清理 `$I`，重名自动编号）、`delete_recycle_item`、`open_in_explorer`。
- **DOCX 解析 `src/docx.rs`**：zip 读取 `word/document.xml` / `word/styles.xml`，自研流式 XML 分词与 WordprocessingML 状态机，提取标题（styleId → styles.xml 名称 / basedOn 继承 / HeadingN / Title）、段落、列表项（numPr/ilvl）、表格，以及 run 级粗体/斜体；忽略 `Fallback`/`del` 子树与字段代码。用截图中的真实 DOCX 验证：80 个块（9 标题、17 列表、3 表格、12 含粗体块）。
- **文件管理视图 `src/views/files.rs` + `views.rs` + `preview.rs`**：
  - 布局：Arke 风格整屏（app.rs 在 `Tab::Files` 时隐藏通用工具菜单栏与文件历史侧栏，标题栏下直接铺满）；左侧 224px 侧栏（顶栏导航/品牌 + 主页 + 收藏夹网格 + 回收站 + 暂存架 + 此电脑用户/驱动器树与容量条 + 网络 + 标签页列表 + 设置），右侧主区（顶栏 + 列表/分栏 + 预览面板 + 状态栏）。
  - 状态重构：`FilesState { tabs: Vec<TabState>, active_tab }`，每个 `TabState` 支持 1~2 个 `PaneState`（拆分视图），每窗格独立位置/历史/选择/排序/隐藏/查询/滚动；`Location::{Home, RecycleBin, Dir}`；多选 `selected: HashSet<usize>` + cursor/anchor，支持 Ctrl/Shift/Ctrl+A 与键盘导航；标签页新建/复制/关闭/切换。
  - 顶栏：上一级、面包屑（片段点击跳转、`>` 分隔、右侧下拉最近位置/收藏/磁盘）、可编辑路径（Ctrl+L/铅笔）、动态占位符搜索框（`搜索 "Desktop" (Ctrl+F)`）、选中项动作（打开/剪切/复制/重命名/删除）或文件夹动作（粘贴/新建文件夹）、排序方向与排序键切换、5 种视图分段控件、预览开关、拆分开关。
  - 视图：详细信息（名称/修改时间/类型/大小，自适应窄宽隐藏列、列头排序、虚拟滚动、滚动条、状态栏隐藏项统计）、列表（纵向分栏 + 横向滚动偏移与滚动条）、图标（网格 + 大图标卡片）、分栏（祖先列缓存 + 当前列选择）、照片（图片/视频网格）；拆分模式下每个窗格有独立标题条并可点击激活。
  - 文件操作：Ctrl+C/X/V 内部剪贴板（剪切项半透明语义由提示表达）、F2 重命名、Delete 回收站/永久删除确认条、Ctrl+Shift+N 新建文件夹、Ctrl+Shift+A 加入暂存架（持久化 `Prefs.files_shelf`）、Ctrl+Shift+C 复制路径、F5 刷新、Ctrl+H 隐藏文件、Space 预览开关、Esc 清理状态；操作完成后清空选择并后台重新加载。
  - 预览面板：后台线程加载（token 防过期），DOCX 按块渲染（标题 19/15/13px 粗体、段落 StyledText 富文本、项目符号列表、网格表格），图片解码缩放为 PNG 走 `RenderImage` canvas 绘制，文本/代码按等宽或正文字体展示，文件夹显示图标；底部显示文件名、打开/复制路径/资源管理器定位按钮与“信息”五项（类型/大小/创建日期/修改日期/位置），日期采用 今天/昨天/M月D日/跨年 格式。
- **验证**：`cargo check` 0 warning；`cargo test` 33 项通过（新增文件复制/移动/自动重命名、回收站 `$I` 解析、Shell 类型名/磁盘容量/回收站探测、DOCX 标题列表粗体表格解析与真实文档探针）；按静默约束未启动可见 GUI 窗口，界面交互需在发布包目视确认。

## 4.10 压缩包目录层级浏览（v0.7.1）

- 现象/需求：压缩包查看把归档内全部条目及其完整路径平铺递归展示，用户希望像资源管理器一样只展示当前文件夹内容，文件夹双击进入，并可返回上一层。
- 后端 `src/archive.rs`：新增 `ArchiveItem`、`normalize_segments`（兼容 `/` 与 `\`、忽略空段/`.`）、`normalize_dir`、`list_children(doc, current_dir)`：从扁平 `EntryInfo` 列表聚合出当前目录的直接子项；对仅存在深层文件（如 `root/a/b/deep.txt`）而无显式目录条目的归档自动推导隐式文件夹；目录优先、名称不区分大小写排序；文件保留原始 `index` 供 `read_entry_capped` 预览读取，目录保留显式目录条目 index（可空）。
- 视图 `src/views/archive.rs`：`ArchiveState` 增加 `current_dir`（根为空串，带尾部 `/`）与以归档内路径为键的 `selected`；`open` 重置到根目录；`select_item` 按目录/文件生成预览；`enter_dir` / `jump_dir` / `go_up` 管理目录切换。列表行只显示直接子项的基本名（目录带 `/`），使用 `on_mouse_down` 的 `click_count >= 2` 双击文件夹进入、单击选中预览；列表头新增「上一级」按钮（根目录置灰）、可点击面包屑（归档文件名 → 各级目录）以及当前目录项数，空目录显示提示；状态栏 `selected` 改为当前选中归档内路径。
- 测试：新增 `archive::tests::lists_archive_children_by_directory_without_full_paths` 覆盖根目录、子目录、隐式目录、显式空目录与不存在目录；`cargo test` 共 34 项通过；`cargo build --release` 通过。

## 4.11 图像查看拖拽、滚轮行为与白天主题（v0.8.0）

- 拖拽打开：`src/views/image.rs` 在 canvas 绘制阶段通过 `Window::on_mouse_event` 注册窗口级 `FileDropEvent` 监听（仅图像查看激活时注册），`Entered` 记录拖入路径并显示「松开鼠标打开图片」遮罩，`Submit` 调用 `ImageView::drop_submit`：过滤存在的 png/jpg/jpeg/gif/webp/bmp/pdf 文件，逐个 `open_path`（PDF 仍按页懒加载），记录到文件历史并汇总提示（忽略不支持文件数量）；`Exited`/`Ended` 清除悬停状态。
- 右键滚轮模式：`Prefs` 新增持久化字段 `image_wheel_mode: ImageWheelMode { Zoom | PrevNext }`（serde 默认 Zoom，旧 settings.json 自动兼容）。画布 `on_mouse_down(Right)` 记录 canvas 内局部坐标并弹出右键菜单：`滚轮：缩放图片` / `滚轮：上一张 / 下一张`（带 ✓ 选中标记）与「适应窗口」，点击后保存 Prefs 并提示。画布 `on_scroll` 按滚动方向与累积阈值（行/像素归一，阈值 1 行）执行对应动作：缩放模式上滚放大/下滚缩小；翻页模式上滚上一张/下滚下一张（沿用 prev/next 的页循环与重置缩放逻辑）。
- 白天主题修复：原 `render_image` 无论主题都用 manifest 的 `canvas:#0b0d12`、`panel:#14171e` 等深色值；现按 `theme::is_dark()` 分支：暗黑主题保持原沉浸深色，白天主题改用全局浅色 token（`window_bg` 画布、`card` 面板、`ink/ink2/accent/stroke`），右键菜单、拖拽遮罩与状态栏同步使用当前主题色。
- 测试：新增 `views::image::tests::drop_opens_supported_image_and_skips_others`（构造临时 PNG + 非图片，校验 `drop_entered`/`drop_submit` 仅打开支持文件并清理状态）；`cargo test` 共 35 项通过；`cargo check` 无警告。

## 4.12 图像同级目录缩略图（v0.9.0）

- 数据模型 `src/views/image.rs`：`ImageItem` 新增 `source_path` 记录来源文件；新增 `GalleryItem { path, name, thumb: ThumbState }`、`ThumbState::{Loading, Ready(Arc<Image>), Failed}`；`ImageView` 新增 `gallery`、`gallery_active`、`thumb_pending`、`thumb_generation`。
- 目录扫描：打开图片（`open_path` → `open_file_internal(..., true)`）成功后调用 `load_gallery_for`，读取同目录文件，按 `GALLERY_IMAGE_EXTS`（png/jpg/jpeg/gif/webp/bmp，与 image 插件绑定对齐）筛选并按文件名不区分大小写排序；匹配当前图片路径得到 `gallery_active`；打开 PDF 时清空图库。拖拽打开多文件或多个目录时，图库跟随最后打开的图片目录。
- 缩略图后台生成：`load_gallery_for` 为新目录递增 `thumb_generation`、取消旧通道，启动 `omall-image-thumbs` 线程逐个 `image::open` + `thumbnail(160, 120)` + PNG 编码，经 mpsc 发送 `ThumbMsg::{Ready, Failed}`；`ImageView::poll()` 在应用 16ms tick 中接收（app.rs 新增 `this.image.poll()`），仅接受当前 generation 并把 `Arc<Image>` 写入对应 `GalleryItem`。
- 交互与渲染：右侧固定 236px 的「同级图片目录（N）」面板（仅同级支持图片 >1 时显示），每行 68×48 缩略图（Loading/Failed 占位图标）+ 文件名，当前项 accent 高亮，点击调用 `activate_gallery(index)` 切换（已加载的 `source_path` 直接复用 `ImageItem`，未加载则 `open_file_internal(path, false)` 加载）；`prev()`/`next()` 在存在多个同级图片且当前非 PDF 页时按目录顺序循环切换，PDF 仍按原有页/项切换；状态栏索引在目录模式下显示 `目录位置 / 目录总数`。
- 测试：新增 `views::image::tests::gallery_scans_siblings_switches_and_loads_thumbnails`（临时目录 a.png / b.png / c.txt：校验仅扫描 2 张图片、next/prev/activate_gallery 切换 source_path、等待后台缩略图全部 Ready）；`cargo test` 共 36 项通过；`cargo check` 无警告。

## 4.13 文件管理下载入口与下载完成双击定位（v0.10.0）

- 文件管理入口：左侧栏底部在「设置」上方新增「文件下载」按钮（`src/views/files.rs` `files-side-download`），点击后关闭菜单、切换到 `Tab::Download` 并调用 `download.refresh()`；标题栏多功能菜单中的「文件管理 / 文件下载」入口保持原样。
- 下载完成双击定位：`src/views/download.rs` 新增 `completed_target(info)`（优先 `output_path`，为空回退 `save_dir + name`）。任务卡片增加 id 与 `on_mouse_down`（`click_count >= 2` 且状态为 `Completed`），双击时检查 `Prefs.layout.files.enabled`（关闭则提示前往设置开启），调用 `files.ensure_started()` 与新增的 `FilesState::reveal_path(&target, window, cx)`，成功后切换到 `Tab::Files` 并提示已定位；已完成卡片底部提示追加「· 双击在文件管理中定位」且鼠标指针为可点击；操作按钮加了 `stop_propagation` 避免双击误触发行定位。
- 文件管理定位实现：`FilesState` 新增 `pending_select: Option<PathBuf>`；`reveal_path` 计算目标父目录（文件/文件夹均在父目录中定位），调用 `navigate_location` 后设置 `pending_select`；后台目录加载经 `Filtered` 消息返回时按完整路径（忽略大小写，回退同名）查找并选中、设置 cursor/anchor、`ensure_selected_visible()` 滚动到可见区域，并刷新右侧预览；找不到时在提示栏显示「未找到文件：…」。普通导航会清空 pending_select。
- 测试：`views::download::tests::completed_target_prefers_output_path_and_falls_back_to_save_dir` 校验定位目标路径；`cargo test` 共 37 项通过；`cargo check` 无警告。

## 4.14 设置窗口统一顶栏与功能开关独立设置（v0.11.0）

- 顶栏统一：`app.rs::open_settings` 改为透明标题栏（`appears_transparent: true` + `WindowBackgroundAppearance::Opaque`）；`SettingsView` 新增与主窗口一致的自定义标题栏（品牌图标 + omall │ 设置、拖拽区、最小化 / 最大化 / 关闭按钮使用 `window_control_area`），侧栏去掉重复的品牌行；根布局改为 `标题栏 + 侧栏/内容`。
- 命名：侧栏与页面标题「布局」统一改为「功能开关」；主窗口功能关闭提示同步改为「设置 → 功能开关」「打开功能开关设置」。
- 独立设置（页内统一卡片：标题 + 已开启/已关闭徽标 + 独立开关 + 说明 + 该功能设置行）：
  - 文件历史栏：开/关、方位（上/下/左/右）、模式（停靠/悬浮）——沿用原联动逻辑。
  - 图像查看：开/关、滚轮操作（缩放图片 / 上一张下一张）——写入 `Prefs.image_wheel_mode`，与图像右键菜单共用同一偏好。
  - 文本编辑器：开/关、大文件只读阈值（512KB / 1MB / 2MB / 4MB）——新增 `Prefs.text_large_threshold_kb`（默认 1024），`views/text.rs::open` 读取阈值替代原硬编码常量（移除 `large_text::LARGE_FILE_THRESHOLD`）。
  - Markdown：开/关、打开默认模式（阅读/编辑）——新增 `Prefs.markdown_default_edit`，`MarkdownState::open` 读取。
  - 压缩包：开/关、右侧内嵌预览（开启/关闭）——新增 `Prefs.archive_preview_enabled`（默认 true），`render_archive` 据此决定是否绘制右侧预览面板。
  - 媒体播放：开/关、默认解码方式（硬件解码优先 / 软件解码）——新增 `Prefs.media_software_decode`，`route_path` 打开媒体前写入 `MediaState.default_software`；新建引擎在 `load` 前设置 `HwMode`，已有引擎先切换模式再载入新文件。
  - 文件下载：开/关、默认保存目录（路径显示 + 更改目录 rfd 选择）——写入 `Prefs.download_dir`，主窗口 tick 调用 `DownloadState::sync_defaults` 实时同步到下载保存目录。
  - 文件管理：开/关、默认显示隐藏文件（显示/隐藏）——新增 `Prefs.files_show_hidden`；新窗格/新标签页按偏好初始化，主窗口 tick 调用 `FilesState::sync_show_hidden` 实时同步所有窗格并重新筛选；`Ctrl+H` 切换时同步写回偏好。
- 验证：`cargo check` 无警告；`cargo test` 37 项全部通过；按静默约束未启动可见 GUI，设置窗口顶栏与各功能设置请在发布包中目视确认。

## 4.15 分格式右键菜单与直接解压（v0.12.0）

- Windows 资源管理器右键菜单（`src/assoc.rs`）：
  - 常量 `SYSTEM_FILE_ASSOC = HKCU\Software\Classes\SystemFileAssociations`；`write_shell_verb` 写入动词键（默认值 + `MUIVerb` 标签、`Icon = "exe",0`、`command` 默认值）；`write_context_menu_in` 为扩展名写入 `omallOpen`（标签按功能：图像=使用 omall 查看、文本/Markdown=使用 omall 编辑、媒体=使用 omall 播放、下载=使用 omall 下载、压缩包=使用 omall 打开，命令 `"exe" "%1"`）与压缩包额外写入 `omallExtract`「使用 omall 解压」（命令 `"exe" --extract "%1"`），非压缩包会清理旧的 Extract 动词。
  - `refresh_capabilities` 在写入能力注册后，先清理默认规则+当前规则涉及扩展名的旧 `omallOpen`/`omallExtract` 动词，再按当前规则写入并 `SHChangeNotify(SHCNE_ASSOCCHANGED)`；`main.rs` 启动时调用一次 `refresh_capabilities`，设置页改动关联时也会调用，保证右键菜单随机器/扩展名配置更新。
  - 命令行 `--extract <path>`：`app.rs::omall::new` 解析参数并路由到压缩包视图后设置 `pending_cli_extract`；16ms tick 延迟约 20 帧（等待主窗口可见）后调用共享的 `extract_archive_dialog(path, cx)`（`rfd` 选择目标文件夹 + `archive::extract` + 提示），与压缩包工具栏「解压全部」共用同一实现。
- 内置文件管理器右键菜单（`src/views/files.rs` + `src/views/files/views.rs`）：
  - 行添加 `on_mouse_down(Right)` 监听：激活所在窗格；若右键项未选中则单选，已选中则保留多选并更新 cursor；以 `root_bounds` 画布探针换算根内坐标并夹取弹出位置，`context_menu` 状态在导航时清空。
  - `render_files_context_menu` 全屏 backdrop + 上下文面板：回收站显示「还原 / 永久删除」；普通目录根据选中项显示「打开文件夹」或按扩展名经 `omall_feature_for`（关联规则优先，其次 manifest.file_bindings）显示的 omall 动作（压缩包额外「使用 omall 解压…」调用 `extract_archive_selected`：rfd 选择目标目录 → `spawn_op` 背景线程 `archive::extract` → 完成后刷新目录并提示）、「用系统默认程序打开」，以及复制/剪切/重命名/删除到回收站/复制路径/加入暂存架等标准动作；多选时显示「复制所选 N 项 / 剪切所选 N 项」并保留删除等批量动作。
  - 详细信息 / 列表 / 图标 / 照片 / 分栏（当前列）视图行均接入右键；左键点击与右键互相 `stop_propagation`，避免互相误触。
- 测试：新增 `assoc::tests::writes_shell_context_verbs_for_archive_and_other_types`（隔离注册表键验证 zip 的 Open/Extract 标签与命令、png 的「查看」标签且不生成 Extract）；`cargo test` 共 38 项通过；`cargo check` 无警告。

## 4.16 白天主题统一内联淡黄纸面风格（v0.12.1）

- 问题：白天主题下文本/Markdown/压缩包/下载等内容视图使用 manifest 的暖纸色（`#faf7f0` / `#f3eee3` / `#26231d` / `#8c8475` / `#b45309` / `#e6dfd1`），而壳层、设置、文件管理、历史栏、图像与媒体等仍使用中性灰/纯白（`#f3f3f3` / `#ffffff` / 蓝色强调），导致界面风格割裂。
- 统一方案（`src/theme.rs` 全局浅色 token）：
  - `window_bg = #f3eee3`（暖米色：标题栏、工具栏、侧栏、状态外壳）
  - `card / panel_bg = #faf7f0`（淡黄纸张：内容区、设置卡片、文件管理主区与面板、预览）
  - `layer = #fffdf8`（暖白浮层/控件/输入容器）
  - `ink = #26231d`、`ink2 = #8c8475`、`accent = #b45309`（琥珀强调，与组件库 light 主题 primary 一致）
  - `stroke = #e6dfd1`、`stroke_strong = #d7ccb8`；`hover_strong = black(0.055)`、`press = black(0.07)`
  - `content_colors` 白天 `active_tab` 改为 `#fffdf8`；`app.rs` 组件主题 light `input` 改为 `#fffdf8`；设置页「白天」预览色板 muted 改为 `#8c8475`。
- 视图适配：
  - 图像查看白天分支改为 `canvas_bg = theme::card()`（淡黄画布）+ `panel_bg = theme::window_bg()`（暖米面板/状态栏/图库）。
  - 媒体播放白天分支同样使用 `card` 画布 + `window_bg` 控制栏/状态栏 + 全局 ink/muted/accent/stroke，悬停高亮改为 `black(0.06)`；暗黑保持原 manifest 深色画布与白色叠层。
  - 压缩包图片预览背景暗黑保持 `#0f1116`，白天改为 `theme::window_bg()`；文件管理、设置、下载、历史栏与文本/Markdown 自动继承统一 token。
- 验证：`cargo check` 无警告；`cargo test` 38 项全部通过；按静默约束未启动可见 GUI，白天/暗黑配色请在发布包中目视确认。

## 4.17 Office 查看独立插件与系统编辑器联动（v0.13.0）

- 独立插件/视图：新增 `plugins/office/manifest.json`（id `omall.viewer.office`，file_bindings 绑定 `doc/docx/xls/xlsx/ppt/pptx`，priority 96，工具栏命令 `office.open`「打开 Office 文件」与 `office.edit`「编辑」，状态栏 format/size，纸面淡黄主题 token）；`manifest::BuiltinManifests` 增加 `office`；新增 `Icon::Office`；`Tab::Office`、`omall.office: OfficeState`、`PanelId::Office` 全部接入路由 / 标题栏 / 工具栏 / 功能面板 / 历史图标 / 功能关闭提示；`Prefs` 新增 `LayoutPrefs.office`（默认开启）与 `office_font_scale_percent`（默认 100，可选 90/100/110/120），`PREFS_SCHEMA` 升至 4，旧配置迁移补入 Office 默认关联规则且不覆盖已有占用；`assoc::FEATURES` 增加 Office 能力与资源管理器右键「使用 omall 查看」，`refresh_capabilities` 自动注册 `.doc/.docx/.xls/.xlsx/.ppt/.pptx` 右键动词；文件管理器 `omall_feature_for`、右键菜单与文件图标同步支持 Office。
- 预览解析 `src/office.rs`：`OfficeDoc::{Docx, Xlsx, Pptx, Legacy}`；DOCX 复用 `docx::load`；XLSX 通过 zip 读取 `xl/sharedStrings.xml`、`xl/workbook.xml`、`xl/_rels/workbook.xml.rels` 定位首个工作表，解析行/单元格（共享字符串 s / 内联字符串 inlineStr / 数值 v），限制 100 行 × 24 列；PPTX 枚举 `ppt/slides/slideN.xml` 按序号排序，提取 `<a:p>` 段落内 `<a:t>` 文本，限制 80 页；旧版二进制 doc/xls/ppt 返回 Legacy 提示。`open_as_with_editor` 使用 `ShellExecuteW("openas", path)` 调用 Windows「打开方式」对话框选择本机 Office 编辑软件（避免 ShellExecute 默认打开在 omall 自身关联时循环）。
- 视图 `src/views/office.rs`：空/错误/旧版格式占位页；DOCX 页面卡片复用 `views::files::preview::render_docx`（新增 `font_scale` 参数）；XLSX 带列标/行号的可横向滚动网格；PPTX 纵向幻灯片文本卡片；底部状态栏显示格式/大小/提示；菜单栏按钮由 manifest 自动渲染，点击「编辑」调用 `open_as_with_editor` 并提示。
- 测试：新增 `office::tests::parses_minimal_xlsx_grid` 与 `parses_minimal_pptx_slides`（zip + 最小 XML 构造表格/幻灯片并校验解析结果）；`cargo check` 无警告；`cargo test` 共 40 项全部通过；按静默约束未启动可见 GUI，Office 界面与「编辑」打开方式需发布包目视确认。

## 4.18 修复设置页「全部设为默认」闪退（v0.13.1）

- 现象：设置 → 文件关联 → 图像查看点击「全部设为默认」后程序闪退（Windows 事件日志 `0xc0000409`，`CrashDumps` 有 5.7MB 转储）。
- 转储分析：崩溃线程主栈为 `std::sys::pal::windows::abort_internal` ← `panic_cannot_unwind`；栈中保留 panic 文本 `called Result::unwrap() on an Err value` 与 `RefCell already borrowed`，调用位置 `gpui-pre-0.3.15/src/app/async_context.rs:66:27`（`AsyncApp::update_entity` 内 `app.borrow_mut()`）。该调用来自主窗口 16ms 轮询任务 `this.update(cx, ...)`。
- 根因：点击回调在 GPUI 持有可变 `App` 借用期间同步调用 `assoc::open_default_apps_settings()` → `ShellExecuteW("open", "ms-settings:...")`；Shell 启动系统设置时进入嵌套消息泵，重入窗口中 `WM_GPUI_TASK_DISPATCHED_ON_MAIN_THREAD` 调度，16ms 轮询任务再次尝试可变借用 `App` 触发 panic；事件回调经 `extern "system"` 窗口过程无法 unwind，转为 `abort`。
- 修复：`assoc::open_default_apps_settings` 改为在后台线程中执行 `ShellExecuteW`（无返回值），设置页两处调用（「全部设为默认」「打开系统「默认应用」设置」）同步更新提示文案，不再在 GPUI 回调内同步进入 Shell 消息泵。
- 验证：`cargo test` 40 项全部通过；`cargo check` 无警告；按静默约束未启动可见 GUI 触发点击，需发布包目视确认点击「全部设为默认」不再闪退。

## 4.19 代码瘦身与性能优化（v0.14.0）

- 基线（阶段 0）：v0.13.1 release exe 50,386,432 字节（~48.05 MiB），`cargo test` 44 项通过，`cargo check` 0 警告。
- 阶段 1（构建与依赖瘦身）：
  - `Cargo.toml` 新增 `[profile.release]`：`lto = "thin"`、`codegen-units = 1`、`strip = "symbols"`、`panic = "abort"`；保留 `opt-level = 3` 以避免解码/解压核心路径回退。
  - `gpui-kit` 关闭默认特性，仅启用 `gpui-pre` + `component`（去除非 Windows 的 `x11`/`web-threads` 与未使用的 `assets`）；`reqwest` 移除未使用的 `json` 特性。
  - 结果：release exe **32,457,216 字节（~30.95 MiB）**，较基线下降 **35.6%**；完整 clean release 构建约 7 分 44 秒，增量 release 约 2 分 41 秒；`libmpv-2.dll` 仍外置。
- 阶段 2（消除 UI 线程阻塞）：
  - 压缩包：`ArchiveState::open` 在后台线程 `archive::list`，选中条目预览（读取 + 图片解码/PNG 编码）后台执行并带 generation token 丢弃过期结果；`extract_archive_dialog` 改为后台解压并轮询 notice；渲染新增「正在读取压缩包 / 正在生成预览」占位。
  - 图像：`open_path` 仅压入占位条目，图片解码/缩放/PNG 编码进入后台顺序队列；PDF 页数探测与页面渲染后台化；切页/关闭取消旧 loading 状态；拖入多图按队列顺序加载；示例图延迟到首次进入图像视图时生成；缩略图预检尺寸（长边 > 12000 或像素 > 8000 万跳过整图解码），缩略图缓存上限 128 张按距当前选中项淘汰、激活时按需重建。
  - 文件管理：启动/刷新时 `list_drives_detailed` 后台加载；目录树展开改为后台读取并显示「正在加载…」；分栏祖先目录读取改为后台缓存 `Rc<Vec<FileEntry>>` 并显示占位；`reveal_path` 异步选中逻辑保持。
  - 启动优化：`assoc::refresh_capabilities` 增加当前 exe 路径 + 关联规则 FNV 指纹（`HKCU\Software\omall\AssocFingerprint`），未变化跳过写注册表与 Shell 通知；启动改为 `refresh_capabilities_async` 后台执行，并用互斥锁串行化刷新。
  - Markdown：使用与文本一致的大文件阈值（`text_large_threshold_kb`）限制超大文件加载并提示使用文本查看器只读模式。
- 阶段 3（渲染与轮询）：
  - 压缩包 `doc` 改 `Rc<ArchiveDoc>`、当前目录子项改 `Rc<Vec<ArchiveItem>>` 缓存，预览文本/名称改 `SharedString`；预览面板 `PreviewData::Docx` 改 `Arc<Vec<Block>>`、文本/消息改 `SharedString`；下载任务列表改 `Rc<Vec<DownloadTaskUi>>` + 管理器版本号跳过空闲整表快照；历史栏不再每帧克隆整份历史；文本/Markdown 缓存文本统计与 Markdown 解析结果（仅内容变化时重新解析）。
  - 自适应 tick：媒体播放/CLI 延迟解压 16ms，文件后台操作 33ms，压缩包/图像/大文本索引/下载/媒体引擎 100ms，空闲 250ms（空闲唤醒次数由每秒约 62 次降至 4 次）；Markdown/文本/媒体/图像共用 `theme::view_colors` 沉浸式视图配色；预览图 fit/绘制统一为 `views::paint_fitted_image`。
  - 按要求忽略「文件管理侧栏数据用 Rc/引用快照」一条，侧栏磁盘/目录树/标签页仍实时读取当前状态。
- 阶段 4（拆分与去重）：
  - `views/files.rs` 拆分出 `render.rs / sidebar.rs / topbar.rs / status.rs / context_menu.rs`，主文件 3805 → 1987 行；
  - `settings.rs` 拆分出 `layout.rs / associations.rs / theme_page.rs / market.rs / about.rs`，主文件 1493 → 434 行；
  - `download.rs` 拆分出 `http.rs / hls.rs / torrent.rs / persist.rs`，主文件 2656 → 1357 行；
  - `views/image.rs` 拆分出 `gallery.rs` 图库/缩略图模块。
  - 拆分后源码总行数约 26027（异步状态机与占位/取消/缓存逻辑新增约 2300 行，拆分本身为等价搬移）。
- 验证：`cargo check` 0 警告；`cargo test` 共 **44 项全部通过**（新增压缩包异步打开/错误、图像异步解码与 PDF 页渲染、关联指纹测试）；按静默约束未启动可见 GUI，发布包界面与交互需目视确认。

## 4.20 全局编码探针、RAR 支持与设置关联修复（v0.15.0）

- 全局编码探针 `src/encoding.rs`：原始字节 → BOM 处理（UTF-8/UTF-16LE/BE）→ 无 BOM UTF-16 零字节启发式 → 严格 UTF-8 → `chardetng` 检测 + 候选编码（GB18030、Big5、Shift_JIS、EUC-KR、Windows-1252）打分 → 容错回退；CJK/假名/谚文与替换字符参与打分，避免中文 Windows 无 UTF-8 标志的短文件名被误判为西文/日文。
  - 统一接入：ZIP `name_raw()`、TAR `path_bytes()`、RAR `raw_name`（CodePage/Lossy）用于归档条目展示、目录层级浏览与解压落盘；压缩包文本预览、文本视图、Markdown、文件管理预览、大文本可见行、Office/DOCX XML 解析均改用 `encoding::decode_text`，全局功能共享同一探针。
  - 测试：UTF-8/BOM、UTF-16LE BOM/零字节启发、GBK 与 Big5 文件名、GBK 文本文件；并构造无 UTF-8 标志的 GBK ZIP 与 GBK 文件名的 RAR4 存储样本，验证列表 / 预览 / 解压全链路。
- RAR 支持：新增 `rar-reader 0.1.0`（BSD-2-Clause，纯 Rust、零依赖，基于 libarchive RAR4/RAR5 读取器）。
  - `Format::Rar` 与 `.rar` 检测、`RAR` 格式标签；`list` / `read_entry_capped` / `extract` 全链路支持 RAR 4.x 与 RAR 5；加密 RAR 明确拒绝，链接条目跳过，复用 `MAX_ENTRIES/MAX_ENTRY_BYTES/MAX_TOTAL_BYTES/MAX_RATIO` 安全上限。
  - `ExtractCtx` 输出重构为 `with_output` + 有界 `BoundedWriter`，RAR 与 ZIP/TAR 共用同一流式限额与防覆盖逻辑；预览使用有界 `LimitSink`，超限时保留前缀并提前终止解压。
  - 归档插件 manifest 增加 `rar` 文件绑定与描述；`Prefs` schema 升至 5，旧配置迁移自动补入 `.rar → archive` 关联；应用打开过滤器与设置页文案同步。
  - 验证：使用 rar-reader 的 libarchive 真实 RAR4 压缩样本做临时实测（list / 嵌套目录 / Symlink 跳过 / 解压内容校验通过，未纳入仓库），并保留自构造 RAR4 stored 回归测试。
- 设置 → 文件关联“添加无反应”修复：
  - 根因：扩展名 `Input` 根容器依赖 `size_full()`，但其外层容器只有固定宽度、没有高度；实际输入框尺寸塌陷，无法输入，点击“添加”读取到空值后错误消息又显示在长页面最底部，视口内看不到反馈。
  - 修复：外层固定 `w(150).h(30)` + 内部 `Input.w_full().h(30)`，输入框增加“输入扩展名，如 rar”占位；操作反馈改为紧邻页头的高亮消息条，并补充长度/字符校验错误的错误色识别。
- 验证：`cargo check` 0 警告；`cargo test` 共 **49 项全部通过**；按静默约束未启动可见 GUI，设置页输入与压缩包列表/预览需在发布包目视确认。

## 4.21 文件管理侧栏清理与预览栏拖拽调宽（v0.15.1）

- 侧栏顶部：移除品牌 `Icon::Brand` 与占位间距，顶部只保留后退 / 前进 / 刷新 / 编辑路径导航按钮，消除截图红框中的多余图标。
- 右侧预览栏：
  - 固定宽度 360px 改为可拖拽宽度，默认 420px；新增 5px 竖向拖拽分隔条，`CursorStyle::ResizeColumn`，悬停显示强调色；
  - 宽度限制 280–760px，并结合窗口宽度动态限制为 `窗口宽 - 侧栏 224 - 主列表最小 320`，避免小窗口下主列表被挤压；
  - 拖拽使用 GPUI `on_drag` / `on_drag_move`，以按下时的鼠标 x 与宽度为基准更新，松开清除拖拽态；宽度在当前会话内保持。
- 验证：`cargo check` 0 警告；`cargo test` 49 项全部通过；按静默约束未启动可见 GUI，侧栏观感与拖拽手感需在发布包目视确认。

## 4.22 查看器左右侧栏自动收起与固定（v0.16.0）

- 文件历史栏（左右停靠时）：默认自动收起为 14px 竖向提示条（历史图标 + 细线），鼠标移入立即展开 260px，移出自动收起；顶部历史标题栏新增 Pin 按钮，点击后保持展开并持久化到 `Prefs.history_pinned`，顶部/底部停靠与悬浮模式不受影响。
- 图像查看「同级图片目录」：默认自动收起为 14px 右侧提示条，悬停展开 236px；标题栏新增 Pin 按钮，固定状态持久化到 `Prefs.image_gallery_pinned`。收起时不再构建图库缩略图行，避免隐藏面板的渲染开销。
- 固定按钮使用主题强调色表示已固定，未固定为次要墨色；悬停提示条/面板通过 GPUI `on_hover` 驱动，宽度切换即时生效并保持在当前会话。
- 验证：`cargo check` 0 警告；`cargo test` 49 项全部通过（补充固定状态默认值断言）；按静默约束未启动可见 GUI，悬停展开与固定按钮需在发布包目视确认。

## 4.23 多窗口功能标签栏（v0.17.0）

- omall 查看器/文件管理仍是独立进程窗口；新增 `src/window_tabs.rs` 用 Win32 `EnumWindows` 枚举可见顶层窗口，筛选原生标题以 `omall | ` 开头的同版本功能窗口，点击标签调用 `ShowWindowAsync(SW_RESTORE)` + `SetForegroundWindow` 切换到目标窗口。
- 主窗口在渲染时把原生标题同步为 `omall | <当前文件名>`（自定义标题栏不变），既是任务栏名称也是标签文本；文件管理切换目录、查看器切换文件后标题自动更新。
- 标签栏位于标题栏与功能工具栏之间；文件管理窗口中位于标题栏与文件管理顶栏之间。仅当枚举到 **>1** 个功能窗口时显示，当前进程窗口用强调色高亮，标签按名称稳定排序，鼠标点击来回切换；每 500ms 后台刷新窗口列表，新开/关闭窗口会自动出现或消失。
- 设置窗口（原生标题「omall 设置」）不参与标签；不同旧版本窗口因没有动态原生标题不会混入。
- 验证：`cargo check` 0 警告；`cargo test` **51 项全部通过**（新增标签文本过滤与 Win32 枚举安全测试）；按静默约束未启动可见 GUI，多窗口标签切换需在发布包目视确认。

## 4.24 文件预览图片高度自适应（v0.17.1）

- 问题：文件管理右侧预览图片固定 `h(250px)`，预览栏加宽/变高后下方出现大块空白，图片没有利用可用高度。
- 修复：`PreviewData::Image` 的图片容器改为 `flex_1 + min_h(160px)`；预览内容容器在图片模式下切换为纵向 flex（不再滚动），让图片区域占满信息栏上方的剩余高度；文本/DOCX 等其他预览仍保持原滚动布局。
- 验证：`cargo check` 0 警告；`cargo test` 51 项全部通过；按静默约束未启动可见 GUI，图片自适应高度需在发布包目视确认。

## 4.25 侧栏完全隐藏、弹簧过渡与方向键翻图（v0.18.0）

- 文件历史（左右停靠）与图像「同级图片目录」不再保留可见窄条：未固定时弹簧动画收到 0 宽并淡出，完全隐藏。
- 边缘热区：根视图监听鼠标位置，距窗口左右边缘 12px 内展开；展开后鼠标停留在面板范围内（宽度 + 10px 余量）保持展开，移出后自动收起。仅在内容区域触发，标题栏/标签栏/工具栏区域不会误触。
- 动画：新增 `views::animated_side_panel`，使用 `SpringAnimation`（stiffness 420 / damping 42，略过阻尼）在 0 与展开宽度之间平滑过渡，同时按宽度淡入淡出；文件历史宽度 260 + 8 间距，图库宽度 236。
- 历史栏与图库的 Pin 固定按钮继续生效并持久化；固定时不受边缘热区与收起逻辑影响。
- 图像查看新增键盘左右方向键翻图：`←` 上一张、`→` 下一张；视图根节点使用 `track_focus` 并在渲染/打开文件时自动聚焦，PDF 页与同级图库导航沿用现有 `prev/next` 逻辑。
- 验证：`cargo check` 0 警告；`cargo test` 51 项全部通过；按静默约束未启动可见 GUI，边缘触发、弹簧手感和方向键需在发布包目视确认。

## 4.26 单窗口应用标签页与拖拽/关闭（v0.19.0）

- 取消 v0.17 的“枚举其他进程窗口”标签栏：删除 `window_tabs` 模块与 Win32 窗口枚举，不再出现多个带重复 tab 的窗口。
- 新增窗口内 `AppTab` 列表（`id / kind / path / label`）：文件管理默认标签保留当前目录；文件管理双击 omall 管理格式改为 `route_path` 在原窗口新增标签，不再 `spawn_viewer_window` 新开进程；右键「使用 omall 查看」同样在当前窗口打开。
- 标签栏位于标题栏与功能菜单之间，显示文件/功能图标与名称；当前标签强调色高亮。支持：
  - 点击切换；关闭按钮 `×`；所有标签在多于一个时可关闭，至少保留一个即可继续使用；
  - 拖拽排序：`on_drag` 生成标签幽灵，拖到目标标签 `on_drop` 后调整顺序，当前激活标签按 id 保持不变；
  - 打开已存在的同路径标签时直接激活，不重复创建。
- 标签状态：文件管理保留目录/标签状态；图像标签通过 `ImageView::show_path` 复用已加载条目；文本与 Markdown 标签在切换前缓存编辑内容与模式，切回恢复；Office/压缩包/媒体仅在路径变化时重新加载；下载为单例标签。
- 验证：`cargo check` 0 警告；`cargo test` 49 项全部通过（移除跨窗口枚举测试）；按静默约束未启动可见 GUI，标签切换/拖拽/关闭与同窗口打开需在发布包目视确认。

## 4.27 omall 品牌、图标与单窗口标签收口（v0.20.0）

- 品牌全局改名：产品名、窗口标题、设置标题、插件 manifest id/名称、资源文件（`omall.rc`、`assets/omall.ico`、`assets/omall-icon-256.png`）、Cargo 包名/可执行文件 `omall.exe`、注册表 ProgID/能力注册（`omall.*` / `Software\omall`）、右键动词（`omallOpen` / `omallExtract`）与全部 README/设计/实现文档统一为 `omall`；Rust 内部类型使用 `Omall`。
- 图标：从用户提供的 2048px 图像检测白色圆角主体（约 1335px，圆角约 16%），裁切为正方形并生成透明圆角遮罩，输出 1024/256 PNG 与 16–256 多尺寸 `assets/omall.ico`；Windows 资源脚本改引用新 ICO；标题栏、设置标题栏与关于页改用内嵌彩色 PNG（`assets::brand_image`），不再使用旧立方体 SVG。
- 数据兼容：`Prefs::load` 首次启动时从旧 `%APPDATA%\OneSoft` 目录复制 `settings.json / history.json / downloads.json` 到 `%APPDATA%\omall`（不删除旧文件）；旧品牌 ProgID/右键动词保持不删除，新 omall 能力注册与右键动词会重新写入，用户可在设置中重新应用默认关联。
- 单窗口标签：v0.19.0 的窗口内 `AppTab` 标签页保持；文件管理双击/右键打开仍在同一窗口新增标签，支持拖拽排序、关闭，文本/Markdown 切换保留编辑内容。
- 验证：`cargo check` 0 警告；`cargo test` 49 项全部通过；按静默约束未启动可见 GUI，需目视确认新图标、任务栏/文件关联图标、标签页与旧配置迁移。
