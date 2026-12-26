//! Choosing how the windows of a monitor are tiled: the popup of the bar's layout widget, and its commands.
use super::{
    draw::{Font, Rect},
    popup::Content,
    preferences::catalog::tr,
    style::{FONT_BODY, FONT_CAPTION, FONT_TITLE, SPACE_MD, SPACE_SM},
    *,
};

const PAD: f64 = 14.;
const CARD: [f64; 2] = [122., 96.];
const HEAD: f64 = 34.;
const FOOT: f64 = 30.;

pub struct Layouts {
    output: String,
    names: Vec<String>,
    current: String,
    pub over: Option<usize>,
    pub scroll: f64,
}

/// What a layout does with windows.
fn about(name: &str) -> &'static str {
    match name {
        "scrolling" => "Columns side by side that you scroll through.",
        "dwindle" => "Each new window takes half of the space that is left.",
        "master_stack" => "A large main window, with the others stacked beside it.",
        "monocle" => "One window at a time fills the screen.",
        "floating" => "Windows overlap and stay where you put them.",
        _ => "",
    }
}

/// The layout `by` places along, starting over at the ends.
fn along(names: &[&str], current: &str, by: isize) -> Option<usize> {
    let from = names.iter().position(|n| *n == current).unwrap_or(0);
    (!names.is_empty()).then(|| (from as isize + by).rem_euclid(names.len() as isize) as usize)
}

impl Layouts {
    pub fn size(&self) -> (f64, f64) {
        let n = self.names.len().max(1) as f64;
        (
            n * (CARD[0] + SPACE_SM) - SPACE_SM + 2. * PAD,
            HEAD + CARD[1] + FOOT + 2. * PAD,
        )
    }

    fn card(i: usize) -> Rect {
        let x = PAD + i as f64 * (CARD[0] + SPACE_SM);
        [x, PAD + HEAD, CARD[0], CARD[1]]
    }

    /// The card at a point, measured from the corner of the popup.
    pub fn at(&self, px: f64, py: f64) -> Option<usize> {
        (0..self.names.len()).find(|i| {
            let [x, y, w, h] = Self::card(*i);
            (x..x + w).contains(&px) && (y..y + h).contains(&py)
        })
    }

    /// Moves the highlight with the arrow keys, from the layout in use.
    pub fn step(&mut self, by: isize) {
        let names: Vec<_> = self.names.iter().map(String::as_str).collect();
        let from = self.over.map_or(self.current.as_str(), |i| names[i]);
        self.over = along(&names, from, by);
    }

    /// The command that uses the highlighted card.
    pub fn choice(&self) -> Option<Value> {
        let layout = self.names.get(self.over?)?;
        Some(json!({"cmd":"set-layout","layout":layout,"output":self.output}))
    }

    pub fn output(&self) -> &str {
        &self.output
    }

    /// Follows the compositor. Tells whether another layout is in use now.
    pub fn follow(&mut self, state: &Value) -> bool {
        let now = in_use(state, &self.output).unwrap_or_default();
        let new = now != self.current;
        self.current = now.into();
        new
    }

    pub fn draw(&self, c: &Canvas, settings: &Settings, [x, y, w, h]: Rect) {
        let (ink, quiet, accent) = (
            settings.role("on_surface"),
            settings.role("on_surface_variant"),
            settings.role("primary"),
        );
        let font = |size, weight| Font {
            family: &settings.font_family,
            size,
            weight,
        };
        let title = c.line(font(FONT_TITLE, 700), "Window Layout", None);
        c.write(&title, x + PAD, y + PAD, ink);
        let output = c.line(font(FONT_CAPTION, 400), &self.output, None);
        c.write(
            &output,
            x + w - PAD - output.w,
            y + PAD + (title.h - output.h) / 2.,
            quiet,
        );
        for (i, name) in self.names.iter().enumerate() {
            let [cx, cy, cw, ch] = Self::card(i);
            let (cx, cy) = (x + cx, y + cy);
            let (on, hot) = (*name == self.current, self.over == Some(i));
            let round = [settings.radius(10.); 4];
            let back = if on {
                style::alpha(accent, 0.18)
            } else {
                style::alpha(
                    settings.role("surface_variant"),
                    if hot { 0.9 } else { 0.5 },
                )
            };
            c.fill([cx, cy, cw, ch], round, back);
            c.border(
                [cx, cy, cw, ch],
                round,
                if on || hot { 2. } else { 1. },
                if on || hot {
                    accent
                } else {
                    style::alpha(settings.role("outline"), 0.6)
                },
            );
            art::tiles(
                c,
                [cx + 14., cy + 13., cw - 28., 46.],
                name,
                if on || hot { accent } else { quiet },
                style::alpha(ink, 0.22),
            );
            let key = format!(
                "settings.schema.rougarou.layout.names.{}",
                name.replace('_', "-")
            );
            let label = c.line(
                font(FONT_CAPTION, if on { 700 } else { 400 }),
                tr(&key),
                Some(cw - 8.),
            );
            let color = if on { accent } else { ink };
            c.write(
                &label,
                cx + (cw - label.w) / 2.,
                cy + ch - label.h - 9.,
                color,
            );
        }
        let told = self.over.map_or(self.current.as_str(), |i| &self.names[i]);
        let text = c.line(font(FONT_BODY, 400), about(told), Some(w - 2. * PAD));
        c.write(&text, x + (w - text.w) / 2., y + h - PAD - text.h, quiet);
    }
}

fn in_use<'a>(state: &'a Value, output: &str) -> Option<&'a str> {
    let all = state["outputs"].as_array()?;
    all.iter().find(|o| o["name"] == output)?["layout"].as_str()
}

/// The layout `by` places after the one a monitor uses.
fn next(state: &Value, output: &str, by: isize) -> Option<String> {
    let names: Vec<_> = state["layouts"]
        .as_array()?
        .iter()
        .filter_map(Value::as_str)
        .collect();
    along(&names, in_use(state, output)?, by).map(|i| names[i].into())
}

impl Shell {
    /// Goes `by` layouts along on a monitor.
    pub fn cycle_layout(&mut self, output: &str, by: isize) {
        let Some(layout) = next(&self.snapshot, output, by) else {
            return;
        };
        self.control
            .action(json!({"cmd":"set-layout","layout":layout,"output":output}));
        // Quick turns of the wheel go on from here before the compositor answers.
        if let Some(outputs) = self.snapshot["outputs"].as_array_mut()
            && let Some(o) = outputs.iter_mut().find(|o| o["name"] == output)
        {
            o["layout"] = layout.into();
        }
        self.redraw_surfaces();
    }

    /// `rougarou-layout next`, `prev`, `select` or the name of one, on the monitor asked from or the focused one.
    pub fn layout_command(&mut self, what: &str) -> String {
        let Some(output) = self.target.clone().or_else(|| self.focused()) else {
            return "error: no focused monitor".into();
        };
        let name = output_name(&self.outputs, &output);
        let names: Vec<String> = self.snapshot["layouts"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|l| l.as_str().map(Into::into))
            .collect();
        match what {
            "next" => self.cycle_layout(&name, 1),
            "prev" => self.cycle_layout(&name, -1),
            "select" => {
                let found = self
                    .surfaces
                    .iter()
                    .filter(|s| s.kind == Kind::Bar && s.output == output)
                    .find_map(|s| {
                        let hit = s.hits.iter().find(|h| {
                            matches!(&h.action, ui::Action::Widget(id)
                                if bar::kind(&self.settings, id) == "rougarou_layout")
                        })?;
                        Some((s.layer.wl_surface().clone(), hit.rect()))
                    });
                let Some((surface, widget)) = found else {
                    return "error: the layout widget is not on this monitor's bar".into();
                };
                self.close_popups(0);
                let toward = self.inward(&surface);
                let content = Content::Layouts(Layouts {
                    current: in_use(&self.snapshot, &name).unwrap_or_default().into(),
                    output: name,
                    names,
                    over: None,
                    scroll: 0.,
                });
                self.popup(&surface, widget, toward, SPACE_MD, 0., content);
            }
            _ if names.iter().any(|n| n == what) => self
                .control
                .action(json!({"cmd":"set-layout","layout":what,"output":name})),
            _ => return "error: no such layout, or it is turned off".into(),
        }
        "ok\n".into()
    }
}

#[test]
fn layouts_cycle_on_their_own_monitor_and_cards_can_be_chosen() {
    let mut state = json!({
        "layouts": ["scrolling", "dwindle", "floating"],
        "outputs": [
            {"name": "DP-1", "layout": "floating", "focused": true},
            {"name": "DP-2", "layout": "scrolling"},
        ],
    });
    let go = |output, by| next(&state, output, by);
    assert_eq!(go("DP-1", 1).as_deref(), Some("scrolling"));
    assert_eq!(go("DP-2", 1).as_deref(), Some("dwindle"));
    assert_eq!(go("DP-2", -1).as_deref(), Some("floating"));
    assert_eq!(go("DP-3", 1), None);

    let mut popup = Layouts {
        output: "DP-2".into(),
        names: ["scrolling", "dwindle", "floating"].map(Into::into).into(),
        current: "scrolling".into(),
        over: None,
        scroll: 0.,
    };
    assert_eq!(popup.choice(), None);
    let [x, y, ..] = Layouts::card(2);
    assert_eq!(
        (popup.at(x + 1., y + 1.), popup.at(x - 1., y + 1.)),
        (Some(2), None)
    );
    popup.step(-1);
    assert_eq!(popup.over, Some(2));
    popup.step(1);
    popup.step(1);
    let choice = popup.choice().unwrap();
    assert_eq!(
        (&choice["layout"], &choice["output"]),
        (&json!("dwindle"), &json!("DP-2"))
    );
    assert!(!popup.follow(&state));
    state["outputs"][1]["layout"] = "floating".into();
    assert!(popup.follow(&state));
    for name in [
        "scrolling",
        "dwindle",
        "master_stack",
        "monocle",
        "floating",
    ] {
        let key = format!(
            "settings.schema.rougarou.layout.names.{}",
            name.replace('_', "-")
        );
        assert!(!about(name).is_empty() && tr(&key) != key, "{name}");
    }
}
