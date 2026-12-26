use super::*;

    // Guards the only raw pointer write in Rougarou driven by client-chosen values.
    #[test]
    fn shm_bounds_reject_a_buffer_that_does_not_fit() {
        // 4 rows of 100 bytes, tightly packed, exactly filling the mapping.
        assert!(shm_fits(0, 100, 400, 100, 4));
        // Padded rows: the last one ends at 3 * 128 + 100.
        assert!(shm_fits(0, 128, 484, 100, 4));
        assert!(!shm_fits(0, 128, 483, 100, 4));

        // A stride narrower than a row would have each row overwrite the last.
        assert!(!shm_fits(0, 99, 4096, 100, 4));

        // The offset counts against the mapping.
        assert!(shm_fits(96, 100, 496, 100, 4));
        assert!(!shm_fits(96, 100, 400, 100, 4));

        // Values picked to wrap: unchecked, `stride * height` is 0 and the
        // whole copy would look like it fits in nothing at all.
        assert!(!shm_fits(0, usize::MAX / 2, usize::MAX, 100, 4));
        assert!(!shm_fits(usize::MAX, 100, usize::MAX, 100, 4));
    }

    #[test]
    fn a_copied_monitor_is_seen_whole() {
        let place = |a: (i32, i32), b: (i32, i32)| {
            let (at, size) = fit(a.into(), b.into());
            (at.x, at.y, size.w, size.h)
        };
        assert_eq!(place((3440, 1440), (1920, 1080)), (0, 138, 1920, 804));
        assert_eq!(place((1280, 720), (2560, 1440)), (0, 0, 2560, 1440));
        assert_eq!(place((1080, 1920), (1920, 1080)), (656, 0, 608, 1080));
    }

    #[test]
    fn selects_closest_monitor_mode() {
        let modes = [
            ((2560, 1440), 120_000),
            ((2560, 1440), 199_999),
            ((1920, 1080), 240_000),
        ];
        assert_eq!(best_mode(&modes, (2560, 1440), 200_000), Some(1));
        assert_eq!(best_mode(&modes, (3840, 2160), 120_000), None);
        assert!(refresh_matches(199_999, 200_000));
        assert!(refresh_matches(199_500, 200_000));
        assert!(!refresh_matches(199_000, 200_000));
    }

    #[test]
    fn a_new_output_lands_in_the_same_gap_a_reload_would_pack_it_into() {
        // Hot-plug and config-reload used to run different algorithms: this
        // placed at the rightmost edge, `automatic_positions` gap-packed. A
        // 1920-wide hole at x=0 has to swallow a 1920-wide monitor either way.
        let existing = [Rectangle::new(
            (1920, 0).into(),
            Size::<i32, Logical>::from((2560, 1440)),
        )];
        assert_eq!(
            automatic_position(existing.into_iter(), (1920, 1080).into()),
            Point::<i32, Logical>::from((0, 0))
        );
        assert_eq!(
            automatic_position(existing.into_iter(), (3840, 2160).into()),
            Point::<i32, Logical>::from((4480, 0))
        );
        assert_eq!(
            automatic_position(std::iter::empty(), (1920, 1080).into()),
            Point::<i32, Logical>::from((0, 0))
        );
    }

    #[test]
    fn packs_automatic_outputs_around_fixed_positions() {
        let outputs = [
            ((1920, 1080).into(), None),
            ((2560, 1440).into(), Some((2560, 0).into())),
            ((1920, 1080).into(), None),
        ];

        assert_eq!(
            automatic_positions(&outputs),
            [(0, 0).into(), (2560, 0).into(), (5120, 0).into()]
        );
    }

    #[test]
    fn an_overlapping_configured_position_is_placed_automatically() {
        // DP-1 moved to the left while DP-2 still claims x = 0.
        let outputs = [
            ((2560, 1440).into(), Some((0, 0).into())),
            ((2560, 1440).into(), Some((0, 0).into())),
        ];
        assert_eq!(
            automatic_positions(&outputs),
            [(0, 0).into(), (2560, 0).into()]
        );
    }
