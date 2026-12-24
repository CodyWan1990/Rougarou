# Rust port status

Preview means at least one implementation path exists. Full behavioral compatibility has not been established. Pending marks work that still requires a Rust implementation or equivalent regression coverage.

## Desktop features

| Area | Preview | Pending |
| --- | --- | --- |
| Compositor | Existing Smithay sources, direct and nested entry points, IPC and XWayland | Verify both backends with the new shell |
| Shell | Per-output layers, integer and fractional scaling, menus and tooltips as popups, keyboard and pointer, shared-memory rendering, panel and toast transitions | Accessibility, animation timing, GPU shell rendering and hotplug verification |
| Bar and dock | Original geometry, capsules, gestures and tooltips, checked side by side with `tools/ui-compare.sh` on horizontal bars and docks. Workspace alerts, auto-hide, magnification, tray items with menus, dock menus with application actions | Side-by-side check of vertical bars and docks, live pointer checks, multiple bars per output, capsule groups, tray drawer, drag and drop, overflow scrolling and remaining widgets |
| Launcher | GIO apps, full and simple layouts, grid and list, categories, recents, frequency sorting, package badges, application menu with desktop actions, provider overview, calculator, emoji, windows, panels, wallpapers, session, settings, dmenu. Window switcher as carousel or compact strip with held modifiers. Compared side by side with the original | Original fuzzy ranking, dragging pins into order, remaining options, window thumbnails in a live direct session |
| Control Center | All twelve original tabs, checked side by side with `tools/ui-compare.sh` at the user's settings, at defaults, in light mode and at 1.5 scale. Attached to the bar, sidebar and page switching, application volumes, Wi-Fi with passwords, VPN, Bluetooth pairing without codes, album art and visualizer, weather, charge limits, screen time | Live checks of Wi-Fi, Bluetooth and battery hardware and of the pointer, 802.1X forms, cellular, Bluetooth codes, calendar accounts and events, weather effects and cache, external monitor brightness |
| Settings | Original window, pages, section order, cards and controls, search, bar widget editor with groups, display canvas, per-monitor overrides, configuration export. Pages and widget sheets compared side by side at the user's settings, at defaults, in light mode and at 1.5 scale. Colour, glyph, session, idle and filter dialogs follow the original's source but were not compared on screen | Adding, renaming and deleting bars, renaming widgets and idle steps, calendar accounts, support report, desktop widget editor, live idle time, interface scale outside the window, settings whose feature is pending elsewhere, live pointer and keyboard checks |
| Keyboard & Shortcuts | Original editor layout, compared side by side. Recording, reset, conflict checks, persistent bindings, app picker, custom commands and supported shell actions | Additional shell actions, live Wayland verification |
| Notifications | Direct-session D-Bus service, actions, sent pictures, original toast and level-indicator cards, IPC toasts, DND, indicators and 50 recent messages in memory | Persistent history, inline replies and per-monitor placement |
| Appearance | Asynchronous wallpaper loading, installed image codecs, crossfades, scheduled light and dark, Themes and Wallpaper panels compared side by side, favourites, folders, sorting, icon themes with inheritance, template inventory | Custom and generated palettes, theme editor, plain-colour and per-monitor wallpapers, wallpaper automation, template application and translations |
| Session security | Compositor lock protocol, idle inhibition, original session menu with countdowns and shortcuts, direct-session power actions, lock screen with the original login box, PAM, lock before sleep, logind lock and unlock, recovery after a shell crash | Lock screen forecast, album art, widgets, transitions, fingerprint and grace period, idle lock, Polkit |
| Capture | Focused display, region crop, live overlay, freeze, pen and undo, PNG save or copy | Image-file annotation, more drawing tools, monitor picker, combined outputs, rotated screens and live checks |
| Other services | Clipboard history panel (in memory only), manual and solar night light | Encrypted clipboard storage, automatic paste, hooks, profiles, setup, desktop widgets and hot corners |
| Distribution | Arch and Fedora preview recipes | Live tests, install and upgrade verification, startup and memory comparisons, login session rollout |

[Reference inventory](REFERENCE.md) summarizes source groups and registered widgets. Run `python3 tools/port-audit.py` with the original sibling checkout to compare the command checklist and completions, check test names, and verify bundled assets byte for byte. The inventory measures coverage of the checklist. It cannot establish behavioral parity.

## Shell commands

Of 118 commands in `paw2-shell/src/cli/schema_msg.h:805`, 104 have at least partial handling. See `Shell::command` in `src/shell/mod.rs:698`, and `devices.rs`, `appearance.rs` and `status.rs` beside it. Scope qualifiers and response formats may differ. No parity claim is implied.

| Command | Status |
| --- | --- |
| `annotate` | Preview |
| `bar-auto-hide-set` | Preview |
| `bar-hide` | Preview |
| `bar-layer-set` | Preview |
| `bar-reserve-toggle` | Preview |
| `bar-show` | Preview |
| `bar-toggle` | Preview |
| `bluetooth-disable` | Preview |
| `bluetooth-enable` | Preview |
| `bluetooth-status` | Preview |
| `bluetooth-toggle` | Preview |
| `brightness-down` | Preview |
| `brightness-list-backlight-devices` | Preview |
| `brightness-osd` | Preview |
| `brightness-set` | Preview |
| `brightness-up` | Preview |
| `caffeine-disable` | Preview |
| `caffeine-enable` | Preview |
| `caffeine-toggle` | Preview |
| `clipboard-clear` | Preview |
| `clipboard-copy` | Preview |
| `clipboard-text` | Preview |
| `color-scheme-get` | Preview |
| `color-scheme-set` | Preview |
| `config-reload` | Preview |
| `desktop-widgets-edit` | Pending |
| `desktop-widgets-exit` | Pending |
| `desktop-widgets-hide` | Pending |
| `desktop-widgets-show` | Pending |
| `desktop-widgets-toggle` | Pending |
| `desktop-widgets-toggle-edit` | Pending |
| `dock-hide` | Preview |
| `dock-reload` | Preview |
| `dock-show` | Preview |
| `dock-toggle` | Preview |
| `dpms-off` | Pending |
| `dpms-on` | Pending |
| `effects-profile-set` | Pending |
| `keyboard-backlight-down` | Preview |
| `keyboard-backlight-osd` | Preview |
| `keyboard-backlight-set` | Preview |
| `keyboard-backlight-toggle` | Preview |
| `keyboard-backlight-up` | Preview |
| `keyboard-layout-cycle` | Preview |
| `lockscreen-widgets-edit` | Pending |
| `lockscreen-widgets-exit` | Pending |
| `lockscreen-widgets-toggle-edit` | Pending |
| `log-level-set` | Preview |
| `log-level-status` | Preview |
| `media` | Preview |
| `mic-mute` | Preview |
| `mic-volume-down` | Preview |
| `mic-volume-osd` | Preview |
| `mic-volume-set` | Preview |
| `mic-volume-up` | Preview |
| `network-toggle` | Pending |
| `nightlight-disable` | Preview |
| `nightlight-enable` | Preview |
| `nightlight-force-toggle` | Preview |
| `nightlight-toggle` | Preview |
| `notification-clear-active` | Preview |
| `notification-clear-history` | Preview |
| `notification-dnd-set` | Preview |
| `notification-dnd-status` | Preview |
| `notification-dnd-toggle` | Preview |
| `notification-invoke-latest` | Preview |
| `notification-show` | Preview |
| `rougarou-layout` | Preview |
| `osd-disable` | Preview |
| `osd-enable` | Preview |
| `osd-toggle` | Preview |
| `panel-close` | Preview |
| `panel-open` | Preview |
| `panel-toggle` | Preview |
| `power-cycle` | Preview |
| `power-set` | Preview |
| `screenshot-annotate` | Preview |
| `screenshot-fullscreen` | Preview |
| `screenshot-region` | Preview |
| `screenshot-window` | Preview |
| `session` | Preview |
| `settings-close` | Preview |
| `settings-open` | Preview |
| `settings-open-widget` | Preview |
| `settings-toggle` | Preview |
| `status` | Preview |
| `taskbar-cycle` | Preview |
| `templates-apply` | Pending |
| `theme-apply` | Preview |
| `theme-list` | Preview |
| `theme-mode-get` | Preview |
| `theme-mode-set` | Preview |
| `theme-mode-toggle` | Preview |
| `theme-next` | Preview |
| `theme-previous` | Preview |
| `theme-wallpaper-next` | Preview |
| `theme-wallpaper-previous` | Preview |
| `theme-wallpaper-random` | Preview |
| `volume-down` | Preview |
| `volume-mute` | Preview |
| `volume-osd` | Preview |
| `volume-set` | Preview |
| `volume-up` | Preview |
| `wallpaper-get` | Preview |
| `wallpaper-next` | Preview |
| `wallpaper-previous` | Preview |
| `wallpaper-random` | Preview |
| `wallpaper-set` | Preview |
| `wifi-disable` | Preview |
| `wifi-enable` | Preview |
| `wifi-status` | Preview |
| `wifi-toggle` | Preview |
| `window-switcher` | Preview |
| `workspace-alert-add` | Preview |
| `workspace-alert-add-window` | Preview |
| `workspace-alert-clear` | Preview |
| `workspace-alert-clear-all` | Preview |
| `workspace-alert-status` | Preview |
| `workspace-switch` | Preview |

The other legacy entry points are defined in `paw2-shell/src/cli/schema_root.h:37`. Config validation and export, Bash/Fish/Zsh completions, template listing, daemon startup and dmenu are partial. Firefox theming and wallpaper palette generation are pending.

## Widget topics

The original widget topics below still need individual parity checks. See `Bar::widget` in `src/shell/bar.rs` for available bar controls. Unsupported widget IDs are skipped.

active-window, audio-visualizer, battery, bluetooth, brightness, caffeine, clipboard, clock, control-center, custom-button, keyboard-layout, launcher, lock-keys, media, network, nightlight, notifications, power-profile, privacy, screenshot, session, settings, spacer, sysmon, taskbar, text, theme-mode, tray, volume, wallpaper, weather, workspaces.

## Regression inventory

The following 138 original test files remain pending for equivalent coverage. The original fixtures stay in the sibling project. Current Rust checks cover the compositor, command dispatch, selected settings, rendering, menu selection, workspace targeting and service arguments.

- [ ] `animation_manager_test.cpp`
- [ ] `annotation_document_test.cpp`
- [ ] `annotation_raster_test.cpp`
- [ ] `app_identity_test.cpp`
- [ ] `audio_glyphs_test.cpp`
- [ ] `audio_media_class_test.cpp`
- [ ] `audio_route_selection_test.cpp`
- [ ] `battery_health_test.cpp`
- [ ] `battery_hook_state_test.cpp`
- [ ] `bluetooth_property_integration_test.cpp`
- [ ] `bluetooth_uuid_names_test.cpp`
- [ ] `brightness_service_test.cpp`
- [ ] `button_layout_test.cpp`
- [ ] `cairo_text_renderer_test.cpp`
- [ ] `caldav_client_test.cpp`
- [ ] `calendar_cache_permissions_test.cpp`
- [ ] `calendar_credential_store_test.cpp`
- [ ] `calendar_discovery_state_test.cpp`
- [ ] `calendar_reminder_monitor_test.cpp`
- [ ] `calendar_reminders_test.cpp`
- [ ] `calendar_view_passed_event_test.cpp`
- [ ] `capsule_group_lane_override_test.cpp`
- [ ] `capsule_group_reconcile_test.cpp`
- [ ] `cli_help_test.cpp`
- [ ] `cli_parse_test.cpp`
- [ ] `cli_schema_test.cpp`
- [ ] `clipboard_service_test.cpp`
- [ ] `clipboard_storage_permissions_test.cpp`
- [ ] `config_migration_test.cpp`
- [ ] `config_override_mutation_test.cpp`
- [ ] `config_path_resolution_test.cpp`
- [ ] `config_schema_roundtrip_test.cpp`
- [ ] `config_validate_cli_test.sh`
- [ ] `config_wallpaper_precedence_test.cpp`
- [ ] `config_widget_test.cpp`
- [ ] `context_menu_popup_test.cpp`
- [ ] `cpu_freq_test.cpp`
- [ ] `cpu_stat_test.cpp`
- [ ] `cpu_temp_sensor_test.cpp`
- [ ] `desktop_entry_launch_test.cpp`
- [ ] `desktop_entry_localization_test.cpp`
- [ ] `desktop_entry_symlink_test.cpp`
- [ ] `disk_mounts_test.cpp`
- [ ] `dock_edge_overlap_test.cpp`
- [ ] `dock_pinned_apps_test.cpp`
- [ ] `enterprise_credentials_test.cpp`
- [ ] `event_link_test.cpp`
- [ ] `event_merge_test.cpp`
- [ ] `fcitx_status_test.cpp`
- [ ] `fingerprint_authenticator_integration_test.cpp`
- [ ] `firefox_theme_manifest_test.cpp`
- [ ] `freedesktop_key_file_test.cpp`
- [ ] `grid_item_cursor_test.cpp`
- [ ] `hook_manager_test.cpp`
- [ ] `i18n_language_tag_test.cpp`
- [ ] `i18n_supported_languages_test.cpp`
- [ ] `ical_parser_test.cpp`
- [ ] `ico_decoder_test.cpp`
- [ ] `icon_resolver_test.cpp`
- [ ] `idle_manager_test.cpp`
- [ ] `image_file_loader_data_uri_test.cpp`
- [ ] `image_orientation_test.cpp`
- [ ] `image_source_log_test.cpp`
- [ ] `inotify_test.cpp`
- [ ] `input_area_test.cpp`
- [ ] `input_dispatcher_test.cpp`
- [ ] `input_password_mode_test.cpp`
- [ ] `input_readline_shortcuts_test.cpp`
- [ ] `ipc_service_test.cpp`
- [ ] `iwd_diagnostics_test.cpp`
- [ ] `jxl_decoder_test.cpp`
- [ ] `kde_color_scheme_test.cpp`
- [ ] `keyboard_layout_label_test.cpp`
- [ ] `lane_selection_token_test.cpp`
- [ ] `location_service_test.cpp`
- [ ] `lockscreen_session_actions_test.cpp`
- [ ] `log_test.cpp`
- [ ] `math_provider_test.cpp`
- [ ] `monitor_selector_test.cpp`
- [ ] `network_display_test.cpp`
- [ ] `network_manager_connections_integration_test.cpp`
- [ ] `network_manager_security_test.cpp`
- [ ] `notification_dnd_test.cpp`
- [ ] `notification_filter_test.cpp`
- [ ] `notification_history_dismiss_test.cpp`
- [ ] `notification_history_image_bounds_test.cpp`
- [ ] `notification_history_utf8_test.cpp`
- [ ] `notification_inline_reply_test.cpp`
- [ ] `notification_internal_history_test.cpp`
- [ ] `notification_reply_integration_test.cpp`
- [ ] `path_browse_test.cpp`
- [ ] `paw2_backend_test.cpp`
- [ ] `paw2_config_writer_test.cpp`
- [ ] `pipewire_test.cpp`
- [ ] `process_test.cpp`
- [ ] `scheme_test.cpp`
- [ ] `screencopy_connection_isolation_test.cpp`
- [ ] `scrollbar_geometry_test.cpp`
- [ ] `secret_collection_probe_integration_test.cpp`
- [ ] `secret_store_test.cpp`
- [ ] `security_primitives_test.cpp`
- [ ] `settings_paw2_test.cpp`
- [ ] `signal_test.cpp`
- [ ] `state_store_test.cpp`
- [ ] `string_utils_test.cpp`
- [ ] `surface_blur_region_test.cpp`
- [ ] `system_monitor_service_test.cpp`
- [ ] `taskbar_widget_test.cpp`
- [ ] `template_apply_notify_test.cpp`
- [ ] `template_apply_shutdown_test.cpp`
- [ ] `template_hook_async_test.cpp`
- [ ] `template_hook_runner_test.cpp`
- [ ] `template_undo_signal_test.sh`
- [ ] `theme_presets_test.cpp`
- [ ] `theme_shell_mode_test.cpp`
- [ ] `time_format_presets_test.cpp`
- [ ] `time_format_test.cpp`
- [ ] `toplevel_thumbnail_capture_test.cpp`
- [ ] `tray_identifier_test.cpp`
- [ ] `tray_registration_integration_test.cpp`
- [ ] `upower_charge_limit_integration_test.cpp`
- [ ] `upower_charge_limit_test.cpp`
- [ ] `upower_device_catalog_test.cpp`
- [ ] `uri_test.cpp`
- [ ] `vdir_reader_test.cpp`
- [ ] `virtual_grid_view_gesture_test.cpp`
- [ ] `wallpaper_scan_symlink_test.cpp`
- [ ] `wallpaper_shuffle_state_test.cpp`
- [ ] `wayland_output_scale_test.cpp`
- [ ] `wayland_toplevels_identity_test.cpp`
- [ ] `webp_decoder_test.cpp`
- [ ] `widget_action_test.cpp`
- [ ] `widget_definition_test.cpp`
- [ ] `widget_settings_schema_test.cpp`
- [ ] `window_switcher_membership_test.cpp`
- [ ] `window_switcher_shortcut_state_test.cpp`
- [ ] `workspace_alert_service_test.cpp`
- [ ] `workspaces_widget_test.cpp`
