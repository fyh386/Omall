use super::{all_tools, available_tools, can_auto_allow, find_tool, validate_args, ToolConfig};
use serde_json::json;
use std::collections::HashSet;

    #[test]
    fn destructive_tools_hidden_until_manual_config_enabled() {
        let cfg = ToolConfig::default();
        let tools = available_tools(&cfg);
        let names: Vec<&str> = tools.iter().map(|t| t.name.as_ref()).collect();
        assert!(!names.contains(&"files.delete_permanent"));
        assert!(!names.contains(&"clean.run"));
        assert!(!names.contains(&"notes.delete"));
        assert!(names.contains(&"files.list"));
        let enabled = ToolConfig {
            allow_destructive: true,
            ..Default::default()
        };
        let tools = available_tools(&enabled);
        let names: Vec<&str> = tools.iter().map(|t| t.name.as_ref()).collect();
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
            "app", "files", "image", "text", "markdown", "office", "archive", "media",
            "download", "notes", "clipboard", "desktop", "browser", "miniapp", "clean", "system",
            "settings",
        ];
        for t in &tools {
            assert!(names.insert(t.name.as_ref()), "重复工具名：{}", t.name);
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
