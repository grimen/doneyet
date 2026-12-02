use anyhow::Context;
use serde::Deserialize;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

const DEFAULT_CONFIG: &str = r#"interval = 3        # poll interval (watch and dash), seconds
theme = "ascii"     # built-in theme name or path to a JSON theme file
notify = true       # fire notify-send when a watched run finishes
api_base = "https://github.example/api/v3"   # GitHub API base URL
"#;

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
pub struct Config {
    #[serde(default)]
    pub interval: Option<u64>,
    #[serde(default)]
    pub theme: Option<String>,
    #[serde(default)]
    pub notify: Option<bool>,
    #[serde(default)]
    pub api_base: Option<String>,
    #[serde(default)]
    pub provider: Option<String>,
    #[serde(default)]
    pub layout: Option<String>,
}

impl Config {
    pub fn load() -> anyhow::Result<Config> {
        for path in candidate_paths() {
            let contents = match std::fs::read_to_string(&path) {
                Ok(contents) => contents,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => {
                    return Err(anyhow::anyhow!("cannot read {}: {error}", path.display()));
                }
            };
            let config = toml::from_str(&contents)
                .map_err(|error| anyhow::anyhow!("invalid config {}: {error}", path.display()))?;
            return Ok(config);
        }
        Ok(Config::default())
    }

    pub fn theme_or(&self, cli: Option<String>) -> String {
        cli.or_else(|| self.theme.clone())
            .unwrap_or_else(|| "default".to_string())
    }

    pub fn interval_or(&self, cli: Option<u64>, default: u64) -> u64 {
        cli.or(self.interval).unwrap_or(default)
    }

    pub fn notify_or(&self, cli: bool) -> bool {
        cli || self.notify.unwrap_or(false)
    }
}

fn candidate_paths() -> Vec<PathBuf> {
    candidate_paths_with(std::env::var_os("DONEYET_CONFIG"), std::env::var_os("HOME"))
}

fn candidate_paths_with(config_env: Option<OsString>, home: Option<OsString>) -> Vec<PathBuf> {
    config_env
        .map(PathBuf::from)
        .into_iter()
        .chain(home.map(|home| home_default_path(&home)))
        .collect()
}

fn home_default_path(home: &OsStr) -> PathBuf {
    PathBuf::from(home)
        .join(".config")
        .join("doneyet")
        .join("config.toml")
}

pub fn effective_path() -> anyhow::Result<PathBuf> {
    candidate_paths()
        .into_iter()
        .next()
        .context("cannot determine the config path: set DONEYET_CONFIG or HOME")
}

pub fn write_default(path: &Path, force: bool) -> anyhow::Result<()> {
    if !force && path.exists() {
        anyhow::bail!(
            "config already exists at {} (use --force to overwrite)",
            path.display()
        );
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("cannot create {}", parent.display()))?;
    }
    std::fs::write(path, DEFAULT_CONFIG)
        .with_context(|| format!("cannot write {}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn doneyet_config_is_the_first_candidate() {
        let paths = candidate_paths_with(
            Some(OsString::from("/tmp/custom.toml")),
            Some(OsString::from("/home/me")),
        );
        assert_eq!(
            paths,
            vec![
                PathBuf::from("/tmp/custom.toml"),
                PathBuf::from("/home/me/.config/doneyet/config.toml"),
            ]
        );
    }

    #[test]
    fn home_default_is_the_only_candidate_without_doneyet_config() {
        let paths = candidate_paths_with(None, Some(OsString::from("/home/me")));
        assert_eq!(
            paths,
            vec![PathBuf::from("/home/me/.config/doneyet/config.toml")]
        );
    }

    #[test]
    fn no_candidates_without_env_or_home() {
        assert!(candidate_paths_with(None, None).is_empty());
    }
}
