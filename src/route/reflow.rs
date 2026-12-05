//! Shared compiler orchestration: expand automatic layout only after routing fails.
use super::{Route, RouteError, router::checked as route};
use crate::{
    geometry::{self, BoxNode},
    styles::StyleSheet,
    syntax::{Diagram, DiagramType},
};

/// Compute geometry and routes together. Editor and CLI use this same entry point.
/// All retries derive from the current source, preserve mandatory constraints,
/// and never mutate source or styles. `route` remains available for fixed boxes.
pub fn place_and_route(
    diagram: &Diagram,
    sheet: &StyleSheet,
) -> Result<(Vec<BoxNode>, Vec<Route>), RouteError> {
    let boxes = geometry::place(diagram, sheet).map_err(|e| RouteError {
        line: e.line,
        message: e.message,
    })?;
    // Search logical corridors across automatic spacing before enumerating
    // fine-grained endpoint/track products. Hard authored rules remain binding.
    if super::corridor::supported(diagram) {
        if let Some(routes) = super::corridor::route(diagram, &boxes, sheet) {
            return Ok((boxes, routes));
        }
        for spacing in [32.0, 64.0, 128.0, 256.0, 512.0, 1024.0] {
            let Ok(expanded) = geometry::place_with_spacing(diagram, sheet, spacing) else {
                continue;
            };
            if let Some(routes) = super::corridor::route(diagram, &expanded, sheet) {
                return Ok((expanded, routes));
            }
        }
    }
    if let Ok(routes) = route(diagram, &boxes, sheet) {
        return Ok((boxes, routes));
    }
    if !matches!(
        diagram.settings.diagram_type,
        DiagramType::Generic | DiagramType::Package
    ) {
        // Dense UML hubs need multiple lanes, not just another search through
        // the same narrow gaps. Apply this only after checked routing fails;
        // fixed containers/mandatory geometry are still checked by placement.
        if matches!(
            diagram.settings.diagram_type,
            DiagramType::Class | DiagramType::Object
        ) {
            let degree = boxes
                .iter()
                .map(|b| {
                    diagram
                        .relations
                        .iter()
                        .map(|r| {
                            usize::from(b.has_endpoint(&r.from))
                                + usize::from(b.has_endpoint(&r.to))
                        })
                        .sum::<usize>()
                })
                .max()
                .unwrap_or(0);
            if degree > 8 {
                let spacing = (degree as f64 * 8.0).min(128.0);
                let expanded = if diagram.layout.is_empty()
                    && boxes.iter().all(|b| !b.is_container && b.ports.is_empty())
                {
                    // Expand the established automatic arrangement instead of
                    // asking the constraint solver to choose new separation
                    // axes (which can flatten a large schema into one row).
                    let scale = 1.0 + spacing / 256.0;
                    let mut expanded = boxes.clone();
                    for b in &mut expanded {
                        let c = super::geometry::center(b);
                        b.x = c.x * scale - b.width / 2.0;
                        b.y = c.y * scale - b.height / 2.0;
                    }
                    Ok(expanded)
                } else {
                    geometry::place_with_spacing(diagram, sheet, spacing)
                };
                if let Ok(expanded) = expanded {
                    let routes = super::fallback::route(diagram, &expanded, sheet)?;
                    return Ok((expanded, routes));
                }
            }
        }
        return super::fallback::route(diagram, &boxes, sheet).map(|routes| (boxes, routes));
    }
    // Exponential expansion is deterministic. Resource limits prevent runaway
    // diagrams, not a small arbitrary number of allowed bends or crossings.
    for spacing in [32.0, 64.0, 128.0, 256.0, 512.0, 1024.0] {
        let Ok(boxes) = geometry::place_with_spacing(diagram, sheet, spacing) else {
            continue;
        };
        if let Ok(routes) = route(diagram, &boxes, sheet) {
            return Ok((boxes, routes));
        }
    }
    super::fallback::route(diagram, &boxes, sheet).map(|routes| (boxes, routes))
}
