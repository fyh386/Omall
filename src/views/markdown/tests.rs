use super::{
    MdPiece, SPLIT_MAX_RATIO, SPLIT_MIN_RATIO, collect_md_image_srcs, decode_base64,
    each_block_text, parse_markdown, split_md_images, split_ratio_for_drag,
};

#[test]
fn parses_markdown_image_into_pieces() {
    let parsed = parse_markdown(
        "# 标题\n\n前文 ![示意图](img/demo.png) 后文\n\n![独占](<C:/pic/a b.png>)\n",
    );
    let mut texts = Vec::new();
    for block in &parsed.blocks {
        each_block_text(block, &mut |t| texts.push(t.to_string()));
    }
    assert!(
        texts
            .iter()
            .any(|t| t.contains("示意图") && t.contains("img/demo.png"))
    );
    let mut pieces = Vec::new();
    for text in &texts {
        for piece in split_md_images(text) {
            if let MdPiece::Image { alt, src } = piece {
                pieces.push((alt, src));
            }
        }
    }
    assert!(pieces.contains(&("示意图".to_string(), "img/demo.png".to_string())));
    assert!(pieces.contains(&("独占".to_string(), "C:/pic/a b.png".to_string())));
}

#[test]
fn decodes_base64_data_url_payloads() {
    assert_eq!(decode_base64("aGVsbG8="), Some(b"hello".to_vec()));
    assert_eq!(decode_base64("5Lit5paH"), Some("中文".as_bytes().to_vec()));
    assert!(decode_base64("@@@").is_none());
}

#[test]
fn parses_html_images_and_text_in_project_readme() {
    let parsed = parse_markdown(include_str!("../../../README.md"));
    let srcs = collect_md_image_srcs(&parsed);
    assert!(
        srcs.iter().any(|s| {
            s == "assets/screenshots/hero-flow.gif" || s == "assets/screenshots/hero.webp"
        }),
        "README HTML img 未解析：{srcs:?}"
    );
    assert!(srcs.iter().any(|s| s == "assets/omall-icon-256.png"));
    assert!(
        srcs.iter()
            .any(|s| s.starts_with("https://img.shields.io/"))
    );
    assert!(srcs.iter().any(|s| s == "assets/screenshots/office.webp"));

    let mut texts = Vec::new();
    for block in &parsed.blocks {
        each_block_text(block, &mut |t| texts.push(t.to_string()));
    }
    let all = texts.join("\n");
    assert!(all.contains("作者：@fangyihang"));
    assert!(all.contains("全程使用 deepseek-flash 制作"));
    assert!(all.contains("文件管理") && all.contains("图像查看"));
}

#[test]
fn decodes_readme_local_image_files() {
    assert!(
        crate::views::decode_image_png(include_bytes!("../../../assets/omall-icon-256.png"), 96)
            .is_some()
    );
    assert!(
        crate::views::decode_image_png(
            include_bytes!("../../../assets/screenshots/hero.webp"),
            128
        )
        .is_some()
    );
}
#[test]
fn split_ratio_drag_is_clamped() {
    assert!((split_ratio_for_drag(0.5, 100.0, 1000.0) - 0.6).abs() < 0.0001);
    assert_eq!(split_ratio_for_drag(0.5, -1000.0, 1000.0), SPLIT_MIN_RATIO);
    assert_eq!(split_ratio_for_drag(0.5, 1000.0, 1000.0), SPLIT_MAX_RATIO);
}
