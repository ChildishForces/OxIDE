#!/bin/sh
# Write THIRD-PARTY-NOTICES.txt: the licenses of everything OxIDE ships that
# isn't its own (D-1102, D-1103).
#
#   tools/third-party-notices.sh
#
# It covers:
# - the crates the `oxide` binary links, on every platform: `cargo tree -p
#   oxide-app` over normal dependencies, so features resolve as `cargo build
#   -p oxide-app` (tools/make-app.sh) resolves them;
# - the crates in the HTTP Client's script engine (oxide-lang-http/scripts, a
#   WASM component built into the binary), from its own manifest;
# - the files OxIDE bundles from other projects (grammars, highlight queries,
#   icons, keymaps, schemas, fonts): every LICENSE*, NOTICE* and COPYING*
#   file under crates/, with the folder it covers.
#
# A crate's license, notice and copying files are read from cargo's registry
# (or its git checkouts), so the crates must have been fetched (any build
# does it). Identical texts are written once, with what they apply to. A crate
# without a license file of its own gets its license's standard text from
# another crate's (one named for it, as LICENSE-MIT, or the only file of a
# crate under that license alone).
#
# The file starts with the SHA-256 of its inputs (both lock files and the
# bundled license files); oxide-app's tests/third_party_notices.rs computes
# it the same way and fails when they've changed and this wasn't run again.
set -eu
# The real path (no symlinks), as cargo reports the workspace's own crates.
ROOT="$(cd "$(dirname "$0")/.." && pwd -P)"
cd "$ROOT"
OUT="$ROOT/THIRD-PARTY-NOTICES.txt"
CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}"
export LC_ALL=C
TMP=$(mktemp -d)
trap 'rm -rf "$TMP"' EXIT
TAB=$(printf '\t')

# A license-like file name: LICENSE, LICENCE, NOTICE, COPYING, COPYRIGHT or
# UNLICENSE, any case, anything after (the test's `is_license`).
is_license() {
    case "$1" in
        [Ll][Ii][Cc][Ee][Nn][Ss][Ee]* | [Ll][Ii][Cc][Ee][Nn][Cc][Ee]* | \
            [Nn][Oo][Tt][Ii][Cc][Ee]* | [Cc][Oo][Pp][Yy][Ii][Nn][Gg]* | \
            [Cc][Oo][Pp][Yy][Rr][Ii][Gg][Hh][Tt]* | [Uu][Nn][Ll][Ii][Cc][Ee][Nn][Ss][Ee]*) return 0 ;;
        *) return 1 ;;
    esac
}

# The license files bundled under crates/, sorted bytewise, relative paths.
find crates \( -name target -o -name node_modules -o -name .git \) -prune -o -type f \
    \( -iname 'license*' -o -iname 'licence*' -o -iname 'notice*' -o -iname 'copying*' \
    -o -iname 'copyright*' -o -iname 'unlicense*' \) -print | sort > "$TMP/bundled"

# Where a crate's sources are: $1 name, $2 version, $3 source ("" for the
# registry, else cargo tree's "(url#rev)").
crate_dir() {
    case "$3" in
        "")
            for d in "$CARGO_HOME"/registry/src/*/"$1-$2"; do
                if [ -d "$d" ]; then printf '%s\n' "$d"; return; fi
            done ;;
        *'#'*)
            rev=${3##*#}
            rev=$(printf '%.7s' "$rev")
            for m in "$CARGO_HOME"/git/checkouts/*/"$rev"/Cargo.toml \
                "$CARGO_HOME"/git/checkouts/*/"$rev"/*/Cargo.toml \
                "$CARGO_HOME"/git/checkouts/*/"$rev"/*/*/Cargo.toml; do
                if [ -f "$m" ] && grep -q "^name = \"$1\"" "$m"; then
                    printf '%s\n' "${m%/Cargo.toml}"; return
                fi
            done ;;
    esac
    echo "no sources for $1 $2 $3: fetch them (cargo fetch)" >&2
    exit 1
}

# Each shipped crate, as section, name, version, license, repository and
# folder, separated by "|" (not tabs: `read` would merge the tabs around an
# empty field, a crate without a repository, and shift the folder into it).
crates() {
    section=$1
    shift
    cargo tree "$@" -e normal --target all --prefix none --locked \
        --format '{p}|{l}|{r}' |
        sed -e 's/ (\*)$//' -e 's/ (proc-macro)|/|/' | sort -u |
        while IFS='|' read -r p license repo; do
            name=${p%% *}
            rest=${p#* v}
            version=${rest%% *}
            src=""
            case "$rest" in *' ('*) src=${rest#* } ;; esac
            case "$src" in "($ROOT/"*) continue ;; esac # the workspace's own
            dir=$(crate_dir "$name" "$version" "$src")
            printf '%s|%s|%s|%s|%s|%s\n' "$section" "$name" "$version" "$license" "$repo" "$dir"
        done
}
{
    crates "Rust crates in the oxide binary" -p oxide-app
    crates "Rust crates in the HTTP Client's script engine" \
        --manifest-path crates/oxide-lang-http/scripts/Cargo.toml
} > "$TMP/crates"

# What to cover, in order: "line<TAB>who<TAB>path" (line: the listing line
# whose references these are), and the listing: "line<TAB>text", where a
# text starting with "=" is a section heading. Crates without a license
# file name their license's id as "std:<id>", resolved below.
: > "$TMP/entries"
: > "$TMP/listing"
line=0
section=""
while IFS='|' read -r sec name version license repo dir; do
    if [ "$sec" != "$section" ]; then
        section=$sec
        line=$((line + 1))
        printf '%s\t=%s\n' "$line" "$sec" >> "$TMP/listing"
    fi
    line=$((line + 1))
    printf '%s\t%s %s  %s  %s\n' "$line" "$name" "$version" "$license" "$repo" >> "$TMP/listing"
    found=0
    for f in "$dir"/*; do
        if [ -f "$f" ] && is_license "${f##*/}"; then
            printf '%s\t%s %s (%s)\t%s\n' "$line" "$name" "$version" "${f##*/}" "$f" >> "$TMP/entries"
            found=$((found + 1))
            last=$f
        fi
    done
    # The standard texts: the only file of a crate under one license alone.
    case "$license" in
        *' '* | *'/'* | "") ;;
        *) if [ "$found" = 1 ]; then printf '%s\t%s\n' "$license" "$last" >> "$TMP/std"; fi ;;
    esac
    if [ "$found" = 0 ]; then
        printf '%s\t%s %s (no license)\tstd:\n' "$line" "$name" "$version" >> "$TMP/entries"
        for id in $(printf '%s' "$license" | tr '/()' '   '); do
            case "$id" in OR | AND | WITH) ;; *)
                printf '%s\t%s %s (%s, standard text)\tstd:%s\n' "$line" "$name" "$version" "$id" "$id" >> "$TMP/entries" ;;
            esac
        done
    fi
done < "$TMP/crates"
line=$((line + 1))
printf '%s\t=%s\n' "$line" "Files bundled from other projects (in OxIDE's source tree)" >> "$TMP/listing"
folder=""
while IFS= read -r f; do
    if [ "${f%/*}" != "$folder" ]; then
        folder=${f%/*}
        line=$((line + 1))
        printf '%s\t%s/\n' "$line" "$folder" >> "$TMP/listing"
    fi
    printf '%s\t%s\t%s\n' "$line" "$f" "$f" >> "$TMP/entries"
done < "$TMP/bundled"
# Files named for their license (LICENSE-MIT, LICENSE-APACHE) are standard
# texts too, after the crates' own.
grep -i -E "/(licen[cs]e[-_.]?(mit|apache|zlib)|unlicense)[^/]*$" "$TMP/entries" | cut -f3 |
    while IFS= read -r f; do
        case "$(printf '%s' "${f##*/}" | tr '[:lower:]' '[:upper:]')" in
            *MIT*) id=MIT ;; *APACHE*) id=Apache-2.0 ;; *ZLIB*) id=Zlib ;; *) id=Unlicense ;;
        esac
        printf '%s\t%s\n' "$id" "$f"
    done >> "$TMP/std"

# Resolve "std:<id>" to its first standard text; a crate left without one is
# an error. Then normalize every file once (no carriage returns, no blank
# lines at either end) and hash them all in one go.
awk -F "$TAB" -v OFS="$TAB" '
    FILENAME == ARGV[1] { if (!($1 in std)) std[$1] = $2; next }
    $3 ~ /^std:/ {
        id = substr($3, 5)
        if (!(id in std)) { have[$1] = have[$1] ""; next }
        $3 = std[id]
    }
    { have[$1] = have[$1] "x"; print }
    END { for (l in have) if (have[l] == "") { print "no license text for listing line " l > "/dev/stderr"; bad = 1 }
          if (bad) exit 1 }
' "$TMP/std" "$TMP/entries" > "$TMP/resolved"
mkdir "$TMP/norm"
awk -F "$TAB" -v dir="$TMP/norm" '
    { n = 0; while ((getline l < $3) > 0) { sub(/\r$/, "", l); a[++n] = l }
      close($3)
      s = 1; while (s <= n && a[s] == "") s++
      e = n; while (e >= s && a[e] == "") e--
      out = dir "/" NR
      printf "" > out
      for (i = s; i <= e; i++) print a[i] > out
      close(out) }
' "$TMP/resolved"
(cd "$TMP/norm" && ls | xargs shasum -a 256) | awk '{ print $2 "\t" $1 }' > "$TMP/hashes"

sha=$({ for rel in Cargo.lock crates/oxide-lang-http/scripts/Cargo.lock $(cat "$TMP/bundled"); do
    printf '%s\n' "$rel"
    cat "$rel"
done; } | shasum -a 256 | cut -d' ' -f1)

# The listing, each line with the numbers of its texts, then each text once
# with what it's for.
awk -F "$TAB" -v norm="$TMP/norm" -v sha="$sha" '
    FILENAME == ARGV[1] { hash[$1] = $2; next }
    FILENAME == ARGV[2] {
        h = hash[FNR]
        if (!(h in num)) { num[h] = ++texts; first[texts] = FNR }
        refs[$1] = refs[$1] (refs[$1] == "" ? "" : ", ") "#" num[h]
        forr[num[h]] = forr[num[h]] "  " $2 "\n"
        next
    }
    { if (substr($2, 1, 1) == "=") listing[++lines] = "\n" rule "\n" substr($2, 2) "\n" rule "\n"
      else listing[++lines] = $2 "  [" refs[$1] "]" }
    BEGIN { rule = "=============================================================================="
            dash = "------------------------------------------------------------------------------" }
    END {
        print "OxIDE: third-party notices"
        print "inputs_sha256: " sha
        print ""
        print "OxIDE is licensed under the Apache License, Version 2.0 (LICENSE, NOTICE)."
        print "It includes the third-party software listed below, under the licenses"
        print "that follow. Written by tools/third-party-notices.sh; do not edit by hand."
        print ""
        for (i = 1; i <= lines; i++) print listing[i]
        print "\n" rule "\nLicense texts\n" rule
        for (t = 1; t <= texts; t++) {
            printf "\n%s\n#%d, for:\n%s%s\n\n", dash, t, forr[t], dash
            f = norm "/" first[t]
            while ((getline l < f) > 0) print l
            close(f)
        }
    }
' "$TMP/hashes" "$TMP/resolved" "$TMP/listing" > "$TMP/out"
mv "$TMP/out" "$OUT"
echo "wrote THIRD-PARTY-NOTICES.txt: $(wc -l < "$TMP/crates" | tr -d ' ') crates," \
    "$(sed 's|/[^/]*$||' "$TMP/bundled" | uniq | wc -l | tr -d ' ') bundled folders," \
    "$(grep -c '^#[0-9]*, for:' "$OUT") distinct texts, $(($(wc -c < "$OUT") / 1024)) KiB"
