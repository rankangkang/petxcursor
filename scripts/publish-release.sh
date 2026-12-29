#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
cd "${REPO_ROOT}"

if [[ $# -ne 1 ]]; then
  echo "usage: $0 vX.Y.Z[-prerelease]" >&2
  exit 2
fi

TAG="$1"
VERSION="$(awk -F'"' '/^version[[:space:]]*=/ { print $2; exit }' Cargo.toml)"

if [[ "${TAG}" != "v${VERSION}" ]]; then
  echo "error: tag ${TAG} must match Cargo.toml version v${VERSION}" >&2
  exit 1
fi
if [[ -n "$(git status --porcelain)" ]]; then
  echo "error: working tree must be clean before building release assets" >&2
  exit 1
fi
if ! git rev-parse -q --verify "refs/tags/${TAG}" >/dev/null; then
  echo "error: local tag ${TAG} does not exist" >&2
  exit 1
fi

TAG_COMMIT="$(git rev-parse "${TAG}^{commit}")"
if [[ "${TAG_COMMIT}" != "$(git rev-parse HEAD)" ]]; then
  echo "error: checkout ${TAG} before publishing its release assets" >&2
  exit 1
fi

REPO="$(gh repo view --json nameWithOwner --jq .nameWithOwner)"
VERSION_WITHOUT_BUILD="${VERSION%%+*}"
PRERELEASE=false
if [[ "${VERSION_WITHOUT_BUILD}" == *-* ]]; then
  PRERELEASE=true
fi

echo "==> Building local macOS packages..."
rustup target add aarch64-apple-darwin x86_64-apple-darwin >/dev/null
bash scripts/package-macos.sh aarch64-apple-darwin
bash scripts/package-macos.sh x86_64-apple-darwin

RUN_ID=""
for _ in $(seq 1 60); do
  RUN_ID="$(gh run list \
    --repo "${REPO}" \
    --workflow Release \
    --event push \
    --commit "${TAG_COMMIT}" \
    --limit 20 \
    --json databaseId,headBranch \
    --jq "map(select(.headBranch == \"${TAG}\")) | .[0].databaseId // empty")"
  [[ -n "${RUN_ID}" ]] && break
  sleep 5
done
if [[ -z "${RUN_ID}" ]]; then
  echo "error: no Release workflow run found for ${TAG}" >&2
  exit 1
fi

echo "==> Waiting for Windows CI run ${RUN_ID}..."
while true; do
  RUN_STATE="$(gh run view "${RUN_ID}" --repo "${REPO}" --json status,conclusion \
    --jq '"\(.status) \(.conclusion // "")"')"
  STATUS="${RUN_STATE%% *}"
  CONCLUSION="${RUN_STATE#* }"
  [[ "${STATUS}" == "completed" ]] && break
  sleep 15
done
if [[ "${CONCLUSION}" != "success" ]]; then
  echo "error: Release workflow run failed (${CONCLUSION}): https://github.com/${REPO}/actions/runs/${RUN_ID}" >&2
  exit 1
fi

WORK_DIR="$(mktemp -d)"
trap 'rm -rf "${WORK_DIR}"' EXIT
mkdir -p "${WORK_DIR}/release"

cp "dist/macos/petxcursor-${VERSION}-macos-arm64.zip" "${WORK_DIR}/release/"
cp "dist/macos/petxcursor-${VERSION}-macos-arm64.zip.sha256" "${WORK_DIR}/release/"
cp "dist/macos/petxcursor-${VERSION}-macos-x86_64.zip" "${WORK_DIR}/release/"
cp "dist/macos/petxcursor-${VERSION}-macos-x86_64.zip.sha256" "${WORK_DIR}/release/"
gh run download "${RUN_ID}" --repo "${REPO}" --name petxcursor-windows-x64 --dir "${WORK_DIR}/release"

ZIP_COUNT="$(find "${WORK_DIR}/release" -maxdepth 1 -name '*.zip' | wc -l | tr -d ' ')"
SHA_COUNT="$(find "${WORK_DIR}/release" -maxdepth 1 -name '*.zip.sha256' | wc -l | tr -d ' ')"
if [[ "${ZIP_COUNT}" -ne 3 || "${SHA_COUNT}" -ne 3 ]]; then
  echo "error: expected 3 archives and 3 checksum files, got ${ZIP_COUNT} and ${SHA_COUNT}" >&2
  exit 1
fi
(cd "${WORK_DIR}/release" && shasum -a 256 -c *.zip.sha256)

if gh release view "${TAG}" --repo "${REPO}" >/dev/null 2>&1; then
  gh release upload "${TAG}" "${WORK_DIR}"/release/* --clobber --repo "${REPO}"
  if [[ "${PRERELEASE}" == "true" ]]; then
    gh release edit "${TAG}" --prerelease --latest=false --repo "${REPO}"
  fi
elif [[ "${PRERELEASE}" == "true" ]]; then
  gh release create "${TAG}" "${WORK_DIR}"/release/* \
    --repo "${REPO}" \
    --verify-tag \
    --generate-notes \
    --title "petxcursor ${TAG}" \
    --prerelease \
    --latest=false
else
  gh release create "${TAG}" "${WORK_DIR}"/release/* \
    --repo "${REPO}" \
    --verify-tag \
    --generate-notes \
    --title "petxcursor ${TAG}"
fi

echo "==> Published release:"
gh release view "${TAG}" --repo "${REPO}" --json url --jq .url
