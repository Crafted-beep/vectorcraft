//! Object › Path › Cut Border: one outline around each separate piece of the selected art, a set
//! distance out from it, for cutting the art out with a laser or a blade. It does in one undo step
//! what Offset Path, Unite and deleting the holes by hand do.

use craft_geom::{FillRule, PathData};
use craft_pathops as po;
use serde_json::{Value, json};
use vectorcraft_color::Color;
use vectorcraft_doc::{Appearance, Node, Paint};

use super::{each_leaf, join_param, length_given, node_path, number_given, offset_leaf, selected_roots, unite_in_runs};
use crate::cmd::{EngineError, Result, Session, bad, text_param};

pub(super) const ID: &str = "object.path.cutBorder";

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

pub(super) fn run(s: &mut Session, p: &Value) -> Result<Value> {
    let offset = length_given(p, "offset", ID)?.unwrap_or(OFFSET);
    if !(offset > 0.0 && offset <= 1e5) {
        return Err(bad(ID, "`offset` must be more than 0"));
    }
    let join = match p.get("joins") {
        None | Some(Value::Null) => po::Join::Miter,
        Some(_) => join_param(p, "joins", ID)?,
    };
    let miter = number_given(p, "miterLimit", ID)?.unwrap_or(4.0).clamp(1.0, 500.0);
    let color = match text_param(p, "color", ID)? {
        None => Color::from_hex("#ff0000"),
        Some(c) => Color::from_hex(c),
    }
    .ok_or_else(|| bad(ID, "`color` must be #rrggbb"))?;
    let roots = selected_roots(s)?;
    let ids = s.edit("Cut Border", |d, sel| {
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
        let mut pieces = vec![];
        for sp in border.subpaths {
            let id = d.alloc_id();
            let mut n = Node::path(id, PathData::single(sp), style.clone());
            n.name = Some("Cut Border".into());
            pieces.push(n);
        }
        let ids: Vec<_> = pieces.iter().map(|n| n.id).collect();
        d.insert_beside(vec![(back, pieces)], false)?;
        sel.set(ids.iter().copied());
        Ok(ids)
    })?;
    Ok(json!({ "ids": ids.iter().map(|id| id.0).collect::<Vec<_>>(), "pieces": ids.len() }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boxes(s: &mut Session, rects: &[(f64, f64, f64, f64)]) {
        for (x, y, w, h) in rects {
            s.execute("shape.rectangle", &json!({"x": x, "y": y, "width": w, "height": h})).unwrap();
        }
        s.execute("select.all", &json!({})).unwrap();
    }

    fn new() -> Session {
        let mut s = Session::new();
        s.execute("file.new", &json!({"width": 1368, "height": 864})).unwrap();
        s
    }

    /// Art whose pieces meet once offset gets one border, without the hole they enclose; art far
    /// away gets its own. The art stays, and one Undo removes the borders.
    #[test]
    fn close_pieces_share_a_border_without_holes_and_undo_is_one_step() {
        let mut s = new();
        // Four bars around a gap, 2 pt apart at the corners, and a square on its own.
        boxes(&mut s, &[(100., 100., 60., 10.), (100., 150., 60., 10.), (100., 112., 10., 36.), (150., 112., 10., 36.), (400., 100., 72., 72.)]);
        let before = s.doc().unwrap().doc.clone();
        let r = s.execute(ID, &json!({})).unwrap();
        assert_eq!(r["pieces"], 2, "{r}");
        let doc = &s.doc().unwrap().doc;
        for id in r["ids"].as_array().unwrap() {
            let n = doc.node(vectorcraft_doc::NodeId(id.as_u64().unwrap())).unwrap();
            assert_eq!(node_path(n).unwrap().0.subpaths.len(), 1);
            assert!(matches!(n.appearance.fill().map(|f| f.paint()), None | Some(Paint::None)));
        }
        s.execute("edit.undo", &json!({})).unwrap();
        assert_eq!(*s.doc().unwrap().doc, *before);
    }

    /// The border lies the offset outside the art on every side.
    #[test]
    fn the_border_lies_the_offset_outside_the_art() {
        let mut s = new();
        boxes(&mut s, &[(100., 100., 72., 72.)]);
        let r = s.execute(ID, &json!({"offset": "0.06 in"})).unwrap();
        let doc = &s.doc().unwrap().doc;
        let n = doc.node(vectorcraft_doc::NodeId(r["ids"][0].as_u64().unwrap())).unwrap();
        let b = node_path(n).unwrap().0.bounds().unwrap();
        assert!((b.width() - (72.0 + 2.0 * 4.32)).abs() < 0.01 && (b.x0 - (100.0 - 4.32)).abs() < 0.01, "{b:?}");
    }
}
