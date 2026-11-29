#!/usr/bin/env nu
# ollama-local.nu — run a card prompt against a local Ollama model
#
# Usage (called by dispatcher):
#   ollama-local.nu <workdir> <prompt_file> <stdout_log> <stderr_log> [timeout]
#
# Exit codes:
#   0   success
#   75  transient (ollama not running, model not loaded) → pending/, rotate provider
#   1   other failure → failed/
#
# Env vars:
#   OLLAMA_MODEL   model to use (default: qwen2.5-coder:7b)
#   OLLAMA_HOST    base URL (default: http://localhost:11434)

def main [
    workdir: string = "",
    prompt_file: string = "",
    stdout_log: string = "",
    stderr_log: string = "",
    _memory_out?: string,  # memory output file; read via BOP_MEMORY_OUT env
    --test  # Run self-tests
] {
    if $test {
        run_tests
        return
    }

    if $workdir == "" {
        print -e "error: workdir is required"
        exit 1
    }

    let orig_dir = (pwd)
    let prompt_abs = if ($prompt_file | str starts-with "/") { $prompt_file } else { [$orig_dir $prompt_file] | path join }
    let stdout_abs = if ($stdout_log | str starts-with "/") { $stdout_log } else { [$orig_dir $stdout_log] | path join }
    let stderr_abs = if ($stderr_log | str starts-with "/") { $stderr_log } else { [$orig_dir $stderr_log] | path join }

    cd $workdir

    let model = if "OLLAMA_MODEL" in $env { $env.OLLAMA_MODEL } else { "qwen2.5-coder:7b" }
    let host = if "OLLAMA_HOST" in $env { $env.OLLAMA_HOST } else { "http://localhost:11434" }

    # Health check
    let health = (do { ^curl -sf $"($host)/api/tags" } | complete)
    if $health.exit_code != 0 {
        $"ollama not reachable at ($host) — exiting 75 (transient)\n" | save --append $stderr_abs
        exit 75
    }

    # Model check
    let tags = (^curl -sf $"($host)/api/tags")
    if not ($tags | str contains $"\"($model)\"") {
        $"model ($model) not found — pull it with: ollama pull ($model)\n" | save --append $stderr_abs
        exit 75
    }

    let timeout_s = if "OLLAMA_TIMEOUT" in $env { $env.OLLAMA_TIMEOUT | into int } else { 900 }

    let task_text = open --raw $prompt_abs
    let prompt_text = $"(output_contract)\n\n($task_text)"
    let prompt_size = ($prompt_text | str length)
    $"running ($model) on ($prompt_size) byte prompt\n" | save --append $stderr_abs

    # The prompt goes over stdin (-d @-) so large prompts never hit argv limits.
    let json_payload = ({model: $model, prompt: $prompt_text, stream: false} | to json)
    let api_result = ($json_payload | ^curl -sf --max-time $timeout_s -X POST $"($host)/api/generate" -H "Content-Type: application/json" -d @- | complete)

    if $api_result.exit_code == 28 {
        $"ollama request timed out after ($timeout_s)s — exiting 75 (transient)\n" | save --append $stderr_abs
        exit 75
    }
    if $api_result.exit_code != 0 {
        $api_result.stderr | save --append $stderr_abs
        exit 1
    }

    let response = ($api_result.stdout | from json | get response)
    $response | save --force $stdout_abs

    mkdir output
    let files = (extract_files $response)
    if ($files | is-empty) {
        # No structured output: keep the raw reply as the card result.
        $response | save --force output/result.md
    } else {
        $"applying structured file output \(($files | length) files)\n" | save --append $stderr_abs
        let written = (apply_files $files $stderr_abs)
        let summary = ($written | each {|p| $"- ($p)" } | str join "\n")
        $"# Ollama File Output\n\n($summary)\n" | save --force output/result.md
    }
    exit 0
}

# Contract prepended to every prompt: the adapter, not the card, owns how
# model output is turned into files.
def output_contract []: nothing -> string {
    'You are an automated coding agent working in a repository checkout. Reply with ONLY one fenced json block of the form {"files":[{"path":"relative/path","content":"complete file content"}]} listing every file you create or change, with relative paths and full contents. No other text.'
}

# Return the first {"files":[...]} list found in the model text (inside a
# fenced block, or as the whole reply). Empty list when there is none.
def extract_files [text: string]: nothing -> list {
    let fenced = ($text | parse --regex '(?s)```(?:json)?\s*(?<body>.*?)```' | get body)
    let candidates = ($fenced | append ($text | str trim))
    for c in $candidates {
        let parsed = (try { $c | str trim | from json } catch { null })
        if ($parsed | describe | str starts-with "record") and ("files" in ($parsed | columns)) {
            if ($parsed.files | describe | str replace --regex "<.*" "" | $in in ["list" "table"]) {
                return $parsed.files
            }
        }
    }
    []
}

# Write the files into the current directory. Absolute paths and ".." are
# skipped. Returns the paths written.
def apply_files [files: list, stderr_abs: string]: nothing -> list<string> {
    mut written = []
    for f in $files {
        let path = ($f | get -o path | default "" | into string | str trim)
        let content = ($f | get -o content | default "" | into string)
        let unsafe = ($path | is-empty) or ($path | str starts-with "/") or ($path | path split | any {|p| $p == ".." })
        if $unsafe {
            $"skipping unsafe path: ($path)\n" | save --append $stderr_abs
            continue
        }
        let parent = ($path | path dirname)
        if $parent != "" { mkdir $parent }
        $content | save --force $path
        $"wrote ($path) \(($content | str length) bytes)\n" | save --append $stderr_abs
        $written = ($written | append $path)
    }
    $written
}

def run_tests []: nothing -> nothing {
    use std/assert

    # absolute paths stay absolute, relative ones are resolved
    let abs = if ("/tmp/foo" | str starts-with "/") { "/tmp/foo" } else { [(pwd) "foo"] | path join }
    assert ($abs == "/tmp/foo") "absolute path should stay absolute"

    # fenced json reply yields its files
    let reply = "Here you go:\n```json\n{\"files\":[{\"path\":\"src/lib.rs\",\"content\":\"fn a() {}\\n\"}]}\n```\n"
    let files = (extract_files $reply)
    assert (($files | length) == 1) "fenced json should yield one file"
    assert (($files | first | get path) == "src/lib.rs") "path should round-trip"

    # a bare json reply works too; prose does not
    assert ((extract_files '{"files":[{"path":"a.txt","content":"x"}]}' | length) == 1) "bare json"
    assert ((extract_files "no files here" | length) == 0) "prose yields nothing"

    # files are written; unsafe paths are skipped
    let tmp = (mktemp -d)
    let log = ($tmp | path join "stderr.log")
    "" | save $log
    cd $tmp
    let written = (apply_files [
        {path: "dir/ok.txt", content: "hi"}
        {path: "../escape.txt", content: "no"}
        {path: "/abs.txt", content: "no"}
    ] $log)
    assert ($written == ["dir/ok.txt"]) "only the safe path is written"
    assert ((open --raw dir/ok.txt) == "hi") "content written"
    assert (not ($tmp | path dirname | path join "escape.txt" | path exists)) "no escape"
    cd /
    rm -rf $tmp

    print "PASS: ollama.nu"
}
