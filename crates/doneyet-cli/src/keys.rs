use std::io::IsTerminal;

use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use doneyet_app::LogToggle;
use doneyet_core::model::RepoRef;
use doneyet_core::ports::RefreshHint;
use doneyet_ux::LayoutSwitch;
use tokio_util::sync::CancellationToken;

type Switch = fn() -> std::io::Result<()>;

pub struct RawModeGuard {
    disable: Switch,
}

impl RawModeGuard {
    pub fn enable() -> Option<Self> {
        Self::enable_with(
            std::io::stdin().is_terminal(),
            crossterm::terminal::enable_raw_mode,
            crossterm::terminal::disable_raw_mode,
        )
    }

    pub fn enable_with(terminal: bool, enable: Switch, disable: Switch) -> Option<Self> {
        if terminal && enable().is_ok() {
            Some(Self { disable })
        } else {
            None
        }
    }
}

impl Drop for RawModeGuard {
    fn drop(&mut self) {
        let _ = (self.disable)();
    }
}

pub struct KeyContext {
    pub repo: RepoRef,
    pub cancel: CancellationToken,
    pub hints: tokio::sync::mpsc::UnboundedSender<RefreshHint>,
    pub logs: Option<LogToggle>,
    pub layout: Option<LayoutSwitch>,
    pub color: bool,
}

impl KeyContext {
    fn redraw(&self) {
        let _ = self.hints.send(RefreshHint {
            repo: self.repo.clone(),
            run_id: None,
        });
    }
}

pub fn hint(logs: bool, layout: bool, color: bool) -> String {
    let mut keys = vec![('q', "quit"), ('r', "refresh")];
    if logs {
        keys.extend([('l', "logs"), ('e', "expand")]);
    }
    if layout {
        keys.push(('g', "layout"));
    }
    let (dim, bright) = if color {
        ("\x1b[2m", "\x1b[22m")
    } else {
        ("", "")
    };
    let mut out = dim.to_string();
    for (index, (key, label)) in keys.iter().enumerate() {
        if index > 0 {
            out.push_str(" · ");
        }
        out.push_str(&format!("{bright}{key}{dim} {label}"));
    }
    out.push_str(bright);
    out
}

pub fn handle_key(key: KeyEvent, ctx: &KeyContext) -> bool {
    match key.code {
        KeyCode::Char('q') | KeyCode::Esc => {
            ctx.cancel.cancel();
            false
        }
        KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            ctx.cancel.cancel();
            false
        }
        KeyCode::Char('r') => {
            ctx.redraw();
            true
        }
        KeyCode::Char('l') => {
            if let Some(logs) = &ctx.logs {
                logs.flip();
                ctx.redraw();
            }
            true
        }
        KeyCode::Char('g') => {
            if let Some(layout) = &ctx.layout {
                layout.cycle();
                ctx.redraw();
            }
            true
        }
        KeyCode::Char('e') => {
            if let Some(logs) = &ctx.logs {
                logs.expand();
                ctx.redraw();
            }
            true
        }
        _ => true,
    }
}

pub fn spawn(ctx: KeyContext) -> String {
    let hint = hint(ctx.logs.is_some(), ctx.layout.is_some(), ctx.color);
    eprint!("{hint}\r\n");
    std::thread::spawn(move || read_keys(crossterm::event::read, &ctx));
    hint
}

pub fn read_keys(mut read: impl FnMut() -> std::io::Result<Event>, ctx: &KeyContext) {
    while let Ok(event) = read() {
        let Event::Key(key) = event else {
            continue;
        };
        if key.kind == KeyEventKind::Press && !handle_key(key, ctx) {
            break;
        }
    }
}
