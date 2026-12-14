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
    private let queue = DispatchQueue(label: "com.childishforces.oxide.dev.camera")
    private var preview: AVCaptureVideoPreviewLayer?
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
        let output = AVCaptureMetadataOutput()
        guard session.canAddOutput(output) else { return }
        session.addOutput(output)
        output.setMetadataObjectsDelegate(self, queue: .main)
        output.metadataObjectTypes = [.qr]
        let layer = AVCaptureVideoPreviewLayer(session: session)
        layer.videoGravity = .resizeAspectFill
        view.layer.addSublayer(layer)
        preview = layer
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

/// Asks for the camera when needed, and says what to do if it's denied.
struct CameraArea: View {
    let found: @MainActor (String) -> Void
    @State private var status = AVCaptureDevice.authorizationStatus(for: .video)

    var body: some View {
        Group {
            if !QRScanner.hasCamera {
                note("No camera here. Paste the pairing code below instead.")
            } else {
                switch status {
                case .authorized:
                    QRScanner(found: found)
                case .notDetermined:
                    note("Allow the camera to scan the code on your Mac.")
                        .task {
                            _ = await AVCaptureDevice.requestAccess(for: .video)
                            status = AVCaptureDevice.authorizationStatus(for: .video)
                        }
                default:
                    note("The camera isn't allowed. Allow it in Settings, or paste the pairing code below.")
                }
            }
        }
        .frame(height: 280)
        .clipShape(RoundedRectangle(cornerRadius: 12))
    }

    private func note(_ text: String) -> some View {
        ZStack {
            RoundedRectangle(cornerRadius: 12).fill(Color(.secondarySystemBackground))
            Label(text, systemImage: "qrcode.viewfinder")
                .multilineTextAlignment(.center)
                .foregroundStyle(.secondary)
                .padding()
        }
    }
}
