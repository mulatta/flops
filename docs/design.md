# flops design

Status: design. The machine module's revision, source link, and `inputs.json`, the
inventory with its services, the model, and the CLI's `machines`, `status`, `show`,
`generations`, `diff`, and `plan` are implemented.

This document explains why flops works the way it does. The exact options,
commands, and formats are in the [reference](reference/).

## What flops answers

flops answers three questions about machines built from a Nix flake:

1. What runs on the machine now?
2. What changes if you deploy a given revision?
3. How do we know?

It then deploys and rolls back on the basis of those answers.

The third question shapes the rest of the design. Every value flops prints
carries the kind of evidence behind it:

| Evidence | Meaning | Example |
|---|---|---|
| computed | Evaluation or a derivation comparison produced the value. Anyone with the flake gets the same value. | The units whose text a commit changes |
| observed | The machine reported the value. It is only as good as the machine's word. | The path of `/run/current-system`, the failed units, a restart prediction |
| proven | A checker showed the property for every input. | Reserved. No checker exists in v0. |

A store path is a hash of what went into it, so anyone who evaluates the
commit again can check the step from a commit to a path. Nobody can check the
step from a path to "this is what runs" in the same way.
`/run/current-system` is a symlink that the activation script writes, and
systemd may still run units that an older generation started. flops keeps the
two kinds of claim apart, so that you can see which part of an answer you could
recheck yourself.

## Parts

flops has three parts. Each part owns different data.

| Part | Owns | Runs |
|---|---|---|
| Inventory (`flops.nix`) | The machines, how to reach them, their tags, their configurations, and the services that span machines | Once per flake evaluation |
| Machine module (`flops.*` in each configuration) | What a system carries about itself: its source, its locked inputs, and a model of its units and ports | Inside each NixOS or nix-darwin evaluation |
| CLI (`flops`) | Comparisons across evaluations, everything that needs the machine, plans, and the ledger | On your workstation, over SSH |

The boundary between the flake and the CLI follows one rule. A check that the
inventory declaration or one evaluation of one commit can answer belongs in the
flake: an evaluation error, an assertion, a `system.checks` entry, or a flake
check. A check that needs two evaluations or the machine itself belongs in the
CLI.

## The inventory builds the configurations

The inventory declares each machine's `system` and modules. flops uses
`darwinSystem` for `*-darwin` systems and `nixosSystem` for all others.
The same rule sets the machine's `class` for tags, services, and the CLI.

The alternative was to let you build the configurations and have each one
import the modules that the inventory produces. That design has three problems:

- **The list of machines lives in two places.** A machine in
  `nixosConfigurations` that the inventory does not declare is invisible to flops.
- **A missing import fails silently.** A configuration that does not import
  its inventory module still evaluates and builds. It has no source link and no
  services, and only a check finds the omission.
- **The inventory and the configurations refer to each other.** The inventory needs
  the configuration to find it, and the configuration needs the inventory for its
  modules. The reference works through lazy evaluation only. A check that
  reads the configuration while the inventory computes the modules becomes a
  cycle.

When flops builds the configurations, the inventory is the only list of machines,
and dependencies point one way: the configurations depend on the inventory.
`flops.data` and `flops.externalModules` read only the inventory declaration. The checks
that read configurations live in `flops.checks`, apart from the data that the
configurations need.

You can move machines to flops while clan still builds them. Set
`external = true` and import `flops.externalModules.<machine>` into the
configuration that the other tool builds. Services can then move from clan to
flops one at a time, and clan keeps the machine construction and the secrets
until the last step.

Machine modules are explicit. `machines.<name>.modules` lists them, and flops
reads no directory by convention in v0. A path convention is a contract that
the code does not show. Reading `machines/<name>/configuration.nix`
automatically is planned, and the file will join the same `modules` list.

## The inventory is a module

flops evaluates `flops.nix` with `lib.evalModules` and the class
`flops.inventory`. With flake-parts, import `flops.flakeModules.default` and
set `flops.inventory`. For a direct call, pass the same inventory modules to
`flops.lib.inventory`.

An inventory produces several top-level outputs: `nixosConfigurations`,
`darwinConfigurations`, and `flops`. With `flops.lib.inventory`, you merge them
with your other outputs by hand. The flake-parts module declares
`flake.darwinConfigurations`, which flake-parts itself does not declare, and
adds `flops.checks` to `checks`. It is the convenient entry point for flakes
that already use flake-parts.

The module system adds little to an evaluation. A prototype inventory of six
machines and nine service instances took 12,000 function calls and about 6 ms
to evaluate. A NixOS configuration takes several seconds. flops therefore uses
the module system for the inventory, and evaluates machines with
[iets](https://github.com/numtide/iets).

## Inventory errors fail evaluation

A role that selects machines by a misspelled tag selects nothing. The
configurations still evaluate and build, and the service is missing on every
machine it should run on. A warning is too weak for that outcome, and so is a
flake check that a flake can forget to run.

flops rejects these declarations when it evaluates `flops.data` or any
machine configuration.

- An explicit `class` that disagrees with the machine's `system`.
- A tag that is neither declared nor built in.
- A machine name in a role's `machines` or `exclude` that the inventory does not
  declare.
- A role in an instance that the service module does not declare.
- A violated `manifest.constraints` of a service.

Computing role membership reads only the inventory declaration. It needs no
configuration, so these errors cannot form a cycle. Only the checks that read a
configuration, such as the class of an external machine, live in
`flops.checks`.

Tags cannot be computed. Every "all machines except one" case is a role with
`tags` and `exclude`, so each machine's `tags` list is the only place that
assigns tags. The built-in tags `all`, `nixos`, and `darwin` come from each
machine's class, and a machine cannot list them.

## Services are clan services with three changes

An inventory selects a service with `instances.<name>.service`.
A flops service has the shape of a clan service: roles, an interface for the
role's settings, a function that returns a module for each machine in the role,
and constraints on the number of machines. Three things differ:

- **Settings layer by priority.** Role settings enter at the priority of
  `lib.mkDefault`, so a machine's own settings override them without
  `lib.mkForce`. The priority applies per option. When a machine defines one
  key of an `attrsOf` option, the role's whole value for that option drops out.
  A clan service merges the two, so a moved service may need its settings
  restated per machine.
- **The service sees only the inventory.** A service gets the names, classes,
  tags, and settings of the machines in each role. It cannot read another
  machine's configuration in v0. Reading values from another configuration is
  planned, the same way that colmena's `nodes` argument works.
- **Service modules declare `_class = "flops.service"`.** The module system
  checks the class only when both sides name one, so flops also checks it
  explicitly when it loads a service module.

## The system carries its commit

The machine module writes the commit that built the system into
`$out/flops/revision`, one line with the `rev` of a clean tree or the
`dirtyRev` of a dirty one. `/run/current-system/flops/revision` names the
commit of the running system, and `/run/booted-system/flops/revision` the
commit of the booted one on NixOS. flops evaluates from a git checkout, so
`flops status` reads the commit and places it with git instead of searching
history for a tree that gives the same source.

The file comes from one line in `system.systemBuilderCommands`, so the commit
reaches the toplevel derivation and nothing below it. Evaluating one dots
machine with two revisions gave two toplevel derivations and the same
`system-path`, `etc`, kernel, and initrd derivations, so every package stays a
cache hit. The comparison below treats the line as part of the source.

`system.configurationRevision` was rejected for the commit. NixOS bakes it
into the `nixos-version` package, so a new commit changes `system-path` and
every derivation above it. Two systems built from commits that differ only in
documentation would then differ in an input derivation, and the comparison
below could not call them equal modulo source.

Two other designs were considered.

**A ledger only.** The system carries nothing, and a record on the machine maps
each generation to a commit. The system path then stays independent of the
commit, but the commit lives outside the build: a system deployed by another
tool has none, and the record can be missing or wrong.

**The flake metadata in a metric.** srvos writes the metadata of the flake
that built the system into a telegraf input when `srvos.flake = self`. A
deploy that evaluates the flake from a bare store path, which Nix treats as
`path:`, has no `rev`. In the inventory where this was measured, most series of
the metric reported `rev` as null.

### The source link is off by default

`flops.source.enable` links the flake source at `$out/flops/source`. It is off
by default. With the link, the whole repository reaches the store of every
machine: the configuration of every other machine and the encrypted secrets of
every machine. Any local user can read the store, and so can a container that
shares it. Without the link, a machine holds only what its own system needs.

flops can read the model from `flops/model.json` and the commit from
`flops/revision` without a source link. Turn the link on only when
a machine must evaluate or rebuild itself without a checkout. With the link
on, every commit also changes the toplevel through the link line, and the
comparison below masks that line too.

The link and the revision use `system.systemBuilderCommands`, which is an
internal option in both NixOS and nix-darwin. srvos and other projects use it
too. The flops test suite builds a NixOS and a nix-darwin system with the link
and checks the link in the output, so a change to the option fails the suite.

v0 adds no flake registry entry for the source. A registry entry of type
`path` that points at the `/run/current-system/flops/source` symlink fails
with "is a symlink" on Nix 2.36, and an entry that points at the store path
changes the registry file with every commit. With the link on, evaluate the
source by its path instead: `nix eval /run/current-system/flops/source#…`.

## Two systems are equal when they differ only in the source link

The revision line, and the source link when it is on, make a commit that
changes only documentation still change the toplevel. flops compares the toplevel derivations with `iets diff --json`,
which leaves out each derivation's own output paths. Two systems are equal
modulo source when all of these conditions hold:

1. The toplevel derivations have no differing input derivations.
2. The input sources are the same, or differ only by one `-source` path that
   replaces another.
3. The builder, the arguments, and the outputs are the same.
4. The environment or the structured attributes differ only in the lines
   that the machine module adds. The line that writes `$out/flops/revision`
   may differ, or be present on one side only. The link line,
   `mkdir -p $out/flops && ln -s <source> $out/flops/source`, may differ only
   by the source path.

Without the source link, two commits that differ only in documentation differ
only in the revision line. With the link, conditions 2 and 4 also hold when
the sources are the same and only the revision line differs. That is the case
of two commits with the same tree, such as a merge commit and the commit it
merges.

A difference anywhere else at the root makes the systems unequal. A module
that copies a file from the source into the toplevel, for example
`cp ${self}/banner $out/banner`, adds another use of the source path, and a
change to that file is a real change.

The rule applies at the root only. When a module puts the flake source inside a
unit, the unit's derivation differs and condition 1 fails. That result is
correct. The source is then part of the unit, and the unit changes with every
commit.

The rule was tested on a NixOS and a nix-darwin system. Each system was built
from two trees that differ in one README line:

- The derivation comparison reported equal modulo source.
- The built outputs differed only in the source link, once each file's own
  output path was masked.
- `switch-to-configuration dry-activate` on the running NixOS machine reported
  no unit to stop, restart, reload, or start.

## A system path is determined by its source and its commit

A system path is determined by the content of the source and the commit it was
built from. It does not depend on how the flake was fetched, as long as the
fetch carries git metadata: a git checkout and a forge give the same path for
the same commit, so a CI cache and a deploy agree.

A fetch without git metadata, a `path:` reference or a store copy of the tree,
has no commit. The system then has no `flops/revision` and a different
toplevel from the one built from git. Every derivation below the toplevel is
the same, and the comparison calls the two systems equal modulo source.

- `inputs.json` is read from `flake.lock`. The metadata that Nix attaches to a
  relative path input is the root flake's own metadata, so flops does not use
  it.
- The inventory passes the machines it builds a `self` without `rev`, `shortRev`,
  `dirtyRev`, `dirtyShortRev`, `revCount`, `lastModified`,
  `lastModifiedDate`, and `submodules`, also in its `sourceInfo`. A module
  cannot make the system depend on fetch metadata by accident. Machines with
  `external = true` are not covered.
- The inventory sets `flops.revision` from the `rev` or `dirtyRev` of the flake
  for every machine it declares, `external = true` included. The commit
  reaches only the line that writes `flops/revision`.
- The source link depends on the content of the source only.

`path:` of a working directory is outside this contract. Nix copies
everything in the directory, including `.git`, untracked files, and ignored
files, so the source differs from the git tree. The CLI warns when the flake
reference is such a path.

The CLI evaluates each machine at the attribute path that the inventory records,
`nixosConfigurations.<name>` or `darwinConfigurations.<name>`. The same path
and the same source give the same derivation, so a CI build of that
configuration is a cache hit for the deploy.

## The running system carries its model

The checkout may lack the commit that built the running system. A dirty
tree may have changed since the build. The machine module writes the model
to `flops/model.json` so `diff` reads the running model over SSH instead of
evaluating it. The verdict still needs the system's derivation.

The model covers only part of the system. Two systems can have the same
model even when their packages differ. A revision change alone also changes
the output path. To tell these cases apart, `diff` compares the toplevel
derivations. It reads the derivation path alongside the model and uses the
`.drv` file if the workstation has it.

If the model or local derivation is missing, `diff` resolves the system
through its source. It still uses the model from the machine when present.
`plan` always resolves an explicit target on the machine because it must
check the target inventory before it runs the target's code.

flops resolves a system through its source in this order:

1. Read `flops/revision` inside the path on the machine. When it names a
   clean commit that the local checkout has, evaluate the machine's
   configuration at that commit.
2. Otherwise, when the path has a source link, copy that source to the
   workstation and evaluate the configuration from it.
3. Accept the result only when its output path equals the observed path
   exactly.

If neither source is available or the paths differ, flops reports
`unresolved`. The claim that a path runs on the machine stays observed.

The ledger works the same way. A ledger line names a revision. flops evaluates
that revision and accepts it only when the output path equals the running path
exactly. Equality modulo source is not enough here, because two trees that
differ in one README line are equal modulo source and still different commits.

## Plans bind to the machine

`flops plan` writes a plan, and `flops apply` runs that plan and nothing else.
A plan records what it was computed against: the machine's host key, the
current system, the target of the system profile, the mode, and the restart
prediction. `flops apply` reads them again and refuses the plan when any of
them changed. It refuses when a second dry activation predicts something else,
instead of comparing the set of active units, which changes with every SSH
login.

Two observations led to this design:

- **An implicit comparison target gives a wrong answer that looks right.** A
  dry activation against the prefetched `/run/next-system` was once read as a
  prediction for a merged commit. The prefetched system came from an older
  commit. flops has no implicit targets, and every output names both sides.
- **A restart prediction depends on the machine.**
  `switch-to-configuration` decides from the old units, the new units, and the
  units that are active at that moment. Activation scripts can also start
  units. A prediction is therefore observed, and it is valid only for the
  machine state that it was made against.

SSH access to the `targetHost` account sets the privilege boundary. flops adds
none. Every read runs with that account's rights, including root's. The
effect tags distinguish commands that only read the target from commands
that change it. `plan` runs the target ref's dry-activation scripts as root
on the machine. Give it only a ref you would deploy.

## Apply confirms before it commits

`flops apply` runs in a transient systemd unit on the machine, independent of
the SSH session. The unit:

1. Takes a lock for the machine, so that a second apply waits or fails.
2. Realises the target with `nix-store --realise`. A plan registers no GC
   root, so the target may be gone from the machine's store by now. A fetch
   that fails stops the deploy before it changes anything.
3. Checks the plan's bindings.
4. Activates the target with `switch-to-configuration test`. The profile and
   the boot entry stay unchanged.
5. Waits for a confirmation that carries this deploy's token or for the
   timer to expire.
6. On confirmation, sets the system profile and runs
   `switch-to-configuration boot`. Without one, activates the previous system
   again.
7. Writes the result to the ledger and releases the lock.

The CLI confirms over a new SSH connection with connection sharing off. A
master connection that survived the switch does not prove that the machine
still accepts logins.

Activating first and committing after confirmation matters when the machine
hangs during the wait. A reboot then boots the previous generation, because
the boot entry still points at it. The ledger has a start line for the deploy,
so the interrupted deploy leaves a trace.

The unit runs a script that uses only the tools of the target system. No flops
binary has to be built for the machine's platform or copied to it.

deploy-rs implements a similar confirmation and had two failures that this
design avoids:

- In deploy-rs issue 411, the cancel file was created before `deactivate()`
  ran. The waiting process exited, the SSH session closed, and the close
  killed the rollback.
- A canary file from a timed-out deploy stayed behind, and a retry of the
  same closure confirmed early and then rolled back. Pull request 415 fixed
  it.

Each flops deploy has its own token, so a file left by an earlier deploy
cannot confirm a later one.

v0 deploys NixOS machines only. nix-darwin has no `switch-to-configuration`,
no dry activation, and no systemd, so `plan`, `apply`, `rollback`, and
`verify` refuse a darwin machine.

## The ledger

The machine keeps `/var/lib/flops/ledger.jsonl`. Each deploy writes a start
line and a result line. The revision names the commit that built a system.
The ledger names each deploy and its result, which the system cannot carry.

`apply` also records what `verify` needs: the prediction, and the
`InvocationID` of every unit before and after the switch. A unit restarted
when its `InvocationID` changed. `verify` reads both records by deploy id, so
it works from any workstation and after the plan file is gone.

The ledger is observed evidence. A deploy that bypasses flops leaves no line,
and a deploy from a dirty tree names no commit that anyone can reproduce.

## What flops takes from other tools

| Tool | Taken | Not taken |
|---|---|---|
| clan | Machine construction from an inventory declaration. Service instances with roles, a settings interface, and constraints. Built-in tags for each class. | Secret generation and storage. Exports keyed by scope strings. Computed tags. |
| deploy-rs | Rollback when the new generation is not confirmed. Checks that a library gives to the flake. Several profiles per machine, later, for Home Manager. | Its rollback implementation. |
| colmena | Tags and `@tag` selection. Refusing a deploy that names no machine. Separate goals for switch, boot, and test. Ad hoc queries across the inventory, later. | Evaluating every machine in one process. |
| flakelet | Building an artifact separately from activating it. Holding an artifact that failed, so that a retry does not restart a working service. Health probes as units. Exit code 75 for network failures. | Per-service deploys. flakelet support is planned. |
| Terraform | One saved plan covers several machines. Apply runs only that plan. | A state file, `init`, the detailed exit codes, and the `+ ~ -` change marks. flops uses `~` for observed values. |

None of these tools records where a running system came from, and none
compares a prediction with what happened. Those two features are why flops
exists.

## Out of scope

- Monitoring. flops writes files on the machine in documented formats, and
  your monitoring reads them.
- Secrets. Keep them in clan vars, sops-nix, or agenix.
- Building and CI. flops evaluates. Builds come from your cache or your
  builder.
- Whether a service behaves correctly. The service's own VM tests check that.
- Deploys to nix-darwin, per-service deploys, and flakelet. All three are
  planned.
- Formal verification. The `proven` evidence level is reserved for it, and the
  firewall is the planned first target.
