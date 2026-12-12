import ChairsideCoreKit
import SwiftUI

@main
struct ChairsideApp: App {
    @State private var store: ReaderStore
    @Environment(\.scenePhase) private var scenePhase

    init() {
        // Synchronous hydration of `chairside_comfort_preferences_v1` and friends happens here,
        // before `WindowGroup` renders frame 1, so palette and comfort scale apply with zero flash.
        _store = State(initialValue: ReaderStore(configuration: .fromMainBundle()))
    }

    var body: some Scene {
        WindowGroup {
            ReaderRoot()
                .environment(store)
                .environment(store.speech)
                .task {
                    await store.loadEdition()
                }
        }
        .onChange(of: scenePhase) { _, newPhase in
            if newPhase != .active {
                store.stopSpeech()
            }
        }
    }
}

/// Resolves palette (paper/dark x OS Increase Contrast) and the composed text scale, then injects
/// them into the environment for every view and sheet.
struct ReaderRoot: View {
    @Environment(ReaderStore.self) private var store
    @Environment(\.colorSchemeContrast) private var contrast
    @Environment(\.dynamicTypeSize) private var dynamicTypeSize

    var body: some View {
        let palette = ChairsidePalette.resolve(
            paperMode: store.comfort.paperMode,
            highContrast: contrast == .increased
        )
        FeedScreen()
            .chairsideEnvironment(
                palette: palette,
                scale: ChairsideScale(
                    dynamicTypeSize: effectiveDynamicTypeSize,
                    comfortMultiplier: store.comfort.textScale
                )
            )
    }

    private var effectiveDynamicTypeSize: DynamicTypeSize {
        #if DEBUG
        if ProcessInfo.processInfo.arguments.contains("-UITestDynamicTypeAX5") {
            return .accessibility5
        }
        #endif
        return dynamicTypeSize
    }
}

extension View {
    /// Applies the warm palette, composed text scale, colour scheme, and canvas background.
    func chairsideEnvironment(palette: ChairsidePalette, scale: ChairsideScale) -> some View {
        environment(\.chairsidePalette, palette)
            .environment(\.chairsideScale, scale)
            .preferredColorScheme(palette.isPaper ? .light : .dark)
            .tint(palette.sage)
    }
}
