// A picture that zooms, for the gallery's pages (`MediaGallery.swift`).

import SwiftUI
import UIKit

/// A picture that fits its room, and zooms with a pinch or a double tap.
struct ZoomableImage: UIViewRepresentable {
    let image: UIImage
    /// The room kept round the picture, on each side, when it fits.
    var margin: CGFloat = 16
    /// A single tap (the gallery's, to hide its controls).
    var tapped: (() -> Void)? = nil
    /// Whether it's zoomed in, as that changes.
    var zoomed: ((Bool) -> Void)? = nil

    func makeUIView(context: Context) -> ZoomView { ZoomView() }

    func updateUIView(_ view: ZoomView, context: Context) {
        view.margin = margin
        view.tapped = tapped
        view.zoomed = zoomed
        view.show(image)
    }
}

final class ZoomView: UIScrollView, UIScrollViewDelegate {
    private let picture = UIImageView()
    private var room = CGSize.zero
    private var wasZoomed = false
    var margin: CGFloat = 16 {
        didSet { if margin != oldValue { fit() } }
    }
    var tapped: (() -> Void)?
    var zoomed: ((Bool) -> Void)?

    init() {
        super.init(frame: .zero)
        delegate = self
        showsHorizontalScrollIndicator = false
        showsVerticalScrollIndicator = false
        bouncesZoom = true
        picture.contentMode = .scaleAspectFit
        addSubview(picture)
        let twice = UITapGestureRecognizer(target: self, action: #selector(zoomHere))
        twice.numberOfTapsRequired = 2
        addGestureRecognizer(twice)
        let once = UITapGestureRecognizer(target: self, action: #selector(tappedOnce))
        once.require(toFail: twice)
        addGestureRecognizer(once)
    }

    required init?(coder: NSCoder) { fatalError("not from a nib") }

    /// Keeps the zoom when the next picture has the same size.
    func show(_ image: UIImage) {
        guard picture.image !== image else { return }
        let same = picture.image?.size == image.size
        picture.image = image
        if !same { fit() }
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        if room != bounds.size {
            room = bounds.size
            fit()
        }
        center()
    }

    private func fit() {
        let edges = margin * 2
        guard let size = picture.image?.size, size.width > 0, size.height > 0, room.width > edges,
            room.height > edges
        else { return }
        zoomScale = 1
        let k = min((room.width - edges) / size.width, (room.height - edges) / size.height)
        picture.frame = CGRect(x: 0, y: 0, width: size.width * k, height: size.height * k)
        contentSize = picture.frame.size
        minimumZoomScale = 1
        // To at least a point for each of its pixels.
        maximumZoomScale = max(4, 1 / k)
        center()
    }

    /// In the middle while it's smaller than its room.
    private func center() {
        let x = max(0, (bounds.width - contentSize.width) / 2)
        let y = max(0, (bounds.height - contentSize.height) / 2)
        if contentInset.left != x || contentInset.top != y {
            contentInset = UIEdgeInsets(top: y, left: x, bottom: y, right: x)
        }
    }

    func viewForZooming(in scrollView: UIScrollView) -> UIView? { picture }
    func scrollViewDidZoom(_ scrollView: UIScrollView) {
        center()
        let now = zoomScale > minimumZoomScale + 0.01
        if now != wasZoomed {
            wasZoomed = now
            zoomed?(now)
        }
    }

    @objc private func tappedOnce() { tapped?() }

    @objc private func zoomHere(_ tap: UITapGestureRecognizer) {
        if zoomScale > 1 {
            setZoomScale(1, animated: true)
        } else {
            let at = tap.location(in: picture)
            let side = CGSize(width: bounds.width / 2.5, height: bounds.height / 2.5)
            zoom(
                to: CGRect(
                    x: at.x - side.width / 2, y: at.y - side.height / 2, width: side.width,
                    height: side.height), animated: true)
        }
    }
}
