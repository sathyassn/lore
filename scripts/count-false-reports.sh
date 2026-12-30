#!/usr/bin/env bash
# Repeatable false-report count and true-report preservation check for Lore across:
#   1. lore-docs (docs/ using docs/lore.yaml)
#   2. lore-repo (git-tracked project docs using extends: codeflow)
#   3. invented-clean (fixtures/false-reports/clean)
#   4. invented-true (fixtures/false-reports/true-faults)
#   5. codeflow (when --codeflow DIR is passed or sibling codeflow repo exists)
#
# Usage:
#   ./scripts/count-false-reports.sh [--lore BIN] [--codeflow DIR] [--as-of YYYY-MM-DD]
#                                    [--true-list TSV] [--emit-true-list TSV] [--list-wrong]

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
AS_OF="2026-12-28"
LORE_BIN=""
CODEFLOW_DIR=""
CODEFLOW_SET=0
TRUE_LIST="$REPO_ROOT/docs/reports/2026-12-28-baseline-true-reports.tsv"
EMIT_TRUE_LIST=""
LIST_WRONG=0

while [ "$#" -gt 0 ]; do
  case "$1" in
    --lore)
      if [ "$#" -lt 2 ]; then printf 'missing value for %q\n' "$1" >&2; exit 2; fi
      LORE_BIN="$2"
      shift 2
      ;;
    --codeflow)
      if [ "$#" -lt 2 ]; then printf 'missing value for %q\n' "$1" >&2; exit 2; fi
      CODEFLOW_DIR="$2"
      CODEFLOW_SET=1
      shift 2
      ;;
    --as-of)
      if [ "$#" -lt 2 ]; then printf 'missing value for %q\n' "$1" >&2; exit 2; fi
      AS_OF="$2"
      shift 2
      ;;
    --true-list)
      if [ "$#" -lt 2 ]; then printf 'missing value for %q\n' "$1" >&2; exit 2; fi
      TRUE_LIST="$2"
      shift 2
      ;;
    --emit-true-list)
      if [ "$#" -lt 2 ]; then printf 'missing value for %q\n' "$1" >&2; exit 2; fi
      EMIT_TRUE_LIST="$2"
      shift 2
      ;;
    --list-wrong)
      LIST_WRONG=1
      shift
      ;;
    -h|--help)
      sed -n '2,14p' "$0"
      exit 0
      ;;
    *)
      printf 'unknown argument: %q\n' "$1" >&2
      exit 2
      ;;
  esac
done

if [ -z "$LORE_BIN" ]; then
  if [ -x "$REPO_ROOT/target/debug/lore" ]; then
    LORE_BIN="$REPO_ROOT/target/debug/lore"
  elif [ -x "$REPO_ROOT/target/release/lore" ]; then
    LORE_BIN="$REPO_ROOT/target/release/lore"
  elif command -v lore >/dev/null 2>&1; then
    LORE_BIN="$(command -v lore)"
  else
    echo "lore binary not found; build with cargo build -p lore-cli or pass --lore BIN" >&2
    exit 2
  fi
fi

if [ "$CODEFLOW_SET" -eq 0 ] && [ -z "$CODEFLOW_DIR" ]; then
  for cand in "$REPO_ROOT/../codeflow" "$REPO_ROOT/../../codeflow" "$REPO_ROOT/../../../codeflow"; do
    if [ -d "$cand/.git" ] && [ -d "$cand/docs" ] && [ -d "$cand/project-management" ]; then
      CODEFLOW_DIR="$(cd "$cand" && pwd)"
      break
    fi
  done
fi

WORK_DIR="$(mktemp -d "${TMPDIR:-/tmp}/lore-false-count.XXXXXX")"
trap 'rm -rf "$WORK_DIR"' EXIT

cat >"$WORK_DIR/lore-repo.yaml" <<EOF
extends: codeflow
exclude:
  - "fixtures/**"
  - "sets/**"
  - "crates/**"
  - "integrations/**"
EOF

cat >"$WORK_DIR/codeflow-repo.yaml" <<EOF
extends: codeflow
exclude:
  - "crates/**"
  - "assets/**"
  - "evals/**"
EOF

run_check() {
  local out="$1"
  shift
  local status=0
  "$LORE_BIN" check "$@" --style --as-of "$AS_OF" --format json >"$out" || status=$?
  if [ "$status" -ne 0 ] && [ "$status" -ne 1 ]; then
    printf 'lore check failed (exit %s) for:' "$status" >&2
    printf ' %q' "$@" >&2
    printf '\n' >&2
    exit "$status"
  fi
}

run_check "$WORK_DIR/lore-docs.json" "$REPO_ROOT/docs"
run_check "$WORK_DIR/lore-repo.json" "$REPO_ROOT" --config "$WORK_DIR/lore-repo.yaml"
run_check "$WORK_DIR/invented-clean.json" "$REPO_ROOT/fixtures/false-reports/clean"
run_check "$WORK_DIR/invented-true.json" "$REPO_ROOT/fixtures/false-reports/true-faults"

if [ -n "$CODEFLOW_DIR" ]; then
  run_check "$WORK_DIR/codeflow.json" "$CODEFLOW_DIR" --config "$WORK_DIR/codeflow-repo.yaml"
fi

python3 -I - "$WORK_DIR" "$REPO_ROOT" "$CODEFLOW_DIR" "$TRUE_LIST" "$EMIT_TRUE_LIST" "$LIST_WRONG" <<'PY'
import json
import os
import stat
import subprocess
import sys
import tempfile
from collections import Counter

work_dir, lore_root, cf_dir, true_list_path, emit_path, list_wrong_arg = sys.argv[1:7]
list_wrong = list_wrong_arg == "1"

CHECKS = ["frontmatter", "labels", "links", "orphans", "freshness", "privacy", "files", "style"]

# Hand-verified generated folders under docs-portal/ (from docs-portal/.gitignore).
GENERATED_PORTAL_PREFIXES = (
    "docs-portal/dist/",
    "docs-portal/.astro/",
    "docs-portal/.portal/generated/",
    "docs-portal/.portal/browser-evidence/",
    "docs-portal/.portal/.workflow-lock-candidate-",
    "docs-portal/src/content/docs/",
    "docs-portal/public/markdown/",
    "docs-portal/public/media/",
)

# Hand-verified wrong reports outside generated docs-portal/ folders (exact file, line, code, reason).
HAND_JUDGED_WRONG = {
    # lore-repo: 13 docs/cases/ files mapped via also_in in docs/lore.yaml (set-only check)
    ("lore-repo", "docs/cases/adopt.md", "-", "files/wrong-folder"): "docs/cases/ is mapped via also_in in docs/lore.yaml (set-only check)",
    ("lore-repo", "docs/cases/check.md", "-", "files/wrong-folder"): "docs/cases/ is mapped via also_in in docs/lore.yaml (set-only check)",
    ("lore-repo", "docs/cases/due.md", "-", "files/wrong-folder"): "docs/cases/ is mapped via also_in in docs/lore.yaml (set-only check)",
    ("lore-repo", "docs/cases/every-command.md", "-", "files/wrong-folder"): "docs/cases/ is mapped via also_in in docs/lore.yaml (set-only check)",
    ("lore-repo", "docs/cases/find.md", "-", "files/wrong-folder"): "docs/cases/ is mapped via also_in in docs/lore.yaml (set-only check)",
    ("lore-repo", "docs/cases/index.md", "-", "files/wrong-folder"): "docs/cases/ is mapped via also_in in docs/lore.yaml (set-only check)",
    ("lore-repo", "docs/cases/init.md", "-", "files/wrong-folder"): "docs/cases/ is mapped via also_in in docs/lore.yaml (set-only check)",
    ("lore-repo", "docs/cases/move.md", "-", "files/wrong-folder"): "docs/cases/ is mapped via also_in in docs/lore.yaml (set-only check)",
    ("lore-repo", "docs/cases/new.md", "-", "files/wrong-folder"): "docs/cases/ is mapped via also_in in docs/lore.yaml (set-only check)",
    ("lore-repo", "docs/cases/privacy.md", "-", "files/wrong-folder"): "docs/cases/ is mapped via also_in in docs/lore.yaml (set-only check)",
    ("lore-repo", "docs/cases/put.md", "-", "files/wrong-folder"): "docs/cases/ is mapped via also_in in docs/lore.yaml (set-only check)",
    ("lore-repo", "docs/cases/replace.md", "-", "files/wrong-folder"): "docs/cases/ is mapped via also_in in docs/lore.yaml (set-only check)",
    ("lore-repo", "docs/cases/set.md", "-", "files/wrong-folder"): "docs/cases/ is mapped via also_in in docs/lore.yaml (set-only check)",
    # lore-repo: 7 exact RFC 1918 / RFC 6598 specification CIDR range literals
    ("lore-repo", "README.md", "966", "privacy/cgnat-ip"): "RFC 6598 specification range 100.64.0.0/10",
    ("lore-repo", "README.md", "966", "privacy/rfc1918-ip"): "RFC 1918 specification range (10.0.0.0/8, 172.16.0.0/12, 192.168.0.0/16)",
    ("lore-repo", "docs/capabilities.md", "153", "privacy/cgnat-ip"): "RFC 6598 specification range 100.64.0.0/10",
    ("lore-repo", "project-management/tasks/TSK-003.md", "24", "privacy/cgnat-ip"): "RFC 6598 specification range 100.64.0.0/10",
    ("lore-repo", "project-management/tasks/TSK-003.md", "53", "privacy/cgnat-ip"): "RFC 6598 specification range 100.64.0.0/10",
    # codeflow: 17 quoted link excerpts copied verbatim from another file
    ("codeflow", "docs/verification/tsk-129-duty-map.md", "215", "links/broken-link"): "quoted link excerpt copied verbatim from another file",
    ("codeflow", "docs/verification/tsk-129-duty-map.md", "222", "links/broken-link"): "quoted link excerpt copied verbatim from another file",
    ("codeflow", "docs/verification/tsk-129-duty-map.md", "302", "links/broken-link"): "quoted link excerpt copied verbatim from another file",
    ("codeflow", "docs/verification/tsk-129-duty-map.md", "341", "links/broken-link"): "quoted link excerpt copied verbatim from another file",
    ("codeflow", "docs/verification/tsk-129-duty-map.md", "541", "links/broken-link"): "quoted link excerpt copied verbatim from another file",
    ("codeflow", "docs/verification/tsk-129-duty-map.md", "554", "links/broken-link"): "quoted link excerpt copied verbatim from another file",
    ("codeflow", "docs/verification/tsk-129-duty-map.md", "567", "links/broken-link"): "quoted link excerpt copied verbatim from another file",
    ("codeflow", "docs/verification/tsk-129-duty-map.md", "713", "links/broken-link"): "quoted link excerpt copied verbatim from another file",
    ("codeflow", "docs/verification/tsk-129-duty-map.md", "756", "links/broken-link"): "quoted link excerpt copied verbatim from another file",
    ("codeflow", "docs/verification/tsk-129-duty-map.md", "779", "links/broken-link"): "quoted link excerpt copied verbatim from another file",
    ("codeflow", "docs/verification/tsk-129-duty-map.md", "797", "links/broken-link"): "quoted link excerpt copied verbatim from another file",
    ("codeflow", "docs/verification/tsk-129-duty-map.md", "807", "links/broken-link"): "quoted link excerpt copied verbatim from another file",
    ("codeflow", "docs/verification/tsk-129-duty-map.md", "824", "links/broken-link"): "quoted link excerpt copied verbatim from another file",
    ("codeflow", "docs/verification/tsk-129-duty-map.md", "831", "links/broken-link"): "quoted link excerpt copied verbatim from another file",
    ("codeflow", "docs/verification/tsk-131-duty-map.md", "53", "links/broken-link"): "quoted link excerpt copied verbatim from another file",
    ("codeflow", "docs/verification/tsk-131-duty-map.md", "56", "links/broken-link"): "quoted link excerpt copied verbatim from another file",
    ("codeflow", "docs/verification/tsk-150-byte-cut-audit.md", "273", "links/broken-link"): "quoted link excerpt copied verbatim from another file",
}

def escape_name(text):
    out = []
    for ch in text:
        code = ord(ch)
        if code < 0x20 or code == 0x7F or ch in ("\u2028", "\u2029"):
            out.append(ch.encode("unicode_escape").decode("ascii"))
        else:
            out.append(ch)
    return "".join(out)

def read_plain_file(path):
    st = os.lstat(path)
    if not stat.S_ISREG(st.st_mode):
        raise ValueError(f"refusing non-regular file: {escape_name(path)}")
    flags = os.O_RDONLY | getattr(os, "O_NOFOLLOW", 0)
    fd = os.open(path, flags)
    try:
        fst = os.fstat(fd)
        if not stat.S_ISREG(fst.st_mode):
            raise ValueError(f"refusing non-regular file: {escape_name(path)}")
        with os.fdopen(fd, "r", encoding="utf-8") as f:
            return f.read()
    except Exception:
        try:
            os.close(fd)
        except OSError:
            pass
        raise

def git_head(path):
    if not path:
        return "-"
    try:
        return subprocess.check_output(["git", "-C", path, "rev-parse", "--short=12", "HEAD"], text=True).strip()
    except Exception:
        return "-"

def judge_wrong(suite, path, line_str, code):
    if suite == "invented-clean":
        return True, f"clean invented corpus should not report {code}"
    if suite == "lore-docs":
        return True, f"lore/docs should be clean ({code})"
    if suite == "invented-true":
        return False, ""
    if suite == "codeflow" and path.startswith(GENERATED_PORTAL_PREFIXES):
        return True, "generated documentation portal output listed in docs-portal/.gitignore"
    reason = HAND_JUDGED_WRONG.get((suite, path, line_str, code))
    if reason:
        return True, reason
    return False, ""

suites = [
    ("lore-docs", f"{work_dir}/lore-docs.json"),
    ("lore-repo", f"{work_dir}/lore-repo.json"),
    ("invented-clean", f"{work_dir}/invented-clean.json"),
    ("invented-true", f"{work_dir}/invented-true.json"),
]
if cf_dir:
    suites.append(("codeflow", f"{work_dir}/codeflow.json"))

print(f"Lore commit: {escape_name(git_head(lore_root))}")
if cf_dir:
    print(f"CodeFlow commit: {escape_name(git_head(cf_dir))}")
print()

grand_total = Counter()
grand_wrong = Counter()
all_wrong = []
current_all_count = Counter()
current_all_matches = Counter()
current_true_count = Counter()
current_true_matches = Counter()

print("| Suite | Documents | Reports | True | Wrong |")
print("|---|---|---|---|---|")
for name, jpath in suites:
    data = json.loads(read_plain_file(jpath))
    total = len(data["findings"])
    wrong = 0
    for item in data["findings"]:
        chk = item["check"]
        code = f"{chk}/{item['code']}"
        path = item["path"]
        line_str = str(item["line"]) if item.get("line") is not None else "-"
        matches = int(item.get("matches") or 1)
        key = (name, path, line_str, code)
        current_all_count[key] += 1
        current_all_matches[key] += matches
        grand_total[chk] += 1
        is_wrong, reason = judge_wrong(name, path, line_str, code)
        if is_wrong:
            wrong += 1
            grand_wrong[chk] += 1
            all_wrong.append((name, path, line_str, code, reason))
        else:
            current_true_count[key] += 1
            current_true_matches[key] += matches
    docs = data["summary"]["documents"]
    print(f"| {name} | {docs} | {total} | {total - wrong} | {wrong} |")

print()
print("| Check | Reports | True | Wrong |")
print("|---|---|---|---|")
for chk in CHECKS:
    t = grand_total[chk]
    w = grand_wrong[chk]
    print(f"| {chk} | {t} | {t - w} | {w} |")
tot = sum(grand_total.values())
wrg = sum(grand_wrong.values())
print(f"| **Together** | **{tot}** | **{tot - wrg}** | **{wrg}** |")

if emit_path:
    lines = ["suite\tpath\tline\tcode\tcount\tmatches"]
    for key in sorted(current_true_count.keys()):
        s, p, l, c = key
        n = current_true_count[key]
        m = current_true_matches[key]
        lines.append(
            f"{escape_name(s)}\t{escape_name(p)}\t{escape_name(l)}\t{escape_name(c)}\t{n}\t{m}"
        )
    if os.path.lexists(emit_path):
        sys.stderr.write(
            f"error: refusing to overwrite existing file: {escape_name(emit_path)}\n"
        )
        sys.exit(2)
    parent = os.path.dirname(os.path.abspath(emit_path))
    tmp_path = None
    try:
        with tempfile.NamedTemporaryFile(
            mode="w",
            encoding="utf-8",
            dir=parent,
            prefix=".baseline-true-",
            delete=False,
        ) as f:
            tmp_path = f.name
            f.write("\n".join(lines) + "\n")
            f.flush()
            os.fsync(f.fileno())
        os.chmod(tmp_path, 0o644)
        try:
            os.link(tmp_path, emit_path)
        except FileExistsError:
            sys.stderr.write(
                f"error: refusing to overwrite existing file: {escape_name(emit_path)}\n"
            )
            sys.exit(2)
    except OSError as exc:
        sys.stderr.write(
            f"error: could not create {escape_name(emit_path)}: {escape_name(str(exc))}\n"
        )
        sys.exit(2)
    finally:
        if tmp_path and os.path.lexists(tmp_path):
            try:
                os.unlink(tmp_path)
            except OSError:
                pass
    print(
        f"\nWrote {sum(current_true_count.values())} baseline true reports "
        f"({sum(current_true_matches.values())} matches) to {escape_name(emit_path)}"
    )

missing_true = []
if not emit_path:
    if not true_list_path or not os.path.exists(true_list_path):
        sys.stderr.write(
            f"error: baseline true-report list not found: {escape_name(true_list_path)}\n"
        )
        sys.exit(2)
    raw = read_plain_file(true_list_path)
    raw_lines = raw.splitlines()
    if not raw_lines or raw_lines[0] != "suite\tpath\tline\tcode\tcount\tmatches":
        sys.stderr.write(
            f"error: invalid or empty baseline true-report list: {escape_name(true_list_path)}\n"
        )
        sys.exit(2)
    expected_count = Counter()
    expected_matches = Counter()
    active_suites = {name for name, _ in suites}
    total_rows = 0
    for ln in raw_lines[1:]:
        if not ln.strip():
            continue
        parts = ln.split("\t")
        if len(parts) != 6:
            sys.stderr.write(
                f"error: invalid baseline true-report row in {escape_name(true_list_path)}\n"
            )
            sys.exit(2)
        s, p, l, c, n_str, m_str = parts
        try:
            n_val = int(n_str)
            m_val = int(m_str)
        except ValueError:
            sys.stderr.write(
                f"error: invalid baseline true-report counts in {escape_name(true_list_path)}\n"
            )
            sys.exit(2)
        if n_val <= 0 or m_val <= 0:
            sys.stderr.write(
                f"error: non-positive baseline true-report counts in {escape_name(true_list_path)}\n"
            )
            sys.exit(2)
        total_rows += 1
        if s in active_suites:
            expected_count[(s, p, l, c)] = n_val
            expected_matches[(s, p, l, c)] = m_val
    if total_rows == 0 or not expected_count:
        sys.stderr.write(
            f"error: baseline true-report list has no rows for active suites: {escape_name(true_list_path)}\n"
        )
        sys.exit(2)
    for key in sorted(expected_count.keys()):
        exp_n = expected_count[key]
        exp_m = expected_matches[key]
        got_n = current_all_count.get(key, 0)
        got_m = current_all_matches.get(key, 0)
        if got_n < exp_n or got_m < exp_m:
            missing_true.append((key, exp_n, got_n, exp_m, got_m))
    exp_total = sum(expected_count.values())
    exp_match_total = sum(expected_matches.values())
    lost_total = sum(max(0, en - gn) for _, en, gn, _, _ in missing_true)
    lost_matches = sum(max(0, em - gm) for _, _, _, em, gm in missing_true)
    print(
        f"\nBaseline true-report check ({escape_name(true_list_path)}): "
        f"{exp_total - lost_total}/{exp_total} reports preserved ({lost_total} missing), "
        f"{exp_match_total - lost_matches}/{exp_match_total} matches preserved ({lost_matches} missing)"
    )
    for (s, p, l, c), exp_n, got_n, exp_m, got_m in missing_true:
        loc = f"{escape_name(p)}:{escape_name(l)}" if l != "-" else escape_name(p)
        print(
            f"- MISSING TRUE [{escape_name(s)}] {loc} ({escape_name(c)}): "
            f"reports baseline={exp_n} now={got_n}, matches baseline={exp_m} now={got_m}"
        )

if list_wrong and all_wrong:
    print()
    print(f"Wrong reports ({len(all_wrong)}):")
    for suite, path, line_str, code, reason in all_wrong:
        loc = f"{escape_name(path)}:{escape_name(line_str)}" if line_str != "-" else escape_name(path)
        print(f"- [{escape_name(suite)}] {loc} ({escape_name(code)}): {escape_name(reason)}")

if missing_true:
    sys.exit(1)
PY
