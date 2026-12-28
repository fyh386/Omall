//! 系统监控：端口占用采集（标准用户权限，无需管理员）。
//! 统一通过 `list_ports()` 获取 TCP/UDP 端口与所属进程，供监控页面和 AI 工具复用。

use std::collections::HashSet;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PortProtocol {
    Tcp,
    Tcp6,
    Udp,
    Udp6,
}

impl PortProtocol {
    pub fn key(self) -> &'static str {
        match self {
            PortProtocol::Tcp => "tcp",
            PortProtocol::Tcp6 => "tcp6",
            PortProtocol::Udp => "udp",
            PortProtocol::Udp6 => "udp6",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            PortProtocol::Tcp => "TCP",
            PortProtocol::Tcp6 => "TCP6",
            PortProtocol::Udp => "UDP",
            PortProtocol::Udp6 => "UDP6",
        }
    }

    pub fn is_udp(self) -> bool {
        matches!(self, PortProtocol::Udp | PortProtocol::Udp6)
    }

    fn rank(self) -> u8 {
        match self {
            PortProtocol::Tcp => 0,
            PortProtocol::Tcp6 => 1,
            PortProtocol::Udp => 2,
            PortProtocol::Udp6 => 3,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TcpState {
    Closed,
    Listen,
    SynSent,
    SynReceived,
    Established,
    FinWait1,
    FinWait2,
    CloseWait,
    Closing,
    LastAck,
    TimeWait,
}

impl TcpState {
    pub fn from_win32(raw: u32) -> Self {
        match raw {
            1 => TcpState::Closed,
            2 => TcpState::Listen,
            3 => TcpState::SynSent,
            4 => TcpState::SynReceived,
            5 => TcpState::Established,
            6 => TcpState::FinWait1,
            7 => TcpState::FinWait2,
            8 => TcpState::CloseWait,
            9 => TcpState::Closing,
            10 => TcpState::LastAck,
            11 => TcpState::TimeWait,
            _ => TcpState::Closed,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            TcpState::Closed => "closed",
            TcpState::Listen => "listen",
            TcpState::SynSent => "synSent",
            TcpState::SynReceived => "synReceived",
            TcpState::Established => "established",
            TcpState::FinWait1 => "finWait1",
            TcpState::FinWait2 => "finWait2",
            TcpState::CloseWait => "closeWait",
            TcpState::Closing => "closing",
            TcpState::LastAck => "lastAck",
            TcpState::TimeWait => "timeWait",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            TcpState::Closed => crate::i18n::t("已关闭"),
            TcpState::Listen => crate::i18n::t("监听"),
            TcpState::SynSent => crate::i18n::t("正在连接"),
            TcpState::SynReceived => crate::i18n::t("正在接受"),
            TcpState::Established => crate::i18n::t("已连接"),
            TcpState::FinWait1 | TcpState::FinWait2 | TcpState::Closing => {
                crate::i18n::t("正在关闭")
            }
            TcpState::CloseWait => crate::i18n::t("等待关闭"),
            TcpState::LastAck => crate::i18n::t("正在关闭"),
            TcpState::TimeWait => crate::i18n::t("等待超时"),
        }
    }

    pub fn is_listening(self) -> bool {
        self == TcpState::Listen
    }

    fn rank(self) -> u8 {
        match self {
            TcpState::Listen => 0,
            TcpState::Established => 1,
            TcpState::SynSent => 2,
            TcpState::SynReceived => 3,
            TcpState::FinWait1 => 4,
            TcpState::FinWait2 => 5,
            TcpState::CloseWait => 6,
            TcpState::Closing => 7,
            TcpState::LastAck => 8,
            TcpState::TimeWait => 9,
            TcpState::Closed => 10,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PortEntry {
    pub protocol: PortProtocol,
    pub local_addr: String,
    pub local_port: u16,
    pub remote_addr: Option<String>,
    pub remote_port: Option<u16>,
    pub state: Option<TcpState>,
    pub pid: u32,
    pub process: String,
}

impl PortEntry {
    /// 是否占用本地端口（TCP 监听或 UDP 绑定）。
    pub fn occupies_port(&self) -> bool {
        self.state.is_some_and(TcpState::is_listening) || self.protocol.is_udp()
    }

    pub fn state_label(&self) -> &'static str {
        match self.state {
            Some(state) => state.label(),
            None if self.protocol.is_udp() => crate::i18n::t("已绑定"),
            None => "—",
        }
    }

    pub fn process_label(&self) -> &str {
        if self.process.is_empty() {
            crate::i18n::t("未知进程")
        } else {
            &self.process
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum PortStateFilter {
    #[default]
    Occupied,
    All,
    Established,
}

impl PortStateFilter {
    pub fn key(self) -> &'static str {
        match self {
            PortStateFilter::Occupied => "listen",
            PortStateFilter::All => "all",
            PortStateFilter::Established => "established",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            PortStateFilter::Occupied => crate::i18n::t("占用端口"),
            PortStateFilter::All => crate::i18n::t("全部"),
            PortStateFilter::Established => crate::i18n::t("已连接"),
        }
    }

    pub fn matches(self, entry: &PortEntry) -> bool {
        match self {
            PortStateFilter::Occupied => entry.occupies_port(),
            PortStateFilter::All => true,
            PortStateFilter::Established => entry.state == Some(TcpState::Established),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum PortProtocolFilter {
    #[default]
    All,
    Tcp,
    Udp,
}

impl PortProtocolFilter {
    pub fn key(self) -> &'static str {
        match self {
            PortProtocolFilter::All => "all",
            PortProtocolFilter::Tcp => "tcp",
            PortProtocolFilter::Udp => "udp",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            PortProtocolFilter::All => crate::i18n::t("全部协议"),
            PortProtocolFilter::Tcp => "TCP",
            PortProtocolFilter::Udp => "UDP",
        }
    }

    pub fn matches(self, entry: &PortEntry) -> bool {
        match self {
            PortProtocolFilter::All => true,
            PortProtocolFilter::Tcp => !entry.protocol.is_udp(),
            PortProtocolFilter::Udp => entry.protocol.is_udp(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum PortSort {
    Process,
    Pid,
    Protocol,
    LocalAddress,
    #[default]
    LocalPort,
    RemoteAddress,
    RemotePort,
    State,
}

impl PortSort {
    pub fn key(self) -> &'static str {
        match self {
            PortSort::Process => "process",
            PortSort::Pid => "pid",
            PortSort::Protocol => "protocol",
            PortSort::LocalAddress => "local_address",
            PortSort::LocalPort => "local_port",
            PortSort::RemoteAddress => "remote_address",
            PortSort::RemotePort => "remote_port",
            PortSort::State => "state",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            PortSort::Process => crate::i18n::t("进程"),
            PortSort::Pid => "PID",
            PortSort::Protocol => crate::i18n::t("协议"),
            PortSort::LocalAddress => crate::i18n::t("本地地址"),
            PortSort::LocalPort => crate::i18n::t("本地端口"),
            PortSort::RemoteAddress => crate::i18n::t("远程地址"),
            PortSort::RemotePort => crate::i18n::t("远程端口"),
            PortSort::State => crate::i18n::t("状态"),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PortStats {
    pub listening: usize,
    pub established: usize,
    pub udp: usize,
    pub processes: usize,
}

pub fn stats(entries: &[PortEntry]) -> PortStats {
    let mut pids = HashSet::new();
    let mut out = PortStats::default();
    for entry in entries {
        if entry.pid != 0 {
            pids.insert(entry.pid);
        }
        if entry.protocol.is_udp() {
            out.udp += 1;
        } else if entry.state == Some(TcpState::Listen) {
            out.listening += 1;
        } else if entry.state == Some(TcpState::Established) {
            out.established += 1;
        }
    }
    out.processes = pids.len();
    out
}

fn query_matches(entry: &PortEntry, query: &str) -> bool {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return true;
    }
    let remote_addr = entry.remote_addr.as_deref().unwrap_or("");
    entry.process.to_ascii_lowercase().contains(&q)
        || entry.pid.to_string().contains(&q)
        || entry.protocol.label().to_ascii_lowercase().contains(&q)
        || entry.protocol.key().contains(&q)
        || entry.local_addr.to_ascii_lowercase().contains(&q)
        || entry.local_port.to_string().contains(&q)
        || remote_addr.to_ascii_lowercase().contains(&q)
        || entry
            .remote_port
            .is_some_and(|port| port.to_string().contains(&q))
        || entry.state.is_some_and(|state| {
            state.key().to_ascii_lowercase().contains(&q) || state.label().contains(&q)
        })
        || entry.occupies_port() && crate::i18n::t("占用端口").contains(&q)
}

/// 统一筛选入口：状态、协议与关键词（端口 / 地址 / 进程 / PID）。
pub fn filter_ports<'a>(
    entries: &'a [PortEntry],
    state: PortStateFilter,
    protocol: PortProtocolFilter,
    query: &str,
) -> Vec<&'a PortEntry> {
    entries
        .iter()
        .filter(|entry| {
            state.matches(entry) && protocol.matches(entry) && query_matches(entry, query)
        })
        .collect()
}

pub fn sort_ports(entries: &mut [PortEntry], key: PortSort, desc: bool) {
    entries.sort_by(|a, b| {
        let order = match key {
            PortSort::Process => a
                .process
                .to_ascii_lowercase()
                .cmp(&b.process.to_ascii_lowercase()),
            PortSort::Pid => a.pid.cmp(&b.pid),
            PortSort::Protocol => a
                .protocol
                .rank()
                .cmp(&b.protocol.rank())
                .then(a.local_port.cmp(&b.local_port)),
            PortSort::LocalAddress => a
                .local_addr
                .cmp(&b.local_addr)
                .then(a.local_port.cmp(&b.local_port)),
            PortSort::LocalPort => a
                .local_port
                .cmp(&b.local_port)
                .then(a.protocol.rank().cmp(&b.protocol.rank()))
                .then(a.pid.cmp(&b.pid)),
            PortSort::RemoteAddress => a
                .remote_addr
                .as_deref()
                .unwrap_or("")
                .cmp(b.remote_addr.as_deref().unwrap_or(""))
                .then(a.remote_port.cmp(&b.remote_port)),
            PortSort::RemotePort => a.remote_port.unwrap_or(0).cmp(&b.remote_port.unwrap_or(0)),
            PortSort::State => a
                .state
                .map(TcpState::rank)
                .unwrap_or(9)
                .cmp(&b.state.map(TcpState::rank).unwrap_or(9)),
        };
        let order = order
            .then(a.local_port.cmp(&b.local_port))
            .then(a.pid.cmp(&b.pid));
        if desc { order.reverse() } else { order }
    });
}

#[cfg(windows)]
mod windows_impl {
    use std::collections::HashMap;
    use std::ffi::c_void;
    use std::net::{Ipv4Addr, Ipv6Addr};

    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_INSUFFICIENT_BUFFER, INVALID_HANDLE_VALUE, NO_ERROR,
    };
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetExtendedTcpTable, GetExtendedUdpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCPROW_OWNER_PID,
        MIB_UDP6ROW_OWNER_PID, MIB_UDPROW_OWNER_PID, TCP_TABLE_OWNER_PID_ALL, UDP_TABLE_OWNER_PID,
    };
    use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };

    use super::{PortEntry, PortProtocol, TcpState};

    const MAX_TABLE_BYTES: u32 = 64 * 1024 * 1024;

    fn port(raw: u32) -> u16 {
        u16::from_be(raw as u16)
    }

    /// 读取一张 `MIB_*TABLE_OWNER_PID` 表；缓冲区用字节数组 + read_unaligned，避免对齐问题。
    fn table_rows<T: Copy>(fill: impl Fn(*mut c_void, *mut u32) -> u32) -> Result<Vec<T>, String> {
        let mut size = 64 * 1024u32;
        for _ in 0..6 {
            let mut buf = vec![0u8; size as usize];
            let mut len = size;
            let code = fill(buf.as_mut_ptr() as *mut c_void, &mut len);
            if code == NO_ERROR {
                let count =
                    unsafe { std::ptr::read_unaligned(buf.as_ptr() as *const u32) } as usize;
                let offset = std::mem::align_of::<T>().max(4);
                let max = buf.len().saturating_sub(offset) / std::mem::size_of::<T>();
                let count = count.min(max);
                let mut out = Vec::with_capacity(count);
                for i in 0..count {
                    let ptr = unsafe {
                        buf.as_ptr()
                            .add(offset + i * std::mem::size_of::<T>())
                            .cast::<T>()
                    };
                    out.push(unsafe { std::ptr::read_unaligned(ptr) });
                }
                return Ok(out);
            }
            if code != ERROR_INSUFFICIENT_BUFFER {
                return Err(format!("读取端口表失败（错误码 {code}）"));
            }
            let next = len.max(size).saturating_add(16 * 1024);
            if next > MAX_TABLE_BYTES || next <= size {
                return Err("端口表超过大小上限".into());
            }
            size = next;
        }
        Err("端口表缓冲区多次重试仍不足".into())
    }

    fn process_names() -> HashMap<u32, String> {
        let mut names = HashMap::new();
        let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if snap == INVALID_HANDLE_VALUE || snap.is_null() {
            return names;
        }
        let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        if unsafe { Process32FirstW(snap, &mut entry) } != 0 {
            loop {
                let len = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
                names.insert(entry.th32ProcessID, name);
                if unsafe { Process32NextW(snap, &mut entry) } == 0 {
                    break;
                }
            }
        }
        unsafe { CloseHandle(snap) };
        names
    }

    pub fn list_ports() -> Result<Vec<PortEntry>, String> {
        let mut out = Vec::new();

        for r in table_rows::<MIB_TCPROW_OWNER_PID>(|p, size| unsafe {
            GetExtendedTcpTable(p, size, 0, AF_INET as u32, TCP_TABLE_OWNER_PID_ALL, 0)
        })? {
            let state = TcpState::from_win32(r.dwState);
            let listening = state.is_listening();
            out.push(PortEntry {
                protocol: PortProtocol::Tcp,
                local_addr: Ipv4Addr::from(r.dwLocalAddr.to_ne_bytes()).to_string(),
                local_port: port(r.dwLocalPort),
                remote_addr: (!listening)
                    .then(|| Ipv4Addr::from(r.dwRemoteAddr.to_ne_bytes()).to_string()),
                remote_port: (!listening).then(|| port(r.dwRemotePort)),
                state: Some(state),
                pid: r.dwOwningPid,
                process: String::new(),
            });
        }

        for r in table_rows::<MIB_TCP6ROW_OWNER_PID>(|p, size| unsafe {
            GetExtendedTcpTable(p, size, 0, AF_INET6 as u32, TCP_TABLE_OWNER_PID_ALL, 0)
        })? {
            let state = TcpState::from_win32(r.dwState);
            let listening = state.is_listening();
            out.push(PortEntry {
                protocol: PortProtocol::Tcp6,
                local_addr: Ipv6Addr::from(r.ucLocalAddr).to_string(),
                local_port: port(r.dwLocalPort),
                remote_addr: (!listening).then(|| Ipv6Addr::from(r.ucRemoteAddr).to_string()),
                remote_port: (!listening).then(|| port(r.dwRemotePort)),
                state: Some(state),
                pid: r.dwOwningPid,
                process: String::new(),
            });
        }

        for r in table_rows::<MIB_UDPROW_OWNER_PID>(|p, size| unsafe {
            GetExtendedUdpTable(p, size, 0, AF_INET as u32, UDP_TABLE_OWNER_PID, 0)
        })? {
            out.push(PortEntry {
                protocol: PortProtocol::Udp,
                local_addr: Ipv4Addr::from(r.dwLocalAddr.to_ne_bytes()).to_string(),
                local_port: port(r.dwLocalPort),
                remote_addr: None,
                remote_port: None,
                state: None,
                pid: r.dwOwningPid,
                process: String::new(),
            });
        }

        for r in table_rows::<MIB_UDP6ROW_OWNER_PID>(|p, size| unsafe {
            GetExtendedUdpTable(p, size, 0, AF_INET6 as u32, UDP_TABLE_OWNER_PID, 0)
        })? {
            out.push(PortEntry {
                protocol: PortProtocol::Udp6,
                local_addr: Ipv6Addr::from(r.ucLocalAddr).to_string(),
                local_port: port(r.dwLocalPort),
                remote_addr: None,
                remote_port: None,
                state: None,
                pid: r.dwOwningPid,
                process: String::new(),
            });
        }

        let names = process_names();
        for entry in &mut out {
            entry.process = names.get(&entry.pid).cloned().unwrap_or_default();
        }
        Ok(out)
    }
}

/// 枚举当前 TCP / UDP 端口占用与所属进程。
#[cfg(windows)]
pub fn list_ports() -> Result<Vec<PortEntry>, String> {
    windows_impl::list_ports()
}

#[cfg(not(windows))]
pub fn list_ports() -> Result<Vec<PortEntry>, String> {
    Err("仅支持 Windows".into())
}

#[cfg(test)]
mod tests {
    use super::{
        PortEntry, PortProtocol, PortProtocolFilter, PortSort, PortStateFilter, TcpState,
        filter_ports, sort_ports, stats,
    };

    fn entry(
        protocol: PortProtocol,
        local_port: u16,
        state: Option<TcpState>,
        pid: u32,
        process: &str,
    ) -> PortEntry {
        PortEntry {
            protocol,
            local_addr: "127.0.0.1".into(),
            local_port,
            remote_addr: (state == Some(TcpState::Established)).then(|| "10.0.0.2".into()),
            remote_port: (state == Some(TcpState::Established)).then_some(443),
            state,
            pid,
            process: process.into(),
        }
    }

    #[test]
    fn tcp_state_mapping_matches_win32_values() {
        assert_eq!(TcpState::from_win32(2), TcpState::Listen);
        assert_eq!(TcpState::from_win32(5), TcpState::Established);
        assert_eq!(TcpState::from_win32(11), TcpState::TimeWait);
        assert_eq!(TcpState::from_win32(99), TcpState::Closed);
    }

    #[test]
    fn filters_by_state_protocol_and_query() {
        let entries = vec![
            entry(
                PortProtocol::Tcp,
                8080,
                Some(TcpState::Listen),
                10,
                "web.exe",
            ),
            entry(
                PortProtocol::Tcp6,
                8443,
                Some(TcpState::Listen),
                10,
                "web.exe",
            ),
            entry(
                PortProtocol::Tcp,
                50000,
                Some(TcpState::Established),
                20,
                "client.exe",
            ),
            entry(PortProtocol::Udp, 5353, None, 30, "dns.exe"),
        ];
        let occupied = filter_ports(
            &entries,
            PortStateFilter::Occupied,
            PortProtocolFilter::All,
            "",
        );
        assert_eq!(occupied.len(), 3);
        let established = filter_ports(
            &entries,
            PortStateFilter::Established,
            PortProtocolFilter::All,
            "",
        );
        assert_eq!(established.len(), 1);
        let tcp = filter_ports(
            &entries,
            PortStateFilter::All,
            PortProtocolFilter::Tcp,
            "web",
        );
        assert_eq!(tcp.len(), 2);
        let port = filter_ports(
            &entries,
            PortStateFilter::All,
            PortProtocolFilter::All,
            "5353",
        );
        assert_eq!(port.len(), 1);
        assert_eq!(port[0].process, "dns.exe");
    }

    #[test]
    fn stats_and_occupied_port_detection() {
        let entries = vec![
            entry(PortProtocol::Tcp, 80, Some(TcpState::Listen), 1, "a"),
            entry(
                PortProtocol::Tcp,
                50000,
                Some(TcpState::Established),
                1,
                "a",
            ),
            entry(PortProtocol::Udp, 5353, None, 2, "b"),
        ];
        assert!(entries[0].occupies_port());
        assert!(!entries[1].occupies_port());
        assert!(entries[2].occupies_port());
        let s = stats(&entries);
        assert_eq!(s.listening, 1);
        assert_eq!(s.established, 1);
        assert_eq!(s.udp, 1);
        assert_eq!(s.processes, 2);
    }

    #[test]
    fn sort_ports_by_local_port_descending() {
        let mut entries = vec![
            entry(PortProtocol::Tcp, 8080, Some(TcpState::Listen), 1, "a"),
            entry(PortProtocol::Udp, 53, None, 2, "b"),
            entry(PortProtocol::Tcp6, 443, Some(TcpState::Listen), 3, "c"),
        ];
        sort_ports(&mut entries, PortSort::LocalPort, true);
        let ports: Vec<u16> = entries.iter().map(|e| e.local_port).collect();
        assert_eq!(ports, vec![8080, 443, 53]);
    }
}
