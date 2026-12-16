//! Writes the Swift bindings of `nh-apple` (`apps/apple/build.sh` runs it).

fn main() {
    uniffi::uniffi_bindgen_main();
}
