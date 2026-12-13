//! What the agents sidebar shows, with no Zellij types: the state of each agent, the order of
//! the rows, how long ago each agent last changed, and how a row is laid out in a given width.
//! Kept apart from the plugin so it can be tested on the host with `cargo test -p agents-core`.

use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// What an agent needs from you. The order of the variants is the order of the rows:
/// whatever needs you comes first, an agent at rest comes last.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum State {
    NeedsYou,
    Failed,
    Working,
    Done,
    Idle,
}

impl State {
    /// From the state an agent reports through OSC 7501 (`state=blocked`, `state=working`...).
    pub fn from_program_state(name: &str) -> Option<State> {
        match name {
            "blocked" => Some(State::NeedsYou),
            "error" => Some(State::Failed),
            "working" => Some(State::Working),
            "done" => Some(State::Done),
            "idle" => Some(State::Idle),
            _ => None,
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            State::NeedsYou => "●",
            State::Failed => "✗",
            State::Working => "◐",
            State::Done => "✓",
            State::Idle => "○",
        }
    }
}

/// Frames of the spinner drawn in place of the icon while an agent works.
pub const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

/// One coding agent, wherever it runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Agent {
    pub session: String,
    pub tab: String,
    /// Position of the tab in its session, when known (it is for the current session).
    pub tab_position: Option<usize>,
    pub pane_id: u32,
    pub state: State,
    /// When the agent last reported or changed state, in milliseconds since the Unix epoch.
    pub changed_ms: u64,
    pub is_current_session: bool,
}

/// Rows in priority order: by state (needs you first), then the most recent change first,
/// then by name so the order never flickers between two equal rows.
pub fn sort(agents: &mut [Agent]) {
    agents.sort_by(|a, b| {
        a.state
            .cmp(&b.state)
            .then(b.changed_ms.cmp(&a.changed_ms))
            .then(a.session.cmp(&b.session))
            .then(a.tab.cmp(&b.tab))
            .then(a.pane_id.cmp(&b.pane_id))
    });
}

/// How long ago `then_ms` was, in the fewest characters: `now`, `7m`, `3h`, `2d`.
/// `now_label` replaces "now" (for example "ahora").
pub fn age(now_ms: u64, then_ms: u64, now_label: &str) -> String {
    let secs = now_ms.saturating_sub(then_ms) / 1000;
    match secs {
        s if s < 60 => now_label.to_owned(),
        s if s < 3_600 => format!("{}m", s / 60),
        s if s < 86_400 => format!("{}h", s / 3_600),
        s => format!("{}d", s / 86_400),
    }
}

/// Cuts `text` to at most `max` columns, ending in "…" when it had to cut.
pub fn truncate(text: &str, max: usize) -> String {
    if text.width() <= max {
        return text.to_owned();
    }
    if max == 0 {
        return String::new();
    }
    let mut out = String::new();
    let mut used = 0;
    for c in text.chars() {
        let w = c.width().unwrap_or(0);
        if used + w > max - 1 {
            break;
        }
        out.push(c);
        used += w;
    }
    out.push('…');
    out
}

/// The pieces of one row, already cut to fit: the plugin only adds colours.
///
/// ```text
/// ● ·····session · tab·····   12m
/// ^ icon  ^ label, centred      ^ age, right-aligned
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowLayout {
    pub left_pad: usize,
    pub session: String,
    pub tab: String,
    pub right_pad: usize,
    pub age_pad: usize,
    pub age: String,
}

/// Columns taken by the icon and the space after it.
pub const ICON_COLS: usize = 2;
/// Columns kept for the age on the right: "now", "59m", "23h", "99d".
pub const AGE_COLS: usize = 4;
const SEPARATOR: &str = " · ";

/// Lays out `session · tab` centred between the icon and the age, in `width` columns.
/// The tab name is cut first, then the session name, so both stay readable.
pub fn layout_row(session: &str, tab: &str, age: &str, width: usize) -> RowLayout {
    let middle = width.saturating_sub(ICON_COLS + AGE_COLS + 1);
    let sep = SEPARATOR.width();
    let mut session = session.to_owned();
    let mut tab = tab.to_owned();
    if session.width() + sep + tab.width() > middle {
        let room_for_tab = middle.saturating_sub(session.width().min(middle / 2) + sep);
        tab = truncate(&tab, room_for_tab);
    }
    if session.width() + sep + tab.width() > middle {
        let room_for_session = middle.saturating_sub(sep + tab.width());
        session = truncate(&session, room_for_session);
    }
    let used = session.width() + sep + tab.width();
    let free = middle.saturating_sub(used);
    let left_pad = free / 2;
    let right_pad = free - left_pad;
    let age = truncate(age, AGE_COLS);
    let age_pad = AGE_COLS - age.width() + 1;
    RowLayout {
        left_pad,
        session,
        tab,
        right_pad,
        age_pad,
        age,
    }
}

impl RowLayout {
    /// Total width of the row once drawn, including the icon.
    pub fn width(&self) -> usize {
        ICON_COLS
            + self.left_pad
            + self.session.width()
            + SEPARATOR.width()
            + self.tab.width()
            + self.right_pad
            + self.age_pad
            + self.age.width()
    }

    pub fn separator(&self) -> &'static str {
        SEPARATOR
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(session: &str, tab: &str, state: State, changed_ms: u64) -> Agent {
        Agent {
            session: session.into(),
            tab: tab.into(),
            tab_position: None,
            pane_id: 0,
            state,
            changed_ms,
            is_current_session: false,
        }
    }

    #[test]
    fn program_states_map_to_what_the_agent_needs() {
        assert_eq!(State::from_program_state("blocked"), Some(State::NeedsYou));
        assert_eq!(State::from_program_state("error"), Some(State::Failed));
        assert_eq!(State::from_program_state("working"), Some(State::Working));
        assert_eq!(State::from_program_state("done"), Some(State::Done));
        assert_eq!(State::from_program_state("idle"), Some(State::Idle));
        assert_eq!(State::from_program_state("clear"), None);
    }

    #[test]
    fn rows_put_what_needs_you_first_then_the_most_recent() {
        let mut rows = vec![
            agent("core", "old-idle", State::Idle, 1_000),
            agent("work", "busy", State::Working, 5_000),
            agent("core", "asks", State::NeedsYou, 2_000),
            agent("core", "new-idle", State::Idle, 9_000),
            agent("side", "asks-later", State::NeedsYou, 3_000),
        ];
        sort(&mut rows);
        let tabs: Vec<&str> = rows.iter().map(|a| a.tab.as_str()).collect();
        assert_eq!(tabs, ["asks-later", "asks", "busy", "new-idle", "old-idle"]);
    }

    #[test]
    fn ages_use_the_fewest_characters() {
        let now = 100_000_000;
        assert_eq!(age(now, now - 59_000, "now"), "now");
        assert_eq!(age(now, now - 60_000, "now"), "1m");
        assert_eq!(age(now, now - 3_599_000, "now"), "59m");
        assert_eq!(age(now, now - 3_600_000, "now"), "1h");
        assert_eq!(age(now, now - 86_400_000, "now"), "1d");
        assert_eq!(
            age(now, now + 5_000, "ahora"),
            "ahora",
            "a clock skew is not a negative age"
        );
    }

    #[test]
    fn truncation_ends_in_an_ellipsis_and_respects_wide_characters() {
        assert_eq!(truncate("web-frontend", 20), "web-frontend");
        assert_eq!(truncate("web-frontend", 6), "web-f…");
        assert_eq!(truncate("日本語タブ", 5), "日本…");
        assert_eq!(truncate("abc", 0), "");
    }

    #[test]
    fn a_row_fills_the_width_exactly_with_the_label_centred() {
        for width in [30, 35, 38, 50] {
            let row = layout_row("core", "web-frontend", "12m", width);
            assert_eq!(row.width(), width, "width {width}");
            assert!(
                row.left_pad.abs_diff(row.right_pad) <= 1,
                "centred at width {width}"
            );
        }
    }

    #[test]
    fn a_long_tab_is_cut_before_the_session() {
        let row = layout_row("client", "a-very-long-tab-name-for-testing", "3h", 30);
        assert_eq!(row.session, "client");
        assert!(row.tab.ends_with('…'));
        assert_eq!(row.width(), 30);
    }

    #[test]
    fn the_age_is_right_aligned_in_its_own_columns() {
        let short = layout_row("core", "bash", "1m", 35);
        let long = layout_row("core", "bash", "23h", 35);
        assert_eq!(short.age_pad, long.age_pad + 1);
        assert_eq!(short.width(), long.width());
    }
}
