#!/bin/sh
# Builds the Windows release for READER_WINDOWS_ARCH (x86_64, the default, or aarch64) from Git
# Bash on Windows, as the Release workflow's build-windows jobs publish it,
# into dist/ or <out>:
#   <name>-安装版-<v>-windows-<x64|arm64>.exe    the install version: per-user setup with the app and CLI (apps/setup)
#   <name>-便携版-<v>-windows-<x64|arm64>.exe    the quick version: the app alone, run anywhere (src/portable.rs)
#   install.ps1, SHA256SUMS                    the Windows install script and checksums
# Unsigned: Hex Authenticode-signs its executables and installers through Azure Artifact
# Signing, which this release has no account for yet. READER_VERSION stamps
# a release version first (scripts/set-crate-version.sh; CI does, and never commits it).
#
#   scripts/release-windows.sh [<out>]
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT"
case "$(uname -s)" in
  MINGW* | MSYS*) ;;
  *) echo "Windows releases are built from Git Bash on Windows." >&2; exit 1 ;;
esac
[ -z "${READER_VERSION:-}" ] || scripts/set-crate-version.sh "$ROOT" "$READER_VERSION"
. scripts/brand.sh
mkdir -p "${1:-dist}"
out=$(cd "${1:-dist}" && pwd)
# Keep every build temporary off C:. Git Bash's mktemp -d uses TMPDIR, while
# Windows tools (Python, cargo, WebView2) use TEMP/TMP; point all three at the
# data drive beside the build outputs so a failed cleanup cannot fill C:.
build_tmp="$(cd "$out/.." && pwd)/build-tmp"
mkdir -p "$build_tmp"
export TMPDIR="$build_tmp"
export TEMP="$(cygpath -w "$build_tmp")"
export TMP="$TEMP"
PROFILE=${PROFILE:-dist}
v=$VERSION
arch=${READER_WINDOWS_ARCH:-x86_64}
case "$arch" in
  x86_64) label=x64 ;;
  aarch64) label=arm64 ;;
  *) echo "READER_WINDOWS_ARCH must be x86_64 or aarch64." >&2; exit 1 ;;
esac
triple="$arch-pc-windows-msvc"
setup="$out/$NAME-安装版-$v-windows-$label.exe"
portable="$out/$NAME-便携版-$v-windows-$label.exe"
rm -f "$setup" "$portable" "$out/install.sh" "$out/install.ps1" "$out/SHA256SUMS" 2>/dev/null || true

rustup target add "$triple" >&2
# The app carries DXC (src/portable.rs), which DX12 compiles its shaders with (FXC otherwise,
# slower and wrong on some GPUs): the Windows SDK's, or READER_DXC's, signed by Microsoft. The CLI
# draws nothing on the GPU.
dxc=${READER_DXC:-"/c/Program Files (x86)/Windows Kits/10/Redist/D3D/$label/dxcompiler.dll"}
[ -f "$dxc" ] || { echo "No dxcompiler.dll at $dxc (the Windows SDK's; READER_DXC names another)." >&2; exit 1; }
signer=$(powershell.exe -NoProfile -Command "\$s = Get-AuthenticodeSignature '$(cygpath -w "$dxc")'; if (\$s.Status -eq 'Valid') { \$s.SignerCertificate.Subject }" | tr -d '\r')
case "$signer" in
  *"O=Microsoft Corporation"*) ;;
  *) echo "$dxc isn't validly signed by Microsoft." >&2; exit 1 ;;
esac
# The setup built without an app is the uninstaller the setup's app carries (apps/setup/build.rs).
READER_DXC=$(cygpath -w "$dxc") READER_SETUP_PAYLOAD= cargo build --locked --profile "$PROFILE" -p reader-desktop -p reader-cli -p reader-setup --target "$triple"
bin="$TARGET/$triple/$PROFILE"
stage=$(mktemp -d)
payload=$(mktemp -d)
office=""
wv2=""
# The temporary trees are cleaned up when the script ends. A cleanup that is
# refused (a locked file, a sandbox that will not delete) must not fail the
# build that has already produced its files.
cleanup() {
  rm -rf "$stage" "$payload" ${office:+"$office"} ${wv2:+"$wv2"} 2>/dev/null || true
  for d in "$stage" "$payload" ${office:+"$office"} ${wv2:+"$wv2"}; do
    if [ -n "${d:-}" ] && [ -d "$d" ]; then echo "WARNING: temporary directory left behind: $d" >&2; fi
  done
  # The trap must not turn a successful build into a failed one.
  return 0
}
trap cleanup EXIT
mkdir -p "$payload/bin"
cp "$bin/reader-setup.exe" "$payload/uninstall.exe"
cp "$bin/reader-desktop.exe" "$stage/$APP.exe"
cp "$bin/$CLI.exe" "$stage/$CLI.exe"
for exe in "$stage/$APP.exe" "$stage/$CLI.exe"; do
  [ "$(head -c 2 "$exe")" = MZ ] || { echo "$exe is not a Windows executable." >&2; exit 1; }
done
# An executable for the other architecture cannot run here.
if [ "$(uname -m)" = "$arch" ] || { [ "$arch" = aarch64 ] && [ "$(uname -m)" = arm64 ]; }; then
  "$stage/$CLI.exe" --version | tr -d '\r' | grep -qxF "$CLI $v" || { echo "$CLI.exe is not version $v." >&2; exit 1; }
fi

# Optional offline Office editors + fixed WebView2 runtime, appended as a self-extracting
# zstd/ZIP tail to the app executable itself. Both the portable and the installed app carry
# it, so neither download needs an extra resource pack beside it.
# Local builds use the persistent offline-bundle directory beside the build
# outputs; CI or another machine can still point at custom bundle locations.
if [ -z "${JIANJI_OFFICE_BUNDLE:-}" ] && [ -z "${JIANJI_WEBVIEW2_BUNDLE:-}" ]; then
  local_bundle="$(cd "$out/.." && pwd)/offline-bundle"
  if [ -d "$local_bundle/onlyoffice" ] && [ -d "$local_bundle/webview2" ]; then
    JIANJI_OFFICE_BUNDLE="$local_bundle/onlyoffice"
    JIANJI_WEBVIEW2_BUNDLE="$local_bundle/webview2"
  fi
fi
if [ -n "${JIANJI_OFFICE_BUNDLE:-}" ] && [ -n "${JIANJI_WEBVIEW2_BUNDLE:-}" ]; then
  # The ONLYOFFICE bundle is the whole server-side suite: three editors this app
  # never opens, their SDKs, the bundle's documentation and the engines Internet
  # Explorer loads instead of the wasm ones. scripts/trim-onlyoffice.py drops
  # exactly those and keeps everything the two editors use, the SDK
  # implementations included (see the script for the file-by-file reasons).
  # Replace the editors' visible ONLYOFFICE branding with 简极Office before
  # trimming, so both the installed and portable builds are unbranded.
  python scripts/brand-onlyoffice.py "$JIANJI_OFFICE_BUNDLE" >&2
  office=$(mktemp -d)
  python scripts/trim-onlyoffice.py "$JIANJI_OFFICE_BUNDLE" "$office" >&2
  # The runtime is a full Edge browser: 168 UI languages, DRM, Copilot, telemetry. A document
  # editor uses none of it, and shipping it costs ~170 MiB of the installer for nothing.
  # scripts/trim-webview2.py drops only what cannot affect the editor and keeps everything
  # the rendering chain needs (see the script for the file-by-file reasons).
  wv2=$(mktemp -d)
  python scripts/trim-webview2.py "$JIANJI_WEBVIEW2_BUNDLE" "$wv2" >&2
  python scripts/office-bundle.py "$stage/$APP.exe" "$office" "$wv2"
  rm -rf "$office" "$wv2" 2>/dev/null || true
fi
# The portable app is the app itself: a portable marker beside it makes it one.
cp "$stage/$APP.exe" "$portable"
# The setup: the install folder (the app, the CLI in bin, the uninstaller), packed and compressed
# into it (apps/setup/build.rs).
cp "$stage/$APP.exe" "$payload/"
cp "$stage/$CLI.exe" "$payload/bin/"
READER_SETUP_PAYLOAD=$(cygpath -w "$payload") cargo build --locked --profile "$PROFILE" -p reader-setup --target "$triple"
payload_file="$TARGET/setup-payload.path"
[ -f "$payload_file" ] || { echo "No setup payload path at $payload_file." >&2; exit 1; }
python scripts/setup-payload.py "$bin/reader-setup.exe" "$(cat "$payload_file")"
cp "$bin/reader-setup.exe" "$setup"
# Installed and uninstalled as a user would, where it can run: a runner's profile, or when asked.
if { [ "${CI:-}" = true ] || [ "${READER_VERIFY_INSTALL:-}" = 1 ]; } && { [ "$(uname -m)" = "$arch" ] || { [ "$arch" = aarch64 ] && [ "$(uname -m)" = arm64 ]; }; }; then
  powershell.exe -NoProfile -ExecutionPolicy Bypass -File "$(cygpath -w "$ROOT/scripts/verify-windows-release.ps1")" \
    -Setup "$(cygpath -w "$setup")" -Version "$v" -Name "$NAME" -Id "$ID" -CliName "$CLI" >&2
fi

bash .github/release/render-install.sh "$out/install.sh"
bash .github/release/render-install.sh "$out/install.ps1"
sha256_sums "$out"
ls -l "$out" >&2
# Each build supersedes all earlier ones on disk: drop prior dist-office<N>
# and install-beta<N>* trees so repeated local builds do not eat the drive.
# Opt out with JIANJI_CLEAN_OLD_BUILDS=0.
if [ "${JIANJI_CLEAN_OLD_BUILDS:-1}" != 0 ]; then
  # A refused cleanup (a locked file, a delete guard) must not fail a build
  # whose artifacts are already written.
  python scripts/cleanup-old-builds.py "$(cd "$out/.." && pwd)" --keep-version "$v" --temp-dir "$build_tmp" >&2 || \
    echo "warning: old builds were not all removed; run scripts/cleanup-old-builds.py again." >&2
fi
