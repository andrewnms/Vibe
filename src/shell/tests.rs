use super::*;

#[test]
fn split_tree() {
    let mut t = Node::Leaf(0);
    t.split(0, Axis::Row, 1);
    t.split(1, Axis::Column, 2);
    let mut l = Vec::new();
    t.leaves(&mut l);
    assert_eq!(l, vec![0, 1, 2]);

    let (mut panes, mut divs) = (Vec::new(), Vec::new());
    t.layout(Rect { x: 0., y: 0., w: 1001., h: 801. }, &mut Vec::new(), &mut panes, &mut divs);
    assert_eq!(panes[0].1, Rect { x: 0., y: 0., w: 500., h: 801. });
    assert_eq!(panes[1].1, Rect { x: 501., y: 0., w: 500., h: 400. });
    assert_eq!(panes[2].1, Rect { x: 501., y: 401., w: 500., h: 400. });
    assert_eq!(divs.len(), 2);
    assert_eq!(divs[1].path, vec![true]);

    t.set_ratio(&[true], 0.99);
    if let Node::Split { b, .. } = &t {
        assert!(matches!(**b, Node::Split { ratio, .. } if ratio == 0.85));
    }

    // Closing a pane gives its room to its sibling.
    let t = t.remove(1).unwrap();
    assert_eq!(t, Node::Split { axis: Axis::Row, ratio: 0.5, a: Box::new(Node::Leaf(0)), b: Box::new(Node::Leaf(2)) });
    let t = t.remove(0).unwrap();
    assert_eq!(t, Node::Leaf(2));
    assert_eq!(t.remove(2), None);
}

#[test]
fn new_panes_share_the_split_direction_evenly() {
    for axis in [Axis::Row, Axis::Column] {
        let mut tree = Node::Leaf(0);
        for id in 1..6 { tree.split_evenly(id - 1, axis, id); }
        let mut panes = Vec::new();
        tree.layout(Rect { x: 0., y: 0., w: 1200., h: 1200. }, &mut Vec::new(), &mut panes, &mut Vec::new());
        let sizes: Vec<f32> = panes.iter().map(|(_, r)| if axis == Axis::Row { r.w } else { r.h }).collect();
        let smallest = sizes.iter().copied().fold(f32::INFINITY, f32::min);
        let largest = sizes.iter().copied().fold(0., f32::max);
        assert!(largest - smallest <= 2., "uneven sizes: {sizes:?}");
    }
}

#[test]
fn grid_rows_can_resize_their_widths_independently() {
    let mut tree = Node::Leaf(0);
    tree.split_evenly(0, Axis::Row, 1);
    tree.split_evenly(0, Axis::Column, 2);
    tree.split_evenly(1, Axis::Column, 3);
    let area = Rect { x: 0., y: 0., w: 1000., h: 800. };
    let mut before = Vec::new();
    tree.layout(area, &mut Vec::new(), &mut before, &mut Vec::new());
    tree.set_ratio(&[false], 0.7);
    let mut after = Vec::new();
    tree.layout(area, &mut Vec::new(), &mut after, &mut Vec::new());
    let width = |panes: &Vec<(u64, Rect)>, id| panes.iter().find(|(pane, _)| *pane == id).unwrap().1.w;
    assert!(width(&after, 0) > width(&before, 0));
    assert_eq!(width(&after, 2), width(&before, 2));
}

#[test]
fn card_grid_rows() {
    use super::cycler::row_step;
    // Five cards, three to a row: 0 1 2 / 3 4.
    assert_eq!(row_step(1, 5, 3, true), 4);
    assert_eq!(row_step(2, 5, 3, true), 4, "into the short last row");
    assert_eq!(row_step(4, 5, 3, true), 4, "no row below");
    assert_eq!(row_step(4, 5, 3, false), 1);
    assert_eq!(row_step(1, 5, 3, false), 1, "no row above");
    assert_eq!(row_step(0, 1, 3, true), 0);
}

#[test]
fn monograms() {
    assert_eq!(monogram("kkode", Path::new("/a/kkode")), "Kk");
    assert_eq!(monogram("my-app › task-1x", Path::new("/w/task-1x")), "MA");
    assert_eq!(monogram("", Path::new("/a/k&t")), "KT");
}
