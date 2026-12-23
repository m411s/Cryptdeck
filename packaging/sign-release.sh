#!/usr/bin/env bash
# Check a draft release, sign it with the offline key and publish it.
#
#   packaging/sign-release.sh <version> <private key>
#
# Needs a GitHub CLI with `gh attestation` (2.49 or newer); set GH to use one
# that isn't in PATH.
set -euo pipefail

if [ $# -ne 2 ]; then
  sed -n '2,/^set /{/^#/s/^# \{0,1\}//p}' "$0" >&2
  exit 2
fi
version=${1#v}
tag=v$version
key=$2
GH=${GH:-gh}
repo=m411s/Cryptdeck
signers=$(cd "$(dirname "$0")" && pwd)/release-signers
sums=SHA256SUMS.txt

die() { echo "$*" >&2; exit 1; }
[ -f "$key" ] || die "No such key: $key"
"$GH" attestation --help >/dev/null 2>&1 ||
  die "This GitHub CLI has no 'attestation' command. Install 2.49 or newer from https://cli.github.com, or set GH."

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

IFS=$'\t' read -r draft commit < <("$GH" release view "$tag" -R "$repo" \
  --json isDraft,targetCommitish --jq '[.isDraft, .targetCommitish] | @tsv')
[ "$draft" = true ] || die "$tag isn't a draft: it's already published or doesn't exist."

"$GH" release download "$tag" -R "$repo" -D "$work"
rm -f "$work/$sums.sig"
cd "$work"

echo "== Checksums"
sha256sum --strict -c "$sums"
# Every file is listed, and nothing else.
diff <(sed 's/^[0-9a-f]* [ *]//' "$sums" | sort) \
     <(find . -type f ! -name "$sums" -printf '%f\n' | sort) ||
  die "$sums doesn't list exactly the files of the release."
[ -f "Cryptdeck-$version-x86_64.AppImage" ] || die "The files aren't from version $version."

echo "== Built by the release workflow"
for file in *; do
  "$GH" attestation verify "$file" -R "$repo" \
    --signer-workflow "$repo/.github/workflows/release.yml" \
    --deny-self-hosted-runners \
    --format json \
    --jq '.[].verificationResult.signature.certificate | .sourceRepositoryRef + " " + .sourceRepositoryDigest' \
    > "$work/.source" || die "$file: no valid build provenance."
  echo "$file: $(sort -u "$work/.source" | paste -sd, -)"
done

echo
echo "Release commit: https://github.com/$repo/commit/$commit"
previous=$("$GH" release view -R "$repo" --json tagName --jq .tagName)
echo "Changes since $previous: https://github.com/$repo/compare/$previous...$commit"
echo
echo "Sign only if you know these changes and the commits above belong to them."
read -r -p "Sign and publish $tag? Type the version to continue: " answer
[ "${answer#v}" = "$version" ] || die "Stopped. $tag is still a draft."

# Writes $sums.sig. The file is an argument because ssh-keygen only asks for
# the passphrase when its standard input is the terminal.
ssh-keygen -q -Y sign -f "$key" -n cryptdeck-release "$sums"
ssh-keygen -Y verify -f "$signers" -I release@cryptdeck -n cryptdeck-release \
  -s "$sums.sig" < "$sums" || die "This key isn't in packaging/release-signers."

"$GH" release upload "$tag" "$sums.sig" -R "$repo" --clobber
"$GH" release edit "$tag" -R "$repo" --draft=false
echo "Published: https://github.com/$repo/releases/tag/$tag"
