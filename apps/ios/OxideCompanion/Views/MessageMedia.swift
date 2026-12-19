// The pictures and videos in a message (the desktop's `MediaStrip`): files on
// the Mac, which sends a picture of each, shrunk, when a message with it is
// shown. Your messages' and those the agent showed (D-1797660549) alike.
// Alone, one keeps its shape; several are square tiles, three to a row,
// against the edge of the side they're on. Their heights are known before
// the pictures come, so the transcript doesn't move as they do. A tap shows a picture over the whole screen; of a
// video there's only a frame.

import SwiftUI

extension EntryMedia: Identifiable {}

struct MessageMedia: View {
    let media: [EntryMedia]
    let session: SessionRef
    /// Your messages' at the right, the agent's at the left.
    var alignment: HorizontalAlignment = .trailing
    private static let perRow = 3

    var body: some View {
        if media.count == 1 {
            MediaTile(media: media[0], session: session, alone: true)
        } else {
            VStack(alignment: alignment, spacing: 6) {
                ForEach(Array(stride(from: 0, to: media.count, by: Self.perRow)), id: \.self) { row in
                    HStack(spacing: 6) {
                        ForEach(media[row..<min(row + Self.perRow, media.count)]) {
                            MediaTile(media: $0, session: session, alone: false)
                        }
                    }
                }
            }
        }
    }
}

/// One of them: its picture, or its name until that's here (or if the Mac
/// has none to show).
private struct MediaTile: View {
    let media: EntryMedia
    let session: SessionRef
    let alone: Bool
    @Environment(AppModel.self) private var app

    var body: some View {
        Group {
            if case .image(let image) = app.thumbnails[media.id] {
                if media.video {
                    picture(image)
                        .accessibilityElement()
                        .accessibilityLabel("Video \(media.name)")
                        .accessibilityAddTraits(.isImage)
                } else {
                    Button { app.viewedMedia = media } label: { picture(image) }
                        .buttonStyle(.plain)
                        .accessibilityLabel("Picture \(media.name)")
                        .accessibilityHint("Shows it larger")
                }
            } else {
                named
            }
        }
        // Asked for again once there's a connection to ask on.
        .task(id: app.isLive(session)) { await app.loadThumbnail(media.id, of: session) }
    }

    private func picture(_ image: UIImage) -> some View {
        let size = Self.size(image.size, alone: alone)
        return Image(uiImage: image).resizable().scaledToFill()
            .frame(width: size.width, height: size.height)
            .overlay {
                if media.video {
                    Image(systemName: "play.fill")
                        .font(.system(size: 14))
                        .foregroundStyle(.white)
                        .padding(10)
                        .background(.black.opacity(0.5), in: Circle())
                }
            }
            .clipShape(OxideShape.rect(OxideShape.bubble))
            .contentShape(.rect)
    }

    private var named: some View {
        let size = Self.size(nil, alone: alone)
        return VStack(spacing: 6) {
            if app.thumbnails[media.id] == nil && app.isLive(session) {
                ProgressView().controlSize(.small)
            } else {
                Image(systemName: media.video ? "video" : "photo")
                    .foregroundStyle(Oxide.textGrey)
            }
            Text(media.name)
                .font(Oxide.caption).foregroundStyle(Oxide.textSecondary)
                .lineLimit(1).truncationMode(.middle)
        }
        .padding(8)
        .frame(width: size.width, height: size.height)
        .background(Oxide.fill, in: OxideShape.rect(OxideShape.bubble))
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(media.video ? "Video" : "Picture") \(media.name)")
    }

    /// A tile's size: one alone is always as tall, and as wide as its shape
    /// makes it.
    private static func size(_ picture: CGSize?, alone: Bool) -> CGSize {
        guard alone else { return CGSize(width: 84, height: 84) }
        let height: CGFloat = 160
        guard let picture, picture.height > 0 else { return CGSize(width: 200, height: height) }
        return CGSize(
            width: min(264, max(64, height * picture.width / picture.height)), height: height)
    }
}

/// A message's picture over the whole screen, to zoom.
struct MediaView: View {
    let media: EntryMedia
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    @Environment(\.scenePhase) private var phase

    var body: some View {
        NavigationStack {
            Group {
                if case .image(let image) = app.thumbnails[media.id] {
                    ZoomableImage(image: image)
                        .accessibilityElement()
                        .accessibilityLabel("Picture \(media.name)")
                        .accessibilityAddTraits(.isImage)
                } else {
                    Note(text: "The picture is no longer here.").padding(24)
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(Oxide.shell.ignoresSafeArea())
            .navigationTitle(media.name)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Done") { dismiss() }
                }
            }
        }
        .oxideStyle()
        // The app's own cover is under this sheet.
        .overlay {
            if phase != .active { PrivacyCover() }
        }
    }
}
