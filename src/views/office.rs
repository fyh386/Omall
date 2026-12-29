use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::component::text::{TextView, TextViewStyle};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Omall;
use crate::assets::{self, Icon};
use crate::manifest::Manifest;
use crate::office::{self, OfficeDoc};
use crate::prefs::Prefs;
use crate::theme;

#[derive(Clone)]
pub struct OfficeImageHandle {
    pub image: Arc<Image>,
    pub width: f32,
    pub height: f32,
}

pub struct OfficeState {
    pub path: Option<PathBuf>,
    pub file_name: String,
    pub format_label: String,
    pub size_label: String,
    pub doc: Option<OfficeDoc>,
    pub image_handles: Arc<HashMap<String, OfficeImageHandle>>,
    pending_image_release: Vec<Arc<Image>>,
    pub error: Option<String>,
    pub notice: Option<String>,
    pub find_open: bool,
    pub find_query: String,
    pub find_current: usize,
    pub find_scroll: ScrollHandle,
    segments: Vec<OfficeMdSegment>,
    find_indexes: Vec<Option<crate::views::FindTextIndex>>,
    find_cache: Option<(String, Vec<OfficeMatch>)>,
}

impl OfficeState {
    pub fn new() -> Self {
        Self {
            path: None,
            file_name: "未打开 Office 文件".into(),
            format_label: "—".into(),
            size_label: "—".into(),
            doc: None,
            image_handles: Arc::new(HashMap::new()),
            pending_image_release: Vec::new(),
            error: None,
            notice: None,
            find_open: false,
            find_query: String::new(),
            find_current: 0,
            find_scroll: ScrollHandle::new(),
            segments: Vec::new(),
            find_indexes: Vec::new(),
            find_cache: None,
        }
    }

    fn queue_current_images(&mut self) {
        let old = std::mem::replace(&mut self.image_handles, Arc::new(HashMap::new()));
        for asset in old.values() {
            self.pending_image_release.push(asset.image.clone());
        }
    }

    /// 把已不再使用的文档内嵌图片句柄交回 GPUI 资源缓存释放。
    pub fn drain_image_releases(&mut self, cx: &mut App) {
        for handle in self.pending_image_release.drain(..) {
            handle.release_asset(cx);
        }
    }

    /// 丢弃已解析文档并释放状态（功能关闭或关闭最后一个 Office 标签时调用）。
    pub fn release(&mut self, cx: &mut App) {
        self.path = None;
        self.file_name = "未打开 Office 文件".into();
        self.format_label = "—".into();
        self.size_label = "—".into();
        self.doc = None;
        self.queue_current_images();
        self.error = None;
        self.notice = None;
        self.find_open = false;
        self.find_query.clear();
        self.find_current = 0;
        self.rebuild_markdown_cache();
        self.drain_image_releases(cx);
    }

    /// 按当前文档重建分段与查找小写索引（仅文档变化时调用）。
    fn rebuild_markdown_cache(&mut self) {
        self.segments = match &self.doc {
            Some(OfficeDoc::Converted(c)) => split_office_markdown(&c.markdown),
            _ => Vec::new(),
        };
        self.find_indexes = self
            .segments
            .iter()
            .map(|seg| match seg {
                OfficeMdSegment::Text(text) => Some(crate::views::FindTextIndex::new(text)),
                OfficeMdSegment::Image { .. } => None,
            })
            .collect();
        self.find_cache = None;
    }

    /// 查找查询变化时重扫已缓存索引，查询未变时直接复用匹配结果。
    fn ensure_find_matches(&mut self) {
        let query = self.find_query.trim().to_string();
        if self.find_cache.as_ref().is_none_or(|(q, _)| q != &query) {
            let mut out = Vec::new();
            if !query.is_empty() {
                for (segment, index) in self.find_indexes.iter().enumerate() {
                    if let Some(index) = index {
                        for (start, end) in index.find(&query) {
                            out.push(OfficeMatch {
                                segment,
                                start,
                                end,
                            });
                        }
                    }
                }
            }
            self.find_cache = Some((query, out));
        }
    }

    fn find_matches_cached(&self) -> &[OfficeMatch] {
        self.find_cache
            .as_ref()
            .map(|(_, matches)| matches.as_slice())
            .unwrap_or(&[])
    }

    pub fn open(&mut self, path: PathBuf) {
        self.path = Some(path.clone());
        self.file_name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "Office 文档".into());
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        self.format_label = office::format_label(&ext).to_string();
        self.size_label = std::fs::metadata(&path)
            .map(|m| crate::views::format_size(m.len().min(usize::MAX as u64) as usize))
            .unwrap_or_else(|_| "—".into());
        self.doc = None;
        self.queue_current_images();
        self.error = None;
        self.notice = None;
        self.find_open = false;
        self.find_query.clear();
        self.find_current = 0;
        match office::load(&path) {
            Ok(doc) => {
                let mut handles = HashMap::new();
                if let OfficeDoc::Converted(converted) = &doc {
                    for (id, image) in &converted.images {
                        handles.insert(
                            id.clone(),
                            OfficeImageHandle {
                                image: Arc::new(Image::from_bytes(
                                    ImageFormat::Png,
                                    image.png.clone(),
                                )),
                                width: image.width.max(1) as f32,
                                height: image.height.max(1) as f32,
                            },
                        );
                    }
                }
                self.image_handles = Arc::new(handles);
                self.doc = Some(doc);
            }
            Err(e) => self.error = Some(e),
        }
        self.rebuild_markdown_cache();
    }
}

enum OfficeMdSegment {
    Text(SharedString),
    Image { alt: String, id: String },
}

fn split_office_markdown(md: &str) -> Vec<OfficeMdSegment> {
    let mut out = Vec::new();
    let mut text = String::new();
    for line in md.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("![")
            && let Some((alt, src)) = rest.split_once("](")
            && let Some(id) = src
                .strip_prefix("omall-office://")
                .and_then(|s| s.strip_suffix(')'))
        {
            if !text.trim().is_empty() {
                out.push(OfficeMdSegment::Text(SharedString::from(std::mem::take(
                    &mut text,
                ))));
            } else {
                text.clear();
            }
            out.push(OfficeMdSegment::Image {
                alt: alt.to_string(),
                id: id.to_string(),
            });
            continue;
        }
        text.push_str(line);
        text.push('\n');
    }
    if !text.trim().is_empty() {
        out.push(OfficeMdSegment::Text(SharedString::from(text)));
    }
    out
}

#[derive(Clone, Copy)]
struct OfficeMatch {
    segment: usize,
    start: usize,
    end: usize,
}

fn highlight_office_text(text: &str, ranges: &[(usize, usize, bool)]) -> String {
    let mut out = String::with_capacity(text.len() + ranges.len() * 16);
    let mut last = 0usize;
    for &(start, end, is_current) in ranges {
        if start < last || end > text.len() || start >= end {
            continue;
        }
        out.push_str(&text[last..start]);
        if is_current {
            out.push_str("<mark color=\"#fb923c\">");
        } else {
            out.push_str("<mark>");
        }
        out.push_str(&text[start..end]);
        out.push_str("</mark>");
        last = end;
    }
    out.push_str(&text[last..]);
    out
}

fn office_markdown_view(
    segments: &[OfficeMdSegment],
    source_md: &str,
    scale: f32,
    colors: &theme::ContentColors,
    images: Arc<HashMap<String, OfficeImageHandle>>,
    matches: &[OfficeMatch],
    current: usize,
    scroll: ScrollHandle,
) -> AnyElement {
    let mut text_style = TextViewStyle::default();
    text_style.heading_base_font_size = px(15. * scale);
    text_style.is_dark = colors.is_dark;
    // 按段落预分桶高亮范围，避免「段落数 × 匹配数」的全量过滤。
    let mut buckets: Vec<Vec<(usize, usize, bool)>> = vec![Vec::new(); segments.len()];
    for (i, m) in matches.iter().enumerate() {
        if let Some(bucket) = buckets.get_mut(m.segment) {
            bucket.push((m.start, m.end, i == current));
        }
    }
    let mut children: Vec<AnyElement> = Vec::new();
    for (idx, seg) in segments.iter().enumerate() {
        match seg {
            OfficeMdSegment::Text(text) => {
                let seg_ranges = &buckets[idx];
                let rendered = if seg_ranges.is_empty() {
                    text.clone()
                } else {
                    SharedString::from(highlight_office_text(text, seg_ranges))
                };
                children.push(
                    TextView::markdown(
                        SharedString::from(format!("office-markdown-{idx}")),
                        rendered,
                    )
                    .selectable(true)
                    .style(text_style.clone())
                    .w_full()
                    .into_any_element(),
                );
            }
            OfficeMdSegment::Image { alt, id } => {
                let el = match images.get(id) {
                    Some(asset) => {
                        let ratio = (asset.width / asset.height).max(0.01);
                        div()
                            .w_full()
                            .flex()
                            .justify_center()
                            .my(px(6.))
                            .child(
                                div()
                                    .w_full()
                                    .max_w(px(asset.width))
                                    .aspect_ratio(ratio)
                                    .child(
                                        img(asset.image.clone())
                                            .size_full()
                                            .object_fit(ObjectFit::Contain),
                                    ),
                            )
                            .into_any_element()
                    }
                    None => {
                        let label = if alt.trim().is_empty() {
                            format!("[图片无法加载：{id}]")
                        } else {
                            format!("[图片无法加载：{}]", alt.trim())
                        };
                        div()
                            .w_full()
                            .flex()
                            .justify_center()
                            .my(px(6.))
                            .child(
                                div()
                                    .px(px(10.))
                                    .py(px(6.))
                                    .rounded(theme::radius_xs())
                                    .bg(colors.soft)
                                    .text_size(theme::text_ui())
                                    .text_color(colors.muted)
                                    .child(label),
                            )
                            .into_any_element()
                    }
                };
                children.push(el);
            }
        }
    }
    if children.is_empty() {
        children.push(
            TextView::markdown("office-markdown", SharedString::from(source_md))
                .selectable(true)
                .style(text_style)
                .w_full()
                .into_any_element(),
        );
    }
    div()
        .id("office-scroll")
        .flex_1()
        .min_h_0()
        .w_full()
        .max_w(px(1040.))
        .h_full()
        .overflow_y_scroll()
        .track_scroll(&scroll)
        .p(px(26.))
        .rounded(theme::radius_md())
        .bg(colors.layer)
        .border_1()
        .border_color(colors.stroke)
        .flex()
        .flex_col()
        .gap(theme::space_sm())
        .children(children)
        .into_any_element()
}

impl Omall {
    fn office_find_matches_now(&mut self) -> Vec<OfficeMatch> {
        if !self.office.find_open {
            return Vec::new();
        }
        self.office.ensure_find_matches();
        self.office.find_matches_cached().to_vec()
    }

    pub(crate) fn open_office_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.image.pdf_find_open = false;
        self.office.find_open = true;
        let query = self.office.find_query.clone();
        self.find_input.update(cx, |state, cx| {
            state.set_value(query, window, cx);
            state.focus(window, cx);
        });
        cx.notify();
    }

    pub(crate) fn close_office_find(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.office.find_open = false;
        cx.notify();
    }

    pub(crate) fn office_find_prev(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.office_find_step(-1, cx);
    }

    pub(crate) fn office_find_next(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.office_find_step(1, cx);
    }

    pub(crate) fn office_find_step(&mut self, delta: isize, cx: &mut Context<Self>) {
        let matches = self.office_find_matches_now();
        if matches.is_empty() {
            self.office.find_current = 0;
            cx.notify();
            return;
        }
        let len = matches.len() as isize;
        let cur = (self.office.find_current as isize + delta).rem_euclid(len) as usize;
        self.office.find_current = cur;
        self.office.find_scroll.scroll_to_item(matches[cur].segment);
        cx.notify();
    }

    pub(crate) fn office_find_refresh(&mut self, cx: &mut Context<Self>) {
        self.office.find_current = 0;
        let matches = self.office_find_matches_now();
        if let Some(first) = matches.first() {
            self.office.find_scroll.scroll_to_item(first.segment);
        }
        cx.notify();
    }

    pub fn render_office(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.office.drain_image_releases(cx);
        let manifest: &Manifest = &self.manifests.office;
        let style = cx.global::<Prefs>().style_for("office", manifest.style());
        let fields = manifest.status_fields();
        let colors = theme::content_colors(&style);
        let paper = colors.paper;
        let toolbar_bg = colors.toolbar;
        let ink = colors.ink;
        let muted = colors.muted;
        let accent = colors.accent;
        let line = colors.line;

        let scale = (cx.global::<Prefs>().office_font_scale_percent as f32 / 100.0).clamp(0.8, 1.3);
        let notice = self.office.notice.clone();
        let error = self.office.error.clone();
        if self.office.find_open {
            self.office.ensure_find_matches();
        }
        let matches: &[OfficeMatch] = if self.office.find_open {
            self.office.find_matches_cached()
        } else {
            &[]
        };
        let office_find_total = matches.len();
        let find_current = if matches.is_empty() {
            0
        } else {
            self.office.find_current.min(matches.len() - 1)
        };
        let find_bar = self.office.find_open.then(|| {
            let status = crate::views::find_status(find_current, office_find_total);
            crate::views::render_find_bar(
                "office-find",
                &self.find_input,
                status,
                cx,
                Omall::office_find_prev,
                Omall::office_find_next,
                Omall::close_office_find,
            )
        });

        let card = div()
            .size_full()
            .flex()
            .flex_col()
            .rounded(theme::radius_card())
            .border_1()
            .border_color(line)
            .bg(paper)
            .overflow_hidden();

        let body: AnyElement = if let Some(err) = error {
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(10.))
                .bg(paper)
                .child(assets::icon(Icon::Office, 32., muted))
                .child(
                    div()
                        .text_size(px(14.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(ink)
                        .child(crate::i18n::t("无法预览该 Office 文件")),
                )
                .child(
                    div()
                        .max_w(px(520.))
                        .text_size(theme::text_ui())
                        .line_height(relative(1.6))
                        .text_color(muted)
                        .child(err),
                )
                .into_any_element()
        } else if let Some(doc) = &self.office.doc {
            let handles = self.office.image_handles.clone();
            match doc {
                OfficeDoc::Converted(converted) => {
                    let scroll = self.office.find_scroll.clone();
                    div()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .flex()
                        .justify_center()
                        .p(theme::space_xl())
                        .child(office_markdown_view(
                            &self.office.segments,
                            &converted.markdown,
                            scale,
                            &colors,
                            handles,
                            matches,
                            find_current,
                            scroll,
                        ))
                        .into_any_element()
                }
                OfficeDoc::Legacy(msg) => {
                    let content: AnyElement = div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(10.))
                        .child(assets::icon(Icon::Office, 34., muted))
                        .child(
                            div()
                                .text_size(px(14.))
                                .font_weight(FontWeight::BOLD)
                                .text_color(ink)
                                .child(crate::i18n::t("旧版 Office 格式")),
                        )
                        .child(
                            div()
                                .max_w(px(520.))
                                .text_size(theme::text_ui())
                                .line_height(relative(1.6))
                                .text_color(muted)
                                .child(msg.clone()),
                        )
                        .into_any_element();
                    let pad = 24.0;
                    div()
                        .id("office-scroll")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .p(px(pad))
                        .child(content)
                        .into_any_element()
                }
            }
        } else {
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(theme::space_sm())
                .bg(paper)
                .child(assets::icon(Icon::Office, 34., muted))
                .child(
                    div()
                        .text_size(px(15.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(ink)
                        .child(crate::i18n::t("打开 Office 文件")),
                )
                .child(
                    div()
                        .text_size(theme::text_ui())
                        .text_color(muted)
                        .child(crate::i18n::t("支持 DOCX / XLSX / PPTX 内嵌预览（含图片）；DOC / XLS / PPT 可点击工具栏「编辑」用系统 Office 打开")),
                )
                .child(
                    div()
                        .id("office-open-btn")
                        .mt(px(6.))
                        .h(px(32.))
                        .px(px(14.))
                        .flex()
                        .items_center()
                        .rounded(theme::radius_xs())
                        .cursor_pointer()
                        .bg(theme::success())
                        .text_size(theme::text_meta())
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme::hex(0xffffff))
                        .hover(|s| s.bg(theme::success_press()))
                        .child(crate::i18n::t("打开 Office 文件"))
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.handle_command("office.open", window, cx);
                        })),
                )
                .into_any_element()
        };

        let field_text = |field: &str| -> Option<String> {
            match field {
                "format" => Some(self.office.format_label.clone()),
                "size" => Some(self.office.size_label.clone()),
                _ => None,
            }
        };
        let status_items: Vec<AnyElement> = fields
            .iter()
            .filter_map(|f| field_text(f))
            .map(|v| {
                div()
                    .text_size(theme::text_meta())
                    .text_color(muted)
                    .child(v)
                    .into_any_element()
            })
            .collect();
        let status = div()
            .h(px(28.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(theme::space_lg())
            .px(px(14.))
            .bg(toolbar_bg)
            .border_t_1()
            .border_color(line)
            .children(status_items)
            .child(div().flex_1())
            .when_some(notice, |d, n| {
                d.child(
                    div()
                        .text_size(theme::text_meta())
                        .text_color(accent)
                        .child(n),
                )
            });

        card.when_some(find_bar, |d, bar| d.child(bar))
            .child(body)
            .child(status)
            .capture_any_mouse_down(cx.listener(|this, ev: &MouseDownEvent, _window, cx| {
                this.begin_view_context_menu(ev, cx);
            }))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{OfficeMdSegment, split_office_markdown};

    #[test]
    fn splits_office_markdown_image_blocks() {
        let md =
            "## 幻灯片 1\n\n![配图](omall-office://img1)\n\n正文\n\n![图2](omall-office://img2)";
        let segs = split_office_markdown(md);
        assert_eq!(segs.len(), 4);
        assert!(matches!(&segs[0], OfficeMdSegment::Text(t) if t.contains("幻灯片 1")));
        assert!(
            matches!(&segs[1], OfficeMdSegment::Image { alt, id } if alt == "配图" && id == "img1")
        );
        assert!(matches!(&segs[2], OfficeMdSegment::Text(t) if t.trim() == "正文"));
        assert!(
            matches!(&segs[3], OfficeMdSegment::Image { alt, id } if alt == "图2" && id == "img2")
        );
    }
}
