//! 系统与硬件信息采集（标准用户权限，无需管理员）。
//! 信息分类参考主流 Rust 开源实现（sysinfo 的系统/CPU/内存/磁盘/网络维度，
//! macchina / fastfetch 的固件、显卡、显示器展示项），全部通过 Win32 API 与只读注册表获取。

use serde::Serialize;

#[derive(Clone, Debug, Serialize, Default)]
pub struct SystemInfoReport {
    pub system: SystemSection,
    pub cpu: CpuSection,
    pub memory: MemorySection,
    pub firmware: FirmwareSection,
    pub gpus: Vec<GpuInfo>,
    pub disks: Vec<DiskInfo>,
    pub networks: Vec<NetworkInfo>,
    pub displays: Vec<DisplayInfo>,
    pub power: PowerSection,
    pub sound: SoundSection,
}

#[derive(Clone, Debug, Serialize, Default)]
pub struct SystemSection {
    pub hostname: String,
    pub username: String,
    pub os_name: String,
    pub os_version: String,
    pub os_build: String,
    pub os_arch: String,
    pub uptime_secs: u64,
    pub boot_time: String,
    pub omall_version: String,
    pub process_arch: String,
    pub install_type: String,
    pub product_id: String,
    pub locale: String,
    pub ui_language: String,
    pub timezone: String,
    pub firmware_type: String,
    pub secure_boot: String,
}

#[derive(Clone, Debug, Serialize, Default)]
pub struct CpuSection {
    pub name: String,
    pub physical_cores: u32,
    pub logical_cores: u32,
    pub base_mhz: Option<u32>,
    pub arch: String,
    pub l1_bytes: u64,
    pub l2_bytes: u64,
    pub l3_bytes: u64,
}

#[derive(Clone, Debug, Serialize, Default)]
pub struct MemorySection {
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub available_bytes: u64,
    pub load_percent: u32,
    pub pagefile_total_bytes: u64,
    pub pagefile_available_bytes: u64,
    pub modules: Vec<MemoryModule>,
}

#[derive(Clone, Debug, Serialize, Default)]
pub struct MemoryModule {
    pub slot: String,
    pub size_bytes: u64,
    pub memory_type: String,
    pub speed_mts: u32,
    pub manufacturer: String,
    pub part_number: String,
}

#[derive(Clone, Debug, Serialize, Default)]
pub struct PowerSection {
    pub ac_online: bool,
    pub battery_present: bool,
    pub battery_percent: Option<u8>,
    pub battery_charging: bool,
    pub battery_time_remaining_secs: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Default)]
pub struct SoundSection {
    pub render: Vec<String>,
    pub capture: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Default)]
pub struct FirmwareSection {
    pub system_vendor: String,
    pub system_model: String,
    pub system_family: String,
    pub board_vendor: String,
    pub board_model: String,
    pub board_version: String,
    pub bios_vendor: String,
    pub bios_version: String,
    pub bios_date: String,
}

#[derive(Clone, Debug, Serialize, Default)]
pub struct GpuInfo {
    pub name: String,
    pub vendor: String,
    pub driver_version: String,
}

#[derive(Clone, Debug, Serialize, Default)]
pub struct DiskInfo {
    pub root: String,
    pub label: String,
    pub kind: String,
    pub filesystem: String,
    pub total_bytes: u64,
    pub free_bytes: u64,
    pub model: String,
    pub bus: String,
}

#[derive(Clone, Debug, Serialize, Default)]
pub struct NetworkInfo {
    pub name: String,
    pub description: String,
    pub mac: String,
    pub ipv4: Vec<String>,
    pub ipv6: Vec<String>,
    pub link_speed_bps: u64,
    pub up: bool,
}

#[derive(Clone, Debug, Serialize, Default)]
pub struct DisplayInfo {
    pub id: String,
    pub primary: bool,
    pub width: i32,
    pub height: i32,
    pub work_width: i32,
    pub work_height: i32,
}

pub fn uptime_parts(ms: u64) -> (u64, u64, u64) {
    let secs = ms / 1000;
    (secs / 86_400, (secs % 86_400) / 3600, (secs % 3600) / 60)
}

pub fn cpu_arch_label(arch: u16) -> &'static str {
    match arch {
        9 => "x64",
        12 => "ARM64",
        5 => "ARM",
        0 => "x86",
        _ => "",
    }
}

pub fn bus_type_label(bus: u32) -> &'static str {
    match bus {
        0x01 => "SCSI",
        0x02 => "ATAPI",
        0x03 => "ATA",
        0x06 => "Fibre",
        0x07 => "USB",
        0x08 => "RAID",
        0x09 => "iSCSI",
        0x0A => "SAS",
        0x0B => "SATA",
        0x0E => "Virtual",
        0x0F => "Virtual",
        0x11 => "NVMe",
        _ => "",
    }
}

pub fn mac_string(bytes: &[u8]) -> String {
    bytes
        .iter()
        .take(8)
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(":")
}

/// Windows 11 的注册表 ProductName 仍显示 Windows 10，按内部版本号纠正。
pub fn windows_product_name(raw: &str, build: u32) -> String {
    let raw = raw.trim();
    if build >= 22_000 && raw.starts_with("Windows 10") {
        raw.replacen("Windows 10", "Windows 11", 1)
    } else {
        raw.to_string()
    }
}

pub fn format_link_speed(bps: u64) -> String {
    if bps == 0 {
        return String::new();
    }
    if bps >= 1_000_000_000 {
        format!("{:.1} Gbps", bps as f64 / 1_000_000_000.0)
    } else if bps >= 1_000_000 {
        format!("{:.0} Mbps", bps as f64 / 1_000_000.0)
    } else {
        format!("{:.0} Kbps", bps as f64 / 1_000.0)
    }
}

fn le_u32(buf: &[u8], off: usize) -> u32 {
    buf.get(off..off + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .unwrap_or(0)
}

fn cstr_at(buf: &[u8], off: usize) -> String {
    let off = off as usize;
    if off == 0 || off >= buf.len() {
        return String::new();
    }
    let end = buf[off..]
        .iter()
        .position(|&b| b == 0)
        .map(|p| off + p)
        .unwrap_or(buf.len());
    String::from_utf8_lossy(&buf[off..end]).trim().to_string()
}

/// 解析 STORAGE_DEVICE_DESCRIPTOR，返回 (型号, 总线类型, BusType 原始值)。
pub fn parse_storage_descriptor(buf: &[u8]) -> (String, String, u32) {
    if buf.len() < 36 {
        return (String::new(), String::new(), 0);
    }
    let vendor = cstr_at(buf, le_u32(buf, 12) as usize);
    let product = cstr_at(buf, le_u32(buf, 16) as usize);
    let bus = le_u32(buf, 28);
    let model = match (vendor.is_empty(), product.is_empty()) {
        (false, false)
            if product
                .to_ascii_lowercase()
                .contains(&vendor.to_ascii_lowercase()) =>
        {
            product
        }
        (false, false) => format!("{vendor} {product}"),
        (true, false) => product,
        (false, true) => vendor,
        (true, true) => String::new(),
    };
    (model, bus_type_label(bus).to_string(), bus)
}

pub fn memory_type_label(code: u8) -> &'static str {
    match code {
        0x0F => "SDRAM",
        0x11 => "RDRAM",
        0x12 => "DDR",
        0x13 => "DDR2",
        0x14 => "DDR2 FB-DIMM",
        0x18 => "DDR3",
        0x1A => "DDR4",
        0x1B => "LPDDR",
        0x1C => "LPDDR2",
        0x1D => "LPDDR3",
        0x1E => "LPDDR4",
        0x1F => "NV-DIMM",
        0x20 => "HBM",
        0x21 => "HBM2",
        0x22 => "DDR5",
        0x23 => "LPDDR5",
        0x24 => "HBM3",
        _ => "",
    }
}

fn clean_smbios_text(raw: &str) -> String {
    let text = raw.trim().trim_matches(char::from(0)).trim();
    let lower = text.to_ascii_lowercase();
    const PLACEHOLDERS: &[&str] = &[
        "to be filled by o.e.m.",
        "default string",
        "not specified",
        "not available",
        "unknown",
        "none",
        "n/a",
        "o.e.m.",
    ];
    if lower.is_empty() || PLACEHOLDERS.contains(&lower.as_str()) {
        return String::new();
    }
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn smbios_string(strings: &[String], idx: u8) -> String {
    if idx == 0 {
        return String::new();
    }
    strings
        .get((idx - 1) as usize)
        .map(|s| clean_smbios_text(s))
        .unwrap_or_default()
}

/// 读取 SMBIOS 字符串集（位于格式化区之后，以 0x00 0x00 结尾），返回 (字符串表, 下一个结构起始)。
fn smbios_strings(raw: &[u8], start: usize, end: usize) -> (Vec<String>, usize) {
    let mut list = Vec::new();
    if start >= end {
        return (list, end);
    }
    if raw[start] == 0 {
        return (list, (start + 2).min(end));
    }
    let mut cur = start;
    let mut i = start;
    while i < end {
        if raw[i] == 0 {
            list.push(String::from_utf8_lossy(&raw[cur..i]).into_owned());
            if i + 1 < end && raw[i + 1] == 0 {
                return (list, i + 2);
            }
            cur = i + 1;
        }
        i += 1;
    }
    (list, end)
}

fn parse_memory_device(f: &[u8], strings: &[String]) -> Option<MemoryModule> {
    if f.len() < 0x15 {
        return None;
    }
    let size_raw = u16::from_le_bytes([f[0x0C], f[0x0D]]);
    let ext_size = if f.len() >= 0x20 { le_u32(f, 0x1C) } else { 0 };
    let size_mb: u64 = if size_raw == 0 || size_raw == 0xFFFF {
        0
    } else if size_raw == 0x7FFF {
        (ext_size & 0x7FFF_FFFF) as u64
    } else if size_raw & 0x8000 != 0 {
        // SMBIOS 3.1+ 单位 KB
        ((size_raw & 0x7FFF) as u64).div_ceil(1024)
    } else {
        size_raw as u64
    };
    if size_mb == 0 {
        return None;
    }
    let memory_type = memory_type_label(f.get(0x12).copied().unwrap_or(0)).to_string();
    let speed = if f.len() >= 0x17 {
        u16::from_le_bytes([f[0x15], f[0x16]]) as u32
    } else {
        0
    };
    let configured = if f.len() >= 0x22 {
        u16::from_le_bytes([f[0x20], f[0x21]]) as u32
    } else {
        0
    };
    let speed_mts = if configured > 0 { configured } else { speed };
    let locator = smbios_string(strings, f.get(0x10).copied().unwrap_or(0));
    let bank = smbios_string(strings, f.get(0x11).copied().unwrap_or(0));
    let slot = if locator.is_empty() { bank } else { locator };
    Some(MemoryModule {
        slot,
        size_bytes: size_mb.saturating_mul(1024 * 1024),
        memory_type,
        speed_mts,
        manufacturer: smbios_string(strings, f.get(0x17).copied().unwrap_or(0)),
        part_number: smbios_string(strings, f.get(0x1A).copied().unwrap_or(0)),
    })
}

/// 解析 GetSystemFirmwareTable('RSMB') 原始缓冲中的 SMBIOS Type 17 内存设备条目。
pub fn parse_smbios_memory(raw: &[u8]) -> Vec<MemoryModule> {
    let mut modules = Vec::new();
    if raw.len() < 8 {
        return modules;
    }
    let table_len = le_u32(raw, 4) as usize;
    let end = 8usize.saturating_add(table_len).min(raw.len());
    let mut pos = 8usize;
    while pos + 4 <= end {
        let typ = raw[pos];
        let len = raw[pos + 1] as usize;
        if len < 4 || pos + len > end {
            break;
        }
        let formatted = &raw[pos..pos + len];
        let (strings, next) = smbios_strings(raw, pos + len, end);
        if typ == 127 {
            break;
        }
        if typ == 17
            && let Some(module) = parse_memory_device(formatted, &strings)
        {
            modules.push(module);
        }
        if next <= pos {
            break;
        }
        pos = next;
    }
    modules
}

pub fn collect() -> SystemInfoReport {
    #[cfg(windows)]
    {
        imp::collect()
    }
    #[cfg(not(windows))]
    {
        SystemInfoReport::default()
    }
}

#[cfg(windows)]
mod imp {
    use super::*;

    use std::mem::size_of;
    use std::ptr;

    use windows_sys::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Globalization::{
        GetUserDefaultLocaleName, GetUserDefaultUILanguage, LCIDToLocaleName,
    };

    /// Windows 区域名称最大长度（LOCALE_NAME_MAX_LENGTH）。
    const LOCALE_NAME_MAX: usize = 85;
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST,
        GetAdaptersAddresses, IF_TYPE_SOFTWARE_LOOPBACK, IP_ADAPTER_ADDRESSES_LH,
    };
    use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows_sys::Win32::Networking::WinSock::{
        AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR_IN, SOCKADDR_IN6,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, GetVolumeInformationW, OPEN_EXISTING,
    };
    use windows_sys::Win32::System::IO::DeviceIoControl;
    use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    use windows_sys::Win32::System::SystemInformation::{
        CACHE_DESCRIPTOR, FirmwareTypeBios, FirmwareTypeUefi, GetFirmwareType,
        GetLogicalProcessorInformation, GetNativeSystemInfo, GetSystemFirmwareTable,
        GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX, RSMB, RelationCache,
        RelationProcessorCore, SYSTEM_INFO, SYSTEM_LOGICAL_PROCESSOR_INFORMATION,
    };
    use winreg::RegKey;
    use winreg::enums::HKEY_LOCAL_MACHINE;

    use std::net::{Ipv4Addr, Ipv6Addr};

    const CURRENT_VERSION: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    const CPU_KEY: &str = r"HARDWARE\DESCRIPTION\System\CentralProcessor\0";
    const BIOS_KEY: &str = r"HARDWARE\DESCRIPTION\System\BIOS";
    const DISPLAY_CLASS_KEY: &str =
        r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
    const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x0002_D140;
    const STORAGE_DEVICE_PROPERTY: u32 = 0;
    const PROPERTY_STANDARD_QUERY: u32 = 0;

    fn reg_string(hklm: &RegKey, key: &str, name: &str) -> String {
        hklm.open_subkey(key)
            .ok()
            .and_then(|k| k.get_value::<String, _>(name).ok())
            .map(|s| s.trim().trim_end_matches(char::from(0)).trim().to_string())
            .unwrap_or_default()
    }

    fn reg_u32(hklm: &RegKey, key: &str, name: &str) -> Option<u32> {
        hklm.open_subkey(key)
            .ok()
            .and_then(|k| k.get_value::<u32, _>(name).ok())
    }

    pub(super) fn collect() -> SystemInfoReport {
        SystemInfoReport {
            system: collect_system(),
            cpu: collect_cpu(),
            memory: collect_memory(),
            firmware: collect_firmware(),
            gpus: collect_gpus(),
            disks: collect_disks(),
            networks: collect_networks(),
            displays: collect_displays(),
            power: collect_power(),
            sound: collect_sound(),
        }
    }

    fn collect_system() -> SystemSection {
        let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
        let product_raw = reg_string(&hklm, CURRENT_VERSION, "ProductName");
        let build_num = reg_string(&hklm, CURRENT_VERSION, "CurrentBuildNumber");
        let build: u32 = build_num.parse().unwrap_or(0);
        let ubr = reg_u32(&hklm, CURRENT_VERSION, "UBR").unwrap_or(0);
        let version = {
            let display = reg_string(&hklm, CURRENT_VERSION, "DisplayVersion");
            if display.is_empty() {
                reg_string(&hklm, CURRENT_VERSION, "ReleaseId")
            } else {
                display
            }
        };
        let os_build = if build > 0 && ubr > 0 {
            format!("{build}.{ubr}")
        } else {
            build_num
        };
        let sys_info = native_system_info();
        let arch = cpu_arch_label(sys_info.0);
        let uptime_secs = unsafe { GetTickCount64() } / 1000;
        let boot_time = {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            crate::history::History::format_time(now.saturating_sub(uptime_secs))
        };
        let timezone = {
            let tz = reg_string(
                &hklm,
                r"SYSTEM\CurrentControlSet\Control\TimeZoneInformation",
                "TimeZoneKeyName",
            );
            if tz.is_empty() {
                reg_string(
                    &hklm,
                    r"SYSTEM\CurrentControlSet\Control\TimeZoneInformation",
                    "StandardName",
                )
            } else {
                tz
            }
        };
        let secure_boot = match reg_u32(
            &hklm,
            r"SYSTEM\CurrentControlSet\Control\SecureBoot\State",
            "UEFISecureBootEnabled",
        ) {
            Some(1) => "enabled".to_string(),
            Some(0) => "disabled".to_string(),
            _ => String::new(),
        };
        SystemSection {
            hostname: env_or("COMPUTERNAME", ""),
            username: env_or("USERNAME", ""),
            os_name: windows_product_name(&product_raw, build),
            os_version: version,
            os_build,
            os_arch: if arch.is_empty() {
                std::env::consts::ARCH.to_string()
            } else {
                arch.to_string()
            },
            uptime_secs,
            boot_time,
            omall_version: env!("CARGO_PKG_VERSION").to_string(),
            process_arch: match std::env::consts::ARCH {
                "x86_64" => "x64".to_string(),
                "aarch64" => "ARM64".to_string(),
                other => other.to_string(),
            },
            install_type: reg_string(&hklm, CURRENT_VERSION, "InstallationType"),
            product_id: reg_string(&hklm, CURRENT_VERSION, "ProductId"),
            locale: user_locale_name(),
            ui_language: lcid_locale_name(unsafe { GetUserDefaultUILanguage() } as u32),
            timezone,
            firmware_type: firmware_type_label(),
            secure_boot,
        }
    }

    fn pwstr_slice_to_string(units: &[u16]) -> String {
        let end = units.iter().position(|&c| c == 0).unwrap_or(units.len());
        String::from_utf16_lossy(&units[..end]).trim().to_string()
    }

    fn lcid_locale_name(lcid: u32) -> String {
        let mut buf = [0u16; LOCALE_NAME_MAX];
        let n = unsafe { LCIDToLocaleName(lcid, buf.as_mut_ptr(), buf.len() as i32, 0) };
        if n <= 1 {
            return String::new();
        }
        pwstr_slice_to_string(&buf[..(n as usize - 1).min(buf.len())])
    }

    fn user_locale_name() -> String {
        let mut buf = [0u16; LOCALE_NAME_MAX];
        let n = unsafe { GetUserDefaultLocaleName(buf.as_mut_ptr(), buf.len() as i32) };
        if n <= 1 {
            return String::new();
        }
        pwstr_slice_to_string(&buf[..(n as usize - 1).min(buf.len())])
    }

    fn firmware_type_label() -> String {
        let mut ft = 0i32;
        if unsafe { GetFirmwareType(&mut ft) } == 0 {
            return String::new();
        }
        if ft == FirmwareTypeUefi {
            "UEFI".to_string()
        } else if ft == FirmwareTypeBios {
            "BIOS".to_string()
        } else {
            String::new()
        }
    }

    fn env_or(key: &str, fallback: &str) -> String {
        std::env::var(key)
            .map(|v| v.trim().to_string())
            .ok()
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| fallback.to_string())
    }

    /// 返回 (处理器架构编码, 逻辑处理器数)。
    fn native_system_info() -> (u16, u32) {
        let mut info = SYSTEM_INFO::default();
        unsafe { GetNativeSystemInfo(&mut info) };
        let arch = unsafe { info.Anonymous.Anonymous.wProcessorArchitecture };
        (arch, info.dwNumberOfProcessors)
    }

    fn collect_cpu() -> CpuSection {
        let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
        let name = reg_string(&hklm, CPU_KEY, "ProcessorNameString");
        let base_mhz = reg_u32(&hklm, CPU_KEY, "~MHz");
        let (arch_code, logical) = native_system_info();
        let mut physical = 0u32;
        let mut l1 = 0u64;
        let mut l2 = 0u64;
        let mut l3 = 0u64;
        let mut len = 0u32;
        unsafe { GetLogicalProcessorInformation(ptr::null_mut(), &mut len) };
        if len > 0 {
            let n = len as usize / size_of::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION>();
            if n > 0 {
                let mut buf = vec![SYSTEM_LOGICAL_PROCESSOR_INFORMATION::default(); n];
                let ok = unsafe { GetLogicalProcessorInformation(buf.as_mut_ptr(), &mut len) };
                if ok != 0 {
                    for info in buf
                        .iter()
                        .take(len as usize / size_of::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION>())
                    {
                        if info.Relationship == RelationProcessorCore {
                            physical += 1;
                        } else if info.Relationship == RelationCache {
                            let cache: CACHE_DESCRIPTOR = unsafe { info.Anonymous.Cache };
                            match cache.Level {
                                1 => l1 += cache.Size as u64,
                                2 => l2 += cache.Size as u64,
                                3 => l3 += cache.Size as u64,
                                _ => {}
                            }
                        }
                    }
                }
            }
        }
        CpuSection {
            name,
            physical_cores: physical.max(1),
            logical_cores: logical.max(1),
            base_mhz,
            arch: cpu_arch_label(arch_code).to_string(),
            l1_bytes: l1,
            l2_bytes: l2,
            l3_bytes: l3,
        }
    }

    fn collect_memory() -> MemorySection {
        let mut status = MEMORYSTATUSEX {
            dwLength: size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        if unsafe { GlobalMemoryStatusEx(&mut status) } == 0 {
            return MemorySection::default();
        }
        let total = status.ullTotalPhys;
        let avail = status.ullAvailPhys;
        MemorySection {
            total_bytes: total,
            used_bytes: total.saturating_sub(avail),
            available_bytes: avail,
            load_percent: status.dwMemoryLoad as u32,
            pagefile_total_bytes: status.ullTotalPageFile,
            pagefile_available_bytes: status.ullAvailPageFile,
            modules: collect_memory_modules(),
        }
    }

    fn collect_memory_modules() -> Vec<MemoryModule> {
        let mut size = unsafe { GetSystemFirmwareTable(RSMB, 0, ptr::null_mut(), 0) };
        if size == 0 {
            return Vec::new();
        }
        let mut buf = vec![0u8; size as usize];
        size = unsafe { GetSystemFirmwareTable(RSMB, 0, buf.as_mut_ptr(), buf.len() as u32) };
        if size == 0 || size as usize > buf.len() {
            return Vec::new();
        }
        parse_smbios_memory(&buf[..size as usize])
    }

    fn collect_power() -> PowerSection {
        let mut status = SYSTEM_POWER_STATUS::default();
        if unsafe { GetSystemPowerStatus(&mut status) } == 0 {
            return PowerSection::default();
        }
        let ac_online = status.ACLineStatus == 1;
        let battery_present = status.BatteryFlag & 128 == 0 && status.BatteryFlag != 255;
        let battery_percent =
            (status.BatteryLifePercent != 255).then_some(status.BatteryLifePercent);
        let battery_charging = status.BatteryFlag & 8 != 0;
        let battery_time_remaining_secs =
            (battery_present && !ac_online && status.BatteryLifeTime != u32::MAX)
                .then_some(status.BatteryLifeTime as u64);
        PowerSection {
            ac_online,
            battery_present,
            battery_percent,
            battery_charging,
            battery_time_remaining_secs,
        }
    }

    fn collect_sound() -> SoundSection {
        SoundSection {
            render: sound_devices("Render"),
            capture: sound_devices("Capture"),
        }
    }

    fn sound_devices(flow: &str) -> Vec<String> {
        let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
        let root = format!(r"SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\{flow}");
        let Ok(key) = hklm.open_subkey(&root) else {
            return Vec::new();
        };
        let mut names: Vec<String> = Vec::new();
        for guid in key.enum_keys().flatten() {
            let Ok(dev) = key.open_subkey(&guid) else {
                continue;
            };
            let state = dev.get_value::<u32, _>("DeviceState").unwrap_or(0);
            if state != 1 {
                continue;
            }
            let Ok(props) = dev.open_subkey("Properties") else {
                continue;
            };
            let name = props
                .get_value::<String, _>("{a45c254e-df1c-4efd-8020-67d146a850e0},2")
                .or_else(|_| {
                    props.get_value::<String, _>("{b3f8fa53-0004-438e-9003-51a46e139bfc},6")
                })
                .unwrap_or_default();
            let name = name
                .trim()
                .trim_end_matches(char::from(0))
                .trim()
                .to_string();
            if !name.is_empty() && !names.contains(&name) {
                names.push(name);
            }
        }
        names.sort();
        names
    }

    fn collect_firmware() -> FirmwareSection {
        let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
        FirmwareSection {
            system_vendor: reg_string(&hklm, BIOS_KEY, "SystemManufacturer"),
            system_model: reg_string(&hklm, BIOS_KEY, "SystemProductName"),
            system_family: reg_string(&hklm, BIOS_KEY, "SystemFamily"),
            board_vendor: reg_string(&hklm, BIOS_KEY, "BaseBoardManufacturer"),
            board_model: reg_string(&hklm, BIOS_KEY, "BaseBoardProduct"),
            board_version: reg_string(&hklm, BIOS_KEY, "BaseBoardVersion"),
            bios_vendor: reg_string(&hklm, BIOS_KEY, "BIOSVendor"),
            bios_version: reg_string(&hklm, BIOS_KEY, "BIOSVersion"),
            bios_date: reg_string(&hklm, BIOS_KEY, "BIOSReleaseDate"),
        }
    }

    fn collect_gpus() -> Vec<GpuInfo> {
        let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
        let Ok(class) = hklm.open_subkey(DISPLAY_CLASS_KEY) else {
            return Vec::new();
        };
        let mut keys: Vec<String> = class
            .enum_keys()
            .flatten()
            .filter(|name| name.chars().all(|c| c.is_ascii_digit()))
            .collect();
        keys.sort();
        let mut gpus = Vec::new();
        for key in keys {
            let Ok(sub) = class.open_subkey(&key) else {
                continue;
            };
            let get = |name: &str| {
                sub.get_value::<String, _>(name)
                    .map(|s| s.trim().trim_end_matches(char::from(0)).trim().to_string())
                    .unwrap_or_default()
            };
            let name = get("DriverDesc");
            if name.is_empty() {
                continue;
            }
            gpus.push(GpuInfo {
                name,
                vendor: get("ProviderName"),
                driver_version: get("DriverVersion"),
            });
        }
        gpus
    }

    fn collect_disks() -> Vec<DiskInfo> {
        let mut disks = Vec::new();
        for drive in crate::files::list_drives_detailed() {
            let root = drive.root.to_string_lossy().to_string();
            let filesystem = volume_filesystem(&root);
            let (model, bus) = storage_descriptor(drive.letter);
            let kind = match drive.kind {
                crate::files::DriveKind::Local => "local",
                crate::files::DriveKind::Removable => "removable",
                crate::files::DriveKind::Network => "network",
                crate::files::DriveKind::Optical => "optical",
                crate::files::DriveKind::Other => "other",
            };
            disks.push(DiskInfo {
                root,
                label: drive.label,
                kind: kind.to_string(),
                filesystem,
                total_bytes: drive.total,
                free_bytes: drive.free,
                model,
                bus,
            });
        }
        disks
    }

    fn volume_filesystem(root: &str) -> String {
        let wide: Vec<u16> = root.encode_utf16().chain(std::iter::once(0)).collect();
        let mut fs_name = [0u16; 261];
        let ok = unsafe {
            GetVolumeInformationW(
                wide.as_ptr(),
                ptr::null_mut(),
                0,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
                fs_name.as_mut_ptr(),
                fs_name.len() as u32,
            )
        };
        if ok == 0 {
            return String::new();
        }
        let end = fs_name
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(fs_name.len());
        String::from_utf16_lossy(&fs_name[..end]).trim().to_string()
    }

    #[repr(C)]
    struct StoragePropertyQuery {
        property_id: u32,
        query_type: u32,
        additional: [u8; 4],
    }

    fn storage_descriptor(letter: char) -> (String, String) {
        let path: Vec<u16> = format!("\\\\.\\{letter}:")
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let handle = unsafe {
            CreateFileW(
                path.as_ptr(),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                ptr::null(),
                OPEN_EXISTING,
                0,
                ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return (String::new(), String::new());
        }
        let query = StoragePropertyQuery {
            property_id: STORAGE_DEVICE_PROPERTY,
            query_type: PROPERTY_STANDARD_QUERY,
            additional: [0; 4],
        };
        let mut buf = vec![0u8; 1024];
        let mut returned = 0u32;
        let ok = unsafe {
            DeviceIoControl(
                handle,
                IOCTL_STORAGE_QUERY_PROPERTY,
                &query as *const StoragePropertyQuery as *const core::ffi::c_void,
                size_of::<StoragePropertyQuery>() as u32,
                buf.as_mut_ptr() as *mut core::ffi::c_void,
                buf.len() as u32,
                &mut returned,
                ptr::null_mut(),
            )
        };
        unsafe { windows_sys::Win32::Foundation::CloseHandle(handle) };
        if ok == 0 || returned == 0 {
            return (String::new(), String::new());
        }
        let (model, bus, _) = parse_storage_descriptor(&buf[..(returned as usize).min(buf.len())]);
        (model, bus)
    }

    unsafe fn pwstr_string(p: *const u16) -> String {
        if p.is_null() {
            return String::new();
        }
        let mut len = 0usize;
        while len < 512 && unsafe { *p.add(len) } != 0 {
            len += 1;
        }
        String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(p, len) })
            .trim()
            .to_string()
    }

    fn collect_networks() -> Vec<NetworkInfo> {
        let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
        let mut size = 16 * 1024u32;
        let mut out = Vec::new();
        for _ in 0..3 {
            let mut buf: Vec<u64> = vec![0; (size as usize).div_ceil(8)];
            let rc = unsafe {
                GetAdaptersAddresses(
                    AF_UNSPEC as u32,
                    flags,
                    ptr::null(),
                    buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH,
                    &mut size,
                )
            };
            if rc == ERROR_BUFFER_OVERFLOW {
                continue;
            }
            if rc != 0 {
                break;
            }
            let mut p = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
            while !p.is_null() {
                let adapter = unsafe { &*p };
                p = adapter.Next;
                if adapter.IfType == IF_TYPE_SOFTWARE_LOOPBACK {
                    continue;
                }
                let name = unsafe { pwstr_string(adapter.FriendlyName) };
                let description = unsafe { pwstr_string(adapter.Description) };
                if name.is_empty() && description.is_empty() {
                    continue;
                }
                let mac_len = (adapter.PhysicalAddressLength as usize).min(8);
                let mac = if mac_len > 0 {
                    mac_string(&adapter.PhysicalAddress[..mac_len])
                } else {
                    String::new()
                };
                let mut ipv4 = Vec::new();
                let mut ipv6 = Vec::new();
                let mut unicast = adapter.FirstUnicastAddress;
                while !unicast.is_null() {
                    let ua = unsafe { &*unicast };
                    unicast = ua.Next;
                    let sa = ua.Address.lpSockaddr;
                    if sa.is_null() || ua.Address.iSockaddrLength < 2 {
                        continue;
                    }
                    let family = unsafe { (*sa).sa_family };
                    if family == AF_INET
                        && ua.Address.iSockaddrLength >= size_of::<SOCKADDR_IN>() as i32
                    {
                        let sin = unsafe { &*(sa as *const SOCKADDR_IN) };
                        let addr =
                            Ipv4Addr::from(unsafe { sin.sin_addr.S_un.S_addr }.to_ne_bytes());
                        if !addr.is_loopback() {
                            let text = addr.to_string();
                            if !ipv4.contains(&text) {
                                ipv4.push(text);
                            }
                        }
                    } else if family == AF_INET6
                        && ua.Address.iSockaddrLength >= size_of::<SOCKADDR_IN6>() as i32
                    {
                        let sin6 = unsafe { &*(sa as *const SOCKADDR_IN6) };
                        let bytes = unsafe { sin6.sin6_addr.u.Byte };
                        let addr = Ipv6Addr::from(bytes);
                        let link_local = (addr.segments()[0] & 0xffc0) == 0xfe80;
                        if !addr.is_loopback() && !link_local {
                            let text = addr.to_string();
                            if !ipv6.contains(&text) {
                                ipv6.push(text);
                            }
                        }
                    }
                }
                out.push(NetworkInfo {
                    name,
                    description,
                    mac,
                    ipv4,
                    ipv6,
                    link_speed_bps: adapter.TransmitLinkSpeed,
                    up: adapter.OperStatus == IfOperStatusUp,
                });
            }
            break;
        }
        out.sort_by(|a, b| b.up.cmp(&a.up).then_with(|| a.name.cmp(&b.name)));
        out
    }

    fn collect_displays() -> Vec<DisplayInfo> {
        crate::desktop::win::monitors()
            .into_iter()
            .map(|m| DisplayInfo {
                id: m.id,
                primary: m.primary,
                width: m.bounds.w.round() as i32,
                height: m.bounds.h.round() as i32,
                work_width: m.work.w.round() as i32,
                work_height: m.work.h.round() as i32,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uptime_and_labels() {
        assert_eq!(uptime_parts(0), (0, 0, 0));
        assert_eq!(uptime_parts(90_061_000), (1, 1, 1));
        assert_eq!(cpu_arch_label(9), "x64");
        assert_eq!(cpu_arch_label(12), "ARM64");
        assert_eq!(cpu_arch_label(0), "x86");
        assert_eq!(bus_type_label(0x11), "NVMe");
        assert_eq!(bus_type_label(0x0B), "SATA");
        assert_eq!(bus_type_label(0x07), "USB");
        assert_eq!(bus_type_label(0xFF), "");
        assert_eq!(
            mac_string(&[0, 0x11, 0x22, 0xAB, 0xCD, 0xEF]),
            "00:11:22:AB:CD:EF"
        );
        assert_eq!(
            windows_product_name("Windows 10 Pro", 19_045),
            "Windows 10 Pro"
        );
        assert_eq!(
            windows_product_name("Windows 10 Pro", 22_631),
            "Windows 11 Pro"
        );
        assert_eq!(format_link_speed(1_000_000_000), "1.0 Gbps");
        assert_eq!(format_link_speed(100_000_000), "100 Mbps");
        assert_eq!(format_link_speed(0), "");
    }

    #[test]
    fn parses_storage_descriptor_model_and_bus() {
        let mut buf = vec![0u8; 64];
        buf[0..4].copy_from_slice(&2u32.to_le_bytes());
        buf[12..16].copy_from_slice(&36u32.to_le_bytes());
        buf[16..20].copy_from_slice(&44u32.to_le_bytes());
        buf[28..32].copy_from_slice(&0x0Bu32.to_le_bytes());
        buf[36..44].copy_from_slice(b"Samsung\0");
        buf[44..52].copy_from_slice(b"SSD 980\0");
        let (model, bus, raw) = parse_storage_descriptor(&buf);
        assert_eq!(model, "Samsung SSD 980");
        assert_eq!(bus, "SATA");
        assert_eq!(raw, 0x0B);

        // 产品名已包含厂商时不重复拼接
        let mut buf2 = vec![0u8; 64];
        buf2[12..16].copy_from_slice(&40u32.to_le_bytes());
        buf2[16..20].copy_from_slice(&48u32.to_le_bytes());
        buf2[28..32].copy_from_slice(&0x11u32.to_le_bytes());
        buf2[40..45].copy_from_slice(b"NVMe\0");
        buf2[48..58].copy_from_slice(b"NVMe Disk\0");
        let (model2, bus2, _) = parse_storage_descriptor(&buf2);
        assert_eq!(bus2, "NVMe");
        assert_eq!(model2, "NVMe Disk");
    }

    #[test]
    fn parses_smbios_memory_modules() {
        let mut table = Vec::new();
        let mut f = vec![0u8; 0x22];
        f[0] = 17;
        f[1] = 0x22;
        f[0x0C..0x0E].copy_from_slice(&16384u16.to_le_bytes());
        f[0x10] = 1;
        f[0x11] = 2;
        f[0x12] = 0x22;
        f[0x15..0x17].copy_from_slice(&5600u16.to_le_bytes());
        f[0x17] = 3;
        f[0x1A] = 4;
        f[0x20..0x22].copy_from_slice(&5200u16.to_le_bytes());
        table.extend_from_slice(&f);
        for text in ["DIMM_A1", "ChannelA", "Samsung", "M378A2K43EB1-CWE"] {
            table.extend_from_slice(text.as_bytes());
            table.push(0);
        }
        table.push(0);
        table.extend_from_slice(&[127, 4, 0, 0, 0, 0]);
        let mut raw = vec![0u8; 8];
        raw[1] = 3;
        raw[2] = 2;
        raw[4..8].copy_from_slice(&(table.len() as u32).to_le_bytes());
        raw.extend_from_slice(&table);
        let modules = parse_smbios_memory(&raw);
        assert_eq!(modules.len(), 1);
        let m = &modules[0];
        assert_eq!(m.slot, "DIMM_A1");
        assert_eq!(m.size_bytes, 16u64 * 1024 * 1024 * 1024);
        assert_eq!(m.memory_type, "DDR5");
        assert_eq!(m.speed_mts, 5200);
        assert_eq!(m.manufacturer, "Samsung");
        assert_eq!(m.part_number, "M378A2K43EB1-CWE");
        assert_eq!(memory_type_label(0x1A), "DDR4");
        assert_eq!(clean_smbios_text("  To Be Filled By O.E.M. "), "");
        assert_eq!(clean_smbios_text("  Default   String "), "Default String");
    }

    #[cfg(windows)]
    #[test]
    fn collect_returns_basic_system_fields() {
        let report = collect();
        assert!(!report.system.os_name.is_empty());
        assert!(!report.system.os_build.is_empty());
        assert!(report.cpu.logical_cores >= 1);
        assert!(report.cpu.physical_cores >= 1);
        assert!(report.memory.total_bytes > 0);
        assert!(report.memory.used_bytes <= report.memory.total_bytes);
        assert!(!report.system.hostname.is_empty());
    }
}
