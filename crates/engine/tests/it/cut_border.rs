//! Object › Path › Cut Border: one outline around each piece, without holes, and its keyring tab.

use serde_json::{Value, json};
use vectorcraft_color::Paint;
use vectorcraft_doc::NodeId;
use vectorcraft_engine::Session;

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
    let r = s.execute("object.path.cutBorder", &json!({})).unwrap();
    assert_eq!(r["pieces"], 2, "{r}");
    let doc = &s.doc().unwrap().doc;
    for id in r["ids"].as_array().unwrap() {
        let n = doc.node(NodeId(id.as_u64().unwrap())).unwrap();
        assert_eq!(n.path_data().unwrap().subpaths.len(), 1);
        assert!(matches!(n.appearance.fill().map(|f| &f.paint), None | Some(Paint::None)));
    }
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(*s.doc().unwrap().doc, *before);
}

/// The border lies the offset outside the art on every side.
#[test]
fn the_border_lies_the_offset_outside_the_art() {
    let mut s = new();
    boxes(&mut s, &[(100., 100., 72., 72.)]);
    let r = s.execute("object.path.cutBorder", &json!({"offset": "0.06 in"})).unwrap();
    let doc = &s.doc().unwrap().doc;
    let n = doc.node(NodeId(r["ids"][0].as_u64().unwrap())).unwrap();
    let b = n.path_data().unwrap().bounds().unwrap();
    assert!((b.width() - (72.0 + 2.0 * 4.32)).abs() < 0.01 && (b.x0 - (100.0 - 4.32)).abs() < 0.01, "{b:?}");
}

/// A tab joins the outline into one shape that sticks out above it, and its hole lies inside the
/// tab and clear of the art, also where the top of the piece dips in the middle.
#[test]
fn a_tab_joins_the_border_and_its_hole_clears_the_art() {
    let mut s = new();
    // A U: the middle of its top lies far below the ends.
    boxes(&mut s, &[(100., 100., 20., 72.), (160., 100., 20., 72.), (100., 140., 80., 32.)]);
    let plain = s.execute("object.path.cutBorder", &json!({})).unwrap();
    let bounds = |s: &Session, id: &Value| s.doc().unwrap().doc.node(NodeId(id.as_u64().unwrap())).unwrap().path_data().unwrap().bounds().unwrap();
    let (left, right) = (bounds(&s, &plain["ids"][0]).x0, bounds(&s, &plain["ids"][0]).x1);
    s.execute("edit.undo", &json!({})).unwrap();
    s.execute("select.all", &json!({})).unwrap();
    let r = s.execute("object.path.cutBorder", &json!({"tab": 90, "hole": 12})).unwrap();
    assert_eq!((r["pieces"].as_u64(), r["holes"].as_array().unwrap().len()), (Some(1), 1), "{r}");
    let (b, h) = (bounds(&s, &r["ids"][0]), bounds(&s, &r["holes"][0]));
    assert!(b.y0 < h.y0 && h.y1 < 140.0 && h.x0 > left && h.x1 < right, "{b:?} {h:?}");
    assert!((h.width() - 12.0).abs() < 0.01, "{h:?}");
    assert!(s.execute("object.path.cutBorder", &json!({"tab": 10, "hole": 10})).is_err());
}
