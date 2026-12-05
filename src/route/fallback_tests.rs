use super::*;

#[test]
fn short_safe_elbows_do_not_discard_all_graph_goals() {
    let d = crate::parser::parse(include_str!("../../examples/factory.laml")).unwrap();
    let sheet = crate::styles::load(&d, std::path::Path::new("examples/factory.laml")).unwrap();
    let boxes = crate::geometry::place(&d, &sheet).unwrap();
    let points = super::super::corridor::avoiding_nodes(&d, 0, &boxes, &[]).unwrap();
    assert!(
        points
            .windows(2)
            .all(|p| { boxes.iter().all(|b| !geometry::intersection(p[0], p[1], b)) })
    );
    assert!(
        points
            .windows(2)
            .any(|p| (p[1].x - p[0].x).hypot(p[1].y - p[0].y) < 8.0)
    );
}

#[test]
fn blocked_requested_sides_yield_to_node_avoidance() {
    let d = crate::parser::parse("semantics {\nA\nC\nB\n@r A -> B\n}\nlayout {\nA < C : align=center; gap=0\nC < B : align=center; gap=0\nrelation[r].source : side=right\nrelation[r].target : side=left\n}\n").unwrap();
    let boxes = crate::geometry::place(&d, &StyleSheet::default()).unwrap();
    let points = super::super::corridor::avoiding_nodes(&d, 0, &boxes, &[]).unwrap();
    assert!(
        points
            .windows(2)
            .all(|p| { boxes.iter().all(|b| !geometry::intersection(p[0], p[1], b)) })
    );
    assert!(super::super::orthogonal::axis_aligned(&points));
}

#[test]
fn indexed_congestion_matches_full_scan_at_cell_boundaries() {
    let d = crate::parser::parse("semantics {\nA\nB\nA -> B\n}\n").unwrap();
    let (_, mut routes) = super::super::place_and_route(&d, &StyleSheet::default()).unwrap();
    routes[0].points = vec![
        Point {
            x: -256.0,
            y: -128.0,
        },
        Point {
            x: 256.0,
            y: -128.0,
        },
        Point { x: 256.0, y: 256.0 },
        Point {
            x: 100000.0,
            y: 100000.0,
        },
    ];
    let index = super::super::congestion::Indexed::new(&routes);
    for (a, b) in [
        (
            Point { x: 0.0, y: -128.0 },
            Point {
                x: 256.0,
                y: -128.0,
            },
        ),
        (Point { x: 0.0, y: -512.0 }, Point { x: 0.0, y: 512.0 }),
        (Point { x: 260.0, y: 0.0 }, Point { x: 260.0, y: 256.0 }),
        (
            Point { x: 0.0, y: 50000.0 },
            Point {
                x: 100000.0,
                y: 50000.0,
            },
        ),
    ] {
        assert_eq!(
            index.penalty(a, b),
            super::super::congestion::penalty(a, b, &routes)
        );
    }
}

#[test]
fn shared_runs_move_to_clear_parallel_lanes() {
    let d = crate::parser::parse("semantics {\nA\nB\nA -> B\n}\n").unwrap();
    let s = StyleSheet::default();
    let mut boxes = crate::geometry::place(&d, &s).unwrap();
    for (i, b) in boxes.iter_mut().enumerate() {
        b.x = i as f64 * 200.0;
        b.y = i as f64 * 200.0;
        b.width = 80.0;
        b.height = 40.0;
    }
    let mut previous = super::super::route(&d, &boxes, &s).unwrap();
    let original = vec![
        Point { x: 80.0, y: 20.0 },
        Point { x: 140.0, y: 20.0 },
        Point { x: 140.0, y: 220.0 },
        Point { x: 200.0, y: 220.0 },
    ];
    previous[0].points = original.clone();
    let result = super::super::congestion::separate(original.clone(), &boxes, 0, 1, &previous);
    assert_eq!(result[0], original[0]);
    assert_eq!(result.last(), original.last());
    assert!(
        super::super::congestion::score(&result, &previous)
            < super::super::congestion::score(&original, &previous)
    );
    assert!(
        result
            .windows(2)
            .all(|p| boxes.iter().all(|b| !geometry::intersection(p[0], p[1], b)))
    );
}

#[test]
fn diagonal_shortcuts_preserve_terminal_stubs_and_avoid_nodes() {
    let d = crate::parser::parse("semantics {\nA\nB\n}\n").unwrap();
    let mut boxes = crate::geometry::place(&d, &StyleSheet::default()).unwrap();
    for (i, b) in boxes.iter_mut().enumerate() {
        b.x = i as f64 * 200.0;
        b.y = i as f64 * 200.0;
        b.width = 80.0;
        b.height = 40.0;
    }
    let original = vec![
        Point { x: 80.0, y: 20.0 },
        Point { x: 112.0, y: 20.0 },
        Point { x: 112.0, y: 100.0 },
        Point { x: 168.0, y: 100.0 },
        Point { x: 168.0, y: 220.0 },
        Point { x: 200.0, y: 220.0 },
    ];
    let result =
        super::super::congestion::shortcuts(original.clone(), &boxes, 0, 1, &[], [true, true]);
    assert_eq!(&result[..2], &original[..2]);
    assert_eq!(&result[result.len() - 2..], &original[original.len() - 2..]);
    assert!(result.len() < original.len());
    assert!(
        result
            .windows(2)
            .all(|p| boxes.iter().all(|b| !geometry::intersection(p[0], p[1], b)))
    );
}

#[test]
fn factory_routes_avoid_node_interiors() {
    let d = crate::parser::parse(include_str!("../../examples/factory.laml")).unwrap();
    let sheet = crate::styles::load(&d, std::path::Path::new("examples/factory.laml")).unwrap();
    let (boxes, routes) = super::super::place_and_route(&d, &sheet).unwrap();
    let before = crate::geometry::place(&d, &sheet).unwrap();
    let extent = |nodes: &[BoxNode]| {
        let l = nodes.iter().map(|b| b.x).fold(f64::INFINITY, f64::min);
        let t = nodes.iter().map(|b| b.y).fold(f64::INFINITY, f64::min);
        let r = nodes
            .iter()
            .map(|b| b.x + b.width)
            .fold(f64::NEG_INFINITY, f64::max);
        let b = nodes
            .iter()
            .map(|b| b.y + b.height)
            .fold(f64::NEG_INFINITY, f64::max);
        (r - l, b - t)
    };
    let (w, h) = extent(&boxes);
    let (old_w, old_h) = extent(&before);
    assert!(
        w < old_w * 2.0 && h < old_h * 2.0,
        "congestion relief must not flatten the schema into one huge row"
    );
    quality(&boxes, &routes);
}

fn quality(boxes: &[BoxNode], routes: &[Route]) {
    let hits = routes
        .iter()
        .filter(|r| {
            r.points
                .windows(2)
                .any(|p| boxes.iter().any(|b| geometry::intersection(p[0], p[1], b)))
        })
        .count();
    for r in routes {
        if r.points
            .windows(2)
            .any(|p| boxes.iter().any(|b| geometry::intersection(p[0], p[1], b)))
        {
            eprintln!(
                "node hit: {} -> {} ({})",
                boxes[r.from].id, boxes[r.to].id, r.source_line
            );
        }
    }
    let crossings: usize = routes
        .iter()
        .enumerate()
        .map(|(i, r)| {
            routes[..i]
                .iter()
                .map(|s| {
                    r.points
                        .windows(2)
                        .map(|p| {
                            s.points
                                .windows(2)
                                .filter(|q| geometry::crosses(p[0], p[1], q[0], q[1]))
                                .count()
                        })
                        .sum::<usize>()
                })
                .sum::<usize>()
        })
        .sum();
    eprintln!(
        "factory: {} routes, {hits} through nodes, {crossings} segment crossings",
        routes.len()
    );
    assert_eq!(
        hits, 0,
        "route around nodes before resorting to unchecked lines"
    );
    assert!(
        crossings < 5000,
        "avoid regressing to shared congested lanes: {crossings}"
    );
}
