//! top-bar: a one-line Zellij bar with flat tabs, a badge naming the machine, and what needs you.
//!
//! ```text
//!   docs-portal    api-gateway    bash              ● 1 need you   core   my-server
//! ```
//!
//! - the tabs as flat blocks, the current one highlighted; a tab whose agent needs you or
//!   failed gets a marker; click a tab to go to it, or the + after them for a new tab; a
//!   tab running an agent is named after it (`core: claude-usage` names it claude-usage);
//! - a tab with child tasks (agents in floating panes of the tab, as `zj-task --child` opens
//!   them) gets `▾N` after its name, coloured by what they add up to: amber when one needs you,
//!   red when one failed, grey while they work, green when they are done. Click it for a menu
//!   of them (Zellij's own, under the pointer: nothing moves; Esc or a click elsewhere closes
//!   it); pick one to show it floating over the tab. A ✕ on its top-right corner, a click
//!   outside it, or a click on the current tab hides it again, back on the parent;
//! - right-click a tab to close it: it turns red (`✕ close`, plus `working` when one of its
//!   agents is in the middle of something) for three seconds; a click on it then closes it
//!   without losing what its Claudes were doing. Each Claude in its panes is ended the way
//!   /exit ends it, so its SessionEnd hooks run (they can park its work card), the bar waits
//!   up to 30 s for them to leave (layouts/close-tab.sh, built into the plugin), then closes
//!   the tab. A click anywhere else, or three seconds, leaves the tab as it was;
//! - on the right: how many agents need you or failed, across every session; the input mode,
//!   only while it is not the default locked mode; the session name; and a badge with the
//!   machine's name, so it is always clear which server this is.
//!
//! Meant to sit above the terminal panes only, with the agents sidebar on its left (see
//! layouts/agents.kdl), so the tabs start where the terminal starts.
//!
//! Configuration (in the layout, all optional):
//!   host_label       "my-server"         badge text; no badge when empty
//!   needs_you_label  "need you"
//!   failed_label     "failed"
//!   close_label      "✕ close"           a tab waiting for the click that closes it
//!   working_label    "working"           added to it when one of its agents is busy
//!   closing_label    "closing…"          the tab while its Claudes leave
//!   role             "close"             internal: this instance is the ✕ of a shown child

use std::collections::BTreeMap;

use agents_core::{
    fit_tab_names, fold_state, kdl_plugin, new_tab_layout, tab_name_from_title, text_width,
    truncate, State,
};
use zellij_tile::prelude::*;

// Catppuccin Mocha, the theme of this configuration.
type Rgb = (u8, u8, u8);
const CRUST: Rgb = (17, 17, 27);
const MANTLE: Rgb = (24, 24, 37);
const SURFACE0: Rgb = (49, 50, 68);
const SURFACE1: Rgb = (69, 71, 90);
const OVERLAY1: Rgb = (127, 132, 156);
const GREEN: Rgb = (166, 227, 161);
/// The band behind the tabs, darker than the terminal so the bar's edges show.
const BAND: Rgb = MANTLE;
const SUBTEXT: Rgb = (186, 194, 222);
const TEXT: Rgb = (205, 214, 244);
const BLUE: Rgb = (137, 180, 250);
const MAUVE: Rgb = (203, 166, 247);
const PEACH: Rgb = (250, 179, 135);
const RED: Rgb = (243, 139, 168);

/// Spaces on each side of a tab name, and blank columns between two tabs.
const TAB_PAD: usize = 2;
const TAB_GAP: usize = 1;
/// Columns of the + button that opens a new tab.
const PLUS_COLS: usize = 2 * TAB_PAD + 1;
/// Longest name a child task shows in its menu.
const CHILD_NAME_COLS: usize = 40;
/// Columns of the ✕ on a shown child.
const CLOSE_COLS: usize = 5;
/// How long a right-clicked tab stays red, waiting for the click that closes it.
const CLOSE_CONFIRM_SECS: f64 = 3.0;
/// How long to wait for the Claudes of a closing tab to leave before closing it anyway (Zellij
/// then hangs them up, which also runs their SessionEnd hooks, with less time to finish).
const CLOSE_WAIT_SECS: &str = "30";
/// Ends the Claudes under some panes the way /exit does and waits for them. Built in, so the
/// bar needs nothing installed and always runs the version it was built with.
const CLOSE_SCRIPT: &str = include_str!("../../../layouts/close-tab.sh");
/// The key of the context a close script's result comes back with: the tab's id.
const CLOSE_CONTEXT: &str = "close_tab";

fn fg((r, g, b): Rgb) -> String {
    format!("\u{1b}[38;2;{r};{g};{b}m")
}

fn bg((r, g, b): Rgb) -> String {
    format!("\u{1b}[48;2;{r};{g};{b}m")
}

const BOLD: &str = "\u{1b}[1m";
const RESET: &str = "\u{1b}[0m";
/// The terminal's own background, whatever it is (a colour, an image, transparency).
const DEFAULT_BG: &str = "\u{1b}[49m";

/// A line of coloured segments that knows how wide it is on screen.
#[derive(Default, Clone)]
struct Line {
    text: String,
    width: usize,
}

impl Line {
    /// Adds a segment; with no background of its own it sits on the band.
    fn push(&mut self, text: &str, fg_colour: Option<Rgb>, bg_colour: Option<Rgb>, bold: bool) {
        self.text.push_str(&bg(bg_colour.unwrap_or(BAND)));
        if let Some(c) = fg_colour {
            self.text.push_str(&fg(c));
        }
        if bold {
            self.text.push_str(BOLD);
        }
        self.text.push_str(text);
        self.text.push_str(RESET);
        self.width += text_width(text);
    }

    fn space(&mut self, n: usize) {
        self.text
            .push_str(&format!("{}{}{RESET}", bg(BAND), " ".repeat(n)));
        self.width += n;
    }

    fn append(&mut self, other: Line) {
        self.text.push_str(&other.text);
        self.width += other.width;
    }

    /// The row above or below this line: half a row of band, so the band is two rows tall with
    /// the tabs one row tall in its middle and the terminal's own background around it: the
    /// lower half block `▄` above, the upper half block `▀` below. Tabs cannot grow into
    /// these rows: a cell has two colours, and there would be three (terminal, band, tab).
    fn edge(&self, below: bool) -> String {
        let half = if below { '▀' } else { '▄' };
        let mut row = String::new();
        row.push_str(DEFAULT_BG);
        row.push_str(&fg(BAND));
        row.push_str(&half.to_string().repeat(self.width));
        row.push_str(RESET);
        row
    }
}

/// A child task: an agent in a floating pane of a tab.
struct Child {
    pane: u32,
    name: String,
    state: State,
}

fn state_colour(state: State) -> Rgb {
    match state {
        State::NeedsYou => PEACH,
        State::Failed => RED,
        State::Working => OVERLAY1,
        State::Done | State::Idle => GREEN,
    }
}

/// The `▾N` block after a tab with children.
fn fold_label(count: usize) -> String {
    format!(" ▾{count} ")
}

fn menu_label(child: &Child) -> String {
    format!(
        "{} {}",
        child.state.icon(),
        truncate(&child.name, CHILD_NAME_COLS)
    )
}

/// Whether a pane is a child task: an agent (its program reports a state) floating in a tab.
fn is_child(pane: &PaneInfo) -> bool {
    !pane.is_plugin
        && !pane.exited
        && pane.is_floating
        && pane.program_status.iter().any(|r| r.is_root())
}

/// The child a ✕ belongs to, among a tab's panes: the focused one, else the newest.
fn shown_child(panes: &[PaneInfo]) -> Option<&PaneInfo> {
    let mut children = panes.iter().filter(|p| is_child(p));
    let newest = children.clone().max_by_key(|p| p.id);
    children.find(|p| p.is_focused).or(newest)
}

/// Where a child's ✕ goes: on its frame's top line, at the right end (over Zellij's PIN mark),
/// pinned above it and borderless.
fn close_coordinates(child: &PaneInfo) -> Option<(usize, usize, FloatingPaneCoordinates)> {
    let x = (child.pane_x + child.pane_columns).checked_sub(CLOSE_COLS + 1)?;
    let y = child.pane_y;
    let coordinates = FloatingPaneCoordinates::new(
        Some(x.to_string()),
        Some(y.to_string()),
        Some(CLOSE_COLS.to_string()),
        Some("1".to_owned()),
        Some(true),
        Some(true),
    )?;
    Some((x, y, coordinates))
}

/// A tab asked to close with a right-click: red until a click on it confirms, for
/// CLOSE_CONFIRM_SECS.
#[derive(Clone, Copy)]
struct Closing {
    tab_id: usize,
    /// Confirmed: its Claudes are being ended, and it closes when they are gone.
    confirmed: bool,
}

/// The marker a tab gets, if its agent needs something from you.
fn tab_marker(tab: &TabInfo) -> Option<(&'static str, Rgb)> {
    if tab.attention.muted {
        return None;
    }
    match tab.attention.status {
        AttentionStatus::NeedsYou => Some(("●", PEACH)),
        AttentionStatus::Failed => Some(("✗", RED)),
        _ => None,
    }
}

#[derive(Default)]
struct TopBar {
    host_label: String,
    needs_you_label: String,
    failed_label: String,
    close_label: String,
    working_label: String,
    closing_label: String,
    session: String,
    mode: Option<InputMode>,
    tabs: Vec<TabInfo>,
    global: GlobalAttention,
    /// Columns each tab took when last drawn, `(start, end, position)`, for clicks.
    spans: Vec<(usize, usize, usize)>,
    /// Columns of the + button when last drawn.
    plus: Option<(usize, usize)>,
    /// This bar's own configuration and location, to put the same bar in a new tab.
    configuration: Vec<(String, String)>,
    url: Option<String>,
    /// Rows this bar has: the band and the margin under it, copied into new tabs.
    rows: usize,
    /// Rows of those that are the band; clicks below it, on the margin, do nothing.
    band_rows: usize,
    /// The session's panes, by tab position, as last reported.
    panes: PaneManifest,
    /// Tab names already asked for, by tab position.
    asked: BTreeMap<usize, String>,
    /// Columns of each `▾N` block when last drawn, `(start, end, tab position)`.
    folds: Vec<(usize, usize, usize)>,
    /// The children menu waiting for an answer: the prompt's id and the tab's position.
    menu: Option<(u64, usize)>,
    /// Position of the tab this instance sits in.
    own_tab: Option<usize>,
    /// A ✕ was asked for in this tab and has not shown up in the panes yet.
    close_asked: bool,
    /// This instance is the ✕ of a shown child (configuration role "close"), not a bar.
    is_close: bool,
    /// Where this ✕ was last moved to.
    close_at: Option<(usize, usize)>,
    /// The tab asked to close with a right-click, if any.
    closing: Option<Closing>,
    /// Confirmation timers set and not fired yet: the last one to fire, with the close still
    /// unconfirmed, leaves the tab as it was.
    timers: usize,
}

register_plugin!(TopBar);

impl ZellijPlugin for TopBar {
    fn load(&mut self, configuration: BTreeMap<String, String>) {
        let get = |key: &str, default: &str| {
            configuration
                .get(key)
                .cloned()
                .unwrap_or_else(|| default.to_owned())
        };
        self.configuration = [
            "host_label",
            "needs_you_label",
            "failed_label",
            "close_label",
            "working_label",
            "closing_label",
        ]
        .iter()
        .filter_map(|key| Some((key.to_string(), configuration.get(*key)?.clone())))
        .collect();
        self.host_label = get("host_label", "");
        self.needs_you_label = get("needs_you_label", "need you");
        self.failed_label = get("failed_label", "failed");
        self.close_label = get("close_label", "✕ close");
        self.working_label = get("working_label", "working");
        self.closing_label = get("closing_label", "closing…");
        self.is_close = get("role", "") == "close";
        request_permission(&[
            PermissionType::ReadApplicationState,
            PermissionType::ChangeApplicationState,
            PermissionType::OpenTerminalsOrPlugins,
            PermissionType::RunCommands,
        ]);
        if self.is_close {
            subscribe(&[
                EventType::PermissionRequestResult,
                EventType::PaneUpdate,
                EventType::TabUpdate,
                EventType::Mouse,
            ]);
            return;
        }
        subscribe(&[
            EventType::PermissionRequestResult,
            EventType::ModeUpdate,
            EventType::TabUpdate,
            EventType::GlobalAttentionUpdate,
            EventType::PaneUpdate,
            EventType::Mouse,
            EventType::PromptResult,
            EventType::Timer,
            EventType::RunCommandResult,
        ]);
    }

    fn update(&mut self, event: Event) -> bool {
        if self.is_close {
            return self.close_update(event);
        }
        match event {
            Event::PermissionRequestResult(PermissionStatus::Granted) => {
                set_selectable(false);
                true
            }
            Event::ModeUpdate(mode) => {
                self.session = mode.session_name.unwrap_or_default();
                self.mode = Some(mode.mode);
                true
            }
            Event::TabUpdate(tabs) => {
                self.tabs = tabs;
                if let Some(closing) = self.closing {
                    if !self.tabs.iter().any(|t| t.tab_id == closing.tab_id) {
                        self.closing = None;
                    }
                }
                self.name_tabs();
                self.ensure_close();
                true
            }
            Event::PaneUpdate(panes) => {
                let me = get_plugin_ids().plugin_id;
                if self.url.is_none() {
                    self.url = panes
                        .panes
                        .values()
                        .flatten()
                        .find(|p| p.is_plugin && p.id == me)
                        .and_then(|p| p.plugin_url.clone());
                }
                self.own_tab = panes.panes.iter().find_map(|(position, panes)| {
                    panes
                        .iter()
                        .any(|p| p.is_plugin && p.id == me)
                        .then_some(*position)
                });
                self.panes = panes;
                self.name_tabs();
                self.ensure_close();
                // Children come and go, and change state, only through pane updates.
                true
            }
            Event::GlobalAttentionUpdate(global) => {
                let changed = global != self.global;
                self.global = global;
                changed
            }
            Event::Mouse(Mouse::LeftClick(row, column))
                if usize::try_from(row).is_ok_and(|r| r < self.band_rows) =>
            {
                self.click(column)
            }
            Event::Mouse(Mouse::RightClick(row, column))
                if usize::try_from(row).is_ok_and(|r| r < self.band_rows) =>
            {
                self.right_click(column)
            }
            Event::Timer(_) => {
                self.timers = self.timers.saturating_sub(1);
                if self.timers == 0 && self.closing.is_some_and(|c| !c.confirmed) {
                    self.closing = None;
                    return true;
                }
                false
            }
            Event::RunCommandResult(_, _, _, context) => {
                let Some(tab_id) = context
                    .get(CLOSE_CONTEXT)
                    .and_then(|id| id.parse::<usize>().ok())
                else {
                    return false;
                };
                // Whatever the script says: a Claude still there after the wait is hung up by
                // Zellij, which runs its SessionEnd hooks too.
                close_tab_with_id(tab_id as u64);
                if self.closing.is_some_and(|c| c.tab_id == tab_id) {
                    self.closing = None;
                }
                true
            }
            Event::PromptResult(id, result) => {
                if let Some((_, position)) = self.menu.filter(|(m, _)| *m == id) {
                    self.menu = None;
                    if let PromptResult::Answered(PromptValue::Choice(value)) = result {
                        if let Ok(pane) = value.parse() {
                            self.show_child(position, pane);
                        }
                    }
                }
                false
            }
            _ => false,
        }
    }

    fn render(&mut self, rows: usize, cols: usize) {
        if self.is_close {
            let label = format!("{:^cols$}", "✕");
            print!("{}{}{BOLD}{label}{RESET}", bg(RED), fg(CRUST));
            return;
        }
        self.rows = rows.max(1);
        // Tabs on the left, starting right after the sidebar's edge line; on the right, what
        // needs you, the mode (only when not locked), the session and the machine's badge.
        let mut left = Line::default();
        left.space(1);

        let mut place = Line::default();
        if let Some(mode) = self.mode.filter(|m| *m != InputMode::Locked) {
            let name = format!(" {} ", format!("{mode:?}").to_uppercase());
            place.push(&name, Some(CRUST), Some(PEACH), true);
            place.space(1);
        }
        if !self.session.is_empty() {
            place.push(&format!(" {} ", self.session), Some(TEXT), None, true);
            place.space(1);
        }
        if !self.host_label.is_empty() {
            place.push(
                &format!(" {} ", self.host_label),
                Some(CRUST),
                Some(MAUVE),
                true,
            );
        }
        place.space(1);

        let mut right = self.counts();
        right.append(place.clone());

        let tabs: Vec<&TabInfo> = self.tabs.iter().collect();
        // A tab asked to close shows what a click on it does instead of its name.
        let labels: Vec<String> = tabs.iter().map(|t| self.tab_label(t)).collect();
        let names: Vec<&str> = labels.iter().map(String::as_str).collect();
        let closing: Vec<bool> = tabs.iter().map(|t| self.is_closing(t)).collect();
        let markers: Vec<Option<(&str, Rgb)>> = tabs
            .iter()
            .zip(&closing)
            .map(|(t, closing)| tab_marker(t).filter(|_| !closing))
            .collect();
        let children: Vec<Vec<Child>> = tabs.iter().map(|t| self.children(t.position)).collect();
        let extra: Vec<usize> = tabs
            .iter()
            .zip(&children)
            .zip(&markers)
            .map(|((_, kids), marker)| {
                let fold = if kids.is_empty() {
                    0
                } else {
                    text_width(&fold_label(kids.len()))
                };
                2 * TAB_PAD + TAB_GAP + if marker.is_some() { 2 } else { 0 } + fold
            })
            .collect();
        let mut room = cols.saturating_sub(left.width + right.width + PLUS_COLS);
        if extra.iter().sum::<usize>() + tabs.len() * 4 > room {
            // Not even short names fit next to the counts: the tabs matter more.
            right = place;
            room = cols.saturating_sub(left.width + right.width + PLUS_COLS);
        }
        let names = fit_tab_names(&names, &extra, room);

        let mut line = left;
        self.spans.clear();
        self.folds.clear();
        let entries = tabs
            .iter()
            .zip(&names)
            .zip(&extra)
            .zip(&children)
            .zip(closing.iter().zip(&markers));
        for ((((tab, name), extra), kids), (&closing, marker)) in entries {
            if line.width + text_width(name) + extra + PLUS_COLS + right.width > cols {
                break;
            }
            let start = line.width;
            let (fg_colour, bg_colour) = if closing {
                (CRUST, RED)
            } else if tab.active {
                (CRUST, BLUE)
            } else {
                (SUBTEXT, SURFACE0)
            };
            line.push(&" ".repeat(TAB_PAD), None, Some(bg_colour), false);
            if let Some((marker, colour)) = *marker {
                let colour = if tab.active { CRUST } else { colour };
                line.push(&format!("{marker} "), Some(colour), Some(bg_colour), true);
            }
            line.push(
                name,
                Some(fg_colour),
                Some(bg_colour),
                tab.active || closing,
            );
            line.push(&" ".repeat(TAB_PAD), None, Some(bg_colour), false);
            self.spans.push((start, line.width, tab.position));
            if let Some(fold) = fold_state(&kids.iter().map(|k| k.state).collect::<Vec<_>>()) {
                let start = line.width;
                let label = fold_label(kids.len());
                line.push(&label, Some(state_colour(fold)), Some(SURFACE1), true);
                self.folds.push((start, line.width, tab.position));
            }
            line.space(TAB_GAP);
        }

        // The + button: a new tab, with the sidebar and this bar, like every other.
        let start = line.width;
        line.push(
            &format!("{0}+{0}", " ".repeat(TAB_PAD)),
            Some(SUBTEXT),
            Some(SURFACE0),
            true,
        );
        self.plus = Some((start, line.width));

        line.space(cols.saturating_sub(line.width + right.width));
        line.append(right);
        // With three rows or more the band grows half a row above and below the names;
        // the rest of the last row and any rows under it stay blank, a margin above the terminal.
        let band = if rows >= 3 {
            vec![line.edge(false), line.text.clone(), line.edge(true)]
        } else {
            vec![line.text.clone()]
        };
        self.band_rows = band.len();
        let blank = std::iter::repeat_n(String::new(), rows.saturating_sub(band.len()));
        let screen: Vec<String> = band.into_iter().chain(blank).collect();
        print!("{}", screen.join("\n"));
    }
}

impl TopBar {
    /// The child tasks of a tab: agents (panes whose program reports a state) floating in it,
    /// oldest first.
    fn children(&self, position: usize) -> Vec<Child> {
        let Some(panes) = self.panes.panes.get(&position) else {
            return vec![];
        };
        let mut kids: Vec<Child> = panes
            .iter()
            .filter(|p| is_child(p))
            .filter_map(|p| {
                let record = p.program_status.iter().find(|r| r.is_root())?;
                let state = State::from_program_state(record.state.as_ref()?.as_str())?;
                let name =
                    tab_name_from_title(&p.title).unwrap_or_else(|| p.title.trim().to_owned());
                Some(Child {
                    pane: p.id,
                    name,
                    state,
                })
            })
            .collect();
        kids.sort_by_key(|k| k.pane);
        kids
    }

    /// A click on the band: on a tab asked to close, closes it (anywhere else it leaves that
    /// tab as it was); a `▾N` opens the menu of its children, a tab is gone to (the current one,
    /// with floating panes on screen, hides them: back to the parent), the + opens a new tab.
    fn click(&mut self, column: usize) -> bool {
        let within = |s: usize, e: usize| (s..e).contains(&column);
        // A tab waiting to close: a click on it closes it, a click anywhere else leaves it.
        let mut redraw = false;
        if let Some(closing) = self.closing.filter(|c| !c.confirmed) {
            if self
                .tab_at(column)
                .is_some_and(|t| t.tab_id == closing.tab_id)
            {
                self.confirm_close();
                return true;
            }
            self.closing = None;
            redraw = true;
        }
        if let Some(&(_, _, position)) = self.folds.iter().find(|f| within(f.0, f.1)) {
            self.open_menu(position);
            return redraw;
        }
        if let Some(&(_, _, position)) = self.spans.iter().find(|t| within(t.0, t.1)) {
            match self.tabs.iter().find(|t| t.position == position) {
                Some(tab) if tab.active && tab.are_floating_panes_visible => {
                    let _ = hide_floating_panes(Some(tab.tab_id));
                }
                _ => switch_tab_to(position as u32 + 1),
            }
        } else if self.plus.is_some_and(|(s, e)| within(s, e)) {
            self.open_new_tab();
        }
        redraw
    }

    /// The tab drawn at a column of the band, if any.
    fn tab_at(&self, column: usize) -> Option<&TabInfo> {
        let &(_, _, position) = self.spans.iter().find(|t| (t.0..t.1).contains(&column))?;
        self.tabs.iter().find(|t| t.position == position)
    }

    fn is_closing(&self, tab: &TabInfo) -> bool {
        self.closing.is_some_and(|c| c.tab_id == tab.tab_id)
    }

    /// What a tab shows: its name, or, asked to close, what a click on it does.
    fn tab_label(&self, tab: &TabInfo) -> String {
        match self.closing.filter(|c| c.tab_id == tab.tab_id) {
            None => tab.name.clone(),
            Some(c) if c.confirmed => self.closing_label.clone(),
            Some(_) if self.tab_working(tab.position) => {
                format!("{} · {}", self.close_label, self.working_label)
            }
            Some(_) => self.close_label.clone(),
        }
    }

    /// Whether an agent in a tab, tiled or floating, is in the middle of something.
    fn tab_working(&self, position: usize) -> bool {
        self.panes
            .panes
            .get(&position)
            .into_iter()
            .flatten()
            .filter(|p| !p.is_plugin && !p.exited)
            .filter_map(|p| {
                let record = p.program_status.iter().find(|r| r.is_root())?;
                State::from_program_state(record.state.as_ref()?.as_str())
            })
            .any(|state| state == State::Working)
    }

    /// A right-click on a tab asks to close it: it turns red, and a click on it within
    /// CLOSE_CONFIRM_SECS closes it. A right-click anywhere else leaves it. Nothing changes while
    /// a tab is already closing.
    fn right_click(&mut self, column: usize) -> bool {
        if self.closing.is_some_and(|c| c.confirmed) {
            return false;
        }
        let Some(tab_id) = self.tab_at(column).map(|t| t.tab_id) else {
            return self.closing.take().is_some();
        };
        self.closing = Some(Closing {
            tab_id,
            confirmed: false,
        });
        self.timers += 1;
        set_timeout(CLOSE_CONFIRM_SECS);
        true
    }

    /// Closes the tab asked to close, keeping what its Claudes were doing: each one is ended
    /// as /exit ends it (close-tab.sh, run with the processes of the tab's panes), and the tab
    /// is closed when the script answers (a RunCommandResult with CLOSE_CONTEXT).
    fn confirm_close(&mut self) {
        let Some(closing) = self.closing.as_mut() else {
            return;
        };
        closing.confirmed = true;
        let tab_id = closing.tab_id;
        let position = self
            .tabs
            .iter()
            .find(|t| t.tab_id == tab_id)
            .map(|t| t.position);
        let pids: Vec<String> = position
            .and_then(|position| self.panes.panes.get(&position))
            .into_iter()
            .flatten()
            .filter(|p| !p.is_plugin && !p.exited)
            .filter_map(|p| get_pane_pid(PaneId::Terminal(p.id)).ok())
            .map(|pid| pid.to_string())
            .collect();
        if pids.is_empty() {
            self.closing = None;
            close_tab_with_id(tab_id as u64);
            return;
        }
        let mut command = vec![
            "bash",
            "-c",
            CLOSE_SCRIPT,
            "close-tab.sh",
            "-w",
            CLOSE_WAIT_SECS,
        ];
        command.extend(pids.iter().map(String::as_str));
        run_command(
            &command,
            BTreeMap::from([(CLOSE_CONTEXT.to_owned(), tab_id.to_string())]),
        );
    }

    /// The children of a tab as a menu under the pointer (Zellij's prompt popup). The answer
    /// comes back as a PromptResult event.
    fn open_menu(&mut self, position: usize) {
        let items: Vec<ChoiceItem> = self
            .children(position)
            .iter()
            .map(|k| ChoiceItem::labeled(k.pane.to_string(), menu_label(k)))
            .collect();
        if items.is_empty() {
            return;
        }
        let request = PromptRequest::menu(items)
            .placement(PromptPlacement::Mouse)
            .outside_click(OutsideClick::Close);
        self.menu = Some((prompt(request), position));
    }

    /// Shows a child task floating over its tab, going to that tab first.
    fn show_child(&mut self, position: usize, pane: u32) {
        if let Some(tab) = self.tabs.iter().find(|t| t.position == position) {
            if !tab.active {
                switch_tab_to(position as u32 + 1);
            }
            let _ = show_floating_panes(Some(tab.tab_id));
        }
        focus_terminal_pane(pane, true, false);
    }

    /// Gives a shown child its ✕: when this bar's tab is the current one, with its floating
    /// panes on screen and a child among them, and the tab has no ✕ yet, one is opened (an
    /// instance of this plugin with role "close", which then follows the child by itself).
    fn ensure_close(&mut self) {
        let (Some(position), Some(url)) = (self.own_tab, self.url.clone()) else {
            return;
        };
        let Some(tab) = self.tabs.iter().find(|t| t.position == position) else {
            return;
        };
        let Some(panes) = self.panes.panes.get(&position) else {
            return;
        };
        // Bars are tiled: a floating pane of this plugin is a ✕. With the floating panes hidden
        // it goes (it is pinned, and Zellij keeps pinned panes on screen): the ✕ closes itself
        // too, but this bar sees every tab change, the ✕ may not.
        let buttons: Vec<u32> = panes
            .iter()
            .filter(|p| {
                p.is_plugin && p.is_floating && p.plugin_url.as_deref() == Some(url.as_str())
            })
            .map(|p| p.id)
            .collect();
        if !buttons.is_empty() {
            if !tab.are_floating_panes_visible {
                buttons.into_iter().for_each(close_plugin_pane);
            }
            self.close_asked = false;
            return;
        }
        if !tab.active || !tab.are_floating_panes_visible {
            self.close_asked = false;
            return;
        }
        if self.close_asked {
            return;
        }
        let Some(child) = shown_child(panes) else {
            return;
        };
        let Some((_, _, coordinates)) = close_coordinates(child) else {
            return;
        };
        let child = child.id;
        let configuration = BTreeMap::from([("role".to_owned(), "close".to_owned())]);
        self.close_asked = true;
        open_plugin_pane_floating(&url, configuration, Some(coordinates), BTreeMap::new());
        focus_terminal_pane(child, true, false);
    }

    /// The ✕ of a shown child: follows the child's top-right corner, hides the floating panes
    /// when clicked, and closes itself as soon as its tab's floating panes are hidden (by it, a
    /// click outside, Alt x, the tab) or the tab has no child left. It is pinned, and Zellij
    /// keeps pinned panes on screen with the floating panes hidden: it cannot stay behind. The
    /// bar opens a new one the next time a child is shown.
    fn close_update(&mut self, event: Event) -> bool {
        match event {
            Event::PermissionRequestResult(PermissionStatus::Granted) => {
                set_selectable(false);
                false
            }
            Event::PaneUpdate(manifest) => {
                let me = get_plugin_ids().plugin_id;
                let Some((position, panes)) = manifest
                    .panes
                    .iter()
                    .find(|(_, panes)| panes.iter().any(|p| p.is_plugin && p.id == me))
                else {
                    return false;
                };
                self.own_tab = Some(*position);
                let Some(child) = shown_child(panes) else {
                    close_self();
                    return false;
                };
                if let Some((x, y, coordinates)) = close_coordinates(child) {
                    if self.close_at != Some((x, y)) {
                        self.close_at = Some((x, y));
                        change_floating_panes_coordinates(vec![(PaneId::Plugin(me), coordinates)]);
                    }
                }
                false
            }
            Event::TabUpdate(tabs) => {
                let hidden = self.own_tab.is_some_and(|position| {
                    tabs.iter()
                        .any(|t| t.position == position && !t.are_floating_panes_visible)
                });
                if hidden {
                    close_self();
                }
                false
            }
            Event::Mouse(Mouse::LeftClick(..)) => {
                let _ = hide_floating_panes(None);
                close_self();
                false
            }
            _ => false,
        }
    }

    /// Names every tab that runs an agent after it: `core: claude-usage` gives `claude-usage`.
    /// Only panes whose program reports its state (an agent) count, so a shell's title never
    /// renames a tab, and only tiled ones: an agent floating in the tab is a child task, never
    /// the tab itself. Every tab's bar does this, and Zellij starts a bar only when its tab is
    /// first shown, so any running bar names all tabs. A rename is asked only when the name
    /// differs and was not asked already: the bars agree and never ask in a loop.
    fn name_tabs(&mut self) {
        let mut renames = vec![];
        for tab in &self.tabs {
            let Some(panes) = self.panes.panes.get(&tab.position) else {
                continue;
            };
            let Some(name) = panes
                .iter()
                .filter(|p| !p.is_plugin && !p.exited && !p.is_floating)
                .filter(|p| p.program_status.iter().any(|r| r.is_root()))
                .find_map(|p| tab_name_from_title(&p.title))
            else {
                continue;
            };
            if tab.name != name && self.asked.get(&tab.position) != Some(&name) {
                renames.push((tab.position, name));
            }
        }
        for (position, name) in renames {
            // Zellij counts tab positions from 1 here.
            rename_tab(position as u32 + 1, &name);
            self.asked.insert(position, name);
        }
    }

    /// A new tab with the same frame as the current one (sidebar, this bar, an empty terminal),
    /// in the current tab's folder. Falls back to Zellij's plain new tab.
    fn open_new_tab(&self) {
        let current = self.tabs.iter().find(|t| t.active).map(|t| t.position);
        let dumped = current.and_then(|position| dump_session_layout_for_tab(position).ok());
        let (Some((tab_layout, _)), Some(url)) = (dumped, self.url.as_deref()) else {
            new_tab(None::<&str>, None::<&str>);
            return;
        };
        let configuration: Vec<(&str, &str)> = self
            .configuration
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        new_tabs_with_layout(&new_tab_layout(
            &tab_layout,
            &kdl_plugin(url, &configuration),
            self.rows,
        ));
    }

    /// "● 1 need you  ✗ 1 failed", counting agents in every session; empty when none.
    fn counts(&self) -> Line {
        let (mut needs_you, mut failed) = (0, 0);
        for item in &self.global.items {
            if item.item.attention.source != Some(AttentionSource::ProgramStatus) {
                continue;
            }
            match item.item.attention.status {
                AttentionStatus::NeedsYou => needs_you += 1,
                AttentionStatus::Failed => failed += 1,
                _ => {}
            }
        }
        let mut line = Line::default();
        for (count, icon, label, colour) in [
            (needs_you, "●", &self.needs_you_label, PEACH),
            (failed, "✗", &self.failed_label, RED),
        ] {
            if count > 0 {
                line.push(&format!("{icon} {count} {label}"), Some(colour), None, true);
                line.space(2);
            }
        }
        line
    }
}
