use doneyet_core::model::RepoRef;
use std::str::FromStr;

pub fn origin_remote_in(dir: &std::path::Path) -> Option<String> {
    git_stdout(
        std::process::Command::new("git")
            .args(["remote", "get-url", "origin"])
            .current_dir(dir),
    )
}

pub fn detect_branch_in(dir: &std::path::Path) -> Option<String> {
    git_stdout(
        std::process::Command::new("git")
            .args(["symbolic-ref", "--short", "HEAD"])
            .current_dir(dir),
    )
}

pub fn git_stdout(command: &mut std::process::Command) -> Option<String> {
    command
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
        .filter(|text| !text.is_empty())
}

pub fn from_remote_url(url: &str) -> Option<RepoRef> {
    let trimmed = url.trim().trim_end_matches(".git");
    let path = if let Some(rest) = trimmed.strip_prefix("https://github.com/") {
        rest
    } else if let Some(rest) = trimmed.strip_prefix("git@github.com:") {
        rest
    } else if let Some(rest) = trimmed.strip_prefix("ssh://git@github.com/") {
        rest
    } else {
        trimmed
    };
    RepoRef::from_str(path.trim_end_matches('/')).ok()
}
