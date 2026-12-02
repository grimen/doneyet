use std::process::Command;

use doneyet_ux::{color_from_env, stdout_color};

fn env<'a>(vars: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
    move |key| {
        vars.iter()
            .find(|(name, _)| *name == key)
            .map(|(_, value)| value.to_string())
    }
}

#[test]
fn a_terminal_gets_color_and_a_pipe_does_not() {
    assert!(color_from_env(env(&[]), true));
    assert!(!color_from_env(env(&[]), false));
}

#[test]
fn no_color_turns_color_off_even_when_forced() {
    assert!(!color_from_env(env(&[("NO_COLOR", "1")]), true));
    assert!(!color_from_env(
        env(&[("NO_COLOR", "1"), ("CLICOLOR_FORCE", "1")]),
        true
    ));
}

#[test]
fn an_empty_no_color_is_ignored() {
    assert!(color_from_env(env(&[("NO_COLOR", "")]), true));
}

#[test]
fn a_dumb_terminal_gets_no_color() {
    assert!(!color_from_env(env(&[("TERM", "dumb")]), true));
}

#[test]
fn clicolor_zero_turns_color_off() {
    assert!(!color_from_env(env(&[("CLICOLOR", "0")]), true));
    assert!(color_from_env(env(&[("CLICOLOR", "1")]), true));
}

#[test]
fn clicolor_force_colors_pipes_and_overrides_term_and_clicolor() {
    assert!(color_from_env(env(&[("CLICOLOR_FORCE", "1")]), false));
    assert!(color_from_env(
        env(&[("CLICOLOR_FORCE", "1"), ("TERM", "dumb"), ("CLICOLOR", "0")]),
        false
    ));
    assert!(!color_from_env(env(&[("CLICOLOR_FORCE", "0")]), false));
}

#[test]
fn stdout_color_reads_the_process_environment() {
    if let Ok(expected) = std::env::var("DONEYET_UX_EXPECT_COLOR") {
        assert_eq!(stdout_color(), expected == "1");
        return;
    }
    let child = |vars: &[(&str, &str)], expected: &str| {
        let mut command = Command::new(std::env::current_exe().expect("test binary"));
        command
            .args(["stdout_color_reads_the_process_environment", "--exact"])
            .env("DONEYET_UX_EXPECT_COLOR", expected);
        for key in ["NO_COLOR", "CLICOLOR_FORCE", "CLICOLOR", "TERM"] {
            command.env_remove(key);
        }
        command.envs(vars.iter().copied());
        let output = command.output().expect("run the test binary");
        assert!(output.status.success(), "{vars:?}: {output:?}");
    };
    child(&[], "0");
    child(&[("CLICOLOR_FORCE", "1")], "1");
    child(&[("CLICOLOR_FORCE", "1"), ("NO_COLOR", "1")], "0");
}
