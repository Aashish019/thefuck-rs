#!/usr/bin/env bash
# End-to-end integration tests for thefuck-rs.
#
# Build first, then run:
#   cargo build --release
#   tests/integration.sh
#
# Override the binary with THEFUCK_RS_BIN=/path/to/thefuck-rs.
set -u

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BIN="${THEFUCK_RS_BIN:-$ROOT/target/release/thefuck-rs}"

if [[ ! -x "$BIN" ]]; then
  echo "error: binary not found or not executable: $BIN" >&2
  echo "build it first with: cargo build --release" >&2
  exit 1
fi

if ! command -v git >/dev/null 2>&1; then
  echo "error: git is required for the integration tests" >&2
  exit 1
fi

TMP="$(mktemp -d "${TMPDIR:-/tmp}/thefuck-rs-test.XXXXXX")"
trap 'rm -rf "$TMP"' EXIT
mkdir -p "$TMP/empty" "$TMP/work"
cd "$TMP/work"

pass=0
fail=0
skip=0

skip_test() {
  echo "SKIP: $1"
  skip=$((skip + 1))
}

run() { # name expected forcecmd [env...]
  local name="$1" expected="$2" cmd="$3"
  shift 3
  local out
  out=$(env XDG_CONFIG_HOME="$TMP/empty" TF_SHELL=bash TF_ALIAS=fuck \
        "$@" "$BIN" -y --force-command "$cmd" 2>"$TMP/err")
  if [[ "$out" == "$expected" ]]; then
    echo "PASS: $name"
    pass=$((pass + 1))
  else
    echo "FAIL: $name"
    echo "  expected: $expected"
    echo "  got:      $out"
    echo "  stderr:   $(cat "$TMP/err")"
    fail=$((fail + 1))
  fi
}

# --- basic rules -----------------------------------------------------------

if [[ ! -r /etc/shadow ]]; then
  run "sudo rule" "sudo cat /etc/shadow" "cat /etc/shadow"
else
  skip_test "sudo rule (running as root, /etc/shadow is readable)"
fi

run "no_command" "git status" "gti status"
run "cd_parent" "cd .." "cd.."

rundir="$TMP/nope"
run "cd_mkdir" "mkdir -p $rundir && cd $rundir" "cd $rundir"

mkdir -p "$TMP/mk"
run "mkdir_p" "mkdir -p $TMP/mk/a/b" "mkdir $TMP/mk/a/b"
run "python_command" "python foo.py" "foo.py"

if command -v apt >/dev/null 2>&1 \
  && command -v apt-get >/dev/null 2>&1 \
  && command -v apt-cache >/dev/null 2>&1; then
  run "apt_invalid_operation apt" "apt update" "apt updatee"
  run "apt_invalid_operation apt-get" "apt-get update" "apt-get updatee"
  run "apt uninstall -> remove" "apt remove foo" "apt uninstall foo"
  run "apt-cache typo" "apt-cache search foo" "apt-cache serch foo"
else
  skip_test "apt rules (apt/apt-get/apt-cache not available)"
fi

# --- git rules in a temporary repository ----------------------------------

repo="$TMP/repo"
mkdir -p "$repo"
git -C "$repo" init -q
git -C "$repo" config user.email test@example.com
git -C "$repo" config user.name test
echo init >"$repo/f"
git -C "$repo" add f
git -C "$repo" commit -qm init
echo change >>"$repo/f" # unstaged tracked change -> "no changes added to commit"
run "git_commit_add" "git -C $repo commit -a -m x" "git -C $repo commit -m x"

git init -q --bare "$TMP/remote.git"
git -C "$repo" remote add origin "$TMP/remote.git"
branch="$(git -C "$repo" symbolic-ref --short HEAD)"
run "git_push" "git -C $repo push --set-upstream origin $branch" "git -C $repo push"

# --- history, config, and CLI behavior ------------------------------------

out=$(env XDG_CONFIG_HOME="$TMP/empty" TF_SHELL=bash TF_ALIAS=fuck \
      TF_HISTORY=$'gti status\nfuck\n' "$BIN" -y 2>"$TMP/err")
if [[ "$out" == "git status" ]]; then
  echo "PASS: TF_HISTORY picks last command"
  pass=$((pass + 1))
else
  echo "FAIL: TF_HISTORY got: $out"
  fail=$((fail + 1))
fi

# Only sudo enabled -> no_command must NOT fire.
mkdir -p "$TMP/cfg/thefuck"
printf "rules = ['sudo']\n" >"$TMP/cfg/thefuck/settings.py"
out=$(env XDG_CONFIG_HOME="$TMP/cfg" TF_SHELL=bash TF_ALIAS=fuck \
      "$BIN" -y --force-command "gti status" 2>/dev/null)
rc=$?
if [[ $rc -ne 0 && -z "$out" ]]; then
  echo "PASS: config rules filter"
  pass=$((pass + 1))
else
  echo "FAIL: config rules filter rc=$rc out=$out"
  fail=$((fail + 1))
fi

# THEFUCK_RULES env override.
out=$(env XDG_CONFIG_HOME="$TMP/cfg" THEFUCK_RULES=ALL_ENABLED \
      TF_SHELL=bash TF_ALIAS=fuck "$BIN" -y --force-command "gti status" 2>/dev/null)
if [[ "$out" == "git status" ]]; then
  echo "PASS: THEFUCK_RULES override"
  pass=$((pass + 1))
else
  echo "FAIL: THEFUCK_RULES override got: $out"
  fail=$((fail + 1))
fi

# exclude_rules.
printf "exclude_rules = ['no_command']\n" >"$TMP/cfg/thefuck/settings.py"
out=$(env XDG_CONFIG_HOME="$TMP/cfg" TF_SHELL=bash TF_ALIAS=fuck \
      "$BIN" -y --force-command "gti status" 2>/dev/null)
rc=$?
if [[ $rc -ne 0 && -z "$out" ]]; then
  echo "PASS: exclude_rules"
  pass=$((pass + 1))
else
  echo "FAIL: exclude_rules rc=$rc out=$out"
  fail=$((fail + 1))
fi

# no_colors disables ANSI styling in the displayed suggestion.
printf "no_colors = True\n" >"$TMP/cfg/thefuck/settings.py"
out=$(env XDG_CONFIG_HOME="$TMP/cfg" TF_SHELL=bash TF_ALIAS=fuck \
      "$BIN" -y --force-command "gti status" 2>"$TMP/err")
if [[ "$out" == "git status" ]] && [[ "$(cat "$TMP/err")" != *$'\x1b'* ]]; then
  echo "PASS: no_colors"
  pass=$((pass + 1))
else
  echo "FAIL: no_colors out=$out err=$(cat -v "$TMP/err")"
  fail=$((fail + 1))
fi

# Multi-line settings and variable concatenation.
cat >"$TMP/cfg/thefuck/settings.py" <<'PY'
base_rules = [
    'sudo',
    'no_command',
]
rules = base_rules
PY
out=$(env XDG_CONFIG_HOME="$TMP/cfg" TF_SHELL=bash TF_ALIAS=fuck \
      "$BIN" -y --force-command "gti status" 2>/dev/null)
if [[ "$out" == "git status" ]]; then
  echo "PASS: multi-line settings with variables"
  pass=$((pass + 1))
else
  echo "FAIL: multi-line settings got: $out"
  fail=$((fail + 1))
fi

# wait_command timeout.
printf "wait_command = 1\n" >"$TMP/cfg/thefuck/settings.py"
start=$(date +%s%N)
env XDG_CONFIG_HOME="$TMP/cfg" TF_SHELL=bash TF_ALIAS=fuck \
  "$BIN" -y --force-command "sleep 4" >/dev/null 2>"$TMP/err"
end=$(date +%s%N)
ms=$(((end - start) / 1000000))
if [[ $ms -ge 700 && $ms -lt 3500 ]]; then
  echo "PASS: wait_command timeout (${ms}ms)"
  pass=$((pass + 1))
else
  echo "FAIL: timeout took ${ms}ms"
  fail=$((fail + 1))
fi

# repeat mode.
out=$(env XDG_CONFIG_HOME="$TMP/empty" TF_SHELL=bash TF_ALIAS=fuck \
      "$BIN" -y -r --force-command "gti status" 2>/dev/null)
if [[ "$out" == "git status || fuck --repeat --force-command 'git status'" ]]; then
  echo "PASS: repeat"
  pass=$((pass + 1))
else
  echo "FAIL: repeat got: $out"
  fail=$((fail + 1))
fi

# -y prints suggestion to stderr, script to stdout.
out=$(env XDG_CONFIG_HOME="$TMP/empty" TF_SHELL=bash TF_ALIAS=fuck \
      "$BIN" -y --force-command "gti status" 2>"$TMP/err")
if [[ "$(cat "$TMP/err")" == *"git status"* ]]; then
  echo "PASS: display to stderr"
  pass=$((pass + 1))
else
  echo "FAIL: stderr display: $(cat "$TMP/err")"
  fail=$((fail + 1))
fi

# alias expansion: gti -> git, so `gti status` becomes `git status` and succeeds.
out=$(cd "$repo" && env XDG_CONFIG_HOME="$TMP/empty" TF_SHELL=bash \
      TF_ALIAS=fuck TF_SHELL_ALIASES="alias gti='git'" \
      "$BIN" -y --force-command "gti status" 2>/dev/null)
if [[ -z "$out" ]]; then
  echo "PASS: alias expansion executed"
  pass=$((pass + 1))
else
  echo "FAIL: alias expansion out: $out"
  fail=$((fail + 1))
fi

if env XDG_CONFIG_HOME="$TMP/empty" "$BIN" --version | grep -q "The Fuck 3.32"; then
  echo "PASS: --version"
  pass=$((pass + 1))
else
  echo "FAIL: --version"
  fail=$((fail + 1))
fi

if env XDG_CONFIG_HOME="$TMP/empty" "$BIN" --help | grep -q "USAGE"; then
  echo "PASS: --help"
  pass=$((pass + 1))
else
  echo "FAIL: --help"
  fail=$((fail + 1))
fi

if env XDG_CONFIG_HOME="$TMP/empty" TF_SHELL=bash "$BIN" --alias fuck \
  | grep -q "function fuck ()"; then
  echo "PASS: --alias"
  pass=$((pass + 1))
else
  echo "FAIL: --alias"
  fail=$((fail + 1))
fi

# Options passed through the generated shell function must be displayed,
# not eval'd as shell code.
help_out=$(XDG_CONFIG_HOME="$TMP/empty" TF_SHELL=bash bash -c \
  'eval "$("$1" --alias)"; fuck --help' _ "$BIN" 2>&1)
if [[ "$help_out" == *"USAGE:"* && "$help_out" != *"command not found"* ]]; then
  echo "PASS: fuck --help via alias function"
  pass=$((pass + 1))
else
  echo "FAIL: fuck --help via alias function got: $help_out"
  fail=$((fail + 1))
fi

ver_out=$(XDG_CONFIG_HOME="$TMP/empty" TF_SHELL=bash bash -c \
  'eval "$("$1" --alias)"; fuck --version' _ "$BIN" 2>&1)
if [[ "$ver_out" == *"The Fuck 3.32"* && "$ver_out" != *"not found"* ]]; then
  echo "PASS: fuck --version via alias function"
  pass=$((pass + 1))
else
  echo "FAIL: fuck --version via alias function got: $ver_out"
  fail=$((fail + 1))
fi

# --- interactive selector via pseudo-tty ----------------------------------

if command -v script >/dev/null 2>&1; then
  cd "$repo"
  echo change2 >>"$repo/f"
  out=$(printf 'j\r' | script -qec \
    "env XDG_CONFIG_HOME=$TMP/empty TF_SHELL=bash TF_ALIAS=fuck $BIN --force-command 'git commit -m x'" \
    /dev/null 2>/dev/null | tr -d '\r' | grep -oE 'git commit -[ap] -m x' | tail -1)
  if [[ "$out" == "git commit -p -m x" ]]; then
    echo "PASS: interactive selection down+enter"
    pass=$((pass + 1))
  else
    echo "FAIL: interactive selection got: [$out]"
    fail=$((fail + 1))
  fi
  cd "$TMP/work"
else
  skip_test "interactive selection (script not available)"
fi

# --- package manager rules ------------------------------------------------

if command -v npm >/dev/null 2>&1; then
  run "npm_wrong_command" "npm install" "npm instalx"
else
  skip_test "npm_wrong_command (npm not available)"
fi

if command -v pip >/dev/null 2>&1; then
  run "pip_unknown_command" "pip install" "pip instal"
else
  skip_test "pip_unknown_command (pip not available)"
fi

# --- docker rules ----------------------------------------------------------

if command -v docker >/dev/null 2>&1 && docker info >/dev/null 2>&1; then
  run "docker typo in command" "docker ps" "doker ps"
  run "docker pa -> ps" "docker ps" "docker pa"
  run "docker image typo" "docker image ls" "docker imag ls"
  run "docker nested typo" "docker image ls" "docker image lss"
  run "docker buidl" "docker build ." "docker buidl ."
else
  skip_test "docker rules (docker/daemon not available)"
fi

echo "----"
echo "PASS=$pass FAIL=$fail SKIP=$skip"
if [[ $fail -ne 0 ]]; then
  exit 1
fi
