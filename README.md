# OneSoft 轻桌面

> **Windows 装机必备的极简全家桶：装这一个应用，替代 Windows 上的一堆小软件。**
> 文件管理、看图、看 PDF、听音乐看视频、读文档、改文本、读 Markdown、解压、下载（HTTP / 磁力 / 种子 / m3u8）……把零碎小工具收进一个轻量入口，不用再为每个小需求安装一整套软件。

![OneSoft 主界面与多功能菜单](_outPut/20261216_onesoft-menu.png)

## 为什么做 OneSoft

**目标：做一台新电脑装完系统后，第一个装上的「装机必备」小工具。** Windows 上的小需求总是对应一整套软件：

- 为看一张图装一个看图王，为解一个压缩包装一个压缩管家
- 为读一份文档装一整套办公套件，为改一行字装一个重型编辑器
- 软件越装越多，电脑越来越臃肿，其实 80% 的时间只用到每个软件 10% 的功能

OneSoft 的思路是**极简外壳 + 按需插件**：

- **一个入口**：所有格式都关联到同一个程序，双击按文件类型自动切换视图
- **插件化**：功能以插件形式接入，用不到的不装；插件在 `manifest.json` 中声明功能注册与界面配置
- **原生轻量**：Rust + GPUI 原生绘制，**不使用 WebView2**，主程序单文件绿色运行；音视频播放按需加载随包附带的 `libmpv-2.dll`（开源 mpv 内核），不启用媒体播放时无需该文件
- **本地优先**：文件默认留在本机，主题与设置保存在 `%APPDATA%\OneSoft\settings.json`

## 特性（v0.15.0）

### 已实现

| 能力 | 说明 |
| --- | --- |
| 📁 文件管理（默认首页，Arke 风格整屏） | 参考 **Arke** 的本地文件管理器：**左侧边栏**含主页、收藏夹（下载/图片/文档/桌面，可折叠）、回收站（解析 `$Recycle.Bin`，支持浏览/还原/永久删除）、暂存架（Ctrl+Shift+A 收集，可复制/移动到当前文件夹并持久化）、此电脑（用户目录与驱动器展开树、卷标、可用空间与容量占用条）、网络（映射的网络驱动器及容量）、标签页（新建/复制/关闭/切换，Ctrl+T/W/Tab）与底部「文件下载」「设置」入口；**顶栏**含上一级、可点击面包屑（末级下拉可跳转收藏夹/磁盘/最近位置，Ctrl+L 或铅笔图标可编辑路径）、实时搜索框（`搜索 "当前文件夹" (Ctrl+F)`，支持隐藏文件切换 Ctrl+H）、所选动作（打开 / 剪切 / 复制 / 重命名 / 删除；无选中时为粘贴 / 新建文件夹）、排序按钮与列头排序、视图切换（详细信息 / 列表 / 图标 / 分栏 / 照片）、预览面板开关、拆分双窗格开关；**文件列表**按 名称/修改日期/类型/大小 显示系统 Shell 类型名与彩色类型图标，支持多选（Ctrl/Shift/Ctrl+A）、键盘导航、批量剪切/复制/粘贴（同名自动追加序号）、重命名（F2）、移入回收站（带确认条）、虚拟滚动与滚动条，目录枚举/筛选/排序/预览/复制都在后台线程；**右侧预览面板**对 DOCX 做纯 Rust 结构化渲染（标题/粗体段落/列表/表格），对图片生成缩略图、文本/代码显示内容，并展示文件名、打开/复制路径/定位按钮与类型/大小/创建日期/修改日期/位置信息；**状态栏**显示项目数、另有隐藏项 (Ctrl+H 显示)、已选数量/大小/修改与创建时间，以及操作提示 |
| 🖼 图像查看 | 图片与 **PDF 页面**（纯 Rust hayro 渲染，逐页懒加载、切页释放内存）：打开图片时自动扫描**同级目录中的支持格式图片**（png / jpg / jpeg / gif / webp / bmp），右侧「同级图片目录」面板展示文件名与**后台生成的缩略图**（当前项高亮，点击切换；上一张 / 下一张与状态栏序号同步按目录顺序循环，PDF 保持页内翻页）；支持**拖拽图片 / PDF 到窗口打开**（悬停提示，可多个）；**右键菜单设置滚轮行为**——「滚轮：缩放图片」或「滚轮：上一张 / 下一张」（持久化），另含「适应窗口」；缩放（25%–400%）、旋转、**设为桌面壁纸**（仅 Windows）、状态栏；暗黑主题深色沉浸画布，**白天主题跟随全局浅色样式**（浅灰画布 + 白色面板，不再固定黑底） |
| 📝 文本编辑器 | 小文件：全高等宽编辑区，实时状态栏（行 / 列、行数、字符、词、UTF-8），支持打开 / 保存；**≥1MB 大文件自动进入只读极速模式**（参考 bigtext）：内存映射按需读取 + 后台稀疏行索引（每 64KB 一个换行计数，不把整份文件读入内存），只渲染可见行，打开不卡死；跳转栏支持行号（`1234`）/ 相对（`+100`、`-100`）/ 百分比（`50%`）/ 末尾（`$`、`$-100`），配合滚轮、滚动条点击、PageUp / PageDown / Home / End 极速定位；状态栏显示索引进度与总行数 |
| 📖 Markdown | 左侧大纲（点击标题定位）+ 右侧「阅读 / 编辑」切换 + 衬线阅读预览（标题 / 引用 / 列表 / 表格 / 代码块 / 行内样式）+ 状态栏 |
| 📄 Office 查看（独立插件） | Office 文件独立查看视图：双击 `doc / docx / xls / xlsx / ppt / pptx` 自动进入 Office 查看页；**DOCX** 结构化预览（标题 / 粗体段落 / 列表 / 表格，支持预览字号小/标准/大/特大）、**XLSX** 首个工作表网格预览（共享字符串 / 内联字符串 / 数值，最多 100 行 × 24 列）、**PPTX** 幻灯片文本预览（最多 80 页）；旧版二进制 `DOC / XLS / PPT` 提示交给系统 Office；菜单栏「打开 Office 文件」+「**编辑**」按钮，编辑时调用系统「打开方式」选择本机 Office 编辑软件打开（避免循环回 OneSoft）；设置 → 功能开关可独立开关并调整预览字号，设置 → 文件关联维护 `doc/docx/xls/xlsx/ppt/pptx`（含 Windows 资源管理器右键「使用 OneSoft 查看」） |
| 🗜 压缩包 | 压缩包格式（zip / 7z / tar 等）：查看按**目录层级**展示当前文件夹的直接子项（不再平铺完整路径），双击文件夹进入，顶部「上一级」按钮与可点击面包屑返回；支持文本 / 图片内嵌预览、解压、新建 ZIP；支持 zip / 7z / rar / tar / tar.gz / tar.xz / tar.zst / tar.bz2 及单文件 gz / xz / zst / bz2；文件名与文本内容使用全局编码探针自适应解码（UTF-8 / UTF-16 / GBK·GB18030 / Big5 / Shift_JIS / EUC-KR 等）；拒绝路径穿越、绝对路径、重复路径、设备名与链接创建，限制条目数 / 单文件 / 总量 / 压缩比防压缩炸弹 |
| 🎬 媒体播放 | 基于主流开源 **mpv / libmpv** 内核（FFmpeg 全格式解码）：MP4 / MKV / MOV / AVI / WebM / FLV / TS 等视频与 MP3 / FLAC / WAV / AAC / OGG / Opus 等音频；播放 / 暂停、停止、进度点击跳转、音量 / 静音、全屏；**硬件解码优先**（`auto-safe`，自动选择 D3D11VA 等硬解并在不可用时回退软解），可在播放中一键切换为**软件解码**；状态栏显示分辨率、编码格式与实际解码器 |
| ⬇️ 文件下载 | 多协议原生下载管理器（标题栏菜单 → **文件下载**，或打开 `.torrent` 文件进入）：**HTTP/HTTPS 链接**（8 连接 Range 分片、预分配、失败重试、断点续传）、**磁力链接 / .torrent 种子**（纯 Rust **librqbit** BT 内核：DHT + Tracker + PEX + 多对端连接 + TCP 入站监听）、**m3u8/HLS 视频链接**（8 并发分片、主列表自动选最高码率、AES-128-CBC 解密、按序合并为 `.ts` / `.mp4`）；全局限速（512KB/s–10MB/s 预设）、暂停/开始/停止、全部暂停/开始、移除任务（保留文件）、删文件（清理任务与文件）、保存目录选择与持久化、下载列表与断点状态保存到 `downloads.json`；**已完成任务双击可直接打开内置文件管理并进入所在文件夹且自动选中该文件/文件夹**（提示「双击在文件管理中定位」） |
| 🧭 统一文件路由 | `plugins/*/manifest.json` 的 `file_bindings` 声明扩展名与优先级，命令行 / 系统关联传入文件路径后自动进入对应视图 |
| 🪟 极简外壳 | 标题栏显示 `OneSoft │ 当前文件名`，最小化按钮左侧为多功能菜单；工具菜单栏随当前文件类型自动切换；全新品牌图标（蓝色渐变圆角方块 + 白色立体方块）嵌入 exe 资源，作为程序 / 任务栏 / 文件关联默认图标 |
| 🕘 文件历史 | 记录已打开文件（名称 / 路径 / 打开时间），点击条目重新打开；`history.json` 保存在程序同级目录（不可写时回退 `%APPDATA%\OneSoft`） |
| 🧩 功能开关与独立设置 | 设置窗口顶部改为与主窗口一致的自定义标题栏（OneSoft │ 设置 + 最小化/最大化/关闭）；原「布局」页更名为「功能开关」：**文件历史栏**可设 开/关、方位（上/下/左/右）、模式（停靠/悬浮）；**图像查看**可设滚轮操作（缩放图片 / 上一张下一张）；**文本编辑器**可设大文件只读阈值（512KB/1MB/2MB/4MB）；**Markdown** 可设打开默认模式（阅读/编辑）；**压缩包** 可设右侧内嵌预览开关；**媒体播放** 可设默认解码（硬件优先/软件解码）；**文件下载** 可设默认保存目录；**文件管理** 可设默认显示隐藏文件；各功能均可独立开启/关闭（关闭后打开对应类型会提示开启） |
| ⚙️ 设置窗口 | 功能开关（每个功能独立设置，含文件历史栏）、自定义文件关联（每个功能可自由增删扩展名，同一格式被多个功能占用时拒绝并提示冲突；写入 Classes / 默认应用能力注册（含带点扩展名，供系统默认应用列表识别）、清除非系统占用格式的旧 UserChoice 并通知 Shell 刷新，移除时恢复原关联；系统照片等受保护的默认项会自动打开系统「默认应用」设置由用户确认）、主题设置、功能插件市场、关于 |
| 🌗 双主题 | **暗黑**：全局 Argus 暗色，文本查看与 Markdown 编辑同样为暗色；**白天**：全局统一为内联淡黄纸面风格——窗口/工具栏暖米色 `#f3eee3`、卡片与内容区淡黄 `#faf7f0`、浮层/控件暖白 `#fffdf8`、墨色 `#26231d`、强调色琥珀 `#b45309`、分隔线 `#e6dfd1`；文件管理、设置、图像、媒体、压缩包、下载、历史栏与文本/Markdown 全部使用同一套暖纸 token（不再混用纯白/中性灰） |
| 🖱 格式右键支持 | **内置文件管理器右键菜单**：支持复制 / 剪切 / 重命名 / 删除到回收站 / 复制路径 / 加入暂存架 / 用系统默认程序打开，并按格式显示 OneSoft 专属动作——压缩包「使用 OneSoft 打开」+「使用 OneSoft 解压…」（选择目标文件夹后后台解压并刷新目录）、图片「使用 OneSoft 查看」、文本/Markdown「使用 OneSoft 编辑」、媒体「使用 OneSoft 播放」、种子/下载「使用 OneSoft 下载」；**Windows 资源管理器右键菜单**会自动为各受支持扩展名注册 `OneSoftOpen`（按格式命名：查看/编辑/播放/下载/打开）及压缩包的 `OneSoftExtract`「使用 OneSoft 解压」（通过 `OneSoft.exe --extract "%1"` 直接弹出目标文件夹选择并解压），在设置中修改文件关联或每次启动时自动刷新 |
| 🧩 声明式插件 | 每个插件的命令、工具栏顺序、状态栏字段、界面布局与配色 token 都在 manifest 中声明 |

### 规划中

| 插件 | 说明 |
| --- | --- |
| 图片格式转换 | PNG / JPEG / WebP 互转，本地完成 |
| 白板便签 / 哈希校验 | 轻量小工具 |

## 快速开始

### 使用发布版

1. 下载并解压 `_outPut/` 下最新的 `20261216_onesoft-v0.15.0-win64.zip`，保持 `OneSoft.exe` 与 `libmpv-2.dll` 在同一目录。
2. 直接双击 `OneSoft.exe` 默认打开**文件管理**；命令行传入目录会直接打开该目录的文件管理，传入文件则打开对应查看窗口（在文件管理里双击 OneSoft 格式也是启动新进程窗口打开）：

```bat
OneSoft.exe                              REM 文件管理（默认）
OneSoft.exe D:\downloads                 REM 文件管理（直接打开该目录）
OneSoft.exe D:\pictures\demo.png     REM 图像查看
OneSoft.exe D:\docs\manual.pdf       REM 图像查看（PDF 页面渲染）
OneSoft.exe D:\notes\readme.md       REM Markdown
OneSoft.exe D:\logs\app.log          REM 文本编辑器
OneSoft.exe D:\video\demo.mp4        REM 媒体播放（视频）
OneSoft.exe D:\music\song.flac       REM 媒体播放（音频）
OneSoft.exe D:\logs\huge.log         REM 大文件（>1MB 自动只读极速模式）
OneSoft.exe D:\downloads\demo.torrent REM 文件下载（添加种子任务）
```

   > 文件管理采用 Arke 风格整屏布局（隐藏通用工具菜单栏与文件历史侧栏）；双击图片 / 文本 / Markdown / 压缩包 / 音视频 / `.torrent` 等 OneSoft 已绑定的格式时，会启动一个新的 `OneSoft.exe` 进程窗口打开该文件，文件管理窗口保持可用。其他视图仍保留工具菜单栏与动态文件历史栏。

3. 右上角最小化按钮左侧的菜单按钮 → **设置**：
   - **功能开关**：每个功能（含文件历史栏）独立卡片，可分别开启 / 关闭并配置各自选项：文件历史栏（方位/停靠或悬浮）、图像查看（滚轮缩放或翻页）、文本编辑器（大文件只读阈值）、Markdown（默认打开模式）、压缩包（内嵌预览）、媒体播放（默认解码方式）、文件下载（默认保存目录）、文件管理（默认显示隐藏文件）；
   - **文件关联**：为图像查看 / 文本编辑器 / Markdown / 压缩包 / 媒体播放 / 文件下载自定义扩展名（如输入 `svg` 点「添加」），同一格式只能属于一个功能、冲突会被拒绝；添加即设为默认打开方式并刷新资源管理器，点击 × 移除并恢复原关联；
   - **主题设置**：在「暗黑 / 白天」之间即时切换；
   - 查看**功能插件市场**与**关于**。

> 环境要求：Windows 10 / 11 x64，不需要 .NET、WebView2。除媒体播放外其余功能仅需 `OneSoft.exe`；使用媒体播放需将 `libmpv-2.dll` 放在 exe 同目录（或通过环境变量 `ONESOFT_MPV_DLL` 指定），缺失时媒体视图会给出提示，其余功能不受影响。

### 从源码构建

```bash
# 需要 Rust 1.100+（x86_64-pc-windows-msvc）
cargo build --release
# 产物：target/release/onesoft.exe
# 媒体播放：将 libmpv-2.dll 放到 exe 同目录（或设置 ONESOFT_MPV_DLL 指向该 DLL）
```

调试运行：

```bash
cargo run -- target/debug/onesoft.exe          # 默认打开文件管理
cargo run -- path/to/file.md                   # 按扩展名路由到 Markdown 视图
cargo test                                    # 全部单元测试（无 DLL 时媒体解码测试自动跳过）
ONESOFT_MPV_DLL=/path/to/libmpv-2.dll cargo test media   # 可选：带真实 libmpv 验证音视频解码
```

## 插件声明示例

一个插件只写 `manifest.json`（功能注册 + 界面配置 + 风格），宿主统一渲染：

```json
{
  "id": "onesoft.viewer.image",
  "name": "图像查看",
  "version": "1.0.0",
  "file_bindings": [
    { "extensions": ["png", "jpg", "jpeg", "gif", "webp", "bmp"], "view": "main", "priority": 100 }
  ],
  "commands": [
    { "id": "image.open", "title": "打开图片", "shortcut": "Ctrl+O" },
    { "id": "image.zoom_in", "title": "放大", "shortcut": "Ctrl+=" },
    { "id": "image.rotate", "title": "向右旋转", "shortcut": "R" }
  ],
  "menus": [
    { "slot": "viewer.toolbar", "items": ["image.open", "image.prev", "image.next", "image.zoom_out", "image.zoom_in", "image.rotate", "image.fit"] }
  ],
  "views": {
    "main": {
      "style": { "surface": "dark", "canvas": "#0b0d12", "accent": "#4cc2ff", "ink": "#eef1f6" },
      "layout": {
        "type": "stack",
        "children": [
          { "type": "toolbar", "slot": "viewer.toolbar" },
          { "type": "image_viewport", "props": { "fit": "contain" } },
          { "type": "thumbnail_strip", "props": { "height": 64 } },
          { "type": "status_bar", "fields": ["dimensions", "size", "zoom", "index"] }
        ]
      }
    }
  }
}
```

- **功能注册**：`commands`、`menus[slot]` 决定工具栏按钮及顺序
- **文件路由**：`file_bindings`（扩展名 + priority）是唯一的路由来源
- **界面与风格**：`views.main.layout` 描述组件树，`views.main.style` 提供该视图的配色 token

## 项目结构

```
OneSoft/
├─ plugins/                 内置插件声明（唯一配置来源）
│  ├─ image/manifest.json       图像查看
│  ├─ office/manifest.json      Office 查看
│  ├─ text/manifest.json        文本编辑器
│  ├─ markdown/manifest.json    Markdown
│  ├─ archive/manifest.json     压缩包
│  ├─ media/manifest.json       媒体播放
│  ├─ download/manifest.json    文件下载
│  └─ files/manifest.json       文件管理
├─ assets/icons/            单色线框 SVG 图标（GPUI 作为 mask 着色）
├─ assets/onesoft.ico       品牌图标（多尺寸 ICO，嵌入 exe 资源）
├─ onesoft.rc               Windows 资源脚本（图标 + 版本信息）
├─ build.rs                 构建时调用 SDK rc.exe 编译并链接资源
├─ src/
│  ├─ main.rs               入口：gpui-kit application / 窗口 / 偏好初始化
│  ├─ app.rs                标题栏、工具菜单栏、下拉菜单、窗口管理、命令分发
│  ├─ settings.rs           设置窗口（文件关联 / 主题 / 插件市场 / 关于）
│  ├─ assoc.rs              Windows 文件关联（HKCU\Software\Classes）
│  ├─ office.rs             Office 预览解析（DOCX 复用 docx / XLSX 工作表 / PPTX 幻灯片文本）
│  ├─ archive.rs            压缩包后端（查看 / 解压 / 新建 ZIP，安全校验与限额）
│  ├─ media.rs              媒体播放引擎（动态加载 libmpv、事件 / 软件渲染线程、软硬解切换）
│  ├─ large_text.rs         大文本后端（内存映射按需读取、64KB 稀疏行索引后台构建、行号估算与精确修正）
│  ├─ files.rs              文件管理后端（后台枚举、自然排序/筛选、驱动器/文件夹操作、系统打开/回收站/新进程窗口）
│  ├─ download.rs           下载引擎（HTTP 分片/断点/限速、HLS 并发分片+AES-128、librqbit BT/磁力、任务持久化）
│  ├─ history.rs            文件历史（程序同级目录 history.json）
│  ├─ prefs.rs              偏好持久化：主题 / 文件关联 / 面板布局（%APPDATA%\OneSoft\settings.json）
│  ├─ manifest.rs           manifest schema 与读取辅助
│  ├─ theme.rs              Argus 风格 token（暗黑 / 白天 / 内容区配色）
│  ├─ assets.rs             图标枚举与 AssetSource
│  ├─ samples.rs            示例图生成与示例文档
│  └─ views/                八个视图：files（含 views.rs 多视图与 preview.rs 预览面板）/ image / text / markdown / office / archive / media / download
├─ _docs/                   设计思路与实现说明
└─ _outPut/                 发布包（zip/exe）与界面截图
```

## 已知限制

- manifest 中声明的快捷键（`Ctrl+O`、`R`、`Ctrl+E` 等）尚未接入键盘绑定
- 普通文本编辑区 / Markdown 暂无行号栏；图片双击放大未接入
- 大文本模式（≥1MB）为只读预览（禁用编辑 / 保存，避免覆盖原文件）：按 UTF-8 文本与 `\n` 换行建立索引（UTF-16 等编码不支持）；单行超过 2000 字符 / 4KB 只显示有界前缀并标注省略；暂不支持大文件内搜索、选区复制与语法高亮
- 悬浮文件历史栏使用预设锚点位置，暂不支持拖拽移动或调整大小
- 旧版图像查看自带的底部缩略图条已移除（避免与动态面板布局重复）
- Office 查看：DOCX 为结构化文本/表格预览（不含文档图片、分页与完整样式）；XLSX 仅预览首个工作表前 100 行 × 24 列（不含样式/公式/多工作表切换）；PPTX 仅提取幻灯片文本（不含图片/图表/版式）；旧版 DOC/XLS/PPT 不内嵌预览，需点击「编辑」用系统 Office 打开；编辑通过 Windows「打开方式」选择本机软件，不内置 Office 编辑器。
- 文件下载：BT/磁力依赖 DHT / Tracker / 公网 Peer，无法保证冷门资源速度；暂不支持自定义请求头 / Cookie / 代理 / 私有站点登录与速度曲线；HTTP 断点续传按分片保存（暂停/异常退出最多重下当前分片），不支持 Range 的单流下载暂停后会从头重下；HLS 支持 AES-128-CBC 与 fMP4 初始化分片，暂不支持 `EXT-X-BYTERANGE`、SAMPLE-AES 与 DRM 流，合并输出为 `.ts` / `.mp4` 且不做转码封装；限速为全局预设档位（同时作用于 HTTP/HLS 与 BT）；插件市场内的图片格式转换 / 哈希校验仍在规划中；插件市场目前为展示页，第三方插件包安装 / 卸载待后续实现
- 文件管理：搜索仅筛选当前文件夹（无全盘索引 / 文件内容搜索）；暂存架通过 Ctrl+Shift+A 收集、支持复制/移动到当前文件夹（未做拖拽到暂存架）；标签页与拆分视图为单窗口内状态（不跨重启恢复）；复制/移动使用标准文件 API（无系统传输进度对话框、无暂停/验证、不提供撤销重做）；重命名为单项（无批量重命名）；回收站仅枚举本机磁盘 `$Recycle.Bin`（网络驱动器不在回收站）；网络区列出已映射网络驱动器（不做网络发现/添加共享）；视图记忆为全局会话状态（不按文件夹记忆）；分栏视图为简化版（祖先列同步读取，点击目录跳转），照片视图按图片/视频图标网格展示（未加载真实缩略图）；预览面板 DOCX 为结构化文本/表格（不含图片、样式细节与分页），PDF 与压缩包在文件管理预览面板中不内嵌预览（Office 文件双击进入独立 Office 查看页）；未实现右键菜单、拖拽、布局编辑器、快捷键自定义与无障碍 UIA 支持
- 媒体播放：首次打开在后台线程加载 `libmpv-2.dll` 并初始化播放引擎（不阻塞界面，10 秒超时提示）；「打开方式」中若残留旧版 OneSoft（如 v0.1.0，无媒体功能，打开 mp4 会被当文本读入而卡死）请改选最新版 `v0.15.0`（设置 → 关于页显示 `v0.15.0`）；由外部 `libmpv-2.dll` 提供解码（不打包进 exe 以控制体积）；视频经 mpv 软件渲染 API 输出 BGRA 帧交给 GPUI 绘制（硬件解码为 D3D11VA 解码后回拷，输出长边上限 1920）；暂不支持播放列表、字幕选择、音轨切换、倍速与键盘快捷键
- 文件关联写入当前用户注册表（Classes + Capabilities/RegisteredApplications + 通知 Shell 刷新）；Windows 10/11 会保护系统应用（如「照片」）的 UserChoice 默认记录，不允许程序静默替换：此时点「全部设为默认」会自动打开系统「默认应用」设置，请在「按应用设置默认值 → OneSoft」或双击弹窗中勾选「始终使用此应用」完成确认；点击设置页「打开系统「默认应用」设置」也可随时进入


## 致谢开源项目

OneSoft 站在许多优秀开源项目的肩膀上。以下按用途致谢（仅列出最主要的项目，完整依赖版本见 `Cargo.lock`）：

**界面框架与设计参考**

- [Zed GPUI](https://github.com/zed-industries/zed/tree/main/crates/gpui) / `gpui-pre` / `gpui-component` / `gpui-kit`（Apache-2.0）—— 原生 GPU 界面框架组件，OneSoft 的窗口、输入、渲染基础
- [Ray-lea/Argus](https://github.com/Ray-lea/Argus) —— 现代 Windows 任务管理器（Rust + GPUI），参考其视觉 token、暗黑配色与 GPUI 用法
- [Koimsurai/Arke](https://github.com/Koimsurai/Arke)（AGPL-3.0）—— 高性能 Windows 文件管理器，参考其后台枚举 / 虚拟滚动 / 快捷位置 / 极速打开 / 文件管理交互与界面组织思路；**仅借鉴思路独立实现，未复制其源码**
- [Erkinbek/bigtext](https://github.com/Erkinbek/bigtext) —— 大文本极速打开与跳转思路参考（内存映射 + 稀疏行索引）
- [hivepaas/packwing](https://github.com/hivepaas/packwing) —— 图片压缩/解压参考方向之一（实际压缩/解压基于 Rust 生态库独立实现）

**媒体播放**

- [mpv](https://mpv.io) / [FFmpeg](https://ffmpeg.org) —— 媒体播放内核与解码库（通过随包分发的 `libmpv-2.dll` 动态加载，遵循其 GPL/LGPL 许可）
- [libmpv Windows builds（shinchiro）](https://github.com/shinchiro/mpv-winbuild-cmake) —— 预编译 `libmpv-2.dll` 来源

**文件下载**

- [librqbit](https://github.com/ikatson/rqbit)（Apache-2.0）—— 纯 Rust BitTorrent 库（磁力 / `.torrent` 内核）
- [aria2](https://aria2.github.io/)（GPL-2.0+）—— 多连接 HTTP Range 分片下载思路参考

**文档、压缩、图像与网络**

- [hayro](https://crates.io/crates/hayro)（Apache-2.0 / MIT）—— PDF 页面渲染
- `image`（MIT / Apache-2.0）—— 图片编解码
- `zip`（MIT）、`sevenz-rust2`（Apache-2.0）、`rar-reader`（BSD-2-Clause，纯 Rust RAR 读取）、`tar`、`flate2`、`lzma-rust2`、`ruzstd`、`bzip2-rs` —— 压缩包读写与解压
- `chardetng` / `encoding_rs`（Apache-2.0 / MIT）—— 文件名与文本编码探测 / 解码
- `reqwest`、`tokio`、`rustls`、`url`、`aes`、`cbc` —— HTTP/HLS 下载与网络传输
- `pulldown-cmark`（MIT）—— Markdown 解析
- `windows-sys`（MIT / Apache-2.0）、`winreg` —— Windows 系统 API 与注册表 / 文件关联
- `serde` / `serde_json`、`memmap2`、`memchr`、`rfd`、`time`、`libloading`、`anyhow`、`percent-encoding`、`embed-resource` —— 序列化、内存映射、文件对话框、时间、动态加载与资源嵌入

**特别感谢 Rust 语言、Cargo 生态与 crates.io 上所有无偿维护开源库的作者与贡献者。**

更多设计细节见：

- [`_docs/20261216_onesoft-设计思路.md`](_docs/20261216_onesoft-设计思路.md)
- [`_docs/20261216_onesoft-rust实现说明.md`](_docs/20261216_onesoft-rust实现说明.md)

## 免责声明

1. **按“现状”提供**：OneSoft 以 MIT 协议开源，**不提供任何明示或暗示的担保**，包括但不限于适销性、特定用途适用性、不侵权及无错误运行；使用本软件的风险由使用者自行承担。
2. **数据安全**：文件管理、压缩解压、删除到回收站、下载、批量复制移动等操作会真实修改本机文件或网络数据。**请在使用前自行备份重要数据**；因误操作、程序缺陷、系统异常、断电或第三方软件冲突造成的数据丢失、损坏或泄露，作者与贡献者不承担责任。
3. **系统设置**：文件关联、默认打开方式与图标等会写入当前用户注册表（`HKCU\Software\Classes` 等）并调用 Windows Shell 通知；请在了解影响后使用，并通过设置内「移除 / 恢复原关联」或系统「默认应用」还原。OneSoft 为独立开源项目，与 Microsoft、Windows、Zed、Arke、Argus、mpv、FFmpeg 等无隶属、赞助或官方关联，相关名称与商标归各自权利人所有。
4. **第三方组件与下载内容**：随包附带的 `libmpv-2.dll` 及所有第三方 Rust 依赖由其各自作者提供，遵循各自许可证；请遵守对应许可证要求。文件下载功能仅提供传输工具，**使用者应自行确保下载内容、来源与用途符合当地法律法规、版权及目标站点条款**，不得用于侵权、违法或规避 DRM/访问控制的行为；因使用第三方链接、BT/磁力资源或第三方软件造成的任何损失，作者不承担责任。
5. **无网络服务承诺**：OneSoft 本身不提供、不运营任何在线服务，也不收集用户遥测；依赖的第三方协议、Tracker、站点或系统组件可能随时变化，功能可用性不作保证。

## 开源协议

- **OneSoft 自身源代码**：采用 **MIT License** 开源，详见根目录 [`LICENSE`](LICENSE)（Copyright © 2026 OneSoft contributors）。
- **随发布包附带的 `libmpv-2.dll`**：属于 mpv / FFmpeg 构建产物，遵循其 **GPL / LGPL** 许可证，**不适用 MIT 协议**；对外再分发时请遵守对应许可证及源码获取要求。
- **第三方 Rust 依赖**：各自遵循其 crate 声明的许可证（主要为 MIT / Apache-2.0 等），完整依赖与版本锁定见 `Cargo.lock`，许可信息可查阅各 crate 的 `Cargo.toml` / LICENSE。
- **参考项目说明**：[Koimsurai/Arke](https://github.com/Koimsurai/Arke) 采用 AGPL-3.0；OneSoft 仅参考其产品交互与功能思路，文件管理等功能为独立编写，未包含、未链接也未修改 Arke 源代码。若未来引入任何第三方源码，将按对应许可证单独声明。

---

**OneSoft — Windows 装机必备，把臃肿的软件，收进一个轻桌面。**
