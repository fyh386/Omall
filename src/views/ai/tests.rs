use super::near_scroll_bottom;

#[test]
fn near_scroll_bottom_uses_negative_gpui_offset() {
    assert!(near_scroll_bottom(0.0, 0.0));
    assert!(near_scroll_bottom(900.0, -900.0));
    assert!(near_scroll_bottom(900.0, -860.0));
    assert!(!near_scroll_bottom(900.0, -700.0));
}

use super::{linkify_local_paths, should_report_worker_exit};

#[test]
fn terminal_event_with_disconnected_channel_is_not_worker_exit() {
    assert!(!should_report_worker_exit(true, true));
    assert!(!should_report_worker_exit(false, true));
    assert!(!should_report_worker_exit(false, false));
    assert!(should_report_worker_exit(true, false));
}
#[test]
fn linkifies_existing_local_paths() {
    let dir = std::env::temp_dir().join("omall_ai_linkify_test");
    let _ = std::fs::create_dir_all(&dir);
    let file = dir.join("sample file.txt");
    let _ = std::fs::write(&file, "x");
    let path_text = file.to_string_lossy().to_string();
    let src = format!("请看文件 {path_text} 谢谢");
    let out = linkify_local_paths(&src);
    assert!(
        out.contains("file://"),
        "linkified output missing file url: {out}"
    );
    assert!(out.contains("sample"));
    let cached = linkify_local_paths(&src);
    assert_eq!(out, cached);
    let _ = std::fs::remove_dir_all(&dir);
}
