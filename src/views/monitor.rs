//! 系统监控视图：Argus Network 风格端口占用表，展示进程、协议、本地/远程地址与状态。

use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::*;

use crate::app::Omall;
use crate::assets::{self, Icon};
use crate::large_text::format_size;
use crate::system_info::{self, SystemInfoReport};
use crate::system_monitor::{
    self, PortEntry, PortProtocolFilter, PortSort, PortStateFilter, TcpState,
};
use crate::theme;

const REFRESH_INTERVAL: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MonitorPage {
    Ports,
    SysInfo,
}

impl MonitorPage {
    fn key(self) -> &'static str {
        match self {
            MonitorPage::Ports => "ports",
            MonitorPage::SysInfo => "sysinfo",
        }
    }
}

#[derive(Clone, Copy)]
enum MonitorAction {
    State(PortStateFilter),
    Protocol(PortProtocolFilter),
    ClearFilters,
    RefreshPorts,
    RefreshSysInfo,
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
    pub page: MonitorPage,
    pub sysinfo: Option<SystemInfoReport>,
    pub sysinfo_loading: bool,
    pub sysinfo_error: Option<String>,
    sysinfo_rx: Option<Receiver<Result<SystemInfoReport, String>>>,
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
            page: MonitorPage::Ports,
            sysinfo: None,
            sysinfo_loading: false,
            sysinfo_error: None,
            sysinfo_rx: None,
            _sub: sub,
        }
    }

    pub fn is_loading(&self) -> bool {
        self.loading || self.sysinfo_loading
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

    pub fn switch_page(&mut self, page: MonitorPage) {
        if self.page == page {
            return;
        }
        self.page = page;
        if page == MonitorPage::SysInfo {
            self.ensure_sysinfo();
        }
    }

    /// 首次进入系统信息页时懒加载；静态硬件信息不自动轮询，由用户手动刷新。
    pub fn ensure_sysinfo(&mut self) {
        if self.sysinfo.is_none() && !self.sysinfo_loading && self.sysinfo_error.is_none() {
            self.refresh_sysinfo();
        }
    }

    pub fn refresh_sysinfo(&mut self) {
        if self.sysinfo_loading {
            return;
        }
        self.sysinfo_loading = true;
        self.sysinfo_error = None;
        let (tx, rx) = mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("omall-system-info".into())
            .spawn(move || {
                let _ = tx.send(Ok(crate::system_info::collect()));
            });
        if spawned.is_err() {
            self.sysinfo_loading = false;
            self.sysinfo_error = Some("无法启动系统信息采集线程".into());
            return;
        }
        self.sysinfo_rx = Some(rx);
    }

    fn poll_sysinfo(&mut self) -> bool {
        let result = match self.sysinfo_rx.as_ref() {
            Some(rx) => rx.try_recv(),
            None => return false,
        };
        match result {
            Ok(Ok(info)) => {
                self.sysinfo_rx = None;
                self.sysinfo_loading = false;
                self.sysinfo_error = None;
                self.sysinfo = Some(info);
                true
            }
            Ok(Err(err)) => {
                self.sysinfo_rx = None;
                self.sysinfo_loading = false;
                self.sysinfo_error = Some(err);
                true
            }
            Err(TryRecvError::Empty) => false,
            Err(TryRecvError::Disconnected) => {
                self.sysinfo_rx = None;
                self.sysinfo_loading = false;
                self.sysinfo_error = Some("系统信息采集线程异常退出".into());
                true
            }
        }
    }

    /// 页面可见时按间隔自动刷新（仅端口占用页）；返回是否新发起了采集。
    pub fn maybe_refresh(&mut self) -> bool {
        if self.page != MonitorPage::Ports {
            return false;
        }
        if self.loading || Instant::now() < self.next_refresh {
            return false;
        }
        self.refresh();
        true
    }

    /// 轮询后台采集结果；有更新返回 true。
    pub fn poll(&mut self) -> bool {
        let mut changed = self.poll_sysinfo();
        let result = match self.rx.as_ref() {
            Some(rx) => rx.try_recv(),
            None => return changed,
        };
        let ports_changed = match result {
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
        };
        changed |= ports_changed;
        changed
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
        self.sysinfo_rx = None;
        self.sysinfo = None;
        self.sysinfo_loading = false;
        self.sysinfo_error = None;
        self.page = MonitorPage::Ports;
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
            apply_monitor_action(this, action);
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
        if self.monitor.page == MonitorPage::SysInfo {
            self.monitor.ensure_sysinfo();
            return self.render_system_info(cx);
        }
        self.monitor.ensure_started();
        self.monitor.maybe_refresh();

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

        let refresh_btn =
            refresh_button("monitor-refresh", loading, cx, MonitorAction::RefreshPorts);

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
                            .text_size(px(18.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(ink)
                            .child(crate::i18n::t("系统监控")),
                    )
                    .child(div().text_size(theme::text_ui()).text_color(ink2).child(
                        crate::i18n::t(
                            "查看本机进程占用的 TCP / UDP 端口与网络连接（标准用户权限，无需管理员）",
                        ),
                    )),
            )
            .child(div().flex_1())
            .child(page_tabs(self.monitor.page, cx))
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
            .bg(theme::window_bg())
            .p(px(20.))
            .gap(px(12.))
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

    fn render_system_info(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let loading = self.monitor.sysinfo_loading;
        let error = self.monitor.sysinfo_error.clone();
        let info = self.monitor.sysinfo.clone();

        let header = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .child(
                        div()
                            .text_size(px(18.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme::ink())
                            .child(crate::i18n::t("系统监控")),
                    )
                    .child(
                        div()
                            .text_size(theme::text_ui())
                            .text_color(theme::ink2())
                            .child(crate::i18n::t(
                                "查看本机系统与硬件信息（标准用户权限，无需管理员）",
                            )),
                    ),
            )
            .child(div().flex_1())
            .child(page_tabs(self.monitor.page, cx))
            .child(refresh_button(
                "monitor-sysinfo-refresh",
                loading,
                cx,
                MonitorAction::RefreshSysInfo,
            ));

        let body: AnyElement = if let Some(info) = info {
            system_info_cards(&info)
        } else if loading {
            centered_state(
                Icon::Refresh,
                crate::i18n::t("正在读取系统信息…"),
                crate::i18n::t("后台采集系统与硬件信息"),
            )
        } else {
            let detail = error
                .map(|e| format!("{}：{e}", crate::i18n::t("读取系统信息失败")))
                .unwrap_or_else(|| crate::i18n::t("读取系统信息失败").to_string());
            centered_state(
                Icon::Info,
                &detail,
                crate::i18n::t("点击「刷新」重试；该功能仅使用标准用户权限"),
            )
        };

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme::window_bg())
            .p(px(20.))
            .gap(px(14.))
            .child(header)
            .child(body)
            .into_any_element()
    }
}

fn apply_monitor_action(this: &mut Omall, action: MonitorAction) {
    match action {
        MonitorAction::State(value) => this.monitor.state_filter = value,
        MonitorAction::Protocol(value) => this.monitor.protocol_filter = value,
        MonitorAction::ClearFilters => this.monitor.clear_filters(),
        MonitorAction::RefreshPorts => this.monitor.refresh(),
        MonitorAction::RefreshSysInfo => this.monitor.refresh_sysinfo(),
    }
}

fn page_tabs(active: MonitorPage, cx: &mut Context<Omall>) -> AnyElement {
    let line = theme::stroke();
    let accent = theme::accent();
    let ink = theme::ink();
    let ink2 = theme::ink2();
    let mut el = div()
        .flex()
        .items_center()
        .gap(px(2.))
        .h(px(32.))
        .p(px(3.))
        .rounded(theme::radius_sm())
        .bg(theme::card())
        .border_1()
        .border_color(line);
    for (page, label) in [
        (MonitorPage::Ports, "端口占用"),
        (MonitorPage::SysInfo, "系统信息"),
    ] {
        let is_active = active == page;
        let mut tab = div()
            .id(SharedString::from(format!("monitor-page-{}", page.key())))
            .h(px(26.))
            .px(px(12.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(theme::radius_xs())
            .cursor_pointer()
            .text_size(theme::text_ui())
            .child(crate::i18n::t(label));
        if is_active {
            tab = tab
                .bg(theme::accent_soft())
                .text_color(accent)
                .font_weight(FontWeight::SEMIBOLD);
        } else {
            tab = tab
                .text_color(ink2)
                .font_weight(FontWeight::MEDIUM)
                .hover(move |s| s.bg(theme::layer()).text_color(ink));
        }
        el = el.child(
            tab.on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                this.monitor.switch_page(page);
                cx.notify();
            })),
        );
    }
    el.into_any_element()
}

fn refresh_button(
    id: &'static str,
    loading: bool,
    cx: &mut Context<Omall>,
    action: MonitorAction,
) -> AnyElement {
    let ink = theme::ink();
    let ink2 = theme::ink2();
    let label = if loading {
        crate::i18n::t("刷新中…").to_string()
    } else {
        crate::i18n::t("刷新").to_string()
    };
    div()
        .id(id)
        .h(px(32.))
        .px(px(12.))
        .flex()
        .items_center()
        .gap(px(6.))
        .rounded(theme::radius_sm())
        .border_1()
        .border_color(theme::stroke())
        .cursor_pointer()
        .bg(theme::card())
        .text_size(theme::text_ui())
        .font_weight(FontWeight::MEDIUM)
        .text_color(ink)
        .hover(move |s| s.bg(theme::hover_strong()))
        .child(assets::icon(Icon::Refresh, 14., ink2))
        .child(label)
        .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
            apply_monitor_action(this, action);
            cx.notify();
        }))
        .into_any_element()
}

fn centered_state(icon: Icon, title: &str, desc: &str) -> AnyElement {
    let ink = theme::ink();
    let ink2 = theme::ink2();
    div()
        .flex_1()
        .w_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(10.))
        .rounded(theme::radius_lg())
        .bg(theme::card())
        .border_1()
        .border_color(theme::stroke())
        .child(icon_tile(icon, theme::accent(), 44.))
        .child(
            div()
                .text_size(px(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(ink)
                .child(title.to_string()),
        )
        .child(
            div()
                .max_w(px(440.))
                .text_size(theme::text_ui())
                .line_height(relative(1.55))
                .text_color(ink2)
                .child(desc.to_string()),
        )
        .into_any_element()
}

fn icon_tile(icon: Icon, color: Hsla, size: f32) -> AnyElement {
    div()
        .w(px(size))
        .h(px(size))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px((size * 0.28).max(7.)))
        .bg(color.opacity(0.12))
        .child(assets::icon(icon, size * 0.52, color))
        .into_any_element()
}

fn chip(text: String, fg: Hsla, bg: Hsla) -> AnyElement {
    div()
        .px(px(7.))
        .py(px(2.))
        .rounded(px(5.))
        .bg(bg)
        .text_size(theme::text_caption())
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .child(text)
        .into_any_element()
}

fn progress_bar(pct: u8, color: Hsla) -> AnyElement {
    let frac = (pct.min(100) as f32 / 100.0).max(0.015);
    div()
        .w_full()
        .h(px(5.))
        .rounded_full()
        .bg(theme::stroke().opacity(0.55))
        .child(div().h_full().w(relative(frac)).rounded_full().bg(color))
        .into_any_element()
}

fn metric_tile(
    icon: Icon,
    color: Hsla,
    label: &'static str,
    value: String,
    sub: String,
    pct: Option<u8>,
) -> AnyElement {
    let ink = theme::ink();
    let ink2 = theme::ink2();
    let body = div()
        .flex()
        .flex_col()
        .gap(px(2.))
        .min_w_0()
        .flex_1()
        .child(
            div()
                .text_size(theme::text_caption())
                .font_weight(FontWeight::MEDIUM)
                .text_color(ink2)
                .child(label),
        )
        .child(
            div()
                .text_size(px(16.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(ink)
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .child(value),
        )
        .child(
            div()
                .text_size(theme::text_caption())
                .text_color(ink2)
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .child(sub),
        );
    let mut tile = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(10.))
        .p(px(14.))
        .rounded(theme::radius_lg())
        .bg(theme::card())
        .border_1()
        .border_color(theme::stroke())
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .child(icon_tile(icon, color, 36.))
                .child(body),
        );
    if let Some(p) = pct {
        tile = tile.child(progress_bar(p, color));
    }
    tile.into_any_element()
}

fn section_card(
    icon: Icon,
    color: Hsla,
    title: &'static str,
    badge: Option<String>,
    body: AnyElement,
) -> AnyElement {
    let ink = theme::ink();
    let ink2 = theme::ink2();
    let mut head = div()
        .flex()
        .items_center()
        .gap(px(9.))
        .child(icon_tile(icon, color, 26.))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(13.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(ink)
                .child(title),
        );
    if let Some(text) = badge {
        head = head.child(chip(text, ink2, theme::layer()));
    }
    div()
        .w_full()
        .flex()
        .flex_col()
        .rounded(theme::radius_lg())
        .bg(theme::card())
        .border_1()
        .border_color(theme::stroke())
        .overflow_hidden()
        .child(
            div()
                .px(px(16.))
                .py(px(11.))
                .border_b_1()
                .border_color(theme::stroke())
                .child(head),
        )
        .child(div().px(px(16.)).py(px(13.)).child(body))
        .into_any_element()
}

fn kv_list(rows: Vec<(String, String)>) -> AnyElement {
    let ink = theme::ink();
    let ink2 = theme::ink2();
    let mut children: Vec<AnyElement> = Vec::new();
    for (label, value) in rows {
        if value.trim().is_empty() {
            continue;
        }
        children.push(
            div()
                .flex()
                .items_start()
                .gap(px(12.))
                .child(
                    div()
                        .w(px(92.))
                        .flex_shrink_0()
                        .pt(px(1.))
                        .text_size(theme::text_caption())
                        .text_color(ink2)
                        .child(label),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(theme::text_label())
                        .line_height(relative(1.45))
                        .text_color(ink)
                        .child(value),
                )
                .into_any_element(),
        );
    }
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .children(children)
        .into_any_element()
}

fn kv_grid(rows: Vec<(String, String)>) -> AnyElement {
    let ink = theme::ink();
    let ink2 = theme::ink2();
    let mut filtered = rows
        .into_iter()
        .filter(|(_, value)| !value.trim().is_empty());
    let mut out: Vec<AnyElement> = Vec::new();
    while let Some((l1, v1)) = filtered.next() {
        let mut row = div()
            .flex()
            .items_start()
            .gap(px(14.))
            .child(kv_cell(l1, v1, ink, ink2));
        if let Some((l2, v2)) = filtered.next() {
            row = row.child(kv_cell(l2, v2, ink, ink2));
        }
        out.push(row.into_any_element());
    }
    div()
        .flex()
        .flex_col()
        .gap(px(9.))
        .children(out)
        .into_any_element()
}

fn kv_cell(label: String, value: String, ink: Hsla, ink2: Hsla) -> AnyElement {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .items_start()
        .gap(px(8.))
        .child(
            div()
                .w(px(84.))
                .flex_shrink_0()
                .pt(px(1.))
                .text_size(theme::text_caption())
                .text_color(ink2)
                .child(label),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(theme::text_label())
                .line_height(relative(1.45))
                .text_color(ink)
                .child(value),
        )
        .into_any_element()
}

fn system_info_cards(info: &SystemInfoReport) -> AnyElement {
    let accent = theme::accent();
    let success = theme::success();
    let warning = theme::warning();
    let ink = theme::ink();
    let ink2 = theme::ink2();
    let line = theme::stroke();

    let sys = &info.system;
    let cpu = &info.cpu;
    let mem = &info.memory;
    let mem_pct = mem.load_percent.min(100) as u8;

    // ---- 概览指标条 ----
    let (mut disk_total, mut disk_free, mut disk_count) = (0u64, 0u64, 0u32);
    for disk in &info.disks {
        if disk.total_bytes > 0 && disk.kind != "optical" && disk.kind != "network" {
            disk_total += disk.total_bytes;
            disk_free += disk.free_bytes;
            disk_count += 1;
        }
    }
    let disk_pct = if disk_total > 0 {
        (((disk_total - disk_free) as f64 / disk_total as f64) * 100.0).round() as u8
    } else {
        0
    };
    let cpu_sub = {
        let cores = crate::i18n::sysinfo_cpu_cores(cpu.physical_cores, cpu.logical_cores);
        match cpu.base_mhz {
            Some(mhz) => format!("{cores} · {mhz} MHz"),
            None => cores,
        }
    };
    let os_sub = {
        let mut parts = Vec::new();
        if !sys.os_version.trim().is_empty() {
            parts.push(sys.os_version.clone());
        }
        if !sys.os_build.trim().is_empty() {
            parts.push(format!("{} {}", crate::i18n::t("内部版本"), sys.os_build));
        }
        parts.join(" · ")
    };
    let overview = div()
        .w_full()
        .flex()
        .gap(px(12.))
        .child(metric_tile(
            Icon::Chip,
            accent,
            crate::i18n::t("处理器"),
            cpu.name.clone(),
            cpu_sub,
            None,
        ))
        .child(metric_tile(
            Icon::Memory,
            success,
            crate::i18n::t("内存"),
            format!("{}%", mem.load_percent),
            format!(
                "{} / {}",
                format_size(mem.used_bytes),
                format_size(mem.total_bytes)
            ),
            Some(mem_pct),
        ))
        .child(metric_tile(
            Icon::Drive,
            warning,
            crate::i18n::t("存储设备"),
            if disk_count > 0 {
                format!("{disk_pct}%")
            } else {
                "—".to_string()
            },
            if disk_count > 0 {
                crate::i18n::disk_space(&format_size(disk_free), &format_size(disk_total))
            } else {
                String::new()
            },
            (disk_count > 0).then_some(disk_pct),
        ))
        .child(metric_tile(
            Icon::Info,
            ink2,
            crate::i18n::t("操作系统"),
            sys.os_name.clone(),
            os_sub,
            None,
        ));

    // ---- 左列 ----
    let mut left: Vec<AnyElement> = Vec::new();
    let secure_boot = match sys.secure_boot.as_str() {
        "enabled" => crate::i18n::t("开启").to_string(),
        "disabled" => crate::i18n::t("关闭").to_string(),
        _ => String::new(),
    };
    let (days, hours, minutes) = system_info::uptime_parts(sys.uptime_secs.saturating_mul(1000));
    left.push(section_card(
        Icon::Info,
        ink2,
        crate::i18n::t("系统与运行环境"),
        None,
        kv_grid(vec![
            (crate::i18n::t("计算机名").to_string(), sys.hostname.clone()),
            (crate::i18n::t("当前用户").to_string(), sys.username.clone()),
            (crate::i18n::t("操作系统").to_string(), sys.os_name.clone()),
            (crate::i18n::t("版本").to_string(), sys.os_version.clone()),
            (crate::i18n::t("内部版本").to_string(), sys.os_build.clone()),
            (crate::i18n::t("系统架构").to_string(), sys.os_arch.clone()),
            (
                crate::i18n::t("安装类型").to_string(),
                sys.install_type.clone(),
            ),
            (
                crate::i18n::t("产品 ID").to_string(),
                sys.product_id.clone(),
            ),
            (
                crate::i18n::t("固件类型").to_string(),
                sys.firmware_type.clone(),
            ),
            (crate::i18n::t("安全启动").to_string(), secure_boot),
            (crate::i18n::t("系统区域").to_string(), sys.locale.clone()),
            (
                crate::i18n::t("界面语言").to_string(),
                sys.ui_language.clone(),
            ),
            (crate::i18n::t("时区").to_string(), sys.timezone.clone()),
            (
                crate::i18n::t("启动时间").to_string(),
                sys.boot_time.clone(),
            ),
            (
                crate::i18n::t("运行时间").to_string(),
                crate::i18n::sysinfo_uptime(days, hours, minutes),
            ),
            (
                crate::i18n::t("程序版本").to_string(),
                format!("omall {} ({})", sys.omall_version, sys.process_arch),
            ),
        ]),
    ));

    let cache = [
        ("L1", cpu.l1_bytes),
        ("L2", cpu.l2_bytes),
        ("L3", cpu.l3_bytes),
    ]
    .into_iter()
    .filter(|(_, bytes)| *bytes > 0)
    .map(|(label, bytes)| format!("{label} {}", format_size(bytes)))
    .collect::<Vec<_>>()
    .join(" · ");
    left.push(section_card(
        Icon::Chip,
        accent,
        crate::i18n::t("处理器"),
        None,
        kv_list(vec![
            (crate::i18n::t("型号").to_string(), cpu.name.clone()),
            (
                crate::i18n::t("物理核心").to_string(),
                cpu.physical_cores.to_string(),
            ),
            (
                crate::i18n::t("逻辑核心").to_string(),
                cpu.logical_cores.to_string(),
            ),
            (
                crate::i18n::t("基准频率").to_string(),
                cpu.base_mhz
                    .map(|mhz| format!("{mhz} MHz"))
                    .unwrap_or_default(),
            ),
            (crate::i18n::t("架构").to_string(), cpu.arch.clone()),
            (crate::i18n::t("缓存").to_string(), cache),
        ]),
    ));

    let mut mem_body = div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(kv_list(vec![
            (
                crate::i18n::t("总容量").to_string(),
                format_size(mem.total_bytes),
            ),
            (
                crate::i18n::t("已用").to_string(),
                format_size(mem.used_bytes),
            ),
            (
                crate::i18n::t("可用").to_string(),
                format_size(mem.available_bytes),
            ),
            (
                crate::i18n::t("页面文件").to_string(),
                crate::i18n::disk_space(
                    &format_size(mem.pagefile_available_bytes),
                    &format_size(mem.pagefile_total_bytes),
                ),
            ),
        ]))
        .child(progress_bar(mem_pct, success));
    if !mem.modules.is_empty() {
        let mut module_els: Vec<AnyElement> = Vec::new();
        for (i, module) in mem.modules.iter().enumerate() {
            let slot = if module.slot.trim().is_empty() {
                format!("{} {}", crate::i18n::t("内存条"), i + 1)
            } else {
                module.slot.trim().to_string()
            };
            let mut tags: Vec<AnyElement> = Vec::new();
            if !module.memory_type.is_empty() {
                tags.push(chip(
                    module.memory_type.clone(),
                    accent,
                    accent.opacity(0.10),
                ));
            }
            if module.speed_mts > 0 {
                tags.push(chip(
                    format!("{} MT/s", module.speed_mts),
                    ink2,
                    line.opacity(0.5),
                ));
            }
            let mut detail = Vec::new();
            if !module.manufacturer.is_empty() {
                detail.push(module.manufacturer.clone());
            }
            if !module.part_number.is_empty() {
                detail.push(module.part_number.clone());
            }
            let mut block = div()
                .flex()
                .flex_col()
                .gap(px(3.))
                .px(px(10.))
                .py(px(8.))
                .rounded(theme::radius_sm())
                .bg(theme::window_bg())
                .border_1()
                .border_color(line.opacity(0.8))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .flex_wrap()
                        .gap(px(6.))
                        .child(
                            div()
                                .text_size(theme::text_label())
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(ink)
                                .child(slot),
                        )
                        .children(tags)
                        .child(div().flex_1())
                        .child(
                            div()
                                .text_size(theme::text_label())
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(ink)
                                .child(format_size(module.size_bytes)),
                        ),
                );
            if !detail.is_empty() {
                block = block.child(
                    div()
                        .text_size(theme::text_caption())
                        .text_color(ink2)
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(detail.join(" · ")),
                );
            }
            module_els.push(block.into_any_element());
        }
        mem_body = mem_body.child(div().flex().flex_col().gap(px(6.)).children(module_els));
    }
    left.push(section_card(
        Icon::Memory,
        success,
        crate::i18n::t("内存"),
        None,
        mem_body.into_any_element(),
    ));

    let fw = &info.firmware;
    let fw_rows = vec![
        (
            crate::i18n::t("系统厂商").to_string(),
            fw.system_vendor.clone(),
        ),
        (
            crate::i18n::t("系统型号").to_string(),
            fw.system_model.clone(),
        ),
        (
            crate::i18n::t("系统家族").to_string(),
            fw.system_family.clone(),
        ),
        (
            crate::i18n::t("主板厂商").to_string(),
            fw.board_vendor.clone(),
        ),
        (
            crate::i18n::t("主板型号").to_string(),
            fw.board_model.clone(),
        ),
        (
            crate::i18n::t("主板版本").to_string(),
            fw.board_version.clone(),
        ),
        (
            crate::i18n::t("BIOS 厂商").to_string(),
            fw.bios_vendor.clone(),
        ),
        (
            crate::i18n::t("BIOS 版本").to_string(),
            fw.bios_version.clone(),
        ),
        (
            crate::i18n::t("BIOS 日期").to_string(),
            fw.bios_date.clone(),
        ),
    ];
    if fw_rows.iter().any(|(_, v)| !v.trim().is_empty()) {
        left.push(section_card(
            Icon::Motherboard,
            warning,
            crate::i18n::t("主板与固件"),
            None,
            kv_list(fw_rows),
        ));
    }

    let pwr = &info.power;
    let power_card = if pwr.battery_present {
        let pct = pwr.battery_percent.unwrap_or(0);
        let mut rows = vec![(
            crate::i18n::t("供电状态").to_string(),
            crate::i18n::t(if pwr.ac_online {
                "交流电源"
            } else {
                "电池供电"
            })
            .to_string(),
        )];
        rows.push((
            crate::i18n::t("充电状态").to_string(),
            crate::i18n::t(if pwr.battery_charging {
                "充电中"
            } else {
                "未充电"
            })
            .to_string(),
        ));
        if let Some(secs) = pwr.battery_time_remaining_secs {
            let (d, h, m) = system_info::uptime_parts(secs.saturating_mul(1000));
            rows.push((
                crate::i18n::t("预计剩余续航").to_string(),
                crate::i18n::sysinfo_duration(d, h, m),
            ));
        }
        let head = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(
                div()
                    .text_size(px(22.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(ink)
                    .child(format!("{pct}%")),
            )
            .child(chip(
                crate::i18n::t(if pwr.battery_charging {
                    "充电中"
                } else {
                    "未充电"
                })
                .to_string(),
                if pwr.battery_charging { success } else { ink2 },
                if pwr.battery_charging {
                    success.opacity(0.12)
                } else {
                    line.opacity(0.5)
                },
            ));
        let body = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(head)
            .child(progress_bar(
                pct,
                if pwr.battery_charging {
                    success
                } else {
                    accent
                },
            ))
            .child(kv_list(rows));
        section_card(
            Icon::Power,
            success,
            crate::i18n::t("电源与电池"),
            None,
            body.into_any_element(),
        )
    } else {
        let rows = vec![
            (
                crate::i18n::t("供电状态").to_string(),
                if pwr.ac_online {
                    crate::i18n::t("交流电源").to_string()
                } else {
                    String::new()
                },
            ),
            (
                crate::i18n::t("电池").to_string(),
                crate::i18n::t("未检测到电池").to_string(),
            ),
        ];
        section_card(
            Icon::Power,
            warning,
            crate::i18n::t("电源与电池"),
            None,
            kv_list(rows),
        )
    };
    left.push(power_card);

    let mut sound_rows: Vec<(String, String)> = Vec::new();
    if !info.sound.render.is_empty() {
        sound_rows.push((
            crate::i18n::t("播放设备").to_string(),
            info.sound.render.join(" · "),
        ));
    }
    if !info.sound.capture.is_empty() {
        sound_rows.push((
            crate::i18n::t("录音设备").to_string(),
            info.sound.capture.join(" · "),
        ));
    }
    if !sound_rows.is_empty() {
        left.push(section_card(
            Icon::Volume,
            accent,
            crate::i18n::t("音频设备"),
            None,
            kv_list(sound_rows),
        ));
    }

    // ---- 右列 ----
    let mut right: Vec<AnyElement> = Vec::new();

    if !info.disks.is_empty() {
        let mut disk_els: Vec<AnyElement> = Vec::new();
        for disk in &info.disks {
            let root_short = disk.root.trim_end_matches(['\\', '/']).to_string();
            let root_short = if root_short.is_empty() {
                disk.root.clone()
            } else {
                root_short
            };
            let kind = match disk.kind.as_str() {
                "local" => crate::i18n::t("本地磁盘"),
                "removable" => crate::i18n::t("可移动磁盘"),
                "network" => crate::i18n::t("网络驱动器"),
                "optical" => crate::i18n::t("光驱"),
                _ => crate::i18n::t("其他磁盘"),
            };
            let name = if disk.label.trim().is_empty() {
                root_short.clone()
            } else {
                format!("{} {}", root_short, disk.label.trim())
            };
            let mut tags = vec![chip(kind.to_string(), warning, warning.opacity(0.12))];
            if !disk.filesystem.trim().is_empty() {
                tags.push(chip(
                    disk.filesystem.trim().to_string(),
                    ink2,
                    line.opacity(0.5),
                ));
            }
            let pct = if disk.total_bytes > 0 {
                (((disk.total_bytes - disk.free_bytes) as f64 / disk.total_bytes as f64) * 100.0)
                    .round()
                    .clamp(0.0, 100.0) as u8
            } else {
                0
            };
            let model_text = {
                let mut parts = Vec::new();
                if !disk.model.trim().is_empty() {
                    parts.push(disk.model.trim().to_string());
                }
                if !disk.bus.trim().is_empty() {
                    parts.push(disk.bus.trim().to_string());
                }
                parts.join(" · ")
            };
            let mut info_col = div()
                .flex()
                .flex_col()
                .gap(px(5.))
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .flex_wrap()
                        .gap(px(6.))
                        .child(
                            div()
                                .text_size(theme::text_label())
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(ink)
                                .child(name),
                        )
                        .children(tags),
                )
                .child(progress_bar(pct, warning))
                .child(
                    div()
                        .text_size(theme::text_caption())
                        .text_color(ink2)
                        .child(crate::i18n::disk_space(
                            &format_size(disk.free_bytes),
                            &format_size(disk.total_bytes),
                        )),
                );
            if !model_text.is_empty() {
                info_col = info_col.child(
                    div()
                        .text_size(theme::text_caption())
                        .text_color(ink2)
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(model_text),
                );
            }
            disk_els.push(
                div()
                    .flex()
                    .items_start()
                    .gap(px(10.))
                    .child(
                        div()
                            .w(px(36.))
                            .h(px(36.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(theme::radius_sm())
                            .bg(warning.opacity(0.12))
                            .text_size(theme::text_ui())
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(warning)
                            .child(root_short),
                    )
                    .child(info_col)
                    .into_any_element(),
            );
        }
        right.push(section_card(
            Icon::Drive,
            warning,
            crate::i18n::t("存储设备"),
            None,
            div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .children(disk_els)
                .into_any_element(),
        ));
    }

    if !info.gpus.is_empty() {
        let mut gpu_els: Vec<AnyElement> = Vec::new();
        for gpu in &info.gpus {
            let detail = [gpu.vendor.clone(), gpu.driver_version.clone()]
                .into_iter()
                .filter(|part| !part.trim().is_empty())
                .collect::<Vec<_>>()
                .join(" · ");
            gpu_els.push(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(icon_tile(Icon::Gpu, accent, 30.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_size(theme::text_label())
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(ink)
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .child(gpu.name.clone()),
                            )
                            .child(
                                div()
                                    .text_size(theme::text_caption())
                                    .text_color(ink2)
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .child(detail),
                            ),
                    )
                    .into_any_element(),
            );
        }
        right.push(section_card(
            Icon::Gpu,
            accent,
            crate::i18n::t("显卡"),
            None,
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .children(gpu_els)
                .into_any_element(),
        ));
    }

    if !info.networks.is_empty() {
        let mut net_els: Vec<AnyElement> = Vec::new();
        for (i, net) in info.networks.iter().enumerate() {
            let title = if !net.name.trim().is_empty() {
                net.name.trim().to_string()
            } else {
                net.description.trim().to_string()
            };
            let dot = if net.up { success } else { ink2.opacity(0.6) };
            let mut tags: Vec<AnyElement> = vec![chip(
                crate::i18n::t(if net.up { "在线" } else { "离线" }).to_string(),
                if net.up { success } else { ink2 },
                if net.up {
                    success.opacity(0.12)
                } else {
                    line.opacity(0.5)
                },
            )];
            if !net.mac.trim().is_empty() {
                tags.push(chip(
                    format!("MAC {}", net.mac.trim()),
                    ink2,
                    line.opacity(0.5),
                ));
            }
            let speed = system_info::format_link_speed(net.link_speed_bps);
            if !speed.is_empty() {
                tags.push(chip(speed, accent, accent.opacity(0.10)));
            }
            let mut col = div().flex().flex_col().gap(px(4.)).child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap(px(7.))
                    .child(div().w(px(7.)).h(px(7.)).rounded_full().bg(dot))
                    .child(
                        div()
                            .text_size(theme::text_label())
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(ink)
                            .child(title.clone()),
                    )
                    .children(tags),
            );
            if !net.description.trim().is_empty() && net.description.trim() != title {
                col = col.child(
                    div()
                        .text_size(theme::text_caption())
                        .text_color(ink2)
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(net.description.trim().to_string()),
                );
            }
            let mut addrs = Vec::new();
            if !net.ipv4.is_empty() {
                addrs.push(format!("IPv4 {}", net.ipv4.join(", ")));
            }
            if !net.ipv6.is_empty() {
                addrs.push(format!("IPv6 {}", net.ipv6.join(", ")));
            }
            if !addrs.is_empty() {
                col = col.child(
                    div()
                        .text_size(theme::text_caption())
                        .text_color(ink2)
                        .line_height(relative(1.4))
                        .child(addrs.join(" · ")),
                );
            }
            let mut row = div().w_full().flex().flex_col().child(col);
            if i > 0 {
                row = row.border_t_1().border_color(line.opacity(0.7)).pt(px(10.));
            }
            net_els.push(row.into_any_element());
        }
        right.push(section_card(
            Icon::Network,
            success,
            crate::i18n::t("网络适配器"),
            None,
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .children(net_els)
                .into_any_element(),
        ));
    }

    if !info.displays.is_empty() {
        let mut display_els: Vec<AnyElement> = Vec::new();
        for (i, display) in info.displays.iter().enumerate() {
            let mut head = div().flex().items_center().flex_wrap().gap(px(6.)).child(
                div()
                    .text_size(theme::text_label())
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(ink)
                    .child(format!("{} {}", crate::i18n::t("显示器"), i + 1)),
            );
            if display.primary {
                head = head.child(chip(
                    crate::i18n::t("主显示器").to_string(),
                    accent,
                    theme::accent_soft(),
                ));
            }
            head = head.child(chip(
                format!("{} × {}", display.width, display.height),
                ink2,
                line.opacity(0.5),
            ));
            display_els.push(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(icon_tile(Icon::Display, accent, 30.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(3.))
                            .flex_1()
                            .min_w_0()
                            .child(head)
                            .child(
                                div()
                                    .text_size(theme::text_caption())
                                    .text_color(ink2)
                                    .child(format!(
                                        "{} {} × {}",
                                        crate::i18n::t("工作区"),
                                        display.work_width,
                                        display.work_height
                                    )),
                            ),
                    )
                    .into_any_element(),
            );
        }
        right.push(section_card(
            Icon::Display,
            accent,
            crate::i18n::t("显示器"),
            None,
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .children(display_els)
                .into_any_element(),
        ));
    }

    div()
        .id("monitor-sysinfo-scroll")
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .items_center()
        .child(
            div()
                .w_full()
                .max_w(px(1180.))
                .flex()
                .flex_col()
                .gap(px(12.))
                .pb(px(8.))
                .child(overview)
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_start()
                        .gap(px(12.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(12.))
                                .children(left),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(12.))
                                .children(right),
                        ),
                ),
        )
        .into_any_element()
}
