//! The scripted cut (the remote control's `cut`): the same cuts as a drag.

use glam::Vec2;
use sculpt_toolkit::testing::Bench;

use super::{CENTRE, assert_closed, assert_near, positions, volume_of};
use crate::testing::sphere;
use crate::{CutKind, CutOutline, cut_from_script};

fn ball() -> (Bench, sculpt_toolkit::ObjectId) {
    let mut bench = Bench::new();
    let ball = bench.add("Ball", sphere(4, 1.0));
    (bench, ball)
}

#[test]
fn a_scripted_line_trim_cuts_what_the_same_line_drawn_does() {
    let (mut bench, ball) = ball();
    let whole = volume_of(&bench, ball);
    let points = [Vec2::new(CENTRE.x, 30.0), Vec2::new(CENTRE.x, 570.0)];
    let done = bench.call(|cx| cut_from_script(cx, CutOutline::Line, &points, CutKind::Trim { keep_covered: false })).unwrap();
    assert!(done.ok, "{}", done.message);
    assert_closed(&bench, ball);
    assert_near(volume_of(&bench, ball), whole * 0.5, 0.02);
    assert!(positions(&bench, ball).iter().all(|p| p.x <= 1e-4), "the right-hand half is gone");
    assert_eq!(bench.doc.undo_steps(), 1);
}

#[test]
fn a_scripted_box_keeps_the_covered_part_on_request() {
    let (mut bench, ball) = ball();
    let points = [Vec2::ZERO, Vec2::new(CENTRE.x, 600.0)];
    let done = bench.call(|cx| cut_from_script(cx, CutOutline::Box, &points, CutKind::Trim { keep_covered: true })).unwrap();
    assert!(done.ok, "{}", done.message);
    assert_closed(&bench, ball);
    assert!(positions(&bench, ball).iter().all(|p| p.x <= 1e-4), "cropped down to the box");
}

#[test]
fn a_scripted_lasso_split_makes_a_second_closed_object() {
    let (mut bench, ball) = ball();
    let loop_ = [Vec2::new(CENTRE.x, 0.0), Vec2::new(800.0, 0.0), Vec2::new(800.0, 600.0), Vec2::new(CENTRE.x, 600.0)];
    let done = bench.call(|cx| cut_from_script(cx, CutOutline::Lasso, &loop_, CutKind::Split)).unwrap();
    assert!(done.ok, "{}", done.message);
    let piece = done.piece.expect("a split makes an object");
    assert_closed(&bench, ball);
    assert_closed(&bench, piece);
    let total = volume_of(&bench, ball) + volume_of(&bench, piece);
    assert_near(total, 4.0 / 3.0 * std::f64::consts::PI, 0.03);
}

#[test]
fn a_shape_with_too_few_points_says_so() {
    let (mut bench, _) = ball();
    let two = [Vec2::ZERO, Vec2::ONE * 100.0];
    let said = bench.call(|cx| cut_from_script(cx, CutOutline::Lasso, &two, CutKind::Split)).err().unwrap();
    assert!(said.contains("three"), "{said}");
    let one = [Vec2::ZERO];
    assert!(bench.call(|cx| cut_from_script(cx, CutOutline::Box, &one, CutKind::Split)).is_err());
    assert_eq!(bench.doc.undo_steps(), 0);
}
