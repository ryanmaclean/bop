#!/usr/bin/env nu
# Lane throughput metrics for blue/green card lanes.

# Seconds since epoch for an RFC3339 timestamp, or null when missing/unparseable.
def parse_created [raw: any]: nothing -> any {
  if ($raw | describe) != "string" or $raw == "" { return null }
  try { ($raw | into datetime | into int) / 1_000_000_000 } catch { null }
}

def safe_div [a: number, b: number]: nothing -> float {
  if $b == 0 { 0.0 } else { ($a | into float) / $b }
}

# Metrics for one lane directory, over cards completed inside the window.
def lane_stats [lane_root: string, window_minutes: int, cutoff: float]: nothing -> record {
  let cards = (["merged" "failed"] | each {|state|
    let dir = ($lane_root | path join $state)
    if not ($dir | path exists) { [] } else {
      glob ($dir | path join "*.bop") | each {|card|
        let mtime = (try { (ls -D $card | first | get modified | into int) / 1_000_000_000 } catch { null })
        if $mtime == null or $mtime < $cutoff { null } else {
          let meta_path = ($card | path join "meta.json")
          let meta = (try { open $meta_path } catch { {} })
          let meta = if ($meta | describe) =~ '^record' { $meta } else { {} }
          {state: $state, mtime: $mtime, meta: $meta}
        }
      } | compact
    }
  } | flatten)

  let merged = ($cards | where state == "merged" | length)
  let failed = ($cards | where state == "failed" | length)
  let total = $merged + $failed
  let policy_violations = ($cards | where {|c| ($c.meta | get -o failure_reason) == "policy_violation" } | length)
  let retry_counts = ($cards | each {|c| try { ($c.meta | get -o retry_count | default 0 | into int) } catch { 0 } })
  let retries = ($retry_counts | where {|n| $n > 0 } | length)
  let lead_times = ($cards | each {|c|
    let created = (parse_created ($c.meta | get -o created))
    if $created != null and $c.mtime >= $created { ($c.mtime - $created) / 60.0 } else { null }
  } | compact)

  {
    failed: $failed
    generated_at_utc: (date now | date to-timezone UTC | format date "%Y-%m-%dT%H:%M:%S%.6f+00:00")
    lead_time_avg_min: (if ($lead_times | is-empty) { 0.0 } else { $lead_times | math avg })
    merged: $merged
    orphan_recovery_events: ($retry_counts | where {|n| $n > 0 } | reduce --fold 0 {|n, acc| $acc + $n })
    policy_violation_rate: (safe_div $policy_violations $total)
    policy_violations: $policy_violations
    retry_rate: (safe_div $retries $total)
    success_rate: (safe_div $merged $total)
    total_completed: $total
    window_minutes: $window_minutes
  }
}

def main [
  --test                       # Run internal self-tests
  --window-minutes: int = 1440  # Time window in minutes (default 24h)
  --output: string = "table"    # Output format: table or json
] {
  if $test {
    run_tests
    return
  }

  let root = ($env.FILE_PWD | path dirname)
  let cutoff = ((date now | into int) / 1_000_000_000) - ($window_minutes * 60)
  let results = {
    blue: (lane_stats ($root | path join ".cards-blue") $window_minutes $cutoff)
    green: (lane_stats ($root | path join ".cards-green") $window_minutes $cutoff)
  }

  if $output == "json" {
    print ($results | to json --indent 2)
    return
  }

  let fmt = {|x, n| $x | into float | math round --precision $n | into string --decimals $n }
  print (["lane" "completed" "success_rate" "policy_violation_rate" "retry_rate" "lead_time_avg_min" "orphan_recovery_events"] | str join "\t")
  for lane in [blue green] {
    let r = ($results | get $lane)
    print ([
      $lane
      ($r.total_completed | into string)
      (do $fmt $r.success_rate 3)
      (do $fmt $r.policy_violation_rate 3)
      (do $fmt $r.retry_rate 3)
      (do $fmt $r.lead_time_avg_min 1)
      ($r.orphan_recovery_events | into string)
    ] | str join "\t")
  }
}

def run_tests [] {
  use std/assert

  let tmp = (mktemp -d)
  let now_s = ((date now | into int) / 1_000_000_000)
  let lane = ($tmp | path join ".cards-blue")
  let mk = {|state: string, name: string, meta: record|
    let card = ($lane | path join $state $"($name).bop")
    mkdir $card
    $meta | to json | save -f ($card | path join "meta.json")
  }
  let created = ((date now) - 10min | format date "%Y-%m-%dT%H:%M:%SZ")
  do $mk "merged" "a" {created: $created}
  do $mk "merged" "b" {created: $created, retry_count: 2}
  do $mk "failed" "c" {failed_reason: "x", failure_reason: "policy_violation"}
  do $mk "failed" "d" {}

  let s = (lane_stats $lane 60 ($now_s - 3600))
  assert equal $s.total_completed 4
  assert equal $s.merged 2
  assert equal $s.failed 2
  assert equal $s.policy_violations 1
  assert equal $s.success_rate 0.5
  assert equal $s.policy_violation_rate 0.25
  assert equal $s.retry_rate 0.25
  assert equal $s.orphan_recovery_events 2
  assert ($s.lead_time_avg_min > 0.0) "lead time should come from created timestamps"

  # Cards outside the window are ignored; a missing lane yields zeros.
  let old = (lane_stats $lane 60 ($now_s + 3600))
  assert equal $old.total_completed 0
  assert equal $old.success_rate 0.0
  let none = (lane_stats ($tmp | path join "absent") 60 0.0)
  assert equal $none.total_completed 0

  assert equal (parse_created "") null
  assert equal (parse_created "not a date") null
  rm -rf $tmp
  print "PASS: lane_metrics.nu"
}
