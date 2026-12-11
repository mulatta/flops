use serde::Serialize;

use Effect::*;

#[derive(Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Effect {
    EvaluateFlake,
    WriteLocalStore,
    ObserveTarget,
    RunTargetCodeAsRoot,
}

#[derive(Serialize)]
struct Defined {
    name: Effect,
    meaning: &'static str,
}

const EFFECTS: &[Defined] = &[
    Defined {
        name: EvaluateFlake,
        meaning: "evaluates the checkout's flake with iets on this workstation; import-from-derivation may build, and the iets cache under XDG_CACHE_HOME gets inputs and results",
    },
    Defined {
        name: WriteLocalStore,
        meaning: "adds paths to this workstation's Nix store: the .drv files of a batch evaluation with their inputs, and a target's flake source copied from it",
    },
    Defined {
        name: ObserveTarget,
        meaning: "logs in to the target as its targetHost says, which may be as root, and reads its state; with a null targetHost it runs on this workstation as the current user",
    },
    Defined {
        name: RunTargetCodeAsRoot,
        meaning: "puts the target system into the target's store and runs that system's code, switch-to-configuration dry-activate, as root; flops does not bound what that code writes",
    },
];

#[derive(Serialize)]
pub struct Entry {
    pub name: &'static str,
    usage: &'static str,
    summary: &'static str,
    effects: &'static [Effect],
}

pub const COMMANDS: &[Entry] = &[
    Entry {
        name: "help",
        usage: "help",
        summary: "print this text; with --json, the commands, their effects, and exit codes",
        effects: &[],
    },
    Entry {
        name: "version",
        usage: "version",
        summary: "print the version of flops",
        effects: &[],
    },
    Entry {
        name: "machines",
        usage: "machines",
        summary: "list the machines declared by the fleet",
        effects: &[EvaluateFlake],
    },
    Entry {
        name: "status",
        usage: "status [HOST...] [--all] [--to REF]",
        summary: "one line per machine, read over SSH",
        effects: &[EvaluateFlake, WriteLocalStore, ObserveTarget],
    },
    Entry {
        name: "show",
        usage: "show [HOST]",
        summary: "the full state of one machine",
        effects: &[EvaluateFlake, ObserveTarget],
    },
    Entry {
        name: "generations",
        usage: "generations [HOST]",
        summary: "list system profile generations and mark the current and booted systems",
        effects: &[EvaluateFlake, ObserveTarget],
    },
    Entry {
        name: "diff",
        usage: "diff [HOST] [--all] [--from REF] --to REF",
        summary: "the model difference between two systems",
        effects: &[EvaluateFlake, WriteLocalStore, ObserveTarget],
    },
    Entry {
        name: "impact",
        usage: "impact [SELECTOR...] --from REF --to REF",
        summary: "the machines whose system changes",
        effects: &[EvaluateFlake, WriteLocalStore],
    },
    Entry {
        name: "plan",
        usage: "plan [HOST] [--all] --to REF [--boot | --test] [-o FILE]",
        summary: "predict restarts by running the target's dry activation as root on the machine; keeps no GC root",
        effects: &[
            EvaluateFlake,
            WriteLocalStore,
            ObserveTarget,
            RunTargetCodeAsRoot,
        ],
    },
];

#[derive(Serialize)]
struct Exit {
    code: u8,
    meaning: &'static str,
}

const EXIT_CODES: &[Exit] = &[
    Exit {
        code: 0,
        meaning: "equal, or nothing wrong",
    },
    Exit {
        code: 1,
        meaning: "different: status, diff, or impact found a difference. It is not a failure, and the result is filled.",
    },
    Exit {
        code: 2,
        meaning: "a usage error, an evaluation error, an unsupported platform, a status --to comparison without an answer, or output that flops could not write to stdout",
    },
    Exit {
        code: 3,
        meaning: "plan refused to write a plan because current changed while it ran",
    },
    Exit {
        code: 75,
        meaning: "a network or SSH failure. A retry may succeed.",
    },
];

const SYNOPSIS: &str =
    "flops [--flake PATH] [--impure] [--eval-batch N] [--json] [-v] COMMAND [ARGS]";

const EXIT: &str =
    "exit 1 from status, diff, or impact means different, not failed; --json still has the result";

const OPTIONS: &str = "\
options:
  --flake PATH  the flake that declares the fleet (default: .)
  --impure      evaluate without pure mode, for inputs outside the flake
  --eval-batch N
                evaluate N machines per iets process (default: 6; 0: one per value)
  --json        print JSON on stdout
  -v            print each iets, ssh, and nix command before it runs
";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Help {
    format: u8,
    usage: &'static str,
    commands: &'static [Entry],
    effects: &'static [Defined],
    exit_codes: &'static [Exit],
}

pub const HELP: Help = Help {
    format: 1,
    usage: SYNOPSIS,
    commands: COMMANDS,
    effects: EFFECTS,
    exit_codes: EXIT_CODES,
};

pub fn usage() -> String {
    let commands: String = COMMANDS
        .iter()
        .map(|entry| format!("  {}\n    {}\n", entry.usage, entry.summary))
        .collect();
    format!("usage: {SYNOPSIS}\n\ncommands:\n{commands}\n{EXIT}\n\n{OPTIONS}")
}
