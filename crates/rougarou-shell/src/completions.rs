pub const MESSAGES: &str = "annotate bar-auto-hide-set bar-hide bar-layer-set bar-reserve-toggle bar-show bar-switcher bar-toggle bluetooth-disable bluetooth-enable bluetooth-status bluetooth-toggle brightness-down brightness-list-backlight-devices brightness-osd brightness-set brightness-up caffeine-disable caffeine-enable caffeine-toggle clipboard-clear clipboard-copy clipboard-text color-scheme-get color-scheme-set config-reload display-keep display-revert dock-hide dock-reload dock-show dock-toggle drive-eject drive-list drive-open drive-show keyboard-backlight-down keyboard-backlight-osd keyboard-backlight-set keyboard-backlight-toggle keyboard-backlight-up keyboard-layout-cycle launch-app launch-default log-level-set log-level-status look-switcher media mic-mute mic-volume-down mic-volume-osd mic-volume-set mic-volume-up nightlight-disable nightlight-enable nightlight-force-toggle nightlight-toggle notification-clear-active notification-clear-history notification-dnd-set notification-dnd-status notification-dnd-toggle notification-invoke-latest notification-show open-file osd-disable osd-enable osd-toggle pairing-accept pairing-reject panel-close panel-open panel-toggle power-cycle power-set profile-list profile-save profile-show profile-use record-start record-status record-stop record-toggle rougarou-layout screenshot-annotate screenshot-fullscreen screenshot-region screenshot-window session settings-close settings-open settings-open-widget settings-toggle status taskbar-cycle theme-apply theme-list theme-mode-get theme-mode-set theme-mode-toggle theme-next theme-previous theme-wallpaper-next theme-wallpaper-previous theme-wallpaper-random volume-down volume-mute volume-osd volume-set volume-up wallpaper-get wallpaper-next wallpaper-previous wallpaper-random wallpaper-set welcome wifi-disable wifi-enable wifi-status wifi-toggle window-switcher workspace-alert-add workspace-alert-add-window workspace-alert-clear workspace-alert-clear-all workspace-alert-status workspace-switch";

pub fn write(shell: &str) -> super::Result<()> {
    let root = "compositor shell msg config completions theme dmenu --nested --capture-preview --help --version";
    let groups = [
        ("msg", MESSAGES),
        ("config", "validate export"),
        ("completions", "bash fish zsh"),
        ("theme", "--list-templates --restore"),
        ("dmenu", "-p"),
        ("compositor", "--nested"),
    ];
    match shell {
        "bash" => {
            println!(
                "_rougarou() {{\n local opts='{root}'\n case \"$COMP_CWORD:${{COMP_WORDS[1]}}\" in"
            );
            for (name, words) in groups {
                println!("  2:{name}) opts='{words}' ;;");
            }
            println!(
                "  1:*) ;;\n  *) return ;;\n esac\n COMPREPLY=( $(compgen -W \"$opts\" -- \"${{COMP_WORDS[COMP_CWORD]}}\") )\n}}\ncomplete -F _rougarou rougarou"
            );
        }
        "fish" => {
            for bin in ["rougarou"] {
                println!("complete -c {bin} -f -n '__fish_use_subcommand' -a '{root}'");
                for (name, words) in groups {
                    println!(
                        "complete -c {bin} -f -n '__fish_seen_subcommand_from {name}' -a '{words}'"
                    );
                }
            }
        }
        "zsh" => {
            println!(
                "#compdef rougarou\nif (( CURRENT == 2 )); then\n compadd -- {root}\nelif (( CURRENT == 3 )); then\n case $words[2] in"
            );
            for (name, words) in groups {
                println!("  {name}) compadd -- {words} ;;");
            }
            println!(" esac\nfi");
        }
        _ => return Err("Expected bash, fish or zsh".into()),
    }
    Ok(())
}
