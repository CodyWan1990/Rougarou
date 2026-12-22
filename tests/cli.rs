use std::{io::{Read,Write},os::unix::{net::UnixListener, process::CommandExt},process::Command};

#[test]
fn legacy_and_unified_commands_use_the_same_socket() {
    let dir = std::env::temp_dir().join(format!("paw2-cli-{}-{}",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("paw2-shell-wayland-test.sock");
    let listener = UnixListener::bind(&path).unwrap();
    for name in ["paw-MAX","paw2","paw2-shell"] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_paw-MAX"))
            .arg0(name)
            .env("XDG_RUNTIME_DIR",&dir)
            .env("WAYLAND_DISPLAY","wayland-test")
            .args(["msg","panel-toggle","launcher"])
            .spawn().unwrap();
        listener.set_nonblocking(true).unwrap();
        let start = std::time::Instant::now();
        let mut stream = loop {
            if let Ok((socket,_))=listener.accept(){break socket}
            assert!(start.elapsed().as_secs()<5);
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
    let output = Command::new(env!("CARGO_BIN_EXE_paw-MAX"))
        .arg("--version").output().unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, concat!("paw-MAX ", env!("CARGO_PKG_VERSION"), "\n").as_bytes());
}

#[test]
fn shell_help_does_not_start_a_session() {
    let output = Command::new(env!("CARGO_BIN_EXE_paw-MAX"))
        .arg0("paw2-shell").arg("--help").output().unwrap();
    assert!(output.status.success());
    assert!(String::from_utf8(output.stdout).unwrap().contains("paw-MAX msg"));
}

#[test]
fn template_catalog_works_without_wayland() {
    let output = Command::new(env!("CARGO_BIN_EXE_paw-MAX"))
        .env_remove("WAYLAND_DISPLAY")
        .args(["theme", "--list-templates"]).output().unwrap();
    assert!(output.status.success());
    assert!(String::from_utf8(output.stdout).unwrap().contains("alacritty"));
}

#[test]
fn validate_checks_the_requested_file() {
    let exe = env!("CARGO_BIN_EXE_paw-MAX");
    let valid = Command::new(exe)
        .args(["config", "validate", "assets/shell/templates/builtin.toml"])
        .output().unwrap();
    assert!(valid.status.success());
    let missing = Command::new(exe)
        .args(["config", "validate", "missing-config-file.toml"])
        .output().unwrap();
    assert!(!missing.status.success());
}

#[test]
fn merged_export_keeps_custom_keys_and_completion_scripts_cover_shell_commands() {
    let dir = std::env::temp_dir().join(format!("paw-export-{}",std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let config = dir.join("config/paw2-shell");
    let state = dir.join("state/paw2-shell");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::create_dir_all(&state).unwrap();
    std::fs::write(config.join("test.toml"), "dock.enabled=true\nextra.name='fixture'").unwrap();
    std::fs::write(state.join("settings.toml"), "dock.enabled=false").unwrap();
    for mode in ["merged","full"] {
        let result = Command::new(env!("CARGO_BIN_EXE_paw-MAX"))
            .env("PAW2_SHELL_CONFIG_HOME",dir.join("config")).env("PAW2_SHELL_STATE_HOME",dir.join("state"))
            .args(["config","export",mode]).output().unwrap();
        assert!(result.status.success());
        let values:toml::Value = toml::from_str(std::str::from_utf8(&result.stdout).unwrap()).unwrap();
        assert_eq!(values["extra"]["name"].as_str(),Some("fixture"));
        assert_eq!(values["dock"]["enabled"].as_bool(),Some(false));
        assert_eq!(values.get("bar").is_some(),mode=="full");
    }
    for shell in ["bash","fish","zsh"] {
        let result=Command::new(env!("CARGO_BIN_EXE_paw-MAX")).args(["completions",shell]).output().unwrap();
        assert!(result.status.success());
        let text=String::from_utf8(result.stdout).unwrap();
        assert!(text.contains("settings-open-widget") && text.contains("screenshot-region"));
    }
    std::fs::remove_dir_all(dir).unwrap();
}
