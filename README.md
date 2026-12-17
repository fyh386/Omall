> [!WARNING]
> **macOS 移植分支（mac）：开发阶段，请勿使用。**
> 当前仅完成平台层初步适配与类型检查，尚未在 macOS 实机验证，不保证可编译、可运行或功能可用。正式使用请切换到 `main` 分支的 Windows 版本。
>
> 开发测试包（ad-hoc 签名、无需 Apple 证书）：GitHub Actions 的 `macos-dmg` 工作流会为 Apple Silicon 与 Intel 分别产出 `omall-<版本>-macos-arm64.dmg` / `omall-<版本>-macos-x64.dmg`，可在 Actions 运行记录中下载。首次打开如被 Gatekeeper 拦截：右键 omall.app → 打开（macOS 15+ 到“系统设置 → 隐私与安全性 → 仍要打开”），或执行 `xattr -dr com.apple.quarantine /Applications/omall.app`。媒体播放需另行 `brew install mpv` 或设置 `OMALL_MPV_DLL`。

<div align="center">
  <img src="assets/omall-icon-256.png" width="92" alt="omall" />
  <h1>omall</h1>
  <p><strong>Windows 装机必备的极简全家桶</strong><br />
  一个入口，装下所有小工具。</p>
  <p>文件管理 · 看图 / PDF · 文本 / Markdown · Office · 压缩包 · 音视频 · 下载 · 系统清理 · AI 对话</p>
  <p><strong>作者：<a href="https://github.com/fangyihang">@fangyihang</a></strong> · 全程使用 deepseek-flash 制作</p>

  <p>
    <a href="#快速开始"><img src="https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-0078D4?logo=windows&logoColor=white" alt="Windows 10 / 11" /></a>
    <a href="#从源码构建"><img src="https://img.shields.io/badge/Rust-1.100%2B-orange?logo=rust" alt="Rust 1.100+" /></a>
    <a href="https://github.com/fyh386/Omall/releases/tag/v0.21.0"><img src="https://img.shields.io/badge/version-0.21.0-2ea44f" alt="v0.21.0" /></a>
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
  <img src="assets/screenshots/hero.webp" alt="omall 文件管理" width="100%" />
</p>

omall 把 Windows 上零碎的看图、解压、读文档、改文本、播放器与下载器收进同一个原生窗口。所有格式关联到同一个程序，双击文件按类型自动切换视图；用不到的能力可以关闭，不常驻、不臃肿。

**Rust + GPUI 原生绘制，不使用 WebView2**。除音视频播放外，只需要一个 `omall.exe`。

---

## 为什么是 omall

| | |
| --- | --- |
| **一个入口** | 文件管理、图像 / PDF、文本、Markdown、Office、压缩包、媒体与下载共享同一套窗口、标签与主题，按文件类型自动路由。 |
| **原生轻量** | Rust + GPUI，自绘界面，不打包 Chromium / Electron / WebView2；主程序约 23 MB，媒体能力按需加载 `libmpv-2.dll`。 |
| **本地优先** | 文件默认留在本机；主题、关联、历史与下载断点保存在本地，不采集遥测。 |
| **声明式插件** | 每个功能的文件绑定、工具栏命令、状态栏字段与界面布局都在 `plugins/*/manifest.json` 中声明，宿主统一渲染。 |

## 界面一览

<table>
  <tr>
    <td width="50%"><img src="assets/screenshots/files.webp" alt="文件管理" /></td>
    <td width="50%"><img src="assets/screenshots/image-viewer.webp" alt="图像查看" /></td>
  </tr>
  <tr>
    <td align="center"><sub><b>文件管理</b> · 标签页、多视图、回收站、暂存架与实时预览</sub></td>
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
    <td align="center"><sub><b>多主题</b> · 默认 GitHub Light，另有暖纸、Solarized 与 6 套深色预设</sub></td>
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
    <td><img src="assets/screenshots/download.webp" alt="文件下载" /></td>
    <td><img src="assets/screenshots/settings.webp" alt="功能开关" /></td>
  </tr>
  <tr>
    <td align="center"><sub><b>文件下载</b> · 种子文件可勾选部分下载，断点续传与限速</sub></td>
    <td align="center"><sub><b>功能开关</b> · 每个能力独立开关与配置，修改即时生效</sub></td>
  </tr>
</table>

## 核心能力

### 文件与阅读

- **文件管理**：Arke 风格整屏布局，左侧收藏夹 / 回收站 / 暂存架 / 此电脑 / 网络（映射驱动器与 Windows 网络位置，可刷新发现）/ 标签页；支持详细信息、列表、图标、分栏与照片视图，图片文件在各视图直接显示缩略图；多选、批量复制移动、重命名、移入回收站、实时搜索与隐藏文件切换；右侧预览面板可预览图片、文本与 DOCX。
- **图像 / PDF**：支持 png / jpg / jpeg / gif / webp / bmp 与 PDF 页面；自动扫描同级目录生成缩略图，滚轮可设为缩放或上一张 / 下一张，支持旋转、适应窗口与设为桌面壁纸。
- **文本 / Markdown**：小文件全高编辑与实时行 / 列统计；≥1 MB 自动进入只读极速模式（内存映射 + 稀疏行索引），大文件打开不卡死。Markdown 提供大纲、阅读 / 编辑 / 分栏实时预览、编辑工具栏与衬线排版，支持 `![alt](src)` 与 HTML `<img src="...">` 图片渲染（相对 / 绝对路径、`file://`、`data:` base64 与 http(s) 链接）。
- **Office 查看**：双击 doc / docx / xls / xlsx / ppt / pptx 进入独立查看页；内置纯 Rust 版 MarkItDown 转换引擎（不调用 Office / COM），统一把文档转为 Markdown 后预览：DOCX 保留标题 / 段落 / 列表 / 表格 / 粗斜体与内嵌图片，XLSX 转换全部工作表表格与绘图图片，PPTX 转换多页文字 / 表格与图片；预览内容支持鼠标拖选与 `Ctrl+C` 复制，也可交给本机 Office 编辑。
- **压缩包**：zip / 7z / rar / tar / tar.gz / tar.xz / tar.zst / tar.bz2 与单文件 gz / xz / zst / bz2；按目录层级浏览，支持内嵌预览与解压；支持带密码解压 ZIP（ZipCrypto / AES）/ 7Z（AES-256）/ RAR（RAR4/5/7），新建压缩可设置密码：ZIP 使用 AES-256、RAR 使用 RAR5 AES-256（纯 Rust rar-rs，无需 WinRAR）；列表右键可只解压所选文件或文件夹；文件名与文本统一走编码探针，拒绝路径穿越、压缩炸弹与危险条目。
- **媒体播放**：基于 mpv / libmpv 全格式解码，硬件解码优先，可在播放中切换软解；支持外挂字幕、0.5x–2.0x 倍速、音量记忆与 Win32 真全屏（无边框覆盖整屏，F11 / Esc 退出）；缺失 `libmpv-2.dll` 时可在错误页从公开开源渠道下载驱动。

### 获取与系统集成

- **文件下载**：HTTP Range 分片、断点续传、磁力 / `.torrent`、m3u8 / HLS（AES-128 与 fMP4），全局限速，暂停 / 继续 / 移除 / 删文件；磁力 / 种子在元数据就绪后可勾选部分文件下载，已完成任务可双击定位到文件管理。
- **文件关联**：按功能自由增删扩展名，同一格式被多个功能占用时拒绝并提示冲突；注册 Windows 默认应用能力与资源管理器右键菜单（查看 / 编辑 / 播放 / 解压）；文本 / Markdown / Office / 压缩包 / 媒体 / 下载使用带格式小标的内嵌图标，图片不写默认图标，交由系统缩略图预览。
- **单窗口标签**：在文件管理中双击已绑定格式，会在当前窗口新增功能标签页；外部再次启动（资源管理器双击文件 / 命令行）通过单实例命名管道转发到已有窗口，不再弹出多个 omall 窗口；标签支持拖拽排序、关闭与文本状态保留。
- **AI 对话（插件）**：支持 OpenAI 兼容（OpenAI / DeepSeek / Qwen / Ollama / OpenRouter 等）、Anthropic 与 Gemini 三种主流格式，流式输出；服务地址、模型与 API Key 在 设置 → AI 对话 配置，Key 使用 Windows DPAPI 加密保存在本机，不写入 settings.json。
- **系统清理（插件）**：无需管理员权限的当前用户级清理，涵盖用户临时文件、崩溃转储、GPU 着色器缓存、浏览器缓存、AI 工具缓存（Claude Code / Codex / Cursor / Trae / Windsurf / Continue / Doubao 等）与社交软件缓存（微信 / QQ / 钉钉 / 飞书等）；仅按白名单目录名或临时目录内容扫描，二次确认后清理并报告失败项，分类规则外置在 `plugins/clean/rules.json`。
- **功能开关与样式注入**：设置 → 功能开关中每个功能卡片可进入独立设置详情页，配置功能开关、布局宽度（历史栏 / 文件预览栏）与按功能样式注入（JSON 覆盖 manifest 样式 token，校验后即时生效）；内置 9 套主题（默认 GitHub Light，另有白天暖纸、Solarized Light 与 One Dark / Dracula / Nord / Tokyo Night / Monokai / 暗黑 Argus），主题页支持全局自定义样式注入（JSON 覆盖全局样式 token），全局覆盖文件管理、设置、查看器与编辑器。

## 快速开始

### 使用发布版

1. 从 [Releases](https://github.com/fyh386/Omall/releases/tag/v0.21.0) 下载并解压 `20261216_omall-v0.21.0-win64.zip`。
2. 保持 `omall.exe` 与 `libmpv-2.dll` 在同一目录（不使用媒体播放时可删除 DLL）。
3. 双击 `omall.exe` 默认打开文件管理。

```bat
omall.exe                               :: 文件管理（默认）
omall.exe D:\downloads                  :: 直接打开目录
omall.exe D:\pictures\photo.png         :: 图像查看
omall.exe D:\docs\manual.pdf            :: PDF 页面渲染
omall.exe D:\notes\readme.md            :: Markdown
omall.exe D:\logs\app.log               :: 文本编辑器
omall.exe D:\video\demo.mp4             :: 媒体播放
omall.exe D:\downloads\demo.torrent     :: 文件下载
```

> 环境要求：Windows 10 / 11 x64，无需 .NET 或 WebView2。可通过环境变量 `OMALL_MPV_DLL` 指定其他位置的 `libmpv-2.dll`；媒体驱动下载地址可用 `OMALL_MPV_DRIVER_URL` 覆盖。

### 从源码构建

```bash
# Rust 1.100+（x86_64-pc-windows-msvc）
cargo build --release
# 产物：target/release/omall.exe

cargo test                                   # 单元测试
OMALL_MPV_DLL=/path/to/libmpv-2.dll cargo test media   # 可选：真实媒体解码验证
```

发布包额外附带 `libmpv-2.dll`；它不嵌入 exe，以控制主程序体积与许可证边界。

### 常用快捷键

| 场景 | 快捷键 |
| --- | --- |
| 新建 / 关闭 / 切换标签 | `Ctrl+T` / `Ctrl+W` / `Ctrl+Tab` |
| 当前目录搜索 | `Ctrl+F` |
| 显示隐藏文件 | `Ctrl+H` |
| 全选 / 重命名 | `Ctrl+A` / `F2` |
| 加入暂存架 | `Ctrl+Shift+A` |
| 图片上一张 / 下一张 | `←` / `→` |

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
| 界面 | GPUI / `gpui-kit`，原生 GPU 绘制，无 WebView2 |
| 媒体 | mpv / libmpv（动态加载，软件渲染输出 BGRA 帧） |
| 文档 | `docx`、纯 Rust DOCX / XLSX / PPTX 解析 |
| 图像 / PDF | `image`、`hayro`（PDF 渲染） |
| 压缩 | `zip`、`sevenz-rust2`、`rar-rs`、`tar`、`flate2`、`lzma-rust2`、`ruzstd`、`bzip2-rs` |
| 下载 | `reqwest`、`tokio`、`rustls`、`librqbit`、AES-CBC |
| AI 对话 | OpenAI 兼容 / Anthropic / Gemini SSE、Windows DPAPI Key 加密 |
| 系统清理 | 用户级目录扫描、白名单缓存目录匹配、二次确认清理（无需管理员权限） |
| 系统集成 | `windows-sys`、`winreg`、Windows Shell / 文件关联 / 命名管道单实例 / Win32 真全屏 |

## 项目结构

```text
omall/
├─ plugins/                 # 内置功能声明（唯一配置来源）
│  ├─ files/ image/ office/ text/ markdown/
│  ├─ archive/ media/ download/ ai/
│  └─ clean/                # 系统清理插件（manifest.json + rules.json 分类规则）
├─ assets/
│  ├─ icons/                # 单色 SVG 图标
│  ├─ screenshots/          # README 界面截图
│  ├─ omall*.ico            # 主图标与各格式资源管理器关联图标
│  └─ omall-icon-256.png    # 品牌 PNG
├─ src/
│  ├─ app.rs                # 标题栏、标签、工具菜单与命令分发
│  ├─ settings.rs           # 功能开关详情页 / 关联 / 主题 / 插件市场 / 关于
│  ├─ files.rs              # 文件管理后端
│  ├─ clean.rs              # 系统清理扫描与删除后端
│  ├─ ai.rs                 # AI 对话请求（三种主流格式 / SSE / DPAPI）
│  ├─ archive.rs            # 压缩包后端
│  ├─ media.rs              # libmpv 播放引擎与驱动下载
│  ├─ instance.rs           # 单实例命名管道转发
│  ├─ fullscreen.rs         # Win32 真全屏
│  ├─ large_text.rs         # 大文本内存映射与稀疏索引
│  ├─ download.rs           # HTTP / HLS / BT 下载引擎
│  ├─ office.rs / docx.rs   # 纯 Rust 版 MarkItDown：Office → Markdown 预览引擎（含内嵌图片）
│  └─ views/                # files / image / text / markdown / office / archive / media / download / ai / clean
├─ _docs/                   # 设计思路与实现说明
└─ _outPut/                 # 本地发布包（不纳入 Git）
```

## 已知限制

<details>
<summary>展开查看各模块当前边界</summary>

- **文件关联**：Windows 10/11 保护系统应用（如「照片」）的 UserChoice，程序无法静默替换；`全部设为默认` 会打开系统「默认应用」设置由用户确认。旧品牌 `OneSoft.*` 关联会在启动时迁移到当前 omall.exe。
- **文件管理**：搜索仅筛选当前文件夹；复制 / 移动使用标准文件 API，无系统传输进度窗与撤销；重命名为单项；回收站仅枚举本机磁盘；标签页、当前目录与按目录视图记忆跨重启恢复（拆分窗格不恢复）；分栏视图为简化版。
- **图像 / PDF**：PDF 逐页渲染但不提供文本选择与搜索；图片双击放大尚未接入。
- **文本 / Markdown**：普通编辑区无行号；≥1 MB 大文件模式只读、按 UTF-8 与 `\n` 建索引，暂不支持大文件内搜索与选区复制；Markdown 图片按原始宽高比自适应展示，暂不支持点击放大。
- **Office**：DOCX 为结构化文本 / 表格 / 内嵌图片预览，不含分页与完整样式；XLSX 最多预览 20 个工作表、每表前 200 行 × 32 列；PPTX 最多 80 页、每页 80 行文字，转换文字 / 表格与图片，不含图表与动画；SVG / WMF / EMF 等非位图图片会跳过；旧版 DOC / XLS / PPT 需交给本机 Office。
- **压缩包**：解压采用有界流式处理，不保留 Unix 权限 / 所有者；加密压缩支持 ZIP（AES-256）与 RAR（RAR5 AES-256），7Z 仅支持带密码解压；RAR 读取支持 RAR4 / RAR5 / RAR7。
- **媒体**：支持加载外挂字幕与 0.5x–2.0x 倍速，记住音量；暂不支持播放列表、多字幕/音轨切换；视频输出长边上限 1920。
- **下载**：HTTP / HLS 支持代理、Cookie 与自定义请求头（BT 不经过该代理）；BT 依赖 DHT / Tracker / 公网 Peer，冷门资源不保证速度；HLS 不支持 DRM 与 SAMPLE-AES；限速为全局预设档位，暂不支持队列并发数与单任务限速。
- **系统清理**：仅扫描当前用户可写目录，不包含需要管理员权限的系统级清理（Windows 更新缓存、Windows.old、Prefs、驱动、注册表与系统 Temp）；不清理聊天记录、登录状态与个人文件；被占用的文件可能清理失败并保留。
- **AI 对话**：对话仅保存在当前会话内（不落盘）；当前以内置插件方式接入，第三方插件包的运行时安装 / 卸载尚未开放。
- **插件市场**：当前为展示页，第三方插件包的安装 / 卸载尚未开放。

</details>

## 致谢

omall 建立在许多优秀开源项目之上：

- [Zed GPUI](https://github.com/zed-industries/zed/tree/main/crates/gpui) / `gpui-pre` / `gpui-component` / `gpui-kit` —— 原生 GPU 界面框架
- [Ray-lea/Argus](https://github.com/Ray-lea/Argus) —— 视觉 token 与 GPUI 实践参考
- [Koimsurai/Arke](https://github.com/Koimsurai/Arke) —— 文件管理交互与界面基于其源码二次开发
- [Erkinbek/bigtext](https://github.com/Erkinbek/bigtext) —— 大文本极速打开与跳转思路
- [Chunyu33/light-c](https://github.com/Chunyu33/light-c) —— 系统清理功能的清理分类与白名单设计参考（按其无管理员权限清理场景独立实现，未复制源码）
- [mpv](https://mpv.io) / [FFmpeg](https://ffmpeg.org) / [shinchiro builds](https://github.com/shinchiro/mpv-winbuild-cmake) —— 媒体内核与 Windows 构建
- [librqbit](https://github.com/ikatson/rqbit) —— 纯 Rust BitTorrent 内核
- [hayro](https://crates.io/crates/hayro) —— PDF 页面渲染
- [rar-rs](https://github.com/yjdyamv/rar-rs) —— 纯 Rust RAR 读写与加密（RAR4 / RAR5 / RAR7，BSD-2-Clause）
- `image`、`zip`、`sevenz-rust2`、`rar-rs`、`chardetng` / `encoding_rs`、`pulldown-cmark` 等 Rust 生态库

完整依赖与版本见 [`Cargo.lock`](Cargo.lock)。

设计细节见：

- [`_docs/20261216_omall-设计思路.md`](_docs/20261216_omall-设计思路.md)
- [`_docs/20261216_omall-rust实现说明.md`](_docs/20261216_omall-rust实现说明.md)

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