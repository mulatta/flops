module apply {
  pure val ConfirmTimeout = 2
  pure val Fleet = Set("alpha", "beta")

  type Paths = { current: str, profile: str, boot: str }
  type Route = { before: str, after: str, link: str }
  type Request = { connection: str, address: str, key: str, token: str }
  type Host = {
    phase: str, owners: Set[str], paths: Paths, start: Paths, left: int,
    decisions: List[Request], result: str, reported: Paths, rebooted: bool,
    trial: str, verification: { status: str, request: Request }
  }

  pure val Original = { current: "C", profile: "P", boot: "B" }
  pure val Empty = { current: "", profile: "", boot: "" }
  pure val Target = "T"
  pure val Moved = { before: "default-network", after: "machine-network", link: "up" }
  pure val Routes = Set(
    Moved,
    { before: "explicit", after: "explicit", link: "up" },
    { before: "local", after: "local", link: "up" },
    { before: "install", after: "explicit", link: "up" },
    { before: "explicit", after: "machine-network", link: "old-only" },
    { before: "machine-network", after: "default-network", link: "unresolved" }
  )

  var machines: Set[str]
  var mode: str
  var route: Route
  var hosts: str -> Host

  val Fresh = { connection: "new", address: route.after, key: "bound", token: "current" }
  pure val Expired = { connection: "timer", address: "", key: "", token: "" }
  val Requests = Set(
    Fresh,
    { ...Fresh, connection: "shared", address: route.before },
    { ...Fresh, address: route.before },
    { ...Fresh, key: "other" },
    { ...Fresh, token: "stale" }
  )

  pure val Initial: Host = {
    phase: "pending", owners: Set(), paths: Original, start: Empty, left: 0,
    decisions: [], result: "", reported: Empty, rebooted: false,
    trial: "none", verification: { status: "none", request: Expired }
  }

  pure def running(h: Host): bool = h.start != Empty and h.result == ""
  pure def active(h: Host): bool = h.phase == "checking" or running(h)
  def booted(h: Host): bool = mode == "boot" and h.result == "success" and h.rebooted

  action init = {
    nondet ms = Set(Set("alpha"), Fleet).oneOf()
    nondet kind = Set("switch", "test", "boot").oneOf()
    nondet path = (if (ms.size() == 1) Routes else Set(Moved)).oneOf()
    all {
      machines' = ms, mode' = kind, route' = path,
      hosts' = ms.mapBy(m => Initial),
    }
  }

  action update(m, h) = all {
    machines' = machines, mode' = mode, route' = route,
    hosts' = hosts.set(m, h),
  }

  action finish(m, h, outcome) = update(m, {
    ...h, phase: "done", owners: h.owners.exclude(Set("apply")),
    result: outcome, reported: h.paths, rebooted: false
  })

  action begin(m) = {
    val h = hosts.get(m)
    all {
      m.in(machines),
      h.phase == "pending",
      if (h.owners == Set()) update(m, { ...h, owners: Set("apply"), phase: "checking" })
      else finish(m, h, "refused"),
    }
  }

  action prepare(m, h) = all {
    h.phase == "checking",
    h.paths == Original,
    update(m, { ...h, start: h.paths, phase: if (mode == "boot") "profile" else "activate" }),
  }

  action check(m, h) = any {
    all { h.phase == "checking", finish(m, h, "refused") },
    prepare(m, h),
  }

  action contend(m, h) = any {
    all {
      h.owners == Set(), not(running(h)),
      update(m, { ...h, owners: Set("other") }),
    },
    all {
      "other".in(h.owners),
      update(m, { ...h, owners: h.owners.exclude(Set("other")) }),
    },
  }

  action reboot(m, h) = update(m, {
    ...h, paths: { ...h.paths, current: h.paths.boot }, owners: Set(),
    phase: if (running(h)) "interrupted" else if (h.phase == "checking") "pending" else h.phase,
    rebooted: not(running(h))
  })

  def accept(q: Request): bool = and {
    q.connection == "new",
    q.address == route.before or route.link == "up",
    q.address == route.after,
    q.key == "bound", q.token == "current",
  }

  action verifyTrial(m, h) = all {
    h.phase == "waiting", h.decisions == [], h.trial == "none",
    {
      nondet status = Set("pass", "fail").oneOf()
      if (status == "pass") update(m, { ...h, trial: status })
      else update(m, { ...h, trial: status, left: 0, phase: "recover" })
    },
  }

  pure def trialToken(h: Host): str =
    if (h.phase == "waiting" and h.trial == "pass") "current" else ""

  action confirm(m, h, q) = all {
    h.phase == "waiting", h.decisions == [],
    q.token == trialToken(h),
    accept(q),
    update(m, { ...h, decisions: h.decisions.append(q) }),
  }

  action tick(m, h) = all {
    h.phase == "interrupted" or (h.phase == "waiting" and h.trial == "pass"),
    h.decisions == [], h.left > 0,
    update(m, {
      ...h, left: h.left - 1,
      decisions: if (h.left == 1) h.decisions.append(Expired) else h.decisions
    }),
  }

  action activate(m, h) = all {
    h.phase == "activate",
    update(m, { ...h, paths: { ...h.paths, current: Target }, left: ConfirmTimeout, phase: "waiting" }),
  }

  action decide(m, h) = all {
    h.phase == "waiting", h.decisions != [],
    update(m, { ...h, phase:
      if (h.decisions.head() == Expired) "recover" else if (mode == "test") "commit" else "profile" }),
  }

  action persist(m, h) = any {
    all {
      h.phase == "profile",
      update(m, { ...h, paths: { ...h.paths, profile: Target }, phase: "boot" }),
    },
    all {
      h.phase == "boot",
      {
        nondet installed = Bool.oneOf()
        if (installed) update(m, { ...h, paths: { ...h.paths, boot: Target }, phase: "commit" })
        else update(m, { ...h, phase: "recover" })
      },
    },
    all { h.phase == "commit", finish(m, h, "success") },
  }

  action discover(m, h) = all {
    running(h), h.owners == Set(), h.left == 0 or h.decisions != [],
    update(m, { ...h, owners: Set("apply"), phase: "recover" }),
  }

  pure def repair(p: Paths, start: Paths): Paths =
    if (p.boot != start.boot) { ...p, boot: start.boot }
    else if (p.profile != start.profile) { ...p, profile: start.profile }
    else { ...p, current: start.current }

  action recover(m, h) = all {
    h.phase == "recover",
    if (h.paths == h.start) finish(m, h, "rolled-back")
    else {
      nondet repaired = Bool.oneOf()
      if (repaired) update(m, { ...h, paths: repair(h.paths, h.start) })
      else finish(m, h, "failed")
    },
  }

  action verify = {
    nondet m = machines.oneOf()
    nondet q = Requests.oneOf()
    val h = hosts.get(m)
    val ok = accept(q) and h.paths.current == Target
    all {
      booted(h), h.verification.status == "none",
      update(m, { ...h, verification: { status: if (ok) "match" else "mismatch", request: q } }),
    }
  }

  action drive(m) = {
    val h = hosts.get(m)
    all {
      m.in(machines),
      any {
        check(m, h), activate(m, h), verifyTrial(m, h), tick(m, h), decide(m, h),
        persist(m, h), discover(m, h), recover(m, h),
      },
    }
  }

  action step = any {
    verify,
    {
      nondet m = machines.oneOf()
      val h = hosts.get(m)
      any {
        begin(m), drive(m), contend(m, h), reboot(m, h),
        {
          nondet q = Requests.oneOf()
          confirm(m, h, q)
        },
      }
    },
  }

  action replayInit = {
    nondet kind = Set("switch", "test", "rollback").oneOf()
    nondet path = Routes.oneOf()
    all {
      machines' = Set("alpha"), route' = path,
      mode' = if (kind == "rollback") "switch" else kind,
      hosts' = Map("alpha" -> Initial),
    }
  }

  action replay = {
    val m = "alpha"
    val h = hosts.get(m)
    any {
      begin(m), prepare(m, h), activate(m, h), verifyTrial(m, h), confirm(m, h, Fresh),
      all { route.link != "up", tick(m, h) },
      decide(m, h), persist(m, h), recover(m, h),
    }
  }

  def noHost(predicate: Host => bool): bool =
    machines.forall(m => not(predicate(hosts.get(m))))

  val NoBegin = noHost(h => h.phase == "checking")
  val NoPrepare = noHost(h => h.phase == "activate")
  val NoContention = noHost(h => "other".in(h.owners))
  val NoReboot = noHost(h => h.rebooted or h.phase == "interrupted")
  val NoTrialVerification = noHost(h => h.trial != "none")
  val NoFailedTrialRecovery = noHost(h => h.trial == "fail" and h.phase == "recover")
  val NoConfirmation = noHost(h => h.decisions == [Fresh])
  val NoTick = noHost(h => h.left == ConfirmTimeout - 1)
  val NoActivation = noHost(h => h.phase == "waiting")
  val NoDecision = noHost(h => h.phase == "profile" and h.decisions == [Fresh])
  val NoPersistence = noHost(h => h.phase == "boot")
  val NoDiscovery = noHost(h => h.phase == "recover" and h.paths.current == "B")
  val NoRecovery = noHost(h => h.result == "rolled-back")
  val NoBootVerification = noHost(h => h.verification.status != "none")

  val Expected =
    if (mode == "switch") { current: Target, profile: Target, boot: Target }
    else if (mode == "test") { ...Original, current: Target }
    else { ...Original, profile: Target, boot: Target }

  val Independent = machines.forall(m => hosts.get(m).phase == "pending" implies enabled(begin(m)))

  val Exclusive = machines.forall(m => {
    val h = hosts.get(m)
    and {
      h.owners.size() <= 1,
      "apply".in(h.owners) iff (active(h) and h.phase != "interrupted"),
      active(h) implies not("other".in(h.owners)),
    }
  })

  val ModeChanges = machines.forall(m => {
    val h = hosts.get(m)
    and {
      (mode == "test" or (mode == "switch" and h.decisions != [Fresh])) implies
        (h.paths.profile == "P" and h.paths.boot == "B"),
      mode == "boot" implies and {
        h.decisions == [], not(h.phase.in(Set("activate", "waiting"))),
        h.phase.in(Set("profile", "boot", "commit")) implies h.paths.current == "C",
      },
      h.phase == "waiting" implies h.paths.current == Target,
    }
  })

  val OneDecision = machines.forall(m => {
    val h = hosts.get(m)
    and {
      h.decisions.in(Set([], [Fresh], [Expired])),
      h.decisions == [Fresh] implies (route.link == "up" and h.left > 0),
      (h.phase == "waiting" and h.left == 0) implies h.decisions == [Expired],
      (h.left > 0 and h.decisions == []) implies h.phase.in(Set("waiting", "interrupted")),
      (h.result == "success" and mode != "boot") implies h.decisions == [Fresh],
    }
  })

  val VerifiedTrial = machines.forall(m => {
    val h = hosts.get(m)
    h.decisions == [Fresh] implies h.trial == "pass"
  })

  val FailedTrialRecovery = machines.forall(m => {
    val h = hosts.get(m)
    h.trial == "fail" implies (
      h.phase.in(Set("recover", "interrupted", "done")) and
      trialToken(h) == "" and h.decisions == [] and h.left == 0
    )
  })

  val FromBootEntry = machines.forall(m => {
    val h = hosts.get(m)
    (h.phase == "interrupted" or h.rebooted) implies h.paths.current == h.paths.boot
  })

  val ReportedPaths = machines.forall(m => {
    val h = hosts.get(m)
    and {
      (h.phase == "done") iff (h.result != ""),
      (not(h.phase.in(Set("pending", "checking"))) and h.result != "refused") implies h.start == Original,
      (h.result != "" and not(h.rebooted)) implies h.reported == h.paths,
      h.result == "success" implies h.reported == Expected,
      h.result == "rolled-back" implies h.reported == Original,
      h.result == "failed" implies h.reported != Original,
    }
  })

  val BootVerification = machines.forall(m => {
    val h = hosts.get(m)
    h.verification.status != "none" implies and {
      booted(h), h.paths.current == Target,
      h.verification.status == "match" implies (h.verification.request == Fresh and route.link == "up"),
    }
  })

  val safety = and {
    Independent, Exclusive, ModeChanges, OneDecision, VerifiedTrial, FailedTrialRecovery,
    FromBootEntry, ReportedPaths, BootVerification,
  }

  val waiting = machines.exists(m => {
    val h = hosts.get(m)
    h.phase == "waiting" or (h.left > 0 and h.decisions == [])
  })
  def interrupted(m) = m.in(machines) and hosts.get(m).phase == "interrupted"
  def busy(m) = m.in(machines) and active(hosts.get(m))
  val unverified = machines.exists(m => booted(hosts.get(m)) and hosts.get(m).verification.status == "none")

  val vars = (machines, mode, route, hosts)
  temporal fairness = and {
    weakFair(verify, vars),
    Fleet.forall(m => weakFair(begin(m), vars) and weakFair(drive(m), vars)),
  }
  temporal WaitingEnds = waiting leadsTo not(waiting)
  temporal RecoveryEnds = Fleet.forall(m => and {
    interrupted(m) leadsTo not(interrupted(m)),
    eventually(always(not(interrupted(m)))) implies (busy(m) leadsTo not(busy(m))),
  })
  temporal VerificationEnds = unverified leadsTo not(unverified)
  temporal progress = fairness implies (WaitingEnds and RecoveryEnds and VerificationEnds)
}
