<a id="zh"></a>
<div align="center">
  <img src="assets/omall-icon-256.png" width="92" alt="omall" />
  <h1>omall</h1>
  <p><strong>Windows 装机必备的极简全家桶</strong><br />
  一个入口，装下所有小工具。</p>
  <p>
    <img src="https://img.shields.io/badge/-%E6%96%87%E4%BB%B6%E7%AE%A1%E7%90%86-0969da?style=for-the-badge" alt="文件管理" height="28" />
    <img src="https://img.shields.io/badge/-%E7%9C%8B%E5%9B%BE%20%2F%20PDF-0969da?style=for-the-badge" alt="看图 / PDF" height="28" />
    <img src="https://img.shields.io/badge/-%E6%96%87%E6%9C%AC%20%2F%20Markdown-0969da?style=for-the-badge" alt="文本 / Markdown" height="28" />
    <img src="https://img.shields.io/badge/-Office-1a7f37?style=for-the-badge" alt="Office" height="28" />
    <img src="https://img.shields.io/badge/-%E5%8E%8B%E7%BC%A9%E5%8C%85-1a7f37?style=for-the-badge" alt="压缩包" height="28" />
    <img src="https://img.shields.io/badge/-%E9%9F%B3%E8%A7%86%E9%A2%91-1a7f37?style=for-the-badge" alt="音视频" height="28" />
  </p>
  <p>
    <img src="https://img.shields.io/badge/-%E4%B8%8B%E8%BD%BD-8250df?style=for-the-badge" alt="下载" height="28" />
    <img src="https://img.shields.io/badge/-%E6%A1%8C%E9%9D%A2%E6%95%B4%E7%90%86-8250df?style=for-the-badge" alt="桌面整理" height="28" />
    <img src="https://img.shields.io/badge/-%E8%AE%B0%E4%BA%8B%E6%9C%AC-8250df?style=for-the-badge" alt="记事本" height="28" />
    <img src="https://img.shields.io/badge/-%E7%B3%BB%E7%BB%9F%E6%B8%85%E7%90%86-9a6700?style=for-the-badge" alt="系统清理" height="28" />
    <img src="https://img.shields.io/badge/-AI%20%E5%AF%B9%E8%AF%9D-9a6700?style=for-the-badge" alt="AI 对话" height="28" />
    <img src="https://img.shields.io/badge/-%E6%88%AA%E5%9B%BE%20%2F%20%E5%BD%95%E5%B1%8F-9a6700?style=for-the-badge" alt="截图 / 录屏" height="28" />
  </p>
  <p>
    <img src="https://img.shields.io/badge/-%E6%B5%8F%E8%A7%88%E5%99%A8-0969da?style=for-the-badge" alt="浏览器" height="28" />
    <img src="https://img.shields.io/badge/-%E5%B0%8F%E7%A8%8B%E5%BA%8F-0891b2?style=for-the-badge" alt="小程序" height="28" />
    <img src="https://img.shields.io/badge/-%E5%89%AA%E8%B4%B4%E6%9D%BF-0d9488?style=for-the-badge" alt="剪贴板" height="28" />
    <img src="https://img.shields.io/badge/-%E8%BD%AF%E4%BB%B6%E6%8E%A8%E8%8D%90-d97706?style=for-the-badge" alt="软件推荐" height="28" />
  </p>
  <p><strong>作者：<a href="https://github.com/fangyihang">@fangyihang</a></strong> · 全程使用 deepseek-flash 制作</p>

  <p>
    <a href="#zh">中文</a> ·
    <a href="#en">English</a>
  </p>

  <p>
    <a href="https://omall.top/"><img src="https://img.shields.io/badge/%E5%AE%98%E7%BD%91-omall.top-2f6be6?logo=googlechrome&logoColor=white" alt="官网 omall.top" /></a>
    <a href="#快速开始"><img src="https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-0078D4?logo=windows&logoColor=white" alt="Windows 10 / 11" /></a>
    <a href="#从源码构建"><img src="https://img.shields.io/badge/Rust-1.100%2B-orange?logo=rust" alt="Rust 1.100+" /></a>
    <a href="https://github.com/fyh386/Omall/releases/tag/v0.36.0"><img src="https://img.shields.io/badge/version-0.36.0-2ea44f" alt="v0.36.0" /></a>
    <a href="LICENSE"><img src="https://img.shields.io/badge/license-AGPL--3.0-blue" alt="AGPL-3.0 License" /></a>
  </p>

  <p>
    <a href="#界面一览">界面一览</a> ·
    <a href="#核心能力">核心能力</a> ·
    <a href="#快速开始">快速开始</a> ·
    <a href="#插件模型">插件模型</a> ·
    <a href="#从源码构建">从源码构建</a>
  </p>
</div>

<p align="center">
  <img src="assets/screenshots/hero-flow.gif" alt="omall 完整操作流程：文件管理、看图 / PDF、文本 / Markdown、Office、压缩包、音视频、下载、记事本、系统清理与 AI 对话" width="100%" />
</p>

omall 把 Windows 上零碎的看图、解压、读文档、改文本、浏览器、小程序、剪贴板、播放器与下载器收进同一个原生窗口。所有格式关联到同一个程序，双击文件按类型自动切换视图；用不到的能力可以关闭，不常驻、不臃肿。

**Rust + GPUI 原生绘制**。主界面不使用 WebView2，仅浏览器与小程序复用系统 WebView2；除音视频播放外，只需要一个 `omall.exe`。

---

## 为什么是 omall

| | |
| --- | --- |
| **一个入口** | 文件管理、图像 / PDF、文本、Markdown、Office、压缩包、媒体、下载、浏览器、小程序、剪贴板、桌面整理与软件推荐共享同一套窗口、标签与主题，按文件类型自动路由。 |
| **原生轻量** | Rust + GPUI 自绘界面，不打包 Chromium / Electron；仅浏览器与小程序复用系统 WebView2。主程序约 29 MB，媒体能力按需加载 `libmpv-2.dll`。 |
| **Quiet Focus 界面** | 全页面统一 13.5px 正文、8pt 间距、低饱和中性色与单一强调色 `#2F6BE6`；标题栏、侧栏、工具栏、设置、弹窗与深浅主题共用同一套视觉语言，文件管理为 44px 标题栏 / 54px 工具栏 / 230px 侧栏 / 38px 文件行。 |
| **本地优先** | 文件默认留在本机；主题、关联、历史与下载断点保存在本地，不采集遥测。 |
| **声明式插件** | 每个功能的文件绑定、工具栏命令、状态栏字段与界面布局都在 `plugins/*/manifest.json` 中声明，宿主统一渲染。 |
| **Everything 加速** | 本地存在 `Everything64.dll` / `Everything32.dll` 时，文件管理搜索自动调用 Everything SDK；缺失或不可用时回退内置遍历。 |
| **三语界面** | 支持简体中文、繁體中文与 English，可跟随系统语言自动切换；设置、菜单、功能页与提示统一生效。 |

## 界面一览

<table>
  <tr>
    <td width="50%"><img src="assets/screenshots/files.webp" alt="文件管理" /></td>
    <td width="50%"><img src="assets/screenshots/image-viewer.webp" alt="图像查看" /></td>
  </tr>
  <tr>
    <td align="center"><sub><b>文件管理</b> · 标签页、多视图、回收站与实时预览</sub></td>
    <td align="center"><sub><b>图像查看</b> · 同级目录缩略图、滚轮缩放与设为桌面壁纸</sub></td>
  </tr>
  <tr>
    <td><img src="assets/screenshots/pdf-viewer.webp" alt="PDF 阅读" /></td>
    <td><img src="assets/screenshots/media-player.webp" alt="媒体播放" /></td>
  </tr>
  <tr>
    <td align="center"><sub><b>PDF 阅读</b> · 纯 Rust 渲染，逐页懒加载</sub></td>
    <td align="center"><sub><b>媒体播放</b> · mpv 内核，硬件解码优先，一键切换软解</sub></td>
  </tr>
  <tr>
    <td><img src="assets/screenshots/markdown-light.webp" alt="Markdown 阅读" /></td>
    <td><img src="assets/screenshots/markdown-dark.webp" alt="Markdown 暗黑主题" /></td>
  </tr>
  <tr>
    <td align="center"><sub><b>Markdown</b> · 大纲、阅读 / 编辑 / 分栏实时预览，支持图片渲染</sub></td>
    <td align="center"><sub><b>多主题</b> · 默认 Quiet Focus 浅色（GitHub Light 预设），另有暖纸、Solarized 与 6 套深色预设</sub></td>
  </tr>
  <tr>
    <td><img src="assets/screenshots/archive.webp" alt="压缩包浏览" /></td>
    <td><img src="assets/screenshots/office.webp" alt="Office 预览" /></td>
  </tr>
  <tr>
    <td align="center"><sub><b>压缩包</b> · 目录层级浏览、密码加密 / 解压与安全校验</sub></td>
    <td align="center"><sub><b>Office 查看</b> · Rust 版 MarkItDown 引擎，DOCX / XLSX / PPTX 转 Markdown（含图片），可拖选复制</sub></td>
  </tr>
  <tr>
    <td><img src="assets/screenshots/download.webp" alt="下载" /></td>
    <td><img src="assets/screenshots/settings.webp" alt="功能开关" /></td>
  </tr>
  <tr>
    <td align="center"><sub><b>下载</b> · 断点续传、并发与限速，种子文件可勾选部分下载</sub></td>
    <td align="center"><sub><b>功能开关</b> · 每个能力独立开关与配置，修改即时生效</sub></td>
  </tr>
  <tr>
    <td><img src="assets/screenshots/browser.webp" alt="浏览器起始页" /></td>
    <td><img src="assets/screenshots/more-menu.webp" alt="更多功能" /></td>
  </tr>
  <tr>
    <td align="center"><sub><b>浏览器</b> · WebView2 多标签精简浏览器，Quiet Focus 起始页与快捷卡片</sub></td>
    <td align="center"><sub><b>更多功能</b> · 下载 / 浏览器 / 小程序 / 剪贴板 / 系统监控 / 桌面整理 / 软件推荐 / 记事本 / AI 对话 / 系统清理</sub></td>
  </tr>
</table>


## AI 对话

> 独立右侧停靠 · 工具调用与授权 · Markdown 富渲染 · 本地路径点击直开 · 会话导出

AI 对话是 omall 的全局智能入口：既能以标签页形式留在主窗体中，也可以点击「停靠右侧」变成吸附在主窗体右侧的独立窗口，随主窗体移动与缩放；两种形态共享同一份会话、工具权限与流式输出，随时可通过「回到主窗体」收回并重新添加 AI 标签页。所有 omall 能力均已命令化开放给 AI，每个命令须在权限卡中由用户确认后执行。

<table>
  <tr>
    <td width="64%"><img src="assets/screenshots/ai-dock-files.webp" alt="AI 对话吸附在主窗体右侧并返回结构化演示结果" /></td>
    <td width="36%"><img src="assets/screenshots/ai-dock-side.webp" alt="AI 对话独立窗口详情：富文本、表格、代码复制与可点击路径" /></td>
  </tr>
  <tr>
    <td align="center"><sub><b>右侧吸附停靠</b> · 与文件管理并列运行，工具调用后返回可点击本地路径、表格与代码块</sub></td>
    <td align="center"><sub><b>独立窗口详情</b> · 可折叠工具卡片、富文本渲染、表格 / 代码复制与路径直开</sub></td>
  </tr>
</table>

### 能力图谱

```mermaid
flowchart LR
    U["用户输入 / 快捷提问"] --> C["会话历史 · 流式输出"]
    C --> M["模型接入<br/>OpenAI 兼容 / Anthropic / Gemini"]
    M -->|文本 · 代码 · 图表| R["Markdown 富渲染<br/>代码高亮/复制 · 表格复制 · 链接与路径"]
    M -->|工具调用| T["工具调用卡片<br/>执行中 / 成功 / 失败 · 可折叠"]
    T --> P{"权限卡确认"}
    P -->|允许一次 / 本会话 / 始终允许| X["主窗体执行命令<br/>文件 · 媒体 · 下载 · 笔记 · 桌面 · 系统"]
    P -->|拒绝| D["返回拒绝结果并继续对话"]
    X --> T
    R --> V["主窗体 AI 标签页"]
    R --> W["右侧吸附独立窗口<br/>随主窗体移动/缩放"]
    W <-->|同一会话 · 回到主窗体新增标签| V
```

| 能力 | 说明 |
| --- | --- |
| **双窗口形态** | 主窗体标签页 / 右侧吸附独立窗口；独立窗口按外框跟随主窗体移动与缩放，可随时收回主窗体并恢复 AI 标签页 |
| **模型与流式** | OpenAI 兼容（OpenAI / DeepSeek / Qwen / Ollama / OpenRouter 等）、Anthropic、Gemini 三种主流格式，SSE 流式输出、停止生成与智能底部跟随 |
| **工具调用** | 文件、图片/PDF、文本、Markdown、Office、压缩包、媒体、下载、笔记、剪贴板、桌面整理、浏览器、小程序、系统清理与设置等能力全部命令化；支持允许一次 / 本会话 / 始终允许 / 拒绝授权卡；只读工具整类放行，写入 / 外部 / 破坏性逐次确认 |
| **轮次与后台工具** | 单条消息默认最多 8 轮工具调用（可在 设置 → AI 对话 → 工具与授权 调整为 1–32），达到上限后最后一次请求不带工具直接收尾；文件搜索、列目录等耗时只读工具在后台线程执行，可点击停止取消，不阻塞界面 |
| **AI 生成规则** | 清理页工具栏一键把当前磁盘占用摘要与现有规则交给 AI，由 AI 用现有工具分析大目录、写入 / 调整 `rules.user.json` 并热重载、重新分析 |
| **富文本渲染** | Markdown 标题、列表、引用、代码高亮、代码块复制、表格渲染与复制表格、Markdown 图片、任务列表等 |
| **路径与链接** | 自动识别 HTTP/HTTPS 链接、本地绝对路径、UNC 网络路径与 file:// 链接；文件/目录路径渲染为可点击链接，点击交由系统默认程序或系统文件管理器打开，不存在路径保持普通文本 |
| **工具结果卡片** | 工具调用默认折叠为一行摘要，展开后结构化展示文件/搜索列表（图标、大小、路径、点击打开、复制路径）、搜索命中、哈希清单、完整性测试、差异补丁（增删着色）与 JSON 结果 |
| **会话操作** | 新对话、复制消息、复制工具结果、重新生成、导出当前会话为 Markdown；界面文案支持中英文 |
| **配置与安全** | 服务地址、模型与 API Key 在 设置 → AI 对话 配置并支持测试连接；API Key 使用 Windows DPAPI 加密保存，不写入 settings.json；仅允许打开存在的本地路径与 http/https 链接 |

## 核心能力

### 文件与阅读

- **文件管理**：Arke 风格整屏布局，左侧主页 / 直达（下载、图片、文档、桌面）/ 收藏夹 / 回收站 / 此电脑 / 标签页，主页内展示此电脑与网络（映射驱动器与 Windows 网络位置，可刷新发现）；收藏夹支持在文件列表右键文件或文件夹加入 / 移除，并展示在地址栏下拉框中；支持详细信息、列表、图标、分栏与照片视图，图片直接显示缩略图，视频显示系统缩略图，快捷方式 / 安装包 / 可执行文件等读取 Windows 资源管理器图标；支持多选、批量复制移动、重命名、移入回收站、实时搜索、隐藏文件切换、Ctrl+滚轮缩放、自动刷新与右侧预览（图片 / 文本 / DOCX）；右键菜单可在设置中逐项开关，支持自定义背景图片与不透明度；超大目录与 Windows 网络位置采用分批加载、边读取边显示，不再等待整个目录枚举完成，网络路径同时关闭周期性轮询刷新。
- **文件搜索与 Everything**：搜索支持当前文件夹 / 子文件夹 / 此电脑，以及 `type:`、`ext:`、`size:`、`dm:`、`file:`、`folder:`、`content:`、通配符和 `folder\name` 路径限定。本地存在匹配位数的 `Everything64.dll` / `Everything32.dll` 时优先通过 Everything SDK 查询，自动从程序目录、PATH、Program Files、LocalAppData 与注册表定位，也可用 `OMALL_EVERYTHING_DLL` 指定；DLL 缺失、Everything 未运行或 `content:` 内容搜索时回退内置文件系统遍历。标准 Everything 安装包不一定附带 SDK DLL。
- **图像 / PDF**：支持 png / jpg / jpeg / jfif / gif / webp / bmp 与 PDF 页面；自动扫描同级目录生成缩略图。GIF 使用流式有界解码，只保留当前帧与少量缓冲帧，长动图内存占用稳定。图片滚轮可设为缩放或上一张 / 下一张；PDF 默认滚轮翻页、`Ctrl+滚轮` 缩放，放大后左键拖拽平移；支持旋转、适应窗口与设为桌面壁纸。
- **文本 / Markdown**：小文件全高编辑与实时行 / 列统计；≥1 MB 自动进入只读极速模式（内存映射 + 稀疏行索引），大文件打开不卡死；支持 JSON 一键格式化（保留键顺序与字符串转义、2 空格缩进并写回原文件），JSON 有独立只读阈值（默认 512 KB，可在设置调整），大 JSON 走内存映射虚拟列表避免卡顿。Markdown 提供大纲、阅读 / 编辑 / 分栏实时预览、编辑工具栏与衬线排版，分栏模式可拖动中间分隔条调整两侧比例，支持 `![alt](src)` 与 HTML `<img src="...">` 图片渲染（相对 / 绝对路径、`file://`、`data:` base64 与 http(s) 链接）。
- **记事本**：Obsidian 风格 Markdown 记事本，数据保存在 `%APPDATA%\omall\notes`；左侧层级目录树支持新建、重命名、删除、展开折叠，内部与外部 `.md` 文件可拖拽移动 / 导入；编辑区提供 Markdown 格式工具栏、编辑 / 分栏 / 预览模式、可开关的目录大纲与实时自动保存。
- **Office 查看**：双击 doc / docx / xls / xlsx / ppt / pptx 进入独立查看页；内置纯 Rust 版 MarkItDown 转换引擎（不调用 Office / COM），统一把文档转为 Markdown 后预览：DOCX 保留标题 / 段落 / 列表 / 表格 / 粗斜体与内嵌图片，XLSX 转换全部工作表表格与绘图图片，PPTX 转换多页文字 / 表格与图片；预览内容支持鼠标拖选与 `Ctrl+C` 复制，也可交给本机 Office 编辑。
- **压缩包**：支持 zip（含 jar/apk/whl/nupkg/epub 等常见 ZIP 后缀与 `.zip.001`/`.z01` 分卷）/ 7z / rar / tar / tar.gz / tar.xz / tar.zst / tar.bz2 / tar.lz4 与单文件 gz / xz / zst / bz2 / lz4，以及 CAB / ISO9660 / DEB(AR) / CPIO / RPM 只读浏览与解压；支持魔数优先识别改后缀与 SFX 包。新建支持 ZIP / RAR / 7Z / TAR 系列 / 单流压缩（仅 ZIP 与 RAR 支持密码，ZIP 为 AES-256、RAR 为 RAR5 AES-256）；支持 ZIP 多文件并行压缩与并行解压、分卷读取、ZIP 内 add/remove/rename、压缩包格式转换。预览支持共享图片解码链路（限 4 MiB）、二进制 Hex 预览（前 4 KiB）与嵌套压缩包条目预览；提供包内文本 grep、完整性 test、SHA-256/SHA-1/CRC32 哈希清单、压缩包 diff（文本附 unified patch），AI 工具均可调用。安全上限外置在 `%APPDATA%\omallrchive_limits.json`（默认 100 万条目、32 GiB 单文件、64 GiB 总量，默认不做压缩比硬拒绝）；保留路径穿越 / 重复路径 / 保留设备名 / ADS 拒绝与目标目录 Junction/符号链接/Reparse Point 防护；文件名与文本统一走编码探针。
- **媒体播放**：基于 mpv / libmpv 全格式解码，硬件解码优先，可在播放中切换软解；支持外挂字幕、0.5x–2.0x 倍速、音量记忆与 Win32 真全屏（无边框覆盖整屏，F11 / Esc 退出）；缺失 `libmpv-2.dll` 时可在错误页从公开开源渠道下载驱动。

### 获取与系统集成

- **下载**：HTTP Range 分片、断点续传、磁力 / `.torrent`、m3u8 / HLS（AES-128 与 fMP4），全局限速，暂停 / 继续 / 移除 / 删文件；磁力 / 种子在元数据就绪后可勾选部分文件下载，已完成任务可双击定位到文件管理。入口位于文件管理左下角「更多功能」弹窗。
- **更多功能**：文件管理侧栏「设置」上方提供「更多功能」入口，以固定网格弹窗集中展示下载、浏览器、小程序、剪贴板、系统监控、桌面整理、软件推荐、记事本、AI 对话与系统清理等工具。
- **浏览器**：基于系统 WebView2 的精简独立弹窗浏览器，支持多网页标签、地址栏输入网址或搜索、前进后退与刷新；起始页采用 Quiet Focus 居中搜索框与 4×2 快捷卡片布局，优先展示收藏夹卡片，并随深浅主题切换；可在浏览器设置中把当前页设为主页、打开主页或清除主页，新标签页自动进入主页；默认隐藏滚动条，标签页与最小化 / 最大化 / 关闭按钮集成在同一标题栏，标题栏可拖动。
- **小程序**：本质是静态 HTML + JS 小应用，复用系统 WebView2 作为内容区，并在标题栏右侧提供仿微信小程序的「⋯ / − / ◎」胶囊按钮与收起菜单。内置「编程工具集」共 21 项本地工具：JSON 校验 / 格式化 / 压缩 / 排序 / 转义、文本对比、Base64 / URL / HTML 实体 / Unicode / Hex 编解码、MD5 / SHA 哈希、HMAC 签名、AES-256-GCM 加解密、JWT 解码、ROT13 / 凯撒密码、摩斯电码、时间戳转换、UUID 生成、随机字符串 / 密码、正则测试、命名 / 大小写转换、文本统计、进制转换与颜色值转换；全部在本地执行，支持复制、清空与工具搜索。自定义小程序放入 `%APPDATA%\omall\miniapps\<名称>\index.html`（可选 `manifest.json`）即可出现在启动页。
- **剪贴板**：本地剪贴板历史，自动记录文本、链接、图片与文件列表，支持搜索、置顶、删除与一键复制回剪贴板；完整遵守 Windows 隐私排除格式，历史与图片保存在 `%APPDATA%\omall\clipboard`；可在下载设置中开启剪贴板监听，自动识别可下载资源并弹出确认。
- **软件推荐**：精选近期值得关注的轻量原生 Windows 软件清单（当前含 ibisOffice、Argus、LightC、DBX、Electerm、Arke），展示版本、许可证、Star 数与分类信息，支持一键打开项目主页或下载最新 Windows 安装包。
- **桌面整理（插件）**：原生复刻 PecoFence 功能域的透明玻璃栅栏，将 Windows 桌面图标收纳进栅栏管理；支持虚拟栅栏、文件夹门户、智能栅栏、自动整理规则、多选 / 右键 / 重命名 / 撤销、图标与详情视图、栏间拖拽、独立栅栏与标签页合并（标签拖拽排序、拖出拆分为独立栅栏）、布局快照与每日备份、导入导出；显示栅栏期间自动隐藏 Windows 桌面图标，退出或关闭功能时恢复。
- **文件关联**：按功能自由增删扩展名，同一格式被多个功能占用时拒绝并提示冲突；注册 Windows 默认应用能力与资源管理器右键菜单（查看 / 编辑 / 播放 / 解压）；文本 / Markdown / Office / 压缩包 / 媒体 / 下载使用带格式小标的内嵌图标，图片不写默认图标，交由系统缩略图预览。
- **接管系统文件夹（参考 Arke）**：设置 → 文件关联中可开启「用 omall 打开文件夹」，在当前用户 `HKCU\Software\Classes` 接管 `Folder` 的 `open / explore / opennewwindow` 动词与首页 CLSID 保护项，开启前备份原值、关闭时精确还原；可选「Win+E 也打开 omall」；虚拟 shell 路径自动转交资源管理器；不写 HKLM、不需要管理员权限，`omall.exe --restore-explorer` 可随时恢复。
- **单窗口标签**：在文件管理中双击已绑定格式，会在当前窗口新增功能标签页；外部再次启动（资源管理器双击文件 / 命令行）通过单实例命名管道转发到已有窗口，不再弹出多个 omall 窗口；标签支持拖拽排序、关闭与文本状态保留；关闭最后一个标签会自动回到文件管理。
- **AI 对话（插件）**：重新设计聊天界面（统一标题栏、模型/状态指示、快捷提问与工具授权卡），支持 OpenAI 兼容（OpenAI / DeepSeek / Qwen / Ollama / OpenRouter 等）、Anthropic 与 Gemini 三种主流格式，流式输出；支持「停靠右侧」为吸附式独立窗口，随主窗体移动与缩放，并可随时「回到主窗体」继续同一会话，工具调用仍由主窗体执行并在独立窗口中同步授权。回复支持 Markdown、代码高亮与代码块/表格复制、表格、Web/本地文件路径自动识别并点击在系统打开；工具调用以可折叠卡片展示，文件/搜索结果、哈希清单、差异补丁与 JSON 结果按结构化内容渲染；支持消息复制、重新生成、导出 Markdown 会话与智能底部跟随。服务地址、模型与 API Key 在 设置 → AI 对话 配置，支持「测试连接」；Key 使用 Windows DPAPI 加密保存在本机，不写入 settings.json。工具授权支持只读工具整类放行（「本会话允许」放行本会话全部只读工具，「始终允许」持久开启只读自动允许，写入 / 外部 / 破坏性操作仍需逐次确认）；单条消息默认最多 8 轮工具调用（可在 设置 → AI 对话 → 工具与授权 调整为 1–32），达到上限后最后一次请求不再附带工具，由模型基于已有结果收尾；文件搜索、列目录等耗时只读工具在后台线程执行并支持停止取消，不阻塞界面。
- **系统清理（插件）**：面向当前用户、无需管理员权限的磁盘空间分析与清理。进入后先勾选盘符再「开始扫描」，以目录为粒度的工作队列多线程并行遍历（跳过符号链接与重解析点），在空间图中按「面积 = 占用空间」展示多盘合并的嵌套树图；支持单击选中、双击文件夹按需继续向下扫描并进入（面包屑、层级 1–6、可用空间显隐），右键「问 AI：这个能清理吗」，右侧详情栏展示占磁盘比例、最近修改与最大子项。点「分析清理」后按可删除目录规则（schema v2）读取实际文件系统，生成按置信度排序（安全 → 低风险 → 中等 → 需谨慎）的清理清单，展示关联软件、路径、文件数与删除影响；支持按置信度筛选、默认勾选安全 / 低风险、清理前二次确认。清理默认按条目分流：可重建缓存永久删除立即释放空间，个人文件类（安装包、卸载残留等）移入回收站，也可在确认弹窗整单切换为全部回收站或全部永久删除；被占用的文件自动跳过并报告。规则支持三层覆盖（内置 `plugins/clean/rules.json` → 在线缓存 `rules.cache.json` → 用户覆盖 `rules.user.json`）、文件变化热重载与逐条启停；工具栏「AI 生成规则」会把当前磁盘占用摘要与现有规则交给 AI，由 AI 通过现有工具分析本机大目录、写入 / 调整用户规则并热重载分析。清理能力同时开放为 13 个 `clean.*` AI 工具（选盘 / 扫描 / 空间图 / 分析 / 清单 / 详情 / 勾选 / 计划 / 执行 / 规则热重载）。
- **系统监控（插件）**：包含「端口占用」「系统信息」两个页签。「端口占用」模仿 Argus Network 页列出各进程监听的 TCP 监听与 UDP 绑定端口、连接状态、本地 / 远程地址与 PID，支持切换已连接 / 全部、协议筛选、搜索、表头排序与每 2 秒后台刷新；「系统信息」按主流 Rust 系统信息工具（sysinfo / macchina / fastfetch）的信息维度，展示操作系统与运行环境、处理器（核心/频率/缓存）、内存与页面文件、主板与 BIOS 固件、显卡、磁盘（文件系统/容量/型号/总线）、网络适配器（MAC/IP/速率）与显示器；全部使用标准用户权限与只读注册表，无需管理员。设置中同时集成原任务栏监控（CPU / 内存 / 网速实时读数、独立子开关、刷新间隔、字体与颜色），不再单独作为功能卡片；关闭功能或离开页面后停止采集。
- **截图与录屏**：系统级全局快捷键，默认 `Ctrl+Alt+A` 截图、`Ctrl+Alt+R` 录屏（被其他软件占用时自动改用备选组合并在设置页显示生效键），可在 设置 → 快捷键 修改热键、开关、保存目录、录制帧率与码率并查看注册状态。截图框选区域后支持矩形、箭头、文字、打码（马赛克）与涂黑标注，标注直接改写像素、原始细节不保留；回车或「完成」保存 PNG 并复制到剪贴板，`Esc` 取消、`Ctrl+Z` 撤销。录屏框选区域后 GDI 逐帧抓取，经 `windows-capture` 内置 Media Foundation 编码为 H.264 MP4（不依赖外部 FFmpeg），并在选区旁显示录制计时浮条，可点浮条「停止」或再次按热键停止，结束后短暂显示保存结果。文件默认保存到 `图片\omall`。
- **设置中心**：双栏分组导航 + 搜索框 + 卡片式设置行 + 页级重置。常规页包含关闭行为、开机自启（写入当前用户 `Run` 项）、配置目录 / 文件历史 / 缩略图缓存清理、设置导出导入与全部恢复默认；外观页整合主题缩略预览（默认 Quiet Focus 浅色 / 深色，含跟随系统深浅）、强调色预设 / 自定义、系统字体搜索 / 字体文件 / 字号与预览、界面缩放 80%–125%、列表密度与文件管理背景图；快捷键页配置全局截图 / 录屏热键、保存目录与录制参数；主题支持全局自定义样式注入（JSON 覆盖全局样式 token）；功能开关页保留各功能独立开关、布局宽度、文件历史应用范围、右键菜单勾选与按功能样式注入。
- **界面语言**：支持简体中文、繁體中文、English 与「跟随系统」，切换后即时应用到所有窗口；繁体通过 Windows `LCMapStringEx` 转换，未收录的底层运行时错误保留原文兜底。
- **检查更新 / 自动更新**：关于与更新页在后台通过 GitHub Releases 检查新版本，支持立即检查、自动检查开关、6 / 24 / 72 小时频率、忽略版本、更新日志与打开发布页；开启「自动更新」后会后台下载 `omall.exe` 并校验 GitHub 资产摘要中的 SHA-256，退出程序时由 helper 备份旧 exe、替换新版本并在新版本启动失败时回滚；程序目录不可写时回退为手动下载。

## 快速开始

### 使用发布版

1. 从 [Releases](https://github.com/fyh386/Omall/releases) 下载最新的 `omall.exe`（或 `YYYYMMDD_omall-vX.Y.Z-win64.zip` 发布包）并放到任意目录。
2. 将 `libmpv-2.dll` 放在 `omall.exe` 同目录，或通过 `OMALL_MPV_DLL` 指定路径（不使用媒体播放时可跳过）。
3. 双击 `omall.exe` 默认打开文件管理；`plugins/` 与界面资源已内嵌进 exe，无需额外复制。

```bat
omall.exe                               :: 文件管理（默认）
omall.exe D:\downloads                  :: 直接打开目录
omall.exe D:\pictures\photo.png         :: 图像查看
omall.exe D:\docs\manual.pdf            :: PDF 页面渲染
omall.exe D:\notes\readme.md            :: Markdown
omall.exe D:\logs\app.log               :: 文本编辑器
omall.exe D:\video\demo.mp4             :: 媒体播放
omall.exe D:\downloads\demo.torrent     :: 下载
```

> **环境要求**：Windows 10 / 11 x64，无需 .NET；主界面不使用 WebView2，浏览器与小程序依赖系统 WebView2 Runtime（Windows 11 已内置，Windows 10 通常已预装）。
>
> **Everything 搜索（可选）**：将匹配位数的 `Everything64.dll` / `Everything32.dll` 放在 `omall.exe` 同目录、PATH 或 Everything 安装目录即可自动启用；也可通过 `OMALL_EVERYTHING_DLL` 指定 DLL / 目录。标准 Everything 安装包不保证自带 SDK DLL；DLL 缺失或 Everything 未运行时自动使用内置搜索。
>
> **其他环境变量**：`OMALL_MPV_DLL` 指定 `libmpv-2.dll`；`OMALL_MPV_DRIVER_URL` 覆盖媒体驱动下载地址；`OMALL_UPDATE_API_URL` 覆盖更新检查接口（默认 GitHub Releases API）。
>
> **数据位置**：设置保存在 `%APPDATA%\omall\settings.json`，记事本保存在 `%APPDATA%\omall\notes`，剪贴板历史与图片保存在 `%APPDATA%\omall\clipboard`，自定义小程序位于 `%APPDATA%\omall\miniapps`（内置小程序运行缓存位于 `%APPDATA%\omall\miniapp_cache`），AI Key 加密保存在 `%APPDATA%\omall\ai_key.dat`，截图与录屏默认保存在 `%USERPROFILE%\Pictures\omall`（可在 设置 → 快捷键 修改）；压缩包安全限额配置位于 `%APPDATA%\omall\archive_limits.json`（首次运行自动生成默认值）；文件历史默认在程序同级 `history.json`（不可写时回退 `%APPDATA%\omall`）；下载任务记录保存在程序同级 `downloads.json`（回退 `%APPDATA%\omall`）；磁盘清理用户规则与在线规则缓存位于 `%APPDATA%\omall\clean\rules.user.json` 与 `rules.cache.json`，AI 工具开关 / 写入目录 / 轮次在 `%APPDATA%\omall\ai_tools.json`，工具授权白名单在 `%APPDATA%\omall\ai_permissions.json`。

### 从源码构建

```bash
# Rust 1.100+（x86_64-pc-windows-msvc）
# 发布构建映射构建机路径，避免用户名/本机目录进入 exe 的 panic 信息
RUSTFLAGS="--remap-path-prefix=$USERPROFILE=.cargo-home" cargo build --release
# 产物：target/release/omall.exe

cargo test --bin omall                      # 单元测试
OMALL_MPV_DLL=/path/to/libmpv-2.dll cargo test media   # 可选：真实媒体解码验证
```

发布包额外附带 `libmpv-2.dll`；它不嵌入 exe，以控制主程序体积与许可证边界。

### 常用快捷键

| 场景 | 快捷键 |
| --- | --- |
| 全局截图 / 全局录屏（默认，可在设置修改） | `Ctrl+Alt+A` / `Ctrl+Alt+R` |
| 新建 / 关闭 / 切换标签 | `Ctrl+T` / `Ctrl+W` / `Ctrl+Tab` |
| 当前目录搜索 | `Ctrl+F` |
| 显示隐藏文件 | `Ctrl+H` |
| 全选 / 重命名 | `Ctrl+A` / `F2` |
| 图片上一张 / 下一张 | `←` / `→` |
| 截图标注：撤销 / 完成 / 取消 | `Ctrl+Z` / `Enter` / `Esc` |

## 插件模型

一个功能只写 `manifest.json`，宿主负责文件路由、工具栏、状态栏与界面渲染：

```json
{
  "id": "omall.viewer.image",
  "name": "图像查看",
  "file_bindings": [
    { "extensions": ["png", "jpg", "jpeg", "gif", "webp", "bmp"], "view": "main", "priority": 100 }
  ],
  "commands": [
    { "id": "image.open", "title": "打开图片" },
    { "id": "image.zoom_in", "title": "放大" },
    { "id": "image.rotate", "title": "向右旋转" }
  ],
  "menus": [
    { "slot": "viewer.toolbar", "items": ["image.open", "image.prev", "image.next", "image.zoom_in", "image.rotate", "image.fit"] }
  ],
  "views": {
    "main": {
      "style": { "surface": "light", "accent": "#b45309" },
      "layout": {
        "type": "stack",
        "children": [
          { "type": "toolbar", "slot": "viewer.toolbar" },
          { "type": "image_viewport", "props": { "fit": "contain" } },
          { "type": "status_bar", "fields": ["dimensions", "size", "zoom", "index"] }
        ]
      }
    }
  }
}
```

- `file_bindings` 是文件路由的唯一来源；
- `commands` / `menus` 决定工具栏按钮与顺序；
- `views.*.layout` 描述组件树，`style` 提供该视图的配色 token。

## 技术栈

| 层 | 选型 |
| --- | --- |
| 语言 / 构建 | Rust 2024、Cargo，Windows x64 MSVC |
| 界面 | GPUI / `gpui-kit`，原生 GPU 绘制，不打包 Chromium / Electron；仅浏览器与小程序复用系统 WebView2 |
| 浏览器 / 小程序 | 系统 WebView2（`wry`）；小程序为本地静态 HTML + JS，编程工具集使用 WebCrypto 在本地加解密 |
| 多语言 | 内置简体中文 / English 文案表，繁體中文通过 Win32 `LCMapStringEx` 转换，支持跟随系统 |
| 媒体 | mpv / libmpv（动态加载，软件渲染输出 BGRA 帧） |
| 文档 | `docx`、纯 Rust DOCX / XLSX / PPTX 解析与 Markdown 转换 |
| 图像 / PDF | `image`（GIF 有界流式解码）、`hayro`（PDF 渲染） |
| 压缩 | `zip`、`sevenz-rust2`、`rar-rs`、`tar`、`flate2`、`lzma-rust2`、`ruzstd`、`bzip2-rs` |
| 下载 | `reqwest`、`tokio`、`rustls`、`librqbit`、AES-CBC |
| AI 对话 | OpenAI 兼容 / Anthropic / Gemini SSE、连接测试、Windows DPAPI Key 加密 |
| 搜索 | Everything SDK 动态加载（本地 DLL 可用时）+ 内置文件系统遍历回退 |
| 更新 / 启动 | GitHub Releases API（`reqwest`）、当前用户 `HKCU\...\Run` 开机自启 |
| 系统清理 | 选盘并行扫描（目录粒度共享队列、5 层 / 12 万节点预算）、Squarify 嵌套空间图与双击按需深入扫描、规则匹配（contents / whitelist_dirs / glob_files）、置信度排序、回收站 / 永久删除分流（无需管理员权限） |
| 系统集成 | `windows-sys`、`winreg`、Windows Shell / 文件关联 / 命名管道单实例 / Win32 真全屏 / 任务栏监控 |
| 截图 / 录屏 | GDI 虚拟屏幕抓取、`RegisterHotKey` 全局热键、`windows-capture` Media Foundation H.264 MP4 编码 |

## 项目结构

```text
omall/
├─ plugins/                 # 内置功能声明（唯一配置来源）
│  ├─ files/ image/ text/ markdown/ office/
│  ├─ archive/ media/ download/ ai/
│  ├─ clean/                # 系统清理插件（manifest.json + rules.json schema v2 可删除目录规则）
│  ├─ notes/                # Obsidian 风格 Markdown 记事本插件
│  └─ desktop/ browser/ clipboard/ recommend/ # 桌面整理、浏览器、剪贴板与软件推荐插件
├─ assets/
│  ├─ icons/                # 单色 SVG 图标
│  ├─ miniapps/             # 内置小程序（programmer-tools 编程工具集静态页面）
│  ├─ screenshots/          # README 界面截图
│  ├─ omall*.ico            # 主图标与各格式资源管理器关联图标
│  └─ omall-icon-256.png    # 品牌 PNG
├─ src/
│  ├─ app.rs                # 标题栏、标签、工具菜单、更多功能弹窗与命令分发
│  ├─ settings.rs           # 设置中心壳层（分组导航 / 搜索 / 页头 / 重置）
│  ├─ settings/             # 常规、外观、语言、快捷键、功能开关、关联、AI、插件市场、关于与更新
│  ├─ i18n.rs               # 简中 / 繁中 / English 与跟随系统
│  ├─ theme.rs              # 主题预设、Quiet Focus 配色、语义色、样式与缩放状态
│  ├─ window_frame.rs       # 自定义标题栏窗口边框处理（客户区铺满、去 Win10 黑边）
│  ├─ style_fonts.rs        # 系统字体 / 字体文件加载与全局字体注册
│  ├─ prefs.rs              # 设置持久化、布局、外观、语言、更新与右键菜单偏好
│  ├─ search.rs             # 多范围文件搜索、查询语法与过滤规则
│  ├─ everything.rs         # Everything SDK 动态加载与检索（附原生回退）
│  ├─ folder_handler.rs     # 参考 Arke 的当前用户文件夹接管与注册表备份还原
│  ├─ update.rs             # GitHub Releases 检查、SHA-256 下载校验与退出时替换安装
│  ├─ autostart.rs          # 当前用户开机自启（HKCU Run）
│  ├─ files.rs / history.rs # 文件管理后端与文件历史
│  ├─ clean.rs              # 系统清理门面；src/clean/ 下为 rules / scan / treemap / analyze / cleanup 模块
│  ├─ ai.rs                 # AI 对话请求（三种主流格式 / SSE / DPAPI / 测试连接）
│  ├─ archive.rs            # 压缩包后端
│  ├─ media.rs              # libmpv 播放引擎与驱动下载
│  ├─ taskbar_monitor.rs    # 任务栏 CPU / 内存 / 网络监控
│  ├─ hotkey.rs             # 全局快捷键（RegisterHotKey + 消息线程）
│  ├─ screenshot.rs         # 屏幕抓取、标注合成（矩形 / 箭头 / 文字 / 不可逆马赛克）与 PNG 保存
│  ├─ record.rs             # 选区录制 → Media Foundation H.264 MP4（windows-capture）
│  ├─ tray.rs               # 系统托盘图标与菜单
│  ├─ instance.rs           # 单实例命名管道转发
│  ├─ fullscreen.rs         # Win32 真全屏
│  ├─ large_text.rs         # 大文本内存映射与稀疏索引
│  ├─ download.rs / download/ # HTTP / HLS / BT 下载引擎
│  ├─ office.rs / docx.rs   # 纯 Rust 版 MarkItDown：Office → Markdown 预览引擎（含内嵌图片）
│  ├─ recommend.rs          # 软件推荐清单（版本 / 许可证 / Star / 下载地址）
│  └─ views/                # files / image / text / markdown / office / archive / media / download / ai / clean / notes / browser / miniapp / clipboard / desktop / recommend / overlay（截图选区覆盖层）
├─ _docs/                   # 设计思路与实现说明
└─ _outPut/                 # 本地发布包（不纳入 Git）
```

## 已知限制

<details>
<summary>展开查看各模块当前边界</summary>

- **文件关联**：Windows 10/11 保护系统应用（如「照片」）的 UserChoice，程序无法静默替换；`全部设为默认` 会打开系统「默认应用」设置由用户确认。旧品牌 `OneSoft.*` 关联会在启动时迁移到当前 omall.exe。
- **文件管理**：搜索支持当前文件夹 / 子文件夹 / 此电脑，但本地 Everything SDK 不可用时整机搜索依赖逐目录遍历，速度受磁盘与目录规模影响；`content:` 内容搜索始终使用内置读取逻辑。超大目录与网络位置按批加载，读取期间条目持续追加，完整排序在枚举结束后统一生效；网络路径关闭周期性自动轮询，需手动刷新或重新进入目录。复制 / 移动使用标准文件 API，无系统传输进度窗；重命名为单项；回收站仅枚举本机磁盘；标签页、当前目录与按目录视图记忆跨重启恢复（拆分窗格不恢复）；分栏视图为简化版。右键菜单可逐项隐藏，但不可重排或新增自定义命令。
- **浏览器 / 小程序**：浏览器为精简弹窗式浏览器，不提供扩展、书签同步或完整浏览器能力；浏览器与小程序依赖系统 WebView2 Runtime（缺失时无法显示网页内容）。小程序仅支持本地静态 HTML + JS，不支持原生后端或云端发布；自定义小程序需手动放入 `%APPDATA%\omall\miniapps`，不提供在线商店。Windows 下 WebView2 会覆盖 GPUI 浮层，因此小程序菜单打开时会临时隐藏网页内容再恢复。
- **图像 / PDF**：PDF 逐页渲染但不提供文本选择与搜索；图片双击放大尚未接入。
- **文本 / Markdown**：普通编辑区无行号；≥1 MB 大文件模式只读、按 UTF-8 与 `\n` 建索引，暂不支持大文件内搜索与选区复制；Markdown 图片按原始宽高比自适应展示，暂不支持点击放大。
- **Office**：DOCX 为结构化文本 / 表格 / 内嵌图片预览，不含分页与完整样式；XLSX 最多预览 20 个工作表、每表前 200 行 × 32 列；PPTX 最多 80 页、每页 80 行文字，转换文字 / 表格与图片，不含图表与动画；SVG / WMF / EMF 等非位图图片会跳过；旧版 DOC / XLS / PPT 需交给本机 Office。
- **压缩包**：解压采用有界流式处理，不保留 Unix 权限 / 所有者；加密压缩支持 ZIP（AES-256）与 RAR（RAR5 AES-256），7Z 仅支持带密码解压；RAR 读取支持 RAR4 / RAR5 / RAR7。
- **媒体**：支持加载外挂字幕与 0.5x–2.0x 倍速，记住音量；暂不支持播放列表、多字幕/音轨切换；视频输出长边上限 1920。
- **下载**：HTTP / HLS 支持代理、Cookie 与自定义请求头（BT 不经过该代理）；BT 依赖 DHT / Tracker / 公网 Peer，冷门资源不保证速度；HLS 不支持 DRM 与 SAMPLE-AES；限速为全局预设档位，暂不支持队列并发数与单任务限速。
- **系统清理**：仅扫描当前用户可写目录，不包含需要管理员权限的系统级清理（Windows 更新缓存、Windows.old、Prefs、驱动、注册表与系统 Temp），也不提供 MFT / USN 深度发现，整盘冷扫描依赖目录遍历；初始扫描仅保存最多 5 层、12 万个目录节点，更深或超预算目录在双击时按需重新向下扫描；空间图暂未提供筛选输入框；在线规则自动拉取尚未实装（保留 `rules.cache.json` 层、文件热重载与手动重载），卸载残留、回收站、构建产物与 AI 模型规则需通过用户规则自定义；不清理聊天记录、登录状态与个人文件；被占用的文件自动跳过并报告。
- **剪贴板**：仅保存本机历史，不跨设备同步；遵守 Windows 隐私排除格式，但敏感内容仍会保存在本地 `%APPDATA%\omall\clipboard`，可关闭图片 / 文件记录或调低历史上限。
- **软件推荐**：清单为人工维护的阶段性快照（当前 2026-12-22），版本号、Star 数与下载链接不会在后端自动刷新，实际以各项目 GitHub Releases 为准；下载行为会交由系统浏览器打开安装包地址。
- **AI 对话**：对话仅保存在当前会话内（不落盘）；单条消息默认最多 8 轮工具调用（可在 设置 → AI 对话 → 工具与授权 调整 1–32），达到上限后最后一次请求不带工具、由模型基于已有结果收尾；只读工具可整类放行，写入 / 外部 / 破坏性操作每次仍需手动确认；当前以内置插件方式接入，第三方插件包的运行时安装 / 卸载尚未开放。
- **截图与录屏**：选区在单个显示器内完成，跨显示器拖拽松手可能无法结束框选；打码 / 涂黑标注会计入预览与最终图片像素，撤销后按原图重新合成；录屏仅采集画面，不含麦克风 / 系统声音；H.264 编码依赖系统 Media Foundation 编码器，缺失时会弹出失败提示并在运行日志中报错。
- **设置与更新**：导出设置不包含 DPAPI 加密的 API Key；更新只从 `github.com/fyh386/Omall/releases` 下载，SHA-256 校验通过后才安装，自动更新默认关闭且需要程序目录可写。文件夹接管只写当前用户 `HKCU\Software\Classes`（不写 HKLM、不注册需管理员的 COM 类），任务管理器等管理员程序的「打开文件位置」仍可能由资源管理器处理。
- **界面语言**：简体中文、繁體中文与 English 覆盖主要界面与内置文案；未收录的底层运行时错误信息会保留原文兜底。
- **插件市场**：当前为展示页，第三方插件包的安装 / 卸载尚未开放。

</details>

## 致谢

omall 建立在许多优秀开源项目之上：

- [Zed GPUI](https://github.com/zed-industries/zed/tree/main/crates/gpui) / `gpui-pre` / `gpui-component` / `gpui-kit` —— 原生 GPU 界面框架
- [Ray-lea/Argus](https://github.com/Ray-lea/Argus) —— 视觉 token 与 GPUI 实践参考
- [Koimsurai/Arke](https://github.com/Koimsurai/Arke) —— 文件管理交互与界面基于其源码二次开发
- [voidtools Everything SDK](https://www.voidtools.com/support/everything/sdk/) —— 本地存在 Everything DLL 时用于索引搜索（不随仓库分发 DLL）
- [Erkinbek/bigtext](https://github.com/Erkinbek/bigtext) —— 大文本极速打开与跳转思路
- [Chunyu33/light-c](https://github.com/Chunyu33/light-c) —— 系统清理功能的清理分类与白名单设计参考（按其无管理员权限清理场景独立实现，未复制源码）
- SpaceKnife —— 空间树图展示与「双击按需向下扫描」交互参考（基于参考软件行为独立实现）
- [mpv](https://mpv.io) / [FFmpeg](https://ffmpeg.org) / [shinchiro builds](https://github.com/shinchiro/mpv-winbuild-cmake) —— 媒体内核与 Windows 构建
- [librqbit](https://github.com/ikatson/rqbit) —— 纯 Rust BitTorrent 内核
- [windows-capture](https://github.com/NiiightmareXD/windows-capture) —— 录制使用的 Media Foundation 视频编码器（MIT）
- [hayro](https://crates.io/crates/hayro) —— PDF 页面渲染
- [rar-rs](https://github.com/yjdyamv/rar-rs) —— 纯 Rust RAR 读写与加密（RAR4 / RAR5 / RAR7，BSD-2-Clause）
- `image`、`zip`、`sevenz-rust2`、`rar-rs`、`chardetng` / `encoding_rs`、`pulldown-cmark` 等 Rust 生态库

完整依赖与版本见 [`Cargo.lock`](Cargo.lock)。

设计细节见：

- [`_docs/20261216_omall-设计思路.md`](_docs/20261216_omall-设计思路.md)
- [`_docs/20261216_omall-rust实现说明.md`](_docs/20261216_omall-rust实现说明.md)

## 打赏支持

omall 完全免费开源。如果它帮到了你，欢迎请作者喝杯咖啡——打赏纯属自愿，不影响任何功能的使用。

<table>
  <tr>
    <td align="center" width="50%"><img src="assets/sponsor-wechat.jpg" alt="微信赞赏码" width="240" /><br /><sub>微信赞赏</sub></td>
    <td align="center" width="50%"><img src="assets/sponsor-alipay.jpg" alt="支付宝收款码" width="240" /><br /><sub>支付宝</sub></td>
  </tr>
</table>

感谢每一位使用、反馈、提 Issue、点 Star 与打赏的朋友。

## 开源协议与免责声明

- omall 代码采用 **AGPL-3.0** 开源，详见 [`LICENSE`](LICENSE)。
- 文件管理功能基于 [Koimsurai/Arke](https://github.com/Koimsurai/Arke) 源码二次开发，原作者版权归其所有，同样遵循 AGPL-3.0。
- 发布包附带的 `libmpv-2.dll` 属于 mpv / FFmpeg 构建产物，遵循 **GPL / LGPL**，不适用本仓库的 AGPL-3.0；再分发时请遵守对应许可证。
- 文件管理、压缩解压、删除到回收站、下载、系统清理、批量复制移动等操作会真实修改本机文件或网络数据，使用前请自行备份重要数据。
- 文件关联与默认打开方式会写入当前用户注册表（`HKCU\Software\Classes` 等）；omall 与 Microsoft、Windows、Zed、Arke、Argus、mpv、FFmpeg 等无隶属或赞助关系。
- 下载功能仅提供传输工具，请确保下载内容、来源与用途符合当地法律法规、版权与目标站点条款。

---

<div align="center">
  <sub>omall — 把臃肿的软件，收进一个轻桌面。</sub>
</div>
---

<a id="en"></a>
<div align="center">
  <img src="assets/omall-icon-256.png" width="92" alt="omall" />
  <h1>omall</h1>
  <p><strong>The minimalist all-in-one toolkit for a fresh Windows install</strong><br />
  One entry point for all your small utilities.</p>
  <p>
    <img src="https://img.shields.io/badge/-File%20manager-0969da?style=for-the-badge" alt="File manager" height="28" />
    <img src="https://img.shields.io/badge/-Images%20%2F%20PDF-0969da?style=for-the-badge" alt="Images / PDF" height="28" />
    <img src="https://img.shields.io/badge/-Text%20%2F%20Markdown-0969da?style=for-the-badge" alt="Text / Markdown" height="28" />
    <img src="https://img.shields.io/badge/-Office-1a7f37?style=for-the-badge" alt="Office" height="28" />
    <img src="https://img.shields.io/badge/-Archives-1a7f37?style=for-the-badge" alt="Archives" height="28" />
    <img src="https://img.shields.io/badge/-Audio%20%2F%20Video-1a7f37?style=for-the-badge" alt="Audio / Video" height="28" />
  </p>
  <p>
    <img src="https://img.shields.io/badge/-Downloads-8250df?style=for-the-badge" alt="Downloads" height="28" />
    <img src="https://img.shields.io/badge/-Desktop%20organizer-8250df?style=for-the-badge" alt="Desktop organizer" height="28" />
    <img src="https://img.shields.io/badge/-Notes-8250df?style=for-the-badge" alt="Notes" height="28" />
    <img src="https://img.shields.io/badge/-System%20cleanup-9a6700?style=for-the-badge" alt="System cleanup" height="28" />
    <img src="https://img.shields.io/badge/-AI%20chat-9a6700?style=for-the-badge" alt="AI chat" height="28" />
    <img src="https://img.shields.io/badge/-Screenshot%20%2F%20Recording-9a6700?style=for-the-badge" alt="Screenshot / Recording" height="28" />
  </p>
  <p>
    <img src="https://img.shields.io/badge/-Browser-0969da?style=for-the-badge" alt="Browser" height="28" />
    <img src="https://img.shields.io/badge/-Mini%20Apps-0891b2?style=for-the-badge" alt="Mini Apps" height="28" />
    <img src="https://img.shields.io/badge/-Clipboard-0d9488?style=for-the-badge" alt="Clipboard" height="28" />
    <img src="https://img.shields.io/badge/-Recommendations-d97706?style=for-the-badge" alt="Recommendations" height="28" />
  </p>
  <p><strong>Author: <a href="https://github.com/fangyihang">@fangyihang</a></strong> · Built entirely with deepseek-flash</p>

  <p>
    <a href="#zh">中文</a> ·
    <a href="#en">English</a>
  </p>

  <p>
    <a href="https://omall.top/"><img src="https://img.shields.io/badge/website-omall.top-2f6be6?logo=googlechrome&logoColor=white" alt="Website omall.top" /></a>
    <a href="#quick-start"><img src="https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-0078D4?logo=windows&logoColor=white" alt="Windows 10 / 11" /></a>
    <a href="#build-from-source"><img src="https://img.shields.io/badge/Rust-1.100%2B-orange?logo=rust" alt="Rust 1.100+" /></a>
    <a href="https://github.com/fyh386/Omall/releases/tag/v0.36.0"><img src="https://img.shields.io/badge/version-0.36.0-2ea44f" alt="v0.36.0" /></a>
    <a href="LICENSE"><img src="https://img.shields.io/badge/license-AGPL--3.0-blue" alt="AGPL-3.0 License" /></a>
  </p>

  <p>
    <a href="#screenshots">Screenshots</a> ·
    <a href="#core-capabilities">Core capabilities</a> ·
    <a href="#quick-start">Quick start</a> ·
    <a href="#plugin-model">Plugin model</a> ·
    <a href="#build-from-source">Build from source</a>
  </p>
</div>

<p align="center">
  <img src="assets/screenshots/hero-flow.gif" alt="omall walkthrough: file manager, images / PDF, text / Markdown, Office, archives, media, downloads, notes, cleanup and AI chat" width="100%" />
</p>

omall gathers the scattered image viewers, archive tools, document readers, text editors, browsers, mini apps, clipboard managers, media players and downloaders on Windows into one native window. All formats are associated with the same program, and double-clicking a file switches to the right view automatically. Features you do not need can be turned off, so nothing sits idle or bloats the app.

**Native Rust + GPUI rendering**. The main UI does not use WebView2; only the browser and mini apps reuse the system WebView2. Apart from audio and video playback, you only need a single `omall.exe`.

---

## Why omall

| | |
| --- | --- |
| **One entry point** | File manager, images / PDF, text, Markdown, Office, archives, media, downloads, browser, mini apps, clipboard, desktop organizer and recommendations share the same window, tabs and theme, and are routed automatically by file type. |
| **Native and lightweight** | Rust + GPUI self-drawn UI with no Chromium / Electron bundle; only the browser and mini apps reuse the system WebView2. The main program is about 29 MB, and media support loads `libmpv-2.dll` on demand. |
| **Quiet Focus UI** | Every page shares 13.5px body text, an 8pt spacing rhythm, low-saturation neutrals and a single accent `#2F6BE6`; title bar, sidebar, toolbar, settings, popups and light / dark themes share one visual language, with a 44px title bar / 54px toolbar / 230px sidebar / 38px file row file manager. |
| **Local first** | Files stay on your machine by default. Theme, associations, history and download checkpoints are stored locally; no telemetry is collected. |
| **Declarative plugins** | File bindings, toolbar commands, status-bar fields and UI layout for each feature are declared in `plugins/*/manifest.json`, and rendered by the host. |
| **Everything acceleration** | When a matching `Everything64.dll` / `Everything32.dll` is available locally, file-manager search calls the Everything SDK automatically; otherwise it falls back to the built-in traversal. |
| **Three-language UI** | Simplified Chinese, Traditional Chinese and English, including a Follow System option; settings, menus, feature pages and prompts switch together. |

## Screenshots

<table>
  <tr>
    <td width="50%"><img src="assets/screenshots/files.webp" alt="File manager" /></td>
    <td width="50%"><img src="assets/screenshots/image-viewer.webp" alt="Image viewer" /></td>
  </tr>
  <tr>
    <td align="center"><sub><b>File manager</b> · Tabs, multiple views, recycle bin and live preview</sub></td>
    <td align="center"><sub><b>Image viewer</b> · Thumbnails from the same folder, wheel zoom and set as wallpaper</sub></td>
  </tr>
  <tr>
    <td><img src="assets/screenshots/pdf-viewer.webp" alt="PDF reader" /></td>
    <td><img src="assets/screenshots/media-player.webp" alt="Media player" /></td>
  </tr>
  <tr>
    <td align="center"><sub><b>PDF reader</b> · Pure Rust rendering with lazy page loading</sub></td>
    <td align="center"><sub><b>Media player</b> · mpv core, hardware decoding first, one-click software decoding</sub></td>
  </tr>
  <tr>
    <td><img src="assets/screenshots/markdown-light.webp" alt="Markdown reader" /></td>
    <td><img src="assets/screenshots/markdown-dark.webp" alt="Markdown dark theme" /></td>
  </tr>
  <tr>
    <td align="center"><sub><b>Markdown</b> · Outline, reading / editing / split live preview, image rendering</sub></td>
    <td align="center"><sub><b>Multiple themes</b> · Quiet Focus light by default (GitHub Light preset), plus warm paper, Solarized and six dark presets</sub></td>
  </tr>
  <tr>
    <td><img src="assets/screenshots/archive.webp" alt="Archive browser" /></td>
    <td><img src="assets/screenshots/office.webp" alt="Office preview" /></td>
  </tr>
  <tr>
    <td align="center"><sub><b>Archives</b> · Folder-level browsing, password-protected create / extract and safety checks</sub></td>
    <td align="center"><sub><b>Office viewer</b> · Rust MarkItDown engine; DOCX / XLSX / PPTX to Markdown (with images), selectable and copyable</sub></td>
  </tr>
  <tr>
    <td><img src="assets/screenshots/download.webp" alt="Downloads" /></td>
    <td><img src="assets/screenshots/settings.webp" alt="Feature toggles" /></td>
  </tr>
  <tr>
    <td align="center"><sub><b>Downloads</b> · Resume support, concurrency and speed limits; pick individual files from torrents</sub></td>
    <td align="center"><sub><b>Feature toggles</b> · Independent switches and settings for every capability, applied instantly</sub></td>
  </tr>
  <tr>
    <td><img src="assets/screenshots/browser.webp" alt="Browser start page" /></td>
    <td><img src="assets/screenshots/more-menu.webp" alt="More tools" /></td>
  </tr>
  <tr>
    <td align="center"><sub><b>Browser</b> · Compact WebView2 multi-tab browser with a Quiet Focus start page and quick cards</sub></td>
    <td align="center"><sub><b>More tools</b> · Downloads / Browser / Mini Apps / Clipboard / System monitor / Desktop organizer / Recommendations / Notes / AI Chat / System cleanup</sub></td>
  </tr>
</table>


## AI Chat

> Attached right-side dock · Tool calling and approvals · Rich Markdown rendering · Clickable local paths · Chat export

AI Chat is omall's global intelligent entry point. It can live as a tab in the main window, or click "Dock right" to become an attached separate window that follows the main window when moved or resized. Both forms share the same conversation, tool permissions and streaming output, and "Return to main window" brings the chat back as a tab at any time. Every omall capability is exposed as an AI command, and each command must be confirmed in a permission card before execution.

<table>
  <tr>
    <td width="64%"><img src="assets/screenshots/ai-dock-files.webp" alt="AI Chat attached to the right of the main window returning structured demo results" /></td>
    <td width="36%"><img src="assets/screenshots/ai-dock-side.webp" alt="AI Chat dock details: rich text, tables, code copy and clickable paths" /></td>
  </tr>
  <tr>
    <td align="center"><sub><b>Right-side attached dock</b> · Runs beside the file manager and returns clickable local paths, tables and code blocks</sub></td>
    <td align="center"><sub><b>Dock details</b> · Collapsible tool cards, rich Markdown, table / code copy and clickable paths</sub></td>
  </tr>
</table>

### Capability map

```mermaid
flowchart LR
    U["User input / quick prompts"] --> C["Conversation history · streaming"]
    C --> M["Model providers<br/>OpenAI-compatible / Anthropic / Gemini"]
    M -->|text · code · tables| R["Rich Markdown rendering<br/>code highlight/copy · table copy · links & paths"]
    M -->|tool calls| T["Tool cards<br/>running / success / failed · collapsible"]
    T --> P{"Permission card"}
    P -->|allow once / session / always| X["Execute in main window<br/>files · media · downloads · notes · desktop · system"]
    P -->|deny| D["Return denial and continue chat"]
    X --> T
    R --> V["Main-window AI tab"]
    R --> W["Attached right-side window<br/>follows main move / resize"]
    W <-->|same conversation · return adds tab| V
```

| Capability | Description |
| --- | --- |
| **Two window forms** | Main-window tab or attached right-side window; the side window follows the main window's outer bounds and can return to the main window as a tab at any time |
| **Models and streaming** | OpenAI-compatible providers (OpenAI / DeepSeek / Qwen / Ollama / OpenRouter, etc.), Anthropic and Gemini with SSE streaming, stop generation and smart bottom-follow scrolling |
| **Tool calling** | File manager, images/PDF, text, Markdown, Office, archives, media, downloads, notes, clipboard, desktop organizer, browser, mini apps, system cleanup and settings are all commandized; permission card supports allow once / session / always / deny; read-only tools can be allowed as a class while write / external / destructive tools are confirmed each time |
| **Rich rendering** | Markdown headings, lists, quotes, code highlighting, code-block copy, table rendering and table copy, Markdown images and task lists |
| **Links and paths** | Detects HTTP/HTTPS links, local absolute paths, UNC network paths and file:// links; existing file/directory paths render as clickable links and open with the system default app or Explorer; missing paths stay plain text |
| **Tool result cards** | Tool calls collapse into a one-line summary; expanding shows structured file/search rows (icon, size, path, click to open, copy path), search hits, hash manifests, integrity tests, diff patches (colored additions/removals) and JSON results |
| **Conversation actions** | New chat, copy message, copy tool result, regenerate and export the current conversation as Markdown; UI strings in Chinese and English |
| **Configuration and security** | Endpoint, model and API key are configured in Settings → AI Chat with Test connection; the API key is encrypted with Windows DPAPI and never written to settings.json; only existing local paths and http/https links can be opened |
| **Tool rounds and background tools** | By default a single message may run at most 8 tool rounds (adjustable 1–32 in Settings → AI Chat → Tools & permissions); once the limit is reached the final request carries no tools so the model wraps up from existing results. Slow read-only tools such as file search and directory listing run on a background thread and can be cancelled with Stop without blocking the UI |
| **AI rule generation** | A one-click button in the cleanup toolbar sends the current disk-usage summary and existing rules to AI, which analyses large folders with existing tools, writes / adjusts `rules.user.json`, hot-reloads rules and refreshes cleanup analysis |

## Core capabilities

### Files and reading

- **File manager**: Arke-style full-screen layout with Home / Quick access (Downloads, Pictures, Documents, Desktop) / Favorites / Recycle Bin / This PC / tabs on the left, with This PC and Network (mapped drives and Windows network locations with refreshable discovery) shown on Home. Files and folders can be added to or removed from Favorites from the list context menu and appear in the address bar dropdown. Supports details, list, icons, columns and photo views; images show inline thumbnails, videos use system thumbnails, and shortcuts / installers / executables read their Windows Explorer icons. Includes multi-select, batch copy and move, rename, move to recycle bin, live search, hidden-file toggling, Ctrl+wheel zoom, auto-refresh and a right preview panel (images / text / DOCX). Context menu items can be individually hidden in Settings, and a custom background image with adjustable opacity is supported; very large folders and Windows network locations load in batches and display entries as they are read instead of waiting for the whole enumeration, and periodic polling refresh is disabled for network paths.
- **Search and Everything**: Supports current folder / subfolders / This PC scopes, plus `type:`, `ext:`, `size:`, `dm:`, `file:`, `folder:`, `content:`, wildcards and the `folder\name` qualifier. When a matching `Everything64.dll` / `Everything32.dll` is available locally, search uses the Everything SDK, discovered from the app directory, PATH, Program Files, LocalAppData and the registry, or explicitly via `OMALL_EVERYTHING_DLL`. Missing DLLs, a stopped Everything process or `content:` searches fall back to the built-in filesystem traversal. Standard Everything installers do not always include the SDK DLL.
- **Images / PDF**: Supports png / jpg / jpeg / jfif / gif / webp / bmp and PDF pages. The viewer scans the same folder for thumbnails. GIFs use bounded streaming decoding that keeps only the current frame and a small buffer, so long animations stay memory-stable. Images can use the wheel for zoom or previous / next; PDF defaults to wheel page turns, `Ctrl+wheel` zoom and left-drag panning when zoomed. Rotation, fit-to-window and set-as-wallpaper are supported.
- **Text / Markdown**: Full-height editing with live line and column counts for small files. Files of 1 MB or larger automatically switch to a read-only speed mode (memory mapping + sparse line index) so large files do not freeze the app. JSON files can be formatted in one click (preserving key order and string escapes, 2-space indentation, saved back to the file), with a separate JSON read-only threshold (default 512 KB, configurable in Settings) and memory-mapped virtual rendering for large JSON. Markdown offers an outline, reading / editing / split live preview, an editing toolbar and serif typography; the split divider can be dragged to resize both panes, and it renders images from both `![alt](src)` and HTML `<img src="...">` (relative / absolute paths, `file://`, `data:` base64 and http(s) links).
- **Notes**: Obsidian-style Markdown notes stored in `%APPDATA%\omall\notes`. The left hierarchy tree supports creating, renaming, deleting, expanding and collapsing; internal and external `.md` files can be dragged to move or import. The editor provides a Markdown formatting toolbar, edit / split / preview modes, an optional outline and live auto-save.
- **Office viewer**: Double-click doc / docx / xls / xlsx / ppt / pptx to open a dedicated viewer. The built-in pure Rust MarkItDown conversion engine (no Office / COM) converts documents to Markdown for preview: DOCX keeps headings, paragraphs, lists, tables, bold / italic text and embedded images; XLSX converts every worksheet table and drawing image; PPTX converts text, tables and images across pages. Preview content supports mouse selection and `Ctrl+C`, and can also be handed to the local Office installation for editing.
- **Archives**: zip (including common ZIP aliases such as jar/apk/whl/nupkg/epub and `.zip.001` / `.z01` split volumes) / 7z / rar / tar / tar.gz / tar.xz / tar.zst / tar.bz2 / tar.lz4 and single-file gz / xz / zst / bz2 / lz4, plus read-only CAB / ISO9660 / DEB(AR) / CPIO / RPM browsing and extraction; magic-byte detection handles renamed suffixes and SFX archives. Creation supports ZIP / RAR / 7Z / TAR variants / single-stream compression (only ZIP and RAR accept passwords: ZIP uses AES-256, RAR uses RAR5 AES-256). Includes multi-threaded ZIP create and extraction, split-volume reading, ZIP add/remove/rename and archive format conversion. Previews reuse the shared image decoder (4 MiB cap), binary hex preview (first 4 KiB) and nested archive entry previews; built-in grep, integrity test, SHA-256/SHA-1/CRC32 hash manifests and archive diff (text entries include a unified patch) are also exposed to AI tools. Safety limits live in `%APPDATA%\omallrchive_limits.json` (defaults: 1,000,000 entries, 32 GiB per file, 64 GiB total, no hard ratio rejection); path traversal / duplicate paths / reserved device names / ADS and destination junction, symlink and reparse-point guards remain enforced; file names and text share the global encoding probe.
- **Media playback**: Full-format decoding based on mpv / libmpv, with hardware decoding preferred and the ability to switch to software decoding during playback. External subtitles, 0.5x–2.0x speed, volume memory and Win32 true fullscreen (borderless over the whole screen, F11 / Esc to exit) are supported. If `libmpv-2.dll` is missing, the error page can download the driver from public open-source channels.

### Acquisition and system integration

- **Downloads**: HTTP Range chunks, resumable downloads, magnet / `.torrent`, m3u8 / HLS (AES-128 and fMP4), global speed limits, pause / resume / remove / delete files. After magnet / torrent metadata is ready, individual files can be selected for download; completed tasks can be double-clicked to jump to their location in the file manager. The entry lives in the More menu at the bottom-left of the file manager.
- **More menu**: A More entry above Settings in the file-manager sidebar opens a fixed grid popup for Downloads, Browser, Mini Apps, Clipboard, System monitor, Desktop Organizer, Recommendations, Notes, AI Chat and System cleanup.
- **Browser**: A minimal standalone popup browser built on system WebView2, with multiple web tabs, an address bar for URLs or search, back / forward and refresh. Its start page uses the Quiet Focus centred search box and 4×2 quick-card grid, prefers favorite cards when available and follows the light / dark theme. Browser settings can set the current page as home, open home or clear home, and new tabs open home automatically; scrollbars are hidden by default, tabs and minimize / maximize / close buttons share one draggable title bar.
- **Mini Apps**: Static HTML + JS mini apps that reuse system WebView2 as their content area, with a WeChat-style `⋯ / − / ◎` capsule (menu / minimize / close) on the right of the title bar and a collapsible menu. The built-in Programmer Tools app bundles 21 local utilities: JSON validate / format / minify / sort / escape, text diff, Base64 / URL / HTML entity / Unicode / Hex codecs, MD5 / SHA hashes, HMAC signing, AES-256-GCM encryption and decryption, JWT decoding, ROT13 / Caesar cipher, Morse code, timestamp conversion, UUID generation, random strings / passwords, regex testing, naming / case conversion, text statistics, radix conversion and color conversion. Everything runs locally with copy, clear and tool search. Drop custom mini apps into `%APPDATA%\omall\miniapps\<name>\index.html` (optional `manifest.json`) and they appear on the launcher page.
- **Clipboard**: Local clipboard history that records text, links, images and file lists, with search, pin, delete and one-click copy back to the clipboard; it respects Windows privacy exclusion formats and stores history and images under `%APPDATA%\omall\clipboard`. Download settings can enable clipboard watching to detect downloadable resources and ask for confirmation.
- **Recommendations**: A curated list of lightweight native Windows apps worth a look (currently ibisOffice, Argus, LightC, DBX, Electerm and Arke), showing version, license, stars and category, with actions to open the project page or download the latest Windows installer in one click.
- **Desktop organizer (plugin)**: A native reimplementation of PecoFence's transparent glass fences that collect Windows desktop icons into managed fences. It supports virtual fences, folder portals, smart fences, auto-organize rules, multi-select / context menu / rename / undo, icon and details views, dragging between fences, standalone fences and merged tabs (drag to reorder tabs, drag out to split into standalone fences), layout snapshots with daily backups, and import / export. Windows desktop icons are hidden automatically while fences are shown and restored on exit or when the feature is disabled.
- **File associations**: Freely add or remove extensions per feature; if the same format is claimed by multiple features, the conflict is rejected with a prompt. Registers Windows default-app capabilities and Explorer context menus (view / edit / play / extract). Text / Markdown / Office / archive / media / download use embedded icons with format badges; images do not write default icons and are left to the system thumbnail preview.
- **System folder handler (inspired by Arke)**: Settings → File associations can enable "Use omall for folders", registering the per-user `HKCU\Software\Classes` `Folder` verbs (`open / explore / opennewwindow`) plus the Home CLSID guard values with an exact backup/restore of prior values. An optional "Win+E opens omall too" switch is available; virtual shell paths are handed to Explorer. No HKLM or admin COM class is written, and `omall.exe --restore-explorer` restores the previous handler at any time.
- **Single-window tabs**: Double-clicking a bound format in the file manager opens a new feature tab in the current window. Launching omall again from outside (double-clicking a file in Explorer / command line) is forwarded to the existing window through a single-instance named pipe, so no extra omall windows appear. Tabs support drag reordering and closing, and text state is preserved. Closing the last tab automatically returns to the file manager.
- **AI chat (plugin)**: Redesigned chat UI with a unified header, model/status indicator, quick prompts and tool permission cards. Supports OpenAI-compatible providers (OpenAI / DeepSeek / Qwen / Ollama / OpenRouter, etc.), Anthropic and Gemini, with streaming output. Dock right creates an attached side window that follows the main window and can return to the main window at any time with the same conversation; tool calls still run in the main window and approvals stay in sync. Replies render Markdown, highlighted code blocks with copy buttons, tables with copy actions, and auto-detected web/local file paths that open in the system on click; tool calls render as collapsible cards with structured file/search results, hash manifests, diff patches and JSON; message copy, regenerate, Markdown export and smart bottom-follow scrolling are included. Configure the endpoint, model and API key in Settings → AI Chat and use Test connection to verify them. The key is encrypted with Windows DPAPI and stored locally, never written to settings.json. Tool approvals allow read-only tools as a class ("Allow session" covers every read-only tool for the session; "Always allow" persistently enables read-only auto-allow), while write / external / destructive tools are still confirmed every time. By default a single message runs at most 8 tool rounds (adjustable 1–32 in Settings → AI Chat → Tools & permissions); once the limit is reached the final request carries no tools and the model wraps up from existing results. Slow read-only tools (file search, directory listing) run on a background thread with cancellation support so they never freeze the UI.
- **System cleanup (plugin)**: Disk usage analysis and cleanup for the current user without administrator rights. Pick drives and click "Start scan": a directory-granular work queue traverses them in parallel (skipping symlinks and reparse points) and renders a merged nested treemap where area equals size. Single-click selects, double-click rescans a folder downward on demand and enters it (breadcrumbs, levels 1–6, free-space toggle), right-click offers "Ask AI: can this be cleaned?", and the details panel shows share of disk, last modified and largest children. "Analyze cleanup" reads the real filesystem against deletable-directory rules (schema v2) and produces a list sorted by confidence (safe → low → medium → high) with associated apps, paths, file counts and deletion impact; filter by confidence, safe / low items are selected by default, and cleanup requires a second confirmation. By default rebuildable caches are deleted permanently (freeing space immediately) while personal-file items (installers, uninstall leftovers) go to the Recycle Bin; the confirmation dialog can also switch the whole batch to all-recycle or all-permanent. Files in use are skipped automatically and reported. Rules support three layers (built-in `plugins/clean/rules.json` → online cache `rules.cache.json` → user override `rules.user.json`), hot reload on file changes and per-rule toggles; the "AI generate rules" toolbar button hands the current disk-usage digest and existing rules to AI, which analyses large folders with existing tools, writes / adjusts user rules, hot-reloads and re-analyses. Cleanup is also exposed as 13 `clean.*` AI tools (drives / scan / treemap / analyze / items / detail / select / plan / run / rules reload).
- **System monitor (plugin)**: Two tabs — Ports and System info. Ports follows Argus's Network page, listing TCP listeners and bound UDP ports by process with state, local / remote address and PID, with established / all switching, protocol filters, search, sortable headers and a 2-second background refresh. System info follows mainstream Rust system-info tools (sysinfo / macchina / fastfetch), covering OS and runtime, CPU (cores / clock / cache), memory and page file, motherboard and BIOS firmware, graphics, disks (filesystem / capacity / model / bus), network adapters (MAC / IP / link speed) and displays. Everything uses standard user permissions and read-only registry access, with no administrator rights. Taskbar monitoring (live CPU / memory / network readings, its own sub-toggle, refresh interval, font and colors) is integrated into this feature. Collection stops when the feature is disabled or the page is hidden.
- **Screenshot and screen recording**: System-wide global hotkeys, default `Ctrl+Alt+A` for screenshots and `Ctrl+Alt+R` for recording (occupied combinations automatically fall back to an alternative shown in Settings). Change hotkeys, toggles, save folder, frame rate, bitrate and registration status in Settings → Shortcuts. Screenshots let you drag-select a region and annotate with rectangles, arrows, text, mosaic and black-out; annotations rewrite pixels directly and discard the original detail. Enter or Done saves a PNG and copies it to the clipboard, Esc cancels and Ctrl+Z undoes. Recording captures the selected region frame by frame with GDI and encodes H.264 MP4 through the Media Foundation encoder bundled in `windows-capture` (no external FFmpeg); a floating timer bar next to the selection provides Stop, and the recording hotkey also stops it; the saved result is shown briefly. Files are saved to `Pictures\omall` by default.
- **Settings center**: Two-column grouped navigation with a search box, card-style rows and a page-level reset button. General covers close behavior, auto-start (current-user `Run` entry), config folder / file history / thumbnail cache cleanup, settings export / import and full reset. Appearance combines theme previews (Quiet Focus light / dark by default, including Follow System), accent presets and custom color, system font search / font files / size and preview, UI scale 80%–125%, list density and file-manager background. The Shortcuts page configures global screenshot / recording hotkeys, save folder and recording options. Global custom style JSON overrides are supported; the Feature toggles page keeps per-feature switches, layout widths, file-history scope, context-menu toggles and per-feature style injection.
- **Interface language**: Simplified Chinese, Traditional Chinese, English and Follow System, applied to all windows immediately. Traditional Chinese is converted through Windows `LCMapStringEx`; uncatalogued low-level runtime error strings fall back to the source text.
- **Update check / auto-update**: The About & Updates page checks GitHub Releases in the background (6 / 24 / 72 hour intervals, ignore this version, changelog, open release page). When enabled, auto-update downloads `omall.exe`, verifies its SHA-256 from the GitHub release asset digest, and installs on exit through a helper that backs up the old exe, replaces it and rolls back if the new version fails to start; if the install directory is not writable it falls back to manual download.

## Quick start

### Using a release

1. Download the latest `omall.exe` (or the `YYYYMMDD_omall-vX.Y.Z-win64.zip` package) from [Releases](https://github.com/fyh386/Omall/releases) and place it in any folder.
2. Put `libmpv-2.dll` next to `omall.exe`, or point to it with `OMALL_MPV_DLL` (skip if you do not use media playback).
3. Double-click `omall.exe` to open the file manager by default. `plugins/` and UI assets are embedded in the executable and do not need to be copied separately.

```bat
omall.exe                               :: file manager (default)
omall.exe D:\downloads                  :: open a directory
omall.exe D:\pictures\photo.png         :: image viewer
omall.exe D:\docs\manual.pdf            :: PDF page rendering
omall.exe D:\notes\readme.md            :: Markdown
omall.exe D:\logs\app.log               :: text editor
omall.exe D:\video\demo.mp4             :: media playback
omall.exe D:\downloads\demo.torrent     :: downloads
```

> **Requirements**: Windows 10 / 11 x64, no .NET needed. The main UI does not use WebView2; the browser and mini apps rely on the system WebView2 Runtime (built into Windows 11 and usually preinstalled on Windows 10).
>
> **Everything search (optional)**: Put a matching `Everything64.dll` / `Everything32.dll` next to `omall.exe`, on PATH or in the Everything install folder, or point to the DLL / folder with `OMALL_EVERYTHING_DLL`. Standard Everything installers do not always ship the SDK DLL. If it is missing or Everything is not running, omall automatically uses its built-in search.
>
> **Other environment variables**: `OMALL_MPV_DLL` selects `libmpv-2.dll`; `OMALL_MPV_DRIVER_URL` overrides the media driver download URL; `OMALL_UPDATE_API_URL` overrides the update-check endpoint (GitHub Releases API by default).
>
> **Data locations**: Settings live in `%APPDATA%\omall\settings.json`, notes in `%APPDATA%\omall\notes`, clipboard history and images in `%APPDATA%\omall\clipboard`, custom mini apps in `%APPDATA%\omall\miniapps` (built-in mini app runtime cache in `%APPDATA%\omall\miniapp_cache`), and the encrypted AI key in `%APPDATA%\omall\ai_key.dat`. Screenshots and recordings default to `%USERPROFILE%\Pictures\omall` (changeable in Settings → Shortcuts). Archive safety limits live in `%APPDATA%\omall\archive_limits.json` (defaults are generated on first run). File history defaults to `history.json` beside the executable (falling back to `%APPDATA%\omall`), and download task records live in `downloads.json` beside the executable with the same fallback. Cleanup user rules and online rule cache live in `%APPDATA%\omall\clean\rules.user.json` and `rules.cache.json`; AI tool switches, write roots and rounds live in `%APPDATA%\omall\ai_tools.json`; tool permission allowlists live in `%APPDATA%\omall\ai_permissions.json`.

### Build from source

```bash
# Rust 1.100+ (x86_64-pc-windows-msvc)
# Remap build-machine paths so the username/local directories never leak into panic strings
RUSTFLAGS="--remap-path-prefix=$USERPROFILE=.cargo-home" cargo build --release
# Output: target/release/omall.exe

cargo test --bin omall                      # unit tests
OMALL_MPV_DLL=/path/to/libmpv-2.dll cargo test media   # optional: real media decoding verification
```

Release packages ship `libmpv-2.dll` separately; it is not embedded in the exe, which keeps the main program small and respects license boundaries.

### Common shortcuts

| Context | Shortcut |
| --- | --- |
| Global screenshot / recording (defaults, configurable) | `Ctrl+Alt+A` / `Ctrl+Alt+R` |
| New / close / switch tab | `Ctrl+T` / `Ctrl+W` / `Ctrl+Tab` |
| Search the current folder | `Ctrl+F` |
| Show hidden files | `Ctrl+H` |
| Select all / rename | `Ctrl+A` / `F2` |
| Previous / next image | `←` / `→` |
| Screenshot annotation: undo / finish / cancel | `Ctrl+Z` / `Enter` / `Esc` |

## Plugin model

A feature only declares a `manifest.json`; the host handles file routing, toolbars, status bars and UI rendering:

```json
{
  "id": "omall.viewer.image",
  "name": "Image viewer",
  "file_bindings": [
    { "extensions": ["png", "jpg", "jpeg", "gif", "webp", "bmp"], "view": "main", "priority": 100 }
  ],
  "commands": [
    { "id": "image.open", "title": "Open image" },
    { "id": "image.zoom_in", "title": "Zoom in" },
    { "id": "image.rotate", "title": "Rotate right" }
  ],
  "menus": [
    { "slot": "viewer.toolbar", "items": ["image.open", "image.prev", "image.next", "image.zoom_in", "image.rotate", "image.fit"] }
  ],
  "views": {
    "main": {
      "style": { "surface": "light", "accent": "#b45309" },
      "layout": {
        "type": "stack",
        "children": [
          { "type": "toolbar", "slot": "viewer.toolbar" },
          { "type": "image_viewport", "props": { "fit": "contain" } },
          { "type": "status_bar", "fields": ["dimensions", "size", "zoom", "index"] }
        ]
      }
    }
  }
}
```

- `file_bindings` is the single source of truth for file routing;
- `commands` / `menus` define toolbar buttons and their order;
- `views.*.layout` describes the component tree, and `style` provides color tokens for that view.

## Tech stack

| Layer | Choice |
| --- | --- |
| Language / build | Rust 2024, Cargo, Windows x64 MSVC |
| UI | GPUI / `gpui-kit`, native GPU rendering, no Chromium / Electron bundle; only the browser and mini apps reuse system WebView2 |
| Browser / mini apps | System WebView2 (`wry`); mini apps are local static HTML + JS, and Programmer Tools uses WebCrypto for local encryption |
| Localization | Built-in Simplified Chinese / English catalog, Traditional Chinese via Win32 `LCMapStringEx`, Follow System support |
| Media | mpv / libmpv (dynamically loaded, software-rendered BGRA frames) |
| Documents | `docx`, pure Rust DOCX / XLSX / PPTX parsing and Markdown conversion |
| Images / PDF | `image` (bounded streaming GIF decoding), `hayro` (PDF rendering) |
| Archives | `zip`, `sevenz-rust2`, `rar-rs`, `tar`, `flate2`, `lzma-rust2`, `ruzstd`, `bzip2-rs` |
| Downloads | `reqwest`, `tokio`, `rustls`, `librqbit`, AES-CBC |
| AI chat | OpenAI-compatible / Anthropic / Gemini SSE, connection test, Windows DPAPI key encryption |
| Search | Dynamic Everything SDK loading when a local DLL is available, with built-in filesystem traversal fallback |
| Updates / startup | GitHub Releases API (`reqwest`), current-user `HKCU\...\Run` auto-start |
| System cleanup | Multi-drive parallel scanning (directory-granular shared queue, 5-level / 120k-node budget), Squarify nested treemap with on-demand deep rescan on double-click, rule matching (contents / whitelist_dirs / glob_files), confidence sorting, Recycle Bin / permanent delete routing (no administrator rights) |
| System integration | `windows-sys`, `winreg`, Windows Shell / file associations / named-pipe single instance / Win32 true fullscreen / taskbar monitor |
| Screenshot / recording | GDI virtual-screen capture, `RegisterHotKey` global hotkeys, `windows-capture` Media Foundation H.264 MP4 encoding |

## Project structure

```text
omall/
├─ plugins/                 # Built-in feature declarations (single source of configuration)
│  ├─ files/ image/ text/ markdown/ office/
│  ├─ archive/ media/ download/ ai/
│  ├─ clean/                # System cleanup plugin (manifest.json + schema v2 deletable-directory rules)
│  ├─ notes/                # Obsidian-style Markdown notes plugin
│  └─ desktop/ browser/ clipboard/ recommend/ # Desktop organizer, browser, clipboard and recommendations plugins
├─ assets/
│  ├─ icons/                # Monochrome SVG icons
│  ├─ miniapps/             # Built-in mini apps (programmer-tools static page)
│  ├─ screenshots/          # README screenshots
│  ├─ omall*.ico            # App icon and Explorer association icons for each format
│  └─ omall-icon-256.png    # Brand PNG
├─ src/
│  ├─ app.rs                # Title bar, tabs, tool menu, More popup and command dispatch
│  ├─ settings.rs           # Settings center shell (grouped nav / search / header / reset)
│  ├─ settings/             # General, Appearance, Language, Shortcuts, Features, Associations, AI, Market, About & Updates
│  ├─ i18n.rs               # Simplified / Traditional Chinese / English and Follow System
│  ├─ theme.rs              # Theme presets, system light/dark, style and scale state
│  ├─ style_fonts.rs        # System font / font-file loading and global font registration
│  ├─ prefs.rs              # Persistence for layout, appearance, language, updates and context-menu preferences
│  ├─ search.rs             # Multi-scope search, query syntax and filtering rules
│  ├─ everything.rs         # Dynamic Everything SDK loading and search (with native fallback)
│  ├─ update.rs             # GitHub Releases update check and version comparison
│  ├─ autostart.rs          # Current-user auto-start (HKCU Run)
│  ├─ files.rs / history.rs # File manager backend and file history
│  ├─ clean.rs              # Cleanup facade; rules / scan / treemap / analyze / cleanup modules under src/clean/
│  ├─ ai.rs                 # AI chat requests (three formats / SSE / DPAPI / connection test)
│  ├─ archive.rs            # Archive backend
│  ├─ media.rs              # libmpv playback engine and driver download
│  ├─ taskbar_monitor.rs    # Taskbar CPU / memory / network monitor
│  ├─ hotkey.rs             # Global hotkeys (RegisterHotKey + message thread)
│  ├─ screenshot.rs         # Screen capture, annotation compositing (rect / arrow / text / irreversible mosaic) and PNG saving
│  ├─ record.rs             # Region recording → Media Foundation H.264 MP4 (windows-capture)
│  ├─ tray.rs               # System tray icon and menu
│  ├─ instance.rs           # Single-instance named-pipe forwarding
│  ├─ fullscreen.rs         # Win32 true fullscreen
│  ├─ large_text.rs         # Large-text memory mapping and sparse index
│  ├─ download.rs / download/ # HTTP / HLS / BT download engine
│  ├─ office.rs / docx.rs   # Pure Rust MarkItDown: Office → Markdown preview engine (with embedded images)
│  ├─ recommend.rs          # Curated software list (version / license / stars / download URL)
│  └─ views/                # files / image / text / markdown / office / archive / media / download / ai / clean / notes / browser / miniapp / clipboard / desktop / recommend / overlay (screenshot selection overlay)
├─ _docs/                   # Design and implementation notes
└─ _outPut/                 # Local release packages (not tracked by Git)
```

## Known limitations

<details>
<summary>Expand to see current boundaries of each module</summary>

- **File associations**: Windows 10/11 protects UserChoice for system apps (such as Photos), so the program cannot silently replace it. `Set all as default` opens the system Default Apps settings for the user to confirm. Legacy `OneSoft.*` associations are migrated to the current omall.exe at startup.
- **File manager**: Search supports current folder / subfolders / This PC, but without a local Everything SDK DLL whole-computer search relies on directory traversal and is limited by disk and directory size; `content:` searches always use the built-in reader. Very large folders and network locations load in batches, appending entries while reading, with full sorting applied once enumeration finishes; periodic auto-refresh polling is disabled for network paths, so refresh manually or re-enter the folder. Copy / move use standard file APIs without the system transfer progress window; rename is single-item. The recycle bin enumerates local disks only. Tabs, current directory and per-directory view mode are restored across restarts (split panes are not restored). The columns view is simplified. Context menu items can be individually hidden, but not reordered or extended with custom commands.
- **Browser / mini apps**: The browser is a minimal popup browser without extensions, bookmark sync or full browser features; both browser and mini apps depend on the system WebView2 Runtime (web content cannot display without it). Mini apps support only local static HTML + JS with no native backend or cloud publishing; custom apps must be placed under `%APPDATA%\omall\miniapps` manually, and no online store is provided. On Windows, WebView2 covers GPUI overlays, so the mini app menu temporarily hides web content and restores it when closed.
- **Images / PDF**: PDF pages are rendered one by one, but there is no text selection or search. Double-click-to-zoom for images is not wired up yet.
- **Text / Markdown**: The normal editor has no line numbers. The ≥1 MB large-file mode is read-only and indexes by UTF-8 and `\n`; search and selection copy inside large files are not supported yet. Markdown images are displayed with their original aspect ratio and cannot be clicked to zoom yet.
- **Office**: DOCX preview is structured text / tables / embedded images, without pagination or full styling. XLSX previews at most 20 worksheets, each limited to the first 200 rows × 32 columns. PPTX previews at most 80 pages and 80 lines of text per page, including text, tables and images but not charts or animations. Non-bitmap images such as SVG / WMF / EMF are skipped. Legacy DOC / XLS / PPT are handed to the local Office installation.
- **Archives**: Extraction uses bounded streaming and does not preserve Unix permissions or ownership. Encrypted archives support ZIP (AES-256) and RAR (RAR5 AES-256); 7Z only supports password-protected extraction. RAR reading supports RAR4 / RAR5 / RAR7.
- **Media**: External subtitles and 0.5x–2.0x speed are supported, and volume is remembered. Playlists and multiple subtitle / audio-track switching are not supported yet. Video output is capped at 1920 on the long edge.
- **Downloads**: HTTP / HLS support proxies, cookies and custom request headers (BT does not use that proxy). BT relies on DHT / trackers / public peers, so rare resources may be slow. HLS does not support DRM or SAMPLE-AES. Speed limits use global presets; per-queue concurrency and per-task limits are not supported yet.
- **System cleanup**: Only directories writable by the current user are scanned. Administrator-level system cleanup (Windows Update cache, Windows.old, Prefs, drivers, registry and system Temp) is not included, and MFT / USN deep discovery is not available, so cold scans rely on directory traversal. The initial scan stores at most 5 levels and 120k directory nodes; deeper or over-budget folders are rescanned downward on demand when double-clicked. The treemap has no filter box yet; automatic online rule fetching is not implemented (the `rules.cache.json` layer, hot reload and manual reload remain), and uninstall leftovers, Recycle Bin, build artifacts and AI models require custom user rules. Chat history, login state and personal files are not cleaned; files in use are skipped automatically and reported.
- **Clipboard**: History is stored only on this machine and not synced across devices. Windows privacy exclusion formats are respected, but sensitive content is still stored locally under `%APPDATA%\omall\clipboard`; image / file capture can be disabled or the history limit lowered.
- **Recommendations**: The list is a manually maintained snapshot (currently 2026-12-22); versions, star counts and download links are not refreshed automatically by a backend, so refer to each project's GitHub Releases; downloads open the installer URL in the system browser.
- **AI chat**: Conversations live only in the current session (not persisted). By default a single message runs at most 8 tool rounds (adjustable 1–32 in Settings → AI Chat → Tools & permissions); after the limit the final request omits tools so the model wraps up from existing results. Read-only tools can be allowed as a class, while write / external / destructive tools require manual confirmation each time. It currently ships as a built-in plugin; runtime installation / removal of third-party plugin packages is not open yet.
- **Screenshot and recording**: Selection is limited to a single display; releasing a drag on another display may not finish selection. Mosaic / black-out annotations are baked into the preview and final pixels, and undo recomposites from the original capture. Recording captures video only (no microphone / system audio). H.264 encoding relies on the system Media Foundation encoder; failures show an error bar and are reported in the runtime log.
- **Settings and updates**: Exported settings do not include the DPAPI-encrypted API key. Updates are only downloaded from `github.com/fyh386/Omall/releases` and installed after SHA-256 verification; auto-update is opt-in and requires a writable executable directory. Folder takeover is per-user (`HKCU\Software\Classes` only; no HKLM/admin COM class), so elevated programs such as Task Manager may still open File Explorer.
- **Interface language**: Simplified Chinese, Traditional Chinese and English cover the main UI and built-in text; uncatalogued low-level runtime errors fall back to their source strings.
- **Plugin market**: Currently a showcase page; installation / removal of third-party plugin packages is not open yet.

</details>

## Acknowledgements

omall builds on many excellent open-source projects:

- [Zed GPUI](https://github.com/zed-industries/zed/tree/main/crates/gpui) / `gpui-pre` / `gpui-component` / `gpui-kit` — native GPU UI framework
- [Ray-lea/Argus](https://github.com/Ray-lea/Argus) — visual tokens and GPUI practice reference
- [Koimsurai/Arke](https://github.com/Koimsurai/Arke) — file manager interaction and UI are further developed from its source code
- [voidtools Everything SDK](https://www.voidtools.com/support/everything/sdk/) — index search when a local Everything DLL is available (DLLs are not redistributed in this repository)
- [Erkinbek/bigtext](https://github.com/Erkinbek/bigtext) — ideas for fast large-text opening and navigation
- [Chunyu33/light-c](https://github.com/Chunyu33/light-c) — cleanup category and whitelist design reference for system cleanup (independently implemented for the no-admin cleanup scenario, without copying source code)
- SpaceKnife — reference for treemap presentation and on-demand downward rescanning on double-click (independently implemented)
- [mpv](https://mpv.io) / [FFmpeg](https://ffmpeg.org) / [shinchiro builds](https://github.com/shinchiro/mpv-winbuild-cmake) — media core and Windows builds
- [librqbit](https://github.com/ikatson/rqbit) — pure Rust BitTorrent core
- [windows-capture](https://github.com/NiiightmareXD/windows-capture) — Media Foundation video encoder used for recording (MIT)
- [hayro](https://crates.io/crates/hayro) — PDF page rendering
- [rar-rs](https://github.com/yjdyamv/rar-rs) — pure Rust RAR read/write and encryption (RAR4 / RAR5 / RAR7, BSD-2-Clause)
- Other Rust ecosystem crates such as `image`, `zip`, `sevenz-rust2`, `rar-rs`, `chardetng` / `encoding_rs` and `pulldown-cmark`

See [`Cargo.lock`](Cargo.lock) for the full dependency list and versions.

Design details:

- [`_docs/20261216_omall-设计思路.md`](_docs/20261216_omall-设计思路.md)
- [`_docs/20261216_omall-rust实现说明.md`](_docs/20261216_omall-rust实现说明.md)

## Support

omall is free and open source. If it helps you, you're welcome to buy the author a coffee — donations are entirely optional and unlock nothing.

<table>
  <tr>
    <td align="center" width="50%"><img src="assets/sponsor-wechat.jpg" alt="WeChat tip code" width="240" /><br /><sub>WeChat</sub></td>
    <td align="center" width="50%"><img src="assets/sponsor-alipay.jpg" alt="Alipay QR code" width="240" /><br /><sub>Alipay</sub></td>
  </tr>
</table>

Thanks to everyone who uses omall, reports issues, stars the repo, or supports the project.

## License and disclaimer

- omall source code is released under **AGPL-3.0**; see [`LICENSE`](LICENSE).
- The file manager is further developed from the [Koimsurai/Arke](https://github.com/Koimsurai/Arke) source code. Copyright remains with its original authors, and it is also distributed under AGPL-3.0.
- The `libmpv-2.dll` bundled with release packages is an mpv / FFmpeg build and is covered by **GPL / LGPL**, not the AGPL-3.0 of this repository. Follow the corresponding license when redistributing it.
- File management, archive creation and extraction, deleting to the recycle bin, downloads, system cleanup and batch copy / move operations really modify files or network data on your machine. Back up important data before use.
- File associations and default-app settings write to the current user's registry (`HKCU\Software\Classes`, etc.). omall is not affiliated with or sponsored by Microsoft, Windows, Zed, Arke, Argus, mpv or FFmpeg.
- The download feature is only a transport tool. Make sure downloaded content, sources and usage comply with local laws, copyright and the terms of the target sites.

---

<div align="center">
  <sub>omall — shrink bloated software into one lightweight desktop.</sub>
</div>
