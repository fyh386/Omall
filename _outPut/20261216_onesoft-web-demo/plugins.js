function svgArt(inner, w = 1200, h = 800) {
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}">${inner}</svg>`;
  return 'data:image/svg+xml;charset=utf-8,' + encodeURIComponent(svg);
}

window.ONESOFT = {
  categories: [
    { id: 'all', name: '全部' },
    { id: 'media', name: '媒体' },
    { id: 'doc', name: '文档' },
    { id: 'file', name: '文件工具' },
    { id: 'util', name: '效率工具' }
  ],

  images: [
    {
      name: 'morning-mist.svg', label: '晨雾山谷', w: 1200, h: 800, size: '248 KB',
      src: svgArt(`
        <defs>
          <linearGradient id="sky" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0" stop-color="#cfe3ff"/><stop offset=".55" stop-color="#ffe9d6"/><stop offset="1" stop-color="#fff8ee"/>
          </linearGradient>
          <linearGradient id="hillA" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0" stop-color="#9dc0ea"/><stop offset="1" stop-color="#7aa2d8"/>
          </linearGradient>
          <linearGradient id="hillB" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0" stop-color="#4f7dbb"/><stop offset="1" stop-color="#2f5d9e"/>
          </linearGradient>
        </defs>
        <rect width="1200" height="800" fill="url(#sky)"/>
        <circle cx="830" cy="230" r="150" fill="#fff" opacity=".35"/>
        <circle cx="830" cy="230" r="92" fill="#fff" opacity=".85"/>
        <path d="M0 500 C210 420 380 460 570 492 S970 420 1200 486 V800 H0Z" fill="#b9d2f0" opacity=".75"/>
        <path d="M0 566 C240 500 470 546 700 574 S1040 508 1200 560 V800 H0Z" fill="url(#hillA)"/>
        <path d="M0 664 C260 606 520 650 780 656 S1080 616 1200 646 V800 H0Z" fill="url(#hillB)"/>
        <path d="M120 300 q22 -18 44 0 M180 330 q18 -14 36 0 M900 330 q20 -16 40 0" stroke="#4c5d7a" stroke-width="5" fill="none" stroke-linecap="round" opacity=".55"/>
        <rect x="0" y="742" width="1200" height="58" fill="#1f3f70" opacity=".55"/>
      `)
    },
    {
      name: 'geometry-forms.svg', label: '几何构成', w: 1200, h: 800, size: '196 KB',
      src: svgArt(`
        <defs>
          <linearGradient id="bg2" x1="0" y1="0" x2="1" y2="1">
            <stop offset="0" stop-color="#f7efe2"/><stop offset="1" stop-color="#efe2cc"/>
          </linearGradient>
        </defs>
        <rect width="1200" height="800" fill="url(#bg2)"/>
        <circle cx="300" cy="300" r="190" fill="#3b5bfd"/>
        <rect x="500" y="120" width="230" height="230" rx="28" fill="#ff7849"/>
        <path d="M800 470 L1010 470 L905 260 Z" fill="#111827"/>
        <rect x="150" y="520" width="420" height="150" rx="20" fill="#0ea5a4"/>
        <circle cx="880" cy="560" r="110" fill="none" stroke="#eab308" stroke-width="36"/>
        <rect x="740" y="160" width="300" height="60" rx="30" fill="#111827" opacity=".08"/>
        <path d="M90 120 h180 M90 160 h120" stroke="#111827" stroke-width="14" stroke-linecap="round"/>
      `)
    },
    {
      name: 'neon-night.svg', label: '霓虹夜色', w: 1200, h: 800, size: '312 KB',
      src: svgArt(`
        <defs>
          <linearGradient id="night" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0" stop-color="#0b1024"/><stop offset="1" stop-color="#1a1140"/>
          </linearGradient>
          <radialGradient id="glow1" cx=".5" cy=".5" r=".5">
            <stop offset="0" stop-color="#ff5fa2" stop-opacity=".9"/><stop offset="1" stop-color="#ff5fa2" stop-opacity="0"/>
          </radialGradient>
          <radialGradient id="glow2" cx=".5" cy=".5" r=".5">
            <stop offset="0" stop-color="#38e8ff" stop-opacity=".85"/><stop offset="1" stop-color="#38e8ff" stop-opacity="0"/>
          </radialGradient>
        </defs>
        <rect width="1200" height="800" fill="url(#night)"/>
        <circle cx="330" cy="360" r="260" fill="url(#glow1)"/>
        <circle cx="860" cy="420" r="300" fill="url(#glow2)"/>
        <circle cx="330" cy="360" r="96" fill="none" stroke="#ff8fc0" stroke-width="10"/>
        <circle cx="860" cy="420" r="130" fill="none" stroke="#7df3ff" stroke-width="10"/>
        <path d="M0 640 C260 600 430 650 640 640 S1040 596 1200 640 V800 H0Z" fill="#090d1c" opacity=".9"/>
        <path d="M0 690 C280 660 560 700 840 690 S1100 660 1200 686" stroke="#ff5fa2" stroke-width="6" fill="none" stroke-linecap="round" opacity=".8"/>
        <path d="M0 724 C320 700 680 736 1200 716" stroke="#38e8ff" stroke-width="6" fill="none" stroke-linecap="round" opacity=".7"/>
      `)
    }
  ],

  archive: {
    name: 'demo-bundle.zip',
    entries: [
      { name: '设计稿/', type: 'dir', size: '—' },
      { name: '设计稿/homepage-v3.fig', type: 'file', size: '14.2 MB', kind: 'fig' },
      { name: '设计稿/brand-tokens.json', type: 'file', size: '18 KB', kind: 'json',
        preview: '{\n  "accent": "#4f7cff",\n  "radius": 14,\n  "sidebar": "#10131a"\n}' },
      { name: 'docs/产品说明.md', type: 'file', size: '36 KB', kind: 'md',
        preview: '# OneSoft 产品说明\n\n一个轻量桌面，所有工具以插件形式按需安装。\n\n- 用不到的不装\n- 装上的都能用\n- 数据留在本机' },
      { name: 'docs/changelog.txt', type: 'file', size: '6 KB', kind: 'txt',
        preview: 'v0.1.0  首个网页版 Demo\nv0.2.0  插件市场支持安装 / 卸载\nv0.3.0  全局搜索统一入口' },
      { name: 'assets/hero-banner.png', type: 'file', size: '3.1 MB', kind: 'img' }
    ]
  },

  sampleNote: `# OneSoft 使用笔记

把所有顺手的小工具装进同一个地方。

## 为什么做 OneSoft

- 电脑越来越臃肿，每个小需求都对应一整套软件
- 为看一张图装一个查看器，为解一个压缩包装一个管家
- 其实 80% 的时间，我们只用到每个软件 10% 的功能

## 核心理念

1. **一个轻桌面**：查看、播放、编辑、解压、下载、搜索都在一个入口完成
2. **插件化**：用不到的不装，装上的随时可卸载
3. **声明式**：每个插件开场就声明功能注册与界面配置，宿主统一渲染

## 待办

- [ ] 试用插件市场里的「图片格式转换」
- [ ] 在左侧「插件声明」查看每个插件的 manifest
- [ ] 安装「番茄钟」，看看纯声明式插件的样子
`
};
