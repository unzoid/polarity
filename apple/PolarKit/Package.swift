// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "PolarKit",
    platforms: [
        .iOS(.v17),
        .tvOS(.v17),
    ],
    products: [
        .library(
            name: "PolarFFI",
            targets: ["PolarFFI"]
        ),
        .library(
            name: "PolarKit",
            targets: ["PolarKit"]
        ),
    ],
    targets: [
        .binaryTarget(
            name: "PolarCoreFFI",
            path: "Core/PolarCoreFFI.xcframework"
        ),
        .target(
            name: "PolarFFI",
            dependencies: ["PolarCoreFFI"],
            path: "Sources/PolarFFI",
            // UniFFI-generated Swift bindings compile cleanly under Swift 5 mode while
            // PolarKit and the app target enforce Swift 6 strict concurrency.
            swiftSettings: [
                .swiftLanguageMode(.v5),
            ]
        ),
        .target(
            name: "PolarPlayerObjC",
            path: "Sources/PolarPlayerObjC",
            publicHeadersPath: "include",
            linkerSettings: [
                .linkedFramework("OpenGLES"),
                .linkedFramework("QuartzCore"),
                .linkedFramework("UIKit"),
            ]
        ),
        .target(
            name: "PolarKit",
            dependencies: ["PolarFFI", "PolarPlayerObjC"],
            path: "Sources/PolarKit",
            swiftSettings: [
                .swiftLanguageMode(.v6),
            ]
        ),
    ]
)
