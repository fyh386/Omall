//! 系统监控视图：Argus Network 风格端口占用表，展示进程、协议、本地/远程地址与状态。

use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Omall;
use crate::assets::{self, Icon};
use crate::system_monitor::{
    self, PortEntry, PortProtocolFilter, PortSort, PortStateFilter, TcpState,
};
use crate::theme;

const REFRESH_INTERVAL: Duration = Duration::from_secs(2);

#[derive(Clone, Copy)]
enum MonitorAction {
    State(PortStateFilter),
    Protocol(PortProtocolFilter),
    ClearFilters,
}

pub struct MonitorState {
    pub file_name: String,
    pub input: Entity<InputState>,
    pub query: String,
    pub state_filter: PortStateFilter,
    pub protocol_filter: PortProtocolFilter,
    pub sort: PortSort,
    pub sort_desc: bool,
    pub entries: Vec<PortEntry>,
    pub loading: bool,
    pub error: Option<String>,
    rx: Option<Receiver<Result<Vec<PortEntry>, String>>>,
    next_refresh: Instant,
    _sub: Subscription,
}

impl MonitorState {
    pub fn new(window: &mut Window, cx: &mut Context<Omall>) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(crate::i18n::t("搜索端口、地址或进程…"))
        });
        let sub = cx.subscribe_in(
            &input,
            window,
            |this: &mut Omall, input, ev: &InputEvent, _window, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.monitor.query = input.read(cx).value().to_string();
                    cx.notify();
                }
            },
        );
        Self {
            file_name: "系统监控".into(),
            input,
            query: String::new(),
            state_filter: PortStateFilter::Occupied,
            protocol_filter: PortProtocolFilter::All,
            sort: PortSort::LocalPort,
            sort_desc: false,
            entries: Vec::new(),
            loading: false,
            error: None,
            rx: None,
            next_refresh: Instant::now() - REFRESH_INTERVAL,
            _sub: sub,
        }
    }

    pub fn is_loading(&self) -> bool {
        self.loading
    }

    pub fn ensure_started(&mut self) {
        if self.entries.is_empty() && !self.loading && self.error.is_none() {
            self.refresh();
        }
    }

    pub fn refresh(&mut self) {
        if self.loading {
            return;
        }
        self.loading = true;
        self.error = None;
        let (tx, rx) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("omall-port-scan".into())
            .spawn(move || {
                let result = crate::system_monitor::list_ports();
                let _ = tx.send(result);
            });
        if spawned.is_err() {
            self.loading = false;
            self.error = Some("无法启动端口采集线程".into());
            return;
        }
        self.rx = Some(rx);
    }

    /// 页面可见时按间隔自动刷新；返回是否新发起了采集。
    pub fn maybe_refresh(&mut self) -> bool {
        if self.loading || Instant::now() < self.next_refresh {
            return false;
        }
        self.refresh();
        true
    }

    /// 轮询后台采集结果；有更新返回 true。
    pub fn poll(&mut self) -> bool {
        let result = match self.rx.as_ref() {
            Some(rx) => rx.try_recv(),
            None => return false,
        };
        match result {
            Ok(Ok(mut entries)) => {
                self.rx = None;
                self.loading = false;
                self.error = None;
                system_monitor::sort_ports(&mut entries, self.sort, self.sort_desc);
                self.entries = entries;
                self.next_refresh = Instant::now() + REFRESH_INTERVAL;
                true
            }
            Ok(Err(err)) => {
                self.rx = None;
                self.loading = false;
                self.error = Some(err);
                self.next_refresh = Instant::now() + REFRESH_INTERVAL;
                true
            }
            Err(TryRecvError::Empty) => false,
            Err(TryRecvError::Disconnected) => {
                self.rx = None;
                self.loading = false;
                self.error = Some("端口采集线程异常退出".into());
                self.next_refresh = Instant::now() + REFRESH_INTERVAL;
                true
            }
        }
    }

    pub fn toggle_sort(&mut self, key: PortSort) {
        if self.sort == key {
            self.sort_desc = !self.sort_desc;
        } else {
            self.sort = key;
            self.sort_desc = false;
        }
        system_monitor::sort_ports(&mut self.entries, self.sort, self.sort_desc);
    }

    pub fn clear_filters(&mut self) {
        self.query.clear();
        self.state_filter = PortStateFilter::Occupied;
        self.protocol_filter = PortProtocolFilter::All;
    }

    /// 关闭监控标签或功能关闭时停止刷新并清空数据。
    pub fn shutdown(&mut self) {
        self.rx = None;
        self.loading = false;
        self.entries.clear();
        self.error = None;
        self.next_refresh = Instant::now() + REFRESH_INTERVAL;
    }
}

fn action_button(
    id: String,
    label: String,
    active: bool,
    cx: &mut Context<Omall>,
    action: MonitorAction,
) -> AnyElement {
    let line = theme::stroke();
    let accent = theme::accent();
    let ink = theme::ink();
    div()
        .id(SharedString::from(id))
        .h(px(28.))
        .px(px(10.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(theme::radius_xs())
        .border_1()
        .border_color(if active { accent.opacity(0.35) } else { line })
        .cursor_pointer()
        .bg(if active {
            accent.opacity(0.10)
        } else {
            theme::panel_bg()
        })
        .text_size(theme::text_meta())
        .font_weight(if active {
            FontWeight::MEDIUM
        } else {
            FontWeight::NORMAL
        })
        .text_color(if active { accent } else { ink })
        .hover(move |s| s.bg(theme::card()))
        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
            match action {
                MonitorAction::State(value) => this.monitor.state_filter = value,
                MonitorAction::Protocol(value) => this.monitor.protocol_filter = value,
                MonitorAction::ClearFilters => this.monitor.clear_filters(),
            }
            cx.notify();
        }))
        .child(label)
        .into_any_element()
}

fn table_cell(
    text: String,
    width: Option<f32>,
    mono: bool,
    right: bool,
    color: Hsla,
) -> AnyElement {
    let mut cell = div()
        .min_w_0()
        .overflow_hidden()
        .text_ellipsis()
        .whitespace_nowrap()
        .text_size(theme::text_label())
        .text_color(color);
    if let Some(width) = width {
        cell = cell.w(px(width)).flex_shrink_0();
    } else {
        cell = cell.flex_1();
    }
    if mono {
        cell = cell.font_family(theme::FONT_MONO);
    }
    if right {
        cell = cell.text_right();
    }
    cell.child(text).into_any_element()
}

impl Omall {
    pub fn render_monitor(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.monitor.ensure_started();
        self.monitor.maybe_refresh();

        let panel = theme::panel_bg();
        let card_bg = theme::card();
        let line = theme::stroke();
        let ink = theme::ink();
        let ink2 = theme::ink2();
        let accent = theme::accent();
        let muted = theme::ink2().opacity(0.75);

        let loading = self.monitor.loading;
        let query = self.monitor.query.clone();
        let state_filter = self.monitor.state_filter;
        let protocol_filter = self.monitor.protocol_filter;
        let sort = self.monitor.sort;
        let sort_desc = self.monitor.sort_desc;
        let error = self.monitor.error.clone();
        let total = self.monitor.entries.len();
        let s = system_monitor::stats(&self.monitor.entries);
        let filtered: Vec<PortEntry> = system_monitor::filter_ports(
            &self.monitor.entries,
            state_filter,
            protocol_filter,
            &query,
        )
        .into_iter()
        .cloned()
        .collect();

        let search_input = self.monitor.input.clone();
        let search_bar = div()
            .w(px(270.))
            .h(px(28.))
            .px(px(9.))
            .flex()
            .items_center()
            .gap(px(6.))
            .rounded(theme::radius_xs())
            .bg(theme::card())
            .border_1()
            .border_color(line)
            .child(assets::icon(Icon::Search, 13., muted))
            .child(
                Input::new(&search_input)
                    .appearance(false)
                    .bordered(false)
                    .w_full()
                    .h(px(24.))
                    .text_size(theme::text_ui()),
            );

        let refresh_label = if loading {
            crate::i18n::t("刷新中…").to_string()
        } else {
            crate::i18n::t("刷新").to_string()
        };
        let refresh_btn = div()
            .id("monitor-refresh")
            .h(px(28.))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(5.))
            .rounded(theme::radius_xs())
            .border_1()
            .border_color(line)
            .cursor_pointer()
            .bg(card_bg)
            .text_size(theme::text_meta())
            .font_weight(FontWeight::MEDIUM)
            .text_color(ink)
            .hover(|s| s.bg(theme::panel_bg()))
            .child(assets::icon(Icon::Refresh, 13., ink2))
            .child(refresh_label)
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.monitor.refresh();
                cx.notify();
            }));

        let header = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(ink)
                            .child(crate::i18n::t("系统监控")),
                    )
                    .child(div().text_size(theme::text_meta()).text_color(ink2).child(
                        crate::i18n::t(
                            "查看本机进程占用的 TCP / UDP 端口与网络连接（标准用户权限，无需管理员）",
                        ),
                    )),
            )
            .child(div().flex_1())
            .child(search_bar)
            .child(refresh_btn);

        let mut filter_row = div().flex().items_center().flex_wrap().gap(px(6.)).child(
            div()
                .text_size(theme::text_caption())
                .text_color(muted)
                .mr(px(2.))
                .child(crate::i18n::t("状态")),
        );
        for value in [
            PortStateFilter::Occupied,
            PortStateFilter::Established,
            PortStateFilter::All,
        ] {
            let active = state_filter == value;
            filter_row = filter_row.child(action_button(
                format!("monitor-state-{}", value.key()),
                value.label().to_string(),
                active,
                cx,
                MonitorAction::State(value),
            ));
        }
        filter_row = filter_row.child(
            div()
                .text_size(theme::text_caption())
                .text_color(muted)
                .ml(px(8.))
                .mr(px(2.))
                .child(crate::i18n::t("协议")),
        );
        for value in [
            PortProtocolFilter::All,
            PortProtocolFilter::Tcp,
            PortProtocolFilter::Udp,
        ] {
            let active = protocol_filter == value;
            filter_row = filter_row.child(action_button(
                format!("monitor-protocol-{}", value.key()),
                value.label().to_string(),
                active,
                cx,
                MonitorAction::Protocol(value),
            ));
        }
        let summary_text = if filtered.len() != total {
            format!(
                "{} · {}",
                crate::i18n::port_summary(s.listening, s.established, s.udp, s.processes),
                crate::i18n::port_matched(filtered.len(), total)
            )
        } else {
            crate::i18n::port_summary(s.listening, s.established, s.udp, s.processes)
        };
        filter_row = filter_row.child(div().flex_1()).child(
            div()
                .text_size(theme::text_caption())
                .text_color(ink2)
                .child(summary_text),
        );

        let notice_el = error.clone().map(|err| {
            div()
                .px(px(10.))
                .py(px(6.))
                .rounded(theme::radius_xs())
                .border_1()
                .border_color(theme::danger().opacity(0.35))
                .bg(theme::danger().opacity(0.06))
                .text_size(theme::text_meta())
                .text_color(theme::danger())
                .child(format!("{}：{err}", crate::i18n::t("读取端口占用失败")))
                .into_any_element()
        });

        let columns: [(PortSort, Option<f32>, bool); 8] = [
            (PortSort::Process, None, false),
            (PortSort::Pid, Some(70.), true),
            (PortSort::Protocol, Some(64.), false),
            (PortSort::LocalAddress, None, false),
            (PortSort::LocalPort, Some(76.), true),
            (PortSort::RemoteAddress, None, false),
            (PortSort::RemotePort, Some(76.), true),
            (PortSort::State, Some(84.), false),
        ];
        let mut header_row = div()
            .w_full()
            .h(px(30.))
            .flex_shrink_0()
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(8.))
            .bg(card_bg)
            .border_b_1()
            .border_color(line);
        for (key, width, right) in columns {
            let arrow = if sort == key {
                if sort_desc { " ▼" } else { " ▲" }
            } else {
                ""
            };
            let label = format!("{}{}", key.label(), arrow);
            let mut cell = div()
                .id(SharedString::from(format!("monitor-sort-{}", key.key())))
                .cursor_pointer()
                .flex()
                .items_center()
                .h(px(24.))
                .rounded(theme::radius_xs())
                .text_size(theme::text_caption())
                .font_weight(FontWeight::MEDIUM)
                .text_color(if sort == key { accent } else { ink2 })
                .hover(|s| s.bg(theme::hover_strong()))
                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    this.monitor.toggle_sort(key);
                    cx.notify();
                }));
            if let Some(width) = width {
                cell = cell.w(px(width)).flex_shrink_0();
            } else {
                cell = cell.flex_1().min_w_0();
            }
            if right {
                cell = cell.justify_end();
            }
            header_row = header_row.child(cell.child(label));
        }

        let body: AnyElement = if filtered.is_empty() {
            let (icon, title, desc) = if loading && total == 0 {
                (
                    Icon::Refresh,
                    crate::i18n::t("正在读取端口占用…"),
                    crate::i18n::t("后台采集 TCP / UDP 端口表与所属进程"),
                )
            } else if error.is_some() && total == 0 {
                (
                    Icon::Network,
                    crate::i18n::t("读取端口占用失败"),
                    crate::i18n::t("点击「刷新」重试；该功能仅使用标准用户权限"),
                )
            } else if total == 0 {
                (
                    Icon::Network,
                    crate::i18n::t("暂无端口占用数据"),
                    crate::i18n::t("点击「刷新」重新采集本机 TCP / UDP 端口"),
                )
            } else {
                (
                    Icon::Search,
                    crate::i18n::t("没有匹配的端口或进程"),
                    crate::i18n::t("调整搜索关键词或筛选条件后重试"),
                )
            };
            let mut empty = div()
                .flex_1()
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(10.))
                .child(assets::icon(icon, 38., ink2))
                .child(
                    div()
                        .text_size(px(14.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(ink)
                        .child(title),
                )
                .child(
                    div()
                        .max_w(px(480.))
                        .text_size(theme::text_meta())
                        .line_height(relative(1.6))
                        .text_color(ink2)
                        .child(desc),
                );
            if total > 0 {
                empty = empty.child(action_button(
                    "monitor-clear-filter".into(),
                    crate::i18n::t("清除筛选").to_string(),
                    false,
                    cx,
                    MonitorAction::ClearFilters,
                ));
            }
            empty.into_any_element()
        } else {
            let mut rows: Vec<AnyElement> = Vec::new();
            for entry in &filtered {
                let process_color = if entry.process.is_empty() { ink2 } else { ink };
                let state_color = match entry.state {
                    Some(TcpState::Listen) => accent,
                    Some(TcpState::Established) => theme::success(),
                    _ => ink2,
                };
                let remote_addr = entry.remote_addr.clone().unwrap_or_else(|| "—".into());
                let remote_port = entry
                    .remote_port
                    .map(|p| p.to_string())
                    .unwrap_or_else(|| "—".into());
                let row = div()
                    .w_full()
                    .h(px(26.))
                    .flex_shrink_0()
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .border_b_1()
                    .border_color(theme::stroke().opacity(0.45))
                    .hover(|s| s.bg(theme::panel_bg()))
                    .child(table_cell(
                        entry.process_label().to_string(),
                        None,
                        false,
                        false,
                        process_color,
                    ))
                    .child(table_cell(
                        entry.pid.to_string(),
                        Some(70.),
                        true,
                        true,
                        ink2,
                    ))
                    .child(table_cell(
                        entry.protocol.label().into(),
                        Some(64.),
                        false,
                        false,
                        ink,
                    ))
                    .child(table_cell(entry.local_addr.clone(), None, true, false, ink))
                    .child(table_cell(
                        entry.local_port.to_string(),
                        Some(76.),
                        true,
                        true,
                        accent,
                    ))
                    .child(table_cell(remote_addr, None, true, false, ink2))
                    .child(table_cell(remote_port, Some(76.), true, true, ink2))
                    .child(table_cell(
                        entry.state_label().into(),
                        Some(84.),
                        false,
                        false,
                        state_color,
                    ));
                rows.push(row.into_any_element());
            }
            div()
                .id("monitor-rows")
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .children(rows)
                .into_any_element()
        };

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(panel)
            .p(px(18.))
            .gap(px(10.))
            .child(header)
            .child(filter_row)
            .children(notice_el)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .flex_col()
                    .rounded(theme::radius_lg())
                    .bg(card_bg)
                    .border_1()
                    .border_color(line)
                    .overflow_hidden()
                    .child(header_row)
                    .child(body),
            )
            .into_any_element()
    }
}
