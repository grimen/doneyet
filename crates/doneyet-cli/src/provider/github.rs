use std::sync::Arc;

use doneyet_core::model::RepoRef;
use doneyet_core::ports::PushSource;
use doneyet_github::{GithubConfig, GithubProvider};

use super::{Feature, OpenRequest, Opened, ProviderAdapter, Shared, Target};
use crate::repo;

pub struct Github;

pub fn repo_of(target: &Target) -> anyhow::Result<RepoRef> {
    match target {
        Target::Slug(repo) => Ok(repo.clone()),
        Target::Url(url) => repo::from_remote_url(url)
            .ok_or_else(|| anyhow::anyhow!("{url:?} is not a GitHub repository URL")),
        Target::Local(dir) => {
            let url = repo::origin_remote_in(dir).ok_or_else(|| {
                anyhow::anyhow!(
                    "no OWNER/NAME given and no origin remote found in {}",
                    dir.display()
                )
            })?;
            repo::from_remote_url(&url)
                .ok_or_else(|| anyhow::anyhow!("could not derive OWNER/NAME from remote {url:?}"))
        }
        Target::Stream(_) | Target::Stdin => {
            anyhow::bail!("GitHub runs come from OWNER/NAME, a GitHub URL or a git directory")
        }
    }
}

#[async_trait::async_trait]
impl ProviderAdapter for Github {
    fn name(&self) -> &'static str {
        "github"
    }

    fn about(&self) -> &'static str {
        "GitHub Actions: OWNER/NAME, a github.com URL, or a directory whose origin is on GitHub"
    }

    fn supports(&self, _feature: Feature) -> bool {
        true
    }

    fn claims(&self, target: &Target) -> bool {
        matches!(target, Target::Slug(_) | Target::Url(_) | Target::Local(_))
            && repo_of(target).is_ok()
    }

    async fn open(&self, request: OpenRequest<'_>) -> anyhow::Result<Option<Opened>> {
        let repo = repo_of(request.target)?;
        let token = request
            .common
            .token
            .clone()
            .or_else(doneyet_github::token::resolve_from_environment);
        let github = GithubConfig {
            api_base: request
                .common
                .api_base
                .clone()
                .or_else(|| request.config.api_base.clone())
                .unwrap_or_else(|| doneyet_github::DEFAULT_API_BASE.to_string()),
            token,
            ..GithubConfig::default()
        };
        let provider = Arc::new(GithubProvider::new(repo.clone(), github)?);
        let push: Option<Box<dyn PushSource>> = match request.webhook {
            Some((addr, secret)) => {
                let webhook = doneyet_github::webhook::WebhookPush::start(&addr, secret).await?;
                eprintln!(
                    "doneyet: webhook listening on http://{}/",
                    webhook.local_addr()
                );
                Some(Box::new(webhook))
            }
            None => None,
        };
        Ok(Some(Opened {
            repo,
            provider: Shared(provider.clone()),
            writer: Some(provider),
            push,
            pinned_run: None,
            poll: None,
        }))
    }
}
