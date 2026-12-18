//! agents-sidebar: a Zellij plugin that lists your sessions and every coding agent, with what
//! each needs from you, like herdr's sidebar.
//!
//! - spaces: one row per Zellij session (a workspace), the current one highlighted, with the
//!   most urgent state of its agents; click one to switch to it. By the title, a pill with how
//!   many agents wait for the user, across every session.
//! - under each space, its agents as a tree, one row per agent: a state icon (a spinner while it works), the tab, and how
//!   long ago it last changed, right-aligned. A tab's child tasks (agents floating over it, as
//!   `zj-task --child` opens them) hang one level further in, under the tab's own agent, each
//!   by its own name (in other sessions, where Zellij does not say what floats, the children
//!   are the ones zj-task recorded in ~/.cache/zellij-config/children/). Click a row, or focus
//!   the sidebar and press Enter, to jump to that agent, in whatever session it runs; click a
//!   space to switch.
//! - at the bottom, Claude's usage limits: the five-hour window and the week, each as ten
//!   blocks of 10% (green, then amber, then red), the share used and when it resets: how long
//!   until then for the five hours (`2h 05m`), the local hour and day for the week. Read every
//!   20 seconds from a file a Claude Code statusline script writes (Claude Code gives the
//!   limits to statusline scripts on subscription plans). Under them, the paid usage credits
//!   ("extra usage") spent this month against their limit (`€13,72/€20`), from a file a
//!   fetcher writes from Claude's usage endpoint, left out while that file is missing or more
//!   than six hours old. Hovering or clicking those rows opens a popup (a floating pane of this
//!   plugin, role "usage-popup") with where this week's usage went, one row each (every Claude
//!   model, then subagents and headless runs): share and tokens read and written (IN and OUT),
//!   from `claude-usage --summary`, refreshed at most every five minutes, left out once an hour
//!   old. The popup closes two seconds after the mouse last touched it or the rows. The section
//!   is left out with none.
//! - under it, the machine: cpu (the one-minute load against the CPUs), ram (MemAvailable
//!   counts as free), swap and the root disk, as the same ten blocks, with the figures; and,
//!   by the title, "slow N%" while every task keeps waiting on memory or the disk (PSI
//!   `full avg10` of memory and IO, amber from 5%, red from 20%). Read every 10 seconds from
//!   /proc and df, only by the sidebar in view: one per session, not one per tab.
//!
//! Where the rows come from (Zellij 0.46):
//! - the current session: every pane whose program reports its state through OSC 7501
//!   (Claude Code does, with no setup), idle agents included;
//! - other sessions: the panes Zellij's attention inbox tracks there (needs you, failed,
//!   working, done). Zellij does not share idle state across sessions.
//!
//! Configuration (in the layout, all optional):
//!   now_label  "now"               text for "changed less than a minute ago"
//!   host_label "my-server"         badge on the first row, level with the tabs, naming the
//!                                  machine; the first row stays blank when unset
//!   usage_file  "/path/limits.json" the usage file (default ~/.claude/cache/rate-limits.json)
//!   usage_title "claude"            title of the usage section
//!   extra_file  "/path/extra.json"  the credits file (default ~/.claude/cache/extra-usage.json)
//!   day_names   "Sun Mon … Sat"     weekday names for a reset more than a day away
//!   system_title "system"           title of the machine's section
//!   slow_label   "slow"             word by that title while the machine stalls

use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use agents_core::{
    age, age_columns, clean_title, filled_blocks, group_by_session, layout_child, parse_breakdown,
    parse_child_records, parse_extra_usage, parse_openrouter, parse_system, parse_usage,
    parse_utc_offset, reset_label, sort, status_note, system_meters, tab_name_from_title,
    text_width, time_left, tokens_label, truncate, Agent, Breakdown, ChildRecord, ExtraUsage,
    OpenRouterCredits, State, System, Usage, SPINNER, SYSTEM_SCRIPT,
};
use zellij_tile::prelude::*;

/// Seconds between redraws while an agent works (spinner), and while none does in a sidebar out
/// of view (ages); the sidebar in view redraws every SYSTEM_SECS.
const SPIN_SECS: f64 = 0.15;
const IDLE_SECS: f64 = 20.0;

// Catppuccin Mocha, the theme of this configuration.
const DIM: (u8, u8, u8) = (108, 112, 134);
const SESSION: (u8, u8, u8) = (127, 200, 248);
const TAB: (u8, u8, u8) = (255, 255, 255);
const AGE: (u8, u8, u8) = (255, 209, 102);
const SELECTED_BG: (u8, u8, u8) = (49, 50, 68);
/// The machine's badge: Catppuccin mauve, dark text.
const BADGE_BG: (u8, u8, u8) = (203, 166, 247);
const BADGE_FG: (u8, u8, u8) = (17, 17, 27);
/// Usage blocks by position, like the statusline's context bar: 1–5 green, 6–8 amber, 9–10
/// red; unused blocks grey.
const GREEN: (u8, u8, u8) = (166, 227, 161);
const AMBER: (u8, u8, u8) = (249, 226, 175);
const RED: (u8, u8, u8) = (243, 139, 168);
const UNUSED: (u8, u8, u8) = (69, 71, 90);
const RESET_TIME: (u8, u8, u8) = (186, 194, 222);
/// Seconds between reads of the usage file.
const USAGE_SECS: u64 = 20;
/// Age after which the usage breakdown is too old to show: nothing has refreshed it.
const BREAKDOWN_STALE_SECS: i64 = 3600;
/// Age after which the credits file is too old to show: its fetcher has stopped.
const EXTRA_STALE_SECS: i64 = 6 * 3600;
/// Seconds between reads of the machine's load, and the idle redraw of the sidebar in view.
const SYSTEM_SECS: u64 = 10;
/// The stall (PSI `full avg10`, percent) from which "slow" shows, in amber, then red.
const STALL_WARN: f64 = 5.0;
const STALL_ALARM: f64 = 20.0;
/// Width of a bar's label (`5h`, `disk`), so every bar starts in the same column.
const LABEL_COLS: usize = 4;
/// How early a timer may fire and still find a read due.
const READ_SLACK_MS: u64 = 500;
/// The usage popup: its width, how long it stays once the mouse is gone, how often it checks,
/// and the least time between two openings (the new pane is not in the panes right away).
const POPUP_COLS: usize = 35;
const POPUP_LINGER_MS: u64 = 2000;
const POPUP_TICK_SECS: f64 = 0.25;
const POPUP_OPEN_GAP_MS: u64 = 1000;

/// Rows of the popup's table: the header, up to four models, subagents and headless runs.
fn popup_height(breakdown: &Breakdown) -> usize {
    1 + breakdown.models.len().min(4) + 2
}
/// The line between the sidebar and the terminals, like herdr's.
const EDGE: &str = "│";
const EDGE_COLOUR: (u8, u8, u8) = (69, 71, 90);

/// A section's title, dim, with an optional warning right-aligned on the same line.
fn section_title(
    title: &str,
    warning: Option<(String, (u8, u8, u8))>,
    width: usize,
) -> (String, usize) {
    let used = 1 + text_width(title);
    let Some((warning, colour)) = warning else {
        return (format!(" {}{title}{RESET}", fg(DIM)), used);
    };
    let pad = width.saturating_sub(used + text_width(&warning) + 1).max(1);
    (
        format!(
            " {}{title}{RESET}{}{}{BOLD}{warning}{RESET}",
            fg(DIM),
            " ".repeat(pad),
            fg(colour)
        ),
        (used + pad + text_width(&warning)).min(width),
    )
}

/// One bar: the label, ten blocks of 10% (green, then amber, then red; unused grey), the
/// share and the figures after it.
/// Colours a figure so its unit does not read as part of the number: the digits and the marks
/// inside a number (`.` `,` `:`) in `number`, everything else (the percent, dollar and euro signs,
/// M, k, G, h, m, the slash, day names) in the dim colour. A space takes the colour of the run
/// it sits in.
fn figure(text: &str, number: (u8, u8, u8)) -> String {
    let mut out = fg(number);
    let mut in_number = true;
    for c in text.chars() {
        let is_number = match c {
            '0'..='9' | '.' | ',' | ':' => Some(true),
            ' ' => None,
            _ => Some(false),
        };
        if let Some(is_number) = is_number {
            if is_number != in_number {
                out.push_str(&fg(if is_number { number } else { DIM }));
                in_number = is_number;
            }
        }
        out.push(c);
    }
    out
}

fn bar_line(label: &str, used: f64, share: &str, detail: &str, width: usize) -> (String, usize) {
    let filled = filled_blocks(used);
    let blocks: String = (1..=10)
        .map(|i| {
            let colour = match i {
                _ if i > filled => UNUSED,
                1..=5 => GREEN,
                6..=8 => AMBER,
                _ => RED,
            };
            format!("{}▮", fg(colour))
        })
        .collect();
    let share_colour = match used {
        u if u >= 80.0 => RED,
        u if u >= 50.0 => AMBER,
        _ => TAB,
    };
    let used_cols = 1 + LABEL_COLS + 1 + 10 + 1 + text_width(share).max(4) + 2 + text_width(detail);
    (
        format!(
            " {}{label:<LABEL_COLS$}{RESET} {blocks}{RESET} {BOLD}{}{RESET}  {}{RESET}",
            fg(DIM),
            figure(&format!("{share:>4}"), share_colour),
            figure(detail, RESET_TIME),
        ),
        used_cols.min(width),
    )
}

/// The column where a bar line's detail text starts (`4h 55m`, `07:00`): label, bar, share.
const DETAIL_COL: usize = 1 + LABEL_COLS + 1 + 10 + 1 + 4 + 2;

/// One plain line for a figure that only counts one way, no bar: what is left, then what was
/// spent in the detail column of the bars above, so both read down the same edge.
fn counter_line(left: Option<(&str, (u8, u8, u8))>, spent: &str, width: usize) -> (String, usize) {
    let (left_text, left_cols) = match left {
        Some((value, colour)) => (
            format!(
                " {}left{RESET} {BOLD}{}{RESET}",
                fg(DIM),
                figure(value, colour)
            ),
            1 + 4 + 1 + text_width(value),
        ),
        None => (String::new(), 0),
    };
    let gap = DETAIL_COL.saturating_sub(left_cols).max(2);
    (
        format!(
            "{left_text}{}{}{RESET}",
            " ".repeat(gap),
            figure(spent, RESET_TIME),
        ),
        (left_cols + gap + text_width(spent)).min(width),
    )
}

/// Under the limits, where this week's usage went: a header with IN (yellow) and OUT (green)
/// once, then one row each for the Claude models, subagents and headless runs (which overlap
/// the models). Name, then the share in the column of the bars' shares above (amber from half:
/// the model is the lever), then what it read and wrote under IN and OUT, left-aligned; what it read counts
/// the cache, which is almost all of it.
fn breakdown_lines(breakdown: &Breakdown, width: usize) -> Vec<(String, usize)> {
    // The bars' share column ends here: margin, label, blank, ten blocks, blank, share.
    const SHARE_END: usize = 1 + LABEL_COLS + 1 + 10 + 1 + 4;
    const FIELD: usize = 5;
    let used = SHARE_END + 2 + FIELD + 1 + FIELD;
    let header = (
        format!(
            "{}{BOLD}{}{:<FIELD$}{RESET} {}{BOLD}{:<FIELD$}{RESET}",
            " ".repeat(SHARE_END + 2),
            fg(AGE),
            "IN",
            fg(GREEN),
            "OUT",
        ),
        used.min(width),
    );
    let rows = breakdown
        .models
        .iter()
        .take(4)
        .chain([&breakdown.subagent, &breakdown.headless]);
    let rows = rows.map(|row| {
        let label = truncate(&row.name, SHARE_END - 5);
        let share = format!("{:.0}%", row.share);
        let colour = if row.share >= 50.0 { AMBER } else { TAB };
        (
            format!(
                " {}{label:<w$}{RESET}{BOLD}{}{RESET}  {}{RESET} {}{RESET}",
                fg(DIM),
                figure(&format!("{share:>4}"), colour),
                figure(&format!("{:<FIELD$}", tokens_label(row.input)), AGE),
                figure(&format!("{:<FIELD$}", tokens_label(row.output)), GREEN),
                w = SHARE_END - 5,
            ),
            used.min(width),
        )
    });
    std::iter::once(header).chain(rows).collect()
}

/// What is left and what was spent, side by side with a slash: `left $7,07 / $42,93`.
fn balance_line(
    left: &str,
    left_colour: (u8, u8, u8),
    spent: &str,
    width: usize,
) -> (String, usize) {
    let used = 1 + 4 + 1 + text_width(left) + 3 + text_width(spent);
    (
        format!(
            " {}left{RESET} {BOLD}{}{RESET} {}/{RESET} {}{RESET}",
            fg(DIM),
            figure(left, left_colour),
            fg(DIM),
            figure(spent, RESET_TIME),
        ),
        used.min(width),
    )
}

/// The colour of what is left to spend, in minor units: red under `alarm`, amber under twice it.
fn left_colour(left: Option<i64>, alarm: i64) -> (u8, u8, u8) {
    match left {
        Some(l) if l < alarm => RED,
        Some(l) if l < alarm * 2 => AMBER,
        _ => TAB,
    }
}

fn state_colour(state: State) -> (u8, u8, u8) {
    match state {
        State::NeedsYou => (250, 179, 135),
        State::Failed => (243, 139, 168),
        State::Working => (137, 180, 250),
        State::Done => (166, 227, 161),
        State::Idle => DIM,
    }
}

fn fg((r, g, b): (u8, u8, u8)) -> String {
    format!("\u{1b}[38;2;{r};{g};{b}m")
}

fn bg((r, g, b): (u8, u8, u8)) -> String {
    format!("\u{1b}[48;2;{r};{g};{b}m")
}

const BOLD: &str = "\u{1b}[1m";
const RESET: &str = "\u{1b}[0m";

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[derive(Default)]
struct Sidebar {
    permitted: bool,
    now_label: String,
    host_label: String,
    session: Option<String>,
    tabs: Vec<TabInfo>,
    panes: PaneManifest,
    global: GlobalAttention,
    /// Rows as last drawn, so a click or Enter knows which agent it means.
    rows: Vec<Agent>,
    /// What each drawn line leads to when clicked.
    targets: Vec<Target>,
    selected: usize,
    /// Whether this sidebar has the focus: the selected row is only highlighted then.
    focused: bool,
    plugin_id: Option<u32>,
    frame: usize,
    timer_armed: bool,
    /// Claude's usage limits as last read, the machine's UTC offset, and when they were read.
    usage: Option<Usage>,
    utc_offset: i64,
    usage_read_ms: u64,
    usage_file: String,
    usage_title: String,
    /// The paid usage credits as last read.
    extra: Option<ExtraUsage>,
    extra_file: String,
    /// Where this week's Claude usage went, as last read.
    breakdown: Option<Breakdown>,
    /// The OpenRouter balance as last read.
    openrouter: Option<OpenRouterCredits>,
    openrouter_file: String,
    day_names: [String; 7],
    /// The machine's load as last read, and when.
    system: Option<System>,
    system_read_ms: u64,
    system_title: String,
    slow_label: String,
    /// The position of the tab this sidebar sits in, once Zellij has said.
    my_tab: Option<usize>,
    /// The child tasks zj-task recorded, read with the machine's load: in other sessions they
    /// are the only way to tell a child from its tab's agent.
    children: Vec<ChildRecord>,
    /// The sidebar's own plugin URL, which a popup is opened from.
    url: Option<String>,
    /// The usage file's text as last read, handed to the popup when it opens.
    breakdown_raw: String,
    /// When the popup was last asked to open, so one hover opens one popup.
    popup_asked_ms: u64,
    /// This instance is the usage popup (configuration role "usage-popup"), not a sidebar.
    popup: bool,
    /// The popup: when the mouse last touched it or the usage rows (milliseconds).
    alive_ms: u64,
    /// The popup's table, as handed over when it opened.
    popup_table: Option<Breakdown>,
}

/// What a click on a line of the sidebar does.
#[derive(Clone, Debug, Default)]
enum Target {
    #[default]
    Nothing,
    Session(String),
    Agent(usize),
    /// The usage rows: hovering or clicking them opens the table of where the week went.
    Usage,
}

register_plugin!(Sidebar);

impl ZellijPlugin for Sidebar {
    fn load(&mut self, configuration: BTreeMap<String, String>) {
        if configuration.get("role").map(String::as_str) == Some("usage-popup") {
            // The table of where the week went, opened by the sidebar over the terminals: it
            // is handed its figures, reads nothing, and closes itself when the mouse leaves.
            self.popup = true;
            self.popup_table = configuration
                .get("breakdown")
                .and_then(|json| parse_breakdown(json));
            self.alive_ms = now_ms();
            request_permission(&[PermissionType::ChangeApplicationState]);
            subscribe(&[
                EventType::PermissionRequestResult,
                EventType::Timer,
                EventType::Mouse,
            ]);
            set_timeout(POPUP_TICK_SECS);
            return;
        }
        self.host_label = configuration.get("host_label").cloned().unwrap_or_default();
        self.now_label = configuration
            .get("now_label")
            .cloned()
            .unwrap_or_else(|| "now".to_owned());
        self.usage_file = configuration.get("usage_file").cloned().unwrap_or_default();
        self.extra_file = configuration.get("extra_file").cloned().unwrap_or_default();
        self.openrouter_file = configuration
            .get("openrouter_file")
            .cloned()
            .unwrap_or_default();
        self.usage_title = configuration
            .get("usage_title")
            .cloned()
            .unwrap_or_else(|| "claude".to_owned());
        self.system_title = configuration
            .get("system_title")
            .cloned()
            .unwrap_or_else(|| "system".to_owned());
        self.slow_label = configuration
            .get("slow_label")
            .cloned()
            .unwrap_or_else(|| "slow".to_owned());
        let days = configuration
            .get("day_names")
            .map(|d| d.split_whitespace().map(str::to_owned).collect::<Vec<_>>())
            .unwrap_or_default();
        self.day_names = days.try_into().unwrap_or_else(|_| {
            ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"].map(str::to_owned)
        });
        request_permission(&[
            PermissionType::ReadApplicationState,
            PermissionType::ChangeApplicationState,
            PermissionType::RunCommands,
            // The usage popup: opening it, and telling it the mouse is still on the rows.
            PermissionType::OpenTerminalsOrPlugins,
            PermissionType::MessageAndLaunchOtherPlugins,
        ]);
        subscribe(&[
            EventType::PermissionRequestResult,
            EventType::RunCommandResult,
            EventType::ModeUpdate,
            EventType::TabUpdate,
            EventType::PaneUpdate,
            EventType::GlobalAttentionUpdate,
            EventType::Timer,
            EventType::Key,
            EventType::Mouse,
        ]);
        set_selectable(true);
    }

    fn pipe(&mut self, message: PipeMessage) -> bool {
        // The sidebar says the mouse is still on the usage rows.
        if self.popup && message.name == "keepalive" {
            self.alive_ms = now_ms();
        }
        false
    }

    fn update(&mut self, event: Event) -> bool {
        if self.popup {
            return self.popup_update(event);
        }
        match event {
            Event::PermissionRequestResult(status) => {
                self.permitted = status == PermissionStatus::Granted;
                self.read_usage();
                self.read_system();
                if self.permitted {
                    // Not selectable once permitted: a click on a pane that can take the focus
                    // only focuses it, so every other click on a row would be lost. Selectable
                    // until then, so the permission prompt can be answered.
                    set_selectable(false);
                }
                self.arm_timer();
                true
            }
            Event::ModeUpdate(mode) => {
                if mode.session_name != self.session {
                    self.session = mode.session_name;
                    return true;
                }
                false
            }
            Event::TabUpdate(tabs) => {
                self.tabs = tabs;
                // Coming into view: fresh figures now, not at the next tick.
                self.read_usage();
                self.read_system();
                self.refresh()
            }
            Event::PaneUpdate(panes) => {
                let me = *self
                    .plugin_id
                    .get_or_insert_with(|| get_plugin_ids().plugin_id);
                let focused = panes
                    .panes
                    .values()
                    .flatten()
                    .any(|p| p.is_plugin && p.id == me && p.is_focused);
                self.my_tab = panes
                    .panes
                    .iter()
                    .find(|(_, panes)| panes.iter().any(|p| p.is_plugin && p.id == me))
                    .map(|(position, _)| *position);
                if let Some(url) = panes
                    .panes
                    .values()
                    .flatten()
                    .find(|p| p.is_plugin && p.id == me)
                    .and_then(|p| p.plugin_url.clone())
                {
                    self.url = Some(url);
                }
                let focus_changed = focused != self.focused;
                self.focused = focused;
                self.panes = panes;
                self.refresh() || focus_changed
            }
            Event::GlobalAttentionUpdate(global) => {
                self.global = global;
                self.refresh()
            }
            Event::Timer(_) => {
                self.timer_armed = false;
                self.frame = (self.frame + 1) % SPINNER.len();
                self.read_usage();
                self.read_system();
                self.arm_timer();
                true
            }
            Event::RunCommandResult(_, stdout, _, context) if context.contains_key("usage") => {
                // The machine's UTC offset on the first line, the usage file after it.
                let text = String::from_utf8_lossy(&stdout);
                let (offset, json) = text.split_once('\n').unwrap_or((&text, ""));
                self.utc_offset = parse_utc_offset(offset).unwrap_or(0);
                let usage = parse_usage(json);
                let changed = usage != self.usage;
                self.usage = usage;
                changed
            }
            Event::RunCommandResult(_, stdout, _, context) if context.contains_key("extra") => {
                let extra = parse_extra_usage(&String::from_utf8_lossy(&stdout));
                let changed = extra != self.extra;
                self.extra = extra;
                changed
            }
            Event::RunCommandResult(_, stdout, _, context) if context.contains_key("breakdown") => {
                let text = String::from_utf8_lossy(&stdout).into_owned();
                let breakdown = parse_breakdown(&text);
                self.breakdown_raw = text;
                let changed = breakdown != self.breakdown;
                self.breakdown = breakdown;
                changed
            }
            Event::RunCommandResult(_, stdout, _, context)
                if context.contains_key("openrouter") =>
            {
                let credits = parse_openrouter(&String::from_utf8_lossy(&stdout));
                let changed = credits != self.openrouter;
                self.openrouter = credits;
                changed
            }
            Event::RunCommandResult(_, stdout, _, context) if context.contains_key("children") => {
                let children = parse_child_records(&String::from_utf8_lossy(&stdout));
                let changed = children != self.children;
                self.children = children;
                changed && self.refresh()
            }
            Event::RunCommandResult(_, stdout, _, context) if context.contains_key("system") => {
                let system = parse_system(&String::from_utf8_lossy(&stdout));
                let changed = system != self.system;
                self.system = system;
                changed
            }
            Event::Key(key) => self.on_key(key),
            Event::Mouse(Mouse::LeftClick(line, _)) => {
                match self.targets.get(line.max(0) as usize).cloned() {
                    Some(Target::Session(name)) => {
                        if self.session.as_deref() != Some(name.as_str()) {
                            switch_session(Some(&name));
                        }
                    }
                    Some(Target::Agent(index)) => {
                        self.selected = index;
                        self.jump();
                    }
                    // Click as well as hover, for a terminal that sends no mouse motion.
                    Some(Target::Usage) => self.show_usage_popup(line.max(0) as usize),
                    _ => {}
                }
                true
            }
            Event::Mouse(Mouse::Hover(line, _)) => {
                if matches!(self.targets.get(line.max(0) as usize), Some(Target::Usage)) {
                    self.show_usage_popup(line.max(0) as usize);
                }
                false
            }
            Event::Mouse(Mouse::ScrollDown(_)) => self.move_selection(1),
            Event::Mouse(Mouse::ScrollUp(_)) => self.move_selection(-1),
            _ => false,
        }
    }

    fn render(&mut self, rows: usize, cols: usize) {
        if self.popup {
            self.popup_render(rows, cols);
            return;
        }
        self.rows = self.ordered_agents();
        if self.selected >= self.rows.len() {
            self.selected = self.rows.len().saturating_sub(1);
        }
        // The last column is the edge line between the sidebar and the terminals.
        let width = cols.saturating_sub(1);
        let mut lines: Vec<(String, usize)> = vec![];
        let mut targets: Vec<Target> = vec![];
        let title = |text: &str| (format!(" {}{text}{RESET}", fg(DIM)), 1 + text.len());

        // First row, level with the tabs: the machine's badge, if one is set.
        if self.host_label.is_empty() {
            lines.push((String::new(), 0));
        } else {
            let badge = format!(" {} ", truncate(&self.host_label, width.saturating_sub(3)));
            lines.push((
                format!(" {}{}{BOLD}{badge}{RESET}", bg(BADGE_BG), fg(BADGE_FG)),
                1 + text_width(&badge),
            ));
        }
        lines.push((String::new(), 0));
        targets.resize(lines.len(), Target::Nothing);

        // Spaces: the sessions, each with the most urgent state among its agents and, right under
        // it, that session's agents as a tree. At the right of the title, a pill with how many
        // agents wait for the user, in the colour of the needs-you state; none when none waits.
        let mut spaces: Vec<(String, bool)> = self
            .global
            .sessions
            .iter()
            .map(|s| (s.name.clone(), s.is_current))
            .collect();
        spaces.sort();
        let groups = if self.permitted {
            group_by_session(&self.rows)
        } else {
            vec![]
        };
        // A session with agents that the list lacks still shows, after the others.
        for (session, _) in &groups {
            if !spaces.iter().any(|(name, _)| name == session) {
                spaces.push((session.clone(), false));
            }
        }
        let waiting = if self.permitted {
            self.rows
                .iter()
                .filter(|a| a.state == State::NeedsYou)
                .count()
        } else {
            0
        };
        if waiting > 0 {
            let pill = format!(" {waiting} ");
            lines.push((
                format!(
                    " {}spaces{RESET} {}{}{BOLD}{pill}{RESET}",
                    fg(DIM),
                    bg(state_colour(State::NeedsYou)),
                    fg(BADGE_FG),
                ),
                1 + "spaces".len() + 1 + text_width(&pill),
            ));
        } else {
            lines.push(title("spaces"));
        }
        targets.push(Target::Nothing);
        if !self.permitted {
            lines.push((format!(" {}waiting for permission{RESET}", fg(DIM)), 23));
            targets.push(Target::Nothing);
        }

        let now = now_ms();
        let age_cols = age_columns(&self.now_label);
        // The agent of the tab on screen is highlighted, like the current space.
        let active_tab = self.tabs.iter().find(|t| t.active).map(|t| t.position);
        // Where each session's agents start in `self.rows`: the tree's order, not the list's.
        let mut starts: BTreeMap<&str, usize> = BTreeMap::new();
        let mut next_start = 0;
        for (session, members) in &groups {
            starts.insert(session.as_str(), next_start);
            next_start += members.len();
        }
        if self.permitted {
            for (name, current) in &spaces {
                let (name, current) = (name.as_str(), *current);
                let state = self
                    .rows
                    .iter()
                    .filter(|a| a.session == name)
                    .map(|a| a.state)
                    .min()
                    .unwrap_or(State::Idle);
                let icon = if state == State::Working {
                    SPINNER[self.frame]
                } else {
                    state.icon()
                };
                let shown = truncate(name, width.saturating_sub(4));
                let (background, name_colour) = if current {
                    (bg(SELECTED_BG), TAB)
                } else {
                    (String::new(), SESSION)
                };
                let used = 3 + text_width(&shown);
                lines.push((
                    format!(
                        "{background} {}{BOLD}{icon}{RESET}{background} {}{BOLD}{shown}{RESET}{background}{}{RESET}",
                        fg(state_colour(state)),
                        fg(name_colour),
                        " ".repeat(width.saturating_sub(used)),
                    ),
                    width,
                ));
                targets.push(Target::Session(name.to_owned()));
                let Some((_, members)) = groups.iter().find(|(session, _)| session == name) else {
                    continue;
                };
                for (index, (k, member)) in (starts[name]..).zip(members.iter().enumerate()) {
                    let agent = &member.agent;
                    // The last row at its own level gets the corner; a child task also continues
                    // its parent's line, unless its parent is the last of the session.
                    let rest = &members[k + 1..];
                    let last = if member.child {
                        !rest.first().is_some_and(|r| r.child)
                    } else {
                        !rest.iter().any(|r| !r.child)
                    };
                    let corner = if last { "└─" } else { "├─" };
                    let branch = if member.child {
                        let parent_last = !rest.iter().any(|r| !r.child);
                        format!("{}  {corner}", if parent_last { " " } else { "│" })
                    } else {
                        corner.to_owned()
                    };
                    let row = layout_child(
                        member.label(),
                        &age(now, agent.changed_ms, &self.now_label),
                        age_cols,
                        width,
                        member.child,
                    );
                    let icon = if agent.state == State::Working {
                        SPINNER[self.frame]
                    } else {
                        agent.state.icon()
                    };
                    let on_screen = agent.is_current_session
                        && agent.tab_position.is_some()
                        && agent.tab_position == active_tab;
                    let background = if on_screen || (self.focused && index == self.selected) {
                        bg(SELECTED_BG)
                    } else {
                        String::new()
                    };
                    // Every segment re-applies the background, because RESET clears it.
                    lines.push((
                    format!(
                        "{background} {}{branch}{RESET}{background} {}{BOLD}{icon}{RESET}{background} {}{BOLD}{}{RESET}{background}{}{}{BOLD}{}{RESET}{background} {RESET}",
                        fg(EDGE_COLOUR),
                        fg(state_colour(agent.state)),
                        fg(TAB),
                        row.tab,
                        " ".repeat(row.pad),
                        fg(AGE),
                        row.age,
                    ),
                    row.width(),
                ));
                    targets.push(Target::Agent(index));
                    // Under a child task, what it last said (waits on someone, or nothing left),
                    // dimmed, level with its name, the tree's lines carried down beside it.
                    if let Some(note) = agent.note.as_deref().filter(|_| member.is_task()) {
                        let own_line = if last { " " } else { "│" };
                        // Level with the name: under a parent, its line carried down too.
                        let lead = if member.child {
                            let parent_line = if rest.iter().any(|r| !r.child) {
                                "│"
                            } else {
                                " "
                            };
                            format!(" {parent_line}  {own_line}    ")
                        } else {
                            format!(" {own_line}    ")
                        };
                        let note = truncate(note, width.saturating_sub(text_width(&lead) + 1));
                        lines.push((
                            format!(
                                "{background}{}{lead}{RESET}{background}{}{note}{RESET}",
                                fg(EDGE_COLOUR),
                                fg(DIM),
                            ),
                            text_width(&lead) + text_width(&note),
                        ));
                        targets.push(Target::Agent(index));
                    }
                }
            }
        }
        // Claude's usage and the machine at the bottom, always in view: the agents above give
        // way to them.
        let (usage, usage_rows) = self.bottom_lines(width);
        if !usage.is_empty() && rows > usage.len() {
            let room = rows - usage.len();
            lines.truncate(room);
            targets.truncate(room);
            lines.resize(room, (String::new(), 0));
            targets.resize(room, Target::Nothing);
            targets.extend((0..usage.len()).map(|i| {
                if usage_rows.contains(&i) {
                    Target::Usage
                } else {
                    Target::Nothing
                }
            }));
            lines.extend(usage);
        }
        self.targets = targets;

        // Every row ends with the edge line, down to the bottom of the pane.
        for i in 0..rows {
            let (text, used) = lines
                .get(i)
                .map(|(t, w)| (t.as_str(), *w))
                .unwrap_or(("", 0));
            print!(
                "{text}{}{}{EDGE}{RESET}",
                " ".repeat(width.saturating_sub(used)),
                fg(EDGE_COLOUR)
            );
            if i + 1 < rows {
                println!();
            }
        }
    }
}

impl Sidebar {
    /// Whether this sidebar is in view: its tab is the one shown (to any client), or Zellij
    /// has not said yet. Only that sidebar reads files: one reader per session, not per tab.
    fn visible(&self) -> bool {
        let Some(position) = self.my_tab else {
            return true;
        };
        self.tabs
            .iter()
            .find(|t| t.position == position)
            .is_none_or(|t| t.active || !t.other_focused_clients.is_empty())
    }

    /// Whether a read last made at `read_ms` is due again after `secs` seconds; a timer firing
    /// a little early still counts.
    fn due(&self, read_ms: u64, secs: u64) -> bool {
        self.permitted
            && self.visible()
            && now_ms().saturating_sub(read_ms) + READ_SLACK_MS >= secs * 1000
    }

    /// Reads the usage file again, at most every USAGE_SECS seconds, with the machine's UTC
    /// offset first so reset times are local, and the credits file. The answers come as
    /// RunCommandResults.
    fn read_usage(&mut self) {
        if !self.due(self.usage_read_ms, USAGE_SECS) {
            return;
        }
        self.usage_read_ms = now_ms();
        let script = r#"date +%z; cat "${1:-$HOME/.claude/cache/rate-limits.json}""#;
        run_command(
            &["sh", "-c", script, "sh", &self.usage_file],
            BTreeMap::from([("usage".to_owned(), String::new())]),
        );
        run_command(
            &[
                "sh",
                "-c",
                r#"cat "${1:-$HOME/.claude/cache/extra-usage.json}" 2>/dev/null"#,
                "sh",
                &self.extra_file,
            ],
            BTreeMap::from([("extra".to_owned(), String::new())]),
        );
        // Where the week's usage went: `claude-usage` rewrites the file when it is five minutes
        // old (one run at a time, whichever sidebar gets there first), then the file is read.
        let script = r#"f="$HOME/.claude/cache/usage-breakdown.json"
if [ -z "$(find "$f" -mmin -5 2>/dev/null)" ]; then
  flock -n "$f.lock" "$HOME/.local/bin/claude-usage" --summary --out "$f" 2>/dev/null
fi
cat "$f" 2>/dev/null"#;
        run_command(
            &["sh", "-c", script],
            BTreeMap::from([("breakdown".to_owned(), String::new())]),
        );
        run_command(
            &[
                "sh",
                "-c",
                r#"cat "${1:-$HOME/.claude/cache/openrouter-credits.json}" 2>/dev/null"#,
                "sh",
                &self.openrouter_file,
            ],
            BTreeMap::from([("openrouter".to_owned(), String::new())]),
        );
    }

    /// Reads the machine's load, and zj-task's records of child tasks, again, at most every
    /// SYSTEM_SECS seconds. The answers come as RunCommandResults.
    fn read_system(&mut self) {
        if !self.due(self.system_read_ms, SYSTEM_SECS) {
            return;
        }
        self.system_read_ms = now_ms();
        run_command(
            &["sh", "-c", SYSTEM_SCRIPT],
            BTreeMap::from([("system".to_owned(), String::new())]),
        );
        run_command(
            &[
                "sh",
                "-c",
                r#"cat "$HOME"/.cache/zellij-config/children/*/*.json 2>/dev/null"#,
            ],
            BTreeMap::from([("children".to_owned(), String::new())]),
        );
    }

    /// The bottom of the sidebar: a rule, then Claude's usage and the machine, each a title
    /// right above its bars and a blank line after them. Empty while neither has been read.
    fn bottom_lines(&self, width: usize) -> (Vec<(String, usize)>, std::ops::Range<usize>) {
        let mut lines = vec![];
        let mut usage_rows = 0..0;
        let now = (now_ms() / 1000) as i64;
        let extra = self
            .extra
            .as_ref()
            .filter(|extra| now - extra.at < EXTRA_STALE_SECS);
        if self.usage.is_some() || extra.is_some() {
            let usage_start = lines.len();
            lines.push(section_title(&self.usage_title, None, width));
            let usage = self.usage.unwrap_or_default();
            for (label, limit) in [("5h", usage.five_hour), ("7d", usage.seven_day)] {
                let Some(limit) = limit else { continue };
                // A window that has already reset says nothing about now.
                let current = limit.resets_at > now;
                let used = if current { limit.used } else { 0.0 };
                let share = if current {
                    format!("{used:.0}%")
                } else {
                    "--%".to_owned()
                };
                // The five hours as time left, which reads the same in any time zone; the
                // week as a local hour and day, which time left would make long.
                let reset = if label == "5h" {
                    time_left(limit.resets_at, now)
                } else {
                    reset_label(limit.resets_at, now, self.utc_offset, &self.day_names)
                };
                lines.push(bar_line(label, used, &share, &reset, width));
            }
            // Today's share of the week: the seven-day limit divided evenly, as a pace. It goes
            // past 100% (full bar, red) and never blocks anything.
            if let Some(daily) = self
                .breakdown
                .as_ref()
                .filter(|b| now - b.at < BREAKDOWN_STALE_SECS)
                .and_then(|b| b.daily)
            {
                let share = format!("{:.0}%", daily.pct);
                let detail = format!("{}/7{}", daily.day, if daily.partial { " ~" } else { "" });
                lines.push(bar_line("1d", daily.pct, &share, &detail, width));
            }
            if let Some(extra) = extra {
                // Counters, not bars: what is left only goes down, and what was spent only up.
                let left = extra
                    .left_label()
                    .map(|text| (text, left_colour(extra.remaining, 1000)));
                lines.push(counter_line(
                    left.as_ref().map(|(text, colour)| (text.as_str(), *colour)),
                    &extra.spent_label(),
                    width,
                ));
            }
            // The table of where the week went is not drawn here: it opens as a popup beside
            // these rows (hover or click).
            usage_rows = usage_start..lines.len();
            lines.push((String::new(), 0));
        }
        let openrouter = self
            .openrouter
            .as_ref()
            .filter(|credits| now - credits.at < EXTRA_STALE_SECS);
        if let Some(credits) = openrouter {
            lines.push(section_title("openrouter", None, width));
            lines.push(balance_line(
                &credits.left_label(),
                left_colour(Some(credits.left()), 500),
                &credits.spent_label(),
                width,
            ));
            lines.push((String::new(), 0));
        }
        if let Some(system) = self.system {
            let slow = system
                .stall
                .filter(|&stall| stall >= STALL_WARN)
                .map(|stall| {
                    let colour = if stall >= STALL_ALARM { RED } else { AMBER };
                    (format!("{} {stall:.0}%", self.slow_label), colour)
                });
            lines.push(section_title(&self.system_title, slow, width));
            for meter in system_meters(&system) {
                let share = format!("{:.0}%", meter.share.min(999.0));
                lines.push(bar_line(
                    meter.label,
                    meter.share,
                    &share,
                    &meter.detail,
                    width,
                ));
            }
            lines.push((String::new(), 0));
        }
        if !lines.is_empty() {
            let rule = format!("{}{}{RESET}", fg(EDGE_COLOUR), "─".repeat(width));
            lines.insert(0, (rule, width));
            // The rule went in above everything.
            usage_rows = usage_rows.start + 1..usage_rows.end + 1;
        }
        (lines, usage_rows)
    }

    /// The popup: what the mouse on the usage rows keeps alive, or opens. With one open (a
    /// floating pane of this plugin in the tab) it is told the mouse is still here; without,
    /// it opens beside the sidebar, its bottom level with the row, and the terminal that had
    /// the focus gets it back.
    fn show_usage_popup(&mut self, line: usize) {
        let (Some(url), Some(position), Some(me)) = (self.url.clone(), self.my_tab, self.plugin_id)
        else {
            return;
        };
        let Some(panes) = self.panes.panes.get(&position) else {
            return;
        };
        if let Some(popup) = panes.iter().find(|p| {
            p.is_plugin
                && p.is_floating
                && p.id != me
                && p.plugin_url.as_deref() == Some(url.as_str())
        }) {
            pipe_message_to_plugin(
                MessageToPlugin::new("keepalive").with_destination_plugin_id(popup.id),
            );
            return;
        }
        // A popup asked for a moment ago is not in the panes yet: one per hover.
        if now_ms().saturating_sub(self.popup_asked_ms) < POPUP_OPEN_GAP_MS {
            return;
        }
        // With the tab's floating panes hidden, opening one would show them all: not for this.
        let Some(tab) = self.tabs.iter().find(|t| t.position == position) else {
            return;
        };
        if !tab.are_floating_panes_visible && panes.iter().any(|p| p.is_floating) {
            return;
        }
        let now = (now_ms() / 1000) as i64;
        let Some(table) = self
            .breakdown
            .as_ref()
            .filter(|b| now - b.at < BREAKDOWN_STALE_SECS)
        else {
            return;
        };
        let Some(mine) = panes.iter().find(|p| p.is_plugin && p.id == me) else {
            return;
        };
        let height = popup_height(table);
        let x = mine.pane_x + mine.pane_columns;
        let y = (mine.pane_content_y + line + 1)
            .saturating_sub(height)
            .max(mine.pane_content_y);
        let Some(coordinates) = FloatingPaneCoordinates::new(
            Some(x.to_string()),
            Some(y.to_string()),
            Some(POPUP_COLS.to_string()),
            Some(height.to_string()),
            Some(true),
            Some(true),
        ) else {
            return;
        };
        let focused = panes
            .iter()
            .find(|p| !p.is_plugin && p.is_focused)
            .map(|p| p.id);
        self.popup_asked_ms = now_ms();
        let configuration = BTreeMap::from([
            ("role".to_owned(), "usage-popup".to_owned()),
            ("breakdown".to_owned(), self.breakdown_raw.clone()),
        ]);
        open_plugin_pane_floating(&url, configuration, Some(coordinates), BTreeMap::new());
        if let Some(terminal) = focused {
            focus_terminal_pane(terminal, true, false);
        }
    }

    /// The popup's events: it is handed everything it shows, so it only watches the mouse and
    /// closes itself once nothing has touched it, or the usage rows, for POPUP_LINGER_MS.
    fn popup_update(&mut self, event: Event) -> bool {
        match event {
            Event::PermissionRequestResult(PermissionStatus::Granted) => {
                set_selectable(false);
                false
            }
            Event::Mouse(_) => {
                self.alive_ms = now_ms();
                false
            }
            Event::Timer(_) => {
                if now_ms().saturating_sub(self.alive_ms) >= POPUP_LINGER_MS {
                    close_self();
                } else {
                    set_timeout(POPUP_TICK_SECS);
                }
                false
            }
            _ => false,
        }
    }

    fn popup_render(&self, rows: usize, cols: usize) {
        let lines = self
            .popup_table
            .as_ref()
            .map(|table| breakdown_lines(table, cols))
            .unwrap_or_default();
        for i in 0..rows {
            let (text, used) = lines
                .get(i)
                .map(|(t, w)| (t.as_str(), *w))
                .unwrap_or(("", 0));
            print!("{text}{}", " ".repeat(cols.saturating_sub(used)));
            if i + 1 < rows {
                println!();
            }
        }
    }

    /// Every agent in the order the tree draws them, so a row's index is its place here.
    fn ordered_agents(&self) -> Vec<Agent> {
        group_by_session(&self.agents())
            .into_iter()
            .flat_map(|(_, rows)| rows.into_iter().map(|row| row.agent))
            .collect()
    }

    /// Every agent to show, in row order.
    fn agents(&self) -> Vec<Agent> {
        let current = self
            .session
            .clone()
            .unwrap_or_else(|| self.global.current_session.clone());
        let mut agents = vec![];

        // The current session: every pane whose program reports a state, idle included.
        for (tab_position, panes) in &self.panes.panes {
            let tab = self.tabs.iter().find(|t| t.position == *tab_position);
            let tab_name = tab.map(|t| t.name.clone()).unwrap_or_default();
            let tab_id = tab.map_or(usize::MAX - *tab_position, |t| t.tab_id);
            for pane in panes.iter().filter(|p| !p.is_plugin && !p.exited) {
                let Some(record) = pane.program_status.iter().find(|r| r.is_root()) else {
                    continue;
                };
                let Some(state) = record
                    .state
                    .as_ref()
                    .and_then(|s| State::from_program_state(s.as_str()))
                else {
                    continue;
                };
                agents.push(Agent {
                    session: current.clone(),
                    tab: tab_name.clone(),
                    tab_position: Some(*tab_position),
                    tab_id,
                    pane_id: pane.id,
                    // A child task's pane is titled with its own name, as zj-task gave it.
                    topic: if pane.is_floating {
                        Some(clean_title(&pane.title)).filter(|t| !t.is_empty())
                    } else {
                        tab_name_from_title(&pane.title)
                    },
                    floating: Some(pane.is_floating),
                    state,
                    changed_ms: record.updated_ms,
                    is_current_session: true,
                    note: record.msg.as_deref().and_then(status_note),
                });
            }
        }

        // Other sessions: what their attention inbox tracks for reporting programs.
        for item in self
            .global
            .items
            .iter()
            .filter(|i| !i.is_current && i.session != current)
        {
            if item.item.attention.source != Some(AttentionSource::ProgramStatus) {
                continue;
            }
            let PaneId::Terminal(pane_id) = item.item.pane_id else {
                continue;
            };
            let child = self
                .children
                .iter()
                .find(|c| c.is(pane_id, item.item.tab_id, &item.item.pane_title));
            let state = match item.item.attention.status {
                AttentionStatus::NeedsYou => State::NeedsYou,
                AttentionStatus::Failed => State::Failed,
                AttentionStatus::Working => State::Working,
                AttentionStatus::Done => State::Done,
                _ => State::Idle,
            };
            agents.push(Agent {
                session: item.session.clone(),
                tab: item.item.tab_name.clone(),
                tab_position: None,
                tab_id: item.item.tab_id,
                pane_id,
                topic: child
                    .map(|c| c.topic.clone())
                    .or_else(|| tab_name_from_title(&item.item.pane_title)),
                floating: child.map(|_| true),
                state,
                changed_ms: item.item.attention.changed_ms,
                is_current_session: false,
                note: status_note(&item.item.attention.text),
            });
        }

        sort(&mut agents);
        agents
    }

    /// Redraw only when the rows changed.
    fn refresh(&mut self) -> bool {
        let rows = self.ordered_agents();
        let changed = rows != self.rows;
        if changed {
            self.rows = rows;
        }
        self.arm_timer();
        changed
    }

    fn arm_timer(&mut self) {
        if self.timer_armed || !self.permitted {
            return;
        }
        let working = self.rows.iter().any(|a| a.state == State::Working);
        // The sidebar in view ticks with the machine's figures; one out of view only ages.
        set_timeout(if working {
            SPIN_SECS
        } else if self.visible() {
            SYSTEM_SECS as f64
        } else {
            IDLE_SECS
        });
        self.timer_armed = true;
    }

    fn on_key(&mut self, key: KeyWithModifier) -> bool {
        match key.bare_key {
            BareKey::Down | BareKey::Char('j') => self.move_selection(1),
            BareKey::Up | BareKey::Char('k') => self.move_selection(-1),
            BareKey::Enter => {
                self.jump();
                false
            }
            _ => false,
        }
    }

    fn move_selection(&mut self, by: isize) -> bool {
        if self.rows.is_empty() {
            return false;
        }
        let last = self.rows.len() as isize - 1;
        self.selected = (self.selected as isize + by).clamp(0, last) as usize;
        true
    }

    fn jump(&self) {
        let Some(agent) = self.rows.get(self.selected) else {
            return;
        };
        if agent.is_current_session {
            focus_pane_with_id(PaneId::Terminal(agent.pane_id), false, false);
        } else {
            switch_session_with_focus(
                &agent.session,
                agent.tab_position,
                Some((agent.pane_id, false)),
            );
        }
    }
}
