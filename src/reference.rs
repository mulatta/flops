use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;

pub fn store_dir() -> PathBuf {
    std::env::var_os("NIX_STORE_DIR")
        .unwrap_or_else(|| "/nix/store".into())
        .into()
}

pub fn in_store(path: &str) -> bool {
    use std::path::{Component, Path};
    Path::new(path).strip_prefix(store_dir()).is_ok_and(|rest| {
        let mut components = rest.components();
        matches!(components.next(), Some(Component::Normal(_))) && components.next().is_none()
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ref {
    Rev(String),
    PullRequest(u64),
    StorePath(String),
    Live,
    Generation(u32),
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Selector {
    Machine(String),
    Tag(String),
}

#[derive(Debug, PartialEq, Eq)]
pub struct ParseError(pub String);

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for Ref {
    type Err = ParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let invalid = || ParseError(format!("invalid reference '{s}'"));
        if s.is_empty() {
            return Err(invalid());
        }
        if let Some(n) = s.strip_prefix('#') {
            if !n.bytes().all(|b| b.is_ascii_digit()) {
                return Err(invalid());
            }
            return n.parse().map(Ref::PullRequest).map_err(|_| invalid());
        }
        if let Some(n) = s.strip_prefix("gen:") {
            if !n.bytes().all(|b| b.is_ascii_digit()) {
                return Err(invalid());
            }
            return n.parse().map(Ref::Generation).map_err(|_| invalid());
        }
        if s.starts_with('/') {
            return if in_store(s) && !s.ends_with('/') {
                Ok(Ref::StorePath(s.to_string()))
            } else {
                Err(invalid())
            };
        }
        Ok(Ref::Rev(s.to_string()))
    }
}

impl fmt::Display for Ref {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Ref::Rev(rev) => f.write_str(rev),
            Ref::PullRequest(n) => write!(f, "#{n}"),
            Ref::StorePath(path) => f.write_str(path),
            Ref::Live => f.write_str("live"),
            Ref::Generation(n) => write!(f, "gen:{n}"),
        }
    }
}

impl FromStr for Selector {
    type Err = ParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.strip_prefix('@') {
            _ if s.is_empty() || s == "@" => Err(ParseError(format!("invalid selector '{s}'"))),
            Some(tag) => Ok(Selector::Tag(tag.to_string())),
            None => Ok(Selector::Machine(s.to_string())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_form_parses() {
        let cases = [
            ("main", Ref::Rev("main".into())),
            ("HEAD~1", Ref::Rev("HEAD~1".into())),
            (
                "3f2a9c1e5b7d4a6f8e0c2b4d6f8a0c2e4b6d8f0a",
                Ref::Rev("3f2a9c1e5b7d4a6f8e0c2b4d6f8a0c2e4b6d8f0a".into()),
            ),
            ("#42", Ref::PullRequest(42)),
            (
                "/nix/store/00000000000000000000000000000000-nixos-system-web1",
                Ref::StorePath(
                    "/nix/store/00000000000000000000000000000000-nixos-system-web1".into(),
                ),
            ),
            ("gen:41", Ref::Generation(41)),
        ];
        for (text, expected) in cases {
            assert_eq!(text.parse::<Ref>(), Ok(expected), "{text}");
        }
    }

    #[test]
    fn malformed_forms_are_rejected() {
        for text in [
            "",
            "#",
            "#-1",
            "#+1",
            "#1/head",
            "gen:+1",
            "gen:",
            "gen:x",
            "gen:-1",
            "/nix/store/",
            "/etc/passwd",
        ] {
            assert!(text.parse::<Ref>().is_err(), "{text:?} parsed");
        }
    }

    #[test]
    fn a_store_path_is_one_name_inside_the_store() {
        assert!(in_store(
            "/nix/store/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa-nixos-system-web1"
        ));
        for path in [
            "/nix/store",
            "/nix/store/",
            "/nix/store/a/b",
            "/nix/store/../etc",
            "/etc/passwd",
            "nix/store/a",
        ] {
            assert!(!in_store(path), "{path}");
        }
    }

    #[test]
    fn selectors_parse() {
        assert_eq!("web1".parse(), Ok(Selector::Machine("web1".into())));
        assert_eq!("@server".parse(), Ok(Selector::Tag("server".into())));
        assert!("@".parse::<Selector>().is_err());
        assert!("".parse::<Selector>().is_err());
    }
}
