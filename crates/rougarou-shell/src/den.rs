//! Den: an applications menu that opens from its button in the bar, with everything in reach and little of it fixed.
//! What it lists comes from the launcher, whose favorites, history and search it shares.
use super::*;
use draw::Rect;
use launcher::CATEGORIES;
use std::collections::BTreeSet;
use style::{FONT_BODY, FONT_CAPTION, FONT_TITLE, SPACE_MD, SPACE_SM, SPACE_XS};
use ui::Action;
use view::Variant;

/// How long it waits before it does what it asks about.
const PATIENCE: Duration = Duration::from_secs(60);
const ROW: f64 = 36.;
/// The category of applications that name none.
const OTHER: usize = CATEGORIES.len();

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Section {
    Favorites,
    Recent,
    #[default]
    All,
    Category(usize),
}

impl Section {
    fn about(self) -> (&'static str, &'static str) {
        match self {
            Self::Favorites => ("Favorites", "star"),
            Self::Recent => ("Recently Used", "history"),
            Self::All => ("All Applications", "apps"),
            Self::Category(i) => CATEGORIES
                .get(i)
                .map_or(("Other", "dots"), |(name, _, glyph)| (name, glyph)),
        }
    }
}

#[derive(Clone)]
pub enum Act {
    Show(Section),
    /// Opens or closes a category in the tree.
    Fold(usize),
    Command(usize),
    Confirm,
    Cancel,
    /// What a search action runs, and whether in a terminal.
    Search(String, bool),
}

struct Command {
    /// `command_<key>` shows it and `run_<key>` replaces what it does.
    key: &'static str,
    label: &'static str,
    glyph: &'static str,
    /// The session action it is, if it is one.
    session: &'static str,
    /// The question it comes with, and what is happening after that.
    ask: Option<(&'static str, &'static str)>,
    run: &'static str,
}

const fn command(
    [key, label, glyph, session, run]: [&'static str; 5],
    ask: Option<(&'static str, &'static str)>,
) -> Command {
    Command { key, label, glyph, session, ask, run }
}

const GREETER: &str = "exec busctl --system call org.freedesktop.DisplayManager /org/freedesktop/DisplayManager/Seat0 org.freedesktop.DisplayManager.Seat SwitchToGreeter";

const COMMANDS: [Command; 11] = [
    command(["settings", "Settings", "settings", "", "settings-open"], None),
    command(["lock", "Lock Screen", "lock", "lock", ""], None),
    command(["switch_user", "Switch User", "users", "", GREETER], None),
    command(["logout", "Log Out", "logout", "logout", ""], Some(("Log out?", "Logging out"))),
    command(["restart", "Restart", "reboot", "reboot", ""], Some(("Restart the computer?", "Restarting"))),
    command(["shutdown", "Shut Down", "shutdown", "shutdown", ""], Some(("Shut down the computer?", "Shutting down"))),
    command(["suspend", "Suspend", "suspend", "suspend", ""], Some(("Suspend the computer?", "Suspending"))),
    command(["hibernate", "Hibernate", "snowflake", "suspend", "systemctl hibernate"], Some(("Hibernate the computer?", "Hibernating"))),
    command(["session", "Session Menu", "door-exit", "", "panel-open session"], None),
    command(["edit_apps", "Edit Applications", "edit", "", "exec menulibre"], None),
    command(["profile", "Edit Profile", "user-circle", "", "settings-open system"], None),
];

/// Something other than applications to look for, asked for with a pattern.
#[derive(Clone, Debug, Default, PartialEq, serde::Deserialize)]
#[serde(default)]
pub struct Search {
    pub enabled: Option<bool>,
    pub name: String,
    pub pattern: String,
    pub command: String,
    pub regex: bool,
    pub terminal: bool,
}

/// A text as one word of a shell command.
fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// A text as a part of a web address.
fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Fills in what follows each `mark`, in one go so that what was typed is never read as a mark itself.
fn fill(command: &str, mark: char, value: impl Fn(char) -> Option<String>) -> String {
    let mut out = String::new();
    let mut chars = command.chars();
    while let Some(c) = chars.next() {
        if c != mark {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some(next) => match value(next) {
                Some(text) => out.push_str(&text),
                None => out.extend([mark, next]),
            },
            None => out.push(mark),
        }
    }
    out
}

impl Search {
    /// The command for what was typed, if this is what it asks for.
    fn command(&self, typed: &str) -> Option<String> {
        if self.enabled == Some(false) || self.pattern.is_empty() || self.command.trim().is_empty() {
            return None;
        }
        if self.regex {
            let groups = popups::groups(&self.pattern, typed)?;
            return Some(fill(&self.command, '\\', |c| {
                let n = c.to_digit(10)? as usize;
                Some(quote(groups.get(n).map_or("", String::as_str)))
            }));
        }
        let rest = typed.strip_prefix(&self.pattern)?.trim();
        (!rest.is_empty()).then(|| {
            fill(&self.command, '%', |c| match c {
                's' => Some(quote(rest)),
                'u' => Some(encode(rest)),
                '%' => Some("%".into()),
                _ => None,
            })
        })
    }
}

/// The settings of the widget it was opened from.
#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
pub struct Options {
    view: String,
    show_generic_names: bool,
    show_category_names: bool,
    show_tooltips: bool,
    show_descriptions: bool,
    app_icon_size: f64,
    category_icon_size: f64,
    menu_width: f64,
    menu_height: f64,
    pub menu_opacity: f64,
    category_position: String,
    profile_position: String,
    search_position: String,
    commands_position: String,
    profile_shape: String,
    default_section: String,
    hover_categories: bool,
    pub stay_open: bool,
    sort_categories: bool,
    recent_count: f64,
    recent_favorites: bool,
    confirm_session: bool,
    /// The rest: which commands show and what they run, and the search actions.
    #[serde(flatten)]
    more: toml::Table,
}

impl Options {
    fn read(settings: &Settings, id: &str) -> Self {
        let mut table = preferences::widget_defaults("den");
        for (key, value) in settings.widgets.get(id).and_then(toml::Value::as_table).into_iter().flatten() {
            let number = |v: &toml::Value| v.is_integer() || v.is_float();
            // One of the wrong kind is left out rather than taking the others with it.
            if table.get(key).is_some_and(|old| old.same_type(value) || number(old) && number(value)) {
                table.insert(key.clone(), value.clone());
            }
        }
        table.try_into().expect("the built-in settings of the widget")
    }

    fn on(&self, key: &str) -> bool {
        self.more.get(key).and_then(toml::Value::as_bool).unwrap_or(false)
    }

    /// The settings the menu makes use of, for the test that looks for those nothing does.
    #[cfg(test)]
    pub fn read_by_menu(&self) -> Vec<String> {
        let mut read: Vec<String> = preferences::widget_defaults("den").into_iter().map(|(key, _)| key).collect();
        read.retain(|key| !self.more.contains_key(key));
        read.extend(COMMANDS.iter().flat_map(|c| [format!("command_{}", c.key), format!("run_{}", c.key)]));
        read.push("search_actions".into());
        read
    }

    fn commands(&self) -> Vec<usize> {
        (0..COMMANDS.len())
            .filter(|i| self.on(&format!("command_{}", COMMANDS[*i].key)))
            .collect()
    }

    /// The search actions that fit, the most particular first.
    fn searches(&self, typed: &str) -> Vec<(String, Action)> {
        let list = self.more.get("search_actions").and_then(toml::Value::as_array);
        let mut found: Vec<_> = list
            .into_iter()
            .flatten()
            .filter_map(|entry| entry.clone().try_into::<Search>().ok())
            .filter_map(|s| Some((s.command(typed)?, s)))
            .collect();
        found.sort_by_key(|(_, s)| std::cmp::Reverse(s.pattern.len()));
        found
            .into_iter()
            .map(|(run, s)| (s.name, Action::Den(Act::Search(run, s.terminal))))
            .collect()
    }

    pub fn size(&self) -> (f64, f64) {
        (self.menu_width.clamp(300., 1600.), self.menu_height.clamp(300., 1400.))
    }
}

impl Default for Options {
    fn default() -> Self {
        preferences::widget_defaults("den")
            .try_into()
            .expect("the built-in settings of the widget")
    }
}

#[derive(Default)]
pub struct Menu {
    /// The widget it belongs to.
    pub id: String,
    pub options: Option<Options>,
    section: Section,
    /// The categories that are open in the tree.
    open: BTreeSet<usize>,
    /// The command it asks about, and since when.
    armed: Option<(usize, Instant)>,
}

fn category(app: &App) -> usize {
    app.category.unwrap_or(OTHER)
}

impl Menu {
    pub fn open(settings: &Settings, id: &str, browser: &launcher::Browser) -> Self {
        let options = Options::read(settings, id);
        let section = match options.default_section.as_str() {
            "favorites" if !browser.pins.is_empty() => Section::Favorites,
            "recent" if !browser.recent.is_empty() && options.recent_count >= 1. => Section::Recent,
            _ => Section::All,
        };
        Self {
            id: id.into(),
            options: Some(options),
            section,
            ..Self::default()
        }
    }

    pub fn configure(&mut self, settings: &Settings) {
        self.options = Some(Options::read(settings, &self.id));
    }

    fn sections(&self, apps: &[App]) -> Vec<Section> {
        let Some(o) = &self.options else { return vec![] };
        let mut list = vec![Section::Favorites];
        list.extend((o.recent_count >= 1.).then_some(Section::Recent));
        list.push(Section::All);
        list.extend(self.categories(apps).into_iter().map(Section::Category));
        list
    }

    fn categories(&self, apps: &[App]) -> Vec<usize> {
        let used: BTreeSet<usize> = apps.iter().map(category).collect();
        let mut used: Vec<usize> = used.into_iter().collect();
        if self.options.as_ref().is_some_and(|o| o.sort_categories) {
            used.sort_by_key(|c| (*c == OTHER, Section::Category(*c).about().0));
        }
        used
    }

    fn name(&self, app: &App) -> String {
        let generic = self.options.as_ref().is_some_and(|o| o.show_generic_names);
        if generic && !app.generic.is_empty() { &app.generic } else { &app.name }.clone()
    }

    /// The line below an application.
    pub fn below(&self, app: &App) -> String {
        if app.about.is_empty() { &app.generic } else { &app.about }.clone()
    }

    pub fn glyph(&self, act: &Act) -> &'static str {
        match act {
            Act::Fold(c) => Section::Category(*c).about().1,
            Act::Search(_, true) => "terminal-2",
            _ => "world-search",
        }
    }

    /// The arrow of a category in the tree.
    pub fn fold(&self, action: &Action) -> Option<&'static str> {
        let Action::Den(Act::Fold(c)) = action else { return None };
        Some(if self.open.contains(c) { "chevron-down" } else { "chevron-right" })
    }

    fn tree(&self) -> bool {
        self.section == Section::All && self.options.as_ref().is_some_and(|o| o.view == "tree")
    }

    /// How far an application in the tree is moved in.
    pub fn indent(&self, panel: &str, query: &str, action: &Action) -> f64 {
        let inside = panel == "den" && query.trim().is_empty() && self.tree();
        if inside && matches!(action, Action::Launch(_)) { 20. } else { 0. }
    }

    /// Whether pointing at this is enough to open it.
    pub fn follows(&self, action: &Action) -> bool {
        matches!(action, Action::Den(Act::Show(section)) if *section != self.section)
            && self.options.as_ref().is_some_and(|o| o.hover_categories)
    }

    pub fn hint(&self, action: &Action, apps: &[App]) -> Option<String> {
        let o = self.options.as_ref()?;
        match action {
            Action::Den(Act::Command(i)) => Some(COMMANDS[*i].label.into()),
            Action::Den(Act::Show(section)) if !o.show_category_names => Some(section.about().0.into()),
            Action::Launch(i) if o.show_tooltips => apps.get(*i).map(|a| {
                let about = self.below(a);
                if about.is_empty() { a.name.clone() } else { about }
            }),
            _ => None,
        }
    }
}

pub fn results(query: &str, apps: &[App], state: &Value, status: &Status) -> Vec<(String, Action)> {
    let (den, browser) = (&status.den, &status.launcher);
    let Some(o) = &den.options else { return vec![] };
    let launch = |i: usize| (den.name(&apps[i]), Action::Launch(i));
    let some = |wanted: &dyn Fn(&App) -> bool| {
        let mut list: Vec<_> = (0..apps.len()).filter(|i| wanted(&apps[*i])).map(launch).collect();
        // They come sorted by their own names.
        if o.show_generic_names {
            list.sort_by_key(|(name, _)| name.to_lowercase());
        }
        list
    };
    let typed = query.trim();
    if typed.is_empty() {
        return match den.section {
            Section::Favorites => browser.pins.iter().copied().map(launch).collect(),
            Section::Recent => browser
                .recent
                .iter()
                .copied()
                .filter(|i| o.recent_favorites || !browser.pins.contains(i))
                .take(o.recent_count as usize)
                .map(launch)
                .collect(),
            Section::All if den.tree() => {
                let mut rows = vec![];
                for c in den.categories(apps) {
                    rows.push((Section::Category(c).about().0.into(), Action::Den(Act::Fold(c))));
                    if den.open.contains(&c) {
                        rows.extend(some(&|a| category(a) == c));
                    }
                }
                rows
            }
            Section::All => some(&|_| true),
            Section::Category(c) => some(&|a| category(a) == c),
        };
    }
    let mut rows = o.searches(typed);
    let mut listed = BTreeSet::new();
    for (label, action) in launcher::results(typed, apps, state, status) {
        rows.push(match action {
            Action::Launch(i) => {
                listed.insert(i);
                launch(i)
            }
            _ => (label, action),
        });
    }
    // Then those that only say it about themselves.
    if browser.target(typed).0.is_empty() {
        let wanted = typed.to_lowercase();
        let says = |a: &App| [&a.generic, &a.about].iter().any(|t| t.to_lowercase().contains(&wanted));
        rows.extend((0..apps.len()).filter(|i| !listed.contains(i) && says(&apps[*i])).map(launch));
    }
    rows
}

/// Buttons for the commands, as many as fit, at the right end. Returns how much room they take.
fn commands(o: &Options, v: &mut view::View, [x, y, w]: [f64; 3]) -> f64 {
    let each = ROW + SPACE_XS;
    let list = o.commands();
    let count = list.len().min((w / each) as usize);
    let left = x + w - count as f64 * each + SPACE_XS;
    for (n, i) in list.into_iter().take(count).enumerate() {
        v.tool(
            [left + n as f64 * each, y, ROW, ROW],
            COMMANDS[i].glyph,
            FONT_TITLE,
            "",
            Variant::Ghost,
            Some(Action::Den(Act::Command(i))),
        );
    }
    count as f64 * each
}

/// Who is logged in. A click is for changing that.
fn profile(o: &Options, v: &mut view::View, [x, y, w]: [f64; 3]) {
    let (name, _, picture) = center::user();
    let face = [x, y, ROW, ROW];
    let round = if o.profile_shape == "square" { v.settings.radius(4.) } else { ROW / 2. };
    let drawn = picture.as_ref().is_some_and(|path| {
        draw::with_image(path, |image| {
            v.c.clip(face, [round; 4], || v.c.fitted(image, face));
        })
        .is_some()
    });
    if !drawn {
        let accent = v.settings.role("primary");
        v.c.fill(face, [round; 4], accent);
        let ink = v.settings.role("on_primary");
        v.c.glyph(style::glyph("person"), FONT_TITLE, x + ROW / 2., y + ROW / 2., ink);
    }
    let ink = v.settings.role("on_surface");
    let from = ROW + SPACE_SM;
    let wide = v.text(name, (FONT_TITLE, 700), x + from, y + ROW / 2., w - from, ink);
    if let Some(i) = COMMANDS.iter().position(|c| c.key == "profile") {
        v.hits.push(bar::hit([x, y, (from + wide).clamp(ROW, w.max(ROW)), ROW], Action::Den(Act::Command(i))));
    }
}

/// How the categories are laid out: the size of their icons, their height, and the width the widest needs.
fn measure(o: &Options, v: &view::View, sections: &[Section]) -> (f64, f64, f64) {
    let icon = o.category_icon_size.clamp(0., 128.);
    let names = o.show_category_names || icon < 1.;
    let widest = sections
        .iter()
        .filter(|_| names)
        .map(|s| v.c.line(v.font(FONT_BODY, 700), s.about().0, None).w + SPACE_SM)
        .fold(0., f64::max);
    let high = icon.max(if names { v.height(FONT_BODY) } else { 0. }) + 12.;
    (icon, high.ceil(), (widest + icon + 2. * SPACE_SM).ceil())
}

fn choice(o: &Options, v: &mut view::View, rect: Rect, section: Section, icon: f64, chosen: bool) {
    let (label, glyph) = section.about();
    let (ink, tint) = v.pick(rect, chosen, v.over(rect));
    let [x, y, w, h] = rect;
    // Lower rows have smaller icons.
    let icon = icon.min(h - 4.).max(0.);
    let names = o.show_category_names || icon < 1.;
    let mut left = x + SPACE_SM;
    if icon >= 1. {
        let at = if names { left + icon / 2. } else { x + w / 2. };
        v.c.glyph(style::glyph(glyph), icon, at, y + h / 2., tint);
        left += icon + SPACE_SM;
    }
    if names {
        let weight = if chosen { 700 } else { 500 };
        v.text(label, (FONT_BODY, weight), left, y + h / 2., x + w - left - SPACE_XS, ink);
    }
    v.hits.push(bar::hit(rect, Action::Den(Act::Show(section))));
}

pub fn draw(l: &launcher::View, v: &mut view::View, [x, y, w, h]: Rect) {
    let (den, browser) = (&l.status.den, &l.status.launcher);
    let Some(o) = &den.options else { return };
    let (x, w) = (x + SPACE_MD, w - 2. * SPACE_MD);
    let (mut top, mut bottom) = (y + SPACE_MD, y + h - SPACE_MD);
    // Takes room at one end, the first the furthest out.
    let mut take = |at_end: bool, high: f64| {
        if at_end {
            bottom -= high + SPACE_SM;
            bottom + SPACE_SM
        } else {
            top += high + SPACE_SM;
            top - high - SPACE_SM
        }
    };
    let beside = o.commands_position == "search";
    let person = o.profile_shape != "hidden";
    if person || !beside && !o.commands().is_empty() {
        let at = take(o.profile_position == "bottom", ROW);
        // The name keeps some room.
        let least = if person { ROW + 60. } else { 0. };
        let used = if beside { 0. } else { commands(o, v, [x + least, at, w - least]) };
        if person {
            profile(o, v, [x, at, w - used - SPACE_XS]);
        }
    }
    let at = take(o.search_position == "bottom", ROW);
    let used = if beside { commands(o, v, [x + w / 2., at, w / 2.]) } else { 0. };
    l.field(v, [x, at, w - used, ROW]);

    let sections = den.sections(l.apps);
    if let Some((i, since)) = den.armed {
        return ask(v, [x, top, w, bottom - top], &COMMANDS[i], since);
    }
    let chosen = |s: Section| l.query.trim().is_empty() && s == den.section;
    let (icon, high, widest) = measure(o, v, &sections);
    let mut area = [x, top, w, bottom - top];
    if matches!(o.category_position.as_str(), "top" | "bottom") {
        let across = ((w / widest) as usize).clamp(1, sections.len());
        let lines = sections.len().div_ceil(across);
        let across = sections.len().div_ceil(lines);
        let each = w / across as f64;
        // Large icons must leave room for what they are about.
        let high = high.min(area[3] / 2. / lines as f64);
        let all = high * lines as f64;
        let from = if o.category_position == "top" {
            area[1] += all + SPACE_SM;
            top
        } else {
            bottom - all
        };
        area[3] -= all + SPACE_SM;
        for (i, s) in sections.into_iter().enumerate() {
            let rect = [x + (i % across) as f64 * each, from + (i / across) as f64 * high, each, high];
            choice(o, v, rect, s, icon, chosen(s));
        }
    } else {
        let wide = widest.min(w * 0.45);
        let high = high.min(area[3] / sections.len() as f64);
        let from = if o.category_position == "left" {
            area[0] += wide + SPACE_SM;
            x
        } else {
            x + w - wide
        };
        area[2] -= wide + SPACE_SM;
        for (i, s) in sections.into_iter().enumerate() {
            choice(o, v, [from, top + i as f64 * high, wide, high], s, icon, chosen(s));
        }
    }
    let list = results(l.query, l.apps, l.state, l.status);
    if list.is_empty() && l.query.trim().is_empty() {
        browser.rest();
        let (what, how) = match den.section {
            Section::Favorites => ("No favorites yet", "Right-click an application to add it."),
            _ => ("Nothing here yet", "Applications you open show up here."),
        };
        return v.blank(area, den.section.about().1, what, how);
    }
    let icon = o.app_icon_size.clamp(0., 128.);
    let icon = (icon >= 1.).then_some(icon);
    let below = o.show_descriptions;
    let across = (icon.unwrap_or(0.) + 60.).max(88.);
    l.list(
        v,
        area,
        list,
        &launcher::Style {
            icon,
            below,
            tall: below,
            tiles: (o.view == "icons").then(|| ((area[2] / across) as usize).max(1)),
        },
    );
}

/// The question before a command, with the time until it is answered by itself.
fn ask(v: &mut view::View, [x, y, w, h]: Rect, command: &Command, since: Instant) {
    let Some((question, doing)) = command.ask else { return };
    let left = PATIENCE.saturating_sub(since.elapsed()).as_secs_f64().ceil().max(1.);
    let note = format!("{doing} in {left} second{}.", if left == 1. { "" } else { "s" });
    let mut at = y + h / 2. - 70.;
    let accent = v.settings.role("primary");
    v.badge([x + w / 2. - 24., at, 48.], command.glyph, accent, true);
    at += 48. + SPACE_MD;
    for (text, size, weight, role) in [
        (question, FONT_TITLE, 700, "on_surface"),
        (note.as_str(), FONT_CAPTION, 400, "on_surface_variant"),
    ] {
        let line = v.c.line(v.font(size, weight), text, Some(w));
        v.c.write(&line, x + (w - line.w) / 2., at, v.settings.role(role));
        at += line.h + SPACE_XS;
    }
    at += SPACE_SM;
    let each = ((w - SPACE_SM) / 2.).min(150.);
    let from = x + w / 2. - each - SPACE_SM / 2.;
    v.button([from, at, each, ROW], "", "Cancel", Variant::Default, Action::Den(Act::Cancel));
    let yes = [from + each + SPACE_SM, at, each, ROW];
    v.button(yes, "", command.label, Variant::Primary, Action::Den(Act::Confirm));
}

/// The first Den on a bar, for when it is not opened from one.
pub fn first(settings: &Settings) -> String {
    let kind = |id: &&String| bar::kind(settings, id) == "den";
    settings.widgets.keys().find(kind).cloned().unwrap_or("den".into())
}

impl Shell {
    pub fn den_act(&mut self, act: Act) {
        let den = &mut self.status.den;
        match act {
            Act::Show(section) => {
                den.section = section;
                self.query.clear();
                self.selected = 0;
                self.status.launcher.rest();
            }
            Act::Fold(c) => {
                if !den.open.remove(&c) {
                    den.open.insert(c);
                }
                let list = results(&self.query, &self.apps, &self.snapshot, &self.status);
                let here = |a: &Action| matches!(a, Action::Den(Act::Fold(i)) if *i == c);
                self.selected = list.iter().position(|(_, a)| here(a)).unwrap_or(0);
            }
            Act::Command(i) => {
                let asks = den.options.as_ref().is_some_and(|o| o.confirm_session);
                if asks && COMMANDS[i].ask.is_some() {
                    den.armed = Some((i, Instant::now()));
                } else {
                    return self.den_run(i);
                }
            }
            Act::Confirm => {
                if let Some((i, _)) = den.armed.take() {
                    return self.den_run(i);
                }
            }
            Act::Cancel => den.armed = None,
            Act::Search(command, terminal) => {
                self.close();
                if let Err(e) = search(&command, terminal) {
                    self.notify("Den".into(), e.to_string());
                }
                return;
            }
        }
        self.redraw();
    }

    fn den_run(&mut self, i: usize) {
        let command = &COMMANDS[i];
        let own = self.status.den.options.as_ref();
        let own = own.and_then(|o| o.more.get(&format!("run_{}", command.key))?.as_str());
        let own = own.unwrap_or_default().trim().to_owned();
        self.close();
        if command.session.is_empty() {
            let run = if own.is_empty() { command.run.into() } else { format!("exec {own}") };
            // The shell that runs it would only say so where nobody looks.
            if let Some(program) = run.strip_prefix("exec ").and_then(|r| r.split_whitespace().next())
                && program.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
                && !installed(program)
            {
                return self.notify("Den".into(), format!("{program} is not installed. The settings of the Den widget can run something else."));
            }
            return self.command(&run, None);
        }
        let entry = session::Entry {
            action: command.session.into(),
            command: if own.is_empty() { command.run.into() } else { own },
            ..Default::default()
        };
        if let Err(e) = self.leave(&entry) {
            self.notify(command.label.into(), e.to_string());
        }
    }

    /// Does what it asked about when nobody answered.
    pub fn poll_den(&mut self) {
        if self.panel.as_deref() == Some("den")
            && self.status.den.armed.is_some_and(|(_, since)| since.elapsed() >= PATIENCE)
        {
            self.den_act(Act::Confirm);
        }
    }

    /// Whether a key is for the menu itself and not for its search.
    pub fn den_key(&mut self, key: xkb::Keysym) -> bool {
        use xkb::Keysym as K;
        let den = &self.status.den;
        if den.armed.is_some() {
            match key {
                K::Escape => self.den_act(Act::Cancel),
                K::Return | K::KP_Enter => self.den_act(Act::Confirm),
                _ => (),
            }
            return true;
        }
        let by = match key {
            K::Tab => 1,
            K::ISO_Left_Tab => -1,
            _ => return false,
        };
        if !self.query.trim().is_empty() {
            return false;
        }
        let list = den.sections(&self.apps);
        let now = list.iter().position(|s| *s == den.section).unwrap_or(0) as isize;
        if let Some(next) = list.get((now + by).rem_euclid(list.len().max(1) as isize) as usize) {
            self.den_act(Act::Show(*next));
        }
        true
    }

    /// Where the button of a Den is on the screen, so that it opens there however it was asked for.
    pub fn den_button(&self, id: &str, output: &WlOutput) -> Option<(f64, f64)> {
        let s = self.surfaces.iter().find(|s| s.kind == Kind::Bar && s.output == *output)?;
        let hit = s.hits.iter().find(|h| matches!(&h.action, Action::Widget(w) if w == id))?;
        let [x, y, w, h] = hit.rect();
        let [top, _, _, left] = self.place(Kind::Bar, output).0.margin;
        Some((x + w / 2. + f64::from(left), y + h / 2. + f64::from(top)))
    }
}

fn installed(program: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(program).is_file()))
}

fn search(command: &str, terminal: bool) -> Result<()> {
    let mut line: Vec<String> = ["sh", "-lc", command].map(String::from).into();
    if terminal {
        line = defaults::terminal().ok_or("No terminal is installed.")?.around(line)?;
    }
    let child = std::process::Command::new(&line[0])
        .args(&line[1..])
        .envs(templates::environment())
        .stdin(std::process::Stdio::null())
        .spawn()?;
    crate::push_child(child);
    Ok(())
}

#[cfg(test)]
fn den(toml: &str, apps: &[App]) -> (Settings, Status) {
    let settings = Settings::read(toml);
    let mut status = Status::default();
    status.launcher = launcher::Browser::open(&settings, apps);
    status.den = Menu::open(&settings, "den", &status.launcher);
    (settings, status)
}

#[cfg(test)]
fn sample() -> Vec<App> {
    [("Atlas", Some(1), "Maps"), ("Birch", Some(0), "Web Browser"), ("Cedar", None, "")]
        .map(|(name, category, generic)| {
            let mut app = App::fixture(name);
            (app.category, app.generic) = (category, generic.into());
            app.about = format!("All about {name}");
            app
        })
        .into()
}

#[test]
fn search_actions_quote_what_was_typed() {
    let (_, status) = den("", &[]);
    let o = status.den.options.unwrap();
    let find = |typed: &str| -> Vec<(String, String, bool)> {
        let one = |(name, action)| match action {
            Action::Den(Act::Search(run, terminal)) => (name, run, terminal),
            _ => panic!("not a search action"),
        };
        o.searches(typed).into_iter().map(one).collect()
    };
    assert_eq!(find("#ls")[0].1, "man 'ls'");
    assert!(find("?a b&c'd")[0].1.ends_with("a%20b%26c%27d"));
    // It cannot get out of its quotes.
    assert_eq!(find("#x'; rm -rf ~ #")[0].1, r"man 'x'\''; rm -rf ~ #'");
    // The longer pattern goes first.
    let wiki = find("!w wolf %s");
    assert_eq!((wiki.len(), wiki[1].2), (2, true));
    assert!(wiki[0].1.contains("wikipedia") && wiki[0].1.ends_with("/wolf%20%25s"));
    assert_eq!(find("https://a.b/$(x)")[0].1, "xdg-open 'https://a.b/$(x)'");
    assert!(find("firefox").is_empty() && find("#").is_empty());
    let off = Search { enabled: Some(false), pattern: "#".into(), command: "x".into(), ..Default::default() };
    assert_eq!(off.command("#a"), None);
}

#[test]
fn sections_list_what_the_settings_ask_for() {
    let apps = sample();
    let base = "[shell.launcher]\ntrack_usage=false\npinned=['Birch.desktop']\n[widget.den]\n";
    let names = |s: &Status, q: &str| -> Vec<String> {
        results(q, &apps, &Value::Null, s).into_iter().map(|r| r.0).collect()
    };
    let (_, mut status) = den(base, &apps);
    assert_eq!(status.den.section, Section::Favorites);
    assert_eq!(names(&status, ""), ["Birch"]);
    // Sorted by name, and what has no category last.
    let shown: Vec<_> = status.den.sections(&apps).iter().map(|s| s.about().0).collect();
    assert_eq!(shown, ["Favorites", "Recently Used", "All Applications", "Internet", "Multimedia", "Other"]);
    assert_eq!(names(&status, "web br"), ["Birch"]);
    status.launcher.recent = vec![1, 2, 0];
    status.den.section = Section::Recent;
    assert_eq!(names(&status, ""), ["Cedar", "Atlas"]);
    status.den.section = Section::Category(OTHER);
    assert_eq!(names(&status, ""), ["Cedar"]);

    let (_, mut status) = den(&format!("{base}view='tree'\ndefault_section='all'\nshow_generic_names=true\nrecent_count=0\nmenu_width='wrong'"), &apps);
    assert!(!status.den.sections(&apps).contains(&Section::Recent));
    assert_eq!(names(&status, ""), ["Internet", "Multimedia", "Other"]);
    status.den.open.insert(1);
    assert_eq!(names(&status, ""), ["Internet", "Multimedia", "Maps", "Other"]);
}

/// Every place and view at once has room for all of it. With `ROUGAROU_DEN` set to a folder it leaves pictures there.
#[test]
fn the_menu_fits_in_every_arrangement() {
    let apps = sample();
    let out = std::env::var_os("ROUGAROU_DEN").map(std::path::PathBuf::from);
    let all = COMMANDS.map(|c| format!("command_{}=true\n", c.key)).concat();
    for (n, (toml, query, armed)) in [
        ("default_section='all'", "", false),
        ("default_section='all'\ncategory_position='left'\nview='icons'\napp_icon_size=48", "", false),
        ("default_section='all'\ncategory_position='top'\nview='tree'\nprofile_position='bottom'\nsearch_position='bottom'", "", false),
        ("category_position='bottom'\nshow_category_names=false\nprofile_shape='square'\ncommands_position='search'\nshow_descriptions=false", "", false),
        ("app_icon_size=0\ncategory_icon_size=0\nshow_category_names=false\nprofile_shape='hidden'\nmenu_width=300\nmenu_height=300", "", false),
        ("category_icon_size=128\napp_icon_size=128\nmenu_width=300\nmenu_height=300\ncategory_position='top'", "", false),
        (all.as_str(), "?wolf", false),
        ("", "", true),
    ]
    .into_iter()
    .enumerate()
    {
        let toml = format!("theme.builtin='Tokyo-Night'\n[shell.launcher]\npinned=['Atlas','Birch']\n[widget.den]\n{toml}");
        let (settings, mut status) = den(&toml, &apps);
        status.den.open.insert(1);
        status.den.armed = armed.then(|| (5, Instant::now()));
        let (w, h) = status.den.options.as_ref().unwrap().size();
        let (mut pixels, mut hits) = (vec![0; (w * h * 4.) as usize], vec![]);
        Canvas::paint(&mut pixels, w as i32, h as i32, 1, |c| {
            // The wolf on the button was added to the font by hand.
            assert!(c.glyph(style::glyph("wolf"), 20., 20., 20., 0xffff_ffff));
            c.fill([0., 0., w, h], [0.; 4], settings.role("surface"));
            let view = launcher::View {
                apps: &apps,
                state: &Value::Null,
                status: &status,
                panel: "den",
                query,
                selected: 0,
                menu: None,
                opacity: 1.,
                pictures: &Default::default(),
            };
            let v = &mut view::View { c, settings: &settings, pointer: None, hits: &mut hits };
            view.draw(v, [0., 0., w, h], &mut Default::default());
        });
        ui::assert_separate(&hits, w as i32, h as i32);
        let has = |f: fn(&Action) -> bool| hits.iter().any(|h| f(&h.action));
        assert_eq!(has(|a| matches!(a, Action::Den(Act::Confirm))), armed);
        assert_eq!(has(|a| matches!(a, Action::Den(Act::Show(_)))), !armed, "{n}");
        assert!(armed || has(|a| matches!(a, Action::Launch(_) | Action::Den(_))), "{n}");
        if let Some(out) = &out {
            let mut pixels: Vec<u32> =
                pixels.chunks(4).map(|p| u32::from_ne_bytes([p[0], p[1], p[2], p[3]])).collect();
            draw::save_rgb(&out.join(format!("den-{n}.png")), w as i32, h as i32, &mut pixels).unwrap();
        }
    }
    assert!(COMMANDS.iter().all(|c| style::glyph(c.glyph) != style::glyph("no-such-glyph")));
}
