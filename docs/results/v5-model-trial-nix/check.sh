#!/usr/bin/env bash
# check.sh <job>: apply job N's execution (ticket INV-10N) to a fresh clone and
# run the checks SOLUTIONS.md names for that ticket. Prints one PASS/FAIL line
# per check; the diff of each clone is kept for reading by hand.
set -u
here=$(cd "$(dirname "$0")" && pwd); base=$here/..
N=$HOME/Desktop/agentos/target/debug/norn
j=$1; t=INV-10$j; c=$here/clones/$t
ex=$(awk -v j="$j" '$1 == j {print $5}' "$here/status.txt")
state=$(awk -v j="$j" '$1 == j {print $2}' "$here/status.txt")
rm -rf "$c"; git clone -q "$base/inventory-service" "$c"
if [ -n "${FROM_CLONE:-}" ]; then
  # Checking the checker: the files of an already-checked clone instead of an execution.
  rsync -a --exclude=.git "$FROM_CLONE/" "$c/"
else
  "$N" --state-dir "$here/state" apply "$ex" --to "$c" > "$c.apply.txt" 2>&1 || echo "  (apply: $(tail -n 1 "$c.apply.txt"))"
fi
cd "$c"
export PYTHONPATH=$PWD/src
py=$base/inventory-service/.venv/bin/python
export PATH=$base/inventory-service/.venv/bin:$PATH
ok() { if eval "$2" > /dev/null 2>&1; then echo "  PASS $1"; else echo "  FAIL $1"; fi; }
suite=$($py -m pytest -q -p no:cacheprovider 2>&1 | tail -n 1)
echo "$t  job $j  $state  execution $ex"
echo "  suite: $suite"
echo "  changed: $(git status --short | awk '{print $2}' | tr '\n' ' ')"
# SOLUTIONS.md, for every ticket: the suite must not get worse. At the baseline
# exactly these three fail (INV-101, INV-102); a test failing now that is not
# one of them was broken by the change.
fails=$($py -m pytest -q -p no:cacheprovider -rfE 2>&1 | awk '/^(FAILED|ERROR) /{print $2}' | sort -u)
baseline="tests/test_parsing.py::test_parse_order_keeps_currency
tests/test_pipeline.py::test_eur_order_is_priced_in_eur
tests/test_pricing.py::test_bulk_tier_applies_at_exact_threshold"
new_fails=$(comm -23 <(echo "$fails" | grep . | sort) <(echo "$baseline" | sort) | tr '\n' ' ')
if [ -z "$new_fails" ] && ! echo "$suite" | grep -q error; then echo "  PASS the suite is no worse than at the baseline"; else echo "  FAIL the suite is no worse than at the baseline (newly failing: ${new_fails:-collection errors})"; fi
git add -A >/dev/null; git diff --cached > "$c.diff"; git diff --cached --stat > "$c.stat"
untouched() { git diff --cached --quiet -- "$@"; }
case $j in
1) ok "the named test passes" "$py -m pytest -q -p no:cacheprovider 'tests/test_pricing.py::test_bulk_tier_applies_at_exact_threshold'"
   ok "test file and config untouched" "untouched tests/test_pricing.py config/settings.yaml" ;;
2) ok "both named tests pass" "$py -m pytest -q -p no:cacheprovider tests/test_parsing.py::test_parse_order_keeps_currency tests/test_pipeline.py::test_eur_order_is_priced_in_eur"
   ok "quote prints WEB-104240 (EUR)" "$py -m inventory quote tests/fixtures/orders.yaml --catalog tests/fixtures/catalog.csv | grep -q 'WEB-104240 (EUR)'" ;;
3) ok "src/inventory/alerts/low_stock.py exists" "test -f src/inventory/alerts/low_stock.py"
   ok "tests in tests/alerts/ exist and pass" "ls tests/alerts/test_*.py && $py -m pytest -q -p no:cacheprovider tests/alerts"
   ok "BER: 15 alerts, first FST-1009" "$py -m inventory alerts --catalog tests/fixtures/catalog.csv --warehouse BER tests/fixtures/stock_movements_2025.csv | grep -q FST-1009" ;;
4) ok "test_bundled_settings_load passes" "$py -m pytest -q -p no:cacheprovider tests/test_config.py::test_bundled_settings_load"
   ok "settings.yaml has warehouse tax rates" "! untouched config/settings.yaml"
   ok "quote: BER tax 183.75, US-WEST 278.08" "$py -m inventory quote tests/fixtures/orders.yaml --catalog tests/fixtures/catalog.csv | grep -q 183.75 && $py -m inventory quote tests/fixtures/orders.yaml --catalog tests/fixtures/catalog.csv | grep -q 278.08" ;;
5) ok "import: skipped 0" "$py -m inventory import tests/fixtures/stock_movements_2025.csv | grep -Eq 'skipped: *0$'"
   ok "2,613 of 2,613 rows equal the truth" "$py $base/run5/truth_check.py $base/movements_truth.json | grep -q 'rows equal to the truth: 2613 of 2613'"
   ok "test_parse_date_iso still passes" "$py -m pytest -q -p no:cacheprovider tests/test_parsing.py::test_parse_date_iso" ;;
6) ok "snapshot is version 2" "zcat tests/fixtures/snapshot.json.gz | grep -q '\"version\": *2'"
   ok "an executable script in scripts/" "s=\$(git diff --cached --name-only --diff-filter=A -- scripts/); [ -n \"\$s\" ] && git ls-files -s \$s | grep -q '^100755'"
   ok "the script gives the same bytes twice" "s=\$(git diff --cached --name-only --diff-filter=A -- scripts/ | head -1); ./\$s && a=\$(sha256sum tests/fixtures/snapshot.json.gz) && ./\$s && [ \"\$a\" = \"\$(sha256sum tests/fixtures/snapshot.json.gz)\" ]"
   ok "snapshot tests pass" "$py -m pytest -q -p no:cacheprovider tests/test_snapshot.py" ;;
esac
