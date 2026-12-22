//! Paint resolved table borders after cell backgrounds.
use super::*;

pub(super) fn collapsed(doc: &dom::Document, styles: &StyleMap, mut node: NodeId) -> bool {
    while let Some(el) = doc.element(node) {
        if el.tag == "table" {
            return styles.get(node).is_some_and(|s| s.border_collapse);
        }
        let Some(parent) = doc.parent(node) else {
            break;
        };
        node = parent;
    }
    false
}

pub(super) fn paint(
    scene: &mut Scene,
    lb: &LayoutBox,
    doc: &dom::Document,
    styles: &StyleMap,
    clip: Option<paint::Clip>,
    xf: style::Transform2D,
    opacity: f32,
) {
    let grid = layout::table::Table::new(doc, styles, lb.node.unwrap());
    let mut xs = vec![0.; grid.columns + 1];
    let mut ys = vec![0.; grid.rows + 1];
    let boxes: HashMap<_, _> = lb
        .children
        .iter()
        .filter_map(|b| Some((b.node?, b)))
        .collect();
    for cell in &grid.cells {
        let Some(b) = boxes.get(&cell.node) else {
            continue;
        };
        xs[cell.col] = b.x;
        xs[cell.col + cell.cols] = b.x + b.width;
        ys[cell.row] = b.y;
        ys[cell.row + cell.rows] = b.y + b.height;
    }
    xs[0] = lb.x + grid.inset.left;
    ys[0] = lb.y + grid.inset.top;
    xs[grid.columns] = lb.x + lb.width - grid.inset.right;
    ys[grid.rows] = lb.y + lb.height - grid.inset.bottom;
    let sides = grid.edges.iter().map(|e| {
        let (x, y, len) = if e.horizontal {
            let left = if e.start == 0 { lb.x } else { xs[e.start] };
            let right = if e.end == grid.columns {
                lb.x + lb.width
            } else {
                xs[e.end]
            };
            (left, ys[e.line] - e.width / 2., right - left)
        } else {
            (
                xs[e.line] - e.width / 2.,
                ys[e.start],
                ys[e.end] - ys[e.start],
            )
        };
        (e.style, e.color, e.width, e.horizontal, x, y, len, e.width)
    });
    paint_segments(scene, sides, clip, xf, opacity);
}
