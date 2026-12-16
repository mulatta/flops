# flops design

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
| CLI (`flops`) | Comparisons across evaluations, everything that needs the machine, and deployment | On your workstation, over SSH |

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

We also considered putting the flake metadata in a metric.
srvos writes the metadata of the flake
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

The CLI resolves `HEAD` when it opens the checkout. It uses that commit
for the inventory and the default target. An uncommitted edit cannot
change the SSH destination or the system under test. For a pull request,
flops fetches the head from `origin` and evaluates the fetched commit.
The same ancestry check against `origin/main` applies to both kinds of
commit before a switch.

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

## Predictions depend on the running machine

`flops plan` previews a dry activation. The target defaults to `HEAD`.
The preview names the target path, running system, profile, and SSH host key.
Active units can change between commands, so `apply` makes its own prediction
under the machine lock.

SSH access to the `targetHost` account sets the privilege boundary. flops adds
none. Every read runs with that account's rights, including root's. The
effect tags distinguish commands that only read the target from commands
that change it. `plan` runs the target ref's dry-activation scripts as root
on the machine. Give it only a ref you would deploy.

## Apply confirms before it commits

`flops apply --all` starts all selected machines concurrently. Each
machine has its own lock, timer and result. The CLI waits for every worker
to report Ready before it starts any trial. To deploy in a specific order,
run `flops apply HOST` for each machine in turn.

The CLI opens `/run/current-system/flops/worker session` on each machine.
It first asks that worker for an observation. A session runs recovery
before anything else, and the CLI cannot read the result of a worker of
another protocol, so a session starts only on a matching worker. When the
worker is missing or reports another protocol, the
CLI builds the worker of its own revision on the machine and opens that one
instead, so a machine can come under flops without a manual first switch.
The worker
reports its protocol number and starts a transient systemd unit.
The unit can revert a trial after the CLI loses its SSH connection.

1. The worker checks for an interrupted trial before preparing a deployment.
   If it finds one, it runs recovery and exits. It refuses if another
   deployment holds the lock.
2. The session asks the target's Nix store which paths are missing.
   The worker fetches available substitutes and roots the result. For a
   cache miss, the CLI sends the derivation to the configured build host.
   If the target is the build host, the worker builds and roots the result.
   Otherwise the CLI builds against the remote store and relays the output
   to the target. If the remote build and relay fail again on retry,
   apply can ask a worker on the build host to hold a root during relay.
   The target session roots the output before continuing.
3. In a separate SSH connection, `flops-worker plan` takes the machine
   lock and runs `switch-to-configuration dry-activate`. The CLI sends
   the prediction and target path to the session. The session takes the
   machine lock, checks the bound paths and reports Ready. If any worker
   fails to prepare, the CLI closes every session and the workers drop
   their prepare roots.
4. The worker writes the trial record and registers the persistent roots.
   It activates the target with `switch-to-configuration test` and starts the
   confirmation timer.
5. The worker verifies the running system against the prediction. A failed
   verdict triggers recovery. After a passing verdict, the worker publishes
   the token. The CLI opens a fresh SSH connection to `flops-worker confirm`,
   checks the host key and challenge, and sends the token.
6. On confirmation the worker updates the profile and runs
   `switch-to-configuration boot` for a switch. A rollback selects an
   existing generation. A test leaves the profile and boot entry alone.
   On timeout the worker restores the saved system. It removes the trial
   record and roots after a successful commit or recovery.

Activating first and committing after confirmation matters when the machine
hangs during the wait. A reboot then boots the previous generation, because
the boot entry still points at it. The target saves the original paths
in [pending](reference/files.md#pending) before the trial.

If the worker dies, a separate recovery unit takes the deployment lock.
The worker's `switch-to-configuration` process may still hold the NixOS
switch lock and change the system. Each recovery attempt waits up to
10 seconds for that lock to become available before checking what needs
repair. A timeout or a failed repair leaves `pending` and the GC roots
in place.

If recovery fails, fix the cause on the target and rerun `apply` or
`rollback`. The target retries recovery first and skips the new deployment.
After recovery succeeds, rerun the command to deploy.

At boot, `flops-recover` uses `pending` to restore the original system.
`switch-to-configuration` starts `multi-user.target` again. To prevent
another recovery during the switch, systemd skips `flops-recover` if the
switch lock file exists. The switch creates the file before it starts
units. A reboot clears it with the rest of `/run`.

Before you repair the machine by hand, remove `/var/lib/flops/pending`
on the target. This cancels recovery at the next boot or deployment.
After the repair, you can remove the GC roots under
`/var/lib/flops/roots`.

The worker compares the predicted unit changes with readings taken before
and after trial activation. A restart must change the unit's `InvocationID`.
The worker sends the verdict to the CLI. Only the recovery state needs to
survive a reboot.

Both NixOS and nix-darwin include the worker in the system closure. Only
NixOS supports planning and deployment. Over SSH, the CLI calls
`flops-worker observe`, `plan`, `session`, and `confirm`, and uses Nix's
`ssh-ng` store for builds and copies. The worker that starts a trial also
handles confirmation after activation changes `/run/current-system`.
The target runs `flops-worker recover` locally after an interrupted trial.

If the remote store build and relay fail twice, apply invokes
`flops-worker build` over SSH on `buildHost`. It realises the derivation
with a session GC root and keeps that root until the CLI finishes the relay and the worker connection
closes. This fallback runs the build host's worker, or one that flops
builds there when the running system has none that matches. Without a
worker, flops reports the
remote attempt and the fallback error, and the fleet aborts preparation.

deploy-rs implements a similar confirmation and had two failures that this
design avoids:

- In deploy-rs issue 411, the cancel file was created before `deactivate()`
  ran. The waiting process exited, the SSH session closed, and the close
  killed the rollback.
- A canary file from a timed-out deploy stayed behind, and a retry of the
  same closure confirmed early and then rolled back. Pull request 415 fixed
  it.

Each trial has its own token. The session commits only when the confirmation
file contains that token. Recovery removes the token and confirmation files
under `/run/flops`, even when restoring the system fails.

v0 deploys NixOS machines only. nix-darwin has no `switch-to-configuration`,
no dry activation, and no systemd. `plan`, `apply`, and `rollback` refuse
a darwin machine.

## What flops takes from other tools

| Tool | Taken | Not taken |
|---|---|---|
| clan | Machine construction from an inventory declaration. Service instances with roles, a settings interface, and constraints. Built-in tags for each class. | Secret generation and storage. Exports keyed by scope strings. Computed tags. |
| deploy-rs | Rollback when the new generation is not confirmed. Checks that a library gives to the flake. Several profiles per machine, later, for Home Manager. | Its rollback implementation. |
| colmena | Tags and `@tag` selection. Refusing a deploy that names no machine. Separate goals for switch, boot, and test. Ad hoc queries across the inventory, later. | Evaluating every machine in one process. |
| flakelet | Building an artifact separately from activating it. Holding an artifact that failed, so that a retry does not restart a working service. Health probes as units. Exit code 75 for network failures. | Per-service deploys. flakelet support is planned. |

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
