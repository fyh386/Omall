use super::{
    READ_SESSION_ALL, ToolConfig, all_tools, available_tools, can_auto_allow,
    check_write_path_with, execute_slow_tool, find_tool, is_slow_tool, validate_args,
};
use serde_json::json;
use std::collections::HashSet;
use std::path::PathBuf;

#[test]
fn destructive_tools_hidden_until_manual_config_enabled() {
    let cfg = ToolConfig::default();
    let names: Vec<&str> = available_tools(&cfg).iter().map(|t| t.name).collect();
    assert!(!names.contains(&"files.delete_permanent"));
    assert!(!names.contains(&"clean.run"));
    assert!(!names.contains(&"notes.delete"));
    assert!(names.contains(&"files.list"));
    let enabled = ToolConfig {
        allow_destructive: true,
        ..Default::default()
    };
    let names: Vec<&str> = available_tools(&enabled).iter().map(|t| t.name).collect();
    assert!(names.contains(&"files.delete_permanent"));
    assert!(names.contains(&"clean.run"));
}

#[test]
fn destructive_tools_never_auto_allowed() {
    let enabled = ToolConfig {
        allow_destructive: true,
        auto_allow_readonly: true,
        ..Default::default()
    };
    let def = find_tool("clean.run").unwrap();
    let mut always = HashSet::new();
    always.insert("clean.run".to_string());
    let mut session = HashSet::new();
    session.insert("clean.run".to_string());
    assert!(!can_auto_allow(&def, &enabled, &always, &session));
    let read = find_tool("files.list").unwrap();
    assert!(can_auto_allow(&read, &enabled, &always, &session));
    let write = find_tool("files.mkdir").unwrap();
    assert!(!can_auto_allow(&write, &enabled, &always, &session));
}

#[test]
fn tool_names_are_unique_and_have_known_prefixes() {
    let tools = all_tools();
    let mut names = HashSet::new();
    let prefixes = [
        "app",
        "files",
        "image",
        "text",
        "markdown",
        "office",
        "archive",
        "media",
        "download",
        "notes",
        "clipboard",
        "desktop",
        "browser",
        "miniapp",
        "clean",
        "system",
        "settings",
    ];
    for t in &tools {
        assert!(names.insert(t.name), "重复工具名：{}", t.name);
        let prefix = t.name.split('.').next().unwrap_or("");
        assert!(prefixes.contains(&prefix), "未知工具前缀：{}", t.name);
    }
    assert!(tools.len() >= 70);
}

#[test]
fn schema_validation_rejects_unknown_and_bad_types() {
    let def = find_tool("files.list").unwrap();
    assert!(validate_args(&def.schema, &json!({"path": "C:/"})).is_ok());
    assert!(validate_args(&def.schema, &json!({})).is_err());
    assert!(validate_args(&def.schema, &json!({"path": 1})).is_err());
    assert!(validate_args(&def.schema, &json!({"path": "C:/", "x": 1})).is_err());
}

#[test]
fn write_and_external_tools_cannot_be_remembered() {
    let cfg = ToolConfig {
        auto_allow_readonly: true,
        allow_destructive: true,
        ..Default::default()
    };
    for name in [
        "files.delete",
        "files.write",
        "text.write",
        "download.add_url",
    ] {
        let Some(def) = find_tool(name) else { continue };
        let mut always = HashSet::new();
        always.insert(def.name.to_string());
        let mut session = HashSet::new();
        session.insert(def.name.to_string());
        assert!(
            !can_auto_allow(&def, &cfg, &always, &session),
            "{name} 不应可记忆放行"
        );
    }
}

#[test]
fn write_path_guard_confines_to_allowed_roots() {
    let tmp = std::env::temp_dir().join(format!("omall_ai_guard_{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    let cfg = ToolConfig {
        write_roots: vec![tmp.to_string_lossy().to_string()],
        ..Default::default()
    };
    assert!(check_write_path_with(&cfg, &tmp.join("a.txt")).is_ok());
    assert!(check_write_path_with(&cfg, &tmp).is_err());
    assert!(check_write_path_with(&cfg, &tmp.join("sub").join("..").join("b.txt")).is_ok());
    assert!(check_write_path_with(&cfg, &tmp.join("..").join("escape.txt")).is_err());
    assert!(check_write_path_with(&cfg, &PathBuf::from(r"C:\")).is_err());
    assert!(check_write_path_with(&cfg, &PathBuf::from(r"C:\Windows\System32\x.dll")).is_err());
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn read_auto_allow_covers_all_read_tools_but_not_write_or_destructive() {
    let cfg = ToolConfig::default();
    let empty = HashSet::new();
    let search = find_tool("files.search").unwrap();
    let mkdir = find_tool("files.mkdir").unwrap();
    let del = find_tool("files.delete_permanent").unwrap();

    // 会话内「允许所有只读」：只读放行，写入/破坏性仍不放行
    let mut session = HashSet::new();
    session.insert(READ_SESSION_ALL.to_string());
    assert!(can_auto_allow(&search, &cfg, &empty, &session));
    assert!(!can_auto_allow(&mkdir, &cfg, &empty, &session));
    assert!(!can_auto_allow(&del, &cfg, &empty, &session));

    // 配置持久化「只读自动允许」同理
    let cfg_read = ToolConfig {
        auto_allow_readonly: true,
        ..Default::default()
    };
    assert!(can_auto_allow(&search, &cfg_read, &empty, &empty));
    assert!(!can_auto_allow(&mkdir, &cfg_read, &empty, &empty));
    assert!(!can_auto_allow(&del, &cfg_read, &empty, &empty));

    // 始终允许单条只读工具仍然生效
    let mut always = HashSet::new();
    always.insert("files.search".to_string());
    assert!(can_auto_allow(&search, &cfg, &always, &empty));
    assert!(!can_auto_allow(&mkdir, &cfg, &always, &empty));
}

#[test]
fn slow_read_tools_are_offloaded_off_the_ui_thread() {
    // 只有已知可能长时间阻塞的纯读工具走后台线程；其它工具仍同步分发
    assert!(is_slow_tool("files.search"));
    assert!(is_slow_tool("files.list"));
    assert!(!is_slow_tool("files.stat"));
    assert!(!is_slow_tool("clean.items"));
    assert!(!is_slow_tool("files.mkdir"));

    let dir = std::env::temp_dir().join(format!("omall_slow_tool_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a.txt"), b"hello").unwrap();
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let listed = execute_slow_tool(
        "files.list",
        &json!({"path": dir.to_string_lossy()}),
        &cancel,
    )
    .unwrap();
    assert!(
        listed["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["name"] == "a.txt")
    );
    let err = execute_slow_tool("clean.items", &json!({}), &cancel).unwrap_err();
    assert!(err.contains("不是后台执行工具"), "{err}");
    let _ = std::fs::remove_dir_all(&dir);
}
