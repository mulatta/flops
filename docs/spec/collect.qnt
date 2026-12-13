module collect {
  type Value = Upstream(str) | PortNumber(int)
  type Server = {
    instanceName: str, roleName: str, machine: { name: str },
    settings: { interface: str, value: Value, to: str }
  }
  type Source = { instance: str, role: str, machine: str }
  type Export = { interface: str, key: str, value: Value, to: str, from: Source }
  type Delivery = { receiver: str, interface: str, key: str, value: Value, from: Source }
  type Result = Deliveries(List[Delivery]) | Error(str) | Ambiguous(Set[str])
  type Instances = str -> str
  type Example = { instances: Instances, servers: List[Server], expected: Result }
  type SenderModule = { receiver: str, machine: str }
  type Values = {
    forced: Set[str], exports: List[Export], collect: Result,
    perInstance: str -> Set[str], senderModules: Set[SenderModule]
  }

  pure def server(instance: str, machine: str, interface: str, value: Value, target: str): Server = {
    instanceName: instance, roleName: "server", machine: { name: machine },
    settings: { interface: interface, value: value, to: target }
  }
  pure def site(target) = server("web", "alpha", "site", Upstream("blue"), target)
  pure def otherSite(instance, target) = server(instance, "beta", "site", Upstream("green"), target)
  pure val Port = server("web", "beta", "port", PortNumber(8000), "")
  pure val BadSite = server("web", "alpha", "site", PortNumber(42), "")

  pure val One = Map("east" -> "proxy")
  pure val Two = Map("east" -> "proxy", "west" -> "proxy")
  pure val Mixed = Map("east" -> "proxy", "north" -> "store")

  pure def delivery(receiver: str, interface: str, key: str, value: Value, machine: str): Delivery = {
    receiver: receiver, interface: interface, key: key, value: value,
    from: { instance: key, role: "server", machine: machine }
  }
  pure val East = delivery("east", "site", "web", Upstream("blue"), "alpha")
  pure val West = delivery("west", "site", "web", Upstream("blue"), "alpha")
  pure val WestApi = delivery("west", "site", "api", Upstream("green"), "beta")
  pure val North = delivery("north", "port", "web", PortNumber(8000), "beta")

  pure def example(instances: Instances, servers: List[Server], expected: Result): Example = {
    instances: instances, servers: servers, expected: expected
  }
  pure val Cases = Map(
    "empty" -> example(Map(), [], Deliveries([])),
    "unknown" -> example(Map(), [site("")], Error("unknown interface")),
    "implicit" -> example(One, [site("")], Deliveries([East])),
    "explicit" -> example(One, [site("east")], Deliveries([East])),
    "ambiguous" -> example(Two, [site("")], Ambiguous(Set("east", "west"))),
    "selected" -> example(Two, [site("west")], Deliveries([West])),
    "missing" -> example(One, [site("missing")], Error("invalid target")),
    "wrongInterface" -> example(Mixed, [site("north")], Error("invalid target")),
    "conflict" -> example(Map("east" -> "proxy", "west" -> "mirror"), [], Error("declaration conflict")),
    "sameTarget" -> example(One, [site(""), otherSite("web", "")], Error("duplicate key")),
    "differentTargets" -> example(Two, [site("east"), otherSite("web", "west")], Error("duplicate key")),
    "wrongType" -> example(One, [BadSite], Error("wrong type")),
    "differentInterfaces" -> example(Mixed, [site(""), Port], Deliveries([East, North])),
    "differentKeys" -> example(Two, [site("east"), otherSite("api", "west")], Deliveries([East, WestApi]))
  )

  type Schema = UpstreamString | NaturalPort
  pure val Interfaces = Map(
    "proxy" -> Map("site" -> UpstreamString),
    "mirror" -> Map("site" -> UpstreamString),
    "store" -> Map("port" -> NaturalPort)
  )
  pure def accepts(schema: Schema, value: Value): bool = match value {
    | Upstream(_) => schema == UpstreamString
    | PortNumber(n) => schema == NaturalPort and n >= 0
  }

  pure def serverExport(arg: Server): Export = {
    interface: arg.settings.interface, key: arg.instanceName,
    value: arg.settings.value, to: arg.settings.to,
    from: { instance: arg.instanceName, role: arg.roleName, machine: arg.machine.name }
  }

  pure def route(instances: Instances, msg: Export): Result = {
    val candidates = instances.keys().filter(n => msg.interface.in(Interfaces.get(instances.get(n)).keys()))
    if (candidates == Set()) Error("unknown interface")
    else if (msg.to == "" and candidates.size() > 1) Ambiguous(candidates)
    else {
      val target = if (msg.to == "") candidates.chooseSome() else msg.to
      if (not(target.in(candidates))) Error("invalid target")
      else if (not(accepts(Interfaces.get(instances.get(target)).get(msg.interface), msg.value))) Error("wrong type")
      else Deliveries([{
        receiver: target, interface: msg.interface, key: msg.key, value: msg.value, from: msg.from
      }])
    }
  }

  pure def failed(r: Result): bool = match r { Deliveries(_) => false | _ => true }
  pure def deliveries(r: Result): List[Delivery] = match r { Deliveries(ds) => ds | _ => [] }
  pure def mapList(xs: List[a], f: a => b): List[b] = xs.foldl([], (ys, x) => ys.append(f(x)))

  pure def collectExports(instances: Instances, exports: List[Export]): Result = {
    val services = instances.keys().map(n => instances.get(n))
    val conflict = services.exists(s => services.exists(t =>
      s != t and Interfaces.get(s).keys().intersect(Interfaces.get(t).keys()) != Set()))
    val exportKeys = exports.indices().map(i => (exports[i].interface, exports[i].key))
    if (conflict) Error("declaration conflict")
    else if (exportKeys.size() < exports.length()) Error("duplicate key")
    else {
      val routes = exports.mapList(msg => route(instances, msg))
      val errors = routes.indices().filter(i => failed(routes[i]))
      if (errors != Set()) routes[errors.chooseSome()]
      else Deliveries(routes.foldl([], (ds, r) => ds.concat(deliveries(r))))
    }
  }

  pure def needs(allowReturn: bool): str -> Set[str] = Map(
    "exports" -> Set(), "collect" -> Set("exports"), "perInstance" -> Set("collect"),
    "senderModules" -> (if (allowReturn) Set("perInstance") else Set())
  )

  var test: str
  var returnModules: bool
  var values: Values

  val inputs = Cases.get(test)
  val dependencies = needs(returnModules)
  val collected = "collect".in(values.forced)
  val done = (collected and failed(values.collect)) or values.forced == dependencies.keys()

  def evaluate(stage: str): Values = {
    val updated = { ...values, forced: values.forced.union(Set(stage)) }
    if (stage == "exports") { ...updated, exports: inputs.servers.mapList(s => serverExport(s)) }
    else if (stage == "collect") { ...updated, collect: collectExports(inputs.instances, values.exports) }
    else if (stage == "perInstance") {
      val ds = deliveries(values.collect)
      { ...updated, perInstance: inputs.instances.keys().mapBy(n =>
        ds.indices().filter(i => ds[i].receiver == n).map(i => ds[i].from.machine)) }
    } else {
      val modules = if ("perInstance".in(dependencies.get(stage)))
        inputs.instances.keys().map(n => values.perInstance.get(n).map(m => { receiver: n, machine: m })).flatten()
        else Set()
      { ...updated, senderModules: modules }
    }
  }

  action init = {
    nondet name = Cases.keys().oneOf()
    nondet allowReturn = Bool.oneOf()
    all {
      test' = name, returnModules' = allowReturn,
      values' = { forced: Set(), exports: [], collect: Deliveries([]), perInstance: Map(), senderModules: Set() },
    }
  }

  action force = {
    nondet stage = dependencies.keys().exclude(values.forced).oneOf()
    all {
      not(done), dependencies.get(stage).subseteq(values.forced),
      test' = test, returnModules' = returnModules, values' = evaluate(stage),
    }
  }
  action step = any {
    force,
    all { done, test' = test, returnModules' = returnModules, values' = values },
  }

  val NoExports = not("exports".in(values.forced))
  val NoCollection = not(collected)
  val NoPerInstance = not("perInstance".in(values.forced))
  val NoSenderModules = values.senderModules == Set()

  val ExpectedResult = collected implies values.collect == inputs.expected
  val CollectionFirst = "perInstance".in(values.forced) implies collected
  val ReturnedModules = {
    val ds = deliveries(inputs.expected)
    (done and not(failed(values.collect))) implies (values.senderModules ==
      (if (returnModules) ds.indices().map(i => { receiver: ds[i].receiver, machine: ds[i].from.machine })
       else Set()))
  }
  val safety = ExpectedResult and CollectionFirst and ReturnedModules

  val vars = (test, returnModules, values)
  temporal progress = weakFair(force, vars) implies eventually(done)
}
