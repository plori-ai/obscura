use obscura_render::style::resolve_intrinsic_size;

#[test]
fn nested_size_uses_the_measured_basis_of_its_axis() {
    let mut requested = Vec::new();
    let value = resolve_intrinsic_size(
        "width",
        "calc-size(calc-size(min-content, size + 4px), size * 2)",
        |basis| {
            requested.push(basis.to_owned());
            Some(23.0)
        },
        |length| length.strip_prefix("calc(")?.strip_suffix("px)")?.parse().ok(),
    );
    assert_eq!(requested, ["min-content"]);
    assert_eq!(value, Some(54.0));
    assert_eq!(resolve_intrinsic_size("width", "calc-size(min-content, size)", |_| None, |_| Some(0.0)), None);
}
