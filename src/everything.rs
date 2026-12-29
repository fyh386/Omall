//! Everything SDK 检索：本地存在 Everything64.dll（32 位进程为 Everything32.dll）时，
//! 动态加载并优先使用 Everything 索引；DLL 缺失、Everything 未运行或查询失败时由搜索层回退原实现。

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use libloading::Library;
use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

const DLL_NAME_64: &str = "Everything64.dll";
const DLL_NAME_32: &str = "Everything32.dll";
const DLL_ENV: &str = "OMALL_EVERYTHING_DLL";
/// LoadLibraryExW：仅从目标 DLL 所在目录（及其依赖）与 System32 搜索，
/// 避免当前目录 / PATH 中的同名 DLL 劫持依赖。
const LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR: u32 = 0x0000_0100;
const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;

const REQUEST_FILE_NAME: u32 = 0x0000_0001;
const REQUEST_PATH: u32 = 0x0000_0002;
const REQUEST_SIZE: u32 = 0x0000_0010;
const REQUEST_DATE_MODIFIED: u32 = 0x0000_0020;
const REQUEST_ATTRIBUTES: u32 = 0x0000_0040;
const REQUEST_FLAGS: u32 =
    REQUEST_FILE_NAME | REQUEST_PATH | REQUEST_SIZE | REQUEST_DATE_MODIFIED | REQUEST_ATTRIBUTES;

const APP_PATHS_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\App Paths\Everything.exe";
const APP_PATHS_WOW_KEY: &str =
    r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\App Paths\Everything.exe";
const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Everything";
const UNINSTALL_WOW_KEY: &str =
    r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall\Everything";

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FileTime {
    low: u32,
    high: u32,
}

pub struct RawHit {
    pub path: PathBuf,
    pub is_dir: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
    pub attributes: u32,
}

type FnSetSearch = unsafe extern "system" fn(*const u16);
type FnQuery = unsafe extern "system" fn(i32) -> i32;
type FnGetNumResults = unsafe extern "system" fn() -> u32;
type FnGetResultFileName = unsafe extern "system" fn(u32) -> *const u16;
type FnGetResultPath = unsafe extern "system" fn(u32) -> *const u16;
type FnIsFolderResult = unsafe extern "system" fn(u32) -> i32;
type FnGetResultSize = unsafe extern "system" fn(u32, *mut u64) -> i32;
type FnGetResultDateModified = unsafe extern "system" fn(u32, *mut FileTime) -> i32;
type FnGetResultAttributes = unsafe extern "system" fn(u32) -> u32;
type FnSetMax = unsafe extern "system" fn(u32);
type FnSetRequestFlags = unsafe extern "system" fn(u32);
type FnSetBool = unsafe extern "system" fn(i32);
type FnReset = unsafe extern "system" fn();

struct EverythingApi {
    _lib: Library,
    set_search: FnSetSearch,
    query: FnQuery,
    get_num_results: FnGetNumResults,
    get_result_file_name: FnGetResultFileName,
    get_result_path: FnGetResultPath,
    is_folder_result: FnIsFolderResult,
    get_result_size: FnGetResultSize,
    get_result_date_modified: FnGetResultDateModified,
    get_result_attributes: FnGetResultAttributes,
    set_max: FnSetMax,
    set_request_flags: FnSetRequestFlags,
    set_match_case: Option<FnSetBool>,
    set_match_whole_word: Option<FnSetBool>,
    set_match_path: Option<FnSetBool>,
    set_regex: Option<FnSetBool>,
    reset: FnReset,
}

fn optional_symbol<T: Copy>(lib: &Library, name: &[u8]) -> Option<T> {
    unsafe { lib.get::<T>(name).ok().map(|symbol| *symbol) }
}

impl EverythingApi {
    fn load() -> Option<Self> {
        let path = dll_path()?;
        let lib: Library = unsafe {
            libloading::os::windows::Library::load_with_flags(
                &path,
                LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
            )
        }
        .ok()?
        .into();
        let set_search: FnSetSearch = unsafe { *lib.get(b"Everything_SetSearchW\0").ok()? };
        let query: FnQuery = unsafe { *lib.get(b"Everything_QueryW\0").ok()? };
        let get_num_results: FnGetNumResults =
            unsafe { *lib.get(b"Everything_GetNumResults\0").ok()? };
        let get_result_file_name: FnGetResultFileName =
            unsafe { *lib.get(b"Everything_GetResultFileNameW\0").ok()? };
        let get_result_path: FnGetResultPath =
            unsafe { *lib.get(b"Everything_GetResultPathW\0").ok()? };
        let is_folder_result: FnIsFolderResult =
            unsafe { *lib.get(b"Everything_IsFolderResult\0").ok()? };
        let get_result_size: FnGetResultSize =
            unsafe { *lib.get(b"Everything_GetResultSize\0").ok()? };
        let get_result_date_modified: FnGetResultDateModified =
            unsafe { *lib.get(b"Everything_GetResultDateModified\0").ok()? };
        let get_result_attributes: FnGetResultAttributes =
            unsafe { *lib.get(b"Everything_GetResultAttributes\0").ok()? };
        let set_max: FnSetMax = unsafe { *lib.get(b"Everything_SetMax\0").ok()? };
        let set_request_flags: FnSetRequestFlags =
            unsafe { *lib.get(b"Everything_SetRequestFlags\0").ok()? };
        let set_match_case = optional_symbol::<FnSetBool>(&lib, b"Everything_SetMatchCase\0");
        let set_match_whole_word =
            optional_symbol::<FnSetBool>(&lib, b"Everything_SetMatchWholeWord\0");
        let set_match_path = optional_symbol::<FnSetBool>(&lib, b"Everything_SetMatchPath\0");
        let set_regex = optional_symbol::<FnSetBool>(&lib, b"Everything_SetRegex\0");
        let reset: FnReset = unsafe { *lib.get(b"Everything_Reset\0").ok()? };
        Some(Self {
            _lib: lib,
            set_search,
            query,
            get_num_results,
            get_result_file_name,
            get_result_path,
            is_folder_result,
            get_result_size,
            get_result_date_modified,
            get_result_attributes,
            set_max,
            set_request_flags,
            set_match_case,
            set_match_whole_word,
            set_match_path,
            set_regex,
            reset,
        })
    }

    fn run(&self, query: &str, max: usize, cancel: &AtomicBool) -> Option<Vec<RawHit>> {
        let wide: Vec<u16> = query.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            (self.reset)();
            if let Some(set) = self.set_match_case {
                set(0);
            }
            if let Some(set) = self.set_match_whole_word {
                set(0);
            }
            if let Some(set) = self.set_match_path {
                set(0);
            }
            if let Some(set) = self.set_regex {
                set(0);
            }
            (self.set_max)(max.min(u32::MAX as usize) as u32);
            (self.set_request_flags)(REQUEST_FLAGS);
            (self.set_search)(wide.as_ptr());
            if (self.query)(1) == 0 {
                (self.reset)();
                return None;
            }
            let count = (self.get_num_results)() as usize;
            let mut out = Vec::with_capacity(count.min(max));
            for i in 0..count {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                let name = wide_string((self.get_result_file_name)(i as u32));
                let parent = wide_string((self.get_result_path)(i as u32));
                if name.is_empty() {
                    continue;
                }
                let mut path = PathBuf::from(parent);
                path.push(name);
                let mut size = 0u64;
                if (self.get_result_size)(i as u32, &mut size) == 0 {
                    size = 0;
                }
                let mut ft = FileTime::default();
                let modified = if (self.get_result_date_modified)(i as u32, &mut ft) != 0 {
                    system_time_from_filetime(ft)
                } else {
                    None
                };
                out.push(RawHit {
                    path,
                    is_dir: (self.is_folder_result)(i as u32) != 0,
                    size,
                    modified,
                    attributes: (self.get_result_attributes)(i as u32),
                });
                if out.len() >= max {
                    break;
                }
            }
            (self.reset)();
            Some(out)
        }
    }
}

fn dll_name() -> &'static str {
    if cfg!(target_pointer_width = "64") {
        DLL_NAME_64
    } else {
        DLL_NAME_32
    }
}

fn dll_path() -> Option<PathBuf> {
    static FOUND: OnceLock<Option<PathBuf>> = OnceLock::new();
    FOUND.get_or_init(find_dll).clone()
}

fn absolute_candidate(path: PathBuf) -> Option<PathBuf> {
    if path.is_absolute() {
        Some(path)
    } else {
        std::env::current_dir().ok().map(|dir| dir.join(path))
    }
}

fn find_dll() -> Option<PathBuf> {
    let dll = dll_name();
    let mut candidates: Vec<PathBuf> = Vec::new();

    if let Some(raw) = std::env::var_os(DLL_ENV) {
        let path = PathBuf::from(raw);
        if path.is_file() {
            return absolute_candidate(path);
        }
        if path.is_dir() {
            candidates.push(path.join(dll));
        }
    }

    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.push(dir.join(dll));
        candidates.push(dir.join("Everything").join(dll));
    }

    for var in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
        if let Some(base) = std::env::var_os(var) {
            let base = PathBuf::from(base);
            candidates.push(base.join("Everything").join(dll));
            candidates.push(base.join("Programs").join("Everything").join(dll));
        }
    }

    for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        for key in [APP_PATHS_KEY, APP_PATHS_WOW_KEY] {
            if let Ok(k) = RegKey::predef(root).open_subkey(key)
                && let Ok(exe) = k.get_value::<String, _>("")
            {
                let exe = PathBuf::from(exe.trim().trim_matches('"'));
                if let Some(dir) = exe.parent() {
                    candidates.push(dir.join(dll));
                }
            }
        }
        for key in [UNINSTALL_KEY, UNINSTALL_WOW_KEY] {
            if let Ok(k) = RegKey::predef(root).open_subkey(key) {
                if let Ok(dir) = k.get_value::<String, _>("InstallLocation")
                    && !dir.trim().is_empty()
                {
                    candidates.push(PathBuf::from(dir.trim()).join(dll));
                }
                if let Ok(icon) = k.get_value::<String, _>("DisplayIcon") {
                    let icon = PathBuf::from(icon.trim().trim_matches('"'));
                    if let Some(dir) = icon.parent() {
                        candidates.push(dir.join(dll));
                    }
                }
            }
        }
    }

    candidates
        .into_iter()
        .filter(|path| path.is_file())
        .find_map(absolute_candidate)
}

const MAX_WIDE_LEN: usize = 32 * 1024;

fn wide_string(ptr: *const u16) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    unsafe {
        while len < MAX_WIDE_LEN && *ptr.add(len) != 0 {
            len += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len))
    }
}

fn system_time_from_filetime(ft: FileTime) -> Option<SystemTime> {
    let ticks = ((ft.high as u64) << 32) | ft.low as u64;
    if ticks == 0 {
        return None;
    }
    let secs = ticks / 10_000_000;
    if secs < 11_644_473_600 {
        return None;
    }
    UNIX_EPOCH.checked_add(Duration::from_secs(secs - 11_644_473_600))
}

/// 查询 Everything；`None` 表示 DLL 不可用或查询失败，调用方应回退原有搜索。
pub fn search(query: &str, max: usize, cancel: &AtomicBool) -> Option<Vec<RawHit>> {
    static API: OnceLock<Mutex<EverythingApi>> = OnceLock::new();
    if API.get().is_none() {
        let loaded = EverythingApi::load()?;
        let _ = API.set(Mutex::new(loaded));
    }
    let api = API.get()?;
    let api = api.lock().unwrap_or_else(|err| err.into_inner());
    api.run(query, max, cancel)
}
