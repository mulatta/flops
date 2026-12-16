module worker {
  const SESSION_LOCK: bool
  const PREPARE_ROOTS: bool
  const RECORD_FORMAT: bool
  const FRESH_TOKEN: bool
  const TRACK_CLEANUP: bool

  type Phase = Idle | Planning | Preparing | Ready | Trial | Committed | Recovering | Stuck
  type Session = { phase: Phase, alive: bool, staged: bool, prepareRoots: Set[str] }
  type Paths = { booted: str, current: str, profile: str }
  type TrialRecord = { format: int, target: str, previous: Paths }
  type Cleanup = NoCleanup | PlanEnded | SessionAborted
  type Verdict = Unchecked | Passed | Failed
  type Request = { fresh: bool, token: str }
  type Machine = {
    lock: str, sessions: str -> Session, recovery: Phase,
    record: TrialRecord, trialRoots: Set[str], token: str, verdict: Verdict,
    confirmation: Request, committedWithToken: bool, interpretedFormat: int,
    store: Set[str], paths: Paths, cleanup: Cleanup,
  }

  pure val Sessions = Set("one", "two")
  pure val Original = { booted: "B", current: "C", profile: "P" }
  pure val SystemRoots = Set("B", "C", "P")
  pure val Format = 1
  pure val Formats = Set(Format, 2)
  pure val NoRecord = { format: 0, target: "", previous: Original }
  pure val NoRequest = { fresh: false, token: "" }
  pure val EmptySession = { phase: Idle, alive: false, staged: false, prepareRoots: Set() }
  pure def target(id) = if (id == "one") "T1" else "T2"
  pure val StorePaths = SystemRoots.union(Sessions.map(target))
  pure val Initial: Machine = {
    lock: "", sessions: Sessions.mapBy(_ => EmptySession), recovery: Idle,
    record: NoRecord, trialRoots: Set(), token: "", verdict: Unchecked,
    confirmation: NoRequest, committedWithToken: true, interpretedFormat: 0,
    store: StorePaths, paths: Original, cleanup: NoCleanup,
  }

  var machine: Machine

  val gcRoots = SystemRoots
    .union(Set(machine.paths.booted, machine.paths.profile))
    .union(machine.trialRoots)
    .union(Sessions.map(id => machine.sessions.get(id).prepareRoots).flatten())
  val hasRecord = machine.record.format != 0
  val pending = hasRecord and machine.recovery != Stuck
  val deadRoots = Sessions.exists(id => {
    val s = machine.sessions.get(id)
    not(s.alive) and s.prepareRoots != Set()
  })

  action recordInit = {
    nondet format = Set(2, 3).oneOf()
    machine' = {
      ...Initial, record: { ...NoRecord, format: format, target: target("one") },
      trialRoots: Set(target("one"), Original.current),
    }
  }

  action init = any { replayInit, recordInit }

  action observe = machine' = machine

  def cleanedSessions = Sessions.mapBy(id => {
    val s = machine.sessions.get(id)
    if (s.alive) s else EmptySession
  })

  action planStart(id) = all {
    not(hasRecord),
    not(machine.sessions.get(id).alive),
    not(SESSION_LOCK) or machine.lock == "",
    machine' = {
      ...machine, lock: id,
      sessions: cleanedSessions.set(id, { ...EmptySession, phase: Planning, alive: true }),
    },
  }

  action planEnd(id) = all {
    machine.sessions.get(id).phase == Planning,
    machine.sessions.get(id).alive,
    machine' = {
      ...machine, lock: "", sessions: machine.sessions.set(id, EmptySession),
      cleanup: if (TRACK_CLEANUP) PlanEnded else NoCleanup,
    },
  }

  action sessionStart(id) = all {
    not(machine.sessions.get(id).alive),
    machine' = {
      ...machine,
      sessions: cleanedSessions.set(id, { ...EmptySession, phase: Preparing, alive: true }),
    },
  }

  action realise(id) = {
    val s = machine.sessions.get(id)
    all {
      s.phase == Preparing,
      s.alive,
      not(s.staged),
      machine' = {
        ...machine, store: machine.store.union(Set(target(id))),
        sessions: machine.sessions.set(id, {
          ...s, staged: true,
          prepareRoots: if (PREPARE_ROOTS) Set(target(id)) else Set(),
        }),
      },
    }
  }

  action prepared(id) = {
    val s = machine.sessions.get(id)
    all {
      s.phase == Preparing,
      s.alive,
      s.staged,
      not(hasRecord),
      not(SESSION_LOCK) or machine.lock == "",
      machine' = { ...machine, lock: id, sessions: machine.sessions.set(id, { ...s, phase: Ready }) },
    }
  }

  action abort(id) = all {
    machine.sessions.get(id).alive,
    machine.sessions.get(id).phase.in(Set(Preparing, Ready)),
    machine' = {
      ...machine,
      lock: if (machine.lock == id) "" else machine.lock,
      sessions: machine.sessions.set(id, EmptySession),
      cleanup: if (TRACK_CLEANUP) SessionAborted else NoCleanup,
    },
  }

  action go(id) = all {
    machine.lock == id,
    machine.sessions.get(id).phase == Ready,
    not(hasRecord),
    machine' = {
      ...machine,
      sessions: machine.sessions.set(id, { ...EmptySession, phase: Trial, alive: true }),
      record: { format: Format, target: target(id), previous: machine.paths },
      trialRoots: Set(target(id), machine.paths.booted, machine.paths.current, machine.paths.profile),
    },
  }

  action activate(id) = all {
    machine.lock == id,
    machine.sessions.get(id).phase == Trial,
    machine.token == "",
    machine.record.target.in(machine.store),
    machine' = { ...machine, token: "current", paths: { ...machine.paths, current: target(id) } },
  }

  action verifyTrial(id, verdict) = all {
    machine.lock == id,
    machine.sessions.get(id).phase == Trial,
    machine.token != "",
    machine.verdict == Unchecked,
    machine' = { ...machine, verdict: verdict },
  }

  pure val Requests = Set(
    { fresh: true, token: "current" },
    { fresh: false, token: "current" },
    { fresh: true, token: "stale" },
  )
  pure def matches(request, token) = request.fresh and request.token == token

  action confirm(id, request) = all {
    machine.lock == id,
    machine.sessions.get(id).phase == Trial,
    machine.token != "",
    machine.confirmation == NoRequest,
    machine.verdict == Passed,
    not(FRESH_TOKEN) or matches(request, machine.token),
    machine' = { ...machine, confirmation: request },
  }

  action timeout(id) = all {
    machine.lock == id,
    machine.sessions.get(id).phase == Trial,
    machine.confirmation == NoRequest,
    machine' = {
      ...machine, lock: "", recovery: Recovering, token: "", verdict: Unchecked,
      sessions: machine.sessions.set(id, { ...EmptySession, phase: Recovering }),
    },
  }

  action commit(id) = all {
    machine.lock == id,
    machine.sessions.get(id).phase == Trial,
    machine.confirmation != NoRequest,
    machine' = {
      ...machine, lock: "", record: NoRecord, trialRoots: Set(), token: "", verdict: Unchecked,
      confirmation: NoRequest, committedWithToken: matches(machine.confirmation, machine.token),
      paths: { ...machine.paths, profile: machine.record.target },
      sessions: machine.sessions.set(id, { ...EmptySession, phase: Committed }),
    },
  }

  val needsRecovery = pending and machine.lock == ""

  action recover = all {
    needsRecovery,
    machine' = if (RECORD_FORMAT and not(machine.record.format.in(Formats)))
      { ...machine, recovery: Stuck }
    else {
      ...machine, recovery: Idle, interpretedFormat: machine.record.format,
      record: NoRecord, trialRoots: Set(),
      paths: {
        ...machine.paths, current: machine.record.previous.current,
        profile: machine.record.previous.profile,
      },
      sessions: Sessions.mapBy(id => {
        val s = machine.sessions.get(id)
        if (s.phase.in(Set(Trial, Recovering))) EmptySession else s
      }),
    },
  }

  action recoverFailed = all {
    needsRecovery,
    machine.record.format.in(Formats),
    machine' = { ...machine, recovery: Stuck, interpretedFormat: machine.record.format },
  }

  action gc(path) = all {
    path.in(machine.store.exclude(gcRoots)),
    machine' = { ...machine, store: machine.store.exclude(Set(path)) },
  }

  action crash(id) = {
    val s = machine.sessions.get(id)
    all {
      s.alive,
      machine' = {
        ...machine,
        lock: if (machine.lock == id) "" else machine.lock,
        token: if (machine.lock == id) "" else machine.token,
        verdict: if (machine.lock == id) Unchecked else machine.verdict,
        confirmation: if (machine.lock == id) NoRequest else machine.confirmation,
        sessions: machine.sessions.set(id, { ...s, alive: false }),
      },
    }
  }

  action reboot = machine' = {
    ...machine, lock: "", sessions: Initial.sessions, token: "", confirmation: NoRequest,
    recovery: Idle, verdict: Unchecked,
    paths: { ...machine.paths, booted: machine.paths.profile, current: machine.paths.profile },
  }

  action step = any {
    observe, reboot, recover, recoverFailed,
    {
      nondet path = StorePaths.oneOf()
      gc(path)
    },
    {
      nondet id = Sessions.oneOf()
      nondet request = Requests.oneOf()
      confirm(id, request)
    },
    {
      nondet id = Sessions.oneOf()
      nondet verdict = Set(Passed, Failed).oneOf()
      verifyTrial(id, verdict)
    },
    {
      nondet id = Sessions.oneOf()
      any {
        planStart(id), planEnd(id), sessionStart(id), realise(id), prepared(id), abort(id),
        go(id), activate(id), timeout(id), commit(id), crash(id),
      }
    },
  }

  action replayInit = machine' = Initial

  action replay = {
    val id = "one"
    val phase = machine.sessions.get(id).phase
    any {
      all { phase == Idle, not(hasRecord), machine.interpretedFormat == 0, sessionStart(id) },
      realise(id), prepared(id), go(id), activate(id),
      {
        nondet verdict = Set(Passed, Failed).oneOf()
        verifyTrial(id, verdict)
      },
      confirm(id, { fresh: true, token: "current" }), commit(id),
      all { machine.verdict == Failed, timeout(id) },
      recover, recoverFailed,
      all {
        phase == Committed or machine.recovery == Stuck or machine.interpretedFormat.in(Formats),
        observe,
      },
    }
  }

  def noSession(predicate: Session => bool): bool =
    Sessions.forall(id => not(predicate(machine.sessions.get(id))))

  val NoPlanStart = noSession(s => s.phase == Planning)
  val NoPlanEnd = machine.cleanup != PlanEnded
  val NoSessionStart = noSession(s => s.phase == Preparing)
  val NoRealise = noSession(s => s.staged)
  val NoPrepared = noSession(s => s.phase == Ready)
  val NoAbort = machine.cleanup != SessionAborted
  val NoGo = noSession(s => s.phase == Trial)
  val NoActivation = machine.token == ""
  val NoTrialVerification = machine.verdict == Unchecked
  val NoConfirmation = machine.confirmation == NoRequest
  val NoTimeout = noSession(s => s.phase == Recovering)
  val NoCommit = noSession(s => s.phase == Committed)
  val NoRecovery = hasRecord or not(machine.interpretedFormat.in(Formats))
  val NoRecoveryFailure = machine.recovery != Stuck or not(machine.interpretedFormat.in(Formats))
  val NoGc = machine.store == StorePaths
  val NoCrash = noSession(s => not(s.alive) and s.phase == Planning)
  val NoReboot = machine.paths.booted == Original.booted

  val Rooted = and {
    machine.paths.current.in(machine.store),
    hasRecord implies
      Set(machine.record.target, machine.record.previous.booted,
        machine.record.previous.current, machine.record.previous.profile).subseteq(machine.store),
    Sessions.forall(id => {
      val s = machine.sessions.get(id)
      (s.alive and s.staged) implies target(id).in(machine.store)
    }),
  }

  val OwnedRoots = and {
    not(hasRecord) implies machine.trialRoots == Set(),
    Sessions.forall(id => {
      val s = machine.sessions.get(id)
      s.prepareRoots != Set() implies (s.staged and s.phase.in(Set(Preparing, Ready)) and s.prepareRoots == Set(target(id)))
    }),
  }

  val Exclusive = Sessions.filter(id => {
    val s = machine.sessions.get(id)
    s.alive and s.phase.in(Set(Planning, Ready, Trial))
  }) == (if (machine.lock == "") Set() else Set(machine.lock))

  val Confirmed = machine.committedWithToken
  val KnownFormat = machine.interpretedFormat.in(Formats.union(Set(0)))
  val safety = and { Rooted, OwnedRoots, Exclusive, Confirmed, KnownFormat }

  action finish(id) = any { timeout(id), commit(id) }
  action cleanDead = {
    nondet id = Sessions.oneOf()
    all { deadRoots, sessionStart(id) }
  }

  temporal fairness = and {
    Sessions.forall(id => weakFair(finish(id), machine)),
    weakFair(recover, machine),
    weakFair(cleanDead, machine),
  }
  temporal TrialsEnd = pending leadsTo not(pending)
  temporal DeadRootsCleared = Sessions.forall(id =>
    (not(machine.sessions.get(id).alive) and machine.sessions.get(id).prepareRoots != Set())
      leadsTo (machine.sessions.get(id).prepareRoots == Set()))
  temporal progress = fairness implies (TrialsEnd and DeadRootsCleared)

  action replayPlan = {
    val id = "one"
    any { planStart(id), planEnd(id) }
  }

  action replayOverlap = {
    val live = Sessions.filter(id => machine.sessions.get(id).alive)
    val preparing = live.exists(id => machine.sessions.get(id).phase == Preparing)
    val trial = live.exists(id => machine.sessions.get(id).phase == Trial)
    val unrooted = machine.store.exclude(gcRoots)
    any {
      all { trial or machine.recovery == Stuck, reboot },
      recover, recoverFailed,
      {
        nondet path = unrooted.oneOf()
        all { trial or (preparing and unrooted.size() > 1), gc(path) }
      },
      {
        nondet id = Sessions.oneOf()
        val phase = machine.sessions.get(id).phase
        any {
          sessionStart(id),
          all { live == Sessions or hasRecord, realise(id) },
          prepared(id), go(id), activate(id),
          all { phase.in(Set(Preparing, Ready, Trial)), crash(id) },
          {
            nondet verdict = Set(Passed, Failed).oneOf()
            verifyTrial(id, verdict)
          },
          confirm(id, { fresh: true, token: "current" }), commit(id),
          all { machine.verdict == Failed, timeout(id) },
        }
      },
    }
  }
}

module fleet {
  const READY_BARRIER: bool

  type Phase = Preparing | Ready | Failed | Aborted | Trial
  type Decision = Waiting | Go | Abort
  pure val Fleet = Set("alpha", "beta")

  var sessions: str -> Phase
  var decision: Decision

  action init = all {
    sessions' = Fleet.mapBy(_ => Preparing),
    decision' = Waiting,
  }

  action prepared(id) = all {
    decision == Waiting,
    sessions.get(id) == Preparing,
    sessions' = sessions.set(id, Ready),
    decision' = decision,
  }

  action failed(id) = all {
    decision == Waiting,
    sessions.get(id).in(Set(Preparing, Ready)),
    sessions' = sessions.set(id, Failed),
    decision' = decision,
  }

  action go = all {
    decision == Waiting,
    if (READY_BARRIER) Fleet.forall(id => sessions.get(id) == Ready)
    else Fleet.exists(id => sessions.get(id) == Ready),
    sessions' = Fleet.mapBy(id => if (sessions.get(id) == Ready) Trial else sessions.get(id)),
    decision' = Go,
  }

  action abort = all {
    decision == Waiting,
    Fleet.exists(id => sessions.get(id) == Failed),
    sessions' = Fleet.mapBy(_ => Aborted),
    decision' = Abort,
  }

  action observe = all { sessions' = sessions, decision' = decision }

  action step = {
    nondet id = Fleet.oneOf()
    any { observe, go, abort, prepared(id), failed(id) }
  }

  val NoReady = Fleet.forall(id => sessions.get(id) != Ready)
  val NoFailure = Fleet.forall(id => sessions.get(id) != Failed)
  val NoFleetGo = decision != Go
  val NoFleetAbort = decision != Abort

  val BothReady = (decision == Go) implies Fleet.forall(id => sessions.get(id) == Trial)
  val AbortedTogether = (decision == Abort) iff Fleet.forall(id => sessions.get(id) == Aborted)
  val safety = and { BothReady, AbortedTogether }
  temporal progress = weakFair(abort, (sessions, decision)) implies
    (Fleet.exists(id => sessions.get(id) == Failed) leadsTo decision == Abort)
}

module workerFixed {
  import worker(SESSION_LOCK = true, PREPARE_ROOTS = true, RECORD_FORMAT = true, FRESH_TOKEN = true, TRACK_CLEANUP = false).*
}

module workerCleanup {
  import worker(SESSION_LOCK = true, PREPARE_ROOTS = true, RECORD_FORMAT = true, FRESH_TOKEN = true, TRACK_CLEANUP = true).*
}

module workerNoLock {
  import worker(SESSION_LOCK = false, PREPARE_ROOTS = true, RECORD_FORMAT = true, FRESH_TOKEN = true, TRACK_CLEANUP = false).*
}

module workerNoPrepareRoots {
  import worker(SESSION_LOCK = true, PREPARE_ROOTS = false, RECORD_FORMAT = true, FRESH_TOKEN = true, TRACK_CLEANUP = false).*
}

module workerNoRecordFormat {
  import worker(SESSION_LOCK = true, PREPARE_ROOTS = true, RECORD_FORMAT = false, FRESH_TOKEN = true, TRACK_CLEANUP = false).*
}

module workerNoFreshToken {
  import worker(SESSION_LOCK = true, PREPARE_ROOTS = true, RECORD_FORMAT = true, FRESH_TOKEN = false, TRACK_CLEANUP = false).*
}

module fleetFixed {
  import fleet(READY_BARRIER = true).*
}

module fleetNoBarrier {
  import fleet(READY_BARRIER = false).*
}
