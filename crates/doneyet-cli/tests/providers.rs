use std::path::{Path, PathBuf};
use std::process::Command;

use doneyet_act::TapMode;
use doneyet_cli::provider::{
    self, Feature, OpenRequest, Opened, ProviderAdapter, Target, default_branch, github, require,
    select, select_for,
};
use doneyet_core::model::RepoRef;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("doneyet-providers-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch");
    dir.canonicalize().expect("canonical")
}

fn git_repo(name: &str, remote: Option<&str>) -> PathBuf {
    let dir = scratch(name);
    let git = |args: &[&str]| {
        let args: Vec<&str> = ["-c", "user.name=t", "-c", "user.email=t@t"]
            .into_iter()
            .chain(args.iter().copied())
            .collect();
        assert!(
            Command::new("git")
                .args(args)
                .current_dir(&dir)
                .output()
                .expect("git")
                .status
                .success()
        );
    };
    git(&["init", "-q", "-b", "feat/x"]);
    git(&["commit", "-q", "--allow-empty", "-m", "start"]);
    if let Some(url) = remote {
        git(&["remote", "add", "origin", url]);
    }
    dir
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../providers/act/fixtures")
        .join(name)
}

fn acme() -> RepoRef {
    RepoRef {
        owner: "acme".to_string(),
        name: "api".to_string(),
    }
}

#[test]
fn targets_name_their_resource() {
    assert_eq!(
        Target::parse(Some("acme/api")).unwrap(),
        Target::Slug(acme())
    );
    for url in [
        "https://github.com/acme/api",
        "git@github.com:acme/api.git",
        "ssh://git@github.com/acme/api",
    ] {
        assert_eq!(
            Target::parse(Some(url)).unwrap(),
            Target::Url(url.to_string())
        );
    }
    assert_eq!(Target::parse(Some("-")).unwrap(), Target::Stdin);
    let dir = scratch("target");
    assert_eq!(
        Target::parse(Some(dir.to_str().unwrap())).unwrap(),
        Target::Local(dir.clone())
    );
    let file = dir.join("run.jsonl");
    std::fs::write(&file, "").unwrap();
    assert_eq!(
        Target::parse(Some(file.to_str().unwrap())).unwrap(),
        Target::Stream(file)
    );
    assert_eq!(
        Target::parse(None).unwrap(),
        Target::Local(std::env::current_dir().unwrap())
    );
    let error = Target::parse(Some("not a target")).unwrap_err();
    assert!(error.to_string().contains("OWNER/NAME"), "{error}");
}

struct Fake {
    name: &'static str,
    claims: bool,
}

#[async_trait::async_trait]
impl ProviderAdapter for Fake {
    fn name(&self) -> &'static str {
        self.name
    }
    fn about(&self) -> &'static str {
        "fake"
    }
    fn supports(&self, feature: Feature) -> bool {
        feature == Feature::Commits
    }
    fn claims(&self, _target: &Target) -> bool {
        self.claims
    }
    async fn open(&self, _request: OpenRequest<'_>) -> anyhow::Result<Option<Opened>> {
        unreachable!("selection never opens")
    }
}

#[test]
fn the_first_adapter_that_claims_the_target_wins() {
    let (a, b, c) = (
        Fake {
            name: "a",
            claims: false,
        },
        Fake {
            name: "b",
            claims: true,
        },
        Fake {
            name: "c",
            claims: true,
        },
    );
    let adapters: [&dyn ProviderAdapter; 3] = [&a, &b, &c];
    let chosen = select(&adapters, &Target::Stdin, None).unwrap();
    assert_eq!(chosen.name(), "b");
}

#[test]
fn detection_skips_adapters_that_lack_what_the_command_needs() {
    let (a, b) = (
        Fake {
            name: "a",
            claims: true,
        },
        Fake {
            name: "b",
            claims: true,
        },
    );
    struct Full(Fake);
    #[async_trait::async_trait]
    impl ProviderAdapter for Full {
        fn name(&self) -> &'static str {
            self.0.name
        }
        fn about(&self) -> &'static str {
            "full"
        }
        fn supports(&self, _feature: Feature) -> bool {
            true
        }
        fn claims(&self, target: &Target) -> bool {
            self.0.claims(target)
        }
        async fn open(&self, _request: OpenRequest<'_>) -> anyhow::Result<Option<Opened>> {
            unreachable!("selection never opens")
        }
    }
    let b = Full(b);
    let adapters: [&dyn ProviderAdapter; 2] = [&a, &b];
    let chosen = select_for(&adapters, &Target::Stdin, None, &[Feature::Rerun]).unwrap();
    assert_eq!(chosen.name(), "b");
    let only_a: [&dyn ProviderAdapter; 1] = [&a];
    let chosen = select_for(&only_a, &Target::Stdin, None, &[Feature::Rerun]).unwrap();
    assert_eq!(
        chosen.name(),
        "a",
        "falls back so the caller can explain what is missing"
    );
}

#[test]
fn an_explicit_provider_overrides_detection() {
    let (a, b) = (
        Fake {
            name: "a",
            claims: false,
        },
        Fake {
            name: "b",
            claims: true,
        },
    );
    let adapters: [&dyn ProviderAdapter; 2] = [&a, &b];
    assert_eq!(
        select(&adapters, &Target::Stdin, Some("a")).unwrap().name(),
        "a"
    );
    let error = select(&adapters, &Target::Stdin, Some("gitlab"))
        .err()
        .expect("unknown provider");
    assert!(error.to_string().contains("a, b"), "{error}");
}

#[test]
fn an_unclaimed_target_asks_for_a_provider() {
    let a = Fake {
        name: "a",
        claims: false,
    };
    let adapters: [&dyn ProviderAdapter; 1] = [&a];
    let error = select(&adapters, &Target::Slug(acme()), None)
        .err()
        .expect("unclaimed");
    assert!(error.to_string().contains("--provider"), "{error}");
}

#[test]
fn features_an_adapter_lacks_are_refused_by_flag() {
    let a = Fake {
        name: "a",
        claims: true,
    };
    assert!(require(&a, Feature::Commits).is_ok());
    let error = require(&a, Feature::PullRequests).unwrap_err();
    assert_eq!(error.to_string(), "--pr isn't available for a runs");
    let error = require(&a, Feature::Rerun).unwrap_err();
    assert_eq!(error.to_string(), "rerun isn't available for a runs");
}

#[test]
fn the_registry_tries_act_before_github() {
    assert_eq!(provider::names(), ["act", "github"]);
}

#[test]
fn github_claims_repositories_on_github() {
    let github = provider::find("github").unwrap();
    assert!(github.claims(&Target::Slug(acme())));
    assert!(github.claims(&Target::Url("https://github.com/acme/api".to_string())));
    assert!(!github.claims(&Target::Url("https://gitlab.com/acme/api".to_string())));
    assert!(github.claims(&Target::Local(git_repo(
        "gh-remote",
        Some("git@github.com:acme/api.git")
    ))));
    assert!(!github.claims(&Target::Local(git_repo("no-remote", None))));
    assert!(!github.claims(&Target::Stdin));
    assert!(!github.claims(&Target::Stream(fixture("fail.jsonl"))));
}

#[test]
fn act_claims_act_streams_and_stdin() {
    let act = provider::find("act").unwrap();
    assert!(act.claims(&Target::Stream(fixture("fail.jsonl"))));
    assert!(act.claims(&Target::Stdin));
    let recording = scratch("recording").join("rec.jsonl");
    std::fs::write(&recording, "{\"v\":1,\"kind\":\"render\"}\n").unwrap();
    assert!(
        !act.claims(&Target::Stream(recording)),
        "doneyet recordings are not act streams"
    );
    assert!(!act.claims(&Target::Slug(acme())));
    assert!(
        !act.claims(&Target::Local(scratch("idle"))),
        "a directory without a running act"
    );
}

#[test]
fn act_supports_none_of_the_github_only_features() {
    let act = provider::find("act").unwrap();
    for feature in [
        Feature::BranchFilter,
        Feature::Commits,
        Feature::PullRequests,
        Feature::RunIds,
        Feature::Webhooks,
        Feature::Rerun,
        Feature::Cancel,
    ] {
        assert!(!act.supports(feature), "{feature:?}");
    }
    let github = provider::find("github").unwrap();
    assert!(github.supports(Feature::Rerun) && github.supports(Feature::Commits));
}

#[test]
fn every_refused_feature_names_its_flag() {
    struct Nothing;
    #[async_trait::async_trait]
    impl ProviderAdapter for Nothing {
        fn name(&self) -> &'static str {
            "none"
        }
        fn about(&self) -> &'static str {
            "none"
        }
        fn supports(&self, _feature: Feature) -> bool {
            false
        }
        fn claims(&self, _target: &Target) -> bool {
            false
        }
        async fn open(&self, _request: OpenRequest<'_>) -> anyhow::Result<Option<Opened>> {
            unreachable!("never opened")
        }
    }
    for (feature, flag) in [
        (Feature::BranchFilter, "--branch"),
        (Feature::Commits, "--commit"),
        (Feature::PullRequests, "--pr"),
        (Feature::RunIds, "--run-id"),
        (Feature::Webhooks, "--webhook"),
        (Feature::Rerun, "rerun"),
        (Feature::Cancel, "cancel"),
    ] {
        let error = require(&Nothing, feature).unwrap_err();
        assert_eq!(
            error.to_string(),
            format!("{flag} isn't available for none runs")
        );
    }
}

#[test]
fn an_unclaimed_url_is_named_in_the_error() {
    let a = Fake {
        name: "a",
        claims: false,
    };
    let adapters: [&dyn ProviderAdapter; 1] = [&a];
    let url = Target::Url("https://gitlab.com/acme/api".to_string());
    let error = select(&adapters, &url, None).err().expect("unclaimed");
    assert!(
        error.to_string().contains("https://gitlab.com/acme/api"),
        "{error}"
    );
}

#[test]
fn github_reads_the_repository_from_any_github_shaped_target() {
    assert_eq!(github::repo_of(&Target::Slug(acme())).unwrap(), acme());
    assert_eq!(
        github::repo_of(&Target::Url("git@github.com:acme/api.git".to_string())).unwrap(),
        acme()
    );
    let checkout = git_repo("gh-repo-of", Some("https://github.com/acme/api.git"));
    assert_eq!(github::repo_of(&Target::Local(checkout)).unwrap(), acme());
}

#[test]
fn github_explains_targets_it_cannot_read() {
    let no_remote = github::repo_of(&Target::Local(git_repo("gh-none", None))).unwrap_err();
    assert!(
        no_remote.to_string().contains("no origin remote"),
        "{no_remote}"
    );
    let odd = git_repo("gh-odd", Some("https://github.com/a/b/c"));
    let odd = github::repo_of(&Target::Local(odd)).unwrap_err();
    assert!(odd.to_string().contains("could not derive"), "{odd}");
    let url = github::repo_of(&Target::Url("https://example.com/x".to_string())).unwrap_err();
    assert!(
        url.to_string().contains("not a GitHub repository URL"),
        "{url}"
    );
    let stdin = github::repo_of(&Target::Stdin).unwrap_err();
    assert!(
        stdin.to_string().contains("GitHub runs come from"),
        "{stdin}"
    );
}

#[test]
fn the_branch_defaults_to_the_checked_out_one_only_for_directories() {
    let checkout = git_repo("branch", Some("https://github.com/acme/api.git"));
    assert_eq!(
        default_branch(&Target::Local(checkout.clone()), None).as_deref(),
        Some("feat/x")
    );
    assert_eq!(
        default_branch(&Target::Local(checkout), Some("main".to_string())).as_deref(),
        Some("main")
    );
    assert_eq!(default_branch(&Target::Slug(acme()), None), None);
    assert_eq!(default_branch(&Target::Stdin, None), None);
}

#[test]
fn act_says_how_much_it_can_see() {
    use doneyet_cli::provider::act::mode_notes;
    assert!(mode_notes(None).is_empty());
    let stream = mode_notes(Some(&TapMode::Stream(PathBuf::from("/tmp/a.jsonl"))));
    assert_eq!(stream, ["following act's output in /tmp/a.jsonl"]);
    let docker = mode_notes(Some(&TapMode::Docker { rm: false }));
    assert_eq!(docker.len(), 1);
    assert!(docker[0].contains("act --json > .act.jsonl"), "{docker:?}");
    let rm = mode_notes(Some(&TapMode::Docker { rm: true }));
    assert_eq!(rm.len(), 2);
    assert!(rm[1].contains("--rm"), "{rm:?}");
}
