use super::*;

/// Everything off, which is the state the config's own `Default` impls
/// describe. Each test below turns on only what it is about.
fn appearance() -> AppearanceConfig {
    AppearanceConfig {
        gaps: 15,
        smart_gaps: false,
        focus_ring_width: 1,
        focus_ring_color: [0.0, 0.0, 0.0, 1.0],
        corner_radius: 0,
        shadow: None,
        shadow_radius: 0,
        shadow_color: [0.0, 0.0, 0.0, 0.0],
        shadow_offset_x: 0,
        shadow_offset_y: 0,
        overview_shadows: true,
        blur: false,
        blur_radius: 0,
        window_blur: None,
        window_blur_radius: None,
        shell_blur: None,
        shell_blur_radius: None,
        transparency: false,
        opacity: 1.0,
        titlebars: false,
        titlebar_height: 24,
        titlebar_color: [0.0, 0.0, 0.0, 1.0],
    }
}

#[test]
fn every_rounded_shader_gets_the_same_curve() {
    for source in [WINDOW_SHADER, RING_SHADER, SHADOW_SHADER] {
        let spliced = with_rounded_box(source);
        assert!(
            !spliced.contains("//_ROUNDED_BOX_"),
            "placeholder survived splicing"
        );
        assert_eq!(spliced.matches("float rounded_box").count(), 1);
    }
    // `#version` has to stay the very first line of the texture shader.
    assert!(with_rounded_box(WINDOW_SHADER).starts_with("#version 100"));
}

#[test]
fn fullscreen_keeps_overlay_and_exclusive_launchers_visible() {
    assert!(layer_visible_over_fullscreen(
        Layer::Overlay,
        KeyboardInteractivity::None
    ));
    assert!(layer_visible_over_fullscreen(
        Layer::Top,
        KeyboardInteractivity::Exclusive
    ));
    assert!(!layer_visible_over_fullscreen(
        Layer::Top,
        KeyboardInteractivity::None
    ));
}

#[test]
fn resolves_and_clips_blur_regions() {
    let region = RegionAttributes {
        rects: vec![
            (
                RectangleKind::Add,
                Rectangle::new((-10, 0).into(), (30, 20).into()),
            ),
            (
                RectangleKind::Subtract,
                Rectangle::new((5, 5).into(), (5, 5).into()),
            ),
        ],
    };
    let rectangles = region_rectangles(&region, (20, 20).into());
    assert!(
        rectangles
            .iter()
            .all(|rectangle| { Rectangle::from_size((20, 20).into()).contains_rect(*rectangle) })
    );
    assert!(
        !rectangles
            .iter()
            .any(|rectangle| rectangle.contains((7, 7)))
    );
}

#[test]
fn blur_strength_and_capture_are_bounded() {
    assert_eq!(blur_parameters(0), (0, 0.0));
    assert_eq!(blur_parameters(1).0, 1);
    assert_eq!(blur_parameters(16).0, 1);
    assert_eq!(blur_parameters(17).0, 2);
    assert_eq!(blur_parameters(64).0, 4);
    assert!(blur_parameters(32).1 < blur_parameters(64).1);

    let sizes = pyramid_sizes((64, 32).into(), 3);
    assert_eq!(
        sizes,
        [
            (64, 32).into(),
            (32, 16).into(),
            (16, 8).into(),
            (8, 4).into()
        ]
    );

    let area = Rectangle::new((10, 10).into(), (20, 20).into());
    let bounds = Rectangle::from_size((100, 100).into());
    assert_eq!(
        padded_rectangle(area, 8, bounds),
        Some(Rectangle::new((2, 2).into(), (36, 36).into()))
    );
    let edge = Rectangle::new((0, 0).into(), (20, 20).into());
    assert_eq!(
        padded_rectangle(edge, 8, bounds),
        Some(Rectangle::new((0, 0).into(), (28, 28).into()))
    );
    let offscreen = Rectangle::new((200, 0).into(), (20, 20).into());
    assert_eq!(padded_rectangle(offscreen, 8, bounds), None);

    let partial = Rectangle::new((-10, 10).into(), (20, 20).into());
    let partial = partial.intersection(bounds).unwrap();
    assert_eq!(
        padded_rectangle(partial, 8, bounds),
        Some(Rectangle::new((0, 2).into(), (18, 36).into()))
    );
}

#[test]
fn window_shader_maps_elements_into_window_space() {
    let window = Rectangle::new((100, 50).into(), (800, 600).into());

    // An element covering the whole window sits at the origin of window space.
    let (size, offset, geo) = window_shader_geometry(window, window);
    assert_eq!(size, [800.0, 600.0]);
    assert_eq!(offset, [0.0, 0.0]);
    assert_eq!(geo, [800.0, 600.0]);

    // A subsurface inset inside the window is offset by that inset, so the
    // shader still measures corners from the window's edges, not its own.
    let subsurface = Rectangle::new((150, 90).into(), (200, 100).into());
    let (size, offset, geo) = window_shader_geometry(window, subsurface);
    assert_eq!(size, [200.0, 100.0]);
    assert_eq!(offset, [50.0, 40.0]);
    assert_eq!(geo, [800.0, 600.0]);

    // An element starting above/left of the window geometry offsets negative.
    let overhang = Rectangle::new((80, 40).into(), (900, 700).into());
    let (_, offset, _) = window_shader_geometry(window, overhang);
    assert_eq!(offset, [-20.0, -10.0]);
}

#[test]
fn window_effects_engage_only_when_configured() {
    let mut appearance = AppearanceConfig {
        opacity: 0.5,
        ..appearance()
    };
    // Transparency off pins opacity to 1.0, so nothing to do.
    assert!(!window_effects(&appearance));

    appearance.corner_radius = 8;
    assert!(window_effects(&appearance));

    appearance.corner_radius = 0;
    appearance.transparency = true;
    assert!(window_effects(&appearance));

    appearance.opacity = 1.0;
    assert!(!window_effects(&appearance));
}

#[test]
fn the_shadow_area_centres_on_the_window_plus_the_offset() {
    let window = Rectangle::new((100, 100).into(), (200, 160).into());
    let mut appearance = AppearanceConfig {
        corner_radius: 8,
        shadow_radius: 12,
        shadow_color: [0.0, 0.0, 0.0, 0.45],
        ..appearance()
    };

    // Without an offset the shadow is an even collar around the window,
    // which is what lets the shader treat its own centre as the window's.
    let area = shadow_area(window, &appearance);
    assert_eq!(area, Rectangle::new((88, 88).into(), (224, 184).into()));
    assert!(area.contains_rect(window));

    // With one, the area moves by exactly the offset and nothing else - the
    // shader derives the window's position from that same offset, so any
    // second application here would double it.
    appearance.shadow_offset_x = 3;
    appearance.shadow_offset_y = 4;
    let shifted = shadow_area(window, &appearance);
    assert_eq!(shifted.size, area.size);
    assert_eq!(shifted.loc - area.loc, (3, 4).into());
}

#[test]
fn titlebars_mark_focus_and_draw_their_buttons() {
    let font = bundled_font();
    let size = Size::from((300, 24));
    let titles = ["kitty".to_string()];
    let look = |focused| BarLook {
        titles: &titles,
        active: 0,
        focused,
        buttons: true,
        hovered: None,
        focus_color: [1.0, 0.8, 0.0, 1.0],
        bar_color: [0.0, 0.0, 0.2, 1.0],
    };
    let pixel = |data: &[u8], x: usize, y: usize| {
        let offset = (y * 300 + x) * 4;
        [data[offset], data[offset + 1], data[offset + 2]]
    };
    let focused = title_pixels(&font, size, 1.0, &look(true));
    let unfocused = title_pixels(&font, size, 1.0, &look(false));
    // The bar keeps its own colour either way.
    assert_eq!(pixel(&focused, 1, 1), [0, 0, 51]);
    assert_eq!(pixel(&unfocused, 1, 1), [0, 0, 51]);
    // The close button is the last 24 px: ink at its centre, the cross -
    // the focus colour while focused, faded text otherwise.
    assert_eq!(pixel(&focused, 300 - 12, 12), [255, 204, 0]);
    assert_eq!(pixel(&unfocused, 300 - 12, 12), [153, 153, 173]);
    // The float/tile button before it is an outline, hollow in the middle.
    assert_eq!(pixel(&unfocused, 300 - 36, 12), [0, 0, 51]);
    // Minimize, first of the three, is a bar through the middle - which
    // falls between two pixel rows, so it only partly covers each.
    assert_ne!(pixel(&unfocused, 300 - 60, 12), [0, 0, 51]);
    assert_eq!(pixel(&unfocused, 300 - 60, 6), [0, 0, 51]);

    // Hovered: close sits on red with a white cross, the others on the
    // bar lifted a little towards its text colour.
    let hovered = |part| {
        title_pixels(
            &font,
            size,
            1.0,
            &BarLook {
                hovered: Some(part),
                ..look(false)
            },
        )
    };
    let close = hovered(BarPart::Close);
    assert_eq!(pixel(&close, 300 - 12, 12), [255, 255, 255]);
    assert_eq!(pixel(&close, 300 - 12, 5), [0xE0, 0x48, 0x4D]);
    assert_eq!(pixel(&close, 300 - 12, 1), [0, 0, 51]);
    let float = hovered(BarPart::Float);
    assert_eq!(pixel(&float, 300 - 36, 12), [38, 38, 82]);
    assert_eq!(pixel(&float, 300 - 12, 5), [0, 0, 51]);
}

#[test]
fn focus_ink_falls_back_to_text_when_it_would_not_read() {
    assert_eq!(accent_on([255, 204, 0], [0, 0, 51]), [255, 204, 0]);
    assert_eq!(accent_on([40, 40, 60], [36, 40, 59]), [255, 255, 255]);
}

#[test]
fn titlebar_font_falls_back_to_the_theme_font_family() {
    let theme = |titlebar_font: Option<&str>, font: Option<&str>| crate::config::ThemeConfig {
        titlebar_font: titlebar_font.map(str::to_owned),
        font: font.map(str::to_owned),
        ..Default::default()
    };
    assert_eq!(
        titlebar_family(&theme(Some("Inter"), Some("Sans 11"))),
        Some("Inter")
    );
    assert_eq!(
        titlebar_family(&theme(None, Some("Fira Sans 10.5"))),
        Some("Fira Sans")
    );
    assert_eq!(
        titlebar_family(&theme(None, Some("Monofur"))),
        Some("Monofur")
    );
    assert_eq!(titlebar_family(&theme(None, None)), None);
}

#[test]
fn bar_text_stays_readable_on_light_colours() {
    assert_eq!(text_on([255, 255, 255]), [20, 20, 24]);
    assert_eq!(text_on([122, 162, 247]), [20, 20, 24]);
    assert_eq!(text_on([31, 31, 36]), [255, 255, 255]);
}

#[test]
fn tab_titles_are_ellipsized_to_their_segment() {
    let font = Font::from_bytes(
        include_bytes!("../../assets/NotoSans-Regular.ttf") as &[u8],
        FontSettings::default(),
    )
    .unwrap();
    assert_eq!(fitted_tab_title(&font, "Rougarou", 13.0, 200.0), "Rougarou");
    let fitted = fitted_tab_title(&font, "A very long window title", 13.0, 35.0);
    assert!(fitted.ends_with('…'));
    assert!(fitted.len() < "A very long window title".len());
}
