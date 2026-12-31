use crate::Workspace;
use anyhow::{Context as _, Result, ensure};
use gpui::{Context, Window};
use reqwest::blocking::Client;
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{BufReader, Read, Write},
    path::PathBuf,
    time::Duration,
};

mod install;
#[cfg(test)]
mod tests;

const LATEST: &str = "https://api.github.com/repos/m-finder/giorgio-hexo/releases/latest";
const DOWNLOAD: &str = "https://github.com/m-finder/giorgio-hexo/releases/download";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub enum State {
    Idle,
    Checking,
    Current,
    Downloading(u8),
    Installing,
    Installed(PathBuf),
    Failed(String),
    Manual(PathBuf, String),
}

impl State {
    pub fn can_check(&self) -> bool {
        matches!(
            self,
            Self::Idle | Self::Current | Self::Failed(_) | Self::Manual(..)
        )
    }

    fn should_check(&self, manual: bool, last: Option<&str>, today: &str) -> bool {
        self.can_check() && (manual || last != Some(today))
    }
}

#[derive(Deserialize)]
struct GithubRelease {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Clone, Deserialize, Serialize)]
struct Asset {
    name: String,
    size: u64,
    digest: Option<String>,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Release {
    tag: String,
    asset: Asset,
}

fn package_name(version: &str, os: &str, arch: &str) -> Result<String> {
    ensure!(matches!(arch, "x86_64" | "aarch64"), "暂不支持当前架构");
    let suffix = match os {
        "macos" => "apple-darwin.dmg",
        "windows" => "pc-windows-msvc.zip",
        "linux" => "unknown-linux-gnu.tar.gz",
        _ => anyhow::bail!("暂不支持当前系统"),
    };
    Ok(format!("giorgio-hexo-{version}-{arch}-{suffix}"))
}

fn newer_package(tag: &str, current: &str) -> Result<Option<String>> {
    let version = Version::parse(tag.strip_prefix('v').unwrap_or(tag)).context("版本号无效")?;
    if !version.pre.is_empty() || !version.cmp_precedence(&Version::parse(current)?).is_gt() {
        return Ok(None);
    }
    package_name(&version.to_string(), env::consts::OS, env::consts::ARCH).map(Some)
}

impl GithubRelease {
    fn select(self, current: &str) -> Result<Option<Release>> {
        if self.draft || self.prerelease {
            return Ok(None);
        }
        let Some(name) = newer_package(&self.tag_name, current)? else {
            return Ok(None);
        };
        let asset = self
            .assets
            .into_iter()
            .find(|a| a.name == name)
            .context("新版本暂无适用的安装包")?;
        let release = Release {
            tag: self.tag_name,
            asset,
        };
        release.checksum()?;
        Ok(Some(release))
    }
}

fn client(timeout: u64) -> Result<Client> {
    Ok(Client::builder()
        .https_only(true)
        .user_agent(concat!("giorgio-hexo/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(timeout))
        .build()?)
}

fn check(current: &str) -> Result<Option<Release>> {
    let response = client(20)?.get(LATEST).send()?.error_for_status()?;
    let release: GithubRelease =
        serde_json::from_reader(BufReader::new(response.take(2 * 1024 * 1024)))?;
    release.select(current)
}

impl Release {
    pub fn version(&self) -> &str {
        self.tag.strip_prefix('v').unwrap_or(&self.tag)
    }

    fn checksum(&self) -> Result<[u8; 32]> {
        ensure!(
            (1..=256 * 1024 * 1024).contains(&self.asset.size),
            "安装包大小无效"
        );
        let digest = self
            .asset
            .digest
            .as_deref()
            .and_then(|s| s.strip_prefix("sha256:"))
            .context("安装包缺少 SHA-256 校验值")?;
        let mut bytes = [0; 32];
        hex::decode_to_slice(digest, &mut bytes).context("安装包校验值无效")?;
        Ok(bytes)
    }

    fn validate(&self, current: &str) -> Result<()> {
        ensure!(
            newer_package(&self.tag, current)?.as_ref() == Some(&self.asset.name),
            "安装包不匹配"
        );
        self.checksum()?;
        Ok(())
    }

    fn copy_verified(
        &self,
        mut source: impl Read,
        mut output: impl Write,
        mut progress: impl FnMut(u8),
    ) -> Result<()> {
        let expected = self.checksum()?;
        let mut hash = Sha256::new();
        let mut buffer = [0; 64 * 1024];
        let mut received = 0;
        let mut percent = 0;
        loop {
            let count = source.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            received += count as u64;
            ensure!(received <= self.asset.size, "安装包大小不匹配");
            hash.update(&buffer[..count]);
            output.write_all(&buffer[..count])?;
            let next = (received * 100 / self.asset.size) as u8;
            if next != percent {
                percent = next;
                progress(percent);
            }
        }
        ensure!(received == self.asset.size, "安装包下载不完整");
        ensure!(hash.finalize().as_slice() == expected, "安装包校验失败");
        Ok(())
    }

    fn download(&self, current: &str, progress: impl FnMut(u8)) -> Result<tempfile::TempDir> {
        self.validate(current)?;
        let url = format!("{DOWNLOAD}/{}/{}", self.tag, self.asset.name);
        let response = client(300)?.get(url).send()?.error_for_status()?;
        let dir = tempfile::tempdir()?;
        let file = fs::File::create_new(dir.path().join(&self.asset.name))?;
        self.copy_verified(response, file, progress)?;
        Ok(dir)
    }
}

impl Workspace {
    pub fn schedule_updates(&mut self, cx: &mut Context<Self>) {
        self.prefs
            .available_update
            .take_if(|release| release.validate(VERSION).is_err());
        self.check_updates(false, cx);
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(60))
                    .await;
                if this
                    .update(cx, |this, cx| this.check_updates(false, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    pub fn check_updates(&mut self, manual: bool, cx: &mut Context<Self>) {
        let today = chrono::Local::now().date_naive().to_string();
        if !self
            .update
            .should_check(manual, self.prefs.last_update_check.as_deref(), &today)
        {
            return;
        }
        self.update = State::Checking;
        self.prefs.last_update_check = Some(today);
        self.prefs.store();
        cx.notify();
        let task = cx.background_executor().spawn(async { check(VERSION) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(release) => {
                        this.update = if let Some(release) = &release {
                            this.notify(
                                format!("发现新版本 {}，可在设置中更新", release.version()),
                                cx,
                            );
                            State::Idle
                        } else {
                            State::Current
                        };
                        this.prefs.available_update = release;
                        this.prefs.store();
                    }
                    Err(err) => this.update = State::Failed(format!("检查失败：{err}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn install_update(&mut self, cx: &mut Context<Self>) {
        let Some(release) = self
            .prefs
            .available_update
            .clone()
            .filter(|_| self.update.can_check())
        else {
            return;
        };
        self.update = State::Downloading(0);
        cx.notify();
        let (send, receive) = async_channel::unbounded();
        let task = cx.background_executor().spawn(async move {
            let dir = release.download(VERSION, |percent| {
                let _ = send.try_send(percent);
            })?;
            Ok::<_, anyhow::Error>((dir, release))
        });
        cx.spawn(async move |this, cx| {
            while let Ok(percent) = receive.recv().await {
                if this
                    .update(cx, |this, cx| {
                        this.update = State::Downloading(percent);
                        cx.notify();
                    })
                    .is_err()
                {
                    return;
                }
            }
            let state = match task.await {
                Ok((dir, release)) => {
                    if this
                        .update(cx, |this, cx| {
                            this.update = State::Installing;
                            cx.notify();
                        })
                        .is_err()
                    {
                        return;
                    }
                    cx.background_executor()
                        .spawn(async move {
                            let path = dir.path().join(&release.asset.name);
                            match install::install(&path, release.version()) {
                                Ok(path) => State::Installed(path),
                                Err(error) if error.is::<install::ManualInstall>() => {
                                    let _ = dir.keep();
                                    State::Manual(path, format!("{error:#}"))
                                }
                                Err(error) => State::Failed(format!("安装失败：{error}")),
                            }
                        })
                        .await
                }
                Err(err) => State::Failed(format!("下载失败：{err}")),
            };
            let _ = this.update(cx, |this, cx| {
                this.update = state;
                cx.notify();
            });
        })
        .detach();
    }

    pub fn restart_updated(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let State::Installed(path) = &self.update {
            let path = path.clone();
            if self.can_close(window, cx) {
                cx.set_restart_path(path);
                cx.restart();
            }
        }
    }
}
