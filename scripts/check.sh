#!/usr/bin/env bash
# The local check, run before every commit (GitHub Actions runs the same list but can be out of minutes or skipped with [skip ci]).
#
#   scripts/check.sh
#
# Every step runs even when an earlier one fails, so one run shows everything that is broken.
set -uo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export PATH="$HOME/.cargo/bin:$PATH"
FAILED=0
step() { # step <label> <command...>
  local label="$1"; shift
  printf '  %-46s' "$label"
  if out=$("$@" 2>&1); then echo ok; else echo FAIL; FAILED=$((FAILED + 1)); printf '%s\n' "$out" | tail -25 | sed 's/^/      | /'; fi
}
rust() { (cd "$ROOT/rust" && "$@"); }

echo "check on $(date '+%F %T')"
step "format" rust cargo fmt --check
step "lints" rust cargo clippy --all-targets -- -D warnings
step "tests" rust cargo test
# Windows-only code (the real backend) only compiles for Windows: check it when the target and its C compiler (mingw-w64) are installed
if rustup target list --installed 2>/dev/null | grep -q x86_64-pc-windows-gnu && command -v x86_64-w64-mingw32-gcc >/dev/null; then
  step "lints (windows)" rust cargo clippy --target x86_64-pc-windows-gnu --all-targets -- -D warnings
else
  echo "  lints (windows)                               SKIPPED (needs the windows-gnu target and mingw-w64)"
fi
step "the page scripts parse" bash -c 'command -v node >/dev/null || exit 0; cat rust/crates/control/web/case3d.js rust/crates/control/web/app.js | node --check -'
step "installer: format, lints, tests" bash -c "cd '$ROOT/installer' && cargo fmt --check && cargo clippy --all-targets --locked -- -D warnings && cargo test --locked"
# The setup's Windows code (the native window, the shortcut) checks without mingw: it has no C code of its own
if rustup target list --installed 2>/dev/null | grep -q x86_64-pc-windows-gnu; then
  step "installer lints (windows)" bash -c "cd '$ROOT/installer' && NORDATH_NO_RESOURCES=1 cargo clippy --target x86_64-pc-windows-gnu --all-targets --locked -- -D warnings"
fi
step "installer page script parses" bash -c 'command -v node >/dev/null || exit 0; node --check installer/web/app.js'
# Nordath's copy rules: no em dash anywhere, no AI name or attribution in the files
EM=$(printf '\342\200\224')
step "no em dash" bash -c "! git -C '$ROOT' ls-files -z | xargs -0 grep -I -l '$EM'"
# (this script and the hook state the rule, so they are left out of the search)
step "no AI attribution" bash -c "! git -C '$ROOT' ls-files -z -- ':!scripts/check.sh' ':!.githooks' | xargs -0 grep -I -n -i -E 'co-authored-by|generated with'"
step "no secrets" bash -c "! git -C '$ROOT' ls-files -z | xargs -0 grep -I -n -E '(sk|rk)_(live|test)_[A-Za-z0-9]{10,}|ghp_[A-Za-z0-9]{20,}|AKIA[0-9A-Z]{16}|-----BEGIN [A-Z ]*PRIVATE KEY'"
step "shell scripts parse" bash -c "for f in '$ROOT'/scripts/*.sh '$ROOT'/.githooks/*; do bash -n \"\$f\" || exit 1; done"

echo
if [ "$FAILED" -eq 0 ]; then echo "ALL CHECKS PASSED"; exit 0; fi
echo "$FAILED CHECK(S) FAILED"; exit 1
