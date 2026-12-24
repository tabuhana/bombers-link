// How Link talks to the outside: always encrypted, trusting what Windows trusts.

use std::time::Duration;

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

#[cfg(test)]
pub mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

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
