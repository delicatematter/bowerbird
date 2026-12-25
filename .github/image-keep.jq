# Which versions of one container package to delete: prune-images.sh gives the input,
# {versions: [{id, digest, created_at, tags}], parts: {<index digest>: [<digest>]}}, and the arguments:
#   $rule      "releases": keep latest, main, vX and vX.Y for good, and any other tag for $keep days
#              "newest": keep the $keep newest tagged versions, and the tags and digests in $pins
#   $leftover  days an untagged version stays that no kept one is made of
#   $now       seconds since 1970
def age: ($now - (.created_at | fromdate)) / 86400;
def moving: any(.tags[]; test("^(latest|main|v[0-9]+(\\.[0-9]+)?)$"));

.parts as $parts
| [.versions[] | select(.tags != [])] as $tagged
| (if $rule == "releases" then
    [$tagged[] | select(moving or age < $keep)]
  elif $rule == "newest" then
    ($tagged | sort_by(.created_at) | reverse | .[:$keep]) + [.versions[] | select(any(.tags[], .digest; IN($pins[])))]
  else error("no rule \($rule)") end
  | map(.digest, $parts[.digest][]?)) as $kept
| .versions[]
| select(.digest | IN($kept[]) | not)
| select(.tags != [] or age >= $leftover)
