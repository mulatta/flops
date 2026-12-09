#!/usr/bin/env bash
set -euo pipefail

root=$(git -C "$(dirname "$0")" rev-parse --show-toplevel)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

cp -R "$root/dev/fixtures/a/." "$tmp"
git -C "$tmp" init -q
git -C "$tmp" add -A
git -C "$tmp" -c user.name=flops -c user.email=flops@example.invalid commit -q -m fixture

git_ref="git+file://$tmp?rev=$(git -C "$tmp" rev-parse HEAD)"
store=$(nix flake metadata --json "$git_ref" | jq -r .path)
attr=nixosConfigurations.machine.config.system.build.toplevel.drvPath

from_git=$(nix eval --raw --override-input flops "git+file://$root" "$git_ref#$attr")
from_store=$(nix eval --raw --override-input flops "git+file://$root" "path:$store#$attr")

echo "$git_ref: $from_git"
echo "path:$store: $from_store"
[ "$from_git" = "$from_store" ]
