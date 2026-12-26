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
//!   ("extra usage") spent this month against their limit (`€13.72/€20`), from a file a
//!   fetcher writes from Claude's usage endpoint, left out while that file is missing or more
//!   than six hours old. Where this week's usage went is a framed box drawn over the column while the mouse is on these rows (hover or click) or on the box, one row each (every Claude
//!   model, then subagents and headless runs): share and tokens read and written (IN and OUT), from `claude-usage --summary`, refreshed at
//!   most every five minutes, left out once an hour old. The section is left out with none.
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
//!   host_label "my-server"         badge on the first row, level with the tabs, naming the
//!                                  machine; the first row stays blank when unset
//!   usage_file  "/path/limits.json" the usage file (default ~/.claude/cache/rate-limits.json)
//!   usage_title "claude"            title of the usage section
//!   extra_file  "/path/extra.json"  the credits file (default ~/.claude/cache/extra-usage.json)

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use agents_core::{
    age, age_columns, clean_title, detail_rates, filled_blocks, group_by_session, layout_child,
    parse_argos, parse_backup, parse_breakdown, parse_child_records, parse_detail,
    parse_extra_usage, parse_mirror_backup, parse_openrouter, parse_perplexity, parse_system,
    parse_usage, parse_utc_offset, rate_label, reset_label, short_stamp, size_label, sort,
    spare_share, status_note, system_meters, tab_name_from_title, text_width, thousands, time_left,
    tokens_label, truncate, week_pace, Agent, BackupBucket, Breakdown, ChildRecord, Detail,
    ExtraUsage, MirrorBackup, OpenRouterCredits, PerplexityUsage, Rates, State, System, Usage,
    ARGOS_SCRIPT, SPINNER, SYSTEM_SCRIPT,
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
/// The red mixed into the dim grey, for a warning that is part of a quiet line, not a headline.
const RED_DIM: (u8, u8, u8) = (190, 124, 150);
const UNUSED: (u8, u8, u8) = (69, 71, 90);
const RESET_TIME: (u8, u8, u8) = (186, 194, 222);
/// Seconds between reads of the usage file.
const USAGE_SECS: u64 = 20;
/// Age after which the usage breakdown is too old to show: nothing has refreshed it.
const BREAKDOWN_STALE_SECS: i64 = 3600;
/// Age after which the credits file is too old to show: its fetcher has stopped.
const EXTRA_STALE_SECS: i64 = 6 * 3600;
/// Perplexity credits left under which the figure turns red (amber under twice that).
const PERPLEXITY_LOW_CREDITS: i64 = 400;
/// Hours after which the backup bucket's reading is flagged as old (the fetcher runs hourly).
const BACKUP_STALE_HOURS: i64 = 3;
/// Age after which the newest backup counts as missed: a nightly run, and a day's slack.
const BACKUP_LAST_SECS: i64 = 48 * 3600;
/// Seconds between reads of the machine's load, and the idle redraw of the sidebar in view.
const SYSTEM_SECS: u64 = 10;
/// The stall (PSI `full avg10`, percent) from which "slow" shows, in amber, then red.
const STALL_WARN: f64 = 5.0;
const STALL_ALARM: f64 = 20.0;
/// Width of a bar's label (`5h`, `disk`), so every bar starts in the same column.
const LABEL_COLS: usize = 4;
/// How early a timer may fire and still find a read due.
const READ_SLACK_MS: u64 = 500;
/// How long a popup stays up with no mouse event at all. A terminal sends no "mouse left" event,
/// so a popup stays while the mouse rests on it and goes when the mouse moves onto anything else
/// in the sidebar; this only takes it down when the mouse left the pane without a word.
const POPUP_IDLE_MS: u64 = 30_000;
/// The popup's own timer: a value no other timer uses, so its events are told apart. While a
/// popup is up it checks the idle time and, for the machine's, reads the figures again.
const POPUP_TICK_SECS: f64 = 1.37;
/// The line between the sidebar and the terminals, like herdr's.
const EDGE: &str = "│";
const EDGE_COLOUR: (u8, u8, u8) = (69, 71, 90);

/// A section's title, dim, with an optional warning on the same line, ending on the column where
/// the bars below end their share (`36%` over `26%`), so the two line up.
fn section_title(
    title: &str,
    warning: Option<(String, (u8, u8, u8))>,
    width: usize,
) -> (String, usize) {
    let width = width.min(share_end());
    let used = 1 + text_width(title);
    let Some((warning, colour)) = warning else {
        return (format!(" {}{title}{RESET}", fg(DIM)), used);
    };
    let pad = width.saturating_sub(used + text_width(&warning)).max(1);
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
    paced_bar_line(label, used, share, detail, None, width)
}

/// A bar line whose share can be set against a second figure: `25/29%` (the week against its even
/// pace) or `0/+25%` (the day, and what earlier days left to spare). The share keeps its column
/// and its colour, a dim slash takes the place of its percent sign, and `against` follows in one
/// colour of its own, in the columns kept free before the detail.
fn paced_bar_line(
    label: &str,
    used: f64,
    share: &str,
    detail: &str,
    against: Option<(&str, (u8, u8, u8))>,
    width: usize,
) -> (String, usize) {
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
    // Set against a second figure only where the pane has the columns for it.
    let against = against.filter(|_| WIDE.load(Ordering::Relaxed));
    let (share, share_cols) = match against {
        Some((text, colour)) => {
            let number = share.trim_end_matches('%');
            (
                format!(
                    "{}{}/{}{text}",
                    figure(number, share_colour),
                    fg(DIM),
                    fg(colour)
                ),
                text_width(number) + 1 + text_width(text),
            )
        }
        None => (figure(share, share_colour), text_width(share)),
    };
    // Every share ends on one column, whatever it holds: `21%` over `25/29%` over `0/+25%`.
    let pad = share_columns().saturating_sub(share_cols);
    let share_end = share_end().max(1 + LABEL_COLS + 1 + 10 + 1 + share_cols);
    let used_cols = if detail.is_empty() {
        share_end
    } else {
        share_end + 2 + text_width(detail)
    };
    // The two columns before the detail are drawn only with a detail: the width reported above
    // does not count them, so a row with none (the CPU popup's) would overrun its frame by two
    // and wrap its right border onto the next line.
    let detail_text = if detail.is_empty() {
        String::new()
    } else {
        format!("  {}{RESET}", figure(detail, RESET_TIME))
    };
    (
        format!(
            " {}{label:<LABEL_COLS$}{RESET} {blocks}{RESET} {}{BOLD}{share}{RESET}{detail_text}",
            fg(DIM),
            " ".repeat(pad),
        ),
        used_cols.min(width),
    )
}

/// Whether the pane is wide enough for the wide grid: a share column that holds a share set
/// against a second figure (`25/29%`, `0/+100%`), and after it the week's reset (`07:00 Fri`).
/// The 36 columns of a session started from the old layout are enough: only a longer detail
/// (`12-20 03:01`) loses its last word there. A narrower pane keeps the old grid, plain shares.
static WIDE: AtomicBool = AtomicBool::new(false);

/// The least width for the wide grid: its detail column and a nine-column detail.
const WIDE_WIDTH: usize = 1 + LABEL_COLS + 1 + 10 + 1 + 7 + 2 + 9;

/// The columns of a bar's share.
fn share_columns() -> usize {
    if WIDE.load(Ordering::Relaxed) {
        7
    } else {
        4
    }
}

/// Where a bar's share ends (leading space, label, space, ten blocks, space, the share).
fn share_end() -> usize {
    1 + LABEL_COLS + 1 + 10 + 1 + share_columns()
}

/// The column where a bar line's detail text starts (`4h 55m`, `07:00`): two after the share.
fn detail_col() -> usize {
    share_end() + 2
}

/// A line under a bar: the label, then `when` ending on the bar lines' share column (the edge of
/// `103%`) and `detail` starting on their detail column (`10.3/10G`), so both read down the same
/// edges as the bars above. One colour for both texts.
fn edge_aligned_line(
    label: &str,
    when: &str,
    detail: &str,
    colour: (u8, u8, u8),
    width: usize,
) -> (String, usize) {
    let left_cols = 1 + LABEL_COLS;
    let pad = share_end()
        .saturating_sub(left_cols + text_width(when))
        .max(1);
    let gap = detail_col()
        .saturating_sub(left_cols + pad + text_width(when))
        .max(1);
    // A detail too long for the pane loses its last words (the hour of `12-20 03:01`) instead of
    // wrapping onto the next line.
    let mut detail = detail;
    while left_cols + pad + text_width(when) + gap + text_width(detail) > width {
        match detail.rsplit_once(' ') {
            Some((kept, _)) => detail = kept,
            None => break,
        }
    }
    let used = left_cols + pad + text_width(when) + gap + text_width(detail);
    (
        format!(
            " {}{label:<LABEL_COLS$}{RESET}{}{}{when}{}{detail}{RESET}",
            fg(DIM),
            " ".repeat(pad),
            fg(colour),
            " ".repeat(gap),
        ),
        used.min(width),
    )
}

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
    let gap = detail_col().saturating_sub(left_cols).max(2);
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
    // The share column ends here: margin, a label of twelve (the longest is `sonnet 5.5`), share.
    // Narrower than the popup, so no row fills it to the frame.
    const SHARE_END: usize = 1 + 12 + 4;
    const FIELD: usize = 5;
    // OUT is the last column and left-aligned: no padding after it, so each row is as wide as
    // its own OUT.
    let used = |out: &str| (SHARE_END + 2 + FIELD + 1 + text_width(out)).min(width);
    let header = (
        format!(
            "{}{BOLD}{}{:<FIELD$}{RESET} {}{BOLD}{}{RESET}",
            " ".repeat(SHARE_END + 2),
            fg(AGE),
            "IN",
            fg(GREEN),
            "OUT",
        ),
        used("OUT"),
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
                figure(&tokens_label(row.output), GREEN),
                w = SHARE_END - 5,
            ),
            used(&tokens_label(row.output)),
        )
    });
    std::iter::once(header).chain(rows).collect()
}

/// The usage popup: the breakdown table in a frame with the section's title, drawn over the
/// column above the usage rows, so it reads as a window laid over what is under it.
fn popup_box(breakdown: &Breakdown, title: &str, width: usize) -> Vec<(String, usize)> {
    framed(
        title,
        breakdown_lines(breakdown, width.saturating_sub(2)),
        width,
    )
}

/// Rows in a frame with the title in its top edge, each padded to the frame's width.
fn framed(title: &str, rows: Vec<(String, usize)>, width: usize) -> Vec<(String, usize)> {
    let inner = width.saturating_sub(2);
    let frame = |text: String| format!("{}{text}{RESET}", fg(RESET_TIME));
    let head = format!("─ {title} ");
    let fill = inner.saturating_sub(text_width(&head));
    let mut lines = vec![(frame(format!("┌{head}{}┐", "─".repeat(fill))), width)];
    for (text, used) in rows {
        lines.push((
            format!(
                "{}│{RESET}{text}{}{}│{RESET}",
                fg(RESET_TIME),
                " ".repeat(inner.saturating_sub(used)),
                fg(RESET_TIME),
            ),
            width,
        ));
    }
    lines.push((frame(format!("└{}┘", "─".repeat(inner))), width));
    lines
}

/// A figure with its label on the left and the figure ending on the bars' share column.
fn rate_line(label: &str, rate: &str, width: usize) -> (String, usize) {
    let pad = share_end()
        .saturating_sub(1 + text_width(label) + text_width(rate))
        .max(1);
    let used = 1 + text_width(label) + pad + text_width(rate);
    (
        format!(
            " {}{label}{RESET}{}{BOLD}{}{RESET}",
            fg(DIM),
            " ".repeat(pad),
            figure(rate, TAB),
        ),
        used.min(width),
    )
}

/// What is left and what was spent, on the columns of the bars above: what is left ends where
/// their shares end (under `12%`), what was spent starts where their figures start (under `2/7`).
fn balance_line(
    left: &str,
    left_colour: (u8, u8, u8),
    spent: &str,
    width: usize,
) -> (String, usize) {
    let left_cols = 1 + LABEL_COLS;
    let pad = share_end()
        .saturating_sub(left_cols + text_width(left))
        .max(1);
    let gap = detail_col()
        .saturating_sub(left_cols + pad + text_width(left))
        .max(1);
    let used = left_cols + pad + text_width(left) + gap + text_width(spent);
    (
        format!(
            " {}{:<LABEL_COLS$}{RESET}{}{BOLD}{}{RESET}{}{}{RESET}",
            fg(DIM),
            "left",
            " ".repeat(pad),
            figure(left, left_colour),
            " ".repeat(gap),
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
    /// The Perplexity plan and credits as last read.
    perplexity: Option<PerplexityUsage>,
    perplexity_file: String,
    /// The backup bucket's use against its cap as last read.
    backup: Option<BackupBucket>,
    /// The copy of the backup on the workstation, from the same file.
    mirror: Option<MirrorBackup>,
    backup_file: String,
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
    /// The second Argos's pass started, while one runs: it has no tab to show it.
    argos_since: Option<u64>,
    /// The popup that is up, if any, and when the mouse last moved on it (milliseconds).
    popup: Option<Popup>,
    popup_seen_ms: u64,
    /// Whether the popup's own timer is in flight (timers cannot be cancelled).
    popup_tick_armed: bool,
    /// The machine's per-CPU and disk counters as last read, and the rates between the last two.
    detail: Option<Detail>,
    rates: Option<Rates>,
    /// The minute (since the epoch) the last timer tick drew: ages change once a minute.
    drawn_minute: u64,
}

/// What a click on a line of the sidebar does.
#[derive(Clone, Debug, Default)]
enum Target {
    #[default]
    Nothing,
    Session(String),
    Agent(usize),
    /// The rows a popup opens from, and that popup drawn over the column: hovering or clicking
    /// them keeps it up.
    Popup(Popup),
}

/// The popups: where this week's Claude usage went, and the machine's CPUs and disks.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Popup {
    Usage,
    System,
}

register_plugin!(Sidebar);

impl ZellijPlugin for Sidebar {
    fn load(&mut self, configuration: BTreeMap<String, String>) {
        self.host_label = configuration.get("host_label").cloned().unwrap_or_default();
        // Fixed English, like system_title below: a layout cannot change them in a running plugin.
        self.now_label = "now".to_owned();
        self.usage_file = configuration.get("usage_file").cloned().unwrap_or_default();
        self.extra_file = configuration.get("extra_file").cloned().unwrap_or_default();
        self.openrouter_file = configuration
            .get("openrouter_file")
            .cloned()
            .unwrap_or_default();
        self.perplexity_file = configuration
            .get("perplexity_file")
            .cloned()
            .unwrap_or_default();
        self.backup_file = configuration
            .get("backup_file")
            .cloned()
            .unwrap_or_default();
        self.usage_title = configuration
            .get("usage_title")
            .cloned()
            .unwrap_or_else(|| "claude".to_owned());
        // Fixed English, not read from the layout: a running plugin can only be reloaded with the
        // configuration it started with, so a layout that still names these would keep the
        // old Spanish words in every session.
        self.system_title = "system".to_owned();
        self.slow_label = "slow".to_owned();
        self.day_names = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"].map(str::to_owned);
        request_permission(&[
            PermissionType::ReadApplicationState,
            PermissionType::ChangeApplicationState,
            PermissionType::RunCommands,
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

    fn update(&mut self, event: Event) -> bool {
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
                let focus_changed = focused != self.focused;
                self.focused = focused;
                self.panes = panes;
                self.refresh() || focus_changed
            }
            Event::GlobalAttentionUpdate(global) => {
                self.global = global;
                self.refresh()
            }
            Event::Timer(secs) if (secs - POPUP_TICK_SECS).abs() < 1e-6 => self.popup_tick(),
            Event::Timer(_) => {
                self.timer_armed = false;
                self.frame = (self.frame + 1) % SPINNER.len();
                self.read_usage();
                self.read_system();
                self.arm_timer();
                // Redraw only for what a tick itself changes: the spinner while an agent
                // works, and the ages and times left, which read in whole minutes. What a
                // read brings is redrawn when its result differs.
                let minute = now_ms() / 60_000;
                let minute_changed = minute != self.drawn_minute;
                self.drawn_minute = minute;
                minute_changed || self.rows.iter().any(|a| a.state == State::Working)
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
                let breakdown = parse_breakdown(&String::from_utf8_lossy(&stdout));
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
            Event::RunCommandResult(_, stdout, _, context)
                if context.contains_key("perplexity") =>
            {
                let usage = parse_perplexity(&String::from_utf8_lossy(&stdout));
                let changed = usage != self.perplexity;
                self.perplexity = usage;
                changed
            }
            Event::RunCommandResult(_, stdout, _, context) if context.contains_key("backup") => {
                let text = String::from_utf8_lossy(&stdout);
                let backup = parse_backup(&text);
                let mirror = parse_mirror_backup(&text);
                let changed = backup != self.backup || mirror != self.mirror;
                self.backup = backup;
                self.mirror = mirror;
                changed
            }
            Event::RunCommandResult(_, stdout, _, context) if context.contains_key("children") => {
                let children = parse_child_records(&String::from_utf8_lossy(&stdout));
                let changed = children != self.children;
                self.children = children;
                changed && self.refresh()
            }
            Event::RunCommandResult(_, stdout, _, context) if context.contains_key("argos") => {
                let since = parse_argos(&String::from_utf8_lossy(&stdout));
                let changed = since != self.argos_since;
                self.argos_since = since;
                changed
            }
            Event::RunCommandResult(_, stdout, _, context) if context.contains_key("system") => {
                let text = String::from_utf8_lossy(&stdout);
                let system = parse_system(&text);
                let mut changed = system != self.system;
                self.system = system;
                // The counters since boot: the rates are what changed since the last reading.
                if let Some(detail) = parse_detail(&text) {
                    let rates = self
                        .detail
                        .as_ref()
                        .and_then(|before| detail_rates(before, &detail));
                    if rates.is_some() {
                        changed |= self.popup == Some(Popup::System) && rates != self.rates;
                        self.rates = rates;
                    }
                    self.detail = Some(detail);
                }
                changed
            }
            Event::Key(key) => self.on_key(key),
            Event::Mouse(Mouse::LeftClick(line, _)) => {
                let target = self.targets.get(line.max(0) as usize).cloned();
                let on_popup = matches!(target, Some(Target::Popup(_)));
                match target {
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
                    Some(Target::Popup(kind)) => {
                        self.show_popup(kind);
                    }
                    _ => {}
                }
                if !on_popup {
                    self.popup = None;
                }
                true
            }
            // Hover is sent when the mouse moves: on a popup's rows it keeps that popup up for as
            // long as the mouse rests there, anywhere else in the sidebar it takes it down.
            Event::Mouse(Mouse::Hover(line, _)) => match self.targets.get(line.max(0) as usize) {
                Some(&Target::Popup(kind)) => self.show_popup(kind),
                _ => self.popup.take().is_some(),
            },
            Event::Mouse(Mouse::ScrollDown(_)) => self.move_selection(1),
            Event::Mouse(Mouse::ScrollUp(_)) => self.move_selection(-1),
            _ => false,
        }
    }

    fn render(&mut self, rows: usize, cols: usize) {
        self.rows = self.ordered_agents();
        if self.selected >= self.rows.len() {
            self.selected = self.rows.len().saturating_sub(1);
        }
        // The last column is the edge line between the sidebar and the terminals.
        let width = cols.saturating_sub(1);
        WIDE.store(width >= WIDE_WIDTH, Ordering::Relaxed);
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
        let (usage, usage_rows, system_rows) = self.bottom_lines(width);
        if !usage.is_empty() && rows > usage.len() {
            let room = rows - usage.len();
            lines.truncate(room);
            targets.truncate(room);
            lines.resize(room, (String::new(), 0));
            targets.resize(room, Target::Nothing);
            targets.extend((0..usage.len()).map(|i| {
                if usage_rows.contains(&i) {
                    Target::Popup(Popup::Usage)
                } else if system_rows.contains(&i) {
                    Target::Popup(Popup::System)
                } else {
                    Target::Nothing
                }
            }));
            lines.extend(usage);
            // The popup: a framed box over what is above its rows, ending on the line right above
            // them: the usage table above the whole bottom block, the machine's CPUs and disks
            // above the machine's own rows (so the mouse moving up from those rows lands on it).
            let now = (now_ms() / 1000) as i64;
            let popup = match self.popup {
                Some(Popup::Usage) => self
                    .breakdown
                    .as_ref()
                    .filter(|b| now - b.at < BREAKDOWN_STALE_SECS)
                    .map(|table| (popup_box(table, &self.usage_title, width), room)),
                Some(Popup::System) => self.system_popup(width, room + system_rows.start),
                None => None,
            };
            if let Some((boxed, bottom)) = popup {
                if let Some(top) = bottom.checked_sub(boxed.len()) {
                    for (i, line) in boxed.into_iter().enumerate() {
                        lines[top + i] = line;
                        targets[top + i] = Target::Popup(self.popup.unwrap_or(Popup::Usage));
                    }
                }
            }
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

    /// The machine's popup: every CPU's busy share as it is now, and what the disks read and
    /// write per second, in a frame ending on line `bottom`. The cores that do not fit above
    /// it are counted in a last row. None before two readings exist to take a rate from.
    fn system_popup(&self, width: usize, bottom: usize) -> Option<(Vec<(String, usize)>, usize)> {
        let inner = width.saturating_sub(2);
        let mut rows: Vec<(String, usize)> = vec![];
        match &self.rates {
            None => rows.push((format!(" {}reading…{RESET}", fg(DIM)), 9)),
            Some(rates) => {
                // The frame's two edges, and for the disks a gap and two rows.
                let fixed = 2
                    + if rates.disk.is_some() { 3 } else { 0 }
                    + usize::from(rates.busy.is_some());
                let room = bottom.saturating_sub(fixed);
                let shown = if rates.cpus.len() <= room {
                    rates.cpus.len()
                } else {
                    room.saturating_sub(1)
                };
                for (i, busy) in rates.cpus.iter().take(shown).enumerate() {
                    rows.push(bar_line(
                        &format!("c{i}"),
                        *busy,
                        &format!("{busy:.0}%"),
                        "",
                        inner,
                    ));
                }
                if shown < rates.cpus.len() {
                    let more = format!("+{} more", rates.cpus.len() - shown);
                    rows.push((format!(" {}{more}{RESET}", fg(DIM)), 1 + text_width(&more)));
                }
                if let Some((read, written)) = rates.disk {
                    rows.push((String::new(), 0));
                    if let Some(busy) = rates.busy {
                        rows.push(bar_line("disk", busy, &format!("{busy:.0}%"), "", inner));
                    }
                    rows.push(rate_line("disk read", &rate_label(read), inner));
                    rows.push(rate_line("disk write", &rate_label(written), inner));
                }
            }
        }
        Some((framed(&self.system_title, rows, width), bottom))
    }

    /// The mouse is on a popup's rows or on the popup: it stays up while the mouse stays there.
    /// Whether it has to be drawn (it just came up, or another one was up).
    fn show_popup(&mut self, kind: Popup) -> bool {
        let changed = self.popup != Some(kind);
        self.popup = Some(kind);
        self.popup_seen_ms = now_ms();
        if changed && kind == Popup::System {
            self.read_system_now();
        }
        if !self.popup_tick_armed {
            set_timeout(POPUP_TICK_SECS);
            self.popup_tick_armed = true;
        }
        changed
    }

    /// The popup's timer: takes the popup down when the mouse has been silent for POPUP_IDLE_MS
    /// and, while the machine's is up, reads its figures again each second. Whether it went down.
    fn popup_tick(&mut self) -> bool {
        let Some(kind) = self.popup else {
            self.popup_tick_armed = false;
            return false;
        };
        if now_ms().saturating_sub(self.popup_seen_ms) > POPUP_IDLE_MS {
            self.popup = None;
            self.popup_tick_armed = false;
            return true;
        }
        if kind == Popup::System {
            self.read_system_now();
        }
        set_timeout(POPUP_TICK_SECS);
        false
    }

    /// Reads the machine's figures now, whatever the last reading was.
    fn read_system_now(&mut self) {
        self.system_read_ms = now_ms();
        run_command(
            &["sh", "-c", SYSTEM_SCRIPT],
            BTreeMap::from([("system".to_owned(), String::new())]),
        );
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
        run_command(
            &[
                "sh",
                "-c",
                r#"cat "${1:-$HOME/.claude/cache/perplexity-usage.json}" 2>/dev/null"#,
                "sh",
                &self.perplexity_file,
            ],
            BTreeMap::from([("perplexity".to_owned(), String::new())]),
        );
        run_command(
            &[
                "sh",
                "-c",
                r#"cat "${1:-$HOME/.claude/cache/backup-bucket.json}" 2>/dev/null"#,
                "sh",
                &self.backup_file,
            ],
            BTreeMap::from([("backup".to_owned(), String::new())]),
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
        run_command(
            &["sh", "-c", ARGOS_SCRIPT],
            BTreeMap::from([("argos".to_owned(), String::new())]),
        );
    }

    /// The bottom of the sidebar: a rule, then Claude's usage and the machine, each a title
    /// right above its bars and a blank line after them. Empty while neither has been read.
    fn bottom_lines(
        &self,
        width: usize,
    ) -> (
        Vec<(String, usize)>,
        std::ops::Range<usize>,
        std::ops::Range<usize>,
    ) {
        let mut lines = vec![];
        let mut usage_rows = 0..0;
        let mut system_rows = 0..0;
        let now = (now_ms() / 1000) as i64;
        let extra = self
            .extra
            .as_ref()
            .filter(|extra| now - extra.at < EXTRA_STALE_SECS);
        if self.usage.is_some() || extra.is_some() {
            let usage_start = lines.len();
            lines.push(section_title(&self.usage_title, None, width));
            let usage = self.usage.unwrap_or_default();
            let daily = self
                .breakdown
                .as_ref()
                .filter(|b| now - b.at < BREAKDOWN_STALE_SECS)
                .and_then(|b| b.daily);
            // Where an even pace puts the week by the start of today, and what of it is unspent.
            let week_used = usage
                .seven_day
                .filter(|limit| limit.resets_at > now)
                .map(|limit| limit.used);
            let pace = daily.zip(week_used).map(|(d, _)| week_pace(d.day));
            let spare = daily
                .zip(week_used)
                .map(|(d, used)| spare_share(used, d.day))
                .filter(|spare| *spare >= 0.5);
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
                // The week is set against the even pace it is measured by (`25/29%`), which is
                // green while the week is under it.
                match pace.filter(|_| label == "7d" && current) {
                    Some(pace) => {
                        let target = format!("{pace:.0}%");
                        let colour = if used < pace { GREEN } else { DIM };
                        lines.push(paced_bar_line(
                            label,
                            used,
                            &share,
                            &reset,
                            Some((&target, colour)),
                            width,
                        ));
                    }
                    None => lines.push(bar_line(label, used, &share, &reset, width)),
                }
            }
            // Today's share of the week: the seven-day limit divided evenly, as a pace. It goes
            // past 100% (full bar, red) and never blocks anything. What earlier days left unspent
            // follows in green, in the same unit (`0/+32%` is a third of a day's share to spare),
            // shrinks as it is spent and is gone once the day's own share starts to count.
            if let Some(daily) = daily {
                let share = format!("{:.0}%", daily.pct);
                let detail = format!("{}/7{}", daily.day, if daily.partial { " ~" } else { "" });
                let bonus = spare.map(|spare| format!("+{spare:.0}%"));
                lines.push(paced_bar_line(
                    "1d",
                    daily.pct,
                    &share,
                    &detail,
                    bonus.as_deref().map(|text| (text, GREEN)),
                    width,
                ));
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
            // The table of where the week went is not drawn here: a popup over the column shows it
            // while the mouse is on these rows.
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
        let perplexity = self
            .perplexity
            .as_ref()
            .filter(|usage| now - usage.at < EXTRA_STALE_SECS);
        if let Some(usage) = perplexity {
            let title = format!("perplexity {}", usage.plan);
            lines.push(section_title(title.trim_end(), None, width));
            if let Some((used, resets_at)) = usage.week {
                // A week that has already reset shows no share until the fetcher reads the new one.
                let (used, share) = if now < resets_at {
                    (used, format!("{used:.0}%"))
                } else {
                    (0.0, "--%".to_owned())
                };
                let reset = reset_label(resets_at, now, self.utc_offset, &self.day_names);
                lines.push(bar_line("7d", used, &share, &reset, width));
            }
            if let Some(credits) = &usage.credits {
                lines.push(balance_line(
                    &thousands(credits.left),
                    left_colour(Some(credits.left), PERPLEXITY_LOW_CREDITS),
                    &format!("of {}", thousands(credits.granted)),
                    width,
                ));
                if let Some(ends_at) = credits.ends_at {
                    let ends = short_stamp(ends_at, self.utc_offset);
                    lines.push(edge_aligned_line("ends", "", &ends, DIM, width));
                }
            }
            lines.push((String::new(), 0));
        }
        if let Some(backup) = &self.backup {
            // Never hidden for being old: a bucket nobody can read any more is the case this
            // section exists to show, so an old reading is flagged in red instead.
            let old_hours = (now - backup.at) / 3600;
            let warning =
                (old_hours >= BACKUP_STALE_HOURS).then(|| (format!("⚠ {old_hours}h"), RED));
            lines.push(section_title("backblaze backup", warning, width));
            let share = format!("{:.0}%", backup.share().min(999.0));
            lines.push(bar_line(
                "used",
                backup.share(),
                &share,
                &backup.detail(),
                width,
            ));
            // The newest backup the bucket holds: when, and its snapshot id. Red once it is older
            // than a nightly run plus a day's slack, or when the bucket holds none at all.
            let (when, id, colour) = match &backup.last {
                Some((at, id)) => (
                    short_stamp(*at, self.utc_offset),
                    id.as_str(),
                    if now - at > BACKUP_LAST_SECS {
                        RED_DIM
                    } else {
                        DIM
                    },
                ),
                None => ("none".to_owned(), "", RED_DIM),
            };
            lines.push(edge_aligned_line("last", id, &when, colour, width));
            lines.push((String::new(), 0));
        }
        if let Some(mirror) = &self.mirror {
            // The copy on the workstation: when its last run succeeded and the newest snapshot's
            // id, then the repository's size. Red once the last run is older than a nightly run
            // plus a day's slack (the workstation may simply have been off).
            lines.push(section_title("wsl backup", None, width));
            let colour = if now - mirror.last_at > BACKUP_LAST_SECS {
                RED_DIM
            } else {
                DIM
            };
            lines.push(edge_aligned_line(
                "last",
                mirror.id.as_deref().unwrap_or(""),
                &short_stamp(mirror.last_at, self.utc_offset),
                colour,
                width,
            ));
            if let Some(size) = mirror.size {
                lines.push(edge_aligned_line("size", "", &size_label(size), DIM, width));
            }
            lines.push((String::new(), 0));
        }
        if let Some(since) = self.argos_since {
            // A run with no tab: a title with how long the pass has been going.
            let elapsed = age(now_ms(), since * 1000, &self.now_label);
            lines.push(section_title(
                "argos",
                Some((format!("● {elapsed}"), AMBER)),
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
            let system_start = lines.len();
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
            system_rows = system_start..lines.len();
            lines.push((String::new(), 0));
        }
        if !lines.is_empty() {
            let rule = format!("{}{}{RESET}", fg(EDGE_COLOUR), "─".repeat(width));
            lines.insert(0, (rule, width));
            // The rule went in above everything.
            usage_rows = usage_rows.start + 1..usage_rows.end + 1;
            system_rows = system_rows.start + 1..system_rows.end + 1;
        }
        (lines, usage_rows, system_rows)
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A line as the terminal shows it: without the colour sequences.
    fn plain(line: &str) -> String {
        let mut out = String::new();
        let mut chars = line.chars();
        while let Some(c) = chars.next() {
            if c == '\u{1b}' {
                for c in chars.by_ref() {
                    if c == 'm' {
                        break;
                    }
                }
            } else {
                out.push(c);
            }
        }
        out
    }

    #[test]
    fn shares_end_on_one_column_and_details_start_on_one() {
        // The sidebar is 39 columns, the last one its edge line.
        let width = 38;
        WIDE.store(width >= WIDE_WIDTH, Ordering::Relaxed);
        let lines = [
            bar_line("5h", 21.0, "21%", "1h 34m", width),
            paced_bar_line("7d", 25.0, "25%", "07:00 Fri", Some(("29%", GREEN)), width),
            paced_bar_line("1d", 0.0, "0%", "3/7", Some(("+25%", GREEN)), width),
            paced_bar_line("1d", 0.0, "0%", "5/7", Some(("+100%", GREEN)), width),
            bar_line("1d", 130.0, "130%", "3/7", width),
            edge_aligned_line("last", "4ca20d0f", "12-20 03:01", DIM, width),
            balance_line("$1.21", RED, "$48.79", width),
        ];
        let shown: Vec<String> = lines.iter().map(|(line, _)| plain(line)).collect();
        println!("{}", shown.join("\n"));
        assert_eq!(shown[1], " 7d   ▮▮▮▮▮▮▮▮▮▮  25/29%  07:00 Fri");
        assert_eq!(shown[2], " 1d   ▮▮▮▮▮▮▮▮▮▮  0/+25%  3/7");
        for ((_, cols), text) in lines.iter().zip(&shown) {
            let chars: Vec<char> = text.chars().collect();
            assert_eq!(*cols, text_width(text));
            assert!(*cols <= width, "{text}");
            // The share ends on its column, two spaces follow, and the detail starts on its own.
            assert_ne!(chars[share_end() - 1], ' ', "{text}");
            assert_eq!(
                (chars[share_end()], chars[share_end() + 1]),
                (' ', ' '),
                "{text}"
            );
            assert_ne!(chars[detail_col()], ' ', "{text}");
        }
        // A pane of the old width keeps the same grid; only the long detail loses its hour.
        let narrow = 35;
        WIDE.store(narrow >= WIDE_WIDTH, Ordering::Relaxed);
        let (week, _) =
            paced_bar_line("7d", 25.0, "25%", "07:00 Fri", Some(("29%", GREEN)), narrow);
        assert_eq!(plain(&week), " 7d   ▮▮▮▮▮▮▮▮▮▮  25/29%  07:00 Fri");
        assert_eq!(text_width(&plain(&week)), narrow);
        let (last, cols) = edge_aligned_line("last", "4ca20d0f", "12-20 03:01", DIM, narrow);
        assert_eq!(plain(&last), " last           4ca20d0f  12-20");
        assert!(cols <= narrow);
    }

    #[test]
    fn a_row_without_a_detail_is_as_wide_as_it_says() {
        // The CPU popup's rows have no detail. Their reported width pads them to the frame, so a
        // row wider than it says overruns the frame and wraps its right border (2026-12-20).
        for width in [34, 36, 38] {
            WIDE.store(width >= WIDE_WIDTH, Ordering::Relaxed);
            let (line, cols) = bar_line("c0", 11.0, "11%", "", width);
            let text = plain(&line);
            assert_eq!(cols, text_width(&text), "{text}");
            assert!(cols <= width, "{text}");
        }
    }
}
