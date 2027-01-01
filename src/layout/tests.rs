use super::*;

#[test]
fn a_bar_comes_out_of_the_top_of_its_tile() {
    let tile = Rectangle::new((10, 20).into(), (400, 300).into());
    let client = bar_client_rectangle(tile, 28);
    assert_eq!(client, Rectangle::new((10, 48).into(), (400, 272).into()));
    assert_eq!(bar_outer_rectangle(client, 28), tile);
    // A tile shorter than its bar still leaves the window a pixel.
    let squashed = bar_client_rectangle(Rectangle::new((0, 0).into(), (100, 10).into()), 28);
    assert_eq!(squashed.size.h, 1);
}

#[test]
fn titlebars_set_the_bar_height_and_make_room_for_buttons() {
    let mut config = crate::config::defaults();
    assert_eq!(bar_height(&config), TAB_BAR_HEIGHT);
    config.appearance.titlebars = true;
    config.appearance.titlebar_height = 30;
    assert_eq!(bar_height(&config), 30);
    assert_eq!(bar_buttons_width(true, 30), 90);
    assert_eq!(bar_button_at(0.0, 30), BarPart::Minimize);
    assert_eq!(bar_button_at(45.0, 30), BarPart::Float);
    assert_eq!(bar_button_at(89.9, 30), BarPart::Close);
    assert_eq!(bar_buttons_width(false, 30), 0);
}

#[test]
fn tab_hit_selects_each_segment_and_clamps_the_far_edge() {
    assert_eq!(tab_index_at(0.0, 300, 3), Some(0));
    assert_eq!(tab_index_at(99.9, 300, 3), Some(0));
    assert_eq!(tab_index_at(100.0, 300, 3), Some(1));
    assert_eq!(tab_index_at(200.0, 300, 3), Some(2));
    assert_eq!(tab_index_at(300.0, 300, 3), Some(2));
    assert_eq!(tab_index_at(0.0, 300, 0), None);
}

#[test]
fn overview_filters_orders_and_centers_workspaces() {
    let visible = visible_workspace_indices(
        [false, true, false, false, false, true, false, false, false].into_iter(),
        3,
    );
    assert_eq!(visible, [1, 3, 5]);
    assert_eq!(wrapped_selection(&visible, 1, -1), Some(5));
    assert_eq!(wrapped_selection(&visible, 5, 1), Some(1));

    // Closed, the centred card is exactly the output: that seam is what
    // lets the overview animate out of the live desktop without a jump.
    let output: Size<i32, Logical> = (1920, 1080).into();
    let closed = overview_cards(output, &visible, 1.0, 0.0, 0.5, Point::default());
    assert_eq!(closed[1].0, 3);
    assert_eq!(closed[1].1, Rectangle::from_size(output));
    assert_eq!(overview_zoom(0.0, 0.5), 1.0);

    // Open, cards keep the output's proportions and sit centred.
    let cards = overview_cards(output, &visible, 1.0, 1.0, 0.5, Point::default());
    assert_eq!(
        cards[1].1,
        Rectangle::new((480, 270).into(), (960, 540).into())
    );
    assert!(cards[0].1.loc.y < cards[1].1.loc.y);
    assert!(cards[2].1.loc.y > cards[1].1.loc.y);
    assert_eq!(cards[1].1.loc.y - cards[0].1.loc.y, 540 + OVERVIEW_GAP);
    assert_eq!(overview_zoom(1.0, 0.5), 0.5);

    // Centring follows the fractional scroll position.
    let scrolled = overview_cards(output, &visible, 2.0, 1.0, 0.5, Point::default());
    assert_eq!(scrolled[2].1.loc.y, 270);
    let halfway = overview_cards(output, &visible, 1.5, 1.0, 0.5, Point::default());
    assert!(halfway[1].1.loc.y < 270 && halfway[2].1.loc.y > 270);

    // A window lands inside its card at the card's own zoom.
    assert_eq!(
        overview_screen_rect(
            Rectangle::new((960, 540).into(), (960, 540).into()),
            cards[1].1,
            0.5,
        ),
        Rectangle::new((960, 540).into(), (480, 270).into())
    );
}

#[test]
fn columns_are_placed_the_same_for_the_desktop_and_the_preview() {
    let columns = [
        Column {
            windows: vec![1, 2],
            row_weights: vec![1.0, 1.0],
            focused: 0,
            width: Some(0.5),
        },
        Column {
            windows: vec![3],
            row_weights: vec![1.0],
            focused: 0,
            width: Some(0.5),
        },
    ];
    let area = Rectangle::new((0, 0).into(), (1000, 600).into());
    let (gap, widths) = column_widths(&columns, area.size, 0.6, 15, false);
    assert_eq!(gap, 15);
    assert_eq!(widths, vec![493, 493]);

    // Both callers pass the workspace's own offset, so an unscrolled and a
    // scrolled viewport differ by exactly that offset and nothing else.
    let resting = place_columns(&columns, area, &widths, gap, 0);
    assert_eq!(resting.len(), 3);
    assert_eq!(resting[0].1.loc.x, gap);
    assert_eq!(resting[0].1.size.w, 493 - gap);
    assert_eq!(resting[2].1.loc.x, gap + 493);
    // Two rows stack inside the first column, one fills the second.
    assert!(resting[1].1.loc.y > resting[0].1.loc.y);
    assert_eq!(resting[0].1.loc.x, resting[1].1.loc.x);
    assert!(resting[2].1.size.h > resting[0].1.size.h);

    let scrolled = place_columns(&columns, area, &widths, gap, 200);
    for (rested, scrolled) in resting.iter().zip(&scrolled) {
        assert_eq!(scrolled.1.loc.x, rested.1.loc.x - 200);
        assert_eq!(scrolled.1.size, rested.1.size);
    }
}

#[test]
fn tween_eases_between_its_ends_and_reverses_from_where_it_stands() {
    let now = Duration::from_millis(500);
    let duration = Some(Duration::from_millis(200));
    let mut tween = Tween::default();
    assert_eq!(tween.value(now), 0.0);
    assert!(tween.finished(now));

    tween.retarget(1.0, now, duration);
    assert_eq!(tween.value(now), 0.0);
    assert!(!tween.finished(now));
    let middle = tween.value(now + Duration::from_millis(100));
    assert!(middle > 0.0 && middle < 1.0);
    // Absolute time, so an overshooting read still lands exactly on the end
    // rather than leaving the overview a hair short of open.
    assert_eq!(tween.value(now + Duration::from_millis(200)), 1.0);
    assert_eq!(tween.value(now + Duration::from_secs(9)), 1.0);
    assert!(tween.finished(now + Duration::from_millis(200)));

    // Re-aiming at the same target must not restart the animation.
    let later = now + Duration::from_millis(100);
    tween.retarget(1.0, later, duration);
    assert_eq!(tween.value(later), middle);

    // Reversing mid-flight resumes from what is on screen.
    tween.retarget(0.0, later, duration);
    assert_eq!(tween.value(later), middle);
    assert_eq!(tween.value(later + Duration::from_millis(200)), 0.0);

    // No duration means no animation, the same as everything else here.
    tween.retarget(1.0, later, None);
    assert_eq!(tween.value(later), 1.0);
    assert!(tween.finished(later));
}

#[test]
fn overview_navigates_columns_rows_and_floating_windows() {
    let columns = [
        Column {
            windows: vec![1, 2],
            row_weights: vec![1.0, 1.0],
            focused: 1,
            width: None,
        },
        Column {
            windows: vec![3, 4],
            row_weights: vec![1.0, 1.0],
            focused: 0,
            width: None,
        },
    ];
    let floating = [5, 6];

    assert_eq!(column_neighbor(&columns, &floating, &1, 1), Some(3));
    assert_eq!(column_neighbor(&columns, &floating, &3, -1), Some(2));
    assert_eq!(column_neighbor(&columns, &floating, &4, 1), Some(5));
    assert_eq!(column_neighbor(&columns, &floating, &5, 1), Some(6));
    assert_eq!(column_neighbor(&columns, &floating, &6, 1), None);
    assert_eq!(row_neighbor(&columns, &1, 1), Some(2));
    assert_eq!(row_neighbor(&columns, &2, 1), None);
    assert_eq!(row_neighbor(&columns, &5, 1), None);

    // A column whose `focused` index has gone stale offers nothing, rather
    // than falling through to the first floating window.
    let stale = [Column {
        windows: vec![1],
        row_weights: vec![1.0],
        focused: 7,
        width: None,
    }];
    assert_eq!(column_neighbor(&stale, &floating, &5, -1), None);
}

#[test]
fn overview_pans_only_far_enough_to_reveal_the_selected_column() {
    // Six half-width columns on a 1000px area. `column_width` makes each 493
    // wide with a 15px gap, so the visible span is 970 and a column occupies
    // 478 of it: two columns overhang it by a single pixel.
    let columns = (0..6)
        .map(|index| Column {
            windows: vec![index],
            row_weights: vec![1.0],
            focused: 0,
            width: Some(0.5),
        })
        .collect::<Vec<_>>();
    let area: Size<i32, Logical> = (1000, 600).into();
    let pan = |column: Option<usize>, current: i32| {
        overview_pan_target(&columns, area, column, current, 0.5, 15, false, false)
    };

    // The first column is already on the card, so the view does not move.
    assert_eq!(pan(Some(0), 0), 0);
    // Anything further is revealed by exactly what it overhangs by, never
    // more: column 2 starts at 2*493 and needs 478 of the 970 visible.
    assert_eq!(pan(Some(2), 0), 493 * 2 + 478 - 970);
    // The last column pins the view at its far end.
    let far = pan(Some(5), 0);
    assert_eq!(far, 493 * 5 + 478 - 970);
    assert!(far > pan(Some(2), 0));
    assert_eq!(pan(Some(5), far), far);
    // Coming back scrolls the other way, and only to the column's own edge.
    assert_eq!(pan(Some(1), far), 493);
    // A floating selection has no column and leaves the pan where it is.
    assert_eq!(pan(None, far), far);
    // `center_focused_column` is honoured.
    assert_eq!(
        overview_pan_target(&columns, area, Some(3), 0, 0.5, 15, false, true),
        493 * 3 - (970 - 478) / 2
    );

    // Three narrower columns fit the card outright, so nothing pans and the
    // preview stays equal to the real desktop - the common case.
    let fitting = (0..3)
        .map(|index| Column {
            windows: vec![index],
            row_weights: vec![1.0],
            focused: 0,
            width: Some(0.3),
        })
        .collect::<Vec<_>>();
    for column in 0..3 {
        assert_eq!(
            overview_pan_target(&fitting, area, Some(column), 0, 0.3, 15, false, false),
            0
        );
    }
}

#[test]
fn navigation_viewport_and_monitor_direction() {
    assert!(should_reveal_output(true, Some("DP-1"), "DP-1"));
    assert!(!should_reveal_output(true, Some("DP-1"), "HDMI-A-1"));
    assert!(!should_reveal_output(false, Some("DP-1"), "DP-1"));
    assert!(!should_reveal_output(true, None, "DP-1"));
    assert_eq!(column_insertion_index(Some(0), 3), 1);
    assert_eq!(column_insertion_index(Some(2), 3), 3);
    assert_eq!(column_insertion_index(None, 3), 3);
    assert_eq!(adjusted_column_width(0.5, 0.05), 0.55);
    assert_eq!(adjusted_column_width(0.1, -0.05), 0.1);
    assert_eq!(adjusted_column_width(1.0, 0.05), 1.0);
    let geometry = Rectangle::new((100, 20).into(), (400, 300).into());
    assert_eq!(
        column_edge(105.0, geometry, 8),
        Some((ColumnEdge::Left, 5.0))
    );
    assert_eq!(
        column_edge(495.0, geometry, 8),
        Some((ColumnEdge::Right, 5.0))
    );
    assert_eq!(column_edge(300.0, geometry, 8), None);
    assert_eq!(row_boundary(22.0, geometry, 1, 3, 8), Some((0, 2.0)));
    assert_eq!(row_boundary(318.0, geometry, 1, 3, 8), Some((1, 2.0)));
    assert_eq!(row_boundary(170.0, geometry, 1, 3, 8), None);
    assert_eq!(insertion_index(&[100, 300, 500], 50.0), 0);
    assert_eq!(insertion_index(&[100, 300, 500], 350.0), 2);
    assert_eq!(insertion_index(&[100, 300, 500], 550.0), 3);
    let (width, offset) = resized_column(0.5, 100, ColumnEdge::Left, 100.0, 1000, 10);
    assert!(width < 0.5);
    assert!(offset < 100);
    let (width, offset) = resized_column(0.5, 100, ColumnEdge::Right, 100.0, 1000, 10);
    assert!(width > 0.5);
    assert_eq!(offset, 100);
    assert_eq!(
        constrain_window(
            Rectangle::new((100, 50).into(), (500, 400).into()),
            (200, 100).into(),
            (550, 500).into(),
        ),
        (400, 350).into()
    );
    assert_eq!(neighbor(0, 3, -1), None);
    assert_eq!(workspace_neighbor(0, -1), 8);
    assert_eq!(workspace_neighbor(8, 1), 0);
    assert_eq!(focus_after_removal(Some(2), 1, 2), Some(1));
    assert!(fixed_size((640, 480).into(), (640, 480).into()));
    assert!(!fixed_size((640, 480).into(), (0, 0).into()));
    assert!(x11_dialog_type(Some(WmWindowType::Dialog)));
    assert!(!x11_dialog_type(Some(WmWindowType::Normal)));
    assert_eq!(
        centered_rectangle(
            Rectangle::new((100, 50).into(), (1920, 1040).into()),
            (640, 480).into(),
        ),
        Rectangle::new((740, 330).into(), (640, 480).into())
    );
    assert_eq!(effective_gap(15, 600, (1000, 1000).into()), 15);
    assert_eq!(effective_gap(15, 10, (20, 20).into()), 9);
    assert_eq!(
        column_dimensions((100, 100).into(), 1.0, 15),
        (85, 15, (70, 70).into())
    );
    assert_eq!(
        column_dimensions((100, 100).into(), 0.5, 10),
        (45, 10, (35, 80).into())
    );
    assert_eq!(
        viewport_offset(0, Some(0), &[45, 45], 100, 10, false, true),
        0
    );
    assert_eq!(
        viewport_offset(0, Some(1), &[45, 45], 100, 10, false, true),
        0
    );
    assert_eq!(
        viewport_offset(45, None, &[45, 45, 45], 100, 10, false, true),
        45
    );
    let offset = viewport_offset(0, Some(2), &[45, 45, 45], 100, 10, false, true);
    assert_eq!(offset, 45);
    let visible_windows = [1, 2].map(|index| 10 + index * 45 - offset);
    assert_eq!(visible_windows, [10, 55]);
    assert_eq!(visible_windows[1] + 35, 100 - 10);
    assert_eq!(
        stacked_rows(50, 100, &[1.0, 1.0], 10, MIN_ROW_HEIGHT),
        [
            Rectangle::new((0, 60).into(), (0, 35).into()),
            Rectangle::new((0, 105).into(), (0, 35).into()),
        ]
    );
    assert_eq!(
        viewport_offset(0, Some(2), &[30, 50, 70], 100, 10, false, true),
        60
    );

    let mut columns = vec![Column::new(1), Column::new(2)];
    assert!(consume_or_expel_columns(&mut columns, 1, -1));
    assert_eq!(columns.len(), 1);
    assert_eq!(columns[0].windows, [1, 2]);
    assert_eq!(columns[0].focused, 1);
    columns[0].width = Some(0.5);
    assert!(consume_or_expel_columns(&mut columns, 0, 1));
    assert_eq!(columns.len(), 2);
    assert_eq!(columns[0].windows, [1]);
    assert_eq!(columns[1].windows, [2]);
    assert_eq!(columns[1].width, Some(0.5));

    let mut column = Column {
        windows: vec![1, 2, 3],
        row_weights: vec![1.0; 3],
        focused: 1,
        width: None,
    };
    assert!(swap_column_window(&mut column, -1));
    assert_eq!(column.windows, [2, 1, 3]);
    assert_eq!(column.focused, 0);
    assert!(!swap_column_window(&mut column, -1));
    assert!(swap_column_window(&mut column, 1));
    assert_eq!(column.windows, [1, 2, 3]);
    assert_eq!(column.focused, 1);

    let mut column = Column::new(1);
    cycle_column_width(&mut column, 0.6, &[0.33333, 0.5, 0.66667]);
    assert_eq!(column.width, Some(0.33333));
    cycle_column_width(&mut column, 0.6, &[0.33333, 0.5, 0.66667]);
    assert_eq!(column.width, Some(0.5));

    let geometries = vec![
        (
            "left".into(),
            Rectangle::new((0, 0).into(), (100, 100).into()),
        ),
        (
            "right".into(),
            Rectangle::new((100, 0).into(), (100, 100).into()),
        ),
        (
            "down".into(),
            Rectangle::new((0, 100).into(), (100, 100).into()),
        ),
    ];
    assert_eq!(
        directional_neighbor("left", Direction::Right, &geometries).as_deref(),
        Some("right")
    );
    assert_eq!(
        directional_neighbor("left", Direction::Down, &geometries).as_deref(),
        Some("down")
    );
    assert_eq!(next_preset(0.5, &[0.5, 0.5, 0.7]), 0.7);
    assert_eq!(next_preset(0.5, &[0.5]), 0.5);
}

#[test]
fn snapping_covers_halves_quarters_and_the_whole_screen() {
    let output = Rectangle::new((1000, 0).into(), (1000, 800).into());
    // A bar on top.
    let area = Rectangle::new((1000, 40).into(), (1000, 760).into());
    let at = |x: f64, y: f64| Snap::at(output, area, (x, y).into());
    use FloatingEdge::{End, Start};
    assert_eq!(
        at(1001.0, 400.0),
        Some(Snap {
            x: Some(Start),
            y: None
        })
    );
    assert_eq!(
        at(1999.0, 60.0),
        Some(Snap {
            x: Some(End),
            y: Some(Start)
        })
    );
    assert_eq!(
        at(1999.0, 790.0),
        Some(Snap {
            x: Some(End),
            y: Some(End)
        })
    );
    assert_eq!(at(1500.0, 35.0), Some(Snap::FULL));
    assert_eq!((at(1500.0, 400.0), at(1500.0, 799.0)), (None, None));

    let mut config = crate::config::defaults();
    config.appearance.gaps = 10;
    config.appearance.smart_gaps = false;
    let place = |snap: Snap, config: &Config| {
        let r = snap.rectangle(area, config);
        [r.loc.x, r.loc.y, r.size.w, r.size.h]
    };
    assert_eq!(
        place(
            Snap {
                x: Some(Start),
                y: None
            },
            &config
        ),
        [1010, 50, 485, 740]
    );
    assert_eq!(
        place(
            Snap {
                x: Some(End),
                y: Some(End)
            },
            &config
        ),
        [1505, 425, 485, 365]
    );
    assert_eq!(place(Snap::FULL, &config), [1010, 50, 980, 740]);
    config.appearance.smart_gaps = true;
    assert_eq!(place(Snap::FULL, &config), [1000, 40, 1000, 760]);

    // Left, up, down, down, down: half, top quarter, half, bottom quarter, free.
    let mut now = None;
    let steps =
        [(true, -1), (false, -1), (false, 1), (false, 1), (false, 1)].map(|(horizontal, delta)| {
            now = Snap::step(now, horizontal, delta);
            now
        });
    let left = |y| Some(Snap { x: Some(Start), y });
    assert_eq!(
        steps,
        [
            left(None),
            left(Some(Start)),
            left(None),
            left(Some(End)),
            None
        ]
    );
    assert_eq!(Snap::step(None, false, -1), Some(Snap::FULL));
    assert_eq!(Snap::step(Some(Snap::FULL), false, 1), None);
}

#[test]
fn dragged_windows_line_up_a_gap_apart() {
    let area = Rectangle::new((0, 0).into(), (1000, 800).into());
    let other = Rectangle::new((100, 100).into(), (300, 300).into());
    let pull = |x: i32, y: i32| {
        let at = magnetic_location(
            Rectangle::new((x, y).into(), (200, 200).into()),
            area,
            &[other],
            10,
        );
        (at.x, at.y)
    };
    assert_eq!(pull(405, 108), (410, 100), "beside it, tops level");
    assert_eq!(pull(5, 605), (10, 605), "off the screen's edge");
    assert_eq!(pull(600, 500), (600, 500), "nothing near");
}

#[test]
fn maximizing_ends_with_the_focus_on_another_tile() {
    let alone = |_| false;
    assert_eq!(keep_maximized(&[1], Some(1), alone), Some(1));
    assert_eq!(keep_maximized(&[1], Some(2), alone), None);
    // A dialog is in front of it.
    assert_eq!(keep_maximized(&[1], None, alone), Some(1));
    // One that arrives maximized takes over.
    assert_eq!(keep_maximized(&[1, 2], Some(2), alone), Some(2));
    // The next tab of its group.
    assert_eq!(keep_maximized(&[1], Some(3), |id| id == 1), Some(3));
    assert_eq!(keep_maximized(&[], Some(1), alone), None);
}

#[test]
fn layouts_cycle_per_workspace_and_honor_enabled_list() {
    let enabled = [
        LayoutMode::Scrolling,
        LayoutMode::Dwindle,
        LayoutMode::Monocle,
    ];
    let mut first = Workspace::default();
    let second = Workspace::default();
    assert!(first.cycle_layout(&enabled));
    assert_eq!(first.layout, LayoutMode::Dwindle);
    assert_eq!(second.layout, LayoutMode::Scrolling);
    assert!(!first.switch_layout(LayoutMode::MasterStack, &enabled));
    assert!(first.switch_layout(LayoutMode::Monocle, &enabled));
    assert!(first.cycle_layout(&enabled));
    assert_eq!(first.layout, LayoutMode::Scrolling);
}

/// A workspace in `layout` with no per-workspace adjustments.
fn workspace_in(layout: LayoutMode) -> Workspace {
    Workspace {
        layout,
        ..Workspace::default()
    }
}

/// `layout_rectangles` for `workspace` under the default `[layout]`.
fn tiled_rectangles(
    workspace: &Workspace,
    area: Rectangle<i32, Logical>,
    count: usize,
    gap: i32,
) -> Vec<Rectangle<i32, Logical>> {
    layout_rectangles(workspace, area, count, gap, &LayoutConfig::default())
}

#[test]
fn alternate_layout_rectangles_are_stable_and_positive() {
    let area = Rectangle::new((0, 0).into(), (1000, 800).into());
    let monocle = tiled_rectangles(&workspace_in(LayoutMode::Monocle), area, 3, 10);
    assert_eq!(
        monocle,
        vec![Rectangle::new((10, 10).into(), (980, 780).into()); 3]
    );

    let master = tiled_rectangles(&workspace_in(LayoutMode::MasterStack), area, 3, 10);
    assert_eq!(
        master[0],
        Rectangle::new((10, 10).into(), (582, 780).into())
    );
    assert_eq!(
        master[1],
        Rectangle::new((602, 10).into(), (388, 385).into())
    );
    assert_eq!(
        master[2],
        Rectangle::new((602, 405).into(), (388, 385).into())
    );

    let dwindle = tiled_rectangles(&workspace_in(LayoutMode::Dwindle), area, 4, 10);
    assert_eq!(
        dwindle[0],
        Rectangle::new((10, 10).into(), (485, 780).into())
    );
    assert_eq!(
        dwindle[1],
        Rectangle::new((505, 10).into(), (485, 385).into())
    );
    assert_eq!(
        dwindle[2],
        Rectangle::new((505, 405).into(), (238, 385).into())
    );
    assert_eq!(
        dwindle[3],
        Rectangle::new((753, 405).into(), (237, 385).into())
    );

    let tiny = tiled_rectangles(
        &workspace_in(LayoutMode::Dwindle),
        Rectangle::new((0, 0).into(), (2, 2).into()),
        8,
        15,
    );
    assert!(
        tiny.iter()
            .all(|rectangle| rectangle.size.w > 0 && rectangle.size.h > 0)
    );
}

#[test]
fn dwindle_navigation_follows_geometry() {
    let geometries = tiled_rectangles(
        &workspace_in(LayoutMode::Dwindle),
        Rectangle::new((0, 0).into(), (1000, 800).into()),
        4,
        10,
    );
    assert_eq!(
        directional_index(0, Direction::Left, &geometries, true),
        None
    );
    assert_eq!(
        directional_index(0, Direction::Right, &geometries, true),
        Some(2)
    );
    assert_eq!(
        directional_index(0, Direction::Up, &geometries, true),
        Some(1)
    );
    assert_eq!(
        directional_index(0, Direction::Down, &geometries, true),
        Some(2)
    );
    assert_eq!(
        directional_index(1, Direction::Left, &geometries, true),
        Some(0)
    );
    assert_eq!(
        directional_index(2, Direction::Left, &geometries, true),
        Some(0)
    );
    assert_eq!(
        directional_index(2, Direction::Right, &geometries, true),
        Some(3)
    );
    assert_eq!(
        directional_index(2, Direction::Up, &geometries, true),
        Some(1)
    );
    assert_eq!(
        directional_index(2, Direction::Down, &geometries, true),
        None
    );

    let diagonal = [
        Rectangle::new((100, 100).into(), (50, 50).into()),
        Rectangle::new((0, 0).into(), (50, 50).into()),
    ];
    assert_eq!(
        directional_index(0, Direction::Left, &diagonal, true),
        Some(1)
    );
}

#[test]
fn alternate_layout_ratios_resize_expected_splits() {
    let area = Rectangle::new((0, 0).into(), (1000, 800).into());
    let master = tiled_rectangles(
        &Workspace {
            master_weights: vec![1.0, 3.0, 1.0],
            ..workspace_in(LayoutMode::MasterStack)
        },
        area,
        3,
        10,
    );
    assert_eq!(
        master[1],
        Rectangle::new((602, 10).into(), (388, 554).into())
    );
    assert_eq!(
        master[2],
        Rectangle::new((602, 574).into(), (388, 216).into())
    );

    let dwindle = tiled_rectangles(
        &Workspace {
            dwindle_ratios: vec![Some(0.7), Some(0.25), Some(0.6)],
            ..workspace_in(LayoutMode::Dwindle)
        },
        area,
        4,
        10,
    );
    assert_eq!(
        dwindle[0],
        Rectangle::new((10, 10).into(), (679, 780).into())
    );
    assert_eq!(
        dwindle[1],
        Rectangle::new((699, 10).into(), (291, 193).into())
    );
    assert_eq!(
        dwindle[2],
        Rectangle::new((699, 213).into(), (169, 577).into())
    );
    assert_eq!(
        dwindle[3],
        Rectangle::new((878, 213).into(), (112, 577).into())
    );

    assert_eq!(adjusted_split_ratio(0.5, 1.0), 0.9);
    assert_eq!(adjusted_split_ratio(0.5, -1.0), 0.1);
    let alternate = [true, false, true];
    assert_eq!(dwindle_split(0, 4, true, &alternate), Some(0));
    assert_eq!(dwindle_split(0, 4, false, &alternate), None);
    assert_eq!(dwindle_split(3, 4, true, &alternate), Some(2));
    assert_eq!(dwindle_split(3, 4, false, &alternate), Some(1));
}

#[test]
fn mouse_hits_only_internal_layout_dividers() {
    let inner = Rectangle::new((10, 10).into(), (980, 780).into());
    let ratios = [Some(0.7), Some(0.25), Some(0.6)];
    assert_eq!(
        dwindle_divider_at(inner, 4, 10, &ratios, (689.0, 100.0).into(), 8),
        Some(DividerHit {
            split: 0,
            vertical: true,
            length: 970,
            distance: 0.0,
        })
    );
    assert_eq!(
        dwindle_divider_at(inner, 4, 10, &ratios, (800.0, 203.0).into(), 8).map(|hit| hit.split),
        Some(1)
    );
    assert_eq!(
        dwindle_divider_at(inner, 4, 10, &ratios, (10.0, 100.0).into(), 8),
        None
    );
    let cuts = dwindle_cuts(inner, 4, 10, &[], &DwindleConfig::default());
    let (vertical, horizontal) = dwindle_dividers_at(&cuts, (505.0, 405.0).into(), 8);
    assert!(vertical.is_some() && horizontal.is_some());
    let (master, stack) = split_rectangle(inner, true, 0.6, 10);
    assert_eq!(
        divider_distance((592.0, 100.0).into(), master, stack, true, 8),
        Some(0.0)
    );
    assert_eq!(
        divider_distance((10.0, 100.0).into(), master, stack, true, 8),
        None
    );
}

#[test]
fn layout_resize_state_is_per_workspace_and_tracks_tile_count() {
    let mut first = Workspace::default();
    let second = Workspace::default();
    first.master_count = Some(2);
    first.master_ratio = Some(0.7);
    first.dwindle_ratios = vec![Some(0.6), Some(0.4)];
    first.sync_layout_sizes(4);
    assert_eq!(first.master_ratio, Some(0.7));
    // A new split follows `layout.dwindle.split_ratio` until it is resized.
    assert_eq!(first.dwindle_ratios, [Some(0.6), Some(0.4), None]);
    assert_eq!(first.master_weights, [1.0, 1.0, 1.0, 1.0]);
    first.sync_layout_sizes(2);
    assert_eq!(first.dwindle_ratios, [Some(0.6)]);
    assert_eq!(second.master_ratio, None);
    assert!(second.dwindle_ratios.is_empty());
    let mut restored = Workspace::default();
    restored.adopt_layout_state(&first);
    assert_eq!(restored.master_count, Some(2));
    assert_eq!(restored.master_ratio, Some(0.7));
    assert_eq!(restored.dwindle_ratios, [Some(0.6)]);
}

#[test]
fn master_count_and_spatial_neighbors_are_bounded() {
    let area = Rectangle::new((0, 0).into(), (1000, 800).into());
    let split = tiled_rectangles(
        &Workspace {
            master_count: Some(2),
            ..workspace_in(LayoutMode::MasterStack)
        },
        area,
        4,
        10,
    );
    assert_eq!(split[0], Rectangle::new((10, 10).into(), (582, 385).into()));
    assert_eq!(
        split[1],
        Rectangle::new((10, 405).into(), (582, 385).into())
    );
    assert_eq!(
        split[2],
        Rectangle::new((602, 10).into(), (388, 385).into())
    );

    let all_master = tiled_rectangles(
        &Workspace {
            master_count: Some(4),
            ..workspace_in(LayoutMode::MasterStack)
        },
        area,
        4,
        10,
    );
    assert!(all_master.iter().all(|rectangle| rectangle.loc.x == 10));
    assert!(all_master.iter().all(|rectangle| rectangle.size.w == 980));

    let geometries = [
        Rectangle::new((0, 0).into(), (600, 100).into()),
        Rectangle::new((0, 100).into(), (600, 100).into()),
        Rectangle::new((600, 0).into(), (400, 60).into()),
        Rectangle::new((600, 60).into(), (400, 60).into()),
        Rectangle::new((600, 120).into(), (400, 60).into()),
    ];
    assert_eq!(master_neighbor(1, 2, true, 1, &geometries), Some(4));
    assert_eq!(master_neighbor(3, 2, true, -1, &geometries), Some(0));
    assert_eq!(master_neighbor(0, 2, true, -1, &geometries), None);
    assert_eq!(master_neighbor(2, 2, true, 1, &geometries), None);
    assert_eq!(master_neighbor(2, 2, false, 1, &geometries), Some(3));
}

#[test]
fn smart_gaps_drop_only_a_lone_windows_gaps() {
    assert_eq!(tiled_gap(1, 15, false), 15);
    assert_eq!(tiled_gap(1, 15, true), 0);
    assert_eq!(tiled_gap(2, 15, true), 15);
    assert_eq!(tiled_gap(0, 15, true), 15);
}

#[test]
fn a_lone_window_can_take_the_full_width() {
    let column = |windows: Vec<u32>| Column {
        row_weights: vec![1.0; windows.len()],
        windows,
        focused: 0,
        width: Some(0.5),
    };
    let area = Size::from((1000, 600));

    let lone = [column(vec![1])];
    assert_eq!(column_widths(&lone, area, 0.6, 0, false).1, vec![500]);
    assert_eq!(column_widths(&lone, area, 0.6, 0, true).1, vec![1000]);

    // A second window, in its own column or the same one, ends it.
    let two_columns = [column(vec![1]), column(vec![2])];
    assert_eq!(
        column_widths(&two_columns, area, 0.6, 0, true).1,
        vec![500, 500]
    );
    let stacked = [column(vec![1, 2])];
    assert_eq!(column_widths(&stacked, area, 0.6, 0, true).1, vec![500]);
}

#[test]
fn layout_options_shape_each_layout() {
    let area = Rectangle::new((0, 0).into(), (1000, 800).into());
    let workspace = |layout| Workspace {
        layout,
        ..Workspace::default()
    };

    // master_stack: the config's ratio and count, on the configured side.
    let mut config = LayoutConfig::default();
    config.master_stack.master_ratio = 0.5;
    config.master_stack.master_count = 2;
    let left = layout_rectangles(&workspace(LayoutMode::MasterStack), area, 3, 10, &config);
    assert_eq!(left[0], Rectangle::new((10, 10).into(), (485, 385).into()));
    assert_eq!(left[1], Rectangle::new((10, 405).into(), (485, 385).into()));
    assert_eq!(left[2], Rectangle::new((505, 10).into(), (485, 780).into()));
    config.master_stack.position = MasterPosition::Right;
    let right = layout_rectangles(&workspace(LayoutMode::MasterStack), area, 3, 10, &config);
    assert_eq!(
        right[0],
        Rectangle::new((505, 10).into(), (485, 385).into())
    );
    assert_eq!(right[2], Rectangle::new((10, 10).into(), (485, 780).into()));
    config.master_stack.position = MasterPosition::Top;
    let top = layout_rectangles(&workspace(LayoutMode::MasterStack), area, 3, 10, &config);
    assert_eq!(top[0], Rectangle::new((10, 10).into(), (485, 385).into()));
    assert_eq!(top[1], Rectangle::new((505, 10).into(), (485, 385).into()));
    assert_eq!(top[2], Rectangle::new((10, 405).into(), (980, 385).into()));
    config.master_stack.position = MasterPosition::Bottom;
    let bottom = layout_rectangles(&workspace(LayoutMode::MasterStack), area, 3, 10, &config);
    assert_eq!(bottom[0].loc.y, 405);
    assert_eq!(
        bottom[2],
        Rectangle::new((10, 10).into(), (980, 385).into())
    );

    // The frame round-trips, so a drag lands where it was aimed.
    let frame = MasterFrame::new(
        Rectangle::new((10, 10).into(), (980, 780).into()),
        MasterPosition::Bottom,
    );
    assert_eq!(frame.to_frame(frame.to_output(left[1])), left[1]);

    // A workspace's own adjustment still beats the config.
    let adjusted = Workspace {
        master_count: Some(1),
        ..workspace(LayoutMode::MasterStack)
    };
    config.master_stack.position = MasterPosition::Left;
    let one = layout_rectangles(&adjusted, area, 3, 10, &config);
    assert_eq!(one[0].size.h, 780);

    // dwindle: a "longest" split cuts across whichever side is longer.
    let mut config = LayoutConfig::default();
    config.dwindle.split = DwindleSplit::Longest;
    let tall = Rectangle::new((0, 0).into(), (800, 1000).into());
    let dwindle = layout_rectangles(&workspace(LayoutMode::Dwindle), tall, 2, 0, &config);
    assert_eq!(dwindle[0], Rectangle::new((0, 0).into(), (800, 500).into()));
    config.dwindle.split_ratio = 0.25;
    let dwindle = layout_rectangles(&workspace(LayoutMode::Dwindle), area, 2, 0, &config);
    assert_eq!(dwindle[0].size.w, 250);

    // monocle: gaps can be turned off.
    let mut config = LayoutConfig::default();
    config.monocle.gaps = false;
    let monocle = layout_rectangles(&workspace(LayoutMode::Monocle), area, 2, 10, &config);
    assert_eq!(monocle, vec![area; 2]);
}

#[test]
fn stacked_rows_preserve_weights_and_move_with_windows() {
    let rows = stacked_rows(0, 300, &[1.0, 2.0], 10, MIN_ROW_HEIGHT);
    assert_eq!(rows[0].size.h, 106);
    assert_eq!(rows[1].size.h, 164);

    let weights = resized_row_weights(&[106.0, 164.0], 0, 50.0, MIN_ROW_HEIGHT).unwrap();
    let rows = stacked_rows(0, 300, &weights, 10, MIN_ROW_HEIGHT);
    assert_eq!([rows[0].size.h, rows[1].size.h], [156, 114]);
    let weights = resized_row_weights(&[106.0, 164.0], 0, 1000.0, MIN_ROW_HEIGHT).unwrap();
    let rows = stacked_rows(0, 300, &weights, 10, MIN_ROW_HEIGHT);
    assert_eq!([rows[0].size.h, rows[1].size.h], [222, 48]);
    // Three rows with two adjacent short rows (e.g. reduced by titlebars) must not panic.
    let short_pair = resized_row_weights(&[576.0, 24.0, 24.0], 1, 10.0, MIN_ROW_HEIGHT).unwrap();
    assert_eq!(short_pair, [528.0, 0.0, 0.0]);
    // Zero-width work area (e.g. exclusive layer-shell covering the output) must not panic.
    assert!(column_width(0, 0.5, 0) >= 1);

    let mut columns = vec![
        Column {
            windows: vec![1, 2],
            row_weights: vec![2.0, 4.0],
            focused: 0,
            width: None,
        },
        Column::new(3),
    ];
    assert!(consume_or_expel_columns(&mut columns, 1, -1));
    assert_eq!(columns[0].row_weights, [2.0, 4.0, 3.0]);

    let mut column = Column {
        windows: vec![1, 2, 3],
        row_weights: vec![1.0, 1.0, 1.0],
        focused: 1,
        width: None,
    };
    assert!(adjust_row_weights(&mut column, -0.05));
    assert!((column.row_weights[1] - 0.85).abs() < f64::EPSILON);
    assert!((column.row_weights[2] - 1.15).abs() < f64::EPSILON);
    assert!(adjust_row_weights(&mut column, 0.05));
    assert!(
        column
            .row_weights
            .iter()
            .zip([1.0, 1.0, 1.0])
            .all(|(actual, expected)| (actual - expected).abs() < f64::EPSILON)
    );
    column.focused = 2;
    assert!(adjust_row_weights(&mut column, 0.05));
    assert!((column.row_weights.iter().sum::<f64>() - 3.0).abs() < f64::EPSILON);
    column.row_weights[2] = 0.0;
    assert!(!adjust_row_weights(&mut column, -0.05));
    assert!(!adjust_row_weights(&mut Column::new(1), 0.05));
}

#[test]
fn easing_is_bounded_and_monotonic() {
    assert_eq!(ease_out_cubic(0.0), 0.0);
    assert_eq!(ease_out_cubic(1.0), 1.0);
    // Out-of-range input is clamped rather than extrapolated.
    assert_eq!(ease_out_cubic(-1.0), 0.0);
    assert_eq!(ease_out_cubic(2.0), 1.0);
    // Decelerating: past the halfway point in time, past it in distance.
    assert!(ease_out_cubic(0.5) > 0.5);
    let mut previous = 0.0;
    for step in 1..=10 {
        let current = ease_out_cubic(f64::from(step) / 10.0);
        assert!(current > previous, "not monotonic at {step}");
        previous = current;
    }
}

#[test]
fn workspaces_slide_side_by_side_and_turn_around_without_a_jump() {
    let duration = Duration::from_millis(200);
    let slide = |span, offset, now| {
        WorkspaceSlide::new(false, 0, Vec::new(), span, offset, now, duration)
    };
    // The next workspace comes from the right, the one it replaces starts in place.
    let mut there = slide(1920, 0, Duration::ZERO);
    assert_eq!((there.arriving(), there.leaving()), ((1920, 0).into(), (0, 0).into()));
    let turn = Duration::from_millis(80);
    assert!(there.advance(turn));
    assert_eq!(there.arriving().x - there.leaving().x, 1920);
    // Going back halfway, both are drawn where they were.
    let mut back = slide(-1920, there.arriving().x, turn);
    assert_eq!((back.arriving(), back.leaving()), (there.leaving(), there.arriving()));
    assert!(!back.advance(turn + duration));
    assert_eq!((back.arriving().x, back.leaving().x), (0, 1920));

    let down = WorkspaceSlide::new(true, 0, Vec::new(), 1080, 0, Duration::ZERO, duration);
    assert_eq!(down.arriving(), (0, 1080).into());
}

#[test]
fn animation_interpolates_then_snaps_to_target() {
    let animation = WindowAnimation {
        start: Duration::from_millis(100),
        duration: Duration::from_millis(200),
        from: (0, 100).into(),
        to: (400, 100).into(),
        fade_in: false,
    };

    assert_eq!(
        animation.position(Duration::from_millis(100)),
        (0, 100).into()
    );
    assert!(!animation.finished(Duration::from_millis(100)));

    // Eased, so it is already past halfway at the halfway point.
    let middle = animation.position(Duration::from_millis(200));
    assert!(middle.x > 200 && middle.x < 400, "unexpected {middle:?}");
    assert_eq!(middle.y, 100);

    // Landing exactly on target matters: this is what stops a window from
    // being stranded a pixel short once repainting ceases.
    assert_eq!(
        animation.position(Duration::from_millis(300)),
        (400, 100).into()
    );
    assert!(animation.finished(Duration::from_millis(300)));
    assert_eq!(
        animation.position(Duration::from_secs(9)),
        (400, 100).into()
    );

    // Without fade_in the window is always fully opaque.
    assert_eq!(animation.opacity(Duration::from_millis(150)), 1.0);
}

#[test]
fn a_newly_mapped_window_fades_instead_of_sliding() {
    let mut animations = HashMap::new();
    let now = Duration::from_millis(500);
    let duration = Some(Duration::from_millis(200));

    // No current position means the window was just mapped.
    let position = start_motion(&mut animations, 1, None, (10, 20).into(), now, duration);
    assert_eq!(position, (10, 20).into());
    let animation = &animations[&1];
    assert!(animation.fade_in);
    assert_eq!(animation.from, animation.to);
    assert_eq!(animation.opacity(now), 0.0);
    assert_eq!(animation.opacity(now + Duration::from_millis(200)), 1.0);
}

#[test]
fn motion_starts_where_the_window_currently_sits() {
    let mut animations = HashMap::new();
    let now = Duration::from_millis(500);
    let duration = Some(Duration::from_millis(200));

    // A move records a glide and keeps the window at its old spot for now.
    let from = Point::from((0, 0));
    let position = start_motion(
        &mut animations,
        1,
        Some(from),
        (100, 0).into(),
        now,
        duration,
    );
    assert_eq!(position, from);
    assert_eq!(animations[&1].to, (100, 0).into());
    assert!(!animations[&1].fade_in);

    // Re-running the layout at the same target must not restart the glide.
    let later = now + Duration::from_millis(100);
    let mid = animations[&1].position(later);
    let position = start_motion(
        &mut animations,
        1,
        Some(mid),
        (100, 0).into(),
        later,
        duration,
    );
    assert_eq!(position, mid);
    assert_eq!(animations[&1].start, now, "glide was restarted");

    // Retargeting mid-flight starts from where it visually is.
    let position = start_motion(
        &mut animations,
        1,
        Some(mid),
        (0, 50).into(),
        later,
        duration,
    );
    assert_eq!(position, mid);
    assert_eq!(animations[&1].from, mid);
    assert_eq!(animations[&1].to, (0, 50).into());

    // Once the glide has run its course, a settled window holds no state.
    // While it is still in flight the entry survives, which is what keeps
    // repeated layouts from restarting it.
    let done = later + Duration::from_millis(200);
    let settled = Point::from((0, 50));
    start_motion(&mut animations, 1, Some(settled), settled, done, duration);
    assert!(animations.is_empty());
}

#[test]
fn disabling_animations_snaps_and_forgets() {
    let mut animations = HashMap::new();
    let now = Duration::from_millis(500);
    start_motion(
        &mut animations,
        1,
        Some((0, 0).into()),
        (100, 0).into(),
        now,
        Some(Duration::from_millis(200)),
    );
    assert!(!animations.is_empty());

    // Turning animations off mid-glide drops straight to the target.
    let position = start_motion(
        &mut animations,
        1,
        Some((40, 0).into()),
        (100, 0).into(),
        now,
        None,
    );
    assert_eq!(position, (100, 0).into());
    assert!(animations.is_empty());
}

#[test]
fn only_exclusive_upper_layers_take_keyboard_focus() {
    assert!(is_exclusive_keyboard_layer(
        Layer::Top,
        KeyboardInteractivity::Exclusive
    ));
    assert!(is_exclusive_keyboard_layer(
        Layer::Overlay,
        KeyboardInteractivity::Exclusive
    ));
    assert!(!is_exclusive_keyboard_layer(
        Layer::Top,
        KeyboardInteractivity::OnDemand
    ));
    assert!(!is_exclusive_keyboard_layer(
        Layer::Bottom,
        KeyboardInteractivity::Exclusive
    ));
}

#[test]
fn fullscreen_aspect_fit_and_pointer_mapping() {
    let exact = aspect_fit(
        Rectangle::new((0, 0).into(), (1920, 1080).into()),
        (1920, 1080).into(),
    )
    .unwrap();
    assert_eq!(exact.scale, 1.0);
    assert_eq!(exact.target, Rectangle::from_size((1920.0, 1080.0).into()));

    let column = aspect_fit(
        Rectangle::new((0, 0).into(), (960, 1080).into()),
        (1920, 1080).into(),
    )
    .unwrap();
    assert_eq!(
        column.target,
        Rectangle::new((480.0, 0.0).into(), (960.0, 1080.0).into())
    );

    let lower_resolution = aspect_fit(
        Rectangle::new((0, 0).into(), (1280, 720).into()),
        (1920, 1080).into(),
    )
    .unwrap();
    assert_eq!(lower_resolution.scale, 1.5);
    assert_eq!(
        lower_resolution.source_point((960.0, 540.0).into()),
        (640.0, 360.0).into()
    );

    let four_three = aspect_fit(
        Rectangle::new((0, 0).into(), (1024, 768).into()),
        (1920, 1080).into(),
    )
    .unwrap();
    assert_eq!(four_three.target.loc, (240.0, 0.0).into());
    assert_eq!(four_three.target.size, (1440.0, 1080.0).into());
    assert!(aspect_fit(Rectangle::default(), (1920, 1080).into()).is_none());
}

#[test]
fn floating_resize_tracks_edges_and_stays_in_work_area() {
    let area = Rectangle::new((0, 0).into(), (1000, 800).into());
    let initial = Rectangle::new((250, 200).into(), (500, 400).into());
    let limits = ((48, 48).into(), (i32::MAX, i32::MAX).into());
    assert_eq!(default_floating_size(area.size), (500, 400).into());
    assert_eq!(
        floating_resize_edges((250.0, 200.0).into(), initial, 8),
        (Some(FloatingEdge::Start), Some(FloatingEdge::Start))
    );
    assert_eq!(
        floating_resize_edges((500.0, 400.0).into(), initial, 8),
        (None, None)
    );
    assert_eq!(
        floating_resize_edges((750.0, 600.0).into(), initial, 8),
        (Some(FloatingEdge::End), Some(FloatingEdge::End))
    );

    assert_eq!(
        resized_floating_rectangle(
            initial,
            Some(FloatingEdge::Start),
            Some(FloatingEdge::Start),
            (100.0, 50.0).into(),
            area,
            limits,
        ),
        Rectangle::new((350, 250).into(), (400, 350).into())
    );
    assert_eq!(
        resized_floating_rectangle(
            initial,
            Some(FloatingEdge::End),
            Some(FloatingEdge::End),
            (1000.0, 1000.0).into(),
            area,
            limits,
        ),
        Rectangle::new((250, 200).into(), (750, 600).into())
    );
    assert_eq!(
        resized_floating_rectangle(
            initial,
            Some(FloatingEdge::Start),
            Some(FloatingEdge::Start),
            (1000.0, 1000.0).into(),
            area,
            limits,
        ),
        Rectangle::new((702, 552).into(), (48, 48).into())
    );
    // One that hangs off the screen keeps the edges that are not dragged, and
    // no app is made larger than it wants to be.
    let hanging = Rectangle::new((-100, 200).into(), (500, 400).into());
    let resize = |x, delta: (f64, f64), limits| {
        resized_floating_rectangle(hanging, x, None, delta.into(), area, limits)
    };
    assert_eq!(
        resize(Some(FloatingEdge::End), (50.0, 0.0), limits),
        Rectangle::new((-100, 200).into(), (550, 400).into())
    );
    assert_eq!(
        resize(Some(FloatingEdge::Start), (-50.0, 0.0), limits),
        hanging
    );
    assert_eq!(
        resize(
            Some(FloatingEdge::End),
            (300.0, 0.0),
            (limits.0, (600, 600).into())
        ),
        Rectangle::new((-100, 200).into(), (600, 400).into())
    );
}

#[test]
fn window_borders_can_be_grabbed_without_a_key() {
    use FloatingEdge::{End, Start};
    let frame = Rectangle::new((100, 100).into(), (400, 300).into());
    let at = |x: f64, y: f64| border_edges((x, y).into(), frame);
    assert_eq!(at(95.0, 250.0), Some((Some(Start), None)));
    assert_eq!(at(502.0, 250.0), Some((Some(End), None)));
    assert_eq!(at(300.0, 98.0), Some((None, Some(Start))));
    assert_eq!(at(300.0, 405.0), Some((None, Some(End))));
    // Near its end an edge is a corner.
    assert_eq!(at(110.0, 98.0), Some((Some(Start), Some(Start))));
    assert_eq!(at(503.0, 390.0), Some((Some(End), Some(End))));
    // The window itself, and what is well away from it.
    assert_eq!(at(110.0, 110.0), None);
    assert_eq!(at(91.0, 250.0), None);
    assert_eq!(at(95.0, 420.0), None);

    use smithay::input::pointer::CursorIcon;
    assert_eq!(
        resize_cursor((Some(End), Some(End))),
        CursorIcon::NwseResize
    );
    assert_eq!(
        resize_cursor((Some(End), Some(Start))),
        CursorIcon::NeswResize
    );
    assert_eq!(resize_cursor((None, Some(Start))), CursorIcon::NsResize);
}

#[test]
fn floating_windows_may_hang_off_the_screen_but_stay_in_reach() {
    let area = Rectangle::new((0, 40).into(), (1000, 760).into());
    let at = |x, y| reachable_location(area, (400, 300).into(), (x, y).into());
    assert_eq!(at(-100, 700), (-100, 700).into());
    assert_eq!(at(-900, 0), (160 - 400, 40).into());
    assert_eq!(at(2000, 2000), (840, 752).into());
}

#[test]
fn scratchpad_geometry_uses_percentages_and_each_edge() {
    let area = Rectangle::new((100, 50).into(), (1000, 800).into());
    let mut config = ScratchpadConfig {
        name: "term".into(),
        command: vec!["kitty".into()],
        app_id: "rougarou-term".into(),
        edge: ScratchpadEdge::Top,
        center: false,
        size: [50.0, 50.0],
        position: None,
        margin: 20,
        autostart: false,
        hide_on_focus_loss: false,
    };
    let rectangle = configured_scratchpad_rectangle(&config, area);
    assert_eq!(
        rectangle,
        Rectangle::new((350, 70).into(), (500, 400).into())
    );
    assert_eq!(
        hidden_scratchpad_location(config.edge, area, rectangle),
        (350, -350).into()
    );
    config.edge = ScratchpadEdge::Right;
    let rectangle = configured_scratchpad_rectangle(&config, area);
    assert_eq!(rectangle.loc, (580, 250).into());
    assert_eq!(
        hidden_scratchpad_location(config.edge, area, rectangle),
        (1100, 250).into()
    );
}
