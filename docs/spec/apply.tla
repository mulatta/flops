---- MODULE apply ----
EXTENDS Naturals, Sequences, FiniteSets

CONSTANT ConfirmTimeout

Paths(c, p, b) == [current |-> c, profile |-> p, boot |-> b]
Original == Paths("C", "P", "B")
Target == "T"

Route(before, after, link) == [before |-> before, after |-> after, link |-> link]
Moved == Route("default-network", "machine-network", "up")
Routes ==
  {Moved, Route("explicit", "explicit", "up"), Route("local", "local", "up"),
   Route("install", "explicit", "up"),
   Route("explicit", "machine-network", "old-only"),
   Route("machine-network", "default-network", "unresolved")}

VARIABLES Machines, mode, route, hosts
deployment == <<Machines, mode, route>>
vars == <<deployment, hosts>>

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
   left |-> 0, decisions |-> <<>>, result |-> "", reported |-> Empty,
   rebooted |-> FALSE, trial |-> "none", verification |-> [status |-> "none"]]

Running(h) == h.start # Empty /\ h.result = ""
Active(h) == h.phase = "checking" \/ Running(h)
Booted(h) == mode = "boot" /\ h.result = "success" /\ h.rebooted

Init ==
  /\ Machines \in {{"alpha"}, {"alpha", "beta"}}
  /\ mode \in {"switch", "test", "boot"}
  /\ route \in IF Cardinality(Machines) = 1 THEN Routes ELSE {Moved}
  /\ hosts = [m \in Machines |-> Initial]

Finish(m, h, outcome) ==
  hosts' = [hosts EXCEPT ![m].phase = "done", ![m].owners = @ \ {"apply"},
                         ![m].result = outcome, ![m].reported = h.paths,
                         ![m].rebooted = FALSE]

Start(m, h) ==
  /\ h.phase = "pending"
  /\ IF h.owners = {}
     THEN hosts' = [hosts EXCEPT ![m].owners = {"apply"}, ![m].phase = "checking"]
     ELSE Finish(m, h, "refused")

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

VerifyTrial(m, h) ==
  /\ h.phase = "waiting"
  /\ h.decisions = <<>> /\ h.trial = "none"
  /\ \E q \in Requests, status \in {"pass", "fail"} :
       /\ Accept(q)
       /\ hosts' = [hosts EXCEPT ![m].trial = status]

Confirm(m, h) ==
  /\ h.phase = "waiting"
  /\ h.trial = "pass"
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
  /\ UNCHANGED deployment
  /\ \E m \in Machines, q \in Requests :
       /\ Booted(hosts[m]) /\ hosts[m].verification.status = "none"
       /\ LET ok == Accept(q) /\ hosts[m].paths.current = Target
          IN hosts' = [hosts EXCEPT ![m].verification =
                         [status |-> IF ok THEN "match" ELSE "mismatch", request |-> q]]

Drive(m) ==
  /\ UNCHANGED deployment
  /\ m \in Machines
  /\ LET h == hosts[m]
     IN \/ Check(m, h) \/ Activate(m, h) \/ Tick(m, h) \/ Decide(m, h)
        \/ Persist(m, h) \/ Discover(m, h) \/ Recover(m, h)

Begin(m) ==
  /\ UNCHANGED deployment
  /\ m \in Machines
  /\ Start(m, hosts[m])

Next ==
  \/ Verify
  \/ \E m \in Machines : Begin(m) \/ Drive(m)
  \/ /\ UNCHANGED deployment
     /\ \E m \in Machines :
          LET h == hosts[m]
          IN \/ Contend(m, h) \/ Reboot(m, h)
             \/ VerifyTrial(m, h) \/ Confirm(m, h)

Fleet == {"alpha", "beta"}
Spec ==
  /\ Init /\ [][Next]_vars /\ WF_vars(Verify)
  /\ \A m \in Fleet : WF_vars(Begin(m)) /\ WF_vars(Drive(m))

Expected ==
  CASE mode = "switch" -> Paths("T", "T", "T")
    [] mode = "test" -> Paths("T", "P", "B")
    [] mode = "boot" -> Paths("C", "T", "T")

Independent ==
  \A m \in Machines : hosts[m].phase = "pending" => ENABLED Start(m, hosts[m])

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

VerifiedTrial ==
  \A m \in Machines :
    LET h == hosts[m]
    IN h.decisions = <<Fresh>> => h.trial = "pass"

FromBootEntry ==
  \A m \in Machines :
    LET h == hosts[m]
    IN (h.phase = "interrupted" \/ h.rebooted) => h.paths.current = h.paths.boot

ReportedPaths ==
  \A m \in Machines :
    LET h == hosts[m]
    IN /\ (h.phase = "done") <=> (h.result # "")
       /\ h.phase \notin {"pending", "checking"} /\ h.result # "refused" => h.start = Original
       /\ h.result # "" /\ ~h.rebooted => h.reported = h.paths
       /\ h.result = "success" => h.reported = Expected
       /\ h.result = "rolled-back" => h.reported = Original
       /\ h.result = "failed" => h.reported # Original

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
Interrupted(m) == m \in Machines /\ hosts[m].phase = "interrupted"
Busy(m) == m \in Machines /\ Active(hosts[m])
Unverified == \E m \in Machines : Booted(hosts[m]) /\ hosts[m].verification.status = "none"

WaitingEnds == Waiting ~> ~Waiting
RecoveryEnds ==
  \A m \in Fleet :
    /\ Interrupted(m) ~> ~Interrupted(m)
    /\ (<>[]~Interrupted(m)) => (Busy(m) ~> ~Busy(m))
VerificationEnds == Unverified ~> ~Unverified
====
