// swift-tools-version: 6.4
import PackageDescription

// The native macOS app of EB MCP over the Rust core (src-tauri/core) through UniFFI (src-tauri/ffi). Build the core
// and its bindings first with scripts/build-rust.sh: the static library lands in build/rust, the generated C
// header in Sources/CEbMcp and the Swift bindings in Sources/EbMcpKit. scripts/build-app.sh makes the app bundle.
let rustLibraryDirectory = Context.packageDirectory + "/build/rust"

let package = Package(
    name: "EBMCP",
    defaultLocalization: "nl",
    platforms: [.macOS(.v26)],
    products: [
        .executable(name: "EBMCP", targets: ["EBMCP"]),
        .library(name: "EbMcpKit", targets: ["EbMcpKit"]),
    ],
    targets: [
        // The C interface UniFFI generates for src-tauri/ffi.
        .systemLibrary(name: "CEbMcp", path: "Sources/CEbMcp"),
        // The core in Swift: the generated bindings. No UI.
        .target(
            name: "EbMcpKit",
            dependencies: ["CEbMcp"],
            linkerSettings: [
                .unsafeFlags(["-L", rustLibraryDirectory]),
                .linkedLibrary("eb_mcp_ffi"),
                // What the Rust library itself links (cargo rustc -- --print native-static-libs).
                .linkedFramework("Security"),
                .linkedFramework("LocalAuthentication"),
                .linkedFramework("Foundation"),
                .linkedFramework("CoreFoundation"),
                .linkedLibrary("objc"),
                .linkedLibrary("iconv"),
            ]
        ),
        // The app: menu bar item, main window, menus.
        .executableTarget(
            name: "EBMCP",
            dependencies: ["EbMcpKit"],
            resources: [.process("Resources")],
            swiftSettings: [.defaultIsolation(MainActor.self)]
        ),
        .testTarget(name: "EbMcpKitTests", dependencies: ["EbMcpKit"]),
    ]
)
