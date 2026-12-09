use super::Layout;

fn configured(n: u32, edges: &[u32]) -> Layout {
    let mut layout = Layout::new(n, edges, 42);
    layout.set_params(1.0, -30.0, 1.0, 30.0, 0.9, 0.4, 0.2, f64::INFINITY);
    layout
}

fn points(layout: &Layout) -> Vec<(f32, f32)> {
    layout.positions().collect()
}

fn assert_finite(layout: &Layout) {
    assert!(
        layout
            .positions()
            .all(|(x, y)| x.is_finite() && y.is_finite())
    );
}

fn spread(layout: &Layout) -> (f32, f32) {
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (
        f32::INFINITY,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NEG_INFINITY,
    );
    for (x, y) in layout.positions() {
        min_x = min_x.min(x);
        max_x = max_x.max(x);
        min_y = min_y.min(y);
        max_y = max_y.max(y);
    }
    (max_x - min_x, max_y - min_y)
}

#[test]
fn chain_escapes_a_vertical_warm_start_and_cools() {
    let n = 100;
    let edges: Vec<u32> = (0..n - 1).flat_map(|i| [i, i + 1]).collect();
    let mut layout = configured(n, &edges);
    let vertical: Vec<f32> = (0..n).flat_map(|i| [0.0, i as f32 * 20.0]).collect();
    layout.set_positions(&vertical);
    layout.tick(600);
    assert_finite(&layout);
    assert!(layout.is_cooled());
    let (width, height) = spread(&layout);
    assert!(width > 30.0 && height > 30.0);
    assert!((0.35..2.85).contains(&(width / height)));
    let settled = points(&layout);
    layout.tick(100);
    assert_eq!(points(&layout), settled);
}

#[test]
fn all_coincident_nodes_separate_without_nan() {
    let mut layout = configured(100, &[]);
    layout.set_positions(&[0.0; 200]);
    layout.tick(600);
    assert_finite(&layout);
    assert!(layout.is_cooled());
    let (width, height) = spread(&layout);
    assert!(width > 30.0 && height > 30.0);
}

#[test]
fn empty_single_and_isolated_graphs_are_finite_and_cool() {
    for n in [0, 1, 100] {
        let mut layout = configured(n, &[]);
        layout.tick(600);
        assert_eq!(layout.positions().len(), n as usize);
        assert_finite(&layout);
        assert!(layout.is_cooled());
        if n == 1 {
            let (x, y) = layout.positions().next().unwrap();
            assert!(x.abs() < 1.0 && y.abs() < 1.0);
        }
        if n > 1 {
            let (width, height) = spread(&layout);
            assert!(width > 30.0 && height > 30.0);
        }
    }
}

#[test]
fn invalid_self_and_incomplete_edges_do_not_change_layout() {
    let mut valid = configured(3, &[0, 1, 1, 2]);
    let mut extra = configured(3, &[0, 0, 0, 1, 1, 2, 99, 0, 0, u32::MAX, 1]);
    valid.tick(600);
    extra.tick(600);
    assert_eq!(points(&extra), points(&valid));
}

#[test]
fn dragged_node_is_pinned_through_cooling_and_moves_after_release() {
    let mut layout = configured(4, &[0, 1, 1, 2, 2, 3]);
    layout.tick(600);
    layout.fix_node(0, 123.0, -45.0);
    layout.reheat(0.3);
    layout.tick(1);
    assert_eq!(layout.positions().next(), Some((123.0, -45.0)));
    layout.tick(600);
    assert!(layout.is_cooled());
    assert_eq!(layout.positions().next(), Some((123.0, -45.0)));
    layout.release_node(0);
    layout.reheat(0.3);
    layout.tick(600);
    assert_ne!(layout.positions().next(), Some((123.0, -45.0)));
    assert_finite(&layout);
}

#[test]
fn paused_drag_commits_position_before_release_without_a_physics_tick() {
    let mut layout = configured(4, &[0, 1, 1, 2, 2, 3]);
    layout.tick(600);
    let target = (123.0, -45.0);
    layout.fix_node(0, f64::from(target.0), f64::from(target.1));
    assert!(layout.is_cooled());
    assert_eq!(layout.positions().next(), Some(target));
    layout.release_node(0);
    assert_eq!(layout.positions().next(), Some(target));
    layout.set_params(0.0, 0.0, 0.0, 30.0, 0.9, 0.4, 0.0, f64::INFINITY);
    layout.reheat(0.3);
    layout.tick(1);
    assert_eq!(layout.positions().next(), Some(target));
    assert_finite(&layout);
}

#[test]
fn invalid_coordinates_are_ignored_per_pair() {
    let mut layout = configured(3, &[0, 1]);
    let original = points(&layout);
    layout.set_positions(&[f32::NAN, 1.0, 2.0, f32::INFINITY, 3.0, 4.0, 99.0]);
    assert_eq!(points(&layout), vec![original[0], original[1], (3.0, 4.0)]);
    layout.fix_node(0, f64::NAN, 10.0);
    layout.fix_node(1, 10.0, f64::NEG_INFINITY);
    layout.fix_node(2, f64::MAX, 0.0);
    layout.fix_node(u32::MAX, 0.0, 0.0);
    layout.release_node(u32::MAX);
    layout.tick(600);
    assert_finite(&layout);
    assert!(layout.is_cooled());
}

#[test]
fn invalid_parameters_preserve_previous_settings_and_reheat_is_bounded() {
    let mut layout = configured(20, &[0, 1]);
    let mut expected = configured(20, &[0, 1]);
    layout.set_params(1.0, f64::NAN, 1.0, 30.0, 0.9, 0.4, 0.2, f64::INFINITY);
    layout.set_params(1.0, -30.0, 1.0, 30.0, 0.9, 1.2, 0.2, f64::INFINITY);
    layout.set_params(1.0, -30.0, 1.0, 30.0, 0.9, 0.4, 0.2, f64::NEG_INFINITY);
    layout.set_params(1.0, -30.0, 1.0, 30.0, 0.9, 0.4, 0.2, f64::NAN);
    layout.reheat(f64::NAN);
    layout.reheat(f64::INFINITY);
    layout.reheat(2.0);
    expected.tick(600);
    layout.tick(600);
    assert_eq!(points(&layout), points(&expected));
    layout.reheat(-2.0);
    assert!(layout.is_cooled());
}

#[test]
fn linked_pair_converges_to_requested_distance_without_repulsion() {
    let mut layout = Layout::new(2, &[0, 1], 42);
    layout.set_params(1.0, 0.0, 1.0, 50.0, 0.9, 0.4, 0.0, f64::INFINITY);
    layout.tick(600);
    let p = points(&layout);
    assert!(((p[0].0 - p[1].0).hypot(p[0].1 - p[1].1) - 50.0).abs() < 1.0);
}

#[test]
fn seed_is_reproducible_and_changes_the_layout() {
    let mut a = Layout::new(80, &[0, 1, 1, 2], 12);
    let mut b = Layout::new(80, &[0, 1, 1, 2], 12);
    let mut c = Layout::new(80, &[0, 1, 1, 2], 13);
    a.tick(100);
    b.tick(100);
    c.tick(100);
    assert_eq!(points(&a), points(&b));
    assert_ne!(points(&a), points(&c));
}
