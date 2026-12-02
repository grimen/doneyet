mod common;

use common::{SharedBuf, active_world, now};
use doneyet_core::model::{Conclusion, Outcome, Phase};
use doneyet_core::ports::Renderer;
use doneyet_ux::TermRenderer;
use doneyet_ux::renderer::InlineRedraw;

#[derive(Default)]
struct Screen {
    rows: Vec<Vec<char>>,
    row: usize,
    col: usize,
}

impl Screen {
    fn feed(&mut self, bytes: &str) {
        let mut chars = bytes.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '\n' => {
                    self.row += 1;
                    self.col = 0;
                }
                '\r' => self.col = 0,
                '\x1b' => {
                    assert_eq!(chars.next(), Some('['), "only CSI sequences are expected");
                    let mut param = String::new();
                    let command = loop {
                        let next = chars.next().expect("terminated CSI");
                        if next.is_ascii_digit() || next == ';' {
                            param.push(next);
                        } else {
                            break next;
                        }
                    };
                    let n: usize = param.parse().unwrap_or(1);
                    match command {
                        'F' => {
                            self.row = self.row.checked_sub(n).expect("cursor stays on screen");
                            self.col = 0;
                        }
                        'K' => {
                            if let Some(line) = self.rows.get_mut(self.row) {
                                line.truncate(self.col);
                            }
                        }
                        'm' => {}
                        other => panic!("unexpected CSI {other}"),
                    }
                }
                c => {
                    while self.rows.len() <= self.row {
                        self.rows.push(Vec::new());
                    }
                    let line = &mut self.rows[self.row];
                    while line.len() < self.col {
                        line.push(' ');
                    }
                    if self.col < line.len() {
                        line[self.col] = c;
                    } else {
                        line.push(c);
                    }
                    self.col += 1;
                }
            }
        }
    }

    fn lines(&self) -> Vec<String> {
        let mut lines: Vec<String> = self.rows.iter().map(|row| row.iter().collect()).collect();
        while lines.last().is_some_and(|line| line.trim().is_empty()) {
            lines.pop();
        }
        lines
    }
}

fn renderer(buf: &SharedBuf) -> TermRenderer {
    TermRenderer::new(Box::new(buf.clone()), false, 80, Box::new(now))
}

#[test]
fn a_shrinking_frame_leaves_no_stale_lines() {
    let tall = active_world();
    let mut short = active_world();
    for job in &mut short.jobs {
        job.steps.clear();
    }
    let tall_text = TermRenderer::frame_text(&tall, false, 80, now());
    let short_text = TermRenderer::frame_text(&short, false, 80, now());
    assert!(short_text.lines().count() < tall_text.lines().count());

    let buf = SharedBuf::new();
    let mut term = renderer(&buf);
    let mut screen = Screen::default();
    for world in [&tall, &short, &short, &tall, &short] {
        term.render(world, &[]).expect("render");
        screen.feed(&buf.take_string());
    }
    let expected: Vec<&str> = short_text.lines().collect();
    assert_eq!(screen.lines(), expected);
}

#[test]
fn the_status_is_the_last_line_and_not_the_first() {
    let text = TermRenderer::frame_text(&active_world(), false, 80, now());
    let lines: Vec<&str> = text.lines().collect();
    assert!(!lines[0].contains("in_progress"), "{text}");
    assert!(lines.last().unwrap().starts_with("◐ in_progress"), "{text}");
}

#[test]
fn finishing_after_the_final_frame_adds_no_line() {
    let tall = active_world();
    let mut done = active_world();
    for job in &mut done.jobs {
        job.steps.clear();
    }
    done.run.phase = Phase::Done(Conclusion::Success);
    let buf = SharedBuf::new();
    let mut term = renderer(&buf);
    let mut screen = Screen::default();
    term.render(&tall, &[]).expect("render");
    term.render(&done, &[]).expect("render");
    term.finish(&Outcome {
        run: done.run.ref_of(),
        conclusion: Conclusion::Success,
    })
    .expect("finish");
    screen.feed(&buf.take_string());
    let expected: Vec<String> = TermRenderer::frame_text(&done, false, 80, now())
        .lines()
        .map(String::from)
        .collect();
    assert_eq!(screen.lines(), expected);
    assert!(expected.last().unwrap().starts_with("✔ success"));
}

#[test]
fn finishing_mid_run_turns_the_status_line_into_the_outcome() {
    let running = active_world();
    let buf = SharedBuf::new();
    let mut term = renderer(&buf);
    let mut screen = Screen::default();
    term.render(&running, &[]).expect("render");
    term.finish(&Outcome {
        run: running.run.ref_of(),
        conclusion: Conclusion::TimedOut,
    })
    .expect("finish");
    screen.feed(&buf.take_string());
    let frame: Vec<String> = TermRenderer::frame_text(&running, false, 80, now())
        .lines()
        .map(String::from)
        .collect();
    let lines = screen.lines();
    assert_eq!(lines.len(), frame.len(), "{lines:#?}");
    assert_eq!(lines[..lines.len() - 1], frame[..frame.len() - 1]);
    assert!(
        lines.last().unwrap().starts_with("⏱ timed_out"),
        "{lines:#?}"
    );
}

#[test]
fn finishing_without_a_frame_prints_only_the_outcome() {
    let buf = SharedBuf::new();
    let mut term = renderer(&buf);
    term.finish(&Outcome {
        run: active_world().run.ref_of(),
        conclusion: Conclusion::Failure,
    })
    .expect("finish");
    assert_eq!(buf.take_string(), "✖ failure\n");
}

#[test]
fn the_board_redraw_shrinks_cleanly_too() {
    let buf = SharedBuf::new();
    let mut redraw = InlineRedraw::new(buf.clone());
    let mut screen = Screen::default();
    for frame in ["a\nb\nc\nd", "a\nb", "x\ny\nz", "q"] {
        redraw.write_frame(frame).expect("frame");
        screen.feed(&buf.take_string());
    }
    assert_eq!(screen.lines(), ["q"]);
}

struct BrokenTerminal;

impl std::io::Write for BrokenTerminal {
    fn write(&mut self, _buf: &[u8]) -> std::io::Result<usize> {
        Err(std::io::Error::other("terminal gone"))
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_terminal_that_cannot_be_written_fails_the_render_and_the_finish() {
    let world = active_world();
    let outcome = Outcome {
        run: world.run.ref_of(),
        conclusion: Conclusion::Success,
    };
    let broken = || TermRenderer::new(Box::new(BrokenTerminal), false, 80, Box::new(now));
    let error = broken().render(&world, &[]).expect_err("render fails");
    assert!(error.to_string().contains("terminal gone"), "{error}");
    let error = broken().finish(&outcome).expect_err("finish fails");
    assert!(error.to_string().contains("terminal gone"), "{error}");
}
