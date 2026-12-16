// swift-tools-version:5.10
// The Swift package of the native apps (D10): NeoharKit is shared by the Mac app and the later
// iPhone app; NeoharMac is the Mac app. `build.sh` builds the Rust library nh-apple and writes
// the bindings into Sources/nh_appleFFI and Sources/NeoharKit/Generated before `swift build`.

import Foundation
import PackageDescription

let root = URL(fileURLWithPath: #filePath).deletingLastPathComponent().path

let package = Package(
    name: "neohar",
    platforms: [.macOS(.v14), .iOS(.v17)],
    products: [
        .library(name: "NeoharKit", targets: ["NeoharKit"]),
        .executable(name: "neohar", targets: ["NeoharMac"]),
    ],
    targets: [
        // The C header and the module map of the static library libnh_apple.a.
        .systemLibrary(name: "nh_appleFFI", path: "Sources/nh_appleFFI"),
        .target(
            name: "NeoharKit",
            dependencies: ["nh_appleFFI"],
            linkerSettings: [
                // Only libnh_apple.a is in this folder, so the link is static.
                .unsafeFlags(["-L\(root)/.build/rust"]),
                .linkedFramework("CoreFoundation"),
                .linkedFramework("Security"),
                .linkedLibrary("iconv"),
            ]
        ),
        .executableTarget(name: "NeoharMac", dependencies: ["NeoharKit"]),
        .testTarget(name: "NeoharKitTests", dependencies: ["NeoharKit"]),
    ]
)
