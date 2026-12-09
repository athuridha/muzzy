use crate::Result;
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};
use ureq::{
    Agent,
    tls::{RootCerts, TlsConfig, TlsProvider},
};

const API: &str = "https://api.github.com/repos/athuridha/muzzy/releases/latest";
const DOWNLOAD_ROOT: &str = "https://github.com/athuridha/muzzy/releases/download";
const MAX_SIZE: u64 = 64 * 1024 * 1024;

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    state: String,
    digest: Option<String>,
    browser_download_url: String,
}

#[derive(Clone)]
pub(crate) struct Update {
    pub(crate) version: Version,
    filename: String,
    url: String,
    size: u64,
    digest: String,
}

fn agent(seconds: u64) -> Agent {
    Agent::config_builder()
        .https_only(true)
        .max_redirects(5)
        .timeout_connect(Some(Duration::from_secs(8)))
        .timeout_global(Some(Duration::from_secs(seconds)))
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .build()
        .into()
}

pub(crate) fn check() -> Result<Option<Update>> {
    check_against(&Version::parse(env!("CARGO_PKG_VERSION"))?)
}

fn check_against(current: &Version) -> Result<Option<Update>> {
    let mut response = agent(15)
        .get(API)
        .header("User-Agent", concat!("Muzzy/", env!("CARGO_PKG_VERSION")))
        .header("Accept", "application/vnd.github+json")
        .call()?;
    let release: Release = response
        .body_mut()
        .with_config()
        .limit(256 * 1024)
        .read_json()?;
    select(release, current)
}

fn select(release: Release, current: &Version) -> Result<Option<Update>> {
    let Some(tag) = release.tag_name.strip_prefix('v') else {
        return Err("The update has an invalid version tag.".into());
    };
    let version = Version::parse(tag)?;
    if release.draft || release.prerelease || !version.pre.is_empty() || &version <= current {
        return Ok(None);
    }
    if !version.build.is_empty() {
        return Err("The update has an unsupported version tag.".into());
    }
    let filename = format!("Muzzy-{version}-Setup-Windows-x64.exe");
    let url = format!("{DOWNLOAD_ROOT}/v{version}/{filename}");
    let asset = release
        .assets
        .into_iter()
        .find(|asset| {
            asset.name == filename && asset.browser_download_url == url && asset.state == "uploaded"
        })
        .ok_or("The release does not have a Windows x64 installer.")?;
    let digest = asset
        .digest
        .as_deref()
        .and_then(|hash| hash.strip_prefix("sha256:"))
        .filter(|hash| hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .ok_or("GitHub did not provide a SHA-256 checksum for the installer.")?
        .to_ascii_lowercase();
    if !(1..=MAX_SIZE).contains(&asset.size) {
        return Err("The release reports an invalid installer size.".into());
    }
    Ok(Some(Update {
        version,
        filename,
        url,
        size: asset.size,
        digest,
    }))
}

pub(crate) struct Installer {
    pub(crate) update: Update,
    path: PathBuf,
    temporary: PathBuf,
    launched: bool,
}

impl Installer {
    pub(crate) fn launch(&mut self) -> Result<()> {
        verify(File::open(&self.path)?, &mut io::sink(), &self.update)?;
        std::process::Command::new(&self.path).spawn()?;
        self.launched = true;
        Ok(())
    }
}

impl Drop for Installer {
    fn drop(&mut self) {
        if !self.launched {
            let _ = fs::remove_file(&self.path);
            let _ = fs::remove_dir(&self.temporary);
        }
    }
}

pub(crate) fn download(update: Update) -> Result<Installer> {
    let mut nonce = [0; 16];
    getrandom::fill(&mut nonce).map_err(|err| err.to_string())?;
    let temporary =
        std::env::temp_dir().join(format!("muzzy-update-{:032x}", u128::from_le_bytes(nonce)));
    fs::create_dir(&temporary)?;
    let installer = Installer {
        path: temporary.join(&update.filename),
        temporary,
        update,
        launched: false,
    };
    download_to(&installer.path, &installer.update)?;
    Ok(installer)
}

fn download_to(path: &Path, update: &Update) -> Result<()> {
    let mut response = agent(120)
        .get(&update.url)
        .header("User-Agent", concat!("Muzzy/", env!("CARGO_PKG_VERSION")))
        .call()?;
    let mut file = File::options().write(true).create_new(true).open(path)?;
    verify(response.body_mut().as_reader(), &mut file, update)?;
    file.sync_all()?;
    Ok(())
}

fn verify(mut reader: impl Read, output: &mut impl Write, update: &Update) -> Result<()> {
    let mut hash = Sha256::new();
    let mut bytes = 0;
    let mut buf = [0; 32 * 1024];
    loop {
        let count = reader.read(&mut buf)?;
        if count == 0 {
            break;
        }
        bytes += count as u64;
        if bytes > update.size {
            return Err("The downloaded installer is larger than expected.".into());
        }
        hash.update(&buf[..count]);
        output.write_all(&buf[..count])?;
    }
    if bytes != update.size || format!("{:x}", hash.finalize()) != update.digest {
        return Err("The installer did not match GitHub's SHA-256 checksum.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "downloads the current public installer from GitHub"]
    fn verifies_a_github_release_download_without_running_it() -> Result<()> {
        let old = Version::new(0, 0, 0);
        let update = check_against(&old)?.ok_or("No public update was found")?;
        let installer = download(update)?;
        verify(
            File::open(&installer.path)?,
            &mut io::sink(),
            &installer.update,
        )?;
        assert!(check_against(&installer.update.version)?.is_none());
        Ok(())
    }

    #[test]
    fn rejects_changed_installer_bytes() {
        let update = Update {
            version: Version::new(1, 0, 0),
            filename: String::new(),
            url: String::new(),
            size: 4,
            digest: format!("{:x}", Sha256::digest(b"MZ12")),
        };
        assert!(verify(&b"MZ12"[..], &mut io::sink(), &update).is_ok());
        assert!(verify(&b"MZ34"[..], &mut io::sink(), &update).is_err());
        assert!(verify(&b"MZ123"[..], &mut io::sink(), &update).is_err());
    }
}
