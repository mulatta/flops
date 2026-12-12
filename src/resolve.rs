use std::path::Path;

use crate::machine::{Link, Observation};
use crate::output::{Error, Evidence};
use crate::reference::Ref;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Observed {
    pub link: Link,
    pub generation: Option<u32>,
    pub evidence: Evidence,
}

pub fn on_machine(
    host: &str,
    observation: &Observation,
    reference: &Ref,
) -> Result<Observed, Error> {
    let link = match reference {
        Ref::Current => observation.current.clone(),
        Ref::Booted => match &observation.nixos {
            Some(nixos) => nixos.booted.clone(),
            None => {
                return Err(Error::flops(
                    "unsupported-platform",
                    format!("{host} is a darwin machine, which has no booted system"),
                ));
            }
        },
        Ref::Generation(n) => {
            return match observation.generations.iter().find(|g| g.number == *n) {
                Some(generation) => Ok(Observed {
                    link: generation.link.clone(),
                    generation: Some(*n),
                    evidence: Evidence::Observed,
                }),
                None => Err(Error::usage(format!(
                    "{host} has no system profile generation {n}"
                ))),
            };
        }
        other => return Err(Error::usage(format!("'{other}' names no system on {host}"))),
    };
    let generation = observation.generation(&link.out);
    Ok(Observed {
        link,
        generation,
        evidence: Evidence::Observed,
    })
}

pub fn in_store(path: &str) -> Result<Observed, Error> {
    let path = Path::new(path);
    if !path.exists() {
        return Err(Error::usage(format!(
            "{} is not in the local store",
            path.display()
        )));
    }
    let source = std::fs::read_link(path.join("flops/source"))
        .ok()
        .map(|target| target.to_string_lossy().into_owned());
    Ok(Observed {
        link: Link {
            out: path.to_string_lossy().into_owned(),
            source,
            revision: std::fs::read_to_string(path.join("flops/revision"))
                .ok()
                .and_then(|text| crate::machine::revision(&text)),
        },
        generation: None,
        evidence: Evidence::Computed,
    })
}

#[derive(Debug, PartialEq, Eq)]
pub enum Origin<'a> {
    Commit(&'a str),
    Link(&'a str),
}

pub fn origin<'a>(
    reference: &Ref,
    link: &'a Link,
    has_commit: impl Fn(&str) -> bool,
) -> Result<Origin<'a>, Error> {
    let unresolved =
        |why: String| Error::flops("unresolved", format!("{reference} is {}, {why}", link.out));
    let revision = link.revision.as_deref();
    if let Some(rev) = revision.filter(|r| !r.ends_with("-dirty") && has_commit(r)) {
        return Ok(Origin::Commit(rev));
    }
    if let Some(source) = link.source.as_deref() {
        return match crate::reference::in_store(source) {
            true => Ok(Origin::Link(source)),
            false => Err(unresolved(format!(
                "whose source link {source} is outside {}",
                crate::reference::store_dir().display()
            ))),
        };
    }
    Err(unresolved(match revision {
        Some(rev) if rev.ends_with("-dirty") => format!(
            "built from a dirty tree on {}, and it has no source link",
            rev.trim_end_matches("-dirty")
        ),
        Some(rev) => format!(
            "built from {rev}, which is not in the checkout, and it has no source link. Fetch the commit"
        ),
        None => "which has no revision and no source link".into(),
    }))
}

pub fn accept(reference: &Ref, link: &Link, evaluated: &str) -> Result<(), Error> {
    match link.out == evaluated {
        true => Ok(()),
        false => Err(Error::flops(
            "unresolved",
            format!(
                "{reference} is {}, and its source evaluates to {evaluated}",
                link.out
            ),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machine::Generation;

    const A: &str = "/nix/store/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa-nixos-system-web1";
    const B: &str = "/nix/store/bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb-nixos-system-web1";

    fn generation(number: u32, out: &str) -> Generation {
        Generation {
            number,
            link: Link {
                out: out.into(),
                source: None,
                revision: None,
            },
        }
    }

    #[test]
    fn current_is_the_newest_generation_with_its_path() {
        let observation = Observation {
            models: Default::default(),
            current: Link {
                out: A.into(),
                source: None,
                revision: None,
            },
            profile: Some(3),
            generations: vec![generation(1, A), generation(2, A), generation(3, B)],
            nixos: None,
            failed_units: vec![],
            listeners: vec![],
        };
        let observed = on_machine("web1", &observation, &Ref::Current).unwrap();
        assert_eq!(observed.generation, Some(2));
        assert!(matches!(observed.evidence, Evidence::Observed));
    }

    #[test]
    fn a_store_path_on_the_command_line_is_computed_once_resolved() {
        let dir = std::env::temp_dir().join(format!("flops-in-store-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("flops")).unwrap();
        std::os::unix::fs::symlink("/nix/store/s-source", dir.join("flops/source")).unwrap();
        let observed = in_store(dir.to_str().unwrap()).unwrap();
        assert_eq!(observed.link.source.as_deref(), Some("/nix/store/s-source"));
        assert_eq!(observed.generation, None);
        assert!(matches!(observed.evidence, Evidence::Computed));
    }

    #[test]
    fn a_known_clean_revision_comes_before_the_source_link() {
        let rev = "0123456789abcdef0123456789abcdef01234567";
        let link = |revision: &str| Link {
            out: A.into(),
            source: Some("/nix/store/s-source".into()),
            revision: Some(revision.into()),
        };
        let clean = link(rev);
        let dirty = link(&format!("{rev}-dirty"));
        assert_eq!(
            origin(&Ref::Current, &clean, |_| true).unwrap(),
            Origin::Commit(rev)
        );
        assert_eq!(
            origin(&Ref::Current, &clean, |_| false).unwrap(),
            Origin::Link("/nix/store/s-source")
        );
        assert_eq!(
            origin(&Ref::Current, &dirty, |_| true).unwrap(),
            Origin::Link("/nix/store/s-source")
        );
    }
}
