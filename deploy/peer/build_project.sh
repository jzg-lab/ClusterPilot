#!/bin/bash
# Build a Rust-only candidate bundle for the management controller and web UI.
# Host configuration, tokens, Pi runtime credentials and mutable state stay on
# their respective machines.
set -euo pipefail
cd "$(dirname "$0")/../.."
if [[ $# != 1 || "$1" != /* || -e "$1" || -L "$1" ]]; then
  printf 'usage: bash deploy/peer/build_project.sh /new/absolute/staging/path\n' >&2
  exit 2
fi
command -v rsync >/dev/null || { printf 'rsync is required to snapshot UI sources.\n' >&2; exit 2; }
command -v npm >/dev/null || { printf 'npm is required to build the UI assets.\n' >&2; exit 2; }

stage="$1"
mkdir -m 700 "$stage"
mkdir -m 755 "$stage/A" "$stage/A/bin" "$stage/A/systemd" "$stage/A/ui" \
  "$stage/A/pi" "$stage/web" "$stage/web/public" "$stage/web/systemd"

# Build from a temporary source snapshot so this package command does not
# rewrite generated assets in the shared UI working tree.
ui_snapshot="$(mktemp -d "${TMPDIR:-/tmp}/clusterpilot-project-ui.XXXXXX")"
cleanup_snapshot() { rm -rf "$ui_snapshot"; }
trap cleanup_snapshot EXIT
mkdir -m 755 "$ui_snapshot/ui"
rsync -a \
  --exclude='/node_modules/' \
  --exclude='/static/' \
  --exclude='/web-dist/' \
  --exclude='/concept-dist/' \
  --exclude='/preview.html' \
  --exclude='/study/' \
  --exclude='__pycache__/' \
  ui/ "$ui_snapshot/ui/"
ln -s "$PWD/ui/node_modules" "$ui_snapshot/ui/node_modules"
npm run build --prefix "$ui_snapshot/ui"
npm run build:web --prefix "$ui_snapshot/ui"

source deploy/peer/rust-build.sh
cp_build_binaries node-rs linux "$stage/A/bin" clusterpilot
cp_build_binaries web-rs linux "$stage/A/bin" clusterpilot-ui
cp_build_binaries web-rs linux "$stage/web" clusterpilot-web
cp_build_binaries web-rs linux "$stage" clusterpilot-project-maintenance

install -m 644 "$ui_snapshot/ui/index.html" "$stage/A/ui/index.html"
install -m 644 "$ui_snapshot/ui/style.css" "$stage/A/ui/style.css"
mkdir -m 755 "$stage/A/ui/static"
install -m 644 "$ui_snapshot/ui/static/app.js" "$stage/A/ui/static/app.js"
install -m 644 "$ui_snapshot/ui/static/scene.js" "$stage/A/ui/static/scene.js"
install -m 644 pi/clusterpilot.ts "$stage/A/pi/clusterpilot.ts"
install -m 644 ui/clusterpilot-ui.service "$stage/A/systemd/clusterpilot-ui.service"
install -m 644 deploy/peer/clusterpilot-controller.service "$stage/A/systemd/clusterpilot-controller.service"

install -m 644 "$ui_snapshot/ui/web-dist/index.html" "$stage/web/public/index.html"
install -m 644 "$ui_snapshot/ui/web-dist/style.css" "$stage/web/public/style.css"
mkdir -m 755 "$stage/web/public/static"
install -m 644 "$ui_snapshot/ui/web-dist/static/app.js" "$stage/web/public/static/app.js"
install -m 644 "$ui_snapshot/ui/web-dist/static/scene.js" "$stage/web/public/static/scene.js"
install -m 644 deploy/web/clusterpilot-web.service "$stage/web/systemd/clusterpilot-web.service"

cat > "$stage/CONTENTS.txt" <<'EOF'
ClusterPilot Rust management and UI candidate bundle
Layout: project-v1

A/bin contains the Rust management controller and local UI server.
A/ui contains the browser assets served by clusterpilot-ui.
A/pi contains the TypeScript extension loaded by the selected Pi host.
A/systemd contains the controller and local UI service definitions.
web contains the Rust HTTPS gateway, public UI assets and its systemd unit.

This bundle does not contain settings, tokens, private keys, EasyTier network
credentials, Pi runtime executables, user sessions, project files or audit data.
The destination host must already have the documented service accounts and
locally managed configuration. Review those values before installing the units.
Check the executable and root manifest against the independently supplied
digests before running ./clusterpilot-project-maintenance stage MANIFEST_SHA256.
Run activate, verify, confirm or rollback from the installed release directory.
Activation expires after 12 minutes. Never copy a live state directory.
EOF

write_manifest() {
  local root="$1"
  (
    cd "$root"
    find . -type f ! -path ./SHA256SUMS -print | LC_ALL=C sort | while IFS= read -r file; do
      shasum -a 256 "$file"
    done > SHA256SUMS
  )
  chmod 644 "$root/SHA256SUMS"
}
write_manifest "$stage/A"
write_manifest "$stage/web"
write_manifest "$stage"

if find "$stage" -type f \( -name '*.py' -o -name '*.go' \) -print -quit | grep -q .; then
  printf 'refusing to package a Python or Go product implementation.\n' >&2
  exit 1
fi
expected_files="$(mktemp "${TMPDIR:-/tmp}/clusterpilot-project-allowlist.XXXXXX")"
actual_files="$(mktemp "${TMPDIR:-/tmp}/clusterpilot-project-files.XXXXXX")"
cat > "$expected_files" <<'EOF'
./A/SHA256SUMS
./A/bin/clusterpilot
./A/bin/clusterpilot-ui
./A/pi/clusterpilot.ts
./A/systemd/clusterpilot-controller.service
./A/systemd/clusterpilot-ui.service
./A/ui/index.html
./A/ui/static/app.js
./A/ui/static/scene.js
./A/ui/style.css
./CONTENTS.txt
./SHA256SUMS
./clusterpilot-project-maintenance
./web/SHA256SUMS
./web/clusterpilot-web
./web/public/index.html
./web/public/static/app.js
./web/public/static/scene.js
./web/public/style.css
./web/systemd/clusterpilot-web.service
EOF
(
  cd "$stage"
  find . -type f -print | LC_ALL=C sort > "$actual_files"
)
if ! cmp -s "$expected_files" "$actual_files"; then
  diff -u "$expected_files" "$actual_files" >&2 || true
  printf 'refusing to package files outside the project allowlist.\n' >&2
  exit 1
fi
rm -f "$expected_files" "$actual_files"
for path in \
  "$stage/clusterpilot-project-maintenance" \
  "$stage/A/bin/clusterpilot" \
  "$stage/A/bin/clusterpilot-ui" \
  "$stage/A/ui/index.html" \
  "$stage/A/ui/static/app.js" \
  "$stage/A/systemd/clusterpilot-controller.service" \
  "$stage/A/systemd/clusterpilot-ui.service" \
  "$stage/web/clusterpilot-web" \
  "$stage/web/public/index.html" \
  "$stage/web/systemd/clusterpilot-web.service"; do
  [[ -s "$path" ]] || { printf 'incomplete project bundle: %s\n' "$path" >&2; exit 1; }
done
grep -Fq 'ExecStart=/opt/clusterpilot/bin/clusterpilot controller /etc/clusterpilot/controller/settings.json' \
  "$stage/A/systemd/clusterpilot-controller.service"
grep -Fq 'ExecStart=/opt/clusterpilot/bin/clusterpilot-ui' "$stage/A/systemd/clusterpilot-ui.service"
grep -Fq 'Environment=CLUSTERPILOT_UI_ASSET_DIR=/opt/clusterpilot/ui' "$stage/A/systemd/clusterpilot-ui.service"
grep -Fq 'ExecStart=/opt/clusterpilot-web/clusterpilot-web serve' \
  "$stage/web/systemd/clusterpilot-web.service"
printf 'Rust project bundle ready at %s\n' "$stage"
(cd "$stage" && shasum -a 256 clusterpilot-project-maintenance SHA256SUMS)
