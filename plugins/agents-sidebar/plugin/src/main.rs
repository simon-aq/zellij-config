//! agents-sidebar: a Zellij plugin that lists every coding agent with what it needs from you.
//!
//! One row per agent: a state icon (a spinner while it works), `session · tab` centred, and how
//! long ago it last changed, right-aligned. Rows that need you come first. Click a row, or
//! focus the sidebar and press Enter, to jump to that agent, in whatever session it runs.
//!
//! Where the rows come from (Zellij 0.46):
//! - the current session: every pane whose program reports its state through OSC 7501
//!   (Claude Code does, with no setup), idle agents included;
//! - other sessions: the panes Zellij's attention inbox tracks there (needs you, failed,
//!   working, done). Zellij does not share idle state across sessions.
//!
//! Configuration (in the layout, all optional):
//!   now_label "now"   text for "changed less than a minute ago"

use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use agents_core::{age, layout_row, sort, Agent, State, ICON_COLS, SPINNER};
use zellij_tile::prelude::*;

/// Seconds between redraws while an agent works (spinner) and while none does (ages).
const SPIN_SECS: f64 = 0.15;
const IDLE_SECS: f64 = 20.0;
/// Rows above the first agent: the header and a blank line.
const HEADER_ROWS: usize = 2;

// Catppuccin Mocha, the theme of this configuration.
const DIM: (u8, u8, u8) = (108, 112, 134);
const SESSION: (u8, u8, u8) = (127, 200, 248);
const TAB: (u8, u8, u8) = (255, 255, 255);
const AGE: (u8, u8, u8) = (255, 209, 102);
const SELECTED_BG: (u8, u8, u8) = (49, 50, 68);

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
    session: Option<String>,
    tabs: Vec<TabInfo>,
    panes: PaneManifest,
    global: GlobalAttention,
    /// Rows as last drawn, so a click or Enter knows which agent it means.
    rows: Vec<Agent>,
    selected: usize,
    /// Whether this sidebar has the focus: the selected row is only highlighted then.
    focused: bool,
    plugin_id: Option<u32>,
    frame: usize,
    timer_armed: bool,
}

register_plugin!(Sidebar);

impl ZellijPlugin for Sidebar {
    fn load(&mut self, configuration: BTreeMap<String, String>) {
        self.now_label = configuration
            .get("now_label")
            .cloned()
            .unwrap_or_else(|| "now".to_owned());
        request_permission(&[
            PermissionType::ReadApplicationState,
            PermissionType::ChangeApplicationState,
        ]);
        subscribe(&[
            EventType::PermissionRequestResult,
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
                self.arm_timer();
                true
            }
            Event::Key(key) => self.on_key(key),
            Event::Mouse(Mouse::LeftClick(line, _)) => {
                let index = line as usize;
                if line >= HEADER_ROWS as isize && index - HEADER_ROWS < self.rows.len() {
                    self.selected = index - HEADER_ROWS;
                    self.jump();
                }
                true
            }
            Event::Mouse(Mouse::ScrollDown(_)) => self.move_selection(1),
            Event::Mouse(Mouse::ScrollUp(_)) => self.move_selection(-1),
            _ => false,
        }
    }

    fn render(&mut self, rows: usize, cols: usize) {
        self.rows = self.agents();
        if self.selected >= self.rows.len() {
            self.selected = self.rows.len().saturating_sub(1);
        }

        let needs_you = self
            .rows
            .iter()
            .filter(|a| a.state == State::NeedsYou)
            .count();
        let title = "agents";
        let count = if needs_you > 0 {
            format!("● {needs_you}")
        } else {
            self.rows.len().to_string()
        };
        let count_colour = if needs_you > 0 {
            state_colour(State::NeedsYou)
        } else {
            DIM
        };
        let gap = cols.saturating_sub(1 + title.len() + count.chars().count() + 1);
        println!(
            " {}{title}{RESET}{}{}{BOLD}{count}{RESET} ",
            fg(DIM),
            " ".repeat(gap),
            fg(count_colour)
        );
        println!();

        if !self.permitted {
            println!(" {}waiting for permission{RESET}", fg(DIM));
            return;
        }
        if self.rows.is_empty() {
            println!(" {}no agents yet{RESET}", fg(DIM));
            return;
        }

        let now = now_ms();
        let width = cols.saturating_sub(1);
        for (i, agent) in self
            .rows
            .iter()
            .take(rows.saturating_sub(HEADER_ROWS))
            .enumerate()
        {
            let row = layout_row(
                &agent.session,
                &agent.tab,
                &age(now, agent.changed_ms, &self.now_label),
                width,
            );
            let icon = if agent.state == State::Working {
                SPINNER[self.frame]
            } else {
                agent.state.icon()
            };
            let background = if self.focused && i == self.selected {
                bg(SELECTED_BG)
            } else {
                String::new()
            };
            // Every segment re-applies the background, because RESET clears it.
            println!(
                "{background} {}{BOLD}{icon}{RESET}{background}{}{}{BOLD}{}{RESET}{background}{}{sep}{RESET}{background}{}{BOLD}{}{RESET}{background}{}{}{}{BOLD}{}{RESET}",
                fg(state_colour(agent.state)),
                " ".repeat(ICON_COLS - 1 + row.left_pad),
                fg(SESSION),
                row.session,
                fg(DIM),
                fg(TAB),
                row.tab,
                " ".repeat(row.right_pad),
                " ".repeat(row.age_pad.saturating_sub(1)),
                fg(AGE),
                row.age,
                sep = row.separator(),
            );
        }
    }
}

impl Sidebar {
    /// Every agent to show, in row order.
    fn agents(&self) -> Vec<Agent> {
        let current = self
            .session
            .clone()
            .unwrap_or_else(|| self.global.current_session.clone());
        let mut agents = vec![];

        // The current session: every pane whose program reports a state, idle included.
        for (tab_position, panes) in &self.panes.panes {
            let tab_name = self
                .tabs
                .iter()
                .find(|t| t.position == *tab_position)
                .map(|t| t.name.clone())
                .unwrap_or_default();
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
                    pane_id: pane.id,
                    state,
                    changed_ms: record.updated_ms,
                    is_current_session: true,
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
                pane_id,
                state,
                changed_ms: item.item.attention.changed_ms,
                is_current_session: false,
            });
        }

        sort(&mut agents);
        agents
    }

    /// Redraw only when the rows changed.
    fn refresh(&mut self) -> bool {
        let rows = self.agents();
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
        set_timeout(if working { SPIN_SECS } else { IDLE_SECS });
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
