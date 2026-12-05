use super::RouteError;
use crate::syntax::RelationDecl;

pub(super) fn furthest_failure(stable: RouteError, alternative: RouteError) -> RouteError {
    if alternative.line > stable.line {
        alternative
    } else {
        stable
    }
}

pub(super) fn no_path(
    relation: &RelationDecl,
    allow_diagonal: bool,
    label_error: Option<String>,
    label_line: Option<usize>,
) -> RouteError {
    let line = if label_error.is_some() {
        label_line.unwrap_or(relation.line)
    } else {
        relation.line
    };
    let reason = label_error.unwrap_or_else(|| {
        if allow_diagonal {
            "routing search found no acceptable path around nodes, other connections, and crossings"
        } else {
            "routing search found no acceptable orthogonal path around nodes, other connections, and crossings"
        }.into()
    });
    let identity = relation.name.as_deref().unwrap_or("unnamed");
    let advice = if let Some(name) = relation.name.as_deref() {
        format!(
            "Increase the gap between the connected elements or set relation[{name}].source : side=left (or choose a suitable target side)"
        )
    } else {
        "Increase the gap between the connected elements or name the relation to select its attachment sides".into()
    };
    RouteError {
        line,
        message: format!(
            "relation '{identity}' ({} -> {}): {reason}. {advice}",
            relation.from, relation.to
        ),
    }
}
