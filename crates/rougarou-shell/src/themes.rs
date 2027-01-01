//! Looks: drawing one as a small desktop, and changing the one there is in a single go.
use super::{
    appearance::{Plan, Themes},
    draw::Rect,
    preferences::Change,
    profiles::working,
    view::View,
    *,
};
use std::path::{Path, PathBuf};

/// Surface, its variant, text, and the four accents of a palette.
pub type Look = [u32; 7];

pub fn look(palette: &Value, light: bool) -> Look {
    [
        "mSurface",
        "mSurfaceVariant",
        "mOnSurface",
        "mPrimary",
        "mSecondary",
        "mTertiary",
        "mError",
    ]
    .map(|key| settings::color(palette, light, key, 0xff808080))
}

/// A small desktop in the colours of a look, over its pictures side by side.
pub fn scene(
    v: &View,
    rect @ [x, y, w, h]: Rect,
    look: Option<Look>,
    walls: &[&Path],
    pictures: &pictures::Pictures,
) {
    let (c, settings) = (v.c, v.settings);
    let round = [settings.radius(8.); 4];
    let [surface, variant, ink, a, b, d, e] = look.unwrap_or_else(|| {
        [
            "surface",
            "surface_variant",
            "on_surface",
            "outline",
            "outline",
            "outline",
            "outline",
        ]
        .map(|r| settings.role(r))
    });
    c.gradient(rect, round, true, &[(0., variant), (1., surface)]);
    let slice = w / walls.len().max(1) as f64;
    for (i, path) in walls.iter().enumerate() {
        // Only the outer corners are round.
        let (first, last) = (
            if i == 0 { round[0] } else { 0. },
            if i + 1 == walls.len() { round[0] } else { 0. },
        );
        pictures.draw(
            c,
            path,
            [x + i as f64 * slice, y, slice, h],
            [first, last, last, first],
        );
    }
    // Everything is drawn as if the desktop were 320 wide.
    let k = w / 320.;
    let r = |n: f64| [settings.radius(n) * k; 4];
    let block = |[bx, by, bw, bh]: Rect, radius: f64, color: u32| {
        c.fill([x + bx * k, y + by * k, bw * k, bh * k], r(radius), color)
    };
    let (long, tall) = (320., h / k);
    c.clip(rect, round, || {
        block([0., 0., long, 13.], 0., surface);
        block([5., 3.5, 14., 6.], 3., a);
        for i in 0..3 {
            block([22. + 9. * f64::from(i), 3.5, 6., 6.], 3., variant);
        }
        block([142., 4.5, 36., 4.], 2., ink);
        for (i, color) in [b, d, a].into_iter().enumerate() {
            block([288. + 9. * i as f64, 3.5, 6., 6.], 3., color);
        }
        // A window, a card beside it and the dock.
        let foot = tall - 34.;
        block([26., 30., 158., foot - 30.], 6., surface);
        c.border(
            [x + 26. * k, y + 30. * k, 158. * k, (foot - 30.) * k],
            r(6.),
            1.,
            a,
        );
        block([26., 30., 158., 12.], 6., variant);
        block([33., 34.5, 34., 3.], 1.5, style::alpha(ink, 0.5));
        for (i, (wide, color)) in [
            (0.5, a),
            (0.85, ink),
            (0.7, ink),
            (0.4, b),
            (0.62, ink),
            (0.3, d),
        ]
        .into_iter()
        .enumerate()
        {
            let at = 51. + 12. * i as f64;
            if at + 8. < foot {
                block(
                    [36., at, 138. * wide, 4.],
                    2.,
                    if color == ink {
                        style::alpha(ink, 0.6)
                    } else {
                        color
                    },
                );
            }
        }
        block([200., 30., 96., 50.], 6., surface);
        block([207., 37., 16., 16.], 4., a);
        block([229., 39., 54., 4.], 2., ink);
        block([229., 47., 36., 4.], 2., style::alpha(ink, 0.5));
        block([207., 62., 82., 5.], 2.5, variant);
        block([207., 62., 50., 5.], 2.5, a);
        block([121., tall - 25., 78., 20.], 6., surface);
        for (i, color) in [a, b, d, e].into_iter().enumerate() {
            block([126. + 18. * i as f64, tall - 21., 13., 13.], 4., color);
        }
    });
}

/// What was there before the last change of the look.
pub struct Undo {
    changes: Vec<Change>,
    themes: Option<Value>,
    files: Vec<File>,
    /// What the change left, of the settings that do something.
    left: Vec<Change>,
}

/// A file and what goes into it, or nothing for one that goes away.
pub type File = (PathBuf, Option<Vec<u8>>);

/// The values these settings have in what this shell saved, to put them back.
fn kept(saved: &toml::Value, changes: &[Change]) -> Vec<Change> {
    changes
        .iter()
        .map(|(path, _)| {
            (
                path.clone(),
                path.iter().try_fold(saved, |v, k| v.get(k)).cloned(),
            )
        })
        .collect()
}

/// The values these settings have now in what was saved here. Those of the compositor are whole sections, and
/// one that is not there goes away again, so that the user's own file counts.
fn standing(changes: &[Change]) -> Result<Vec<Change>> {
    let (windows, shell): (Vec<Change>, Vec<Change>) =
        changes.iter().cloned().partition(|(path, _)| path[0] == "rougarou");
    let mut all = kept(&settings::layers()?.1, &shell);
    if !windows.is_empty() {
        let own = crate::config::editor::Editor::open()?.own()?;
        all.extend(windows.iter().map(|(path, _)| (path[..2].to_vec(), own.get(&path[1]).cloned())));
    }
    Ok(all)
}

impl Shell {
    /// Saves settings that belong to a look together with a change to the saved looks and to files, if any, and remembers how it was.
    /// Those under `rougarou` are whole sections of the compositor's.
    pub fn restyle(
        &mut self,
        changes: &[Change],
        themes: Option<&dyn Fn(&mut Value)>,
        files: Vec<File>,
    ) -> Result<()> {
        let (windows, shell): (Vec<Change>, Vec<Change>) =
            changes.iter().cloned().partition(|(path, _)| path[0] == "rougarou");
        let bare = |changes: &[Change]| -> Vec<Change> {
            let own = changes.iter().filter(|(path, _)| path[0] == "rougarou");
            own.map(|(path, value)| (path[1..].to_vec(), value.clone())).collect()
        };
        // Files that come along may be what makes them valid.
        if files.is_empty() && !shell.is_empty() {
            settings::check(&shell)?;
        }
        let mut compositor = None;
        if !windows.is_empty() {
            compositor = Some(crate::config::editor::Editor::open()?);
        }
        let mut undo = Undo {
            changes: standing(changes)?,
            themes: None,
            left: vec![],
            files: files
                .iter()
                .map(|(path, _)| (path.clone(), std::fs::read(path).ok()))
                .collect(),
        };
        let write = |path: &Path, data: Option<&Vec<u8>>| -> Result<()> {
            match data {
                Some(data) => {
                    if let Some(dir) = path.parent() {
                        std::fs::create_dir_all(dir)?;
                    }
                    Ok(crate::config::editor::write(
                        path,
                        std::str::from_utf8(data)?,
                    )?)
                }
                None => std::fs::remove_file(path).or_else(|err| {
                    if err.kind() == std::io::ErrorKind::NotFound {
                        Ok(())
                    } else {
                        Err(err.into())
                    }
                }),
            }
        };
        if let Some(editor) = &mut compositor {
            editor.change(&bare(&windows))?;
        }
        // The files come first, for settings may need them, and saved looks last: one is only marked as in use when it is.
        let done = files
            .iter()
            .try_for_each(|(path, data)| write(path, data.as_ref()))
            .and_then(|()| {
                if shell.is_empty() {
                    Ok(())
                } else {
                    settings::edit(&shell)
                }
            });
        if done.is_err() {
            // All of it is tried, and what went wrong first is what gets reported.
            let windows = compositor.map(|mut editor| editor.change(&bare(&undo.changes)));
            let files = undo.files.iter().map(|(path, before)| write(path, before.as_ref()));
            for err in windows.into_iter().chain(files).filter_map(Result::err) {
                tracing::warn!(%err, "could not put the look back");
            }
        }
        done?;
        if let Some(change) = themes {
            undo.themes = Some(Themes::edit(change)?);
        }
        undo.left = working(&standing(&undo.changes)?);
        self.look_undo = Some(undo);
        if let Some(w) = &mut self.preferences {
            w.can_undo();
        }
        if changes
            .iter()
            .any(|(path, _)| path[0] == "wallpaper" && !path[1].starts_with("transition"))
        {
            self.rotated = None;
        }
        let reply = self.message("config-reload");
        reply
            .strip_prefix("error:")
            .map_or(Ok(()), |err| Err(err.trim().into()))
    }

    /// Puts back what the last change of the look replaced. Doing it twice brings the change back.
    pub fn undo_look(&mut self) -> Result<()> {
        let Some(undo) = &self.look_undo else {
            return Ok(());
        };
        if working(&standing(&undo.changes)?) != undo.left {
            return Err("You changed some of these settings since, such as key binds, and undoing would lose that.".into());
        }
        let undo = self.look_undo.take().expect("it was there");
        let themes = undo
            .themes
            .clone()
            .map(|before| move |doc: &mut Value| *doc = before.clone());
        let done = self.restyle(
            &undo.changes,
            themes.as_ref().map(|t| t as &dyn Fn(&mut Value)),
            undo.files.clone(),
        );
        // Still there to try again.
        if done.is_err() && self.look_undo.is_none() {
            self.look_undo = Some(undo);
        }
        done
    }

    /// Does what a command about the look says, and saves it.
    pub fn apply_look(&mut self, line: &str) -> Result<()> {
        let Plan { changes, themes } = self.settings.plan(line)?;
        let record = themes.map(|themes| move |doc: &mut Value| themes.record(doc));
        self.restyle(
            &changes,
            record.as_ref().map(|r| r as &dyn Fn(&mut Value)),
            vec![],
        )
    }

    /// Takes the colours from the wallpaper when that is asked for, also after it changed by itself.
    pub fn poll_colors(&mut self) {
        let colors = self.settings.theme.colors();
        if !colors.is_from_picture() {
            self.coloured = None;
            return;
        }
        let wanted = (colors, self.settings.leading());
        if self.coloured.as_ref() == Some(&wanted) {
            return;
        }
        match wanted.0.palette(Some(&wanted.1)) {
            Some(palette) => {
                (self.settings.palette, self.settings.palette_name) =
                    (Some(palette), wanted.0.title())
            }
            None if generate::busy() => return,
            None => tracing::warn!(picture = %wanted.1.display(), "no colours from this wallpaper"),
        }
        self.coloured = Some(wanted);
        if let Some(w) = &mut self.preferences {
            w.changed("");
        }
        for s in self.surfaces.iter_mut() {
            s.dirty = true;
        }
        self.redraw();
    }
}

#[test]
fn undo_puts_back_exactly_what_was_saved() {
    let saved: toml::Value =
        toml::from_str("theme.builtin='Nord'\nwallpaper.outputs.DP-1.path='/a.png'").unwrap();
    let path = |key: &str| key.split('.').map(String::from).collect::<Vec<_>>();
    let changes = vec![
        (path("theme.builtin"), Some("One".into())),
        (path("theme.mode"), Some("light".into())),
        (path("wallpaper.outputs"), None),
    ];
    let undo = kept(&saved, &changes);
    let mut now = saved.clone();
    for (path, value) in changes.into_iter().chain(undo) {
        crate::config::editor::put(&mut now, &path, value).unwrap();
    }
    assert_eq!(now, saved);
}
