//! Route through shared obstacle corridors before expanding coordinate variants.
//! This search is source-derived, call-local and uses the normal router's final
//! marker, label, crossing and contour checks. Exhaustive routing remains a fallback.
use super::{Point, Route, pass_cache::PassCache};
use crate::{
    geometry::BoxNode,
    styles::StyleSheet,
    syntax::{Diagram, DiagramType},
};

mod docks;
mod search;
pub(super) use search::simple;
#[cfg(test)]
mod tests;

pub(super) fn supported(d: &Diagram) -> bool {
    !d.settings.allow_diagonal
        && matches!(
            d.settings.diagram_type,
            DiagramType::Generic | DiagramType::Package
        )
        && !d
            .nodes
            .iter()
            .any(|n| n.classes.iter().any(|c| c.starts_with("c4")))
}

pub(super) fn route(d: &Diagram, boxes: &[BoxNode], sheet: &StyleSheet) -> Option<Vec<Route>> {
    if !supported(d) {
        return None;
    }
    let visible = crate::geometry::visible_diagram(d, sheet).ok()?;
    let d = &visible;
    let original: Vec<_> = (0..d.relations.len()).collect();
    let mut constrained = original.clone();
    constrained.sort_by_key(|&i| {
        let r = &d.relations[i];
        let ends = [
            crate::syntax::EndPosition::Source,
            crate::syntax::EndPosition::Target,
        ]
        .into_iter()
        .filter(|&end| super::side_rules::requested(d, i, end).is_some())
        .count();
        (r.from != r.to, std::cmp::Reverse(ends), i)
    });
    let mut orders = vec![
        constrained,
        original.iter().copied().rev().collect(),
        original,
    ];
    orders.dedup();
    for crossing_free in [true, false] {
        let mut cache = PassCache::default();
        cache.corridor = true;
        cache.crossing_free = crossing_free;
        for order in &orders {
            if let Ok(routes) = cache.run(d, boxes, sheet, Some(usize::MAX), order, false) {
                return Some(routes);
            }
        }
    }
    None
}

pub(super) fn direct(
    d: &Diagram,
    index: usize,
    boxes: &[BoxNode],
    previous: &[Route],
    terminal_gap: f64,
) -> Vec<Vec<Point>> {
    let r = &d.relations[index];
    let from = boxes.iter().position(|b| b.has_endpoint(&r.from)).unwrap();
    let to = boxes.iter().position(|b| b.has_endpoint(&r.to)).unwrap();
    let check = super::obstacles::Obstacles::new(boxes, from, to);
    let starts = docks::docks(
        d,
        index,
        boxes,
        from,
        to,
        true,
        previous,
        &check,
        terminal_gap,
    );
    let ends = docks::docks(
        d,
        index,
        boxes,
        to,
        from,
        false,
        previous,
        &check,
        terminal_gap,
    );
    let contours = super::orthogonal::Contours::new(&boxes[from], &boxes[to]);
    // Direct L/Z shapes and the four sides of the endpoint envelope. These
    // few logical shapes also leave room for labels; arbitrary obstacle-track
    // combinations belong to the shared graph, not this endpoint-pair loop.
    let (a, b) = (&boxes[from], &boxes[to]);
    let xs = [a.x.min(b.x) - 12., (a.x + a.width).max(b.x + b.width) + 12.];
    let ys = [
        a.y.min(b.y) - 12.,
        (a.y + a.height).max(b.y + b.height) + 12.,
    ];
    let mut options = Vec::new();
    for start in starts {
        for end in &ends {
            let (u, v) = (start.stub, end.stub);
            // Same-side endpoints need a shared track beyond BOTH terminal
            // stubs, not merely beyond the node envelope (which can turn
            // back inside the arrowhead's required straight approach).
            for x in [u.x.min(v.x), u.x.max(v.x)].into_iter().chain(xs) {
                options.push(vec![
                    start.port,
                    u,
                    Point { x, y: u.y },
                    Point { x, y: v.y },
                    v,
                    end.port,
                ]);
            }
            for y in [u.y.min(v.y), u.y.max(v.y)].into_iter().chain(ys) {
                options.push(vec![
                    start.port,
                    u,
                    Point { x: u.x, y },
                    Point { x: v.x, y },
                    v,
                    end.port,
                ]);
            }
            let (a, b) = (start.port, end.port);
            options.push(vec![a, Point { x: b.x, y: a.y }, b]);
            options.push(vec![a, Point { x: a.x, y: b.y }, b]);
            let (x, y) = ((a.x + b.x) / 2., (a.y + b.y) / 2.);
            options.push(vec![a, Point { x, y: a.y }, Point { x, y: b.y }, b]);
            options.push(vec![a, Point { x: a.x, y }, Point { x: b.x, y }, b]);
        }
    }
    let mut unique = std::collections::BTreeSet::new();
    let mut options: Vec<_> = options
        .into_iter()
        .map(search::simplify)
        .filter(|p| search::simple(p) && contours.normal(p, false))
        .filter(|p| {
            unique.insert(
                p.iter()
                    .map(|p| (p.x.to_bits(), p.y.to_bits()))
                    .collect::<Vec<_>>(),
            )
        })
        .collect();
    super::ranking::order(
        &mut options,
        previous,
        boxes,
        from,
        to,
        d.settings.diagram_type == DiagramType::Package,
        true,
        None,
    );
    options
}

pub(super) fn paths<'a>(
    d: &'a Diagram,
    index: usize,
    boxes: &'a [BoxNode],
    previous: &'a [Route],
    terminal_gap: f64,
    crossing_free: bool,
) -> impl Iterator<Item = Vec<Point>> + 'a {
    std::iter::once_with(move || {
        search::Search::new(d, index, boxes, previous, terminal_gap, crossing_free)
    })
    .flatten()
}

/// Last-resort graph search keeps nodes hard, treating other edges as costs.
/// Unlike the checked generic corridor router this also serves UML/diagonal
/// diagrams: permission to draw diagonals does not prohibit orthogonal detours.
pub(super) fn avoiding_nodes(
    d: &Diagram,
    index: usize,
    boxes: &[BoxNode],
    previous: &[Route],
) -> Option<Vec<Point>> {
    let r = &d.relations[index];
    let from = boxes.iter().position(|b| b.has_endpoint(&r.from))?;
    let to = boxes.iter().position(|b| b.has_endpoint(&r.to))?;
    if from == to {
        if r.from != boxes[from].id || r.to != boxes[to].id {
            return None;
        }
        let mut loop_diagram = d.clone();
        let name = format!("__fallback_loop_{index}");
        loop_diagram.relations[index].name = Some(name.clone());
        use crate::syntax::{EndPosition, PortSide, RelationEndRule};
        for (start, end) in [
            (PortSide::Right, PortSide::Top),
            (PortSide::Bottom, PortSide::Right),
            (PortSide::Left, PortSide::Bottom),
            (PortSide::Top, PortSide::Left),
        ] {
            loop_diagram
                .relation_end_layout
                .retain(|rule| rule.name != name);
            for (end, side) in [(EndPosition::Source, start), (EndPosition::Target, end)] {
                loop_diagram.relation_end_layout.push(RelationEndRule {
                    name: name.clone(),
                    end,
                    side: Some(side),
                    multiplicity: None,
                    role: None,
                    line: r.line,
                });
            }
            if let Some(path) =
                search::Search::avoiding_nodes(&loop_diagram, index, boxes, previous)
                    .next()
                    .or_else(|| {
                        search::Search::avoiding_nodes(&loop_diagram, index, boxes, &[]).next()
                    })
            {
                return Some(path);
            }
        }
        return None;
    }
    search::Search::avoiding_nodes(d, index, boxes, previous)
        .next()
        .or_else(|| {
            (!previous.is_empty())
                .then(|| search::Search::avoiding_nodes(d, index, boxes, &[]).next())
                .flatten()
        })
        .or_else(|| {
            let name = r.name.as_deref()?;
            if !d
                .relation_end_layout
                .iter()
                .any(|rule| rule.name == name && rule.side.is_some())
            {
                return None;
            }
            // After checked routing has failed, changing a requested face is less
            // destructive than hiding the line underneath a solid node.
            let mut relaxed = d.clone();
            for rule in &mut relaxed.relation_end_layout {
                if rule.name == name {
                    rule.side = None;
                }
            }
            search::Search::avoiding_nodes(&relaxed, index, boxes, previous).next()
        })
}

pub(super) fn crosses(points: &[Point], previous: &[Route]) -> bool {
    points.windows(2).any(|p| {
        previous.iter().any(|r| {
            r.points
                .windows(2)
                .any(|q| super::geometry::crosses(p[0], p[1], q[0], q[1]))
        })
    })
}
