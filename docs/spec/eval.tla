---- MODULE eval ----
EXTENDS Naturals, Sequences, Bags

CONSTANT Legacy

System == [alpha |-> "linux", beta |-> "linux", gamma |-> "darwin"]
Machines == IF Legacy THEN {"alpha", "beta"} ELSE DOMAIN System
Revisions == {"from", "to"}

VARIABLES selected, queue, phase, busy, forced, evals
vars == <<selected, queue, phase, busy, forced, evals>>

Job(rev, names) == [revision |-> rev, machines |-> names]

Diff ==
  <<Job("from", {}), Job("to", {}),
    Job("from", selected), Job("to", selected)>>

LegacyJobs ==
  <<Job("from", {}), Job("from", {"alpha"}), Job("from", {"beta"})>>

Inventory == <<"inventory">>
Mod(m) == <<"module", m>>
Top(m) == <<"top", m>>
Pkgs(m) == <<"pkgs", System[m], IF Legacy THEN m ELSE "shared">>

Deps(n) ==
  CASE n[1] = "module" -> {Inventory}
    [] n[1] = "top" ->
         LET m == n[2]
             modules == IF Legacy THEN Machines ELSE {m}
         IN {Pkgs(m)} \cup {Mod(x) : x \in modules}
    [] OTHER -> {}

RECURSIVE Closure(_)
Closure(nodes) ==
  LET more == nodes \cup UNION {Deps(n) : n \in nodes}
  IN IF more = nodes THEN nodes ELSE Closure(more)

Current == Head(queue)
Targets ==
  IF Current.machines = {} THEN {Inventory}
  ELSE {Top(m) : m \in Current.machines}

Init ==
  /\ selected \in IF Legacy THEN {Machines}
                  ELSE {{"alpha"}, {"alpha", "beta"}, {"alpha", "gamma"}}
  /\ queue = IF Legacy THEN LegacyJobs ELSE Diff
  /\ phase = [r \in Revisions |-> "unread"]
  /\ busy = FALSE
  /\ forced = {}
  /\ evals = EmptyBag

StartProcess ==
  /\ ~busy /\ queue # <<>>
  /\ busy' = TRUE
  /\ forced' = {}
  /\ evals' = IF Legacy THEN evals ELSE EmptyBag
  /\ UNCHANGED <<selected, queue, phase>>

Force ==
  /\ busy
  /\ \E n \in Closure(Targets) \ forced :
       /\ Deps(n) \subseteq forced
       /\ forced' = forced \cup {n}
       /\ LET key == IF n[1] = "pkgs" THEN <<"pkgs", n[2]>> ELSE n
          IN evals' = evals (+) SetToBag({key})
  /\ UNCHANGED <<selected, queue, phase, busy>>

EndProcess ==
  /\ busy /\ Targets \subseteq forced
  /\ busy' = FALSE
  /\ phase' = [phase EXCEPT ![Current.revision] =
                IF Current.machines = {} THEN "read" ELSE "evaluated"]
  /\ queue' = Tail(queue)
  /\ UNCHANGED <<selected, forced, evals>>

Done == queue = <<>> /\ UNCHANGED vars
Next == StartProcess \/ Force \/ EndProcess \/ Done

DiffOrder ==
  /\ busy =>
       IF Current.machines = {} THEN phase[Current.revision] = "unread"
       ELSE /\ \A r \in Revisions : phase[r] # "unread"
            /\ phase[Current.revision] = "read"
            /\ Current.machines = selected
  /\ queue = <<>> => \A r \in Revisions : phase[r] = "evaluated"

InventoryOnce == CopiesIn(Inventory, evals) <= 1
OnlyAskedMachines ==
  busy => \A m \in Machines : Mod(m) \in forced => m \in Current.machines
PkgsOncePerSystem ==
  \A s \in {System[m] : m \in Machines} : CopiesIn(<<"pkgs", s>>, evals) <= 1
EachMachineOnce ==
  \A m \in Machines :
    /\ CopiesIn(Mod(m), evals) <= 1
    /\ CopiesIn(Top(m), evals) <= 1
====
