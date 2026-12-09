use std::path::Path;

use crate::machine::{Link, Observation};
use crate::output::Error;
use crate::reference::Ref;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Observed {
    pub link: Link,
    pub generation: Option<u32>,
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
    Ok(Observed { link, generation })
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
    })
}

pub fn source<'a>(reference: &Ref, link: &'a Link) -> Result<&'a str, Error> {
    link.source.as_deref().ok_or_else(|| {
        Error::flops(
            "unresolved",
            format!("{reference} is {}, which has no flake link", link.out),
        )
    })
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
