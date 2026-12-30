#!/usr/bin/env bash
# The nightly catalogue (.github/workflows/nightly.yml): zXMR's modules as
# packages Basecamp installs, and the catalogue (logos-repo.json, index.json)
# that lists them, all assets of the rolling `nightly` prerelease.
#
#   tools/nightly.sh stamp <date> <run>
#       Gives zxmr_module and zxmr_ui this build's version in their
#       metadata.json, <next patch>-nightly.<date>.<run>, and has zxmr_ui ask
#       for exactly that zxmr_module: with a range, Basecamp would keep an
#       older zxmr_module it already has.
#   tools/nightly.sh merge <dir of one directory per platform> <out>
#       One package per module, holding every platform's build.
#   tools/nightly.sh index <packages> <out>
#       The catalogue of <packages> and the last KEEP builds of zXMR's own two
#       modules still on the release. Writes <out>/{index,logos-repo}.json
#       (with the apps' icons) and <out>/keep, the release's assets once published. Reads only.
#   tools/nightly.sh publish <packages> <out> <commit>
#       Uploads the packages and their icons, then the catalogue, then deletes the assets it
#       no longer lists, and moves the `nightly` tag to <commit>.
#
# Needs jq; lgx (logos-co/logos-package) for merge and index; INDEX_PY
# (logos-co/logos-modules-release-tool's index.py) for index; gh for index
# and publish. GH_REPO is owner/name. REUSE is the published index.json, whose
# entries for the older builds are kept as they are.
set -euo pipefail

KEEP=${KEEP:-7}
TAG=nightly
base() { echo "https://github.com/$GH_REPO/releases/download/$TAG"; }

# The release's assets: <name> <sha256:digest>, newest first. Empty if there
# is no release yet; any other failure is one, or a catalogue without the
# older builds would replace the one with them.
assets() {
  local id err
  err=$(mktemp)
  if ! id=$(gh api "repos/$GH_REPO/releases/tags/$TAG" --jq .id 2> "$err"); then
    grep -q 'HTTP 404' "$err" && return 0
    cat "$err" >&2
    return 1
  fi
  gh api --paginate "repos/$GH_REPO/releases/$id/assets?per_page=100" \
    --jq '.[] | [.created_at, .name, .digest] | @tsv' | sort -r | cut -f 2,3
}

stamp() {
  local v module=module/metadata.json ui=ui/metadata.json
  v=$(jq -r '.version | split(".") | "\(.[0]).\(.[1]).\((.[2] | tonumber) + 1)"' "$module")-nightly.$1.$2
  jq --arg v "$v" '.version = $v' "$module" > "$module.tmp" && mv "$module.tmp" "$module"
  jq --arg v "$v" '.version = $v
    | (.dependencies[] | select(.name == "zxmr_module")).version = $v' "$ui" > "$ui.tmp" && mv "$ui.tmp" "$ui"
  echo "$v"
}

merge() {
  local name manifest file platforms
  mkdir -p "$2"
  platforms=$(find "$1" -mindepth 1 -maxdepth 1 -type d | wc -l)
  find "$1" -name '*.lgx' -printf '%f\n' | sort -u | while read -r name; do
    mapfile -t files < <(find "$1" -name "$name" | sort)
    [ "${#files[@]}" = "$platforms" ] || { echo "$name: built for ${#files[@]} of $platforms platforms" >&2; exit 1; }
    if [ "${#files[@]}" = 1 ]; then cp "${files[0]}" "$2/merged"; else lgx merge "${files[@]}" -o "$2/merged.lgx" -y && mv "$2/merged.lgx" "$2/merged"; fi
    mv "$2/merged" "$2/merged.lgx"
    lgx verify "$2/merged.lgx"
    manifest=$(lgx manifest "$2/merged.lgx" --json)
    file=$(jq -r '"\(.name)-\(.version)"' <<< "$manifest")
    # Our forks and the attestation keep the version their own repositories
    # give them, so two builds of one version need two names.
    case $file in *-nightly.*) ;; *) file=$file-$(sha256sum "$2/merged.lgx" | cut -c1-8) ;; esac
    mv "$2/merged.lgx" "$2/$file.lgx"
  done
}

index() {
  local f name old urls
  mkdir -p "$2"
  jq -n --arg repo "$GH_REPO" --arg base "$(base)" '{
    schemaVersion: 1,
    name: "zxmr-nightly",
    displayName: "zXMR nightly",
    description: "zXMR and the modules it needs, built every night from its default branch. For testing.",
    homepage: "https://github.com/\($repo)",
    indexUrl: "\($base)/index.json",
    trustedSigners: []
  }' > "$2/logos-repo.json"
  urls=$2/urls
  : > "$urls"
  for f in "$1"/*.lgx; do echo "$(base)/$(basename "$f") $f" >> "$urls"; done
  old=$(assets)
  for name in zxmr_module zxmr_ui; do
    # (the new build is one of the KEEP)
    awk -F '\t' -v n="$name-" 'index($1, n) == 1 && $1 ~ /\.lgx$/' <<< "$old" \
      | while IFS=$'\t' read -r f digest; do [ -e "$1/$f" ] || printf '%s %s/%s\n' "$digest" "$(base)" "$f"; done \
      | awk -v k="$KEEP" 'NR < k' >> "$urls"
  done
  # Icons beside index.json: a release's assets have no directories.
  python3 "$INDEX_PY" build "$urls" --icons-dir "" -o "$2/index.json" --name zxmr-nightly --reuse "${REUSE:-$(base)/index.json}"
  python3 "$INDEX_PY" validate "$2/index.json"
  python3 "$INDEX_PY" validate-repo "$2/logos-repo.json" --self-url "$(base)/logos-repo.json"
  jq -r '"index.json", "logos-repo.json", (.packages[].versions[] | (.url | split("/") | last), (.icon.path // empty))' \
    "$2/index.json" | sort -u > "$2/keep"
}

publish() {
  local have f name notes=$2/notes.md
  {
    echo "zXMR's modules for Logos Basecamp, built from $3. Unsigned, for testing."
    echo
    echo "In Basecamp, add this repository, then install **φ zXMR**, **φ Monero Wallet** and **φ LEZ App**:"
    echo
    echo '```'
    echo "$(base)/logos-repo.json"
    echo '```'
    echo
    echo '| Module | Version |'
    echo '|---|---|'
    for f in "$1"/*.lgx; do lgx manifest "$f" --json | jq -r '"| `\(.name)` | \(.version) |"'; done
  } > "$notes"
  gh release view "$TAG" > /dev/null 2>&1 \
    || gh release create "$TAG" --prerelease --target "$3" --title "Nightly" --notes-file "$notes"
  have=$(assets | cut -f 1)
  for f in "$1"/*.lgx "$2"/*.png; do
    grep -qxF "$(basename "$f")" <<< "$have" || gh release upload "$TAG" "$f"
  done
  # The catalogue last: until here the old one still names files that exist.
  gh release upload "$TAG" "$2/logos-repo.json" "$2/index.json" --clobber
  for name in $have; do
    grep -qxF "$name" "$2/keep" || gh release delete-asset "$TAG" "$name" --yes
  done
  gh release edit "$TAG" --notes-file "$notes"
  gh api -X PATCH "repos/$GH_REPO/git/refs/tags/$TAG" -f sha="$3" -F force=true > /dev/null
}

cmd=${1:?stamp, merge, index or publish}
shift
case $cmd in stamp | merge | index | publish) "$cmd" "$@" ;; *) echo "unknown: $cmd" >&2; exit 1 ;; esac
