use common::{SharedBuf, active_world, failed_world, now};
use doneyet_core::model::{Conclusion, Phase, RunsPage, WorkflowRun};
use doneyet_ux::TermRenderer;
use doneyet_ux::theme::{BUILTIN_THEMES, BarStyle, InkColor, Pen, PhaseInk, Theme, theme_by_name};

mod common;

#[test]
fn default_theme_reproduces_builtin_frame() {
    let world = active_world();
    assert_eq!(
        TermRenderer::frame_text(&world, false, 60, now()),
        TermRenderer::frame_text_with(&world, &Theme::default(), false, 60, now()),
        "default theme must be byte-identical to the built-in look"
    );
}

#[test]
fn ascii_theme_is_pure_ascii() {
    let frame = TermRenderer::frame_text_with(&active_world(), &Theme::ascii(), false, 60, now());
    assert!(
        frame.is_ascii(),
        "ascii theme must render 7-bit output: {frame:?}"
    );
    assert!(frame.contains("+ build (linux-x64)"), "{frame}");
    assert!(frame.contains("x test (macos-arm64)"), "{frame}");
    assert!(frame.contains("> deploy (linux-x64)"), "{frame}");
}

#[test]
fn custom_bar_chars_render() {
    let theme = Theme {
        bar: BarStyle {
            filled: '@',
            empty: '-',
            ..BarStyle::default()
        },
        ..Theme::default()
    };
    let frame = TermRenderer::frame_text_with(&failed_world(), &theme, false, 60, now());
    assert!(frame.contains("@@@@@@@@@@@@"), "full bar: {frame}");
    assert!(frame.contains("@@@@@@------"), "partial bar: {frame}");
}

#[test]
fn themed_pen_changes_sgr() {
    let theme = Theme {
        ink: PhaseInk {
            success: Pen::colored(InkColor::Yellow),
            ..PhaseInk::default()
        },
        ..Theme::default()
    };
    let frame = TermRenderer::frame_text_with(&active_world(), &theme, true, 60, now());
    assert!(
        frame.contains("\x1b[33m✔"),
        "success glyph must be yellow: {frame:?}"
    );
    assert!(!frame.contains("\x1b[32m✔"), "default green must be gone");
}

#[test]
fn custom_connector_and_width() {
    let theme = Theme {
        connector: ':',
        bar: BarStyle {
            width: 5,
            ..BarStyle::default()
        },
        ..Theme::default()
    };
    let frame = TermRenderer::frame_text_with(&active_world(), &theme, false, 60, now());
    assert!(frame.contains(":  └─ ✖ Run cargo test"), "{frame}");
    assert!(frame.contains("█████"), "bar width 5: {frame}");
    assert!(!frame.contains("██████"), "no bar wider than 5: {frame}");
}

#[test]
fn partial_json_overrides_keep_defaults() {
    let theme: Theme = serde_json::from_str(r#"{"bar":{"width":5}}"#).expect("partial theme json");
    assert_eq!(theme.bar.width, 5);
    assert_eq!(theme.glyphs.success, '✔');
    assert_eq!(theme.connector, '│');
    assert_eq!(theme.ink, Theme::default().ink);
}

#[test]
fn theme_roundtrips_through_json() {
    let theme = Theme::ascii();
    let json = serde_json::to_string(&theme).expect("serialize theme");
    let back: Theme = serde_json::from_str(&json).expect("deserialize theme");
    assert_eq!(back, theme);
}

#[test]
fn theme_by_name_maps_builtins() {
    assert_eq!(theme_by_name("classic"), Some(Theme::default()));
    assert_eq!(theme_by_name("ascii"), Some(Theme::ascii()));
    assert_eq!(theme_by_name("bogus"), None);
}

#[test]
fn load_theme_resolves_builtins() {
    assert_eq!(
        doneyet_ux::theme::load_theme("classic").expect("classic"),
        Theme::default()
    );
    assert_eq!(
        doneyet_ux::theme::load_theme("ascii").expect("ascii"),
        Theme::ascii()
    );
}

#[test]
fn load_theme_reads_partial_json_files() {
    let path = std::env::temp_dir().join(format!("doneyet-theme-{}.json", std::process::id()));
    std::fs::write(&path, r#"{"bar":{"width":5}}"#).expect("write theme file");
    let theme = doneyet_ux::theme::load_theme(path.to_str().unwrap()).expect("theme file loads");
    std::fs::remove_file(&path).ok();
    assert_eq!(theme.bar.width, 5);
    assert_eq!(
        theme.glyphs.success, '✔',
        "unset fields fall back to defaults"
    );
}

#[test]
fn load_theme_invalid_json_reports_the_file() {
    let path = std::env::temp_dir().join(format!("doneyet-theme-bad-{}.json", std::process::id()));
    std::fs::write(&path, "not json").expect("write theme file");
    let err = doneyet_ux::theme::load_theme(path.to_str().unwrap()).expect_err("invalid json");
    std::fs::remove_file(&path).ok();
    assert!(err.to_string().contains("invalid theme"), "{err}");
}

#[test]
fn load_theme_unknown_spec_names_the_builtins() {
    let err =
        doneyet_ux::theme::load_theme("definitely-not-a-theme-spec").expect_err("unknown spec");
    let message = err.to_string();
    assert!(message.contains("default"), "{message}");
    assert!(message.contains("ascii"), "{message}");
}

#[test]
fn every_builtin_theme_name_resolves() {
    assert!(BUILTIN_THEMES.len() >= 7, "{BUILTIN_THEMES:?}");
    for name in BUILTIN_THEMES {
        assert!(theme_by_name(name).is_some(), "{name} must resolve");
    }
}

#[test]
fn builtin_themes_are_distinct() {
    for (i, a) in BUILTIN_THEMES.iter().enumerate() {
        for b in &BUILTIN_THEMES[i + 1..] {
            assert_ne!(
                theme_by_name(a),
                theme_by_name(b),
                "{a} and {b} look identical"
            );
        }
    }
}

#[test]
fn unknown_theme_error_lists_every_builtin() {
    let message = doneyet_ux::theme::load_theme("definitely-not-a-theme-spec")
        .expect_err("unknown spec")
        .to_string();
    for name in BUILTIN_THEMES {
        assert!(message.contains(name), "{name} missing from: {message}");
    }
}

#[test]
fn spinner_cycles_the_in_progress_glyph_by_tick() {
    let theme = Theme {
        spinner: "abc".to_string(),
        ..Theme::default()
    };
    assert_eq!(theme.glyph_at(&Phase::InProgress, 0), 'a');
    assert_eq!(theme.glyph_at(&Phase::InProgress, 1), 'b');
    assert_eq!(theme.glyph_at(&Phase::InProgress, 3), 'a');
}

#[test]
fn spinner_leaves_other_phases_alone() {
    let theme = Theme {
        spinner: "abc".to_string(),
        ..Theme::default()
    };
    assert_eq!(
        theme.glyph_at(&Phase::Done(Conclusion::Success), 1),
        theme.glyphs.success
    );
    assert_eq!(theme.glyph_at(&Phase::Queued, 1), theme.glyphs.queued);
}

#[test]
fn without_a_spinner_the_in_progress_glyph_is_static() {
    let theme = Theme::default();
    assert_eq!(
        theme.glyph_at(&Phase::InProgress, 0),
        theme.glyphs.in_progress
    );
    assert_eq!(
        theme.glyph_at(&Phase::InProgress, 7),
        theme.glyphs.in_progress
    );
}

#[test]
fn spinner_loads_from_partial_json() {
    let theme: Theme = serde_json::from_str(r#"{ "spinner": "xy" }"#).expect("parses");
    assert_eq!(theme.spinner, "xy");
    assert_eq!(theme.glyphs, Theme::default().glyphs);
}

#[test]
fn bright_and_rgb_colors_render_sgr() {
    let bright = Pen::colored(InkColor::BrightGreen)
        .style()
        .render()
        .to_string();
    assert!(bright.contains("92"), "{bright:?}");
    let rgb = Pen::colored(InkColor::Rgb(1, 2, 3))
        .style()
        .render()
        .to_string();
    assert!(rgb.contains("38;2;1;2;3"), "{rgb:?}");
    let parsed: Pen =
        serde_json::from_str(r#"{ "color": { "Rgb": [255, 121, 198] } }"#).expect("rgb pen parses");
    assert_eq!(parsed.color, Some(InkColor::Rgb(255, 121, 198)));
}

#[test]
fn renderer_advances_the_spinner_each_frame() {
    use doneyet_core::ports::Renderer;
    let buf = SharedBuf::new();
    let now = now();
    let theme = Theme {
        spinner: "@%".to_string(),
        ..Theme::default()
    };
    let mut renderer = TermRenderer::with_theme(
        Box::new(buf.clone()),
        theme,
        false,
        60,
        Box::new(move || now),
    );
    renderer.render(&active_world(), &[]).expect("first frame");
    let first = buf.take_string();
    renderer.render(&active_world(), &[]).expect("second frame");
    let second = buf.take_string();
    assert!(first.contains('@') && !first.contains('%'), "{first}");
    assert!(second.contains('%') && !second.contains('@'), "{second}");
}

#[test]
fn board_frame_spins_active_runs_by_tick() {
    let run = WorkflowRun {
        id: 1,
        run_number: 1,
        name: "ci.yml".to_string(),
        display_title: "spin".to_string(),
        head_branch: Some("main".to_string()),
        head_sha: "abc".to_string(),
        event: "push".to_string(),
        phase: Phase::InProgress,
        actor: "demo".to_string(),
        html_url: "https://example.test/1".to_string(),
        created_at: now(),
        run_started_at: Some(now()),
        updated_at: now(),
    };
    let page = RunsPage {
        total_count: 1,
        runs: vec![run],
    };
    let theme = Theme {
        spinner: "@%".to_string(),
        ..Theme::default()
    };
    let at = |tick| doneyet_ux::board_frame_at(&page, &theme, false, 80, now(), tick);
    assert!(at(0).contains('@'), "{}", at(0));
    assert!(at(1).contains('%'), "{}", at(1));
}

fn rainbow_theme(colors: Vec<InkColor>) -> Theme {
    Theme {
        rainbow: colors,
        ..Theme::default()
    }
}

fn job_row<'a>(frame: &'a str, name: &str) -> &'a str {
    frame
        .lines()
        .find(|line| line.contains(name))
        .unwrap_or_else(|| panic!("no {name} row in {frame}"))
}

#[test]
fn rainbow_bar_paints_cells_in_palette_order() {
    let theme = rainbow_theme(vec![InkColor::Rgb(255, 0, 0), InkColor::Rgb(0, 255, 0)]);
    let frame = TermRenderer::frame_text_at(&failed_world(), &theme, true, 60, now(), 0);
    let row = job_row(&frame, "build (linux-x64)");
    let red = row.find("38;2;255;0;0").expect("a red cell");
    let green = row.find("38;2;0;255;0").expect("a green cell");
    assert!(red < green, "{row:?}");
}

#[test]
fn rainbow_bar_ripples_with_the_tick() {
    let theme = rainbow_theme(vec![InkColor::Rgb(255, 0, 0), InkColor::Rgb(0, 255, 0)]);
    let at = |tick| TermRenderer::frame_text_at(&failed_world(), &theme, true, 60, now(), tick);
    assert_ne!(
        job_row(&at(0), "build (linux-x64)"),
        job_row(&at(1), "build (linux-x64)")
    );
    assert_eq!(
        job_row(&at(0), "build (linux-x64)"),
        job_row(&at(2), "build (linux-x64)")
    );
}

#[test]
fn rainbow_bar_without_color_is_the_plain_bar() {
    let theme = rainbow_theme(vec![InkColor::Rgb(255, 0, 0), InkColor::Rgb(0, 255, 0)]);
    assert_eq!(
        TermRenderer::frame_text_at(&failed_world(), &theme, false, 60, now(), 3),
        TermRenderer::frame_text_with(&failed_world(), &Theme::default(), false, 60, now())
    );
}

#[test]
fn rainbow_loads_from_partial_json() {
    let theme: Theme = serde_json::from_str(r#"{ "rainbow": [{ "Rgb": [255, 0, 0] }, "Yellow"] }"#)
        .expect("parses");
    assert_eq!(
        theme.rainbow,
        vec![InkColor::Rgb(255, 0, 0), InkColor::Yellow]
    );
}

#[test]
fn nyan_theme_trails_a_rainbow_and_twinkles() {
    let theme = theme_by_name("nyan").expect("nyan is built in");
    assert!(theme.rainbow.len() >= 6, "{:?}", theme.rainbow);
    assert!(theme.spinner.chars().count() >= 2, "{:?}", theme.spinner);
}

#[test]
fn pick_theme_covers_every_builtin_and_nothing_else() {
    let picked: std::collections::BTreeSet<&str> = (0..BUILTIN_THEMES.len() as u64 * 3)
        .map(doneyet_ux::theme::pick_theme)
        .collect();
    let builtins: std::collections::BTreeSet<&str> = BUILTIN_THEMES.iter().copied().collect();
    assert_eq!(picked, builtins);
}

#[test]
fn random_spec_loads_a_builtin_theme() {
    let theme = doneyet_ux::theme::load_theme("random").expect("random resolves");
    assert!(
        BUILTIN_THEMES
            .iter()
            .any(|name| theme_by_name(name) == Some(theme.clone())),
        "random must be one of the built-ins"
    );
}

#[test]
fn unknown_theme_error_mentions_random() {
    let message = doneyet_ux::theme::load_theme("definitely-not-a-theme-spec")
        .expect_err("unknown spec")
        .to_string();
    assert!(message.contains("random"), "{message}");
}

#[test]
fn matrix_theme_rains_green_and_takes_the_pills() {
    let theme = theme_by_name("matrix").expect("matrix is built in");
    assert!(theme.rainbow.len() >= 4, "{:?}", theme.rainbow);
    for color in &theme.rainbow {
        let InkColor::Rgb(r, g, b) = *color else {
            panic!("rain shades are truecolor: {color:?}")
        };
        assert!(g >= r && g >= b, "rain must be green: {color:?}");
    }
    assert!(
        matches!(theme.ink.failure.color, Some(InkColor::Rgb(r, g, b)) if r > g && r > b),
        "failure takes the red pill: {:?}",
        theme.ink.failure
    );
    assert!(
        matches!(theme.ink.cancelled.color, Some(InkColor::Rgb(r, g, b)) if b > r && b > g),
        "cancelled takes the blue pill: {:?}",
        theme.ink.cancelled
    );
    assert!(
        theme
            .spinner
            .chars()
            .all(|c| unicode_width::UnicodeWidthChar::width(c) == Some(1)),
        "spinner frames must be one column wide: {:?}",
        theme.spinner
    );
    assert!(theme.spinner.chars().count() >= 4);
}

fn is_light_blue(color: Option<InkColor>) -> bool {
    match color {
        Some(InkColor::Cyan | InkColor::BrightCyan | InkColor::Blue | InkColor::BrightBlue) => true,
        Some(InkColor::Rgb(r, g, b)) => b > r && b >= g,
        _ => false,
    }
}

#[test]
fn in_progress_is_never_light_blue() {
    for name in BUILTIN_THEMES {
        let theme = theme_by_name(name).expect("builtin");
        assert!(
            !is_light_blue(theme.ink.in_progress.color),
            "{name}: in-progress reads as info, not active: {:?}",
            theme.ink.in_progress
        );
    }
}

#[test]
fn queued_never_looks_like_in_progress() {
    for name in BUILTIN_THEMES {
        let theme = theme_by_name(name).expect("builtin");
        assert_ne!(
            theme.ink.queued, theme.ink.in_progress,
            "{name}: queued and in-progress share a pen"
        );
    }
}

#[test]
fn default_in_progress_is_yellow_and_queued_is_dim() {
    let theme = Theme::default();
    assert_eq!(theme.ink.in_progress, Pen::colored(InkColor::Yellow));
    assert_eq!(theme.ink.queued, Pen::dimmed());
}

#[test]
fn the_default_theme_is_the_dots_look() {
    let theme = theme_by_name("default").expect("default is built in");
    assert_eq!(
        theme.bar,
        BarStyle {
            width: 12,
            filled: '•',
            empty: '·',
        }
    );
    assert_eq!(theme.glyphs.success, '●');
    assert_eq!(theme.glyphs.queued, '○');
    assert_eq!(BUILTIN_THEMES[0], "default");
}

#[test]
fn classic_keeps_the_original_look() {
    let classic = theme_by_name("classic").expect("classic is built in");
    assert_eq!(classic.glyphs.success, '✔');
    assert_eq!(classic.bar.filled, '█');
}

#[test]
fn nyan_rainbow_is_soft_on_the_eyes() {
    let theme = theme_by_name("nyan").expect("nyan is built in");
    assert_ne!(theme.bar.filled, '█', "a solid block trail is too loud");
    for color in &theme.rainbow {
        let InkColor::Rgb(r, g, b) = *color else {
            panic!("nyan rainbow is truecolor: {color:?}")
        };
        let spread = r.max(g).max(b) - r.min(g).min(b);
        assert!(
            spread <= 140,
            "{color:?} is too saturated (spread {spread})"
        );
    }
}

fn classic_plain(world: &doneyet_core::model::World) -> String {
    TermRenderer::frame_text_with(world, &Theme::default(), false, 60, now())
}

#[test]
fn jobs_hang_off_the_run_as_a_tree() {
    let frame = classic_plain(&failed_world());
    let lines: Vec<&str> = frame.lines().collect();
    let jobs: Vec<&&str> = lines
        .iter()
        .filter(|line| line.starts_with("├─ ") || line.starts_with("└─ "))
        .collect();
    assert_eq!(jobs.len(), failed_world().jobs.len(), "{frame}");
    assert!(lines[1].starts_with("├─ "), "{frame}");
    assert!(
        lines[lines.len() - 2].starts_with("└─ "),
        "the last job closes the tree, right above the status: {frame}"
    );
}

#[test]
fn children_hang_off_their_job() {
    let frame = classic_plain(&failed_world());
    let lines: Vec<&str> = frame.lines().collect();
    let parent = lines
        .iter()
        .position(|line| line.contains("test (macos-arm64)"))
        .expect("failed job row");
    assert!(lines[parent + 1].starts_with("│  ├─ "), "{frame}");
    assert!(lines[parent + 2].starts_with("│  ├─ "), "{frame}");
    assert!(
        lines[parent + 3].starts_with("│  └─ "),
        "the last child closes its branch: {frame}"
    );
    assert!(lines[parent + 4].starts_with("├─ "), "{frame}");
}

#[test]
fn children_of_the_last_job_have_no_dangling_pipe() {
    let mut world = failed_world();
    let failed = world
        .jobs
        .iter()
        .position(|job| job.name == "test (macos-arm64)")
        .expect("failed job");
    let job = world.jobs.remove(failed);
    world.jobs.push(job);
    let frame = classic_plain(&world);
    let lines: Vec<&str> = frame.lines().collect();
    let parent = lines
        .iter()
        .position(|line| line.contains("test (macos-arm64)"))
        .expect("failed job row");
    assert!(lines[parent].starts_with("└─ "), "{frame}");
    assert!(lines[parent + 1].starts_with("   ├─ "), "{frame}");
    assert!(lines[lines.len() - 2].starts_with("   └─ "), "{frame}");
}

#[test]
fn ascii_tree_stays_ascii() {
    let frame = TermRenderer::frame_text_with(&failed_world(), &Theme::ascii(), false, 60, now());
    assert!(frame.is_ascii(), "{frame}");
    assert!(frame.lines().any(|line| line.starts_with("|- ")), "{frame}");
    assert!(
        frame.lines().any(|line| line.starts_with("|  `- ")),
        "{frame}"
    );
}

#[test]
fn outcomes_are_distinguishable_without_color() {
    for name in BUILTIN_THEMES {
        let glyphs = theme_by_name(name).expect("builtin").glyphs;
        let outcomes = [
            ("success", glyphs.success),
            ("failure", glyphs.failure),
            ("cancelled", glyphs.cancelled),
            ("timed_out", glyphs.timed_out),
        ];
        for (i, (a, ga)) in outcomes.iter().enumerate() {
            for (b, gb) in &outcomes[i + 1..] {
                assert_ne!(
                    ga, gb,
                    "{name}: {a} and {b} share {ga:?}; colour-off output hides it"
                );
            }
        }
    }
}

#[test]
fn default_in_progress_pulses_as_a_circle() {
    let theme = theme_by_name("default").expect("default");
    let frames: Vec<char> = (0..theme.spinner.chars().count())
        .map(|tick| theme.glyph_at(&Phase::InProgress, tick))
        .collect();
    assert!(frames.len() >= 4, "{frames:?}");
    for frame in &frames {
        assert!("◌◎◉".contains(*frame), "{frame} is not a pulsing circle");
    }
    assert_eq!(frames[0], '◌', "the pulse starts faint: {frames:?}");
    assert!(frames.contains(&'◉'), "the pulse peaks full: {frames:?}");
    assert_eq!(
        frames[frames.len() - 1],
        frames[1],
        "the pulse shrinks back the way it grew: {frames:?}"
    );
}

#[test]
fn running_never_looks_queued_or_finished_without_color() {
    for name in BUILTIN_THEMES {
        let theme = theme_by_name(name).expect("builtin");
        let glyphs = theme.glyphs;
        let taken = [
            ("queued", glyphs.queued),
            ("success", glyphs.success),
            ("failure", glyphs.failure),
            ("skipped", glyphs.skipped),
            ("cancelled", glyphs.cancelled),
        ];
        let frames = theme.spinner.chars().count().max(1);
        for tick in 0..frames {
            let frame = theme.glyph_at(&Phase::InProgress, tick);
            for (state, glyph) in taken {
                assert_ne!(
                    frame, glyph,
                    "{name}: in-progress frame {tick} looks {state}"
                );
            }
        }
    }
}

#[test]
fn header_parts_are_separated_by_the_theme_separator() {
    let default = doneyet_ux::theme::theme_by_name("default").expect("default theme");
    let frame = TermRenderer::frame_text_with(&failed_world(), &default, false, 80, now());
    assert_eq!(
        frame.lines().next().unwrap(),
        "acme/api · ci.yml · build & test · #2841"
    );
    let ascii = TermRenderer::frame_text_with(&failed_world(), &Theme::ascii(), false, 80, now());
    let header = ascii.lines().next().unwrap();
    assert!(header.is_ascii(), "{header}");
    assert!(header.ends_with(" #2841"), "{header}");
}

#[test]
fn a_narrow_header_shortens_the_title_and_keeps_the_run_number() {
    let default = doneyet_ux::theme::theme_by_name("default").expect("default theme");
    let frame = TermRenderer::frame_text_with(&failed_world(), &default, false, 30, now());
    let header = frame.lines().next().unwrap();
    assert!(header.starts_with("acme/api · "), "{header}");
    assert!(header.ends_with(" · #2841"), "{header}");
    assert!(
        unicode_width::UnicodeWidthStr::width(header) <= 30,
        "{header}"
    );
}

#[test]
fn a_very_narrow_header_drops_the_title_entirely() {
    let default = doneyet_ux::theme::theme_by_name("default").expect("default theme");
    let frame = TermRenderer::frame_text_with(&failed_world(), &default, false, 18, now());
    assert_eq!(frame.lines().next().unwrap(), "acme/api · #2841");
}

#[test]
fn every_named_color_renders_its_ansi_sgr_code() {
    let named = [
        (InkColor::Black, 30),
        (InkColor::Red, 31),
        (InkColor::Green, 32),
        (InkColor::Yellow, 33),
        (InkColor::Blue, 34),
        (InkColor::Magenta, 35),
        (InkColor::Cyan, 36),
        (InkColor::White, 37),
        (InkColor::BrightBlack, 90),
        (InkColor::BrightRed, 91),
        (InkColor::BrightGreen, 92),
        (InkColor::BrightYellow, 93),
        (InkColor::BrightBlue, 94),
        (InkColor::BrightMagenta, 95),
        (InkColor::BrightCyan, 96),
        (InkColor::BrightWhite, 97),
    ];
    for (color, code) in named {
        let sgr = Pen::colored(color).style().render().to_string();
        assert_eq!(sgr, format!("\x1b[{code}m"), "{color:?}");
    }
}

#[test]
fn named_colors_load_from_json_by_name() {
    let pen: Pen = serde_json::from_str(r#"{ "color": "BrightMagenta", "bold": true }"#)
        .expect("named pen parses");
    assert_eq!(pen, Pen::bold_colored(InkColor::BrightMagenta));
}

#[test]
fn each_phase_and_conclusion_has_its_own_pen() {
    let palette = [
        InkColor::Black,
        InkColor::Red,
        InkColor::Green,
        InkColor::Yellow,
        InkColor::Blue,
        InkColor::Magenta,
        InkColor::Cyan,
        InkColor::White,
        InkColor::BrightBlack,
        InkColor::BrightRed,
        InkColor::BrightGreen,
        InkColor::BrightYellow,
        InkColor::BrightBlue,
        InkColor::BrightMagenta,
    ];
    let pen = |i: usize| Pen::colored(palette[i]);
    let ink = PhaseInk {
        queued: pen(0),
        waiting: pen(1),
        in_progress: pen(2),
        success: pen(3),
        failure: pen(4),
        cancelled: pen(5),
        skipped: pen(6),
        timed_out: pen(7),
        startup_failure: pen(8),
        action_required: pen(9),
        neutral: pen(10),
        stale: pen(11),
        unknown_conclusion: pen(12),
        unknown_phase: pen(13),
    };
    let cases = [
        (Phase::Queued, 0),
        (Phase::Waiting, 1),
        (Phase::InProgress, 2),
        (Phase::Done(Conclusion::Success), 3),
        (Phase::Done(Conclusion::Failure), 4),
        (Phase::Done(Conclusion::Cancelled), 5),
        (Phase::Done(Conclusion::Skipped), 6),
        (Phase::Done(Conclusion::TimedOut), 7),
        (Phase::Done(Conclusion::StartupFailure), 8),
        (Phase::Done(Conclusion::ActionRequired), 9),
        (Phase::Done(Conclusion::Neutral), 10),
        (Phase::Done(Conclusion::Stale), 11),
        (Phase::Done(Conclusion::Other("mystery".to_string())), 12),
        (Phase::Other("pending".to_string()), 13),
    ];
    for (phase, index) in cases {
        assert_eq!(ink.pen(&phase), &pen(index), "{phase:?}");
    }
}

#[test]
fn load_theme_missing_file_names_the_path() {
    let missing =
        std::env::temp_dir().join(format!("doneyet-no-such-theme-{}.json", std::process::id()));
    let spec = missing.display().to_string();
    let error = doneyet_ux::theme::load_theme(&spec).expect_err("missing file");
    assert!(
        matches!(&error, doneyet_ux::theme::ThemeLoadError::FileNotFound { path } if *path == spec),
        "{error:?}"
    );
    assert!(error.to_string().contains(&spec), "{error}");
}

#[test]
fn graph_lines_missing_from_a_theme_fall_back_to_the_box_drawing_set() {
    let glyphs = doneyet_ux::GraphGlyphs {
        lines: "=!".to_string(),
    };
    assert_eq!(glyphs.line(0), '=');
    assert_eq!(glyphs.line(1), '!');
    assert_eq!(glyphs.line(10), '┼');
    assert_eq!(glyphs.line(11), ' ', "past the last line glyph");
}
