// swift-tools-version:5.10
// Menu bar app for kraken-mac. Build the .app with ./build.sh.
import PackageDescription

let package = Package(
    name: "KrakenMac",
    platforms: [.macOS(.v13)],
    targets: [
        .executableTarget(name: "KrakenMac", path: "Sources/KrakenMac")
    ]
)
