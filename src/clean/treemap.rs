//! 空间图布局（Squarify）：把当前焦点的子节点按占用面积铺满画布。
//! 输出归一化后的平铺矩形（0..1，相对于画布），界面层直接用百分比定位绘制。

use std::collections::HashSet;

use super::scan::{FileClass, ScanSnapshot};
use crate::large_text::format_size;

/// 布局使用的虚拟画布尺寸（只用于尺寸阈值与内边距，最终归一化）。
const UNITS_W: f32 = 1000.0;
const UNITS_H: f32 = 620.0;
/// 单层最多直接展示的节点数，其余合并为「其他 N 项」。
const MAX_ITEMS: usize = 22;

#[derive(Debug, Clone)]
pub struct Tile {
    /// `None` 表示聚合块「其他 N 项」。
    pub node: Option<u32>,
    /// 归一化矩形（0..1）。
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// 是否为带标题的文件夹分组。
    pub group: bool,
    pub kind: FileClass,
    pub name: String,
    pub size_text: String,
    pub show_name: bool,
    pub show_size: bool,
    pub dim: bool,
}

#[derive(Clone, Copy)]
struct Rect {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

#[derive(Clone)]
enum LayoutId {
    Node(u32),
    Aggregate(usize),
}

#[derive(Clone)]
struct LayoutItem {
    id: LayoutId,
    size: u64,
}

fn squarify(items: &[LayoutItem], rect: Rect, out: &mut Vec<(LayoutId, Rect)>) {
    if items.is_empty() || rect.w <= 0.0 || rect.h <= 0.0 {
        return;
    }
    let total: f64 = items.iter().map(|i| i.size as f64).sum();
    if total <= 0.0 {
        return;
    }
    let area = (rect.w as f64) * (rect.h as f64);
    let areas: Vec<f64> = items
        .iter()
        .map(|i| i.size as f64 / total * area)
        .collect();
    let mut x = rect.x;
    let mut y = rect.y;
    let mut w = rect.w;
    let mut h = rect.h;
    let mut i = 0usize;
    while i < items.len() && w > 0.01 && h > 0.01 {
        let short = (w.min(h) as f64).max(0.0001);
        let mut row_area = 0.0f64;
        let mut max_a = 0.0f64;
        let mut min_a = f64::MAX;
        let mut best = f64::INFINITY;
        let mut j = i;
        while j < items.len() {
            let a = areas[j];
            let cand = row_area + a;
            let nmax = max_a.max(a);
            let nmin = if j == i { a } else { min_a.min(a) };
            let ratio = ((short * short * nmax) / (cand * cand))
                .max((cand * cand) / (short * short * nmin));
            if j == i || ratio <= best {
                row_area = cand;
                max_a = nmax;
                min_a = nmin;
                best = ratio;
                j += 1;
            } else {
                break;
            }
        }
        if w >= h {
            let cw = (row_area / h as f64) as f32;
            let mut cy = y;
            for k in i..j {
                let ch = (areas[k] / row_area) as f32 * h;
                out.push((
                    items[k].id.clone(),
                    Rect {
                        x,
                        y: cy,
                        w: cw,
                        h: ch,
                    },
                ));
                cy += ch;
            }
            x += cw;
            w -= cw;
        } else {
            let ch = (row_area / w as f64) as f32;
            let mut cx = x;
            for k in i..j {
                let cw = (areas[k] / row_area) as f32 * w;
                out.push((
                    items[k].id.clone(),
                    Rect {
                        x: cx,
                        y,
                        w: cw,
                        h: ch,
                    },
                ));
                cx += cw;
            }
            y += ch;
            h -= ch;
        }
        i = j;
    }
}

fn mark_lit(snapshot: &ScanSnapshot, q: &str) -> HashSet<u32> {
    let mut lit = HashSet::new();
    for node in &snapshot.nodes {
        if node.kind == FileClass::Free {
            continue;
        }
        if !node.name.to_lowercase().contains(q) {
            continue;
        }
        let mut cur = node.id;
        loop {
            if !lit.insert(cur) {
                break;
            }
            let parent = snapshot.nodes[cur as usize].parent;
            if parent == u32::MAX {
                break;
            }
            cur = parent;
        }
    }
    lit
}

/// 计算当前焦点下的空间图方块。`depth` 为还能展开的分组层数（0 = 全部画成色块）。
pub fn layout(snapshot: &ScanSnapshot, focus: Option<u32>, depth: u8, filter: &str) -> Vec<Tile> {
    let q = filter.trim().to_lowercase();
    let lit = if q.is_empty() {
        None
    } else {
        Some(mark_lit(snapshot, &q))
    };
    let mut tiles = Vec::new();
    let mut items: Vec<LayoutItem> = snapshot
        .children_of(focus)
        .into_iter()
        .filter_map(|id| {
            let node = snapshot.node(id)?;
            if node.size == 0 {
                None
            } else {
                Some(LayoutItem {
                    id: LayoutId::Node(id),
                    size: node.size,
                })
            }
        })
        .collect();
    items.sort_by(|a, b| b.size.cmp(&a.size));
    if items.len() > MAX_ITEMS {
        let rest = items.split_off(MAX_ITEMS - 1);
        let rest_size: u64 = rest.iter().map(|i| i.size).sum();
        items.push(LayoutItem {
            id: LayoutId::Aggregate(rest.len()),
            size: rest_size,
        });
    }
    let mut placed: Vec<(LayoutId, Rect)> = Vec::new();
    squarify(
        &items,
        Rect {
            x: 0.0,
            y: 0.0,
            w: UNITS_W,
            h: UNITS_H,
        },
        &mut placed,
    );
    for (id, rect) in placed {
        emit(snapshot, id, rect, depth, &lit, &mut tiles);
    }
    tiles
}

fn emit(
    snapshot: &ScanSnapshot,
    id: LayoutId,
    rect: Rect,
    depth_left: u8,
    lit: &Option<HashSet<u32>>,
    out: &mut Vec<Tile>,
) {
    if rect.w < 1.0 || rect.h < 1.0 {
        return;
    }
    match id {
        LayoutId::Aggregate(count) => {
            let dim = lit.is_some();
            out.push(tile_from_rect(
                rect,
                Tile {
                    node: None,
                    x: 0.0,
                    y: 0.0,
                    w: 0.0,
                    h: 0.0,
                    group: false,
                    kind: FileClass::Other,
                    name: crate::i18n::tf("其他 {n} 项", &[("n", &count.to_string())]),
                    size_text: String::new(),
                    show_name: rect.w >= 44.0 && rect.h >= 16.0,
                    show_size: false,
                    dim,
                },
            ));
        }
        LayoutId::Node(node_id) => {
            let Some(node) = snapshot.node(node_id) else {
                return;
            };
            let dim = lit
                .as_ref()
                .is_some_and(|set| !set.contains(&node_id));
            let has_children = !node.children.is_empty();
            let can_group = has_children
                && depth_left > 0
                && node.kind != FileClass::Free
                && rect.w >= 78.0
                && rect.h >= 56.0;
            if !can_group {
                out.push(tile_from_rect(
                    rect,
                    Tile {
                        node: Some(node_id),
                        x: 0.0,
                        y: 0.0,
                        w: 0.0,
                        h: 0.0,
                        group: false,
                        kind: node.kind,
                        name: node.name.clone(),
                        size_text: format_size(node.size),
                        show_name: rect.w >= 42.0 && rect.h >= 16.0,
                        show_size: rect.w >= 52.0 && rect.h >= 34.0,
                        dim,
                    },
                ));
                return;
            }
            out.push(tile_from_rect(
                rect,
                Tile {
                    node: Some(node_id),
                    x: 0.0,
                    y: 0.0,
                    w: 0.0,
                    h: 0.0,
                    group: true,
                    kind: node.kind,
                    name: node.name.clone(),
                    size_text: format_size(node.size),
                    show_name: rect.w >= 44.0,
                    show_size: rect.w >= 118.0,
                    dim,
                },
            ));
            let inner = Rect {
                x: rect.x + 3.0,
                y: rect.y + 21.0,
                w: rect.w - 6.0,
                h: rect.h - 24.0,
            };
            let mut children: Vec<LayoutItem> = node
                .children
                .iter()
                .filter_map(|id| {
                    let child = snapshot.node(*id)?;
                    if child.size == 0 {
                        None
                    } else {
                        Some(LayoutItem {
                            id: LayoutId::Node(*id),
                            size: child.size,
                        })
                    }
                })
                .collect();
            children.sort_by(|a, b| b.size.cmp(&a.size));
            if children.len() > MAX_ITEMS {
                let rest = children.split_off(MAX_ITEMS - 1);
                let rest_size: u64 = rest.iter().map(|i| i.size).sum();
                children.push(LayoutItem {
                    id: LayoutId::Aggregate(rest.len()),
                    size: rest_size,
                });
            }
            let mut placed = Vec::new();
            squarify(&children, inner, &mut placed);
            for (child_id, child_rect) in placed {
                emit(snapshot, child_id, child_rect, depth_left - 1, lit, out);
            }
        }
    }
}

fn tile_from_rect(rect: Rect, mut tile: Tile) -> Tile {
    tile.x = rect.x / UNITS_W;
    tile.y = rect.y / UNITS_H;
    tile.w = rect.w / UNITS_W;
    tile.h = rect.h / UNITS_H;
    tile
}

/// 选中节点的最大子项（按大小降序，最多 `limit` 个）。
pub fn top_children(snapshot: &ScanSnapshot, node_id: u32, limit: usize) -> Vec<u32> {
    let Some(node) = snapshot.node(node_id) else {
        return Vec::new();
    };
    let mut ids: Vec<u32> = node.children.clone();
    ids.sort_by(|a, b| {
        let sa = snapshot.node(*a).map(|n| n.size).unwrap_or(0);
        let sb = snapshot.node(*b).map(|n| n.size).unwrap_or(0);
        sb.cmp(&sa)
    });
    ids.truncate(limit);
    ids
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clean::scan::{DriveScan, ScanNode};
    use std::path::PathBuf;

    fn node(id: u32, parent: u32, name: &str, size: u64, kind: FileClass, children: Vec<u32>) -> ScanNode {
        ScanNode {
            id,
            parent,
            name: name.into(),
            path: PathBuf::from(name),
            size,
            files: 1,
            kind,
            children,
            mtime: 0,
        }
    }

    fn sample() -> ScanSnapshot {
        let nodes = vec![
            node(0, u32::MAX, "C:", 1000, FileClass::Prog, vec![1, 2, 3]),
            node(1, 0, "Users", 500, FileClass::Doc, vec![4, 5]),
            node(2, 0, "Windows", 300, FileClass::Prog, vec![]),
            node(3, 0, "可用空间", 200, FileClass::Free, vec![]),
            node(4, 1, "fyh", 300, FileClass::Doc, vec![]),
            node(5, 1, "Public", 200, FileClass::Media, vec![]),
        ];
        ScanSnapshot {
            roots: vec![DriveScan {
                letter: 'C',
                total: 1000,
                used: 800,
                free: 200,
                root: 0,
            }],
            nodes,
            items: 0,
            elapsed_ms: 1,
            selected_drives: vec!['C'],
        }
    }

    #[test]
    fn layout_covers_canvas_and_respects_depth() {
        let snap = sample();
        let tiles = layout(&snap, None, 4, "");
        // 根层：驱动器分组（连同其展开的子块：Users 分组 + fyh/Public + Windows + 可用空间）
        assert_eq!(tiles.len(), 6);
        assert!(tiles[0].group && tiles[0].name == "C:");
        let full = layout(&snap, Some(0), 4, "");
        // C: 的子节点：Users（分组，展开为 fyh/Public）、Windows、可用空间
        assert_eq!(full.len(), 5);
        assert!(full.iter().any(|t| t.group && t.name == "Users"));
        assert!(full.iter().any(|t| !t.group && t.name == "fyh"));
        // 层级 0：不再展开分组，Users 作为色块；此时各块面积之和铺满画布
        let flat = layout(&snap, Some(0), 0, "");
        assert_eq!(flat.len(), 3);
        assert!(flat.iter().all(|t| !t.group));
        let area: f32 = flat.iter().map(|t| t.w * t.h).sum();
        assert!((area - 1.0).abs() < 0.01, "面积应铺满画布：{area}");
        // 聚焦到 Users，应有 fyh 与 Public 两个子块
        let users = layout(&snap, Some(1), 4, "");
        assert_eq!(users.len(), 2);
        // 筛选只影响 dim 标记，不改变块数量与位置
        let dimmed = layout(&snap, Some(1), 4, "fyh");
        assert_eq!(users.len(), dimmed.len());
        assert!(dimmed.iter().any(|t| !t.dim && t.name == "fyh"));
        assert!(dimmed.iter().any(|t| t.dim && t.name == "Public"));
    }

    #[test]
    fn aggregate_keeps_layout_area() {
        let mut nodes = vec![node(0, u32::MAX, "C:", 30, FileClass::Other, (1..=30).collect())];
        for i in 1..=30u32 {
            nodes.push(node(i, 0, &format!("d{i}"), (31 - i) as u64, FileClass::Other, vec![]));
        }
        let snap = ScanSnapshot {
            roots: vec![DriveScan {
                letter: 'C',
                total: 30,
                used: 30,
                free: 0,
                root: 0,
            }],
            nodes,
            items: 0,
            elapsed_ms: 0,
            selected_drives: vec!['C'],
        };
        let tiles = layout(&snap, Some(0), 2, "");
        assert_eq!(tiles.len(), MAX_ITEMS);
        assert!(tiles.iter().any(|t| t.node.is_none() && t.name.contains('9')));
        let area: f32 = tiles.iter().map(|t| t.w * t.h).sum();
        assert!((area - 1.0).abs() < 0.01, "{area}");
    }
}
