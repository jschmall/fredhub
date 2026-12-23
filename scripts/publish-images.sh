#!/usr/bin/env bash
# Give the uploaded images their names. .github/workflows/images.yml uses it after all images passed on both computers.
#   REGISTRY=ghcr.io/NAME IMAGES="fredd fredhub" scripts/publish-images.sh VERSION DIGESTS
# DIGESTS is a folder with one digest per upload: IMAGE-ARCH and IMAGE-source-ARCH, for amd64 and arm64.
# NEWEST is the newest version there is: only that one becomes "latest".
# - Nothing gets a name if an upload is missing, or if a name of this version already has other content.
# - All sources get their names first, then the images in the order of IMAGES, then "latest".
# - After a stop halfway, run it again with the same DIGESTS: it keeps the names that are right and makes the others.
# - The version "test" is always replaced, and never becomes "latest".
set -euo pipefail
version=${1:?usage: publish-images.sh VERSION DIGESTS}
digests=${2:?usage: publish-images.sh VERSION DIGESTS}
: "${REGISTRY:?}" "${IMAGES:?}"
inspect() { docker buildx imagetools inspect "$@"; }

targets=()
for image in $IMAGES; do targets+=("$image-source"); done
for image in $IMAGES; do targets+=("$image"); done

package() { echo "$REGISTRY/${1%-source}"; }
name() { # TARGET: its full name in this version
  case "$1" in *-source) echo "$(package "$1"):$version-source" ;; *) echo "$(package "$1"):$version" ;; esac
}
uploads() { cat "$digests/$1-amd64" "$digests/$1-arm64"; }
create() { # TARGET NAME: one name for the uploads of both computers
  local from=() digest
  for digest in $(uploads "$1"); do from+=("$(package "$1")@$digest"); done
  echo "publish $2"
  docker buildx imagetools create -t "$2" "${from[@]}"
}

for target in "${targets[@]}"; do
  for arch in amd64 arm64; do
    digest=$(cat "$digests/$target-$arch")
    [[ $digest =~ ^sha256:[0-9a-f]{64}$ ]] || { echo "$target for $arch: '$digest' is not a digest"; exit 1; }
    inspect --raw "$(package "$target")@$digest" > /dev/null || { echo "$target for $arch is not in the registry"; exit 1; }
  done
done

missing=("${targets[@]}")
if [ "$version" != test ]; then
  missing=()
  for target in "${targets[@]}"; do
    if answer=$(inspect --raw "$(name "$target")" 2>&1); then
      have=$(jq -r '.manifests[].digest' <<< "$answer" | sort)
      if [ "$have" != "$(uploads "$target" | sort)" ]; then
        echo "$(name "$target") exists already, with other content. A published version is never replaced: make a new version."
        exit 1
      fi
      echo "$(name "$target") exists already, with this content"
    # another error (no network, no login) does not mean that the version is free
    elif grep -qi 'not found' <<< "$answer"; then
      missing+=("$target")
    else
      echo "$answer"
      exit 1
    fi
  done
fi

for target in "${missing[@]}"; do create "$target" "$(name "$target")"; done

if [ "$version" != test ]; then
  if [ "${NEWEST:?}" = "$version" ]; then
    for image in $IMAGES; do create "$image" "$REGISTRY/$image:latest"; done
  else
    echo "latest stays as it is: $NEWEST is newer than $version"
  fi
fi
for target in "${targets[@]}"; do inspect "$(name "$target")"; done
