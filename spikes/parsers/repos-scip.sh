#!/bin/sh
# Indexes every repository of repos.tsv. <repos> comes from fetch-repos.sh.
# Writes one TSV line per run: id, mode, exit, seconds, peak KiB, index bytes.
set -u
here=$(cd "$(dirname "$0")" && pwd) repos=$1 out=$2
printf 'id\tmode\texit\tseconds\tpeak_kib\tindex_bytes\n'
grep -v '^#' "$here/repos.tsv" | while IFS="$(printf '\t')" read -r id _size url _commit; do
  case $id in
    cargo-codesign-rs|tellus|tokio) modes="rust rust-hardened" ;;
    vercel-error|glm-acp-agent|vue-core) modes=typescript ;;
    *) modes=python ;;
  esac
  for mode in $modes; do
    w=$out/$id-$mode
    "$here/producers/index-repo.sh" $mode "$repos/$id" "$w" </dev/null >/dev/null 2>&1
    status=$?
    cost=$(tail -1 "$w/cost.txt" 2>/dev/null || echo "- -")
    bytes=$(wc -c < "$w/index.scip" 2>/dev/null | tr -d ' ')
    printf '%s\t%s\t%s\t%s\t%s\t%s\n' "$id" "$mode" "$status" "${cost% *}" "${cost#* }" "${bytes:--}"
  done
done
