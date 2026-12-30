use crate::identity::to_hex;
use anyhow::{Context, Result, ensure};
use reqwest::Client;
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{path::Path, time::Duration};
use tokio::{fs::File, io::AsyncWriteExt};

const LATEST_RELEASE: &str = "https://api.github.com/repos/walefy/wa-sharing/releases/latest";
const DOWNLOADS: &str = "https://github.com/walefy/wa-sharing/releases/download/";
const CLIENT_NAME: &str = "wa-sharing";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const READ_TIMEOUT: Duration = Duration::from_secs(30);
const NO_SPACE_OR_PERMISSION: &str =
    "Não foi possível gravar na pasta do app. Mova o app para uma pasta sua e tente de novo.";

#[derive(Deserialize)]
struct Published {
    tag_name: String,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    digest: Option<String>,
    browser_download_url: String,
}

pub struct Release {
    pub version: Version,
    asset: Asset,
}

impl Release {
    pub async fn newer_than_this() -> Result<Option<Self>> {
        let published = client()?
            .get(LATEST_RELEASE)
            .send()
            .await
            .and_then(|response| response.error_for_status())
            .context("Não foi possível procurar atualizações.")?
            .json()
            .await?;
        Self::from_published(published, env!("CARGO_PKG_VERSION"))
    }

    fn from_published(published: Published, current: &str) -> Result<Option<Self>> {
        let version = Version::parse(published.tag_name.trim_start_matches('v'))?;
        let is_newer = version > Version::parse(current)?;
        let mut assets = published.assets.into_iter();
        let asset = assets.find(|asset| {
            asset.name == super::package::ASSET && asset.browser_download_url.starts_with(DOWNLOADS)
        });
        Ok(asset
            .filter(|_| is_newer)
            .map(|asset| Self { version, asset }))
    }

    pub async fn download(&self, path: &Path, on_progress: impl Fn(u64)) -> Result<()> {
        let expected = self.asset.digest.as_deref();
        let expected = expected.context("A versão nova veio sem o código de conferência.")?;
        let mut response = client()?
            .get(&self.asset.browser_download_url)
            .send()
            .await?
            .error_for_status()?;
        let mut file = File::create(path).await.context(NO_SPACE_OR_PERMISSION)?;
        let mut hasher = Sha256::new();
        let mut received = 0;
        let mut last_percent = 0;
        while let Some(chunk) = response
            .chunk()
            .await
            .context("O download parou. Confira sua internet e tente de novo.")?
        {
            received += chunk.len() as u64;
            ensure!(
                received <= self.asset.size,
                "O arquivo baixado está errado."
            );
            hasher.update(&chunk);
            file.write_all(&chunk)
                .await
                .context(NO_SPACE_OR_PERMISSION)?;
            let percent = received * 100 / self.asset.size.max(1);
            if percent != last_percent {
                last_percent = percent;
                on_progress(percent);
            }
        }
        file.sync_all().await.context(NO_SPACE_OR_PERMISSION)?;
        let digest = format!("sha256:{}", to_hex(&hasher.finalize()));
        ensure!(
            digest == expected,
            "O arquivo baixado não confere com o original. Tente de novo."
        );
        Ok(())
    }
}

fn client() -> Result<Client> {
    let client = Client::builder()
        .user_agent(CLIENT_NAME)
        .https_only(true)
        .connect_timeout(CONNECT_TIMEOUT)
        .read_timeout(READ_TIMEOUT)
        .build()?;
    Ok(client)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn published(tag: &str, url: &str) -> Published {
        Published {
            tag_name: tag.into(),
            assets: vec![Asset {
                name: super::super::package::ASSET.into(),
                size: 10,
                digest: None,
                browser_download_url: url.into(),
            }],
        }
    }

    #[test]
    fn only_newer_versions_from_this_project_are_offered() {
        let good_url = format!("{DOWNLOADS}v0.1.10/app");
        let offered = |tag, url| {
            Release::from_published(published(tag, url), "0.1.9")
                .unwrap()
                .is_some()
        };
        assert!(offered("v0.1.10", &good_url));
        assert!(!offered("v0.1.9", &good_url));
        assert!(!offered("v0.1.8", &good_url));
        assert!(!offered("v0.1.10", "https://example.com/app"));
    }

    #[tokio::test]
    #[ignore = "usa a internet e baixa a versão publicada"]
    async fn downloads_the_published_version() {
        let published = client().unwrap().get(LATEST_RELEASE).send().await.unwrap();
        let mut published: Published = published.json().await.unwrap();
        published.tag_name = "v999.0.0".into();
        let mut release = Release::from_published(published, "0.1.0")
            .unwrap()
            .unwrap();
        let path = std::env::temp_dir().join(format!("wa-download-{}", rand::random::<u64>()));
        release.download(&path, |_| {}).await.unwrap();
        assert_eq!(path.metadata().unwrap().len(), release.asset.size);

        release.asset.digest = Some("sha256:00".into());
        assert!(release.download(&path, |_| {}).await.is_err());
        std::fs::remove_file(path).unwrap();
    }
}
