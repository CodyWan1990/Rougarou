use super::*;

impl<T> Column<T> {
    pub(super) fn new(window: T) -> Self {
        Self {
            windows: vec![window],
            row_weights: vec![1.0],
            focused: 0,
            width: None,
        }
    }

    /// The window in this column's remembered row.
    ///
    /// `None` only if `focused` has gone stale, which the two resync sites are
    /// there to prevent - but this is what every reader uses, so a bug there
    /// costs a missed focus rather than a panicking index.
    pub(super) fn focused_window(&self) -> Option<&T> {
        self.windows.get(self.focused)
    }
}

/// Where a tiled window sits: an index into `Workspace.columns`, then into that
/// column's windows.
pub(super) type Slot = (usize, usize);

/// out of date. Read it through [`Self::focused_window`] rather than indexing.
pub(super) struct Column<T = Window> {
    pub(super) windows: Vec<T>,
    pub(super) row_weights: Vec<f64>,
    pub(super) focused: usize,
    pub(super) width: Option<f64>,
}

pub(super) struct WindowGroup {
    pub(super) windows: Vec<Window>,
    pub(super) tiled: Vec<Window>,
    pub(super) row_weights: Vec<f64>,
    pub(super) focused: usize,
    pub(super) width: Option<f64>,
    pub(super) fullscreen: Option<Window>,
    pub(super) floating: bool,
    pub(super) tab_groups: Vec<TabGroup>,
}

#[derive(Clone)]
pub(super) struct TabGroup<T = Window> {
    pub(super) id: usize,
    pub(super) windows: Vec<T>,
    pub(super) active: usize,
}

/// What was decided by hand, or by the floating layout, for one window.

#[derive(Default)]
pub(super) struct Workspace {
    pub(super) windows: Vec<Window>,
    /// Index into `windows`. Kept in step by `focus_after_removal` and by every
    /// mutation that touches `windows`; readers still go through `get` rather
    /// than indexing, because a desync here would panic the whole session
    /// rather than lose one window's focus.
    pub(super) focused: Option<usize>,
    pub(super) columns: Vec<Column>,
    pub(super) tab_groups: Vec<TabGroup>,
    pub(super) offset: i32,
    pub(super) fullscreen: Option<Window>,
    pub(super) layout: LayoutMode,
    /// The layout of the last layout pass that showed this workspace.
    pub(super) laid_out: LayoutMode,
    /// Picked by a binding or the socket. Until then the workspace follows
    /// `layout.default`, so changing that applies to it straight away.
    pub(super) layout_chosen: bool,
    /// The rest are this workspace's adjustments; `None` follows the config.
    pub(super) master_count: Option<usize>,
    pub(super) master_ratio: Option<f64>,
    pub(super) master_weights: Vec<f64>,
    pub(super) dwindle_ratios: Vec<Option<f64>>,
    /// Whether each dwindle split cut side by side, as of the last layout pass.
    /// Keyboard resizing looks a window's split up here: under
    /// `split = "longest"` the direction depends on the geometry.
    pub(super) dwindle_vertical: Vec<bool>,
    /// The newest window and the one that had focus when it opened. Closing the
    /// newest window while it still has focus goes back there, so a window that
    /// flashes open and shut - `wl-copy` grabbing the clipboard, a launcher -
    /// leaves you where you were instead of on whatever sits next to it.
    pub(super) opened_from: Option<(Window, Window)>,
}

impl Workspace {
    pub(super) fn adopt_layout_state(&mut self, source: &Self) {
        self.layout = source.layout;
        self.layout_chosen = source.layout_chosen;
        self.master_count = source.master_count;
        self.master_ratio = source.master_ratio;
        self.master_weights.clone_from(&source.master_weights);
        self.dwindle_ratios.clone_from(&source.dwindle_ratios);
        self.dwindle_vertical.clone_from(&source.dwindle_vertical);
    }

    pub(super) fn add(&mut self, window: Window, floating: bool) {
        self.opened_from = self
            .focused_window()
            .map(|previous| (window.clone(), previous.clone()));
        if !floating {
            let index = column_insertion_index(self.focused_column(), self.columns.len());
            self.columns.insert(index, Column::new(window.clone()));
        }
        self.windows.push(window);
        self.focused = Some(self.windows.len() - 1);
    }

    pub(super) fn add_group(&mut self, group: WindowGroup) {
        let index = self.columns.len();
        self.add_group_at(group, index);
    }

    pub(super) fn add_group_at(&mut self, group: WindowGroup, column_index: usize) {
        if group.floating {
            self.add(group.windows[0].clone(), true);
        } else {
            let focused = group.tiled.get(group.focused).cloned();
            self.windows.extend(group.windows.iter().cloned());
            self.columns.insert(
                column_index.min(self.columns.len()),
                Column {
                    windows: group.tiled,
                    row_weights: group.row_weights,
                    focused: group.focused,
                    width: group.width,
                },
            );
            self.tab_groups.extend(group.tab_groups);
            self.focused = focused.and_then(|window| self.window_index(&window));
        }
        if self.fullscreen.is_none() {
            self.fullscreen = group.fullscreen;
        }
    }

    pub(super) fn window_index(&self, window: &Window) -> Option<usize> {
        self.windows.iter().position(|item| item == window)
    }

    pub(super) fn column_of(&self, window: usize) -> Option<usize> {
        self.columns
            .iter()
            .position(|column| column.windows.iter().any(|tile| tile.id() == window))
    }

    pub(super) fn focused_column(&self) -> Option<usize> {
        self.column_of(self.windows.get(self.focused?)?.id())
    }

    pub(super) fn focus_window(&mut self, window: &Window) {
        if let Some(group_index) = self
            .tab_groups
            .iter()
            .position(|group| group.windows.contains(window))
        {
            let group = &self.tab_groups[group_index];
            if let (Some(active), Some(next)) = (
                group.windows.get(group.active).cloned(),
                group.windows.iter().position(|item| item == window),
            ) && active != *window
                && let Some(tile) = self
                    .columns
                    .iter_mut()
                    .flat_map(|column| &mut column.windows)
                    .find(|tile| **tile == active)
            {
                *tile = window.clone();
                self.tab_groups[group_index].active = next;
            }
        }
        self.focused = self.window_index(window);
        if let Some((column, pos)) = self.columns.iter_mut().find_map(|column| {
            let pos = column.windows.iter().position(|item| item == window)?;
            Some((column, pos))
        }) {
            column.focused = pos;
        }
    }

    pub(super) fn remove_from_column(&mut self, window: &Window) -> Option<Option<f64>> {
        if let Some((active, width)) = self.detach_tab(window) {
            return active.then_some(width);
        }
        self.remove_tile_from_column(window)
    }

    pub(super) fn remove_tile_from_column(&mut self, window: &Window) -> Option<Option<f64>> {
        let (column_index, row) = self.columns.iter().enumerate().find_map(|(ci, column)| {
            let row = column.windows.iter().position(|item| item == window)?;
            Some((ci, row))
        })?;
        let column = &mut self.columns[column_index];
        let width = column.width;
        column.windows.remove(row);
        column.row_weights.remove(row);
        column.focused = focus_after_removal(Some(column.focused), row, column.windows.len())
            .unwrap_or_default();
        if column.windows.is_empty() {
            self.columns.remove(column_index);
        }
        Some(width)
    }

    /// Removes one member without disturbing the tile occupied by the rest of
    /// its group. The boolean says whether the removed member occupied that
    /// tile, which callers need when turning only the active tab floating.
    pub(super) fn detach_tab(&mut self, window: &Window) -> Option<(bool, Option<f64>)> {
        let group_index = self
            .tab_groups
            .iter()
            .position(|group| group.windows.contains(window))?;
        let member = self.tab_groups[group_index]
            .windows
            .iter()
            .position(|item| item == window)?;
        let active_window = self.tab_groups[group_index]
            .windows
            .get(self.tab_groups[group_index].active)?
            .clone();
        let active = member == self.tab_groups[group_index].active;
        let column_index = self
            .columns
            .iter()
            .position(|column| column.windows.contains(&active_window));
        let width = column_index.and_then(|index| self.columns[index].width);

        let group = &mut self.tab_groups[group_index];
        group.windows.remove(member);
        group.active = focus_after_removal(Some(group.active), member, group.windows.len())
            .unwrap_or_default();
        if active
            && let Some(column_index) = column_index
            && let Some(tile) = self.columns[column_index]
                .windows
                .iter_mut()
                .find(|tile| **tile == active_window)
            && let Some(next) = group.windows.get(group.active)
        {
            *tile = next.clone();
        }
        if group.windows.len() < 2 {
            self.tab_groups.remove(group_index);
        }
        Some((active, width))
    }

    pub(super) fn tab_group_index(&self, window: &Window) -> Option<usize> {
        self.tab_groups
            .iter()
            .position(|group| group.windows.contains(window))
    }

    pub(super) fn cycle_tab(&mut self, delta: i32) -> bool {
        let focused = self.focused_window().cloned();
        let Some(group_index) = focused
            .as_ref()
            .and_then(|window| self.tab_group_index(window))
        else {
            return false;
        };
        let len = self.tab_groups[group_index].windows.len();
        let next = wrapping_index(self.tab_groups[group_index].active, len, delta);
        let window = self.tab_groups[group_index].windows[next].clone();
        self.focus_window(&window);
        true
    }

    pub(super) fn group_or_expel_tab(&mut self, target: Option<Window>, delta: i32) -> bool {
        if self.layout == LayoutMode::Floating {
            return false;
        }
        let Some(focused) = self.focused_window().cloned() else {
            return false;
        };
        if self.tab_group_index(&focused).is_some() {
            let Some(column) = self
                .columns
                .iter()
                .position(|column| column.windows.contains(&focused))
            else {
                return false;
            };
            self.detach_tab(&focused);
            let index = if delta < 0 { column } else { column + 1 };
            self.columns
                .insert(index.min(self.columns.len()), Column::new(focused.clone()));
            self.focus_window(&focused);
            return true;
        }

        let Some(target) = target.filter(|target| *target != focused) else {
            return false;
        };
        if self.remove_tile_from_column(&focused).is_none() {
            return false;
        }
        self.add_tab(focused, target)
    }

    pub(super) fn add_tab(&mut self, focused: Window, target: Window) -> bool {
        if let Some(group_index) = self.tab_group_index(&target) {
            let Some(old) = self.tab_groups[group_index]
                .windows
                .get(self.tab_groups[group_index].active)
                .cloned()
            else {
                return false;
            };
            self.tab_groups[group_index].windows.push(focused.clone());
            self.tab_groups[group_index].active = self.tab_groups[group_index].windows.len() - 1;
            if let Some(tile) = self
                .columns
                .iter_mut()
                .flat_map(|column| &mut column.windows)
                .find(|tile| **tile == old)
            {
                *tile = focused.clone();
            }
        } else if let Some(tile) = self
            .columns
            .iter_mut()
            .flat_map(|column| &mut column.windows)
            .find(|tile| **tile == target)
        {
            *tile = focused.clone();
            self.tab_groups.push(TabGroup {
                id: target.id(),
                windows: vec![target, focused.clone()],
                active: 1,
            });
        } else {
            return false;
        }
        self.focus_window(&focused);
        true
    }

    pub(super) fn dissolve_tab_groups(&mut self) -> bool {
        if self.tab_groups.is_empty() {
            return false;
        }
        let focused = self.focused_window().cloned();
        for group in std::mem::take(&mut self.tab_groups) {
            let Some(active) = group.windows.get(group.active).cloned() else {
                continue;
            };
            let Some(column) = self
                .columns
                .iter()
                .position(|column| column.windows.contains(&active))
            else {
                continue;
            };
            self.remove_tile_from_column(&active);
            for (offset, window) in group.windows.into_iter().enumerate() {
                self.columns.insert(column + offset, Column::new(window));
            }
        }
        if let Some(focused) = focused {
            self.focus_window(&focused);
        }
        true
    }

    pub(super) fn remove_where(&mut self, predicate: impl Fn(&Window) -> bool) -> Option<Window> {
        let index = self.windows.iter().position(predicate)?;
        let window = self.windows.remove(index);
        if self.fullscreen.as_ref() == Some(&window) {
            self.fullscreen = None;
        }
        self.remove_from_column(&window);
        let was_focused = self.focused == Some(index);
        self.focused = focus_after_removal(self.focused, index, self.windows.len());
        match self.opened_from.take() {
            Some((newest, previous)) if newest == window => {
                if was_focused && let Some(previous) = self.window_index(&previous) {
                    self.focused = Some(previous);
                }
            }
            Some((_, previous)) if previous == window => {}
            other => self.opened_from = other,
        }
        Some(window)
    }

    pub(super) fn take_focused(&mut self) -> Option<(Window, bool)> {
        let index = self.focused?;
        let window = self.windows.remove(index);
        let fullscreen = self.fullscreen.as_ref() == Some(&window);
        if fullscreen {
            self.fullscreen = None;
        }
        self.remove_from_column(&window);
        self.focused = focus_after_removal(Some(index), index, self.windows.len());
        Some((window, fullscreen))
    }

    pub(super) fn take_focused_group(&mut self) -> Option<WindowGroup> {
        let focused = self.focused?;
        let focused_window = self.windows[focused].clone();
        let Some(column_index) = self.focused_column() else {
            let (window, fullscreen) = self.take_focused()?;
            return Some(WindowGroup {
                windows: vec![window.clone()],
                tiled: vec![window.clone()],
                row_weights: vec![1.0],
                focused: 0,
                width: None,
                fullscreen: fullscreen.then_some(window),
                floating: true,
                tab_groups: Vec::new(),
            });
        };
        let column = self.columns.remove(column_index);
        let tab_groups = self
            .tab_groups
            .extract_if(.., |group| {
                column
                    .windows
                    .iter()
                    .any(|window| group.windows.contains(window))
            })
            .collect::<Vec<_>>();
        let mut windows = column.windows.clone();
        for group in &tab_groups {
            for window in &group.windows {
                if !windows.contains(window) {
                    windows.push(window.clone());
                }
            }
        }
        for window in &windows {
            if let Some(index) = self.window_index(window) {
                self.windows.remove(index);
            } else {
                tracing::warn!(
                    id = window.id(),
                    "tab/column window missing from workspace window list"
                );
            }
        }
        let fullscreen = self
            .fullscreen
            .take_if(|window| column.windows.contains(window));
        self.focused = self
            .columns
            .get(column_index.min(self.columns.len().saturating_sub(1)))
            .and_then(Column::focused_window)
            .and_then(|window| self.window_index(window))
            .or_else(|| (!self.windows.is_empty()).then_some(0));
        debug_assert!(column.windows.contains(&focused_window));
        Some(WindowGroup {
            windows,
            tiled: column.windows,
            row_weights: column.row_weights,
            focused: column.focused,
            width: column.width,
            fullscreen,
            floating: false,
            tab_groups,
        })
    }

    pub(super) fn drain_groups(&mut self) -> Vec<WindowGroup> {
        let mut groups = Vec::new();
        while let Some(column) = self.columns.first() {
            let Some(window) = column.focused_window().cloned() else {
                break;
            };
            self.focused = self.window_index(&window);
            let Some(group) = self.take_focused_group() else {
                break;
            };
            groups.push(group);
        }
        while !self.windows.is_empty() {
            self.focused = Some(0);
            let Some(group) = self.take_focused_group() else {
                break;
            };
            groups.push(group);
        }
        groups
    }

    pub(super) fn focus_horizontal(&mut self, delta: i32) -> bool {
        let Some(current) = self.focused_column() else {
            return false;
        };
        let Some(next) = neighbor(current, self.columns.len(), delta) else {
            return false;
        };
        let column = &self.columns[next];
        let Some(window) = column.focused_window().cloned() else {
            return false;
        };
        self.focused = self.window_index(&window);
        true
    }

    pub(super) fn focus_vertical(&mut self, delta: i32) -> bool {
        let Some(column_index) = self.focused_column() else {
            return false;
        };
        let column = &mut self.columns[column_index];
        let Some(next) = neighbor(column.focused, column.windows.len(), delta) else {
            return false;
        };
        column.focused = next;
        let window = column.windows[next].clone();
        self.focused = self.window_index(&window);
        true
    }

    /// How many windows the tiled layout places.
    pub(super) fn tiled_count(&self) -> usize {
        self.columns.iter().map(|column| column.windows.len()).sum()
    }

    pub(super) fn tiled_slots(&self) -> Vec<Slot> {
        self.columns
            .iter()
            .enumerate()
            .flat_map(|(column, item)| (0..item.windows.len()).map(move |row| (column, row)))
            .collect()
    }

    /// The focused window, every tiled slot in order, and which slot the focus
    /// occupies. `None` when nothing is focused, or the focus is floating.
    pub(super) fn focused_tiled_slot(&self) -> Option<(Window, Vec<Slot>, usize)> {
        let focused = self.focused_window()?.clone();
        let slots = self.tiled_slots();
        let current = slots
            .iter()
            .position(|&(column, row)| self.columns[column].windows[row] == focused)?;
        Some((focused, slots, current))
    }

    pub(super) fn focused_window(&self) -> Option<&Window> {
        self.focused.and_then(|index| self.windows.get(index))
    }

    pub(super) fn focused_tiled_index(&self) -> Option<usize> {
        let focused = self.focused_window()?;
        self.columns
            .iter()
            .flat_map(|column| &column.windows)
            .position(|window| window == focused)
    }

    pub(super) fn sync_layout_sizes(&mut self, tiled: usize) {
        self.master_weights.resize(tiled, 1.0);
        self.master_weights.truncate(tiled);
        self.dwindle_ratios.resize(tiled.saturating_sub(1), None);
        self.dwindle_ratios.truncate(tiled.saturating_sub(1));
    }

    pub(super) fn effective_master_count(&self, tiled: usize, config: &MasterStackConfig) -> usize {
        self.master_count
            .unwrap_or(usize::from(config.master_count))
            .clamp(1, tiled.max(1))
            .min(tiled)
    }

    pub(super) fn master_ratio(&self, config: &MasterStackConfig) -> f64 {
        self.master_ratio.unwrap_or(config.master_ratio)
    }

    pub(super) fn adjust_master_count(&mut self, delta: i32, config: &MasterStackConfig) -> bool {
        if self.layout != LayoutMode::MasterStack {
            return false;
        }
        let tiled = self.tiled_count();
        if tiled == 0 {
            return false;
        }
        let current = self.effective_master_count(tiled, config);
        let adjusted = (current as i32 + delta).clamp(1, tiled as i32) as usize;
        if adjusted == current {
            return false;
        }
        self.master_count = Some(adjusted);
        true
    }

    pub(super) fn focus_tiled(&mut self, delta: i32) -> bool {
        let Some((_, slots, current)) = self.focused_tiled_slot() else {
            return false;
        };
        let Some(next) = neighbor(current, slots.len(), delta) else {
            return false;
        };
        self.focus_tiled_at(next)
    }

    pub(super) fn focus_tiled_at(&mut self, target: usize) -> bool {
        let Some((column, row)) = self.tiled_slots().get(target).copied() else {
            return false;
        };
        let window = self.columns[column].windows[row].clone();
        self.focus_window(&window);
        true
    }

    pub(super) fn swap_tiled(&mut self, delta: i32) -> bool {
        let Some((_, slots, current)) = self.focused_tiled_slot() else {
            return false;
        };
        let Some(next) = neighbor(current, slots.len(), delta) else {
            return false;
        };
        self.swap_tiled_at(next)
    }

    pub(super) fn swap_tiled_at(&mut self, target: usize) -> bool {
        let Some((focused, slots, current)) = self.focused_tiled_slot() else {
            return false;
        };
        let Some(&(to_column, to_row)) = slots.get(target) else {
            return false;
        };
        if current == target {
            return false;
        }
        let (from_column, from_row) = slots[current];
        let other = self.columns[to_column].windows[to_row].clone();
        self.columns[from_column].windows[from_row] = other;
        self.columns[to_column].windows[to_row] = focused.clone();
        self.focus_window(&focused);
        true
    }

    pub(super) fn switch_layout(&mut self, layout: LayoutMode, enabled: &[LayoutMode]) -> bool {
        if self.layout == layout || !enabled.contains(&layout) {
            return false;
        }
        self.layout = layout;
        self.layout_chosen = true;
        self.offset = 0;
        true
    }

    pub(super) fn cycle_layout(&mut self, enabled: &[LayoutMode]) -> bool {
        let current = enabled
            .iter()
            .position(|layout| *layout == self.layout)
            .unwrap_or_default();
        self.switch_layout(enabled[(current + 1) % enabled.len()], enabled)
    }

    pub(super) fn focus_direction(&mut self, horizontal: bool, delta: i32) -> bool {
        match (self.layout, horizontal) {
            (LayoutMode::Scrolling, true) => self.focus_horizontal(delta),
            (LayoutMode::Scrolling, false) => self.focus_vertical(delta),
            _ => self.focus_tiled(delta),
        }
    }

    pub(super) fn swap_direction(&mut self, horizontal: bool, delta: i32) -> bool {
        match (self.layout, horizontal) {
            (LayoutMode::Scrolling, true) => self.swap(delta),
            (LayoutMode::Scrolling, false) => self.swap_vertical(delta),
            _ => self.swap_tiled(delta),
        }
    }

    pub(super) fn swap(&mut self, delta: i32) -> bool {
        let Some(current) = self.focused_column() else {
            return false;
        };
        let Some(next) = neighbor(current, self.columns.len(), delta) else {
            return false;
        };
        self.columns.swap(current, next);
        true
    }

    pub(super) fn swap_vertical(&mut self, delta: i32) -> bool {
        let Some(column) = self.focused_column_mut() else {
            return false;
        };
        swap_column_window(column, delta)
    }

    /// Whether the window has a place in the tiled layouts. It keeps that place
    /// while the floating layout shows it, so switching back restores it.
    pub(super) fn tiles(&self, window: &Window) -> bool {
        self.columns
            .iter()
            .any(|column| column.windows.contains(window))
            || self.tab_group_index(window).is_some()
    }

    /// A window the layout does not tile belongs to no column. That membership
    /// is the only record of floating state; nothing tracks it separately.
    pub(super) fn is_floating(&self, window: &Window) -> bool {
        self.layout == LayoutMode::Floating || !self.tiles(window)
    }

    /// The columns as they are on screen.
    pub(super) fn shown_columns(&self) -> &[Column] {
        if self.layout == LayoutMode::Floating {
            &[]
        } else {
            &self.columns
        }
    }

    /// The tile that covers the others.
    pub(super) fn maximized(&self, own: &HashMap<usize, ManualFloating>) -> Option<&Window> {
        self.shown_columns()
            .iter()
            .flat_map(|column| &column.windows)
            .find(|window| own.get(&window.id()).is_some_and(|own| own.maximized))
    }

    /// Ends the maximizing of every tile but the one [`keep_maximized`] picks.
    pub(super) fn settle_maximized(&self, own: &mut HashMap<usize, ManualFloating>) {
        let marked = self
            .windows
            .iter()
            .filter(|window| self.tiles(window))
            .map(Window::id)
            .filter(|id| own.get(id).is_some_and(|own| own.maximized))
            .collect::<Vec<_>>();
        if marked.is_empty() {
            return;
        }
        let focused = self.focused_window().filter(|window| self.tiles(window));
        let group = focused.and_then(|window| self.tab_group_index(window));
        let keep = keep_maximized(&marked, focused.map(Window::id), |id| {
            group.is_some_and(|group| {
                self.tab_groups[group]
                    .windows
                    .iter()
                    .any(|window| window.id() == id)
            })
        });
        for id in marked.into_iter().chain(keep) {
            own.entry(id).or_default().maximized = Some(id) == keep;
        }
    }

    pub(super) fn overview_window(&self) -> Option<usize> {
        self.fullscreen
            .as_ref()
            .or_else(|| self.focused_window())
            .or_else(|| self.windows.first())
            .map(Window::id)
    }

    pub(super) fn overview_column_neighbor(&self, current: usize, delta: i32) -> Option<usize> {
        if self.fullscreen.is_some() {
            return None;
        }
        let current = self.windows.iter().find(|window| window.id() == current)?;
        let floating = self
            .windows
            .iter()
            .filter(|window| self.is_floating(window))
            .cloned()
            .collect::<Vec<_>>();
        column_neighbor(self.shown_columns(), &floating, current, delta).map(|window| window.id())
    }

    pub(super) fn overview_row_neighbor(&self, current: usize, delta: i32) -> Option<usize> {
        if self.fullscreen.is_some() {
            return None;
        }
        let current = self.windows.iter().find(|window| window.id() == current)?;
        row_neighbor(self.shown_columns(), current, delta).map(|window| window.id())
    }

    pub(super) fn tile_at(&mut self, window: Window, index: usize, width: Option<f64>) {
        self.columns.insert(
            index.min(self.columns.len()),
            Column {
                windows: vec![window],
                row_weights: vec![1.0],
                focused: 0,
                width,
            },
        );
    }

    pub(super) fn consume_or_expel(&mut self, delta: i32) -> bool {
        let Some(column_index) = self.focused_column() else {
            return false;
        };
        consume_or_expel_columns(&mut self.columns, column_index, delta)
    }

    pub(super) fn cycle_column_width(&mut self, config: &LayoutConfig) -> bool {
        let presets = &config.scrolling.preset_column_widths;
        if self.layout == LayoutMode::MasterStack {
            let tiled = self.tiled_count();
            if self.effective_master_count(tiled, &config.master_stack) == tiled
                || self.focused_tiled_index().is_none()
            {
                return false;
            }
            self.master_ratio = Some(adjusted_split_ratio(
                next_preset(self.master_ratio(&config.master_stack), presets),
                0.0,
            ));
            return true;
        }
        if self.layout != LayoutMode::Scrolling {
            return false;
        }
        let Some(column) = self.focused_column_mut() else {
            return false;
        };
        cycle_column_width(column, config.scrolling.column_width, presets);
        true
    }

    pub(super) fn focused_column_mut(&mut self) -> Option<&mut Column> {
        let index = self.focused_column()?;
        self.columns.get_mut(index)
    }

    /// The dwindle split that owns the focused window on one axis, nudged by
    /// `delta`. Identical for width and height but for which axis the split is
    /// looked up on, which is what `vertical` picks.
    pub(super) fn adjust_dwindle_split(
        &mut self,
        tiled: usize,
        vertical: bool,
        delta: f64,
        config: &DwindleConfig,
    ) -> bool {
        let Some(focused) = self.focused_tiled_index() else {
            return false;
        };
        let Some(split) = dwindle_split(focused, tiled, vertical, &self.dwindle_vertical) else {
            return false;
        };
        self.sync_layout_sizes(tiled);
        let delta = if focused == split { delta } else { -delta };
        let ratio = self.dwindle_ratios[split].get_or_insert(config.split_ratio);
        adjust_split_ratio(ratio, delta)
    }

    pub(super) fn adjust_column_width(&mut self, config: &LayoutConfig, delta: f64) -> bool {
        let tiled = self.tiled_count();
        let focused = self.focused_tiled_index();
        match self.layout {
            LayoutMode::MasterStack if tiled > 1 => {
                let Some(focused) = focused else {
                    return false;
                };
                let master = self.effective_master_count(tiled, &config.master_stack);
                if master == tiled {
                    return false;
                }
                let delta = if focused < master { delta } else { -delta };
                let current = self.master_ratio(&config.master_stack);
                let adjusted = adjusted_split_ratio(current, delta);
                if adjusted == current {
                    return false;
                }
                self.master_ratio = Some(adjusted);
                return true;
            }
            LayoutMode::Dwindle => {
                return self.adjust_dwindle_split(tiled, true, delta, &config.dwindle);
            }
            LayoutMode::Monocle | LayoutMode::Floating => return false,
            LayoutMode::Scrolling => {}
            LayoutMode::MasterStack => return false,
        }
        let Some(column) = self.focused_column_mut() else {
            return false;
        };
        let current = column.width.unwrap_or(config.scrolling.column_width);
        let adjusted = adjusted_column_width(current, delta);
        if adjusted == current {
            return false;
        }
        column.width = Some(adjusted);
        true
    }

    pub(super) fn adjust_row_height(&mut self, config: &LayoutConfig, delta: f64) -> bool {
        let tiled = self.tiled_count();
        let focused = self.focused_tiled_index();
        match self.layout {
            LayoutMode::MasterStack => {
                let Some(focused) = focused else {
                    return false;
                };
                self.sync_layout_sizes(tiled);
                let master = self.effective_master_count(tiled, &config.master_stack);
                let range = if focused < master {
                    0..master
                } else {
                    master..tiled
                };
                return adjust_weights(
                    &mut self.master_weights[range.clone()],
                    focused - range.start,
                    delta,
                );
            }
            LayoutMode::Dwindle => {
                return self.adjust_dwindle_split(tiled, false, delta, &config.dwindle);
            }
            LayoutMode::Monocle | LayoutMode::Floating => return false,
            LayoutMode::Scrolling => {}
        }
        let Some(column) = self.focused_column_mut() else {
            return false;
        };
        adjust_row_weights(column, delta)
    }
}

pub(super) fn column_insertion_index(focused: Option<usize>, column_count: usize) -> usize {
    focused.map_or(column_count, |index| index + 1)
}


pub(super) fn adjusted_column_width(current: f64, delta: f64) -> f64 {
    (current + delta).clamp(0.1, 1.0)
}

pub(super) fn adjusted_split_ratio(current: f64, delta: f64) -> f64 {
    (current + delta).clamp(0.1, 0.9)
}

pub(super) fn adjust_split_ratio(ratio: &mut f64, delta: f64) -> bool {
    let adjusted = adjusted_split_ratio(*ratio, delta);
    if adjusted == *ratio {
        return false;
    }
    *ratio = adjusted;
    true
}

/// The split nearest above `focused` that cuts the way `vertical` asks, out of
/// `cuts` - each split's direction from the last layout pass.
pub(super) fn dwindle_split(focused: usize, tiled: usize, vertical: bool, cuts: &[bool]) -> Option<usize> {
    let last = focused.min(tiled.checked_sub(2)?);
    (0..=last)
        .rev()
        .find(|split| cuts.get(*split).copied() == Some(vertical))
}


pub(super) fn adjust_row_weights<T>(column: &mut Column<T>, delta: f64) -> bool {
    if column.windows.len() != column.row_weights.len() {
        return false;
    }
    adjust_weights(&mut column.row_weights, column.focused, delta)
}

pub(super) fn adjust_weights(weights: &mut [f64], focused: usize, delta: f64) -> bool {
    if weights.len() < 2 || focused >= weights.len() {
        return false;
    }
    let neighbor = if focused + 1 < weights.len() {
        focused + 1
    } else {
        focused - 1
    };
    let amount = weights.iter().sum::<f64>() * delta.abs();
    let (from, to) = if delta < 0.0 {
        (focused, neighbor)
    } else {
        (neighbor, focused)
    };
    let moved = weights[from].min(amount);
    if moved <= 0.0 {
        return false;
    }
    weights[from] -= moved;
    weights[to] += moved;
    true
}

pub(super) fn neighbor(current: usize, len: usize, delta: i32) -> Option<usize> {
    let next = current as i64 + delta as i64;
    (0..len as i64).contains(&next).then_some(next as usize)
}

pub(super) fn column_neighbor<T: Clone + PartialEq>(
    columns: &[Column<T>],
    floating: &[T],
    current: &T,
    delta: i32,
) -> Option<T> {
    let current = columns
        .iter()
        .position(|column| column.windows.contains(current))
        .or_else(|| {
            floating
                .iter()
                .position(|window| window == current)
                .map(|index| columns.len() + index)
        })?;
    let target = neighbor(current, columns.len() + floating.len(), delta)?;
    columns
        .get(target)
        .and_then(Column::focused_window)
        // `checked_sub`, not `saturating_sub`: a column whose `focused` index has
        // gone stale would otherwise fall through to the first floating window
        // instead of reporting that it has nothing to offer.
        .or_else(|| floating.get(target.checked_sub(columns.len())?))
        .cloned()
}

pub(super) fn row_neighbor<T: Clone + PartialEq>(columns: &[Column<T>], current: &T, delta: i32) -> Option<T> {
    let column = columns
        .iter()
        .find(|column| column.windows.contains(current))?;
    let current = column.windows.iter().position(|window| window == current)?;
    column
        .windows
        .get(neighbor(current, column.windows.len(), delta)?)
        .cloned()
}

pub(super) fn swap_column_window<T>(column: &mut Column<T>, delta: i32) -> bool {
    let Some(next) = neighbor(column.focused, column.windows.len(), delta) else {
        return false;
    };
    column.windows.swap(column.focused, next);
    column.row_weights.swap(column.focused, next);
    column.focused = next;
    true
}

pub(super) fn consume_or_expel_columns<T>(columns: &mut Vec<Column<T>>, current: usize, delta: i32) -> bool {
    if columns[current].windows.len() == 1 {
        let Some(target) = neighbor(current, columns.len(), delta) else {
            return false;
        };
        let mut source = columns.remove(current);
        let window = source.windows.remove(0);
        let target = if target > current { target - 1 } else { target };
        let weight = average_weight(&columns[target].row_weights);
        columns[target].windows.push(window);
        columns[target].row_weights.push(weight);
        columns[target].focused = columns[target].windows.len() - 1;
    } else {
        let column = &mut columns[current];
        // Clamped: `remove` would panic on a stale index, and this is the last
        // place that indexes `windows` by `focused` directly.
        let row = column.focused.min(column.windows.len() - 1);
        let window = column.windows.remove(row);
        column.row_weights.remove(row);
        column.focused = row.min(column.windows.len() - 1);
        let width = column.width;
        let target = if delta < 0 { current } else { current + 1 };
        columns.insert(
            target,
            Column {
                windows: vec![window],
                row_weights: vec![1.0],
                focused: 0,
                width,
            },
        );
    }
    true
}

pub(super) fn average_weight(weights: &[f64]) -> f64 {
    weights.iter().sum::<f64>() / weights.len().max(1) as f64
}

pub(super) fn cycle_column_width<T>(column: &mut Column<T>, default: f64, presets: &[f64]) {
    let current = column.width.unwrap_or(default);
    column.width = Some(next_preset(current, presets));
}

pub(super) fn next_preset(current: f64, presets: &[f64]) -> f64 {
    let same = |width: &f64| (*width - current).abs() < f64::EPSILON;
    let index = presets.iter().position(same).map_or(0, |index| index + 1);
    // Skip repeats, which would hold the cycle on one width.
    (0..presets.len())
        .map(|step| presets[(index + step) % presets.len()])
        .find(|width| !same(width))
        .unwrap_or(presets[0])
}

/// `current` moved `delta` places through `len` items, wrapping at both ends.
///
/// Guards `len == 0` because `rem_euclid(0)` panics, and two of the callers
/// count a list a client can empty.
pub(super) fn wrapping_index(current: usize, len: usize, delta: i32) -> usize {
    if len == 0 {
        return 0;
    }
    (current as i32 + delta).rem_euclid(len as i32) as usize
}

pub(super) fn workspace_neighbor(current: usize, delta: i32) -> usize {
    wrapping_index(current, WORKSPACE_COUNT, delta)
}

pub(super) fn focus_after_removal(focused: Option<usize>, removed: usize, remaining: usize) -> Option<usize> {
    if remaining == 0 {
        return None;
    }
    focused.map(|focused| {
        if focused > removed {
            focused - 1
        } else {
            focused.min(remaining - 1)
        }
    })
}
