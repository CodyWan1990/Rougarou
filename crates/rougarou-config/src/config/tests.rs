use super::*;
use crate::dirs::Tree;

/// Drops one TOML section, header and all, up to the next section header.
/// `str::replace`, but it refuses to do nothing.
///
/// The fixtures below are built by rewriting literal lines of
/// `EXAMPLE.toml`. `str::replace` returns its input unchanged when the
/// needle is absent, so rewording one of those lines would quietly turn the
/// assertion that follows into one that tests nothing. This fails loudly
/// instead.
trait Edited {
    fn edited(&self, from: &str, to: &str) -> String;
}

impl Edited for str {
    #[track_caller]
    fn edited(&self, from: &str, to: &str) -> String {
        assert!(
            self.contains(from),
            "the fixture no longer contains `{from}`"
        );
        self.replace(from, to)
    }
}

/// What `config` does when the chord `keys` is pressed - spelled exactly as
/// a user would spell it in TOML.
///
/// `Binding::parse` is the same parser the config itself uses, so this
/// cannot drift from what a real binding means, and it turns ten lines of
/// `ModifiersState { .. }` plus `keysym_from_name` into one string.
fn pressed(config: &Config, keys: &str) -> Option<Action> {
    let binding = Binding::parse(keys).unwrap_or_else(|error| panic!("{keys}: {error}"));
    let modifiers = ModifiersState {
        ctrl: binding.ctrl,
        alt: binding.alt,
        shift: binding.shift,
        logo: binding.logo,
        ..Default::default()
    };
    match binding.trigger {
        BindingTrigger::Key(keysym) => config.action(&modifiers, keysym),
        BindingTrigger::Wheel(direction) => config.wheel_action(&modifiers, direction),
        BindingTrigger::Button(button) => config
            .tab_group_drag(&modifiers, button)
            .then_some(Action::TabGroupDrag),
    }
}

fn without_section(source: &str, header: &str) -> String {
    let start = source.find(header).expect("section not found");
    let body = start + header.len();
    let end = source[body..]
        .find("\n[")
        .map_or(source.len(), |offset| body + offset + 1);
    format!("{}{}", &source[..start], &source[end..])
}

/// `EXAMPLE.toml` is the reference every option is documented in, so what it
/// parses to is the contract. Note that the *defaults* are the off state in
/// `Default` and `FALLBACK_CONFIG`, not these values.
#[test]
fn layout_options_parse_validate_and_migrate() {
    let config = parse(EXAMPLE_CONFIG).unwrap();
    assert_eq!(config.layout.default, LayoutMode::Scrolling);
    assert_eq!(config.layout.master_stack, MasterStackConfig::default());
    assert_eq!(config.layout.dwindle, DwindleConfig::default());
    assert!(config.layout.monocle.gaps);

    let edited = EXAMPLE_CONFIG
        .edited(r#"position = "left""#, r#"position = "bottom""#)
        .edited(r#"split = "alternate""#, r#"split = "longest""#)
        .edited(r#"default = "scrolling""#, r#"default = "dwindle""#);
    let config = parse(&edited).unwrap();
    assert_eq!(config.layout.master_stack.position, MasterPosition::Bottom);
    assert_eq!(config.layout.dwindle.split, DwindleSplit::Longest);
    assert_eq!(config.layout.default, LayoutMode::Dwindle);

    for (from, to, field) in [
        ("master_ratio = 0.6", "master_ratio = 0.95", "master_ratio"),
        ("master_count = 1", "master_count = 0", "master_count"),
        ("split_ratio = 0.5", "split_ratio = 0.0", "split_ratio"),
        (
            r#"enabled_layouts = ["scrolling", "dwindle", "master_stack", "monocle", "floating"]"#,
            r#"enabled_layouts = ["dwindle"]"#,
            "layout.default",
        ),
    ] {
        let error = parse(&EXAMPLE_CONFIG.edited(from, to)).unwrap_err();
        assert!(error.contains(field), "{error}");
    }

    // Unset, the default is the first layout in the cycle.
    let config = parse(
        &EXAMPLE_CONFIG
            .edited(r#"default = "scrolling""#, "")
            .edited(
                r#"enabled_layouts = ["scrolling", "dwindle", "master_stack", "monocle", "floating"]"#,
                r#"enabled_layouts = ["monocle", "dwindle"]"#,
            ),
    )
    .unwrap();
    assert_eq!(config.layout.default, LayoutMode::Monocle);

    // The scrolling keys still work in their old place; the new one wins.
    let legacy = parse("[layout]\ncolumn_width = 0.4\ncenter_focused_column = true\n").unwrap();
    assert_eq!(legacy.layout.scrolling.column_width, 0.4);
    assert!(legacy.layout.scrolling.center_focused_column);
    let both =
        parse("[layout]\ncolumn_width = 0.4\n[layout.scrolling]\ncolumn_width = 0.8\n").unwrap();
    assert_eq!(both.layout.scrolling.column_width, 0.8);
}

#[test]
fn colors_section_overrides_the_look_sections() {
    let config = parse(&format!(
        "{}\n[colors]\nfocus_ring = \"#ff0000\"\nunfocused_border = \"#0000ff\"\nbackdrop = \"#00ff00\"\n",
        EXAMPLE_CONFIG
    ))
    .unwrap();
    assert_eq!(config.appearance.focus_ring_color, [1.0, 0.0, 0.0, 1.0]);
    assert_eq!(
        config.appearance.unfocused_border_color,
        [0.0, 0.0, 1.0, 1.0]
    );
    assert_eq!(config.overview.backdrop_color, [0.0, 1.0, 0.0, 1.0]);
    // Unset keys keep the section's own colour.
    assert_eq!(
        config.appearance.titlebar_color,
        [31.0 / 255.0, 31.0 / 255.0, 36.0 / 255.0, 1.0]
    );
    let error = parse(&format!(
        "{}\n[colors]\nshadow = \"black\"\n",
        EXAMPLE_CONFIG
    ))
    .unwrap_err();
    assert!(error.contains("colors.shadow"), "{error}");
}

#[test]
fn the_reference_config_parses_to_its_documented_values() {
    let config = parse(EXAMPLE_CONFIG).unwrap();
    assert_eq!(config.bindings.len(), 92);
    assert_eq!(
        pressed(&config, "Super+minus"),
        Some(Action::DecreaseMasterCount)
    );
    assert_eq!(
        pressed(&config, "Super+equal"),
        Some(Action::IncreaseMasterCount)
    );
    assert_eq!(
        pressed(&config, "Super+Alt+1"),
        Some(Action::ToggleNumberedScratchpad(0))
    );
    assert_eq!(
        pressed(&config, "Super+Alt+Shift+1"),
        Some(Action::AssignNumberedScratchpad(0))
    );
    assert!(!config.layout.tab_grouping);
    assert_eq!(pressed(&config, "Super+Shift+bracketleft"), None);
    assert!(!(pressed(&config, "Super+Ctrl+MouseLeft") == Some(Action::TabGroupDrag)));
    let enabled =
        parse(&EXAMPLE_CONFIG.edited("tab_grouping = false", "tab_grouping = true")).unwrap();
    assert_eq!(
        pressed(&enabled, "Super+Shift+bracketleft"),
        Some(Action::TabGroupLeft)
    );
    assert!((pressed(&enabled, "Super+Ctrl+MouseLeft") == Some(Action::TabGroupDrag)));
    assert!(
        parse(&EXAMPLE_CONFIG.edited(
            "tab_group_drag = [\"Super+Ctrl+MouseLeft\"]",
            "tab_group_drag = [\"Super+Ctrl+x\"]",
        ))
        .unwrap_err()
        .contains("must use a mouse button")
    );
    assert!(
        parse(&EXAMPLE_CONFIG.edited(
            "focus_left = [\"Super+h\", \"Super+Left\"]",
            "focus_left = [\"Super+MouseRight\"]",
        ))
        .unwrap_err()
        .contains("non-drag action")
    );
    assert_eq!(
        pressed(&config, "Super+Shift+space"),
        Some(Action::ToggleFloating)
    );
    assert_eq!(pressed(&config, "Super+o"), Some(Action::ToggleOverview));
    let disabled = parse(&EXAMPLE_CONFIG.edited(
        "toggle_floating = [\"Super+Shift+space\"]",
        "toggle_floating = []",
    ))
    .unwrap();
    assert_eq!(pressed(&disabled, "Super+Shift+space"), None);
    assert_eq!(
        pressed(&config, "Super+Ctrl+k"),
        Some(Action::DecreaseRowHeight)
    );
    assert_eq!(
        pressed(&config, "Super+Ctrl+Down"),
        Some(Action::IncreaseRowHeight)
    );
    assert!(!config.input.focus_follows_mouse);
    assert!(config.input.middle_click_paste);
    assert_eq!(config.theme, ThemeConfig::default());
    assert_eq!(config.layout.scrolling.column_width, 0.6);
    assert_eq!(config.layout.enabled_layouts, default_enabled_layouts());
    assert_eq!(
        config.layout.scrolling.preset_column_widths,
        [0.33333, 0.5, 0.66667]
    );
    assert_eq!(pressed(&config, "Super+Tab"), Some(Action::CycleLayout));
    assert_eq!(config.appearance.gaps, 15);
    assert_eq!(config.appearance.focus_ring_width, 1);
    assert_eq!(
        config.appearance.focus_ring_color,
        [11.0 / 255.0, 61.0 / 255.0, 145.0 / 255.0, 1.0]
    );
    assert_eq!(config.appearance.blur_radius, 8);
    assert_eq!(config.appearance.corner_radius, 8);
    assert_eq!(config.appearance.shadow_radius, 12);
    assert_eq!(config.appearance.shadow_offset_y, 4);
    // Black at 45%: premultiplied, so only the alpha carries the opacity.
    assert_eq!(config.appearance.shadow_color, [0.0, 0.0, 0.0, 0.45]);
    assert!(config.appearance.shadow_enabled());
    assert!(config.appearance.blur_enabled());
    assert_eq!(config.appearance.window_opacity(), 0.95);
    assert!(config.appearance.titlebars);
    assert_eq!(config.appearance.titlebar_height, 28);
    assert_eq!(
        config.appearance.titlebar_color,
        [31.0 / 255.0, 31.0 / 255.0, 36.0 / 255.0, 1.0]
    );
    assert!(config.animations.active());
    assert_eq!(config.overview.zoom, 0.5);
    assert_eq!(
        config.overview.backdrop_color,
        [28.0 / 255.0, 28.0 / 255.0, 28.0 / 255.0, 1.0]
    );
    assert!(
        parse(&EXAMPLE_CONFIG.edited("zoom = 0.5", "zoom = 0.9"))
            .unwrap_err()
            .contains("overview.zoom must be between")
    );
    assert!(
        parse(&EXAMPLE_CONFIG.edited(
            r##"backdrop_color = "#1c1c1c""##,
            r#"backdrop_color = "grey""#
        ))
        .unwrap_err()
        .contains("overview.backdrop_color must use #RRGGBB")
    );
    assert_eq!(
        config.overview.scratchpad_position,
        ScratchpadOverviewPosition::Centered
    );
    let left = parse(&EXAMPLE_CONFIG.edited(
        "scratchpad_position = \"centered\"",
        "scratchpad_position = \"left\"",
    ))
    .unwrap();
    assert_eq!(
        left.overview.scratchpad_position,
        ScratchpadOverviewPosition::Left
    );

    // A config written before the overview existed still gets its defaults.
    let legacy_overview = parse(
        &EXAMPLE_CONFIG
            .edited("zoom = 0.5\n", "")
            .edited(r##"backdrop_color = "#1c1c1c""##, ""),
    )
    .unwrap();
    assert_eq!(legacy_overview.overview, config.overview);
    assert!(config.backend.direct_scanout);
    // The shipped config and the built-in default must not drift apart.
    assert_eq!(config.security, SecurityConfig::default());
    // No clipboard tool here on purpose: ext-data-control-v1 sees every copy.
    assert!(config.security.clipboard_clients.is_empty());
    assert!(
        parse(&EXAMPLE_CONFIG.edited(CLIPBOARD, "clipboard_clients = [\"  \"]\n"))
            .unwrap_err()
            .contains("cannot be empty")
    );
    // An older config naming the retired key still loads.
    let legacy = EXAMPLE_CONFIG.edited(
        CLIPBOARD,
        "clipboard_clients = []\nprivileged_clients = [\"xdg-desktop-portal\"]\n",
    );
    assert_eq!(parse(&legacy).unwrap().security, SecurityConfig::default());
    assert_eq!(config.animations.duration, Duration::from_millis(150));
    // The shipped config configures no monitors; they are auto-detected.
    assert!(config.monitors.is_empty());
    assert_eq!(config.startup_monitor(), None);
    assert!(config.autostart.is_empty());

    let with_monitors = format!("{EXAMPLE_CONFIG}{MONITORS}");
    let monitored = parse(&with_monitors).unwrap();
    assert_eq!(monitored.monitors.len(), 2);
    assert_eq!(monitored.monitors[0].connector, "DP-2");
    assert!(!monitored.monitors[0].focus_at_startup);
    assert_eq!(monitored.startup_monitor(), None);
    assert_eq!(monitored.monitors[0].vrr, VrrPolicy::Automatic);
    assert_eq!(monitored.monitors[0].scale, 1.0);
    assert_eq!(monitored.monitors[1].transform, Transform::Normal);
    let default_scale = parse(&format!(
        "{EXAMPLE_CONFIG}{}",
        MONITORS.edited("scale = 1.0\n", "")
    ))
    .unwrap();
    assert_eq!(default_scale.monitors[0].scale, 1.0);
    assert_eq!(pressed(&config, "Super+Shift+k"), Some(Action::SwapUp));
    assert_eq!(
        pressed(&config, "Super+comma"),
        Some(Action::FocusMonitorLeft)
    );
    assert_eq!(pressed(&config, "Super+WheelScrollUp"), None);
}

/// A bad value must cost the user that value's error message, never the
/// session - and must say which key it was.
#[test]
fn out_of_range_values_are_rejected_and_name_their_key() {
    let invalid_width = EXAMPLE_CONFIG.edited("column_width = 0.6", "column_width = 2.0");
    assert!(
        parse(&invalid_width)
            .unwrap_err()
            .contains("between 0.1 and 1.0")
    );

    let no_layouts = EXAMPLE_CONFIG.edited(
        "enabled_layouts = [\"scrolling\", \"dwindle\", \"master_stack\", \"monocle\", \"floating\"]",
        "enabled_layouts = []",
    );
    assert!(
        parse(&no_layouts)
            .unwrap_err()
            .contains("must not be empty")
    );
    let duplicate_layout = EXAMPLE_CONFIG.edited(
        "enabled_layouts = [\"scrolling\", \"dwindle\", \"master_stack\", \"monocle\", \"floating\"]",
        "enabled_layouts = [\"scrolling\", \"scrolling\"]",
    );
    assert!(parse(&duplicate_layout).unwrap_err().contains("duplicates"));
    let unknown_layout = EXAMPLE_CONFIG.edited("\"dwindle\"", "\"grid\"");
    assert!(
        parse(&unknown_layout)
            .unwrap_err()
            .contains("unknown variant")
    );

    let invalid_presets = EXAMPLE_CONFIG.edited(
        "preset_column_widths = [0.33333, 0.5, 0.66667]",
        "preset_column_widths = []",
    );
    assert!(
        parse(&invalid_presets)
            .unwrap_err()
            .contains("preset_column_widths")
    );

    let invalid_color = EXAMPLE_CONFIG.edited("#0b3d91", "blue");
    assert!(parse(&invalid_color).unwrap_err().contains("#RRGGBB"));

    let invalid_ring = EXAMPLE_CONFIG.edited("focus_ring_width = 1", "focus_ring_width = 16");
    assert!(parse(&invalid_ring).unwrap_err().contains("cannot exceed"));

    let invalid_corner = EXAMPLE_CONFIG.edited("corner_radius = 8", "corner_radius = 65");
    assert!(
        parse(&invalid_corner)
            .unwrap_err()
            .contains("corner_radius")
    );

    let invalid_titlebar = EXAMPLE_CONFIG.edited("titlebar_height = 28", "titlebar_height = 12");
    assert!(
        parse(&invalid_titlebar)
            .unwrap_err()
            .contains("titlebar_height")
    );
    let invalid_titlebar_color =
        EXAMPLE_CONFIG.edited("titlebar_color = \"#1f1f24\"", "titlebar_color = \"grey\"");
    assert!(
        parse(&invalid_titlebar_color)
            .unwrap_err()
            .contains("appearance.titlebar_color")
    );

    let invalid_shadow = EXAMPLE_CONFIG.edited("shadow_radius = 12", "shadow_radius = 65");
    assert!(
        parse(&invalid_shadow)
            .unwrap_err()
            .contains("shadow_radius")
    );

    let invalid_offset = EXAMPLE_CONFIG.edited("shadow_offset_y = 4", "shadow_offset_y = -65");
    assert!(
        parse(&invalid_offset)
            .unwrap_err()
            .contains("shadow_offset_y")
    );

    // The colour error has to name the key that is wrong, not the first key
    // that happens to be a colour.
    let invalid_shadow_color =
        EXAMPLE_CONFIG.edited(r##"shadow_color = "#000000""##, r#"shadow_color = "black""#);
    assert!(
        parse(&invalid_shadow_color)
            .unwrap_err()
            .contains("shadow_color")
    );

    let invalid_opacity = EXAMPLE_CONFIG.edited("opacity = 0.95", "opacity = 1.5");
    assert!(parse(&invalid_opacity).unwrap_err().contains("opacity"));

    let invalid_duration = EXAMPLE_CONFIG.edited("duration_ms = 150", "duration_ms = 5001");
    assert!(
        parse(&invalid_duration)
            .unwrap_err()
            .contains("duration_ms")
    );

    let invalid_slowdown = EXAMPLE_CONFIG.edited("slowdown = 1.0", "slowdown = 0.0");
    assert!(parse(&invalid_slowdown).unwrap_err().contains("slowdown"));

    // slowdown scales duration; the renderer only ever sees the product.
    let slowed = EXAMPLE_CONFIG.edited("slowdown = 1.0", "slowdown = 3.0");
    assert_eq!(
        parse(&slowed).unwrap().animations.duration,
        Duration::from_millis(450)
    );

    // Workspaces follow the windows until they are set, and keep a time of their own.
    let slide = |text: &str| parse(text).unwrap().animations.workspace_slide();
    let quarter = Some(Duration::from_millis(250));
    assert_eq!(slide("[animations]\nenabled = true\nslowdown = 3.0\n"), quarter);
    assert_eq!(slide("[animations]\nenabled = false\n"), None);
    assert_eq!(slide("[animations]\nworkspaces = true\n"), quarter);
    assert_eq!(slide("[animations]\nenabled = true\nworkspaces = false\n"), None);
    assert_eq!(slide("[animations]\nenabled = true\nworkspace_duration_ms = 0\n"), None);
    assert!(parse("[animations]\nworkspace_duration_ms = 5001\n").is_err());
    assert!(parse("[animations]\nworkspace_direction = \"diagonal\"\n").is_err());

    // Both switches independently disable their effect.
    let no_blur = EXAMPLE_CONFIG.edited("blur = true", "blur = false");
    assert!(!parse(&no_blur).unwrap().appearance.blur_enabled());
    let window_blur_only = parse(&EXAMPLE_CONFIG.edited(
        "blur = true",
        "blur = false\nwindow_blur = true\nwindow_blur_radius = 10\nshell_blur = false",
    ))
    .unwrap();
    assert!(window_blur_only.appearance.window_blur_enabled());
    assert_eq!(
        window_blur_only.appearance.effective_window_blur_radius(),
        10
    );
    assert!(!window_blur_only.appearance.shell_blur_enabled());
    assert!(window_blur_only.appearance.blur_enabled());

    let explicit_shadow_on = parse("[appearance]\nshadow = true\nshadow_radius = 0\n").unwrap();
    assert!(explicit_shadow_on.appearance.shadow_enabled());
    assert_eq!(
        explicit_shadow_on.appearance.effective_shadow_radius(),
        AppearanceConfig::DEFAULT_SHADOW_RADIUS
    );
    let explicit_shadow_off =
        parse(&EXAMPLE_CONFIG.edited("shadow_radius = 12", "shadow_radius = 12\nshadow = false"))
            .unwrap();
    assert!(!explicit_shadow_off.appearance.shadow_enabled());
    assert_eq!(explicit_shadow_off.appearance.effective_shadow_radius(), 0);
    let opaque = EXAMPLE_CONFIG.edited("transparency = true", "transparency = false");
    assert_eq!(parse(&opaque).unwrap().appearance.window_opacity(), 1.0);
    let no_scanout =
        parse(&EXAMPLE_CONFIG.edited("direct_scanout = true", "direct_scanout = false")).unwrap();
    assert!(!no_scanout.backend.direct_scanout);
    let mut active = parse(EXAMPLE_CONFIG).unwrap();
    assert!(active.apply_runtime(no_scanout));
    assert!(active.backend.direct_scanout);
    let no_animation = EXAMPLE_CONFIG.edited("enabled = true", "enabled = false");
    assert!(!parse(&no_animation).unwrap().animations.active());

    let themed = parse(&format!(
        "{EXAMPLE_CONFIG}\n[theme]\ncursor_theme = \"Oxygen_Zion\"\ncursor_size = 24\nicon_theme = \"Papirus-Dark\"\ngtk_theme = \"Breeze\"\nqt_style = \"Breeze\"\nfont = \"Sans 11\"\n"
    ))
    .unwrap();
    assert_eq!(themed.theme.cursor_size, Some(24));
    assert_eq!(themed.theme.qt_style.as_deref(), Some("Breeze"));
    assert!(
        parse(&format!("{EXAMPLE_CONFIG}\n[theme]\ncursor_size = 0\n"))
            .unwrap_err()
            .contains("between 1 and 256")
    );
    assert!(
        parse(&format!("{EXAMPLE_CONFIG}\n[theme]\nfont = \" \"\n"))
            .unwrap_err()
            .contains("cannot be empty")
    );
}

/// Ambiguous chords, unknown actions, unknown keys and wheel bindings.
#[test]
fn bindings_reject_what_they_cannot_mean() {
    let ambiguous = EXAMPLE_CONFIG.edited(
        "focus_right = [\"Super+l\", \"Super+Right\"]",
        "focus_right = [\"Super+h\"]",
    );
    assert!(
        parse(&ambiguous)
            .unwrap_err()
            .contains("more than one action")
    );

    let unknown_action = EXAMPLE_CONFIG.edited("focus_left = ", "focus_lft = ");
    assert!(
        parse(&unknown_action)
            .unwrap_err()
            .contains("unknown binding action")
    );

    let invalid_binding = EXAMPLE_CONFIG.edited("Super+h", "Hyper+h");
    assert!(
        parse(&invalid_binding)
            .unwrap_err()
            .contains("unknown modifier")
    );

    let wheel_bindings = EXAMPLE_CONFIG
        .edited(
            "focus_left = [\"Super+h\", \"Super+Left\"]",
            "focus_left = [\"Super+h\", \"Super+Left\", \"Super+WheelScrollUp\"]",
        )
        .edited(
            "decrease_column_width = [\"Super+Ctrl+h\", \"Super+Ctrl+Left\"]",
            "decrease_column_width = [\"Ctrl+Alt+WheelScrollDown\"]",
        )
        .edited(
            "increase_column_width = [\"Super+Ctrl+l\", \"Super+Ctrl+Right\"]",
            "increase_column_width = [\"Ctrl+Alt+WheelScrollUp\"]",
        );
    let config = parse(&wheel_bindings).unwrap();
    assert_eq!(
        pressed(&config, "Super+WheelScrollUp"),
        Some(Action::FocusLeft)
    );
    assert_eq!(
        pressed(&config, "Ctrl+Alt+WheelScrollDown"),
        Some(Action::DecreaseColumnWidth)
    );
    let duplicate_wheel = wheel_bindings.edited(
        "increase_column_width = [\"Ctrl+Alt+WheelScrollUp\"]",
        "increase_column_width = [\"Ctrl+Alt+WheelScrollDown\"]",
    );
    assert!(
        parse(&duplicate_wheel)
            .unwrap_err()
            .contains("more than one action")
    );
    assert!(
        parse(&wheel_bindings.edited("WheelScrollUp", "WheelScrollSideways"))
            .unwrap_err()
            .contains("unknown key")
    );

    let invalid_transform = format!(
        "{EXAMPLE_CONFIG}{}",
        MONITORS.replacen("transform = \"normal\"", "transform = \"sideways\"", 1)
    );
    assert!(
        parse(&invalid_transform)
            .unwrap_err()
            .contains("unknown monitor transform")
    );
    for scale in ["0.0", "nan"] {
        let invalid_scale = format!(
            "{EXAMPLE_CONFIG}{}",
            MONITORS.replacen("scale = 1.0", &format!("scale = {scale}"), 1)
        );
        assert!(
            parse(&invalid_scale)
                .unwrap_err()
                .contains("scale must be positive")
        );
    }

    let duplicate = format!(
        "{EXAMPLE_CONFIG}{}",
        MONITORS.edited("connector = \"DP-1\"", "connector = \"DP-2\"")
    );
    assert!(
        parse(&duplicate)
            .unwrap_err()
            .contains("duplicate monitor connector")
    );

    let startup_monitor = format!(
        "{EXAMPLE_CONFIG}{}",
        MONITORS.edited("# focus_at_startup = true", "focus_at_startup = true")
    );
    assert_eq!(
        parse(&startup_monitor).unwrap().startup_monitor(),
        Some("DP-2")
    );
    let duplicate_startup = startup_monitor.edited(
        "connector = \"DP-1\"\nresolution",
        "connector = \"DP-1\"\nfocus_at_startup = true\nresolution",
    );
    assert!(
        parse(&duplicate_startup)
            .unwrap_err()
            .contains("only one monitor")
    );
}

/// An option a user's config has never heard of falls back to the compiled
/// default - which is the *off* state, not `EXAMPLE.toml`'s value.
#[test]
fn a_config_predating_a_section_gets_the_compiled_defaults() {
    let config = parse(EXAMPLE_CONFIG).unwrap();
    // A config predating every optional section falls back to the compiled
    // defaults, which are the off state - not to the reference's values.
    let legacy = without_section(EXAMPLE_CONFIG, "[appearance]");
    let legacy = without_section(&legacy, "[animations]");
    let legacy = without_section(&legacy, "[input]");
    let legacy = without_section(&legacy, "[security]");
    let legacy = without_section(&legacy, "[backend]")
        .edited("close_window = [\"Super+q\", \"Super+BackSpace\"]\n", "")
        .edited("toggle_fullscreen = [\"Super+Shift+f\"]\n", "")
        .edited("focus_monitor_left = [\"Super+comma\"]\n", "")
        .edited("quit = [\"Super+Shift+Escape\"]\n", "");
    let legacy = parse(&legacy).unwrap();
    // `close_window` and `quit` are in the fallback set, so dropping them
    // hands them back. `toggle_fullscreen` and `focus_monitor_left` are
    // not, so dropping them leaves them unbound: 92 - 2.
    assert_eq!(legacy.bindings.len(), 90);
    // Whole-struct comparison: the built-in defaults and FALLBACK_CONFIG
    // must not drift apart.
    let fallback = parse(FALLBACK_CONFIG).unwrap();
    assert_eq!(legacy.appearance, fallback.appearance);
    assert_eq!(legacy.animations, fallback.animations);
    assert_eq!(legacy.input, fallback.input);
    assert_eq!(legacy.backend, config.backend);
    assert_eq!(legacy.security, config.security);
    assert!(legacy.monitors.is_empty());
    let logo = ModifiersState {
        logo: true,
        ..Default::default()
    };
    assert_eq!(
        legacy.action(
            &logo,
            xkb::keysym_from_name("q", xkb::KEYSYM_CASE_INSENSITIVE)
        ),
        Some(Action::CloseWindow)
    );
    assert_eq!(
        legacy.action(
            &logo,
            xkb::keysym_from_name("comma", xkb::KEYSYM_CASE_INSENSITIVE)
        ),
        None
    );

    let pre_workspace_config = r#"
[layout]
column_width = 0.6
center_focused_column = false

[bindings]
focus_left = ["Super+h"]
focus_right = ["Super+l"]
swap_left = ["Super+Shift+h"]
swap_right = ["Super+Shift+l"]
"#;
    let config = parse(pre_workspace_config).unwrap();
    assert!(config.input.middle_click_paste);
    // The four it names, the fallback keys for the actions it does not
    // (focus/swap up and down, close, quit), the nine workspace switch and
    // nine move slots, and the fallback terminal.
    assert_eq!(config.bindings.len(), 4 + 11 + 18 + 1);

    let old_monitor_bindings = EXAMPLE_CONFIG
        .edited(
            "decrease_row_height = [\"Super+Ctrl+k\", \"Super+Ctrl+Up\"]\n",
            "",
        )
        .edited(
            "increase_row_height = [\"Super+Ctrl+j\", \"Super+Ctrl+Down\"]\n",
            "",
        )
        .edited(
            "focus_monitor_up = []",
            "focus_monitor_up = [\"Super+Ctrl+Up\"]",
        )
        .edited(
            "focus_monitor_down = []",
            "focus_monitor_down = [\"Super+Ctrl+Down\"]",
        );
    assert!(parse(&old_monitor_bindings).is_ok());

    let invalid_workspaces = EXAMPLE_CONFIG.edited(
        "  [\"Super+7\"], [\"Super+8\"], [\"Super+9\"],\n]",
        "  [\"Super+7\"], [\"Super+8\"],\n]",
    );
    assert!(
        parse(&invalid_workspaces)
            .unwrap_err()
            .contains("exactly 9")
    );
    let invalid_scratchpads = EXAMPLE_CONFIG.edited(
        "  [\"Super+Alt+7\"], [\"Super+Alt+8\"], [\"Super+Alt+9\"],\n]",
        "  [\"Super+Alt+7\"], [\"Super+Alt+8\"],\n]",
    );
    assert!(
        parse(&invalid_scratchpads)
            .unwrap_err()
            .contains("numbered_scratchpads")
    );
}

/// The two halves of the fallback have to say the same thing: the
/// `FALLBACK_CONFIG` text, which a `config.toml` merges over, and the
/// `Default` impls, which are all a `config.d/` drop-in that owns a section
/// whole ever sees. Nothing else stops them drifting apart.
#[test]
fn the_fallback_and_the_compiled_defaults_agree() {
    let fallback = parse(FALLBACK_CONFIG).unwrap();
    let empty = parse("").unwrap();

    assert_eq!(fallback.bindings, empty.bindings);
    assert_eq!(fallback.binding_commands, empty.binding_commands);
    assert_eq!(fallback.appearance, empty.appearance);
    assert_eq!(fallback.animations, empty.animations);
    assert_eq!(fallback.input, empty.input);
    assert_eq!(fallback.layout, empty.layout);
    assert_eq!(fallback.overview, empty.overview);
    assert_eq!(fallback.backend, empty.backend);
    assert_eq!(fallback.security, empty.security);
}

/// What a session that lost its config is left holding: move around, open a
/// terminal, close a window, log out. Nothing decorative, and nothing that
/// needs a second keypress to explain itself.
/// What a shell lists must be what the config accepts, with the keys an
/// unmentioned action really gets.
#[test]
fn default_bindings_name_every_configurable_action() {
    let defaults = default_bindings();
    assert_eq!(defaults.len(), DEFAULT_BINDINGS.len() + 4);
    for (name, _) in &defaults {
        let source = match name.strip_prefix("workspace.") {
            Some(key) => format!("[bindings.workspace]\n{key} = []\n"),
            None => format!("[bindings]\n{name} = []\n"),
        };
        assert!(parse(&source).is_ok(), "{name} is not a binding key");
    }
    let close = defaults.iter().find(|(name, _)| *name == "close_window");
    assert_eq!(
        close.map(|(_, keys)| *keys),
        Some(["Super+q", "Super+BackSpace"].as_slice())
    );
}

#[test]
fn the_default_ring_gives_way_to_narrower_gaps() {
    let ring = |text: &str| parse(text).map(|c| c.appearance.focus_ring_width);
    assert_eq!(ring("[appearance]\ngaps = 0\n"), Ok(0));
    assert_eq!(ring("[appearance]\ngaps = 15\n"), Ok(2));
    assert_eq!(ring("[appearance]\nfocus_ring_width = 0\n"), Ok(0));
    assert!(ring("[appearance]\ngaps = 2\nfocus_ring_width = 3\n").is_err());
}

#[test]
fn the_fallback_is_navigation_and_a_terminal() {
    let fallback = parse(FALLBACK_CONFIG).unwrap();

    assert_eq!(fallback.appearance.gaps, 4);
    assert_eq!(fallback.appearance.focus_ring_width, 2);
    assert_eq!(fallback.appearance.corner_radius, 0);
    assert!(!fallback.appearance.blur_enabled());
    assert!(!fallback.appearance.shadow_enabled());
    assert_eq!(fallback.appearance.window_opacity(), 1.0);
    assert!(!fallback.animations.active());
    // Not decoration, so the fallback keeps these three on.
    assert!(fallback.input.middle_click_paste);
    assert!(fallback.backend.direct_scanout);
    assert_eq!(fallback.security, SecurityConfig::default());
    assert!(fallback.autostart.is_empty());
    assert!(fallback.scratchpads.is_empty());

    assert_eq!(fallback.binding_commands, [["kitty", "--single-instance"]]);
    // Four focus, four swap, close and quit; then nine workspace switch and
    // nine move slots, and the terminal.
    assert_eq!(fallback.bindings.len(), 8 * 2 + 2 + 1 + 18 + 1);

    let logo = ModifiersState {
        logo: true,
        ..Default::default()
    };
    let key = |name| xkb::keysym_from_name(name, xkb::KEYSYM_CASE_INSENSITIVE);
    assert_eq!(fallback.action(&logo, key("h")), Some(Action::FocusLeft));
    assert_eq!(
        fallback.action(&logo, key("1")),
        Some(Action::SwitchWorkspace(0))
    );
    assert_eq!(fallback.action(&logo, key("q")), Some(Action::CloseWindow));
    assert_eq!(
        fallback.action(&logo, key("Return")),
        Some(Action::LaunchCommand(0))
    );
    // Everything past "not stuck" waits for a config.
    assert_eq!(fallback.action(&logo, key("o")), None);
    assert_eq!(fallback.action(&logo, key("Tab")), None);
    assert_eq!(fallback.action(&logo, key("backslash")), None);
}

#[test]
fn vrr_policy_matches_fullscreen_state() {
    assert!(!VrrPolicy::Never.enabled(true));
    assert!(!VrrPolicy::Automatic.enabled(false));
    assert!(VrrPolicy::Automatic.enabled(true));
    assert!(VrrPolicy::Always.enabled(false));

    let with_monitors = format!("{EXAMPLE_CONFIG}{MONITORS}");
    let config = parse(&with_monitors.edited("vrr = \"automatic\"", "vrr = \"never\"")).unwrap();
    assert_eq!(config.monitors[0].vrr, VrrPolicy::Never);

    let config = parse(&with_monitors.edited("vrr = \"automatic\"\n", "")).unwrap();
    assert!(
        config
            .monitors
            .iter()
            .all(|monitor| monitor.vrr == VrrPolicy::Automatic)
    );
}

#[test]
fn parses_and_validates_autostart() {
    let configured = EXAMPLE_CONFIG.edited(
        "commands = [\n  # [\"swaybg\", \"-i\", \"/absolute/path/to/wallpaper.png\", \"-m\", \"fill\"],\n  # [\"waybar\"],\n]",
        "commands = [[\"swaybg\", \"-m\", \"fill\"], [\"waybar\"]]",
    );
    assert_eq!(
        parse(&configured).unwrap().autostart,
        [
            vec!["swaybg".to_string(), "-m".to_string(), "fill".to_string()],
            vec!["waybar".to_string()]
        ]
    );

    let empty = EXAMPLE_CONFIG.edited(
        "commands = [\n  # [\"swaybg\", \"-i\", \"/absolute/path/to/wallpaper.png\", \"-m\", \"fill\"],\n  # [\"waybar\"],\n]",
        "commands = [[]]",
    );
    assert!(parse(&empty).unwrap_err().contains("contain an executable"));

    let blank = EXAMPLE_CONFIG.edited(
        "commands = [\n  # [\"swaybg\", \"-i\", \"/absolute/path/to/wallpaper.png\", \"-m\", \"fill\"],\n  # [\"waybar\"],\n]",
        "commands = [[\"  \"]]",
    );
    assert!(parse(&blank).unwrap_err().contains("contain an executable"));
}

#[test]
fn parses_and_validates_command_bindings() {
    let configured = EXAMPLE_CONFIG.edited(
        "# \"Super+d\" = [\"fuzzel\"]",
        "\"Super+d\" = [\"fuzzel\", \"--show-actions\"]",
    );
    let config = parse(&configured).unwrap();
    assert_eq!(
        config.binding_commands,
        [
            vec!["kitty".to_string(), "--single-instance".to_string()],
            vec!["fuzzel".to_string(), "--show-actions".to_string()]
        ]
    );
    assert_eq!(pressed(&config, "Super+d"), Some(Action::LaunchCommand(1)));

    let empty = EXAMPLE_CONFIG.edited("# \"Super+d\" = [\"fuzzel\"]", "\"Super+d\" = []");
    assert!(parse(&empty).unwrap_err().contains("contain an executable"));

    let blank = EXAMPLE_CONFIG.edited("# \"Super+d\" = [\"fuzzel\"]", "\"Super+d\" = [\"  \"]");
    assert!(parse(&blank).unwrap_err().contains("contain an executable"));

    let duplicate =
        EXAMPLE_CONFIG.edited("# \"Super+d\" = [\"fuzzel\"]", "\"Super+h\" = [\"fuzzel\"]");
    assert!(
        parse(&duplicate)
            .unwrap_err()
            .contains("more than one action")
    );
}

/// A [`Tree`] already holding a `config.toml` and an empty `config.d/`.
fn config_tree(label: &str) -> Tree {
    let root = Tree::new(label);
    fs::create_dir_all(root.join(OVERLAY_DIR)).unwrap();
    fs::write(root.join("config.toml"), EXAMPLE_CONFIG).unwrap();
    root
}

#[test]
fn compositor_editor_claims_only_changed_sections_and_validates_edits() {
    let root = config_tree("preferences");
    let path = root.join("config.toml");
    let mut editor = editor::Editor::read(path.clone()).unwrap();
    let mut stale = editor::Editor::read(path.clone()).unwrap();
    editor.save("appearance.gaps", Some(9.into())).unwrap();
    let overlay = root.join("config.d/shell.toml");
    let saved = fs::read_to_string(&overlay).unwrap();
    let doc: toml::Value = toml::from_str(&saved).unwrap();
    assert_eq!(doc["appearance"]["blur"].as_bool(), Some(true));
    assert!(doc.get("bindings").is_none());
    assert!(stale.save("appearance.gaps", Some(7.into())).is_err());
    assert!(editor.save("appearance.opacity", Some(2.5.into())).is_err());
    assert_eq!(fs::read_to_string(&overlay).unwrap(), saved);
    let displays: toml::Value = toml::from_str(MONITORS).unwrap();
    editor
        .save("monitors", displays.get("monitors").cloned())
        .unwrap();
    editor
        .save("appearance.focus_ring_width", Some(9.into()))
        .unwrap();
    assert!(editor.save("appearance.gaps", None).is_err());
    editor.save("appearance.focus_ring_width", None).unwrap();
    editor.save("appearance.gaps", None).unwrap();
    assert!(editor.base().unwrap()["appearance"].get("gaps").is_some());
    let pair = |ring: i64, gaps: i64| {
        [
            (
                vec!["appearance".into(), "focus_ring_width".into()],
                Some(ring.into()),
            ),
            (vec!["appearance".into(), "gaps".into()], Some(gaps.into())),
        ]
    };
    assert!(editor.change(&pair(9, 3)).is_err());
    editor.change(&pair(3, 9)).unwrap();
    editor
        .change(&[
            (vec!["appearance".into(), "gaps".into()], None),
            (vec!["appearance".into(), "focus_ring_width".into()], None),
        ])
        .unwrap();
    assert_eq!(
        editor.document["monitors"][1]["connector"].as_str(),
        Some("DP-1")
    );
    assert!(editor.document["appearance"].get("gaps").is_none());
    assert_eq!(fs::read_to_string(path).unwrap(), EXAMPLE_CONFIG);
}

#[test]
fn a_section_the_editor_gives_back_is_the_users_own_again() {
    let root = config_tree("give-back");
    let path = root.join("config.toml");
    let mut editor = editor::Editor::read(path.clone()).unwrap();
    let before = editor.document.clone();
    assert!(editor.own().unwrap().get("appearance").is_none());
    let look: toml::Value = toml::from_str("gaps = 1").unwrap();
    editor.save("appearance", Some(look)).unwrap();
    assert_ne!(editor.document, before);
    editor.save("appearance", None).unwrap();
    assert!(editor.own().unwrap().get("appearance").is_none());
    assert_eq!(editor.document, before);
}

#[test]
fn shortcut_editor_preserves_layers_and_rejects_conflicts_and_stale_saves() {
    let root = config_tree("shortcuts");
    let path = root.join("config.toml");
    let base = "[bindings.commands]\n'Alt+F2'=['custom','--flag']\n[scratchpads.notes]\ncommand=['kitty']\napp_id='notes'\n";
    fs::write(&path, base).unwrap();
    let target = root.join("config.d/keybinds.toml");
    let mut editor = shortcuts::Editor::read(path.clone()).unwrap();
    let index = |id: &str| editor.rows.iter().position(|r| r.id == id).unwrap();
    let (focus, first, shell) = (
        index("focus-left"),
        index("Switch to workspace 1"),
        index("launcher"),
    );
    let mut stale = shortcuts::Editor::read(path.clone()).unwrap();
    editor.save(focus, vec!["Ctrl+Alt+f".into()]).unwrap();
    let saved = fs::read(&target).unwrap();
    assert!(editor.save(first, vec!["Alt+Control+f".into()]).is_err());
    assert!(editor.save(shell, vec!["Alt+F2".into()]).is_err());
    assert!(stale.save(first, vec![]).is_err());
    assert_eq!(fs::read(&target).unwrap(), saved);
    editor.save(shell, vec!["Super+space".into()]).unwrap();
    let sample = ["gtk-launch".to_string(), "sample.demo".into()];
    editor.bind(None, Some(("Super+F3", &sample))).unwrap();
    editor
        .bind(Some("Super+F3"), Some(("Super+F4", &sample)))
        .unwrap();
    assert!(editor.bind(None, Some(("Alt+F2", &sample))).is_err());
    editor
        .toggle_scratchpad("notes", &["Super+n".into()])
        .unwrap();
    editor.save(first, vec![]).unwrap();
    editor
        .save(focus, editor.rows[focus].defaults.clone())
        .unwrap();
    let read = shortcuts::Editor::read(path.clone()).unwrap();
    assert!(
        read.owned()
            && !read
                .commands
                .iter()
                .any(|(key, _)| key == "Super+F3" || key == "Super+space")
    );
    assert_eq!(
        read.commands
            .iter()
            .find(|(key, _)| key == "Super+F4")
            .unwrap()
            .1,
        sample
    );
    assert_eq!(read.scratchpads, [("Super+n".into(), "notes".into())]);
    assert_eq!(read.rows[focus].keys, ["Super+h", "Super+Left"]);
    assert!(read.rows[first].keys.is_empty());
    assert_eq!(read.rows[shell].keys, ["Super+space"]);
    let doc: toml::Value = toml::from_str(&fs::read_to_string(&target).unwrap()).unwrap();
    assert_eq!(
        doc["bindings"]["commands"]["Alt+F2"][1].as_str(),
        Some("--flag")
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), base);
    // One key, one job: whatever had it lets go of it, and keeps its other keys.
    let left = |k: &str| k == "Super+Left";
    editor
        .assign("Super+Left", left, Some(shortcuts::Job::Row(first)))
        .unwrap();
    assert_eq!(
        (&editor.rows[focus].keys[..], &editor.rows[first].keys[..]),
        (
            &["Super+h".to_string()][..],
            &["Super+Left".to_string()][..]
        )
    );
    editor
        .assign(
            "Super+Left",
            left,
            Some(shortcuts::Job::Run(sample.to_vec())),
        )
        .unwrap();
    assert!(
        editor.rows[first].keys.is_empty()
            && editor.commands.iter().any(|(key, _)| key == "Super+Left")
    );
    editor
        .assign(
            "Super+n",
            |k| k == "Super+n",
            Some(shortcuts::Job::Row(shell)),
        )
        .unwrap();
    assert!(editor.scratchpads.is_empty());
    assert_eq!(editor.rows[shell].keys, ["Super+n", "Super+space"]);
    editor.assign("Super+Left", left, None).unwrap();
    assert!(!editor.commands.iter().any(|(key, _)| key == "Super+Left"));
    fs::write(root.join("config.d/z.toml"), "[bindings]\n").unwrap();
    assert!(shortcuts::Editor::read(path.clone()).is_err());
    fs::remove_file(root.join("config.d/z.toml")).unwrap();
    let mut last = shortcuts::Editor::read(path).unwrap();
    last.release().unwrap();
    assert!(!target.exists() && last.commands.iter().any(|(key, _)| key == "Alt+F2"));
}

/// Write `source` and stamp it with a fixed past mtime, so two successive
/// edits are indistinguishable by timestamp.
fn write_backdated(path: &Path, source: &str) {
    fs::write(path, source).unwrap();
    let when = std::time::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(when)
        .unwrap();
}

fn watcher_at(root: &Path) -> ConfigWatcher {
    ConfigWatcher {
        path: root.join("config.toml"),
        sources: Vec::new(),
        document: toml::Value::Table(toml::Table::new()),
    }
}

#[test]
fn layout_names_round_trip_through_the_config_spelling() {
    // `name` is what the control socket reports and accepts, so it has to
    // stay the spelling serde reads back - including the underscore.
    for layout in [
        LayoutMode::Scrolling,
        LayoutMode::Dwindle,
        LayoutMode::MasterStack,
        LayoutMode::Monocle,
        LayoutMode::Floating,
    ] {
        let quoted = format!("\"{}\"", layout.name());
        assert_eq!(
            serde_json::from_str::<LayoutMode>(&quoted).unwrap(),
            layout,
            "{}",
            layout.name()
        );
    }
}

#[test]
fn merges_tables_and_replaces_arrays() {
    let mut base = toml::from_str::<toml::Value>(
        "[a]\nkept = 1\nreplaced = 2\n[a.deep]\nkept = 3\nreplaced = 4\nlist = [1, 2, 3]\n",
    )
    .unwrap();
    let overlay = toml::from_str::<toml::Value>(
        "[a]\nreplaced = 20\nadded = 30\n[a.deep]\nreplaced = 40\nlist = [9]\n",
    )
    .unwrap();
    merge(&mut base, overlay);

    let a = base.get("a").unwrap();
    assert_eq!(a.get("kept").unwrap().as_integer(), Some(1));
    assert_eq!(a.get("replaced").unwrap().as_integer(), Some(20));
    assert_eq!(a.get("added").unwrap().as_integer(), Some(30));
    let deep = a.get("deep").unwrap();
    assert_eq!(deep.get("kept").unwrap().as_integer(), Some(3));
    assert_eq!(deep.get("replaced").unwrap().as_integer(), Some(40));
    // Arrays are complete statements: the overlay's list wins outright
    // rather than appending to the three entries underneath it.
    assert_eq!(deep.get("list").unwrap().as_array().unwrap().len(), 1);
}

/// A nested table names its *parent* section. Writing only
/// `[bindings.workspace]` therefore hands the drop-in all of `[bindings]`,
/// and the flat keys in `config.toml` are gone - which is surprising enough
/// that docs/CONFIGURATION.md calls it out.
#[test]
fn a_nested_table_takes_over_its_whole_parent_section() {
    let root = Tree::new("overlay-nested");
    fs::create_dir_all(root.join(OVERLAY_DIR)).unwrap();
    fs::write(
        root.join("config.toml"),
        "[bindings]\ntoggle_overview = [\"Super+o\"]\n",
    )
    .unwrap();
    fs::write(
        root.join(OVERLAY_DIR).join("keys.toml"),
        "[bindings.workspace]\nprevious = [\"Super+bracketleft\"]\n",
    )
    .unwrap();

    let config = watcher_at(&root).reload().unwrap().unwrap();
    assert_eq!(
        pressed(&config, "Super+bracketleft"),
        Some(Action::PreviousWorkspace)
    );
    assert_eq!(pressed(&config, "Super+o"), None);
}

#[test]
fn the_last_drop_in_to_name_a_section_owns_it_whole() {
    let root = config_tree("overlay-order");
    // Neither drop-in carries `layout` or `bindings`; the compiled
    // fallback is the bottom layer under both.
    fs::write(
        root.join(OVERLAY_DIR).join("10-first.toml"),
        "[appearance]\ngaps = 40\ncorner_radius = 3\n",
    )
    .unwrap();
    fs::write(
        root.join(OVERLAY_DIR).join("20-second.toml"),
        "[appearance]\ngaps = 41\n",
    )
    .unwrap();

    let config = watcher_at(&root).reload().unwrap().unwrap();
    // Later filename wins the section ...
    assert_eq!(config.appearance.gaps, 41);
    // ... whole: the earlier drop-in's corner_radius goes with it, back to
    // the compiled default rather than lingering under the new owner.
    assert_eq!(config.appearance.corner_radius, 0);
    // A section nobody claimed is still config.toml's.
    assert_eq!(config.layout.scrolling.column_width, 0.6);
}

#[test]
fn a_drop_in_section_replaces_config_toml_rather_than_merging_into_it() {
    let root = config_tree("overlay-owns");
    // config.toml sets both halves of the section, as a hand-written one does.
    fs::write(
        root.join("config.toml"),
        EXAMPLE_CONFIG
            .edited("gaps = 15", "gaps = 40")
            .edited("focus_follows_mouse = false", "focus_follows_mouse = true")
            .edited(
                "center_focused_column = false",
                "center_focused_column = true",
            ),
    )
    .unwrap();
    // The drop-in claims [layout] while naming only the one key it has a
    // control for. Partial sections are legal because every field defaults.
    fs::write(
        root.join(OVERLAY_DIR).join("settings.toml"),
        "[layout]\ncolumn_width = 0.35\n",
    )
    .unwrap();

    let config = watcher_at(&root).reload().unwrap().unwrap();
    assert_eq!(config.layout.scrolling.column_width, 0.35);
    // The claimed section comes from the drop-in entirely: config.toml's
    // `center_focused_column` is inert, not merged underneath.
    assert!(!config.layout.scrolling.center_focused_column);
    // ... and the keys it never named fall back to the compiled defaults.
    assert_eq!(config.layout.enabled_layouts, default_enabled_layouts());
    // Sections the drop-in did not claim are untouched.
    assert_eq!(config.appearance.gaps, 40);
    assert!(config.input.focus_follows_mouse);
}

#[test]
fn watches_drop_ins_being_added_edited_and_removed() {
    let root = config_tree("overlay-watch");
    let drop_in = root.join(OVERLAY_DIR).join("settings.toml");
    let mut watcher = watcher_at(&root);
    assert_eq!(
        watcher.reload().unwrap().unwrap().appearance.gaps,
        15,
        "the default config alone"
    );
    assert!(watcher.reload().unwrap().is_none());

    // Added. The file count moved even though config.toml did not.
    fs::write(&drop_in, "[appearance]\ngaps = 40\n").unwrap();
    assert_eq!(watcher.reload().unwrap().unwrap().appearance.gaps, 40);

    // Edited.
    fs::write(&drop_in, "[appearance]\ngaps = 41\n").unwrap();
    assert_eq!(watcher.reload().unwrap().unwrap().appearance.gaps, 41);

    // Rewritten with identical bytes: a save that changed nothing must not
    // churn the compositor, even though the mtime moved.
    fs::write(&drop_in, "[appearance]\ngaps = 41\n").unwrap();
    assert!(watcher.reload().unwrap().is_none());

    // Removed - back to what config.toml says.
    fs::remove_file(&drop_in).unwrap();
    assert_eq!(watcher.reload().unwrap().unwrap().appearance.gaps, 15);
}

#[test]
fn a_broken_drop_in_names_itself_and_leaves_the_config_alone() {
    let root = config_tree("overlay-broken");
    let drop_in = root.join(OVERLAY_DIR).join("settings.toml");
    let mut watcher = watcher_at(&root);
    watcher.reload().unwrap().unwrap();

    fs::write(&drop_in, "[appearance]\ngaps = \"forty\"\n").unwrap();
    let error = watcher.reload().unwrap_err().to_string();
    assert!(error.contains("settings.toml"), "{error}");

    // The caller keeps the last good config, and a fixed file recovers
    // without needing config.toml to be touched.
    fs::write(&drop_in, "[appearance]\ngaps = 40\n").unwrap();
    assert_eq!(watcher.reload().unwrap().unwrap().appearance.gaps, 40);
}

#[test]
fn a_broken_config_toml_is_not_blamed_on_a_drop_in() {
    let root = config_tree("overlay-blame");
    let drop_in = root.join(OVERLAY_DIR).join("settings.toml");
    fs::write(&drop_in, "[input]\nfocus_follows_mouse = true\n").unwrap();
    let mut watcher = watcher_at(&root);
    watcher.reload().unwrap().unwrap();

    // A hand edit to config.toml that fails validation, not parsing.
    let config = root.join("config.toml");
    let text = fs::read_to_string(&config).unwrap();
    fs::write(&config, text.replace("gaps = 15", "gaps = 999")).unwrap();
    let error = watcher.reload().unwrap_err().to_string();
    assert!(
        error.contains("config.toml") && !error.contains("settings.toml"),
        "{error}"
    );

    // And the drop-in is named when it is the one at fault.
    fs::write(&config, text).unwrap();
    fs::write(&drop_in, "[appearance]\ngaps = 999\n").unwrap();
    let error = watcher.reload().unwrap_err().to_string();
    assert!(
        error.contains("settings.toml") && !error.contains("config.toml:"),
        "{error}"
    );
}

#[test]
fn a_rejected_drop_in_falls_back_to_config_toml_at_startup() {
    // The real failure this exists for: the settings UI wrote a focus ring
    // wider than the user's gaps, and dropping the whole config took
    // `autostart` with it - so the panel that would have shown the error
    // was the one thing that could not start.
    let root = config_tree("overlay-rejected");
    // A fragment, not a whole config: every layer merges over FALLBACK_CONFIG.
    fs::write(
        root.join("config.toml"),
        "[autostart]\ncommands = [[\"waybar\"]]\n",
    )
    .unwrap();
    let drop_in = root.join(OVERLAY_DIR).join("settings.toml");
    fs::write(&drop_in, "[appearance]\nfocus_ring_width = 17\n").unwrap();
    let mut watcher = watcher_at(&root);

    let error = watcher.reload().unwrap_err().to_string();
    assert!(error.contains("focus_ring_width"), "{error}");

    // config.toml alone still parses, autostart included, and that document
    // is what a settings tool is shown.
    let config = watcher.base_only().unwrap();
    assert_eq!(config.autostart, [["waybar"]]);
    assert_eq!(config.appearance.focus_ring_width, 2);
    // The rejected section never reaches the document a settings tool is shown.
    assert!(watcher.document().get("appearance").is_none());

    // Fixing the drop-in recovers the full merge, with config.toml untouched.
    fs::write(&drop_in, "[appearance]\ngaps = 40\nfocus_ring_width = 3\n").unwrap();
    let config = watcher.reload().unwrap().unwrap();
    assert_eq!(config.appearance.focus_ring_width, 3);
    assert_eq!(config.autostart, [["waybar"]]);
}

#[test]
fn creates_default_without_overwriting() {
    let root = Tree::new("config-test");
    let path = root.join("rougarou/config.toml");

    create_default(&path).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), first_run_config());
    // Not in the fallback either: many a config has Super+m for something else.
    let maximizes = |text: &str| {
        parse(text)
            .unwrap()
            .bindings
            .iter()
            .any(|(_, action)| *action == Action::ToggleMaximize)
    };
    assert!(maximizes(&first_run_config()) && !maximizes(FALLBACK_CONFIG));
    // New windows get the look, and those of a config that is there already do not.
    let look = parse(&first_run_config()).unwrap().appearance;
    assert!(look.blur_enabled() && look.shadow_enabled() && look.gaps == 15);
    assert!(!first_run_config().contains("built-in fallback"));
    assert_eq!(parse(FALLBACK_CONFIG).unwrap().appearance.gaps, 4);
    // Every first-run key is the default of a shortcut Settings knows, and only a first run has them.
    let bound = |path: &Path| {
        let rows = shortcuts::Editor::read(path.into()).unwrap().rows;
        rows.into_iter()
            .filter(|r| r.message.is_some() && !r.keys.is_empty())
            .map(|r| {
                assert_eq!(r.keys, r.defaults);
                (r.keys[0].clone(), r.message.unwrap())
            })
            .collect::<BTreeMap<_, _>>()
    };
    assert_eq!(
        bound(&path),
        FIRST_RUN_KEYS
            .iter()
            .map(|(key, message)| (key.to_string(), *message))
            .collect()
    );
    fs::write(
        &path,
        "[bindings]\ntoggle_overview = [\"Super+d\", \"Print\"]\n",
    )
    .unwrap();
    assert!(bound(&path).is_empty());

    fs::write(&path, "custom = true").unwrap();
    create_default(&path).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "custom = true");
}

#[test]
fn reloads_only_changed_valid_config() {
    let root = Tree::new("reload-test");
    let path = root.join("config.toml");
    fs::create_dir_all(&root).unwrap();
    let with_monitors = format!("{EXAMPLE_CONFIG}{MONITORS}");
    fs::write(&path, &with_monitors).unwrap();

    let mut watcher = ConfigWatcher {
        path: path.clone(),
        sources: vec![with_monitors.clone()],
        document: toml::Value::Table(toml::Table::new()),
    };
    assert!(watcher.reload().unwrap().is_none());

    // An edit that does not move the file's mtime forward must still be
    // seen: the gate is the file's content, not its timestamp. Both writes
    // below land on the same backdated mtime with the layer count
    // unchanged, which is precisely what a timestamp gate calls "no change".
    write_backdated(&path, &with_monitors.edited("gaps = 15", "gaps = 16"));
    assert!(watcher.reload().unwrap().is_some());
    write_backdated(&path, &with_monitors);
    assert!(watcher.reload().unwrap().is_some());

    let changed = with_monitors
        .edited("column_width = 0.6", "column_width = 0.7")
        .edited("resolution = [2560, 1440]", "resolution = [1920, 1080]")
        .edited(
            "# \"Super+d\" = [\"fuzzel\"]",
            "\"Super+d\" = [\"fuzzel\"]",
        )
        .edited(
            "commands = [\n  # [\"swaybg\", \"-i\", \"/absolute/path/to/wallpaper.png\", \"-m\", \"fill\"],\n  # [\"waybar\"],\n]",
            "commands = [[\"waybar\"]]",
        );
    fs::write(&path, changed).unwrap();
    let updated = watcher.reload().unwrap().unwrap();
    let mut active = parse(&with_monitors).unwrap();
    assert!(active.apply_runtime(updated));
    assert_eq!(active.layout.scrolling.column_width, 0.7);
    assert_eq!(active.monitors[0].resolution, Some([1920, 1080]));
    assert!(active.autostart.is_empty());
    assert!(
        active
            .binding_commands
            .iter()
            .any(|command| command[0] == "fuzzel")
    );

    let updated =
        parse(&with_monitors.edited(CLIPBOARD, "clipboard_clients = [\"wl-paste\"]\n")).unwrap();
    assert!(active.apply_runtime(updated));
    assert_eq!(active.security, SecurityConfig::default());

    // Turning primary selection off reaches the running config without a
    // restart; `Rougarou::set_middle_click_paste` carries it to the global.
    let updated =
        parse(&with_monitors.edited("middle_click_paste = true", "middle_click_paste = false"))
            .unwrap();
    assert!(!active.apply_runtime(updated));
    assert!(!active.input.middle_click_paste);
    let updated = parse(&with_monitors).unwrap();
    assert!(!active.apply_runtime(updated));
    assert!(active.input.middle_click_paste);

    let updated =
        parse(&with_monitors.edited("focus_follows_mouse = false", "focus_follows_mouse = true"))
            .unwrap();
    assert!(!active.apply_runtime(updated));
    assert!(active.input.focus_follows_mouse);

    let updated = parse(&format!(
        "{with_monitors}\n[theme]\ncursor_theme = \"Breeze\"\n"
    ))
    .unwrap();
    assert!(!active.apply_runtime(updated));
    assert_eq!(active.theme.cursor_theme.as_deref(), Some("Breeze"));

    let updated = parse(&format!(
        "{with_monitors}\n[theme]\nicon_theme = \"Papirus\"\ngtk_theme = \"Breeze\"\n"
    ))
    .unwrap();
    assert!(!active.apply_runtime(updated));
    assert_eq!(active.theme.icon_theme.as_deref(), Some("Papirus"));
    assert_eq!(active.theme.gtk_theme.as_deref(), Some("Breeze"));

    let updated = parse(&format!(
        "{with_monitors}\n[theme]\nqt_style = \"Fusion\"\n"
    ))
    .unwrap();
    assert!(active.apply_runtime(updated));
    assert_eq!(active.theme.qt_style, None);

    let updated = parse(&format!("{with_monitors}\n[theme]\nfont = \"Sans 12\"\n")).unwrap();
    assert!(active.apply_runtime(updated));
    assert_eq!(active.theme.font, None);

    let updated = parse(&format!(
        "{with_monitors}\n[theme]\ntitlebar_font = \"Inter\"\n"
    ))
    .unwrap();
    assert!(!active.apply_runtime(updated));
    assert_eq!(active.theme.titlebar_font.as_deref(), Some("Inter"));

    fs::write(&path, "not toml").unwrap();
    assert!(watcher.reload().is_err());
    assert!(watcher.reload().unwrap().is_none());

    fs::write(&path, &with_monitors).unwrap();
    assert!(watcher.reload().unwrap().is_some());
}

#[test]
fn reloads_live_monitor_fields_but_preserves_restart_only_fields() {
    let source = format!("{EXAMPLE_CONFIG}{MONITORS}");
    let mut active = parse(&source).unwrap();
    let updated = parse(&format!(
        "{EXAMPLE_CONFIG}{}",
        MONITORS
            .replacen("resolution = [2560, 1440]", "resolution = [1920, 1080]", 1)
            .replacen("refresh = 120.0", "refresh = 144.0", 1)
            .replacen("scale = 1.0", "scale = 1.25", 1)
            .replacen("transform = \"normal\"", "transform = \"90\"", 1)
    ))
    .unwrap();

    assert!(!active.apply_runtime(updated));
    assert_eq!(active.monitors[0].resolution, Some([1920, 1080]));
    assert_eq!(active.monitors[0].refresh, Some(144.0));
    assert_eq!(active.monitors[0].scale, 1.25);
    assert_eq!(active.monitors[0].transform, Transform::_90);

    let updated = parse(&format!(
        "{EXAMPLE_CONFIG}{}",
        MONITORS.replacen("position = [0, 0]", "position = [100, 0]", 1)
    ))
    .unwrap();
    assert!(!active.apply_runtime(updated));
    assert_eq!(active.monitors[0].position, Some([100, 0]));
    assert_eq!(active.monitors[0].scale, 1.0);
    assert_eq!(active.monitors[0].transform, Transform::Normal);

    let updated = parse(&format!(
        "{EXAMPLE_CONFIG}{}",
        MONITORS.replacen("vrr = \"automatic\"", "vrr = \"always\"", 1)
    ))
    .unwrap();
    assert!(active.apply_runtime(updated));
    assert_eq!(active.monitors[0].vrr, VrrPolicy::Automatic);
}

#[test]
fn scratchpads_cannot_share_a_window_id_in_another_spelling() {
    let pads = |id: &str| {
        format!(
            "[scratchpads.a]\ncommand=['a']\napp_id='Discord'\nautostart=true\n[scratchpads.b]\ncommand=['b']\napp_id='{id}'\n"
        )
    };
    let config = parse(&pads("steam")).unwrap();
    assert!(
        config.scratchpads[0].autostart
            && !config.scratchpads[1].autostart
            && !config.scratchpads[0].hide_on_focus_loss
    );
    assert!(
        parse(&pads("discord"))
            .unwrap_err()
            .contains("more than once")
    );
}

#[test]
fn parses_and_validates_scratchpads() {
    let source = format!(
        "{}\n[scratchpads.term]\ncommand = [\"kitty\", \"--class\", \"rougarou-term\"]\napp_id = \"rougarou-term\"\nedge = \"bottom\"\nsize = [70, 55]\nposition = [15, 20]\nmargin = 12\n",
        EXAMPLE_CONFIG.edited(
            "# \"Super+grave\" = \"terminal\"",
            "\"Super+grave\" = \"term\""
        )
    );
    let config = parse(&source).unwrap();
    assert_eq!(config.scratchpads.len(), 1);
    assert_eq!(config.scratchpads[0].edge, ScratchpadEdge::Bottom);
    assert_eq!(config.scratchpads[0].size, [70.0, 55.0]);
    assert_eq!(config.scratchpads[0].position, Some([15.0, 20.0]));
    assert_eq!(
        pressed(&config, "Super+grave"),
        Some(Action::ToggleScratchpad(0))
    );

    let invalid = source.edited("size = [70, 55]", "size = [101, 55]");
    assert!(parse(&invalid).unwrap_err().contains("between 1 and 100"));
}

#[test]
fn shortcuts_editor_rejects_short_workspace_arrays_without_panicking() {
    let dir = crate::dirs::Tree::new("short-bindings");
    let path = dir.join("config.toml");
    std::fs::write(&path, "[bindings.workspace]\nswitch = [[\"Super+1\"]]\n").unwrap();
    assert!(shortcuts::Editor::read(path).is_err());
}

#[test]
fn atomic_editor_write_recovers_from_stale_temp_files() {
    let dir = crate::dirs::Tree::new("atomic-write");
    let target = dir.join("shell.toml");
    let pid = std::process::id();
    for seq in 0..3 {
        std::fs::write(dir.join(format!(".shell.toml.tmp-{pid}-{seq}")), "stale").unwrap();
    }
    editor::write(&target, "a = 1\n").unwrap();
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "a = 1\n");
}

#[test]
fn settings_show_values_as_they_were_written() {
    let doc: toml::Value = toml::from_str(
        "[appearance]\nopacity = 0.9\nshadow_color = \"#aB1234\"\nshadow_opacity = 0.0\n",
    )
    .unwrap();
    let shown = editor::effective(&doc).unwrap();
    let appearance = &shown["appearance"];
    assert_eq!(appearance["opacity"].as_float(), Some(0.9));
    assert_eq!(appearance["shadow_color"].as_str(), Some("#aB1234"));
    assert_eq!(appearance["titlebar_color"].as_str(), Some("#1f1f24"));
}

#[test]
fn window_rules_read_words_and_prefer_exact_names() {
    let config =
        parse("[window_rules]\nFirefox = \"3\"\n\"steam*\" = \"DP-2 5 floating\"\nsteam_app_1 = \"fullscreen\"\n")
            .unwrap();
    assert_eq!(config.window_rule("firefox").unwrap().workspace, Some(2));
    let steam = config.window_rule("Steam").unwrap();
    assert_eq!(steam.monitor.as_deref(), Some("DP-2"));
    assert_eq!((steam.workspace, steam.floating), (Some(4), Some(true)));
    assert!(config.window_rule("steam_app_1").unwrap().fullscreen);
    assert!(config.window_rule("kitty").is_none());
    for wrong in ["10", "0", "flaoting"] {
        assert!(
            parse(&format!("[window_rules]\nfoot = \"{wrong}\"\n"))
                .unwrap_err()
                .contains("window_rules.foot")
        );
    }
}

#[test]
fn keys_and_sections_are_saved_together_or_not_at_all() {
    let root = config_tree("together");
    let path = root.join("config.toml");
    let [keys, shell] = ["keybinds.toml", "shell.toml"].map(|name| root.join(OVERLAY_DIR).join(name));
    let mut editor = editor::Editor::read(path.clone()).unwrap();
    let of = |text: &str| Some(toml::from_str::<toml::Value>(text).unwrap());
    let change = |keys, pads| [(vec!["bindings".into()], keys), (vec!["scratchpads".into()], pads)];
    let bound = || of("[scratchpads]\n'Super+F9'='notes'");
    let notes = || of("[notes]\ncommand=['foot']\napp_id='notes'");
    // The key needs the scratchpad, which is in the other file.
    assert!(editor.change(&change(bound(), None)).is_err());
    assert!(!keys.exists() && !shell.exists());
    editor.change(&change(bound(), notes())).unwrap();
    assert!(editor.own().unwrap()["bindings"]["scratchpads"].get("Super+F9").is_some());
    assert!(editor.base().unwrap()["bindings"]["scratchpads"].get("Super+F9").is_none());
    editor.change(&change(None, None)).unwrap();
    assert!(!keys.exists());
}

#[test]
fn portable_bindings_say_the_same() {
    let all = shortcuts::portable(&fallback_document()["bindings"]).unwrap();
    assert!(all.get("focus_left").is_none() && all["commands"].get("Super+Return").is_some(), "{all}");
    let mine = toml::from_str("close_window=['Super+w']\n[commands]\n'Super+s'=['/opt/bin/rougarou','msg','status']\n'Super+a'=['/opt/rougarou','--nested']").unwrap();
    let short = shortcuts::portable(&mine).unwrap();
    assert_eq!(short["commands"]["Super+s"][0].as_str(), Some("rougarou"));
    assert_eq!(short["commands"]["Super+a"][0].as_str(), Some("/opt/rougarou"));
    assert_eq!(short["close_window"][0].as_str(), Some("Super+w"));
    assert_eq!(short, shortcuts::portable(&short).unwrap());
}
