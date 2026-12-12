---- MODULE collect ----
EXTENDS Naturals, Sequences, FiniteSets, TLC

Server(instance, machine, interface, value, to) ==
  [instanceName |-> instance, roleName |-> "server", machine |-> [name |-> machine],
   settings |-> [interface |-> interface, value |-> value, to |-> to]]

Site(to) == Server("web", "alpha", "site", [upstream |-> "blue"], to)
OtherSite(instance, to) == Server(instance, "beta", "site", [upstream |-> "green"], to)
Port == Server("web", "beta", "port", [port |-> 8000], "")
BadSite == Server("web", "alpha", "site", [port |-> 42], "")

One == [east |-> "proxy"]
Two == [east |-> "proxy", west |-> "proxy"]
Mixed == [east |-> "proxy", north |-> "store"]

Delivery(receiver, interface, key, value, machine) ==
  [receiver |-> receiver, interface |-> interface, key |-> key, value |-> value,
   from |-> [instance |-> key, role |-> "server", machine |-> machine]]

East == Delivery("east", "site", "web", [upstream |-> "blue"], "alpha")
West == Delivery("west", "site", "web", [upstream |-> "blue"], "alpha")
WestApi == Delivery("west", "site", "api", [upstream |-> "green"], "beta")
North == Delivery("north", "port", "web", [port |-> 8000], "beta")

Example(instances, servers, expected) ==
  [instances |-> instances, servers |-> servers, expected |-> expected]

Cases ==
  [empty |-> Example(<<>>, <<>>, [deliveries |-> <<>>]),
   unknown |-> Example(<<>>, <<Site("")>>, [error |-> "unknown interface"]),
   implicit |-> Example(One, <<Site("")>>, [deliveries |-> <<East>>]),
   explicit |-> Example(One, <<Site("east")>>, [deliveries |-> <<East>>]),
   ambiguous |-> Example(Two, <<Site("")>>,
                         [error |-> "ambiguous", candidates |-> {"east", "west"}]),
   selected |-> Example(Two, <<Site("west")>>, [deliveries |-> <<West>>]),
   missing |-> Example(One, <<Site("missing")>>, [error |-> "invalid target"]),
   wrongInterface |-> Example(Mixed, <<Site("north")>>, [error |-> "invalid target"]),
   conflict |-> Example([east |-> "proxy", west |-> "mirror"], <<>>,
                        [error |-> "declaration conflict"]),
   sameTarget |-> Example(One, <<Site(""), OtherSite("web", "")>>,
                          [error |-> "duplicate key"]),
   differentTargets |-> Example(Two, <<Site("east"), OtherSite("web", "west")>>,
                                [error |-> "duplicate key"]),
   wrongType |-> Example(One, <<BadSite>>, [error |-> "wrong type"]),
   differentInterfaces |-> Example(Mixed, <<Site(""), Port>>,
                                   [deliveries |-> <<East, North>>]),
   differentKeys |-> Example(Two, <<Site("east"), OtherSite("api", "west")>>,
                             [deliveries |-> <<East, WestApi>>])]

Interfaces ==
  [proxy |-> [site |-> [upstream : STRING]],
   mirror |-> [site |-> [upstream : STRING]],
   store |-> [port |-> [port : Nat]]]

Export(arg) ==
  [interface |-> arg.settings.interface, key |-> arg.instanceName,
   value |-> arg.settings.value, to |-> arg.settings.to,
   from |-> [instance |-> arg.instanceName, role |-> arg.roleName,
             machine |-> arg.machine.name]]

Route(instances, msg) ==
  LET candidates == {n \in DOMAIN instances :
                       msg.interface \in DOMAIN Interfaces[instances[n]]}
      target == IF msg.to = "" THEN CHOOSE n \in candidates : TRUE ELSE msg.to
  IN IF candidates = {} THEN [error |-> "unknown interface"]
     ELSE IF msg.to = "" /\ Cardinality(candidates) > 1 THEN
       [error |-> "ambiguous", candidates |-> candidates]
     ELSE IF target \notin candidates THEN [error |-> "invalid target"]
     ELSE IF msg.value \notin Interfaces[instances[target]][msg.interface] THEN
       [error |-> "wrong type"]
     ELSE [receiver |-> target, interface |-> msg.interface, key |-> msg.key,
           value |-> msg.value, from |-> msg.from]

Collect(instances, exports) ==
  LET services == {instances[n] : n \in DOMAIN instances}
      conflict == \E s, t \in services :
                    s # t /\ DOMAIN Interfaces[s] \cap DOMAIN Interfaces[t] # {}
      keys == {<<exports[i].interface, exports[i].key>> : i \in DOMAIN exports}
      routes == [i \in DOMAIN exports |-> Route(instances, exports[i])]
      errors == {i \in DOMAIN routes : "error" \in DOMAIN routes[i]}
  IN IF conflict THEN [error |-> "declaration conflict"]
     ELSE IF Cardinality(keys) < Len(exports) THEN [error |-> "duplicate key"]
     ELSE IF errors # {} THEN routes[CHOOSE i \in errors : TRUE]
     ELSE [deliveries |-> routes]

PerInstance(received) ==
  {received[i].from.machine : i \in DOMAIN received}

Needs(allowReturn) ==
  [exports |-> {}, collect |-> {"exports"}, perInstance |-> {"collect"},
   senderModules |-> IF allowReturn THEN {"perInstance"} ELSE {}]

Evaluate(step, instances, servers, inputs) ==
  CASE step = "exports" -> [i \in DOMAIN servers |-> Export(servers[i])]
    [] step = "collect" -> Collect(instances, inputs.exports)
    [] step = "perInstance" ->
         [n \in DOMAIN instances |->
            PerInstance(SelectSeq(inputs.collect.deliveries, LAMBDA d : d.receiver = n))]
    [] step = "senderModules" ->
         IF "perInstance" \in DOMAIN inputs THEN
           UNION {{[receiver |-> n, machine |-> m] : m \in inputs.perInstance[n]}
                    : n \in DOMAIN instances}
         ELSE {}

VARIABLES test, returnModules, values
vars == <<test, returnModules, values>>
example == Cases[test]

Init ==
  /\ test \in DOMAIN Cases
  /\ returnModules \in BOOLEAN
  /\ values = <<>>

Collected == "collect" \in DOMAIN values
Failed == Collected /\ "error" \in DOMAIN values.collect
Done == Failed \/ DOMAIN values = DOMAIN Needs(returnModules)

Force ==
  /\ ~Done
  /\ \E step \in DOMAIN Needs(returnModules) \ DOMAIN values :
       LET deps == Needs(returnModules)[step]
           inputs == [d \in deps |-> values[d]]
       IN /\ deps \subseteq DOMAIN values
          /\ values' = values @@
               (step :> Evaluate(step, example.instances, example.servers, inputs))
  /\ UNCHANGED <<test, returnModules>>

Next == Force \/ (Done /\ UNCHANGED vars)
Spec == Init /\ [][Next]_vars /\ WF_vars(Force)
Termination == <>Done

ExpectedResult == Collected => values.collect = example.expected
CollectionFirst == "perInstance" \in DOMAIN values => Collected
ReturnedModules ==
  Done /\ ~Failed =>
    LET deliveries == example.expected.deliveries
    IN values.senderModules =
         IF returnModules THEN
           {[receiver |-> deliveries[i].receiver, machine |-> deliveries[i].from.machine]
              : i \in DOMAIN deliveries}
         ELSE {}
====
