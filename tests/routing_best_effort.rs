use laml::{geometry, parser::parse, route, styles::StyleSheet};

#[test]
fn factory_schema_renders_every_relation() {
    let d = parse(include_str!("../examples/factory.laml")).unwrap();
    let s = laml::styles::load(&d, std::path::Path::new("examples/factory.laml")).unwrap();
    let (boxes, routes) = route::place_and_route(&d, &s).unwrap();
    assert_eq!(routes.len(), d.relations.len() + d.attachments.len());
    assert!(routes.iter().any(|r| r.relaxed));
    assert!(routes.iter().all(
        |r| r.points.len() >= 2 && r.points.iter().all(|p| p.x.is_finite() && p.y.is_finite())
    ));
    laml::svg::render(&boxes, &routes).unwrap();
}

#[test]
fn crowded_loops_are_not_limited_to_four() {
    let mut source = String::from("settings {\ntype: class\n}\nsemantics {\nclass A\n");
    for i in 0..8 {
        source.push_str(&format!("@r{i} A -- A : loop {i}\n"));
    }
    source.push_str("}\n");
    let d = parse(&source).unwrap();
    let s = StyleSheet::default();
    let boxes = geometry::place(&d, &s).unwrap();
    let routes = route::route(&d, &boxes, &s).unwrap();
    assert_eq!(routes.len(), 8);
    for (i, r) in routes.iter().enumerate() {
        assert_eq!(r.label.as_ref().unwrap().text, format!("loop {i}"));
        assert!(r.points.windows(2).any(|p| p[0] != p[1]));
    }
    let again = route::route(&d, &boxes, &s).unwrap();
    assert_eq!(
        serde_json::to_string(&routes).unwrap(),
        serde_json::to_string(&again).unwrap()
    );
    laml::svg::render(&boxes, &routes).unwrap();
}

#[test]
fn same_node_member_connection_preserves_member_anchors() {
    let d = parse("semantics {\nA {\n@first first: TEXT\n@second second: TEXT\n}\nfirst -> second : internal\n}\n").unwrap();
    let s = StyleSheet::default();
    let boxes = geometry::place(&d, &s).unwrap();
    let routes = route::route(&d, &boxes, &s).unwrap();
    assert_eq!(routes.len(), 1);
    assert_ne!(routes[0].points[0], *routes[0].points.last().unwrap());
    assert_eq!(routes[0].label.as_ref().unwrap().text, "internal");
    laml::svg::render(&boxes, &routes).unwrap();
}

#[test]
fn overlapping_geometry_keeps_annotations_and_relation_attachments() {
    let d = parse("settings {\ntype: class\n}\nsemantics {\nclass A\nclass B\nnote N \"annotation\"\n@r A \"1\"/owner qualifier(key:UUID) -- \"*\"/items B : title\nN .. relation[r]\n}\n").unwrap();
    let s = StyleSheet::default();
    let mut boxes = geometry::place(&d, &s).unwrap();
    for b in &mut boxes {
        b.x = 0.0;
        b.y = 0.0;
    }
    let routes = route::route(&d, &boxes, &s).unwrap();
    assert_eq!(routes.len(), 2);
    assert!(routes.iter().all(|r| r.relaxed));
    assert_eq!(routes[0].label.as_ref().unwrap().text, "title");
    assert_eq!(routes[0].end_labels.len(), 4);
    assert_eq!(routes[0].qualifiers.len(), 1);
    let svg = laml::svg::render(&boxes, &routes).unwrap();
    for text in ["owner", "items", "key", "title", "annotation"] {
        assert!(svg.contains(text), "{text}");
    }
}
