# Rust port status

Preview means at least one implementation path exists. Full behavioral compatibility has not been established. Pending marks work that still requires a Rust implementation or equivalent regression coverage.

## Desktop features

| Area | Preview | Pending |
| --- | --- | --- |
| Compositor | Existing Smithay sources, direct and nested entry points, IPC and XWayland | Verify both backends with the new shell |
| Shell | Per-output layers, integer scaling, keyboard and pointer, shared-memory drawing | Fractional scaling, accessibility, animations, full GPU shell rendering, hotplug verification |
| Bar and dock | Top bar, workspace state, clock, layout, title, grouped app icons, running indicators, automatic dock width | Custom placement and widgets, tray, hiding, drag and drop, overflow scrolling |
| Launcher | GIO applications, PNG and SVG icons, keyboard search, hover and wheel paging, dmenu, window list | Calculator, emoji, wallpaper search, held-modifier switching, thumbnails |
| Controls | CPU, memory, battery or uptime, month view, speaker, microphone and backlight levels, Wi-Fi and Bluetooth power switches, temporary settings | Full settings editor, network selection, Bluetooth pairing, weather, calendar sync and reminders, media status |
| Notifications | Shell-generated toast, DND and level indicators | D-Bus service, actions, history and per-monitor indicator placement |
| Appearance | PNG wallpaper, palettes, light and dark, template inventory | Generated palettes, transitions, wallpaper automation, template application and translations |
| Session security | Compositor-side lock protocol retained | Lock UI, PAM, fingerprint, idle, Polkit, crash recovery and clipboard migration |
| Other services | Existing compositor capture and gamma protocols | Screenshot tools, clipboard history, night light, hooks, profiles, setup, desktop widgets and hot corners |
| Distribution | Arch and Fedora preview recipes | Live tests, install and upgrade verification, startup and memory comparisons, login session rollout |

## Shell commands

Of 118 commands in `paw2-shell/src/cli/schema_msg.h:805`, 58 have at least partial handling. See `src/shell/mod.rs:367`, `src/shell/services.rs:17` and `src/shell/radio.rs:21`. Scope qualifiers and response formats may differ. No parity claim is implied.

| Command | Status |
| --- | --- |
| `annotate` | Pending |
| `bar-auto-hide-set` | Pending |
| `bar-hide` | Preview |
| `bar-layer-set` | Pending |
| `bar-reserve-toggle` | Pending |
| `bar-show` | Preview |
| `bar-toggle` | Preview |
| `bluetooth-disable` | Preview |
| `bluetooth-enable` | Preview |
| `bluetooth-status` | Preview |
| `bluetooth-toggle` | Preview |
| `brightness-down` | Preview |
| `brightness-list-backlight-devices` | Pending |
| `brightness-osd` | Preview |
| `brightness-set` | Preview |
| `brightness-up` | Preview |
| `caffeine-disable` | Pending |
| `caffeine-enable` | Pending |
| `caffeine-toggle` | Pending |
| `clipboard-clear` | Pending |
| `clipboard-copy` | Pending |
| `clipboard-text` | Pending |
| `color-scheme-get` | Pending |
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
| `keyboard-backlight-down` | Pending |
| `keyboard-backlight-osd` | Pending |
| `keyboard-backlight-set` | Pending |
| `keyboard-backlight-toggle` | Pending |
| `keyboard-backlight-up` | Pending |
| `keyboard-layout-cycle` | Preview |
| `lockscreen-widgets-edit` | Pending |
| `lockscreen-widgets-exit` | Pending |
| `lockscreen-widgets-toggle-edit` | Pending |
| `log-level-set` | Pending |
| `log-level-status` | Pending |
| `media` | Preview |
| `mic-mute` | Preview |
| `mic-volume-down` | Preview |
| `mic-volume-osd` | Preview |
| `mic-volume-set` | Preview |
| `mic-volume-up` | Preview |
| `network-toggle` | Pending |
| `nightlight-disable` | Pending |
| `nightlight-enable` | Pending |
| `nightlight-force-toggle` | Pending |
| `nightlight-toggle` | Pending |
| `notification-clear-active` | Preview |
| `notification-clear-history` | Pending |
| `notification-dnd-set` | Preview |
| `notification-dnd-status` | Preview |
| `notification-dnd-toggle` | Preview |
| `notification-invoke-latest` | Pending |
| `notification-show` | Preview |
| `paw2-layout` | Preview |
| `osd-disable` | Preview |
| `osd-enable` | Preview |
| `osd-toggle` | Preview |
| `panel-close` | Preview |
| `panel-open` | Preview |
| `panel-toggle` | Preview |
| `power-cycle` | Pending |
| `power-set` | Preview |
| `screenshot-annotate` | Pending |
| `screenshot-fullscreen` | Pending |
| `screenshot-region` | Pending |
| `session` | Pending |
| `settings-close` | Preview |
| `settings-open` | Preview |
| `settings-open-widget` | Pending |
| `settings-toggle` | Preview |
| `status` | Preview |
| `taskbar-cycle` | Preview |
| `templates-apply` | Pending |
| `theme-apply` | Pending |
| `theme-list` | Pending |
| `theme-mode-get` | Preview |
| `theme-mode-set` | Preview |
| `theme-mode-toggle` | Preview |
| `theme-next` | Pending |
| `theme-previous` | Pending |
| `theme-wallpaper-next` | Pending |
| `theme-wallpaper-previous` | Pending |
| `theme-wallpaper-random` | Pending |
| `volume-down` | Preview |
| `volume-mute` | Preview |
| `volume-osd` | Preview |
| `volume-set` | Preview |
| `volume-up` | Preview |
| `wallpaper-get` | Preview |
| `wallpaper-next` | Pending |
| `wallpaper-previous` | Pending |
| `wallpaper-random` | Pending |
| `wallpaper-set` | Preview |
| `wifi-disable` | Preview |
| `wifi-enable` | Preview |
| `wifi-status` | Preview |
| `wifi-toggle` | Preview |
| `window-switcher` | Preview |
| `workspace-alert-add` | Pending |
| `workspace-alert-add-window` | Pending |
| `workspace-alert-clear` | Pending |
| `workspace-alert-clear-all` | Pending |
| `workspace-alert-status` | Pending |
| `workspace-switch` | Preview |

The other legacy entry points are defined in `paw2-shell/src/cli/schema_root.h:37`. Config validation, template listing, daemon startup and dmenu are partial. Completions, Firefox theming, config export and wallpaper palette generation are pending.

## Widget topics

The following documentation topics still require standalone widget parity. Integrated controls are listed above.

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
