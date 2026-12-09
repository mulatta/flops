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
    let generation = observation
        .generations
        .iter()
        .rev()
        .find(|g| g.link.out == link.out)
        .map(|g| g.number);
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
    let source = std::fs::read_link(path.join("flake"))
        .ok()
        .map(|target| target.to_string_lossy().into_owned());
    Ok(Observed {
        link: Link {
            out: path.to_string_lossy().into_owned(),
            source,
        },
        generation: None,
        evidence: Evidence::Computed,
    })
}

pub fn source<'a>(reference: &Ref, link: &'a Link) -> Result<&'a str, Error> {
    let unresolved =
        |why: String| Error::flops("unresolved", format!("{reference} is {}, {why}", link.out));
    let source = link
        .source
        .as_deref()
        .ok_or_else(|| unresolved("which has no flake link".into()))?;
    let store = crate::reference::store_dir();
    let in_store = Path::new(source).strip_prefix(&store).is_ok_and(|rest| {
        rest.components()
            .next()
            .is_some_and(|c| matches!(c, std::path::Component::Normal(_)))
            && rest
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_)))
    });
    match in_store {
        true => Ok(source),
        false => Err(unresolved(format!(
            "whose flake link {source} is outside {}",
            store.display()
        ))),
    }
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
            },
        }
    }

    #[test]
    fn current_is_the_newest_generation_with_its_path() {
        let observation = Observation {
            current: Link {
                out: A.into(),
                source: None,
            },
            profile: Some(3),
            generations: vec![generation(1, A), generation(2, A), generation(3, B)],
            nixos: None,
        };
        let observed = on_machine("web1", &observation, &Ref::Current).unwrap();
        assert_eq!(observed.generation, Some(2));
        assert!(matches!(observed.evidence, Evidence::Observed));
    }

    #[test]
    fn a_store_path_on_the_command_line_is_computed_once_resolved() {
        let dir = std::env::temp_dir().join(format!("flops-in-store-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::os::unix::fs::symlink("/nix/store/s-source", dir.join("flake")).unwrap();
        let observed = in_store(dir.to_str().unwrap()).unwrap();
        assert_eq!(observed.link.source.as_deref(), Some("/nix/store/s-source"));
        assert_eq!(observed.generation, None);
        assert!(matches!(observed.evidence, Evidence::Computed));
    }
}
