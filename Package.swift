// swift-tools-version: 6.2
import PackageDescription

let package = Package(
  name: "ParleyKit",
  // macOS only so `swift test` can run the platform-independent parts (the outbox) on a Mac;
  // everything UIKit is `#if os(iOS)`.
  platforms: [.iOS(.v18), .macOS(.v15)],
  products: [
    .library(name: "ParleyKit", targets: ["ParleyKit"]),
  ],
  targets: [
    .target(
      name: "ParleyKit",
      path: "Sources/ParleyKit",
      swiftSettings: [.swiftLanguageMode(.v5)]
    ),
    .testTarget(
      name: "ParleyKitTests",
      dependencies: ["ParleyKit"],
      path: "Tests/ParleyKitTests",
      swiftSettings: [.swiftLanguageMode(.v5)]
    ),
  ]
)
