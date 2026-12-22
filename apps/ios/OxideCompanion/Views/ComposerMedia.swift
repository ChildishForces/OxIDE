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

    /// What a pasted item is read as: its video, else its picture as the
    /// first format it comes in that agents read, else any picture (`load`
    /// makes that a PNG); nil if it's neither.
    static func type(of provider: NSItemProvider) -> UTType? {
        let types = provider.registeredTypeIdentifiers.compactMap { UTType($0) }
        return types.first { $0.conforms(to: .movie) }
            ?? types.first(where: kept)
            ?? types.first { $0.conforms(to: .image) }
    }

    private static func kept(_ type: UTType) -> Bool {
        [UTType.png, .jpeg, .heic, .gif, .webP].contains { type.conforms(to: $0) }
    }

    /// A pasted item copied out, with its thumbnail; nil if it can't be
    /// read.
    @MainActor
    static func load(_ provider: NSItemProvider) async -> ComposerMedia? {
        guard let type = type(of: provider) else { return nil }
        let video = type.conforms(to: .movie)
        let png = !video && !kept(type)
        let picked: PickedFile? = await withCheckedContinuation { done in
            _ = provider.loadFileRepresentation(forTypeIdentifier: type.identifier) { url, _ in
                // The file is gone once this returns.
                done.resume(
                    returning: url.flatMap {
                        png ? try? PickedFile(pngOf: $0) : try? PickedFile(copying: $0)
                    })
            }
        }
        guard let picked else { return nil }
        let mediaType =
            (png ? UTType.png : type).preferredMIMEType ?? (video ? "video/quicktime" : "image/png")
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
        url = try Self.folder().appendingPathComponent(source.lastPathComponent)
        try FileManager.default.copyItem(at: source, to: url)
    }

    /// A picture in a format agents don't read (a TIFF), as a PNG.
    init(pngOf source: URL) throws {
        guard let png = UIImage(contentsOfFile: source.path)?.pngData() else {
            throw CocoaError(.fileReadCorruptFile)
        }
        let name = source.deletingPathExtension().lastPathComponent
        url = try Self.folder().appendingPathComponent(name).appendingPathExtension("png")
        try png.write(to: url)
    }

    /// A new folder for one file.
    private static func folder() throws -> URL {
        let folder = FileManager.default.temporaryDirectory
            .appendingPathComponent("outgoing", isDirectory: true)
            .appendingPathComponent(UUID().uuidString, isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        return folder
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
