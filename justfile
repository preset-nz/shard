# Shard — sample shaping instrument.
# Standard verbs: prep, install, run, check, build.

default:
    @just --list

[group('setup')]
prep:
    @echo "rustc:  $(rustc --version 2>/dev/null || echo MISSING)"
    @echo "cargo:  $(cargo --version 2>/dev/null || echo MISSING)"
    @echo "node:   $(node --version 2>/dev/null || echo 'MISSING (needed for the Tauri shell)')"
    @echo "pnpm:   $(pnpm --version 2>/dev/null || echo 'MISSING (needed for the Tauri shell)')"

[group('setup')]
install:
    pnpm install
    cargo fetch

# What a controller sends, and what it does when you send something back.
# No args lists the ports; `just probe "listen 30"`; `just probe "send <port> 90,3C,7F"`.
[group('dev')]
probe args="":
    cargo run --quiet -p shard-probe -- {{args}}

# The app.
[group('dev')]
run:
    pnpm tauri dev

# Generate starter material into assets/ — drones, metal, clicks, and spoken
# fragments through the system TTS. Nothing downloaded, nothing licensed.
[group('setup')]
material:
    ./scripts/make-material.sh

# The CLI playground: the same engine with no UI, drifting on its own.
[group('dev')]
play file="":
    cargo run --release -p shard-play -- {{file}}

# Same engine, parameters held still, so you can hear one setting.
[group('dev')]
still file="":
    cargo run --release -p shard-play -- {{file}} --still

# Render to a WAV instead of a device. Proves the signal path with no
# speakers and no audio device, which is also how CI checks it.
[group('dev')]
render out="shard-render.wav" file="":
    cargo run --release -p shard-play -- {{file}} --render {{out}}

# End to end: the trip-hop fixture (src-tauri/tests/fixtures) loaded as the app
# loads it and checked, then rendered to ~/rhizomatic-preset/renders/ to hear.
[group('quality')]
e2e:
    mkdir -p ~/rhizomatic-preset/renders
    SHARD_RENDERS=~/rhizomatic-preset/renders cargo test -p shard e2e -- --nocapture

# Any .shard measured as the agent references were tuned: loads clean, level,
# drums against the track. Renders eight bars to ~/rhizomatic-preset/renders/;
# a file with effects on a track, every track and the whole loop.
[group('eval')]
shard-check file:
    mkdir -p ~/rhizomatic-preset/renders
    SHARD_FILE="$(cd '{{invocation_directory()}}' && realpath '{{file}}')" SHARD_RENDERS=~/rhizomatic-preset/renders cargo test -q -p shard check_a_shard_file -- --nocapture

# A flat sketch (tracker, rows by id, effects by kind) made into a .shard
# through the session; the pattern-to-shard skill writes its files this way.
[group('eval')]
shard-write sketch out:
    SHARD_SKETCH="{{join(invocation_directory(), sketch)}}" SHARD_OUT="{{join(invocation_directory(), out)}}" cargo test -q -p shard write_a_sketch -- --nocapture

# Node pages (docs/nodes/) from the words the kinds carry. Rewrites each page's
# generated block and leaves the prose around it.
[group('docs')]
docs:
    cargo run -q -p shard --example shard-docs

# The node pages' sound clips: a voice reading docs/quote.txt over the drone,
# then every recipe through an offline session, to docs/nodes/audio/. Rewrites
# each page's Examples block. Needs macOS `say` and ffmpeg.
[group('docs')]
examples:
    cargo run -q --release -p shard --example shard-examples

# Fails if a page is missing, stale or orphaned, or a kind has no summary.
[group('docs')]
docs-check:
    cargo run -q -p shard --example shard-docs -- --check

[group('quality')]
check:
    just leaks
    ./node_modules/.bin/tsc --noEmit
    ./node_modules/.bin/biome check .
    ./node_modules/.bin/vitest run
    # A production build: tsc misses a bare side-effect import that no longer resolves.
    ./node_modules/.bin/vite build --logLevel warn
    cargo fmt --all --check
    cargo clippy --workspace --all-targets -- -D warnings
    cargo test --workspace
    just docs-check
    just licences

# A capability is named only in its own file or folder; the leaks from before
# are listed in capability-leaks.toml, and that list only shrinks.
[group('quality')]
leaks *args:
    python3 scripts/capability-leaks.py {{args}}

# Licence check against the committed lock (preset-compliance.toml). Reads files
# only, no network. Re-resolve with `preset-compliance licences scan` after
# changing dependencies. Family policy, see guidance/projects/oblique/design/licensing.md.
[group('quality')]
licences:
    preset-compliance licences check

[group('quality')]
fmt:
    ./node_modules/.bin/biome check --write .
    cargo fmt --all

[group('build')]
build:
    #!/usr/bin/env bash
    set -euo pipefail
    pnpm tauri build
    # Reseal the ad-hoc signature over the whole bundle. Oblique found
    # tauri-bundler's signature can fail `codesign --verify`, which a
    # downloaded copy shows as "app is damaged" (Oblique Epic 14).
    product=$(node -p "require('./src-tauri/tauri.conf.json').productName")
    app="target/release/bundle/macos/${product}.app"
    # Finder draws a .shard file with the app's icon only when the document
    # type names an icon file, and Tauri's fileAssociations has no field for
    # one. A partial src-tauri/Info.plist would replace the declarations
    # rather than merge into them, so the keys go in here, before the reseal.
    plist="$app/Contents/Info.plist"
    plutil -replace 'CFBundleDocumentTypes.0.CFBundleTypeIconFile' -string icon.icns "$plist"
    plutil -replace 'UTExportedTypeDeclarations.0.UTTypeIconFile' -string icon.icns "$plist"
    codesign --deep --force --sign - "$app"

# The friends build: the .app, a README with the Gatekeeper fix, and the
# third-party notices, zipped for a GitHub release. Oblique's recipe.
[group('build')]
package: build
    #!/usr/bin/env bash
    set -euo pipefail
    product=$(node -p "require('./src-tauri/tauri.conf.json').productName")
    version=$(node -p "require('./package.json').version")
    outdir="dist-friends-build"
    rm -rf "$outdir"
    mkdir -p "$outdir"
    cp -R "target/release/bundle/macos/${product}.app" "$outdir/"
    sed "s/{{"{{"}}PRODUCT_NAME{{"}}"}}/${product}/g" packaging/friends-build-README.txt > "$outdir/README.txt"
    cp LICENSE "$outdir/"
    # Every shipped package's licence text, from the licence lock.
    preset-compliance notices --title "${product}: third-party notices" --out "$outdir/THIRD-PARTY-NOTICES.txt"
    # The work adapted into Shard itself (free-midi-chords).
    cp THIRD_PARTY_NOTICES.md "$outdir/"
    # ditto, not zip, for the .app: plain zip drops the metadata the
    # signature depends on, which is another way to get "app is damaged".
    (cd "$outdir" && \
        ditto -c -k --keepParent "${product}.app" "${product}-v${version}.zip" && \
        zip -q "${product}-v${version}.zip" README.txt LICENSE THIRD-PARTY-NOTICES.txt THIRD_PARTY_NOTICES.md)
    # A SHA-256 beside the zip, so a download can be checked against the
    # sum published on the app page. Family requirement, 2026-11-03.
    (cd "$outdir" && shasum -a 256 "${product}-v${version}.zip" > SHA256SUMS)
    echo "Packaged: $outdir/${product}-v${version}.zip (sum in $outdir/SHA256SUMS)"

# Wraps a setup.exe built on the Windows PC into the Windows release zip. Builds nothing.
[group('build')]
package-windows setup_exe:
    #!/usr/bin/env bash
    set -euo pipefail
    product=$(node -p "require('./src-tauri/tauri.conf.json').productName")
    version=$(node -p "require('./package.json').version")
    # GitHub turns spaces in an asset's name into dots, which breaks SHA256SUMS
    # and Proforma's pattern: names use Map-and-Territory, not Map & Territory.
    name=$(echo "$product" | sed 's/ & /-and-/g; s/ /-/g')
    src="{{setup_exe}}"
    [ -f "$src" ] || { echo "No such file: $src" >&2; exit 1; }
    case "$(basename "$src")" in
        *"_${version}_"*) ;;
        *) echo "$(basename "$src") doesn't contain version ${version}: build the installer on the PC from the release tag." >&2; exit 1 ;;
    esac
    outdir="dist-windows"
    zip="${name}-v${version}-windows-x64.zip"
    rm -rf "$outdir"
    mkdir -p "$outdir"
    cp "$src" "$outdir/${name}-v${version}-windows-x64-setup.exe"
    sed "s/{{"{{"}}PRODUCT_NAME{{"}}"}}/${product}/g" packaging/windows-README.txt > "$outdir/README.txt"
    cp LICENSE "$outdir/"
    # Every shipped package's licence text, from the licence lock.
    preset-compliance notices --title "${product}: third-party notices" --out "$outdir/THIRD-PARTY-NOTICES.txt"
    # The work adapted into Shard itself (free-midi-chords).
    cp THIRD_PARTY_NOTICES.md "$outdir/"
    (cd "$outdir" && zip -q "$zip" "${name}-v${version}-windows-x64-setup.exe" README.txt LICENSE THIRD-PARTY-NOTICES.txt THIRD_PARTY_NOTICES.md)
    # A SHA-256 beside the zip, so a download can be checked against the
    # sum published on the app page. Family requirement, 2026-11-03.
    (cd "$outdir" && shasum -a 256 "$zip" > SHA256SUMS)
    echo "Packaged: $outdir/$zip (sum in $outdir/SHA256SUMS)"

# Example: just eval-agent run --model qwen/qwen3.6-35b-a3b --think off on
# Local models writing tracker patterns, timed and checked (evals/agent)
[group('eval')]
eval-agent *args:
    python3 evals/agent/agent_eval.py {{args}}

# Launches a fresh Shard (killing a running one) and switches the display to More Space and back; `--rehearse` runs it unrecorded, in Quick.
# A scripted, recorded demo: a prompt to the agent, then shaping the bass
[group('eval')]
demo *args:
    mkdir -p target/demo
    # Only what changed: a write under the repo mid-run reloads the webview.
    for t in rec ui ax display label; do [ target/demo/$t -nt scripts/demo/$t.swift ] || swiftc -O scripts/demo/$t.swift -o target/demo/$t; done
    python3 scripts/demo/shard_demo.py {{args}}

# Example: just window 100 100 1280 720 (points; a 2× screen records 2560×1440)
# Print Shard's window frame as "x y w h", or move and size it first
[group('eval')]
window *args:
    mkdir -p target/demo
    [ target/demo/ax -nt scripts/demo/ax.swift ] || swiftc -O scripts/demo/ax.swift -o target/demo/ax
    target/demo/ax window {{args}}

# Example: just agent-logs search 'kind:tool refused'
# Index File > Save Agent Session's folders: digests, a table, full-text search
[group('eval')]
agent-logs *args="build":
    python3 evals/agent/agent_logs.py {{args}}

# Take every dependency update the version ranges allow into the lockfiles,
# and rescan the licence lock. `release` runs it first.
[group('build')]
update:
    pnpm update --no-save
    cargo update
    preset-compliance licences scan

# Version, changelog, commit and tag from the conventional commits since the last
# tag (knope.toml). Push stays by hand.
# Runs `update` first, and stops if that moved anything.
[group('build')]
release:
    #!/usr/bin/env bash
    set -euo pipefail
    just update
    if [ -n "$(git status --porcelain)" ]; then
        git status --short
        echo 'Release stopped: commit the dependency updates first (just check, then chore(deps)).' >&2
        exit 1
    fi
    knope release

# What `release` would do, without touching anything.
[group('build')]
release-preview:
    knope release --dry-run
