use serde::Serialize;

use Effect::*;

#[derive(Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Effect {
    EvaluateFlake,
    WriteLocalStore,
    ObserveTarget,
    BuildTargetWorker,
    RunTargetCodeAsRoot,
    Deploy,
    FetchPullRequest,
}

#[derive(Serialize)]
struct Defined {
    name: Effect,
    meaning: &'static str,
}

const EFFECTS: &[Defined] = &[
    Defined {
        name: EvaluateFlake,
        meaning: "evaluates the checkout's flake with iets on this workstation. flops disables import from derivation. iets caches inputs and results under XDG_CACHE_HOME",
    },
    Defined {
        name: WriteLocalStore,
        meaning: "adds paths to this workstation's Nix store: the .drv files of a batch evaluation with their inputs, and a target's flake source copied from it",
    },
    Defined {
        name: ObserveTarget,
        meaning: "reads the machine over SSH at its targetHost, even when the machine runs flops. The default login is root",
    },
    Defined {
        name: BuildTargetWorker,
        meaning: "when the machine has no flops worker of this flops's protocol, or its worker cannot read the trial record, builds the worker of this flops's revision with nix build on the machine as the SSH user and runs it. As root, it roots the worker at /var/lib/flops/fallback-worker-<protocol> until a switch brings a matching worker",
    },
    Defined {
        name: RunTargetCodeAsRoot,
        meaning: "puts the target system into the target's store and runs that system's code, switch-to-configuration dry-activate, as root; flops does not bound what that code writes",
    },
    Defined {
        name: Deploy,
        meaning: "activates a system as root and checks the trial. A confirmed switch also sets the system profile and boot entry",
    },
    Defined {
        name: FetchPullRequest,
        meaning: "fetches refs/pull/N/head from origin into the checkout for a #N reference",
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
        summary: "list the machines in the inventory",
        effects: &[EvaluateFlake],
    },
    Entry {
        name: "status",
        usage: "status [HOST...] [--all]",
        summary: "show each machine's source, reboot requirement, and failed units",
        effects: &[EvaluateFlake, ObserveTarget, BuildTargetWorker],
    },
    Entry {
        name: "show",
        usage: "show [HOST]",
        summary: "the full state of one machine",
        effects: &[EvaluateFlake, ObserveTarget, BuildTargetWorker],
    },
    Entry {
        name: "generations",
        usage: "generations [HOST]",
        summary: "list system profile generations and mark the current and booted systems",
        effects: &[EvaluateFlake, ObserveTarget, BuildTargetWorker],
    },
    Entry {
        name: "diff",
        usage: "diff [HOST...] [--all] [--from REF] [--to REF]",
        summary: "compare the running system with HEAD by default. Two local references need no machine access",
        effects: &[
            EvaluateFlake,
            WriteLocalStore,
            ObserveTarget,
            BuildTargetWorker,
            FetchPullRequest,
        ],
    },
    Entry {
        name: "plan",
        usage: "plan [HOST...] [--all] [--to REF]",
        summary: "preview a dry activation as root. The default target is HEAD",
        effects: &[
            EvaluateFlake,
            WriteLocalStore,
            ObserveTarget,
            BuildTargetWorker,
            RunTargetCodeAsRoot,
            FetchPullRequest,
        ],
    },
    Entry {
        name: "apply",
        usage: "apply HOST|--all [--to REF] [--test] [--confirm-timeout SECONDS] [--allow-state-version-change]",
        summary: "switch to a commit in origin/main after verification. --test accepts any REF and leaves the profile and boot entry alone. --all deploys concurrently",
        effects: &[
            EvaluateFlake,
            WriteLocalStore,
            ObserveTarget,
            BuildTargetWorker,
            RunTargetCodeAsRoot,
            Deploy,
            FetchPullRequest,
        ],
    },
    Entry {
        name: "rollback",
        usage: "rollback HOST [--confirm-timeout SECONDS]",
        summary: "switch back to the previous profile generation",
        effects: &[
            EvaluateFlake,
            WriteLocalStore,
            ObserveTarget,
            BuildTargetWorker,
            RunTargetCodeAsRoot,
            Deploy,
        ],
    },
];

#[derive(Serialize)]
struct Exit {
    code: u8,
    meaning: &'static str,
}

const DIFFERENT: &str =
    "diff succeeded and found a difference, or a deployment failed. --json includes the result";

const EXIT_CODES: &[Exit] = &[
    Exit {
        code: 0,
        meaning: "equal, or nothing wrong",
    },
    Exit {
        code: 1,
        meaning: DIFFERENT,
    },
    Exit {
        code: 2,
        meaning: "a usage error, an evaluation error, an unsupported platform, recovery of an interrupted trial, or output that flops could not write to standard output",
    },
    Exit {
        code: 3,
        meaning: "a binding changed or another deploy holds the lock",
    },
    Exit {
        code: 75,
        meaning: "a network or SSH failure. A retry may succeed.",
    },
    Exit {
        code: 76,
        meaning: "the deployment outcome is unknown after confirmation. Run flops show HOST to see what is running.",
    },
];

const SYNOPSIS: &str =
    "flops [--flake PATH] [--impure] [--eval-batch N] [--json] [-v] COMMAND [ARGS]";

const OPTIONS: &str = "\
options:
  --flake PATH  the flake in a git checkout (default: .)
  --impure      evaluate without pure mode, for inputs outside the flake
  --eval-batch N
                evaluate N machines per iets process (default: 6; 0: one per value)
  --json        print JSON on stdout
  -v            print each iets, ssh, and nix command before it runs
  --from REF    start a diff at REF instead of the running system
  --to REF      target for diff, plan, and apply (default: HEAD)
  --confirm-timeout SECONDS
                wait for confirmation after activation (apply and rollback, default: 60)
  --allow-state-version-change
                let apply change a machine's system.stateVersion

REF is a git revision, a pull request '#N' fetched from origin, a /nix/store/ path,
or a profile generation gen:N. flops ignores uncommitted changes.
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
    format!(
        "usage: {SYNOPSIS}\n\ncommands:\n{commands}\nflops uses SSH to reach each machine, including this one. targetHost defaults to root@<name>.\n\nexit 1 means {DIFFERENT}\n\n{OPTIONS}"
    )
}
