/* 插件清单（Manifest）——单一来源。
   字段对照 Rust 版设计：
   - permissions  启动时申明的能力/权限（宿主据此做沙箱与授权）
   - commands     功能注册：命令 id + 标题 + 快捷键
   - menus        菜单/入口贡献：把命令挂到宿主指定槽位
   - views        视图注册：ui 为声明式界面配置，宿主按 type 渲染
   - settings     设置项声明（宿主自动生成设置界面）
*/
window.ONESOFT_MANIFESTS = {
  image: {
    manifest_version: '0.1',
    id: 'image',
    name: '图像查看',
    version: '2.4.0',
    icon: 'image',
    color: '#4f7cff',
    category: 'media',
    size: '3.2 MB',
    status: 'ready',
    preinstalled: true,
    description: '打开即看，支持缩放、旋转与本地大图，无需等待加载器。',
    permissions: ['fs.read:image/*'],
    commands: [
      { id: 'image.open_local', title: '打开本地图片', shortcut: 'Ctrl+O' },
      { id: 'image.prev', title: '上一张', shortcut: 'Left' },
      { id: 'image.next', title: '下一张', shortcut: 'Right' },
      { id: 'image.rotate', title: '旋转 90°', shortcut: 'R' },
      { id: 'image.fit', title: '适应窗口', shortcut: '0' }
    ],
    menus: [{ location: 'viewer.toolbar', command: 'image.open_local', label: '打开本地图片' }],
    views: [{
      id: 'main', title: '图像查看',
      ui: {
        type: 'image_viewer',
        props: {
          accept: 'image/*',
          toolbar: ['prev', 'next', 'zoom', 'rotate', 'fit'],
          dblclick_zoom: true,
          samples: ['morning-mist.svg', 'geometry-forms.svg', 'neon-night.svg']
        }
      }
    }],
    settings: [
      { key: 'wheel_zoom', label: '滚轮缩放', type: 'boolean', default: true },
      { key: 'hi_dpi', label: '高分屏清晰渲染', type: 'boolean', default: true }
    ]
  },

  office: {
    manifest_version: '0.1',
    id: 'office',
    name: 'Office 查看',
    version: '1.9.2',
    icon: 'doc',
    color: '#ff7849',
    category: 'doc',
    size: '12.6 MB',
    status: 'ready',
    preinstalled: true,
    description: '文字、表格、演示一站式预览，不装整套办公套件也能读文档。',
    permissions: ['fs.read:office/*', 'fs.read:text/*'],
    commands: [
      { id: 'office.open_local', title: '打开本地文本', shortcut: 'Ctrl+O' },
      { id: 'office.tab_doc', title: '切换到文字视图' },
      { id: 'office.tab_sheet', title: '切换到表格视图' },
      { id: 'office.tab_deck', title: '切换到演示视图' }
    ],
    menus: [{ location: 'viewer.sidebar', command: 'office.open_local', label: '打开本地文本' }],
    views: [{
      id: 'main', title: 'Office 查看',
      ui: {
        type: 'office_viewer',
        props: {
          tabs: ['文字', '表格', '演示'],
          accept: ['.txt', '.md', '.csv', '.json', '.xml'],
          sample_documents: ['方案说明', '项目排期', '产品演示']
        }
      }
    }],
    settings: [
      { key: 'default_tab', label: '默认视图', type: 'select', options: ['文字', '表格', '演示'], default: '文字' },
      { key: 'allow_copy', label: '允许复制文本', type: 'boolean', default: true }
    ]
  },

  video: {
    manifest_version: '0.1',
    id: 'video',
    name: '视频播放',
    version: '3.1.0',
    icon: 'video',
    color: '#8b5cf6',
    category: 'media',
    size: '8.4 MB',
    status: 'ready',
    preinstalled: false,
    description: '常见格式即点即播，倍速、音量、全屏一应俱全。',
    permissions: ['fs.read:video/*', 'audio.output'],
    commands: [
      { id: 'video.open_local', title: '打开本地视频', shortcut: 'Ctrl+O' },
      { id: 'video.play_pause', title: '播放/暂停', shortcut: 'Space' },
      { id: 'video.speed', title: '切换倍速' },
      { id: 'video.fullscreen', title: '全屏', shortcut: 'F' }
    ],
    menus: [{ location: 'viewer.toolbar', command: 'video.open_local', label: '打开本地视频' }],
    views: [{
      id: 'main', title: '视频播放',
      ui: {
        type: 'video_player',
        props: {
          accept: 'video/*',
          controls: ['play', 'seek', 'speed', 'volume', 'fullscreen'],
          rates: [1, 1.25, 1.5, 2],
          sample_src: 'https://interactive-examples.mdn.mozilla.net/media/cc0-videos/flower.mp4'
        }
      }
    }],
    settings: [
      { key: 'default_rate', label: '默认倍速', type: 'select', options: ['1×', '1.25×', '1.5×', '2×'], default: '1×' },
      { key: 'auto_play', label: '打开后自动播放', type: 'boolean', default: true }
    ]
  },

  archive: {
    manifest_version: '0.1',
    id: 'archive',
    name: '压缩解压',
    version: '1.6.3',
    icon: 'zip',
    color: '#0ea5a4',
    category: 'file',
    size: '2.1 MB',
    status: 'ready',
    preinstalled: false,
    description: '先预览压缩包内容再解压，不必再装一整套压缩管家。',
    permissions: ['fs.read:archive', 'fs.write:extract'],
    commands: [
      { id: 'archive.preview', title: '预览压缩包' },
      { id: 'archive.extract_all', title: '解压全部', shortcut: 'Ctrl+E' }
    ],
    menus: [{ location: 'viewer.toolbar', command: 'archive.extract_all', label: '解压全部' }],
    views: [{
      id: 'main', title: '压缩解压',
      ui: {
        type: 'archive_explorer',
        props: {
          sandbox: true,
          preview_text: true,
          actions: ['extract_all'],
          archive_name: 'demo-bundle.zip'
        }
      }
    }],
    settings: [
      { key: 'keep_structure', label: '解压时保留目录结构', type: 'boolean', default: true }
    ]
  },

  download: {
    manifest_version: '0.1',
    id: 'download',
    name: '文件下载',
    version: '2.0.5',
    icon: 'download',
    color: '#16a34a',
    category: 'file',
    size: '1.8 MB',
    status: 'ready',
    preinstalled: false,
    description: '多任务并发下载，进度、速度、暂停恢复一目了然。',
    permissions: ['network.http', 'fs.write:downloads'],
    commands: [
      { id: 'download.add', title: '新建下载', shortcut: 'Ctrl+N' },
      { id: 'download.save_as', title: '另存为' }
    ],
    menus: [{ location: 'app.launcher', command: 'download.add', label: '新建下载' }],
    views: [{
      id: 'main', title: '文件下载',
      ui: {
        type: 'download_manager',
        props: { max_concurrent: 3, demo_mode: true, speed_mbps: 2.4 }
      }
    }],
    settings: [
      { key: 'max_concurrent', label: '最大并发数', type: 'number', default: 3, min: 1, max: 8 }
    ]
  },

  editor: {
    manifest_version: '0.1',
    id: 'editor',
    name: '文本编辑器',
    version: '1.8.0',
    icon: 'pen',
    color: '#f59e0b',
    category: 'doc',
    size: '0.9 MB',
    status: 'ready',
    preinstalled: true,
    description: '轻量文本与 Markdown 编辑，行号、统计、随时保存。',
    permissions: ['fs.read', 'fs.write', 'storage.local'],
    commands: [
      { id: 'editor.save', title: '保存', shortcut: 'Ctrl+S' },
      { id: 'editor.download', title: '下载 .md' },
      { id: 'editor.clear', title: '清空' }
    ],
    menus: [{ location: 'viewer.toolbar', command: 'editor.save', label: '保存' }],
    views: [{
      id: 'main', title: '文本编辑器',
      ui: {
        type: 'text_editor',
        props: { syntax: 'markdown', persist: 'localStorage', line_numbers: true, tab_size: 2 }
      }
    }],
    settings: [
      { key: 'tab_size', label: '缩进空格数', type: 'number', default: 2, min: 1, max: 8 },
      { key: 'auto_save', label: '自动保存', type: 'boolean', default: true }
    ]
  },

  search: {
    manifest_version: '0.1',
    id: 'search',
    name: '软件搜索',
    version: '1.3.2',
    icon: 'search',
    color: '#3b82f6',
    category: 'util',
    size: '0.6 MB',
    status: 'ready',
    preinstalled: true,
    description: '应用、插件、命令一处搜全，Ctrl K 随叫随到。',
    permissions: ['index:apps', 'index:plugins', 'index:commands', 'index:files'],
    commands: [{ id: 'search.open', title: '呼出全局搜索', shortcut: 'Ctrl+K' }],
    menus: [{ location: 'app.topbar', command: 'search.open', label: '全局搜索' }],
    views: [{
      id: 'main', title: '软件搜索',
      ui: {
        type: 'search_hub',
        props: { sources: ['apps', 'plugins', 'commands', 'files'], shortcut: 'Ctrl+K' }
      }
    }],
    settings: []
  },

  convert: {
    manifest_version: '0.1',
    id: 'convert',
    name: '图片格式转换',
    version: '1.1.0',
    icon: 'swap',
    color: '#ec4899',
    category: 'media',
    size: '1.2 MB',
    status: 'ready',
    preinstalled: false,
    description: 'PNG / JPEG / WebP 互转，质量随心调，导出立等可取。',
    permissions: ['fs.read:image/*', 'fs.write:image/*'],
    commands: [
      { id: 'convert.pick', title: '选择图片' },
      { id: 'convert.run', title: '转换并下载', shortcut: 'Ctrl+Enter' }
    ],
    menus: [{ location: 'viewer.toolbar', command: 'convert.run', label: '转换并下载' }],
    views: [{
      id: 'main', title: '图片格式转换',
      ui: {
        type: 'image_converter',
        props: { targets: ['png', 'jpeg', 'webp'], quality: true, max_quality: 100 }
      }
    }],
    settings: [
      { key: 'default_format', label: '默认输出格式', type: 'select', options: ['PNG', 'JPEG', 'WebP'], default: 'PNG' },
      { key: 'default_quality', label: '默认画质', type: 'number', default: 92, min: 20, max: 100 }
    ]
  },

  audio: {
    manifest_version: '0.1',
    id: 'audio',
    name: '音频播放',
    version: '1.2.0',
    icon: 'music',
    color: '#14b8a6',
    category: 'media',
    size: '2.6 MB',
    status: 'ready',
    preinstalled: false,
    description: '本地音频播放，带实时频谱可视化。',
    permissions: ['fs.read:audio/*', 'audio.output'],
    commands: [
      { id: 'audio.open_local', title: '选择音频文件', shortcut: 'Ctrl+O' },
      { id: 'audio.play_pause', title: '播放/暂停', shortcut: 'Space' }
    ],
    menus: [{ location: 'viewer.toolbar', command: 'audio.open_local', label: '选择音频文件' }],
    views: [{
      id: 'main', title: '音频播放',
      ui: {
        type: 'audio_player',
        props: { accept: 'audio/*', visualizer: 'bars', formats: ['mp3', 'wav', 'm4a', 'ogg', 'flac'] }
      }
    }],
    settings: []
  },

  board: {
    manifest_version: '0.1',
    id: 'board',
    name: '白板便签',
    version: '1.0.4',
    icon: 'board',
    color: '#eab308',
    category: 'util',
    size: '1.4 MB',
    status: 'ready',
    preinstalled: false,
    description: '随手画一画、写一写，导出 PNG 随时分享。',
    permissions: ['fs.write:image/png', 'input.pointer'],
    commands: [
      { id: 'board.export', title: '导出 PNG', shortcut: 'Ctrl+S' },
      { id: 'board.clear', title: '清空画布' }
    ],
    menus: [{ location: 'viewer.toolbar', command: 'board.export', label: '导出 PNG' }],
    views: [{
      id: 'main', title: '白板便签',
      ui: {
        type: 'whiteboard',
        props: {
          tools: ['pen', 'eraser'],
          colors: ['#111827', '#4f7cff', '#ff7849', '#14b8a6', '#ec4899'],
          export: 'png'
        }
      }
    }],
    settings: []
  },

  hash: {
    manifest_version: '0.1',
    id: 'hash',
    name: '哈希校验',
    version: '1.0.2',
    icon: 'hash',
    color: '#64748b',
    category: 'util',
    size: '0.5 MB',
    status: 'ready',
    preinstalled: false,
    description: '本地计算 SHA-256 / SHA-512，校验文件完整性。',
    permissions: ['fs.read'],
    commands: [
      { id: 'hash.pick', title: '选择文件', shortcut: 'Ctrl+O' },
      { id: 'hash.compare', title: '比对校验值' }
    ],
    menus: [{ location: 'viewer.toolbar', command: 'hash.pick', label: '选择文件' }],
    views: [{
      id: 'main', title: '哈希校验',
      ui: {
        type: 'hash_checker',
        props: { algorithms: ['SHA-256', 'SHA-512'], compare: true }
      }
    }],
    settings: []
  },

  pdf: {
    manifest_version: '0.1',
    id: 'pdf',
    name: 'PDF 阅读',
    version: '1.4.0',
    icon: 'pdf',
    color: '#ef4444',
    category: 'doc',
    size: '3.8 MB',
    status: 'ready',
    preinstalled: false,
    description: '本地 PDF 即开即读，不弹广告、不催会员。',
    permissions: ['fs.read:.pdf'],
    commands: [{ id: 'pdf.open_local', title: '选择 PDF 文件', shortcut: 'Ctrl+O' }],
    menus: [{ location: 'viewer.toolbar', command: 'pdf.open_local', label: '选择 PDF 文件' }],
    views: [{
      id: 'main', title: 'PDF 阅读',
      ui: {
        type: 'pdf_reader',
        props: { accept: '.pdf', engine: 'system' }
      }
    }],
    settings: [
      { key: 'fit_width', label: '默认适应页宽', type: 'boolean', default: true }
    ]
  },

  focus: {
    manifest_version: '0.1',
    id: 'focus',
    name: '番茄钟',
    version: '1.0.0',
    icon: 'clock',
    color: '#e11d48',
    category: 'util',
    size: '0.8 MB',
    status: 'ready',
    preinstalled: false,
    description: '纯声明式插件示例：没有自定义视图代码，界面完全由 manifest 的 ui 配置渲染。',
    permissions: ['timer', 'notifications'],
    commands: [
      { id: 'focus.start', title: '开始专注', shortcut: 'Ctrl+Alt+F' },
      { id: 'focus.pause', title: '暂停' },
      { id: 'focus.reset', title: '重置计时' }
    ],
    menus: [{ location: 'app.launcher', command: 'focus.start', label: '开始专注' }],
    views: [{
      id: 'main', title: '番茄钟',
      ui: {
        type: 'stack',
        gap: 14,
        children: [
          { type: 'text', style: 'h2', text: '专注计时' },
          { type: 'text', style: 'muted', text: '这个插件没有自定义视图代码——标题、计时器、按钮和进度条全部来自 manifest 里的 ui 声明。' },
          {
            type: 'timer',
            id: 'pomodoro',
            work_setting: 'work_minutes',
            rest_setting: 'break_minutes',
            bind: { start: 'focus.start', pause: 'focus.pause', reset: 'focus.reset' }
          },
          {
            type: 'row',
            gap: 8,
            children: [
              { type: 'badge', text: '声明式组件' },
              { type: 'badge', text: '零自定义渲染代码' }
            ]
          },
          { type: 'progress', id: 'cycle', label: '本轮进度', value: 0 }
        ]
      }
    }],
    settings: [
      { key: 'work_minutes', label: '专注时长（分钟）', type: 'number', default: 25, min: 5, max: 90 },
      { key: 'break_minutes', label: '休息时长（分钟）', type: 'number', default: 5, min: 1, max: 30 },
      { key: 'auto_next', label: '自动开始下一轮', type: 'boolean', default: false }
    ]
  },

  lan: {
    manifest_version: '0.1', id: 'lan', name: '局域网快传', version: '0.9', icon: 'wifi', color: '#22c55e',
    category: 'file', size: '—', status: 'soon', preinstalled: false,
    description: '同一 Wi-Fi 下跨设备秒传大文件，不经过云端。',
    permissions: ['network.lan'], commands: [], menus: [], views: [], settings: []
  },
  clip: {
    manifest_version: '0.1', id: 'clip', name: '剪贴板历史', version: '0.8', icon: 'clip', color: '#6366f1',
    category: 'util', size: '—', status: 'soon', preinstalled: false,
    description: '复制过的文字、图片随时找回，本地加密存储。',
    permissions: ['clipboard.read'], commands: [], menus: [], views: [], settings: []
  },
  disk: {
    manifest_version: '0.1', id: 'disk', name: '磁盘空间分析', version: '0.7', icon: 'pie', color: '#f97316',
    category: 'util', size: '—', status: 'soon', preinstalled: false,
    description: '一眼看清是谁吃掉了磁盘，重复文件一键定位。',
    permissions: ['fs.scan'], commands: [], menus: [], views: [], settings: []
  },
  ai: {
    manifest_version: '0.1', id: 'ai', name: 'AI 助手侧栏', version: '0.6', icon: 'spark', color: '#7c5cff',
    category: 'util', size: '—', status: 'soon', preinstalled: false,
    description: '在任何文档里呼出，总结、翻译、改写不离开当前窗口。',
    permissions: ['network.http'], commands: [], menus: [], views: [], settings: []
  }
};

(function () {
  const order = ['image', 'office', 'video', 'archive', 'download', 'editor', 'search',
    'convert', 'audio', 'board', 'hash', 'pdf', 'focus', 'lan', 'clip', 'disk', 'ai'];
  const ns = window.ONESOFT;
  ns.manifests = window.ONESOFT_MANIFESTS;
  ns.plugins = order.map(id => {
    const m = window.ONESOFT_MANIFESTS[id];
    return Object.assign({}, m, { cat: m.category, desc: m.description });
  });
})();
