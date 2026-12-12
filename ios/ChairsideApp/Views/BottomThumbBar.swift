import ChairsideCoreKit
import SwiftUI

/// One-handed bottom thumb bar. Every target is at least 56 x 56pt; left-hand mode mirrors the order
/// so the primary scroll action sits under the left thumb. At large effective text scales the bar
/// switches to a two-column grid instead of truncating, and labels cap at 2x (with the Large Content
/// Viewer on long press) so the bar never swallows the reading area.
struct BottomThumbBar: View {
    @Environment(\.chairsidePalette) private var palette
    @Environment(\.chairsideScale) private var scale

    let thumbAlignment: ThumbAlignment
    let filterAccessibilityLabel: String
    let hasActiveFilter: Bool
    let savedCount: Int
    let showsAbout: Bool
    let showsScrollButton: Bool
    let atEnd: Bool
    let screenHeight: CGFloat
    let onFilter: () -> Void
    let onComfort: () -> Void
    let onVisitPrep: () -> Void
    let onAbout: () -> Void
    let onNext: () -> Void

    private struct Item: Identifiable {
        let id: String
        let label: String
        let systemImage: String
        let accessibilityLabel: String
        let muted: Bool
        let showsDot: Bool
        let action: () -> Void
    }

    private var items: [Item] {
        var result: [Item] = [
            Item(
                id: "thumb-filter",
                label: "Filter",
                systemImage: "line.3.horizontal.decrease",
                accessibilityLabel: filterAccessibilityLabel,
                muted: false,
                showsDot: hasActiveFilter,
                action: onFilter
            ),
            Item(
                id: "thumb-comfort",
                label: "Comfort",
                systemImage: "textformat.size",
                accessibilityLabel: "Comfort settings",
                muted: false,
                showsDot: false,
                action: onComfort
            ),
            Item(
                id: "thumb-visit-prep",
                label: "Visit prep",
                systemImage: "list.clipboard",
                accessibilityLabel: savedCount == 1
                    ? "Clinic Visit Prep, 1 saved story"
                    : "Clinic Visit Prep, \(savedCount) saved stories",
                muted: false,
                showsDot: false,
                action: onVisitPrep
            ),
        ]
        if showsAbout {
            result.append(
                Item(
                    id: "thumb-about",
                    label: "About",
                    systemImage: "info.circle",
                    accessibilityLabel: "About, safety and editorial standards",
                    muted: true,
                    showsDot: false,
                    action: onAbout
                )
            )
        }
        if showsScrollButton {
            result.append(
                Item(
                    id: "thumb-next",
                    label: atEnd ? "Back to top" : "Next card",
                    systemImage: atEnd ? "arrow.up.to.line" : "arrow.down",
                    accessibilityLabel: atEnd ? "Back to top" : "Next card",
                    muted: atEnd,
                    showsDot: false,
                    action: onNext
                )
            )
        }
        return thumbAlignment == .left ? result.reversed() : result
    }

    /// Thumb-bar labels follow Dynamic Type up to 2x, then rely on the Large Content Viewer.
    private var barScale: ChairsideScale {
        var capped = scale
        if scale.effective > 2.0 {
            capped.dynamicTypeSize = .xxxLarge
            capped.comfortMultiplier = 1.4
        }
        return capped
    }

    /// Icons grow with text up to 1.5x, keeping the bar calm at accessibility sizes.
    private var iconSize: CGFloat {
        CGFloat(18 * min(max(scale.effective, 1.0), 1.5))
    }

    private var usesGrid: Bool {
        scale.effective >= designLayoutTokens().thumbBarWrapScaleThreshold
    }

    var body: some View {
        let tokens = designLayoutTokens()
        Group {
            if usesGrid {
                LazyVGrid(
                    columns: [GridItem(.flexible(), spacing: 6), GridItem(.flexible(), spacing: 6)],
                    spacing: 4
                ) {
                    ForEach(items) { item in
                        barButton(item, stacked: true)
                    }
                }
                .padding(.horizontal, 8)
                .padding(.vertical, 4)
            } else {
                HStack(spacing: 2) {
                    ForEach(items) { item in
                        barButton(item, stacked: false)
                    }
                }
                .padding(.horizontal, 6)
            }
        }
        .environment(\.chairsideScale, barScale)
        .frame(maxWidth: tokens.maxFeedContentWidthPt)
        .frame(maxWidth: .infinity, minHeight: tokens.bottomThumbBarHeightPt)
        .padding(.bottom, tokens.extraBottomSafeBufferPt)
        .background(
            palette.card
                .overlay(alignment: .top) {
                    Rectangle().fill(palette.border).frame(height: 1)
                }
                .ignoresSafeArea(edges: .bottom)
        )
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("bottom-thumb-bar")
    }

    private func barButton(_ item: Item, stacked: Bool) -> some View {
        Button(action: item.action) {
            VStack(spacing: 3) {
                ZStack(alignment: .topTrailing) {
                    Image(systemName: item.systemImage)
                        .font(.system(size: iconSize, weight: .semibold))
                    if item.showsDot {
                        Circle()
                            .fill(palette.sage)
                            .frame(width: 7, height: 7)
                            .offset(x: 6, y: -2)
                            .accessibilityHidden(true)
                    }
                }
                .accessibilityHidden(true)
                Text(item.label)
                    .chairsideFont(.uiLabel.sized(14))
                    .multilineTextAlignment(.center)
                    .neverTruncate()
            }
            .foregroundStyle(item.muted ? palette.secondaryText : palette.sage)
            .padding(.horizontal, stacked ? 10 : 4)
            .padding(.vertical, 6)
            .frame(maxWidth: .infinity, minHeight: designLayoutTokens().minBottomThumbHeightPt)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .frame(minWidth: designLayoutTokens().minBottomThumbWidthPt)
        .accessibilityLabel(item.accessibilityLabel)
        .accessibilityShowsLargeContentViewer {
            Label(item.label, systemImage: item.systemImage)
        }
        .accessibilityIdentifier(item.id)
    }
}
