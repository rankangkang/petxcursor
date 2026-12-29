#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
cd "${REPO_ROOT}"

VERSION="$(awk -F'"' '/^version[[:space:]]*=/ { print $2; exit }' Cargo.toml)"
VERSION="${VERSION:-0.1.0}"
# Apple bundle versions are numeric; archive and binary names keep the SemVer suffix.
VERSION_CORE="${VERSION%%[-+]*}"
if [[ ! "${VERSION_CORE}" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
  echo "error: Cargo.toml version '${VERSION}' must start with MAJOR.MINOR.PATCH" >&2
  exit 1
fi
HOST_TARGET="$(rustc -vV | awk '/^host:/ { print $2 }')"
TARGET="${1:-${HOST_TARGET}}"
case "${TARGET}" in
  aarch64-apple-darwin) ARCH="arm64" ;;
  x86_64-apple-darwin) ARCH="x86_64" ;;
  *)
    echo "error: unsupported macOS target '${TARGET}'" >&2
    exit 1
    ;;
esac

OUT_DIR="${REPO_ROOT}/dist/macos"
APP_NAME="petxcursor.app"
APP_BUNDLE="${OUT_DIR}/${APP_NAME}"
CONTENTS_DIR="${APP_BUNDLE}/Contents"
MACOS_DIR="${CONTENTS_DIR}/MacOS"
RESOURCES_DIR="${CONTENTS_DIR}/Resources"
ZIP_NAME="petxcursor-${VERSION}-macos-${ARCH}.zip"
ZIP_PATH="${OUT_DIR}/${ZIP_NAME}"
SHA_PATH="${ZIP_PATH}.sha256"

if [[ "${TARGET}" == "${HOST_TARGET}" ]]; then
  echo "==> Building release binary (petxcursor v${VERSION}, ${ARCH})..."
  cargo build --release -p petxcursor-app
  BIN_SRC="${REPO_ROOT}/target/release/petxcursor"
else
  echo "==> Building release binary (petxcursor v${VERSION}, ${ARCH}, target ${TARGET})..."
  cargo build --release --target "${TARGET}" -p petxcursor-app
  BIN_SRC="${REPO_ROOT}/target/${TARGET}/release/petxcursor"
fi
if [[ ! -x "${BIN_SRC}" ]]; then
  echo "error: release binary not found at ${BIN_SRC}" >&2
  exit 1
fi
if ! lipo -archs "${BIN_SRC}" | grep -qw "${ARCH}"; then
  echo "error: built binary does not contain ${ARCH}" >&2
  exit 1
fi

echo "==> Assembling ${APP_BUNDLE}..."
rm -rf "${APP_BUNDLE}" "${ZIP_PATH}" "${SHA_PATH}"
mkdir -p "${MACOS_DIR}" "${RESOURCES_DIR}"

cp "${BIN_SRC}" "${MACOS_DIR}/petxcursor"
chmod +x "${MACOS_DIR}/petxcursor"

ICON_BIN="${MACOS_DIR}/petxcursor"
if [[ "${TARGET}" != "${HOST_TARGET}" ]]; then
  echo "==> Building host helper binary for icon rendering..."
  cargo build --release -p petxcursor-app
  ICON_BIN="${REPO_ROOT}/target/release/petxcursor"
fi

# Generate high-resolution .icns icon directly from built-in SDF cat artwork.
WORK_TMP="$(mktemp -d)"
trap 'rm -rf "${WORK_TMP}"' EXIT

ICON_1024="${WORK_TMP}/icon_1024.png"
ICONSET_DIR="${WORK_TMP}/petxcursor.iconset"
mkdir -p "${ICONSET_DIR}"

echo "==> Rendering 1024x1024 built-in cat app icon..."
"${ICON_BIN}" --export-icon "${ICON_1024}" --pack builtin-black-cat --size 1024

for sz in 16 32 128 256 512; do
  sips -z "${sz}" "${sz}" "${ICON_1024}" --out "${ICONSET_DIR}/icon_${sz}x${sz}.png" >/dev/null
  dbl=$((sz * 2))
  if [[ "${dbl}" -eq 1024 ]]; then
    cp "${ICON_1024}" "${ICONSET_DIR}/icon_${sz}x${sz}@2x.png"
  else
    sips -z "${dbl}" "${dbl}" "${ICON_1024}" --out "${ICONSET_DIR}/icon_${sz}x${sz}@2x.png" >/dev/null
  fi
done

iconutil -c icns "${ICONSET_DIR}" -o "${RESOURCES_DIR}/petxcursor.icns"

cat > "${CONTENTS_DIR}/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleDisplayName</key>
  <string>petxcursor</string>
  <key>CFBundleExecutable</key>
  <string>petxcursor</string>
  <key>CFBundleIconFile</key>
  <string>petxcursor</string>
  <key>CFBundleIdentifier</key>
  <string>io.petxcursor.petxcursor</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>petxcursor</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>${VERSION_CORE}</string>
  <key>CFBundleVersion</key>
  <string>${VERSION_CORE}</string>
  <key>LSApplicationCategoryType</key>
  <string>public.app-category.utilities</string>
  <key>LSMinimumSystemVersion</key>
  <string>12.0</string>
  <key>LSUIElement</key>
  <true/>
  <key>NSHighResolutionCapable</key>
  <true/>
  <key>NSSupportsAutomaticGraphicsSwitching</key>
  <true/>
</dict>
</plist>
EOF

printf 'APPL????' > "${CONTENTS_DIR}/PkgInfo"
plutil -lint "${CONTENTS_DIR}/Info.plist"

echo "==> Ad-hoc code signing ${APP_BUNDLE}..."
codesign --force --deep --sign - "${APP_BUNDLE}"
codesign --verify --deep --strict "${APP_BUNDLE}"

echo "==> Creating distributable archive ${ZIP_PATH}..."
ditto -c -k --sequesterRsrc --keepParent "${APP_BUNDLE}" "${ZIP_PATH}"

(
  cd "${OUT_DIR}"
  shasum -a 256 "${ZIP_NAME}" > "${SHA_PATH}"
)

echo "==> macOS packaging complete:"
echo "    Bundle:      ${APP_BUNDLE}"
echo "    LSUIElement: $(/usr/libexec/PlistBuddy -c 'Print :LSUIElement' "${CONTENTS_DIR}/Info.plist")"
echo "    Icon:        ${RESOURCES_DIR}/petxcursor.icns ($(stat -f%z "${RESOURCES_DIR}/petxcursor.icns") bytes)"
echo "    Archive:     ${ZIP_PATH} ($(stat -f%z "${ZIP_PATH}") bytes)"
echo "    SHA-256:     $(cat "${SHA_PATH}")"
