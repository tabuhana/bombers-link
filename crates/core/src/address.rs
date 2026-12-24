// What was pasted, read as a place on GitHub.

use anyhow::{Result, bail};

#[derive(Debug, Clone, PartialEq)]
pub struct Address {
    pub owner: String,
    pub name: String,
    // What came after `/tree/`: a branch, which can hold slashes, and maybe a folder.
    pub rest: Vec<String>,
}

pub fn read(typed: &str) -> Result<Address> {
    let typed = typed.trim();
    let cut = typed.split(['?', '#']).next().unwrap_or_default();
    let path = cut.split_once("://").map_or(cut, |(_, after)| after);
    let path = path.strip_prefix("git@").unwrap_or(path).replacen("github.com:", "github.com/", 1);
    let path = path.strip_prefix("www.").unwrap_or(&path);
    let on_github = path.strip_prefix("github.com/");
    let mut parts = on_github.unwrap_or(path).split('/').filter(|part| !part.is_empty());
    let (Some(owner), Some(name)) = (parts.next(), parts.next()) else {
        bail!("\"{typed}\" isn't a GitHub repo. It looks like https://github.com/owner/name");
    };
    let name = name.strip_suffix(".git").unwrap_or(name);
    let after: Vec<_> = parts.map(String::from).collect();
    if (on_github.is_none() && (cut.contains("://") || !after.is_empty())) || !is_owner(owner) || !is_name(name) {
        bail!("\"{typed}\" isn't a GitHub repo. It looks like https://github.com/owner/name");
    }
    let rest = match after.first().map(String::as_str) {
        Some("tree" | "blob" | "commit") => after[1..].to_vec(),
        Some("releases") if after.get(1).is_some_and(|word| word == "tag") => after[2..].to_vec(),
        _ => Vec::new(),
    };
    Ok(Address { owner: owner.into(), name: name.into(), rest })
}

fn is_owner(word: &str) -> bool {
    word.len() <= 39 && word.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

fn is_name(word: &str) -> bool {
    !word.is_empty()
        && word.len() <= 100
        && word != "."
        && word != ".."
        && word.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(typed: &str) -> (String, String, String) {
        let address = read(typed).unwrap();
        (address.owner, address.name, address.rest.join("/"))
    }

    #[test]
    fn every_way_a_repo_is_written() {
        for typed in [
            "https://github.com/jvalen/pixel-art-react",
            "http://www.github.com/jvalen/pixel-art-react/",
            "https://github.com/jvalen/pixel-art-react.git",
            "git@github.com:jvalen/pixel-art-react.git",
            "ssh://git@github.com/jvalen/pixel-art-react",
            "github.com/jvalen/pixel-art-react",
            "jvalen/pixel-art-react",
            " https://github.com/jvalen/pixel-art-react?tab=readme-ov-file#install ",
            "https://github.com/jvalen/pixel-art-react/issues/12",
        ] {
            assert_eq!(parts(typed), ("jvalen".into(), "pixel-art-react".into(), String::new()), "{typed}");
        }
    }

    #[test]
    fn a_branch_a_version_or_a_folder() {
        assert_eq!(parts("https://github.com/a/b/tree/main/web/app").2, "main/web/app");
        assert_eq!(parts("https://github.com/a/b/commit/73b57b6").2, "73b57b6");
        assert_eq!(parts("https://github.com/a/b/releases/tag/v1.2").2, "v1.2");
    }

    #[test]
    fn anything_else_is_refused() {
        for typed in [
            "",
            "hello",
            "https://gitlab.com/a/b",
            "https://example.com/github.com/a/b",
            "https://github.com/a",
            "https://github.com/a/..",
            "a/b/c",
            "C:\\Users\\me",
            "https://github.com.evil.com/a/b",
        ] {
            assert!(read(typed).is_err(), "{typed}");
        }
    }
}
