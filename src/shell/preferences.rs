use super::*;
use smithay_client_toolkit::{
    delegate_xdg_shell, delegate_xdg_window,
    reexports::protocols::xdg::shell::client::xdg_toplevel::ResizeEdge,
    seat::pointer::{CursorIcon, PointerData, PointerEvent, PointerEventKind},
    shell::xdg::window::{Window, WindowConfigure, WindowDecorations, WindowHandler},
};
use ui::Action;
use wayland_client::{Proxy, protocol::wl_pointer::WlPointer};

use crate::config::shortcuts::Editor;
use smithay_client_toolkit::reexports::protocols::wp::keyboard_shortcuts_inhibit::zv1::client::{
    zwp_keyboard_shortcuts_inhibitor_v1::{Event, ZwpKeyboardShortcutsInhibitorV1 as Inhibitor},
    zwp_keyboard_shortcuts_inhibit_manager_v1::ZwpKeyboardShortcutsInhibitManagerV1,
};

pub(super) type Manager = ZwpKeyboardShortcutsInhibitManagerV1;
wayland_client::delegate_noop!(Shell: ignore Manager);

struct Recording {
    proxy: Inhibitor,
    active: bool,
}

impl Drop for Recording {
    fn drop(&mut self) { self.proxy.destroy(); }
}

impl wayland_client::Dispatch<Inhibitor, ()> for Shell {
    fn event(state: &mut Self, proxy: &Inhibitor, event: Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let Some(w) = &mut state.preferences
            && let Some(edit) = &mut w.view.edit
            && let Some(record) = &mut edit.record
            && record.proxy == *proxy {
            if matches!(event, Event::Active) {
                record.active = true;
            } else {
                edit.record = None;
                edit.error = "Recording stopped. Type the shortcut instead.".into();
            }
            w.dirty = true;
        }
    }
}

fn chord(state: &xkb::State, code: xkb::Keycode) -> Option<String> {
    let map = state.get_keymap();
    let base = |layout| map.key_get_syms_by_level(code, layout, 0).first().copied();
    let mut sym = base(state.key_get_layout(code))?;
    if sym.key_char().is_some_and(|ch| !ch.is_ascii()) {
        sym = (0..map.num_layouts()).filter_map(base)
            .find(|s| s.key_char().is_some_and(|ch| ch.is_ascii() && !ch.is_ascii_control()))
            .unwrap_or(sym);
    }
    let name = xkb::keysym_get_name(sym);
    if matches!(name.as_str(), "" | "NoSymbol" | "Shift_L" | "Shift_R" | "Control_L" | "Control_R" |
        "Alt_L" | "Alt_R" | "Super_L" | "Super_R" | "Meta_L" | "Meta_R" | "ISO_Level3_Shift") { return None; }
    let mut text = String::new();
    for (modifier, label) in [(xkb::MOD_NAME_LOGO, "Super+"), (xkb::MOD_NAME_CTRL, "Ctrl+"),
        (xkb::MOD_NAME_ALT, "Alt+"), (xkb::MOD_NAME_SHIFT, "Shift+")] {
        if state.mod_name_is_active(modifier, xkb::STATE_MODS_EFFECTIVE) { text.push_str(label); }
    }
    text.push_str(&name);
    Some(text)
}

struct Edit {
    index: usize,
    text: String,
    error: String,
    record: Option<Recording>,
}

fn section_index(context: &str) -> Option<usize> {
    let context = match context {
        "appearance" => "themes",
        "wallpaper" => "wallpapers",
        "desktop" => "settings",
        "shell-shortcuts" | "shortcuts" | "keybinds" => "paw2-shortcuts",
        other => other,
    };
    SECTIONS.iter().position(|(id, title)| *id == context || title.eq_ignore_ascii_case(context))
}

const MIN_SIZE: (u32, u32) = (440, 360);

fn initial_size(bounds: Option<(u32, u32)>) -> (u32, u32) {
    let (width, height) = bounds.unwrap_or((1200, 800));
    (width.saturating_sub(48).clamp(MIN_SIZE.0, 960),
        height.saturating_sub(138).clamp(MIN_SIZE.1, 640))
}

const FILTERS: &[&str] = &["All", "Windows", "Spaces", "Shell", "Apps"];
const SECTIONS: &[(&str, &str)] = &[
    ("settings", "Overview"), ("themes", "Appearance"), ("wallpapers", "Wallpapers"),
    ("effects", "Effects"), ("bar", "Top bar"), ("control-center","Control Center"), ("dock", "Dock"), ("launcher", "Launcher"),
    ("paw2", "Compositor"), ("paw2-displays", "Displays"), ("paw2-shortcuts", "Keyboard & Shortcuts"),
    ("notifications", "Notifications"), ("media", "Media player"),
    ("keyboard", "Keyboard backlight"), ("power", "Power profiles"), ("system", "System"),
];

#[derive(Clone, Copy, PartialEq, Debug)]
enum Target {
    Filter(usize), Record, Unbind, Reset, Save,
    Section(usize), Row(usize), Previous, Next, Close, Minimize, Clear, Back,
}

struct Hit(i32, i32, i32, i32, Target);

#[derive(Default)]
struct View {
    fields: Vec<fields::Field>,
    compositor: Option<crate::config::editor::Editor>,
    draft: Option<fields::Draft>,
    filter: usize,
    shortcuts: Option<Editor>,
    edit: Option<Edit>,
    notice: String,
    section: usize,
    selected: usize,
    query: String,
    browser: Vec<appearance::Choice>,
    detail: Option<(String, String)>,
    hits: Vec<Hit>,
    scroll: f64,
}

impl View {
    fn page(&self) -> &'static str { SECTIONS[self.section].0 }

    fn select(&mut self, index: usize, settings: &Settings) {
        self.section = index;
        self.edit = None;
        self.draft = None;
        self.compositor = None;
        self.fields = fields::shell(self.page(), settings);
        self.shortcuts = None;
        self.filter = 0;
        self.notice.clear();
        self.selected = 0;
        self.query.clear();
        self.detail = None;
        self.hits.clear();
        self.scroll = 0.;
        self.browser = match self.page() {
            "themes" | "wallpapers" => settings.browse(self.page()),
            _ => Vec::new(),
        };
    }

    fn items(&self, status: &Status) -> Vec<(String, Action)> {
        let query = self.query.to_lowercase();
        if self.page() == "paw2-shortcuts" {
            let Some(editor) = &self.shortcuts else { return vec![] };
            return editor.rows.iter().enumerate().filter(|(_, row)| {
                (self.filter == 0 || FILTERS[self.filter] == row.category()) &&
                    (row.label.to_lowercase().contains(&query) ||
                        row.keys.iter().any(|key| key.to_lowercase().contains(&query)))
            }).map(|(i, row)| (row.label.clone(), Action::Shortcut(i))).collect();
        }
        let mut items = match self.page() {
            "themes" | "wallpapers" => ui::browser_rows(self.page(), &query, &self.browser),
            "settings" if query.is_empty() => vec![
                ("Top bar".into(), Action::Message("bar-toggle")),
                ("Dock".into(), Action::Message("dock-toggle")),
                ("Light appearance".into(), Action::Message("theme-toggle")),
                ("Do Not Disturb".into(), Action::Message("notification-dnd-toggle")),
                ("On-screen indicators".into(), Action::Message("osd-toggle")),
                ("Reload settings from disk".into(), Action::Message("config-reload")),
            ],
            "effects" | "paw2" | "paw2-displays" | "control-center" | "dock" | "launcher" | "system" => vec![],
            page => ui::rows(page, "", &[], &Value::Null, None, status),
        };
        items.extend(self.fields.iter().enumerate().map(|(index, f)| (f.label.clone(), Action::Field(index))));
        items.retain(|(name,_)| name.to_lowercase().contains(&query));
        if !query.is_empty() && self.page() != "settings" {
            let mut matches = ui::rows("settings", &query, &[], &Value::Null, None, status);
            matches.retain(|(_, action)| matches!(action, Action::Open(page) if *page != self.page()));
            items.extend(matches);
        }
        items
    }

    fn hit(&self, x: i32, y: i32) -> Option<Target> {
        self.hits.iter().find(|Hit(l,t,w,h,_)| x >= *l && x < l+w && y >= *t && y < t+h).map(|h| h.4)
    }

    fn move_by(&mut self, steps: isize, status: &Status) {
        self.selected = self.selected.saturating_add_signed(steps).min(self.items(status).len().saturating_sub(1));
    }

    fn capacity(height: i32) -> usize { ((height - 166) / 54).max(1) as usize }

    fn draw(&mut self, c: &Canvas, settings: &Settings, status: &Status, osd: bool, active: bool) {
        let color = |role, dark, light| settings.color(role, if settings.light { light } else { dark });
        let bg = color("mSurface", 0xff191c2b, 0xfff4f6ff);
        let fg = color("mOnSurface", 0xfff2f5ff, 0xff182039);
        let muted = color("mOnSurfaceVariant", 0xffaab3ce, 0xff535f77);
        let tile = color("mSurfaceVariant", 0xff30354b, 0xffe2e7f6);
        let accent = color("mPrimary", 0xff99d9d4, 0xff3654a0);
        let ink = color("mOnPrimary", 0xff14243a, 0xffffffff);
        let compact = c.w < 660;
        let side = if compact { 68 } else { 224 };
        let x = side + 20;
        let w = c.w - x - 20;
        self.hits.clear();
        c.rect(0, 0, c.w, c.h, 0, if active { accent } else { tile });
        c.rect(1, 1, c.w-2, c.h-2, 0, bg);
        c.rect(1, 1, c.w-2, 48, 0, tile);
        c.symbol('\u{eb20}', 26, 25, accent);
        c.text(47, 16, c.w-160, "paw-MAX   /   Settings", fg);
        for (left, label, target) in [(c.w-92, "−", Target::Minimize), (c.w-48, "×", Target::Close)] {
            c.rect(left, 9, 36, 31, 9, bg);
            c.text(left+12, 15, 20, label, fg);
            self.hits.push(Hit(left, 9, 36, 31, target));
        }
        c.rect(side, 49, 1, c.h-50, 0, tile);
        let groups = !compact && c.h >= 568;
        let stride = ((c.h-74-if groups { 104 } else { 0 }) / SECTIONS.len() as i32).clamp(18, 48);
        let mut offset = 62;
        for (i, &(id, label)) in SECTIONS.iter().enumerate() {
            let group = match id {
                "themes" => Some("Look & Feel"),
                "bar" => Some("Desktop"),
                "paw2" => Some("Windows & Input"),
                "notifications" => Some("System"),
                _ => None,
            };
            if groups && let Some(group) = group {
                c.text(22, offset+4, side-35, group, muted);
                offset += 26;
            }
            let y = offset;
            offset += stride;
            let selected = i == self.section;
            if selected { c.rect(11, y, side-22, stride-4, 10, accent); }
            let tint = if selected { ink } else { fg };
            if let Some(ch) = ui::symbol(&Action::Open(id)) {
                c.symbol(ch, 34, y + stride/2-2, if selected { ink } else { muted });
            }
            if !compact { c.text(54, y + stride/2-11, side-68, label, tint); }
            self.hits.push(Hit(11, y, side-22, stride-4, Target::Section(i)));
        }
        if let Some(draft) = &self.draft {
            let field = &self.fields[draft.index];
            c.text(x, 65, w, &format!("‹   {}", SECTIONS[self.section].1), accent);
            self.hits.push(Hit(x, 54, w, 36, Target::Back));
            c.heading(x, 96, w, &field.label, fg);
            c.text(x, 132, w, &format!("Example    {}", field.hint()), muted);
            c.rect(x, 160, w, 42, 10, accent);
            c.rect(x+1, 161, w-2, 40, 9, bg);
            c.text(x+12, 172, w-24, if draft.text.is_empty() { "Default" } else { &draft.text }, fg);
            let hint = if !draft.error.is_empty() { draft.error.as_str() }
                else if self.compositor.is_some() { "Type a value. Clear to restore the default. Enter saves." }
                else { "Type a value. Enter saves. Escape cancels." };
            c.paragraph(x, 213, w, c.h-275, hint, muted);
            for (i, (name,target)) in [("Cancel",Target::Back),("Clear",Target::Unbind),("Save",Target::Save)].into_iter().enumerate() {
                let left = x + i as i32*(w/3);
                c.rect(left,c.h-54,w/3-5,38,9,if i == 2 { accent } else { tile });
                c.text(left+10,c.h-44,w/3-16,name,if i == 2 { ink } else { fg });
                self.hits.push(Hit(left,c.h-54,w/3-5,38,target));
            }
            return;
        }
        if let (Some(edit), Some(editor)) = (&self.edit, &self.shortcuts) {
            let row = &editor.rows[edit.index];
            c.text(x, 65, w, "‹   Keyboard & Shortcuts", accent);
            self.hits.push(Hit(x, 54, w, 36, Target::Back));
            c.heading(x, 95, w, &row.label, fg);
            let defaults = if row.defaults.is_empty() { "Unbound".into() } else { row.defaults.join("   ") };
            let prompt = if row.new_command() { "Program and arguments".into() } else { format!("Default    {defaults}") };
            c.text(x, 129, w, &prompt, muted);
            c.rect(x, 160, w, 42, 10, accent);
            c.rect(x+1, 161, w-2, 40, 9, bg);
            let field = match &edit.record {
                Some(record) if record.active => "Press a shortcut…",
                Some(_) => "Waiting for keyboard…",
                None if edit.text.is_empty() && row.new_command() => "kitty --single-instance",
                None if edit.text.is_empty() => "Unbound",
                None => &edit.text,
            };
            c.text(x+12, 172, w-24, field, fg);
            let hint = if !edit.error.is_empty() { edit.error.as_str() }
                else if row.new_command() { "Quote arguments with spaces. Next, assign the keyboard shortcut." }
                else if edit.record.is_some() { "Esc cancels recording. The session quit shortcut stays active." }
                else { "Type shortcuts separated by spaces, or record a replacement. Enter saves." };
            c.paragraph(x, 213, w, c.h-275, hint, if edit.error.is_empty() { muted } else { accent });
            let step = (w+6)/4;
            let record = if edit.record.is_some() { "Stop" } else { "Record" };
            for (i, (name, target)) in [(record, Target::Record), ("Clear", Target::Unbind),
                ("Reset", Target::Reset), ("Save", Target::Save)].into_iter().enumerate() {
                if row.new_command() && matches!(target,Target::Record | Target::Reset) { continue; }
                let name = if row.new_command() && target == Target::Save { "Next" } else { name };
                let left = x + i as i32*step;
                let save = target == Target::Save;
                c.rect(left, c.h-54, step-6, 38, 10, if save { accent } else { tile });
                c.text(left+9, c.h-44, step-16, name, if save { ink } else { fg });
                self.hits.push(Hit(left, c.h-54, step-6, 38, target));
            }
            return;
        }
        if self.page() == "paw2-shortcuts" && self.shortcuts.is_none() {
            c.heading(x, 64, w, "Keyboard & Shortcuts", fg);
            c.paragraph(x, 120, w, c.h-145, &self.notice, muted);
            return;
        }
        if let Some((title, body)) = &self.detail {
            c.text(x, 70, w, "‹   Notifications", accent);
            self.hits.push(Hit(x, 60, w, 42, Target::Back));
            c.heading(x, 114, w, title, fg);
            c.paragraph(x, 158, w, c.h-182, body, fg);
            return;
        }
        let section = SECTIONS[self.section].1;
        let shortcuts = self.page() == "paw2-shortcuts";
        if shortcuts {
            let mut left = x;
            for (i, &filter) in FILTERS.iter().enumerate() {
                let width = (w-90)/5 + [0, 30, 14, 3, 3][i];
                let selected = self.filter == i;
                c.rect(left, 58, width, 32, 9, if selected { accent } else { tile });
                c.text(left+7, 65, width-10, filter, if selected { ink } else { fg });
                self.hits.push(Hit(left, 58, width, 32, Target::Filter(i)));
                left += width+9;
            }
        } else {
            c.heading(x, 64, w, section, fg);
        }
        let subtitle = if let Some(device) = devices::Panel::for_panel(self.page()) {
            let label = &status.devices[device as usize];
            if label.is_empty() { "Checking…" } else { label.as_str() }
        } else {
            match self.page() {
                "paw2-shortcuts" if !self.notice.is_empty() => &self.notice,
                "paw2-shortcuts" => "Search by action or shortcut",
                "settings" => "Search settings",
                "bar" => "Move the pointer to the top edge to reveal a hidden bar",
                "themes" => &settings.palette_name,
                "wallpapers" if self.browser.is_empty() => "No images in the wallpaper folder",
                "wallpapers" => "Choose a desktop background",
                _ => "Recent messages from the shell",
            }
        };
        let hint = if !self.query.is_empty() { &self.query } else if !self.notice.is_empty() { &self.notice }
            else if !self.fields.is_empty() { "Search settings · Select a value to edit" } else { subtitle };
        c.rect(x, 95, w, 32, 10, tile);
        c.symbol('\u{eb1c}', x+18, 111, muted);
        c.text(x+36, 102, w-68, hint, if self.query.is_empty() { muted } else { accent });
        if !self.query.is_empty() {
            c.text(x+w-22, 100, 20, "×", fg);
            self.hits.push(Hit(x+w-32, 91, 32, 32, Target::Clear));
        }
        let items = self.items(status);
        self.selected = self.selected.min(items.len().saturating_sub(1));
        let capacity = Self::capacity(c.h);
        let start = self.selected / capacity * capacity;
        if items.is_empty() { c.text(x, 150, w, "No matching settings", muted); }
        for (i, (label, action)) in items.iter().enumerate().skip(start).take(capacity) {
            let y = 134 + (i - start) as i32 * 54;
            let selected = i == self.selected;
            c.rect(x, y, w, 48, 11, tile);
            if selected { c.rect(x+1, y+10, 4, 28, 2, accent); }
            let toggle = match action {
                Action::Field(index) => self.fields[*index].value.as_ref().and_then(toml::Value::as_bool),
                Action::Message("bar-toggle") => Some(settings.bar),
                Action::Message("dock-toggle") => Some(settings.dock),
                Action::Message("theme-toggle") => Some(settings.light),
                Action::Message("notification-dnd-toggle") => Some(status.dnd),
                Action::Message("osd-toggle") => Some(osd),
                Action::Message("bar-reserve-toggle") => Some(settings.bar_reserve),
                _ => None,
            };
            let right = x+w-15;
            let mut reserve = 42;
            if let Action::Shortcut(index) = action && let Some(editor) = &self.shortcuts {
                let keys = &editor.rows[*index].keys;
                let label = if editor.rows[*index].new_command() { "+".into() } else if keys.is_empty() { "Unbound".into() } else { keys.join("   ·   ") };
                reserve = (w/2).min(290);
                c.rect(right-reserve+15, y+8, reserve-15, 32, 8, bg);
                c.text(right-reserve+25, y+15, reserve-34, &label, if keys.is_empty() { muted } else { accent });
            } else if let Action::Field(index) = action && toggle.is_none() {
                let field = &self.fields[*index];
                reserve = (w/3).min(235);
                let text = field.text();
                c.text(right-reserve+18,y+15,reserve-22,if field.value.is_some() { &text } else { "Default" }, accent);
            } else if let Some(on) = toggle {
                c.rect(right-40, y+13, 40, 22, 11, if on { accent } else { bg });
                c.rect(right-if on {19} else {37}, y+16, 16, 16, 8, if on {ink} else {muted});
                reserve = 68;
            } else {
                if let Action::Run(_, Some(colors)) = action {
                    for (j, color) in colors.iter().enumerate() {
                        c.rect(right-90+j as i32*22, y+16, 16, 16, 8, *color);
                    }
                    reserve = 116;
                }
                if ui::current(action, label, settings, status) { c.text(right-15, y+15, 20, "✓", accent); }
                else if matches!(action, Action::Open(_) | Action::Read(..)) { c.text(right-12, y+15, 16, "›", muted); }
            }
            let inset = if let Some(ch) = ui::symbol(action) {
                c.symbol(ch, x+27, y+24, accent);
                48
            } else { 17 };
            c.text(x+inset, y+15, w-inset-reserve, label, fg);
            self.hits.push(Hit(x, y, w, 48, Target::Row(i)));
        }
        let pages = items.len().div_ceil(capacity);
        let room = w - if pages > 1 { 135 } else { 0 };
        let hint = if !self.notice.is_empty() && !self.query.is_empty() { &self.notice }
            else if room < 340 { "Type to search" } else { "Type to search    ·    Tab to change section" };
        c.text(x, c.h-27, room, hint, muted);
        if pages > 1 {
            c.text(x+w-92, c.h-27, 62, &format!("{} / {pages}", start/capacity+1), fg);
            for (left, label, target) in [(x+w-126,"‹",Target::Previous), (x+w-28,"›",Target::Next)] {
                c.rect(left, c.h-32, 28, 26, 8, tile);
                c.text(left+10, c.h-28, 16, label, fg);
                self.hits.push(Hit(left, c.h-32, 28, 26, target));
            }
        }
    }
}

pub struct Preferences {
    pub window: Window,
    pub dirty: bool,
    configured: bool,
    pub focused: bool,
    pub scale: i32,
    cursor: Option<CursorIcon>,
    size: (u32, u32),
    view: View,
}

impl Preferences {
    pub fn search(&mut self, query: &str) {
        self.view.query = query.into();
        self.view.selected = 0;
        self.dirty = true;
    }

    pub fn stop_recording(&mut self) {
        if let Some(edit) = &mut self.view.edit { edit.record = None; }
    }

    pub fn device(&self) -> Option<devices::Panel> { devices::Panel::for_panel(self.view.page()) }

    pub fn changed(&mut self, settings: &Settings, cmd: &str) {
        if matches!(self.view.page(), "themes" | "wallpapers") &&
            matches!(cmd, "config-reload" | "dock-reload" | "theme-toggle" | "theme-mode-toggle" | "theme-mode-set") {
            self.view.browser = settings.browse(self.view.page());
        }
        if cmd == "config-reload" && self.view.compositor.is_none() && self.view.draft.is_none() {
            self.view.fields = fields::shell(self.view.page(), settings);
        }
        if cmd == "notification-clear-history" { self.view.detail = None; }
        self.dirty = true;
    }

    pub fn paint(&mut self, pool: &mut SlotPool, settings: &Settings, status: &Status, osd: bool) -> Result<()> {
        if !self.dirty || !self.configured { return Ok(()); }
        let (width, height) = self.size;
        let w = i32::try_from(width)?.checked_mul(self.scale).ok_or("invalid width")?;
        let h = i32::try_from(height)?.checked_mul(self.scale).ok_or("invalid height")?;
        if w <= 0 || h <= 0 || i64::from(w)*i64::from(h) > 64*1024*1024 { return Err("invalid settings size".into()); }
        let (buffer, data) = pool.create_buffer(w, h, w*4, wl_shm::Format::Argb8888)?;
        Canvas::paint(data, w, h, self.scale, |c| self.view.draw(c, settings, status, osd, self.focused));
        let surface = self.window.wl_surface();
        surface.set_buffer_scale(self.scale);
        surface.damage_buffer(0, 0, w, h);
        buffer.attach_to(surface)?;
        self.window.commit();
        self.dirty = false;
        Ok(())
    }
}

impl WindowHandler for Shell {
    fn request_close(&mut self, _: &Connection, _: &QueueHandle<Self>, window: &Window) {
        if self.preferences.as_ref().is_some_and(|w| w.window == *window) { self.preferences = None; }
    }

    fn configure(&mut self, _: &Connection, _: &QueueHandle<Self>, window: &Window, config: WindowConfigure, _: u32) {
        if let Some(w) = &mut self.preferences && w.window == *window {
            w.configured = true;
            let (width, height) = config.new_size;
            let bounds = config.suggested_bounds.unwrap_or((u32::MAX, u32::MAX));
            w.size = (
                width.map_or(w.size.0.min(bounds.0), |n| n.get()).max(MIN_SIZE.0),
                height.map_or(w.size.1.min(bounds.1), |n| n.get()).max(MIN_SIZE.1),
            );
            w.dirty = true;
        }
    }
}
delegate_xdg_shell!(Shell);
delegate_xdg_window!(Shell);

fn edge(x: i32, y: i32, w: i32, h: i32) -> Option<(ResizeEdge, CursorIcon)> {
    use ResizeEdge::*;
    Some(match (x < 6, x >= w-6, y < 6, y >= h-6) {
        (true, _, true, _) => (TopLeft, CursorIcon::NwResize),
        (true, _, _, true) => (BottomLeft, CursorIcon::SwResize),
        (_, true, true, _) => (TopRight, CursorIcon::NeResize),
        (_, true, _, true) => (BottomRight, CursorIcon::SeResize),
        (true, ..) => (Left, CursorIcon::WResize),
        (_, true, ..) => (Right, CursorIcon::EResize),
        (_, _, true, _) => (Top, CursorIcon::NResize),
        (_, _, _, true) => (Bottom, CursorIcon::SResize),
        _ => return Option::None,
    })
}

impl Shell {
    pub fn open_preferences(&mut self, context: &str) {
        self.close();
        let section = section_index(context);
        if self.preferences.is_none() {
            let surface = self.compositor.create_surface(&self.qh);
            let window = self.xdg.create_window(surface, WindowDecorations::ClientOnly, &self.qh);
            window.set_title("paw-MAX Settings");
            window.set_app_id(SETTINGS_ID);
            window.set_min_size(Some(MIN_SIZE));
            let bounds = self.focused().or_else(|| self.outputs.outputs().next())
                .and_then(|o| self.outputs.info(&o)).and_then(|info| {
                    let scale = info.scale_factor.max(1);
                    let (w,h) = info.logical_size.or_else(|| info.modes.iter().find(|m| m.current)
                        .map(|m| (m.dimensions.0 / scale, m.dimensions.1 / scale)))?;
                    Some((u32::try_from(w).ok()?, u32::try_from(h).ok()?))
                });
            window.commit();
            self.preferences = Some(Preferences {
                window, dirty: false, configured: false, focused: false, scale: 1, cursor: None, size: initial_size(bounds), view: View::default(),
            });
        } else {
            self.control.action(json!({"cmd":"focus-settings"}));
        }
        if let Some(index) = section { self.preference_target(Target::Section(index)); }
        if context == "shell-shortcuts" { self.preference_target(Target::Filter(3)); }
    }

    pub(super) fn edit_field(&mut self, index: usize) {
        let Some(w) = &mut self.preferences else { return };
        let Some(field) = w.view.fields.get(index) else { return };
        let mut text = field.text();
        let toggle = field.value.as_ref().and_then(toml::Value::as_bool);
        if let Some(on) = toggle { text = (!on).to_string(); }
        if matches!(field.key.as_str(),"bar.main.position"|"bar.default.position"|"dock.position"|"shell.launcher.search_position") {
            text = if text == "top" { "bottom" } else { "top" }.into();
        }
        if field.key == "shell.launcher.layout" { text = if text == "simple" { "full" } else { "simple" }.into(); }
        if matches!(field.key.as_str(),"control_center.sidebar"|"control_center.sidebar_section") {
            text=match text.as_str() {"full"=>"compact","compact"=>"none",_=>"full"}.into();
        }
        let immediate = text != field.text();
        w.view.draft = Some(fields::Draft { index, text, error: String::new() });
        w.dirty = true;
        if immediate { self.preference_target(Target::Save); }
    }

    pub(super) fn edit_shortcut(&mut self, index: usize) {
        if let Some(w) = &mut self.preferences
            && let Some(row) = w.view.shortcuts.as_ref().and_then(|editor| editor.rows.get(index)) {
            w.view.edit = Some(Edit { index, text: row.keys.join(" "), record: None, error: String::new() });
            w.view.hits.clear();
            w.dirty = true;
        }
    }

    fn preference_target(&mut self, target: Target) {
        let Some(w) = &mut self.preferences else { return };
        w.dirty = true;
        let capacity = View::capacity(w.size.1 as i32) as isize;
        let view = &mut w.view;
        view.hits.clear();
        if let Some(draft) = &mut view.draft {
            match target {
                Target::Unbind => { draft.text.clear(); return; }
                Target::Save => {
                    let field = &view.fields[draft.index];
                    if let Err(err) = field.save(view.compositor.as_mut(), &draft.text) {
                        draft.error = err.to_string();
                        return;
                    }
                    let section = view.section;
                    let selected = view.selected;
                    let query = view.query.clone();
                    let label = field.label.clone();
                    if view.compositor.is_none() { self.message("config-reload"); }
                    self.preference_target(Target::Section(section));
                    if let Some(w) = &mut self.preferences {
                        w.view.query = query;
                        w.view.selected = selected;
                        w.view.notice = format!("Saved · {label}");
                    }
                    return;
                }
                _ => view.draft = None,
            }
        }
        match target {
            Target::Filter(i) => {
                if view.shortcuts.is_none() { return; }
                view.filter = i;
                view.selected = 0;
                view.notice.clear();
            }
            Target::Record | Target::Save | Target::Unbind | Target::Reset => {
                let (Some(edit), Some(editor)) = (&mut view.edit, &mut view.shortcuts) else { return };
                edit.error.clear();
                let recording = edit.record.take().is_some();
                match target {
                    Target::Record if !recording => {
                        if let (Some(manager), Some(seat)) = (&self.inhibit, self.seats.seats().next()) {
                            let proxy = manager.inhibit_shortcuts(w.window.wl_surface(), &seat, &self.qh, ());
                            edit.record = Some(Recording { proxy, active: false });
                        } else {
                            edit.error = "Recording unavailable. Type the shortcut instead.".into();
                        }
                    }
                    Target::Reset => edit.text = editor.rows[edit.index].defaults.join(" "),
                    Target::Unbind => edit.text.clear(),
                    Target::Save => {
                        if editor.rows[edit.index].new_command() {
                            match apps::parse_command(&edit.text).and_then(|argv| editor.command(argv)) {
                                Ok(index) => {
                                    edit.index = index;
                                    edit.text = editor.rows[index].keys.join(" ");
                                    view.query.clear();
                                }
                                Err(err) => edit.error = err.to_string(),
                            }
                            return;
                        }
                        let keys = edit.text.split_whitespace().map(String::from).collect();
                        match editor.save(edit.index, keys) {
                            Ok(()) => {
                                view.notice = format!("Saved · {}", editor.rows[edit.index].label);
                                view.edit = None;
                            }
                            Err(error) => edit.error = error.to_string(),
                        }
                    }
                    _ => (),
                }
            }
            Target::Close => self.preferences = None,
            Target::Minimize => w.window.set_minimized(),
            Target::Back => { view.edit = None; view.detail = None; }
            Target::Clear => { view.query.clear(); view.notice.clear(); view.selected = 0; }
            Target::Previous => view.move_by(-capacity, &self.status),
            Target::Next => view.move_by(capacity, &self.status),
            Target::Section(index) => {
                view.select(index, &self.settings);
                if matches!(view.page(), "effects" | "paw2" | "paw2-displays") {
                    match crate::config::editor::Editor::open() {
                        Ok(editor) => {
                            view.fields = fields::compositor(view.page(), &editor.document, &self.snapshot);
                            view.compositor = Some(editor);
                            if view.fields.is_empty() { view.notice = "No connected displays".into(); }
                        }
                        Err(err) => view.notice = err.to_string(),
                    }
                }
                if view.page() == "paw2-shortcuts" {
                    match Editor::open().and_then(|mut editor| {
                        editor.add_apps(self.apps.iter().map(|app| (app.id.as_str(), app.name.as_str())))?;
                        Ok(editor)
                    }) {
                        Ok(editor) => view.shortcuts = Some(editor),
                        Err(err) => view.notice = err.to_string(),
                    }
                }
                if let Some(device) = w.device() { self.request_device(device, "", None); }
            }
            Target::Row(i) => {
                view.selected = i;
                let Some((_, action)) = view.items(&self.status).into_iter().nth(i) else { return };
                match action {
                    Action::Open(page) => {
                        if let Some(i) = SECTIONS.iter().position(|s| s.0 == page) {
                            self.preference_target(Target::Section(i));
                        }
                    }
                    Action::Read(title, body) => view.detail = Some((title, body)),
                    Action::Message("config-reload") => { self.message("config-reload"); }
                    other => {
                        let cmd = match &other {
                            Action::Message(s) => *s,
                            Action::Run(s, _) => s,
                            _ => "",
                        };
                        match self.settings.persist_action(cmd) {
                            Ok(true) => { self.message("config-reload"); }
                            Ok(false) => self.activate(other, None),
                            Err(err) => view.notice = err.to_string(),
                        }
                    }
                }
            }
        }
    }

    pub fn preference_key(&mut self, key: xkb::Keysym, text: String, code: xkb::Keycode) {
        let Some(w) = &mut self.preferences else { return };
        w.dirty = true;
        let view = &mut w.view;
        if view.page() == "paw2-shortcuts" && view.shortcuts.is_none() && !matches!(key, xkb::Keysym::Tab | xkb::Keysym::ISO_Left_Tab | xkb::Keysym::Escape) { return; }
        if let Some(draft) = &mut view.draft {
            draft.error.clear();
            match key {
                xkb::Keysym::Escape => self.preference_target(Target::Back),
                xkb::Keysym::Return | xkb::Keysym::KP_Enter => self.preference_target(Target::Save),
                xkb::Keysym::Delete => draft.text.clear(),
                xkb::Keysym::BackSpace => { draft.text.pop(); }
                _ if !text.chars().any(char::is_control) && draft.text.len()+text.len() <= 4096 => draft.text.push_str(&text),
                _ => (),
            }
            return;
        }
        if let Some(edit) = &mut view.edit {
            if let Some(record) = &edit.record {
                if key == xkb::Keysym::Escape { edit.record = None; }
                else if record.active && let Some(value) = self.keys.as_ref().and_then(|s| chord(s, code)) {
                    edit.text = value;
                    edit.record = None;
                }
                return;
            }
            edit.error.clear();
            match key {
                xkb::Keysym::Escape => self.preference_target(Target::Back),
                xkb::Keysym::Return | xkb::Keysym::KP_Enter => self.preference_target(Target::Save),
                xkb::Keysym::BackSpace => { edit.text.pop(); }
                xkb::Keysym::Delete => edit.text.clear(),
                _ if !text.chars().any(char::is_control) && edit.text.len()+text.len() <= 1024 => edit.text.push_str(&text),
                _ => (),
            }
            return;
        }
        let count = SECTIONS.len();
        let target = match key {
            xkb::Keysym::Tab => Target::Section((view.section+1)%count),
            xkb::Keysym::ISO_Left_Tab => Target::Section((view.section+count-1)%count),
            xkb::Keysym::BackSpace | xkb::Keysym::Escape if view.detail.is_some() => Target::Back,
            _ if view.detail.is_some() => return,
            xkb::Keysym::Escape if !view.query.is_empty() => Target::Clear,
            xkb::Keysym::Escape => Target::Close,
            xkb::Keysym::Page_Up => Target::Previous,
            xkb::Keysym::Page_Down => Target::Next,
            xkb::Keysym::Up => { view.move_by(-1, &self.status); return; }
            xkb::Keysym::Down => { view.move_by(1, &self.status); return; }
            xkb::Keysym::Return | xkb::Keysym::KP_Enter => Target::Row(view.selected),
            xkb::Keysym::BackSpace => { view.query.pop(); view.selected = 0; return; }
            _ => {
                if !text.is_empty() && !text.chars().any(char::is_control) && view.query.len() + text.len() <= 256 {
                    view.notice.clear();
                    view.query.push_str(&text);
                    view.selected = 0;
                }
                return;
            }
        };
        self.preference_target(target);
    }

    pub fn preference_pointer(&mut self, conn: &Connection, pointer: &WlPointer, event: &PointerEvent) {
        let Some(w) = &mut self.preferences else { return };
        let (x,y) = (event.position.0 as i32, event.position.1 as i32);
        let border = edge(x, y, w.size.0 as i32, w.size.1 as i32);
        let hit = w.view.hit(x, y);
        match event.kind {
            PointerEventKind::Enter { .. } | PointerEventKind::Motion { .. } => {
                if let Some(p) = &self.pointer {
                    let icon = border.map_or(if hit.is_some() { CursorIcon::Pointer } else { CursorIcon::Default }, |b| b.1);
                    if w.cursor != Some(icon) && p.set_cursor(conn, icon).is_ok() { w.cursor = Some(icon); }
                }
                if let Some(Target::Row(i)) = hit && w.view.selected != i {
                    w.view.selected = i;
                    w.dirty = true;
                }
            }
            PointerEventKind::Leave { .. } => w.cursor = None,
            PointerEventKind::Press { button: 0x110, serial, .. } => {
                let Some(data) = pointer.data::<PointerData>() else { return };
                if let Some((edge,_)) = border { w.window.resize(data.seat(), serial, edge); }
                else if let Some(target) = hit { self.preference_target(target); }
                else if y < 49 { w.window.move_(data.seat(), serial); }
            }
            PointerEventKind::Axis { vertical, .. } if w.view.detail.is_none() && w.view.edit.is_none() && w.view.draft.is_none() => {
                let steps = super::wayland::scroll_steps(&mut w.view.scroll, vertical);
                if steps != 0 {
                    w.view.move_by(steps.saturating_mul(View::capacity(w.size.1 as i32) as isize), &self.status);
                    w.dirty = true;
                }
            }
            _ => (),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recorder_ignores_modifiers_and_preserves_shifted_number_keys() {
        let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        let map = xkb::Keymap::new_from_names(&context, "", "", "us", "", None, xkb::KEYMAP_COMPILE_NO_FLAGS).unwrap();
        let mut state = xkb::State::new(&map);
        for key in ["LWIN", "LFSH"] {
            let code = map.key_by_name(key).unwrap();
            state.update_key(code, xkb::KeyDirection::Down);
            assert_eq!(chord(&state, code), None);
        }
        assert_eq!(chord(&state, map.key_by_name("AE01").unwrap()).as_deref(), Some("Super+Shift+1"));
        let map = xkb::Keymap::new_from_names(&context, "", "", "ru,us", "", None, xkb::KEYMAP_COMPILE_NO_FLAGS).unwrap();
        let state = xkb::State::new(&map);
        assert_eq!(chord(&state, map.key_by_name("AD01").unwrap()).as_deref(), Some("q"));
    }

    #[test]
    fn shortcut_search_filters_and_editor_controls_fit_the_managed_window() {
        let settings = Settings::from_values(&toml::from_str("theme.builtin='Tokyo-Night'").unwrap()).unwrap();
        let mut view = View::default();
        let status = Status::default();
        view.query = "keybind".into();
        assert!(matches!(view.items(&status).as_slice(), [(_, Action::Open("paw2-shortcuts"))]));
        let section = section_index("shortcuts").unwrap();
        assert_eq!(section_index("shell-shortcuts"), Some(section));
        view.select(section, &settings);
        let mut editor = Editor::preview();
        editor.add_apps([("demo", "Example app")].into_iter()).unwrap();
        view.shortcuts = Some(editor);
        for (filter, query, expected) in [(0, "super+left", "Focus left"), (3, "launcher", "Shell · Launcher"),
            (4, "example", "Launch · Example app"), (2, "workspace 7", "Switch to workspace 7")] {
            view.filter = filter;
            view.query = query.into();
            assert_eq!(view.items(&status)[0].0, expected);
        }
        view.query.clear();
        view.filter = 0;
        for (width, height) in [(960,640), (440,360)] {
            let mut data = vec![0; (width*height*4) as usize];
            for editing in [false, true] {
                view.edit = editing.then(|| Edit { index: 0, text: "Super+h Super+Left".into(), error: String::new(), record: None });
                Canvas::paint(&mut data, width, height, 1, |c| view.draw(c, &settings, &status, true, true));
                if editing {
                    for action in [Target::Back, Target::Record, Target::Reset, Target::Unbind, Target::Save] {
                        let Hit(x,y,w,h,_) = view.hits.iter().find(|h| h.4 == action).unwrap();
                        assert_eq!(view.hit(x+w/2, y+h/2), Some(action));
                    }
                }
            }
        }
    }

    #[test]
    fn initial_window_fits_small_displays_and_leaves_room_for_chrome() {
        assert_eq!(initial_size(None), (960, 640));
        assert_eq!(initial_size(Some((800, 600))), (752, 462));
        assert_eq!(initial_size(Some((480, 480))), MIN_SIZE);
    }

    #[test]
    fn resize_edges_leave_controls_and_header_draggable_area_clear() {
        for (x, y, expected) in [
            (1, 1, ResizeEdge::TopLeft), (300, 1, ResizeEdge::Top),
            (639, 1, ResizeEdge::TopRight), (638, 210, ResizeEdge::Right),
            (639, 399, ResizeEdge::BottomRight), (220, 397, ResizeEdge::Bottom),
            (2, 397, ResizeEdge::BottomLeft), (3, 180, ResizeEdge::Left),
        ] {
            assert_eq!(edge(x, y, 640, 400).unwrap().0, expected);
        }
        assert!(edge(80, 20, 640, 400).is_none());
        assert!(edge(610, 23, 640, 400).is_none());
    }

    #[test]
    fn managed_settings_resizes_and_keeps_navigation_separate_from_quick_panels() {
        let settings = Settings::from_values(&toml::from_str("theme.builtin='Tokyo-Night'\nwallpaper.directory='/missing/fixture'").unwrap()).unwrap();
        let mut status = Status::default();
        status.remember("Calendar", "Team meeting in 15 minutes");
        status.browser = settings.browse("themes");
        status.devices = ["balanced".into(), "50%".into(), "Music   Artist — Title".into()];
        let mut view = View::default();
        view.query = "power".into();
        assert!(matches!(view.items(&status).as_slice(), [(_, Action::Open("power"))]));
        for (section, (name, _)) in SECTIONS.iter().enumerate() {
            view.select(section, &settings);
            if matches!(*name, "effects" | "paw2" | "paw2-displays") {
                view.fields = fields::compositor(name, &toml::from_str("").unwrap(), &json!({"outputs":[{"name":"DP-1"}]}));
            }
            if *name == "paw2-shortcuts" { view.shortcuts = Some(Editor::preview()); }
            assert!(view.query.is_empty());
            for (width, height, scale) in [(960,640,1), (440,360,1), (720,460,2)] {
                let (w,h) = (width*scale, height*scale);
                let mut data = vec![0; (w*h*4) as usize];
                Canvas::paint(&mut data, w, h, scale, |c| view.draw(c, &settings, &status, true, true));
                assert_eq!(view.hit(width-30, 24), Some(Target::Close));
                assert_eq!(view.hit(width-74, 24), Some(Target::Minimize));
                assert_eq!(view.hit(width/2, 24), None);
                assert_eq!(view.hit(width-100, 150), Some(Target::Row(0)));
                for Hit(x,y,w,h,target) in &view.hits {
                    assert!(*x >= 6 && *y >= 6 && x+w <= width-6 && y+h <= height-6, "{name} {target:?}");
                    assert_eq!(view.hit(x+w/2, y+h/2), Some(*target));
                }
            }
        }
        view.select(1, &settings);
        view.move_by(8, &status);
        assert_eq!(view.selected, 8);
        assert!(!status.browser.is_empty());
        assert_eq!(status.history.len(), 1);
    }
}
