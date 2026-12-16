#!/usr/bin/env bash
# Builds the Mac app (slice 10) on macOS: the Rust library nh-apple, its Swift bindings, the
# Swift package and the bundle target/apple/neohar.app, signed ad hoc.
#
#   bash apps/apple/build.sh            build target/apple/neohar.app
#   bash apps/apple/build.sh --test     also run the tests of the Swift package
#   bash apps/apple/build.sh --install  also copy the app to ~/Applications
#
# It needs Rust (mise install) and Swift 5.10 or later (the Xcode command line tools).
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
run_tests=false
install=false
for arg in "$@"; do
  case "$arg" in
    --test) run_tests=true ;;
    --install) install=true ;;
    *) echo "unknown argument: $arg" >&2; exit 2 ;;
  esac
done

if [[ "$(uname -s)" != Darwin ]]; then
  echo "The Mac app builds on macOS only." >&2
  exit 1
fi

cd "$root"
echo "==> nh-apple (Rust)"
cargo build -p nh-apple --release --locked --features bindgen --bin uniffi-bindgen
cargo build -p nh-apple --release --locked --lib

echo "==> Swift bindings"
generated="$here/.build/uniffi"
rm -rf "$generated"
mkdir -p "$generated" "$here/.build/rust"
target/release/uniffi-bindgen generate --library target/release/libnh_apple.dylib \
  --language swift --out-dir "$generated" --no-format
cp "$generated/nh_apple.swift" "$here/Sources/NeoharKit/Generated/nh_apple.swift"
cp "$generated/nh_appleFFI.h" "$here/Sources/nh_appleFFI/nh_appleFFI.h"
cat > "$here/Sources/nh_appleFFI/module.modulemap" <<'MAP'
module nh_appleFFI {
    header "nh_appleFFI.h"
    link "nh_apple"
    export *
}
MAP
# Only the static library goes in the folder that the linker searches.
cp target/release/libnh_apple.a "$here/.build/rust/libnh_apple.a"

echo "==> Swift package"
# In an SDK where `@State` is a macro, the macro plugin (SwiftUIMacros) comes only with Xcode.
# With the command line tools only, use the newest SDK where `@State` is a property wrapper.
developer=$(xcode-select -p 2>/dev/null || true)
test_flags=()
if [[ -z "${SDKROOT:-}" && "$developer" == */CommandLineTools ]]; then
  core=System/Library/Frameworks/SwiftUICore.framework/Modules/SwiftUICore.swiftmodule
  for sdk in $(ls -d "$developer"/SDKs/MacOSX[0-9]*.sdk 2>/dev/null | sort -V -r); do
    if [[ -d "$sdk/$core" ]] && ! grep -qs '"StateMacro"' "$sdk/$core"/arm64e-apple-macos.swiftinterface; then
      export SDKROOT="$sdk"
      echo "Use $SDKROOT (no Xcode, so no SwiftUIMacros plugin)"
      break
    fi
  done
  # The command line tools do not always give the plugin of Swift Testing to the compiler.
  testing="$developer/usr/lib/swift/host/plugins/testing"
  [[ -d "$testing" ]] && test_flags=(-Xswiftc -plugin-path -Xswiftc "$testing")
fi
swift build --package-path "$here" -c release --product neohar
if $run_tests; then
  swift test --package-path "$here" ${test_flags[@]+"${test_flags[@]}"}
fi

echo "==> neohar.app"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
app="$root/target/apple/neohar.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$(swift build --package-path "$here" -c release --show-bin-path)/neohar" "$app/Contents/MacOS/neohar"
cp "$here/Resources/neohar.icns" "$app/Contents/Resources/neohar.icns"
sed "s/@VERSION@/$version/g" "$here/Resources/Info.plist" > "$app/Contents/Info.plist"
codesign --force --sign - --timestamp=none "$app"
echo "Built $app"

if $install; then
  mkdir -p "$HOME/Applications"
  rm -rf "$HOME/Applications/neohar.app"
  cp -R "$app" "$HOME/Applications/neohar.app"
  echo "Installed $HOME/Applications/neohar.app"
fi
