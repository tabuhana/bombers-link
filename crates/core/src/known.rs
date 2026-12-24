// Asks osv.dev, the public list of what is wrong with packages. It gets names and versions, and nothing else.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;
use std::thread;

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use serde_json::{Value, json};
use ureq::Agent;

use crate::kind::Language;
use crate::lists::Listed;
use crate::web;

const AT_ONCE: usize = 1000;
const ASKING: usize = 8;

pub struct KnownList {
    agent: Agent,
    address: String,
}

#[derive(Debug, Default, PartialEq)]
pub struct Known {
    pub asked: usize,
    // Made to do harm, or taken over by someone who did: the package, and what is said about it.
    pub harmful: Vec<(String, String)>,
    // Packages with a mistake that could be used against them. Old projects have many.
    pub flawed: usize,
}

#[derive(Deserialize)]
struct Answers {
    results: Vec<Answer>,
}

#[derive(Deserialize, Default)]
struct Answer {
    #[serde(default)]
    vulns: Vec<Named>,
    next_page_token: Option<String>,
}

#[derive(Deserialize)]
struct Named {
    id: String,
}

impl Default for KnownList {
    fn default() -> Self {
        Self { agent: web::agent(true), address: "https://api.osv.dev/v1".into() }
    }
}

impl KnownList {
    #[cfg(test)]
    pub fn pretend(address: &str) -> Self {
        Self { agent: web::agent(false), address: address.into() }
    }

    pub fn look_up(&self, language: Language, packages: &[Listed]) -> Result<Known> {
        let ecosystem = match language {
            Language::JavaScript => "npm",
            Language::Python => "PyPI",
            Language::Rust => "crates.io",
        };
        // One from somewhere else isn't the one the list knows by that name.
        let named = packages.iter().filter(|one| one.elsewhere.is_none());
        let asked: BTreeSet<_> = named.filter_map(|one| Some((one.name.as_str(), one.version.as_deref()?))).collect();
        let asked: Vec<_> = asked.into_iter().collect();
        let mut found: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        for (at, some) in asked.chunks(AT_ONCE).enumerate() {
            for (inside, ids) in self.ask(ecosystem, some)? {
                found.entry(ids).or_default().push(at * AT_ONCE + inside);
            }
        }
        let harmful = self.harmful(found.keys().map(String::as_str).collect())?;
        let mut known = Known { asked: asked.len(), ..Known::default() };
        let mut flawed: BTreeSet<usize> = BTreeSet::new();
        for (id, who) in &found {
            match harmful.get(id) {
                Some(why) => {
                    known.harmful.extend(who.iter().map(|at| (format!("{} {}", asked[*at].0, asked[*at].1), why.clone())))
                }
                None => flawed.extend(who),
            }
        }
        known.harmful.sort();
        // The same package can be named by two lists.
        known.harmful.dedup_by(|one, before| one.0 == before.0);
        known.flawed = flawed.len();
        Ok(known)
    }

    // Which of these packages each id is about, by their place among them.
    fn ask(&self, ecosystem: &str, packages: &[(&str, &str)]) -> Result<Vec<(usize, String)>> {
        let mut found = Vec::new();
        let mut left: Vec<(usize, Option<String>)> = (0..packages.len()).map(|at| (at, None)).collect();
        while !left.is_empty() {
            let query = |(at, page): &(usize, Option<String>)| {
                let (name, version) = packages[*at];
                let mut query = json!({ "package": { "ecosystem": ecosystem, "name": name }, "version": version });
                if let Some(page) = page {
                    query["page_token"] = json!(page);
                }
                query
            };
            let queries = json!({ "queries": left.iter().map(query).collect::<Vec<_>>() });
            let mut answer =
                self.agent.post(format!("{}/querybatch", self.address)).send_json(queries).context("osv.dev can't be reached")?;
            let answers: Answers = answer.body_mut().read_json().context("osv.dev's answer couldn't be read")?;
            if answers.results.len() != left.len() {
                bail!("osv.dev answered about {} packages, not {}", answers.results.len(), left.len());
            }
            let mut more = Vec::new();
            for ((at, _), answer) in left.iter().zip(answers.results) {
                found.extend(answer.vulns.into_iter().map(|one| (*at, one.id)));
                if answer.next_page_token.is_some() {
                    more.push((*at, answer.next_page_token));
                }
            }
            left = more;
        }
        Ok(found)
    }

    // Not every harmful package has an id that says so, so what is written about each is read too.
    fn harmful(&self, ids: Vec<&str>) -> Result<BTreeMap<String, String>> {
        let left = Mutex::new(ids);
        let found = Mutex::new(BTreeMap::new());
        let one_asks = || -> Result<()> {
            loop {
                let Some(id) = left.lock().expect("nobody stopped halfway").pop() else { return Ok(()) };
                let mut answer =
                    self.agent.get(format!("{}/vulns/{id}", self.address)).call().context("osv.dev can't be reached")?;
                let about: Value = answer.body_mut().read_json().context("osv.dev's answer couldn't be read")?;
                if is_harmful(id, &about) {
                    let words = about["summary"].as_str().filter(|words| !words.is_empty()).unwrap_or("listed as harmful");
                    found.lock().expect("nobody stopped halfway").insert(id.to_string(), format!("{words} ({id})"));
                }
            }
        };
        thread::scope(|scope| {
            let asking: Vec<_> = (0..ASKING).map(|_| scope.spawn(one_asks)).collect();
            asking.into_iter().try_for_each(|one| one.join().expect("asking doesn't panic"))
        })?;
        Ok(found.into_inner().expect("nobody stopped halfway"))
    }
}

fn is_harmful(id: &str, about: &Value) -> bool {
    // 506 is the public number for "harmful code was put in".
    let kinds = about["database_specific"]["cwe_ids"].as_array();
    about["withdrawn"].is_null()
        && (id.starts_with("MAL-") || kinds.is_some_and(|kinds| kinds.iter().any(|kind| kind == "CWE-506")))
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::web::tests::pretend;

    fn answer(path: &str, sent: &str) -> (u16, Vec<u8>) {
        let about = |kind: &str| {
            (200, format!(r#"{{"summary":"what it does","database_specific":{{"cwe_ids":["{kind}"]}}}}"#).into_bytes())
        };
        match path {
            "/querybatch" => {
                let asked: Value = serde_json::from_str(sent).unwrap();
                let of = |query: &Value| match query["package"]["name"].as_str().unwrap() {
                    "taken" => json!({ "vulns": [{ "id": "GHSA-taken" }, { "id": "MAL-1" }] }),
                    "bad" if query["page_token"] == "2" => json!({ "vulns": [{ "id": "MAL-1" }] }),
                    "bad" => json!({ "vulns": [{ "id": "GHSA-flaw" }], "next_page_token": "2" }),
                    "old" => json!({ "vulns": [{ "id": "GHSA-flaw" }, { "id": "MAL-back" }] }),
                    _ => json!({}),
                };
                let results: Vec<_> = asked["queries"].as_array().unwrap().iter().map(of).collect();
                (200, json!({ "results": results }).to_string().into_bytes())
            }
            "/vulns/GHSA-taken" => about("CWE-506"),
            "/vulns/MAL-back" => (200, br#"{"withdrawn":"2025-01-01T00:00:00Z"}"#.to_vec()),
            "/vulns/GHSA-flaw" => about("CWE-79"),
            "/vulns/MAL-1" => (200, b"{}".to_vec()),
            _ => (500, Vec::new()),
        }
    }

    // A list of our own, where `bad` and `taken` are harmful.
    pub fn known_list() -> KnownList {
        KnownList::pretend(&pretend(answer))
    }

    fn package(name: &str, version: Option<&str>, elsewhere: Option<&str>) -> Listed {
        Listed {
            name: name.into(),
            version: version.map(String::from),
            elsewhere: elsewhere.map(String::from),
            runs: false,
            unproven: false,
        }
    }

    #[test]
    fn harmful_and_only_flawed() {
        let list = known_list();
        let packages = [
            package("fine", Some("1.0.0"), None),
            package("taken", Some("3.3.6"), None),
            package("taken", Some("3.3.6"), None),
            package("bad", Some("1.0.0"), None),
            package("old", Some("1.0.0"), None),
            package("bad", Some("2.0.0"), Some("git+https://x.com/bad.git")),
            package("bad", None, None),
        ];
        let known = list.look_up(Language::JavaScript, &packages).unwrap();
        assert_eq!((known.asked, known.flawed), (4, 2));
        let harmful: Vec<_> = known.harmful.iter().map(|(who, why)| (who.as_str(), why.as_str())).collect();
        assert_eq!(harmful, [("bad 1.0.0", "listed as harmful (MAL-1)"), ("taken 3.3.6", "listed as harmful (MAL-1)")]);
    }

    #[test]
    fn not_being_able_to_ask_is_an_error() {
        let list = KnownList::pretend(&pretend(|_, _| (500, Vec::new())));
        assert!(list.look_up(Language::Rust, &[package("a", Some("1"), None)]).is_err());
        assert_eq!(list.look_up(Language::Rust, &[]).unwrap(), Known::default());
    }
}
