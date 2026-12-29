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

    fn render_system_info(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let panel = theme::panel_bg();
        let card_bg = theme::card();
        let line = theme::stroke();
        let ink = theme::ink();
        let ink2 = theme::ink2();
        let loading = self.monitor.sysinfo_loading;
        let error = self.monitor.sysinfo_error.clone();
        let info = self.monitor.sysinfo.clone();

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
                        crate::i18n::t("查看本机系统与硬件信息（标准用户权限，无需管理员）"),
                    )),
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
                Icon::Chip,
                &detail,
                crate::i18n::t("点击「刷新」重试；该功能仅使用标准用户权限"),
            )
        };

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(panel)
            .p(px(18.))
            .gap(px(10.))
            .child(header)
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
                    .child(body),
            )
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
    let card = theme::card();
    let mut el = div().flex().items_center().gap(px(4.));
    for (page, label) in [
        (MonitorPage::Ports, "端口占用"),
        (MonitorPage::SysInfo, "系统信息"),
    ] {
        let is_active = active == page;
        el = el.child(
            div()
                .id(SharedString::from(format!("monitor-page-{}", page.key())))
                .h(px(28.))
                .px(px(10.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(theme::radius_xs())
                .border_1()
                .border_color(if is_active {
                    accent.opacity(0.35)
                } else {
                    line
                })
                .cursor_pointer()
                .bg(if is_active {
                    accent.opacity(0.10)
                } else {
                    card
                })
                .text_size(theme::text_meta())
                .font_weight(if is_active {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::NORMAL
                })
                .text_color(if is_active { accent } else { ink })
                .hover(|s| s.bg(theme::panel_bg()))
                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                    this.monitor.switch_page(page);
                    cx.notify();
                }))
                .child(crate::i18n::t(label)),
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
    let line = theme::stroke();
    let ink = theme::ink();
    let ink2 = theme::ink2();
    let label = if loading {
        crate::i18n::t("刷新中…").to_string()
    } else {
        crate::i18n::t("刷新").to_string()
    };
    div()
        .id(id)
        .h(px(28.))
        .px(px(10.))
        .flex()
        .items_center()
        .gap(px(5.))
        .rounded(theme::radius_xs())
        .border_1()
        .border_color(line)
        .cursor_pointer()
        .bg(theme::card())
        .text_size(theme::text_meta())
        .font_weight(FontWeight::MEDIUM)
        .text_color(ink)
        .hover(|s| s.bg(theme::panel_bg()))
        .child(assets::icon(Icon::Refresh, 13., ink2))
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
        .child(assets::icon(icon, 38., ink2))
        .child(
            div()
                .text_size(px(14.))
                .font_weight(FontWeight::BOLD)
                .text_color(ink)
                .child(title.to_string()),
        )
        .child(
            div()
                .max_w(px(480.))
                .text_size(theme::text_meta())
                .line_height(relative(1.6))
                .text_color(ink2)
                .child(desc.to_string()),
        )
        .into_any_element()
}

fn push_info_card(cards: &mut Vec<AnyElement>, title: &'static str, rows: Vec<(String, String)>) {
    if rows.iter().any(|(_, value)| !value.trim().is_empty()) {
        cards.push(info_card(title, rows));
    }
}

fn info_card(title: &'static str, rows: Vec<(String, String)>) -> AnyElement {
    let ink = theme::ink();
    let ink2 = theme::ink2();
    let line = theme::stroke();
    let mut body = div().flex().flex_col().gap(px(6.));
    for (label, value) in rows {
        if value.trim().is_empty() {
            continue;
        }
        body = body.child(
            div()
                .flex()
                .items_start()
                .gap(px(10.))
                .child(
                    div()
                        .w(px(104.))
                        .flex_shrink_0()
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
                ),
        );
    }
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(px(8.))
        .p(px(14.))
        .rounded(theme::radius_md())
        .bg(theme::panel_bg())
        .border_1()
        .border_color(line)
        .child(
            div()
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(ink)
                .child(title),
        )
        .child(body)
        .into_any_element()
}

fn system_info_cards(info: &SystemInfoReport) -> AnyElement {
    let mut cards: Vec<AnyElement> = Vec::new();
    let sys = &info.system;
    let (days, hours, minutes) = system_info::uptime_parts(sys.uptime_secs.saturating_mul(1000));
    push_info_card(
        &mut cards,
        crate::i18n::t("系统与运行环境"),
        vec![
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
            (
                crate::i18n::t("安全启动").to_string(),
                match sys.secure_boot.as_str() {
                    "enabled" => crate::i18n::t("开启").to_string(),
                    "disabled" => crate::i18n::t("关闭").to_string(),
                    _ => String::new(),
                },
            ),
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
        ],
    );

    let cpu = &info.cpu;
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
    push_info_card(
        &mut cards,
        crate::i18n::t("处理器"),
        vec![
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
                cpu.base_mhz.map(|m| format!("{m} MHz")).unwrap_or_default(),
            ),
            (crate::i18n::t("架构").to_string(), cpu.arch.clone()),
            (crate::i18n::t("缓存").to_string(), cache),
        ],
    );

    let mem = &info.memory;
    let mut mem_rows = vec![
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
            crate::i18n::t("使用率").to_string(),
            format!("{}%", mem.load_percent),
        ),
        (
            crate::i18n::t("页面文件").to_string(),
            crate::i18n::disk_space(
                &format_size(mem.pagefile_available_bytes),
                &format_size(mem.pagefile_total_bytes),
            ),
        ),
    ];
    for (i, module) in mem.modules.iter().enumerate() {
        let label = if module.slot.trim().is_empty() {
            format!("{} {}", crate::i18n::t("内存条"), i + 1)
        } else {
            module.slot.trim().to_string()
        };
        let mut parts = vec![format_size(module.size_bytes)];
        if !module.memory_type.is_empty() {
            parts.push(module.memory_type.clone());
        }
        if module.speed_mts > 0 {
            parts.push(format!("{} MT/s", module.speed_mts));
        }
        if !module.manufacturer.is_empty() {
            parts.push(module.manufacturer.clone());
        }
        if !module.part_number.is_empty() {
            parts.push(module.part_number.clone());
        }
        mem_rows.push((label, parts.join(" · ")));
    }
    push_info_card(&mut cards, crate::i18n::t("内存"), mem_rows);

    let fw = &info.firmware;
    push_info_card(
        &mut cards,
        crate::i18n::t("主板与固件"),
        vec![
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
        ],
    );

    if !info.gpus.is_empty() {
        let mut rows = Vec::new();
        for (i, gpu) in info.gpus.iter().enumerate() {
            let label = if info.gpus.len() > 1 {
                format!("{} {}", crate::i18n::t("显卡"), i + 1)
            } else {
                crate::i18n::t("显卡").to_string()
            };
            rows.push((label, gpu.name.clone()));
            rows.push((crate::i18n::t("厂商").to_string(), gpu.vendor.clone()));
            rows.push((
                crate::i18n::t("驱动版本").to_string(),
                gpu.driver_version.clone(),
            ));
        }
        push_info_card(&mut cards, crate::i18n::t("显卡"), rows);
    }

    if !info.disks.is_empty() {
        let mut rows = Vec::new();
        for disk in &info.disks {
            let label = if disk.label.trim().is_empty() {
                disk.root.clone()
            } else {
                format!("{} {}", disk.root, disk.label.trim())
            };
            let kind = match disk.kind.as_str() {
                "local" => crate::i18n::t("本地磁盘"),
                "removable" => crate::i18n::t("可移动磁盘"),
                "network" => crate::i18n::t("网络驱动器"),
                "optical" => crate::i18n::t("光驱"),
                _ => crate::i18n::t("其他磁盘"),
            };
            let mut parts = vec![kind.to_string()];
            if !disk.filesystem.trim().is_empty() {
                parts.push(disk.filesystem.trim().to_string());
            }
            parts.push(crate::i18n::disk_space(
                &format_size(disk.free_bytes),
                &format_size(disk.total_bytes),
            ));
            if !disk.model.trim().is_empty() {
                let mut model = disk.model.trim().to_string();
                if !disk.bus.trim().is_empty() {
                    model.push_str(&format!(" · {}", disk.bus.trim()));
                }
                parts.push(model);
            }
            rows.push((label, parts.join(" · ")));
        }
        push_info_card(&mut cards, crate::i18n::t("存储设备"), rows);
    }

    if !info.networks.is_empty() {
        let mut rows = Vec::new();
        for net in &info.networks {
            let label = if !net.name.trim().is_empty() {
                net.name.trim().to_string()
            } else {
                net.description.trim().to_string()
            };
            let mut parts = vec![crate::i18n::t(if net.up { "在线" } else { "离线" }).to_string()];
            if !net.description.trim().is_empty() && net.description.trim() != label {
                parts.push(net.description.trim().to_string());
            }
            if !net.mac.trim().is_empty() {
                parts.push(format!("MAC {}", net.mac.trim()));
            }
            if !net.ipv4.is_empty() {
                parts.push(format!("IPv4 {}", net.ipv4.join(", ")));
            }
            if !net.ipv6.is_empty() {
                parts.push(format!("IPv6 {}", net.ipv6.join(", ")));
            }
            let speed = system_info::format_link_speed(net.link_speed_bps);
            if !speed.is_empty() {
                parts.push(speed);
            }
            rows.push((label, parts.join(" · ")));
        }
        push_info_card(&mut cards, crate::i18n::t("网络适配器"), rows);
    }

    if !info.displays.is_empty() {
        let mut rows = Vec::new();
        for (i, display) in info.displays.iter().enumerate() {
            let label = if display.primary {
                crate::i18n::t("主显示器").to_string()
            } else {
                format!("{} {}", crate::i18n::t("显示器"), i + 1)
            };
            rows.push((
                label,
                format!(
                    "{} × {} · {} {} × {}",
                    display.width,
                    display.height,
                    crate::i18n::t("工作区"),
                    display.work_width,
                    display.work_height
                ),
            ));
        }
        push_info_card(&mut cards, crate::i18n::t("显示器"), rows);
    }

    let pwr = &info.power;
    let mut power_rows: Vec<(String, String)> = Vec::new();
    if pwr.ac_online {
        power_rows.push((
            crate::i18n::t("供电状态").to_string(),
            crate::i18n::t("交流电源").to_string(),
        ));
    } else if pwr.battery_present {
        power_rows.push((
            crate::i18n::t("供电状态").to_string(),
            crate::i18n::t("电池供电").to_string(),
        ));
    }
    if pwr.battery_present {
        if let Some(pct) = pwr.battery_percent {
            power_rows.push((crate::i18n::t("电池电量").to_string(), format!("{pct}%")));
        }
        power_rows.push((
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
            power_rows.push((
                crate::i18n::t("预计剩余续航").to_string(),
                crate::i18n::sysinfo_duration(d, h, m),
            ));
        }
    } else {
        power_rows.push((
            crate::i18n::t("电池").to_string(),
            crate::i18n::t("未检测到电池").to_string(),
        ));
    }
    push_info_card(&mut cards, crate::i18n::t("电源与电池"), power_rows);

    let snd = &info.sound;
    let mut sound_rows: Vec<(String, String)> = Vec::new();
    if !snd.render.is_empty() {
        sound_rows.push((
            crate::i18n::t("播放设备").to_string(),
            snd.render.join(" · "),
        ));
    }
    if !snd.capture.is_empty() {
        sound_rows.push((
            crate::i18n::t("录音设备").to_string(),
            snd.capture.join(" · "),
        ));
    }
    push_info_card(&mut cards, crate::i18n::t("音频设备"), sound_rows);

    div()
        .id("monitor-sysinfo-scroll")
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .items_center()
        .p(px(14.))
        .child(
            div()
                .w_full()
                .max_w(px(960.))
                .flex()
                .flex_col()
                .gap(px(12.))
                .children(cards),
        )
        .into_any_element()
}
