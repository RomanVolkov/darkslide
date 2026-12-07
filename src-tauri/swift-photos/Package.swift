// swift-tools-version: 5.9
import PackageDescription

let package = Package(
    name: "DarkslidePhotos",
    platforms: [
        .macOS(.v13),
    ],
    products: [
        .library(
            name: "DarkslidePhotos",
            type: .static,
            targets: ["DarkslidePhotos"]
        ),
    ],
    targets: [
        .target(
            name: "DarkslidePhotos",
            path: "Sources/DarkslidePhotos",
            linkerSettings: [
                .linkedFramework("Photos"),
                .linkedFramework("AppKit"),
                .linkedFramework("CoreGraphics"),
                .linkedFramework("Foundation"),
                .linkedFramework("UniformTypeIdentifiers"),
                .linkedFramework("ImageIO"),
            ]
        ),
    ]
)
