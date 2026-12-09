def link($source): "ln -s \($source) $out/flake";

def differing_values:
  if .what == "structured attrs" then
    (.a | fromjson) as $a
    | (.b | fromjson) as $b
    | ([$a, $b] | map(keys) | add | unique)[]
    | select($a[.] != $b[.])
    | [$a[.], $b[.]]
  else
    [.a, .b]
  end;

def changed_lines:
  map(if type == "string" then split("\n") else [tojson] end)
  | transpose[]
  | select(.[0] != .[1]);

.changes as $changes
| [$changes[] | select(.what == "input source")] as $sources
| [$sources[] | .a // empty] as $old
| [$sources[] | .b // empty] as $new
| [$changes[] | select(.what == "env" or .what == "structured attrs") | differing_values | changed_lines] as $lines
| [
    (.inputDrvs | length) == 0,
    ($changes | all(.what == "input source" or .what == "env" or .what == "structured attrs")),
    ($old | length) == 1,
    ($new | length) == 1,
    ($old[0] // "" | endswith("-source")),
    ($new[0] // "" | endswith("-source")),
    $lines == [[link($old[0]), link($new[0])]]
  ]
| (all == $equal) or error("equal modulo source is \(all), expected \($equal): \($changes)")
