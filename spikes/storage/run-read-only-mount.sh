#!/bin/sh
# Reads a prepared index through a read-only bind mount. States:
#   idle    the writer has closed the index
#   live    a writer outside the mount keeps publishing; readers keep the index open
#   reopen  as live, but readers open the index again for every query
#   held    as live, but one reader keeps a single snapshot for three seconds
#   killed  the writer was killed during a write Linux only, needs bubblewrap.
# Usage: ./run-read-only-mount.sh <work directory> [jobs]
bin=$(realpath "$(dirname "$0")/target/release/storage-spike")
if [ "$1" = --one ]; then
  work=$2 kind=$3 state=$4 trial=${5:-1}
  dir=$work/$kind-$state-$trial; rm -rf "$dir"; mkdir -p "$dir"
  store=$kind; read_dir=$dir
  case $kind in sqlite-export|sqlite-immutable-on-live) store=sqlite-full ;; esac
  "$bin" seed "$dir" "$store" XS
  if [ "$kind" = sqlite-export ]; then
    read_dir=$dir/out; mkdir -p "$read_dir"
    "$bin" child-export-loop "$dir" "$read_dir" 200 0.01 > /dev/null
  fi
  before=$(ls "$read_dir" | sort | tr '\n' ' ')
  if [ "$state" = killed ]; then
    if [ "$kind" = sqlite-export ]; then
      "$bin" child-export-loop "$dir" "$read_dir" 200 9 > "$dir.writer" 2>&1 &
    else
      "$bin" child-write "$dir" "$store" 200 10 9 > "$dir.writer" 2>&1 &
    fi
    victim=$!; sleep 0.7; kill -9 $victim; wait $victim 2>/dev/null
  elif [ "$state" != idle ]; then
    if [ "$kind" = sqlite-export ]; then
      "$bin" child-export-loop "$dir" "$read_dir" 200 4 > "$dir.writer" 2>&1 &
    else
      "$bin" child-write "$dir" "$store" 200 10 4 > "$dir.writer" 2>&1 &
    fi
    sleep 0.5
  fi
  mount="bwrap --ro-bind / / --dev /dev --tmpfs /mnt --ro-bind $read_dir /mnt --unshare-all"
  if [ "$state" = held ]; then
    r=$( (sleep 3; echo) | $mount "$bin" child-hold /mnt "$kind" 2>&1 | tail -1 | cut -c1-160)
    wait
    writer=$(tail -1 "$dir.writer")
    want=SAME; [ "$kind" = lmdb ] && want=UNREADABLE
    verdict=UNEXPECTED
    case $r in $want*) case $writer in DONE*) verdict=expected ;; esac ;; esac
    echo "$kind	held	trial=$trial	$verdict	snapshot_after_3s_of_commits=$r	writer: $writer"
    exit 0
  fi
  [ "$state" = reopen ] && export SPIKE_REOPEN=1
  pids=
  for i in 1 2 3 4; do
    $mount "$bin" child-read /mnt "$kind" 200 2 > "$dir.r$i" 2>&1 &
    pids="$pids $!"
  done
  crashed=0
  for p in $pids; do wait "$p" || crashed=$((crashed + 1)); done
  wait
  after=$(ls "$read_dir" | sort | tr '\n' ' ')
  sum() { cat "$dir".r? | awk -v f="$1" 'NF == 6 && $1 ~ /^[0-9]+$/ { t += $f; if ($f > m) m = $f } END { print t + 0, m + 0 }'; }
  same=changed; [ "$before" = "$after" ] && same=unchanged
  # What each store is known to do. Anything else, better or worse, is reported.
  writer=$(tail -1 "$dir.writer" 2>/dev/null)
  outcome=works
  [ "$crashed" = 4 ] && outcome=refused
  { [ "$(sum 4 | cut -d' ' -f1)" != 0 ] || [ "$(sum 5 | cut -d' ' -f1)" != 0 ]; } && outcome=damaged
  [ "$outcome" = works ] && { [ "$crashed" != 0 ] || [ "$(sum 1 | cut -d' ' -f1)" = 0 ]; } && outcome=broken
  want=works
  case $kind-$state in redb-killed) want=refused ;; sqlite-immutable-on-live-reopen) want=damaged ;; esac
  case $state in live|reopen) case $writer in DONE*) ;; *) outcome=writer_failed ;; esac ;; esac
  # Following a live writer means seeing more than one generation. An immutable open cannot.
  [ "$state" = live ] && [ "$kind" != sqlite-immutable-on-live ] && [ "$(sum 6 | cut -d' ' -f2)" -lt 2 ] && outcome=stale
  verdict=UNEXPECTED; [ "$outcome" = "$want" ] && verdict=expected
  echo "$kind	$state	$verdict	$outcome	readers_failed_to_run=$crashed/4	queries=$(sum 1 | cut -d' ' -f1)	errors=$(sum 4 | cut -d' ' -f1)	mixed=$(sum 5 | cut -d' ' -f1)	generations_seen=$(sum 6 | cut -d' ' -f2)	files_$same: $after	writer: $writer"
  grep -h -i "error\|reader:" "$dir".r? | sort | uniq -c | head -3
  exit 0
fi
mkdir -p "$1"
for k in sqlite-full sqlite-immutable-on-live sqlite-export sqlite-copy redb lmdb flat; do
  for s in idle live reopen held killed; do echo "$k $s"; done
  [ "$k" = lmdb ] && for t in 2 3 4 5; do echo "lmdb held $t"; done
done | xargs -P "${2:-4}" -L 1 "$0" --one "$(realpath "$1")" | tee "$1/all.txt"
! grep -q UNEXPECTED "$1/all.txt"
