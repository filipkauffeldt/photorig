use rune::Color;

const TEXT_CONTRAST_FLOOR: f32 = 4.5;

fn contrast_ratio(first: Color, second: Color) -> f32 {
    let first = first.luminance();
    let second = second.luminance();
    (first.max(second) + 0.05) / (first.min(second) + 0.05)
}

#[test]
fn every_text_token_reaches_4_5_to_1_on_the_surfaces_it_is_drawn_on() {
    let colors = crate::theme::colors();
    let surfaces = [
        ("base", colors.base),
        ("sheet", colors.sheet),
        ("raised", colors.raised),
        ("hover", colors.hover),
    ];
    for (surface_name, surface) in surfaces {
        for (token_name, ink) in [
            ("text", colors.text),
            ("muted", colors.muted),
            ("dim", colors.dim),
        ] {
            let ratio = contrast_ratio(ink, surface);
            assert!(
                ratio >= TEXT_CONTRAST_FLOOR,
                "{token_name} on {surface_name} is {ratio:.2}:1"
            );
        }
        assert!(
            contrast_ratio(colors.dim, surface) < contrast_ratio(colors.muted, surface),
            "dim must stay weaker than muted on {surface_name}"
        );
    }
    let highlight_ratio = contrast_ratio(colors.text, colors.found);
    assert!(
        highlight_ratio >= TEXT_CONTRAST_FLOOR,
        "text on found is {highlight_ratio:.2}:1"
    );
}
