use super::*;

#[test]
fn recorder_ignores_modifiers_and_preserves_shifted_number_keys() {
    let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
    let map = xkb::Keymap::new_from_names(
        &context,
        "",
        "",
        "us",
        "",
        None,
        xkb::KEYMAP_COMPILE_NO_FLAGS,
    )
    .unwrap();
    let mut state = xkb::State::new(&map);
    for key in ["LWIN", "LFSH"] {
        let code = map.key_by_name(key).unwrap();
        state.update_key(code, xkb::KeyDirection::Down);
        assert_eq!(chord(&state, code), None);
    }
    assert_eq!(
        chord(&state, map.key_by_name("AE01").unwrap()).as_deref(),
        Some("Super+Shift+1")
    );
    let map = xkb::Keymap::new_from_names(
        &context,
        "",
        "",
        "ru,us",
        "",
        None,
        xkb::KEYMAP_COMPILE_NO_FLAGS,
    )
    .unwrap();
    let state = xkb::State::new(&map);
    assert_eq!(
        chord(&state, map.key_by_name("AD01").unwrap()).as_deref(),
        Some("q")
    );
}

#[test]
fn resize_edges_leave_controls_and_header_draggable_area_clear() {
    for (x, y, expected) in [
        (1, 1, ResizeEdge::TopLeft),
        (300, 1, ResizeEdge::Top),
        (639, 1, ResizeEdge::TopRight),
        (638, 210, ResizeEdge::Right),
        (639, 399, ResizeEdge::BottomRight),
        (220, 397, ResizeEdge::Bottom),
        (2, 397, ResizeEdge::BottomLeft),
        (3, 180, ResizeEdge::Left),
    ] {
        assert_eq!(edge(x, y, 640, 400).unwrap().0, expected);
    }
    assert!(edge(80, 20, 640, 400).is_none());
    assert!(edge(610, 23, 640, 400).is_none());
}

#[test]
fn the_window_opens_at_two_thirds_of_the_display() {
    assert_eq!(initial_size(None), (1280, 600));
    assert_eq!(initial_size(Some((2560, 1440))), (1538, 950));
    assert_eq!(initial_size(Some((1080, 1920))), (1020, 1650));
    assert_eq!(initial_size(Some((800, 480))), (800, 480));
}

fn page() -> (Page, Settings) {
    let of = |text: &str| toml::from_str::<Toml>(text).unwrap();
    let user = of(
        "theme.builtin='Tokyo-Night'\n[bar.default.monitor.DP-1]\nthickness=20\n[[bar.default.capsule_group]]\nid='g'\nmembers=['cpu','ram']\n[bar.default]\nend=['group:g','session']\n[bar_presets]\n'Side.bar'.settings.position='left'\nEmpty={}",
    );
    let paw = crate::config::editor::Editor::sample(of(
        "[scratchpads.notes]\ncommand=['kitty']\napp_id='notes'",
    ));
    let settings = Settings::from_values(&user).unwrap();
    let outputs = ["DP-1", "DP-2"]
        .iter()
        .enumerate()
        .map(|(i, name)| Output {
            now: None,
            inches: 0.,
            maker: String::new(),
            model: String::new(),
            name: name.to_string(),
            area: [1920 * i as i64, 0, 1920, 1080],
            modes: vec![([1920, 1080], 60.)],
        })
        .collect();
    let mut page = Page {
        store: Store::new(of(""), user, Some(paw)),
        outputs,
        keys: Some(crate::config::shortcuts::Editor::preview()),
        page: "appearance".into(),
        ..Page::default()
    };
    page.rebuild();
    (page, settings)
}

fn draw(page: &Page, settings: &Settings, (w, h): (i32, i32)) -> Vec<ui::Hit> {
    let mut data = vec![0; (w * h * 4) as usize];
    let mut hits = vec![];
    Canvas::paint(&mut data, w, h, 1., |c| {
        page.draw(
            &mut View {
                c,
                settings,
                pointer: Some((500., 300.)),
                hits: &mut hits,
            },
            f64::from(w),
            f64::from(h),
        )
    });
    hits
}

#[test]
fn previews_show_the_primary_monitor_or_the_one_picked() {
    let (mut page, settings) = page();
    assert_eq!(page.previewed().unwrap().name, "DP-1");
    let paw = |name: &str| {
        let text = format!("[[monitors]]\nconnector='{name}'\nfocus_at_startup=true");
        Some(crate::config::editor::Editor::sample(toml::from_str(&text).unwrap()))
    };
    let empty = || Toml::Table(Default::default());
    page.store = Store::new(empty(), empty(), paw("DP-2"));
    assert_eq!(page.previewed().unwrap().name, "DP-2");
    page.store = Store::new(empty(), empty(), paw("DP-9"));
    assert_eq!(page.previewed().unwrap().name, "DP-1", "it is not connected");
    page.run(Act::Preview("DP-2".into()));
    assert_eq!(page.previewed().unwrap().name, "DP-2");
    let offers = |page: &Page| {
        draw(page, &settings, (1152, 900))
            .iter()
            .filter(|hit| {
                matches!(&hit.action, Action::Settings(Act::Ask(popups::Ask::Menu { items, .. }))
                    if items.iter().map(|i| i.value.as_str()).eq(["DP-1", "DP-2"]))
            })
            .count()
    };
    page.go("security");
    assert_eq!(offers(&page), 1);
    page.outputs.truncate(1);
    assert_eq!(offers(&page), 0, "there is nothing to pick");
}

#[test]
fn switching_pages_keeps_targets_in_place_and_respects_disabled_motion() {
    let (mut page, mut settings) = page();
    page.run(Act::Page("services".into()));
    let targets = |settings: &Settings| {
        draw(&page, settings, (1020, 500))
            .iter()
            .map(ui::Hit::rect)
            .collect::<Vec<_>>()
    };
    settings.animations = true;
    settings.animation_speed = 0.1;
    assert!(page.progress(&settings) < 1.);
    // The first layout determines whether the scrollbar needs space.
    draw(&page, &settings, (1020, 500));
    let during = targets(&settings);
    settings.animations = false;
    assert_eq!(page.progress(&settings), 1.);
    assert_eq!(during, targets(&settings));
}

#[test]
fn settings_navigation_fits_small_windows_and_scaled_displays() {
    let (mut page, mut settings) = page();
    for (w, h, scale) in [
        (800, 480, 1.),
        (1020, 500, 1.25),
        (1366, 768, 1.5),
        (1920, 1080, 2.),
        (2560, 1080, 1.),
    ] {
        settings.light = scale > 1.;
        for name in ["appearance", keys::PAGE] {
            page.go(name);
            page.confirm = Some("page".into());
            let (pw, ph) = ((w as f64 * scale) as i32, (h as f64 * scale) as i32);
            let mut data = vec![0; (pw * ph * 4) as usize];
            let mut hits = vec![];
            Canvas::paint(&mut data, pw, ph, scale, |c| {
                page.draw(
                    &mut View {
                        c,
                        settings: &settings,
                        pointer: None,
                        hits: &mut hits,
                    },
                    w.into(),
                    h.into(),
                )
            });
            assert!(hits.iter().any(
                |hit| matches!(&hit.action, Action::Settings(Act::Page(p)) if p == name)
                    && hit.h == 32
            ));
            assert!(
                hits.iter()
                    .any(|hit| matches!(hit.action, Action::Settings(Act::ChangedOnly)))
            );
            if name == keys::PAGE {
                assert!(
                    hits.iter()
                        .any(|hit| matches!(hit.action, Action::Settings(Act::MapKey(..))))
                );
            }
            hits.retain(|hit| matches!(hit.action, Action::Settings(Act::Page(_) | Act::Layer(_) | Act::MapKey(..) | Act::More(_) | Act::Close | Act::ChangedOnly | Act::Focus(_)))
                || matches!(&hit.action, Action::Settings(Act::Confirm(id, _)) if id == "page")
                || matches!(&hit.action, Action::Settings(Act::Set(changes)) if changes.iter().any(|(path, _)| path.last().is_some_and(|key| key == "settings_show_advanced"))));
            ui::assert_separate(&hits, w, h);
        }
    }
}

#[test]
fn every_page_and_popup_draws_with_its_controls_in_the_window() {
    let (mut page, settings) = page();
    let mut saved = page
        .store
        .saved_with("shell.settings_show_advanced", true.into());
    saved = {
        page.store = saved;
        page.store
            .saved_with("shell.settings_expand_all_groups", true.into())
    };
    page.store = saved;
    page.rebuild();
    let pages: Vec<_> = page
        .nav
        .iter()
        .filter(|n| matches!(n.level, 1 | 2))
        .map(|n| n.page.clone())
        .collect();
    assert!(pages.contains(&"bar:default/DP-1".to_string()));
    let mut asked = 0;
    for name in &pages {
        page.go(name);
        page.scroll = 0.;
        loop {
            let hits = draw(&page, &settings, (1020, 500));
            for hit in &hits {
                let [x, y, w, h] = hit.rect();
                assert!(
                    x >= 0. && y >= 0. && x + w <= 1020. && y + h <= 500.,
                    "{name}: {:?}",
                    hit.rect()
                );
                // Whatever opens over the page must draw too.
                if let Action::Settings(
                    act @ (Act::Ask(_)
                    | Act::Edit(..)
                    | Act::EditGroup(..)
                    | Act::AddWidget(_)
                    | Act::NewMonitor(_)
                    | Act::More(_)),
                ) = &hit.action
                {
                    page.run(act.clone());
                    let over = draw(&page, &settings, (1020, 500));
                    assert!(
                        over.iter()
                            .any(|h| matches!(h.action, Action::Settings(Act::Dismiss)))
                            && page.asks.len() == 1
                    );
                    page.run(Act::Dismiss);
                    asked += 1;
                }
            }
            let limit = page.limits.borrow()[0];
            if page.scroll >= limit {
                break;
            }
            page.scroll = (page.scroll + 340.).min(limit);
        }
    }
    assert!(asked > 60, "{asked}");
    page.query = "gap".into();
    assert!(
        page.shown()
            .iter()
            .any(|r| r.path.join(".") == "rougarou.appearance.gaps")
    );
    draw(&page, &settings, (1538, 950));
    // Narrow Settings windows must not panic on range sliders or preview panels.
    for tab in ["launcher", "panels", "system"] {
        page.go(tab);
        draw(&page, &settings, (300, 500));
    }
}

#[test]
fn widget_lanes_keep_all_three_add_buttons_in_reach() {
    let (mut page, settings) = page();
    page.go("bar:default");
    for w in [460, 1020] {
        let mut hits = vec![];
        let mut data = vec![0; (w * 1200 * 4) as usize];
        Canvas::paint(&mut data, w, 1200, 1., |c| {
            let end = page.lanes(
                &mut View {
                    c,
                    settings: &settings,
                    pointer: None,
                    hits: &mut hits,
                },
                &vec![],
                0.,
                0.,
                w.into(),
            );
            assert!(end <= 1200.);
        });
        hits.retain(|h| matches!(h.action, Action::Settings(Act::AddWidget(_))));
        assert_eq!(hits.len(), 3);
        ui::assert_separate(&hits, w, 1200);
        assert!(hits.windows(2).all(|pair| if w == 460 {
            pair[0].y < pair[1].y
        } else {
            pair[0].x < pair[1].x
        }));
    }
}

#[test]
fn search_keeps_the_selected_action_and_its_description_visible() {
    let (mut page, settings) = page();
    let items = (0..20)
        .map(|i| popups::Item {
            note: "A description".into(),
            ..popups::Item::new(&i.to_string(), "Action")
        })
        .collect();
    page.ask(Ask::search(
        "Actions",
        items,
        "0",
        Rc::new(|_| Act::Nothing),
    ));
    draw(&page, &settings, (800, 480));
    for _ in 0..12 {
        page.popup_key(xkb::Keysym::Down, "");
    }
    let hits = draw(&page, &settings, (800, 480));
    assert!(hits.iter().any(
        |h| matches!(&h.action, Action::Settings(Act::Pick(value)) if value == "12") && h.h >= 60
    ));
}

#[test]
fn pickers_and_new_entries_keep_what_was_typed() {
    let (mut page, settings) = page();
    let seen = Rc::new(RefCell::new(String::new()));
    let into = seen.clone();
    let pick: popups::Pick = Rc::new(move |t| {
        *into.borrow_mut() = t.into();
        Act::Nothing
    });
    // Apply was drawn before the code was typed, and still takes the new colour.
    page.ask(Ask::color(0xff00_0000, pick.clone()));
    let hits = draw(&page, &settings, (1020, 500));
    let apply = hits
        .into_iter()
        .find_map(|h| match h.action {
            Action::Settings(a @ Act::Pick(_)) => Some(a),
            _ => None,
        })
        .unwrap();
    page.run(Act::Hex("#12ab34".into()));
    page.run(apply);
    assert_eq!(*seen.borrow(), "#12ab34");
    page.ask(Ask::glyphs("bell", pick));
    page.popup_key(xkb::Keysym::Right, "");
    page.popup_key(xkb::Keysym::Return, "");
    assert!(seen.borrow().starts_with("bell-") && page.asks.is_empty());
    // A filter that looks for nothing is not added, and an open menu leaves its editor in place.
    page.run(Act::Edit(store::path("notification.filter"), None));
    assert!(page.run(Act::Add).is_none() && page.store.draft.is_some());
    page.run(Act::Dismiss);
    page.run(Act::Edit(store::path("idle.behavior"), None));
    let menu = draw(&page, &settings, (1020, 700))
        .into_iter()
        .find_map(|h| match h.action {
            Action::Settings(a @ Act::Ask(_)) => Some(a),
            _ => None,
        })
        .unwrap();
    page.run(menu);
    page.run(Act::Pick("suspend".into()));
    assert_eq!(
        (
            page.asks.len(),
            page.store.draft.as_ref().unwrap().table["action"].as_str()
        ),
        (1, Some("suspend"))
    );
    page.recording = Some((
        Record::Setting(vec!["#".into(), "shortcut".into()], String::new()),
        None,
    ));
    page.recorded("Ctrl+l".into());
    assert_eq!(
        page.store.draft.as_ref().unwrap().table["shortcut"].as_str(),
        Some("Ctrl+l")
    );
}

#[test]
fn typing_sliding_and_recording_reach_the_right_setting() {
    let (mut page, _) = page();
    let path = store::path("dock.icon_size");
    page.focus = Some(Field {
        id: "x".into(),
        text: "héllo".into(),
        cursor: 6,
        start: String::new(),
        commit: Rc::new(|_| Act::Nothing),
    });
    for key in [
        xkb::Keysym::Left,
        xkb::Keysym::Left,
        xkb::Keysym::Left,
        xkb::Keysym::BackSpace,
    ] {
        assert!(page.edit(key, ""));
    }
    assert!(page.edit(xkb::Keysym::e, "e"));
    assert_eq!(page.focus.as_ref().unwrap().text, "hello");
    let slide = Slide {
        path: path.clone(),
        high: None,
        item: None,
        left: 100.,
        wide: 184.,
        min: 0.,
        max: 90.,
        step: 1.,
        int: true,
        floor: f64::MIN,
    };
    page.grip(slide.clone(), 192.);
    assert_eq!(page.store.get(&path), Some(45.into()));
    page.slide_to(9999.);
    assert_eq!(page.store.get(&path), Some(90.into()));
    let widths = store::path("rougarou.layout.scrolling.preset_column_widths");
    page.grip(
        Slide {
            path: widths.clone(),
            item: Some(1),
            left: 0.,
            wide: 104.,
            max: 1.,
            step: 0.01,
            int: false,
            floor: 0.1,
            ..slide.clone()
        },
        27.,
    );
    let list = page.store.list(&widths);
    assert_eq!((list.len(), store::number(&list[1])), (3, Some(0.25)));
    page.slide_to(-50.);
    assert_eq!(store::number(&page.store.list(&widths)[1]), Some(0.1));
    // A range moves its nearer end, which stops at the other.
    let (low, high) = (
        store::path("system.monitor.cpu_usage_activity_threshold"),
        store::path("system.monitor.cpu_usage_critical_threshold"),
    );
    let top = store::number(&page.store.get(&high).unwrap()).unwrap();
    let range = Slide {
        path: low.clone(),
        high: Some(high.clone()),
        min: 0.,
        max: 100.,
        int: false,
        ..slide
    };
    page.store.live = None;
    page.grip(range.clone(), 100.);
    page.slide_to(9999.);
    assert_eq!(page.store.live, Some((low, top.into())));
    page.store.live = None;
    page.grip(range, 284.);
    assert_eq!(page.store.live, Some((high, 100.0.into())));
    page.store.live = None;
    page.run(Act::Step {
        path: path.clone(),
        from: 5,
        by: 1,
        min: 0,
        max: 7,
    });
    page.hold.as_mut().unwrap().1 = Instant::now();
    assert!(page.poll() && !page.poll());
    assert_eq!(page.store.get(&path), Some(7.into()));
    page.run(Act::Confirm("a".into(), Rc::new(Act::Fail("ran".into()))));
    assert!(page.notice.is_none() && page.confirm.is_some());
    page.run(Act::Confirm("a".into(), Rc::new(Act::Fail("ran".into()))));
    assert!(page.notice.is_some());
}

#[test]
fn names_from_outside_open_their_page() {
    let (page, _) = page();
    for name in [
        "bar",
        "dock",
        "themes",
        "wallpapers",
        "shortcuts",
        "shell-shortcuts",
        "templates",
        "control-center",
        "osd",
        "location",
        "services",
        "hooks",
        "rougarou",
        "rougarou-displays",
        "scratchpads",
        "media",
        "machine",
        "keyboard",
        "power",
        "launcher",
    ] {
        let (to, group) = target(name, "default").unwrap();
        assert!(page.nav.iter().any(|n| n.page == to), "{name}");
        if let Some(group) = group {
            assert!(
                looks::TABS.iter().any(|t| t.0 == group)
                    || page.rows.iter().any(|r| page::key(r) == group),
                "{name} {group}"
            );
        }
    }
}

#[test]
fn scratchpads_draw_whether_there_are_none_or_many() {
    let (mut page, settings) = page();
    let many: String = (0..12)
        .map(|i| {
            format!(
                "[scratchpads.\"Pad {i}\"]\ncommand=['a{i}']\napp_id='a{i}'\nedge='{}'\n",
                ["top", "bottom", "left", "right"][i % 4]
            )
        })
        .collect();
    for (text, count) in [
        ("", 0),
        (
            "[scratchpads.one]\ncommand=['a']\napp_id='a'\nsize=[100,100]\nposition=[0,0]",
            1,
        ),
        (many.as_str(), 12),
    ] {
        page.store = Store::new(
            toml::from_str("").unwrap(),
            toml::from_str("").unwrap(),
            Some(crate::config::editor::Editor::sample(
                toml::from_str(text).unwrap(),
            )),
        );
        page.rebuild();
        page.go(pads::PAGE);
        let mut groups: Vec<_> = page
            .rows
            .iter()
            .filter(|r| r.page == pads::PAGE)
            .map(page::key)
            .collect();
        groups.dedup();
        assert_eq!(groups.len(), count + 1);
        for (group, size) in groups
            .iter()
            .flat_map(|g| [(700, 500), (1152, 900), (2200, 1200)].map(|size| (g, size)))
        {
            page.run(Act::Tab(group.clone()));
            page.scroll = 0.;
            let hits = draw(&page, &settings, size);
            for hit in &hits {
                let [x, y, w, h] = hit.rect();
                assert!(
                    x >= 0. && y >= 0. && x + w <= size.0.into() && y + h <= size.1.into(),
                    "{group} {size:?} {:?}",
                    hit.rect()
                );
            }
            let grabs = hits
                .iter()
                .filter(|h| matches!(&h.action, Action::Settings(Act::Grab(g)) if g.pad.is_some()))
                .count();
            assert_eq!(grabs, if count == 0 { 0 } else { 2 }, "{group} {size:?}");
        }
    }
}

#[test]
fn the_keyboard_map_leads_to_the_shortcut() {
    let (mut page, settings) = page();
    page.go(keys::PAGE);
    let chords = |page: &Page| {
        draw(page, &settings, (1020, 900))
            .into_iter()
            .filter_map(|h| match h.action {
                Action::Settings(Act::MapKey(chord, _)) => Some(chord),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let editor = page.keys.as_ref().unwrap();
    let close = editor
        .rows
        .iter()
        .position(|e| e.id == "close-window")
        .unwrap();
    let chord = editor.rows[close].keys[0].clone();
    assert!(chords(&page).contains(&chord));
    // A key in use shows its shortcut below the keyboard, which stays in reach, and leads to it in the list.
    page.run(Act::MapKey(chord.clone(), 0));
    assert!(!page.covered() && chords(&page).contains(&chord));
    let hits: Vec<_> = draw(&page, &settings, (1020, 900))
        .into_iter()
        .filter_map(|h| match h.action {
            Action::Settings(act) => Some(act),
            _ => None,
        })
        .collect();
    assert!(
        hits.iter()
            .any(|a| matches!(a, Act::MapTo(c, None) if *c == chord))
    );
    assert!(hits.iter().any(
        |a| matches!(a, Act::MapMove(Record::Shortcut(i, old)) if *i == close && *old == chord)
    ));
    assert!(
        matches!(page.asks[0].pick(&close.to_string()), Act::MapTo(c, Some(i)) if c == chord && i == close)
    );
    let Some(Act::Reveal(group, row)) = hits.iter().find(|a| matches!(a, Act::Reveal(..))).cloned()
    else {
        panic!()
    };
    page.run(Act::Reveal(group.clone(), row));
    assert!(page.asks.is_empty() && group.ends_with("rougarou-keys-windows"));
    draw(&page, &settings, (1020, 900));
    assert!(page.top(&format!("shortcut.{close}")) > page.top(&group));
    // A free key can be set too, with the arrows and what was typed.
    page.run(Act::Layer("Ctrl+Alt".into()));
    page.run(Act::MapKey("Ctrl+Alt+F7".into(), keys::COMMAND));
    for c in ["f", "o", "o"] {
        page.popup_key(xkb::Keysym::f, c);
    }
    assert_eq!(page.asks[0].items()[0].value, "foo");
    page.run(Act::MapKey("Ctrl+Alt+F7".into(), 0));
    draw(&page, &settings, (1020, 900));
    page.popup_key(xkb::Keysym::Down, "");
    page.popup_key(xkb::Keysym::Right, "");
    assert_eq!(
        (page.asks.len(), page.asks[0].selected),
        (1, page.list.get().1 + 1)
    );
    // The same key again closes it, and keys that are needed for typing cannot be set.
    page.run(Act::Dismiss);
    page.run(Act::Layer(String::new()));
    let plain = chords(&page);
    assert!(
        page.asks.is_empty()
            && plain.contains(&"F7".to_string())
            && !plain.contains(&"a".to_string())
    );
}

#[test]
fn the_mouse_beside_the_keyboard_offers_only_what_its_buttons_can_do() {
    let (mut page, settings) = page();
    page.go(keys::PAGE);
    page.run(Act::Layer("Super+Ctrl".into()));
    for size in [(800, 900), (1020, 900), (2200, 1200)] {
        let hits = draw(&page, &settings, size);
        for name in [
            "MouseLeft",
            "MouseMiddle",
            "MouseRight",
            "WheelScrollUp",
            "WheelScrollDown",
        ] {
            let wanted = format!("Super+Ctrl+{name}");
            let hit = hits
                .iter()
                .find(|h| matches!(&h.action, Action::Settings(Act::MapKey(c, _)) if *c == wanted))
                .unwrap();
            let [x, _, w, _] = hit.rect();
            assert!(x + w <= size.0.into(), "{name} {size:?}");
        }
    }
    let drag = page.keys.as_ref().unwrap().rows.iter();
    let drag = drag
        .clone()
        .position(|e| e.id == "tab-group-drag")
        .unwrap()
        .to_string();
    page.run(Act::MapKey("Super+Ctrl+MouseLeft".into(), 0));
    let offered = page.asks[0].items();
    assert!(offered.len() == 1 && offered[0].value == drag);
    page.run(Act::MapKey("Super+Ctrl+WheelScrollUp".into(), 0));
    let offered = page.asks.last().unwrap().items();
    assert!(offered.len() > 1 && offered.iter().all(|i| i.value != drag));
}

#[test]
fn a_switch_row_keeps_its_reset_button_and_one_toggle_target() {
    let (mut page, settings) = page();
    let key = "shell.settings_show_advanced";
    page.store = page.store.saved_with(key, (!page.store.on(key)).into());
    let row = Row::new(store::path(key), "Advanced", Control::Toggle, "");
    let mut hits = vec![];
    Canvas::paint(&mut vec![0; 600 * 100 * 4], 600, 100, 1., |c| {
        page.board(
            &mut View {
                c,
                settings: &settings,
                pointer: None,
                hits: &mut hits,
            },
            &[&row],
            [0., 0., 600.],
        );
    });
    assert_eq!(hits.len(), 2);
    assert!(matches!(hits[0].action, Action::Settings(Act::Confirm(..))));
    assert!(matches!(hits[1].action, Action::Settings(Act::Set(_))));
    assert!(hits[1].contains(24, 30));
}

#[test]
fn hidden_settings_are_found_and_owned_up_to() {
    let (mut page, settings) = page();
    let key = store::path("osd.kinds.wifi");
    let listed = |page: &Page| page.shown().iter().any(|r| r.path == key);
    let offers = |page: &Page| {
        let hits = draw(page, &settings, (1540, 900));
        let of = |h: &&ui::Hit| matches!(h.action, Action::Settings(Act::ChangedOnly));
        hits.iter().filter(of).count()
    };
    page.go("notifications");
    // The filter is always there; the note comes with the first change that does not show.
    assert!(!page.advanced() && !listed(&page) && offers(&page) == 1);
    page.query = "osd.kinds.wifi".into();
    assert!(listed(&page));
    page.query.clear();
    page.store = page.store.saved_with("osd.kinds.wifi", false.into());
    assert!(!listed(&page) && offers(&page) == 2);
    page.run(Act::ChangedOnly);
    // It says so, with a way back.
    assert!(listed(&page) && offers(&page) == 2);
    page.run(Act::ChangedOnly);
    page.store = page.store.saved_with("shell.settings_show_advanced", true.into());
    assert!(listed(&page) && offers(&page) == 1);
}

#[test]
fn every_setting_has_a_card() {
    std::thread::scope(|scope| {
        let basic = scope.spawn(|| cards(false));
        assert!(cards(true) > 700 && basic.join().unwrap() > 400);
    });
}

fn cards(advanced: bool) -> usize {
    let (mut page, settings) = page();
    for (key, value) in [
        ("shell.settings_show_advanced", Toml::from(advanced)),
        ("nightlight.enabled", true.into()),
        ("theme.source", "builtin".into()),
    ] {
        page.store = page.store.saved_with(key, value);
    }
    page.rebuild();
    let mut seen = 0;
    for size in [(700, 5000), (1152, 5000), (2200, 5000)] {
        for name in page
            .nav
            .iter()
            .filter(|n| matches!(n.level, 1 | 2) && n.page != keys::PAGE && n.page != "apps")
            .map(|n| n.page.clone())
            .collect::<Vec<_>>()
        {
            page.go(&name);
            for group in page
                .shown()
                .iter()
                .filter(|r| r.page == name)
                .map(|r| page::key(r))
                .collect::<HashSet<_>>()
            {
                page.run(Act::Tab(group.clone()));
                let hits = draw(&page, &settings, size);
                let tips = page.tips.borrow();
                for row in page
                    .shown()
                    .iter()
                    .filter(|r| r.page == name && page::key(r) == group)
                {
                    let what = format!("{size:?} {name} {group}: {}", row.path.join("."));
                    let found: Vec<_> = tips
                        .iter()
                        .filter(|t| t.title == row.title)
                        .map(|t| t.at)
                        .collect();
                    assert!(!found.is_empty(), "{what} has no card");
                    // What another setting has to allow first can't be clicked.
                    if row
                        .path
                        .last()
                        .is_some_and(|k| ["sort_by_usage", "enable_ddcutil"].contains(&k.as_str()))
                    {
                        continue;
                    }
                    assert!(
                        found.iter().any(|[x, y, w, h]| hits.iter().any(|hit| {
                            let [a, b, c, d] = hit.rect();
                            a >= x - 1. && b >= y - 1. && a + c <= x + w + 1. && b + d <= y + h + 1.
                        })),
                        "{what} can't be clicked"
                    );
                    seen += 1;
                }
            }
        }
    }
    seen
}

/// The settings that change nothing the shell knows about.
#[test]
fn unread_settings_say_so() {
    let (page, _) = page();
    let user: Toml = toml::from_str("[bar.default.monitor.DP-1]").unwrap();
    let known = |v: &Toml| Settings::from_values(v).map(|s| format!("{s:?}")).ok();
    let before = known(&user);
    let mut wrong = vec![];
    for row in &page.rows {
        // The compositor reads its own, this window reads the next four itself, the welcome screen one, and no guess below names a palette.
        let key = row.path.join(".");
        if row.path.is_empty()
            || row.path[0] == "rougarou"
            || [
                "accessibility.ui_scale",
                "shell.settings_expand_all_groups",
                "shell.settings_show_advanced",
                "shell.settings_window_translucent",
                "shell.setup_wizard_enabled",
                "theme.builtin",
            ]
            .contains(&key.as_str())
        {
            continue;
        }
        // One of these is not the default.
        let mut tries: Vec<Toml> = vec![
            true.into(),
            false.into(),
            3.into(),
            12.into(),
            0.5.into(),
            12.5.into(),
            "x".into(),
            "12:34".into(),
            Toml::Array(vec!["x".into()]),
            Toml::Array(vec![]),
            Toml::Table(Default::default()),
        ];
        match &row.control {
            Control::Slider { min, max, .. } | Control::Range { min, max, .. } => tries.extend(
                [*min, *max]
                    .into_iter()
                    .flat_map(|n| [Toml::from(n), Toml::from(n as i64)]),
            ),
            Control::Pick { options, .. } => tries.extend(options.iter().map(|(o, _)| o.clone())),
            _ => {}
        }
        let read = tries.into_iter().any(|value| {
            let mut next = user.clone();
            crate::config::editor::put(&mut next, &row.path, Some(value)).unwrap();
            known(&next) != before
        });
        if read == row.idle {
            wrong.push(format!("{} {key}", if read { "works:" } else { "unread:" }));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The same for the widgets on the bar: what they ask for while they are drawn, pointed at and clicked.
#[test]
fn unread_widget_settings_say_so() {
    use super::super::{bar, status};
    let mut busy = status::Status::default();
    busy.levels = [Some(status::Level {
        percent: 0,
        muted: true,
    }); 3];
    (busy.battery, busy.charge) = (Some(100), "Full".into());
    busy.radios = [Some(false); 2];
    busy.media = Some(status::Track {
        title: "Song".into(),
        ..Default::default()
    });
    let mut calm = status::Status::default();
    calm.levels = [
        Some(status::Level {
            percent: 50,
            muted: false,
        }),
        None,
        None,
    ];
    calm.battery = Some(5);
    calm.media = Some(status::Track {
        playing: true,
        title: "Song".into(),
        ..Default::default()
    });
    calm.media.as_mut().unwrap().art = Some(settings::asset("rougarou-default-bg.png"));
    calm.network = Some((1., 1.));
    calm.online = Some(super::super::feed::Network {
        ok: true,
        vpns: vec![("Work".into(), "id".into(), true)],
        ..Default::default()
    });
    calm.drives = vec![Default::default()];
    let state = |focused: bool| {
        json!({"outputs":[{"name":"DP-1","active":0,"focused":focused,"layout":"dwindle","occupied":[true,false]}],
        "windows":[{"id":1,"title":"Notes","output":"DP-1","workspace":0,"focused":focused}],
        "keyboard":{"layout":"German","layouts":["German"],"caps_lock":true}})
    };
    let rounds = [
        (&busy, state(true), "top"),
        (&calm, state(false), "left"),
        (&calm, state(true), "top"),
        (&status::Status::default(), state(false), "top"),
    ];
    let (mut page, _) = page();
    let mut wrong = vec![];
    for (kind, ..) in catalog::widgets() {
        let store = page.store.saved_with("widget.probe.type", (*kind).into());
        let rows = catalog::widget_rows(&store, "probe");
        // As it is, and with every choice there is.
        let mut tries = vec![
            "capsule=true\ncapsule_border='primary'".to_string(),
            String::new(),
        ];
        for row in &rows {
            let key = row.path[2..].join(".");
            match &row.control {
                Control::Toggle => tries.extend([true, false].map(|on| format!("{key}={on}"))),
                Control::Pick { options, .. } => {
                    tries.extend(options.iter().map(|(o, _)| format!("{key}={o}")))
                }
                _ => {}
            }
        }
        // It only looks at who listens when it is about the microphone.
        tries.push("device='input'\nhide_when_inactive=true".into());
        tries.push("text='x'".into());
        tries.push("custom_image='rougarou-default-bg.png'".into());
        bar::READ.take();
        for options in &tries {
            for (status, state, edge) in &rounds {
                let text = format!(
                    "weather.enabled=true\n[bar.main]\nposition='{edge}'\nstart=['probe']\ncenter=[]\nend=[]\n[widget.probe]\ntype='{kind}'\n{options}"
                );
                bar::paint(&text, state, status, 600);
                let settings = Settings::read(&text);
                bar::tooltip(&settings, status, state, "DP-1", "probe");
                bar::gesture(&settings, "DP-1", "probe", "left");
            }
        }
        let mut read = bar::READ.take();
        if *kind == "den" {
            read.extend(super::super::den::Options::default().read_by_menu());
        }
        for row in &rows {
            let key = row.path[2..].join(".");
            // What the mouse does is asked for by the name of the gesture.
            // The tray is empty here, and a spacer has nothing in it.
            if key.starts_with("actions.")
                || catalog::widget_idle(kind, "")
                || ["tray", "spacer"].contains(kind) && key == "capsule_padding"
            {
                continue;
            }
            if read.contains(&key) == row.idle {
                wrong.push(format!(
                    "{} {kind}.{key}",
                    if row.idle { "works:" } else { "unread:" }
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_dock_in_the_bar_is_listed_and_can_be_moved_and_taken_off() {
    let (mut page, _) = page();
    page.go("bar:default");
    let lists = |page: &Page| page.layout().lanes.map(|l| l.iter().filter(|id| *id == "dock").count());
    assert_eq!(lists(&page), [0; 3]);
    page.store = page.store.saved_with("dock.in_bar", true.into());
    assert_eq!(lists(&page), [1, 0, 0]);
    let mut next = page.layout();
    let index = next.lanes[0].iter().position(|id| id == "dock").unwrap();
    next.lanes[0].remove(index);
    let off = page.arrange(&next);
    assert!(off.iter().any(|(path, v)| path.join(".") == "dock.in_bar" && *v == Some(false.into())));
    next.lanes[1].push("dock".into());
    for (path, value) in page.arrange(&next) {
        assert_ne!(path[0], "dock");
        page.store = page.store.saved_with(&path.join("."), value.unwrap());
    }
    assert_eq!(lists(&page), [0, 1, 0]);
}

#[test]
fn grouped_widgets_stay_on_the_bar() {
    let settings = Settings::read(
        "[bar.main]\nstart=['clock','group:g','volume']\n[[bar.main.capsule_group]]\nid='g'\nmembers=['cpu','ram']",
    );
    assert_eq!(settings.bars.base.start, ["clock", "cpu", "ram", "volume"]);
}

#[test]
fn a_picture_beside_the_cards_stays_while_they_scroll() {
    let (mut page, settings) = page();
    page.go("appearance");
    page.run(Act::Tab("more".into()));
    // Where the colours next to the screen are.
    let spots = |page: &Page| {
        draw(page, &settings, (1900, 700))
            .iter()
            .filter(|h| matches!(h.action, Action::Settings(Act::Copy(_))))
            .map(|h| h.rect())
            .collect::<Vec<_>>()
    };
    // The scroll bar takes its room from the second time on.
    spots(&page);
    let before = spots(&page);
    page.scroll = page.limits.borrow()[0];
    assert!(page.scroll > 50. && before.len() == 7);
    assert_eq!(spots(&page), before);
}

#[test]
fn the_look_page_fits_any_desk_and_shows_what_is_pointed_at() {
    let (mut page, mut settings) = page();
    let look = |id: &str, more: &str| -> serde_json::Value {
        let mut look: serde_json::Value = serde_json::from_str(more).unwrap();
        look["id"] = id.into();
        look["title"] = id.into();
        look
    };
    settings.themes = super::super::appearance::Themes::read(
        &json!({"lastAppliedId": "Nord", "themes": [look("Nord", r#"{"palette":"Nord"}"#),
        look("Two", r#"{"palette":"Dracula","mode":"light","outputs":{"DP-1":"/a.png","DP-2":"/b.png"},"wallpapers":["/a.png"]}"#)]}),
    );
    page.looks.reload();
    page.go(looks::PAGE);
    let (screen, areas) = (
        page.outputs[0].clone(),
        [
            [0, 0, 1920, 1080],
            [1920, -400, 1080, 1920],
            [3000, 0, 2560, 1440],
        ],
    );
    let paint = |page: &Page, settings: &Settings, (w, h): (i32, i32), pointer| {
        let (mut data, mut hits) = (vec![0; (w * h * 4) as usize], vec![]);
        Canvas::paint(&mut data, w, h, 1., |c| {
            page.draw(
                &mut View {
                    c,
                    settings,
                    pointer,
                    hits: &mut hits,
                },
                f64::from(w),
                f64::from(h),
            )
        });
        (hits, data)
    };
    for count in 1..=3 {
        page.outputs = areas[..count]
            .iter()
            .enumerate()
            .map(|(i, area)| Output {
                name: format!("DP-{}", i + 1),
                area: *area,
                ..screen.clone()
            })
            .collect();
        for size @ (w, h) in [(800, 480), (1020, 640), (1900, 1000)] {
            settings.light = count == 2;
            for tab in [
                "looks",
                "colors",
                "edit",
                "walls",
                "wallpaper|general",
                "apps",
                "more",
                "naming",
            ] {
                match tab {
                    "edit" => {
                        page.run(Act::Tab("colors".into()));
                        page.looks.start(&settings);
                    }
                    "naming" => {
                        page.run(Act::Tab("looks".into()));
                        page.looks.call();
                    }
                    _ => {
                        page.run(Act::Tab(tab.into()));
                    }
                }
                for bottom in [false, true] {
                    if bottom {
                        page.scroll = page.limits.borrow()[0];
                    }
                    let what = format!("{count} {size:?} {tab} {bottom}");
                    let (hits, _) = paint(&page, &settings, size, None);
                    assert_eq!(
                        hits.iter()
                            .filter(|h| matches!(
                                h.action,
                                Action::Settings(Act::Look(looks::Act::Monitor(_)))
                            ))
                            .count(),
                        count,
                        "{what}"
                    );
                    for hit in &hits {
                        let [x, y, a, b] = hit.rect();
                        assert!(
                            x >= 0. && y >= 0. && x + a <= w.into() && y + b <= h.into(),
                            "{what} {:?}",
                            hit.rect()
                        );
                    }
                }
                page.looks.end();
            }
        }
    }
    // Pointing at a look puts it on the monitors above, and changes nothing else.
    page.run(Act::Tab("looks".into()));
    let size = (1020, 640);
    let (hits, plain) = paint(&page, &settings, size, None);
    let card = hits.iter().find(|h| matches!(&h.action, Action::Settings(Act::Look(looks::Act::Apply(line))) if line == "theme-apply Two")).unwrap().rect();
    let desk = hits
        .iter()
        .find(|h| {
            matches!(
                h.action,
                Action::Settings(Act::Look(looks::Act::Monitor(_)))
            )
        })
        .unwrap()
        .rect();
    let (_, tried) = paint(&page, &settings, size, Some((card[0] + 20., card[1] + 20.)));
    let at = ((desk[1] + desk[3] / 2.) as usize * size.0 as usize
        + (desk[0] + desk[2] / 2.) as usize)
        * 4;
    assert_ne!(plain[at..at + 4], tried[at..at + 4]);
    assert_eq!(settings.themes.applied, "Nord");
}

#[test]
fn links_lead_to_their_tab() {
    let (mut page, settings) = page();
    page.go("rougarou-displays");
    page.chosen = Some("DP-2".into());
    page.show_display();
    let group = displays::group("DP-2");
    draw(&page, &settings, (1152, 900));
    assert!(page.top(&group).is_some() && page.top(&displays::group("DP-1")).is_none());
    // The page keeps it while another one is open.
    page.go("dock");
    page.go("rougarou-displays");
    draw(&page, &settings, (1152, 900));
    assert!(page.top(&group).is_some());
    // With every group open, they are all there.
    page.store = page
        .store
        .saved_with("shell.settings_expand_all_groups", true.into());
    page.rebuild();
    draw(&page, &settings, (1152, 900));
    assert!(page.top(&group).is_some() && page.top(&displays::group("DP-1")).is_some());
}

#[test]
fn previews_follow_the_selected_tab_and_leave_room_for_navigation() {
    let (mut page, settings) = page();
    page.go("panels");
    for (tab, panel) in [
        ("panels|clipboard", "clipboard"),
        ("control-center|layout", "control_center"),
    ] {
        page.run(Act::Tab(tab.into()));
        let hits = draw(&page, &settings, (1280, 800));
        let spots: Vec<_> = hits.iter().filter_map(|h| match &h.action {
            Action::Settings(Act::Set(changes)) if changes.len() == 2 => Some(changes[1].0.join(".")),
            _ => None,
        }).collect();
        assert!(!spots.is_empty());
        assert!(spots.iter().all(|p| p == &format!("shell.panel.{panel}_position")));
    }
    for (tab, path) in [("power|session-panel", "shell.session.actions"), ("power|idle", "idle.behavior")] {
        page.go("power");
        page.run(Act::Tab(tab.into()));
        let hits = draw(&page, &settings, (800, 480));
        assert!(hits.iter().any(|h| matches!(&h.action,
            Action::Settings(Act::Entry(p, ..)) if p.join(".") == path)));
    }
    let mut filter = None;
    for name in ["power", "screenshot", "dock", "rougarou-shortcuts"] {
        page.go(name);
        let hits = draw(&page, &settings, (900, 480));
        let y = hits.iter().find(|h| matches!(h.action, Action::Settings(Act::ChangedOnly))).unwrap().y;
        assert_eq!(*filter.get_or_insert(y), y);
        if matches!(name, "power" | "screenshot") {
            assert!(hits.iter().any(|h| matches!(h.action, Action::Settings(Act::Tab(_))) && h.h == 32));
        }
    }
    for name in ["animations", "monitoring"] {
        page.go(name);
        draw(&page, &settings, (1280, 800));
        assert!(page.shown().iter().all(|r| page.top(&page::key(r)).is_some()));
    }
}

#[test]
fn pictures_show_real_settings_and_change_them() {
    let (mut page, settings) = page();
    for name in page
        .nav
        .iter()
        .filter(|n| n.level == 1)
        .map(|n| n.page.clone())
        .collect::<Vec<_>>()
    {
        page.go(&name);
        // The first group shows, and any other one when it is chosen.
        for row in page
            .shown()
            .into_iter()
            .filter(|r| r.page == name && name != keys::PAGE)
            .map(page::key)
            .collect::<HashSet<_>>()
        {
            page.run(Act::Reveal(row.clone(), None));
            draw(&page, &settings, (1540, 900));
            assert!(page.top(&row).is_some(), "{name}: {row}");
        }
    }
    let sets = |page: &Page, key: &str, value: &str| {
        draw(page, &settings, (1540, 900)).iter().any(|h| matches!(&h.action,
        Action::Settings(Act::Set(all)) if all.iter().any(|(path, v)| path.join(".") == key && v.as_ref().map(store::text).as_deref() == Some(value))))
    };
    for (name, key, value) in [
        ("bar:default", "bar.default.position", "left"),
        (
            "bar:default/DP-1",
            "bar.default.monitor.DP-1.position",
            "bottom",
        ),
        ("dock", "dock.position", "right"),
        ("launcher", "shell.panel.launcher_position", "bottom_left"),
        ("panels", "shell.panel.control_center_placement", "floating"),
        ("notifications", "notification.position", "top_right"),
        ("notifications", "osd.position", "center_left"),
        ("rougarou", "rougarou.layout.default", "monocle"),
        ("screenshot", "shell.screenshot.ask_name", "false"),
    ] {
        page.go(name);
        if name == "panels" {
            page.run(Act::Tab("control-center|layout".into()));
        }
        assert!(sets(&page, key, value), "{name}: {key}");
    }
}

/// Every kind of widget has its settings within reach, whatever it is set to and however wide the window is.
#[test]
fn every_widget_has_its_own_place_with_all_its_settings() {
    let kinds: Vec<_> = catalog::widgets().iter().map(|w| w.0).collect();
    std::thread::scope(|scope| {
        for some in kinds.chunks(kinds.len().div_ceil(6)) {
            scope.spawn(|| some.iter().for_each(|kind| widget_in_reach(kind)));
        }
    });
}

#[cfg(test)]
fn widget_in_reach(kind: &str) {
    const HIGH: i32 = 4000;
    let (mut page, settings) = page();
    // To look at them: a folder for a picture of each.
    let out = std::env::var_os("ROUGAROU_BENCHES").map(std::path::PathBuf::from);
    // As it comes, with every switch on, and with the last of all choices and all that is advanced.
    for (tweak, width) in [(0, 1100), (1, 700), (2, 1100)] {
        page.asks.clear();
        page.store = page
            .store
            .saved_with("widget", Toml::Table(Default::default()));
        page.store = page.store.saved_with("widget.probe.type", kind.into());
        page.store = page
            .store
            .saved_with("shell.settings_show_advanced", (tweak == 2).into());
        for row in catalog::widget_rows(&page.store, "probe") {
            let value = match &row.control {
                Control::Toggle if tweak == 1 && !row.advanced => true.into(),
                Control::Pick { options, .. } if tweak == 2 => options.last().unwrap().0.clone(),
                _ => continue,
            };
            page.store = page.store.saved_with(&row.path.join("."), value);
        }
        page.ask(Ask::Sheet(Sheet::Widget("probe".into())));
        if tweak == 2 {
            page.flip("widget-presentation");
            page.flip("widget-behavior");
            page.flip("widget-faces");
        }
        for part in 0..3 {
            page.run(Act::Part(part));
            page.tips.borrow_mut().clear();
            let what = format!("{kind} {tweak} {part}");
            let (mut data, mut hits) = (vec![0; (width * HIGH * 4) as usize], vec![]);
            Canvas::paint(&mut data, width, HIGH, 1., |c| {
                page.draw(
                    &mut View {
                        c,
                        settings: &settings,
                        pointer: None,
                        hits: &mut hits,
                    },
                    width.into(),
                    HIGH.into(),
                )
            });
            if let Some(out) = &out {
                // Only the sheet, which swallows the clicks that hit nothing in it.
                let card = hits
                    .iter()
                    .find(|h| matches!(h.action, Action::Settings(Act::Nothing)))
                    .unwrap()
                    .rect();
                let (top, high) = (card[1] as i32, card[3] as i32);
                let stride = (width * 4) as usize;
                let rgba: Vec<u8> = data[top as usize * stride..(top + high) as usize * stride]
                    .chunks(stride)
                    .rev()
                    .flat_map(|row| row.chunks(4).flat_map(|p| [p[2], p[1], p[0], 255]))
                    .collect();
                let file = out.join(format!("{kind}-{tweak}-{part}.png"));
                super::super::draw::save_preview(&file, width, high, &rgba).unwrap();
            }
            assert_eq!(
                page.limits.borrow()[2],
                0.,
                "{what} does not fit the picture"
            );
            let tips = page.tips.borrow();
            for row in catalog::widget_rows(&page.store, "probe") {
                // Actions are folded away, and a picture has to be there to be coloured.
                if !row.visible(&page.store)
                    || row.idle
                    || benches::section(kind, &row) != part
                    || row.advanced && tweak != 2
                    || row.group == "actions"
                    || row.path[2] == "custom_image_colorize"
                    // A gap has no look of its own.
                    || kind == "spacer" && ["style", "underline_width"].contains(&row.path[2].as_str())
                {
                    continue;
                }
                let found = tips.iter().filter(|t| t.title == row.title).any(|t| {
                    let [x, y, w, h] = t.at;
                    hits.iter().any(|hit| {
                        let [a, b, c, d] = hit.rect();
                        a >= x - 1. && b >= y - 1. && a + c <= x + w + 1. && b + d <= y + h + 1.
                    })
                });
                assert!(found, "{what}: {} is out of reach", row.path.join("."));
            }
        }
    }
}

#[test]
fn a_new_display_mode_can_be_taken_back() {
    let (page, _) = page();
    let mode = |value: &str| {
        page.modes(&[
            (
                store::path("rougarou.monitors.DP-1.mode"),
                Some(value.into()),
            ),
            (store::path("rougarou.monitors.DP-1.scale"), Some(2.into())),
        ])
    };
    assert_eq!(
        mode("1920x1080@60"),
        [(
            store::path("rougarou.monitors.DP-1.mode"),
            Some("auto".into())
        )]
    );
    // Nothing changes, so there is nothing to ask.
    assert_eq!(mode("auto"), []);
}

#[test]
fn widgets_follow_the_bar_until_they_have_a_look_of_their_own() {
    let (mut page, _) = page();
    let word = |page: &Page, key: &str| page.store.key(key).map(|v| super::store::text(&v)).unwrap_or_default();
    assert_eq!(word(&page, "widget.clock.look"), "drawn");
    page.store = page.store.saved_with("bar.default.widget_look", "icon".into());
    page.store = page.store.saved_with("bar.default.icon_color", "tertiary".into());
    assert_eq!(word(&page, "widget.clock.look"), "icon");
    assert_eq!(word(&page, "widget.volume.icon_color"), "tertiary");
    assert!(page.store.own_look("clock").is_empty());
    page.store = page.store.saved_with("widget.clock.look", "drawn".into());
    page.store = page.store.saved_with("widget.clock.style", "box".into());
    page.store = page.store.saved_with("widget.clock.format", "{:%H}".into());
    page.store = page.store.saved_with("widget.clock.show_tooltip", false.into());
    page.store = page.store.saved_with("widget.clock.capsule_fill", "error".into());
    page.store = page.store.saved_with("widget.volume.icon_color", "".into());
    assert_eq!(word(&page, "widget.volume.icon_color"), "tertiary");
    assert!(page.store.own_look("volume").is_empty());
    page.store = page.store.saved_with("widget.workspaces.style", "minimal".into());
    assert_eq!(word(&page, "widget.clock.look"), "drawn");
    // Only what is about the look goes back to the bar.
    let own: Vec<_> = page.store.own_look("clock").iter().map(|(p, _)| p[2].clone()).collect();
    assert_eq!(own, ["capsule_fill", "look", "style"]);
    assert!(page.store.own_look("workspaces").is_empty());
    // A look from a file would come back if only what was saved here went away.
    let of = |text: &str| toml::from_str::<Toml>(text).unwrap();
    let mut store = Store::new(of("widget.clock.style='box'"), of("widget.clock.style='glass'"), None);
    let own = store.own_look("clock");
    assert_eq!(own, [(super::store::path("widget.clock.style"), Some("".into()))]);
    assert!(store.saved_with("widget.clock.style", "".into()).own_look("clock").is_empty());
    // What a widget's panel leaves out is its own business.
    page.ask(Ask::Sheet(Sheet::Widget("clock".into())));
    page.run(Act::ChangedOnly);
    assert!(page.asks[0].changed && !page.changed_only);
}

#[test]
fn a_style_is_only_used_after_a_tick_and_two_yeses() {
    let mut page = Page::default();
    // The card of the first style, or the yes that comes with it.
    let press = |page: &mut Page, yes: bool| {
        let (mut data, mut hits) = (vec![0; 600 * 700 * 4], vec![]);
        let settings = Settings::read("");
        Canvas::paint(&mut data, 600, 700, 1, |c| {
            let v = &mut View { c, settings: &settings, pointer: None, hits: &mut hits };
            page.desktops(v, [0., 0., 600.]);
        });
        ui::assert_separate(&hits, 600, 700);
        let (cards, last) = (styles::all().len(), page.confirm.as_ref().is_some_and(|id| id.ends_with('2')));
        assert_eq!(hits.len(), cards + if page.confirm.is_some() { 2 } else { 0 });
        // Yes and Cancel trade places the second time.
        let Action::Settings(act) = hits.swap_remove(if yes { cards + usize::from(last) } else { 0 }).action else {
            panic!("a card")
        };
        page.run(act)
    };
    assert!(press(&mut page, false).is_none() && page.confirm.is_some());
    assert!(press(&mut page, false).is_none() && page.confirm.is_none(), "taken back");
    assert!(press(&mut page, false).is_none(), "picked");
    assert!(press(&mut page, true).is_none(), "the first yes");
    assert!(matches!(
        press(&mut page, true),
        Some(Effect::Look(looks::Act::Style("kiss")))
    ));
}
