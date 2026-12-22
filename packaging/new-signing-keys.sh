#!/usr/bin/env bash
# Create the two keys that sign releases, and put their public halves into
# packaging/release-signers. Run this once, on your own computer.
#
#   packaging/new-signing-keys.sh <folder for the main key> <folder for the spare key>
#
# Each key asks for its own passphrase. Keep the folders on different media,
# at least the spare one away from this computer, and never put the private
# keys on GitHub. Whoever has a key and its passphrase can ship updates;
# whoever loses both keys can't ship any.
set -euo pipefail

if [ $# -ne 2 ]; then
  sed -n '2,/^set /{/^#/s/^# \{0,1\}//p}' "$0" >&2
  exit 2
fi
repo=$(cd "$(dirname "$0")/.." && pwd)
signers=$repo/packaging/release-signers

if grep -q '^[^#]*ssh-ed25519 ' "$signers"; then
  echo "$signers already has keys. Installed copies trust those: to replace a" >&2
  echo "key, see \"Signing keys\" in docs/deployment.md." >&2
  exit 1
fi

mkdir -p "$1" "$2"
main=$(cd "$1" && pwd)/cryptdeck-release
spare=$(cd "$2" && pwd)/cryptdeck-release-spare
for key in "$main" "$spare"; do
  case $key in "$repo"/*)
    echo "Choose a folder outside the repository: $key" >&2
    exit 1 ;;
  esac
  if [ -e "$key" ] || [ -e "$key.pub" ]; then
    echo "$key already exists; not overwriting it." >&2
    exit 1
  fi
done

lines=
for key in "$main" "$spare"; do
  echo
  echo "== $key"
  # -a: more work for anyone guessing the passphrase.
  ssh-keygen -t ed25519 -a 200 -C "$(basename "$key")" -f "$key"
  if ssh-keygen -y -P '' -f "$key" >/dev/null 2>&1; then
    rm -f "$key" "$key.pub"
    echo "The key needs a passphrase. Removed it; please start again." >&2
    exit 1
  fi
  lines+="release@cryptdeck namespaces=\"cryptdeck-release\" $(cut -d' ' -f1,2 "$key.pub") $(basename "$key")"$'\n'
done
printf '%s' "$lines" >> "$signers"

echo
echo "Done. The public keys are in packaging/release-signers; commit that file."
echo "Back up both private keys and passphrases now, separately from each other."
