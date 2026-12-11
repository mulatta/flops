def link($source): "mkdir -p $out/flops && ln -s \($source) $out/flops/source";

def revision:
  test("^mkdir -p \\$out/flops && printf '%s\\\\n' '?[0-9A-Za-z._-]+'? > \\$out/flops/revision$");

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

def lines: if type == "string" then split("\n") else [tojson] end;

def minus($other):
  reduce $other[] as $line (.; (index([$line])) as $i | if $i == null then . else del(.[$i]) end);

def changed_lines:
  (.[0] | lines) as $a
  | (.[1] | lines) as $b
  | [($a | minus($b)), ($b | minus($a))];

.changes as $changes
| [$changes[] | select(.what == "input source")] as $sources
| [$sources[] | .a // empty] as $old
| [$sources[] | .b // empty] as $new
| [$changes[] | select(.what == "env" or .what == "structured attrs") | differing_values | changed_lines] as $pairs
| [$pairs[][0][] | select(revision | not)] as $removed
| [$pairs[][1][] | select(revision | not)] as $added
| {
    inputDrvs: ((.inputDrvs | length) == 0),
    kinds: ($changes | all(.what == "input source" or .what == "env" or .what == "structured attrs")),
    sources: (
      (($old | length) == 0 and ($new | length) == 0)
      or (
        ($old | length) == 1
        and ($new | length) == 1
        and ($old[0] | endswith("-source"))
        and ($new[0] | endswith("-source"))
      )
    ),
    text: (
      $removed == [$old[0] // empty | link(.)]
      and $added == [$new[0] // empty | link(.)]
    )
  }
| [to_entries[] | select(.value | not) | .key] as $failed
| ($failed == $fails) or error("failed conditions \($failed), expected \($fails): \($changes)")
