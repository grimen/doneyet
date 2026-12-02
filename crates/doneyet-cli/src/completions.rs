use anyhow::{Context, Result};
use clap_complete::Shell;
use std::io::Write;
use std::path::{Path, PathBuf};

pub fn install_dir() -> Result<PathBuf> {
    install_dir_with(|key| std::env::var(key).ok()).context(
        "could not determine the completions directory (set DONEYET_COMPLETIONS_DIR, XDG_DATA_HOME, or HOME)",
    )
}

pub fn install_dir_with(get_env: impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    let var = |key| get_env(key).filter(|value| !value.is_empty());
    var("DONEYET_COMPLETIONS_DIR")
        .map(PathBuf::from)
        .or_else(|| var("XDG_DATA_HOME").map(|xdg| PathBuf::from(xdg).join("doneyet/completions")))
        .or_else(|| {
            var("HOME").map(|home| PathBuf::from(home).join(".local/share/doneyet/completions"))
        })
}

pub fn shell_file_name(shell: Shell) -> String {
    clap_complete::Generator::file_name(&shell, "doneyet")
}

pub fn write_script(shell: Shell, out: &mut impl Write) {
    clap_complete::generate(
        shell,
        &mut <crate::Cli as clap::CommandFactory>::command(),
        "doneyet",
        out,
    );
}

pub fn install(shell: Shell, dir: &Path) -> Result<PathBuf> {
    std::fs::create_dir_all(dir).with_context(|| {
        format!(
            "could not create the completions directory {}",
            dir.display()
        )
    })?;
    let file = dir.join(shell_file_name(shell));
    let mut script = Vec::new();
    write_script(shell, &mut script);
    std::fs::write(&file, script)
        .with_context(|| format!("could not write the completion file {}", file.display()))?;
    Ok(file)
}

pub fn enable_instruction(shell: Shell, file: &Path) -> String {
    match shell {
        Shell::PowerShell => format!(". {}", file.display()),
        Shell::Elvish => format!("eval (cat {})", file.display()),
        _ => format!("source {}", file.display()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env<'a>(vars: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |key| {
            vars.iter()
                .find(|(name, _)| *name == key)
                .map(|(_, value)| value.to_string())
        }
    }

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("doneyet-completions-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_file(&dir);
        dir
    }

    #[test]
    fn shell_file_names_cover_every_variant() {
        assert_eq!(shell_file_name(Shell::Bash), "doneyet.bash");
        assert_eq!(shell_file_name(Shell::Elvish), "doneyet.elv");
        assert_eq!(shell_file_name(Shell::Fish), "doneyet.fish");
        assert_eq!(shell_file_name(Shell::PowerShell), "_doneyet.ps1");
        assert_eq!(shell_file_name(Shell::Zsh), "_doneyet");
    }

    #[test]
    fn install_dir_prefers_the_explicit_env_var() {
        let dir = install_dir_with(env(&[
            ("DONEYET_COMPLETIONS_DIR", "/env/dir"),
            ("XDG_DATA_HOME", "/xdg"),
            ("HOME", "/home/u"),
        ]));
        assert_eq!(dir, Some(PathBuf::from("/env/dir")));
    }

    #[test]
    fn install_dir_falls_back_to_xdg_data_home() {
        let dir = install_dir_with(env(&[("XDG_DATA_HOME", "/xdg"), ("HOME", "/home/u")]));
        assert_eq!(dir, Some(PathBuf::from("/xdg/doneyet/completions")));
    }

    #[test]
    fn install_dir_falls_back_to_home() {
        let dir = install_dir_with(env(&[("HOME", "/home/u")]));
        assert_eq!(
            dir,
            Some(PathBuf::from("/home/u/.local/share/doneyet/completions"))
        );
    }

    #[test]
    fn install_dir_is_none_without_any_anchor() {
        let dir = install_dir_with(|_| None);
        assert_eq!(dir, None);
    }

    #[test]
    fn install_dir_ignores_empty_env_values() {
        let dir = install_dir_with(env(&[
            ("DONEYET_COMPLETIONS_DIR", ""),
            ("XDG_DATA_HOME", "/xdg"),
            ("HOME", "/home/u"),
        ]));
        assert_eq!(dir, Some(PathBuf::from("/xdg/doneyet/completions")));
    }

    #[test]
    fn enable_instruction_matches_each_shell() {
        let file = Path::new("/c/script");
        assert_eq!(enable_instruction(Shell::Bash, file), "source /c/script");
        assert_eq!(enable_instruction(Shell::Zsh, file), "source /c/script");
        assert_eq!(enable_instruction(Shell::Fish, file), "source /c/script");
        assert_eq!(enable_instruction(Shell::PowerShell, file), ". /c/script");
        assert_eq!(
            enable_instruction(Shell::Elvish, file),
            "eval (cat /c/script)"
        );
    }

    #[test]
    fn install_writes_the_script_under_the_shell_file_name() {
        let dir = scratch("ok").join("nested");
        let file = install(Shell::Zsh, &dir).expect("installed");
        assert_eq!(file, dir.join("_doneyet"));
        let mut expected = Vec::new();
        write_script(Shell::Zsh, &mut expected);
        assert_eq!(std::fs::read(&file).expect("written"), expected);
        let _ = std::fs::remove_dir_all(dir.parent().expect("parent"));
    }

    #[test]
    fn install_explains_a_directory_it_cannot_create() {
        let blocker = scratch("blocked");
        std::fs::write(&blocker, "a file, not a directory").expect("blocker");
        let dir = blocker.join("completions");
        let error = install(Shell::Bash, &dir).expect_err("cannot create under a file");
        assert_eq!(
            error.to_string(),
            format!(
                "could not create the completions directory {}",
                dir.display()
            )
        );
        let _ = std::fs::remove_file(&blocker);
    }

    #[test]
    fn install_explains_a_file_it_cannot_write() {
        let dir = scratch("unwritable");
        std::fs::create_dir_all(dir.join("doneyet.fish")).expect("directory in the way");
        let error = install(Shell::Fish, &dir).expect_err("cannot overwrite a directory");
        assert_eq!(
            error.to_string(),
            format!(
                "could not write the completion file {}",
                dir.join("doneyet.fish").display()
            )
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
