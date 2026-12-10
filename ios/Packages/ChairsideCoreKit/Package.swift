// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "ChairsideCoreKit",
    platforms: [
        .iOS(.v17),
    ],
    products: [
        .library(
            name: "ChairsideCoreKit",
            targets: ["ChairsideCoreKit"]
        ),
    ],
    targets: [
        .binaryTarget(
            name: "ChairsideCoreFFI",
            path: "ChairsideCore.xcframework"
        ),
        .target(
            name: "ChairsideCoreKit",
            dependencies: ["ChairsideCoreFFI"],
            path: "Sources/ChairsideCoreKit",
            swiftSettings: [
                .swiftLanguageMode(.v6),
            ]
        ),
    ]
)
