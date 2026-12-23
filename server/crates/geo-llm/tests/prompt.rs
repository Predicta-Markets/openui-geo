use geo_llm::prompt::{FragmentError, component_names, fragment};

#[test]
fn output_does_not_depend_on_order_or_repetition() {
    let a = fragment(&["VectorLayer", "GeoMap", "MapLegend"]).unwrap();
    let b = fragment(&["MapLegend", "GeoMap", "GeoMap", "VectorLayer", "MapLegend"]).unwrap();
    assert_eq!(a, b);
}

#[test]
fn output_is_repeatable() {
    let a = fragment(&["GeoMap"]).unwrap();
    let b = fragment(&["GeoMap"]).unwrap();
    assert_eq!(a, b);
}

#[test]
fn unknown_name_is_an_error() {
    assert_eq!(
        fragment(&["GeoMap", "Nope"]),
        Err(FragmentError::Unknown("Nope".into()))
    );
}

#[test]
fn empty_request_is_an_error() {
    let none: [&str; 0] = [];
    assert_eq!(fragment(&none), Err(FragmentError::Empty));
    assert_eq!(fragment(&["  ", ""]), Err(FragmentError::Empty));
}

#[test]
fn every_requested_component_gets_one_line_and_the_rules_are_present() {
    let text = fragment(&["GeoMap", "VectorLayer", "MapLegend"]).unwrap();
    for name in ["GeoMap", "VectorLayer", "MapLegend"] {
        let prefix = format!("- {name}(");
        assert_eq!(text.matches(&prefix).count(), 1, "{name}");
    }
    assert!(text.contains("dataset ID"));
    assert!(text.contains("Never write coordinates, geometry or raw rows"));
    assert!(text.contains("registered projections"));
}

#[test]
fn props_are_listed_in_positional_order() {
    let text = fragment(&["GeoMap", "VectorLayer"]).unwrap();
    let geomap = text.lines().find(|l| l.starts_with("- GeoMap(")).unwrap();
    // The syntax line's example is GeoMap([0, 20], 3, "light", []): centre, zoom, basemap,
    // children. The signature must list them the same way, or a model puts the centre in basemap.
    let at = ["center?:", "zoom?:", "basemap?:", "children?:"]
        .map(|p| geomap.find(p).unwrap_or_else(|| panic!("{p} in {geomap}")));
    assert!(at.windows(2).all(|w| w[0] < w[1]), "{geomap}");

    // The four required props lead, in declaration order, so a positional call starts right.
    let vector = text
        .lines()
        .find(|l| l.starts_with("- VectorLayer("))
        .unwrap();
    let order = [
        "id: string",
        "dataset: string",
        "colorBy: string",
        "scale: ",
    ]
    .map(|p| vector.find(p).unwrap_or_else(|| panic!("{p} in {vector}")));
    assert!(order.windows(2).all(|w| w[0] < w[1]), "{vector}");
    let first_optional = vector.find("?:").unwrap();
    assert!(order[3] < first_optional, "{vector}");
}

#[test]
fn the_fragment_has_no_timestamps_or_request_text() {
    let text = fragment(&["GeoMap", "PointLayer"]).unwrap();
    let date = regex::Regex::new(r"\d{4}-\d{2}-\d{2}|T\d{2}:\d{2}").unwrap();
    assert!(!date.is_match(&text), "{text}");
    assert!(text.starts_with("Map components, contract "));
}

#[test]
fn contract_lists_the_map_components() {
    let names = component_names();
    for name in ["GeoMap", "VectorLayer", "MapLegend", "PointLayer"] {
        assert!(names.contains(&name), "{name} missing from {names:?}");
    }
    let mut sorted = names.clone();
    sorted.sort_unstable();
    assert_eq!(names, sorted);
}
