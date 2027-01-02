// Scanning the Mac's pairing QR code with the camera (AVFoundation). Only
// codes that look like an OxIDE invite are taken; the core reads them
// strictly after.

import AVFoundation
import SwiftUI

struct QRScanner: UIViewControllerRepresentable {
    let found: @MainActor (String) -> Void

    func makeUIViewController(context: Context) -> ScannerController {
        ScannerController(found: found)
    }

    func updateUIViewController(_ controller: ScannerController, context: Context) {}

    static var hasCamera: Bool {
        AVCaptureDevice.default(for: .video) != nil
    }
}

final class ScannerController: UIViewController, AVCaptureMetadataOutputObjectsDelegate {
    private let found: @MainActor (String) -> Void
    private let session = AVCaptureSession()
    private let queue = DispatchQueue(label: "com.childishforces.oxide-companion.camera")
    private var preview: AVCaptureVideoPreviewLayer?
    /// Keeps the picture upright however the device is held.
    private var rotation: AVCaptureDevice.RotationCoordinator?
    private var turned: NSKeyValueObservation?
    private var done = false

    init(found: @escaping @MainActor (String) -> Void) {
        self.found = found
        super.init(nibName: nil, bundle: nil)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .black
        guard let camera = AVCaptureDevice.default(for: .video),
            let input = try? AVCaptureDeviceInput(device: camera),
            session.canAddInput(input)
        else { return }
        session.addInput(input)
        // An iPad's window may share the screen with another app's.
        if session.isMultitaskingCameraAccessSupported {
            session.isMultitaskingCameraAccessEnabled = true
        }
        let output = AVCaptureMetadataOutput()
        guard session.canAddOutput(output) else { return }
        session.addOutput(output)
        output.setMetadataObjectsDelegate(self, queue: .main)
        output.metadataObjectTypes = [.qr]
        let layer = AVCaptureVideoPreviewLayer(session: session)
        layer.videoGravity = .resizeAspectFill
        view.layer.addSublayer(layer)
        preview = layer
        let rotation = AVCaptureDevice.RotationCoordinator(device: camera, previewLayer: layer)
        self.rotation = rotation
        turned = rotation.observe(\.videoRotationAngleForHorizonLevelPreview, options: [.initial]) {
            [weak self] _, _ in
            onMain { [weak self] in self?.turn() }
        }
    }

    private func turn() {
        guard let angle = rotation?.videoRotationAngleForHorizonLevelPreview,
            let connection = preview?.connection, connection.isVideoRotationAngleSupported(angle)
        else { return }
        connection.videoRotationAngle = angle
    }

    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        preview?.frame = view.bounds
    }

    override func viewWillAppear(_ animated: Bool) {
        super.viewWillAppear(animated)
        let session = self.session
        nonisolated(unsafe) let s = session
        queue.async { if !s.isRunning { s.startRunning() } }
    }

    override func viewWillDisappear(_ animated: Bool) {
        super.viewWillDisappear(animated)
        nonisolated(unsafe) let s = session
        queue.async { if s.isRunning { s.stopRunning() } }
    }

    nonisolated func metadataOutput(
        _ output: AVCaptureMetadataOutput, didOutput objects: [AVMetadataObject],
        from connection: AVCaptureConnection
    ) {
        let texts = objects.compactMap { ($0 as? AVMetadataMachineReadableCodeObject)?.stringValue }
        // Delivered on the main queue (set above).
        MainActor.assumeIsolated {
            guard !done, let text = texts.first(where: { $0.hasPrefix("oxide-companion:pair?") })
            else { return }
            done = true
            nonisolated(unsafe) let s = session
            queue.async { s.stopRunning() }
            found(text)
        }
    }
}

/// The camera's picture with a frame to aim by. Asks for the camera when
/// needed; without it, says how to allow it: nothing else pairs.
struct CameraArea: View {
    let found: @MainActor (String) -> Void
    @State private var status = AVCaptureDevice.authorizationStatus(for: .video)
    @Environment(\.openURL) private var openURL

    var body: some View {
        Group {
            if !QRScanner.hasCamera {
                note(
                    "No Camera",
                    "Pairing needs a camera to scan the code on your Mac, and this device has none.")
            } else {
                switch status {
                case .authorized:
                    QRScanner(found: found)
                        .overlay { Viewfinder() }
                        .accessibilityLabel("Camera: point it at the code on your Mac")
                case .notDetermined:
                    note("Allow the Camera", "It scans the code on your Mac.")
                        .task {
                            _ = await AVCaptureDevice.requestAccess(for: .video)
                            status = AVCaptureDevice.authorizationStatus(for: .video)
                        }
                case .restricted:
                    note(
                        "The Camera Is Restricted",
                        "Screen Time or your organization doesn't allow it, and pairing needs it.")
                default:
                    note(
                        "The Camera Is Off",
                        "Pairing needs it to scan the code on your Mac. Allow it in Settings.",
                        settings: true)
                }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Oxide.card)
        .clipShape(RoundedRectangle(cornerRadius: 20))
        .overlay { RoundedRectangle(cornerRadius: 20).strokeBorder(Oxide.border) }
        .onReceive(
            NotificationCenter.default.publisher(for: UIApplication.didBecomeActiveNotification)
        ) { _ in
            status = AVCaptureDevice.authorizationStatus(for: .video)
        }
    }

    private func note(_ title: String, _ text: String, settings: Bool = false) -> some View {
        VStack(spacing: 12) {
            Image(systemName: "qrcode.viewfinder")
                .font(.system(size: 44)).foregroundStyle(Oxide.textSecondary)
            Text(title).font(Oxide.bodyBold)
            Text(text)
                .multilineTextAlignment(.center)
                .foregroundStyle(Oxide.textSecondary)
            if settings {
                Button("Open Settings") {
                    if let url = URL(string: UIApplication.openSettingsURLString) { openURL(url) }
                }
                .foregroundStyle(Oxide.buttonDefaultText)
                .buttonStyle(.borderedProminent)
            }
        }
        .padding(24)
    }
}

/// Four corners in the middle of the camera's picture, to aim by.
private struct Viewfinder: View {
    var body: some View {
        GeometryReader { g in
            let side = min(g.size.width, g.size.height) * 0.7
            Corners()
                .stroke(.white, style: StrokeStyle(lineWidth: 4, lineCap: .round, lineJoin: .round))
                .shadow(color: .black.opacity(0.4), radius: 4)
                .frame(width: side, height: side)
                .position(x: g.size.width / 2, y: g.size.height / 2)
        }
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
}

private struct Corners: Shape {
    func path(in r: CGRect) -> Path {
        let arm = r.width * 0.16
        let radius: CGFloat = 16
        var p = Path()
        // Each corner, with the directions its arms go in.
        for (x, y, dx, dy) in [
            (r.minX, r.minY, 1.0, 1.0), (r.maxX, r.minY, -1.0, 1.0),
            (r.maxX, r.maxY, -1.0, -1.0), (r.minX, r.maxY, 1.0, -1.0),
        ] {
            p.move(to: CGPoint(x: x, y: y + dy * arm))
            p.addLine(to: CGPoint(x: x, y: y + dy * radius))
            p.addQuadCurve(
                to: CGPoint(x: x + dx * radius, y: y), control: CGPoint(x: x, y: y))
            p.addLine(to: CGPoint(x: x + dx * arm, y: y))
        }
        return p
    }
}
