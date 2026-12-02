use std::sync::atomic::{AtomicUsize, Ordering};

use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use doneyet_app::LogToggle;
use doneyet_cli::keys::{KeyContext, RawModeGuard, handle_key, hint, read_keys};
use doneyet_core::model::RepoRef;
use doneyet_ux::layout::LayoutSwitch;
use tokio_util::sync::CancellationToken;

fn context(
    logs: Option<LogToggle>,
) -> (
    KeyContext,
    tokio::sync::mpsc::UnboundedReceiver<doneyet_core::ports::RefreshHint>,
) {
    context_with(logs, None)
}

fn context_with(
    logs: Option<LogToggle>,
    layout: Option<LayoutSwitch>,
) -> (
    KeyContext,
    tokio::sync::mpsc::UnboundedReceiver<doneyet_core::ports::RefreshHint>,
) {
    let (hints, receiver) = tokio::sync::mpsc::unbounded_channel();
    (
        KeyContext {
            repo: RepoRef {
                owner: "acme".to_string(),
                name: "api".to_string(),
            },
            cancel: CancellationToken::new(),
            hints,
            logs,
            layout,
            color: false,
        },
        receiver,
    )
}

fn press(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

#[test]
fn l_toggles_logs_and_redraws_now() {
    let toggle = LogToggle::new(false);
    let (ctx, mut redraws) = context(Some(toggle.clone()));
    assert!(handle_key(press(KeyCode::Char('l')), &ctx));
    assert!(toggle.is_on());
    assert!(
        redraws.try_recv().is_ok(),
        "an immediate redraw is requested"
    );
    assert!(handle_key(press(KeyCode::Char('l')), &ctx));
    assert!(!toggle.is_on());
}

#[test]
fn e_expands_and_collapses_logs_and_redraws_now() {
    let toggle = LogToggle::new(false);
    let (ctx, mut redraws) = context(Some(toggle.clone()));
    assert!(handle_key(press(KeyCode::Char('e')), &ctx));
    assert!(toggle.is_on() && toggle.is_expanded(), "shown, 10 lines");
    assert!(redraws.try_recv().is_ok());
    assert!(handle_key(press(KeyCode::Char('e')), &ctx));
    assert!(
        toggle.is_on() && !toggle.is_expanded(),
        "back to the short tail"
    );
}

#[test]
fn e_does_nothing_where_logs_are_not_shown() {
    let (ctx, mut redraws) = context(None);
    assert!(handle_key(press(KeyCode::Char('e')), &ctx));
    assert!(redraws.try_recv().is_err());
}

#[test]
fn l_does_nothing_where_logs_are_not_shown() {
    let (ctx, mut redraws) = context(None);
    assert!(handle_key(press(KeyCode::Char('l')), &ctx));
    assert!(redraws.try_recv().is_err());
}

#[test]
fn q_and_ctrl_c_still_quit() {
    let (ctx, _redraws) = context(None);
    assert!(!handle_key(press(KeyCode::Char('q')), &ctx));
    assert!(ctx.cancel.is_cancelled());
    let (ctx, _redraws) = context(None);
    assert!(!handle_key(
        KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL),
        &ctx
    ));
    assert!(ctx.cancel.is_cancelled());
}

#[test]
fn the_hint_mentions_l_only_when_it_works() {
    assert_eq!(
        hint(true, true, false),
        "q quit · r refresh · l logs · e expand · g layout"
    );
    assert_eq!(
        hint(true, false, false),
        "q quit · r refresh · l logs · e expand"
    );
    assert_eq!(hint(false, false, false), "q quit · r refresh");
}

#[test]
fn g_cycles_the_layout_and_redraws_now() {
    let switch = LayoutSwitch::default();
    let (ctx, mut redraws) = context_with(None, Some(switch.clone()));
    assert!(handle_key(press(KeyCode::Char('g')), &ctx));
    assert_eq!(switch.get().name(), "columns");
    assert!(redraws.try_recv().is_ok());
    assert!(handle_key(press(KeyCode::Char('g')), &ctx));
    assert_eq!(switch.get().name(), "boxes");
    assert!(handle_key(press(KeyCode::Char('g')), &ctx));
    assert_eq!(switch.get().name(), "stages", "back to the first");
}

#[test]
fn g_does_nothing_without_a_layout() {
    let (ctx, mut redraws) = context(None);
    assert!(handle_key(press(KeyCode::Char('g')), &ctx));
    assert!(redraws.try_recv().is_err());
}

#[test]
fn r_asks_for_a_redraw_and_other_keys_are_ignored() {
    let (ctx, mut redraws) = context(None);
    assert!(handle_key(press(KeyCode::Char('r')), &ctx));
    assert!(redraws.try_recv().is_ok());
    assert!(handle_key(press(KeyCode::Char('x')), &ctx));
    assert!(redraws.try_recv().is_err());
    assert!(!ctx.cancel.is_cancelled());
}

fn feed(events: Vec<std::io::Result<Event>>) -> impl FnMut() -> std::io::Result<Event> {
    let mut events = events.into_iter();
    move || {
        events
            .next()
            .unwrap_or_else(|| Err(std::io::Error::other("no more input")))
    }
}

#[test]
fn reading_keys_stops_at_quit_and_ignores_releases_and_other_events() {
    let (ctx, mut redraws) = context(None);
    let mut release = press(KeyCode::Char('q'));
    release.kind = KeyEventKind::Release;
    let mut read = feed(vec![
        Ok(Event::FocusGained),
        Ok(Event::Key(release)),
        Ok(Event::Key(press(KeyCode::Char('r')))),
        Ok(Event::Key(press(KeyCode::Char('q')))),
        Ok(Event::Key(press(KeyCode::Char('r')))),
    ]);
    read_keys(&mut read, &ctx);
    assert!(ctx.cancel.is_cancelled());
    assert!(redraws.try_recv().is_ok());
    assert!(redraws.try_recv().is_err(), "keys after q are not read");
    assert!(read().is_ok(), "the key after q stays unread");
}

#[test]
fn reading_keys_stops_when_input_fails() {
    let (ctx, mut redraws) = context(None);
    read_keys(
        feed(vec![
            Ok(Event::Key(press(KeyCode::Char('r')))),
            Err(std::io::Error::other("tty gone")),
            Ok(Event::Key(press(KeyCode::Char('r')))),
        ]),
        &ctx,
    );
    assert!(!ctx.cancel.is_cancelled());
    assert!(redraws.try_recv().is_ok());
    assert!(redraws.try_recv().is_err());
}

static ENABLED: AtomicUsize = AtomicUsize::new(0);
static DISABLED: AtomicUsize = AtomicUsize::new(0);

#[test]
fn raw_mode_is_only_enabled_on_a_terminal_and_restored_on_drop() {
    let guard = RawModeGuard::enable_with(
        false,
        || {
            ENABLED.fetch_add(1, Ordering::SeqCst);
            Ok(())
        },
        || {
            DISABLED.fetch_add(1, Ordering::SeqCst);
            Ok(())
        },
    );
    assert!(guard.is_none());
    assert_eq!(ENABLED.load(Ordering::SeqCst), 0);

    let failed = RawModeGuard::enable_with(
        true,
        || Err(std::io::Error::other("not supported")),
        || {
            DISABLED.fetch_add(1, Ordering::SeqCst);
            Ok(())
        },
    );
    assert!(failed.is_none());
    assert_eq!(DISABLED.load(Ordering::SeqCst), 0);

    let guard = RawModeGuard::enable_with(
        true,
        || {
            ENABLED.fetch_add(1, Ordering::SeqCst);
            Ok(())
        },
        || {
            DISABLED.fetch_add(1, Ordering::SeqCst);
            Err(std::io::Error::other("ignored"))
        },
    );
    assert!(guard.is_some());
    assert_eq!(ENABLED.load(Ordering::SeqCst), 1);
    assert_eq!(DISABLED.load(Ordering::SeqCst), 0);
    drop(guard);
    assert_eq!(DISABLED.load(Ordering::SeqCst), 1);
}

fn undimmed_and_plain(text: &str) -> (String, String) {
    let mut bright = String::new();
    let mut plain = String::new();
    let mut dim = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            assert_eq!(chars.next(), Some('['));
            let code: String = chars.by_ref().take_while(|c| *c != 'm').collect();
            match code.as_str() {
                "2" => dim = true,
                "22" | "0" | "" => dim = false,
                other => panic!("unexpected style {other}"),
            }
            continue;
        }
        plain.push(c);
        if !dim && !c.is_whitespace() {
            bright.push(c);
        }
    }
    (bright, plain)
}

#[test]
fn with_color_only_the_keys_stay_bright() {
    let (bright, plain) = undimmed_and_plain(&hint(true, true, true));
    assert_eq!(bright, "qrleg", "labels and separators are dimmed");
    assert_eq!(
        plain,
        hint(true, true, false),
        "the text itself is unchanged"
    );
    let (bright, _) = undimmed_and_plain(&hint(false, false, true));
    assert_eq!(bright, "qr");
}
