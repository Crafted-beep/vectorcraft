//! Object › Path › Cut Border: one outline around each separate piece of the selected art, a set
//! distance out from it, for cutting the art out with a laser or a blade. It does in one undo step
//! what Offset Path, Unite and deleting the holes by hand do. It can add a keyring tab to each piece.

use craft_geom::{FillRule, PathData, Point, Rect, kurbo, shapes};
use craft_pathops as po;
use serde_json::{Value, json};
use vectorcraft_color::{Color, Paint};
use vectorcraft_doc::{Appearance, Node, NodeId};

use super::{each_leaf, join_param, length_given, node_path, number_given, offset_leaf, selected_roots, unite_in_runs};
use crate::cmd::{EngineError, Result, Session, bad, text_param};

const ID: &str = "object.path.cutBorder";

/// How far out the border lies unless told otherwise: 0.06 in.
const OFFSET: f64 = 0.06 * 72.0;
/// The border's stroke width in points. Laser software cuts along the line whatever its width.
const WIDTH: f64 = 0.25;

/// The area inside the outer outlines of `path`: every contour filled, so holes are gone.
fn without_holes(path: &PathData) -> std::result::Result<PathData, po::PathOpsError> {
    let contours: Vec<PathData> = path
        .subpaths
        .iter()
        .filter(|sp| sp.anchors.len() > 1)
        .map(|sp| {
            let mut sp = sp.clone();
            sp.closed = true;
            PathData::single(sp)
        })
        .collect();
    let filled: Vec<_> = contours.iter().map(|c| (c, FillRule::NonZero)).collect();
    unite_in_runs(&filled, po::DEFAULT_PRECISION)
}

/// The circle of `diameter` around `c`.
fn circle(c: Point, diameter: f64) -> PathData {
    shapes::ellipse(Rect::from_center_size(c, (diameter, diameter)))
}

/// `piece` with a round tab at the middle of its top, and the hole in the tab. The hole rests on the
/// outline, so it takes nothing from the art and the tab reaches well into the piece.
fn with_tab(piece: PathData, tab: f64, hole: f64) -> std::result::Result<(PathData, Option<PathData>), po::PathOpsError> {
    let Some(b) = piece.bounds() else { return Ok((piece, None)) };
    let x = b.center().x;
    let down = kurbo::Line::new((x, b.y0 - 1.0), (x, b.y1 + 1.0));
    let top = piece
        .to_bezpath()
        .segments()
        .flat_map(|seg| seg.intersect_line(down))
        .map(|hit| down.p0.y + (down.p1.y - down.p0.y) * hit.line_t)
        .fold(f64::INFINITY, f64::min);
    let c = Point::new(x, if top.is_finite() { top } else { b.y0 } - hole / 2.0);
    let joined = unite_in_runs(&[(&piece, FillRule::NonZero), (&circle(c, tab), FillRule::NonZero)], po::DEFAULT_PRECISION)?;
    Ok((without_holes(&joined)?, Some(circle(c, hole))))
}

pub(super) fn run(s: &mut Session, p: &Value) -> Result<Value> {
    let offset = length_given(p, "offset", ID)?.unwrap_or(OFFSET);
    if !(offset > 0.0 && offset <= 1e5) {
        return Err(bad(ID, "`offset` must be more than 0"));
    }
    let join = join_param(p, "joins", ID)?;
    let miter = number_given(p, "miterLimit", ID)?.unwrap_or(4.0).clamp(1.0, 500.0);
    let color = match text_param(p, "color", ID)? {
        None => Color::from_hex("#ff0000"),
        Some(c) => Color::from_hex(c),
    }
    .ok_or_else(|| bad(ID, "`color` must be #rrggbb"))?;
    let tab = length_given(p, "tab", ID)?;
    let hole = length_given(p, "hole", ID)?;
    let tab = match (tab, hole) {
        (None, None) => None,
        (None, Some(_)) => return Err(bad(ID, "`hole` needs `tab`")),
        (Some(t), h) => {
            let h = h.unwrap_or(t / 3.0);
            if !(h > 0.0 && h < t && t <= 1e5) {
                return Err(bad(ID, "`hole` must be more than 0 and smaller than `tab`"));
            }
            Some((t, h))
        }
    };
    let roots = selected_roots(s)?;
    let (ids, holes) = s.edit("Cut Border", |d, sel| {
        let mut art = vec![];
        for n in roots.iter().filter_map(|id| d.node(*id)) {
            each_leaf(n, &mut |l| {
                if offset_leaf(l)
                    && let Some((path, _)) = node_path(l)
                {
                    art.extend(path.subpaths);
                }
            });
        }
        let failed = |e| match e {
            po::PathOpsError::TooComplex => EngineError::Other("Cut Border: the art is too complex; simplify it or select less".into()),
            e => EngineError::Other(format!("Cut Border: {e}")),
        };
        // Holes go before the offset, which leaves less to offset, and again after it, since pieces
        // that meet once offset can enclose new ones.
        let shape = without_holes(&PathData::new(art)).map_err(failed)?;
        let border = po::try_offset_path(&shape, offset, join, miter).map_err(failed)?;
        let border = without_holes(&border).map_err(failed)?;
        let Some(&back) = roots.first().filter(|_| !border.subpaths.is_empty()) else {
            return Err(EngineError::Other("Cut Border: select filled shapes; expand a trace and create outlines from type first".into()));
        };
        let style = Appearance::basic(Paint::None, Paint::solid(color), WIDTH);
        let (mut nodes, mut ids, mut holes) = (vec![], vec![], vec![]);
        for sp in border.subpaths {
            let piece = PathData::single(sp);
            let (outline, hole) = match tab {
                Some((tab, hole)) => with_tab(piece, tab, hole).map_err(failed)?,
                None => (piece, None),
            };
            let id = d.alloc_id();
            let mut n = Node::path(id, outline, style.clone());
            n.name = Some("Cut Border".into());
            nodes.push(n);
            ids.push(id);
            if let Some(hole) = hole {
                let id = d.alloc_id();
                let mut n = Node::path(id, hole, style.clone());
                n.name = Some("Keyring Hole".into());
                nodes.push(n);
                holes.push(id);
            }
        }
        d.insert_beside(vec![(back, nodes)], false)?;
        sel.set(ids.iter().chain(&holes).copied());
        Ok((ids, holes))
    })?;
    let list = |v: &[NodeId]| v.iter().map(|id| id.0).collect::<Vec<_>>();
    Ok(json!({ "ids": list(&ids), "holes": list(&holes), "pieces": ids.len() }))
}
