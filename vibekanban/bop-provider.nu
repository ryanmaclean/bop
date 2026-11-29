#!/usr/bin/env nu
# JobCard provider for vibekanban-cli.
# Outputs all job cards as a JSON array to stdout.
# Usage: CARDS_DIR=.cards nu vibekanban/bop-provider.nu

# .cards/ state directory -> vibekanban status
const STATE_MAP = {
  pending: "pending"
  running: "in_progress"
  done: "review"
  merged: "done"
  failed: "blocked"
}

def main [
  --test  # Run internal self-tests
] {
  if $test {
    run_tests
    return
  }

  let cards_dir = ($env.CARDS_DIR? | default ".cards")

  if not ($cards_dir | path exists) {
    print --stderr $"ERROR: CARDS_DIR '($cards_dir)' does not exist"
    exit 1
  }

  collect_tasks $cards_dir | to json --indent 2
}

# duration_s if present, else seconds since started_at, else null.
def elapsed_seconds [meta: record] {
  let dur = (try { $meta.duration_s? | into float } catch { null })
  if $dur != null {
    return $dur
  }
  let started = ($meta.started_at? | default null)
  if $started == null {
    return null
  }
  try {
    (((date now) - ($started | into datetime)) / 1sec) | math round --precision 1
  } catch {
    null
  }
}

# Cards in one state directory; unreadable or missing meta.json is skipped.
def read_state_dir [dir: string, status: string, team: string] {
  if not ($dir | path exists) or (($dir | path type) != "dir") {
    return []
  }
  ls --all $dir
  | where type == "dir"
  | where {|e| ($e.name | str ends-with ".bop") }
  | sort-by name
  | each {|e|
    let meta_path = ($e.name | path join "meta.json")
    let meta = (try { open --raw $meta_path | from json } catch { null })
    if ($meta | describe | str starts-with "record") {
      let stem = ($e.name | path parse | get stem)
      let id = ($meta.id? | default $stem)
      {
        id: $id
        title: ($meta.title? | default $id)
        status: $status
        team: $team
        stage: ($meta.stage? | default "")
        priority: ($meta.priority? | default "P4")
        provider: ($meta.provider? | default "")
        elapsed_s: (elapsed_seconds $meta)
        progress: $meta.progress?
        ac_spec_id: $meta.ac_spec_id?
        meta_path: $meta_path
      }
    }
  }
  | compact
}

# Flat layout: <cards>/<state>/<card>.bop
# Team layout: <cards>/<team>/<state>/<card>.bop
def collect_tasks [cards_dir: string] {
  ls --all $cards_dir
  | where type == "dir"
  | sort-by name
  | each {|entry|
    let name = ($entry.name | path basename)
    if $name in ($STATE_MAP | columns) {
      read_state_dir $entry.name ($STATE_MAP | get $name) "root"
    } else {
      $STATE_MAP | items {|state, status|
        read_state_dir ($entry.name | path join $state) $status $name
      } | flatten
    }
  }
  | flatten
}

def run_tests [] {
  use std/assert

  let root = (mktemp --directory)
  let mk = {|path: string, meta: string|
    mkdir $path
    $meta | save --force ($path | path join "meta.json")
  }

  # Flat layout
  do $mk ($root | path join "pending" "a.bop") '{"id":"a","title":"Task A","stage":"plan","priority":"P1","duration_s":12.5}'
  do $mk ($root | path join "merged" "b.bop") '{"title":"No id"}'
  # Team layout
  do $mk ($root | path join "team-cli" "running" "c.bop") '{"id":"c","started_at":"2020-01-01T00:00:00Z","progress":40,"ac_spec_id":"007"}'
  # Skipped: invalid JSON, missing meta.json, non-.bop directory
  do $mk ($root | path join "failed" "bad.bop") 'not json'
  mkdir ($root | path join "failed" "nometa.bop")
  do $mk ($root | path join "failed" "plain") '{"id":"plain"}'

  let tasks = (collect_tasks $root)
  assert equal ($tasks | length) 3
  assert equal ($tasks | get id | sort) ["a" "b" "c"]

  let a = ($tasks | where id == "a" | first)
  assert equal $a.status "pending"
  assert equal $a.team "root"
  assert equal $a.priority "P1"
  assert equal $a.elapsed_s 12.5

  let b = ($tasks | where id == "b" | first)
  assert equal $b.status "done"
  assert equal $b.title "No id"
  assert equal $b.priority "P4"
  assert equal $b.elapsed_s null

  let c = ($tasks | where id == "c" | first)
  assert equal $c.status "in_progress"
  assert equal $c.team "team-cli"
  assert equal $c.progress 40
  assert equal $c.ac_spec_id "007"
  assert ($c.elapsed_s > 1000000) "started_at in the past gives positive elapsed"

  rm --recursive --force $root
  print "PASS: bop-provider.nu"
}
