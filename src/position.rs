use std::path::Path;
use std::process::Command;

use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "place")]
pub enum Place {
    OnRef { behind: u32 },
    NotOnRef,
    NotInCheckout,
    Unknown { reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Position {
    #[serde(rename = "ref")]
    pub reference: Option<String>,
    pub rev: Option<String>,
    pub dirty: bool,
    pub committed: Option<i64>,
    #[serde(flatten)]
    pub place: Place,
}

fn git(root: &Path, args: &[&str]) -> Option<(bool, String)> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
    Some((output.status.success(), text))
}

pub fn reference(root: &Path) -> Option<String> {
    match git(root, &["rev-parse", "--abbrev-ref", "origin/HEAD"]) {
        Some((true, name)) if !name.is_empty() && name != "origin/HEAD" => Some(name),
        _ => match git(root, &["rev-parse", "--verify", "--quiet", "main^{commit}"]) {
            Some((true, _)) => Some("main".to_string()),
            _ => None,
        },
    }
}

pub fn position(root: Option<&Path>, reference: Option<&str>, revision: Option<&str>) -> Position {
    let unknown = |reason: &str| Place::Unknown {
        reason: reason.to_string(),
    };
    let dirty = revision.is_some_and(|r| r.ends_with("-dirty"));
    let rev = revision.map(|r| r.strip_suffix("-dirty").unwrap_or(r).to_string());
    let (place, committed) = match (root, reference, &rev) {
        (_, _, None) => (unknown("no-revision"), None),
        (None, _, _) => (unknown("not-a-git-checkout"), None),
        (_, None, _) => (unknown("no-reference"), None),
        (Some(root), Some(reference), Some(rev)) => locate(root, reference, rev),
    };
    Position {
        reference: reference.map(String::from),
        rev,
        dirty,
        committed,
        place,
    }
}

fn locate(root: &Path, reference: &str, rev: &str) -> (Place, Option<i64>) {
    let commit = format!("{rev}^{{commit}}");
    match git(root, &["cat-file", "-e", &commit]) {
        Some((true, _)) => {}
        _ => return (Place::NotInCheckout, None),
    }
    let committed = match git(root, &["log", "-1", "--format=%ct", &commit]) {
        Some((true, time)) => time.parse().ok(),
        _ => None,
    };
    (place(root, reference, rev), committed)
}

fn place(root: &Path, reference: &str, rev: &str) -> Place {
    match git(root, &["merge-base", "--is-ancestor", rev, reference]) {
        Some((true, _)) => {}
        _ => return Place::NotOnRef,
    }
    let range = format!("{rev}..{reference}");
    match git(root, &["rev-list", "--count", &range]) {
        Some((true, count)) => match count.parse() {
            Ok(behind) => Place::OnRef { behind },
            Err(_) => Place::Unknown {
                reason: "git-failed".into(),
            },
        },
        _ => Place::Unknown {
            reason: "git-failed".into(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    struct Repo(PathBuf);

    impl Repo {
        fn new(name: &str) -> Repo {
            let root =
                std::env::temp_dir().join(format!("flops-position-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(&root).unwrap();
            let repo = Repo(root);
            repo.git(&["init", "--quiet", "--initial-branch", "main"]);
            repo
        }

        fn git(&self, args: &[&str]) -> String {
            let output = Command::new("git")
                .arg("-C")
                .arg(&self.0)
                .args([
                    "-c",
                    "user.name=t",
                    "-c",
                    "user.email=t@t",
                    "-c",
                    "commit.gpgsign=false",
                ])
                .args(args)
                .output()
                .unwrap();
            assert!(output.status.success(), "{args:?}");
            String::from_utf8(output.stdout).unwrap().trim().to_string()
        }

        fn commit(&self) -> String {
            self.git(&["commit", "--quiet", "--allow-empty", "--message", "c"]);
            self.git(&["rev-parse", "HEAD"])
        }
    }

    #[test]
    fn the_reference_is_origin_head_or_else_main() {
        let repo = Repo::new("reference");
        repo.commit();
        assert_eq!(reference(&repo.0).as_deref(), Some("main"));
        repo.git(&["update-ref", "refs/remotes/origin/trunk", "HEAD"]);
        repo.git(&[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/trunk",
        ]);
        assert_eq!(reference(&repo.0).as_deref(), Some("origin/trunk"));
    }

    #[test]
    fn a_commit_on_the_reference_counts_the_commits_after_it() {
        let repo = Repo::new("behind");
        let old = repo.commit();
        repo.commit();
        repo.commit();
        let at = position(Some(&repo.0), Some("main"), Some(old.as_str()));
        assert_eq!(at.place, Place::OnRef { behind: 2 });
        assert!(!at.dirty);
    }

    #[test]
    fn a_commit_off_the_reference_is_not_on_it() {
        let repo = Repo::new("off");
        repo.commit();
        repo.git(&["checkout", "--quiet", "-b", "side"]);
        let side = repo.commit();
        let at = position(Some(&repo.0), Some("main"), Some(side.as_str()));
        assert_eq!(at.place, Place::NotOnRef);
    }

    #[test]
    fn a_commit_this_checkout_lacks_is_not_in_it() {
        let repo = Repo::new("missing");
        repo.commit();
        let absent = "1".repeat(40);
        let at = position(Some(&repo.0), Some("main"), Some(absent.as_str()));
        assert_eq!(at.place, Place::NotInCheckout);
    }

    #[test]
    fn a_dirty_tree_is_placed_by_its_base_commit() {
        let repo = Repo::new("dirty");
        let base = repo.commit();
        let dirty = format!("{base}-dirty");
        let at = position(Some(&repo.0), Some("main"), Some(dirty.as_str()));
        assert_eq!(at.place, Place::OnRef { behind: 0 });
        assert_eq!(at.rev.as_deref(), Some(base.as_str()));
        assert!(at.dirty);
    }

    #[test]
    fn a_commit_in_the_checkout_carries_its_commit_time() {
        let repo = Repo::new("time");
        let old = repo.commit();
        let time: i64 = repo
            .git(&["log", "-1", "--format=%ct", &old])
            .parse()
            .unwrap();
        let at = position(Some(&repo.0), Some("main"), Some(old.as_str()));
        assert_eq!(at.committed, Some(time));
        let absent = "1".repeat(40);
        let missing = position(Some(&repo.0), Some("main"), Some(absent.as_str()));
        assert_eq!(missing.committed, None);
    }

    #[test]
    fn without_a_revision_the_place_is_unknown() {
        let repo = Repo::new("unknown");
        repo.commit();
        let none = position(Some(&repo.0), Some("main"), None);
        assert_eq!(
            none.place,
            Place::Unknown {
                reason: "no-revision".into()
            }
        );
        assert_eq!(none.committed, None);
    }
}
