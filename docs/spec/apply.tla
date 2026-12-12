---- MODULE apply ----
EXTENDS Naturals, Sequences, FiniteSets

CONSTANT ConfirmTimeout

Paths(c, p, b) == [current |-> c, profile |-> p, boot |-> b]
Original == Paths("C", "P", "B")
Target == "T"

Single == [alpha |-> {}]
Ordered == [alpha |-> {"beta"}, beta |-> {}]
Independent == [alpha |-> {}, beta |-> {}]
Cycle == [alpha |-> {"beta"}, beta |-> {"alpha"}, gamma |-> {}]
Missing == [alpha |-> {"gamma"}, beta |-> {}]

Route(before, after, link) == [before |-> before, after |-> after, link |-> link]
Moved == Route("default-network", "machine-network", "up")
Routes ==
  {Moved, Route("explicit", "explicit", "up"), Route("local", "local", "up"),
   Route("install", "explicit", "up"),
   Route("explicit", "machine-network", "old-only"),
   Route("machine-network", "default-network", "unresolved")}

VARIABLES predecessors, mode, route, hosts
plan == <<predecessors, mode, route>>
vars == <<plan, hosts>>
Machines == DOMAIN predecessors

Request(connection, address, key, token) ==
  [connection |-> connection, address |-> address, key |-> key, token |-> token]

Fresh == Request("new", route.after, "bound", "current")
Expired == Request("timer", "", "", "")
Requests ==
  {Fresh, Request("shared", route.before, "bound", "current"),
   Request("new", route.before, "bound", "current"),
   Request("new", route.after, "other", "current"),
   Request("new", route.after, "bound", "stale")}

Empty == Paths("", "", "")
Initial ==
  [phase |-> "pending", owners |-> {}, paths |-> Original, start |-> Empty,
   left |-> 0, decisions |-> <<>>, result |-> "", recorded |-> Empty,
   rebooted |-> FALSE, verification |-> [status |-> "none"]]

Running(h) == h.start # Empty /\ h.result = ""
Active(h) == h.phase = "checking" \/ Running(h)
Succeeded == {m \in Machines : hosts[m].result = "success"}

Busy == \E m \in Machines : Active(hosts[m])
Booted(h) == mode = "boot" /\ h.result = "success" /\ h.rebooted

RECURSIVE ValidOrder(_)
ValidOrder(todo) ==
  LET ready == {m \in todo : predecessors[m] \subseteq (Machines \ todo)}
  IN todo = {} \/ (ready # {} /\ ValidOrder(todo \ ready))

Init ==
  /\ predecessors \in {Single, Ordered, Independent, Cycle, Missing}
  /\ mode \in {"switch", "test", "boot"}
  /\ route \in IF predecessors = Single THEN Routes ELSE {Moved}
  /\ hosts = [m \in Machines |-> IF ValidOrder(Machines) THEN Initial
                                 ELSE [Initial EXCEPT !.phase = "rejected"]]

Finish(m, h, outcome) ==
  hosts' = [n \in Machines |->
    IF n = m THEN
      [h EXCEPT !.phase = "done", !.owners = @ \ {"apply"},
                !.result = outcome, !.recorded = h.paths, !.rebooted = FALSE]
    ELSE IF outcome # "success" /\ hosts[n].phase = "pending"
         THEN [hosts[n] EXCEPT !.phase = "done", !.result = "unrun"]
         ELSE hosts[n]]

Start(m, h) ==
  /\ h.phase = "pending" /\ ~Busy
  /\ predecessors[m] \subseteq Succeeded
  /\ h.owners = {}
  /\ hosts' = [hosts EXCEPT ![m].owners = @ \cup {"apply"}, ![m].phase = "checking"]

Check(m, h) ==
  /\ h.phase = "checking"
  /\ \/ Finish(m, h, "refused")
     \/ /\ h.paths = Original
        /\ hosts' = [hosts EXCEPT ![m].start = h.paths,
                                  ![m].phase = IF mode = "boot" THEN "profile" ELSE "activate"]

Contend(m, h) ==
  \/ /\ h.owners = {} /\ ~Running(h)
     /\ hosts' = [hosts EXCEPT ![m].owners = @ \cup {"other"}]
  \/ /\ "other" \in h.owners
     /\ hosts' = [hosts EXCEPT ![m].owners = @ \ {"other"}]

Reboot(m, h) ==
  hosts' = [hosts EXCEPT ![m].paths.current = h.paths.boot,
                         ![m].owners = {},
                         ![m].phase = CASE Running(h) -> "interrupted"
                                        [] @ = "checking" -> "pending"
                                        [] OTHER -> @,
                         ![m].rebooted = ~Running(h)]

Accept(q) ==
  /\ q.connection = "new"
  /\ q.address = route.before \/ route.link = "up"
  /\ q.address = route.after
  /\ q.key = "bound" /\ q.token = "current"

Confirm(m, h) ==
  /\ h.phase = "waiting"
  /\ \E q \in Requests :
       /\ Accept(q) /\ h.decisions = <<>>
       /\ hosts' = [hosts EXCEPT ![m].decisions = Append(@, q)]

Tick(m, h) ==
  /\ h.phase \in {"waiting", "interrupted"}
  /\ h.decisions = <<>> /\ h.left > 0
  /\ hosts' = [hosts EXCEPT ![m].left = @ - 1,
                            ![m].decisions = IF h.left = 1 THEN Append(@, Expired) ELSE @]

Activate(m, h) ==
  /\ h.phase = "activate"
  /\ hosts' = [hosts EXCEPT ![m].paths.current = Target,
                            ![m].left = ConfirmTimeout, ![m].phase = "waiting"]

Decide(m, h) ==
  /\ h.phase = "waiting" /\ h.decisions # <<>>
  /\ hosts' = [hosts EXCEPT ![m].phase =
       IF Head(h.decisions) = Expired THEN "recover"
       ELSE IF mode = "test" THEN "commit" ELSE "profile"]

Persist(m, h) ==
  \/ /\ h.phase = "profile"
     /\ hosts' = [hosts EXCEPT ![m].paths.profile = Target, ![m].phase = "boot"]
  \/ /\ h.phase = "boot"
     /\ \/ hosts' = [hosts EXCEPT ![m].phase = "recover"]
        \/ hosts' = [hosts EXCEPT ![m].paths.boot = Target, ![m].phase = "commit"]
  \/ /\ h.phase = "commit"
     /\ Finish(m, h, "success")

Discover(m, h) ==
  /\ Running(h) /\ h.owners = {}
  /\ h.left = 0 \/ h.decisions # <<>>
  /\ hosts' = [hosts EXCEPT ![m].owners = {"apply"}, ![m].phase = "recover"]

Recover(m, h) ==
  /\ h.phase = "recover"
  /\ IF h.paths = h.start THEN Finish(m, h, "rolled-back")
     ELSE \/ Finish(m, h, "failed")
          \/ hosts' = [hosts EXCEPT ![m].paths =
               CASE h.paths.boot # h.start.boot -> [@ EXCEPT !.boot = h.start.boot]
                 [] h.paths.profile # h.start.profile -> [@ EXCEPT !.profile = h.start.profile]
                 [] OTHER -> [@ EXCEPT !.current = h.start.current]]

Verify ==
  /\ UNCHANGED plan
  /\ \E m \in Machines, q \in Requests :
       /\ Booted(hosts[m]) /\ hosts[m].verification.status = "none"
       /\ LET ok == Accept(q) /\ hosts[m].paths.current = Target
          IN hosts' = [hosts EXCEPT ![m].verification =
                         [status |-> IF ok THEN "match" ELSE "mismatch", request |-> q]]

Drive ==
  /\ UNCHANGED plan
  /\ \E m \in Machines :
       LET h == hosts[m]
       IN \/ Check(m, h) \/ Activate(m, h) \/ Tick(m, h) \/ Decide(m, h)
          \/ Persist(m, h) \/ Discover(m, h) \/ Recover(m, h)

Next ==
  \/ Drive \/ Verify
  \/ /\ UNCHANGED plan
     /\ \E m \in Machines :
          LET h == hosts[m]
          IN \/ Start(m, h) \/ Contend(m, h) \/ Reboot(m, h) \/ Confirm(m, h)

Spec == Init /\ [][Next]_vars /\ WF_vars(Drive) /\ WF_vars(Verify)

Attempted(h) == h.result \notin {"", "unrun"}
Failed(h) == h.result \in {"refused", "rolled-back", "failed"}

Expected ==
  CASE mode = "switch" -> Paths("T", "T", "T")
    [] mode = "test" -> Paths("T", "P", "B")
    [] mode = "boot" -> Paths("C", "T", "T")

PlanAccepted ==
  \A m \in Machines :
    (hosts[m].phase = "rejected") <=> (predecessors \in {Cycle, Missing})

PredecessorsFirst ==
  \A m \in Machines :
    LET h == hosts[m]
    IN (Active(h) \/ Attempted(h)) => predecessors[m] \subseteq Succeeded

StopOnFailure ==
  (\E m \in Machines : Failed(hosts[m])) =>
    /\ Cardinality({m \in Machines : Failed(hosts[m])}) = 1
    /\ \A m \in Machines \ Succeeded :
         Failed(hosts[m]) \/ hosts[m].result = "unrun"

Exclusive ==
  \A m \in Machines :
    LET h == hosts[m]
    IN /\ Cardinality(h.owners) <= 1
       /\ ("apply" \in h.owners) <=> (Active(h) /\ h.phase # "interrupted")
       /\ Active(h) => "other" \notin h.owners

ModeChanges ==
  \A m \in Machines :
    LET h == hosts[m]
    IN /\ (mode = "test" \/ (mode = "switch" /\ h.decisions # <<Fresh>>)) =>
            /\ h.paths.profile = "P"
            /\ h.paths.boot = "B"
       /\ mode = "boot" =>
            /\ h.decisions = <<>> /\ h.phase \notin {"activate", "waiting"}
            /\ h.phase \in {"profile", "boot", "commit"} => h.paths.current = "C"
       /\ h.phase = "waiting" => h.paths.current = "T"

OneDecision ==
  \A m \in Machines :
    LET h == hosts[m]
    IN /\ h.decisions \in {<<>>, <<Fresh>>, <<Expired>>}
       /\ h.decisions = <<Fresh>> => route.link = "up" /\ h.left > 0
       /\ h.phase = "waiting" /\ h.left = 0 => h.decisions = <<Expired>>
       /\ h.left > 0 /\ h.decisions = <<>> => h.phase \in {"waiting", "interrupted"}
       /\ h.result = "success" /\ mode # "boot" => h.decisions = <<Fresh>>

FromBootEntry ==
  \A m \in Machines :
    LET h == hosts[m]
    IN (h.phase = "interrupted" \/ h.rebooted) => h.paths.current = h.paths.boot

Ledger ==
  \A m \in Machines :
    LET h == hosts[m]
    IN /\ (h.phase = "done") <=> (h.result # "")
       /\ h.phase \notin {"pending", "checking", "rejected"} /\
          h.result \notin {"refused", "unrun"} => h.start = Original
       /\ Attempted(h) /\ ~h.rebooted => h.recorded = h.paths
       /\ h.result = "unrun" => h.recorded = Empty /\ h.start = Empty
       /\ h.result = "success" => h.recorded = Expected
       /\ h.result = "rolled-back" => h.recorded = Original
       /\ h.result = "failed" => h.recorded # Original

BootVerification ==
  \A m \in Machines :
    LET h == hosts[m]
    IN h.verification.status # "none" =>
         /\ Booted(h)
         /\ h.paths.current = Target
         /\ h.verification.status = "match" =>
              h.verification.request = Fresh /\ route.link = "up"

Waiting ==
  \E m \in Machines :
    hosts[m].phase = "waiting" \/ (hosts[m].left > 0 /\ hosts[m].decisions = <<>>)
Interrupted == \E m \in Machines : hosts[m].phase = "interrupted"
Unverified == \E m \in Machines : Booted(hosts[m]) /\ hosts[m].verification.status = "none"

WaitingEnds == Waiting ~> ~Waiting
RecoveryEnds ==
  /\ Interrupted ~> ~Interrupted
  /\ (<>[]~Interrupted) => (Busy ~> ~Busy)
VerificationEnds == Unverified ~> ~Unverified
====
