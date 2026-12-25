use std::io::Cursor;

use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};

pub const SAMPLE_TEXT: &str = r#"omall 轻桌面 · 文本编辑器
============================

这是一份用于演示「文本编辑器」视图的示例文件。

视图特点：
  - 纸面风格（paper / light），暖色纸底与深色墨迹
  - 全高代码编辑区，等宽字体
  - 底部状态栏实时显示行列、字数与编码

你可以直接修改这段文字，状态栏会同步变化。
按工具栏的「打开文本」可以换一个本地文件，按「保存」写回磁盘。

试试看：
  1. 在下面随便输入几个字
  2. 观察状态栏的「行 / 列 / 字符 / 词」
  3. 用鼠标选中一段文字再输入

— 本地优先，数据留在本机 —
"#;

pub const SAMPLE_MARKDOWN: &str = r#"# omall 轻桌面

> 把臃肿的软件，收进一个轻桌面。

omall 是系统里**唯一的文件默认查看程序**：所有文件格式都关联到它，双击后由**文件路由**判断类型，再交给对应插件，用插件声明的界面配置渲染出对应风格的视图。

## 为什么做 omall

- 电脑越来越臃肿，每个小需求都对应一整套软件
- 为看一张图装一个查看器，为解一个压缩包装一个管家
- 其实 80% 的时间，我们只用到每个软件 10% 的功能

## 核心理念

1. **一个轻桌面**：查看、播放、编辑、解压、下载、搜索都在一个入口完成
2. **插件化**：用不到的不装，装上的随时可卸载
3. **声明式**：每个插件开场就声明功能注册与界面配置，宿主统一渲染

### 插件声明示例

插件在 `manifest.json` 中声明自己需要的一切：

```json
{
  "id": "omall.viewer.image",
  "commands": ["image.open", "image.zoom_in", "image.rotate"],
  "views": { "main": { "style": { "surface": "dark" } } }
}
```

### 路由规则

| 文件类型 | 视图 | 风格 |
| --- | --- | --- |
| 图片 | image_viewport | dark |
| 文本 | code_editor | paper |
| Markdown | markdown_preview | paper |

---

## 待办

- [ ] 在「文本编辑器」里改一段文字
- [ ] 按 `Ctrl+E` 在阅读与编辑之间切换
- [ ] 试用图像查看的缩放与旋转

*用 Rust + GPUI 原生绘制，不使用 WebView2。*
"#;

pub fn encode_png(image: &DynamicImage) -> Vec<u8> {
    let mut cursor = Cursor::new(Vec::new());
    image
        .write_to(&mut cursor, ImageFormat::Png)
        .expect("encode png");
    cursor.into_inner()
}

fn clamp_u8(v: f32) -> u8 {
    v.round().clamp(0., 255.) as u8
}

fn mix(base: (f32, f32, f32), over: (u8, u8, u8), alpha: f32) -> (f32, f32, f32) {
    let a = alpha.clamp(0., 1.);
    (
        base.0 * (1. - a) + over.0 as f32 * a,
        base.1 * (1. - a) + over.1 as f32 * a,
        base.2 * (1. - a) + over.2 as f32 * a,
    )
}

pub fn morning_mist() -> DynamicImage {
    let (w, h) = (1200u32, 800u32);
    let mut img = RgbaImage::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let xn = x as f32 / w as f32;
            let yn = y as f32 / h as f32;
            // sky gradient
            let mut c = if yn < 0.55 {
                let t = yn / 0.55;
                mix((207., 227., 255.), (255, 233, 214), t)
            } else {
                let t = (yn - 0.55) / 0.45;
                mix((255., 233., 214.), (255, 248, 238), t)
            };
            // sun with halo
            let dx = x as f32 - 0.692 * w as f32;
            let dy = y as f32 - 0.288 * h as f32;
            let d = (dx * dx + dy * dy).sqrt();
            if d < 150. {
                c = mix(c, (255, 255, 255), 0.35 * (1. - d / 150.));
            }
            if d < 92. {
                c = mix(c, (255, 255, 255), 0.85);
            }
            // hills
            let hill1 = h as f32
                * (0.615 + 0.045 * (xn * 3.6 + 0.3).sin() - 0.035 * (xn * 6.9 + 1.1).sin());
            if (y as f32) > hill1 {
                c = mix(c, (185, 210, 240), 0.75);
            }
            let hill2 =
                h as f32 * (0.705 + 0.04 * (xn * 4.4 + 1.4).sin() - 0.025 * (xn * 8.2 + 0.4).sin());
            if (y as f32) > hill2 {
                c = mix(c, (150, 185, 225), 0.92);
            }
            let hill3 =
                h as f32 * (0.805 + 0.035 * (xn * 5.1 + 2.2).sin() - 0.02 * (xn * 9.7 + 0.9).sin());
            if (y as f32) > hill3 {
                c = mix(c, (47, 93, 158), 0.97);
            }
            if yn > 0.927 {
                c = mix(c, (31, 63, 112), 0.55);
            }
            img.put_pixel(
                x,
                y,
                Rgba([clamp_u8(c.0), clamp_u8(c.1), clamp_u8(c.2), 255]),
            );
        }
    }
    DynamicImage::ImageRgba8(img)
}

fn in_rounded_rect(x: f32, y: f32, rx: f32, ry: f32, rw: f32, rh: f32, r: f32) -> bool {
    if x < rx || y < ry || x > rx + rw || y > ry + rh {
        return false;
    }
    let cx = if x < rx + r {
        rx + r
    } else if x > rx + rw - r {
        rx + rw - r
    } else {
        x
    };
    let cy = if y < ry + r {
        ry + r
    } else if y > ry + rh - r {
        ry + rh - r
    } else {
        y
    };
    let dx = x - cx;
    let dy = y - cy;
    dx * dx + dy * dy <= r * r
}

fn in_triangle(px: f32, py: f32, a: (f32, f32), b: (f32, f32), c: (f32, f32)) -> bool {
    let d1 = (px - b.0) * (a.1 - b.1) - (a.0 - b.0) * (py - b.1);
    let d2 = (px - c.0) * (b.1 - c.1) - (b.0 - c.0) * (py - c.1);
    let d3 = (px - a.0) * (c.1 - a.1) - (c.0 - a.0) * (py - a.1);
    let neg = d1 < 0. || d2 < 0. || d3 < 0.;
    let pos = d1 > 0. || d2 > 0. || d3 > 0.;
    !(neg && pos)
}

pub fn geometry_forms() -> DynamicImage {
    let (w, h) = (1200u32, 800u32);
    let mut img = RgbaImage::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let t = (x as f32 + y as f32) / (w + h) as f32;
            let mut c = mix((247., 239., 226.), (239, 226, 204), t);
            let (fx, fy) = (x as f32, y as f32);
            // blue circle
            if (fx - 300.).powi(2) + (fy - 300.).powi(2) <= 190.0f32.powi(2) {
                c = (59., 91., 253.);
            }
            // orange rounded rect
            if in_rounded_rect(fx, fy, 500., 120., 230., 230., 28.) {
                c = (255., 120., 73.);
            }
            // dark triangle
            if in_triangle(fx, fy, (800., 470.), (1010., 470.), (905., 260.)) {
                c = (17., 24., 39.);
            }
            // teal rounded rect
            if in_rounded_rect(fx, fy, 150., 520., 420., 150., 20.) {
                c = (14., 165., 164.);
            }
            // yellow ring
            let rd = ((fx - 880.).powi(2) + (fy - 560.).powi(2)).sqrt();
            if (rd - 110.).abs() <= 18. {
                c = (234., 179., 8.);
            }
            // top-left dark bars
            if ((90. ..=270.).contains(&fx) && (113. ..=127.).contains(&fy))
                || ((90. ..=210.).contains(&fx) && (153. ..=167.).contains(&fy))
            {
                c = (17., 24., 39.);
            }
            img.put_pixel(
                x,
                y,
                Rgba([clamp_u8(c.0), clamp_u8(c.1), clamp_u8(c.2), 255]),
            );
        }
    }
    DynamicImage::ImageRgba8(img)
}

pub fn neon_night() -> DynamicImage {
    let (w, h) = (1200u32, 800u32);
    let mut img = RgbaImage::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let yn = y as f32 / h as f32;
            let mut c = mix((11., 16., 36.), (26, 17, 64), yn);
            let (fx, fy) = (x as f32, y as f32);
            // pink glow
            let d1 = ((fx - 330.).powi(2) + (fy - 360.).powi(2)).sqrt();
            if d1 < 260. {
                c = mix(c, (255, 95, 162), 0.9 * (1. - d1 / 260.).powf(1.6));
            }
            // cyan glow
            let d2 = ((fx - 860.).powi(2) + (fy - 420.).powi(2)).sqrt();
            if d2 < 300. {
                c = mix(c, (56, 232, 255), 0.85 * (1. - d2 / 300.).powf(1.6));
            }
            // rings
            if (d1 - 96.).abs() <= 5. {
                c = (255., 143., 192.);
            }
            if (d2 - 130.).abs() <= 5. {
                c = (125., 243., 255.);
            }
            // horizon
            let horizon = h as f32 * (0.80 + 0.02 * (fx * 0.004).sin());
            if fy > horizon {
                c = mix(c, (9, 13, 28), 0.9);
            }
            // neon lines
            let l1 = 690. + 18. * (fx * 0.005).sin();
            if fy > horizon && (fy - l1).abs() <= 3. {
                c = mix(c, (255, 95, 162), 0.85);
            }
            let l2 = 724. + 14. * (fx * 0.004 + 1.2).sin();
            if fy > horizon && (fy - l2).abs() <= 3. {
                c = mix(c, (56, 232, 255), 0.75);
            }
            img.put_pixel(
                x,
                y,
                Rgba([clamp_u8(c.0), clamp_u8(c.1), clamp_u8(c.2), 255]),
            );
        }
    }
    DynamicImage::ImageRgba8(img)
}

pub fn sample_images() -> Vec<(&'static str, DynamicImage)> {
    vec![
        ("morning-mist.png", morning_mist()),
        ("geometry-forms.png", geometry_forms()),
        ("neon-night.png", neon_night()),
    ]
}
