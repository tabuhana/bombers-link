// How Link talks to the outside: always encrypted, trusting what Windows trusts.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result};
use sha2::{Digest, Sha256};
use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

// Only a test on this PC asks for less than https.
pub fn agent(https_only: bool) -> Agent {
    let tls = TlsConfig::builder().provider(TlsProvider::NativeTls).root_certs(RootCerts::PlatformVerifier).build();
    Agent::config_builder()
        .tls_config(tls)
        .https_only(https_only)
        .user_agent("bombers-link")
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(60)))
        .timeout_per_read(Some(Duration::from_secs(60)))
        .build()
        .new_agent()
}

pub fn download(agent: &Agent, url: &str, to: &Path, most: u64) -> Result<()> {
    let answer = agent.get(url).call()?;
    let mut body = answer.into_body().into_with_config().limit(most).reader();
    io::copy(&mut body, &mut File::create_new(to)?).context("the download stopped before it was done")?;
    Ok(())
}

// The sha256 of what really landed on the disk, written the way makers publish it.
pub fn fingerprint(file: &Path) -> Result<String> {
    let (mut file, mut sum, mut piece) = (File::open(file)?, Sha256::new(), vec![0; 1 << 16]);
    loop {
        let read = file.read(&mut piece)?;
        if read == 0 {
            return Ok(sum.finalize().iter().map(|byte| format!("{byte:02x}")).collect());
        }
        sum.update(&piece[..read]);
    }
}

#[cfg(test)]
pub mod tests {
    use std::io::Write;
    use std::net::TcpListener;
    use std::thread;

    use super::*;

    #[test]
    fn a_known_fingerprint() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("a"), "abc").unwrap();
        let known = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(fingerprint(&folder.path().join("a")).unwrap(), known);
    }

    // A site of our own on this PC, for one test. It is given what was asked for and what was sent.
    pub fn pretend(answer: fn(&str, &str) -> (u16, Vec<u8>)) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut asked = Vec::new();
                let mut piece = [0; 4096];
                let sent = loop {
                    let read = stream.read(&mut piece).unwrap();
                    asked.extend_from_slice(&piece[..read]);
                    let text = String::from_utf8_lossy(&asked).to_string();
                    let Some((head, sent)) = text.split_once("\r\n\r\n") else {
                        assert!(read > 0, "it stopped halfway");
                        continue;
                    };
                    let long = head.lines().find_map(|line| line.to_lowercase().strip_prefix("content-length: ")?.parse().ok());
                    if read == 0 || sent.len() >= long.unwrap_or(0) {
                        break sent.to_string();
                    }
                };
                let asked = String::from_utf8_lossy(&asked).to_string();
                let (code, body) = answer(asked.split(' ').nth(1).unwrap_or_default(), &sent);
                let head = format!("HTTP/1.1 {code} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                stream.write_all(head.as_bytes()).unwrap();
                stream.write_all(&body).unwrap();
            }
        });
        address
    }
}
