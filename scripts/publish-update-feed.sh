#!/usr/bin/env bash
set -euo pipefail

tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT

gh api "repos/$GH_REPO/releases?per_page=20" > "$tmp/preview.json"
if ! gh api "repos/$GH_REPO/releases/tags/canary" > "$tmp/canary.json" 2>"$tmp/error"; then
  if ! grep -qF '(HTTP 404)' "$tmp/error"; then
    cat "$tmp/error" >&2
    exit 1
  fi
  echo null > "$tmp/canary.json"
fi

jq -n --slurpfile preview "$tmp/preview.json" --slurpfile canary "$tmp/canary.json" '
  def preview_drive:
    ((.body // "") | split("\n")
      | map(select(startswith("<!-- rove-preview-drive: ") and endswith(" -->")))
      | last // ""
      | ltrimstr("<!-- rove-preview-drive: ") | rtrimstr(" -->")
      | (try fromjson catch {}) | if type == "object" then . else {} end) as $links
    | .assets |= map(
        . as $asset
        | ($links[$asset.name] | if type == "object" then . else {} end) as $link
        | if ($asset.digest | type == "string") and $link.digest == $asset.digest
             and ($link.url | type == "string")
          then . + {drive_url: $link.url} else . end);
  # Existing Windows and Linux builds validate the exact legacy asset URL.
  # GitHub redirects that path after the transfer; retain it in the feed so
  # existing clients can still parse the metadata.
  def compatible_asset_url:
    sub("^https://github[.]com/zeroformai/rove/releases/download/";
        "https://github.com/haitang000/RoveBrowser/releases/download/");
  def release:
    {
      tag_name, draft, prerelease, body,
      assets: [.assets[] | select(.state == "uploaded") | {name, digest, browser_download_url: (.browser_download_url | compatible_asset_url)}]
    };
  {
    preview: [$preview[0][]
      | select(.draft == false and .tag_name != "canary")
      | release
      | preview_drive
      | .body = ((.body // "") | split("\n") | map(select(startswith("<!-- rove-preview-drive: ") | not)) | join("\n") | .[:1024])],
    canary: ($canary[0]
      | if .tag_name == "canary" and .draft == false and .prerelease == true then release else null end)
  }
' > "$tmp/updates.json"

# Both release jobs hold the same concurrency group when updating this branch.
feed="$tmp/feed"
ref=refs/heads/update-feed
git init --quiet --initial-branch=update-feed "$feed"
git -C "$feed" config user.name 'github-actions[bot]'
git -C "$feed" config user.email '41898282+github-actions[bot]@users.noreply.github.com'
git -C "$feed" config credential.helper ''
git -C "$feed" config --add credential.helper '!gh auth git-credential'
git -C "$feed" remote add origin "https://github.com/$GH_REPO.git"
if git -C "$feed" ls-remote --exit-code origin "$ref" > /dev/null; then
  git -C "$feed" fetch --quiet --depth=1 origin "$ref"
  git -C "$feed" checkout --quiet --detach FETCH_HEAD
elif [[ $? != 2 ]]; then
  exit 1
fi

cp -- "$tmp/updates.json" "$feed/updates.json"
git -C "$feed" add -- updates.json
if ! git -C "$feed" diff --cached --quiet; then
  git -C "$feed" commit --quiet -m 'Update Rove release feed'
  git -C "$feed" push origin "HEAD:$ref"
fi
