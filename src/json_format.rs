//! JSON 格式化：保留原始键顺序与字符串转义，仅重排空白为 2 空格缩进。

/// 校验并格式化 JSON 文本。保留对象键顺序、数字/字符串原貌与末尾换行习惯。
pub fn format_json_text(input: &str) -> Result<String, String> {
    serde_json::from_str::<serde::de::IgnoredAny>(input)
        .map_err(|e| format!("JSON 语法错误：{e}"))?;
    let mut out = String::with_capacity(input.len().saturating_add(input.len() / 2));
    let mut stack: Vec<(char, bool)> = Vec::new();
    let mut in_string = false;
    let mut escaped = false;
    for ch in input.chars() {
        if in_string {
            out.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => {
                if let Some(frame) = stack.last_mut() {
                    frame.1 = true;
                }
                in_string = true;
                out.push(ch);
            }
            '{' | '[' => {
                if let Some(frame) = stack.last_mut() {
                    frame.1 = true;
                }
                let close = if ch == '{' { '}' } else { ']' };
                stack.push((close, false));
                out.push(ch);
            }
            '}' | ']' => {
                let Some((_close, has_items)) = stack.pop() else {
                    out.push(ch);
                    continue;
                };
                if has_items {
                    out.push('\n');
                    push_indent(&mut out, stack.len());
                }
                out.push(ch);
            }
            ',' => {
                out.push(',');
                out.push('\n');
                push_indent(&mut out, stack.len());
            }
            ':' => {
                out.push(':');
                out.push(' ');
            }
            c if c.is_whitespace() => {}
            c => {
                if let Some(frame) = stack.last_mut() {
                    frame.1 = true;
                }
                out.push(c);
            }
        }
    }
    if input.ends_with('\n') {
        out.push('\n');
    }
    Ok(out)
}

fn push_indent(out: &mut String, depth: usize) {
    for _ in 0..depth {
        out.push_str("  ");
    }
}

#[cfg(test)]
mod tests {
    use super::format_json_text;

    #[test]
    fn formats_nested_json_preserving_key_order_and_escapes() {
        let raw = r#"{"z":1,"a":[true,false,null,{"k":"a, b: {x}\n\\\"","empty":{},"arr":[]}],"n":-12.50}"#;
        let out = format_json_text(raw).unwrap();
        assert_eq!(
            out,
            "{\n  \"z\": 1,\n  \"a\": [\n    true,\n    false,\n    null,\n    {\n      \"k\": \"a, b: {x}\\n\\\\\\\"\",\n      \"empty\": {},\n      \"arr\": []\n    }\n  ],\n  \"n\": -12.50\n}"
        );
        assert!(out.find("\"z\"").unwrap() < out.find("\"a\"").unwrap());
    }

    #[test]
    fn preserves_trailing_newline_and_formats_empty_values() {
        assert_eq!(format_json_text("{}").unwrap(), "{}");
        assert_eq!(format_json_text("[]").unwrap(), "[]");
        assert_eq!(
            format_json_text("  {\"a\":  1}\n").unwrap(),
            "{\n  \"a\": 1\n}\n"
        );
        assert_eq!(format_json_text(" [ 1 , 2 ] ").unwrap(), "[\n  1,\n  2\n]");
    }

    #[test]
    fn rejects_invalid_json_with_position() {
        let err = format_json_text("{\n  \"a\": 1,\n}").unwrap_err();
        assert!(err.contains("JSON 语法错误"));
        assert!(err.contains("line"));
        assert!(err.contains("column"));
    }
}
