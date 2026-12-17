import AVFoundation
import CoreTransferable
import PhotosUI
import SwiftUI
import UniformTypeIdentifiers

/// A picture or video chosen for the next prompt: a copy of it the app
/// can read (in its temporary folder), and a thumbnail.
struct ComposerMedia: Identifiable, Equatable {
    let id = UUID()
    let url: URL
    let mediaType: String
    var thumbnail: UIImage?
    var isVideo: Bool { mediaType.hasPrefix("video/") }

    var file: MediaFile {
        MediaFile(path: url.path, name: url.lastPathComponent, mediaType: mediaType)
    }

    /// The library item copied out, with its thumbnail; nil if it can't be
    /// read.
    static func load(_ item: PhotosPickerItem) async -> ComposerMedia? {
        let video = item.supportedContentTypes.contains { $0.conforms(to: .movie) }
        let picked: PickedFile? =
            video
            ? try? await item.loadTransferable(type: PickedMovie.self)?.picked
            : try? await item.loadTransferable(type: PickedFile.self)
        guard let picked else { return nil }
        let type = UTType(filenameExtension: picked.url.pathExtension)
        let mediaType = type?.preferredMIMEType ?? (video ? "video/quicktime" : "image/jpeg")
        var media = ComposerMedia(url: picked.url, mediaType: mediaType)
        media.thumbnail = await thumbnail(of: picked.url, video: video)
        return media
    }

    private static func thumbnail(of url: URL, video: Bool) async -> UIImage? {
        let side = CGSize(width: 160, height: 160)
        if video {
            let generator = AVAssetImageGenerator(asset: AVURLAsset(url: url))
            generator.appliesPreferredTrackTransform = true
            generator.maximumSize = side
            return try? await UIImage(cgImage: generator.image(at: .zero).image)
        }
        return await UIImage(contentsOfFile: url.path)?.byPreparingThumbnail(ofSize: side)
    }

    /// Deletes the copy (once sent, or removed from the composer).
    func discard() {
        try? FileManager.default.removeItem(at: url.deletingLastPathComponent())
    }

    static func == (a: ComposerMedia, b: ComposerMedia) -> Bool { a.id == b.id }
}

/// A picture from the library, copied to a folder of its own (the file
/// the picker hands over is gone once the import returns).
struct PickedFile: Transferable {
    let url: URL

    static var transferRepresentation: some TransferRepresentation {
        FileRepresentation(importedContentType: .image) { try PickedFile(copying: $0.file) }
    }

    init(copying source: URL) throws {
        let folder = FileManager.default.temporaryDirectory
            .appendingPathComponent("outgoing", isDirectory: true)
            .appendingPathComponent(UUID().uuidString, isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        url = folder.appendingPathComponent(source.lastPathComponent)
        try FileManager.default.copyItem(at: source, to: url)
    }
}

/// A video from the library, copied as a picture is.
struct PickedMovie: Transferable {
    let picked: PickedFile

    static var transferRepresentation: some TransferRepresentation {
        FileRepresentation(importedContentType: .movie) {
            PickedMovie(picked: try PickedFile(copying: $0.file))
        }
    }
}

/// The chosen pictures and videos above the composer's field, each with a
/// button that removes it.
struct ComposerMediaRow: View {
    @Binding var media: [ComposerMedia]

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 8) {
                ForEach(media) { m in
                    ZStack(alignment: .topTrailing) {
                        Group {
                            if let image = m.thumbnail {
                                Image(uiImage: image).resizable().scaledToFill()
                            } else {
                                Oxide.textGrey.opacity(0.2)
                            }
                        }
                        .frame(width: 64, height: 64)
                        // Concentric with the field's 22 pt corners, 8 pt in.
                        .clipShape(OxideShape.rect(14))
                        .overlay(alignment: .bottomLeading) {
                            if m.isVideo {
                                Image(systemName: "play.fill")
                                    .font(.system(size: 11))
                                    .foregroundStyle(.white)
                                    .padding(5)
                                    .background(.black.opacity(0.5), in: Circle())
                                    .padding(4)
                            }
                        }
                        .accessibilityLabel(m.isVideo ? "Video" : "Picture")
                        Button {
                            m.discard()
                            media.removeAll { $0.id == m.id }
                        } label: {
                            OxideIcon("closeSmall", size: 12)
                                .frame(width: 22, height: 22)
                                .background(.regularMaterial, in: Circle())
                        }
                        .buttonStyle(.plain)
                        .offset(x: 6, y: -6)
                        .accessibilityLabel("Remove")
                    }
                }
            }
            .padding(.top, 8)
            .padding(.horizontal, 8)
        }
    }
}
