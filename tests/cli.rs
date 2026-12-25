use std::{
    io::{Read, Write},
    os::unix::net::UnixListener,
    process::Command,
};

#[test]
fn commands_reach_the_shell_through_its_socket() {
    let dir = std::env::temp_dir().join(format!(
        "rougarou-cli-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("rougarou-shell-wayland-test.sock");
    let listener = UnixListener::bind(&path).unwrap();
    {
        let mut child = Command::new(env!("CARGO_BIN_EXE_rougarou"))
            .env("XDG_RUNTIME_DIR", &dir)
            .env("WAYLAND_DISPLAY", "wayland-test")
            .args(["msg", "panel-toggle", "launcher"])
            .spawn()
            .unwrap();
        listener.set_nonblocking(true).unwrap();
        let start = std::time::Instant::now();
        let mut stream = loop {
            if let Ok((socket, _)) = listener.accept() {
                break socket;
            }
            assert!(start.elapsed().as_secs() < 5);
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        let mut command = String::new();
        stream.read_to_string(&mut command).unwrap();
        assert!(command.ends_with("\x1epanel-toggle launcher"));
        stream.write_all(b"ok\n").unwrap();
        drop(stream);
        assert!(child.wait().unwrap().success());
    }
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn binary_reports_its_installed_name() {
    let output = Command::new(env!("CARGO_BIN_EXE_rougarou"))
        .arg("--version")
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(
        output.stdout,
        concat!("rougarou ", env!("CARGO_PKG_VERSION"), "\n").as_bytes()
    );
}

#[test]
fn template_catalog_works_without_wayland() {
    let output = Command::new(env!("CARGO_BIN_EXE_rougarou"))
        .env_remove("WAYLAND_DISPLAY")
        .args(["theme", "--list-templates"])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(
        String::from_utf8(output.stdout)
            .unwrap()
            .contains("alacritty")
    );
}

#[test]
fn validate_checks_the_requested_file() {
    let exe = env!("CARGO_BIN_EXE_rougarou");
    let valid = Command::new(exe)
        .args(["config", "validate", "assets/shell/templates/builtin.toml"])
        .output()
        .unwrap();
    assert!(valid.status.success());
    let missing = Command::new(exe)
        .args(["config", "validate", "missing-config-file.toml"])
        .output()
        .unwrap();
    assert!(!missing.status.success());
}

#[test]
fn merged_export_keeps_custom_keys_and_completion_scripts_cover_shell_commands() {
    let dir = std::env::temp_dir().join(format!("rougarou-export-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let config = dir.join("config/rougarou/shell");
    let state = dir.join("state/rougarou");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::create_dir_all(&state).unwrap();
    std::fs::write(
        config.join("test.toml"),
        "dock.enabled=true\nextra.name='fixture'",
    )
    .unwrap();
    std::fs::write(state.join("settings.toml"), "dock.enabled=false").unwrap();
    for mode in ["merged", "full"] {
        let result = Command::new(env!("CARGO_BIN_EXE_rougarou"))
            .env("ROUGAROU_CONFIG_HOME", dir.join("config"))
            .env("ROUGAROU_STATE_HOME", dir.join("state"))
            .args(["config", "export", mode])
            .output()
            .unwrap();
        assert!(result.status.success());
        let values: toml::Value =
            toml::from_str(std::str::from_utf8(&result.stdout).unwrap()).unwrap();
        assert_eq!(values["extra"]["name"].as_str(), Some("fixture"));
        assert_eq!(values["dock"]["enabled"].as_bool(), Some(false));
        assert_eq!(values.get("bar").is_some(), mode == "full");
    }
    for shell in ["bash", "fish", "zsh"] {
        let result = Command::new(env!("CARGO_BIN_EXE_rougarou"))
            .args(["completions", shell])
            .output()
            .unwrap();
        assert!(result.status.success());
        let text = String::from_utf8(result.stdout).unwrap();
        assert!(text.contains("settings-open-widget") && text.contains("screenshot-region"));
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn restore_puts_app_settings_back_and_turns_them_off() {
    let home = std::env::temp_dir().join(format!("rougarou-restore-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let (state, config) = (
        home.join("state/rougarou"),
        home.join("config/foot/foot.ini"),
    );
    let keep = state.join("backups/foot");
    for dir in [&keep, config.parent().unwrap()] {
        std::fs::create_dir_all(dir).unwrap();
    }
    let (was, themed) = (
        "[main]\nfont=Mono\n",
        "[main]\ninclude=rougarou\nfont=Mono\n",
    );
    std::fs::write(
        state.join("settings.toml"),
        "[theme]\napps = [\"foot\"]\nsync_color_scheme = true\n[dock]\nenabled = false\n",
    )
    .unwrap();
    std::fs::write(keep.join("1-foot.ini"), was).unwrap();
    std::fs::write(&config, themed).unwrap();
    std::fs::write(keep.join("state.json"), format!("{{\"files\":[{{\"path\":{config:?},\"copy\":\"1-foot.ini\",\"after\":{themed:?},\"lost\":[]}}]}}")).unwrap();
    let run = || {
        let output = Command::new(env!("CARGO_BIN_EXE_rougarou"))
            .env("HOME", &home)
            .env("XDG_STATE_HOME", home.join("state"))
            .env("XDG_CONFIG_HOME", home.join("config"))
            .env_remove("ROUGAROU_STATE_HOME")
            .env_remove("ROUGAROU_CONFIG_HOME")
            // Nothing its scripts run may reach the real session.
            .env_remove("DBUS_SESSION_BUS_ADDRESS")
            .env_remove("WAYLAND_DISPLAY")
            .args(["theme", "--restore"])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    };
    assert_eq!(run(), "foot: settings put back\n");
    assert_eq!(std::fs::read_to_string(&config).unwrap(), was);
    let settings: toml::Table = std::fs::read_to_string(state.join("settings.toml"))
        .unwrap()
        .parse()
        .unwrap();
    assert!(settings["theme"]["apps"].as_array().unwrap().is_empty());
    assert_eq!(
        settings["theme"]["sync_color_scheme"].as_bool(),
        Some(false)
    );
    assert_eq!(settings["dock"]["enabled"].as_bool(), Some(false));
    // Again there is nothing to do.
    assert!(run().starts_with("No app"));
    std::fs::remove_dir_all(home).unwrap();
}
