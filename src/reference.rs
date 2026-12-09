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
    WorkTree,
    StorePath(String),
    Current,
    Booted,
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
        match s {
            "" => Err(invalid()),
            "wt" => Ok(Ref::WorkTree),
            "current" => Ok(Ref::Current),
            "booted" => Ok(Ref::Booted),
            _ => {
                if let Some(n) = s.strip_prefix("gen:") {
                    n.parse().map(Ref::Generation).map_err(|_| invalid())
                } else if let Some(name) = s
                    .strip_prefix(&*store_dir().to_string_lossy())
                    .and_then(|rest| rest.strip_prefix('/'))
                {
                    match name.is_empty() || name.contains('/') {
                        true => Err(invalid()),
                        false => Ok(Ref::StorePath(s.to_string())),
                    }
                } else if s.starts_with('/') {
                    Err(invalid())
                } else {
                    Ok(Ref::Rev(s.to_string()))
                }
            }
        }
    }
}

impl fmt::Display for Ref {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Ref::Rev(rev) => f.write_str(rev),
            Ref::WorkTree => f.write_str("wt"),
            Ref::StorePath(path) => f.write_str(path),
            Ref::Current => f.write_str("current"),
            Ref::Booted => f.write_str("booted"),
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
            ("wt", Ref::WorkTree),
            (
                "/nix/store/00000000000000000000000000000000-nixos-system-web1",
                Ref::StorePath(
                    "/nix/store/00000000000000000000000000000000-nixos-system-web1".into(),
                ),
            ),
            ("current", Ref::Current),
            ("booted", Ref::Booted),
            ("gen:41", Ref::Generation(41)),
        ];
        for (text, expected) in cases {
            assert_eq!(text.parse::<Ref>(), Ok(expected), "{text}");
        }
    }

    #[test]
    fn malformed_forms_are_rejected() {
        for text in ["", "gen:", "gen:x", "gen:-1", "/nix/store/", "/etc/passwd"] {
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
