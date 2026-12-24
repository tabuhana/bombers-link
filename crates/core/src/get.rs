// Gets a repo from GitHub: one exact version, as a zip. Without git, so a repo's own git settings never count.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use tempfile::TempDir;
use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

use crate::address::Address;
use crate::home::Home;
use crate::unpack::{Unpacked, unpack};

const MOST_ZIP: u64 = 2_000_000_000;

pub struct GitHub {
    agent: Agent,
    api: String,
    zips: String,
}

// What GitHub says about a repo, before anything is downloaded.
#[derive(Debug, Clone, PartialEq)]
pub struct Version {
    pub owner: String,
    pub name: String,
    pub about: Option<String>,
    pub archived: bool,
    pub commit: String,
    // Such as `2025-10-15`.
    pub day: String,
    // A folder in the repo, when the link was to one.
    pub folder: String,
}

pub struct Got {
    pub version: Version,
    pub unpacked: Unpacked,
    work: TempDir,
}

impl Got {
    pub fn files(&self) -> PathBuf {
        self.work.path().join("files")
    }
}

#[derive(Deserialize)]
struct RepoSays {
    name: String,
    owner: Owner,
    description: Option<String>,
    archived: bool,
    default_branch: String,
}

#[derive(Deserialize)]
struct Owner {
    login: String,
}

#[derive(Deserialize)]
struct CommitSays {
    sha: String,
    commit: Commit,
}

#[derive(Deserialize)]
struct Commit {
    committer: Committer,
}

#[derive(Deserialize)]
struct Committer {
    date: String,
}

impl Default for GitHub {
    fn default() -> Self {
        Self::at("https://api.github.com", "https://codeload.github.com", true)
    }
}

impl GitHub {
    fn at(api: &str, zips: &str, https_only: bool) -> Self {
        let tls = TlsConfig::builder().provider(TlsProvider::NativeTls).root_certs(RootCerts::PlatformVerifier).build();
        let agent = Agent::config_builder()
            .tls_config(tls)
            .https_only(https_only)
            .user_agent("bombers-link")
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_recv_response(Some(Duration::from_secs(60)))
            .timeout_per_read(Some(Duration::from_secs(60)))
            .build()
            .new_agent();
        Self { agent, api: api.into(), zips: zips.into() }
    }

    pub fn find(&self, address: &Address) -> Result<Version> {
        let whole = format!("{}/{}", address.owner, address.name);
        let repo: RepoSays = self
            .ask(&format!("{}/repos/{whole}", self.api), None)?
            .ok_or_else(|| anyhow!("GitHub has no public repo called {whole}"))?;
        let (commit, folder) = self.commit(&whole, &address.rest, &repo.default_branch)?;
        if commit.sha.len() != 40 || !commit.sha.chars().all(|c| c.is_ascii_hexdigit()) {
            bail!("GitHub's answer about {whole} makes no sense");
        }
        Ok(Version {
            owner: repo.owner.login,
            name: repo.name,
            about: repo.description.filter(|about| !about.trim().is_empty()),
            archived: repo.archived,
            commit: commit.sha,
            day: commit.commit.committer.date.chars().take(10).collect(),
            folder,
        })
    }

    // A branch can have slashes in its name, so where it ends and a folder starts is found by asking.
    fn commit(&self, whole: &str, rest: &[String], default: &str) -> Result<(CommitSays, String)> {
        let first = if rest.is_empty() { 0 } else { 1 };
        for long in first..=rest.len() {
            let wanted = if long == 0 { default.to_string() } else { rest[..long].join("/") };
            let found: Option<Vec<CommitSays>> =
                self.ask(&format!("{}/repos/{whole}/commits?per_page=1", self.api), Some(&wanted))?;
            if let Some(commit) = found.and_then(|commits| commits.into_iter().next()) {
                return Ok((commit, rest[long..].join("/")));
            }
        }
        match rest.first() {
            Some(wanted) => bail!("{whole} has no branch or version called {wanted}"),
            None => bail!("{whole} is empty"),
        }
    }

    fn ask<T: DeserializeOwned>(&self, url: &str, version: Option<&str>) -> Result<Option<T>> {
        let mut request = self.agent.get(url).header("Accept", "application/vnd.github+json");
        if let Some(version) = version {
            request = request.query("sha", version);
        }
        match request.call() {
            Ok(mut answer) => Ok(Some(answer.body_mut().read_json().context("GitHub's answer couldn't be read")?)),
            // No such thing, an empty repo, or a version that can't exist.
            Err(ureq::Error::StatusCode(404 | 409 | 422)) => Ok(None),
            Err(error) => Err(explain(error)),
        }
    }

    pub fn get(&self, version: Version, home: &Home) -> Result<Got> {
        let work = home.work()?;
        let zip = work.path().join("repo.zip");
        self.download(&format!("{}/{}/{}/zip/{}", self.zips, version.owner, version.name, version.commit), &zip)?;
        let files = work.path().join("files");
        std::fs::create_dir(&files)?;
        let unpacked = unpack(&zip, &files)?;
        Ok(Got { version, unpacked, work })
    }

    fn download(&self, url: &str, to: &Path) -> Result<()> {
        let answer = self.agent.get(url).call().map_err(explain)?;
        let mut body = answer.into_body().into_with_config().limit(MOST_ZIP).reader();
        io::copy(&mut body, &mut File::create_new(to)?).context("the download stopped before it was done")?;
        Ok(())
    }
}

fn explain(error: ureq::Error) -> anyhow::Error {
    match error {
        ureq::Error::StatusCode(403 | 429) => anyhow!("GitHub says this PC has asked too much for now. Try again in an hour"),
        ureq::Error::StatusCode(451) => anyhow!("GitHub has taken this repo down"),
        ureq::Error::StatusCode(code) => anyhow!("GitHub answered with an error ({code})"),
        ureq::Error::HostNotFound => anyhow!("GitHub can't be reached. Is this PC online?"),
        other => anyhow!(other).context("GitHub can't be reached"),
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Read, Write};
    use std::net::TcpListener;
    use std::thread;

    use zip::ZipWriter;
    use zip::write::SimpleFileOptions;

    use super::*;
    use crate::address;

    const SHA: &str = "73b57b6b2305146b5a9f94ec9786ea701749c356";

    // A GitHub of our own on this PC, with one repo whose only branches are `main` and `new/look`.
    fn pretend() -> GitHub {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut asked = Vec::new();
                let mut piece = [0; 1024];
                while !asked.windows(4).any(|four| four == b"\r\n\r\n") {
                    let read = stream.read(&mut piece).unwrap();
                    if read == 0 {
                        break;
                    }
                    asked.extend_from_slice(&piece[..read]);
                }
                let asked = String::from_utf8(asked).unwrap();
                let (code, body) = answer(asked.split(' ').nth(1).unwrap_or_default());
                let head = format!("HTTP/1.1 {code} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                stream.write_all(head.as_bytes()).unwrap();
                stream.write_all(&body).unwrap();
            }
        });
        GitHub::at(&address, &address, false)
    }

    fn answer(path: &str) -> (u16, Vec<u8>) {
        let repo = r#"{"name":"Art","owner":{"login":"Me"},"description":" ","archived":true,"default_branch":"main"}"#;
        let commits = format!(r#"[{{"sha":"{SHA}","commit":{{"committer":{{"date":"2025-10-15T15:52:07Z"}}}}}}]"#);
        match path {
            "/repos/me/art" => (200, repo.into()),
            "/repos/me/busy" => (403, Vec::new()),
            "/repos/me/art/commits?per_page=1&sha=main" | "/repos/me/art/commits?per_page=1&sha=new%2Flook" => {
                (200, commits.into())
            }
            path if path == format!("/Me/Art/zip/{SHA}") => {
                let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
                zip.start_file("Art-73b/index.html", SimpleFileOptions::default()).unwrap();
                zip.write_all(b"<p>hi").unwrap();
                (200, zip.finish().unwrap().into_inner())
            }
            _ => (404, Vec::new()),
        }
    }

    fn find(link: &str) -> Result<Version> {
        pretend().find(&address::read(link).unwrap())
    }

    #[test]
    fn a_repo_is_got_at_one_version_and_tidied_away() {
        let folder = tempfile::tempdir().unwrap();
        let github = pretend();
        let version = github.find(&address::read("me/art").unwrap()).unwrap();
        assert_eq!((version.owner.as_str(), version.name.as_str(), version.about.clone()), ("Me", "Art", None));
        assert_eq!((version.commit.as_str(), version.day.as_str(), version.archived), (SHA, "2025-10-15", true));
        let got = github.get(version, &Home::at(folder.path())).unwrap();
        assert_eq!(std::fs::read_to_string(got.files().join("index.html")).unwrap(), "<p>hi");
        drop(got);
        assert_eq!(std::fs::read_dir(folder.path().join("work")).unwrap().count(), 0);
    }

    #[test]
    fn a_branch_with_a_slash_and_a_folder_after_it() {
        assert_eq!(find("https://github.com/me/art/tree/new/look/web/app").unwrap().folder, "web/app");
        assert_eq!(find("https://github.com/me/art/tree/main/web").unwrap().folder, "web");
        assert!(find("https://github.com/me/art/tree/gone").unwrap_err().to_string().contains("gone"));
    }

    #[test]
    fn what_went_wrong_is_said_plainly() {
        assert!(find("me/nothing").unwrap_err().to_string().contains("no public repo"));
        assert!(find("me/busy").unwrap_err().to_string().contains("an hour"));
    }
}
