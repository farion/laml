//! Last-resort routing. Keep regular candidates on every edge; relax geometry
//! only where those fail. Text and notation are never silently dropped.
use super::{Label, Point, Route, RouteError, bridges::BridgePlan, geometry};
use crate::{
    geometry::BoxNode,
    styles::StyleSheet,
    syntax::{Diagram, EndPosition, LabelPlacement},
};

#[cfg(test)]
#[path = "fallback_tests.rs"]
mod tests;

pub(super) fn route(
    diagram: &Diagram,
    boxes: &[BoxNode],
    sheet: &StyleSheet,
) -> Result<Vec<Route>, RouteError> {
    let visible = crate::geometry::visible_diagram(diagram, sheet)
        .map_err(|(line, message)| RouteError { line, message })?;
    // Reserve compact local links before long connections consume their lanes.
    // The ordered pass restores declaration order before attaching notes.
    let distances: Vec<_> = visible
        .relations
        .iter()
        .map(|r| {
            let a = geometry::center(boxes.iter().find(|b| b.has_endpoint(&r.from)).unwrap());
            let b = geometry::center(boxes.iter().find(|b| b.has_endpoint(&r.to)).unwrap());
            (a.x - b.x).abs() + (a.y - b.y).abs()
        })
        .collect();
    let mut order: Vec<_> = (0..visible.relations.len()).collect();
    order.sort_by(|&a, &b| distances[a].total_cmp(&distances[b]).then(a.cmp(&b)));
    let pass = |order: &[usize]| {
        let mut cache = super::pass_cache::PassCache::default();
        cache.best_effort = true;
        cache.run(&visible, boxes, sheet, None, order, false)
    };
    let mut best = pass(&order)?;
    if order.len() > 24 {
        // Dense graphs benefit from reserving long corridors first as well.
        // Keep this global optimization bounded to two deterministic passes.
        order.reverse();
        let alternative = pass(&order)?;
        if super::congestion::plan_score(&alternative, boxes)
            < super::congestion::plan_score(&best, boxes)
        {
            best = alternative;
        }
    }
    Ok(best)
}

type Choice = (
    Vec<Point>,
    Vec<super::QualifierBox>,
    Option<Label>,
    Vec<Label>,
    Option<super::Gap>,
    BridgePlan,
);

pub(super) fn connection(start: Point, end: Point) -> Vec<Point> {
    if start == end {
        // Coincident docks must still produce a visible stroke.
        vec![
            start,
            Point {
                x: start.x + 32.0,
                y: start.y,
            },
            Point {
                x: end.x + 32.0,
                y: end.y - 32.0,
            },
            end,
        ]
    } else {
        vec![start, end]
    }
}

#[test]
fn coincident_docks_keep_a_visible_connection() {
    let anchor = Point { x: 10.0, y: 20.0 };
    let points = connection(anchor, anchor);
    assert_eq!(points[0], anchor);
    assert_eq!(*points.last().unwrap(), anchor);
    assert!(points.windows(2).all(|p| p[0] != p[1]));
}

fn text(text: String, at: Point, size: f64, line: usize) -> Result<Label, RouteError> {
    let width =
        crate::text::measure(&text, size).map_err(|message| RouteError { line, message })?;
    Ok(Label {
        text,
        x: at.x - width / 2.0,
        y: at.y - size * 1.25 - 6.0,
        width,
        height: size * 1.25,
        angle: 0.0,
        placement: LabelPlacement::Near,
    })
}

pub(super) fn choice(
    d: &Diagram,
    index: usize,
    boxes: &[BoxNode],
    previous: &[Route],
    sheet: &StyleSheet,
) -> Result<Choice, RouteError> {
    let rel = &d.relations[index];
    let from = boxes
        .iter()
        .position(|b| b.has_endpoint(&rel.from))
        .unwrap();
    let to = boxes.iter().position(|b| b.has_endpoint(&rel.to)).unwrap();
    let (a, b) = (&boxes[from], &boxes[to]);
    let (_, width, size) = super::edge_style::style(rel, sheet);
    let dock = |node: &BoxNode, id: &str, toward, end| {
        let side = super::side_rules::requested(d, index, end);
        if id != node.id {
            geometry::member_port(
                node,
                id,
                super::side_rules::member_towards(node, side, toward),
            )
            .unwrap_or_else(|| geometry::port(node, toward))
        } else {
            side.map_or_else(
                || geometry::port(node, toward),
                |side| super::preferred::forced_port(node, side),
            )
        }
    };
    let start = dock(a, &rel.from, geometry::center(b), EndPosition::Source);
    let end = dock(b, &rel.to, geometry::center(a), EndPosition::Target);
    let raw = if from == to {
        let rank = d.relations[..index]
            .iter()
            .filter(|r| r.from == rel.from && r.to == rel.to)
            .count();
        let mut points = super::self_loops::candidates(a, rank)[0].clone();
        if rel.from != a.id {
            points[0] = start;
        }
        if rel.to != b.id {
            *points.last_mut().unwrap() = end;
        }
        points
    } else {
        connection(start, end)
    };
    // Prefer a node-clear ordinary candidate even when its labels, crossings,
    // terminal size, or ownership constraints made the checked pass reject it.
    let options = if from == to && (rel.from != a.id || rel.to != b.id) {
        vec![raw.clone()]
    } else if from == to {
        super::self_loops::candidates(a, index)
    } else {
        super::candidates(d, index, from, to, boxes, previous, 0.0, false, 32.0)
    };
    let check = super::obstacles::Obstacles::new(boxes, from, to);
    let candidate = options
        .iter()
        .take(256)
        .filter(|p| check.clear(p, &[]))
        .min_by(|a, b| {
            super::congestion::score(a, previous).total_cmp(&super::congestion::score(b, previous))
        })
        .cloned();
    let points = candidate
        .into_iter()
        .chain(super::corridor::avoiding_nodes(d, index, boxes, previous))
        .min_by(|a, b| {
            super::congestion::score(a, previous).total_cmp(&super::congestion::score(b, previous))
        })
        .unwrap_or(raw);
    let points = super::congestion::separate(points, boxes, from, to, previous);
    let points = if d.settings.allow_diagonal {
        let fixed = [
            rel.from != a.id || rel.appearance.start != crate::syntax::EndSymbol::None,
            rel.to != b.id || rel.appearance.end != crate::syntax::EndSymbol::None,
        ];
        super::congestion::shortcuts(points, boxes, from, to, previous, fixed)
    } else {
        points
    };
    let plan = super::bridges::plan(&points, boxes, previous, from, to, width)
        .or_else(|| super::crossing_fallback::plan(&points, previous, from, to, width))
        .unwrap_or(BridgePlan {
            events: Vec::new(),
            cuts: Vec::new(),
        });
    // A rescued graph path may have room for normal annotations. Keep node
    // avoidance when only previous connectors make text placement impossible.
    if rel.source_end.qualifier.is_none() && rel.target_end.qualifier.is_none() {
        for (obstacles, edges) in [(boxes, previous), (boxes, &[][..]), (&[][..], &[][..])] {
            if let Ok((label, ends, gap)) = super::route_labels::select(
                rel,
                &points,
                obstacles,
                edges,
                &plan,
                &[],
                d.settings.relation_label,
                size,
                width,
                [None, None],
                false,
            ) {
                return Ok((points, Vec::new(), label, ends, gap, plan));
            }
        }
    }
    let segment = points
        .windows(2)
        .max_by(|a, b| {
            let length = |p: &[Point]| (p[1].x - p[0].x).hypot(p[1].y - p[0].y);
            length(a).total_cmp(&length(b))
        })
        .unwrap();
    let mid = Point {
        x: (segment[0].x + segment[1].x) / 2.0,
        y: (segment[0].y + segment[1].y) / 2.0,
    };
    let label = rel
        .display_label()
        .map(|s| text(s, mid, size, rel.line))
        .transpose()?;
    let mut ends = Vec::new();
    let mut qualifiers = Vec::new();
    for (annotation, anchor) in [
        (&rel.source_end, points[0]),
        (&rel.target_end, *points.last().unwrap()),
    ] {
        for (row, value) in annotation
            .multiplicity
            .iter()
            .chain(annotation.role.iter())
            .enumerate()
        {
            ends.push(text(
                value.clone(),
                Point {
                    x: anchor.x,
                    y: anchor.y - row as f64 * size * 1.5,
                },
                size,
                rel.line,
            )?);
        }
        if let Some(lines) = &annotation.qualifier {
            let width = lines
                .iter()
                .try_fold(0.0_f64, |w, s| {
                    crate::text::measure(s, size).map(|v| w.max(v))
                })
                .map_err(|message| RouteError {
                    line: rel.line,
                    message,
                })?
                + 12.0;
            qualifiers.push(super::QualifierBox {
                x: anchor.x,
                y: anchor.y,
                width,
                height: lines.len() as f64 * size * 1.25 + 10.0,
                lines: lines.clone(),
                font_size: size,
            });
        }
    }
    // Manual text may cover a planned jump; use an undecorated line in this
    // final tier rather than cutting away text or the connection.
    Ok((
        points,
        qualifiers,
        label,
        ends,
        None,
        BridgePlan {
            events: Vec::new(),
            cuts: Vec::new(),
        },
    ))
}
