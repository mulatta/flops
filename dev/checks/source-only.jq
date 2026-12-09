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
| {
    inputDrvs: ((.inputDrvs | length) == 0),
    kinds: ($changes | all(.what == "input source" or .what == "env" or .what == "structured attrs")),
    sources: (
      ($old | length) == 1
      and ($new | length) == 1
      and ($old[0] // "" | endswith("-source"))
      and ($new[0] // "" | endswith("-source"))
    ),
    text: ($lines == [[link($old[0]), link($new[0])]])
  }
| [to_entries[] | select(.value | not) | .key] as $failed
| ($failed == $fails) or error("failed conditions \($failed), expected \($fails): \($changes)")
