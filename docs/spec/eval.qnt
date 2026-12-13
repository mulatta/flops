module eval {
  const Legacy: bool

  type Job = { revision: str, machines: Set[str] }
  type Node = List[str]

  pure val System = Map("alpha" -> "linux", "beta" -> "linux", "gamma" -> "darwin")
  pure val Machines = if (Legacy) Set("alpha", "beta") else System.keys()
  pure val Revisions = Set("from", "to")

  var selected: Set[str]
  var queue: List[Job]
  var phase: str -> str
  var busy: bool
  var forced: Set[Node]
  var evals: Node -> int

  pure def job(revision: str, names: Set[str]): Job = { revision: revision, machines: names }

  pure val Inventory = ["inventory"]
  pure def modNode(m: str): Node = ["module", m]
  pure def top(m: str): Node = ["top", m]
  pure def pkgs(m: str): Node = ["pkgs", System.get(m), if (Legacy) m else "shared"]

  pure def deps(n: Node): Set[Node] =
    if (n[0] == "module") Set(Inventory)
    else if (n[0] == "top") {
      val m = n[1]
      val modules = if (Legacy) Machines else Set(m)
      modules.map(modNode).union(Set(pkgs(m)))
    } else Set()

  pure def withDeps(nodes: Set[Node]): Set[Node] = nodes.union(nodes.map(deps).flatten())

  val current = queue.head()
  val targets = if (current.machines == Set()) Set(Inventory) else current.machines.map(top)
  def copies(n: Node): int = if (evals.keys().contains(n)) evals.get(n) else 0

  action init = {
    nondet names = (if (Legacy) Set(Machines)
                    else Set(Set("alpha"), Set("alpha", "beta"), Set("alpha", "gamma"))).oneOf()
    all {
      selected' = names,
      queue' = if (Legacy) [job("from", Set()), job("from", Set("alpha")), job("from", Set("beta"))]
               else [job("from", Set()), job("to", Set()), job("from", names), job("to", names)],
      phase' = Revisions.mapBy(_ => "unread"),
      busy' = false,
      forced' = Set(),
      evals' = Map(),
    }
  }

  action startProcess = all {
    not(busy), queue.length() > 0,
    busy' = true, forced' = Set(), evals' = if (Legacy) evals else Map(),
    selected' = selected, queue' = queue, phase' = phase,
  }

  action force = all {
    busy,
    {
      nondet n = targets.withDeps().withDeps().exclude(forced).oneOf()
      val key = if (n[0] == "pkgs") ["pkgs", n[1]] else n
      all {
        deps(n).subseteq(forced),
        forced' = forced.union(Set(n)), evals' = evals.put(key, copies(key) + 1),
        selected' = selected, queue' = queue, phase' = phase, busy' = busy,
      }
    },
  }

  action endProcess = all {
    busy, targets.subseteq(forced),
    busy' = false,
    phase' = phase.set(current.revision, if (current.machines == Set()) "read" else "evaluated"),
    queue' = queue.tail(),
    selected' = selected, forced' = forced, evals' = evals,
  }

  action done = all {
    queue.length() == 0,
    selected' = selected, queue' = queue, phase' = phase,
    busy' = busy, forced' = forced, evals' = evals,
  }

  action step = any { startProcess, force, endProcess, done }

  val NoProcessStart = not(busy)
  val NoForce = forced == Set()
  val NoProcessEnd = Revisions.forall(r => phase.get(r) == "unread")

  val DiffOrder = all {
    busy implies
      (if (current.machines == Set()) phase.get(current.revision) == "unread"
       else all {
         Revisions.forall(r => phase.get(r) != "unread"),
         phase.get(current.revision) == "read",
         current.machines == selected,
       }),
    queue.length() == 0 implies Revisions.forall(r => phase.get(r) == "evaluated"),
  }
  val InventoryOnce = copies(Inventory) <= 1
  val OnlyAskedMachines = busy implies Machines.forall(m =>
    forced.contains(modNode(m)) implies current.machines.contains(m))
  val PkgsOncePerSystem = Machines.map(m => System.get(m)).forall(s => copies(["pkgs", s]) <= 1)
  val EachMachineOnce = Machines.forall(m => copies(modNode(m)) <= 1 and copies(top(m)) <= 1)
  val safety = all { enabled(step), DiffOrder, InventoryOnce, OnlyAskedMachines, PkgsOncePerSystem, EachMachineOnce }
}

module evalFixed { import eval(Legacy = false).* }
module evalLegacy { import eval(Legacy = true).* }
